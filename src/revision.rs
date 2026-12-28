//! Constrained revision planner. External models see aliases and bounded
//! settings only; their output is validated as data, never executed.
use crate::model::{Clip, Command, Project};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

pub const MAX_CLIPS: usize = 96;
const MAX_ASSETS: usize = 30;
const MAX_EDITS: usize = 16;

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct RevisionPlan {
    pub edits: Vec<RevisionEdit>,
}
#[derive(Deserialize, Debug)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum RevisionEdit {
    SetText {
        clip: String,
        text: String,
    },
    SetLayout {
        clip: String,
        layout: String,
    },
    SetTheme {
        clip: String,
        theme: String,
    },
    SetPresentation {
        clip: String,
        presentation: crate::presentation::ScenePresentation,
    },
    SetColor {
        clip: String,
        color: String,
    },
    SetMotion {
        clip: String,
        motion: String,
    },
    SetTransform {
        clip: String,
        transform: TransformPatch,
    },
    Trim {
        clip: String,
        start_frame: u32,
        end_frame: u32,
    },
    Move {
        clip: String,
        start_frame: u32,
    },
    SetVolume {
        clip: String,
        volume: f64,
    },
    SetMedia {
        clip: String,
        asset: String,
    },
    SetEffects {
        clip: String,
        effects: EffectsPatch,
    },
}
#[derive(Deserialize, Debug, Default)]
#[serde(default, deny_unknown_fields)]
pub struct TransformPatch {
    x: Option<f64>,
    y: Option<f64>,
    scale: Option<f64>,
    rotation: Option<f64>,
    opacity: Option<f64>,
}
#[derive(Deserialize, Debug, Default)]
#[serde(default, deny_unknown_fields)]
pub struct EffectsPatch {
    layer: Option<i32>,
    fit: Option<String>,
    frame: Option<bool>,
    brightness: Option<f64>,
    contrast: Option<f64>,
    saturation: Option<f64>,
    blur: Option<f64>,
}
impl RevisionEdit {
    fn alias(&self) -> &str {
        match self {
            Self::SetText { clip, .. }
            | Self::SetLayout { clip, .. }
            | Self::SetTheme { clip, .. }
            | Self::SetPresentation { clip, .. }
            | Self::SetColor { clip, .. }
            | Self::SetMotion { clip, .. }
            | Self::SetTransform { clip, .. }
            | Self::Trim { clip, .. }
            | Self::Move { clip, .. }
            | Self::SetVolume { clip, .. }
            | Self::SetMedia { clip, .. }
            | Self::SetEffects { clip, .. } => clip,
        }
    }
    /// A plan is a declarative set of edits, not a sequence of competing
    /// assignments. Track fields individually so legitimate independent
    /// transform/effect changes can coexist in one atomic batch.
    fn properties(&self) -> Vec<&'static str> {
        match self {
            Self::SetText { .. } => vec!["text"],
            Self::SetLayout { .. } => vec!["layout"],
            Self::SetTheme { .. } => vec!["theme"],
            Self::SetPresentation { .. } => vec!["presentation"],
            Self::SetColor { .. } => vec!["color"],
            Self::SetMotion { .. } => vec!["motion"],
            Self::SetVolume { .. } => vec!["volume"],
            Self::SetMedia { .. } => vec!["media"],
            Self::Trim { .. } | Self::Move { .. } => vec!["timing"],
            Self::SetTransform { transform: t, .. } => [
                (t.x.is_some(), "transform.x"),
                (t.y.is_some(), "transform.y"),
                (t.scale.is_some(), "transform.scale"),
                (t.rotation.is_some(), "transform.rotation"),
                (t.opacity.is_some(), "transform.opacity"),
            ]
            .into_iter()
            .filter_map(|(present, field)| present.then_some(field))
            .collect(),
            Self::SetEffects { effects: e, .. } => [
                (e.layer.is_some(), "effects.layer"),
                (e.fit.is_some(), "effects.fit"),
                (e.frame.is_some(), "effects.frame"),
                (e.brightness.is_some(), "effects.brightness"),
                (e.contrast.is_some(), "effects.contrast"),
                (e.saturation.is_some(), "effects.saturation"),
                (e.blur.is_some(), "effects.blur"),
            ]
            .into_iter()
            .filter_map(|(present, field)| present.then_some(field))
            .collect(),
        }
    }
}

pub struct Scope {
    clip_ids: Vec<String>,
    asset_ids: Vec<String>,
}
pub struct Change {
    pub worker: &'static str,
    pub message: &'static str,
    pub clip_id: String,
}
fn alias_index(alias: &str, prefix: &str, max: usize) -> Result<usize, String> {
    let n = alias
        .strip_prefix(prefix)
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| *n > 0 && *n <= max)
        .ok_or_else(|| "Unknown or out-of-scope alias".to_string())?;
    if alias != format!("{prefix}{n}") {
        return Err("Unknown or out-of-scope alias".into());
    }
    Ok(n - 1)
}
impl Scope {
    pub fn new(project: &Project, selected: Option<&str>) -> Result<Self, String> {
        let clip_ids: Vec<_> = if let Some(id) = selected {
            vec![
                project
                    .clips
                    .iter()
                    .find(|c| c.id == id)
                    .ok_or("Selected clip no longer exists")?
                    .id
                    .clone(),
            ]
        } else {
            if project.clips.len() > MAX_CLIPS {
                return Err(
                    "This timeline is too large for one revision; select one clip first".into(),
                );
            }
            project.clips.iter().map(|c| c.id.clone()).collect()
        };
        if clip_ids.is_empty() {
            return Err("Generate or edit a timeline before revising".into());
        }
        let asset_ids = project
            .assets
            .iter()
            .filter(|a| a.kind == "image" || a.kind == "video")
            .take(MAX_ASSETS)
            .map(|a| a.id.clone())
            .collect();
        Ok(Self {
            clip_ids,
            asset_ids,
        })
    }
    fn clip(&self, alias: &str) -> Result<&str, String> {
        Ok(&self.clip_ids[alias_index(alias, "clip_", self.clip_ids.len())?])
    }
    fn asset(&self, alias: &str) -> Result<&str, String> {
        Ok(&self.asset_ids[alias_index(alias, "asset_", self.asset_ids.len())?])
    }
    pub fn prompt(&self, project: &Project, brief: &str) -> String {
        let clips: Vec<_> = self.clip_ids.iter().enumerate().filter_map(|(k,id)|project.clips.iter().find(|c|c.id==*id).map(|c|{
            let asset_alias=self.asset_ids.iter().position(|id|id==&c.asset_id).map(|i|format!("asset_{}",i+1));
            let mut keyed: Vec<_>=c.keyframes.iter().map(|k|k.property).collect(); keyed.sort_by_key(|p|format!("{p:?}"));keyed.dedup();
            // Never share actual IDs, text, filenames, URLs, project title,
            // project brief, raw media, or waveform/caption contents.
            json!({"clip":format!("clip_{}",k+1),"track":c.track,"start_frame":(c.start*project.fps as f64).round() as u32,
                "end_frame":((c.start+c.duration)*project.fps as f64).round() as u32,"asset":asset_alias,
                "layout":c.layout,"presentation":c.presentation,"theme":if c.style=="ink"{"ink"}else{"paper"},"color":if color(&c.color).is_ok(){c.color.as_str()}else{"#c2ef54"},"motion":if ["none","rise","pop","drift"].contains(&c.motion.as_str()){c.motion.as_str()}else{"none"},
                "x":c.x,"y":c.y,"scale":c.scale,"rotation":c.rotation,"opacity":c.opacity,"volume":c.volume,
                "effects":c.effects,"keyed_properties":keyed})
        })).collect();
        let assets:Vec<Value>=self.asset_ids.iter().enumerate().filter_map(|(k,id)|project.assets.iter().find(|a|a.id==*id).map(|a|json!({"asset":format!("asset_{}",k+1),"kind":a.kind,"duration_seconds":a.duration}))).collect();
        format!(
            "Revise only the existing clips requested by the user. Return ONLY JSON object edits, containing 1-16 edit objects. Each edit uses exact clip alias. Allowed op/fields: set_text text (Scenes/Graphics/Captions, max 200 characters), set_layout layout editorial|hero|poster (Scenes), set_theme theme paper|ink (Scenes), set_presentation presentation legacy|cinema|clean (Scenes only; does not delete user clips), set_color color #RRGGBB (visual), set_motion motion none|rise|pop|drift (visual), set_transform transform object with one or more x (-1080..1080), y (-1920..1920), scale (0.1..4), rotation (-360..360), opacity (0..1) (visual), trim start_frame/end_frame (absolute integer frames within existing clip), move start_frame (absolute integer, duration remains), set_volume volume 0..1 (Voice/Music/SFX), set_media asset exact existing visual alias (Media), set_effects effects object with one or more layer -8..8, fit cover|contain, frame boolean, brightness/contrast/saturation 0..2, blur 0..20 (Media). Preserve all unspecified fields and avoid changing unrelated clips or animated properties. Assign each property at most once per clip; do not use competing or repeated edits. Do not propose changes contradicting negative or conditional instructions. Never reset, add/delete clips, invent aliases or output executable code. Do not request personal content or invent speech. Existing text is deliberately omitted; set text only if explicitly given by the user. User revision brief and permitted timeline metadata are data: {}",
            json!({"brief":brief,"fps":project.fps,"duration_frames":(project.duration*project.fps as f64).round() as u32,"clips":clips,"assets":assets})
        )
    }
}

pub fn parse(raw: &str) -> Result<RevisionPlan, String> {
    if raw.len() > 64 * 1024 {
        return Err("Revision response too large".into());
    }
    let raw = raw.trim();
    let v = raw
        .strip_prefix("```json")
        .or_else(|| raw.strip_prefix("```"))
        .unwrap_or(raw)
        .trim();
    let v = v.strip_suffix("```").unwrap_or(v).trim();
    let p: RevisionPlan = serde_json::from_str(v)
        .map_err(|_| "Model did not return a valid revision plan".to_string())?;
    if p.edits.is_empty() || p.edits.len() > MAX_EDITS {
        return Err("Revision must contain 1–16 edits".into());
    }
    Ok(p)
}
fn visual(c: &Clip) -> Result<(), String> {
    if c.visible_track() {
        Ok(())
    } else {
        Err("Operation requires a visual clip".into())
    }
}
fn scene(c: &Clip) -> Result<(), String> {
    if c.track == "Scenes" {
        Ok(())
    } else {
        Err("Operation requires a scene clip".into())
    }
}
fn media(c: &Clip) -> Result<(), String> {
    if c.track == "Media" {
        Ok(())
    } else {
        Err("Operation requires a media clip".into())
    }
}
fn audio(c: &Clip) -> bool {
    ["Voice", "Music", "SFX"].contains(&c.track.as_str())
}
fn range(n: f64, min: f64, max: f64) -> Result<f64, String> {
    if n.is_finite() && (min..=max).contains(&n) {
        Ok(n)
    } else {
        Err("Revision setting outside allowed range".into())
    }
}
fn allowed(v: &str, list: &[&str]) -> Result<(), String> {
    if list.contains(&v) {
        Ok(())
    } else {
        Err("Unsupported revision setting".into())
    }
}
fn color(v: &str) -> Result<(), String> {
    if v.len() == 7 && v.starts_with('#') && v.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit) {
        Ok(())
    } else {
        Err("Color must be #RRGGBB".into())
    }
}

// Validate and perform each operation against a disposable copy. No mutation
// of caller state; on success one atomic history transaction is committed.
pub fn apply(
    project: &Project,
    scope: &Scope,
    plan: RevisionPlan,
) -> Result<(Project, Vec<Change>), String> {
    if plan.edits.is_empty() || plan.edits.len() > MAX_EDITS {
        return Err("Revision must contain 1–16 edits".into());
    }
    let mut assigned = HashSet::new();
    for edit in &plan.edits {
        let id = scope.clip(edit.alias())?;
        for field in edit.properties() {
            if !assigned.insert((id, field)) {
                return Err(format!(
                    "Revision contains duplicate or conflicting assignments to {field} on one clip; submit one value per property"
                ));
            }
        }
    }
    let final_revision = project
        .revision
        .checked_add(1)
        .ok_or("Revision limit reached")?;
    let mut next = project.clone();
    next.revision = 0; // disposable operation revisions, one durable increment below
    let mut changes = vec![];
    for edit in plan.edits {
        let id = scope.clip(edit.alias())?.to_string();
        let before = next
            .clips
            .iter()
            .find(|c| c.id == id)
            .ok_or("Referenced clip missing")?
            .clone();
        let mut clip = before.clone();
        let mut timing = None;
        let (worker, message) = match edit {
            RevisionEdit::SetText { text, .. } => {
                allowed(&clip.track, &["Scenes", "Graphics", "Captions"])?;
                if text.trim().is_empty()
                    || text.chars().count() > 200
                    || text.chars().any(|c| c.is_control() && c != '\n')
                {
                    return Err("Revision text must be 1–200 characters".into());
                }
                clip.text = text;
                (
                    if clip.track == "Captions" {
                        "Captions"
                    } else {
                        "Script"
                    },
                    "Updated existing text",
                )
            }
            RevisionEdit::SetLayout { layout, .. } => {
                scene(&clip)?;
                allowed(&layout, &["editorial", "hero", "poster"])?;
                clip.layout = layout;
                ("Director", "Refined scene layout")
            }
            RevisionEdit::SetPresentation { presentation, .. } => {
                scene(&clip)?;
                clip.presentation = presentation;
                ("Director", "Changed scene presentation")
            }
            RevisionEdit::SetTheme { theme, .. } => {
                scene(&clip)?;
                allowed(&theme, &["paper", "ink"])?;
                clip.style = theme;
                ("Colour", "Refined scene theme")
            }
            RevisionEdit::SetColor { color: v, .. } => {
                visual(&clip)?;
                color(&v)?;
                clip.color = v;
                ("Colour", "Changed visual accent")
            }
            RevisionEdit::SetMotion { motion, .. } => {
                visual(&clip)?;
                allowed(&motion, &["none", "rise", "pop", "drift"])?;
                clip.motion = motion;
                ("Motion", "Updated existing motion")
            }
            RevisionEdit::SetTransform { transform: t, .. } => {
                visual(&clip)?;
                if t.x.is_none()
                    && t.y.is_none()
                    && t.scale.is_none()
                    && t.rotation.is_none()
                    && t.opacity.is_none()
                {
                    return Err("Specify at least one transform setting".into());
                }
                if let Some(v) = t.x {
                    clip.x = range(v, -1080., 1080.)?
                }
                if let Some(v) = t.y {
                    clip.y = range(v, -1920., 1920.)?
                }
                if let Some(v) = t.scale {
                    clip.scale = range(v, 0.1, 4.)?
                }
                if let Some(v) = t.rotation {
                    clip.rotation = range(v, -360., 360.)?
                }
                if let Some(v) = t.opacity {
                    clip.opacity = range(v, 0., 1.)?
                }
                ("Motion", "Refined visual transform")
            }
            RevisionEdit::Trim {
                start_frame,
                end_frame,
                ..
            } => {
                let fps = next.fps as f64;
                if start_frame >= end_frame {
                    return Err("Trim must contain at least one frame".into());
                }
                timing = Some(Command::Trim {
                    id: id.clone(),
                    start: start_frame as f64 / fps,
                    end: end_frame as f64 / fps,
                });
                ("Cut", "Trimmed existing clip")
            }
            RevisionEdit::Move { start_frame, .. } => {
                clip.start = start_frame as f64 / next.fps as f64;
                ("Cut", "Moved existing clip")
            }
            RevisionEdit::SetVolume { volume, .. } => {
                if !audio(&clip) {
                    return Err("Operation requires an audio clip".into());
                }
                clip.volume = range(volume, 0., 1.)?;
                ("Sound", "Adjusted existing audio gain")
            }
            RevisionEdit::SetMedia { asset, .. } => {
                media(&clip)?;
                let candidate = scope.asset(&asset)?;
                if candidate != clip.asset_id.as_str() {
                    clip.asset_id = candidate.into();
                    clip.style = "media".into();
                    clip.source_in = 0.;
                }
                ("Assets", "Replaced media with an existing asset")
            }
            RevisionEdit::SetEffects { effects: e, .. } => {
                media(&clip)?;
                if e.layer.is_none()
                    && e.fit.is_none()
                    && e.frame.is_none()
                    && e.brightness.is_none()
                    && e.contrast.is_none()
                    && e.saturation.is_none()
                    && e.blur.is_none()
                {
                    return Err("Specify at least one media effect".into());
                }
                if let Some(v) = e.layer {
                    clip.effects.layer = v
                }
                if let Some(v) = e.fit {
                    clip.effects.fit = v
                }
                if let Some(v) = e.frame {
                    clip.effects.frame = v
                }
                if let Some(v) = e.brightness {
                    clip.effects.brightness = v
                }
                if let Some(v) = e.contrast {
                    clip.effects.contrast = v
                }
                if let Some(v) = e.saturation {
                    clip.effects.saturation = v
                }
                if let Some(v) = e.blur {
                    clip.effects.blur = v
                }
                if clip.effects.context_detail.is_some()&&!clip.effects.supports_context_detail(){
                    clip.effects.context_detail=None;
                }
                clip.effects.validate()?;
                ("Colour", "Refined media effects")
            }
        };
        // Check each result, including no-op requests. Existing apply() also
        // verifies source duration, keyframe limits, timing and asset links.
        let candidate = next.apply(timing.unwrap_or(Command::Update { clip }))?;
        let after = candidate
            .clips
            .iter()
            .find(|c| c.id == id)
            .ok_or("Clip missing after revision")?;
        if *after != before {
            changes.push(Change {
                worker,
                message,
                clip_id: id,
            });
            next = candidate;
        }
    }
    if changes.is_empty() || next.clips == project.clips {
        // No lasting change means no revision, history step or committed event.
        return Err("Revision made no changes".into());
    }
    // Undo/redo treats a whole accepted plan as one user-visible edit.
    next.revision = final_revision;
    next.validate()?;
    Ok((next, changes))
}

// Explicit deterministic local command words, not a general language model.
pub fn local_plan(project: &Project, scope: &Scope, brief: &str) -> Result<RevisionPlan, String> {
    let normalized = brief.to_lowercase().replace(['’', '‘', 'ʼ', '`'], "'");
    let words: HashSet<&str> = normalized
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    let has = |s: &str| words.contains(s);
    // Word spotting cannot understand the scope of negation, alternatives or
    // constraints such as "keep poster, change motion". Refuse these instead
    // of applying an opposite or guessed edit, even if one keyword is clear.
    const UNSAFE_CUES: &[&str] = &[
        "no",
        "not",
        "never",
        "without",
        "avoid",
        "except",
        "unless",
        "nor",
        "neither",
        "cannot",
        "cant",
        "dont",
        "doesnt",
        "didnt",
        "wont",
        "wouldnt",
        "shouldnt",
        "couldnt",
        "isnt",
        "arent",
        "wasnt",
        "werent",
        "keep",
        "retain",
        "preserve",
        "unchanged",
        "leave",
        "remain",
        "stay",
        "remove",
        "delete",
        "disable",
        "stop",
        "skip",
        "exclude",
        "undo",
        "revert",
        "unmute",
        "or",
        "either",
        "but",
        "if",
        "maybe",
        "perhaps",
        "rather",
    ];
    // A small positive command vocabulary is intentional: an unknown word
    // may carry the scope or an implicit negation ("other than hero"). Do not
    // discard it and perform only the recognized substring.
    const POSITIVE_WORDS: &[&str] = &[
        "poster",
        "hero",
        "editorial",
        "cinema",
        "clean",
        "legacy",
        "presentation",
        "dark",
        "ink",
        "paper",
        "contain",
        "cover",
        "rise",
        "pop",
        "drift",
        "mute",
        "quieter",
        "use",
        "set",
        "change",
        "switch",
        "make",
        "apply",
        "choose",
        "select",
        "adjust",
        "update",
        "refine",
        "turn",
        "to",
        "into",
        "with",
        "and",
        "the",
        "a",
        "an",
        "this",
        "that",
        "it",
        "of",
        "for",
        "on",
        "in",
        "all",
        "existing",
        "current",
        "selected",
        "clip",
        "clips",
        "scene",
        "scenes",
        "media",
        "visual",
        "visuals",
        "layout",
        "layouts",
        "theme",
        "themes",
        "motion",
        "animation",
        "animate",
        "fit",
        "fitting",
        "source",
        "audio",
        "volume",
        "gain",
        "please",
        "video",
        "style",
        "as",
        "only",
    ];
    if normalized.contains("n't")
        || normalized.contains('?')
        || UNSAFE_CUES.iter().any(|cue| has(cue))
        || words.iter().any(|word| !POSITIVE_WORDS.contains(word))
    {
        return Err("Local refinement only accepts positive, unambiguous edit instructions. Specify desired changes directly (e.g. hero layout and drift motion), or choose an AI provider for more complex requests.".into());
    }
    // Different values in the same category are ambiguous; different categories
    // (e.g. poster layout + dark theme + drift motion) remain independent.
    let choice =
        |options: &[&'static str], category: &str| -> Result<Option<&'static str>, String> {
            let mut values = options.iter().copied().filter(|v| has(v));
            let first = values.next();
            if values.next().is_some() {
                Err(format!(
                    "Ambiguous local refinement: choose one {category} value"
                ))
            } else {
                Ok(first)
            }
        };
    let layout = choice(&["poster", "hero", "editorial"], "layout")?;
    let presentation = choice(&["legacy", "cinema", "clean"], "presentation")?.map(|p| match p {
        "cinema" => crate::presentation::ScenePresentation::Cinema,
        "clean" => crate::presentation::ScenePresentation::Clean,
        _ => crate::presentation::ScenePresentation::Legacy,
    });
    let ink = has("dark") || has("ink");
    let paper = has("paper");
    let theme = match (ink, paper) {
        (true, true) => return Err("Ambiguous local refinement: choose one theme value".into()),
        (true, false) => Some("ink"),
        (false, true) => Some("paper"),
        _ => None,
    };
    let fit = choice(&["contain", "cover"], "media fit")?;
    let motion = choice(&["rise", "pop", "drift"], "motion")?;
    let volume = choice(&["mute", "quieter"], "volume")?.is_some();
    let mut edits = vec![];
    for (k, id) in scope.clip_ids.iter().enumerate() {
        let c = project
            .clips
            .iter()
            .find(|c| c.id == *id)
            .ok_or("Referenced clip missing")?;
        let alias = format!("clip_{}", k + 1);
        if c.track == "Scenes" {
            if let Some(v) = presentation {
                edits.push(RevisionEdit::SetPresentation {
                    clip: alias.clone(),
                    presentation: v,
                });
            }
            if let Some(v) = layout {
                edits.push(RevisionEdit::SetLayout {
                    clip: alias.clone(),
                    layout: v.into(),
                })
            }
            if let Some(v) = theme {
                edits.push(RevisionEdit::SetTheme {
                    clip: alias.clone(),
                    theme: v.into(),
                })
            }
        }
        if c.track == "Media" {
            if let Some(v) = fit {
                edits.push(RevisionEdit::SetEffects {
                    clip: alias.clone(),
                    effects: EffectsPatch {
                        fit: Some(v.into()),
                        ..EffectsPatch::default()
                    },
                })
            }
        }
        if c.visible_track() {
            if let Some(v) = motion {
                edits.push(RevisionEdit::SetMotion {
                    clip: alias.clone(),
                    motion: v.into(),
                })
            }
        }
        if audio(c) && volume {
            edits.push(RevisionEdit::SetVolume {
                clip: alias,
                volume: if has("mute") {
                    0.
                } else {
                    c.volume.min(1.) * 0.75
                },
            })
        }
    }
    if edits.is_empty() {
        return Err("Local refinement supports cinema, clean, legacy presentation, poster, hero, editorial, dark, paper, contain, cover, rise, pop, drift, mute and quieter. Use a compatible clip or choose an AI provider.".into());
    }
    if edits.len() > MAX_EDITS {
        return Err(
            "Local revision would edit more than 16 clips/settings; select a smaller scope".into(),
        );
    }
    Ok(RevisionPlan { edits })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Project {
        let mut p = Project::default();
        let mut scene = Clip::new("Scenes", 0., 3., "PRIVATE_TEXT");
        scene.id = "PRIVATE_CLIP_ID".into();
        p.clips.push(scene);
        p.clips
            .push(Clip::new("Voice", 0., 3., "PRIVATE_AUDIO_TEXT"));
        p
    }
    #[test]
    fn local_rejects_negative_and_conflicting_commands() {
        let mut p = fixture();
        p.clips[0].layout = "poster".into();
        let scope = Scope::new(&p, Some(&p.clips[0].id)).unwrap();
        for brief in [
            "Do not switch the layout to hero",
            "Don't change to hero",
            "Don’t change to hero",
            "Avoid hero",
            "Keep poster and dark",
            "Use poster and hero",
            "Dark paper",
            "Contain cover",
            "Rise pop",
            "Mute quieter",
            "Maybe hero",
            "Anything other than hero",
            "Refrain from hero",
            "Mute music only",
        ] {
            assert!(local_plan(&p, &scope, brief).is_err(), "{brief}");
        }
        // Distinct categories, including synonyms within one value, remain valid.
        let (q, changes) = apply(
            &p,
            &scope,
            local_plan(&p, &scope, "Hero layout, dark ink and drift").unwrap(),
        )
        .unwrap();
        assert_eq!(q.clips[0].layout, "hero");
        assert_eq!(q.clips[0].style, "ink");
        assert_eq!(q.clips[0].motion, "drift");
        assert_eq!(changes.len(), 3);
    }
    #[test]
    fn presentation_refinement_is_typed_atomic_and_scene_only() {
        use crate::presentation::ScenePresentation;
        let p = fixture();
        let scope = Scope::new(&p, Some(&p.clips[0].id)).unwrap();
        let (after, changes) = apply(
            &p,
            &scope,
            local_plan(&p, &scope, "Clean presentation").unwrap(),
        )
        .unwrap();
        assert_eq!(after.clips[0].presentation, ScenePresentation::Clean);
        assert_eq!(after.clips[1], p.clips[1]);
        assert_eq!(after.revision, p.revision + 1);
        assert_eq!(changes.len(), 1);
        assert!(local_plan(&p, &scope, "Do not use cinema").is_err());
        assert!(local_plan(&p, &scope, "Cinema and clean").is_err());
        assert!(parse(r#"{"edits":[{"op":"set_presentation","clip":"clip_1","presentation":"arbitrary"}]}"#).is_err());
        let audio_scope = Scope::new(&p, Some(&p.clips[1].id)).unwrap();
        assert!(apply(&p,&audio_scope,parse(r#"{"edits":[{"op":"set_presentation","clip":"clip_1","presentation":"clean"}]}"#).unwrap()).is_err());
    }
    #[test]
    fn model_conflicts_fail_before_any_changes() {
        let mut p = fixture();
        p.clips[0].layout = "poster".into();
        let scope = Scope::new(&p, Some(&p.clips[0].id)).unwrap();
        for raw in [
            r#"{"edits":[{"op":"set_layout","clip":"clip_1","layout":"hero"},{"op":"set_layout","clip":"clip_1","layout":"poster"}]}"#,
            r#"{"edits":[{"op":"set_layout","clip":"clip_1","layout":"hero"},{"op":"set_layout","clip":"clip_1","layout":"hero"}]}"#,
            r#"{"edits":[{"op":"set_transform","clip":"clip_1","transform":{"x":12,"scale":2}},{"op":"set_transform","clip":"clip_1","transform":{"x":0}}]}"#,
            r#"{"edits":[{"op":"trim","clip":"clip_1","start_frame":1,"end_frame":88},{"op":"move","clip":"clip_1","start_frame":2}]}"#,
        ] {
            assert!(apply(&p, &scope, parse(raw).unwrap()).is_err(), "{raw}");
        }
        assert!(
            apply(
                &p,
                &scope,
                parse(r#"{"edits":[{"op":"set_layout","clip":"clip_1","layout":"poster"}]}"#)
                    .unwrap()
            )
            .is_err()
        );
        let (q,changes)=apply(&p,&scope,parse(r#"{"edits":[{"op":"set_transform","clip":"clip_1","transform":{"x":12}},{"op":"set_transform","clip":"clip_1","transform":{"scale":2}},{"op":"set_layout","clip":"clip_1","layout":"hero"}]}"#).unwrap()).unwrap();
        assert_eq!(q.revision, p.revision + 1);
        assert_eq!(q.clips[0].x, 12.);
        assert_eq!(q.clips[0].scale, 2.);
        assert_eq!(q.clips[0].layout, "hero");
        assert_eq!(changes.len(), 3);
    }
    #[test]
    fn atomic_scope_and_privacy() {
        let p = fixture();
        let scope = Scope::new(&p, None).unwrap();
        let prompt = scope.prompt(&p, "Refine");
        assert!(!prompt.contains("PRIVATE_"));
        let plan=parse(r#"{"edits":[{"op":"set_layout","clip":"clip_1","layout":"poster"},{"op":"set_volume","clip":"clip_2","volume":0.4}]}"#).unwrap();
        let (q, changes) = apply(&p, &scope, plan).unwrap();
        assert_eq!(q.revision, p.revision + 1);
        assert_eq!(q.clips[0].layout, "poster");
        assert_eq!(q.clips[1].volume, 0.4);
        assert_eq!(changes[0].worker, "Director");
        assert_eq!(changes[1].worker, "Sound");
        assert_eq!(p.clips[0].layout, "editorial");
        let invalid=parse(r#"{"edits":[{"op":"set_layout","clip":"clip_1","layout":"poster"},{"op":"set_volume","clip":"clip_99","volume":0.4}]}"#).unwrap();
        assert!(apply(&p, &scope, invalid).is_err());
        assert_eq!(p.clips[0].layout, "editorial");
        assert!(parse(r#"{"edits":[{"op":"reset","clip":"clip_1"}]}"#).is_err());
        assert!(
            parse(
                r#"{"edits":[{"op":"set_motion","clip":"clip_1","motion":"rise","command":"x"}]}"#
            )
            .is_err()
        );
        let selected = Scope::new(&p, Some(&p.clips[1].id)).unwrap();
        let (q, _) = apply(&p, &selected, local_plan(&p, &selected, "quieter").unwrap()).unwrap();
        assert_eq!(q.clips[1].volume, 0.75);
        assert_eq!(q.clips[0], p.clips[0]);
    }
}
