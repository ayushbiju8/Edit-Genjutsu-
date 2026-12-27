//! Disposable, bounded local video proxies. Original imports remain authoritative.
use crate::model::Asset;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap,HashMap,HashSet},
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    sync::{Mutex, watch},
    time::timeout,
};
use uuid::Uuid;

const SUFFIX: &str = "-p1.webm";
const MAX_SECONDS: f64 = 300.;
const MAX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_CACHE: u64 = 512 * 1024 * 1024;

pub fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
pub fn proxy_name(id: &str) -> Option<String> {
    valid_id(id).then(|| format!("{id}{SUFFIX}"))
}
pub fn proxy_asset_id(path: &str) -> Option<&str> {
    let id = path.strip_prefix("/proxies/")?.strip_suffix(SUFFIX)?;
    valid_id(id).then_some(id)
}
fn source_path(root: &Path, asset: &Asset) -> Result<PathBuf, String> {
    if asset.kind != "video" || !valid_id(&asset.id) {
        return Err("Choose an imported video asset".into());
    }
    let name = asset
        .url
        .strip_prefix("/media/")
        .ok_or("Invalid source path")?;
    if !name.starts_with(&format!("{}.", asset.id))
        || name.contains(['/', '\\'])
        || name.contains("..")
    {
        return Err("Invalid source path".into());
    }
    Ok(root.join("media").join(name))
}
fn numeric(v: &Value) -> Option<f64> {
    v.as_str()
        .and_then(|n| n.parse().ok())
        .or_else(|| v.as_f64())
        .filter(|n| n.is_finite())
}
/// Compute the video presentation extent, not a longer trailing audio track.
/// Container duration is the fallback for WebM and streams without duration.
pub fn video_duration(probe: &Value) -> Result<f64, String> {
    let stream = probe["streams"]
        .as_array()
        .and_then(|a| {
            a.iter().find(|v| {
                v["codec_type"] == "video"
                    && v["disposition"]["attached_pic"].as_u64().unwrap_or(0) == 0
                    && v["width"].as_u64().unwrap_or(0) > 0
                    && v["height"].as_u64().unwrap_or(0) > 0
            })
        })
        .ok_or("File has no decodable video stream")?;
    let container = numeric(&probe["format"]["duration"]).filter(|v| *v > 0.);
    let offset = (numeric(&stream["start_time"]).unwrap_or(0.)
        - numeric(&probe["format"]["start_time"]).unwrap_or(0.))
    .max(0.);
    let duration = numeric(&stream["duration"])
        .filter(|v| *v > 0.)
        .map(|n| n + offset)
        .map(|n| container.map_or(n, |c| c.min(n)))
        .or(container)
        .filter(|v| *v > 0. && v.is_finite())
        .ok_or("Video duration is unavailable")?;
    Ok(duration)
}
// Strict export needs the actual source presentation interval. A nominal
// output FPS or a seeked event alone cannot distinguish VFR repeats from
// a stale compositor frame. Packet PTS are read locally (no pixel decode).
const MAX_TIMING_BYTES:usize=12*1024*1024;
const MAX_TIMING_FRAMES:usize=120_000;
const MAX_TIMING_ASSETS:usize=16;
#[derive(Clone,Debug,Serialize)]
pub struct VideoTiming {
    /// Seconds relative to the container presentation origin, in strictly
    /// increasing display order (packet decode order may contain B frames).
    pub pts:Vec<f64>,
    pub origin:f64,
    #[serde(skip_serializing_if="Option::is_none")]
    pub native_original:Option<crate::native_original::NativeInfo>,
    #[serde(skip)]
    pub native_source:Option<Arc<crate::native_original::NativeSource>>,
}
fn parse_video_timing(data:&Value)->Result<VideoTiming,String>{
    let stream=data["streams"].as_array().and_then(|a|a.first()).ok_or("Original video timing stream is unavailable")?;
    let packets=data["packets"].as_array().ok_or("Original video has no presentation timestamps")?;
    if packets.is_empty()||packets.len()>MAX_TIMING_FRAMES{return Err("Original video timing exceeds the bounded frame index".into());}
    // ffprobe applies the container's edit lists. The earliest container
    // presentation time normalizes MP4/WebM packet timestamps to media
    // time. A browser must subsequently confirm these PTS on every seek.
    let origin=numeric(&data["format"]["start_time"]).or_else(||numeric(&stream["start_time"])).unwrap_or(0.);
    // Chromium can retain a nonzero container start as absolute mediaTime
    // while exposing a duration that omits the leading offset. Translating
    // an existing source trim by that origin could overrun its seekable end.
    // Zero-based container timelines (including a later video stream when
    // audio starts at zero) were verified; refuse ambiguous nonzero origins
    // before an encoder job rather than presenting the wrong raw frame.
    if origin.abs()>0.002{return Err("Original video has a nonzero container presentation origin; re-encode with zero-based timestamps before strict export".into());}
    let mut pts=Vec::with_capacity(packets.len());
    for packet in packets {
        // Discard-marked pre-roll is not displayed (e.g. MP4 edit-list
        // decoder warmup). Never infer a missing presentation timestamp.
        if packet["flags"].as_str().is_some_and(|s|s.contains('D')){continue;}
        let p=numeric(&packet["pts_time"]).ok_or("Original video contains a frame without presentation timing")?-origin;
        if !p.is_finite()||p< -0.002||p>86_400.{return Err("Original video has ambiguous presentation timestamps; re-encode to a supported MP4/WebM".into());}
        pts.push(p.max(0.));
    }
    pts.sort_by(f64::total_cmp);
    if pts.is_empty()||pts.windows(2).any(|w|w[1]-w[0]<0.000_5){return Err("Original video has duplicate or ambiguous presentation timestamps; re-encode to a supported MP4/WebM".into());}
    Ok(VideoTiming{pts,origin,native_original:None,native_source:None})
}
async fn probe_video_timing(root:&Path,asset:&Asset,native_mode:&str)->Result<VideoTiming,String>{
    let path=source_path(root,asset)?;
    let dir=root.join("media");
    if !fs::symlink_metadata(&dir).is_ok_and(|m|m.file_type().is_dir())
        ||!fs::symlink_metadata(&path).is_ok_and(|m|m.file_type().is_file()){
        return Err("Original video is not a regular local source".into());
    }
    let original_path=path.clone();
    let path=path.canonicalize().map_err(|_|"Original video is unavailable")?;
    if path.parent()!=Some(dir.canonicalize().map_err(|_|"Original media directory unavailable")?.as_path()){
        return Err("Original video leaves its private workspace".into());
    }
    let ext=path.extension().and_then(|s|s.to_str()).unwrap_or("");
    let before=fs::metadata(&path).map_err(|_|"Original video unavailable")?;
    if before.len()==0{return Err("Original video is empty".into());}
    let pinned=native_mode!="browser"&&matches!(ext,"webm"|"mkv");
    let mut cmd=Command::new("ffprobe");
    cmd.args(["-v","error","-protocol_whitelist",if pinned{"fd"}else{"file"},"-select_streams","V:0"]);
    // Force the actual supported local container; do not allow a playlist
    // disguised as a video filename or external MOV data references.
    match ext {
        "mp4"|"mov" => {cmd.args(["-f","mov","-enable_drefs","0","-use_absolute_path","0"]);},
        "webm"|"mkv" => {cmd.args(["-f","matroska"]);},
        _=>return Err("Strict video export supports original MP4/MOV/WebM/MKV timing".into()),
    }
    cmd.args(["-show_entries","packet=pts,pts_time,flags:stream=start_time,codec_name,width,height,pix_fmt,time_base,sample_aspect_ratio,color_space,color_range,color_transfer,color_primaries,field_order:stream_side_data:stream_tags=rotate:format=start_time,duration","-of","json"]);
    if pinned{
        let file=crate::native_original::open_pinned_file(&original_path,&before)?;
        cmd.args(["-fd","0","fd:"]).stdin(Stdio::from(file));
    }else{cmd.arg(&path).stdin(Stdio::null());}
    cmd.stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let mut child=cmd.spawn().map_err(|_|"Could not start FFprobe for strict video timing")?;
    let stdout=child.stdout.take().ok_or("Could not read original video timing")?;
    let task=async {
        let mut bytes=Vec::new();
        stdout.take((MAX_TIMING_BYTES+1)as u64).read_to_end(&mut bytes).await.map_err(|_|"Could not read original video timing")?;
        if bytes.len()>MAX_TIMING_BYTES{return Err("Original video timing index is too large; trim the source first".to_owned());}
        let status=child.wait().await.map_err(|_|"Original video timing probe failed")?;
        if !status.success(){return Err("Original video timing could not be verified; use a compatible local MP4/WebM".into());}
        let data:Value=serde_json::from_slice(&bytes).map_err(|_|"Original video returned invalid timing metadata")?;
        let mut timing=parse_video_timing(&data)?;
        if native_mode!="browser"{
            if let Some(source)=crate::native_original::NativeSource::qualify(&data,timing.origin,&timing.pts,&path,&original_path,&dir,&before){
                if native_mode=="native"||source.info.width as u64*source.info.height as u64>=1280*720{
                    timing.native_original=Some(source.info.clone());
                    timing.native_source=Some(Arc::new(source));
                }
            }
        }
        Ok(timing)
    };
    let timing=timeout(Duration::from_secs(20),task).await.map_err(|_|"Original video timing probe exceeded its 20-second limit")??;
    let after=fs::metadata(&path).map_err(|_|"Original video changed during timing inspection")?;
    if before.len()!=after.len()||before.modified().ok()!=after.modified().ok()||(pinned&&!crate::native_original::same_identity(&before,&after)){
        return Err("Original video changed during timing inspection; reimport it".into());
    }
    Ok(timing)
}
/// Only videos actually used by the exact native export snapshot are read.
pub async fn export_video_timing(root:&Path,p:&crate::model::Project,native_mode:&str)->Result<BTreeMap<String,VideoTiming>,String>{
    let used=p.clips.iter().filter(|c|c.track=="Media"&&!c.asset_id.is_empty()).map(|c|c.asset_id.as_str()).collect::<HashSet<_>>();
    let videos=p.assets.iter().filter(|a|a.kind=="video"&&used.contains(a.id.as_str())).collect::<Vec<_>>();
    if videos.len()>MAX_TIMING_ASSETS{return Err("An export supports up to 16 original video timing indexes; split the project".into());}
    if videos.is_empty(){return Ok(BTreeMap::new())}
    let available=native_mode!="browser"&&crate::native_original::available().await;
    if native_mode=="native"&&!available{return Err("Native original frame decoding requires Linux FFmpeg with the seekable fd protocol".into())}
    let mode=if available{native_mode}else{"browser"};
    let mut out=BTreeMap::new();let mut count=0usize;
    for a in videos{
        let timing=probe_video_timing(root,a,mode).await?;
        if native_mode=="native"&&timing.native_source.is_none(){return Err("Native original mode currently supports square-pixel, progressive SDR VP8 WebM/MKV sources".into())}
        count=count.saturating_add(timing.pts.len());
        if count>MAX_TIMING_FRAMES{return Err("Combined original video timing index exceeds the bounded export size; trim the source videos".into());}
        out.insert(a.id.clone(),timing);
    }
    Ok(out)
}

#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub id: String,
    pub status: String,
    pub url: Option<String>,
    pub bytes: u64,
    pub message: Option<String>,
}
struct Job {
    id: String,
    stop: watch::Sender<bool>,
}
#[derive(Default)]
struct State {
    job: Option<Job>,
    failures: HashMap<String, String>,
}
pub struct Manager {
    root: PathBuf,
    state: Mutex<State>,
    busy: AtomicBool,
}
impl Manager {
    pub fn new(root: &Path) -> Self {
        // Remove abandoned temporary files only when old enough that they could
        // not belong to a current bounded encoder. Never touch source imports.
        let dir = root.join("proxies");
        let _ = fs::create_dir_all(&dir);
        if let Ok(files) = fs::read_dir(&dir) {
            for f in files.flatten() {
                let old = f
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|m| m.elapsed().ok())
                    .is_some_and(|d| d > Duration::from_secs(3600));
                if old && f.file_name().to_string_lossy().ends_with(".part.webm") {
                    let _ = fs::remove_file(f.path());
                }
            }
        }
        Self {
            root: root.to_path_buf(),
            state: Mutex::new(State::default()),
            busy: AtomicBool::new(false),
        }
    }
    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }
    fn final_path(&self, id: &str) -> Option<PathBuf> {
        Some(self.root.join("proxies").join(proxy_name(id)?))
    }
    fn status_locked(&self, s: &State, id: &str) -> Status {
        let mut out = Status {
            id: id.into(),
            status: "missing".into(),
            url: None,
            bytes: 0,
            message: None,
        };
        if let Some(job) = s.job.as_ref().filter(|j| j.id == id) {
            out.status = if *job.stop.borrow() {
                "cancelling"
            } else {
                "encoding"
            }
            .into();
        } else if let Some(bytes) = self
            .final_path(id)
            .and_then(|p| fs::metadata(p).ok())
            .filter(|m| m.is_file() && m.len() > 0 && m.len() <= MAX_BYTES)
            .map(|m| m.len())
        {
            out.status = "ready".into();
            out.bytes = bytes;
            out.url = proxy_name(id).map(|n| format!("/proxies/{n}"));
        } else if let Some(error) = s.failures.get(id) {
            out.status = if error == "Cancelled" {
                "cancelled"
            } else {
                "failed"
            }
            .into();
            out.message = Some(error.clone());
        }
        out
    }
    pub async fn statuses(&self, assets: &[Asset]) -> (bool, Vec<Status>) {
        let state = self.state.lock().await;
        (
            state.job.is_some(),
            assets
                .iter()
                .filter(|a| a.kind == "video")
                .map(|a| self.status_locked(&state, &a.id))
                .collect(),
        )
    }
    pub async fn start(self: &Arc<Self>, asset: &Asset) -> Result<Status, String> {
        let source = source_path(&self.root, asset)?;
        if !asset.duration.is_finite() || asset.duration <= 0. || asset.duration > MAX_SECONDS {
            return Err("Proxy generation supports videos up to five minutes".into());
        }
        let mut state = self.state.lock().await;
        let status = self.status_locked(&state, &asset.id);
        if status.status == "ready" || status.status == "encoding" {
            return Ok(status);
        }
        if state.job.is_some() {
            return Err("Another video proxy is active".into());
        }
        let dir = self.root.join("proxies");
        fs::create_dir_all(&dir).map_err(|_| "Could not create proxy cache")?;
        // Make room before starting so the cache + temporary output remains bounded.
        reserve_space(&dir, MAX_BYTES)?;
        let output = self.final_path(&asset.id).ok_or("Invalid asset ID")?;
        let temporary = dir.join(format!(
            "{}-{}.part.webm",
            asset.id,
            Uuid::new_v4().simple()
        ));
        if state.failures.len() >= 64 {
            state.failures.clear();
        }
        state.failures.remove(&asset.id);
        let (stop, rx) = watch::channel(false);
        state.job = Some(Job {
            id: asset.id.clone(),
            stop,
        });
        self.busy.store(true, Ordering::SeqCst);
        let status = self.status_locked(&state, &asset.id);
        let manager = self.clone();
        let id = asset.id.clone();
        let duration = asset.duration;
        tokio::spawn(async move {
            let result = encode(&source, &temporary, duration, rx).await;
            let mut state = manager.state.lock().await;
            let cancelled = state.job.as_ref().is_some_and(|j| *j.stop.borrow());
            let result = if cancelled {
                Err("Cancelled".into())
            } else {
                result.and_then(|_| {
                    fs::rename(&temporary, &output).map_err(|_| "Could not publish proxy".into())
                })
            };
            if let Err(error) = result {
                let _ = fs::remove_file(&temporary);
                state.failures.insert(id, error);
            }
            state.job = None;
            manager.busy.store(false, Ordering::SeqCst);
        });
        Ok(status)
    }
    pub async fn cancel(&self, id: &str) -> Result<Status, String> {
        let state = self.state.lock().await;
        let job = state
            .job
            .as_ref()
            .filter(|j| j.id == id)
            .ok_or("No active proxy for this video")?;
        job.stop.send_replace(true);
        Ok(self.status_locked(&state, id))
    }
}
// Derived cache only: evict oldest completed proxy files, never source media.
fn reserve_space(dir: &Path, required: u64) -> Result<(), String> {
    let mut complete = Vec::new();
    let mut total = 0u64;
    for f in fs::read_dir(dir)
        .map_err(|_| "Could not inspect proxy cache")?
        .flatten()
    {
        let name = f.file_name();
        let name = name.to_string_lossy();
        let metadata = match f.metadata() {
            Ok(m) if m.is_file() => m,
            _ => continue,
        };
        // Count both stale partials and finals toward the bound.
        if name.ends_with(".part.webm") || name.ends_with(SUFFIX) {
            total = total.saturating_add(metadata.len());
        }
        if name.strip_suffix(SUFFIX).is_some_and(valid_id) {
            complete.push((
                metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                f.path(),
                metadata.len(),
            ));
        }
    }
    complete.sort_by_key(|v| v.0);
    for (_, path, size) in complete {
        if total.saturating_add(required) <= MAX_CACHE {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
    if total.saturating_add(required) > MAX_CACHE {
        return Err("Proxy cache is full; restart after abandoned files have expired".into());
    }
    Ok(())
}
async fn encode(
    source: &Path,
    temp: &Path,
    expected: f64,
    mut rx: watch::Receiver<bool>,
) -> Result<(), String> {
    if *rx.borrow() {
        return Err("Cancelled".into());
    }
    // VP8 is widely browser-decodable. Short GOP and bounded decoded resolution
    // make scrubbing cheaper, while CFR 30 preserves <= one-frame timing precision.
    // start_time=0 pads initial video lead-in rather than shifting all content.
    let mut child=Command::new("ffmpeg")
        .args(["-v","error","-nostdin","-y","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist","mov,mp4,m4a,3gp,3g2,mj2,matroska,webm","-i"]).arg(source)
        .args(["-map","0:V:0","-an","-sn","-dn","-vf","scale=w='min(640,iw)':h='min(640,ih)':force_original_aspect_ratio=decrease:force_divisible_by=2,fps=30:start_time=0:round=near",
            "-filter_threads","2","-c:v","libvpx","-deadline","realtime","-cpu-used","6","-threads","2","-g","30","-crf","30","-b:v","0","-pix_fmt","yuv420p",
            "-fs",&MAX_BYTES.to_string(),"-f","webm"]).arg(temp)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true).spawn().map_err(|_|"FFmpeg is unavailable")?;
    let result = tokio::select! {
        status=timeout(Duration::from_secs(180),child.wait())=>match status{Ok(Ok(s)) if s.success()=>Ok(()),Ok(_)=>Err("FFmpeg could not create a video proxy".into()),Err(_)=>Err("Proxy generation exceeded three minutes".into())},
        _=rx.changed()=>Err("Cancelled".into()),
    };
    if result.is_err() {
        let _ = child.start_kill();
        let _ = timeout(Duration::from_secs(5), child.wait()).await;
        return result;
    }
    if *rx.borrow() {
        return Err("Cancelled".into());
    }
    let size = fs::metadata(temp)
        .map_err(|_| "Proxy output is missing")?
        .len();
    if size == 0 || size > MAX_BYTES {
        return Err("Proxy output exceeded its size limit".into());
    }
    let mut probe = Command::new("ffprobe");
    probe.args(["-v","error","-show_entries","format=duration,start_time:stream=codec_type,duration,start_time,width,height,codec_name","-of","json"]).arg(temp).kill_on_drop(true);
    let result = tokio::select! {
        output=timeout(Duration::from_secs(15),probe.output())=>output.map_err(|_|"Proxy validation timed out")?.map_err(|_|"Could not validate proxy")?,
        _=rx.changed()=>return Err("Cancelled".into()),
    };
    if !result.status.success() {
        return Err("Could not validate proxy output".into());
    }
    let output: Value =
        serde_json::from_slice(&result.stdout).map_err(|_| "Invalid proxy metadata")?;
    let duration = video_duration(&output)?;
    let valid = output["streams"].as_array().is_some_and(|a| {
        a.len() == 1
            && a[0]["codec_name"] == "vp8"
            && a[0]["width"].as_u64().is_some_and(|w| w > 0 && w <= 640)
            && a[0]["height"].as_u64().is_some_and(|h| h > 0 && h <= 640)
    });
    // Refuse truncated or time-shifted results rather than use them for scrubbing.
    if !valid || (duration - expected).abs() > 0.12 {
        return Err(
            "Proxy duration or dimensions differ from the source; use original preview".into(),
        );
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn source_extent() {
        let p = json!({"format":{"duration":"6","start_time":"0.1"},"streams":[{"codec_type":"video","duration":"4","start_time":"0.3","width":1920,"height":1080},{"codec_type":"audio","duration":"6"}]});
        assert!((video_duration(&p).unwrap() - 4.2).abs() < 1e-9);
        let p = json!({"format":{"duration":"0.7"},"streams":[{"codec_type":"video","width":320,"height":180}]});
        assert_eq!(video_duration(&p).unwrap(), 0.7);
        assert!(
            video_duration(&json!({"format":{"duration":"5"},"streams":[{"codec_type":"audio"}]}))
                .is_err()
        );
    }
    #[test]
    fn strict_timing_sorts_b_frames_normalizes_and_rejects_ambiguous_pts(){
        let p=json!({"format":{"start_time":"0"},"streams":[{"start_time":"0.4"}],"packets":[
            {"pts_time":"0.466667","flags":"___"},
            {"pts_time":"-0.033333","flags":"__D"},
            {"pts_time":"0.4","flags":"K__"},
            {"pts_time":"0.433333","flags":"___"}]});
        let t=parse_video_timing(&p).unwrap();
        assert_eq!(t.origin,0.);assert_eq!(t.pts.len(),3);
        assert!((t.pts[1]-0.433333).abs()<1e-9);
        for invalid in [
            json!({"format":{"start_time":"0"},"streams":[{}],"packets":[{"pts_time":"0"},{"pts_time":"0"}]}),
            json!({"format":{"start_time":"0"},"streams":[{}],"packets":[{"flags":"___"}]}),
            json!({"format":{"start_time":"1"},"streams":[{}],"packets":[{"pts_time":"1","flags":"___"}]}),
            json!({"format":{"start_time":"0"},"streams":[{}],"packets":[{"pts_time":"-0.1","flags":"___"}]}),
        ] {assert!(parse_video_timing(&invalid).is_err());}
    }
    #[test]
    fn proxy_path_is_bounded() {
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(proxy_asset_id(&format!("/proxies/{id}-p1.webm")), Some(id));
        assert!(proxy_asset_id("/proxies/../secret-p1.webm").is_none());
        assert!(proxy_asset_id(&format!("/proxies/{id}-x.part.webm")).is_none());
    }
}
