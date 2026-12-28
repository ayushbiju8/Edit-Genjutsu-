//! Bounded media composition options. Defaults preserve older project files.
use serde::{Deserialize, Serialize};

/// Explicit inset aperture in normalized canvas coordinates. The complete
/// source is contained in this rectangle; no cropping or pixel modification.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MediaInset {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
impl MediaInset {
    pub fn validate(&self) -> Result<(), String> {
        if ![self.x, self.y, self.width, self.height]
            .iter()
            .all(|v| v.is_finite())
            || self.x < 0.
            || self.y < 0.
            || !(0.08..=1.).contains(&self.width)
            || !(0.08..=1.).contains(&self.height)
            || self.x + self.width > 1. + 1e-9
            || self.y + self.height > 1. + 1e-9
        {
            return Err("Invalid normalized full-source media inset".into());
        }
        Ok(())
    }
}
/// Sampled horizontal encoded matte removal, not layer zoom or a claim
/// that a subject remains inside the tighter source aperture.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ActivePicture{pub top:f64,pub bottom:f64}
impl ActivePicture{
    pub fn validate(&self)->Result<(),String>{
        if !self.top.is_finite()||!self.bottom.is_finite()||!(0.03125..=0.203125).contains(&self.top)
            ||!(0.796875..=0.96875).contains(&self.bottom)||(self.top-(1.-self.bottom)).abs()>0.016{
            return Err("Invalid sampled horizontal active picture".into());
        }
        Ok(())
    }
}
/// Bounded portrait composition geometry. A sharper center foreground
/// covers only this fixed plate, with soft same-source background outside.
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="snake_case")]
pub enum ForegroundPanel{FourFive,Square}
impl ForegroundPanel{pub fn aspect(self)->f64{match self{Self::FourFive=>0.8,Self::Square=>1.0}}}
/// Native-only context-to-detail presentation of one verified original
/// interval. Full source remains visible; the detail is a square, full-height
/// source crop of the SAME sampled frame, never another media layer/seek.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ContextDetail {
    pub anchor_offset_frames: u32,
    pub anchor_frames: u32,
    pub source_aspect: f64,
    pub focus_x: f64,
}
impl ContextDetail {
    pub fn validate(&self) -> Result<(), String> {
        if self.anchor_offset_frames == 0 || self.anchor_frames == 0
            || self.anchor_offset_frames.checked_add(self.anchor_frames).is_none()
            || !self.source_aspect.is_finite() || !(1.5..=2.4).contains(&self.source_aspect)
            || !self.focus_x.is_finite() {
            return Err("Invalid measured original context detail".into());
        }
        let half = 0.5 / self.source_aspect;
        if self.focus_x < half || self.focus_x > 1. - half {
            return Err("Context detail square must stay inside the full original height".into());
        }
        Ok(())
    }
}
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
    /// Source-derived, softly blurred matte for full-bleed contained stills or video (explicit opt-in).
    #[serde(default, skip_serializing_if = "is_false")]
    pub ambient: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inset: Option<MediaInset>,
    /// Optional normalized original-source center for cover crops. The
    /// aperture stays fixed; contain/legacy defaults remain unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_focus_x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_focus_y: Option<f64>,
    /// Optional extra magnification of the covered source, inside the fixed
    /// aperture. Defaults to 1; this never moves or resizes the media layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_zoom: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_picture:Option<ActivePicture>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub foreground_panel:Option<ForegroundPanel>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub context_detail:Option<ContextDetail>,
}
fn is_false(v: &bool) -> bool { !*v }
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
            ambient: false,
            inset: None,
            crop_focus_x: None,
            crop_focus_y: None,
            crop_zoom: None,
            active_picture:None,
            foreground_panel:None,
            context_detail:None,
        }
    }
}
impl MediaEffects {
    pub fn supports_context_detail(&self) -> bool {
        self.fit == "contain" && self.ambient && !self.frame && self.blur==0.
            && self.inset.is_none() && self.active_picture.is_none()
            && self.foreground_panel.is_none() && self.crop_focus_x.is_none()
            && self.crop_focus_y.is_none() && self.crop_zoom.is_none()
    }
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
        for v in [self.crop_focus_x,self.crop_focus_y].into_iter().flatten(){
            if self.fit!="cover"||!v.is_finite()||!(0.0..=1.0).contains(&v){
                return Err("Crop focus must be within original source and cover fit".into());
            }
        }
        if let Some(v) = self.crop_zoom {
            if self.fit != "cover" || !v.is_finite() || !(1.0..=1.18).contains(&v) {
                return Err("Crop zoom must be within 1.0–1.18 and cover fit".into());
            }
        }
        if self.foreground_panel.is_some()&&(self.fit!="cover"||self.frame||self.ambient||self.inset.is_some()||self.crop_zoom.is_some_and(|z|z!=1.)){
            return Err("Foreground panel requires unframed cover without inset or additional crop magnification".into());
        }
        if let Some(detail)=&self.context_detail {
            detail.validate()?;
            if !self.supports_context_detail() {
                return Err("Context detail requires unframed ambient contain without another crop, inset or panel".into());
            }
        }
        if let Some(active)=&self.active_picture{
            active.validate()?;
            if self.fit!="cover"||self.inset.is_some()||self.crop_zoom.is_some_and(|zoom|zoom!=1.){
                return Err("Sampled active picture requires cover without inset or additional crop magnification".into())
            }
        }
        if let Some(inset) = &self.inset {
            inset.validate()?;
            if self.fit != "contain"
                || self.frame
                || self.brightness != 1.
                || self.contrast != 1.
                || self.saturation != 1.
                || self.blur != 0.
            {
                return Err("Full-source inset must preserve aspect ratio and unmodified appearance (contain, neutral filters, no crop/frame)".into());
            }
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
        assert!(!effects.ambient);
        assert!(serde_json::to_value(&effects).unwrap().get("ambient").is_none());
        let ambient: MediaEffects = serde_json::from_str(r#"{"fit":"contain","ambient":true}"#).unwrap();
        assert!(ambient.ambient && ambient.validate().is_ok());
        assert_eq!(serde_json::to_value(&ambient).unwrap()["ambient"], true);
        assert!(effects.validate().is_ok());
        assert!(serde_json::from_str::<MediaEffects>(r#"{"typo":2}"#).is_err());
    }
    #[test]
    fn optional_crop_focus_is_bounded_and_cover_only(){
        let mut e=MediaEffects::default();assert!(serde_json::to_value(&e).unwrap().get("crop_focus_x").is_none());
        e.crop_focus_x=Some(0.25);assert!(e.validate().is_ok());
        e.crop_focus_x=Some(1.1);assert!(e.validate().is_err());
        e.crop_focus_x=Some(0.25);e.fit="contain".into();assert!(e.validate().is_err());
    }
    #[test]
    fn optional_crop_zoom_is_bounded_and_cover_only() {
        let mut e = MediaEffects::default();
        assert!(serde_json::to_value(&e).unwrap().get("crop_zoom").is_none());
        assert!(serde_json::from_str::<MediaEffects>(r#"{"crop_zoom":1.12,"crop_focus_x":0.3,"crop_focus_y":0.7}"#).unwrap().validate().is_ok());
        for v in [1.0, 1.12, 1.18] {
            e.crop_zoom = Some(v);
            assert!(e.validate().is_ok());
        }
        for v in [0.999, 1.181, f64::NAN, f64::INFINITY] {
            e.crop_zoom = Some(v);
            assert!(e.validate().is_err());
        }
        e.crop_zoom = Some(1.0);
        e.fit = "contain".into();
        assert!(e.validate().is_err());
    }
    #[test]
    fn measured_matte_accepts_full_source_focus_not_extra_magnification() {
        let mut e=MediaEffects::default();
        e.active_picture=Some(ActivePicture{top:0.125,bottom:0.875});
        e.crop_focus_x=Some(0.1);e.crop_focus_y=Some(0.9);
        assert!(e.validate().is_ok());
        e.crop_zoom=Some(1.);assert!(e.validate().is_ok());
        e.crop_zoom=Some(1.01);assert!(e.validate().is_err());
        e.crop_zoom=None;e.crop_focus_y=Some(1.01);assert!(e.validate().is_err());
        e.crop_focus_y=Some(0.5);e.fit="contain".into();assert!(e.validate().is_err());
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


#[cfg(test)]
mod context_detail_effect_tests {
    use super::*;

    fn effect() -> MediaEffects {
        MediaEffects {fit:"contain".into(),ambient:true,frame:false,
            context_detail:Some(ContextDetail{anchor_offset_frames:120,anchor_frames:90,
                source_aspect:16./9.,focus_x:0.5}), ..Default::default()}
    }
    #[test]
    fn context_detail_geometry_and_effect_exclusivity() {
        let e=effect();
        assert!(e.validate().is_ok());
        assert_eq!(serde_json::from_value::<MediaEffects>(serde_json::to_value(&e).unwrap()).unwrap(),e);
        assert!(serde_json::to_value(MediaEffects::default()).unwrap().get("context_detail").is_none());
        for aspect in [1.499,2.401,f64::NAN,f64::INFINITY] {
            let mut bad=e.clone();bad.context_detail.as_mut().unwrap().source_aspect=aspect;assert!(bad.validate().is_err());
        }
        for focus in [0.,0.2,0.8,1.,f64::NAN] {
            let mut bad=e.clone();bad.context_detail.as_mut().unwrap().focus_x=focus;assert!(bad.validate().is_err());
        }
        let mut exact=e.clone();let d=exact.context_detail.as_mut().unwrap();d.focus_x=0.5/d.source_aspect;assert!(exact.validate().is_ok());
        for bad in [
            MediaEffects{fit:"cover".into(),..e.clone()},
            MediaEffects{ambient:false,..e.clone()},
            MediaEffects{frame:true,..e.clone()},
            MediaEffects{blur:0.1,..e.clone()},
            MediaEffects{inset:Some(MediaInset{x:0.,y:0.,width:1.,height:1.}),..e.clone()},
            MediaEffects{foreground_panel:Some(ForegroundPanel::Square),..e.clone()},
            MediaEffects{active_picture:Some(ActivePicture{top:0.125,bottom:0.875}),..e.clone()},
            MediaEffects{crop_focus_x:Some(0.5),..e.clone()},
            MediaEffects{crop_focus_y:Some(0.5),..e.clone()},
            MediaEffects{crop_zoom:Some(1.),..e.clone()},
        ] { assert!(bad.validate().is_err()); }
        assert!(serde_json::from_str::<ContextDetail>(r#"{"anchor_offset_frames":90,"anchor_frames":60,"source_aspect":1.8,"focus_x":0.5,"arbitrary":true}"#).is_err());
    }
}
