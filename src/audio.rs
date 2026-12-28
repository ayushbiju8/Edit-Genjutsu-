//! Local audio assignment and bounded clip waveform extraction.
//! FFmpeg decodes imported sound only. No assets or speech leave the machine.
use crate::model::{Asset, Clip};
use serde::Deserialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};
use tokio::{process::Command, sync::Semaphore, time::timeout};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AudioRole {
    Narration,
    Music,
    Sfx,
    Ignore,
}
pub type Assignments = HashMap<String, AudioRole>;

/// Omitted assignments retain the old API's first imported audio behavior;
/// previously generated narration cues and designed sound banks are never reused without selection. An explicit
/// empty mapping means no audio. Explicit roles refer only to current imports.
pub fn assignments<'a>(
    assets: &'a [Asset],
    roles: Option<&Assignments>,
) -> Result<Vec<(&'a Asset, AudioRole)>, String> {
    let Some(roles) = roles else {
        return Ok(assets
            .iter()
            .find(|a| a.kind == "audio" && a.voiceover.is_none() && !crate::shortform::generated_sound_asset(a))
            .map(|a| vec![(a, AudioRole::Narration)])
            .unwrap_or_default());
    };
    for id in roles.keys() {
        if !assets.iter().any(|a| a.id == *id && a.kind == "audio") {
            return Err("Audio assignment references an unavailable audio asset".into());
        }
    }
    let selected: Vec<_> = assets
        .iter()
        .filter_map(|a| {
            roles
                .get(&a.id)
                .filter(|r| **r != AudioRole::Ignore)
                .map(|r| (a, *r))
        })
        .collect();
    if selected
        .iter()
        .filter(|(_, r)| *r == AudioRole::Narration)
        .count()
        > 1
        || selected
            .iter()
            .filter(|(_, r)| *r == AudioRole::Music)
            .count()
            > 1
        || selected
            .iter()
            .filter(|(_, r)| *r == AudioRole::Sfx)
            .count()
            > 8
    {
        return Err("Choose at most one narration, one music bed, and eight sound effects".into());
    }
    Ok(selected)
}

/// Make actual editable timeline clips, with no invented/generated audio.
/// SFX are stacked at evenly spaced scene beats, and all source ranges clamp.
pub fn plan_audio(
    selected: &[(&Asset, AudioRole)],
    duration: f64,
    fps: f64,
    scene_starts: &[f64],
) -> Vec<Clip> {
    if duration <= 0. || fps <= 0. {
        return vec![];
    }
    let mut effect = 0usize;
    let has_voice = selected.iter().any(|(_, r)| *r == AudioRole::Narration);
    selected
        .iter()
        .filter_map(|(asset, role)| {
            let (track, gain, start) = match role {
                AudioRole::Narration => ("Voice", 0.9, 0.),
                AudioRole::Music => ("Music", if has_voice { 0.22 } else { 0.7 }, 0.),
                AudioRole::Sfx => {
                    let start = scene_starts
                        .get(effect % scene_starts.len().max(1))
                        .copied()
                        .unwrap_or(0.);
                    effect += 1;
                    ("SFX", 0.65, start)
                }
                AudioRole::Ignore => return None,
            };
            let available = (duration - start).max(0.);
            let len = if asset.duration.is_finite() && asset.duration > 0. {
                asset.duration.min(available)
            } else {
                available
            };
            let len = (len * fps + 1e-6).floor() / fps;
            if len < 1. / fps - 1e-6 {
                return None;
            }
            let mut c = Clip::new(track, start, len, &asset.name);
            c.asset_id = asset.id.clone();
            c.volume = gain;
            Some(c)
        })
        .collect()
}

/// Filter local-time gain and fades before placing the clip on the timeline.
/// All numeric values are validated by Project::validate before export.
pub fn export_filter(c: &Clip, idx: usize) -> String {
    let mut chain = format!(
        "[{idx}:a]atrim=start={}:duration={},asetpts=PTS-STARTPTS,volume={}",
        c.source_in, c.duration, c.volume
    );
    if c.fade_in > 0. {
        chain.push_str(&format!(",afade=t=in:st=0:d={}:curve=tri", c.fade_in));
    }
    if c.fade_out > 0. {
        chain.push_str(&format!(
            ",afade=t=out:st={}:d={}:curve=tri",
            (c.duration - c.fade_out).max(0.),
            c.fade_out
        ));
    }
    chain.push_str(&format!(
        ",adelay={}:all=1[a{idx}]",
        (c.start * 1000.).round() as u64
    ));
    chain
}
pub fn local_media_path(root: &Path, asset: &Asset) -> Result<PathBuf, String> {
    let name = asset
        .url
        .strip_prefix("/media/")
        .ok_or("Invalid media path")?;
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err("Invalid media path".into());
    }
    Ok(root.join("media").join(name))
}

#[derive(Deserialize)]
pub struct WaveQuery {
    pub start: f64,
    pub duration: f64,
}

const WAVE_SAMPLES: usize = 8000;
const WAVE_BINS: usize = 144;
static DECODERS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(2));

/// Range is limited to the actual clip span (max project length 120s), not
/// the whole input. A second decoder is the upper concurrency bound.
pub async fn waveform(root: &Path, asset: &Asset, q: WaveQuery) -> Result<Vec<f32>, String> {
    if asset.kind != "audio"
        || !q.start.is_finite()
        || q.start < 0.
        || !q.duration.is_finite()
        || !(0.001..=120.01).contains(&q.duration)
        || asset.duration > 0. && q.start + q.duration > asset.duration + 0.06
    {
        return Err("Invalid audio waveform range".into());
    }
    let path = local_media_path(root, asset)?;
    let _slot = timeout(Duration::from_secs(30), DECODERS.acquire())
        .await
        .map_err(|_| "Audio waveform queue timed out")?
        .map_err(|_| "Waveform queue closed")?;
    let r = timeout(
        Duration::from_secs(30),
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-threads",
                "1",
                "-ss",
                &q.start.to_string(),
                "-i",
            ])
            .arg(path)
            .args([
                "-t",
                &q.duration.to_string(),
                "-vn",
                "-ac",
                "1",
                "-ar",
                &WAVE_SAMPLES.to_string(),
                "-f",
                "s16le",
                "pipe:1",
            ])
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| "Waveform decode timed out")?
    .map_err(|e| e.to_string())?;
    if !r.status.success() || r.stdout.len() < 2 {
        return Err("Could not decode waveform audio".into());
    }
    let expected = (q.duration * WAVE_SAMPLES as f64).round() as usize;
    Ok(peak_buckets(&r.stdout, expected))
}

fn peak_buckets(pcm: &[u8], expected: usize) -> Vec<f32> {
    let mut peaks = vec![0.; WAVE_BINS];
    if expected == 0 {
        return peaks;
    }
    for (i, bytes) in pcm.chunks_exact(2).take(expected).enumerate() {
        let amp = i16::from_le_bytes([bytes[0], bytes[1]]).unsigned_abs() as f32 / 32768.;
        let bin = (i * WAVE_BINS / expected).min(WAVE_BINS - 1);
        if amp > peaks[bin] {
            peaks[bin] = amp;
        }
    }
    peaks
}

#[cfg(test)]
mod tests {
    use super::*;
    fn a(id: &str, duration: f64) -> Asset {
        Asset {
            id: id.into(),
            name: id.into(),
            kind: "audio".into(),
            url: format!("/media/{id}.wav"),
            duration,
            source: None,
            voiceover: None,
            efhub_capture: None,
        }
    }
    #[test]
    fn roles_map_to_real_tracks_and_clamped_ranges() {
        let assets = vec![
            a("speech", 4.),
            a("bed", 20.),
            a("effect", 1.2),
            a("skip", 30.),
        ];
        let roles = HashMap::from([
            ("speech".into(), AudioRole::Narration),
            ("bed".into(), AudioRole::Music),
            ("effect".into(), AudioRole::Sfx),
            ("skip".into(), AudioRole::Ignore),
        ]);
        let selected = assignments(&assets, Some(&roles)).unwrap();
        let clips = plan_audio(&selected, 5., 30., &[0., 2.]);
        assert_eq!(
            clips.iter().map(|c| c.track.as_str()).collect::<Vec<_>>(),
            vec!["Voice", "Music", "SFX"]
        );
        assert!((clips[0].duration - 4.).abs() < 1e-6);
        assert!((clips[1].duration - 5.).abs() < 1e-6 && clips[1].volume < clips[0].volume);
        assert_eq!(assignments(&assets, None).unwrap()[0].0.id, "speech");
        assert!(
            assignments(&assets, Some(&HashMap::new()))
                .unwrap()
                .is_empty()
        );
        assert!(
            assignments(
                &assets,
                Some(&HashMap::from([("missing".into(), AudioRole::Sfx)]))
            )
            .is_err()
        );
    }
    #[test]
    fn generated_cues_require_explicit_selection_for_new_edits() {
        let mut cue=a("generated",1.);
        cue.voiceover=Some(crate::voiceover::Provenance{
            engine:crate::voiceover::VoiceEngine::Piper,synthetic:true,sample_rate:16000,channels:1,
            original_samples:16000,padded_samples:16000,processing:None,
        });
        assert!(assignments(&[cue.clone()],None).unwrap().is_empty());
        let assets=vec![cue,a("imported",2.)];
        assert_eq!(assignments(&assets,None).unwrap()[0].0.id,"imported");
        let chosen=assignments(&assets,Some(&HashMap::from([("generated".into(),AudioRole::Narration)]))).unwrap();
        assert_eq!(chosen[0].0.id,"generated");
    }
    #[test]
    fn peak_buckets_preserve_silence_and_negative_full_scale() {
        let mut pcm = vec![0; 288];
        pcm[144..146].copy_from_slice(&i16::MIN.to_le_bytes());
        let peaks = peak_buckets(&pcm, 144);
        assert_eq!(peaks[0], 0.);
        assert_eq!(peaks[72], 1.);
    }
    #[test]
    fn fade_filter_uses_clip_local_time_before_timeline_delay() {
        let mut c = Clip::new("Voice", 2., 5., "speech");
        c.source_in = 1.;
        c.fade_in = 0.6;
        c.fade_out = 1.;
        c.volume = 0.8;
        assert_eq!(
            export_filter(&c, 1),
            "[1:a]atrim=start=1:duration=5,asetpts=PTS-STARTPTS,volume=0.8,afade=t=in:st=0:d=0.6:curve=tri,afade=t=out:st=4:d=1:curve=tri,adelay=2000:all=1[a1]"
        );
        let mut p = crate::model::Project::default();
        p.clips.push(c.clone());
        assert!(p.validate().is_ok());
        let split = p
            .apply(crate::model::Command::Split {
                id: c.id.clone(),
                at: 4.,
            })
            .unwrap();
        assert_eq!(split.clips[0].fade_in, 0.6);
        assert_eq!(split.clips[0].fade_out, 0.);
        assert_eq!(split.clips[1].fade_in, 0.);
        assert_eq!(split.clips[1].fade_out, 1.);
        p.clips[0].fade_in = 5.;
        assert!(p.validate().is_err());
    }
}
