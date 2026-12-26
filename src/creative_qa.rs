//! Bounded, descriptive editorial diagnostics. No aesthetic rating, semantic
//! analysis, OCR, or claims that a scheduled video layer actually moves.
//! Metrics use exported frame times and conservative base-layer scheduling;
//! decoded luminance/motion sampling lives in quality.rs.
use crate::{
    model::{Clip, Project},
    presentation::ScenePresentation,
    transitions::TransitionKind,
};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

const MAX_CLIPS: usize = 1600;
const MAX_ASSETS: usize = 512;
const MAX_FRAMES: usize = 3600;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Advisory {
    pub code: &'static str,
    pub message: String,
}
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct DipWindow {
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub kind: &'static str,
}
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct TimelineMetrics {
    pub frames: usize,
    pub fps: u32,
    pub scene_clips: usize,
    pub scene_changes: usize,
    pub scene_changes_per_minute: f64,
    pub scene_midpoints: usize,
    pub distinct_midpoint_compositions: usize,
    pub base_source_runs: usize,
    pub base_source_switches: usize,
    pub base_switches_per_minute: f64,
    pub distinct_base_imports: usize,
    pub distinct_base_stills: usize,
    pub distinct_base_videos: usize,
    pub reused_base_import_runs: usize,
    pub dominant_base_import_pct: f64,
    pub dominant_base_still_pct: f64,
    pub dominant_base_still_name: Option<String>,
    pub dominant_base_still_id: Option<String>,
    pub scheduled_base_still_pct: f64,
    pub scheduled_base_video_pct: f64,
    pub scheduled_any_video_pct: f64,
    pub scheduled_shape_base_pct: f64,
    pub no_scheduled_base_pct: f64,
    pub longest_base_still_hold_seconds: f64,
    pub longest_unanimated_base_still_hold_seconds: f64,
    pub longest_unanimated_base_still_start_seconds: Option<f64>,
    pub caption_clips: usize,
    pub authored_title_clips: usize,
    pub longest_caption_hold_seconds: f64,
    pub fast_caption_clips: usize,
    pub very_short_caption_clips: usize,
    pub low_plate_contrast_clips: usize,
    pub scheduled_voice_pct: f64,
}
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CreativeReport {
    Measured {
        metrics: TimelineMetrics,
        dips: Vec<DipWindow>,
        advisories: Vec<Advisory>,
    },
    Unavailable {
        reason: &'static str,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Source<'a> {
    Still(&'a str),
    Video(&'a str),
    Shape(&'a str),
}
impl Source<'_> {
    fn imported(&self) -> bool {
        matches!(self, Self::Still(_) | Self::Video(_))
    }
}
fn rounded(n: f64) -> f64 {
    (n * 100.).round() / 100.
}
fn percent(n: usize, total: usize) -> f64 {
    rounded(100. * n as f64 / total.max(1) as f64)
}
pub(crate) fn span(c: &Clip, fps: f64, frames: usize) -> std::ops::Range<usize> {
    // Canvas uses half-open frameContains with a small epsilon; ceil reproduces
    // those exact frame starts even for imported non-grid clip time ranges.
    let begin = ((c.start - 1e-7) * fps).ceil().max(0.) as usize;
    let end = ((c.start + c.duration - 1e-7) * fps).ceil().max(0.) as usize;
    begin.min(frames)..end.min(frames)
}
pub(crate) fn scheduled_visible(c: &Clip) -> bool {
    c.opacity > 0.
        || c.keyframes
            .iter()
            .any(|k| k.property == crate::keyframes::Property::Opacity && k.value > 0.)
}
fn unanimated(c: &Clip) -> bool {
    // Do not assume a motion preset or keyframe actually gives visible motion.
    // Only flag intervals conservatively with no authored motion or keys.
    (c.motion.is_empty() || c.motion == "none") && c.keyframes.is_empty()
}
fn authored_text(c: &Clip) -> bool {
    !c.text.trim().is_empty()
        && scheduled_visible(c)
        && (matches!(c.track.as_str(), "Graphics" | "Captions")
            || (c.track == "Scenes" && c.presentation != ScenePresentation::Clean))
}
fn luminance(s: &str) -> Option<f64> {
    if !crate::model::valid_color(s) {
        return None;
    }
    let linear = |i| {
        let n = u8::from_str_radix(&s[i..i + 2], 16).ok()? as f64 / 255.;
        Some(if n <= 0.04045 {
            n / 12.92
        } else {
            ((n + 0.055) / 1.055).powf(2.4)
        })
    };
    Some(0.2126 * linear(1)? + 0.7152 * linear(3)? + 0.0722 * linear(5)?)
}
fn low_contrast(c: &Clip) -> bool {
    if c.graphic.is_some() {
        return false;
    }
    c.typography.as_ref().is_some_and(|t| {
        if !t.plate {
            return false; // No invented contrast against unknown image pixels.
        }
        match (luminance(&t.color), luminance(&t.plate_color)) {
            (Some(a), Some(b)) => (a.max(b) + 0.05) / (a.min(b) + 0.05) < 4.5,
            _ => false,
        }
    })
}
fn advisories(m: &TimelineMetrics) -> Vec<Advisory> {
    let mut a = Vec::new();
    let mut push = |code, message| a.push(Advisory { code, message });
    if m.dominant_base_still_pct >= 60. && m.longest_base_still_hold_seconds >= 3. {
        push(
            "dominant_still",
            format!(
                "One still occupies {:.0}% of project time as the scheduled base source. Consider different source views, crops or explanatory graphic beats where the story benefits.",
                m.dominant_base_still_pct
            ),
        );
    }
    if m.longest_unanimated_base_still_hold_seconds >= 3.5 {
        push(
            "long_unanimated_base_still",
            format!(
                "A scheduled base still has no authored motion or keyframes for {:.1}s from {:.1}s. Review whether a deliberate hold, alternate shot or motion is appropriate; other layers may still animate.",
                m.longest_unanimated_base_still_hold_seconds,
                m.longest_unanimated_base_still_start_seconds.unwrap_or(0.)
            ),
        );
    }
    if m.scene_midpoints >= 3 && m.distinct_midpoint_compositions * 2 <= m.scene_midpoints {
        push(
            "repeated_composition",
            format!(
                "{} scene midpoints use only {} distinct scheduled visual signatures. Consider varied layouts, source views or native graphic cards instead of repeating composition.",
                m.scene_midpoints, m.distinct_midpoint_compositions
            ),
        );
    }
    if m.reused_base_import_runs >= 2 {
        push(
            "reused_base_source",
            format!(
                "{} separate base-source runs reuse previously scheduled imported assets. Review repeated views rather than assuming every cut adds new material.",
                m.reused_base_import_runs
            ),
        );
    }
    if m.fast_caption_clips > 0 || m.very_short_caption_clips > 0 {
        push(
            "caption_reading_load",
            format!(
                "{} caption clips exceed 20 non-space characters/s and {} hold at least 8 characters for less than 0.6s. Review reading time; thresholds are heuristics, not language-specific comprehension tests.",
                m.fast_caption_clips, m.very_short_caption_clips
            ),
        );
    }
    if m.longest_caption_hold_seconds > 6. {
        push(
            "long_caption_hold",
            format!(
                "Longest caption clip holds {:.1}s. If it represents speech, consider splitting it into meaningfully timed phrases.",
                m.longest_caption_hold_seconds
            ),
        );
    }
    if m.low_plate_contrast_clips > 0 {
        push(
            "low_explicit_plate_contrast",
            format!(
                "{} authored text styles have explicit text/plate color contrast below 4.5:1. Check contrast; actual visibility also depends on motion, size and overlays.",
                m.low_plate_contrast_clips
            ),
        );
    }
    if m.scheduled_voice_pct >= 30. && m.caption_clips == 0 {
        push("voice_without_captions", "A Voice track is scheduled but no authored Caption clips are present. Review whether timed captions would improve comprehension.".into());
    }
    a
}
fn dip_windows(p: &Project, scenes: &[usize]) -> Vec<DipWindow> {
    let fps = p.fps as f64;
    let exact = |t: f64| ((t * fps).round() - t * fps).abs() < 1e-4;
    let frame = |t: f64| (t * fps).round() as i64;
    let mut result = Vec::new();
    for &ix in scenes {
        let c = &p.clips[ix];
        let kind = match c.transition.kind {
            TransitionKind::DipBlack => "black",
            TransitionKind::DipWhite => "white",
            TransitionKind::Cut | TransitionKind::WipeLeft | TransitionKind::PushUp | TransitionKind::SplitReveal => continue,
        };
        let end = c.start + c.duration;
        if !exact(c.start) || !exact(end) {
            continue;
        }
        let cut = frame(c.start);
        let mut incoming = scenes.iter().copied().filter(|i| {
            let x = &p.clips[*i];
            *i != ix && exact(x.start + x.duration) && frame(x.start + x.duration) == cut
        });
        let Some(previous) = incoming.next() else {
            continue;
        };
        if incoming.next().is_some() {
            continue;
        }
        let prev = &p.clips[previous];
        if !exact(prev.start) {
            continue;
        }
        let half = 60_i64
            .min(c.transition.frames as i64)
            .min((cut - frame(prev.start)) / 2)
            .min((frame(end) - cut) / 2);
        if half > 0 {
            result.push(DipWindow {
                start_seconds: (cut - half) as f64 / fps,
                end_seconds: (cut + half) as f64 / fps,
                kind,
            });
        }
    }
    result
}
pub fn assess(p: &Project) -> CreativeReport {
    // Export geometry already validated by caller. Fail closed on unusual
    // unbounded or invalid input without affecting a valid export.
    let frames = (p.duration * p.fps as f64).round() as usize;
    if !(1..=MAX_FRAMES).contains(&frames)
        || ![24, 25, 30].contains(&p.fps)
        || p.clips.len() > MAX_CLIPS
        || p.assets.len() > MAX_ASSETS
    {
        return CreativeReport::Unavailable {
            reason: "Timeline exceeds bounded creative diagnostic limits",
        };
    }
    let fps = p.fps as f64;
    let asset: HashMap<_, _> = p.assets.iter().map(|a| (a.id.as_str(), a)).collect();
    let mut media = Vec::new();
    let mut identities = HashMap::new();
    let mut scenes = Vec::new();
    let mut scene_at = vec![None; frames];
    let mut voice = vec![false; frames];
    let mut any_video = vec![false; frames];
    let mut text_count = 0;
    let (mut captions, mut fast, mut short, mut contrast) = (0, 0, 0, 0);
    let mut longest_caption: f64 = 0.;
    for (ix, c) in p.clips.iter().enumerate() {
        let range = span(c, fps, frames);
        if range.is_empty() {
            continue;
        }
        if c.track == "Media" && scheduled_visible(c) {
            let source = match asset.get(c.asset_id.as_str()).map(|a| a.kind.as_str()) {
                Some("image") => Source::Still(c.asset_id.as_str()),
                Some("video") => Source::Video(c.asset_id.as_str()),
                _ => Source::Shape(c.style.as_str()),
            };
            if matches!(source, Source::Video(_)) {
                any_video[range].fill(true);
            }
            identities.insert(ix, source);
            media.push(ix);
        } else if c.track == "Scenes" {
            scenes.push(ix);
            scene_at[range].fill(Some(ix));
        } else if c.track == "Voice" && !c.asset_id.is_empty() && c.volume > 0. {
            voice[range].fill(true);
        }
        if authored_text(c) {
            if c.track == "Captions" {
                captions += 1;
                let chars = c.text.chars().filter(|c| !c.is_whitespace()).count();
                let seconds = c.duration.max(1. / fps);
                longest_caption = longest_caption.max(seconds);
                fast += usize::from(chars as f64 / seconds > 20.);
                short += usize::from(chars >= 8 && seconds < 0.6);
            } else {
                text_count += 1;
            }
            contrast += usize::from(low_contrast(c));
        }
    }
    // Lowest scheduled visible Media layer, in renderer draw order. This is
    // not semantic subject detection or an occlusion/alpha visibility claim.
    media.sort_unstable_by_key(|&ix| (p.clips[ix].effects.layer, ix));
    let mut base = vec![None; frames];
    for ix in media {
        for dst in &mut base[span(&p.clips[ix], fps, frames)] {
            if dst.is_none() {
                *dst = Some(ix);
            }
        }
    }
    let mut counts: HashMap<Source<'_>, usize> = HashMap::new();
    let mut seen_runs = HashSet::new();
    let mut prev = None;
    let (mut runs, mut switches, mut repeated_runs) = (0, 0, 0);
    let (mut still, mut video, mut shape, mut empty) = (0, 0, 0, 0);
    let (mut hold, mut static_hold, mut longest_hold, mut longest_static) = (0, 0, 0, 0);
    let mut longest_static_start = None;
    for (f, &ix) in base.iter().enumerate() {
        let source = ix.and_then(|i| identities.get(&i).copied());
        if source != prev {
            if let Some(s) = source {
                runs += 1;
                if prev.is_some() {
                    switches += 1;
                }
                if s.imported() && !seen_runs.insert(s) {
                    repeated_runs += 1;
                }
            }
            hold = 0;
            static_hold = 0;
        }
        if let Some(s) = source {
            *counts.entry(s).or_default() += 1;
        }
        match source {
            Some(Source::Still(_)) => {
                still += 1;
                hold += 1;
                longest_hold = longest_hold.max(hold);
                if ix.is_some_and(|i| unanimated(&p.clips[i])) {
                    static_hold += 1;
                    if static_hold > longest_static {
                        longest_static = static_hold;
                        longest_static_start = Some(rounded((f + 1 - static_hold) as f64 / fps));
                    }
                } else {
                    static_hold = 0;
                }
            }
            Some(Source::Video(_)) => video += 1,
            Some(Source::Shape(_)) => shape += 1,
            None => empty += 1,
        }
        prev = source;
    }
    // Deterministic ties by asset ID. Report imported dominant coverage and
    // still-specific coverage, always divided by full project duration.
    let dominant_import = counts
        .iter()
        .filter(|(s, _)| s.imported())
        .map(|(_, n)| *n)
        .max()
        .unwrap_or(0);
    let dominant_still = counts
        .iter()
        .filter_map(|(s, n)| match s {
            Source::Still(id) => Some((*id, *n)),
            _ => None,
        })
        .max_by(|(a, an), (b, bn)| an.cmp(bn).then_with(|| b.cmp(a)));
    let mut signatures = HashSet::new();
    let mut midpoints = 0;
    for &ix in &scenes {
        let r = span(&p.clips[ix], fps, frames);
        let f = r.start + (r.len() - 1) / 2;
        if scene_at[f] != Some(ix) {
            continue;
        }
        midpoints += 1;
        let c = &p.clips[ix];
        let b = base[f].map(|j| &p.clips[j]);
        // Deliberately compact scheduled visual signature. Text or clip IDs
        // alone do not count as a new visual composition. Transforms are
        // quantized (10% scale, 100 logical px position), not pixel hashes.
        let mut graphics: Vec<_> = p
            .clips
            .iter()
            .filter(|g| {
                g.track == "Graphics" && scheduled_visible(g) && span(g, fps, frames).contains(&f)
            })
            .map(|g| {
                if let Some(diagram) = &g.diagram {
                    let local = (f as f64 / fps as f64 - g.start + g.motion_offset) * fps as f64;
                    let elements = diagram
                        .primitives
                        .iter()
                        .filter(|p| {
                            p.opacity > 0.025
                                && (local > p.enter_frame as f64
                                    || (p.enter_frames == 0
                                        && local + 1e-6 >= p.enter_frame as f64))
                        })
                        .map(|p| {
                            // Typed geometry, not label contents or primitive identity.
                            format!(
                                "{:?}:{:?}",
                                p.kind,
                                [p.x, p.y, p.x2, p.y2].map(|v| (v * 10.).round() as i64)
                            )
                        })
                        .collect::<Vec<_>>();
                    return format!("diagram:{elements:?}");
                }
                g.graphic
                    .as_ref()
                    .map(|s| {
                        format!(
                            "{:?}:{:?}:{}",
                            s.kind,
                            s.theme,
                            (s.width * 10.).round() as i64
                        )
                    })
                    .unwrap_or_else(|| "ordinary_callout".into())
            })
            .collect();
        graphics.sort();
        let signature = format!(
            "{}|{}|{}|{:?}|{:?}|{:?}",
            c.presentation.label(),
            c.layout,
            c.style,
            base[f].and_then(|j| identities.get(&j)),
            b.map(|b| (
                b.effects.fit.as_str(),
                b.effects.frame,
                (b.scale * 10.).round() as i64,
                (b.x / 100.).round() as i64,
                (b.y / 100.).round() as i64,
                b.motion.as_str()
            )),
            graphics
        );
        signatures.insert(signature);
    }
    let scene_changes = scene_at
        .windows(2)
        .filter(|w| w[0].is_some() && w[1].is_some() && w[0] != w[1])
        .count();
    let rate = |n| rounded(n as f64 * fps * 60. / frames as f64);
    let metrics = TimelineMetrics {
        frames,
        fps: p.fps,
        scene_clips: scenes.len(),
        scene_changes,
        scene_changes_per_minute: rate(scene_changes),
        scene_midpoints: midpoints,
        distinct_midpoint_compositions: signatures.len(),
        base_source_runs: runs,
        base_source_switches: switches,
        base_switches_per_minute: rate(switches),
        distinct_base_imports: counts.keys().filter(|s| s.imported()).count(),
        distinct_base_stills: counts
            .keys()
            .filter(|s| matches!(s, Source::Still(_)))
            .count(),
        distinct_base_videos: counts
            .keys()
            .filter(|s| matches!(s, Source::Video(_)))
            .count(),
        reused_base_import_runs: repeated_runs,
        dominant_base_import_pct: percent(dominant_import, frames),
        dominant_base_still_pct: percent(dominant_still.map(|(_, n)| n).unwrap_or(0), frames),
        dominant_base_still_id: dominant_still.map(|(id, _)| id.to_owned()),
        dominant_base_still_name: dominant_still
            .and_then(|(id, _)| asset.get(id))
            .map(|a| a.name.chars().take(120).collect()),
        scheduled_base_still_pct: percent(still, frames),
        scheduled_base_video_pct: percent(video, frames),
        scheduled_any_video_pct: percent(any_video.iter().filter(|&&v| v).count(), frames),
        scheduled_shape_base_pct: percent(shape, frames),
        no_scheduled_base_pct: percent(empty, frames),
        longest_base_still_hold_seconds: rounded(longest_hold as f64 / fps),
        longest_unanimated_base_still_hold_seconds: rounded(longest_static as f64 / fps),
        longest_unanimated_base_still_start_seconds: longest_static_start,
        caption_clips: captions,
        authored_title_clips: text_count,
        longest_caption_hold_seconds: rounded(longest_caption),
        fast_caption_clips: fast,
        very_short_caption_clips: short,
        low_plate_contrast_clips: contrast,
        scheduled_voice_pct: percent(voice.iter().filter(|&&v| v).count(), frames),
    };
    let advisories = advisories(&metrics);
    CreativeReport::Measured {
        metrics,
        dips: dip_windows(p, &scenes),
        advisories,
    }
}
impl CreativeReport {
    pub fn dips(&self) -> &[DipWindow] {
        match self {
            Self::Measured { dips, .. } => dips,
            Self::Unavailable { .. } => &[],
        }
    }
    pub fn summary(&self) -> String {
        match self {
            Self::Measured {
                metrics: m,
                advisories,
                ..
            } => format!(
                "Creative review (advisory): {} scene changes, {} distinct imported base sources, {:.0}% dominant base still, {:.1}s longest unanimated base still, {} review suggestions",
                m.scene_changes,
                m.distinct_base_imports,
                m.dominant_base_still_pct,
                m.longest_unanimated_base_still_hold_seconds,
                advisories.len()
            ),
            Self::Unavailable { reason } => format!("Creative review unavailable: {reason}"),
        }
    }
    pub fn advisories(&self) -> &[Advisory] {
        match self {
            Self::Measured { advisories, .. } => advisories,
            Self::Unavailable { .. } => &[],
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Asset, transitions::SceneTransition};
    fn asset(id: &str, kind: &str) -> Asset {
        Asset {
            id: id.into(),
            name: format!("{id}.fixture"),
            kind: kind.into(),
            url: format!("/media/{id}"),
            duration: if kind == "video" { 30. } else { 0. },
            source: None,
            voiceover: None,
            efhub_capture: None,
        }
    }
    fn clip(track: &str, start: f64, duration: f64, id: &str) -> Clip {
        let mut c = Clip::new(track, start, duration, "");
        c.asset_id = id.into();
        c.motion = "none".into();
        c
    }
    fn project() -> Project {
        let mut p = Project::default();
        p.duration = 12.;
        p.assets = vec![
            asset("a", "image"),
            asset("b", "image"),
            asset("video", "video"),
        ];
        for i in 0..4 {
            p.clips.push(clip("Scenes", i as f64 * 3., 3., ""));
        }
        p
    }
    #[test]
    fn repeated_still_with_video_overlay_not_confused_with_base_motion() {
        let mut p = project();
        for i in 0..4 {
            p.clips.push(clip("Media", i as f64 * 3., 3., "a"));
        }
        let mut overlay = clip("Media", 0., 12., "video");
        overlay.effects.layer = 3;
        p.clips.push(overlay);
        let CreativeReport::Measured {
            metrics: m,
            advisories,
            ..
        } = assess(&p)
        else {
            panic!()
        };
        assert_eq!(m.scheduled_any_video_pct, 100.);
        assert_eq!(m.scheduled_base_video_pct, 0.);
        assert_eq!(m.dominant_base_still_pct, 100.);
        assert_eq!(m.distinct_midpoint_compositions, 1);
        assert_eq!(m.longest_unanimated_base_still_hold_seconds, 12.);
        assert_eq!(m.scene_changes, 3);
        assert_eq!(m.base_source_switches, 0);
        assert_eq!(m.base_source_runs, 1);
        assert!(advisories.iter().any(|a| a.code == "dominant_still"));
        assert!(advisories.iter().any(|a| a.code == "repeated_composition"));
    }
    #[test]
    fn diagrams_count_by_visible_primitive_geometry_not_label_or_clip_identity() {
        use crate::diagram::{DiagramSpec, Kind, Primitive};
        let mut p = project();
        for (i, text) in ["Input", "Renamed", "Moved"].into_iter().enumerate() {
            let mut c = clip("Graphics", i as f64 * 3., 3., "");
            let x = if i == 2 { 0.5 } else { 0.1 };
            c.diagram = Some(DiagramSpec {
                layer: 0,
                primitives: vec![Primitive {
                    kind: Kind::Label,
                    x,
                    y: 0.2,
                    x2: 0.9,
                    y2: 0.3,
                    fill: "#ffffff".into(),
                    stroke: "none".into(),
                    stroke_width: 2.,
                    text: text.into(),
                    font_size: 40,
                    opacity: 1.,
                    enter_frame: 0,
                    enter_frames: 0,
                    reveal_style:crate::diagram::RevealStyle::Fade,
                }],
            });
            p.clips.push(c);
        }
        let CreativeReport::Measured { metrics: m, .. } = assess(&p) else {
            panic!()
        };
        // First and second differ only in text; third differs in geometry,
        // the fourth has no diagram. No diagram counts as a base import.
        assert_eq!(m.distinct_midpoint_compositions, 3);
        assert_eq!(m.distinct_base_imports, 0);
    }
    #[test]
    fn varied_sources_and_layouts_have_distinct_scheduled_compositions() {
        let mut p = project();
        for (i, id) in ["a", "video", "b", "a"].into_iter().enumerate() {
            let mut c = clip("Media", i as f64 * 3., 3., id);
            c.motion = "drift".into();
            p.clips.push(c);
        }
        p.clips[3].layout = "hero".into();
        let CreativeReport::Measured {
            metrics: m,
            advisories,
            ..
        } = assess(&p)
        else {
            panic!()
        };
        assert_eq!(m.distinct_base_imports, 3);
        assert_eq!(m.distinct_midpoint_compositions, 4);
        assert_eq!(m.scheduled_base_video_pct, 25.);
        assert_eq!(m.dominant_base_still_pct, 50.);
        assert_eq!(m.base_source_switches, 3);
        assert_eq!(m.reused_base_import_runs, 1);
        assert_eq!(m.longest_unanimated_base_still_hold_seconds, 0.);
        assert!(!advisories.iter().any(|a| a.code == "dominant_still"));
    }
    #[test]
    fn caption_flags_and_true_contiguous_dips() {
        let mut p = project();
        p.clips[1].transition = SceneTransition {
            kind: TransitionKind::DipBlack,
            frames: 6,
        };
        let mut c = clip("Captions", 0., 0.4, "");
        c.text = "Very dense caption".into();
        let mut ty = crate::typography::Typography::default();
        ty.color = "#bbbbbb".into();
        ty.plate_color = "#cccccc".into();
        c.typography = Some(ty);
        p.clips.push(c);
        let CreativeReport::Measured {
            metrics: m, dips, ..
        } = assess(&p)
        else {
            panic!()
        };
        assert_eq!(m.fast_caption_clips, 1);
        assert_eq!(m.very_short_caption_clips, 1);
        assert_eq!(m.low_plate_contrast_clips, 1);
        assert_eq!(
            dips,
            [DipWindow {
                start_seconds: 2.8,
                end_seconds: 3.2,
                kind: "black"
            }]
        );
        p.clips[0].duration = 2.5;
        assert!(assess(&p).dips().is_empty());
    }
}
