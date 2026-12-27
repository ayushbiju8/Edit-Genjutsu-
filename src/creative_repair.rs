//! Explicit, bounded review-to-edit action. This is not an AI relevance or
//! aesthetic decision: a user chooses a previously imported unused image,
//! then the server revalidates that the actual scheduled dominance decreases.
use crate::{
    Api, App, busy, commit, conflict,
    creative_qa::{self, CreativeReport, TimelineMetrics},
    err, event,
    model::{Asset, Clip, Command, Project},
    require_context,
};
use axum::{Json, extract::State, http::HeaderMap, response::IntoResponse};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::atomic::Ordering};
const MAX_CLIPS: usize = 96;
const MAX_ASSETS: usize = 30;
const MAX_TRIALS: usize = 8;
const MIN_GAIN: f64 = 10.; // percentage points, not an aesthetic threshold
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct MetricChange {
    dominant_still_pct: f64,
    longest_base_still_hold_seconds: f64,
    longest_unanimated_base_still_hold_seconds: f64,
}
impl From<&TimelineMetrics> for MetricChange {
    fn from(m: &TimelineMetrics) -> Self {
        Self {
            dominant_still_pct: m.dominant_base_still_pct,
            longest_base_still_hold_seconds: m.longest_base_still_hold_seconds,
            longest_unanimated_base_still_hold_seconds: m
                .longest_unanimated_base_still_hold_seconds,
        }
    }
}
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Candidate {
    asset_id: String,
    name: String,
    url: String,
}
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Suggestion {
    clip_id: String,
    clip_start_seconds: f64,
    clip_duration_seconds: f64,
    current_asset: Candidate,
    fit: String,
    choices: Vec<Candidate>,
    before: MetricChange,
    after: MetricChange,
}
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Preview {
    Available { suggestion: Suggestion },
    Unavailable { reason: &'static str },
}
fn candidate(a: &Asset) -> Candidate {
    Candidate {
        asset_id: a.id.clone(),
        name: a.name.chars().take(120).collect(),
        url: a.url.clone(),
    }
}
fn is_still(a: &Asset) -> bool {
    // Only original-duration still images; video replacement/trim is outside
    // this repair's scope, avoiding any source-time changes.
    a.kind == "image" && a.duration == 0.
}
fn measured(p: &Project) -> Option<TimelineMetrics> {
    match creative_qa::assess(p) {
        CreativeReport::Measured { metrics, .. } => Some(metrics),
        _ => None,
    }
}
fn update_clip(c: &Clip, a: &Asset) -> Clip {
    let mut n = c.clone();
    n.asset_id = a.id.clone();
    n
}
fn trial(p: &Project, c: &Clip, a: &Asset) -> Option<(Clip, MetricChange)> {
    let updated = update_clip(c, a);
    // Identical duration, fit, effects, keyframes, source-in and clip ID.
    // Project::apply validates all timeline/source constraints before analysis.
    let next = p
        .apply(Command::Update {
            clip: updated.clone(),
        })
        .ok()?;
    let report = measured(&next)?;
    Some((updated, MetricChange::from(&report)))
}
// This intentionally repeats the review's exact lowest-layer schedule, using
// the same frame spans/visibility predicate. A target must occupy every frame
// of its own clip as the scheduled base, not just be a decorative overlay.
fn full_base(p: &Project, index: usize) -> bool {
    let fps = p.fps as f64;
    let frames = (p.duration * fps).round() as usize;
    let c = &p.clips[index];
    let target = creative_qa::span(c, fps, frames);
    if target.is_empty() || !creative_qa::scheduled_visible(c) {
        return false;
    }
    for (j, other) in p.clips.iter().enumerate() {
        if j != index
            && other.track == "Media"
            && creative_qa::scheduled_visible(other)
            && (other.effects.layer, j) < (c.effects.layer, index)
        {
            let r = creative_qa::span(other, fps, frames);
            if r.start < target.end && target.start < r.end {
                return false;
            }
        }
    }
    true
}
pub fn propose(p: &Project) -> Preview {
    let unavailable = |reason| Preview::Unavailable { reason };
    if p.clips.len() > MAX_CLIPS || p.assets.len() > MAX_ASSETS {
        return unavailable("This timeline exceeds the bounded single-fix review limit.");
    }
    if p.validate().is_err() {
        return unavailable("Project constraints must be valid before reviewing a fix.");
    }
    let Some(m) = measured(p) else {
        return unavailable("Creative timeline measurements are unavailable.");
    };
    if m.dominant_base_still_pct < 60. || m.longest_base_still_hold_seconds < 3. {
        return unavailable("No dominant-still advisory qualifies for this bounded fix.");
    }
    let Some(id) = m.dominant_base_still_id.as_deref() else {
        return unavailable("No dominant scheduled base still.");
    };
    let Some(old) = p.assets.iter().find(|a| a.id == id && is_still(a)) else {
        return unavailable("Dominant source is no longer an imported still.");
    };
    let used: HashSet<&str> = p.clips.iter().map(|c| c.asset_id.as_str()).collect();
    let available: Vec<_> = p
        .assets
        .iter()
        .filter(|a| is_still(a) && !used.contains(a.id.as_str()))
        .collect();
    let Some(sample) = available.first() else {
        return unavailable(
            "Import a different relevant still first. No unused imported image is available.",
        );
    };
    let before = MetricChange::from(&m);
    let mut targets: Vec<_> = p
        .clips
        .iter()
        .enumerate()
        .filter(|(i, c)| {
            c.track == "Media"
                && c.asset_id == id
                && c.source_in == 0.
                && c.duration >= 0.5
                && full_base(p, *i)
        })
        .collect();
    // Stable top candidates, longest duration first; then earliest time.
    targets.sort_by(|(i, a), (j, b)| {
        b.duration
            .total_cmp(&a.duration)
            .then(a.start.total_cmp(&b.start))
            .then(i.cmp(j))
    });
    let mut best: Option<(&Clip, MetricChange)> = None;
    for (_, c) in targets.into_iter().take(MAX_TRIALS) {
        let Some((_, after)) = trial(p, c, sample) else {
            continue;
        };
        if before.dominant_still_pct - after.dominant_still_pct + 1e-6 < MIN_GAIN
            || after.longest_base_still_hold_seconds > before.longest_base_still_hold_seconds + 1e-6
        {
            continue;
        }
        let better = best.as_ref().is_none_or(|(_, current)| {
            after.dominant_still_pct < current.dominant_still_pct
                || after.dominant_still_pct == current.dominant_still_pct
                    && after.longest_base_still_hold_seconds
                        < current.longest_base_still_hold_seconds
        });
        if better {
            best = Some((c, after));
        }
    }
    let Some((target, after)) = best else {
        return unavailable(
            "No single eligible base clip yields a meaningful decrease. Review the edit manually.",
        );
    };
    Preview::Available {
        suggestion: Suggestion {
            clip_id: target.id.clone(),
            clip_start_seconds: target.start,
            clip_duration_seconds: target.duration,
            current_asset: candidate(old),
            fit: target.effects.fit.clone(),
            choices: available.into_iter().map(candidate).collect(),
            before,
            after,
        },
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewRequest {
    project_id: String,
    revision: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyRequest {
    project_id: String,
    revision: u64,
    clip_id: String,
    asset_id: String,
}
fn check(
    a: &App,
    i: &crate::Inner,
    headers: &HeaderMap,
    project_id: &str,
    revision: u64,
) -> Result<(), crate::ErrApi> {
    require_context(i, headers)?;
    if i.active_id != project_id || i.p.revision != revision {
        return Err(conflict("Project changed; review the fix again"));
    }
    if busy(i)
        || a.uploads.load(Ordering::SeqCst) != 0
        || a.proxies.is_busy()
        || a.visual_inspector.is_busy()
    {
        return Err(conflict(
            "Finish active editing, imports, inspection or export before applying a fix",
        ));
    }
    Ok(())
}
pub async fn preview(
    State(a): State<App>,
    headers: HeaderMap,
    Json(r): Json<PreviewRequest>,
) -> Api<Value> {
    let i = a.inner.lock().await;
    check(&a, &i, &headers, &r.project_id, r.revision)?;
    let preview = propose(&i.p);
    let motion = crate::auto_polish::propose(&i.p);
    Ok(Json(
        json!({"project_id":i.active_id,"revision":i.p.revision,"review":preview,"motion_review":motion}),
    ))
}
pub async fn apply(
    State(a): State<App>,
    headers: HeaderMap,
    Json(r): Json<ApplyRequest>,
) -> Api<Value> {
    let mut i = a.inner.lock().await;
    check(&a, &i, &headers, &r.project_id, r.revision)?;
    // No arbitrary client-supplied clip/asset/metric is trusted. Recompute the
    // exact current suggestion and only accept one of its explicit choices.
    let Preview::Available { suggestion } = propose(&i.p) else {
        return Err(err("No meaningful safe replacement is currently available"));
    };
    if r.clip_id != suggestion.clip_id
        || !suggestion.choices.iter().any(|c| c.asset_id == r.asset_id)
    {
        return Err(err(
            "Select the proposed clip and one of its unused imported image choices",
        ));
    }
    let c =
        i.p.clips
            .iter()
            .find(|c| c.id == r.clip_id)
            .ok_or_else(|| err("Clip changed"))?;
    let a2 =
        i.p.assets
            .iter()
            .find(|a| a.id == r.asset_id && is_still(a))
            .ok_or_else(|| err("Image unavailable"))?;
    let Some((updated, after)) = trial(&i.p, c, a2) else {
        return Err(err("Selected image does not satisfy the edit constraints"));
    };
    if suggestion.before.dominant_still_pct - after.dominant_still_pct + 1e-6 < MIN_GAIN
        || after.longest_base_still_hold_seconds
            > suggestion.before.longest_base_still_hold_seconds + 1e-6
    {
        return Err(err(
            "Selected change no longer improves the measured source repetition",
        ));
    }
    // One durable update and history entry. Asset objects, provenance/rights,
    // all other clips, text, audio, timing and fit remain intact.
    commit(
        &mut i,
        &a.root,
        Command::Update { clip: updated },
        "Assets",
        "Applied user-selected Creative review still replacement",
    )
    .map_err(err)?;
    event(
        &mut i,
        "Assets",
        "done",
        "User-approved replacement committed",
        None,
    );
    event(
        &mut i,
        "QA",
        "done",
        &format!(
            "Scheduled dominant still share {:.1}% → {:.1}%; one undo restores prior source (advisory, not aesthetic scoring)",
            suggestion.before.dominant_still_pct, after.dominant_still_pct
        ),
        None,
    );
    Ok(Json(
        json!({"project_id":i.active_id,"revision":i.p.revision,"clip_id":r.clip_id,"before":suggestion.before,"after":after}),
    ))
}
/// One explicitly approved native animation batch. No arbitrary clip
/// updates or client-computed metrics are trusted.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionApplyRequest {
    project_id: String,
    revision: u64,
    authorized: bool,
    plan: crate::auto_polish::MotionPlan,
}
pub async fn apply_motion(
    State(a): State<App>,
    headers: HeaderMap,
    Json(r): Json<MotionApplyRequest>,
) -> Api<Value> {
    let mut i = a.inner.lock().await;
    check(&a, &i, &headers, &r.project_id, r.revision)?;
    if !r.authorized {
        return Err(err("Approve the additional center crop before applying photo motion"));
    }
    let mut next = crate::auto_polish::apply(&i.p, &r.plan).map_err(err)?;
    next.revision = i.p.revision.checked_add(1).ok_or_else(|| err("Project revision exhausted"))?;
    next.validate().map_err(err)?;
    let targets = r.plan.targets.iter().map(|t|
        next.clips.iter().find(|c| c.id==t.clip_id).cloned().ok_or("Missing validated motion target")
    ).collect::<Result<Vec<_>,_>>().map_err(err)?;
    // Persist before any public committed event. One revision/history entry
    // for all actual changed clips; Undo restores the byte-equivalent snapshot.
    let mut history = i.history.clone();
    history.push(i.p.clone());
    crate::projects::bound(&mut history);
    crate::save_current(&a.root, &i, &next, &history, &[]).map_err(err)?;
    i.history = history;
    i.redo.clear();
    i.p = next;
    for c in &targets {
        event(&mut i, "Motion", "committed", "Added user-approved editable 100–106% center push to a static cinema photo", Some(c));
    }
    event(&mut i, "Motion", "done", "Approved photo motion batch committed; one Undo restores the original", None);
    event(&mut i, "QA", "done", &format!(
        "Longest scheduled unanimated base still {:.1}s → {:.1}s; scheduled motion, not a perceived-quality score",
        r.plan.before_longest_static_seconds,r.plan.after_longest_static_seconds), None);
    Ok(Json(json!({"project_id":i.active_id,"revision":i.p.revision,
        "clip_id":r.plan.targets.first().map(|t|&t.clip_id),"motion_plan":r.plan})))
}
pub async fn module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/creative-repair.mjs"),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Asset;
    fn still(id: &str) -> Asset {
        Asset {
            id: id.into(),
            name: id.into(),
            kind: "image".into(),
            url: format!("/media/{id}.png"),
            duration: 0.,
            source: None,
            voiceover: None,
            efhub_capture: None,
        }
    }
    fn repeated() -> Project {
        let mut p = Project::default();
        p.duration = 4.;
        p.assets = vec![still("old"), still("new"), still("unused")];
        for k in 0..4 {
            let mut c = Clip::new("Media", k as f64, 1., "");
            c.asset_id = "old".into();
            c.motion = "none".into();
            p.clips.push(c);
        }
        p
    }
    #[test]
    fn selects_meaningful_base_run_and_preserves_unspecified_fields() {
        let p = repeated();
        let Preview::Available { suggestion: s } = propose(&p) else {
            panic!()
        };
        assert_eq!(s.before.dominant_still_pct, 100.);
        assert_eq!(s.after.dominant_still_pct, 75.);
        assert_eq!(s.before.longest_base_still_hold_seconds, 4.);
        assert_eq!(s.after.longest_base_still_hold_seconds, 2.);
        assert_eq!(s.clip_id, p.clips[1].id);
        assert_eq!(s.choices.len(), 2);
        let (revised, metrics) = trial(&p, &p.clips[1], &p.assets[2]).unwrap();
        let mut expected = p.clips[1].clone();
        expected.asset_id = "unused".into();
        assert_eq!(revised, expected);
        assert_eq!(metrics, s.after);
    }
    #[test]
    fn no_repair_for_single_hold_or_no_unused_still() {
        let mut p = repeated();
        p.clips.truncate(1);
        p.clips[0].duration = 4.;
        assert!(matches!(propose(&p), Preview::Unavailable { .. }));
        let mut p = repeated();
        p.assets.truncate(1);
        assert!(matches!(propose(&p), Preview::Unavailable { .. }));
    }
    #[test]
    fn fully_occluded_base_schedule_is_not_suggested() {
        let mut p = repeated();
        // This lower ordered layer covers the first dominant-source clip.
        let mut x = Clip::new("Media", 0., 1., "");
        x.asset_id = "new".into();
        x.effects.layer = -1;
        p.clips.push(x);
        assert!(!full_base(&p, 0));
        let Preview::Available { suggestion: s } = propose(&p) else {
            panic!()
        };
        assert_ne!(s.clip_id, p.clips[0].id);
        assert_eq!(s.choices.len(), 1);
        assert_eq!(s.choices[0].asset_id, "unused");
    }
}
