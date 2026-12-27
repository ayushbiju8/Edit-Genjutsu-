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
    /// Count of retained, unpadded PCM sample frames. For legacy/unprocessed
    /// audio this is also the raw synthesizer sample count.
    pub original_samples: u64,
    pub padded_samples: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processing: Option<SpeechProcessing>,
}
/// Auditable local-speech preparation. Measurements are centi-dBFS, not
/// integrated loudness or true peak; gain is a single static scalar, no
/// dynamics/tempo/pitch rewriting. Older projects omit this record.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SpeechProcessing {
    pub version:u8,
    pub input_samples:u64,
    pub leading_silence_removed:u64,
    pub trailing_silence_removed:u64,
    pub active_rms_before_cdbfs:i16,
    pub active_rms_after_cdbfs:i16,
    pub sample_peak_before_cdbfs:i16,
    pub sample_peak_after_cdbfs:i16,
    pub gain_cdb:i16,
}
impl Provenance {
    pub(crate) fn valid_processing(&self)->bool {
        let Some(m)=&self.processing else{return true};
        self.engine==VoiceEngine::Piper&&m.version==1
            && m.input_samples>0&&m.input_samples<=60*self.sample_rate as u64
            && m.leading_silence_removed<=self.sample_rate as u64
            && m.trailing_silence_removed<=self.sample_rate as u64
            && self.original_samples.checked_add(m.leading_silence_removed)
                .and_then(|n|n.checked_add(m.trailing_silence_removed))==Some(m.input_samples)
            && (-9600..=0).contains(&m.active_rms_before_cdbfs)
            && (-9600..=0).contains(&m.active_rms_after_cdbfs)
            && (-9600..=0).contains(&m.sample_peak_before_cdbfs)
            && (-9600..=-199).contains(&m.sample_peak_after_cdbfs)
            && (-1807..=603).contains(&m.gain_cdb)
            && m.active_rms_before_cdbfs<=m.sample_peak_before_cdbfs+1
            && m.active_rms_after_cdbfs<=m.sample_peak_after_cdbfs+1
    }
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
        // ONNX Runtime 1DS opt-out must precede initialization. A
        // later Python API toggle can miss the initial telemetry event.
        .env("ORT_DISABLE_TELEMETRY", "1")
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
// Only generated local Piper speech is polished. Two PCM LSBs are
// effectively digital silence (~-84 dBFS); no sample larger than that can
// be removed. Conservative edge guards preserve breath/consonant onsets,
// and internal pauses and all retained frame timing remain unchanged.
const SILENT_LSB:u16=2;
const SPEECH_TARGET_RMS:f64=0.12589254117941673; // -18 dBFS, not LUFS
const SPEECH_PEAK_CEILING:f64=0.7943282347242815; // -2 dBFS sample peak
const MAX_SPEECH_GAIN:f64=2.;
const MIN_SPEECH_GAIN:f64=0.125;
fn sample_amp(sample:&[u8])->f64{
    i16::from_le_bytes([sample[0],sample[1]]) as f64/32768.
}
fn cdbfs(amplitude:f64)->i16 {
    (2000.*amplitude.max(10f64.powf(-96./20.)).log10()).round().clamp(-9600.,0.) as i16
}
fn cdb_gain(gain:f64)->i16{(2000.*gain.log10()).round() as i16}
/// Weighted 20ms block RMS, excluding blocks quieter than −20 dB
/// relative to the strongest block RMS (amplitude gate at 10% of
/// the strongest block), and below -50dBFS absolute. This is explicitly
/// a speech-active amplitude proxy, not ITU-R BS.1770 integrated LUFS.
fn voice_metrics(data:&[u8],rate:u32,channels:u16)->(f64,f64){
    let block_samples=(rate as usize/50).max(1)*channels as usize;
    let mut blocks=Vec::new();let mut peak=0f64;
    for block in data.chunks(block_samples*2){
        let mut squared=0.;let mut count=0usize;
        for sample in block.chunks_exact(2){
            let v=sample_amp(sample);peak=peak.max(v.abs());
            squared+=v*v;count+=1;
        }
        if count>0{blocks.push((squared,count));}
    }
    let strongest=blocks.iter().map(|(sum,n)|sum/(*n as f64)).fold(0f64,f64::max);
    // The relative threshold is 20dB below strongest block RMS.
    let threshold=(strongest*0.01).max(0.003_f64.powi(2));
    let (sum,count)=blocks.iter().filter(|(sum,n)|sum/(*n as f64)>=threshold)
        .fold((0.,0usize),|(s,n),(bs,bn)|(s+bs,n+bn));
    let rms=if count>0{(sum/count as f64).sqrt()}else{strongest.sqrt()};
    (rms,peak)
}
fn polish_pcm(p:&Pcm<'_>)->Result<(Vec<u8>,SpeechProcessing),String>{
    let frame_bytes=p.channels as usize*2;
    let audible=|frame:&[u8]|frame.chunks_exact(2).any(|s|i16::from_le_bytes([s[0],s[1]]).unsigned_abs()>SILENT_LSB);
    let first=p.data.chunks_exact(frame_bytes).position(audible).ok_or("Voiceover produced silent audio")? as u64;
    let last=p.data.chunks_exact(frame_bytes).rposition(audible).ok_or("Voiceover produced silent audio")? as u64;
    let lead_guard=(p.rate as u64*60).div_ceil(1000);
    let tail_guard=(p.rate as u64*100).div_ceil(1000);
    let lead=first.saturating_sub(lead_guard).min(p.rate as u64);
    let tail=(p.samples-last-1).saturating_sub(tail_guard).min(p.rate as u64);
    let retained=p.samples.checked_sub(lead+tail).ok_or("Invalid retained speech length")?;
    if retained==0||retained*20 < p.rate as u64{return Err("Retained speech is shorter than the minimum 0.05 seconds".into());}
    let raw=&p.data[(lead as usize*frame_bytes)..((p.samples-tail) as usize*frame_bytes)];
    let (rms,peak)=voice_metrics(raw,p.rate,p.channels);
    if !rms.is_finite()||rms<=0.||!peak.is_finite()||peak<=0.{return Err("Voiceover produced silent audio".into());}
    // A single static gain avoids pumping and preserves every retained
    // sample's relative timing. Very quiet signals are not boosted above
    // 6dB; high crest-factor cues may remain under the RMS target.
    let gain=(SPEECH_TARGET_RMS/rms).clamp(MIN_SPEECH_GAIN,MAX_SPEECH_GAIN).min(SPEECH_PEAK_CEILING/peak);
    let ceiling=(SPEECH_PEAK_CEILING*32768.).floor() as i32;
    let mut data=Vec::with_capacity(raw.len());
    for sample in raw.chunks_exact(2){
        let raw=i16::from_le_bytes([sample[0],sample[1]]) as f64;
        // Symmetric rounding/clamp only protects against one-LSB floating
        // rounding at the intended peak ceiling; no clipping of speech.
        let v=(raw*gain).round().clamp(-(ceiling as f64),ceiling as f64) as i16;
        data.extend(v.to_le_bytes());
    }
    let (rms_after,peak_after)=voice_metrics(&data,p.rate,p.channels);
    let meta=SpeechProcessing{version:1,input_samples:p.samples,leading_silence_removed:lead,trailing_silence_removed:tail,
        active_rms_before_cdbfs:cdbfs(rms),active_rms_after_cdbfs:cdbfs(rms_after),
        sample_peak_before_cdbfs:cdbfs(peak),sample_peak_after_cdbfs:cdbfs(peak_after),gain_cdb:cdb_gain(gain)};
    Ok((data,meta))
}
fn prepare_voiceover(p:&Pcm<'_>,fps:u32,engine:VoiceEngine)->Result<(Vec<u8>,u32,Provenance),String>{
    if engine!=VoiceEngine::Piper {
        // User-selected cloud audio is not changed; only frame padding.
        let (wav,frames,mut provenance)=pad_wav(p,fps)?;
        provenance.engine=engine;
        return Ok((wav,frames,provenance))
    }
    let (data,processing)=polish_pcm(p)?;
    let retained=Pcm{rate:p.rate,channels:p.channels,samples:(data.len()/(p.channels as usize*2)) as u64,data:&data};
    let (wav,frames,mut provenance)=pad_wav(&retained,fps)?;
    provenance.processing=Some(processing);
    if !provenance.valid_processing(){return Err("Local speech preparation produced invalid provenance".into());}
    Ok((wav,frames,provenance))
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
            processing: None,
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
    let (wav, frames, provenance) = prepare_voiceover(&pcm, fps, req.engine).map_err(err)?;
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
        let (wav, frames, provenance) = prepare_voiceover(&pcm, fps, req.engine).map_err(|e| err(format!("{label}: {e}")))?;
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
    fn pcm_bytes(samples:&[i16])->Vec<u8>{samples.iter().flat_map(|v|v.to_le_bytes()).collect()}
    #[test]
    fn local_polish_preserves_every_retained_frame_and_internal_pause(){
        let rate=48000u32;let lead=24_000usize;let speech=9_600usize;let pause=12_000usize;let tail=33_600usize;
        let mut input=vec![0i16;lead];input.extend((0..speech).map(|i|if i%2==0{6000}else{-6000}));
        input.extend(vec![0;pause]);input.extend((0..speech).map(|i|if i%2==0{21000}else{-21000}));
        input.extend(vec![0;tail]);let raw=pcm_bytes(&input);
        let p=Pcm{rate,channels:1,data:&raw,samples:input.len() as u64};
        let (polished,m)=polish_pcm(&p).unwrap();
        assert_eq!(m.leading_silence_removed,lead as u64-rate as u64*60/1000);
        assert_eq!(m.trailing_silence_removed,tail as u64-rate as u64*100/1000);
        assert_eq!(m.input_samples,p.samples);
        let l=m.leading_silence_removed as usize;let r=input.len()-m.trailing_silence_removed as usize;
        let kept=&input[l..r];let values=polished.chunks_exact(2).map(|b|i16::from_le_bytes([b[0],b[1]])).collect::<Vec<_>>();
        assert_eq!(values.len(),kept.len());
        let gain=10f64.powf(m.gain_cdb as f64/2000.);
        for (&old,&new) in kept.iter().zip(&values){assert!((new as f64-old as f64*gain).abs()<20.);}
        let internal=lead+speech-l;assert!(values[internal..internal+pause].iter().all(|&x|x==0));
        assert!(m.sample_peak_after_cdbfs<=-199);
        let (wav,frames,prov)=prepare_voiceover(&p,30,VoiceEngine::Piper).unwrap();
        assert!(prov.valid_processing());assert_eq!(prov.original_samples,values.len() as u64);
        assert_eq!(prov.padded_samples,frames as u64*1600);
        let parsed=parse_wav(&wav).unwrap();assert_eq!(parsed.data[..polished.len()],polished);
        assert!(parsed.data[polished.len()..].iter().all(|&x|x==0));
        let mut invalid=prov.clone();invalid.processing.as_mut().unwrap().input_samples+=1;assert!(!invalid.valid_processing());
    }
    #[test]
    fn quiet_gain_is_bounded_and_full_scale_peak_is_attenuated(){
        let rate=8000u32;
        for (amplitude,quiet) in [(1000i16,true),(32767i16,false)]{
            let raw=pcm_bytes(&(0..8000).map(|i|if i%2==0{amplitude}else{-amplitude}).collect::<Vec<_>>());
            let p=Pcm{rate,channels:1,data:&raw,samples:8000};
            let (data,m)=polish_pcm(&p).unwrap();
            assert_eq!((m.leading_silence_removed,m.trailing_silence_removed),(0,0));
            assert_eq!(data.len(),raw.len());assert!(m.sample_peak_after_cdbfs<=-199);
            if quiet{assert_eq!(m.gain_cdb,602);assert!(m.active_rms_after_cdbfs>m.active_rms_before_cdbfs);}
            else{assert!(m.gain_cdb<0);assert!((m.active_rms_after_cdbfs+1800).abs()<2);}
        }
        // Silence-only, malformed short, and cloud/legacy PCM are never
        // normalized through this path.
        let raw=vec![0;16000];let silent=Pcm{rate,channels:1,data:&raw,samples:8000};
        assert!(polish_pcm(&silent).is_err());
        let raw=pcm_bytes(&vec![10i16;200]);let short=Pcm{rate,channels:1,data:&raw,samples:200};
        assert!(polish_pcm(&short).is_err());
        let wav=synthetic(22051);let p=parse_wav(&wav).unwrap();
        let (unchanged,_,cloud)=prepare_voiceover(&p,30,VoiceEngine::Elevenlabs).unwrap();
        assert_eq!(unchanged,wav);assert!(cloud.processing.is_none()&&cloud.valid_processing());
        let value=serde_json::to_value(&cloud).unwrap();assert!(value.get("processing").is_none());
        assert_eq!(serde_json::from_value::<Provenance>(value).unwrap(),cloud);
    }
    #[test]
    fn stereo_trim_requires_both_channels_silent_and_caps_edges(){
        let rate=8000;let mut samples=vec![0i16;rate as usize*2*2];
        // A quiet but non-silent right-channel onset must be retained, even
        // while the left channel and remainder of the lead are zero.
        samples.extend([0,3]);samples.extend((0..rate).flat_map(|i|[0,if i%2==0{12000}else{-12000}]));
        samples.extend(vec![0;rate as usize*2*2]);
        let raw=pcm_bytes(&samples);let p=Pcm{rate,channels:2,data:&raw,samples:(samples.len()/2) as u64};
        let (out,m)=polish_pcm(&p).unwrap();
        assert_eq!(m.leading_silence_removed,rate as u64);assert_eq!(m.trailing_silence_removed,rate as u64);
        assert_eq!(out.len(),raw.len()-2*rate as usize*4);
    }
    /// Optional actual installed Piper fixture. Only original synthetic
    /// test text; no user data, downloaded music, or provider calls.
    #[tokio::test]
    async fn actual_local_piper_polish_when_configured(){
        if !available(){println!("Skipping actual Piper fixture: no local configuration");return;}
        let root=std::env::temp_dir().join(format!("eg-piper-polish-{}",Uuid::new_v4().simple()));
        struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        fs::create_dir(&root).unwrap();let _cleanup=Cleanup(root.clone());let scratch=Scratch::create(&root).unwrap();
        let (_tx,rx)=watch::channel(false);
        for (i,text) in ["A clear local fact.","The second observation has a longer sentence. Its pause should stay intact.","Why does this matter? Compare the figures carefully."].iter().enumerate(){
            let wav=synthesis(configured().unwrap(),&scratch.0,text,rx.clone(),SYNTH_TIMEOUT).await.unwrap();
            let raw=parse_wav(&wav).unwrap();let (polished,frames,prov)=prepare_voiceover(&raw,30,VoiceEngine::Piper).unwrap();
            let m=prov.processing.as_ref().unwrap();
            assert_eq!(m.input_samples,raw.samples);assert!(prov.valid_processing());
            assert!(m.sample_peak_after_cdbfs<=-199);assert!(m.gain_cdb<=603);
            assert_eq!(prov.original_samples+m.leading_silence_removed+m.trailing_silence_removed,raw.samples);
            let pcm=parse_wav(&polished).unwrap();assert_eq!(pcm.samples,prov.padded_samples);
            assert!((frames as f64/30.-pcm.samples as f64/pcm.rate as f64).abs()<1./pcm.rate as f64+1e-9);
            println!("Piper cue {}: peak {:.2} -> {:.2} dBFS; active RMS {:.2} -> {:.2} dBFS; trim lead={} tail={} samples; gain {:.2}dB",i+1,m.sample_peak_before_cdbfs as f64/100.,m.sample_peak_after_cdbfs as f64/100.,m.active_rms_before_cdbfs as f64/100.,m.active_rms_after_cdbfs as f64/100.,m.leading_silence_removed,m.trailing_silence_removed,m.gain_cdb as f64/100.);
            if let Some(out)=std::env::var_os("EG_SPEECH_POLISH_EVIDENCE_DIR"){
                let out=PathBuf::from(out);fs::create_dir_all(&out).unwrap();fs::write(out.join(format!("raw-{}.wav",i+1)),&wav).unwrap();fs::write(out.join(format!("polished-{}.wav",i+1)),&polished).unwrap();
                fs::write(out.join(format!("report-{}.json",i+1)),serde_json::to_vec_pretty(m).unwrap()).unwrap();
            }
        }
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
