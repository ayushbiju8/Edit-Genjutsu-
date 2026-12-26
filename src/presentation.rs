//! Explicit per-scene presentation. Legacy is omitted from saved scenes to
//! preserve old projects; no arbitrary layout/CSS/code is accepted.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScenePresentation {
    #[default]
    Legacy,
    Cinema,
    Clean,
}
impl ScenePresentation {
    pub fn is_legacy(&self) -> bool {
        *self == Self::Legacy
    }
    pub fn validate(self, scene: bool) -> Result<(), String> {
        if !scene && !self.is_legacy() {
            return Err("Only Scene clips can choose a presentation".into());
        }
        Ok(())
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::Cinema => "cinema",
            Self::Clean => "clean",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Clip, Command, Project};
    #[test]
    fn legacy_scene_unchanged_and_typed_mode_survives_split() {
        let mut c = Clip::new("Scenes", 0., 3., "Original");
        assert!(
            serde_json::to_value(&c)
                .unwrap()
                .get("presentation")
                .is_none()
        );
        c.presentation = ScenePresentation::Cinema;
        let p = Project::default()
            .apply(Command::Add { clip: c.clone() })
            .unwrap();
        let decoded: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(decoded, p);
        let split = decoded
            .apply(Command::Split {
                id: c.id.clone(),
                at: 1.,
            })
            .unwrap();
        assert!(
            split
                .clips
                .iter()
                .all(|x| x.presentation == ScenePresentation::Cinema)
        );
        let trimmed = split
            .apply(Command::Trim {
                id: split.clips[1].id.clone(),
                start: 1.5,
                end: 2.5,
            })
            .unwrap();
        assert_eq!(trimmed.clips[1].presentation, ScenePresentation::Cinema);
        c.track = "Media".into();
        assert!(Project::default().apply(Command::Add { clip: c }).is_err());
        assert!(serde_json::from_str::<ScenePresentation>("\"custom-code\"").is_err());
    }
}
