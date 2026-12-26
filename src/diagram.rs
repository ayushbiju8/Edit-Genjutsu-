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
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagramSpec {
    pub layer: i8,
    pub primitives: Vec<Primitive>,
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
        }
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
