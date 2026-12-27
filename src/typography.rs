//! Optional native Canvas text styles. Missing styles retain legacy rendering.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Typography {
    pub font: String,
    pub size: u32,
    pub weight: u32,
    pub align: String,
    pub color: String,
    pub plate: bool,
    pub plate_color: String,
    pub stroke: u32,
    pub shadow: bool,
    pub max_lines: u32,
    pub enter: String,
    pub enter_frames: u32,
    pub exit: String,
    pub exit_frames: u32,
    /// Line stagger, never a claim about actual speech timing.
    pub stagger: u32,
}
impl Default for Typography {
    fn default() -> Self {
        Self {
            font: "sans".into(),
            size: 88,
            weight: 800,
            align: "center".into(),
            color: "#f7f7f2".into(),
            plate: true,
            plate_color: "#171623".into(),
            stroke: 0,
            shadow: false,
            max_lines: 3,
            enter: "rise".into(),
            enter_frames: 9,
            exit: "fade".into(),
            exit_frames: 5,
            stagger: 2,
        }
    }
}
impl Typography {
    pub fn validate(&self) -> Result<(), String> {
        if !["sans", "serif", "mono"].contains(&self.font.as_str())
            || !(28..=160).contains(&self.size)
            || ![400, 500, 600, 700, 800, 900].contains(&self.weight)
            || !["left", "center", "right"].contains(&self.align.as_str())
            || !crate::model::valid_color(&self.color)
            || !crate::model::valid_color(&self.plate_color)
            || self.stroke > 6
            || !(1..=6).contains(&self.max_lines)
            || !["none", "fade", "rise", "pop"].contains(&self.enter.as_str())
            || !["none", "fade", "rise"].contains(&self.exit.as_str())
            || self.enter_frames > 60
            || self.exit_frames > 60
            || self.stagger > 8
        {
            return Err(
                "Invalid typography style (font, size, colors, alignment or frame timing)".into(),
            );
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalDesign {
    #[default]
    Classic,
    Editorial,
    Cinema,
    Technical,
    Sports,
    Highlights,
    FactExplainer,
    DataStory,
    ResearchComparison,
    ReferenceEdit,
}
impl LocalDesign {
    /// Explicit deterministic local design direction. It does not infer facts,
    /// speech offsets or external model decisions from a user's text.
    pub fn apply(self, creative: &mut crate::model::Creative) {
        let (typography, theme, accent) = match self {
            Self::Classic | Self::Sports | Self::Highlights | Self::FactExplainer | Self::DataStory | Self::ResearchComparison | Self::ReferenceEdit => return,
            Self::Editorial => (
                Typography {
                    size: 110,
                    weight: 900,
                    align: "left".into(),
                    color: "#251d31".into(),
                    plate: false,
                    enter_frames: 11,
                    exit_frames: 6,
                    stagger: 3,
                    ..Typography::default()
                },
                "paper",
                "#61448a",
            ),
            Self::Cinema => (
                Typography {
                    font: "serif".into(),
                    size: 104,
                    weight: 700,
                    color: "#fff2d2".into(),
                    plate: false,
                    enter: "fade".into(),
                    enter_frames: 14,
                    exit_frames: 9,
                    ..Typography::default()
                },
                "ink",
                "#d7aa68",
            ),
            Self::Technical => (
                Typography {
                    font: "mono".into(),
                    size: 76,
                    weight: 600,
                    align: "left".into(),
                    color: "#c9f6db".into(),
                    plate: false,
                    max_lines: 4,
                    enter: "pop".into(),
                    enter_frames: 7,
                    exit_frames: 4,
                    ..Typography::default()
                },
                "ink",
                "#78e2bd",
            ),
        };
        creative.typography = Some(typography);
        creative.theme = theme.into();
        creative.accent = accent.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_local_designs_are_bounded_and_nonlegacy() {
        use crate::model::Creative;
        let mut classic = Creative::default();
        LocalDesign::Classic.apply(&mut classic);
        assert!(classic.typography.is_none());
        for design in [
            LocalDesign::Editorial,
            LocalDesign::Cinema,
            LocalDesign::Technical,
        ] {
            let mut c = Creative::default();
            design.apply(&mut c);
            assert!(c.typography.is_some());
            assert!(c.validate(0).is_ok());
        }
    }
    #[test]
    fn legacy_clip_and_track_integrity() {
        use crate::model::{Clip, Project};
        let mut clip = Clip::new("Scenes", 0., 2., "Original title");
        let value = serde_json::to_value(&clip).unwrap();
        assert!(value.get("typography").is_none());
        assert_eq!(serde_json::from_value::<Clip>(value).unwrap(), clip);
        clip.typography = Some(Typography::default());
        let mut project = Project::default();
        project.clips.push(clip);
        assert!(project.validate().is_ok());
        project.clips[0].track = "Media".into();
        assert!(
            project
                .validate()
                .unwrap_err()
                .contains("Typography requires")
        );
    }
    #[test]
    fn bounded_partial_styles() {
        let t: Typography = serde_json::from_str(r#"{"font":"mono","size":64}"#).unwrap();
        assert!(t.validate().is_ok());
        assert_eq!(t.enter_frames, 9);
        for s in [
            r#"{"font":"url(foo)"}"#,
            r#"{"size":161}"#,
            r#"{"exit_frames":61}"#,
            r#"{"color":"transparent"}"#,
            r#"{"stagger":9}"#,
        ] {
            assert!(
                serde_json::from_str::<Typography>(s)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
        assert!(serde_json::from_str::<Typography>(r#"{"bad":1}"#).is_err());
        assert_eq!(
            t,
            serde_json::from_value(serde_json::to_value(&t).unwrap()).unwrap()
        );
    }
}
