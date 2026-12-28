//! Optional official Pexels stock video search. No general URL fetcher or
//! user-supplied download address. Pexels publishes silent footage only;
//! content is independently probed and fully decoded before local import.
use crate::model::Asset;
use crate::commons_video::{self, CommonsVideoCandidate};
use crate::sources::{self, Provenance, Staged};
use crate::{Api, App, UploadGuard, busy, conflict, err, event, save_current};
use axum::{Json, extract::State, http::HeaderMap};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    path::Path,
    process::Stdio,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use tokio::{io::AsyncReadExt, process::Command, sync::Mutex, time::timeout};
use uuid::Uuid;

const API: &str = "https://api.pexels.com/v1/videos";
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_DURATION: f64 = 30.;
const MAX_EDGE: u64 = 1280;
const MAX_RESULTS: usize = 10;
#[derive(Clone, Debug, Serialize, PartialEq)]
struct Candidate {
    id: String,
    width: u64,
    height: u64,
    duration: f64,
    source: Provenance,
    #[serde(skip)]
    download: Url,
    #[serde(skip)]
    commons: Option<CommonsVideoCandidate>,
}
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Provider { #[default] Pexels, CommonsVideo }
impl Provider {
    fn label(self) -> &'static str {
        match self { Self::Pexels => "Pexels", Self::CommonsVideo => "Wikimedia Commons videos" }
    }
}
struct Search {
    provider: Provider,
    id: String,
    project_id: String,
    revision: u64,
    created: Instant,
    results: Vec<Candidate>,
}
pub struct Manager {
    search: Mutex<Option<Search>>,
    commons_last_request: Mutex<Option<Instant>>,
    #[cfg(test)]
    fixture: Mutex<Option<(Value, std::collections::HashMap<String, Vec<u8>>)>>,
}
impl Manager {
    pub fn new() -> Self {
        Self {
            search: Mutex::new(None),
            commons_last_request: Mutex::new(None),
            #[cfg(test)]
            fixture: Mutex::new(None),
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchRequest {
    query: String,
    #[serde(default)]
    provider: Provider,
    project_id: String,
    revision: u64,
    // Local ranking only; never forwarded to Pexels.
    #[serde(default)]
    target_duration: Option<f64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportRequest {
    search_id: String,
    ids: Vec<String>,
    project_id: String,
    revision: u64,
}

fn key() -> Result<String, String> {
    let key = std::env::var("EG_PEXELS_KEY").map_err(
        |_| "Configure EG_PEXELS_KEY on the local server for optional Pexels stock video",
    )?;
    if key.is_empty()
        || key.len() > 256
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("Invalid Pexels API key configuration".into());
    }
    Ok(key)
}
fn dim(w: u64, h: u64) -> bool {
    (64..=MAX_EDGE).contains(&w) && (64..=MAX_EDGE).contains(&h)
}
fn mp4_url(raw: &str) -> Option<Url> {
    let mut u = sources::https_host(raw, "videos.pexels.com")?;
    if !u.path().starts_with("/video-files/")
        || !u.path().ends_with(".mp4")
        || !u
            .path()
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-._".contains(&b))
    {
        return None;
    }
    u.set_query(None);
    Some(u)
}
fn parse(v: &Value) -> Option<Candidate> {
    let stock_id = v["id"].as_u64().filter(|n| *n > 0)?;
    let duration = v["duration"]
        .as_f64()
        .filter(|n| n.is_finite() && (1. ..=MAX_DURATION).contains(n))?;
    let author = sources::plain(v["user"]["name"].as_str()?)?;
    if author.is_empty() {
        return None;
    }
    let mut page = sources::https_host(v["url"].as_str()?, "www.pexels.com")?;
    let slug = page.path().strip_prefix("/video/")?.trim_end_matches('/');
    if !slug.ends_with(&stock_id.to_string())
        || !slug.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    page.set_query(None);
    let title = format!("Pexels video {stock_id}");
    let (w, h, download) = v["video_files"]
        .as_array()?
        .iter()
        .filter_map(|x| {
            if x["file_type"].as_str() != Some("video/mp4") {
                return None;
            }
            let (w, h) = (x["width"].as_u64()?, x["height"].as_u64()?);
            if !dim(w, h) {
                return None;
            }
            let url = mp4_url(x["link"].as_str()?)?;
            Some((w, h, url))
        })
        .max_by_key(|(w, h, _)| w * h)?;
    Some(Candidate {
        id: Uuid::new_v4().simple().to_string(),
        width: w,
        height: h,
        duration,
        source: Provenance {
            source_id: format!("pexels:{stock_id}"),
            title,
            author: format!("{author} on Pexels"),
            page: page.into(),
            license: "Pexels License".into(),
            license_url: "https://www.pexels.com/license/".into(),
        },
        download,
        commons: None,
    })
}
// All URL, licensing, original single-stream metadata and digest validation is
// centralized in the Commons parser. The cached full record must match a fresh
// official page-ID lookup before any original bytes are requested.
fn commons_candidate(c: CommonsVideoCandidate) -> Option<Candidate> {
    let download = sources::https_host(&c.original_url, "upload.wikimedia.org")?;
    let width = u64::from(c.width);
    let height = u64::from(c.height);
    if !(64..=1920).contains(&width) || !(64..=1920).contains(&height) || width*height>2_073_600 || !(1. ..=MAX_DURATION).contains(&c.duration)
        || c.size == 0 || c.size > MAX_BYTES as u64 { return None; }
    Some(Candidate {
        id: Uuid::new_v4().simple().to_string(),
        width, height, duration: c.duration,
        source: Provenance {
            source_id: format!("commons-video:{}", c.page_id),
            title: c.title.clone(),
            author: c.artist.clone(),
            page: c.page_url.clone(),
            license: c.license.clone(),
            license_url: c.license_url.clone(),
        },
        download,
        commons: Some(c),
    })
}
// Keep the review list in upstream order. Compare all subsets of at most
// three bounded candidates, using estimated source coverage before visual
// metadata fit. Duration and dimensions are unverified until import; no
// assumption about subject content, license suitability or usable subclips.
fn recommended_ids(candidates: &[Candidate], width: u32, height: u32, duration: f64) -> Vec<String> {
    if candidates.is_empty() || width == 0 || height == 0 || !duration.is_finite() || duration <= 0. {
        return vec![];
    }
    let aspect = width as f64 / height as f64;
    let scores = candidates.iter().enumerate().map(|(i,c)| {
        let ratio = c.width as f64 / c.height as f64 / aspect;
        let fit = ratio.min(1. / ratio); // fraction of source retained by a cover crop
        let rank = 1. - i as f64 / candidates.len().saturating_sub(1).max(1) as f64;
        let quality = (c.width.min(c.height) as f64 / 720.).min(1.);
        0.70 * fit + 0.20 * rank + 0.10 * quality
    }).collect::<Vec<_>>();
    let mut best: Option<(bool, f64, f64, Vec<usize>)> = None;
    // Search is already capped to MAX_RESULTS, so at most 175 subsets.
    let mut consider = |indices: &[usize]| {
        let seconds = indices.iter().map(|&i| candidates[i].duration).sum::<f64>();
        let feasible = seconds + 1e-6 >= duration;
        let coverage = seconds.min(duration);
        // Duration-weighted visual preference avoids letting one very short
        // well-shaped clip mask a much longer visibly mismatched selection.
        let score = indices.iter().map(|&i| scores[i] * candidates[i].duration).sum::<f64>() / seconds;
        let better = best.as_ref().is_none_or(|(old_feasible,old_coverage,old_score,old_indices)| {
            feasible.cmp(old_feasible)
                .then(coverage.total_cmp(old_coverage))
                .then(score.total_cmp(old_score))
                // Equal quality/coverage: avoid an unnecessary download.
                .then(old_indices.len().cmp(&indices.len()))
                .then(old_indices.as_slice().cmp(indices))
                .is_gt()
        });
        if better { best=Some((feasible,coverage,score,indices.to_vec())); }
    };
    for i in 0..candidates.len() {
        consider(&[i]);
        for j in i+1..candidates.len() {
            consider(&[i,j]);
            for k in j+1..candidates.len() { consider(&[i,j,k]); }
        }
    }
    let mut indices=best.map(|(_,_,_,v)|v).unwrap_or_default();
    indices.sort_by(|&a,&b| scores[b].total_cmp(&scores[a]).then(a.cmp(&b)));
    indices.into_iter().map(|i|candidates[i].id.clone()).collect()
}
async fn request(
    client: &Client,
    key: &str,
    path: &str,
    query: &[(&str, &str)],
) -> Result<Value, String> {
    let r = client
        .get(format!("{API}/{path}"))
        .header("Authorization", key)
        .query(query)
        .send()
        .await
        .map_err(|_| "Pexels API unavailable")?;
    let b = sources::read_bounded(r, 1024 * 1024).await?;
    serde_json::from_slice(&b).map_err(|_| "Invalid Pexels metadata".into())
}
// A transport seam exists only in test builds; users cannot configure an
// alternate API host, inject local data, or bypass key requirements.
struct Transport {
    client: Client,
    key: String,
    #[cfg(test)]
    fixture: Option<(Value, std::collections::HashMap<String, Vec<u8>>)>,
}
impl Transport {
    async fn new(_manager: &Manager, provider: Provider) -> Result<Self, String> {
        #[cfg(test)]
        let fixture = _manager.fixture.lock().await.clone();
        #[cfg(test)]
        let key = if fixture.is_some() || provider == Provider::CommonsVideo {
            String::new()
        } else {
            key()?
        };
        #[cfg(not(test))]
        let key = if provider == Provider::CommonsVideo { String::new() } else { key()? };
        Ok(Self {
            client: sources::client()?,
            key,
            #[cfg(test)]
            fixture,
        })
    }
    async fn metadata(&self, path: &str, query: &[(&str, &str)]) -> Result<Value, String> {
        #[cfg(test)]
        if let Some((data, _)) = &self.fixture {
            if path == "search" {
                return Ok(data.clone());
            }
            let id = path
                .strip_prefix("videos/")
                .and_then(|x| x.parse::<u64>().ok())
                .ok_or("Invalid fixture path")?;
            return data["videos"]
                .as_array()
                .and_then(|items| items.iter().find(|v| v["id"].as_u64() == Some(id)))
                .cloned()
                .ok_or_else(|| "Unknown fixture ID".into());
        }
        request(&self.client, &self.key, path, query).await
    }
    async fn commons_metadata(&self, manager: &Manager, official_url: &str) -> Result<Vec<CommonsVideoCandidate>, String> {
        #[cfg(test)]
        if let Some((data, _)) = &self.fixture {
            return commons_video::parse_search_response(&data.to_string());
        }
        // Only the module's fixed official search/recheck endpoint is accepted.
        let u = sources::https_host(official_url, "commons.wikimedia.org")
            .filter(|u| u.path() == "/w/api.php").ok_or("Invalid Commons API endpoint")?;
        {
            let mut last=manager.commons_last_request.lock().await;
            if let Some(delay)=last.and_then(|t|Duration::from_secs(1).checked_sub(t.elapsed())){
                tokio::time::sleep(delay).await;
            }
            *last=Some(Instant::now());
        }
        let r = self.client.get(u).send().await.map_err(|_| "Commons video metadata unavailable")?;
        let b = sources::read_bounded(r, 1024 * 1024).await?;
        let body = std::str::from_utf8(&b).map_err(|_| "Invalid Commons metadata encoding")?;
        commons_video::parse_search_response(body)
    }
    async fn bytes(&self, c: &Candidate) -> Result<Vec<u8>, String> {
        #[cfg(test)]
        if let Some((_, data)) = &self.fixture {
            let b = data
                .get(&c.source.source_id)
                .ok_or("Unknown fixture bytes")?;
            if b.len() > MAX_BYTES {
                return Err("Visual source exceeds size limit".into());
            }
            return Ok(b.clone());
        }
        let r = self
            .client
            .get(c.download.clone())
            .send()
            .await
            .map_err(|_| "Stock clip unavailable")?;
        if c.commons.is_some() && (r.status() != reqwest::StatusCode::OK
            || r.headers().contains_key(reqwest::header::CONTENT_RANGE)) {
            return Err("Commons original requires a complete HTTP 200 response".into());
        }
        if r.headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|x| x.to_str().ok())
            .and_then(|x| x.split(';').next())
            != Some(if c.commons.is_some() { "video/webm" } else { "video/mp4" })
        {
            return Err("Unexpected stock file type".into());
        }
        sources::read_bounded(r, c.commons.as_ref().map_or(MAX_BYTES, |m| m.size as usize)).await
    }
}
pub async fn search(
    State(a): State<App>,
    headers: HeaderMap,
    Json(req): Json<SearchRequest>,
) -> Api<Value> {
    let _permit = a
        .sources
        .permit
        .try_acquire()
        .map_err(|_| conflict("Another web source request is running"))?;
    let query = sources::valid_query(&req.query).map_err(err)?;
    if req.target_duration.is_some_and(|n| !n.is_finite() || !(5. ..=60.).contains(&n)) {
        return Err(err("Choose a target duration between 5 and 60 seconds"));
    }
    {
        let i = a.inner.lock().await;
        sources::exact_context(&i, &headers, &req.project_id, req.revision)?;
        sources::web_idle(&a, &i)?;
    }
    *a.stock_video.search.lock().await = None;
    let transport = Transport::new(&a.stock_video, req.provider).await.map_err(err)?;
    let candidates: Vec<Candidate> = match req.provider {
        Provider::Pexels => {
            let v = transport.metadata("search", &[("query", &query), ("per_page", "15"), ("size", "small")]).await.map_err(err)?;
            v["videos"].as_array().ok_or_else(||err("Invalid stock search response"))?.iter().filter_map(parse).collect()
        }
        Provider::CommonsVideo => {
            let url = commons_video::search_url(&query).map_err(err)?;
            transport.commons_metadata(&a.stock_video,&url).await.map_err(err)?.into_iter().filter_map(commons_candidate).collect()
        }
    };
    let mut seen = HashSet::new();
    let i = a.inner.lock().await;
    sources::exact_context(&i, &headers, &req.project_id, req.revision)?;
    sources::web_idle(&a, &i)?;
    let results: Vec<_> = candidates.into_iter()
        .filter(|x| {
            seen.insert(x.source.source_id.clone())
                && !i.p.assets.iter().any(|y| {
                    y.source
                        .as_ref()
                        .is_some_and(|s| s.source_id == x.source.source_id)
                })
        })
        .take(MAX_RESULTS)
        .collect();
    let id = Uuid::new_v4().simple().to_string();
    let target=req.target_duration.unwrap_or(i.p.duration.clamp(5.,60.));
    // The ordinary source-generated montage resets to the portrait preset.
    // Do not rank against a prior landscape timeline that will be replaced.
    let recommended_ids=recommended_ids(&results,1080,1920,target);
    let result = json!({"search_id":id,"candidates":results,"recommended_ids":recommended_ids,"discovery":req.provider.label()});
    *a.stock_video.search.lock().await = Some(Search {
        provider: req.provider,
        id,
        project_id: req.project_id,
        revision: req.revision,
        created: Instant::now(),
        results,
    });
    Ok(Json(result))
}
fn signature(b: &[u8]) -> bool {
    b.len() >= 12 && &b[4..8] == b"ftyp"
}
// WebM is an EBML profile, not arbitrary Matroska. Read only a bounded
// finite header and require exactly one explicit WebM document type.
fn webm_header(b: &[u8]) -> bool {
    fn vint(b:&[u8], p:&mut usize, keep_marker:bool)->Option<u64>{
        let first=*b.get(*p)?;
        if first==0 {return None}
        let n=first.leading_zeros() as usize+1;
        if n>8 || (keep_marker && n>4) {return None}
        let data=b.get(*p..p.checked_add(n)?)?;
        *p+=n;
        let mut val=if keep_marker{u64::from(first)}else{u64::from(first & ((0xffu16 >> n) as u8))};
        for &x in &data[1..]{val=(val<<8)|u64::from(x);}
        if !keep_marker && val==(1u64<<(7*n))-1 {return None}
        Some(val)
    }
    let mut p=0usize;
    if vint(b,&mut p,true)!=Some(0x1a45dfa3){return false}
    let Some(len)=vint(b,&mut p,false).and_then(|n|usize::try_from(n).ok())else{return false};
    let Some(end)=p.checked_add(len).filter(|n|*n<=b.len()&&*n<=4096)else{return false};
    let header=&b[..end];let mut webm=false;
    while p<end{
        let Some(id)=vint(header,&mut p,true)else{return false};
        let Some(len)=vint(header,&mut p,false).and_then(|n|usize::try_from(n).ok())else{return false};
        let Some(next)=p.checked_add(len).filter(|n|*n<=end)else{return false};
        if id==0x4282 {
            if webm||&header[p..next]!=b"webm"{return false}
            webm=true;
        }
        p=next;
    }
    webm
}
async fn verify_webm_frames(path:&Path,before:&std::fs::Metadata,c:&Candidate,duration:f64)->Result<(),String>{
    let file=crate::native_original::open_pinned_file(path,before)?;
    let mut child=Command::new("ffprobe").args(["-v","error","-protocol_whitelist","fd","-f","matroska",
        "-max_streams","2","-threads","1","-max_pixels","2100000","-show_frames","-show_entries",
        "frame=media_type,best_effort_timestamp_time,width,height,pix_fmt","-of","json","-fd","0","fd:"])
        .stdin(Stdio::from(file)).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true)
        .spawn().map_err(|_|"FFprobe unavailable")?;
    let mut out=Vec::new();
    let stdout=child.stdout.take().ok_or("Missing frame probe")?;
    let completed=timeout(Duration::from_secs(18),async {
        stdout.take(512*1024+1).read_to_end(&mut out).await.map_err(|_|"Frame probe failed")?;
        if out.len()>512*1024{return Err("Frame probe exceeded limit")}
        if !child.wait().await.map_err(|_|"Frame probe failed")?.success(){return Err("Frame probe failed")}
        Ok::<_,&str>(())
    }).await;
    match completed{
        Ok(Ok(()))=>{},
        _=>{let _=child.start_kill();let _=timeout(Duration::from_secs(2),child.wait()).await;return Err("WebM frame probe failed or exceeded bound".into())}
    }
    let v:Value=serde_json::from_slice(&out).map_err(|_|"Invalid frame probe")?;
    let frames=v["frames"].as_array().filter(|a|!a.is_empty()&&a.len()<=1810).ok_or("Invalid WebM frame count")?;
    let mut prev:Option<f64>=None;
    for f in frames{
        let t=f["best_effort_timestamp_time"].as_str().and_then(|s|s.parse::<f64>().ok()).filter(|n|n.is_finite()&&*n>=0.&&*n<=duration+0.1).ok_or("Invalid WebM timestamp")?;
        if prev.is_none()&&t>0.001||prev.is_some_and(|n|n>=t)||f["media_type"]!="video"
            ||f["width"].as_u64()!=Some(c.width)||f["height"].as_u64()!=Some(c.height)||f["pix_fmt"]!="yuv420p"{
            return Err("Unsupported frame geometry or timing".into());
        }
        prev=Some(t);
    }
    if prev.is_none_or(|t| t<duration-1.0){return Err("Incomplete WebM frame timing".into())}
    Ok(())
}
// Decode the exact verified original. Demuxer and codec are provider-fixed.
// All non-video tracks, external protocols, extreme dimensions/fps and corrupt
// streams are rejected. MOV-specific options never reach the WebM demuxer.
async fn validate(path: &Path, c: &Candidate) -> Result<f64, String> {
    let commons = c.commons.is_some();
    let before=std::fs::symlink_metadata(path).map_err(|_|"Missing staged stock video")?;
    if !before.is_file() || before.file_type().is_symlink() || before.len()==0 || before.len()>MAX_BYTES as u64 {
        return Err("Invalid staged stock video".into());
    }
    let protocol = if commons { "fd" } else { "file,pipe" };
    let demux = if commons { "matroska" } else { "mov" };
    let codec = if commons { "vp8" } else { "h264" };
    let mut cmd = Command::new("ffprobe");
    cmd.args(["-v","error","-protocol_whitelist",protocol,"-f",demux]);
    if !commons { cmd.args(["-enable_drefs","0","-use_absolute_path","0"]); }
    cmd.args(["-max_streams","2","-show_entries","stream=codec_type,codec_name,width,height,avg_frame_rate,duration,pix_fmt,sample_aspect_ratio,field_order,start_time:stream_side_data:stream_disposition=attached_pic:format=duration,nb_streams","-of","json"])
        .stderr(Stdio::null()).kill_on_drop(true);
    if commons {
        cmd.args(["-fd","0","fd:"]).stdin(Stdio::from(crate::native_original::open_pinned_file(path,&before)?));
    } else { cmd.arg(path); }
    let o = timeout(Duration::from_secs(5), cmd.output())
        .await
        .map_err(|_| "Stock video probe timed out")?
        .map_err(|_| "FFprobe unavailable")?;
    if !o.status.success() || o.stdout.len() > 8192 {
        return Err("Invalid stock video container".into());
    }
    let v: Value = serde_json::from_slice(&o.stdout).map_err(|_| "Invalid video probe")?;
    let s = v["streams"]
        .as_array()
        .filter(|a| a.len() == 1)
        .and_then(|a| a.first())
        .ok_or("Stock video must have exactly one stream and no audio")?;
    let rate = s["avg_frame_rate"]
        .as_str()
        .and_then(|r| r.split_once('/'))
        .and_then(|(n, d)| Some(n.parse::<f64>().ok()? / d.parse::<f64>().ok()?))
        .ok_or("Missing frame rate")?;
    if v["format"]["nb_streams"].as_u64() != Some(1)
        || s["codec_type"] != "video"
        || s["codec_name"] != codec
        || s["width"].as_u64() != Some(c.width)
        || s["height"].as_u64() != Some(c.height)
        || s["disposition"]["attached_pic"] != 0
        || !rate.is_finite()
        || !(1. ..=60.).contains(&rate)
    {
        return Err("Stock video codec, dimensions or frame rate unsupported".into());
    }
    let duration = v["format"]["duration"]
        .as_str()
        .and_then(|d| d.parse::<f64>().ok())
        .filter(|n| {
            n.is_finite() && (0.5..=MAX_DURATION + 0.1).contains(n)
                && (n - c.duration).abs() <= if commons { 0.2 } else { 1. }
        })
        .ok_or("Stock duration differs from metadata")?;
    if commons {
        if s["pix_fmt"]!="yuv420p" || s["sample_aspect_ratio"]!="1:1"
            || s["field_order"].as_str().is_some_and(|x|x!="progressive"&&x!="unknown")
            || s["side_data_list"].as_array().is_some_and(|x|!x.is_empty()) {
            return Err("Unsupported original WebM geometry".into());
        }
        verify_webm_frames(path,&before,c,duration).await?;
    }
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v","error","-nostdin","-xerror","-protocol_whitelist",protocol,"-f",demux]);
    if !commons { cmd.args(["-enable_drefs","0","-use_absolute_path","0"]); }
    cmd.args(["-max_streams","2","-threads","1","-max_pixels",if commons {"2100000"}else{"1638400"}]);
    if commons {
        cmd.args(["-fd","0","-i","fd:"]).stdin(Stdio::from(crate::native_original::open_pinned_file(path,&before)?));
    } else { cmd.arg("-i").arg(path); }
    cmd.args(["-map", "0:v:0", "-an", "-f", "null", "-"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let s = timeout(Duration::from_secs(18), cmd.status())
        .await
        .map_err(|_| "Stock video decoding timed out")?
        .map_err(|_| "FFmpeg unavailable")?;
    if !s.success() {
        return Err("Stock video is corrupt or unsupported".into());
    }
    let after=std::fs::symlink_metadata(path).map_err(|_|"Staged video disappeared")?;
    if !crate::native_original::same_identity(&before,&after){return Err("Staged stock video changed during validation".into())}
    Ok(duration)
}
pub async fn import(
    State(a): State<App>,
    headers: HeaderMap,
    Json(req): Json<ImportRequest>,
) -> Api<Value> {
    let _permit = a
        .sources
        .permit
        .try_acquire()
        .map_err(|_| conflict("Another web source request is running"))?;
    let (provider, chosen) = {
        let mut cache = a.stock_video.search.lock().await;
        let s = cache
            .take()
            .ok_or_else(|| err("Search stock footage again"))?;
        if s.id != req.search_id
            || s.project_id != req.project_id
            || s.revision != req.revision
            || s.created.elapsed() > Duration::from_secs(600)
            || req.ids.is_empty()
            || req.ids.len() > 3
        {
            return Err(err(
                "Stock search expired or invalid selection; search again",
            ));
        }
        let mut seen = HashSet::new();
        let chosen = req.ids
            .iter()
            .map(|id| {
                if seen.insert(id) {
                    s.results
                        .iter()
                        .find(|x| &x.id == id)
                        .cloned()
                        .ok_or_else(|| err("Unknown stock candidate"))
                } else {
                    Err(err("Duplicate stock candidate"))
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        (s.provider, chosen)
    };
    let _guard = {
        let i = a.inner.lock().await;
        sources::exact_context(&i, &headers, &req.project_id, req.revision)?;
        sources::web_idle(&a, &i)?;
        if i.p
            .assets
            .iter()
            .filter(|x| x.source.is_some() || x.efhub_capture.is_some())
            .count()
            + chosen.len()
            > sources::MAX_WEB_ASSETS
            || i.p
                .assets
                .iter()
                .filter(|x| ["image", "video"].contains(&x.kind.as_str()))
                .count()
                + chosen.len()
                > 30
        {
            return Err(err("Project visual budget reached"));
        }
        if chosen.iter().any(|x| {
            i.p.assets.iter().any(|y| {
                y.source
                    .as_ref()
                    .is_some_and(|s| s.source_id == x.source.source_id)
            })
        }) {
            return Err(err("Stock clip already imported"));
        }
        if sources::web_disk(&a.root)
            .map_err(err)?
            .saturating_add((MAX_BYTES * chosen.len()) as u64)
            > sources::MAX_WEB_DISK
        {
            return Err(err("Web-source workspace storage limit reached"));
        }
        a.uploads.fetch_add(1, Ordering::SeqCst);
        UploadGuard(a.uploads.clone())
    };
    let transport = Transport::new(&a.stock_video, provider).await.map_err(err)?;
    let mut assets = Vec::new();
    let mut staged = Staged::new();
    // Recheck all selected metadata before requesting any original media.
    let refreshed_commons = if provider == Provider::CommonsVideo {
        let ids = chosen.iter().map(|c|c.commons.as_ref().map(|v|v.page_id)
            .ok_or_else(||err("Missing verified Commons record"))).collect::<Result<Vec<_>,_>>()?;
        let url = commons_video::recheck_urls(&ids).map_err(err)?;
        let found = transport.commons_metadata(&a.stock_video,&url).await.map_err(err)?;
        if found.len() != ids.len() || ids.iter().any(|id|found.iter().filter(|c|c.page_id==*id).count()!=1) {
            return Err(err("Commons metadata unavailable or ambiguous; search again"));
        }
        found
    } else { vec![] };
    for c in &chosen {
        let mut newer = match provider {
            Provider::Pexels => {
                let stock_id = c.source.source_id.strip_prefix("pexels:").ok_or_else(||err("Invalid stock ID"))?;
                let v = transport.metadata(&format!("videos/{stock_id}"),&[]).await.map_err(err)?;
                parse(&v)
            }
            Provider::CommonsVideo => {
                let original = c.commons.as_ref().ok_or_else(||err("Missing verified Commons record"))?;
                refreshed_commons.iter().find(|v|v.page_id==original.page_id).cloned().and_then(commons_candidate)
            }
        }.ok_or_else(||err("Stock source unavailable; search again"))?;
        newer.id = c.id.clone();
        if &newer != c {
            return Err(err("Stock source metadata changed; search again"));
        }
    }
    // No media request has happened above.
    for c in chosen {
        let bytes = transport.bytes(&c).await.map_err(err)?;
        let ext = if let Some(original) = &c.commons {
            if bytes.len() != original.size as usize || !webm_header(&bytes)
                || !sources::sha_matches(&bytes,&original.sha1) {
                return Err(err("Original Commons video differs from verified metadata"));
            }
            "webm"
        } else {
            if bytes.len() > MAX_BYTES || !signature(&bytes) { return Err(err("Not an MP4 container")); }
            "mp4"
        };
        let id = Uuid::new_v4().simple().to_string();
        let filename = format!("{id}.{ext}");
        let path = a.root.join("media").join(&filename);
        staged
            .create(
                a.root.join("media").join(format!("{id}.web")),
                bytes.len().to_string().as_bytes(),
            )
            .await
            .map_err(err)?;
        staged.create(path.clone(), &bytes).await.map_err(err)?;
        let duration = validate(&path, &c).await.map_err(err)?;
        assets.push(Asset {
            id,
            name: c.source.title.clone(),
            kind: "video".into(),
            url: format!("/media/{filename}"),
            duration,
            source: Some(c.source),
            voiceover: None,
            efhub_capture: None,
        });
    }
    let mut i = a.inner.lock().await;
    sources::exact_context(&i, &headers, &req.project_id, req.revision)?;
    if busy(&i) || a.proxies.is_busy() || a.visual_inspector.is_busy() {
        return Err(conflict("Project became busy; stock footage not added"));
    }
    let mut next = i.p.clone();
    next.assets.extend(assets.iter().cloned());
    next.validate().map_err(err)?;
    next.revision = next
        .revision
        .checked_add(1)
        .ok_or_else(|| err("Revision limit reached"))?;
    let mut history = i.history.clone();
    history.push(i.p.clone());
    crate::projects::bound(&mut history);
    save_current(&a.root, &i, &next, &history, &[]).map_err(err)?;
    i.history = history;
    i.redo.clear();
    i.p = next;
    staged.keep = true;
    event(
        &mut i,
        "Assets",
        "committed",
        &format!(
            "Imported {} verified silent stock clips from {}",
            assets.len(), provider.label()
        ),
        None,
    );
    Ok(Json(json!({"assets":assets,"revision":i.p.revision})))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(link: &str) -> Value {
        json!({"id":123,"duration":2,"url":"https://www.pexels.com/video/water-123/","user":{"name":"Fixture author"},"video_files":[{"file_type":"video/mp4","width":320,"height":180,"link":link}]})
    }
    const LINK: &str = "https://videos.pexels.com/video-files/123/123_320_180.mp4";
    #[test]
    fn strict_metadata() {
        let c = parse(&fixture(LINK)).unwrap();
        assert_eq!(c.source.source_id, "pexels:123");
        assert!(!serde_json::to_string(&c).unwrap().contains(LINK));
        for url in [
            "http://videos.pexels.com/video-files/123/a.mp4",
            "https://videos.pexels.com.evil.test/video-files/123/a.mp4",
            "https://videos.pexels.com@evil.test/video-files/a.mp4",
            "https://player.vimeo.com/video-files/a.mp4",
            "https://videos.pexels.com/video-files/a.m3u8",
            "https://videos.pexels.com/elsewhere/a.mp4",
        ] {
            assert!(parse(&fixture(url)).is_none(), "{url}")
        }
        let mut f = fixture(LINK);
        f["duration"] = json!(600);
        assert!(parse(&f).is_none());
    }
    #[test]
    fn recommendations_prioritize_coverage_then_aspect_and_return_only_real_ids() {
        let c=|id:&str,w:u64,h:u64,d:f64| {
            let mut candidate=parse(&fixture(LINK)).unwrap();
            candidate.id=id.into();candidate.width=w;candidate.height=h;candidate.duration=d;candidate
        };
        let candidates=vec![
            c("wide1",1280,720,15.),c("wide2",1280,720,15.),
            c("tall1",720,1280,12.),c("tall2",720,1280,12.),c("tall3",720,1280,12.),
        ];
        assert_eq!(recommended_ids(&candidates,1080,1920,30.),vec!["tall1","tall2","tall3"]);
        assert_eq!(recommended_ids(&candidates,1920,1080,30.),vec!["wide1","wide2"]);
        // When portrait-only cannot cover the target, a feasible mixed
        // selection wins; if no set can cover, maximize available seconds.
        let mixed=candidates[..4].to_vec();
        let ids=recommended_ids(&mixed,1080,1920,40.);
        assert_eq!(ids.len(),3);assert!(ids.contains(&"wide1".into()));assert!(ids.contains(&"wide2".into()));
        assert_eq!(recommended_ids(&mixed,1080,1920,60.),ids);
        assert_eq!(recommended_ids(&[],1080,1920,30.),Vec::<String>::new());
        assert_eq!(candidates.iter().map(|x|x.id.as_str()).collect::<Vec<_>>(),vec!["wide1","wide2","tall1","tall2","tall3"]);
    }
    #[tokio::test]
    async fn rejects_audio_and_corrupt_and_accepts_silent_video() {
        let dir = std::env::temp_dir().join(format!("eg-stock-test-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let candidate = parse(&fixture(LINK)).unwrap();
        for audio in [false, true] {
            let p = dir.join(if audio { "audio.mp4" } else { "silent.mp4" });
            let mut cmd = Command::new("ffmpeg");
            cmd.args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=320x180:r=24:d=2",
            ]);
            if audio {
                cmd.args([
                    "-f",
                    "lavfi",
                    "-i",
                    "anullsrc=r=48000:cl=mono",
                    "-shortest",
                    "-c:a",
                    "aac",
                ]);
            }
            assert!(
                cmd.args(["-c:v", "libx264", "-threads", "1", "-pix_fmt", "yuv420p"])
                    .arg(&p)
                    .status()
                    .await
                    .unwrap()
                    .success()
            );
            assert_eq!(validate(&p, &candidate).await.is_ok(), !audio);
        }
        let bad = dir.join("bad.mp4");
        std::fs::write(&bad, b"bad").unwrap();
        assert!(validate(&bad, &candidate).await.is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[tokio::test]
    async fn handler_import_from_mock_stock_metadata_and_silent_bytes() {
        use std::{
            collections::HashMap,
            fs,
            sync::{
                Arc,
                atomic::{AtomicBool, AtomicUsize},
            },
        };
        let root = std::env::temp_dir().join(format!("eg-stock-handler-{}", Uuid::new_v4()));
        fs::create_dir_all(root.join("media")).unwrap();
        let mut fixtures = Vec::new();
        for audio in [false, true] {
            let path = root.join(if audio { "audio.mp4" } else { "silent.mp4" });
            let mut cmd = Command::new("ffmpeg");
            cmd.args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=320x180:r=24:d=2",
            ]);
            if audio {
                cmd.args([
                    "-f",
                    "lavfi",
                    "-i",
                    "anullsrc=r=48000:cl=mono",
                    "-shortest",
                    "-c:a",
                    "aac",
                ]);
            }
            assert!(
                cmd.args(["-c:v", "libx264", "-threads", "1", "-pix_fmt", "yuv420p"])
                    .arg(&path)
                    .status()
                    .await
                    .unwrap()
                    .success()
            );
            fixtures.push(fs::read(path).unwrap());
        }
        let (active, saved) = crate::projects::open(&root).unwrap();
        let revision = saved.project.revision;
        let manager = Arc::new(Manager::new());
        let a = App {
            inner: Arc::new(Mutex::new(crate::Inner {
                p: saved.project,
                active_id: active.clone(),
                label: saved.label,
                events: vec![],
                seq: 0,
                history: saved.history,
                redo: saved.redo,
                running: false,
                exports: HashMap::new(),
            })),
            root: Arc::new(root.clone()),
            token: Arc::new("fixture".into()),
            cancel: Arc::new(AtomicBool::new(false)),
            uploads: Arc::new(AtomicUsize::new(0)),
            proxies: Arc::new(crate::proxy::Manager::new(&root)),
            visual_inspector: Arc::new(crate::visual::Inspector::new()),
            sources: Arc::new(sources::Manager::new()),
            stock_video: manager.clone(),
            voiceover: Arc::new(crate::voiceover::Manager::new()),
            topic_research:Arc::new(crate::topic_research::Manager::new()),
        };
        let f = json!({"videos":[fixture(LINK)]});
        // Audio track and oversize each fail before durable project mutation.
        for (bytes, ok) in [
            (fixtures[1].clone(), false),
            (vec![0; MAX_BYTES + 1], false),
            (fixtures[0].clone(), true),
        ] {
            *manager.fixture.lock().await =
                Some((f.clone(), HashMap::from([("pexels:123".into(), bytes)])));
            let Json(result) = search(
                State(a.clone()),
                HeaderMap::new(),
                Json(SearchRequest {
                    query: "public synthetic fixture".into(),
                    provider: Provider::Pexels,
                    project_id: active.clone(),
                    revision,
                    target_duration: Some(30.),
                }),
            )
            .await
            .unwrap();
            assert_eq!(result["candidates"].as_array().unwrap().len(), 1);
            assert_eq!(result["recommended_ids"],json!([result["candidates"][0]["id"]]));

            assert!(!result.to_string().contains(LINK));
            let req = ImportRequest {
                project_id: active.clone(),
                revision,
                search_id: result["search_id"].as_str().unwrap().into(),
                ids: vec![result["candidates"][0]["id"].as_str().unwrap().into()],
            };
            let result = import(State(a.clone()), HeaderMap::new(), Json(req)).await;
            assert_eq!(
                result.is_ok(),
                ok,
                "stock import success mismatch: {result:?}"
            );
            assert_eq!(a.uploads.load(Ordering::SeqCst), 0);
            let saved = crate::projects::load(&root, &active).unwrap();
            if !ok {
                assert_eq!(saved.project.revision, revision);
                assert!(saved.project.assets.is_empty());
                assert_eq!(fs::read_dir(root.join("media")).unwrap().count(), 0);
                continue;
            }
            assert_eq!(saved.project.revision, revision + 1);
            assert_eq!(saved.history.len(), 1);
            let asset = &saved.project.assets[0];
            assert_eq!(asset.source.as_ref().unwrap().license, "Pexels License");
            assert_eq!(
                asset.source.as_ref().unwrap().author,
                "Fixture author on Pexels"
            );
            assert_eq!(asset.kind, "video");
            assert!((asset.duration - 2.).abs() < 0.05);
            assert_eq!(
                fs::read(root.join(asset.url.strip_prefix('/').unwrap())).unwrap(),
                fixtures[0]
            );
            assert_eq!(sources::web_disk(&root).unwrap(), fixtures[0].len() as u64);
            let mut p = saved.project.clone();
            let mut clip = crate::model::Clip::new("Media", 0., 1., "");
            clip.asset_id = asset.id.clone();
            p.clips.push(clip);
            let credit = sources::credits(&p).unwrap();
            assert!(credit.contains("Fixture author on Pexels"));
            assert!(credit.contains("https://www.pexels.com/license/"));
            let stop=AtomicBool::new(false);
            assert_eq!(crate::footage::scoped_video_window(&root,asset,30,30,"keep original opening",&stop).await.unwrap(),crate::footage::ScopedWindow::Original);
            assert!(crate::footage::scoped_video_window(&root,asset,90,30,"keep original opening",&stop).await.is_err());
            // Native generation receives the actual imported, fully decoded
            // silent fixture. It may shorten a requested 15s, never fabricate
            // a visual tail or duplicate the two-second source.
            let g:crate::Generate=serde_json::from_value(json!({
                "brief":"public synthetic stock fixture","provider":"local","duration":15,
                "visual_asset_ids":[asset.id.clone()],"audio_roles":{}
            })).unwrap();
            crate::run_workers(&a,g,&[]).await.unwrap();
            let saved=crate::projects::load(&root,&active).unwrap().project;
            assert!((saved.duration-2.).abs()<1./saved.fps as f64+1e-6);
            let media=saved.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
            let scenes=saved.clips.iter().filter(|c|c.track=="Scenes").collect::<Vec<_>>();
            assert_eq!(media.len(),1);assert_eq!(scenes.len(),1);
            assert_eq!(media[0].asset_id,asset.id);assert_eq!(media[0].source_in,0.);
            assert_eq!(media[0].duration,saved.duration);assert_eq!(scenes[0].duration,saved.duration);
            assert_eq!(media[0].effects.fit,"contain");assert!(media[0].effects.ambient);
            assert!(!saved.clips.iter().any(|c|matches!(c.track.as_str(),"Voice"|"Music"|"SFX"|"Captions")));
        }
        drop(a);
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
#[path = "stock_video_commons_tests.rs"]
mod commons_import_tests;
