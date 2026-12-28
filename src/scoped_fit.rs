use crate::{keyframes::{self,Keyframe,Property,LINEAR},model::Clip,subject_track::{VerifiedCrop,VerifiedShot}};

/// Same strict visibility predicate for planning and the actual clip mutation.
pub fn complete_track(v:&VerifiedShot,requires_companion:bool)->bool{
    v.active_picture.is_none()&&v.total>=4&&v.tracked==v.total&&v.visible==v.total&&v.minimum.is_finite()&&(0.90..=1.).contains(&v.minimum)&&(!requires_companion||v.companion_visible==v.total)&&v.samples.len()==v.total
}
/// Only an exact, verified original shot may leave conservative contain.
/// The caller owns source identity, continuity, aspect and explicit opt-in.
pub fn apply_verified_crop(c:&mut Clip,asset_id:&str,source_in_frames:u32,len:u32,fps:u32,context_only:bool,requires_companion:bool,verified:Option<&VerifiedShot>)->bool{
    if c.track!="Media"||asset_id.is_empty()||c.asset_id!=asset_id||c.effects.fit!="contain"||c.effects.inset.is_some()||c.effects.active_picture.is_some()||fps==0||len==0||!c.source_in.is_finite()||!c.duration.is_finite(){return false;}
    // Verified crop coordinates assume the standard full project aperture.
    if c.x!=0.||c.y!=0.||c.scale!=1.||c.rotation!=0.||c.motion!="none"||
        c.keyframes.iter().any(|k|matches!(k.property,Property::X|Property::Y|Property::Scale|Property::Rotation)){return false;}
    let source_in=source_in_frames as f64/fps as f64;
    let duration=len as f64/fps as f64;
    if duration<0.5||(c.source_in-source_in).abs()>1e-6||(c.duration-duration).abs()>1e-6{return false;}
    let Some(v)=verified else{return false};
    if context_only||!complete_track(v,requires_companion){return false;}
    if v.samples.iter().any(|s|!s.time.is_finite()||s.time<source_in-1e-6||s.time>=source_in+duration)||v.samples.windows(2).any(|w|w[0].time>=w[1].time){return false;}
    let coordinate=|x:f64| x.is_finite()&&(0.0..=1.0).contains(&x);
    let mut next=c.clone();
    next.effects.fit="cover".into();next.effects.ambient=false;next.effects.crop_focus_x=None;next.effects.crop_focus_y=None;next.effects.crop_zoom=None;
    next.keyframes.retain(|k|!k.property.is_crop());
    match &v.crop{
        VerifiedCrop::Static{x,y}=>{
            if !coordinate(*x)||!coordinate(*y){return false;}
            next.effects.crop_focus_x=Some(*x);next.effects.crop_focus_y=Some(*y);
        }
        VerifiedCrop::Dynamic{points}=>{
            if !(2..=40).contains(&points.len())||points.first().is_none_or(|p|p.0!=0)||points.last().is_none_or(|p|p.0!=len-1)||points.windows(2).any(|w|w[0].0>=w[1].0)||points.iter().any(|&(f,x,y)|f>=len||!coordinate(x)||!coordinate(y)){return false;}
            for &(frame,x,y) in points{
                next.keyframes.push(Keyframe::new(Property::CropFocusX,frame,x,LINEAR));next.keyframes.push(Keyframe::new(Property::CropFocusY,frame,y,LINEAR));
            }
        }
    }
    if next.effects.validate().is_err()||keyframes::validate(&next.keyframes,len-1).is_err(){return false;}
    *c=next;true
}

pub fn apply_intermediate_panel(c:&mut Clip,asset_id:&str,source_in_frames:u32,len:u32,fps:u32,p:&crate::subject_track::IntermediateCrop)->bool{
    if p.source_in_frames!=source_in_frames||p.frames!=len||p.fps!=fps||p.source_aspect<1.05||!p.source_aspect.is_finite()
        ||p.observed_pairs<3||p.observed_pairs!=p.verified.companion_visible||p.verified.samples.iter().filter(|s|s.companion.is_some()).count()!=p.observed_pairs||p.verified.minimum+1e-9<0.95
        ||!p.on_screen_height.is_finite()||!p.contain_height.is_finite()||p.on_screen_height<p.contain_height*1.25||p.on_screen_height-p.contain_height<0.025||p.on_screen_height<0.08{return false}
    let panel=match p.aspect{0.8=>crate::effects::ForegroundPanel::FourFive,1.0=>crate::effects::ForegroundPanel::Square,_=>return false};
    let mut next=c.clone();
    if !apply_verified_crop(&mut next,asset_id,source_in_frames,len,fps,false,false,Some(&p.verified)){return false}
    next.effects.foreground_panel=Some(panel);next.effects.frame=false;
    if next.effects.validate().is_err(){return false}
    *c=next;true
}
/// Person-only panel proof is distinct from the paired equipment gate
/// above. Only quality-first Reference Edit constructs this proof.
pub fn apply_verified_person_panel(c:&mut Clip,asset_id:&str,source_in_frames:u32,len:u32,fps:u32,p:&crate::subject_track::PersonPanelProof)->bool{
    if p.source_in_frames!=source_in_frames||p.frames!=len||p.fps!=fps||!p.source_aspect.is_finite()||p.source_aspect<1.10
        ||!complete_track(&p.verified,false)||p.verified.minimum+1e-9<0.95||p.dominant_samples>p.verified.total||p.dominant_samples*5<p.verified.total*4
        ||p.verified.samples.iter().any(|s|s.companion.is_some())||!p.on_screen_height.is_finite()||!p.contain_height.is_finite()
        ||p.on_screen_height<0.18||p.on_screen_height<p.contain_height*1.25||p.on_screen_height-p.contain_height<0.025{return false}
    let mut next=c.clone();
    if !apply_verified_crop(&mut next,asset_id,source_in_frames,len,fps,false,false,Some(&p.verified)){return false}
    next.effects.foreground_panel=Some(crate::effects::ForegroundPanel::FourFive);next.effects.frame=false;
    if next.effects.validate().is_err(){return false}
    *c=next;true
}
#[cfg(test)]mod tests{
 use super::*;
 use crate::{detection::Box2,subject_track::FocalSample};
 fn fixture()->(Clip,VerifiedShot){
  let mut c=Clip::new("Media",5.,1.,"");c.asset_id="original".into();c.source_in=2.;c.motion="none".into();c.effects.fit="contain".into();c.effects.ambient=true;c.effects.brightness=0.98;c.effects.layer=2;
  c.keyframes.push(Keyframe::new(Property::Opacity,10,0.95,LINEAR));
  let samples=[2.1,2.3,2.5,2.7].map(|time|FocalSample{time,rect:Box2{l:0.4,t:0.2,r:0.6,b:0.8},confidence:0.8,score:0.8,companion:None}).to_vec();
  let v=VerifiedShot{crop:VerifiedCrop::Static{x:0.63,y:0.5},total:4,tracked:4,visible:4,minimum:0.95,mean_score:0.8,companion_visible:0,median_height:0.6,opening_height:0.6,closing_height:0.6,probe_times:[2.1,2.5,2.7],samples,active_picture:None};(c,v)
 }
 #[test]fn exact_static_and_dynamic_preserve_other_edits(){
  let (base,mut v)=fixture();let mut c=base.clone();
  assert!(apply_verified_crop(&mut c,"original",60,30,30,false,false,Some(&v)));
  assert_eq!(c.effects.crop_focus_x,Some(0.63));assert_eq!(c.effects.crop_focus_y,Some(0.5));assert_eq!(c.effects.fit,"cover");assert!(!c.effects.ambient);assert_eq!(c.effects.crop_zoom,None);assert_eq!(c.effects.brightness,base.effects.brightness);assert_eq!(c.effects.layer,base.effects.layer);assert_eq!(c.keyframes,base.keyframes);assert_eq!((c.asset_id,c.source_in,c.duration,c.start),(base.asset_id.clone(),2.,1.,5.));
  v.crop=VerifiedCrop::Dynamic{points:vec![(0,0.4,0.5),(29,0.6,0.5)]};c=base.clone();assert!(apply_verified_crop(&mut c,"original",60,30,30,false,false,Some(&v)));assert_eq!(c.effects.crop_focus_x,None);assert_eq!(c.keyframes.len(),5);assert_eq!(c.keyframes[0],base.keyframes[0]);assert_eq!(c.keyframes[1],Keyframe::new(Property::CropFocusX,0,0.4,LINEAR));assert_eq!(c.keyframes[4],Keyframe::new(Property::CropFocusY,29,0.5,LINEAR));
 }
 #[test]fn failures_never_modify_contained_clip(){
  let (base,v)=fixture();let mut c=base.clone();
  assert!(!apply_verified_crop(&mut c,"other",60,30,30,false,false,Some(&v)));assert_eq!(c,base);
  assert!(!apply_verified_crop(&mut c,"original",61,30,30,false,false,Some(&v)));assert_eq!(c,base);
  assert!(!apply_verified_crop(&mut c,"original",60,29,30,false,false,Some(&v)));assert_eq!(c,base);
  assert!(!apply_verified_crop(&mut c,"original",60,30,30,true,false,Some(&v)));assert_eq!(c,base);
  assert!(!apply_verified_crop(&mut c,"original",60,30,30,false,true,Some(&v)));assert_eq!(c,base);
  assert!(!apply_verified_crop(&mut c,"original",60,30,30,false,false,None));assert_eq!(c,base);
  let mut bad=v.clone();bad.minimum=0.89;assert!(!apply_verified_crop(&mut c,"original",60,30,30,false,false,Some(&bad)));assert_eq!(c,base);
  bad=v.clone();bad.tracked=3;assert!(!apply_verified_crop(&mut c,"original",60,30,30,false,false,Some(&bad)));assert_eq!(c,base);
  bad=v.clone();bad.samples[0].time=1.9;assert!(!apply_verified_crop(&mut c,"original",60,30,30,false,false,Some(&bad)));assert_eq!(c,base);
  bad=v.clone();bad.crop=VerifiedCrop::Dynamic{points:vec![(0,0.4,0.5),(30,0.6,0.5)]};assert!(!apply_verified_crop(&mut c,"original",60,30,30,false,false,Some(&bad)));assert_eq!(c,base);
  c.scale=1.1;let before=c.clone();assert!(!apply_verified_crop(&mut c,"original",60,30,30,false,false,Some(&v)));assert_eq!(c,before);
 }
}
