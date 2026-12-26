//! Bounded media composition options. Defaults preserve older project files.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct MediaEffects {
    /// Higher layers draw over lower layers; ties retain project order.
    pub layer: i32,
    /// "cover" crops to the aperture; "contain" maintains the entire source.
    pub fit: String,
    /// Draw an accent border outside the source aperture.
    pub frame: bool,
    pub brightness: f64,
    pub contrast: f64,
    pub saturation: f64,
    /// Blur in 1080-wide logical composition pixels.
    pub blur: f64,
}
impl Default for MediaEffects {
    fn default() -> Self {
        Self {
            layer: 0,
            fit: "cover".into(),
            frame: true,
            brightness: 1.,
            contrast: 1.,
            saturation: 1.,
            blur: 0.,
        }
    }
}
impl MediaEffects {
    pub fn validate(&self) -> Result<(), String> {
        if !(-8..=8).contains(&self.layer)
            || !["cover", "contain"].contains(&self.fit.as_str())
            || ![self.brightness, self.contrast, self.saturation]
                .iter()
                .all(|n| n.is_finite() && (0.0..=2.0).contains(n))
            || !self.blur.is_finite()
            || !(0.0..=20.0).contains(&self.blur)
        {
            return Err(
                "Invalid media effects (layer -8..8, cover/contain, colour 0..2, blur 0..20)"
                    .into(),
            );
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_and_partial_effect_defaults() {
        let effects: MediaEffects = serde_json::from_str(r#"{"saturation":0.5}"#).unwrap();
        assert_eq!(effects.layer, 0);
        assert_eq!(effects.fit, "cover");
        assert_eq!(effects.brightness, 1.);
        assert_eq!(effects.saturation, 0.5);
        assert!(effects.frame);
        assert!(effects.validate().is_ok());
        assert!(serde_json::from_str::<MediaEffects>(r#"{"typo":2}"#).is_err());
    }
    #[test]
    fn range_validation() {
        let mut effects = MediaEffects::default();
        effects.layer = 9;
        assert!(effects.validate().is_err());
        effects.layer = -8;
        effects.brightness = f64::NAN;
        assert!(effects.validate().is_err());
        effects.brightness = 2.;
        effects.blur = 20.;
        assert!(effects.validate().is_ok());
        effects.fit = "stretch".into();
        assert!(effects.validate().is_err());
    }
}
