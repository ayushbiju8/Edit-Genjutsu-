//! Explicit narration with offline Piper or opt-in ElevenLabs BYOK. Exact text,
//! bounded duration, no fallback, and atomic timeline insertion.
use crate::{
    Api, App, ErrApi, UploadGuard, busy, conflict, err, event,
    model::{Asset, Clip, Project},
    require_context, save_current,
};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, header},
    response::IntoResponse,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::watch,
    time::timeout,
};
use uuid::Uuid;

const MAX_TEXT_BYTES: usize = 1000;
const MAX_TEXT_CHARS: usize = 500;
const MAX_WAV: usize = 8 * 1024 * 1024;
const MAX_SECONDS: f64 = 60.;
const SYNTH_TIMEOUT: Duration = Duration::from_secs(75);
const MAX_BATCH_SCENES: usize = 12;
const MAX_BATCH_CHARS: usize = 2000;
const MAX_BATCH_TEXT_BYTES: usize = 4000;
const MAX_BATCH_SECONDS: u32 = 60;
const MAX_BATCH_BYTES: usize = 32 * 1024 * 1024;
const BATCH_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VoiceEngine {
    #[default]
    Piper,
    Elevenlabs,
}
impl VoiceEngine {
    fn label(self) -> &'static str {
        match self {
            Self::Piper => "Local Piper",
            Self::Elevenlabs => "ElevenLabs",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub engine: VoiceEngine,
    pub synthetic: bool,
    pub sample_rate: u32,
    pub channels: u16,
    pub original_samples: u64,
    pub padded_samples: u64,
}

#[derive(Clone)]
struct Config {
    bin: PathBuf,
    model: PathBuf,
    config: PathBuf,
}
fn configured() -> Result<Config, String> {
    let bin = PathBuf::from(
        std::env::var_os("EG_PIPER_BIN")
            .ok_or("Configure EG_PIPER_BIN with an installed local Piper executable")?,
    );
    let model = PathBuf::from(
        std::env::var_os("EG_PIPER_MODEL")
            .ok_or("Configure EG_PIPER_MODEL with an installed local English Piper model")?,
    );
    if !bin.is_absolute()
        || !model.is_absolute()
        || !bin.is_file()
        || !model.is_file()
        || model.extension().and_then(|s| s.to_str()) != Some("onnx")
    {
        return Err("Use absolute paths to existing Piper executable and ONNX voice model".into());
    }
    let model_bytes = fs::metadata(&model)
        .map_err(|_| "Could not read local model metadata")?
        .len();
    if model_bytes == 0 || model_bytes > 1024 * 1024 * 1024 {
        return Err("Use an installed Piper model no larger than 1 GiB".into());
    }
    let mut config_name = model.as_os_str().to_os_string();
    config_name.push(".json");
    let config = PathBuf::from(config_name);
    let config_meta = fs::metadata(&config)
        .map_err(|_| "The adjacent local Piper model .onnx.json is missing")?;
    if !config_meta.is_file() || config_meta.len() > 256 * 1024 || config_meta.len() == 0 {
        return Err("Invalid or oversized local Piper configuration".into());
    }
    let mut text = Vec::new();
    fs::File::open(&config)
        .map_err(|_| "Could not read local Piper configuration")?
        .take(256 * 1024 + 1)
        .read_to_end(&mut text)
        .map_err(|_| "Could not read local Piper configuration")?;
    if text.len() > 256 * 1024 {
        return Err("Oversized local Piper configuration".into());
    }
    let value: Value =
        serde_json::from_slice(&text).map_err(|_| "Invalid local Piper configuration JSON")?;
    // This release deliberately supports preinstalled English/eSpeak Piper
    // voices, avoiding configurations whose phonemizer may acquire models.
    let espeak = value["espeak"]["voice"].as_str().unwrap_or("");
    if value["phoneme_type"].as_str() != Some("espeak")
        || !(espeak == "en" || espeak.starts_with("en-") || espeak.starts_with("en_"))
    {
        return Err("Only installed offline English eSpeak Piper voices are supported".into());
    }
    Ok(Config { bin, model, config })
}
pub fn available() -> bool {
    configured().is_ok()
}
pub fn elevenlabs_available() -> bool {
    crate::elevenlabs::available()
}
#[derive(Clone)]
enum EngineConfig {
    Local(Config),
    Cloud(crate::elevenlabs::Config),
}
fn engine_config(engine: VoiceEngine, cloud_consent: bool) -> Result<EngineConfig, String> {
    match engine {
        VoiceEngine::Piper => configured().map(EngineConfig::Local),
        VoiceEngine::Elevenlabs => {
            if !cloud_consent {
                return Err("Explicitly confirm sending narration text to ElevenLabs and possible credit use".into());
            }
            crate::elevenlabs::configured().map(EngineConfig::Cloud)
        }
    }
}
async fn synthesize_engine(
    cfg: EngineConfig,
    scratch: &Path,
    text: &str,
    cancel: watch::Receiver<bool>,
    limit: Duration,
) -> Result<Vec<u8>, String> {
    match cfg {
        EngineConfig::Local(cfg) => synthesis(cfg, scratch, text, cancel, limit).await,
        EngineConfig::Cloud(cfg) => {
            let raw = crate::elevenlabs::synthesize(cfg, text, cancel, limit).await?;
            // Wrap the actual raw PCM in RIFF without padding yet. The common
            // validator/frame-pad below preserves all original spoken samples.
            let rate = crate::elevenlabs::RATE;
            let mut wav = Vec::with_capacity(raw.len() + 44);
            wav.extend(b"RIFF");
            wav.extend(((raw.len() + 36) as u32).to_le_bytes());
            wav.extend(b"WAVEfmt ");
            wav.extend(16u32.to_le_bytes());
            wav.extend(1u16.to_le_bytes());
            wav.extend(1u16.to_le_bytes());
            wav.extend(rate.to_le_bytes());
            wav.extend((rate * 2).to_le_bytes());
            wav.extend(2u16.to_le_bytes());
            wav.extend(16u16.to_le_bytes());
            wav.extend(b"data");
            wav.extend((raw.len() as u32).to_le_bytes());
            wav.extend(raw);
            Ok(wav)
        }
    }
}

struct Active {
    id: String,
    project_id: String,
    cancel: watch::Sender<bool>,
    completed: usize,
    total: usize,
}
pub struct Manager {
    active: Mutex<Option<Active>>,
}
impl Manager {
    pub fn new() -> Self {
        Self {
            active: Mutex::new(None),
        }
    }
    fn begin(
        self: &Arc<Self>,
        id: &str,
        project: &str,
        total: usize,
    ) -> Result<(JobGuard, watch::Receiver<bool>), ErrApi> {
        let mut lock = self
            .active
            .lock()
            .map_err(|_| err("Voiceover job unavailable"))?;
        if lock.is_some() {
            return Err(conflict("Another voiceover is already running"));
        }
        let (tx, rx) = watch::channel(false);
        *lock = Some(Active {
            id: id.into(),
            project_id: project.into(),
            cancel: tx,
            completed: 0,
            total,
        });
        Ok((
            JobGuard {
                manager: self.clone(),
                id: id.into(),
            },
            rx,
        ))
    }
}
struct JobGuard {
    manager: Arc<Manager>,
    id: String,
}
impl Drop for JobGuard {
    fn drop(&mut self) {
        if let Ok(mut lock) = self.manager.active.lock() {
            if lock.as_ref().is_some_and(|j| j.id == self.id) {
                *lock = None
            }
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    request_id: String,
    project_id: String,
    revision: u64,
    text: String,
    start_frame: u32,
    end_frame: u32,
    #[serde(default)]
    engine: VoiceEngine,
    #[serde(default)]
    cloud_consent: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cancel {
    request_id: String,
    project_id: String,
}
fn valid_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit())
}
pub(crate) fn valid_text(s: &str) -> Result<(), String> {
    if s.trim().is_empty()
        || s.len() > MAX_TEXT_BYTES
        || s.chars().count() > MAX_TEXT_CHARS
        || s.chars().any(|c| {
            c.is_control()
                || ('\u{202a}'..='\u{202e}').contains(&c)
                || ('\u{2066}'..='\u{2069}').contains(&c)
        })
    {
        return Err("Enter one nonempty plain-text paragraph, up to 500 characters and 1000 UTF-8 bytes; use punctuation, not line breaks".into());
    }
    Ok(())
}
fn scope(p: &Project, start: u32, end: u32) -> Result<(), String> {
    let total = (p.duration * p.fps as f64 + 1e-6).floor() as u32;
    if end <= start || end > total {
        return Err("Voiceover frame range must fit the existing project".into());
    }
    Ok(())
}
fn overlaps(p: &Project, start: f64, duration: f64) -> bool {
    p.clips.iter().any(|c| {
        c.track == "Voice"
            && c.start < start + duration - 1e-6
            && c.start + c.duration > start + 1e-6
    })
}
fn exact_context(
    a: &crate::Inner,
    h: &HeaderMap,
    project: &str,
    revision: u64,
) -> Result<(), ErrApi> {
    require_context(a, h)?;
    if a.active_id != project || a.p.revision != revision {
        return Err(conflict("Project changed; reopen the voiceover dialog"));
    }
    Ok(())
}

struct Scratch(PathBuf);
impl Scratch {
    fn create(root: &Path) -> Result<Self, String> {
        let parent = root.join("voiceover-temp");
        fs::create_dir_all(&parent).map_err(|_| "Could not create voiceover scratch")?;
        let path = parent.join(Uuid::new_v4().simple().to_string());
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&path)
            .map_err(|_| "Could not create private voiceover scratch")?;
        match path.canonicalize() {
            Ok(resolved) => Ok(Self(resolved)),
            Err(_) => {
                let _ = fs::remove_dir(&path);
                Err("Could not resolve voiceover scratch".into())
            }
        }
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct StagedFile {
    path: PathBuf,
    keep: bool,
}
impl StagedFile {
    fn create(path: PathBuf, bytes: &[u8]) -> Result<Self, String> {
        let mut opts = fs::OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts
            .open(&path)
            .map_err(|_| "Could not create generated voice WAV")?;
        let file_guard = Self { path, keep: false };
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(|_| "Could not store generated voice WAV")?;
        Ok(file_guard)
    }
}
impl Drop for StagedFile {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

async fn synthesis(
    config: Config,
    scratch: &Path,
    text: &str,
    mut cancel: watch::Receiver<bool>,
    limit: Duration,
) -> Result<Vec<u8>, String> {
    if *cancel.borrow() {
        return Err("Voiceover cancelled".into());
    }
    let mut proc = Command::new(config.bin);
    proc.arg("-m")
        .arg(&config.model)
        .arg("-c")
        .arg(&config.config)
        .args(["-f", "-", "--sentence-silence", "0.10"])
        .arg("--data-dir")
        .arg(config.model.parent().ok_or("Missing model folder")?)
        .arg("--extra-models-dir")
        .arg(config.model.parent().ok_or("Missing model folder")?)
        .current_dir(scratch)
        .env("TMPDIR", scratch)
        .env_remove("EG_ELEVENLABS_API_KEY")
        .env("HF_HUB_OFFLINE", "1")
        .env("TRANSFORMERS_OFFLINE", "1")
        .env("OMP_NUM_THREADS", "2")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = proc
        .spawn()
        .map_err(|_| "Could not start the configured local Piper")?;
    let mut input = child.stdin.take().ok_or("Piper stdin unavailable")?;
    let output = child.stdout.take().ok_or("Piper stdout unavailable")?;
    let run = async {
        input
            .write_all(text.as_bytes())
            .await
            .map_err(|_| "Piper input failed")?;
        input
            .write_all(b"\n")
            .await
            .map_err(|_| "Piper input failed")?;
        input
            .shutdown()
            .await
            .map_err(|_| "Piper input close failed")?;
        drop(input);
        let mut bytes = Vec::new();
        output
            .take((MAX_WAV + 1) as u64)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| "Piper output failed")?;
        if bytes.len() > MAX_WAV {
            return Err("Piper output exceeded the 8 MiB safety limit".into());
        }
        let status = child.wait().await.map_err(|_| "Piper process failed")?;
        if !status.success() {
            return Err("Piper could not synthesize with the configured local model".into());
        }
        Ok(bytes)
    };
    let result = tokio::select! {
        r=timeout(limit,run)=>match r{Ok(v)=>v,Err(_)=>Err("Local voiceover exceeded its synthesis time limit".into())},
        _=cancel.wait_for(|v|*v)=>Err("Voiceover cancelled".into())
    };
    if result.is_err() {
        let _ = child.start_kill();
        let _ = timeout(Duration::from_secs(5), child.wait()).await;
    }
    result
}

/// Decode and validate the actual PCM stream, then canonicalize the WAV with
/// at most one timeline frame of trailing silence. Never cut spoken samples.
struct Pcm<'a> {
    rate: u32,
    channels: u16,
    data: &'a [u8],
    samples: u64,
}
fn u16le(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn u32le(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn parse_wav(b: &[u8]) -> Result<Pcm<'_>, String> {
    if b.len() < 44
        || b.len() > MAX_WAV
        || b.get(..4) != Some(b"RIFF")
        || b.get(8..12) != Some(b"WAVE")
        || u32le(b, 4).map(|n| n as usize + 8) != Some(b.len())
    {
        return Err("Voiceover did not produce a complete RIFF WAV".into());
    }
    let mut cursor = 12;
    let mut fmt = None;
    let mut data = None;
    while cursor < b.len() {
        let tag = b.get(cursor..cursor + 4).ok_or("Truncated WAV chunk")?;
        let n = u32le(b, cursor + 4).ok_or("Truncated WAV size")? as usize;
        let start = cursor + 8;
        let end = start.checked_add(n).ok_or("WAV chunk overflow")?;
        let bytes = b.get(start..end).ok_or("Truncated WAV data")?;
        if tag == b"fmt " {
            if fmt.is_some() || bytes.len() < 16 {
                return Err("Invalid duplicate WAV format".into());
            }
            let ch = u16le(bytes, 2).ok_or("Missing PCM channels")?;
            let rate = u32le(bytes, 4).ok_or("Missing PCM sample rate")?;
            if u16le(bytes, 0) != Some(1)
                || !matches!(ch, 1 | 2)
                || !(8000..=48000).contains(&rate)
                || u16le(bytes, 14) != Some(16)
                || u16le(bytes, 12) != Some(ch * 2)
                || u32le(bytes, 8) != Some(rate * ch as u32 * 2)
            {
                return Err(
                    "Voiceover must emit mono/stereo 16-bit uncompressed PCM WAV (8–48 kHz)".into(),
                );
            }
            fmt = Some((rate, ch));
        } else if tag == b"data" {
            if data.is_some() {
                return Err("Duplicate PCM data chunks".into());
            }
            data = Some(bytes);
        }
        cursor = end + (n & 1);
        if cursor > b.len() {
            return Err("Missing WAV padding".into());
        }
    }
    let (rate, channels) = fmt.ok_or("Missing PCM format")?;
    let data = data.ok_or("Missing PCM data")?;
    let frame_bytes = channels as usize * 2;
    if data.is_empty() || data.len() % frame_bytes != 0 {
        return Err("PCM has incomplete sample frames".into());
    }
    let samples = (data.len() / frame_bytes) as u64;
    let seconds = samples as f64 / rate as f64;
    if !(0.05..=MAX_SECONDS).contains(&seconds) {
        return Err("Voiceover must be between 0.05 and 60 seconds".into());
    }
    if !data
        .chunks_exact(2)
        .any(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs() > 64)
    {
        return Err("Voiceover produced silent audio".into());
    }
    Ok(Pcm {
        rate,
        channels,
        data,
        samples,
    })
}
fn pad_wav(p: &Pcm<'_>, fps: u32) -> Result<(Vec<u8>, u32, Provenance), String> {
    let frames = (p.samples * fps as u64).div_ceil(p.rate as u64) as u32;
    let padded = (frames as u64 * p.rate as u64).div_ceil(fps as u64);
    let data_len = (padded * p.channels as u64 * 2) as usize;
    if data_len + 44 > MAX_WAV {
        return Err("Padded WAV exceeds size limit".into());
    }
    let mut b = Vec::with_capacity(data_len + 44);
    b.extend(b"RIFF");
    b.extend(((data_len + 36) as u32).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(p.channels.to_le_bytes());
    b.extend(p.rate.to_le_bytes());
    b.extend((p.rate * p.channels as u32 * 2).to_le_bytes());
    b.extend((p.channels * 2).to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend((data_len as u32).to_le_bytes());
    b.extend(p.data);
    b.resize(data_len + 44, 0);
    Ok((
        b,
        frames,
        Provenance {
            engine: VoiceEngine::Piper,
            synthetic: true,
            sample_rate: p.rate,
            channels: p.channels,
            original_samples: p.samples,
            padded_samples: padded,
        },
    ))
}

pub async fn generate(
    State(a): State<App>,
    headers: HeaderMap,
    Json(req): Json<Request>,
) -> Api<Value> {
    if !valid_id(&req.request_id) {
        return Err(err("Invalid voiceover job ID"));
    }
    valid_text(&req.text).map_err(err)?;
    let cfg = engine_config(req.engine, req.cloud_consent).map_err(err)?;
    let (upload, job, rx, fps) = {
        let i = a.inner.lock().await;
        exact_context(&i, &headers, &req.project_id, req.revision)?;
        if busy(&i)
            || a.uploads.load(Ordering::SeqCst) != 0
            || a.proxies.is_busy()
            || a.visual_inspector.is_busy()
        {
            return Err(conflict(
                "Finish active jobs or imports before creating voiceover",
            ));
        }
        scope(&i.p, req.start_frame, req.end_frame).map_err(err)?;
        // Reject a start inside another Voice immediately. The actual full
        // interval is checked again after obtaining measured source duration.
        if overlaps(
            &i.p,
            req.start_frame as f64 / i.p.fps as f64,
            1. / i.p.fps as f64,
        ) {
            return Err(err(
                "Voiceover would overlap an existing Voice clip; choose another start or remove that clip explicitly",
            ));
        }
        let (job, rx) = a.voiceover.begin(&req.request_id, &req.project_id, 1)?;
        a.uploads.fetch_add(1, Ordering::SeqCst);
        (UploadGuard(a.uploads.clone()), job, rx, i.p.fps)
    };
    let _upload = upload;
    let _job = job;
    let scratch = Scratch::create(&a.root).map_err(err)?;
    let bytes = synthesize_engine(cfg, &scratch.0, &req.text, rx.clone(), SYNTH_TIMEOUT)
        .await
        .map_err(err)?;
    let pcm = parse_wav(&bytes).map_err(err)?;
    let (wav, frames, mut provenance) = pad_wav(&pcm, fps).map_err(err)?;
    provenance.engine = req.engine;
    if frames > req.end_frame - req.start_frame {
        return Err(err(format!(
            "Voiceover needs {:.2}s but the chosen range is {:.2}s; shorten text or select more time",
            frames as f64 / fps as f64,
            (req.end_frame - req.start_frame) as f64 / fps as f64
        )));
    }
    if *rx.borrow() {
        return Err(err("Voiceover cancelled"));
    }
    let id = Uuid::new_v4().simple().to_string();
    let filename = format!("{id}.wav");
    let mut staged = StagedFile::create(a.root.join("media").join(&filename), &wav).map_err(err)?;
    let duration = frames as f64 / fps as f64;
    let asset = Asset {
        name: format!("{} synthetic voiceover · {}", req.engine.label(), &id[..6]),
        id,
        kind: "audio".into(),
        url: format!("/media/{filename}"),
        duration: provenance.padded_samples as f64 / provenance.sample_rate as f64,
        source: None,
        voiceover: Some(provenance),
        efhub_capture: None,
    };
    let mut clip = Clip::new(
        "Voice",
        req.start_frame as f64 / fps as f64,
        duration,
        &req.text,
    );
    clip.asset_id = asset.id.clone();
    clip.motion = "none".into();
    clip.style = "voiceover".into();
    let mut i = a.inner.lock().await;
    exact_context(&i, &headers, &req.project_id, req.revision)?;
    // Last cancellation check while holding the same lock order as cancel().
    // A cancellation accepted before commit always prevents mutation; a
    // request arriving after the atomic save sees no active job.
    let mut active = a
        .voiceover
        .active
        .lock()
        .map_err(|_| err("Voiceover job unavailable"))?;
    if *rx.borrow() || !active.as_ref().is_some_and(|j| j.id == req.request_id) {
        return Err(err("Voiceover cancelled"));
    }
    if busy(&i) || a.proxies.is_busy() || a.visual_inspector.is_busy() {
        return Err(conflict("Project became busy; voiceover was not added"));
    }
    if overlaps(&i.p, clip.start, clip.duration) {
        return Err(err(
            "Voiceover would overlap an existing Voice clip; choose another start or remove that clip explicitly",
        ));
    }
    let mut next = i.p.clone();
    next.assets.push(asset.clone());
    next.clips.push(clip.clone());
    next.validate().map_err(err)?;
    next.revision = next
        .revision
        .checked_add(1)
        .ok_or_else(|| err("Revision limit reached"))?;
    let mut history = i.history.clone();
    history.push(i.p.clone());
    crate::projects::bound(&mut history);
    // One durable project mutation/undo entry; no await between commit and
    // keeping the staged media. Undo retains bytes for redo like normal imports.
    save_current(&a.root, &i, &next, &history, &[]).map_err(err)?;
    i.history = history;
    i.redo.clear();
    i.p = next;
    staged.keep = true;
    *active = None;
    event(
        &mut i,
        "Sound",
        "committed",
        &format!(
            "Created {} synthetic Voice clip from supplied text",
            req.engine.label()
        ),
        Some(&clip),
    );
    Ok(Json(
        json!({"asset":asset,"clip":clip,"revision":i.p.revision}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatchRequest {
    request_id: String,
    project_id: String,
    revision: u64,
    #[serde(default)]
    engine: VoiceEngine,
    #[serde(default)]
    cloud_consent: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Cue {
    scene_id: String,
    label: String,
    start_frame: u32,
    end_frame: u32,
    text: String,
}
fn collect_cues(p: &Project) -> Result<Vec<Cue>, String> {
    let fps = p.fps as f64;
    let mut cues = Vec::new();
    for c in p.clips.iter().filter(|c| c.track == "Scenes") {
        let Some(text) = &c.narration else {
            continue;
        };
        valid_text(text)?;
        let start = c.start * fps;
        let end = (c.start + c.duration) * fps;
        if !start.is_finite()
            || !end.is_finite()
            || start < 0.
            || (start - start.round()).abs() > 1e-4
            || (end - end.round()).abs() > 1e-4
        {
            return Err("Snap narrated scene boundaries to the frame grid before narrating".into());
        }
        let start_frame = start.round() as u32;
        let end_frame = end.round() as u32;
        scope(p, start_frame, end_frame)?;
        cues.push(Cue {
            scene_id: c.id.clone(),
            label: c.text.chars().take(48).collect(),
            start_frame,
            end_frame,
            text: text.clone(),
        });
    }
    cues.sort_by_key(|c| c.start_frame);
    if cues.is_empty() {
        return Err("This edit has no Scene narration scripts. Generate a themed edit or use the single voiceover action.".into());
    }
    if cues.len() > MAX_BATCH_SCENES
        || cues.iter().map(|c| c.text.chars().count()).sum::<usize>() > MAX_BATCH_CHARS
        || cues.iter().map(|c| c.text.len()).sum::<usize>() > MAX_BATCH_TEXT_BYTES
    {
        return Err("Batch narration is limited to 12 scenes and 2000 characters (4000 UTF-8 bytes). Shorten the edit.".into());
    }
    if cues.windows(2).any(|v| v[0].end_frame > v[1].start_frame) {
        return Err(
            "Narrated scenes overlap. Separate their timeline ranges before narrating.".into(),
        );
    }
    let total_frames = cues
        .iter()
        .map(|c| c.end_frame - c.start_frame)
        .sum::<u32>();
    if total_frames > p.fps * MAX_BATCH_SECONDS {
        return Err(
            "Batch narration supports up to 60 seconds of scripted scene ranges. Shorten the edit."
                .into(),
        );
    }
    Ok(cues)
}
fn check_existing_voice(p: &Project, cues: &[Cue]) -> Result<(), String> {
    let fps = p.fps as f64;
    for cue in cues {
        if overlaps(
            p,
            cue.start_frame as f64 / fps,
            (cue.end_frame - cue.start_frame) as f64 / fps,
        ) {
            return Err(format!(
                "An existing Voice clip intersects the scripted scene at {:.2}s. Remove that Voice clip explicitly or choose individual voiceovers; batch narration does not overwrite.",
                cue.start_frame as f64 / fps
            ));
        }
    }
    Ok(())
}
struct Prepared {
    asset: Asset,
    clip: Clip,
    staged: StagedFile,
}
fn mark_progress(a: &App, id: &str, completed: usize) -> Result<(), ErrApi> {
    let mut lock = a
        .voiceover
        .active
        .lock()
        .map_err(|_| err("Voiceover job unavailable"))?;
    let Some(active) = lock.as_mut().filter(|j| j.id == id) else {
        return Err(err("Voiceover cancelled"));
    };
    if *active.cancel.borrow() {
        return Err(err("Voiceover cancelled"));
    }
    active.completed = completed.min(active.total);
    Ok(())
}
pub async fn narrate_scenes(
    State(a): State<App>,
    headers: HeaderMap,
    Json(req): Json<BatchRequest>,
) -> Api<Value> {
    if !valid_id(&req.request_id) {
        return Err(err("Invalid voiceover job ID"));
    }
    let cfg = engine_config(req.engine, req.cloud_consent).map_err(err)?;
    let (upload, job, rx, fps, cues) = {
        let i = a.inner.lock().await;
        exact_context(&i, &headers, &req.project_id, req.revision)?;
        if busy(&i)
            || a.uploads.load(Ordering::SeqCst) != 0
            || a.proxies.is_busy()
            || a.visual_inspector.is_busy()
        {
            return Err(conflict(
                "Finish active jobs or imports before narrating the edit",
            ));
        }
        let cues = collect_cues(&i.p).map_err(err)?;
        check_existing_voice(&i.p, &cues).map_err(err)?;
        let (job, rx) = a
            .voiceover
            .begin(&req.request_id, &req.project_id, cues.len())?;
        a.uploads.fetch_add(1, Ordering::SeqCst);
        (UploadGuard(a.uploads.clone()), job, rx, i.p.fps, cues)
    };
    let _upload = upload;
    let _job = job;
    let scratch = Scratch::create(&a.root).map_err(err)?;
    let deadline = Instant::now() + BATCH_TIMEOUT;
    let mut prepared = Vec::<Prepared>::new();
    let mut total_bytes = 0usize;
    for (k, cue) in cues.iter().enumerate() {
        if *rx.borrow() {
            return Err(err("Voiceover cancelled"));
        }
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .min(SYNTH_TIMEOUT);
        if remaining.is_zero() {
            return Err(err("Batch narration exceeded its 180-second time limit"));
        }
        let label = if cue.label.is_empty() {
            format!("Scene {}", k + 1)
        } else {
            format!("Scene {} ({})", k + 1, cue.label)
        };
        let bytes = synthesize_engine(cfg.clone(), &scratch.0, &cue.text, rx.clone(), remaining)
            .await
            .map_err(|e| err(format!("{label}: {e}")))?;
        let pcm = parse_wav(&bytes).map_err(|e| err(format!("{label}: {e}")))?;
        let (wav, frames, mut provenance) = pad_wav(&pcm, fps).map_err(err)?;
        provenance.engine = req.engine;
        if frames > cue.end_frame - cue.start_frame {
            return Err(err(format!(
                "{label} needs {:.2}s of speech but has {:.2}s; shorten its script or extend that scene before trying again. No Voice clips were added.",
                frames as f64 / fps as f64,
                (cue.end_frame - cue.start_frame) as f64 / fps as f64
            )));
        }
        total_bytes = total_bytes
            .checked_add(wav.len())
            .ok_or_else(|| err("Batch WAV size limit reached"))?;
        if total_bytes > MAX_BATCH_BYTES {
            return Err(err("Batch narration exceeds the 32 MiB WAV limit"));
        }
        if *rx.borrow() {
            return Err(err("Voiceover cancelled"));
        }
        let id = Uuid::new_v4().simple().to_string();
        let filename = format!("{id}.wav");
        let staged = StagedFile::create(a.root.join("media").join(&filename), &wav).map_err(err)?;
        let asset = Asset {
            name: format!("{} scene {} · {}", req.engine.label(), k + 1, &id[..6]),
            id,
            kind: "audio".into(),
            url: format!("/media/{filename}"),
            duration: provenance.padded_samples as f64 / provenance.sample_rate as f64,
            source: None,
            voiceover: Some(provenance),
            efhub_capture: None,
        };
        let mut clip = Clip::new(
            "Voice",
            cue.start_frame as f64 / fps as f64,
            frames as f64 / fps as f64,
            &cue.text,
        );
        clip.asset_id = asset.id.clone();
        clip.style = "voiceover".into();
        clip.motion = "none".into();
        prepared.push(Prepared {
            asset,
            clip,
            staged,
        });
        if Instant::now() >= deadline {
            return Err(err("Batch narration exceeded its 180-second time limit"));
        }
        mark_progress(&a, &req.request_id, k + 1)?;
    }
    let mut i = a.inner.lock().await;
    if Instant::now() >= deadline {
        return Err(err("Batch narration exceeded its 180-second time limit"));
    }
    exact_context(&i, &headers, &req.project_id, req.revision)?;
    let mut active = a
        .voiceover
        .active
        .lock()
        .map_err(|_| err("Voiceover job unavailable"))?;
    if *rx.borrow() || !active.as_ref().is_some_and(|j| j.id == req.request_id) {
        return Err(err("Voiceover cancelled"));
    }
    if busy(&i) || a.proxies.is_busy() || a.visual_inspector.is_busy() {
        return Err(conflict("Project became busy; no narration was added"));
    }
    // Compare the captured input and actual persisted metadata again just
    // before committing, in addition to exact project/revision ownership.
    if collect_cues(&i.p).map_err(err)? != cues {
        return Err(conflict("Scene scripts changed; reopen narration"));
    }
    check_existing_voice(&i.p, &cues).map_err(err)?;
    let mut next = i.p.clone();
    next.assets.extend(prepared.iter().map(|x| x.asset.clone()));
    next.clips.extend(prepared.iter().map(|x| x.clip.clone()));
    next.validate().map_err(err)?;
    next.revision = next
        .revision
        .checked_add(1)
        .ok_or_else(|| err("Revision limit reached"))?;
    let mut history = i.history.clone();
    history.push(i.p.clone());
    crate::projects::bound(&mut history);
    // Exactly one durable save/history mutation. Staged files are dropped on
    // every earlier return, including later-scene length or cancellation.
    save_current(&a.root, &i, &next, &history, &[]).map_err(err)?;
    i.history = history;
    i.redo.clear();
    i.p = next;
    for x in &mut prepared {
        x.staged.keep = true
    }
    *active = None;
    for item in &prepared {
        event(
            &mut i,
            "Sound",
            "committed",
            &format!(
                "Added {} synthetic narration for exact Scene script",
                req.engine.label()
            ),
            Some(&item.clip),
        );
    }
    Ok(Json(
        json!({"assets":prepared.iter().map(|x|&x.asset).collect::<Vec<_>>(),"clips":prepared.iter().map(|x|&x.clip).collect::<Vec<_>>(),"revision":i.p.revision}),
    ))
}
pub async fn progress(
    State(a): State<App>,
    headers: HeaderMap,
    Json(req): Json<Cancel>,
) -> Api<Value> {
    if !valid_id(&req.request_id) {
        return Err(err("Invalid voiceover job ID"));
    }
    let i = a.inner.lock().await;
    require_context(&i, &headers)?;
    if i.active_id != req.project_id {
        return Err(conflict("Project changed"));
    }
    let lock = a
        .voiceover
        .active
        .lock()
        .map_err(|_| err("Voiceover job unavailable"))?;
    Ok(Json(
        match lock
            .as_ref()
            .filter(|j| j.id == req.request_id && j.project_id == req.project_id)
        {
            Some(j) => json!({"active":true,"completed":j.completed,"total":j.total}),
            None => json!({"active":false}),
        },
    ))
}

pub async fn cancel(
    State(a): State<App>,
    headers: HeaderMap,
    Json(req): Json<Cancel>,
) -> Api<Value> {
    if !valid_id(&req.request_id) {
        return Err(err("Invalid voiceover job ID"));
    }
    let i = a.inner.lock().await;
    require_context(&i, &headers)?;
    if i.active_id != req.project_id {
        return Err(conflict("Project changed"));
    }
    let active = a
        .voiceover
        .active
        .lock()
        .map_err(|_| err("Voiceover job unavailable"))?;
    let accepted = active.as_ref().is_some_and(|j| {
        j.id == req.request_id && j.project_id == req.project_id && j.cancel.send(true).is_ok()
    });
    Ok(Json(json!({"cancelled":accepted})))
}
pub async fn module() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/voiceover.mjs"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn synthetic(samples: u64) -> Vec<u8> {
        let bytes: Vec<u8> = (0..samples)
            .flat_map(|n| ((n % 300) as i16 * 10).to_le_bytes())
            .collect();
        let pcm = Pcm {
            rate: 22050,
            channels: 1,
            data: &bytes,
            samples,
        };
        pad_wav(&pcm, 30).unwrap().0
    }
    fn scripted(start: f64, duration: f64, text: &str) -> Clip {
        let mut c = Clip::new("Scenes", start, duration, "A title");
        c.narration = Some(text.into());
        c
    }
    #[test]
    fn scoped_script_metadata_and_split() {
        let mut p = Project::default();
        let old = Clip::new("Scenes", 0., 2., "Legacy");
        assert!(
            serde_json::to_value(&old)
                .unwrap()
                .get("narration")
                .is_none()
        );
        let c = scripted(0., 2., "A supplied exact script.");
        p.clips.push(c.clone());
        assert!(p.validate().is_ok());
        let restored: Project = serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
        assert_eq!(restored, p);
        let split = p
            .apply(crate::model::Command::Split {
                id: c.id.clone(),
                at: 1.,
            })
            .unwrap();
        assert_eq!(split.clips[0].narration, c.narration);
        assert!(split.clips[1].narration.is_none());
        for (start, end) in [(0.5, 2.), (0., 1.5), (0.5, 1.5)] {
            let trimmed = p
                .apply(crate::model::Command::Trim {
                    id: c.id.clone(),
                    start,
                    end,
                })
                .unwrap();
            assert_eq!(trimmed.clips[0].narration, c.narration);
            assert_eq!(trimmed.clips[0].start, start);
            assert_eq!(trimmed.clips[0].duration, end - start);
        }
        let mut bad = p.clone();
        bad.clips[0].track = "Media".into();
        assert!(bad.validate().is_err());
        let mut bad = p;
        bad.clips[0].narration = Some("bad\nscript".into());
        assert!(bad.validate().is_err());
    }
    #[test]
    fn collect_exact_bounded_order_and_no_voice_overlap() {
        let mut p = Project::default();
        p.clips.push(scripted(4., 2., "Second supplied statement."));
        p.clips.push(scripted(0., 2., "First supplied statement."));
        let cues = collect_cues(&p).unwrap();
        assert_eq!((cues[0].start_frame, cues[0].end_frame), (0, 60));
        assert_eq!(cues[0].text, "First supplied statement.");
        assert_eq!(cues[1].start_frame, 120);
        let mut v = Clip::new("Voice", 2.1, 0.5, "Non-overlap");
        p.clips.push(v.clone());
        assert!(check_existing_voice(&p, &cues).is_ok());
        v.start = 4.1;
        p.clips.push(v);
        assert!(check_existing_voice(&p, &cues).is_err());
        p.clips.push(scripted(1., 1., "Overlapping cue."));
        assert!(collect_cues(&p).is_err());
        let mut p = Project::default();
        assert!(collect_cues(&p).is_err());
        for i in 0..13 {
            p.clips.push(scripted(i as f64, 1., "A short cue."));
        }
        assert!(collect_cues(&p).is_err());
        let mut p = Project::default();
        for i in 0..5 {
            p.clips.push(scripted(i as f64, 1., &"x".repeat(450)));
        }
        assert!(collect_cues(&p).is_err());
        let mut p = Project::default();
        p.duration = 90.;
        p.clips.push(scripted(0., 61., "Long scene range."));
        assert!(collect_cues(&p).is_err());
    }
    #[test]
    fn actual_pcm_and_frame_padding() {
        let wav = synthetic(22051);
        let p = parse_wav(&wav).unwrap();
        assert_eq!(p.rate, 22050);
        assert_eq!(p.samples, 22785);
        let (again, frames, prov) = pad_wav(&p, 30).unwrap();
        assert_eq!(frames, 31);
        assert_eq!(again, wav);
        assert!(prov.synthetic);
        let mut bad = wav.clone();
        bad.truncate(100);
        assert!(parse_wav(&bad).is_err());
        let mut silent = wav;
        silent[44..].fill(0);
        assert!(parse_wav(&silent).is_err());
    }
    #[test]
    fn cloud_requires_explicit_consent_and_legacy_defaults_local() {
        assert!(
            engine_config(VoiceEngine::Elevenlabs, false)
                .err()
                .unwrap()
                .contains("Explicitly confirm")
        );
        let request:Request=serde_json::from_value(json!({"request_id":"abc","project_id":"abc","revision":0,"text":"test","start_frame":0,"end_frame":30})).unwrap();
        assert_eq!(request.engine, VoiceEngine::Piper);
        assert!(!request.cloud_consent);
    }
    #[test]
    fn exact_input_and_scope() {
        let p = Project::default();
        assert!(scope(&p, 0, 900).is_ok());
        assert!(scope(&p, 900, 901).is_err());
        assert!(valid_text("Exactly this text, please.").is_ok());
        assert!(valid_text("a\nb").is_err());
        assert!(valid_text(&"x".repeat(501)).is_err());
        let mut a = p;
        let mut voice = Clip::new("Voice", 2., 1., "old");
        voice.asset_id = "x".into();
        a.clips.push(voice);
        assert!(overlaps(&a, 1.8, 0.3));
        assert!(!overlaps(&a, 3., 0.5));
    }
}
