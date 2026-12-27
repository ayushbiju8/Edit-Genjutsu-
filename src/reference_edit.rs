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

/// An actionable *unordered* mixture requires repeated evidence of both
/// transition families. A fade/dip is adapted to the existing native moving
/// dissolve, never reconstructed as a distinctive reference transition.
pub fn mixed_gradual_fraction(p:&ReferenceStyle)->Option<f64>{
    let t=p.transitions.as_ref()?;
    let gradual=t.fade_dip_candidates.checked_add(t.dissolve_candidates)?;
    let total=t.abrupt_candidates.checked_add(gradual)?;
    if t.confidence<0.60||!t.confidence.is_finite()||t.abrupt_candidates<2||gradual<2
        ||total<4||total!=p.cadence.cut_candidates{return None;}
    Some(gradual as f64/total as f64)
}

/// Choose a quota from the *raw* plan's real available handles. Even targets
/// over its boundary indices avoid replaying any reference timing/order;
/// ties prefer longer safe handles and then earlier raw boundaries.
pub fn mixed_handles(eligible:&[u32],gradual_fraction:f64)->Vec<u32>{
    let mut out=vec![0;eligible.len()];
    if eligible.len()<2||!gradual_fraction.is_finite()||!(0. ..=1.).contains(&gradual_fraction){return out;}
    let boundaries=eligible.len()-1;
    let mut options=eligible.iter().copied().enumerate().skip(1)
        .filter(|(_,h)|*h>=3).collect::<Vec<_>>();
    let allocated=((gradual_fraction*boundaries as f64).round()as usize).min(options.len());
    for k in 0..allocated{
        let target=0.5+(k as f64+0.5)*boundaries as f64/allocated as f64;
        let Some((index,_))=options.iter().enumerate().min_by(|(_,a),(_,b)|{
            (a.0 as f64-target).abs().total_cmp(&(b.0 as f64-target).abs())
                .then_with(||b.1.cmp(&a.1)).then_with(||a.0.cmp(&b.0))
        })else{break;};
        let (i,h)=options.remove(index);out[i]=h;
    }
    out
}
