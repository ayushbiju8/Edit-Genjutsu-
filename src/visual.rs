//! Local, descriptive source inspection. The sampled pixels never leave this
//! process; measurements are not semantic labels, full-video analysis or grading.
use crate::model::Asset;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::{process::Command, time::timeout};

const EDGE: usize = 64;
const PIXELS: usize = EDGE * EDGE;
const BYTES: usize = PIXELS * 3;
const MAX_SAMPLES: usize = 8;
const MAX_CACHE: usize = 32;
const MAX_SOURCE_BYTES: u64 = 200 * 1024 * 1024;
const MAX_PIXELS: u64 = 8_192 * 4_096;
const APERTURE: f64 = 746. / 600.;

#[derive(Clone, Debug, Serialize)]
pub struct Metrics {
    pub mean_luma_pct: f64,
    pub luma_spread_pct: f64,
    pub mean_saturation_pct: f64,
    pub dark_pixels_pct: f64,
    pub bright_pixels_pct: f64,
    pub mean_rgb: [u8; 3],
}
#[derive(Clone, Debug, Serialize)]
pub struct Sample {
    pub requested_time_seconds: f64,
    pub metrics: Metrics,
}
#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub mean_luma_pct: f64,
    pub mean_luma_spread_pct: f64,
    pub mean_saturation_pct: f64,
    pub dark_pixels_pct: f64,
    pub bright_pixels_pct: f64,
    pub mean_rgb: [u8; 3],
    pub mean_sample_rgb_change_pct: Option<f64>,
    pub sampled_change_pairs: usize,
    pub near_uniform_luma_samples: usize,
}
#[derive(Clone, Debug, Serialize)]
pub struct Fit {
    pub mode: &'static str,
    pub cover_crop_pct: f64,
}
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub kind: String,
    pub codec: String,
    pub width: u64,
    pub height: u64,
    pub display_aspect: f64,
    pub rotation_degrees: i32,
    pub frame_rate: Option<f64>,
    pub duration_seconds: Option<f64>,
    pub requested_samples: usize,
    pub decoded_samples: usize,
    pub samples: Vec<Sample>,
    pub summary: Summary,
    pub fit: Fit,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Fingerprint {
    bytes: u64,
    modified: SystemTime,
}
struct Entry {
    id: String,
    fingerprint: Fingerprint,
    report: Report,
}
pub struct Inspector {
    busy: AtomicBool,
    cache: Mutex<VecDeque<Entry>>,
}
pub struct Lease(Arc<Inspector>);
impl Drop for Lease {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::SeqCst)
    }
}
impl Inspector {
    pub fn new() -> Self {
        Self {
            busy: AtomicBool::new(false),
            cache: Mutex::new(VecDeque::new()),
        }
    }
    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }
    pub fn try_begin(self: &Arc<Self>) -> Result<Lease, String> {
        self.busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| "Another visual inspection is active")?;
        Ok(Lease(self.clone()))
    }
    fn cached(&self, id: &str, fingerprint: &Fingerprint) -> Option<Report> {
        let mut cache = self.cache.lock().ok()?;
        let at = cache
            .iter()
            .position(|e| e.id == id && &e.fingerprint == fingerprint)?;
        let e = cache.remove(at)?;
        let report = e.report.clone();
        cache.push_back(e);
        Some(report)
    }
    /// Only previously inspected, still unchanged local assets influence the
    /// deterministic local planner. The fallback uses metadata only, never a full decode during generation.
    pub fn cached_fit(&self, root: &Path, asset: &Asset) -> Option<Fit> {
        let path = source_path(root, asset).ok()?;
        let fingerprint = fingerprint(&path).ok()?;
        self.cached(&asset.id, &fingerprint).map(|r| r.fit)
    }
    pub async fn inspect(&self, root: &Path, asset: &Asset) -> Result<(Report, bool), String> {
        let path = source_path(root, asset)?;
        let before = fingerprint(&path)?;
        if let Some(report) = self.cached(&asset.id, &before) {
            return Ok((report, true));
        }
        let report = timeout(Duration::from_secs(32), inspect_source(&path, asset))
            .await
            .map_err(
                |_| "Local visual inspection exceeded its time limit; try shorter/easier media",
            )??;
        if fingerprint(&path)? != before {
            return Err("Source changed during inspection; retry".into());
        }
        if let Ok(mut cache) = self.cache.lock() {
            cache.retain(|e| e.id != asset.id);
            while cache.len() >= MAX_CACHE {
                cache.pop_front();
            }
            cache.push_back(Entry {
                id: asset.id.clone(),
                fingerprint: before,
                report: report.clone(),
            });
        }
        Ok((report, false))
    }
}
fn source_path(root: &Path, asset: &Asset) -> Result<PathBuf, String> {
    if !["image", "video"].contains(&asset.kind.as_str()) || !crate::proxy::valid_id(&asset.id) {
        return Err("Choose an imported image or video".into());
    }
    let name = asset
        .url
        .strip_prefix("/media/")
        .ok_or("Invalid media path")?;
    if !name.starts_with(&format!("{}.", asset.id))
        || name.contains(['/', '\\'])
        || name.contains("..")
    {
        return Err("Invalid media path".into());
    }
    Ok(root.join("media").join(name))
}
fn fingerprint(path: &Path) -> Result<Fingerprint, String> {
    let m = fs::symlink_metadata(path).map_err(|_| "Imported source unavailable")?;
    if !m.file_type().is_file() || m.len() == 0 || m.len() > MAX_SOURCE_BYTES {
        return Err("Inspection requires a regular source file up to 200 MiB".into());
    }
    Ok(Fingerprint {
        bytes: m.len(),
        modified: m.modified().map_err(|_| "Cannot verify source metadata")?,
    })
}
fn rounded(n: f64) -> f64 {
    (n * 100.).round() / 100.
}
fn pc(n: f64) -> f64 {
    rounded(n * 100.)
}
fn analyze(rgb: &[u8]) -> Result<Metrics, String> {
    if rgb.len() != BYTES {
        return Err("Incomplete visual sample".into());
    }
    let mut lum = 0.;
    let mut lum_sq = 0.;
    let mut sat = 0.;
    let mut dark = 0usize;
    let mut bright = 0usize;
    let mut sum = [0u64; 3];
    for p in rgb.chunks_exact(3) {
        let [r, g, b] = [p[0] as f64 / 255., p[1] as f64 / 255., p[2] as f64 / 255.];
        // Rec.709 luma estimate on decoded gamma-encoded 8-bit RGB, not a
        // calibrated scene luminance reading or perceptual aesthetic score.
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        lum += y;
        lum_sq += y * y;
        let hi = r.max(g).max(b);
        let lo = r.min(g).min(b);
        if hi > 0. {
            sat += (hi - lo) / hi;
        }
        dark += usize::from(y <= 0.12);
        bright += usize::from(y >= 0.9);
        for i in 0..3 {
            sum[i] += p[i] as u64
        }
    }
    let n = PIXELS as f64;
    let mean = lum / n;
    Ok(Metrics {
        mean_luma_pct: pc(mean),
        luma_spread_pct: pc((lum_sq / n - mean * mean).max(0.).sqrt()),
        mean_saturation_pct: pc(sat / n),
        dark_pixels_pct: pc(dark as f64 / n),
        bright_pixels_pct: pc(bright as f64 / n),
        mean_rgb: sum.map(|v| (v as f64 / n).round() as u8),
    })
}
fn sample_times(asset: &Asset) -> Result<Vec<f64>, String> {
    if asset.kind == "image" {
        return Ok(vec![0.]);
    }
    let d = asset.duration;
    if !d.is_finite() || d <= 0. || d > 6. * 60. * 60. {
        return Err("Video inspection supports valid videos up to six hours".into());
    }
    let n = ((d * 2.).ceil() as usize).clamp(1, MAX_SAMPLES);
    Ok((0..n).map(|i| d * i as f64 / n as f64).collect())
}
fn ratio(value: &Value) -> Option<f64> {
    let s = value.as_str()?;
    let (n, d) = s.split_once(':').or_else(|| s.split_once('/'))?;
    let n = n.parse::<f64>().ok()?;
    let d = d.parse::<f64>().ok()?;
    let value = n / d;
    (n > 0. && d > 0. && value.is_finite() && value > 0.).then_some(value)
}
fn fit(aspect: f64) -> Fit { fit_for_aspect(aspect,APERTURE) }
fn fit_for_aspect(aspect:f64,target:f64)->Fit {
    let retained = (aspect / target).min(target / aspect).clamp(0., 1.);
    let crop = (1. - retained) * 100.;
    Fit {
        mode: if crop > 20. { "contain" } else { "cover" },
        cover_crop_pct: rounded(crop),
    }
}
/// A fit-specific word in a local brief disables this optional default.
/// Complex language is not interpreted by a deterministic planner; manual
/// fit and explicit external model effects remain authoritative.
pub fn explicit_fit(brief: &str) -> Option<&'static str> {
    let normalized = brief.to_lowercase().replace(['’', '‘', 'ʼ'], "'");
    let words: Vec<_> = normalized
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if normalized.contains("n't")
        || normalized.contains('?')
        || words.iter().any(|w| {
            [
                "not", "no", "never", "avoid", "without", "except", "or", "either", "instead",
                "whether", "if", "maybe", "keep", "preserve", "refrain", "rather", "other", "than",
                "don't", "dont", "cannot", "cant", "disable", "remove",
            ]
            .contains(w)
        })
    {
        return None;
    }
    let has_cover = words.contains(&"cover");
    let has_contain = words.contains(&"contain");
    if has_cover == has_contain {
        return None;
    }
    let mode = if has_cover { "cover" } else { "contain" };
    // A narrowly recognizable positive setting phrase, not semantic inference
    // from a topic that happens to mention a book cover or a container.
    let targeted = words
        .windows(2)
        .any(|w| w == ["fit", mode] || w == [mode, "fit"])
        || words
            .windows(3)
            .any(|w| w == ["fit", "to", mode] || w == ["fit", "is", mode]);
    targeted.then_some(mode)
}
pub fn permits_automatic_fit(brief: &str) -> bool {
    let normalized = brief.to_lowercase();
    !normalized.contains("full frame")
        && !normalized.contains("full-frame")
        && !normalized.split(|c: char| !c.is_alphanumeric()).any(|w| {
            [
                "fit",
                "fitting",
                "contain",
                "cover",
                "crop",
                "cropped",
                "cropping",
                "uncropped",
                "letterbox",
                "letterboxing",
                "stretch",
                "fill",
                "framing",
                "fullframe",
                "aspect",
                "zoom",
            ]
            .contains(&w)
        })
}

fn formats(kind: &str) -> &'static str {
    if kind == "image" {
        "png_pipe,jpeg_pipe,webp_pipe,image2"
    } else {
        "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm"
    }
}
async fn probe(path: &Path, kind: &str) -> Result<Value, String> {
    let mut cmd = Command::new("ffprobe");
    cmd.args(["-v","error","-protocol_whitelist","file,pipe","-format_whitelist",formats(kind),
        "-probesize","5000000","-analyzeduration","5000000","-select_streams","V:0",
        "-show_entries","stream=codec_name,width,height,sample_aspect_ratio,display_aspect_ratio,avg_frame_rate:stream_side_data=rotation","-of","json"])
        .arg(path).stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    let output = timeout(Duration::from_secs(5), cmd.output())
        .await
        .map_err(|_| "Source metadata probe timed out")?
        .map_err(|_| "Could not start ffprobe")?;
    if !output.status.success() || output.stdout.len() > 16 * 1024 {
        return Err("Could not inspect source metadata".into());
    }
    serde_json::from_slice(&output.stdout).map_err(|_| "Invalid source metadata".into())
}
async fn decode(path: &Path, kind: &str, t: f64) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-v",
        "error",
        "-nostdin",
        "-threads",
        "2",
        "-protocol_whitelist",
        "file,pipe",
        "-format_whitelist",
        formats(kind),
    ]);
    if kind == "video" {
        cmd.args(["-ss", &format!("{t:.6}")]);
    }
    cmd.arg("-i")
        .arg(path)
        .args([
            "-map",
            "0:V:0",
            "-an",
            "-sn",
            "-dn",
            "-filter_threads",
            "1",
            "-vf",
            "scale=64:64:flags=area,format=rgb24",
            "-frames:v",
            "1",
            "-pix_fmt",
            "rgb24",
            "-threads:v",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = timeout(Duration::from_secs(3), cmd.output())
        .await
        .map_err(|_| "Visual sample timed out")?
        .map_err(|_| "Could not start FFmpeg")?;
    if !output.status.success() || output.stdout.len() != BYTES {
        return Err("Requested sample did not decode".into());
    }
    Ok(output.stdout)
}
fn rgb_change(a: &[u8], b: &[u8]) -> f64 {
    pc(a.iter()
        .zip(b)
        .map(|(&x, &y)| x.abs_diff(y) as f64)
        .sum::<f64>()
        / (BYTES as f64 * 255.))
}
struct SourceMetadata {
    width: u64,
    height: u64,
    aspect: f64,
    rotation: i32,
    codec: String,
    frame_rate: Option<f64>,
}
fn source_metadata(info: &Value, kind: &str) -> Result<SourceMetadata, String> {
    let stream = info["streams"]
        .as_array()
        .and_then(|s| s.first())
        .ok_or("No visual stream")?;
    let width = stream["width"]
        .as_u64()
        .filter(|x| *x > 0 && *x <= 8192)
        .ok_or("Source dimensions missing or exceed inspection limit")?;
    let height = stream["height"]
        .as_u64()
        .filter(|x| *x > 0 && *x <= 8192)
        .ok_or("Source dimensions missing or exceed inspection limit")?;
    if width * height > MAX_PIXELS {
        return Err("Source exceeds 32-megapixel inspection limit".into());
    }
    let rotation = stream["side_data_list"]
        .as_array()
        .and_then(|v| v.iter().find_map(|s| s["rotation"].as_i64()))
        .unwrap_or(0) as i32;
    let mut aspect = ratio(&stream["display_aspect_ratio"]).unwrap_or(
        width as f64 / height as f64 * ratio(&stream["sample_aspect_ratio"]).unwrap_or(1.),
    );
    if rotation.rem_euclid(180) == 90 {
        aspect = 1. / aspect
    }
    if !aspect.is_finite() || aspect <= 0. || aspect > 100. || aspect < 0.01 {
        return Err("Invalid display aspect ratio".into());
    }
    let codec = stream["codec_name"]
        .as_str()
        .unwrap_or("unknown")
        .chars()
        .take(40)
        .collect();
    let frame_rate = (kind == "video")
        .then(|| ratio(&stream["avg_frame_rate"]))
        .flatten()
        .filter(|n| *n <= 1000.)
        .map(rounded);
    Ok(SourceMetadata {
        width,
        height,
        aspect,
        rotation,
        codec,
        frame_rate,
    })
}
/// Metadata-only fallback; no decoded pixels or quality samples. At most
/// two seconds per selected unknown source, and caller bounds unique probes.
pub async fn quick_fit(root: &Path, asset: &Asset) -> Result<Fit, String> {quick_fit_for_aspect(root,asset,APERTURE).await}
pub async fn quick_fit_for_aspect(root:&Path,asset:&Asset,target:f64)->Result<Fit,String>{
    if !target.is_finite()||target<=0.||target>10.{return Err("Invalid target aperture".into());}
    let path = source_path(root, asset)?;
    let before = fingerprint(&path)?;
    let info = timeout(Duration::from_secs(2), probe(&path, &asset.kind))
        .await
        .map_err(|_| "Source aspect probe timed out")??;
    let metadata = source_metadata(&info, &asset.kind)?;
    if fingerprint(&path)? != before {
        return Err("Source changed during aspect probe".into());
    }
    Ok(fit_for_aspect(metadata.aspect,target))
}
async fn inspect_source(path: &Path, asset: &Asset) -> Result<Report, String> {
    let info = probe(path, &asset.kind).await?;
    let metadata = source_metadata(&info, &asset.kind)?;
    let times = sample_times(asset)?;
    let mut samples = Vec::new();
    let mut changes = Vec::new();
    let mut previous: Option<Vec<u8>> = None;
    for t in &times {
        // An individual seek can fail on VFR or damaged sources. Report the
        // actual decoded count; never substitute fabricated pixels.
        if let Ok(rgb) = decode(path, &asset.kind, *t).await {
            if let Some(prev) = previous.as_ref() {
                changes.push(rgb_change(prev, &rgb))
            }
            samples.push(Sample {
                requested_time_seconds: rounded(*t),
                metrics: analyze(&rgb)?,
            });
            previous = Some(rgb);
        }
    }
    if samples.is_empty() {
        return Err("No requested visual samples decoded locally".into());
    }
    let n = samples.len() as f64;
    let avg =
        |f: fn(&Metrics) -> f64| rounded(samples.iter().map(|s| f(&s.metrics)).sum::<f64>() / n);
    let mean_rgb = std::array::from_fn(|i| {
        (samples
            .iter()
            .map(|s| s.metrics.mean_rgb[i] as f64)
            .sum::<f64>()
            / n)
            .round() as u8
    });
    let summary = Summary {
        mean_luma_pct: avg(|m| m.mean_luma_pct),
        mean_luma_spread_pct: avg(|m| m.luma_spread_pct),
        mean_saturation_pct: avg(|m| m.mean_saturation_pct),
        dark_pixels_pct: avg(|m| m.dark_pixels_pct),
        bright_pixels_pct: avg(|m| m.bright_pixels_pct),
        mean_rgb,
        mean_sample_rgb_change_pct: (!changes.is_empty())
            .then(|| rounded(changes.iter().sum::<f64>() / changes.len() as f64)),
        sampled_change_pairs: changes.len(),
        near_uniform_luma_samples: samples
            .iter()
            .filter(|s| s.metrics.luma_spread_pct < 3.)
            .count(),
    };
    Ok(Report {
        kind: asset.kind.clone(),
        codec: metadata.codec,
        width: metadata.width,
        height: metadata.height,
        display_aspect: rounded(metadata.aspect),
        rotation_degrees: metadata.rotation,
        frame_rate: metadata.frame_rate,
        duration_seconds: (asset.kind == "video").then_some(rounded(asset.duration)),
        requested_samples: times.len(),
        decoded_samples: samples.len(),
        samples,
        summary,
        fit: fit(metadata.aspect),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn measurements_and_change() {
        let black = vec![0; BYTES];
        let white = vec![255; BYTES];
        let x = analyze(&black).unwrap();
        assert_eq!(x.mean_luma_pct, 0.);
        assert_eq!(x.dark_pixels_pct, 100.);
        assert_eq!(x.mean_saturation_pct, 0.);
        let x = analyze(&white).unwrap();
        assert_eq!(x.bright_pixels_pct, 100.);
        assert_eq!(rgb_change(&black, &white), 100.);
        let red = [255, 0, 0].repeat(PIXELS);
        let x = analyze(&red).unwrap();
        assert!((x.mean_luma_pct - 21.26).abs() < 0.01);
        assert_eq!(x.mean_saturation_pct, 100.);
        assert_eq!(x.mean_rgb, [255, 0, 0]);
        assert!(analyze(&[0, 1, 2]).is_err());
    }
    #[test]
    fn fit_is_descriptive_and_respects_explicit_cues() {
        assert_eq!(fit_for_aspect(9./16.,9./16.).mode,"cover");
        assert_eq!(fit_for_aspect(16./9.,9./16.).mode,"contain");
        assert!(fit_for_aspect(16./9.,9./16.).cover_crop_pct>68.);
        assert_eq!(fit(4.).mode, "contain");
        assert_eq!(fit(0.5).mode, "contain");
        assert_eq!(fit(1.25).mode, "cover");
        assert!(fit(4.).cover_crop_pct > 60.);
        assert!(permits_automatic_fit("Tell the story"));
        assert!(!permits_automatic_fit("Keep cover fit"));
        assert!(!permits_automatic_fit("Do not crop"));
        assert_eq!(explicit_fit("Use contain fit."), Some("contain"));
        assert_eq!(explicit_fit("Set fit to cover."), Some("cover"));
        assert_eq!(explicit_fit("Do not use contain fit."), None);
        assert_eq!(explicit_fit("Cover of a book."), None);
        assert_eq!(explicit_fit("Cover fit or contain fit."), None);
    }
}
