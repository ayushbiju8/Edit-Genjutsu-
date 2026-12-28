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
    // Explicit manual lookup of known public Commons catalog IDs. The
    // topic is local in this mode; it is never sent alongside the IDs.
    #[serde(default)]
    commons_page_ids: Option<Vec<u64>>,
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
// Recommendations are metadata-only: no visual/content recognition, media
// downloads or presumed action. Keep the review list in upstream order.
const RECOMMENDED_MIN_SECONDS:f64=1.5;
const RECOMMENDED_MIN_SHORT_SIDE:u64=240;
const RECOMMENDED_QUALITY_LOSS:f64=0.12;
const RECOMMENDED_MAX_INDIVIDUAL_LOSS:f64=0.35;

fn stock_word(raw:&str)->String {
    let mut w=raw.to_lowercase();
    // Narrow English plural normalization only; no translation, synonym or
    // action inference from file names.
    if w.is_ascii()&&w.len()>4&&w.ends_with('s')&&!w.ends_with("ss")&&!w.ends_with("us")&&!w.ends_with("is"){w.pop();}
    w
}
fn stock_title_terms(text:&str,query:Option<&HashSet<String>>)->HashSet<String>{
    const GLUE:&[&str]=&["a","an","the","and","or","of","in","on","at","to","for","from","with","by","is","it","this","that","de","la","le","der","die","das","und"];
    const FILE_WORDS:&[&str]=&["file","webm","mp4","video","clip","footage","stock","copy","version","edited","edit","crop","cropped","original","final","resized","resize","thumbnail","dsc","img","pxl","dcim","fhd","uhd","hd","4k","1080p","720p"];
    text.split(|c:char|!c.is_alphanumeric()).filter(|w|!w.is_empty()).map(stock_word).filter(|w|{
        if w.chars().count()<2||GLUE.contains(&w.as_str())||FILE_WORDS.contains(&w.as_str()){return false;}
        // Query-provided model numbers are useful literal metadata; unrelated
        // title serials/resolutions are not a distinct shot descriptor.
        if query.is_some_and(|q|q.contains(w)){return true;}
        if query.is_some()&&w.chars().all(|c|c.is_numeric()){return false;}
        !["dsc","img","pxl","dcim","copy","crop","edit"].iter().any(|p|w.strip_prefix(p).is_some_and(|x|!x.is_empty()&&x.chars().all(|c|c.is_ascii_digit())))
    }).collect()
}
fn stock_title_similarity(a:&HashSet<String>,b:&HashSet<String>,query:&HashSet<String>)->(f64,bool){
    if a.is_empty()||b.is_empty(){return(0.,false);}
    let common=a.intersection(b).count();
    let similarity=common as f64/a.union(b).count()as f64;
    // A filename serial, copy suffix or minor extra descriptor is not proof
    // of different visual footage. Avoid automatically selecting likely
    // duplicates, but leave every candidate available for manual review.
    let near=a==b||similarity>=0.85||(common>=3&&common==a.len().min(b.len())&&a.len().abs_diff(b.len())<=1&&a.intersection(b).any(|w|!query.contains(w)));
    (similarity,near)
}
fn estimated_spans(candidates:&[Candidate],indices:&[usize],target:f64)->Vec<f64>{
    // Metadata approximation of the native capacity-constrained allocation.
    // Each original may only contribute its available duration, once.
    let mut spans=vec![0.;indices.len()];let mut remain=target;
    for _ in 0..indices.len(){
        let active=spans.iter().zip(indices).filter(|(s,i)|**s+1e-9<candidates[**i].duration).count();
        if active==0||remain<=1e-9{break}
        let share=remain/active as f64;
        for (span,&i) in spans.iter_mut().zip(indices){
            let add=(candidates[i].duration-*span).max(0.).min(share).min(remain);
            *span+=add;remain-=add;
        }
    }
    spans
}
#[derive(Debug)]
struct Recommendation {
    feasible:bool, coverage:f64, score:f64, viable:bool, diversity:f64, indices:Vec<usize>,
}
fn recommended_ids(query:&str,candidates:&[Candidate],provider:Provider,width:u32,height:u32,duration:f64)->Vec<String>{
    if candidates.is_empty()||width==0||height==0||!duration.is_finite()||duration<=0.{return vec![];}
    let commons=provider==Provider::CommonsVideo;
    let q=stock_title_terms(query,None);
    let terms=candidates.iter().map(|c|if commons{stock_title_terms(&c.source.title,Some(&q))}else{HashSet::new()}).collect::<Vec<_>>();
    let matches=terms.iter().map(|t|t.intersection(&q).count()).collect::<Vec<_>>();
    let valid=|i:usize|{
        let c=&candidates[i];
        !c.id.is_empty()&&!c.source.source_id.is_empty()&&c.width>0&&c.height>0
            &&c.duration.is_finite()&&(1. ..=MAX_DURATION).contains(&c.duration)
            &&(!commons||c.commons.is_some())
    };
    let best_match=matches.iter().enumerate().filter(|(i,_)|valid(*i)).map(|(_,m)|*m).max().unwrap_or(0);
    let lexical=commons&&best_match>0;
    let aspect=width as f64/height as f64;
    let scores=candidates.iter().enumerate().map(|(i,c)|{
        if c.width==0||c.height==0{return 0.;}
        let ratio=c.width as f64/c.height as f64/aspect;
        let fit=ratio.min(1./ratio);
        let rank=1.-i as f64/candidates.len().saturating_sub(1).max(1)as f64;
        let quality=(c.width.min(c.height)as f64/720.).min(1.);
        0.70*fit+0.20*rank+0.10*quality
    }).collect::<Vec<_>>();
    let allowed=|i:usize|{
        valid(i)
            // When title evidence exists, do not fill the requested duration
            // with an explicitly unrelated title or an excessively weaker
            // match. Without such evidence, retain provider-order fallback.
            &&(!lexical||matches[i]>0&&matches[i].saturating_add(1)>=best_match)
    };
    let distinct=|i:usize,j:usize|{
        let a=&candidates[i];let b=&candidates[j];
        if a.id==b.id||a.source.source_id==b.source.source_id{return false;}
        if commons {
            if a.commons.as_ref().zip(b.commons.as_ref()).is_some_and(|(x,y)|x.sha1==y.sha1){return false;}
            if stock_title_similarity(&terms[i],&terms[j],&q).1{return false;}
        }
        true
    };
    let mut sets=Vec::<Recommendation>::new();
    let mut consider=|indices:&[usize]|{
        if !indices.iter().all(|&i|allowed(i)){return;}
        if indices.iter().enumerate().any(|(n,&i)|indices[..n].iter().any(|&j|!distinct(i,j))){return;}
        let seconds=indices.iter().map(|&i|candidates[i].duration).sum::<f64>();
        let coverage=seconds.min(duration);
        let spans=estimated_spans(candidates,indices,coverage);
        // Weight fit by the estimated *played* duration, not unused long
        // source tails. This is advisory; actual original lengths are
        // validated independently at import.
        let score=indices.iter().zip(&spans).map(|(&i,&span)|scores[i]*span).sum::<f64>()/coverage;
        let viable=spans.iter().all(|&span|span+1e-6>=RECOMMENDED_MIN_SECONDS);
        let mut pairs=0.;let mut diversity=0.;
        if lexical{
            for (n,&i) in indices.iter().enumerate(){
                for &j in &indices[..n]{
                    // Only compare known descriptive metadata. A title with
                    // no non-query descriptor carries no diversity credit.
                    let a=terms[i].difference(&q).cloned().collect::<HashSet<_>>();
                    let b=terms[j].difference(&q).cloned().collect::<HashSet<_>>();
                    if !a.is_empty()&&!b.is_empty(){
                        diversity+=1.-stock_title_similarity(&a,&b,&q).0;
                    }
                    pairs+=1.;
                }
            }
        }
        if pairs>0.{diversity/=pairs;}
        sets.push(Recommendation{feasible:seconds+1e-6>=duration,coverage,score,viable,diversity,indices:indices.to_vec()});
    };
    // Search is capped to MAX_RESULTS (at most 175 subsets of 1-3).
    for i in 0..candidates.len(){consider(&[i]);for j in i+1..candidates.len(){consider(&[i,j]);for k in j+1..candidates.len(){consider(&[i,j,k]);}}}
    let Some(baseline)=sets.iter().max_by(|a,b|a.feasible.cmp(&b.feasible).then(a.coverage.total_cmp(&b.coverage))
        // Prefer a usable minimum cadence over a sub-1.5s filler when
        // another subset supplies the same duration.
        .then(a.viable.cmp(&b.viable)).then(a.score.total_cmp(&b.score))
        .then(b.indices.len().cmp(&a.indices.len())).then(b.indices.cmp(&a.indices)))else{return vec![];};
    let reference_score=baseline.indices.iter().map(|&i|scores[i]).fold(0.,f64::max);
    // Do not trade away a feasible target for extra edits. Prefer more
    // distinct sources only when the same duration, a nontrivial beat per
    // source, minimum useful resolution and bounded visual-score loss fit.
    // Opaque Commons titles with zero lexical evidence keep the baseline;
    // upstream rank is not a fabricated related-shot/content claim.
    let preferred=sets.iter().filter(|s|{
        (!commons||lexical)&&s.indices.len()>baseline.indices.len()
            &&s.feasible==baseline.feasible&&(s.coverage-baseline.coverage).abs()<=1e-6
            &&s.viable&&s.score+RECOMMENDED_QUALITY_LOSS>=baseline.score
            &&s.indices.iter().all(|&i|candidates[i].width.min(candidates[i].height)>=RECOMMENDED_MIN_SHORT_SIDE
                &&scores[i]+RECOMMENDED_MAX_INDIVIDUAL_LOSS>=reference_score)
    }).max_by(|a,b|a.indices.len().cmp(&b.indices.len())
        .then((a.score+0.08*a.diversity).total_cmp(&(b.score+0.08*b.diversity)))
        .then(b.indices.cmp(&a.indices))).unwrap_or(baseline);
    let mut indices=preferred.indices.clone();
    indices.sort_by(|&a,&b|{
        let relation=if lexical{matches[b].cmp(&matches[a])}else{std::cmp::Ordering::Equal};
        relation.then(scores[b].total_cmp(&scores[a])).then(a.cmp(&b))
    });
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
    async fn commons_metadata(&self, manager: &Manager, official_url: &str, expected_ids: Option<&[u64]>) -> Result<Vec<CommonsVideoCandidate>, String> {
        // Only the module's fixed official search/recheck endpoint is accepted.
        let u = sources::https_host(official_url, "commons.wikimedia.org")
            .filter(|u| u.path() == "/w/api.php").ok_or("Invalid Commons API endpoint")?;
        #[cfg(test)]
        if let Some((data, _)) = &self.fixture {
            return exact_commons_metadata(&data.to_string(),expected_ids);
        }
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
        exact_commons_metadata(body,expected_ids)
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
// Parse through the strict shared metadata parser before comparing the raw
// page list. Exact lookup cannot silently discard an unexpected/ineligible
// page, even if the other requested pages were eligible.
fn exact_commons_metadata(body:&str,expected_ids:Option<&[u64]>)->Result<Vec<CommonsVideoCandidate>,String>{
    let found=commons_video::parse_search_response(body)?;
    let Some(ids)=expected_ids else{return Ok(found)};
    let raw:Value=serde_json::from_str(body).map_err(|_|"Malformed Commons metadata response")?;
    let pages=raw["query"]["pages"].as_array().ok_or("Malformed Commons metadata response")?;
    if pages.len()!=ids.len()||found.len()!=ids.len()
        ||ids.iter().any(|id|pages.iter().filter(|page|page["pageid"].as_u64()==Some(*id)).count()!=1)
        ||ids.iter().any(|id|found.iter().filter(|c|c.page_id==*id).count()!=1){
        return Err("Commons metadata unavailable or ambiguous; review the exact page IDs again".into());
    }
    // Commons may return pages in a different order. Preserve the exact
    // public catalog sequence deliberately entered by the user.
    ids.iter().map(|id|found.iter().find(|c|c.page_id==*id).cloned().ok_or("Missing Commons page metadata".into())).collect()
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
    {
        let i = a.inner.lock().await;
        sources::exact_context(&i, &headers, &req.project_id, req.revision)?;
        sources::web_idle(&a, &i)?;
    }
    *a.stock_video.search.lock().await = None;
    let query = sources::valid_query(&req.query).map_err(err)?;
    if req.target_duration.is_some_and(|n| !n.is_finite() || !(5. ..=60.).contains(&n)) {
        return Err(err("Choose a target duration between 5 and 60 seconds"));
    }
    let lookup_url=match req.commons_page_ids.as_deref(){
        Some(ids) if req.provider==Provider::CommonsVideo=>Some(commons_video::recheck_urls(ids).map_err(err)?),
        Some(_)=>return Err(err("Known Commons page IDs require the Commons video provider")),
        None=>None,
    };
    let transport = Transport::new(&a.stock_video, req.provider).await.map_err(err)?;
    let candidates: Vec<Candidate> = match req.provider {
        Provider::Pexels => {
            let v = transport.metadata("search", &[("query", &query), ("per_page", "15"), ("size", "small")]).await.map_err(err)?;
            v["videos"].as_array().ok_or_else(||err("Invalid stock search response"))?.iter().filter_map(parse).collect()
        }
        Provider::CommonsVideo => {
            let url = match lookup_url.as_ref(){Some(url)=>url.clone(),None=>commons_video::search_url(&query).map_err(err)?};
            transport.commons_metadata(&a.stock_video,&url,req.commons_page_ids.as_deref()).await.map_err(err)?.into_iter().filter_map(commons_candidate).collect()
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
    if req.commons_page_ids.as_ref().is_some_and(|ids|results.len()!=ids.len()){
        return Err(err("One or more requested Commons originals is ineligible or already imported"));
    }
    let id = Uuid::new_v4().simple().to_string();
    let target=req.target_duration.unwrap_or(i.p.duration.clamp(5.,60.));
    // The ordinary source-generated montage resets to the portrait preset.
    // Do not rank against a prior landscape timeline that will be replaced.
    let recommendations=if req.commons_page_ids.is_some(){
        // Manual catalog choices were explicitly supplied; do not claim
        // automated discovery or reorder the reviewed source sequence.
        results.iter().map(|c|c.id.clone()).collect::<Vec<_>>()
    }else{recommended_ids(&query,&results,req.provider,1080,1920,target)};
    let discovery=if req.commons_page_ids.is_some(){"Wikimedia Commons manual catalog lookup"}else{req.provider.label()};
    let result = json!({"search_id":id,"candidates":results,"recommended_ids":recommendations,"discovery":discovery});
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
        let found = transport.commons_metadata(&a.stock_video,&url,Some(&ids)).await.map_err(err)?;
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
            candidate.id=id.into();candidate.source.source_id=format!("pexels:{id}");candidate.width=w;candidate.height=h;candidate.duration=d;candidate
        };
        let candidates=vec![
            c("wide1",1280,720,15.),c("wide2",1280,720,15.),
            c("tall1",720,1280,12.),c("tall2",720,1280,12.),c("tall3",720,1280,12.),
        ];
        assert_eq!(recommended_ids("fixture",&candidates,Provider::Pexels,1080,1920,30.),vec!["tall1","tall2","tall3"]);
        assert_eq!(recommended_ids("fixture",&candidates,Provider::Pexels,1920,1080,30.),vec!["wide1","wide2"]);
        // When portrait-only cannot cover the target, a feasible mixed
        // selection wins; if no set can cover, maximize available seconds.
        let mixed=candidates[..4].to_vec();
        let ids=recommended_ids("fixture",&mixed,Provider::Pexels,1080,1920,40.);
        assert_eq!(ids.len(),3);assert!(ids.contains(&"wide1".into()));assert!(ids.contains(&"wide2".into()));
        assert_eq!(recommended_ids("fixture",&mixed,Provider::Pexels,1080,1920,60.),ids);
        assert_eq!(recommended_ids("fixture",&[],Provider::Pexels,1080,1920,30.),Vec::<String>::new());
        assert_eq!(candidates.iter().map(|x|x.id.as_str()).collect::<Vec<_>>(),vec!["wide1","wide2","tall1","tall2","tall3"]);
    }
    fn recommendation_commons(id:u64,title:&str,w:u32,h:u32,d:f64)->Candidate{
        let mut c=commons_candidate(CommonsVideoCandidate{
            title:title.into(),page_id:id,original_url:format!("https://upload.wikimedia.org/wikipedia/commons/a/ab/{id}.webm"),
            page_url:format!("https://commons.wikimedia.org/wiki/File:{id}.webm"),sha1:format!("{id:040x}"),size:1024,
            duration:d,width:w,height:h,artist:"Synthetic fixture".into(),license:"CC0".into(),
            license_url:"https://creativecommons.org/publicdomain/zero/1.0/".into(),attribution_required:false,
        }).unwrap();
        c.id=id.to_string();
        c
    }
    #[test]
    fn recommendations_diverse_related_beats_over_single_long_source(){
        let c=|id,title,d|recommendation_commons(id,title,720,1280,d);
        let candidates=vec![c(1,"Kayak river aerial.webm",20.),c(2,"Kayak river paddler.webm",8.),
            c(3,"Kayak river close view.webm",8.),c(4,"Cats at home.webm",30.),
            c(5,"Kayak river aerial copy 002.webm",20.)];
        let ids=recommended_ids("kayak river",&candidates,Provider::CommonsVideo,1080,1920,15.);
        assert_eq!(ids,vec!["1","2","3"]);
        assert_eq!(candidates.iter().map(|c|c.id.as_str()).collect::<Vec<_>>(),vec!["1","2","3","4","5"]);
        assert!(estimated_spans(&candidates,&[0,1,2],15.).iter().all(|&x|x>=1.5));
    }
    #[test]
    fn recommendations_commons_partial_literal_overlap_and_distinct_hashes(){
        let c=|id,title,d|recommendation_commons(id,title,720,1280,d);
        // The two published search-result metadata entries, without any media.
        let candidates=vec![
            recommendation_commons(1,"Timelapse of lettuce emerging.webm",1280,720,18.919),
            recommendation_commons(2,"Timelapse of Drosera tokaiensis.webm",1280,720,9.766),
        ];
        assert_eq!(recommended_ids("plant timelapse",&candidates,Provider::CommonsVideo,1080,1920,15.),vec!["1","2"]);
        let mut candidates=vec![c(1,"Timelapse of lettuce emerging.webm",21.),c(2,"Timelapse of Drosera tokaiensis.webm",8.),
            c(3,"Timelapse of oak leaves.webm",9.)];
        candidates[2].commons.as_mut().unwrap().sha1=candidates[0].commons.as_ref().unwrap().sha1.clone();
        assert_eq!(recommended_ids("plant timelapse",&candidates,Provider::CommonsVideo,1080,1920,15.),vec!["1","2"]);
        let candidates=vec![c(1,"Kayak river aerial.webm",4.),c(2,"Kayak river paddler.webm",4.),c(3,"Cats at home.webm",30.)];
        assert_eq!(recommended_ids("kayak river",&candidates,Provider::CommonsVideo,1080,1920,15.),vec!["1","2"]);
        // No title evidence: do not add extra edits on invented relatedness.
        let candidates=vec![c(1,"Opaque aerial.webm",30.),c(2,"Opaque paddle.webm",8.),c(3,"Opaque bank.webm",8.)];
        assert_eq!(recommended_ids("unknown",&candidates,Provider::CommonsVideo,1080,1920,15.),vec!["1"]);
    }
    #[test]
    fn recommendations_guard_quality_and_cadence(){
        let c=|id,title,w,h,d|recommendation_commons(id,title,w,h,d);
        let candidates=vec![c(1,"River kayak aerial.webm",720,1280,30.),c(2,"River kayak paddle.webm",720,1280,1.),
            c(3,"River kayak bank.webm",120,200,10.),c(4,"River kayak shore.webm",1280,720,10.)];
        assert_eq!(recommended_ids("kayak river",&candidates,Provider::CommonsVideo,1080,1920,5.),vec!["1"]);
        let candidates=vec![c(1,"River kayak aerial.webm",720,1280,30.),c(2,"River kayak paddle.webm",720,1280,1.),
            c(3,"River kayak bank.webm",720,1280,4.),c(4,"River kayak shore.webm",720,1280,4.)];
        assert_eq!(recommended_ids("kayak river",&candidates,Provider::CommonsVideo,1080,1920,5.),vec!["1","3","4"]);
    }
    #[test]
    fn recommendations_pexels_prefers_more_usable_sources_with_similar_fit(){
        let candidates=(1..=3).map(|id|{
            let mut c=parse(&fixture(LINK)).unwrap();
            c.id=id.to_string();c.source.source_id=format!("pexels:{id}");c.width=720;c.height=1280;c.duration=30.;
            c
        }).collect::<Vec<_>>();
        assert_eq!(recommended_ids("fixture",&candidates,Provider::Pexels,1080,1920,15.),vec!["1","2","3"]);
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
                    commons_page_ids: None,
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
