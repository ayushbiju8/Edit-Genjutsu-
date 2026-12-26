//! Scene-boundary edits. Frame count denotes the requested duration on each
//! side of a contiguous cut; the renderer caps it to the available scene spans.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    #[default]
    Cut,
    DipBlack,
    DipWhite,
    WipeLeft,
    PushUp,
    SplitReveal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SceneTransition {
    pub kind: TransitionKind,
    pub frames: u32,
}
impl SceneTransition {
    pub fn validate(self, is_scene: bool) -> Result<(), String> {
        if !is_scene && self != Self::default() {
            return Err("Transitions require a Scene clip".into());
        }
        match self.kind {
            TransitionKind::Cut if self.frames == 0 => Ok(()),
            TransitionKind::DipBlack
            | TransitionKind::DipWhite
            | TransitionKind::WipeLeft
            | TransitionKind::PushUp
            | TransitionKind::SplitReveal
                if (1..=60).contains(&self.frames) =>
            {
                Ok(())
            }
            _ => Err("Transition requires 1–60 frames per side, or 0 for a cut".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Clip, Command, Project};

    #[test]
    fn composite_transitions_validate_and_do_not_change_legacy_defaults() {
        for kind in [
            TransitionKind::WipeLeft,
            TransitionKind::PushUp,
            TransitionKind::SplitReveal,
        ] {
            let t = SceneTransition { kind, frames: 6 };
            assert!(t.validate(true).is_ok());
            assert!(t.validate(false).is_err());
            assert!(SceneTransition { kind, frames: 0 }.validate(true).is_err());
            assert!(SceneTransition { kind, frames: 61 }.validate(true).is_err());
            assert_eq!(
                serde_json::from_value::<SceneTransition>(serde_json::to_value(t).unwrap())
                    .unwrap(),
                t
            );
        }
    }
    #[test]
    fn transition_is_validated_and_survives_edits() {
        let mut c = Clip::new("Scenes", 1., 2., "Incoming");
        c.transition = SceneTransition {
            kind: TransitionKind::DipWhite,
            frames: 12,
        };
        let p = Project::default()
            .apply(Command::Add { clip: c.clone() })
            .unwrap();
        let split = p
            .apply(Command::Split {
                id: c.id.clone(),
                at: 2.,
            })
            .unwrap();
        assert_eq!(split.clips[0].transition, c.transition);
        assert_eq!(split.clips[1].transition, SceneTransition::default());
        let trimmed = p
            .apply(Command::Trim {
                id: c.id.clone(),
                start: 1.,
                end: 2.,
            })
            .unwrap();
        assert_eq!(trimmed.clips[0].transition, c.transition);
        let trim_start = p
            .apply(Command::Trim {
                id: c.id.clone(),
                start: 1.5,
                end: 3.,
            })
            .unwrap();
        assert_eq!(trim_start.clips[0].transition, c.transition);
        c.transition.frames = 61;
        assert!(p.apply(Command::Update { clip: c.clone() }).is_err());
        c.transition.frames = 12;
        c.track = "Graphics".into();
        assert!(p.apply(Command::Update { clip: c }).is_err());
        let mut legacy = serde_json::to_value(&p.clips[0]).unwrap();
        legacy.as_object_mut().unwrap().remove("transition");
        let restored: Clip = serde_json::from_value(legacy).unwrap();
        assert_eq!(restored.transition, SceneTransition::default());
    }
}
