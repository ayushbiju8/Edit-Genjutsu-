//! Bounded local decoded-video audit. Aesthetic flags are advisory, never
//! treated as evidence of corruption or as a reason to reject a valid edit.
use serde::Serialize;
use std::{path::Path, time::Duration};
use tokio::{process::Command, time::timeout};

const W: usize = 64;
const H: usize = 114;
const FRAME: usize = W * H;
const MAX_FRAMES: usize = 240;
const FPS: u32 = 2;

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum VideoAudit {
    Sampled {
        sampled_frames: usize,
        sample_fps: u32,
        near_black_frames: usize,
        near_uniform_frames: usize,
        low_change_pairs: usize,
    },
    Unavailable {
        reason: String,
    },
    DecodeError,
}

fn analyze(pixels: &[u8]) -> VideoAudit {
    if pixels.is_empty() || pixels.len() % FRAME != 0 || pixels.len() > FRAME * MAX_FRAMES {
        return VideoAudit::Unavailable {
            reason: "No complete audit samples".into(),
        };
    }
    let mut dark = 0;
    let mut uniform = 0;
    let mut alike = 0;
    let mut previous: Option<&[u8]> = None;
    for frame in pixels.chunks_exact(FRAME) {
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
            if mad < 1.5 {
                alike += 1;
            }
        }
        previous = Some(frame);
    }
    VideoAudit::Sampled {
        sampled_frames: pixels.len() / FRAME,
        sample_fps: FPS,
        near_black_frames: dark,
        near_uniform_frames: uniform,
        low_change_pairs: alike,
    }
}
pub async fn inspect(path: &Path) -> VideoAudit {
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
        Ok(Ok(o)) if o.status.success() => analyze(&o.stdout),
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
                ..
            } => format!(
                "Visual audit: {sampled_frames} decoded samples, {near_black_frames} near-black, {near_uniform_frames} near-uniform, {low_change_pairs} low-change pairs (advisory)"
            ),
            Self::Unavailable { reason } => format!("Visual audit unavailable: {reason}"),
            Self::DecodeError => "Visual audit failed: encoded video did not decode".into(),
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
            analyze(&data),
            VideoAudit::Sampled {
                sampled_frames: 4,
                sample_fps: 2,
                near_black_frames: 2,
                near_uniform_frames: 2,
                low_change_pairs: 2
            }
        );
        assert!(matches!(
            analyze(&[1, 2, 3]),
            VideoAudit::Unavailable { .. }
        ));
    }
}
