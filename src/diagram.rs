//! Bounded, data-only native vector-like compositions. No paths, fonts from
//! URLs, image references or executable code. List order is paint order.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Rect,
    Ellipse,
    Line,
    Arrow,
    Label,
}

#[derive(Clone,Copy,Debug,Default,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum RevealStyle {
    #[default] Fade,
    Wipe,
    Lift,
}
impl RevealStyle {pub fn is_fade(&self)->bool{*self==Self::Fade}}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Primitive {
    pub kind: Kind,
    pub x: f64,
    pub y: f64,
    pub x2: f64,
    pub y2: f64,
    pub fill: String,
    pub stroke: String,
    pub stroke_width: f64,
    pub text: String,
    pub font_size: u32,
    pub opacity: f64,
    pub enter_frame: u32,
    pub enter_frames: u32,
    #[serde(default,skip_serializing_if="RevealStyle::is_fade")]
    pub reveal_style:RevealStyle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagramSpec {
    pub layer: i8,
    pub primitives: Vec<Primitive>,
}

/// A model may illustrate supplied concepts, never assert that its geometry
/// or connections are an independently verified technical mechanism.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagramIntent {
    Conceptual,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagramPlan {
    pub title: String,
    pub intent: DiagramIntent,
    pub spec: DiagramSpec,
}
const DISCLOSURE: &str = "Conceptual illustration";
const MAX_MODEL_PRIMITIVES: usize = 12;
fn normalized_words(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
/// Case-insensitive contiguous phrase, not arbitrary substring. A numeric
/// fragment cannot be taken out of a signed, fractional or percentage token.
fn grounded_phrase(brief: &str, phrase: &str) -> bool {
    let haystack = normalized_words(brief);
    let needle = normalized_words(phrase);
    if needle.is_empty() {
        return false;
    }
    let first = needle.chars().next().unwrap();
    let last = needle.chars().last().unwrap();
    haystack.match_indices(&needle).any(|(start, _)| {
        let before: Vec<char> = haystack[..start].chars().rev().take(2).collect();
        let after: Vec<char> = haystack[start + needle.len()..].chars().take(2).collect();
        let word_left = first.is_alphanumeric()
            && before
                .first()
                .is_some_and(|c| c.is_alphanumeric() || *c == '_');
        let word_right = last.is_alphanumeric()
            && after
                .first()
                .is_some_and(|c| c.is_alphanumeric() || *c == '_');
        let number_left = first.is_numeric()
            && (before
                .first()
                .is_some_and(|c| matches!(c, '-' | '+' | '−' | '.'))
                || (before.first().is_some_and(|c| matches!(c, ',' | '.'))
                    && before.get(1).is_some_and(|c| c.is_numeric())));
        let number_right = last.is_numeric()
            && (after.first().is_some_and(|c| matches!(c, '%' | '‰'))
                || (after
                    .first()
                    .is_some_and(|c| matches!(c, '.' | ',' | '-' | '−'))
                    && after.get(1).is_some_and(|c| c.is_numeric())));
        !(word_left || word_right || number_left || number_right)
    })
}
impl DiagramPlan {
    pub fn validate(&self) -> Result<(), String> {
        self.spec.validate()?;
        if !crate::graphics::title_valid(&self.title)
            || self.spec.primitives.len() > MAX_MODEL_PRIMITIVES
        {
            return Err(
                "Model diagram needs a title of at most 42 characters and at most 12 primitives"
                    .into(),
            );
        }
        let mut labels = std::collections::HashSet::new();
        let mut structure = false;
        for p in &self.spec.primitives {
            // Leave room for the app-authored disclosure and bottom captions.
            // Every model-authored primitive, including endpoints, fits this
            // original safe-content region; no later primitive covers the badge.
            if [p.x, p.x2].iter().any(|v| !(0.04..=0.96).contains(v))
                || [p.y, p.y2].iter().any(|v| !(0.15..=0.82).contains(v))
            {
                return Err("Model diagram primitives must stay within x=.04–.96 and y=.15–.82; the top band is reserved for its disclosure".into());
            }
            if p.kind == Kind::Label {
                if p.opacity < 0.8 || p.font_size < 28 || !labels.insert(normalized_words(&p.text))
                {
                    return Err("Model diagram labels must be distinct, visible, and at least 28 logical font px before fitting".into());
                }
            } else {
                structure |= p.opacity >= 0.8;
            }
        }
        if labels.len() < 2 || labels.len() > 6 || !structure {
            return Err("Model diagram needs two to six distinct concept labels and visible connecting or enclosing geometry".into());
        }
        Ok(())
    }

    pub fn validate_brief(&self, brief: &str) -> Result<(), String> {
        self.validate()?;
        if !grounded_phrase(brief, &self.title)
            || self
                .spec
                .primitives
                .iter()
                .any(|p| p.kind == Kind::Label && !grounded_phrase(brief, &p.text))
        {
            return Err("A model diagram title or label was not explicitly supplied as a phrase in the brief; no edit applied".into());
        }
        Ok(())
    }

    /// Convert to the existing editable clip schema after validation. All
    /// primitive entry animations settle within the opening two-thirds, even
    /// for a short weighted scene. The disclosure remains legible throughout
    /// the scene and the model never gets to supply or obscure it.
    pub fn materialize(&self, frames: u32) -> DiagramSpec {
        let max_entry = frames.saturating_sub(1) / 3;
        let mut spec = self.spec.clone();
        for p in &mut spec.primitives {
            p.enter_frame = p.enter_frame.min(max_entry);
            p.enter_frames = p.enter_frames.min(max_entry);
        }
        spec.primitives.push(Primitive {
            kind: Kind::Rect,
            x: 0.21,
            y: 0.052,
            x2: 0.79,
            y2: 0.122,
            fill: "#142033".into(),
            stroke: "#95a6b9".into(),
            stroke_width: 2.,
            text: String::new(),
            font_size: 38,
            opacity: 1.,
            enter_frame: 0,
            enter_frames: 0,
            reveal_style:RevealStyle::Fade,
        });
        spec.primitives.push(Primitive {
            kind: Kind::Label,
            x: 0.23,
            y: 0.059,
            x2: 0.77,
            y2: 0.115,
            fill: "#ffffff".into(),
            stroke: "none".into(),
            stroke_width: 2.,
            text: DISCLOSURE.into(),
            font_size: 38,
            opacity: 1.,
            enter_frame: 0,
            enter_frames: 0,
            reveal_style:RevealStyle::Fade,
        });
        spec
    }
}

fn color(s: &str) -> bool {
    s == "none"
        || (s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|c| c.is_ascii_hexdigit()))
}
impl Primitive {
    pub fn validate(&self) -> Result<(), String> {
        let normalized = [self.x, self.y, self.x2, self.y2, self.opacity]
            .iter()
            .all(|v| (0.0..=1.0).contains(v));
        if !normalized
            || !color(&self.fill)
            || !color(&self.stroke)
            || !(1.0..=24.0).contains(&self.stroke_width)
            || !(24..=128).contains(&self.font_size)
            || self.enter_frame > 180
            || self.enter_frames > 60
            || self.text.chars().count() > 48
            || self.text.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
        {
            return Err("Diagram has invalid geometry, colors, text or reveal timing".into());
        }
        if (self.reveal_style==RevealStyle::Wipe && self.kind!=Kind::Rect) || (self.reveal_style==RevealStyle::Lift && self.kind!=Kind::Label) {
            return Err("Wipe requires a rectangle; lift requires a label".into());
        }
        let dx = self.x2 - self.x;
        let dy = self.y2 - self.y;
        if matches!(self.kind, Kind::Line | Kind::Arrow) {
            if dx.abs().max(dy.abs()) < 0.015 || self.stroke == "none" || !self.text.is_empty() {
                return Err("Diagram lines/arrows need distinct endpoints, a visible stroke and no label text".into());
            }
        } else {
            if dx < 0.035 || dy < 0.025 {
                return Err("Diagram boxes need positive normalized bounds".into());
            }
            if self.kind == Kind::Label {
                if self.fill == "none" || self.text.trim().is_empty() {
                    return Err("Diagram labels need visible text and fill color".into());
                }
            } else if !self.text.is_empty() || (self.fill == "none" && self.stroke == "none") {
                return Err("Diagram shapes need visible paint and no label text".into());
            }
        }
        Ok(())
    }
}
impl DiagramSpec {
    pub fn validate(&self) -> Result<(), String> {
        if !(-8..=8).contains(&self.layer) || !(1..=24).contains(&self.primitives.len()) {
            return Err("Diagram requires 1–24 primitive layers and clip layer -8..8".into());
        }
        for primitive in &self.primitives {
            primitive.validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Primitive {
        Primitive {
            kind: Kind::Rect,
            x: 0.1,
            y: 0.2,
            x2: 0.9,
            y2: 0.3,
            fill: "#123456".into(),
            stroke: "none".into(),
            stroke_width: 2.,
            text: String::new(),
            font_size: 40,
            opacity: 1.,
            enter_frame: 0,
            enter_frames: 12,
            reveal_style:RevealStyle::Fade,
        }
    }
    fn diagram_plan() -> DiagramPlan {
        let label = |text: &str, y: f64| Primitive {
            kind: Kind::Label,
            x: 0.2,
            y,
            x2: 0.8,
            y2: y + 0.05,
            fill: "#ffffff".into(),
            stroke: "none".into(),
            stroke_width: 2.,
            text: text.into(),
            font_size: 40,
            opacity: 1.,
            enter_frame: 90,
            enter_frames: 60,
            reveal_style:RevealStyle::Fade,
        };
        DiagramPlan {
            title: "Signal flow".into(),
            intent: DiagramIntent::Conceptual,
            spec: DiagramSpec {
                layer: 0,
                primitives: vec![sample(), label("Input", 0.32), label("Output", 0.45)],
            },
        }
    }
    #[test]
    fn model_diagram_is_grounded_and_materialized_with_disclosure() {
        let p = diagram_plan();
        assert!(p.validate_brief("Signal flow: input to output.").is_ok());
        assert!(p.validate_brief("Signal flow: input to outputs.").is_err());
        assert!(p.validate_brief("Signal flow: input only.").is_err());
        assert!(p.validate_brief("Output input").is_err());
        assert!(!grounded_phrase("Speed 15.5%, gain -7", "15"));
        assert!(!grounded_phrase("Speed 15.5%, gain -7", "7"));
        assert!(!grounded_phrase("Speed 15.5%, gain -7", "15.5"));
        assert!(grounded_phrase("Speed 15.5%, gain -7", "15.5%"));
        let d = p.materialize(12);
        assert!(d.validate().is_ok());
        assert_eq!(d.primitives.len(), 5);
        assert_eq!(d.primitives.last().unwrap().text, DISCLOSURE);
        assert!(
            d.primitives
                .iter()
                .all(|p| p.enter_frame <= 3 && p.enter_frames <= 3)
        );
        let mut bad = p.clone();
        bad.spec.primitives[0].y = 0.08;
        assert!(bad.validate().is_err());
        bad = p.clone();
        bad.spec.primitives[1].opacity = 0.1;
        assert!(bad.validate().is_err());
    }
    #[test]
    fn diagram_validated_and_round_trips() {
        let d = DiagramSpec {
            layer: 0,
            primitives: vec![sample()],
        };
        assert!(d.validate().is_ok());
        let j = serde_json::to_value(&d).unwrap();
        assert_eq!(serde_json::from_value::<DiagramSpec>(j.clone()).unwrap(), d);
        for (k, v) in [
            ("x", serde_json::json!(-1)),
            ("fill", serde_json::json!("url(https://example.invalid/)")),
            ("enter_frames", serde_json::json!(61)),
            ("x2", serde_json::json!(0.05)),
            ("text", serde_json::json!("no shape text")),
            ("kind", serde_json::json!("script")),
            ("payload", serde_json::json!("arbitrary HTML")),
        ] {
            let mut bad = j.clone();
            bad["primitives"][0][k] = v;
            assert!(
                serde_json::from_value::<DiagramSpec>(bad).map_or(true, |d| d.validate().is_err()),
                "{k}"
            );
        }
        use crate::model::{Clip, Project};
        let mut c = Clip::new("Graphics", 0., 3., "Test diagram");
        c.diagram = Some(d);
        let mut p = Project::default();
        p.clips.push(c.clone());
        assert!(p.validate().is_ok());
        p.clips[0].typography = Some(crate::typography::Typography::default());
        assert!(p.validate().is_err());
        c.track = "Media".into();
        p.clips[0] = c;
        assert!(p.validate().is_err());
    }
}
