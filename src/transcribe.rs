//! Optional local Whisper segment and validated token/word timestamps.
use crate::model::{Asset, Clip};
use serde::Deserialize;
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

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CaptionMode {
    #[default]
    Segment,
    Word,
}
pub struct Transcript {
    pub clips: Vec<Clip>,
    pub actual: CaptionMode,
}
#[derive(Debug)]
struct TimedGroup {
    text: String,
    first: u64,
    last: u64,
}
fn is_control(text: &str) -> bool {
    let text = text.trim();
    (text.starts_with("[_") && text.ends_with("]"))
        || (text.starts_with("<|") && text.ends_with("|>"))
}
fn norm(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Full JSON offsets come from Whisper in milliseconds. BPE fragments without
/// leading whitespace belong to the same word; punctuation retains its text.
/// A token containing several words remains an indivisible timed group.
/// We never subdivide a duration or invent offsets.
pub fn parse_words(v: &Value, duration: f64, fps: f64) -> Result<Vec<Clip>, String> {
    if !fps.is_finite() || fps <= 0. || !duration.is_finite() || duration <= 0. {
        return Err("Invalid caption frame grid".into());
    }
    let total = (duration * fps + 1e-6).floor() as u64;
    let segments = v["transcription"]
        .as_array()
        .ok_or("Missing Whisper segments")?;
    let mut groups: Vec<TimedGroup> = vec![];
    for segment in segments {
        let original = segment["text"].as_str().unwrap_or("").trim();
        if original.is_empty() {
            continue;
        }
        let tokens = segment["tokens"]
            .as_array()
            .ok_or("Whisper did not return token timestamps")?;
        let sf = segment["offsets"]["from"]
            .as_f64()
            .ok_or("Missing segment start")?;
        let st = segment["offsets"]["to"]
            .as_f64()
            .ok_or("Missing segment end")?;
        if !sf.is_finite() || !st.is_finite() || sf < 0. || st <= sf {
            return Err("Invalid segment timestamps".into());
        }
        let mut words: Vec<TimedGroup> = vec![];
        let mut reconstructed = String::new();
        let mut current: Option<TimedGroup> = None;
        let mut preceding_end = sf;
        let mut gap_space = false;
        for token in tokens {
            let text = token["text"].as_str().ok_or("Missing token text")?;
            if text.is_empty() || is_control(text) {
                continue;
            }
            reconstructed.push_str(text);
            if text.trim().is_empty() {
                gap_space = true;
                continue;
            }
            let trimmed = text.trim();
            let first_word = text.chars().next().is_some_and(char::is_whitespace) || gap_space;
            gap_space = text.chars().last().is_some_and(char::is_whitespace);
            let punctuation = trimmed
                .chars()
                .all(|c| c.is_ascii_punctuation() || "。！？、，…—–’“”".contains(c));
            // A punctuation-only token may have no elapsed speech interval.
            // Keep it on the existing group without fabricating timing.
            let from = token["offsets"]["from"].as_f64();
            let to = token["offsets"]["to"].as_f64();
            if punctuation && current.is_some() && (from.is_none() || to.is_none() || to <= from) {
                current.as_mut().unwrap().text.push_str(trimmed);
                continue;
            }
            let from = from.ok_or("Missing word token start")?;
            let to = to.ok_or("Missing word token end")?;
            // Permit small token/segment boundary discrepancies, but reject
            // negative/missing/nonpositive timestamps or backward movement.
            if !from.is_finite()
                || !to.is_finite()
                || from < 0.
                || to <= from
                || from < sf - 100.
                || to > st + 100.
                || from + 100. < preceding_end
            {
                return Err("Invalid or non-monotonic word token timestamps".into());
            }
            preceding_end = to.max(preceding_end);
            let a = ((from.max(sf) / 1000.) * fps).round() as u64;
            let b = ((to.min(st) / 1000.) * fps).round() as u64;
            if current.is_some() && !punctuation && first_word {
                words.push(current.take().unwrap());
            }
            if let Some(word) = current.as_mut() {
                if punctuation && first_word {
                    word.text.push(' ');
                }
                word.text.push_str(trimmed);
                word.first = word.first.min(a);
                word.last = word.last.max(b);
            } else {
                current = Some(TimedGroup {
                    text: trimmed.into(),
                    first: a,
                    last: b,
                });
            }
        }
        if let Some(word) = current.take() {
            words.push(word);
        }
        if norm(&reconstructed) != norm(original) || words.is_empty() {
            return Err("Token text did not match transcription segment".into());
        }
        // No invented frame widths: merge very short or overlapping adjacent
        // groups; the resulting bounds still come exclusively from real tokens.
        for mut word in words {
            if word.first >= total {
                continue;
            }
            word.last = word.last.min(total);
            if let Some(last) = groups.last_mut() {
                if word.first < last.last || word.last <= word.first || last.last <= last.first {
                    last.text.push(' ');
                    last.text.push_str(&word.text);
                    last.first = last.first.min(word.first);
                    last.last = last.last.max(word.last);
                    continue;
                }
            }
            groups.push(word);
        }
        if groups.len() > 1200 {
            return Err("Too many word caption groups".into());
        }
    }
    let clips: Vec<_> = groups
        .into_iter()
        .filter(|w| w.last > w.first)
        .map(|word| {
            let mut c = Clip::new(
                "Captions",
                word.first as f64 / fps,
                (word.last - word.first) as f64 / fps,
                &word.text.chars().take(220).collect::<String>(),
            );
            // Word captions often last just a few frames; skip entry animation so
            // the complete recognised word is visible immediately.
            c.motion = "none".into();
            c
        })
        .collect();
    if clips.len() < 2 {
        return Err("No independently timed word groups".into());
    }
    Ok(clips)
}

pub fn parse_transcript(
    v: &Value,
    duration: f64,
    fps: f64,
    requested: CaptionMode,
) -> Result<Transcript, String> {
    if requested == CaptionMode::Word {
        if let Ok(clips) = parse_words(v, duration, fps) {
            return Ok(Transcript {
                clips,
                actual: CaptionMode::Word,
            });
        }
    }
    Ok(Transcript {
        clips: parse_segments(v, duration, fps)?,
        actual: CaptionMode::Segment,
    })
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
    mode: CaptionMode,
    cancel: &AtomicBool,
) -> Result<Transcript, String> {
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
        let run_cli = |json_flag: &'static str| {
            let mut cmd = Command::new(&binary);
            cmd.args(["-m", &model, "-f"])
                .arg(&wav)
                .args([
                    "-l", "auto", "-t", "3", "-ml", "60", "-sow", json_flag, "-of",
                ])
                .arg(&out)
                .kill_on_drop(true);
            async move {
                let r = timeout(Duration::from_secs(180), cmd.output())
                    .await
                    .map_err(|_| "Whisper timed out".to_string())?
                    .map_err(|e| format!("Whisper CLI unavailable: {e}"))?;
                Ok::<bool, String>(r.status.success())
            }
        };
        let flag = if mode == CaptionMode::Word {
            "-ojf"
        } else {
            "-oj"
        };
        let mut used = mode;
        if !run_cli(flag).await? {
            // Older local Whisper CLIs may not support full JSON; try their
            // segment mode once rather than failing the whole edit.
            if mode != CaptionMode::Word || !run_cli("-oj").await? {
                return Err("Whisper exited unsuccessfully".into());
            }
            used = CaptionMode::Segment;
        }
        let data = tokio::fs::read(out.with_extension("json"))
            .await
            .map_err(|e| e.to_string())?;
        parse_transcript(
            &serde_json::from_slice(&data).map_err(|e| e.to_string())?,
            duration,
            fps,
            used,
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
    #[test]
    fn real_offsets_group_bpe_and_punctuation_without_interpolation() {
        let v = serde_json::json!({"transcription":[{
            "text":" A quick fox.", "offsets":{"from":100,"to":1400},
            "tokens":[
                {"text":"[_BEG_]"},
                {"text":" A","offsets":{"from":100,"to":340}},
                {"text":" qu","offsets":{"from":350,"to":500}},
                {"text":"ick","offsets":{"from":500,"to":760}},
                {"text":" fox","offsets":{"from":900,"to":1400}},
                {"text":".","offsets":{"from":1400,"to":1400}}
            ]
        }]});
        let t = parse_transcript(&v, 2., 30., CaptionMode::Word).unwrap();
        assert_eq!(t.actual, CaptionMode::Word);
        assert_eq!(
            t.clips.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
            vec!["A", "quick", "fox."]
        );
        assert!((t.clips[1].start - 11. / 30.).abs() < 1e-8);
        assert!((t.clips[1].start + t.clips[1].duration - 23. / 30.).abs() < 1e-8);
        assert!((t.clips[2].start - 0.9).abs() < 1e-8);
    }
    #[test]
    fn absent_or_invalid_word_offsets_fall_back_to_real_segment() {
        let v = serde_json::json!({"transcription":[{"text":"real speech","offsets":{"from":100,"to":2000},
            "tokens":[{"text":"real","offsets":{"from":100,"to":600}},{"text":" speech"}]}]});
        let t = parse_transcript(&v, 3., 30., CaptionMode::Word).unwrap();
        assert_eq!(t.actual, CaptionMode::Segment);
        assert_eq!(t.clips.len(), 1);
        assert_eq!(t.clips[0].text, "real speech");
    }
}
