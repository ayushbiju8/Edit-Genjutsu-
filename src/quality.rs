//! Bounded local decoded-video audit. Aesthetic flags are advisory, never
//! treated as evidence of corruption or as a reason to reject a valid edit.
use crate::creative_qa::DipWindow;
use serde::Serialize;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

const W: usize = 64;
const H: usize = 114;
const FRAME: usize = W * H;
const MAX_FRAMES: usize = 240;
const FPS: u32 = 2;

#[derive(Debug, Serialize, PartialEq)]
pub struct SampledMotion {
    pub mean_change_gray_255: f64,
    pub median_change_gray_255: f64,
    pub p90_change_gray_255: f64,
    pub longest_low_change_span_seconds: f64,
    pub near_black_samples_near_planned_black_dips: usize,
    pub near_black_samples_outside_planned_black_dips: usize,
}
#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum VideoAudit {
    Sampled {
        sampled_frames: usize,
        sample_fps: u32,
        near_black_frames: usize,
        near_uniform_frames: usize,
        low_change_pairs: usize,
        motion: SampledMotion,
    },
    Unavailable {
        reason: String,
    },
    DecodeError,
}

fn analyze(pixels: &[u8], dips: &[DipWindow]) -> VideoAudit {
    if pixels.is_empty() || pixels.len() % FRAME != 0 || pixels.len() > FRAME * MAX_FRAMES {
        return VideoAudit::Unavailable {
            reason: "No complete audit samples".into(),
        };
    }
    let mut dark = 0;
    let mut uniform = 0;
    let mut alike = 0;
    let mut previous: Option<&[u8]> = None;
    let mut deltas = Vec::new();
    let mut consecutive_low = 0;
    let mut longest_low = 0;
    let mut near_dip = 0;
    for (index, frame) in pixels.chunks_exact(FRAME).enumerate() {
        let n = FRAME as f64;
        let sum = frame.iter().map(|&b| b as f64).sum::<f64>();
        let mean = sum / n;
        let variance = frame
            .iter()
            .map(|&b| (b as f64 - mean).powi(2))
            .sum::<f64>()
            / n;
        if mean <= 12. && frame.iter().filter(|&&b| b <= 24).count() * 100 >= FRAME * 97 {
            dark += 1;
            // fps=2 sampling selects/rounds source PTS. A half-sample tolerance
            // is deliberately approximate, not a frame-level causal claim.
            let t = index as f64 / FPS as f64;
            let slack = 0.5 / FPS as f64 + 1. / 24.;
            if dips.iter().any(|d| {
                d.kind == "black" && t >= d.start_seconds - slack && t <= d.end_seconds + slack
            }) {
                near_dip += 1;
            }
        }
        if variance < 9. {
            uniform += 1;
        }
        if let Some(prev) = previous {
            let mad = frame
                .iter()
                .zip(prev)
                .map(|(&a, &b)| a.abs_diff(b) as usize)
                .sum::<usize>() as f64
                / n;
            deltas.push(mad);
            if mad < 1.5 {
                alike += 1;
                consecutive_low += 1;
                longest_low = longest_low.max(consecutive_low);
            } else {
                consecutive_low = 0;
            }
        }
        previous = Some(frame);
    }
    let round = |n: f64| (n * 1000.).round() / 1000.;
    let mean = deltas.iter().sum::<f64>() / deltas.len().max(1) as f64;
    deltas.sort_by(f64::total_cmp);
    let median = if deltas.is_empty() {
        0.
    } else if deltas.len() % 2 == 0 {
        (deltas[deltas.len() / 2 - 1] + deltas[deltas.len() / 2]) / 2.
    } else {
        deltas[deltas.len() / 2]
    };
    let p90 = deltas
        .get((deltas.len() as f64 * 0.9).ceil() as usize - usize::from(!deltas.is_empty()))
        .copied()
        .unwrap_or(0.);
    VideoAudit::Sampled {
        sampled_frames: pixels.len() / FRAME,
        sample_fps: FPS,
        near_black_frames: dark,
        near_uniform_frames: uniform,
        low_change_pairs: alike,
        motion: SampledMotion {
            mean_change_gray_255: round(mean),
            median_change_gray_255: round(median),
            p90_change_gray_255: round(p90),
            longest_low_change_span_seconds: longest_low as f64 / FPS as f64,
            near_black_samples_near_planned_black_dips: near_dip,
            near_black_samples_outside_planned_black_dips: dark - near_dip,
        },
    }
}
pub async fn inspect(path: &Path, dips: &[DipWindow]) -> VideoAudit {
    // Decode the actual final H.264 file, not preview pixels. Grayscale
    // sampling is bounded (maximum 1.8 MB stdout, two decode threads).
    // Timeout is advisory on older slow systems.
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-v",
        "error",
        "-xerror",
        "-nostdin",
        "-threads",
        "2",
        "-i",
    ])
    .arg(path)
    .args([
        "-map",
        "0:v:0",
        "-an",
        "-sn",
        "-dn",
        "-filter_threads",
        "1",
        "-vf",
        "fps=2,scale=64:114,format=gray",
        "-frames:v",
        "240",
        "-pix_fmt",
        "gray",
        "-threads:v",
        "1",
        "-f",
        "rawvideo",
        "pipe:1",
    ])
    .kill_on_drop(true);
    match timeout(Duration::from_secs(35), cmd.output()).await {
        Ok(Ok(o)) if o.status.success() => analyze(&o.stdout, dips),
        Ok(Ok(_)) => VideoAudit::DecodeError,
        Ok(Err(_)) => VideoAudit::Unavailable {
            reason: "Could not start local audit decoder".into(),
        },
        Err(_) => VideoAudit::Unavailable {
            reason: "Audit decode timed out; frame-count check passed".into(),
        },
    }
}
impl VideoAudit {
    pub fn summary(&self) -> String {
        match self {
            Self::Sampled {
                sampled_frames,
                near_black_frames,
                near_uniform_frames,
                low_change_pairs,
                motion,
                ..
            } => format!(
                "Visual audit: {sampled_frames} decoded samples, {near_black_frames} near-black, {near_uniform_frames} near-uniform, {low_change_pairs} low-change pairs; longest low-change span {:.1}s (2Hz advisory)",
                motion.longest_low_change_span_seconds
            ),
            Self::Unavailable { reason } => format!("Visual audit unavailable: {reason}"),
            Self::DecodeError => "Visual audit failed: encoded video did not decode".into(),
        }
    }
    pub fn creative_advisories(&self) -> Vec<String> {
        match self {
            Self::Sampled { motion, .. } => {
                let mut out = Vec::new();
                if motion.longest_low_change_span_seconds >= 3. {
                    out.push(format!("Decoded 2Hz samples contain a {:.1}s low-change span. Review pacing or intentional holds; sampled luminance cannot prove duplicate frames.",motion.longest_low_change_span_seconds));
                }
                if motion.near_black_samples_outside_planned_black_dips > 0 {
                    out.push(format!("{} near-black samples lie outside approximate planned black-dip windows. Review whether these are intentional low-light/black frames.",motion.near_black_samples_outside_planned_black_dips));
                }
                out
            }
            _ => vec![],
        }
    }
}

// Read-only AAC diagnostics at the native sample rate/channel layout. We use
// streaming floating-point PCM to avoid clipping decoder overshoots to int PCM
// or retaining original audio content. These are sample metrics, not LUFS,
// true peak, an inaudibility claim, or a pass/fail quality score.
const MAX_AUDIO_SECONDS: f64 = 120.5;
const NEAR_SILENT_RMS: f64 = 0.003162277660168379; // -50 dBFS
#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AudioAudit {
    Measured {
        scheduled_audible_audio: bool,
        sample_rate_hz: u32,
        channels: u32,
        decoded_duration_seconds: f64,
        expected_duration_seconds: f64,
        duration_delta_seconds: f64,
        sample_peak_linear: f64,
        sample_peak_dbfs: Option<f64>,
        at_or_above_full_scale_samples: u64,
        measured_windows: u64,
        active_windows: u64,
        near_silent_windows: u64,
        near_silent_threshold_dbfs: i32,
        nominal_window_seconds: f64,
    },
    NoAudioStream { scheduled_audible_audio: bool },
    Unavailable { scheduled_audible_audio: bool, reason: String },
}
fn unavailable_audio(expected: bool, reason: &str) -> AudioAudit {
    AudioAudit::Unavailable { scheduled_audible_audio: expected, reason: reason.into() }
}
#[derive(Default)]
struct AudioSamples {
    peak: f64, sum_sq: f64, total: u64, window: u64, active: u64,
    near_silent: u64, over: u64,
}
impl AudioSamples {
    fn sample(&mut self, value: f32, window_samples: u64) -> Result<(), ()> {
        if !value.is_finite() { return Err(()); }
        let sample = f64::from(value).abs();
        self.peak = self.peak.max(sample);
        self.over += u64::from(sample >= 1.);
        self.sum_sq += sample * sample;
        self.window += 1;
        self.total += 1;
        if self.window >= window_samples { self.flush(); }
        Ok(())
    }
    fn flush(&mut self) {
        if self.window == 0 { return; }
        if (self.sum_sq / self.window as f64).sqrt() <= NEAR_SILENT_RMS {
            self.near_silent += 1;
        } else { self.active += 1; }
        self.window = 0;
        self.sum_sq = 0.;
    }
    fn finish(mut self, rate:u32, channels:u32, expected:bool, duration:f64) -> AudioAudit {
        if self.total == 0 || self.total % u64::from(channels) != 0 {
            return unavailable_audio(expected, "No complete decoded audio samples");
        }
        self.flush();
        let decoded = self.total as f64 / f64::from(rate) / f64::from(channels);
        let round = |v:f64| (v*1000.).round()/1000.;
        AudioAudit::Measured {
            scheduled_audible_audio:expected, sample_rate_hz:rate, channels,
            decoded_duration_seconds:round(decoded),
            expected_duration_seconds:duration, duration_delta_seconds:round(decoded-duration),
            sample_peak_linear:self.peak,
            sample_peak_dbfs:(self.peak>0.).then(|| round(20.*self.peak.log10())),
            at_or_above_full_scale_samples:self.over,
            measured_windows:self.active+self.near_silent, active_windows:self.active,
            near_silent_windows:self.near_silent, near_silent_threshold_dbfs:-50,
            nominal_window_seconds:0.25,
        }
    }
}
pub async fn inspect_audio(path:&Path, scheduled_audible_audio:bool, duration:f64) -> AudioAudit {
    let expected=scheduled_audible_audio;
    if !duration.is_finite() || duration <= 0. || duration>120. {
        return unavailable_audio(expected, "Unsupported audio audit duration");
    }
    // Distinguish successful stream absence from a failed probe.
    let mut probe=Command::new("ffprobe");
    probe.args(["-v","error","-select_streams","a:0","-show_entries","stream=sample_rate,channels","-of","json"])
        .arg(path).kill_on_drop(true);
    let parsed=match timeout(Duration::from_secs(10),probe.output()).await {
        Ok(Ok(o)) if o.status.success()=>serde_json::from_slice::<serde_json::Value>(&o.stdout).ok(),
        _=>None,
    };
    let Some(streams)=parsed.as_ref().and_then(|v|v["streams"].as_array()) else {
        return unavailable_audio(expected, "Final audio stream probe failed or timed out");
    };
    let Some(stream)=streams.first() else {return AudioAudit::NoAudioStream {scheduled_audible_audio:expected};};
    let Some(rate)=stream["sample_rate"].as_str().and_then(|v|v.parse::<u32>().ok()).filter(|r|(8000..=192000).contains(r)) else {
        return unavailable_audio(expected, "Unsupported decoded sample rate");
    };
    let Some(channels)=stream["channels"].as_u64().filter(|v|(1..=8).contains(v)).map(|v|v as u32) else {
        return unavailable_audio(expected, "Unsupported decoded channel count");
    };
    // A quarter-second window with a final partial window. Analysis is across
    // channels independently (no canceling stereo downmix), bounded by duration
    // and streaming a modest chunk regardless of sample rate.
    let window_samples=u64::from((rate/4)*channels);
    let cap=(MAX_AUDIO_SECONDS*f64::from(rate)*f64::from(channels)).ceil() as u64;
    let mut cmd=Command::new("ffmpeg");
    cmd.args(["-hide_banner","-v","error","-xerror","-nostdin","-threads","2","-i"])
        .arg(path).args(["-map","0:a:0","-vn","-sn","-dn","-c:a","pcm_f32le","-f","f32le","pipe:1"])
        .stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let Ok(mut child)=cmd.spawn() else {return unavailable_audio(expected,"Could not start final audio decoder");};
    let Some(mut stdout)=child.stdout.take() else {return unavailable_audio(expected,"No final audio decoder output");};
    match timeout(Duration::from_secs(35),async {
        let mut state=AudioSamples::default();
        let mut buffer=[0u8;16*1024+3];let mut tail=0usize;
        loop {
            let n=stdout.read(&mut buffer[tail..]).await.map_err(|_|())?;
            if n==0 {break;}
            let bytes=n+tail;
            for sample in buffer[..bytes-bytes%4].chunks_exact(4) {
                if state.total>=cap {return Err(());}
                state.sample(f32::from_le_bytes(sample.try_into().map_err(|_|())?),window_samples)?;
            }
            tail=bytes%4;
            buffer.copy_within(bytes-tail..bytes,0);
        }
        if tail!=0 || !child.wait().await.map_err(|_|())?.success(){return Err(());}
        Ok(state.finish(rate,channels,expected,duration))
    }).await {
        Ok(Ok(audit))=>audit,
        Ok(Err(_))=>unavailable_audio(expected,"Final audio decoder failed or exceeded its sample bound"),
        Err(_)=>unavailable_audio(expected,"Final audio decode timed out"),
    }
}
impl AudioAudit {
    pub fn summary(&self)->String {
        match self {
            Self::Measured{decoded_duration_seconds,sample_peak_dbfs,active_windows,measured_windows,..}=>format!(
                "Audio audit: decoded {:.2}s; sample peak {}; {active_windows}/{measured_windows} active 250ms windows (advisory)",
                decoded_duration_seconds,sample_peak_dbfs.map(|p|format!("{p:.1} dBFS")).unwrap_or_else(||"silence".into())),
            Self::NoAudioStream{scheduled_audible_audio:false}=>"Audio audit: no audio stream; no audible audio scheduled".into(),
            Self::NoAudioStream{scheduled_audible_audio:true}=>"Audio audit: no audio stream; audible audio scheduled".into(),
            Self::Unavailable{reason,..}=>format!("Audio audit unavailable: {reason}"),
        }
    }
    pub fn advisories(&self)->Vec<String> {
        match self {
            Self::Measured{scheduled_audible_audio,active_windows,duration_delta_seconds,at_or_above_full_scale_samples,..}=>{
                let mut a=vec![];
                if *scheduled_audible_audio && *active_windows==0 {
                    a.push("Audio was scheduled at nonzero gain, but every decoded 250ms window is at or below -50 dBFS RMS. Check intended silence, source, and gain.".into());
                }
                if duration_delta_seconds.abs()>0.10 {
                    a.push(format!("Decoded audio duration differs from timeline by {:+.2}s. Review alignment (includes AAC delay/padding).",duration_delta_seconds));
                }
                if *at_or_above_full_scale_samples>0 {
                    a.push(format!("{at_or_above_full_scale_samples} decoded audio samples reach or exceed full scale. Check peak headroom; this is not measured true peak or proof of audible clipping."));
                }
                a
            }
            Self::NoAudioStream{scheduled_audible_audio:true}=>vec!["No final audio stream despite audio scheduled at nonzero gain. Review source and export.".into()],
            _=>vec![],
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn audio_windows_peak_and_intentional_silence_are_distinct() {
        let mut samples=AudioSamples::default();
        for x in [0.,0.,0.0001,0.0001,0.2,-0.4,1.03,0.] {
            samples.sample(x,2).unwrap();
        }
        let report=samples.finish(8,1,true,1.);
        let AudioAudit::Measured{active_windows,near_silent_windows,sample_peak_dbfs,at_or_above_full_scale_samples,..}=report else{panic!()};
        assert_eq!((active_windows,near_silent_windows,at_or_above_full_scale_samples),(2,2,1));
        assert!(sample_peak_dbfs.unwrap()>0.);
        assert_eq!(report.advisories().len(),1);
        let muted=AudioAudit::NoAudioStream{scheduled_audible_audio:false};
        assert!(muted.advisories().is_empty());
        let missing=AudioAudit::NoAudioStream{scheduled_audible_audio:true};
        assert_eq!(missing.advisories().len(),1);
        let mut quiet=AudioSamples::default();
        for _ in 0..8{quiet.sample(0.0001,2).unwrap();}
        assert_eq!(quiet.finish(8,1,true,1.).advisories().len(),1);
    }

    #[tokio::test]
    async fn real_aac_decode_preserves_duration_and_detects_quiet_vs_active() {
        let dir=std::env::temp_dir().join(format!("eg-audio-qa-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        for (name,volume,expected) in [("active",1.,true),("mute",0.,false),("quiet",0.0001,true)] {
            let file=dir.join(format!("{name}.mp4"));
            let status=Command::new("ffmpeg").args(["-y","-v","error","-f","lavfi","-i","sine=f=440:d=1:r=44100","-af",&format!("volume={volume}"),"-c:a","aac","-b:a","96k"]).arg(&file).status().await.unwrap();
            assert!(status.success());
            let report=inspect_audio(&file,expected,1.).await;
            let AudioAudit::Measured{sample_rate_hz,channels,active_windows,near_silent_windows,duration_delta_seconds,..}=report else{panic!("{report:?}")};
            assert_eq!((sample_rate_hz,channels),(44100,1));
            assert!(duration_delta_seconds.abs()<0.10);
            if name=="active"{assert!(active_windows>=4);assert!(report.advisories().is_empty());}
            else{assert_eq!(active_windows,0);assert!(near_silent_windows>=4);assert_eq!(report.advisories().len(),usize::from(expected));}
        }
        let clipped_file=dir.join("over.mp4");
        let status=Command::new("ffmpeg").args(["-y","-v","error","-f","lavfi","-i","aevalsrc=1.3*sin(2*PI*440*t):d=1:s=44100","-c:a","aac","-b:a","160k"]).arg(&clipped_file).status().await.unwrap();
        assert!(status.success());
        let clipping=inspect_audio(&clipped_file,true,1.).await;
        let AudioAudit::Measured{sample_peak_linear,at_or_above_full_scale_samples,..}=clipping else{panic!("{clipping:?}")};
        assert!(sample_peak_linear>1. && at_or_above_full_scale_samples>0);
        assert!(clipping.advisories().iter().any(|s|s.contains("full scale")));
        let file=dir.join("silent.mp4");
        let status=Command::new("ffmpeg").args(["-y","-v","error","-f","lavfi","-i","color=c=purple:s=64x64:r=2:d=1","-an","-c:v","libx264"]).arg(&file).status().await.unwrap();
        assert!(status.success());
        assert_eq!(inspect_audio(&file,false,1.).await,AudioAudit::NoAudioStream{scheduled_audible_audio:false});
        assert_eq!(inspect_audio(&file,true,1.).await,AudioAudit::NoAudioStream{scheduled_audible_audio:true});
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn black_uniform_and_static_are_distinct_advisories() {
        let mut data = vec![0; FRAME * 2];
        let checker = (0..FRAME)
            .map(|i| if i % 2 == 0 { 15 } else { 200 })
            .collect::<Vec<_>>();
        data.extend(&checker);
        data.extend(&checker);
        assert_eq!(
            analyze(&data, &[]),
            VideoAudit::Sampled {
                sampled_frames: 4,
                sample_fps: 2,
                near_black_frames: 2,
                near_uniform_frames: 2,
                low_change_pairs: 2,
                motion: SampledMotion {
                    mean_change_gray_255: 35.833,
                    median_change_gray_255: 0.,
                    p90_change_gray_255: 107.5,
                    longest_low_change_span_seconds: 0.5,
                    near_black_samples_near_planned_black_dips: 0,
                    near_black_samples_outside_planned_black_dips: 2
                }
            }
        );
        assert!(matches!(
            analyze(&[1, 2, 3], &[]),
            VideoAudit::Unavailable { .. }
        ));
    }
    #[test]
    fn sampled_black_near_dip_is_not_mislabeled_as_unplanned() {
        let mut pixels = vec![0; FRAME];
        for i in 1..5 {
            pixels.extend(vec![if i == 2 { 0 } else { 120 }; FRAME]);
        }
        let dips = [DipWindow {
            start_seconds: 0.9,
            end_seconds: 1.1,
            kind: "black",
        }];
        let VideoAudit::Sampled { motion, .. } = analyze(&pixels, &dips) else {
            panic!()
        };
        assert_eq!(motion.near_black_samples_near_planned_black_dips, 1);
        assert_eq!(motion.near_black_samples_outside_planned_black_dips, 1);
        assert!(motion.mean_change_gray_255 > 0.);
    }
}
