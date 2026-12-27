//! Crop-aware interpretation of bounded detector hypotheses. No identities,
//! confirmed actions, or extrapolation through unsupported source regions.
use crate::detection::{Box2,ObservationBox,Observations};

#[derive(Clone,Copy,Debug,PartialEq)]
pub struct FocalSample{pub time:f64,pub rect:Box2,pub confidence:f64,pub score:f64}
#[derive(Clone,Debug)]
struct Track{samples:Vec<FocalSample>}
fn viable(b:&ObservationBox,source_aspect:f64,target_aspect:f64)->Option<f64>{
    let p=b.rect();let area=p.w()*p.h();
    if b.score<0.42||p.h()<0.04||p.w()<0.008{return None}
    // Reject low-confidence, implausibly large person boxes. They often
    // encompass entire foreground scenery rather than a focal detail.
    if b.class_id==0&&(p.h()>0.30||area>0.12)&&b.score<0.52{return None}
    let cw=(target_aspect/source_aspect).min(1.);let ch=(source_aspect/target_aspect).min(1.);
    let (x,y)=p.center();let crop=Box2{l:(x-cw/2.).clamp(0.,1.-cw),t:(y-ch/2.).clamp(0.,1.-ch),r:0.,b:0.};
    let crop=Box2{r:crop.l+cw,b:crop.t+ch,..crop};
    let coverage=p.visible_in(crop);
    if coverage<0.82{return None}
    let on_screen=(p.h()/ch).min(1.);
    Some(b.score*(0.42+0.58*(on_screen/0.24).clamp(0.,1.))*coverage)
}
fn median_interval(o:&Observations)->f64{
    let mut gaps=o.frames.windows(2).map(|w|w[1].time-w[0].time).filter(|x|x.is_finite()&&*x>0.).collect::<Vec<_>>();
    if gaps.is_empty(){return 0.5}
    gaps.sort_by(f64::total_cmp);gaps[gaps.len()/2]
}
/// Associate nearby, plausible boxes into coherent focal trajectories.
/// Association means spatial continuity only, not the same identified person.
fn associate_tracks(o:&Observations,target_aspect:f64,dense:bool)->Vec<Track>{
    if !target_aspect.is_finite()||target_aspect<=0.||o.frames.is_empty(){return vec![]}
    let source=o.aspect();let mut tracks:Vec<Track>=Vec::new();
    let interval=median_interval(o);
    let max_gap=if dense{(interval*2.05).clamp(0.18,0.50)}else{(interval*1.65).clamp(0.15,2.8)};
    for f in &o.frames{
        let mut used=vec![false;tracks.len()];
        let mut candidates=f.boxes.iter().filter_map(|b|viable(b,source,target_aspect).map(|s|(b,s))).collect::<Vec<_>>();
        candidates.sort_by(|a,b|b.1.total_cmp(&a.1));
        for (b,score) in candidates{
            let p=b.rect();let (x,y)=p.center();
            let mut matches=tracks.iter().enumerate().filter_map(|(i,t)|{
                if used.get(i).copied().unwrap_or(true){return None}
                let a=t.samples.last()?;let dt=f.time-a.time;
                let (ax,ay)=a.rect.center();let dis=((x-ax).powi(2)+(y-ay).powi(2)).sqrt();
                if dt<=0.||dt>max_gap||dis>(0.11+0.13*dt).min(0.28)||p.h()/a.rect.h()<0.25||p.h()/a.rect.h()>4.{return None}
                Some((i,dis-0.12*p.iou(a.rect)))
            }).collect::<Vec<_>>();
            matches.sort_by(|a,b|a.1.total_cmp(&b.1));
            // Ambiguous competing trajectories do not get a continuity bonus.
            let best=matches.first().filter(|m|matches.get(1).is_none_or(|n|n.1-m.1>0.025)).map(|m|m.0);
            let s=FocalSample{time:f.time,rect:p,confidence:b.score,score};
            if let Some(i)=best{tracks[i].samples.push(s);used[i]=true;}
            else{tracks.push(Track{samples:vec![s]});used.push(true);}
        }
    }
    tracks
}
pub fn focal_samples(o:&Observations,target_aspect:f64)->Vec<Option<FocalSample>>{
    if !target_aspect.is_finite()||target_aspect<=0.||o.frames.is_empty(){return vec![]}
    let tracks=associate_tracks(o,target_aspect,false);
    let mut result=vec![None;o.frames.len()];
    let mut rank=vec![0.;o.frames.len()];
    for t in &tracks{
        let n=t.samples.len();let mean=t.samples.iter().map(|s|s.score).sum::<f64>()/n.max(1)as f64;
        for s in &t.samples{
            if n<2&&s.confidence<0.65{continue}
            let continuity=(n.min(5)as f64/5.)*0.16;
            let priority=s.score+mean*0.22+continuity;
            if let Ok(i)=o.frames.binary_search_by(|f|f.time.total_cmp(&s.time)){
                if priority>rank[i]{rank[i]=priority;result[i]=Some(*s);}
            }
        }
    }
    result
}
/// Map measured evidence to the existing sparse source sample grid. No
/// positive evidence when the nearest actual detector sample had no box.
pub fn support_grid(o:&Observations,target_aspect:f64,duration:f64,n:usize)->Vec<f64>{
    let s=focal_samples(o,target_aspect);if s.len()!=o.frames.len()||n==0{return vec![]}
    let step=median_interval(o);
    (0..n).map(|i|{
        let t=(i as f64+0.5)*duration/n as f64;
        let nearest=o.frames.iter().enumerate().min_by(|(_,a),(_,b)|(a.time-t).abs().total_cmp(&(b.time-t).abs()));
        if let Some((j,a))=nearest{if (a.time-t).abs()<=step.min(2.)*0.65{
            return s[j].map_or(0.,|v|(v.score/0.65).clamp(0.,1.));
        }}0.
    }).collect()
}
fn center_for_box(p:Box2,source:f64,target:f64,prior:(f64,f64))->Option<(f64,f64)>{
    let w=(target/source).min(1.);let h=(source/target).min(1.);
    let axis=|l:f64,r:f64,size:f64,old:f64|->Option<f64>{
        let lo=(r+0.04*size-size*0.5).max(size*0.5);
        let hi=(l-0.04*size+size*0.5).min(1.-size*0.5);
        if lo<=hi{
            let subject=(l+r)*0.5;
            let desired=if (subject-old).abs()<size*0.10{old}else{0.82*subject+0.18*old};
            Some(desired.clamp(lo,hi))
        }else{
            let x=((l+r)*0.5).clamp(size*0.5,1.-size*0.5);
            let visible=(r.min(x+size*0.5)-l.max(x-size*0.5)).max(0.)/(r-l).max(1e-9);
            (visible>=0.90).then_some(x)
        }
    };
    Some((axis(p.l,p.r,w,prior.0)?,axis(p.t,p.b,h,prior.1)?))
}
#[derive(Clone,Debug,PartialEq)]
pub enum VerifiedCrop{Static{x:f64,y:f64},Dynamic{points:Vec<(u32,f64,f64)>}}
#[derive(Clone,Debug,PartialEq)]
pub struct VerifiedShot{pub crop:VerifiedCrop,pub total:usize,pub tracked:usize,pub visible:usize,pub minimum:f64,pub mean_score:f64}
fn aperture(source:f64,target:f64,x:f64,y:f64)->Box2{
    let w=(target/source).min(1.);let h=(source/target).min(1.);
    let l=(x-w/2.).clamp(0.,1.-w);let t=(y-h/2.).clamp(0.,1.-h);
    Box2{l,t,r:l+w,b:t+h}
}
fn at_frame(points:&[(u32,f64,f64)],frame:u32)->Option<(f64,f64)>{
    let a=points.iter().rev().find(|p|p.0<=frame).or(points.first())?;
    let b=points.iter().find(|p|p.0>=frame).or(points.last())?;
    let f=if b.0>a.0{(frame-a.0)as f64/(b.0-a.0)as f64}else{0.};
    Some((a.1+(b.1-a.1)*f,a.2+(b.2-a.2)*f))
}
/// One contiguous spatial track, never best-person-per-frame. Missing
/// observations count against acceptance. This is sampled box visibility,
/// not action recognition, identity or proof of visibility between samples.
pub fn verify_shot(o:&Observations,target:f64,source_in:f64,duration:f64,fps:u32,allow_dynamic:bool)->Option<VerifiedShot>{
    let source=o.aspect();
    if !source.is_finite()||source<=0.||!target.is_finite()||target<=0.||!source_in.is_finite()||source_in<0.||!duration.is_finite()||duration<0.5||fps==0{return None}
    let local_frames=o.frames.iter().filter(|f|f.time>=source_in-1e-6&&f.time<source_in+duration).cloned().collect::<Vec<_>>();
    let total=local_frames.len();if total<4{return None}
    let local=Observations{model:o.model.clone(),sample_count:total as u32,display_width:o.display_width,display_height:o.display_height,frames:local_frames};
    let step=median_interval(&local);if step>0.50{return None;}
    if local.frames.first()?.time-source_in>0.40||source_in+duration-local.frames.last()?.time>0.45{return None}
    let last_frame=((duration*fps as f64).round()as u32).saturating_sub(1);
    let tracks=associate_tracks(&local,target,true);
    let mut best:Option<VerifiedShot>=None;
    for track in tracks{
        let s=&track.samples;let n=s.len();if n<4||n*5<total*4{continue;}
        if s[0].time-source_in>0.40||source_in+duration-s[n-1].time>0.45||s.windows(2).any(|p|p[1].time-p[0].time>(step*2.05).clamp(0.18,0.50)){continue}
        let h=(source/target).min(1.);
        if s.iter().filter(|v|v.rect.h()/h>=0.055).count()*5<total*4{continue;}
        let score=s.iter().map(|v|v.score).sum::<f64>()/total as f64;
        let assess=|crop:VerifiedCrop|->Option<VerifiedShot>{
            let mut good=0usize;let mut minimum=1_f64;
            for v in s{
                let frame=(((v.time-source_in).max(0.)*fps as f64).round()as u32).min(last_frame);
                let (x,y)=match &crop{VerifiedCrop::Static{x,y}=>(*x,*y),VerifiedCrop::Dynamic{points}=>at_frame(points,frame)?};
                let visible=v.rect.visible_in(aperture(source,target,x,y));
                minimum=minimum.min(visible);good+=usize::from(visible>=0.90&&v.rect.h()/h>=0.055);
            }
            if good*5<total*4||minimum<0.70{return None}
            Some(VerifiedShot{crop,total,tracked:n,visible:good,minimum,mean_score:score})
        };
        let med=|mut a:Vec<f64>|{a.sort_by(f64::total_cmp);a[a.len()/2]};
        let center=VerifiedCrop::Static{x:0.5,y:0.5};
        let shifted=VerifiedCrop::Static{x:med(s.iter().map(|v|v.rect.center().0).collect()),y:med(s.iter().map(|v|v.rect.center().1).collect())};
        let mut chosen=assess(center).or_else(||assess(shifted));
        if chosen.is_none()&&allow_dynamic{
            let mut points=Vec::<(u32,f64,f64)>::new();let mut prior=s[0].rect.center();let mut valid=true;
            for (i,v) in s.iter().enumerate(){
                let Some(c)=center_for_box(v.rect,source,target,prior)else{valid=false;break;};
                if i>0&&((c.0-prior.0).powi(2)+(c.1-prior.1).powi(2)).sqrt()>0.42*(v.time-s[i-1].time)+0.025{valid=false;break;}
                let frame=(((v.time-source_in).max(0.)*fps as f64).round()as u32).min(last_frame);
                if points.last().is_none_or(|p|p.0!=frame){points.push((frame,c.0,c.1));}prior=c;
            }
            if valid&&points.len()>=2&&points.len()<=38{
                let first=points[0];let last=*points.last().unwrap();
                if first.0>0{points.insert(0,(0,first.1,first.2));}
                if last.0<last_frame{points.push((last_frame,last.1,last.2));}
                chosen=assess(VerifiedCrop::Dynamic{points});
            }
        }
        if let Some(a)=chosen{
            if best.as_ref().is_none_or(|b|a.visible>b.visible||(a.visible==b.visible&&a.mean_score>b.mean_score)){best=Some(a);}
        }
    }
    best
}
/// Real source-relative positions for an individual chosen original clip.
/// Tracks must have at least two confident observations inside the clip;
/// no chasing missing regions or ambiguous large jumps.
pub fn crop_path(o:&Observations,target:f64,source_in:f64,duration:f64,fps:u32)->Option<Vec<(u32,f64,f64)>>{
    let source=o.aspect();if duration<=0.||fps==0||target<=0.{return None}
    // Associate within this shot only, never across selected source cuts.
    let local_frames=o.frames.iter().filter(|f|f.time>=source_in-1e-6&&f.time<source_in+duration).cloned().collect::<Vec<_>>();
    if local_frames.len()<2{return None}
    let local=Observations{model:o.model.clone(),sample_count:local_frames.len()as u32,display_width:o.display_width,display_height:o.display_height,frames:local_frames};
    let step=median_interval(&local);
    let mut samples=focal_samples(&local,target).into_iter().flatten().collect::<Vec<_>>();
    samples.sort_by(|a,b|a.time.total_cmp(&b.time));
    if samples.len()<2||samples.len()*5<local.frames.len()*3{return None}
    let max_gap=(step*2.05).clamp(0.25,2.8);
    if samples.windows(2).any(|w|w[1].time-w[0].time>max_gap){return None}
    if step<0.6&&(samples.first()?.time-source_in>0.45||source_in+duration-samples.last()?.time>0.55){return None}
    let last_frame=((duration*fps as f64).round()as u32).saturating_sub(1);
    let mut prior=(0.5,0.5);let mut points=Vec::new();
    for (i,s) in samples.iter().enumerate(){
        let center=center_for_box(s.rect,source,target,prior)?;
        if i>0{
            let dt=s.time-samples[i-1].time;
            if ((center.0-prior.0).powi(2)+(center.1-prior.1).powi(2)).sqrt()>0.42*dt+0.025{return None}
        }
        let frame=(((s.time-source_in).max(0.)*fps as f64).round()as u32).min(last_frame);
        if points.last().is_some_and(|last:&(u32,f64,f64)|last.0==frame){continue}
        points.push((frame.min(last_frame),center.0,center.1));prior=center;
    }
    if points.len()<2||points.len()>40{return None}
    let first=*points.first()?;let last=*points.last()?;
    if first.0>0{points.insert(0,(0,first.1,first.2))}
    if last.0<last_frame{points.push((last_frame,last.1,last.2))}
    // A crop path needs measurable visibility gain over the static center.
    let (w,h)=((target/source).min(1.),(source/target).min(1.));
    let rect=|x:f64,y:f64|Box2{l:x-w/2.,t:y-h/2.,r:x+w/2.,b:y+h/2.};
    let mut old=0.;let mut new=0.;let mut good=0usize;let mut old_center=0.;let mut new_center=0.;
    for s in &samples{
        let frame=((s.time-source_in).max(0.)*fps as f64).round()as u32;
        let a=points.iter().rev().find(|p|p.0<=frame).unwrap_or(&points[0]);
        let b=points.iter().find(|p|p.0>=frame).unwrap_or(points.last()?);
        let f=if b.0>a.0{(frame-a.0)as f64/(b.0-a.0)as f64}else{0.};
        let (x,y)=(a.1+(b.1-a.1)*f,a.2+(b.2-a.2)*f);
        let v=s.rect.visible_in(rect(x,y));
        let (sx,sy)=s.rect.center();
        old_center+=((sx-0.5).abs()/w+(sy-0.5).abs()/h)*0.5;
        new_center+=((sx-x).abs()/w+(sy-y).abs()/h)*0.5;
        old+=s.rect.visible_in(rect(0.5,0.5));new+=v;good+=usize::from(v>=0.90);
    }
    let n=samples.len()as f64;
    let gain=(new-old)/n;
    let centered=(old_center-new_center)/n;
    if (gain<0.10&&centered<0.12)||gain < -0.02||good*5<samples.len()*4{return None}
    Some(points)
}
#[cfg(test)]mod tests{
 use super::*;use crate::detection::{FrameObservation,ObservationBox};
 fn obs()->Observations{
  Observations{model:"test".into(),sample_count:4,display_width:1920,display_height:1080,frames:(0..4).map(|i|FrameObservation{time:i as f64*0.5,boxes:vec![ObservationBox{class_id:0,label:"person".into(),score:0.75,x1:0.64+i as f64*0.025,y1:0.25,x2:0.74+i as f64*0.025,y2:0.65}]}).collect()}
 }
 fn dense_fixture(xs:&[Option<f64>])->Observations{
   Observations{model:"test".into(),sample_count:xs.len()as u32,display_width:1920,display_height:1080,frames:xs.iter().enumerate().map(|(i,x)|FrameObservation{time:i as f64*0.2,boxes:x.map_or_else(Vec::new,|x|vec![ObservationBox{class_id:0,label:"person".into(),score:0.8,x1:x-0.04,y1:0.30,x2:x+0.04,y2:0.55}])}).collect()}
 }
 #[test]fn dense_center_is_verified_static_not_missing(){
   let o=dense_fixture(&[Some(0.5);10]);let v=verify_shot(&o,9./16.,0.,2.,30,true).unwrap();
   assert_eq!(v.crop,VerifiedCrop::Static{x:0.5,y:0.5});assert_eq!((v.total,v.tracked,v.visible),(10,10,10));
   let o=dense_fixture(&[Some(0.75);10]);let v=verify_shot(&o,9./16.,0.,2.,30,true).unwrap();
   assert!(matches!(v.crop,VerifiedCrop::Static{x,y:_} if (x-0.75).abs()<1e-9));
 }
 #[test]fn dense_continuous_motion_has_real_dynamic_crop_or_static_rejection(){
   let xs=(0..10).map(|i|Some(0.25+i as f64*0.05)).collect::<Vec<_>>();let o=dense_fixture(&xs);
   assert!(verify_shot(&o,9./16.,0.,2.,30,false).is_none());
   let v=verify_shot(&o,9./16.,0.,2.,30,true).unwrap();
   let VerifiedCrop::Dynamic{points}=v.crop else{panic!("static cannot retain this trajectory");};
   assert_eq!(points.first().unwrap().0,0);assert_eq!(points.last().unwrap().0,59);
   assert!(v.visible>=8&&v.minimum>=0.70);
 }
 #[test]fn dense_missing_or_alternating_boxes_are_not_one_subject_track(){
   let mut xs=vec![Some(0.5);10];xs[3]=None;xs[4]=None;xs[5]=None;
   assert!(verify_shot(&dense_fixture(&xs),9./16.,0.,2.,30,true).is_none());
   let xs=(0..10).map(|i|Some(if i%2==0{0.18}else{0.82})).collect::<Vec<_>>();
   assert!(verify_shot(&dense_fixture(&xs),9./16.,0.,2.,30,true).is_none());
   let o=dense_fixture(&[Some(0.5);5]);assert!(verify_shot(&o,9./16.,0.,2.,30,true).is_none());
 }
 #[test]fn tracks_visible_subject_and_rejects_missing(){
   let o=obs();let p=crop_path(&o,9./16.,0.,2.,30).unwrap();assert_eq!(p.first().unwrap().0,0);assert_eq!(p.last().unwrap().0,59);
   assert!(p[0].1>0.58&&p.last().unwrap().1>p[0].1);assert!(support_grid(&o,9./16.,2.,4).iter().all(|x|*x>0.));
   let mut o=o;o.frames[1].boxes.clear();o.frames[2].boxes.clear();assert!(crop_path(&o,9./16.,0.,2.,30).is_none());
 }
}
