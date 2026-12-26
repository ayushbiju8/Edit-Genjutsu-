//! Bounded local decoded-video audit. Aesthetic flags are advisory, never
//! treated as evidence of corruption or as a reason to reject a valid edit.
use crate::creative_qa::DipWindow;
use serde::Serialize;
use std::{path::Path, time::Duration};
use tokio::{process::Command, time::timeout};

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
#[cfg(test)]
mod tests {
    use super::*;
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
