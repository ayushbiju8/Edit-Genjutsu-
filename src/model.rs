use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Asset {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub url: String,
    pub duration: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Clip {
    pub id: String,
    pub track: String,
    pub start: f64,
    pub duration: f64,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub asset_id: String,
    #[serde(default)]
    pub style: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub motion: String,
    #[serde(default)]
    pub source_in: f64,
    #[serde(default = "one")]
    pub volume: f64,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default = "one")]
    pub scale: f64,
}
fn one() -> f64 {
    1.0
}
impl Clip {
    pub fn new(track: &str, start: f64, duration: f64, text: &str) -> Self {
        Self {
            id: Uuid::new_v4().simple().to_string(),
            track: track.into(),
            start,
            duration,
            text: text.into(),
            asset_id: String::new(),
            style: "paper".into(),
            color: "#c2ef54".into(),
            motion: "rise".into(),
            source_in: 0.,
            volume: 1.,
            x: 0.,
            y: 0.,
            scale: 1.,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Project {
    pub revision: u64,
    pub title: String,
    pub duration: f64,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub brief: String,
    pub assets: Vec<Asset>,
    pub clips: Vec<Clip>,
}
impl Default for Project {
    fn default() -> Self {
        Self {
            revision: 0,
            title: "Untitled Reel".into(),
            duration: 30.,
            fps: 30,
            width: 1080,
            height: 1920,
            brief: "".into(),
            assets: vec![],
            clips: vec![],
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    Add {
        clip: Clip,
    },
    Update {
        clip: Clip,
    },
    Remove {
        id: String,
    },
    Split {
        id: String,
        at: f64,
    },
    Reset {
        title: String,
        duration: f64,
        brief: String,
    },
    AddAsset {
        asset: Asset,
    },
}
impl Project {
    pub fn validate(&self) -> Result<(), String> {
        if !self.duration.is_finite() || self.duration < 1. || self.duration > 120. {
            return Err("Duration must be between 1 and 120 seconds".into());
        }
        if ![24, 25, 30].contains(&self.fps) || self.width != 1080 || self.height != 1920 {
            return Err("Unsupported project format".into());
        }
        let mut seen = std::collections::HashSet::new();
        for c in &self.clips {
            if !seen.insert(&c.id)
                || ![
                    "Scenes", "Media", "Graphics", "Captions", "Voice", "Music", "SFX",
                ]
                .contains(&c.track.as_str())
            {
                return Err("Duplicate ID or invalid track".into());
            }
            if !c.start.is_finite()
                || !c.duration.is_finite()
                || !c.source_in.is_finite()
                || !c.x.is_finite()
                || !c.y.is_finite()
                || !c.scale.is_finite()
                || !c.volume.is_finite()
                || c.start < 0.
                || c.duration < 1. / self.fps as f64 - 0.0001
                || c.start + c.duration > self.duration + 0.0001
                || c.source_in < 0.
                || c.scale < 0.1
                || c.scale > 4.
                || c.volume < 0.
                || c.volume > 2.
                || c.text.len() > 1024
            {
                return Err("Invalid clip properties or time range".into());
            }
            if !c.asset_id.is_empty() {
                let a = self
                    .assets
                    .iter()
                    .find(|a| a.id == c.asset_id)
                    .ok_or("Unknown asset")?;
                if c.track == "Media" && a.kind == "audio"
                    || ["Voice", "Music", "SFX"].contains(&c.track.as_str()) && a.kind != "audio"
                {
                    return Err("Asset has incompatible track type".into());
                }
                if a.kind == "video" || a.kind == "audio" {
                    if a.duration > 0. && c.source_in + c.duration > a.duration + 0.05 {
                        return Err("Clip exceeds source duration".into());
                    }
                }
            }
        }
        Ok(())
    }
    pub fn apply(&self, cmd: Command) -> Result<Self, String> {
        let mut p = self.clone();
        match cmd {
            Command::Add { clip } => p.clips.push(clip),
            Command::Update { clip } => {
                let old = p
                    .clips
                    .iter_mut()
                    .find(|x| x.id == clip.id)
                    .ok_or("Clip missing")?;
                *old = clip;
            }
            Command::Remove { id } => {
                let n = p.clips.len();
                p.clips.retain(|c| c.id != id);
                if n == p.clips.len() {
                    return Err("Clip missing".into());
                }
            }
            Command::Split { id, at } => {
                let idx = p
                    .clips
                    .iter()
                    .position(|c| c.id == id)
                    .ok_or("Clip missing")?;
                let c = &mut p.clips[idx];
                if !at.is_finite() || at <= c.start || at >= c.start + c.duration {
                    return Err("Split must be inside clip".into());
                }
                let offset = at - c.start;
                let mut right = c.clone();
                right.id = Uuid::new_v4().simple().to_string();
                right.start = at;
                right.duration -= offset;
                if !right.asset_id.is_empty() {
                    right.source_in += offset;
                }
                c.duration = offset;
                p.clips.insert(idx + 1, right);
            }
            Command::Reset {
                title,
                duration,
                brief,
            } => {
                p.title = title;
                p.duration = duration;
                p.brief = brief;
                p.clips.clear()
            }
            Command::AddAsset { asset } => {
                if p.assets.iter().any(|x| x.id == asset.id) {
                    return Err("Asset exists".into());
                }
                p.assets.push(asset)
            }
        }
        p.validate()?;
        p.revision += 1;
        Ok(p)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub seq: u64,
    pub worker: String,
    pub phase: String,
    pub message: String,
    pub revision: u64,
    pub target: Option<String>,
    pub track: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scene {
    pub headline: String,
    pub detail: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    pub title: String,
    pub scenes: Vec<Scene>,
}
pub fn rule_plan(brief: &str) -> Plan {
    let segments: Vec<&str> = brief
        .split(['.', '!', '?', '\n', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let words: Vec<&str> = brief.split_whitespace().collect();
    let mut scenes = vec![];
    if segments.len() >= 3 {
        for s in segments.iter().take(8) {
            let w: Vec<&str> = s.split_whitespace().collect();
            scenes.push(Scene {
                headline: w.iter().take(6).copied().collect::<Vec<_>>().join(" "),
                detail: s.chars().take(180).collect(),
            })
        }
    } else {
        let topic = if words.is_empty() {
            "A story worth telling".to_owned()
        } else {
            words.iter().take(8).copied().collect::<Vec<_>>().join(" ")
        };
        for (h, d) in [
            (topic.clone(), "Start with the big idea".to_string()),
            ("Why it matters".into(), brief.chars().take(150).collect()),
            ("Look closer".into(), "A different point of view".into()),
            ("Make it count".into(), "Focus on what changes".into()),
            ("The takeaway".into(), topic.clone()),
        ] {
            scenes.push(Scene {
                headline: h,
                detail: d,
            })
        }
    }
    Plan {
        title: scenes
            .first()
            .map(|s| s.headline.clone())
            .unwrap_or_else(|| "Untitled".into()),
        scenes,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_edit_is_atomic() {
        let p = Project::default();
        let c = Clip::new("Graphics", 29., 2., "bad");
        assert!(p.apply(Command::Add { clip: c }).is_err());
        assert_eq!(p.revision, 0)
    }
    #[test]
    fn revision_changes() {
        let p = Project::default();
        let c = Clip::new("Scenes", 0., 2., "good");
        let p = p.apply(Command::Add { clip: c }).unwrap();
        assert_eq!(p.revision, 1);
        assert_eq!(p.clips.len(), 1)
    }
    #[test]
    fn plan_has_scenes() {
        assert!(rule_plan("hello world").scenes.len() >= 3)
    }
}
