//! Explicit, bounded static-photo polish. This is an opt-in motion proposal,
//! not a semantic or aesthetic score. The caller previews it, checks the exact
//! active project/revision, and commits the returned copy in a single undo.
use crate::{
    creative_qa::{self, CreativeReport, TimelineMetrics},
    keyframes::{Keyframe, Property, LINEAR},
    model::{Clip, Project},
    presentation::ScenePresentation,
    transitions::TransitionKind,
};
use serde::{Deserialize, Serialize};

const MAX_CLIPS: usize = 96;
const MAX_ASSETS: usize = 30;
const MAX_TARGETS: usize = 3;
const MIN_HOLD_SECONDS: f64 = 3.5;
const END_SCALE: f64 = 1.06;
const EPS: f64 = 1e-6;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MotionTarget {
    pub clip_id: String,
    pub asset_id: String,
    pub start_frame: u32,
    pub frames: u32,
    pub start_scale: f64,
    pub end_scale: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MotionPlan {
    pub revision: u64,
    pub targets: Vec<MotionTarget>,
    pub before_longest_static_seconds: f64,
    pub after_longest_static_seconds: f64,
    pub scheduled_motion_frames: u32,
}
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Preview {
    Available { plan: MotionPlan },
    Unavailable { reason: &'static str },
}

fn exact_frame(seconds: f64, fps: u32) -> Option<u32> {
    let f = seconds * fps as f64;
    (f.is_finite() && f >= 0. && (f.round() - f).abs() < EPS).then_some(f.round() as u32)
}
fn span(c: &Clip, p: &Project) -> std::ops::Range<usize> {
    creative_qa::span(c, p.fps as f64, (p.duration * p.fps as f64).round() as usize)
}
fn overlap(a: &std::ops::Range<usize>, b: &std::ops::Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}
fn metrics(p: &Project) -> Option<TimelineMetrics> {
    match creative_qa::assess(p) {
        CreativeReport::Measured { metrics, .. } => Some(metrics),
        _ => None,
    }
}
fn eligible(p: &Project, index: usize) -> Option<MotionTarget> {
    let c = &p.clips[index];
    // No user-authored transforms, time offsets, keyframes or existing presets
    // are replaced. An explicit preview/Apply is still required because a
    // static untransformed hold could have been an intentional creative choice.
    if c.track != "Media"
        || c.duration + EPS < MIN_HOLD_SECONDS
        || c.motion != "none"
        || !c.keyframes.is_empty()
        || c.source_in != 0.
        || c.motion_offset != 0.
        || c.x != 0.
        || c.y != 0.
        || c.scale != 1.
        || c.opacity != 1.
        || c.rotation != 0.
        || c.effects.fit != "cover"
        || c.effects.inset.is_some()
        || c.effects.ambient
        || !c.text.trim().is_empty()
    {
        return None;
    }
    let asset = p.assets.iter().find(|a| a.id == c.asset_id)?;
    if asset.kind != "image" || asset.duration != 0. || asset.efhub_capture.is_some() {
        return None;
    }
    let start_frame = exact_frame(c.start, p.fps)?;
    let frames = exact_frame(c.duration, p.fps)?;
    if frames < 2 {
        return None;
    }
    let target_span = span(c, p);
    if target_span.len() != frames as usize {
        return None;
    }
    // Avoid composition layers, intentional insets/screenshots and ambiguous
    // scene boundaries. Cinema is full-bleed; Clean is left untouched.
    let mut scenes = p.clips.iter().filter(|s| s.track == "Scenes" && overlap(&target_span, &span(s, p)));
    let scene = scenes.next()?;
    if scenes.next().is_some()
        || scene.presentation != ScenePresentation::Cinema
        || scene.transition.kind != TransitionKind::Cut
        || span(scene, p) != target_span
        || exact_frame(scene.start, p.fps)? != start_frame
        || exact_frame(scene.duration, p.fps)? != frames
    {
        return None;
    }
    if p.clips.iter().enumerate().any(|(i, other)|
        (i != index && other.track == "Media" && overlap(&target_span, &span(other,p)))
        || (other.track == "Scenes" && other.transition.kind != TransitionKind::Cut
            && span(other,p).start == target_span.end)
    ) {
        return None;
    }
    Some(MotionTarget {
        clip_id: c.id.clone(),
        asset_id: c.asset_id.clone(),
        start_frame,
        frames,
        start_scale: 1.,
        end_scale: END_SCALE,
    })
}
fn apply_targets(p: &Project, targets: &[MotionTarget]) -> Result<Project, String> {
    let mut next = p.clone();
    for t in targets {
        let clip = next.clips.iter_mut().find(|c| c.id == t.clip_id).ok_or("Missing proposed photo clip")?;
        // Native center zoom means the original cover still fills its entire
        // aperture even at the first/last visible frame; no generated source,
        // external filter, x/y pan or opacity/fade changes.
        clip.keyframes = vec![
            Keyframe::new(Property::Scale, 0, t.start_scale, LINEAR),
            Keyframe::new(Property::Scale, t.frames-1, t.end_scale, LINEAR),
        ];
    }
    next.validate()?;
    Ok(next)
}
pub fn propose(p: &Project) -> Preview {
    let unavailable = |reason| Preview::Unavailable { reason };
    if p.clips.len() > MAX_CLIPS || p.assets.len() > MAX_ASSETS || p.validate().is_err() {
        return unavailable("Project exceeds the bounded photo-polish limit or is invalid.");
    }
    if p.sports_dataset.is_some() || p.fact_research.is_some() || p.reference_edit.is_some() || p.data_story.is_some() || p.research_comparison.is_some() {
        return unavailable("Protect supplied sports/factual/comparison/reference source compositions; this repair is for ordinary cinema photo edits.");
    }
    let Some(before) = metrics(p) else {
        return unavailable("Scheduled motion measurements are unavailable.");
    };
    if before.longest_unanimated_base_still_hold_seconds + EPS < MIN_HOLD_SECONDS {
        return unavailable("No qualifying scheduled unanimated base still hold.");
    }
    let mut targets: Vec<_> = (0..p.clips.len()).filter_map(|i| eligible(p,i)).collect();
    targets.sort_by(|a,b| b.frames.cmp(&a.frames).then(a.start_frame.cmp(&b.start_frame)).then(a.clip_id.cmp(&b.clip_id)));
    targets.truncate(MAX_TARGETS);
    if targets.is_empty() {
        return unavailable("No untouched, full-bleed cinema cover still qualifies. Preserve existing framing and intentional motion choices.");
    }
    let Ok(next) = apply_targets(p, &targets) else {
        return unavailable("Proposed native keyframes failed validation.");
    };
    let Some(after) = metrics(&next) else {
        return unavailable("Proposed timeline measurements are unavailable.");
    };
    // Report actual scheduler change rather than just adding arbitrary keys.
    // A protected longer hold can prevent this conservative batch from
    // improving the headline metric; leave it alone instead of claiming gain.
    if before.longest_unanimated_base_still_hold_seconds - after.longest_unanimated_base_still_hold_seconds < 0.5 {
        return unavailable("The bounded candidate would not meaningfully shorten the measured longest unanimated base still hold.");
    }
    if before.longest_base_still_hold_seconds != after.longest_base_still_hold_seconds
        || before.dominant_base_still_pct != after.dominant_base_still_pct
    {
        return unavailable("Source scheduling changed unexpectedly.");
    }
    let scheduled_motion_frames = targets.iter().map(|t| t.frames.saturating_sub(1)).sum();
    Preview::Available { plan: MotionPlan {
        revision: p.revision,
        targets,
        before_longest_static_seconds: before.longest_unanimated_base_still_hold_seconds,
        after_longest_static_seconds: after.longest_unanimated_base_still_hold_seconds,
        scheduled_motion_frames,
    }}
}
/// Recompute from the exact live snapshot (never trust frame values from a
/// caller). A caller must bind project ID/revision and ask before committing.
pub fn apply(p: &Project, expected: &MotionPlan) -> Result<Project, String> {
    let Preview::Available { plan } = propose(p) else { return Err("Photo-polish candidate no longer available; review again.".into()) };
    if &plan != expected {
        return Err("Photo-polish plan changed; review the current revision.".into());
    }
    apply_targets(p, &plan.targets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Asset;
    fn fixture() -> Project {
        let mut p = Project { duration: 12., revision: 5, ..Default::default() };
        for (id, name, kind, duration) in [("image1", "Original photo 1", "image",0.),("image2","Original photo 2","image",0.),("audio","Original audio","audio",12.)] {
            p.assets.push(Asset { id:id.into(),name:name.into(),kind:kind.into(),url:format!("/media/{id}.{}",if kind=="image"{"png"}else{"wav"}),duration,source:None,voiceover:None,efhub_capture:None });
        }
        for (start,duration,id) in [(0.,5.,"image1"),(5.,4.,"image2"),(9.,3.,"image1")] {
            let mut scene = Clip::new("Scenes",start,duration,"Original authored title");
            scene.presentation=ScenePresentation::Cinema;
            p.clips.push(scene);
            let mut c=Clip::new("Media",start,duration,"");
            c.asset_id=id.into(); c.motion="none".into(); p.clips.push(c);
        }
        let mut voice=Clip::new("Voice",0.,12.,"");voice.asset_id="audio".into();voice.volume=0.7;p.clips.push(voice);
        p.clips.push(Clip::new("Captions",0.,2.,"Original caption"));
        p.validate().unwrap();p
    }
    fn plan(p:&Project)->MotionPlan { let Preview::Available{plan}=propose(p) else {panic!("expected available plan")};plan }
    #[test]
    fn exact_bounded_copy_changes_only_native_scale_keys_and_measured_static_hold() {
        for fps in [24,25,30] {
            let mut p=fixture();p.fps=fps;
            let approved=plan(&p);
            assert_eq!(approved,plan(&p));
            assert_eq!(approved.targets.len(),2);
            assert_eq!(approved.before_longest_static_seconds,5.);
            assert_eq!(approved.after_longest_static_seconds,3.);
            assert_eq!(approved.scheduled_motion_frames,9*fps-2);
            let next=apply(&p,&approved).unwrap();assert_eq!(next.revision,p.revision);
            let mut restored=next.clone();
            for t in approved.targets {
                let clip=restored.clips.iter_mut().find(|c|c.id==t.clip_id).unwrap();
                assert_eq!(clip.keyframes.len(),2);
                for frame in 0..t.frames {
                    let s=crate::keyframes::sample(&clip.keyframes,Property::Scale,1.,frame as f64);
                    assert!((1.-EPS..=END_SCALE+EPS).contains(&s));
                    if frame==0 {assert_eq!(s,1.);}
                    if frame==t.frames-1 {assert_eq!(s,END_SCALE);}
                }
                clip.keyframes.clear();
            }
            assert_eq!(restored,p,"all media source/timing/text/audio/project fields unchanged");
        }
    }
    #[test]
    fn rejects_tamper_stale_and_existing_authored_protection() {
        let p=fixture();let mut approved=plan(&p);approved.targets[0].end_scale=2.;
        assert!(apply(&p,&approved).is_err());
        let approved=plan(&p);let mut stale=p.clone();stale.revision+=1;
        assert!(apply(&stale,&approved).is_err());
        let mut cases=vec![];
        let mut q=p.clone();q.clips[1].motion="drift".into();cases.push(q);
        let mut q=p.clone();q.clips[1].keyframes.push(Keyframe::new(Property::Opacity,0,1.,LINEAR));cases.push(q);
        let mut q=p.clone();q.clips[1].effects.fit="contain".into();cases.push(q);
        let mut q=p.clone();q.clips[1].scale=1.02;cases.push(q);
        let mut q=p.clone();q.clips[0].presentation=ScenePresentation::Clean;cases.push(q);
        let mut q=p.clone();let mut overlay=Clip::new("Media",1.,1.,"");overlay.asset_id="image2".into();q.clips.push(overlay);cases.push(q);
        let mut q=p.clone();q.clips[2].transition=crate::transitions::SceneTransition{kind:TransitionKind::DipBlack,frames:6};cases.push(q);
        for q in cases {assert!(eligible(&q,1).is_none());assert!(apply(&q,&approved).is_err());}
    }
    #[test]
    fn reference_project_is_protected_even_when_static_photo_is_eligible() {
        use crate::reference_style::{Cadence, Look, ReferenceStyle};
        let mut p=fixture();
        let profile=ReferenceStyle {
            duration_seconds:8.,display_aspect:9./16.,landscape:false,sampling_fps:8.,sample_count:64,
            cadence:Cadence{cut_candidates:7,median_shot_seconds:1.,p25_shot_seconds:1.,p75_shot_seconds:1.,
                shots_per_minute:60.,duration_fractions:[0.,1.,0.,0.],confidence:0.8},
            transitions:None,
            look:Look{brightness:0.6,contrast:0.25,saturation:0.6,global_motion:0.09,motion_samples:45},
            muted_look:None,motion:None,raw_look:None,raw_look_sample_count:0,raw_look_sampled_seconds:None,audio:None,rhythm:None,
        };
        for id in ["a".repeat(32), "b".repeat(32)] {
            p.assets.push(Asset { id:id.clone(),name:"Original reference fixture".into(),kind:"video".into(),
                url:format!("/media/{id}.mp4"),duration:12.,source:None,voiceover:None,efhub_capture:None });
        }
        p.reference_edit=Some(crate::reference_edit::ReferenceEditSnapshot {
            reference_asset_id:"a".repeat(32),raw_asset_id:"b".repeat(32),profile,preserve_original_audio:false,montage_reordered:false,
        });
        p.validate().unwrap();
        assert!(eligible(&p,1).is_some());
        assert!(matches!(propose(&p),Preview::Unavailable{reason} if reason.contains("reference")));
    }
    #[test]
    fn no_invented_motion_for_video_or_non_grid_or_no_gain() {
        let mut p=fixture();p.assets[0].kind="video".into();p.assets[0].duration=9.;
        assert!(eligible(&p,1).is_none());
        let mut p=fixture();p.clips[1].start=0.01; p.clips[1].duration-=0.01;
        assert!(eligible(&p,1).is_none());
        let mut p=fixture();p.clips[1].effects.fit="contain".into();
        assert!(matches!(propose(&p),Preview::Unavailable{..}));
    }
}
