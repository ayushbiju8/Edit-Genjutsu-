//! Reference editing uses only coarse measured style statistics. This record
//! does not contain reference pixels, original audio, text, or timing sequences.
use serde::{Deserialize,Serialize};
use crate::reference_style::ReferenceStyle;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ReferenceEditSnapshot {
    pub reference_asset_id:String,
    pub raw_asset_id:String,
    pub profile:ReferenceStyle,
    pub preserve_original_audio:bool,
}
fn good_id(s:&str)->bool{s.len()==32&&s.bytes().all(|b|b.is_ascii_hexdigit())}
pub fn validate_snapshot(p:&ReferenceEditSnapshot)->Result<(),String>{
    if !good_id(&p.reference_asset_id)||!good_id(&p.raw_asset_id)||p.reference_asset_id==p.raw_asset_id{
        return Err("Reference edit requires two distinct native video assets".into());
    }
    p.profile.validate_profile()?;
    Ok(())
}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Grade {pub brightness:f64,pub contrast:f64,pub saturation:f64}
/// Bounded relative look transfer. This is a gentle exposure/color adjustment,
/// not image translation or reproduction of the reference's distinctive look.
pub fn grade(p:&ReferenceStyle)->Grade{
    fn ratio(target:f64,source:f64,lo:f64,hi:f64)->f64 {
        if !target.is_finite()||!source.is_finite()||source<0.035||target<0.02{return 1.;}
        // Deliberately only partially correct sparse-sample look differences.
        (1.+0.60*(target/source-1.)).clamp(lo,hi)
    }
    if let Some(raw)=&p.raw_look{
        Grade{brightness:ratio(p.look.brightness,raw.brightness,0.80,1.20),
            contrast:ratio(p.look.contrast,raw.contrast,0.80,1.20),
            saturation:ratio(p.look.saturation,raw.saturation,0.75,1.30)}
    }else{Grade{brightness:1.,contrast:1.,saturation:1.}}
}
/// Prefer repeatedly supported aggregate transition character over merely
/// guessing from the cadence. Gradual evidence requests native moving
/// dissolves rather than reproducing a particular reference transition.
/// An opening/closing fade alone is not evidence about interior boundaries.
pub fn transition_brief(p:&ReferenceStyle)->&'static str {
    use crate::reference_style::TransitionPreference;
    if p.cadence.cut_candidates>0 {
        match p.transitions.as_ref().and_then(|t|t.preference()) {
            Some(TransitionPreference::Abrupt)=>return "hard cuts",
            Some(TransitionPreference::Gradual)=>return if p.cadence.median_shot_seconds<1.7{"dynamic"}else{"smooth transitions"},
            None=>{}
        }
    }
    if p.cadence.confidence>=0.45&&p.cadence.median_shot_seconds<1.7{"hard cuts"}
    else if p.cadence.confidence>=0.45&&p.cadence.median_shot_seconds>=3.0{"smooth transitions"}
    else{"dynamic"}
}
