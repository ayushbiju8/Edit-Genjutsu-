//! Original editable motion cards. Structured, bounded data only: no scripts,
//! markup, external assets or dynamic code. The browser uses the same logical
//! 1080 × 1920 geometry for preview, presence and export.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GraphicKind {
    Metric,
    Comparison,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GraphicLayout {
    #[default]
    Horizontal,
    PortraitColumns,
}
impl GraphicLayout {
    fn is_horizontal(value: &Self) -> bool {
        *value == Self::Horizontal
    }
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GraphicTheme {
    #[default]
    Ink,
    Paper,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GraphicEase {
    Linear,
    #[default]
    EaseOut,
    EaseInOut,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GraphicItem {
    pub label: String,
    pub value: f64,
}
fn anchor_x() -> f64 {
    0.5
}
fn anchor_y() -> f64 {
    0.63
}
fn width() -> f64 {
    0.78
}
fn entry() -> u32 {
    18
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GraphicSpec {
    pub kind: GraphicKind,
    #[serde(default, skip_serializing_if = "GraphicLayout::is_horizontal")]
    pub layout: GraphicLayout,
    /// User-supplied attribution text, not a verified citation or fetched source.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    pub items: Vec<GraphicItem>,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub theme: GraphicTheme,
    #[serde(default = "anchor_x")]
    pub anchor_x: f64,
    #[serde(default = "anchor_y")]
    pub anchor_y: f64,
    #[serde(default = "width")]
    pub width: f64,
    #[serde(default)]
    pub layer: i8,
    #[serde(default = "entry")]
    pub entry_frames: u32,
    #[serde(default)]
    pub entry_ease: GraphicEase,
}

/// A model plan carries the title separately. Once materialized, Clip.text is
/// the actual visible title, so ordinary text refinement edits the card too.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GraphicPlan {
    pub title: String,
    pub spec: GraphicSpec,
}
fn text_ok(s: &str, max: usize, required: bool) -> bool {
    (!required || !s.trim().is_empty())
        && s.chars().count() <= max
        && !s.chars().any(|c| {
            c.is_control()
                || ('\u{202A}'..='\u{202E}').contains(&c)
                || ('\u{2066}'..='\u{2069}').contains(&c)
        })
}
pub fn title_valid(s: &str) -> bool {
    text_ok(s, 42, true)
}
fn value_valid(n: f64) -> bool {
    n.is_finite()
        && (0. ..=1_000_000_000.).contains(&n)
        && ((n * 100.).round() - n * 100.).abs() <= 0.0001
}
impl GraphicSpec {
    /// Fixed design dimensions; scale with chosen normalized width.
    pub fn design_height(&self) -> f64 {
        match self.kind {
            GraphicKind::Metric => 304.,
            GraphicKind::Comparison if self.layout == GraphicLayout::PortraitColumns => 1180.,
            GraphicKind::Comparison => 150. + self.items.len() as f64 * 64.,
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if !match self.kind {
            GraphicKind::Metric => self.items.len() == 1,
            GraphicKind::Comparison => (2..=4).contains(&self.items.len()),
        } {
            return Err("A metric needs one row; comparison needs two to four rows".into());
        }
        if self.layout == GraphicLayout::PortraitColumns && self.kind != GraphicKind::Comparison {
            return Err("Portrait columns require a comparison card".into());
        }
        if !text_ok(&self.source, 84, false)
            || (self.layout == GraphicLayout::Horizontal && !self.source.is_empty())
        {
            return Err(
                "Source text (max 84 characters) belongs to portrait comparison cards".into(),
            );
        }
        let mut labels = HashSet::new();
        if self.items.iter().any(|x| {
            !text_ok(&x.label, 20, true)
                || !labels.insert(x.label.trim().to_lowercase())
                || !value_valid(x.value)
                || (self.unit.trim() == "%" && x.value > 100.)
        }) {
            return Err("Graphic labels must be distinct and values 0–1 billion, max two decimal places (percentages 0–100)".into());
        }
        if !text_ok(&self.subtitle, 70, false)
            || !text_ok(&self.unit, 12, false)
            || self.unit != self.unit.trim()
            || self.entry_frames > 90
            || !(-8..=8).contains(&self.layer)
        {
            return Err("Invalid graphic subtitle, unit, layer or entry frames".into());
        }
        let w = self.width;
        let h = self.design_height() * w * 1080. / 760. / 1920.;
        if !w.is_finite()
            || !(if self.layout == GraphicLayout::PortraitColumns {
                0.72..=0.86
            } else {
                0.48..=0.86
            })
            .contains(&w)
            || !self.anchor_x.is_finite()
            || !self.anchor_y.is_finite()
            || self.anchor_x - w / 2. < 0.035
            || self.anchor_x + w / 2. > 0.965
            || self.anchor_y - h / 2. < 0.035
            || self.anchor_y + h / 2. > 0.965
        {
            return Err(
                "Graphic base rectangle must fit the canvas safe area; adjust anchor or width"
                    .into(),
            );
        }
        Ok(())
    }
}
impl GraphicPlan {
    pub fn validate(&self) -> Result<(), String> {
        if !title_valid(&self.title) {
            return Err("Graphic title must be nonempty and at most 42 characters".into());
        }
        self.spec.validate()
    }
    /// Restrict AI-authored chart values to explicit, nonnegative numbers in
    /// the user's own brief. This does not claim semantic label verification;
    /// users can still inspect/edit the resulting values. Local default planner
    /// does not invent metrics. No source text or image is scraped for figures.
    pub fn validate_brief(&self, brief: &str) -> Result<(), String> {
        self.validate()?;
        let values = brief_values(brief);
        if self
            .spec
            .items
            .iter()
            .any(|x| !values.iter().any(|n| (*n - x.value).abs() < 1e-7))
        {
            return Err(
                "A graphic value was not explicitly supplied in the brief; no edit applied".into(),
            );
        }
        if !self.spec.source.is_empty()
            && !brief
                .to_lowercase()
                .contains(&self.spec.source.to_lowercase())
        {
            return Err(
                "Graphic source text was not explicitly supplied in the brief; no edit applied"
                    .into(),
            );
        }
        let unit = self.spec.unit.to_lowercase();
        if !unit.is_empty() && !brief.to_lowercase().contains(&unit) {
            return Err("A graphic unit was not supplied in the brief; no edit applied".into());
        }
        Ok(())
    }
}
// Conservative tokenization of positive decimal/grouped numbers. Negative
// values and malformed/repeated decimal separators are not silently converted.
fn brief_values(brief: &str) -> Vec<f64> {
    let chars: Vec<char> = brief.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if !c.is_ascii_digit() && !(c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_digit() || matches!(chars[i], '.' | ',')) {
            i += 1
        }
        let negative = start > 0 && (chars[start - 1] == '-' || chars[start - 1] == '−');
        if negative {
            continue;
        }
        let raw = chars[start..i].iter().collect::<String>();
        let raw = raw.trim_end_matches(['.', ',']);
        let integer = raw.split('.').next().unwrap_or("");
        let comma_ok = !raw.contains(',') || {
            let parts: Vec<_> = integer.split(',').collect();
            parts.len() > 1
                && (1..=3).contains(&parts[0].len())
                && parts[1..].iter().all(|p| p.len() == 3)
                && !raw
                    .split_once('.')
                    .is_some_and(|(_, frac)| frac.contains(','))
        };
        if comma_ok
            && let Ok(n) = raw.replace(',', "").parse::<f64>()
            && value_valid(n)
        {
            out.push(n)
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Clip, Command, Project};
    fn plan() -> GraphicPlan {
        serde_json::from_value(serde_json::json!({
            "title":"Fixture comparison","spec":{
              "kind":"comparison","items":[{"label":"Test A","value":35.5},{"label":"Test B","value":75}],
              "subtitle":"Original synthetic values","unit":"%","theme":"ink","anchor_x":0.5,
              "anchor_y":0.63,"width":0.78,"layer":2,"entry_frames":18,"entry_ease":"ease_out"
            }
        })).unwrap()
    }
    #[test]
    fn validation_bounds_and_numeric_grounding() {
        let p = plan();
        assert!(p.validate().is_ok());
        assert!(p.validate_brief("Test A: 35.5%, Test B: 75%.").is_ok());
        assert!(p.validate_brief("Test A: 35.5%, Test B: 70%.").is_err());
        assert!(p.validate_brief("Test A: -35.5%, Test B: 75%.").is_err());
        assert!(p.validate_brief("Test A: 35.5, Test B: 75.").is_err());
        let mut q = p.clone();
        q.spec.items[0].value = 101.;
        assert!(q.validate().is_err());
        q = p.clone();
        q.spec.items[0].value = 1.001;
        assert!(q.validate().is_err());
        q = p.clone();
        q.spec.items[0].label = "test b".into();
        assert!(q.validate().is_err());
        q = p.clone();
        q.spec.anchor_x = 0.9;
        assert!(q.validate().is_err());
        q = p.clone();
        q.spec.layer = 9;
        assert!(q.validate().is_err());
        q = p.clone();
        q.spec.entry_frames = 91;
        assert!(q.validate().is_err());
        q = p.clone();
        q.spec.kind = GraphicKind::Metric;
        assert!(q.validate().is_err());
        assert_eq!(
            brief_values("A 1,000.25 and -20 and 12.5."),
            vec![1000.25, 12.5]
        );
    }
    #[test]
    fn portrait_comparison_schema_and_source_grounding() {
        let old = plan();
        assert!(
            !serde_json::to_value(&old.spec)
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("layout")
        );
        assert_eq!(old.spec.design_height(), 278.);
        let mut p = old.clone();
        p.spec.layout = GraphicLayout::PortraitColumns;
        p.spec.source = "Original supplied table".into();
        p.spec.anchor_y = 0.5;
        p.spec.width = 0.82;
        assert_eq!(p.spec.design_height(), 1180.);
        assert!(
            p.validate_brief("Test A: 35.5%, Test B: 75%. Original supplied table")
                .is_ok()
        );
        assert!(p.validate_brief("Test A: 35.5%, Test B: 75%.").is_err());
        let serialized = serde_json::to_value(&p).unwrap();
        assert_eq!(serialized["spec"]["layout"], "portrait_columns");
        assert_eq!(
            serde_json::from_value::<GraphicPlan>(serialized).unwrap(),
            p
        );
        let mut q = p.clone();
        q.spec.width = 0.65;
        assert!(q.validate().is_err());
        q = p.clone();
        q.spec.anchor_y = 0.85;
        assert!(q.validate().is_err());
        q = p.clone();
        q.spec.kind = GraphicKind::Metric;
        q.spec.items.truncate(1);
        assert!(q.validate().is_err());
        q = p.clone();
        q.spec.layout = GraphicLayout::Horizontal;
        assert!(q.validate().is_err());
    }
    #[test]
    fn clip_roundtrip_track_and_split_preserve_graphic() {
        let g = plan();
        let mut c = Clip::new("Graphics", 0., 2., &g.title);
        c.graphic = Some(g.spec.clone());
        let p = Project::default()
            .apply(Command::Add { clip: c.clone() })
            .unwrap();
        let restored: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(restored, p);
        let split = restored
            .apply(Command::Split {
                id: c.id.clone(),
                at: 0.3,
            })
            .unwrap();
        assert_eq!(split.clips.len(), 2);
        assert_eq!(split.clips[0].graphic, split.clips[1].graphic);
        assert!((split.clips[1].motion_offset - 0.3).abs() < 1e-9);
        let mut conflicting = c.clone();
        conflicting.typography = Some(crate::typography::Typography::default());
        assert!(
            Project::default()
                .apply(Command::Add { clip: conflicting })
                .unwrap_err()
                .contains("Motion card owns its typography")
        );
        let mut invalid = c.clone();
        invalid.track = "Media".into();
        assert!(
            Project::default()
                .apply(Command::Add { clip: invalid })
                .is_err()
        );
        let mut invalid = c;
        invalid.text = "".into();
        assert!(
            Project::default()
                .apply(Command::Add { clip: invalid })
                .is_err()
        );
        let old:Clip=serde_json::from_value(serde_json::json!({"id":"legacy","track":"Graphics","start":0,"duration":1,"text":"Old stamp"})).unwrap();
        assert!(old.graphic.is_none());
    }
}
