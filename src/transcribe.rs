//! Optional fully local whisper.cpp segment timestamps. No media leaves the machine.
use crate::model::{Asset, Clip};
use serde_json::Value;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{process::Command, time::timeout};

pub fn parse_segments(v: &Value, duration: f64, fps: f64) -> Result<Vec<Clip>, String> {
    if !fps.is_finite() || fps <= 0. || !duration.is_finite() || duration <= 0. {
        return Err("Invalid caption frame grid".into());
    }
    let total = (duration * fps + 1e-6).floor() as u64;
    let segments = v["transcription"]
        .as_array()
        .ok_or("Missing whisper transcription segments")?;
    let mut out = Vec::new();
    for segment in segments {
        let from = segment["offsets"]["from"]
            .as_f64()
            .ok_or("Missing segment start")?
            / 1000.;
        let to = segment["offsets"]["to"]
            .as_f64()
            .ok_or("Missing segment end")?
            / 1000.;
        let text = segment["text"].as_str().unwrap_or("").trim();
        if text.is_empty() || !from.is_finite() || !to.is_finite() || to <= from {
            continue;
        }
        let first = (from.max(0.) * fps).round() as u64;
        let last = ((to.max(0.) * fps).round() as u64).min(total);
        if last <= first {
            continue;
        }
        let start = first as f64 / fps;
        let end = last as f64 / fps;
        let mut clip = Clip::new(
            "Captions",
            start,
            end - start,
            &text.chars().take(220).collect::<String>(),
        );
        clip.motion = "rise".into();
        out.push(clip);
    }
    if out.is_empty() {
        return Err("No usable speech segments detected".into());
    }
    Ok(out)
}

async fn wait_cancel(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
pub async fn transcribe(
    root: &Path,
    asset: &Asset,
    duration: f64,
    fps: f64,
    cancel: &AtomicBool,
) -> Result<Vec<Clip>, String> {
    let model = std::env::var("EG_WHISPER_MODEL").map_err(|_| "No whisper model configured")?;
    let binary = std::env::var("EG_WHISPER_BIN").unwrap_or("whisper-cli".into());
    if !Path::new(&model).is_file() {
        return Err("Configured Whisper model file is missing".into());
    }
    let name = asset
        .url
        .strip_prefix("/media/")
        .ok_or("Invalid media path")?;
    if name.contains('/') || name.contains("..") {
        return Err("Invalid media path".into());
    }
    let tmp = root.join(format!("speech-{}", uuid::Uuid::new_v4().simple()));
    tokio::fs::create_dir_all(&tmp)
        .await
        .map_err(|e| e.to_string())?;
    let operation = async {
        let wav = tmp.join("audio.wav");
        let out = tmp.join("speech");
        let r = timeout(
            Duration::from_secs(60),
            Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-i"])
                .arg(root.join("media").join(name))
                .args([
                    "-t",
                    &duration.to_string(),
                    "-ac",
                    "1",
                    "-ar",
                    "16000",
                    "-c:a",
                    "pcm_s16le",
                ])
                .arg(&wav)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .map_err(|_| "Speech audio conversion timed out")?
        .map_err(|e| e.to_string())?;
        if !r.status.success() {
            return Err("Could not decode speech audio".into());
        }
        let r = timeout(
            Duration::from_secs(240),
            Command::new(binary)
                .args(["-m", &model, "-f"])
                .arg(&wav)
                .args(["-l", "auto", "-t", "3", "-ml", "60", "-sow", "-oj", "-of"])
                .arg(&out)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .map_err(|_| "Whisper timed out")?
        .map_err(|e| format!("Whisper CLI unavailable: {e}"))?;
        if !r.status.success() {
            return Err("Whisper exited unsuccessfully".into());
        }
        let data = tokio::fs::read(out.with_extension("json"))
            .await
            .map_err(|e| e.to_string())?;
        parse_segments(
            &serde_json::from_slice(&data).map_err(|e| e.to_string())?,
            duration,
            fps,
        )
    };
    let result = tokio::select! {
       result = operation => result,
       _ = wait_cancel(cancel) => Err("Speech recognition cancelled".into()),
    };
    let _ = tokio::fs::remove_dir_all(tmp).await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn segments_clamp_to_project() {
        let v = serde_json::json!({"transcription":[{"offsets":{"from":1000,"to":2500},"text":"hello"},{"offsets":{"from":2500,"to":6000},"text":"world"}]});
        let c = parse_segments(&v, 3., 30.).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].start, 1.);
        assert_eq!(c[1].duration, 0.5)
    }
    #[test]
    fn caption_timestamps_snap_to_project_frames() {
        let v = serde_json::json!({"transcription":[{"offsets":{"from":119,"to":1450},"text":"original"}]});
        let c = parse_segments(&v, 3., 24.).unwrap();
        assert!((c[0].start * 24. - 3.).abs() < 1e-8);
        assert!(((c[0].start + c[0].duration) * 24. - 35.).abs() < 1e-8);
    }
}
