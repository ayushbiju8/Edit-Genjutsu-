//! Crop-aware interpretation of bounded detector hypotheses. No identities,
//! confirmed actions, or extrapolation through unsupported source regions.
use crate::detection::{Box2,ObservationBox,Observations};

#[derive(Clone,Copy,Debug,PartialEq)]
pub struct FocalSample{pub time:f64,pub rect:Box2,pub confidence:f64,pub score:f64,pub companion:Option<(Box2,f64)>}
#[derive(Clone,Debug)]
struct Track{samples:Vec<FocalSample>}
// Geometry-supported person/board proximity is a positive hint, not
// evidence of identity, sport participation, or a complete board detection.
fn foot_companion(p:&ObservationBox,b:&ObservationBox,aspect:f64)->Option<f64>{
    if p.class_id!=0||p.score<0.42||!matches!(b.class_id,37|1)||b.score<0.38||!aspect.is_finite()||aspect<=0.{return None}
    let p0=p.rect();let q=b.rect();let w=p0.w();let h=p0.h();let bw=q.w();let bh=q.h();
    if w<=0.||h<=0.||bw<=0.||bh<=0.{return None}
    let horizontal=(p0.r.min(q.r)-p0.l.max(q.l)).max(0.)/w.min(bw);
    let foot=(q.center().1-p0.b)/h;
    if b.class_id==37{
        if bw*aspect/bh<1.25||horizontal<0.25||!(-0.25..=0.30).contains(&foot)||bh>h*0.7||bw>w*4.{return None;}
        return Some(p.score.min(b.score)*(0.6+0.4*horizontal)*(1.-0.5*foot.abs()))
    }else{
        // A bike can be tall and foreshortened, but plausibly belongs
        // under/around the lower rider. Reject distant and carried objects.
        let relative=(q.center().1-p0.t)/h;
        if horizontal<0.25||!(0.48..=1.60).contains(&relative)||q.b<p0.b-0.25*h||q.t>p0.b+0.32*h
            ||!(0.30..=2.).contains(&(bh/h))||!(0.65..=4.5).contains(&(bw/w))||!(0.45..=5.5).contains(&(bw*aspect/bh)){return None;}
    }
    Some(p.score.min(b.score)*(0.6+0.4*horizontal)*(1.-0.25*((q.center().1-p0.t)/h-0.85).abs().min(1.)))
}
fn paired_board(person:&ObservationBox,boxes:&[ObservationBox],aspect:f64)->Option<(Box2,f64)>{
    boxes.iter().filter_map(|b|{
        let score=foot_companion(person,b,aspect)?;
        if boxes.iter().filter(|p|foot_companion(p,b,aspect).is_some()).count()!=1{return None;}
        Some((b.rect(),score))
    }).max_by(|a,b|a.1.total_cmp(&b.1))
}
pub fn companion_observations(o:&Observations)->usize{
    o.frames.iter().filter(|f|f.boxes.iter().any(|p|paired_board(p,&f.boxes,o.aspect()).is_some())).count()
}
pub fn companion_grid(o:&Observations,duration:f64,n:usize)->Vec<f64>{
    let scores=o.frames.iter().map(|f|f.boxes.iter().filter_map(|p|paired_board(p,&f.boxes,o.aspect()).map(|(_,s)|s)).fold(0.,f64::max)).collect::<Vec<_>>();
    let step=median_interval(o);
    (0..n).map(|i|{
        let t=(i as f64+0.5)*duration/n as f64;
        o.frames.iter().enumerate().min_by(|(_,a),(_,b)|(a.time-t).abs().total_cmp(&(b.time-t).abs()))
            .filter(|(_,f)|(f.time-t).abs()<=step.min(2.)*0.5)
            .map_or(0.,|(j,_)|(scores[j]/0.5).clamp(0.,1.))
    }).collect()
}
fn viable(b:&ObservationBox,source_aspect:f64,target_aspect:f64)->Option<f64>{
    let p=b.rect();let area=p.w()*p.h();
    if b.class_id==37||b.score<0.42||p.h()<0.04||p.w()<0.008{return None}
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
        let mut candidates=f.boxes.iter().filter(|b|o.primary.is_none_or(|class|b.class_id==class.id())).filter_map(|b|viable(b,source,target_aspect).map(|s|(b,s))).collect::<Vec<_>>();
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
            let companion=paired_board(b,&f.boxes,source);
            let s=FocalSample{time:f.time,rect:p,confidence:b.score,score:(score+0.10*companion.map_or(0.,|(_,s)|s)).min(1.),companion};
            if let Some(i)=best{tracks[i].samples.push(s);used[i]=true;}
            else{tracks.push(Track{samples:vec![s]});used.push(true);}
        }
    }
    tracks
}
/// Full-source editorial visibility evidence for a container that will
/// NEVER crop. Distinct people may be present in different samples; no
/// identity, coherent trajectory, anatomy, or recognized activity is
/// asserted. Repeated paired equipment geometry and exact sample times
/// prevent isolated detections from justifying a source interval.
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct ContainedEquipmentEvidence{pub total:usize,pub people:usize,pub pairs:usize,pub readability:f64}
pub fn contained_equipment_evidence(o:&Observations,start:f64,duration:f64,closing:bool)->Option<ContainedEquipmentEvidence>{
    let source=o.aspect();let end=start+duration;
    if o.primary!=Some(crate::detection::SubjectClass::Person)||!source.is_finite()||source<=0.||!start.is_finite()||start<0.||!duration.is_finite()||!(1.0..=7.0).contains(&duration){return None}
    let frames=o.frames.iter().filter(|f|f.time>=start-1e-6&&f.time<end).collect::<Vec<_>>();let total=frames.len();
    if total<((duration*3.).ceil()as usize).max(8)||frames.first()?.time-start>0.35||end-frames.last()?.time>0.4||frames.windows(2).any(|w|w[1].time<=w[0].time||w[1].time-w[0].time>0.5){return None}
    let first_time=frames.first()?.time;let last_time=frames.last()?.time;
    let mut gaps=frames.windows(2).map(|w|w[1].time-w[0].time).collect::<Vec<_>>();gaps.sort_by(f64::total_cmp);
    if gaps[gaps.len()/2]>0.333334{return None}
    let mut people=0usize;let mut pairs=0usize;let mut per_third=[0usize;3];let mut person_third=[0usize;3];let mut pair_third=[0usize;3];let mut heights=Vec::new();let mut paired_heights=Vec::new();let mut endpoints=[Vec::new(),Vec::new(),Vec::new()];let mut observed_times=Vec::new();
    for f in frames{
        let third=(((f.time-start)/duration*3.).floor()as usize).min(2);per_third[third]+=1;
        let mut candidates=f.boxes.iter().filter(|b|b.class_id==0).filter_map(|b|viable(b,source,source).map(|v|(b,v))).collect::<Vec<_>>();
        candidates.sort_by(|a,b|b.1.total_cmp(&a.1));
        let paired=candidates.iter().filter_map(|(p,score)|paired_board(p,&f.boxes,source).map(|(_,c)|(*p,*score+c*0.20))).max_by(|a,b|a.1.total_cmp(&b.1));
        if let Some((person,_))=paired{pairs+=1;pair_third[third]+=1;paired_heights.push(person.rect().h());}
        if let Some((p,_))=paired.or_else(||candidates.first().copied()){
            people+=1;person_third[third]+=1;observed_times.push(f.time);
            heights.push(p.rect().h());endpoints[third].push(p.rect().h());
        }
    }
    if people*10<total*9||pairs<4||pairs*5<total*2||pair_third.iter().filter(|p|**p>0).count()<2||closing&&pair_third[2]==0
        ||per_third.iter().zip(person_third).any(|(n,p)|*n==0||p*4<*n*3)
        ||(*observed_times.first()?-first_time).abs()>1e-6||(*observed_times.last()?-last_time).abs()>1e-6||observed_times.first()? -start>0.35||end-observed_times.last()?>0.40||observed_times.windows(2).any(|p|p[1]-p[0]>0.50){return None}
    let median=|a:&mut Vec<f64>|{a.sort_by(f64::total_cmp);a[a.len()/2]};
    let height=median(&mut heights).min(median(&mut paired_heights));let opening=median(&mut endpoints[0]);let closing_h=median(&mut endpoints[2]);
    if height<0.08||opening<0.055||closing_h<0.055{return None}
    let coverage=people as f64/total as f64;let equipment=pairs as f64/total as f64;
    let end_height=if closing{closing_h}else{opening.min(closing_h)};
    let score=0.92*(0.50*coverage+0.20*(height/0.25).clamp(0.,1.)+0.15*(end_height/0.25).clamp(0.,1.)+0.15*equipment);
    Some(ContainedEquipmentEvidence{total,people,pairs,readability:score})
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
fn picture_geometry(source:f64,target:f64,active:Option<&crate::effects::ActivePicture>)->(f64,f64,f64,f64){
    let (top,bottom)=active.map_or((0.,1.),|a|(a.top,a.bottom));
    let ar=source/(bottom-top);
    ((target/ar).min(1.),(bottom-top)*(ar/target).min(1.),top,bottom)
}
fn center_for_box(p:Box2,source:f64,target:f64,prior:(f64,f64))->Option<(f64,f64)>{center_for_box_in(p,source,target,prior,None)}
fn center_for_box_in(p:Box2,source:f64,target:f64,prior:(f64,f64),active:Option<&crate::effects::ActivePicture>)->Option<(f64,f64)>{
    let (w,h,top,bottom)=picture_geometry(source,target,active);
    let axis=|l:f64,r:f64,size:f64,old:f64,begin:f64,end:f64|->Option<f64>{
        let lower=begin+size*0.5;let upper=(end-size*0.5).max(lower);
        let lo=(r+0.04*size-size*0.5).max(lower);let hi=(l-0.04*size+size*0.5).min(upper);
        if lo<=hi{let subject=(l+r)*0.5;let desired=if (subject-old).abs()<size*0.10{old}else{0.82*subject+0.18*old};Some(desired.clamp(lo,hi))}
        else{let x=((l+r)*0.5).clamp(lower,upper);let visible=(r.min(x+size*0.5)-l.max(x-size*0.5)).max(0.)/(r-l).max(1e-9);(visible>=0.90).then_some(x)}
    };Some((axis(p.l,p.r,w,prior.0,0.,1.)?,axis(p.t,p.b,h,prior.1,top,bottom)?))
}
#[derive(Clone,Debug,PartialEq)]
pub enum VerifiedCrop{Static{x:f64,y:f64},Dynamic{points:Vec<(u32,f64,f64)>}}
#[derive(Clone,Debug,PartialEq)]
pub struct VerifiedShot{pub crop:VerifiedCrop,pub total:usize,pub tracked:usize,pub visible:usize,pub minimum:f64,pub mean_score:f64,pub companion_visible:usize,pub median_height:f64,pub opening_height:f64,pub closing_height:f64,pub probe_times:[f64;3],pub samples:Vec<FocalSample>,pub active_picture:Option<crate::effects::ActivePicture>}
impl VerifiedShot{
    /// Readability evidence, not a claim of activity. A continuous scale
    /// reveal can be editorially strong even when the closing box is small.
    pub fn scale_reveal(&self)->bool{
        self.opening_height>=0.12&&self.median_height>=0.08&&self.closing_height>=0.055&&self.closing_height<=self.opening_height*0.75
    }
    pub fn readable_payoff(&self)->bool{
        (self.median_height>=0.12&&self.closing_height>=0.075)||self.scale_reveal()
    }
    /// Exact source-space aperture at the observed original timestamp.
    /// Used for a conservative source-text veto; an out-of-core sample
    /// cannot corroborate or reject a different interval.
    pub fn aperture_at_time(&self,source_aspect:f64,target_aspect:f64,source_in:f64,duration:f64,fps:u32,time:f64)->Option<Box2>{
        if !source_aspect.is_finite()||!target_aspect.is_finite()||source_aspect<=0.||target_aspect<=0.||!source_in.is_finite()||source_in<0.||!duration.is_finite()||duration<0.5||fps==0||!time.is_finite()||time<source_in||time>=source_in+duration{return None}
        if let Some(a)=&self.active_picture{a.validate().ok()?;}
        let last_frame=((duration*fps as f64).round()as u32).saturating_sub(1);
        let frame=(((time-source_in)*fps as f64).round()as u32).min(last_frame);
        let (x,y)=match &self.crop{VerifiedCrop::Static{x,y}=>(*x,*y),VerifiedCrop::Dynamic{points}=>at_frame(points,frame)?};
        if !x.is_finite()||!y.is_finite()||!(0.0..=1.0).contains(&x)||!(0.0..=1.0).contains(&y){return None}
        let r=aperture_in(source_aspect,target_aspect,x,y,self.active_picture.as_ref());
        (r.l.is_finite()&&r.t.is_finite()&&r.r.is_finite()&&r.b.is_finite()&&r.w()>0.&&r.h()>0.).then_some(r)
    }
    pub fn crop_probes(&self,source_aspect:f64,target_aspect:f64,source_in:f64,duration:f64,fps:u32,id_start:u16)->Option<Vec<crate::semantic::CropProbe>>{
        if !source_aspect.is_finite()||!target_aspect.is_finite()||source_aspect<=0.||target_aspect<=0.||!duration.is_finite()||duration<0.5||fps==0{return None}
        if let Some(a)=&self.active_picture{a.validate().ok()?;}
        let mut probes=Vec::new();
        for (i,&time) in self.probe_times.iter().enumerate(){
            // Leave margin for decoded timestamp correlation. A sample
            // borrowed from a neighboring cut cannot corroborate this core.
            if !time.is_finite()||time<source_in+0.125||time>source_in+duration-0.125{return None}
            let r=self.aperture_at_time(source_aspect,target_aspect,source_in,duration,fps,time)?;
            probes.push(crate::semantic::CropProbe{id:id_start.checked_add(i as u16)?,time,rect:[r.l,r.t,r.r,r.b].map(|v|v.clamp(0.,1.))});
        }
        Some(probes)
    }
    pub fn payoff_score(&self)->f64{
        let height=(self.median_height/0.30).clamp(0.,1.);
        let tail=(self.closing_height/0.22).clamp(0.,1.);
        0.45*height+0.20*tail+0.25*self.visible as f64/self.total.max(1)as f64+0.10*(self.companion_visible as f64/3.).clamp(0.,1.)
    }
}
fn aperture(source:f64,target:f64,x:f64,y:f64)->Box2{aperture_in(source,target,x,y,None)}
fn aperture_in(source:f64,target:f64,x:f64,y:f64,active:Option<&crate::effects::ActivePicture>)->Box2{
    let(w,h,top,bottom)=picture_geometry(source,target,active);let l=(x-w/2.).clamp(0.,(1.-w).max(0.));let t=(y-h/2.).clamp(top,(bottom-h).max(top));Box2{l,t,r:l+w,b:t+h}
}
fn at_frame(points:&[(u32,f64,f64)],frame:u32)->Option<(f64,f64)>{
    let a=points.iter().rev().find(|p|p.0<=frame).or(points.first())?;
    let b=points.iter().find(|p|p.0>=frame).or(points.last())?;
    let f=if b.0>a.0{(frame-a.0)as f64/(b.0-a.0)as f64}else{0.};
    Some((a.1+(b.1-a.1)*f,a.2+(b.2-a.2)*f))
}
/// Narrow an existing measured aperture only if the same observed track
/// retains its sampled coverage. No new track association or inferred samples.
pub fn reframe_verified_active(base:&VerifiedShot,active:&crate::effects::ActivePicture,source:f64,target:f64,source_in:f64,duration:f64,fps:u32)->Option<VerifiedShot>{
    active.validate().ok()?;
    if base.active_picture.is_some()||!source.is_finite()||source<=0.||!target.is_finite()||target<=0.||!source_in.is_finite()||source_in<0.||!duration.is_finite()||duration<0.5||!matches!(fps,24|25|30){return None}
    let s=&base.samples;let n=s.len();let total=base.total;
    if n!=base.tracked||n<4||n>total||total>256||n*5<total*4||!base.minimum.is_finite()||base.minimum<0.70{return None}
    if s.iter().any(|v|!v.time.is_finite()||v.time<source_in-1e-6||v.time>=source_in+duration)||s[0].time-source_in>0.40||source_in+duration-s[n-1].time>0.45||s.windows(2).any(|q|q[1].time<=q[0].time||q[1].time-q[0].time>0.50){return None}
    let last=((duration*fps as f64).round()as u32).saturating_sub(1);
    let frame_at=|t:f64|(((t-source_in).max(0.)*fps as f64).round()as u32).min(last);
    let center=|crop:&VerifiedCrop,f:u32|match crop{VerifiedCrop::Static{x,y}=>Some((*x,*y)),VerifiedCrop::Dynamic{points}=>at_frame(points,f)};
    let median=|mut values:Vec<f64>|{values.sort_by(f64::total_cmp);values[values.len()/2]};
    let old_apertures=s.iter().map(|v|{let(x,y)=center(&base.crop,frame_at(v.time))?;Some(aperture(source,target,x,y))}).collect::<Option<Vec<_>>>()?;
    let assess=|crop:VerifiedCrop|->Option<VerifiedShot>{
        let mut good=0usize;let mut minimum=1_f64;let mut companion_visible=0usize;let mut heights=Vec::with_capacity(n);
        for (v,old_rect) in s.iter().zip(&old_apertures){
            let(x,y)=center(&crop,frame_at(v.time))?;let r=aperture_in(source,target,x,y,Some(active));
            let before=v.rect.visible_in(*old_rect);let after=v.rect.visible_in(r);
            if before>=0.90&&after+1e-9<0.90{return None}
            if let Some((companion,_))=v.companion{
                let old_comp=companion.visible_in(*old_rect);let new_comp=companion.visible_in(r);
                if old_comp>=0.70&&new_comp+1e-9<0.70{return None}
                if after>=0.90&&new_comp>=0.70{companion_visible+=1;}
            }
            let height=((v.rect.b.min(r.b)-v.rect.t.max(r.t)).max(0.)/r.h().max(1e-9)).clamp(0.,1.);
            heights.push(height);minimum=minimum.min(after);good+=usize::from(after>=0.90&&height>=0.055);
        }
        if good<base.visible||good*5<total*4||minimum<0.70||minimum+0.01+1e-9<base.minimum||companion_visible<base.companion_visible{return None}
        let third=(n/3).max(1);let mut out=base.clone();out.crop=crop;out.active_picture=Some(active.clone());out.visible=good;out.minimum=minimum;out.companion_visible=companion_visible;out.median_height=median(heights.clone());out.opening_height=median(heights[..third].to_vec());out.closing_height=median(heights[n-third..].to_vec());Some(out)
    };
    if let Some(v)=assess(base.crop.clone()){return Some(v)}
    let intended=s.iter().zip(&old_apertures).map(|(v,r)|{
        if let Some((other,_))=v.companion.filter(|(b,_)|b.visible_in(*r)>=0.70){Box2{l:v.rect.l.min(other.l),t:v.rect.t.min(other.t),r:v.rect.r.max(other.r),b:v.rect.b.max(other.b)}}else{v.rect}
    }).collect::<Vec<_>>();
    for desired in [s.iter().map(|v|v.rect).collect::<Vec<_>>(),intended.clone()]{
        let x=median(desired.iter().map(|r|r.center().0).collect());let y=median(desired.iter().map(|r|r.center().1).collect());if let Some(v)=assess(VerifiedCrop::Static{x,y}){return Some(v)}
    }
    for desired in [intended,s.iter().map(|v|v.rect).collect::<Vec<_>>()]{
        let mut points=Vec::<(u32,f64,f64)>::new();let mut prior=desired[0].center();let mut valid=true;
        for(i,(v,b))in s.iter().zip(&desired).enumerate(){
            let Some(c)=center_for_box_in(*b,source,target,prior,Some(active))else{valid=false;break;};
            if i>0&&((c.0-prior.0).powi(2)+(c.1-prior.1).powi(2)).sqrt()>0.42*(v.time-s[i-1].time)+0.025{valid=false;break;}
            let f=frame_at(v.time);if points.last().is_none_or(|q|q.0!=f){points.push((f,c.0,c.1));}prior=c;
        }
        if valid&&points.len()>=2&&points.len()<=38{let first=points[0];let tail=*points.last()?;if first.0>0{points.insert(0,(0,first.1,first.2));}if tail.0<last{points.push((last,tail.1,tail.2));}if let Some(v)=assess(VerifiedCrop::Dynamic{points}){return Some(v)}}
    }
    None
}
/// First-second readable coverage from one measured, selected track, with
/// missing detector samples counted as failures. Not an action label.
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct HookEvidence{pub total:usize,pub readable:usize,pub first_readable:bool,pub mean_height:f64,pub paired_visible:usize}
impl HookEvidence{
    pub fn readable(self)->bool{self.first_readable&&self.total>=4&&self.readable*5>=self.total*4}
    pub fn score(self)->f64{
        if self.total==0{return 0.}
        0.55*self.readable as f64/self.total as f64+0.45*(self.mean_height/0.20).clamp(0.,1.)+0.08*self.paired_visible as f64/self.total as f64
    }
}
pub fn first_second_hook(v:&VerifiedShot,o:&Observations,target:f64,source_in:f64,duration:f64,fps:u32)->Option<HookEvidence>{
    if !source_in.is_finite()||source_in<0.||!duration.is_finite()||duration<0.85||!target.is_finite()||target<=0.||fps==0{return None}
    let source=o.aspect();if !source.is_finite()||source<=0.{return None}
    if let Some(active)=&v.active_picture{active.validate().ok()?;}
    let end=source_in+duration.min(1.);
    let frames=o.frames.iter().filter(|f|f.time>=source_in-1e-6&&f.time<end).collect::<Vec<_>>();
    let total=frames.len();
    if total<4||frames[0].time-source_in>0.25||end-frames[total-1].time>0.35||frames.windows(2).any(|q|q[1].time-q[0].time>0.36){return None}
    let mut readable=0usize;let mut first_readable=false;let mut sum_height=0.;let mut paired_visible=0usize;
    let last=((duration*fps as f64).round()as u32).saturating_sub(1);
    for (i,f) in frames.iter().enumerate(){
        let Some(sample)=v.samples.iter().find(|s|(s.time-f.time).abs()<=1e-6)else{continue};
        let frame=(((f.time-source_in).max(0.)*fps as f64).round()as u32).min(last);
        let (x,y)=match &v.crop{VerifiedCrop::Static{x,y}=>(*x,*y),VerifiedCrop::Dynamic{points}=>at_frame(points,frame)?};
        let r=aperture_in(source,target,x,y,v.active_picture.as_ref());
        let coverage=sample.rect.visible_in(r);
        let height=((sample.rect.b.min(r.b)-sample.rect.t.max(r.t)).max(0.)/r.h().max(1e-9)).clamp(0.,1.);
        // Credit size only when the focal body is substantially on screen.
        if coverage>=0.90{sum_height+=height;}
        let good=coverage>=0.90&&height>=0.12;
        if good{readable+=1;if i==0{first_readable=true;}if sample.companion.is_some_and(|(b,_)|b.visible_in(r)>=0.70){paired_visible+=1;}}
    }
    Some(HookEvidence{total,readable,first_readable,mean_height:sum_height/total as f64,paired_visible})
}
/// One contiguous spatial track, never best-person-per-frame. Missing
/// observations count against acceptance. This is sampled box visibility,
/// not action recognition, identity or proof of visibility between samples.
pub fn verify_shot(o:&Observations,target:f64,source_in:f64,duration:f64,fps:u32,allow_dynamic:bool)->Option<VerifiedShot>{
    let source=o.aspect();
    if !source.is_finite()||source<=0.||!target.is_finite()||target<=0.||!source_in.is_finite()||source_in<0.||!duration.is_finite()||duration<0.5||fps==0{return None}
    let local_frames=o.frames.iter().filter(|f|f.time>=source_in-1e-6&&f.time<source_in+duration).cloned().collect::<Vec<_>>();
    let total=local_frames.len();if total<4{return None}
    let local=Observations{model:o.model.clone(),sample_count:total as u32,display_width:o.display_width,display_height:o.display_height,frames:local_frames,primary:o.primary};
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
        let median=|mut values:Vec<f64>|{values.sort_by(f64::total_cmp);values[values.len()/2]};
        let heights=s.iter().map(|v|v.rect.h()/h).collect::<Vec<_>>();
        let third=(n/3).max(1);
        let median_height=median(heights.clone());
        let opening_height=median(heights[..third].to_vec());
        let closing_height=median(heights[n-third..].to_vec());
        let probe_times=[0.15,0.50,0.85].map(|f|s[((n-1)as f64*f).round()as usize].time);
        let assess=|crop:VerifiedCrop|->Option<VerifiedShot>{
            let mut good=0usize;let mut minimum=1_f64;let mut companion_visible=0usize;
            for v in s{
                let frame=(((v.time-source_in).max(0.)*fps as f64).round()as u32).min(last_frame);
                let (x,y)=match &crop{VerifiedCrop::Static{x,y}=>(*x,*y),VerifiedCrop::Dynamic{points}=>at_frame(points,frame)?};
                let crop=aperture(source,target,x,y);let visible=v.rect.visible_in(crop);
                if visible>=0.90&&v.companion.is_some_and(|(b,_)|b.visible_in(crop)>=0.70){companion_visible+=1;}
                minimum=minimum.min(visible);good+=usize::from(visible>=0.90&&v.rect.h()/h>=0.055);
            }
            if good*5<total*4||minimum<0.70{return None}
            Some(VerifiedShot{crop,total,tracked:n,visible:good,minimum,mean_score:score,companion_visible,median_height,opening_height,closing_height,probe_times,samples:s.to_vec(),active_picture:None})
        };
        let med=|mut a:Vec<f64>|{a.sort_by(f64::total_cmp);a[a.len()/2]};
        let center=VerifiedCrop::Static{x:0.5,y:0.5};
        let shifted=VerifiedCrop::Static{x:med(s.iter().map(|v|v.rect.center().0).collect()),y:med(s.iter().map(|v|v.rect.center().1).collect())};
        let mut chosen=assess(center).or_else(||assess(shifted));
        if allow_dynamic{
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
                if let Some(dynamic)=assess(VerifiedCrop::Dynamic{points}){
                    let centered=|c:&VerifiedCrop|->f64{
                        let w=(target/source).min(1.);
                        let h=(source/target).min(1.);
                        s.iter().map(|v|{
                            let frame=(((v.time-source_in).max(0.)*fps as f64).round()as u32).min(last_frame);
                            let (x,y)=match c{VerifiedCrop::Static{x,y}=>(*x,*y),VerifiedCrop::Dynamic{points}=>at_frame(points,frame).unwrap_or((0.5,0.5))};
                            let (cx,cy)=aperture(source,target,x,y).center();let (sx,sy)=v.rect.center();
                            ((cx-sx).abs()/w+(cy-sy).abs()/h)*0.5
                        }).sum::<f64>()/s.len()as f64
                    };
                    if chosen.as_ref().is_none_or(|old|dynamic.visible>=old.visible&&centered(&old.crop)-centered(&dynamic.crop)>=0.10){chosen=Some(dynamic);}
                }
            }
        }
        if let Some(a)=chosen{
            if best.as_ref().is_none_or(|b|a.visible>b.visible||(a.visible==b.visible&&((a.companion_visible>=2&&a.companion_visible>b.companion_visible)||(a.companion_visible.max(b.companion_visible)<2||a.companion_visible==b.companion_visible)&&a.mean_score>b.mean_score))){best=Some(a);}
        }
    }
    best
}
/// A bounded intermediate foreground plate selected only from a complete
/// sampled Person trajectory and positive observed equipment geometry.
/// No assertion is made about an unseen companion or between-frame motion.
/// Independent person-only foreground proof for explicitly shorter-quality
/// reference edits. Equipment-specific crop proof remains unchanged.
#[derive(Clone,Debug,PartialEq)]
pub struct PersonPanelProof{pub source_in_frames:u32,pub frames:u32,pub fps:u32,pub source_aspect:f64,pub verified:VerifiedShot,pub dominant_samples:usize,pub on_screen_height:f64,pub contain_height:f64}
/// Detect a clearly dominant sampled person trajectory rather than merely
/// the largest instantaneous box. There is still no identity/action claim.
pub fn dominant_person_track(o:&Observations,v:&VerifiedShot,source_in:f64,duration:f64,target:f64)->Option<usize>{
    if o.primary!=Some(crate::detection::SubjectClass::Person)||!crate::scoped_fit::complete_track(v,false)||v.samples.iter().any(|s|s.companion.is_some())||v.samples.len()<6||!target.is_finite()||target<=0.{return None}
    let frames=o.frames.iter().filter(|f|f.time>=source_in-1e-6&&f.time<source_in+duration).cloned().collect::<Vec<_>>();
    if frames.len()!=v.total||v.samples.iter().zip(&frames).any(|(s,f)|(s.time-f.time).abs()>1e-6){return None}
    let local=Observations{model:o.model.clone(),sample_count:frames.len()as u32,display_width:o.display_width,display_height:o.display_height,frames,primary:o.primary};
    let median=|mut x:Vec<f64>|{x.sort_by(f64::total_cmp);x[x.len()/2]};
    let height=median(v.samples.iter().map(|s|s.rect.h()).collect());
    let conf=median(v.samples.iter().map(|s|s.confidence).collect());
    if height<0.18||conf<0.65{return None}
    // A persistent, comparably readable rival is an ambiguity veto even
    // if our chosen track has a marginally higher detection score.
    for t in associate_tracks(&local,target,true){
        if t.samples.len()*5<v.total*4{continue}
        let overlap=t.samples.iter().filter(|s|v.samples.iter().any(|a|(a.time-s.time).abs()<1e-6&&a.rect.iou(s.rect)>=0.60)).count();
        if overlap*5>=t.samples.len()*4{continue}
        let other_h=median(t.samples.iter().map(|s|s.rect.h()).collect());
        let other_conf=median(t.samples.iter().map(|s|s.confidence).collect());
        if other_h>=height*0.80&&other_conf+0.12>=conf{return None}
    }
    let dominant=v.samples.iter().zip(&local.frames).filter(|(s,f)|{
        let other=f.boxes.iter().filter(|b|b.class_id==0&&b.score>=0.42&&b.rect().iou(s.rect)<0.60).map(|b|b.rect().h()).fold(0.,f64::max);
        other<=s.rect.h()*0.88
    }).count();
    if dominant*5<v.total*4{return None}
    let span=|xs:Vec<f64>|xs.iter().copied().fold(f64::NEG_INFINITY,f64::max)-xs.iter().copied().fold(f64::INFINITY,f64::min);
    let movement=span(v.samples.iter().map(|s|s.rect.center().0).collect()).hypot(span(v.samples.iter().map(|s|s.rect.center().1).collect()));
    let scale=span(v.samples.iter().map(|s|s.rect.h()).collect());
    if movement<0.06&&scale<0.08{return None}
    Some(dominant)
}
pub fn verify_person_panel(o:&Observations,source_in_frames:u32,frames:u32,fps:u32)->Option<PersonPanelProof>{
    if fps==0||frames<fps*3/2||frames>fps*4||o.aspect()<1.10{return None}
    let lo=source_in_frames as f64/fps as f64;let d=frames as f64/fps as f64;
    let v=verify_shot(o,0.8,lo,d,fps,true)?;
    if !crate::scoped_fit::complete_track(&v,false)||v.minimum+1e-9<0.95{return None}
    let dominant=dominant_person_track(o,&v,lo,d,0.8)?;
    let mut heights=v.samples.iter().map(|s|s.rect.h()).collect::<Vec<_>>();heights.sort_by(f64::total_cmp);
    let contain=heights[heights.len()/2]*(9./16./o.aspect()).min(1.);
    let on=v.median_height*(9./16./0.8);
    if !contain.is_finite()||!on.is_finite()||on<0.18||on<contain*1.25||on-contain<0.025||v.closing_height*(9./16./0.8)<0.12{return None}
    Some(PersonPanelProof{source_in_frames,frames,fps,source_aspect:o.aspect(),verified:v,dominant_samples:dominant,on_screen_height:on,contain_height:contain})
}
#[derive(Clone,Debug,PartialEq)]
pub struct IntermediateCrop{pub aspect:f64,pub source_aspect:f64,pub source_in_frames:u32,pub frames:u32,pub fps:u32,pub verified:VerifiedShot,pub on_screen_height:f64,pub contain_height:f64,pub observed_pairs:usize}
pub fn verify_intermediate(o:&Observations,source_in:f64,duration:f64,fps:u32)->Option<IntermediateCrop>{
    let source=o.aspect();let target=9./16.;
    if o.primary!=Some(crate::detection::SubjectClass::Person)||!source.is_finite()||source<1.05||!source_in.is_finite()||source_in<0.||!duration.is_finite()||duration<0.5||!matches!(fps,24|25|30|60){return None}
    let start=(source_in*fps as f64).round();let len=(duration*fps as f64).round();
    if ((source_in*fps as f64)-start).abs()>1e-6||((duration*fps as f64)-len).abs()>1e-6||start>u32::MAX as f64||len>u32::MAX as f64{return None}
    let last=(len as u32).checked_sub(1)?;
    if verify_shot(o,target,source_in,duration,fps,true).is_some_and(|v|v.total>=4&&v.tracked==v.total&&v.visible==v.total&&v.minimum>=0.90&&v.companion_visible==v.total&&v.samples.len()==v.total){return None}
    let frames=o.frames.iter().filter(|f|f.time>=source_in-1e-6&&f.time<source_in+duration).cloned().collect::<Vec<_>>();let total=frames.len();
    if !(4..=128).contains(&total)||frames[0].time-source_in>0.35||source_in+duration-frames[total-1].time>0.40||frames.windows(2).any(|w|w[1].time<=w[0].time||w[1].time-w[0].time>0.50){return None}
    let local=Observations{model:o.model.clone(),sample_count:total as u32,display_width:o.display_width,display_height:o.display_height,frames,primary:o.primary};
    if median_interval(&local)>0.50{return None}
    let frame_at=|t:f64|(((t-source_in).max(0.)*fps as f64).round()as u32).min(last);
    let med=|mut a:Vec<f64>|{a.sort_by(f64::total_cmp);a[a.len()/2]};
    let mut eligible=Vec::new();
    for track in associate_tracks(&local,1.,true){
        let s=&track.samples;if s.len()!=total||s.iter().zip(&local.frames).any(|(v,f)|(v.time-f.time).abs()>1e-6){continue}
        let pairs=s.iter().filter(|v|v.companion.is_some()).count();if pairs<3{continue}
        let mut run=0usize;let mut longest=0usize;let mut prev:Option<(f64,Box2)>=None;
        for v in s{if let Some((b,confidence))=v.companion{
            if !confidence.is_finite()||confidence<=0.{run=0;prev=None;continue}
            let coherent=prev.is_some_and(|(t,p)|{let dt=v.time-t;let(dx,dy)=(b.center().0-p.center().0,b.center().1-p.center().1);dt>0.&&dt<=0.50&&dx.hypot(dy)<=0.10+0.35*dt&&(0.25..=4.).contains(&(b.h()/p.h().max(1e-9)))&&(0.25..=4.).contains(&(b.w()/p.w().max(1e-9)))});
            run=if coherent{run+1}else{1};longest=longest.max(run);prev=Some((v.time,b));
        }else{run=0;prev=None;}}
        if longest<3{continue}
        let score=s.iter().map(|v|v.score).sum::<f64>()/total as f64;
        eligible.push((track,pairs,score));
    }
    eligible.sort_by(|a,b|b.1.cmp(&a.1).then_with(||b.2.total_cmp(&a.2)));
    if eligible.len()>1&&eligible[0].1<eligible[1].1+2&&eligible[0].2<eligible[1].2+0.12{return None}
    let (track,pairs,score)=eligible.into_iter().next()?;let s=&track.samples;
    let contain_height=med(s.iter().map(|v|v.rect.h()*(target/source).min(1.)).collect());
    let aim=s.iter().map(|v|if let Some((b,_))=v.companion{Box2{l:v.rect.l.min(b.l),t:v.rect.t.min(b.t),r:v.rect.r.max(b.r),b:v.rect.b.max(b.b)}}else{v.rect}).collect::<Vec<_>>();
    for aspect in [0.8,1.0]{
        let assess=|crop:VerifiedCrop|->Option<IntermediateCrop>{
            let mut heights=Vec::with_capacity(total);let mut minimum=1_f64;
            for v in s{let(x,y)=match &crop{VerifiedCrop::Static{x,y}=>(*x,*y),VerifiedCrop::Dynamic{points}=>at_frame(points,frame_at(v.time))?};let r=aperture(source,aspect,x,y);
                let coverage=v.rect.visible_in(r);if coverage+1e-9<0.95||v.companion.is_some_and(|(b,_)|b.visible_in(r)+1e-9<0.90){return None}
                minimum=minimum.min(coverage).min(1.);heights.push(((v.rect.b.min(r.b)-v.rect.t.max(r.t)).max(0.)/r.h().max(1e-9)).clamp(0.,1.));
            }
            let height=med(heights.clone());let screen=height*(target/aspect).min(1.);
            if screen<contain_height*1.25||screen-contain_height<0.025||screen<0.08{return None}
            let third=(total/3).max(1);let probe_times=[0.15,0.50,0.85].map(|q|s[((total-1)as f64*q).round()as usize].time);
            let verified=VerifiedShot{crop,total,tracked:total,visible:total,minimum,mean_score:score,companion_visible:pairs,median_height:height,opening_height:med(heights[..third].to_vec()),closing_height:med(heights[total-third..].to_vec()),probe_times,samples:s.to_vec(),active_picture:None};
            Some(IntermediateCrop{aspect,source_aspect:source,source_in_frames:start as u32,frames:len as u32,fps,verified,on_screen_height:screen,contain_height,observed_pairs:pairs})
        };
        for (x,y) in [(0.5,0.5),(med(aim.iter().map(|r|r.center().0).collect()),med(aim.iter().map(|r|r.center().1).collect()))]{if let Some(v)=assess(VerifiedCrop::Static{x,y}){return Some(v)}}
        let mut points=Vec::<(u32,f64,f64)>::new();let mut prior=aim[0].center();let mut valid=true;
        for(i,(v,b))in s.iter().zip(&aim).enumerate(){let Some(c)=center_for_box(*b,source,aspect,prior)else{valid=false;break;};if i>0&&(c.0-prior.0).hypot(c.1-prior.1)>0.42*(v.time-s[i-1].time)+0.025{valid=false;break;}let f=frame_at(v.time);if points.last().is_none_or(|p|p.0!=f){points.push((f,c.0,c.1));}prior=c;}
        if valid&&(2..=38).contains(&points.len()){let first=points[0];let tail=*points.last()?;if first.0>0{points.insert(0,(0,first.1,first.2));}if tail.0<last{points.push((last,tail.1,tail.2));}if let Some(v)=assess(VerifiedCrop::Dynamic{points}){return Some(v)}}
    }
    None
}
/// Real source-relative positions for an individual chosen original clip.
/// Tracks must have at least two confident observations inside the clip;
/// no chasing missing regions or ambiguous large jumps.
pub fn crop_path(o:&Observations,target:f64,source_in:f64,duration:f64,fps:u32)->Option<Vec<(u32,f64,f64)>>{
    let source=o.aspect();if duration<=0.||fps==0||target<=0.{return None}
    // Associate within this shot only, never across selected source cuts.
    let local_frames=o.frames.iter().filter(|f|f.time>=source_in-1e-6&&f.time<source_in+duration).cloned().collect::<Vec<_>>();
    if local_frames.len()<2{return None}
    let local=Observations{model:o.model.clone(),sample_count:local_frames.len()as u32,display_width:o.display_width,display_height:o.display_height,frames:local_frames,primary:o.primary};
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
 #[test]
 #[ignore="requires separately generated local licensed-source detector observations"]
 fn compare_actual_sports_detector_tracks(){
    let files=std::env::var("EG_SPORT_OBSERVATIONS").expect("comma-separated local observed JSON paths");
    for raw in files.split(','){
      let mut o:Observations=serde_json::from_slice(&std::fs::read(raw).unwrap()).unwrap();
      assert!(["opencv-nanodet-2022nov-fp32-v1","opencv-yolox-s-2022nov-int8-v1","opencv-yolox-s-2022nov-fp32-v1"].contains(&o.model.as_str()));
      o.primary=Some(crate::detection::SubjectClass::Person);
      for (lo,hi) in [(0.,6.3),(6.3,15.)]{
        let frames=o.frames.iter().filter(|f|f.time>=lo&&f.time<hi).cloned().collect::<Vec<_>>();
        let local=Observations{model:o.model.clone(),sample_count:frames.len()as u32,display_width:o.display_width,display_height:o.display_height,frames,primary:o.primary};
        let mut tr=associate_tracks(&local,9./16.,true);tr.sort_by_key(|t|std::cmp::Reverse(t.samples.len()));
        println!("{} {:.1}-{:.1}s samples={} longest tracks {:?}",o.model,lo,hi,local.frames.len(),tr.iter().take(5).map(|t|(t.samples.len(),t.samples.first().map(|x|(x.time,x.rect.center())),t.samples.last().map(|x|(x.time,x.rect.center())),t.samples.iter().map(|s|s.confidence).sum::<f64>()/t.samples.len().max(1)as f64)).collect::<Vec<_>>());
        for target in [9./16.,0.8,1.0]{
          let v=verify_shot(&o,target,lo,hi-lo,30,true);
          println!("verification target {target} {:?}",v.as_ref().map(|v|(v.visible,v.tracked,v.total,v.minimum,v.median_height)));
        }
        let mut found=vec![];
        for frames in [45,54,60,66,75,90,105,120,135]{
          for start in ((lo*30.).ceil()as u32..=(hi*30.).floor()as u32-frames).step_by(6){
            if let Some(v)=verify_shot(&o,9./16.,start as f64/30.,frames as f64/30.,30,true).filter(|v|crate::scoped_fit::complete_track(v,false)&&v.median_height>=0.16){let x=v.samples.iter().map(|s|s.rect.center().0).fold((1.,0.),|(a,b),x|(f64::min(a,x),f64::max(b,x)));let y=v.samples.iter().map(|s|s.rect.center().1).fold((1.,0.),|(a,b),y|(f64::min(a,y),f64::max(b,y)));found.push((start,frames,v.median_height,v.mean_score,(x.1-x.0).hypot(y.1-y.0)));}
          }
        }
        found.sort_by(|a,b|b.1.cmp(&a.1).then(b.2.total_cmp(&a.2)));println!("candidate shorter strict crops {:?}",found.iter().take(8).collect::<Vec<_>>());
        let mut panels=vec![];
        for frames in [45,54,60,66,75,90]{
          if (hi-lo)*30.<frames as f64{continue}
          for start in ((lo*30.).ceil()as u32..=(hi*30.).floor()as u32-frames).step_by(6){
            if let Some(v)=verify_shot(&o,0.8,start as f64/30.,frames as f64/30.,30,true).filter(|v|crate::scoped_fit::complete_track(v,false)&&v.minimum>=0.95&&v.median_height>=0.20){panels.push((start,frames,v.median_height,v.mean_score));}
          }
        }
        panels.sort_by(|a,b|b.1.cmp(&a.1).then(b.2.total_cmp(&a.2)));println!("candidate shorter 4:5 geometry {:?}",panels.iter().take(12).collect::<Vec<_>>());
        let mut proven=vec![];
        for (start,frames,_,_) in &panels{
          if let Some(p)=verify_person_panel(&o,*start,*frames,30){proven.push((*start,*frames,p.dominant_samples,p.verified.total,p.on_screen_height,p.contain_height));}
        }
        println!("candidate shorter dominant person panels {:?}",proven.iter().take(12).collect::<Vec<_>>());
      }
    }
 }

 use super::*;use crate::detection::{FrameObservation,ObservationBox};
 fn obs()->Observations{
  Observations{model:"test".into(),sample_count:4,display_width:1920,display_height:1080,primary:Some(crate::detection::SubjectClass::Person),frames:(0..4).map(|i|FrameObservation{time:i as f64*0.5,boxes:vec![ObservationBox{class_id:0,label:"person".into(),score:0.75,x1:0.64+i as f64*0.025,y1:0.25,x2:0.74+i as f64*0.025,y2:0.65}]}).collect()}
 }
 fn dense_fixture(xs:&[Option<f64>])->Observations{
   Observations{model:"test".into(),sample_count:xs.len()as u32,display_width:1920,display_height:1080,primary:Some(crate::detection::SubjectClass::Person),frames:xs.iter().enumerate().map(|(i,x)|FrameObservation{time:i as f64*0.2,boxes:x.map_or_else(Vec::new,|x|vec![ObservationBox{class_id:0,label:"person".into(),score:0.8,x1:x-0.04,y1:0.30,x2:x+0.04,y2:0.55}])}).collect()}
 }
 fn panel_bike(width:f64,paired:&[usize])->Observations{
    let mut o=dense_fixture(&[Some(0.5);10]);
    for(i,f)in o.frames.iter_mut().enumerate(){f.boxes[0].x1=0.43;f.boxes[0].x2=0.57;f.boxes[0].y1=0.20;f.boxes[0].y2=0.55;
        if paired.contains(&i){f.boxes.push(ObservationBox{class_id:1,label:"bicycle".into(),score:0.78,x1:0.5-width/2.,x2:0.5+width/2.,y1:0.43,y2:0.68});}
    }o
 }
 #[test]fn independent_person_panel_requires_dominance_and_complete_motion_track(){
    let mut o=dense_fixture(&(0..10).map(|i|Some(0.38+i as f64*0.018)).collect::<Vec<_>>());
    for f in &mut o.frames{f.boxes[0].y1=0.20;f.boxes[0].y2=0.60;}
    let p=verify_person_panel(&o,0,60,30).unwrap();assert_eq!(p.dominant_samples,10);assert!(p.on_screen_height>p.contain_height*1.25);
    let mut competitor=o.clone();for f in &mut competitor.frames{f.boxes.push(ObservationBox{class_id:0,label:"person".into(),score:0.82,x1:0.72,y1:0.20,x2:0.80,y2:0.60});}
    assert!(verify_person_panel(&competitor,0,60,30).is_none());
    let mut missing=o.clone();missing.frames[5].boxes.clear();assert!(verify_person_panel(&missing,0,60,30).is_none());
    let mut static_o=o.clone();for f in &mut static_o.frames{f.boxes[0].x1=0.42;f.boxes[0].x2=0.50;}assert!(verify_person_panel(&static_o,0,60,30).is_none());
 }
 #[test]fn contained_positive_equipment_need_not_be_one_identified_track(){
    let mut o=panel_bike(0.25,&(0..10).collect::<Vec<_>>());
    for(i,f)in o.frames.iter_mut().enumerate(){let dx=if i%2==0{-0.20}else{0.20};for b in &mut f.boxes{b.x1+=dx;b.x2+=dx;}}
    assert!(verify_shot(&o,o.aspect(),0.,2.,30,false).is_none());
    let v=contained_equipment_evidence(&o,0.,2.,true).unwrap();assert_eq!((v.total,v.people,v.pairs),(10,10,10));assert!(v.readability>0.5);
    let mut no_end=o.clone();no_end.frames[9].boxes.clear();assert!(contained_equipment_evidence(&no_end,0.,2.,true).is_none());
    let mut no_pair=o.clone();for f in no_pair.frames.iter_mut().skip(6){f.boxes.retain(|b|b.class_id==0);}assert!(contained_equipment_evidence(&no_pair,0.,2.,true).is_none());
    let mut sparse=o.clone();sparse.frames.remove(4);sparse.frames.remove(4);assert!(contained_equipment_evidence(&sparse,0.,2.,true).is_none());
 }
 #[test]fn verified_intermediate_prefers_four_five_then_square(){
    let all=(0..10).collect::<Vec<_>>();let o=panel_bike(0.49,&all);
    let v=verify_intermediate(&o,0.,2.,30).unwrap();assert_eq!(v.aspect,0.8);assert_eq!((v.source_in_frames,v.frames,v.fps),(0,60,30));assert_eq!((v.verified.tracked,v.verified.visible,v.observed_pairs),(10,10,10));assert!(v.verified.minimum>=0.95&&v.on_screen_height>=v.contain_height*1.25);
    let q=verify_intermediate(&panel_bike(0.56,&all),0.,2.,30).unwrap();assert_eq!(q.aspect,1.);
    assert!(verify_intermediate(&panel_bike(0.25,&all),0.,2.,30).is_none());
 }
 #[test]fn intermediate_requires_complete_person_and_coherent_observed_pairs(){
    let o=panel_bike(0.49,&[2,3,4]);let v=verify_intermediate(&o,0.,2.,30).unwrap();assert_eq!(v.observed_pairs,3);assert_eq!(v.verified.samples.iter().filter(|s|s.companion.is_some()).count(),3);assert_eq!(v.verified.companion_visible,3);assert_eq!(v.verified.visible,10);
    assert!(verify_intermediate(&panel_bike(0.49,&[2,4]),0.,2.,30).is_none());assert!(verify_intermediate(&panel_bike(0.49,&[1,4,7]),0.,2.,30).is_none());
    let mut missing=panel_bike(0.49,&(0..10).collect::<Vec<_>>());missing.frames[4].boxes.retain(|b|b.class_id!=0);assert!(verify_intermediate(&missing,0.,2.,30).is_none());
    assert!(verify_intermediate(&o,0.01,2.,30).is_none());
    let mut c=crate::model::Clip::new("Media",0.,2.,"");c.asset_id="a".into();c.motion="none".into();c.effects.fit="contain".into();c.effects.ambient=true;c.effects.brightness=0.95;
    let before=c.clone();assert!(!crate::scoped_fit::apply_intermediate_panel(&mut c,"b",0,60,30,&v));assert_eq!(c,before);
    assert!(!crate::scoped_fit::apply_intermediate_panel(&mut c,"a",1,60,30,&v));assert_eq!(c,before);
    assert!(crate::scoped_fit::apply_intermediate_panel(&mut c,"a",0,60,30,&v));
    assert_eq!(c.effects.foreground_panel,Some(crate::effects::ForegroundPanel::FourFive));assert_eq!(c.effects.brightness,0.95);assert!(!c.effects.ambient);assert_eq!((c.source_in,c.duration),(0.,2.));
 }
 #[test]fn active_picture_reframes_same_track_and_actual_probe_geometry(){
    let mut o=dense_fixture(&[Some(0.5);10]);o.display_width=960;o.display_height=720;
    let base=verify_shot(&o,9./16.,0.,2.,30,true).unwrap();let a=crate::effects::ActivePicture{top:0.125,bottom:0.875};
    let v=reframe_verified_active(&base,&a,o.aspect(),9./16.,0.,2.,30).unwrap();
    assert_eq!(v.samples,base.samples);assert_eq!(v.probe_times,base.probe_times);assert_eq!((v.total,v.tracked,v.visible),(10,10,10));assert_eq!(v.active_picture,Some(a.clone()));
    assert!(v.minimum>=base.minimum-1e-9);assert!((v.median_height-0.25/0.75).abs()<1e-8);
    let probes=v.crop_probes(o.aspect(),9./16.,0.,2.,30,0).unwrap();
    assert_eq!(probes.len(),3);for p in probes{assert!((p.rect[1]-0.125).abs()<1e-9&&(p.rect[3]-0.875).abs()<1e-9);assert!((p.rect[2]-p.rect[0]-0.31640625).abs()<1e-9);}
    let edge=aperture_in(o.aspect(),9./16.,1.,0.,Some(&a));assert!((edge.r-1.).abs()<1e-9&&(edge.t-0.125).abs()<1e-9);
 }
 #[test]fn active_picture_rejects_lost_companion_or_original_subject(){
    let mut o=dense_fixture(&[Some(0.5);10]);o.display_width=960;o.display_height=720;
    let base=verify_shot(&o,9./16.,0.,2.,30,true).unwrap();let a=crate::effects::ActivePicture{top:0.125,bottom:0.875};
    let mut wide=base.clone();wide.companion_visible=wide.tracked;for v in &mut wide.samples{v.companion=Some((Box2{l:0.26,t:0.40,r:0.74,b:0.68},0.8));}
    assert!(reframe_verified_active(&wide,&a,o.aspect(),9./16.,0.,2.,30).is_none());
    let mut high=base.clone();for v in &mut high.samples{v.rect.t=0.03;v.rect.b=0.19;}
    assert!(reframe_verified_active(&high,&a,o.aspect(),9./16.,0.,2.,30).is_none());
    let mut missing=base.clone();missing.samples.truncate(6);assert!(reframe_verified_active(&missing,&a,o.aspect(),9./16.,0.,2.,30).is_none());
 }
 #[test]fn active_picture_preserves_moving_track_without_new_source_samples(){
    let xs=(0..10).map(|i|Some(0.24+i as f64*0.05)).collect::<Vec<_>>();let mut o=dense_fixture(&xs);o.display_width=960;o.display_height=720;
    let base=verify_shot(&o,9./16.,0.,2.,30,true).unwrap();let a=crate::effects::ActivePicture{top:0.125,bottom:0.875};
    let v=reframe_verified_active(&base,&a,o.aspect(),9./16.,0.,2.,30).unwrap();assert_eq!(v.samples,base.samples);assert!(v.visible>=base.visible&&v.minimum+0.01>=base.minimum);
    assert!(matches!(v.crop,VerifiedCrop::Dynamic{..}));
 }
 #[test]fn first_second_hook_requires_readable_entry_and_counts_missing_frames(){
    let o=dense_fixture(&[Some(0.5);10]);
    let v=verify_shot(&o,9./16.,0.,2.,30,true).unwrap();
    let good=first_second_hook(&v,&o,9./16.,0.,2.,30).unwrap();assert!(good.readable());assert_eq!(good.readable,5);
    let mut tiny=v.clone();tiny.samples[0].rect.b=tiny.samples[0].rect.t+0.06;
    let weak=first_second_hook(&tiny,&o,9./16.,0.,2.,30).unwrap();assert!(!weak.readable());assert_eq!(weak.readable,4);
    let mut missing=v.clone();missing.samples.remove(0);
    let weak=first_second_hook(&missing,&o,9./16.,0.,2.,30).unwrap();assert_eq!(weak.total,5);assert!(!weak.first_readable);
 }
 #[test]fn closing_requires_visible_scale_or_coherent_reveal(){
   let make=|median,opening,closing|VerifiedShot{crop:VerifiedCrop::Static{x:0.5,y:0.5},total:10,tracked:10,visible:10,minimum:1.,mean_score:0.8,companion_visible:0,median_height:median,opening_height:opening,closing_height:closing,probe_times:[0.2,0.5,0.8],samples:vec![],active_picture:None};
   let clear=make(0.2,0.18,0.16);let reveal=make(0.14,0.18,0.06);
   let tiny=make(0.06,0.06,0.06);let lost=make(0.18,0.18,0.02);
   assert!(clear.readable_payoff()&&!clear.scale_reveal());
   assert!(reveal.readable_payoff()&&reveal.scale_reveal());
   assert!(!tiny.readable_payoff()&&!lost.readable_payoff());
   assert!(clear.payoff_score()>tiny.payoff_score()+0.10);
   let probes=clear.crop_probes(16./9.,9./16.,0.,1.,30,7).unwrap();
   assert_eq!(probes.iter().map(|p|p.id).collect::<Vec<_>>(),vec![7,8,9]);
   assert!((probes[0].rect[2]-probes[0].rect[0]-(9./16.)/(16./9.)).abs()<1e-8);
   assert_eq!(probes[0].rect[1],0.);assert_eq!(probes[0].rect[3],1.);
   let mut boundary=clear.clone();boundary.probe_times=[0.02,0.5,0.98];
   assert!(boundary.crop_probes(16./9.,9./16.,0.,1.,30,7).is_none());
 }
 #[test]fn bicycle_companion_and_primary_are_independent(){
   use crate::detection::SubjectClass;
   let p=ObservationBox{class_id:0,label:"person".into(),score:0.8,x1:0.4,y1:0.2,x2:0.5,y2:0.52};
   let b=ObservationBox{class_id:1,label:"bicycle".into(),score:0.55,x1:0.35,y1:0.38,x2:0.57,y2:0.65};
   assert!(paired_board(&p,&[p.clone(),b.clone()],16./9.).is_some());
   let mut far=b.clone();far.x1=0.65;far.x2=0.83;
   assert!(paired_board(&p,&[p.clone(),far],16./9.).is_none());
   let mut overhead=b.clone();overhead.y1=0.02;overhead.y2=0.19;
   assert!(paired_board(&p,&[p.clone(),overhead],16./9.).is_none());
   assert!(paired_board(&p,&[p.clone(),p.clone(),b.clone()],16./9.).is_none());
   let mut fixture=dense_fixture(&[Some(0.5);10]);
   for f in &mut fixture.frames{f.boxes=vec![b.clone()];}
   fixture.primary=Some(SubjectClass::Person);
   assert!(focal_samples(&fixture,9./16.).iter().all(|v|v.is_none()));
   fixture.primary=Some(SubjectClass::Bicycle);
   assert!(focal_samples(&fixture,9./16.).iter().any(|v|v.is_some()));
 }
 #[test]fn companion_pairing_is_positive_only_and_ambiguous_pairs_are_rejected(){
   let p=ObservationBox{class_id:0,label:"person".into(),score:0.8,x1:0.4,y1:0.3,x2:0.5,y2:0.65};
   let b=ObservationBox{class_id:37,label:"surfboard".into(),score:0.55,x1:0.36,y1:0.60,x2:0.55,y2:0.67};
   assert!(paired_board(&p,&[p.clone(),b.clone()],16./9.).is_some());
   let mut far=b.clone();far.x1=0.72;far.x2=0.90;assert!(paired_board(&p,&[p.clone(),far],16./9.).is_none());
   let mut vert=b.clone();vert.x1=0.42;vert.x2=0.47;vert.y1=0.34;vert.y2=0.62;assert!(paired_board(&p,&[p.clone(),vert],16./9.).is_none());
   assert!(paired_board(&p,&[p.clone(),p.clone(),b.clone()],16./9.).is_none());
   assert!(paired_board(&p,&[p.clone()],16./9.).is_none());
   assert!(viable(&b,16./9.,9./16.).is_none());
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
