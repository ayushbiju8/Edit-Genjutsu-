//! Post-fit diagnostic geometry only. No selection, crop, identity, or action
//! authorization derives from these observations. Missing boxes are unknown.
use crate::{detection::{Observations, SubjectClass}, footage::Shot, model::Clip, subject_track::VerifiedShot};

const PORTRAIT: f64=9./16.;
#[derive(Clone,Debug,PartialEq)]
pub struct ContainMeasurement{
    asset_id:String, source_in:u32, frames:u32, fps:u32, source_aspect:f64,
    pub class:SubjectClass, pub sampled:usize, pub positive:usize,
    pub median_positive_height:Option<f64>,
}
fn median(mut xs:Vec<f64>)->Option<f64>{
    xs.sort_by(f64::total_cmp);let n=xs.len();if n==0{return None}
    Some((xs[(n-1)/2]+xs[n/2])/2.)
}
fn times(shot:&Shot,fps:u32)->Option<(f64,f64)>{
    if fps==0||shot.frames==0{return None}let end=shot.source_in_frames.checked_add(shot.frames)?;
    Some((shot.source_in_frames as f64/fps as f64,end as f64/fps as f64))
}
/// Caller must supply an exact range actually requested from the existing
/// full-display dense detector. Never pass a tile or coarse observation.
pub fn measure_contain(asset_id:&str,shot:&Shot,fps:u32,aspect:f64,class:SubjectClass,obs:&Observations)->Option<ContainMeasurement>{
    let (lo,hi)=times(shot,fps)?;
    if asset_id.is_empty()||!aspect.is_finite()||aspect<=0.||!obs.aspect().is_finite()||obs.aspect()<=0.||(obs.aspect()/aspect-1.).abs()>0.025||obs.primary!=Some(class)
      ||obs.sample_count as usize!=obs.frames.len()||obs.frames.iter().any(|f|!f.time.is_finite())||obs.frames.windows(2).any(|w|w[1].time<=w[0].time){return None}
    let samples=obs.frames.iter().filter(|f|f.time>=lo-1e-6&&f.time<hi).collect::<Vec<_>>();
    let factor=(PORTRAIT/aspect).min(1.);
    let mut positive=Vec::new();
    for f in &samples{
        // Keep only the largest positive requested-class box per sample.
        // This is not a tracked subject identity or pair observation.
        let mut heights=Vec::new();
        for b in f.boxes.iter().filter(|b|b.class_id==class.id()){
            if b.label!=class.label()||!b.score.is_finite()||!(0.35..=1.).contains(&b.score)||![b.x1,b.x2,b.y1,b.y2].iter().all(|x|x.is_finite()&&(0.0..=1.).contains(x))||b.x2<=b.x1||b.y2<=b.y1{return None}
            heights.push((b.y2-b.y1)*factor);
        }
        if let Some(h)=heights.into_iter().max_by(f64::total_cmp){positive.push(h);}
    }
    let n=samples.len();let p=positive.len();
    // Sampling coverage and positive coverage are separate. No zeros are
    // substituted for unknown observations, nor do sparse positives decide
    // a whole-core median merely because a numerical result is possible.
    let dense=n>=4&&samples.first().is_some_and(|f|f.time-lo<=0.40)&&samples.last().is_some_and(|f|hi-f.time<=0.45)&&samples.windows(2).all(|w|w[1].time-w[0].time<=0.55);
    let measured=if dense&&p>=4&&p*2>=n{median(positive)}else{None};
    Some(ContainMeasurement{asset_id:asset_id.into(), source_in:shot.source_in_frames,frames:shot.frames,fps,source_aspect:aspect,class,sampled:n,positive:p,median_positive_height:measured})
}
/// Only exact, untransformed, full-aperture committed clips permit a report.
/// The caller also checks actual output ordering and overlapping media.
pub fn exact_core(c:&Clip,asset_id:&str,shot:&Shot,fps:u32)->bool{
    let Some((lo,hi))=times(shot,fps)else{return false};let e=&c.effects;
    c.track=="Media"&&!asset_id.is_empty()&&c.asset_id==asset_id&&c.source_in.is_finite()&&c.duration.is_finite()&&(c.source_in-lo).abs()<=1e-6&&(c.duration-(hi-lo)).abs()<=1e-6
        &&c.x==0.&&c.y==0.&&c.scale==1.&&c.rotation==0.&&c.opacity==1.&&c.motion=="none"
        &&!e.frame&&e.inset.is_none()&&e.active_picture.is_none()&&e.foreground_panel.is_none()&&e.context_detail.is_none()&&e.crop_zoom.is_none()
}
impl ContainMeasurement{
    pub fn matches_contain(&self,c:&Clip,asset_id:&str,shot:&Shot,fps:u32,aspect:f64)->bool{
        self.asset_id==asset_id&&self.source_in==shot.source_in_frames&&self.frames==shot.frames&&self.fps==fps&&self.source_aspect==aspect&&exact_core(c,asset_id,shot,fps)&&c.effects.fit=="contain"&&c.effects.crop_focus_x.is_none()&&c.effects.crop_focus_y.is_none()&&c.keyframes.is_empty()
    }
}
/// Report cover geometry only when the committed fit is exactly the existing
/// verified crop mutation, including its static/dynamic aperture. Replaying
/// that pure mutation on a detached clone does not edit the project.
pub fn committed_cover_height(c:&Clip,asset_id:&str,shot:&Shot,fps:u32,aspect:f64,companion:bool,v:&VerifiedShot)->Option<(usize,f64)>{
    let(lo,hi)=times(shot,fps)?;
    if !aspect.is_finite()||aspect<=0.||!exact_core(c,asset_id,shot,fps)||c.effects.fit!="cover"||c.keyframes.iter().any(|k|!k.property.is_crop())||!crate::scoped_fit::complete_track(v,companion){return None}
    let mut rebuilt=c.clone();rebuilt.effects.fit="contain".into();rebuilt.effects.crop_focus_x=None;rebuilt.effects.crop_focus_y=None;rebuilt.keyframes.retain(|k|!k.property.is_crop());
    if !crate::scoped_fit::apply_verified_crop(&mut rebuilt,asset_id,shot.source_in_frames,shot.frames,fps,false,companion,Some(v))||rebuilt.effects!=c.effects||rebuilt.keyframes!=c.keyframes{return None}
    let mut heights=Vec::new();
    for s in &v.samples{
        if ![s.rect.l,s.rect.t,s.rect.r,s.rect.b].iter().all(|x|x.is_finite()&&(0.0..=1.).contains(x))||s.rect.w()<=0.||s.rect.h()<=0.{return None}
        let crop=v.aperture_at_time(aspect,PORTRAIT,lo,hi-lo,fps,s.time)?;
        let height=(s.rect.b.min(crop.b)-s.rect.t.max(crop.t)).max(0.)/crop.h();
        if !height.is_finite()||!(0.0..=1.000001).contains(&height){return None}heights.push(height.min(1.));
    }
    Some((heights.len(),median(heights)?))
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::detection::{FrameObservation,ObservationBox};
    fn box_at(class:SubjectClass,h:f64)->ObservationBox{ObservationBox{class_id:class.id(),label:class.label().into(),score:0.72,x1:0.3,y1:0.1,x2:0.5,y2:0.1+h}}
    fn shot()->Shot{Shot{source_in_frames:60,frames:60,score:0.}}
    fn fixture()->Observations{
        let class=SubjectClass::Person;let frames=(0..8).map(|i|FrameObservation{time:2.1+0.25*i as f64,boxes:if i==4||i==5{vec![]}else{vec![box_at(class,0.1),box_at(class,0.4),box_at(SubjectClass::Car,0.8)]}}).collect::<Vec<_>>();
        Observations{model:"test".into(),display_width:1920,display_height:1080,primary:Some(class),sample_count:frames.len()as u32,frames}
    }
    #[test]fn contained_height_is_actual_portrait_geometry_without_zero_imputation(){
        let o=fixture();let m=measure_contain("source",&shot(),30,16./9.,SubjectClass::Person,&o).unwrap();
        assert_eq!((m.sampled,m.positive),(8,6));assert!((m.median_positive_height.unwrap()-0.4*(9./16.)/(16./9.)).abs()<1e-9);
        let mut t=o.clone();t.display_width=1080;t.display_height=1920;let m=measure_contain("source",&shot(),30,9./16.,SubjectClass::Person,&t).unwrap();assert!((m.median_positive_height.unwrap()-0.4).abs()<1e-9);
    }
    #[test]fn sparse_and_incompatible_observations_are_unknown(){
        let mut o=fixture();for f in &mut o.frames[..5]{f.boxes.clear();}let m=measure_contain("source",&shot(),30,16./9.,SubjectClass::Person,&o).unwrap();assert_eq!(m.positive,2);assert!(m.median_positive_height.is_none());
        let mut o=fixture();o.frames.truncate(4);o.sample_count=4;let m=measure_contain("source",&shot(),30,16./9.,SubjectClass::Person,&o).unwrap();assert!(m.median_positive_height.is_none());
        let mut o=fixture();o.frames[3].time=o.frames[2].time;assert!(measure_contain("source",&shot(),30,16./9.,SubjectClass::Person,&o).is_none());
        let mut o=fixture();o.primary=Some(SubjectClass::Car);assert!(measure_contain("source",&shot(),30,16./9.,SubjectClass::Person,&o).is_none());
        assert!(measure_contain("source",&shot(),30,9./16.,SubjectClass::Person,&fixture()).is_none());
    }
    #[test]fn only_exact_committed_contain_interval_can_report_measurement(){
        let m=measure_contain("source",&shot(),30,16./9.,SubjectClass::Person,&fixture()).unwrap();
        let mut c=Clip::new("Media",0.,2.,"");c.asset_id="source".into();c.source_in=2.;c.motion="none".into();c.effects.fit="contain".into();c.effects.frame=false;
        assert!(m.matches_contain(&c,"source",&shot(),30,16./9.));assert!(!m.matches_contain(&c,"other",&shot(),30,16./9.));
        let moved=Shot{source_in_frames:61,..shot()};assert!(!m.matches_contain(&c,"source",&moved,30,16./9.));
        let short=Shot{frames:59,..shot()};assert!(!m.matches_contain(&c,"source",&short,30,16./9.));
        assert!(!m.matches_contain(&c,"source",&shot(),25,16./9.));c.effects.fit="cover".into();assert!(!m.matches_contain(&c,"source",&shot(),30,16./9.));
        c.effects.fit="contain".into();c.effects.frame=true;assert!(!m.matches_contain(&c,"source",&shot(),30,16./9.));c.effects.frame=false;c.scale=1.02;assert!(!m.matches_contain(&c,"source",&shot(),30,16./9.));
    }
    #[test]fn cover_requires_exact_applied_verified_crop_not_just_fit_flag(){
        use crate::{detection::Box2,subject_track::{VerifiedCrop,FocalSample}};
        let samples=(0..8).map(|i|FocalSample{time:2.1+0.25*i as f64,rect:Box2{l:0.38,r:0.48,t:0.3,b:0.6},confidence:0.8,score:0.8,companion:None}).collect::<Vec<_>>();
        let v=VerifiedShot{crop:VerifiedCrop::Static{x:0.43,y:0.45},total:8,tracked:8,visible:8,minimum:1.,mean_score:0.8,companion_visible:0,median_height:0.3,opening_height:0.3,closing_height:0.3,probe_times:[2.35,2.85,3.6],samples,active_picture:None};
        let mut c=Clip::new("Media",0.,2.,"");c.asset_id="source".into();c.source_in=2.;c.motion="none".into();c.effects.fit="contain".into();c.effects.frame=false;
        assert!(committed_cover_height(&c,"source",&shot(),30,16./9.,false,&v).is_none());
        assert!(crate::scoped_fit::apply_verified_crop(&mut c,"source",60,60,30,false,false,Some(&v)));
        let(n,h)=committed_cover_height(&c,"source",&shot(),30,16./9.,false,&v).unwrap();assert_eq!(n,8);assert!((h-0.3).abs()<1e-9);
        assert!(committed_cover_height(&c,"other",&shot(),30,16./9.,false,&v).is_none());
        c.effects.crop_focus_x=Some(0.6);assert!(committed_cover_height(&c,"source",&shot(),30,16./9.,false,&v).is_none());
    }

}
