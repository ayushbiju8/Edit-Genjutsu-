//! Optional fully local whisper.cpp segment timestamps. No media leaves the machine.
use crate::model::{Asset, Clip};
use serde_json::Value;
use std::{path::Path, time::Duration};
use tokio::{process::Command, time::timeout};

pub fn parse_segments(v: &Value, duration: f64) -> Result<Vec<Clip>, String> {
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
        let start = from.max(0.).min(duration);
        let end = to.min(duration);
        if text.is_empty() || end - start < 1. / 30. || !start.is_finite() || !end.is_finite() {
            continue;
        }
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

pub async fn transcribe(root: &Path, asset: &Asset, duration: f64) -> Result<Vec<Clip>, String> {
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
    let result = async {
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
        )
    }
    .await;
    let _ = tokio::fs::remove_dir_all(tmp).await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn segments_clamp_to_project() {
        let v = serde_json::json!({"transcription":[{"offsets":{"from":1000,"to":2500},"text":"hello"},{"offsets":{"from":2500,"to":6000},"text":"world"}]});
        let c = parse_segments(&v, 3.).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].start, 1.);
        assert_eq!(c[1].duration, 0.5)
    }
}
