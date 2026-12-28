//! Bounded local-model saliency geometry. A mask is neither semantic identity
//! nor proof that unobserved background is irrelevant. The caller must bind
//! the pinned helper result to the exact original bytes and pass an independent
//! protected-content/text veto before applying any aperture.
use serde::Deserialize;

pub const MASK_SIZE:usize=320;
pub const MAX_SALIENCY_SAMPLES:usize=24;
pub const MODEL_SHA256:&str="309c8469258dda742793dce0ebea8e6dd393174f89934733ecc8b14c76f4ddd8";
const PIXELS:usize=MASK_SIZE*MASK_SIZE;
const MARGIN:f64=0.05;

// Raw model scores, not per-image min/max normalized masks.
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaliencyFrame{
    pub pts:i64,
    pub time:f64,
    pub raw_max:f64,
    pub low_area:f64,  // fraction raw >= .5
    pub high_area:f64, // fraction raw >= .75
    pub low_bbox:Option<[f64;4]>, // normalized half-open mask bbox
    pub mass_cols:Vec<f64>, // sum of raw clipped probabilities over rows
    pub low_cols:Vec<u32>, // mask counts raw >= .5
}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaliencySamples{
    pub schema:u32,
    pub model:String,
    pub width:u32,
    pub height:u32,
    pub mask_size:usize,
    pub start:f64,
    pub duration:f64,
    pub time_base:[i64;2],
    pub frames:Vec<SaliencyFrame>,
}

#[derive(Clone,Debug,PartialEq)]
pub struct SaliencyProof{
    pub source_in_frames:u32,
    pub frames:u32,
    pub fps:u32,
    pub source_aspect:f64,
    pub panel_aspect:f64,
    pub focus_x:f64,
    pub sample_count:usize,
    pub min_soft_retention:f64,
    pub min_low_retention:f64,
    pub min_raw_max:f64,
    pub first_time:f64,
    pub last_time:f64,
    pub touches_vertical_edge:bool,
}
impl SaliencyProof{
    pub fn center(&self)->(f64,f64){(self.focus_x,0.5)}
    pub fn aperture(&self)->[f64;4]{
        let half=self.panel_aspect/self.source_aspect*0.5;
        [self.focus_x-half,0.,self.focus_x+half,1.]
    }
    /// Relative linear increase in foreground height, not a claim
    /// about the accuracy of saliency or semantic readability.
    pub fn height_gain(&self)->f64{self.source_aspect/self.panel_aspect}
    pub fn matches(&self,start:u32,len:u32,fps:u32,aspect:f64)->bool{
        let Some(end)=start.checked_add(len)else{return false};
        if !matches!(fps,24|25|30)||len<(fps*3).div_ceil(2)||len>fps*6||self.fps!=fps||self.frames!=len||self.source_in_frames!=start
            ||!(1.05..=3.0).contains(&aspect)||(self.source_aspect-aspect).abs()>1e-8
            || !matches!(self.panel_aspect,0.8|1.0)
            || !(8..=MAX_SALIENCY_SAMPLES).contains(&self.sample_count)
            || !(0.98..=1.).contains(&self.min_soft_retention)
            || !(0.95..=1.).contains(&self.min_low_retention)
            || !(0.85..=1.001).contains(&self.min_raw_max)
            ||!self.focus_x.is_finite() || self.height_gain()<1.2-1e-9{return false}
        let [l,_,r,_]=self.aperture();
        let lo=start as f64/fps as f64;let hi=end as f64/fps as f64;
        l>=-1e-9&&r<=1.+1e-9&&r>l
            &&self.first_time.is_finite()&&self.last_time.is_finite()&&self.first_time>=lo&&self.last_time<hi
            &&self.first_time-lo<=0.20+1e-9&&hi-self.last_time<=0.20+1e-9&&self.last_time>self.first_time
    }
}
fn mask_integer(x:f64)->Option<usize>{
    if !x.is_finite()||!(0.0..=1.).contains(&x){return None}
    let n=x*MASK_SIZE as f64;
    ((n-n.round()).abs()<=1e-5).then_some(n.round() as usize)
}
fn area_integer(x:f64)->Option<usize>{
    if !x.is_finite()||!(0.0..=1.).contains(&x){return None}
    let n=x*PIXELS as f64;
    ((n-n.round()).abs()<=0.01).then_some(n.round() as usize)
}
/// Validate strict internal consistency before any geometry claim. In
/// particular a fabricated bbox narrower than the thresholded columns cannot
/// authorize a crop. Vertical bbox is supplied by the pinned local helper.
fn frame_bbox(f:&SaliencyFrame)->Option<[f64;4]>{
    if !(0.85..=1.001).contains(&f.raw_max)||!(0.01..=0.65).contains(&f.low_area)
        || !(0.003..=f.low_area).contains(&f.high_area)
        ||f.mass_cols.len()!=MASK_SIZE||f.low_cols.len()!=MASK_SIZE{return None}
    let low=area_integer(f.low_area)?;let high=area_integer(f.high_area)?;
    let bbox=f.low_bbox?;
    let [l,t,r,b]=bbox;
    let [li,ti,ri,bi]=[mask_integer(l)?,mask_integer(t)?,mask_integer(r)?,mask_integer(b)?];
    if ri<=li||bi<=ti||low>(ri-li)*(bi-ti)
        ||l<MARGIN||r>1.-MARGIN||r-l>0.85{return None}
    let mut sum=0usize;let mut mass=0f64;
    for (i,(&p,&n)) in f.mass_cols.iter().zip(&f.low_cols).enumerate(){
        let n=n as usize;
        if n>MASK_SIZE||n>bi-ti|| (n>0&&(i<li||i>=ri))
            ||!p.is_finite()||p<0.||p>MASK_SIZE as f64+0.001
            ||p+0.003<0.5*n as f64
            ||p>n as f64+0.5*(MASK_SIZE-n) as f64+0.003{return None}
        sum+=n;mass+=p;
    }
    if sum!=low||high>low||f.low_cols[li]==0||f.low_cols[ri-1]==0
        || mass+0.01<0.5*low as f64+0.25*high as f64{return None}
    // Reject highly diffuse low masks (small sparse disconnected blobs across
    // their reported bbox), not a semantic test of object count.
    if low as f64/(((ri-li)*(bi-ti)) as f64)<0.12{return None}
    Some(bbox)
}
/// Fixed horizontal aperture, full source height. Choose the wider valid
/// panel first if it improves foreground height by at least 20%. This initial
/// implementation intentionally never authorizes full 9:16 cover from masks.
pub fn verify_panel(e:&SaliencySamples,source_in_frames:u32,frames:u32,fps:u32,source_aspect:f64)->Option<SaliencyProof>{
    if !matches!(fps,24|25|30)||frames<(fps*3).div_ceil(2)||frames>fps*6||!(1.05..=3.).contains(&source_aspect)
        ||e.schema!=1||e.model!="u2netp"||e.mask_size!=MASK_SIZE
        ||!(1..=8192).contains(&e.width)||!(1..=8192).contains(&e.height)
        ||e.width as u64*e.height as u64>32_000_000
        ||(e.width as f64/e.height as f64/source_aspect-1.).abs()>0.025
        ||!(8..=MAX_SALIENCY_SAMPLES).contains(&e.frames.len()){return None}
    let [num,den]=e.time_base;
    if !(1..=1_000_000_000).contains(&num)||!(1..=1_000_000_000).contains(&den){return None}
    let tb=num as f64/den as f64;
    if tb>0.1{return None}
    let end=source_in_frames.checked_add(frames)? as f64/fps as f64;
    let start=source_in_frames as f64/fps as f64;
    let duration=frames as f64/fps as f64;
    if !e.start.is_finite()||!e.duration.is_finite()||(e.start-start).abs()>1e-6||(e.duration-duration).abs()>1e-6{return None}
    let mut lo=1f64;let mut hi=0f64;let mut min_raw=1f64;
    let mut vertical_edge=false;let mut prev=None;
    for f in &e.frames{
        if f.pts<0||f.pts>1_000_000_000_000||!f.time.is_finite()||f.time<start||f.time>=end
            ||(f.pts as f64*tb-f.time).abs()>1e-6{return None}
        if let Some((p,t))=prev{if f.pts<=p||f.time<=t||f.time-t>0.35+1e-9{return None}}
        prev=Some((f.pts,f.time));
        let [l,t,r,b]=frame_bbox(f)?;
        // Full source height preserves existing vertical boundary pixels.
        // Record, rather than hide, evidence of source-edge truncation.
        vertical_edge|=t==0.||b==1.;
        lo=lo.min(l);hi=hi.max(r);min_raw=min_raw.min(f.raw_max);
    }
    let first=e.frames.first()?.time;let last=e.frames.last()?.time;
    if first-start>0.20+1e-9||end-last>0.20+1e-9{return None}
    for panel_aspect in [1.,0.8] {
        if source_aspect/panel_aspect<1.2-1e-9{continue}
        let width=panel_aspect/source_aspect;
        let left_min=(hi+MARGIN-width).max(0.);
        let left_max=(lo-MARGIN).min(1.-width);
        if left_max<left_min{continue}
        let left=(left_min+left_max)*0.5;
        // Only complete included columns contribute. Boundary subpixels
        // conservatively count outside, avoiding optimistic rounding.
        let a=(left*MASK_SIZE as f64).ceil() as usize;
        let b=((left+width)*MASK_SIZE as f64).floor() as usize;
        if a>=b||b>MASK_SIZE{continue}
        let mut min_soft=1f64;let mut min_low=1f64;
        for f in &e.frames{
            let all_mass=f.mass_cols.iter().sum::<f64>();
            let all_low=f.low_cols.iter().map(|n|*n as u64).sum::<u64>();
            if all_mass<=0.||all_low==0{return None}
            let soft=f.mass_cols[a..b].iter().sum::<f64>()/all_mass;
            let low=f.low_cols[a..b].iter().map(|n|*n as u64).sum::<u64>()as f64/all_low as f64;
            min_soft=min_soft.min(soft.clamp(0.,1.));min_low=min_low.min(low.clamp(0.,1.));
        }
        let proof=SaliencyProof{source_in_frames,frames,fps,source_aspect,panel_aspect,
            focus_x:left+width*0.5,sample_count:e.frames.len(),min_soft_retention:min_soft,
            min_low_retention:min_low,min_raw_max:min_raw,first_time:first,last_time:last,
            touches_vertical_edge:vertical_edge};
        if proof.matches(source_in_frames,frames,fps,source_aspect){return Some(proof)}
    }
    None
}

#[cfg(test)]mod tests{
    use super::*;
    fn frame(i:i64,l:usize,r:usize)->SaliencyFrame{
        let height=100;let w=r-l;let mut mass_cols=vec![0.002;320];let mut low_cols=vec![0;320];
        for x in l..r{mass_cols[x]=height as f64*0.9;low_cols[x]=height;}
        let count=w*height as usize;
        SaliencyFrame{pts:2100+200*i,time:(2100+200*i)as f64/1000.,raw_max:0.9,low_area:count as f64/PIXELS as f64,
            high_area:count as f64/PIXELS as f64,low_bbox:Some([l as f64/320.,0.25,r as f64/320.,0.5625]),mass_cols,low_cols}
    }
    fn fixture()->SaliencySamples{SaliencySamples{schema:1,model:"u2netp".into(),width:1280,height:720,mask_size:320,start:2.,duration:2.,
        time_base:[1,1000],frames:(0..10).map(|i|frame(i,104+i as usize%3,184+i as usize%3)).collect()}}
    fn check(e:&SaliencySamples)->Option<SaliencyProof>{verify_panel(e,60,60,30,16./9.)}
    #[test]fn square_is_least_invasive_and_exact(){
        let e=fixture();let p=check(&e).unwrap();assert_eq!(p.panel_aspect,1.);
        assert!(p.height_gain()>1.7&&p.min_low_retention==1.&&p.min_soft_retention>=0.98);
        assert!(p.matches(60,60,30,16./9.));assert!(!p.matches(61,60,30,16./9.));
        let a=p.aperture();assert_eq!((a[1],a[3]),(0.,1.));assert!(a[0]>0.&&a[2]<1.);
    }
    #[test]fn smaller_gain_square_can_use_fourfive(){
        let mut e=fixture();e.width=1120;e.height=1000;
        let p=verify_panel(&e,60,60,30,1.12).unwrap();
        assert_eq!(p.panel_aspect,0.8);assert!(p.height_gain()>=1.2);
    }
    #[test]fn broad_edge_weak_and_soft_mass_escape_refuse(){
        let mut e=fixture();e.frames[4]=frame(4,20,280);assert!(check(&e).is_none());
        let mut e=fixture();e.frames[4]=frame(4,0,80);assert!(check(&e).is_none());
        let mut e=fixture();e.frames[4].raw_max=0.8;assert!(check(&e).is_none());
        let mut e=fixture();e.frames[4].high_area=0.001;assert!(check(&e).is_none());
        let mut e=fixture();e.frames[4].mass_cols[0]=100.;e.frames[4].mass_cols[1]=100.;assert!(check(&e).is_none());
    }
    #[test]fn invalid_evidence_time_and_bbox_refuse(){
        let mut e=fixture();e.frames[4].pts=e.frames[3].pts;assert!(check(&e).is_none());
        let mut e=fixture();e.frames[4].time+=0.001;assert!(check(&e).is_none());
        let mut e=fixture();e.frames.remove(4);assert!(check(&e).is_none());
        let mut e=fixture();e.frames[0].time=1.9;e.frames[0].pts=1900;assert!(check(&e).is_none());
        let mut e=fixture();e.frames[2].low_bbox.as_mut().unwrap()[0]=0.4;assert!(check(&e).is_none());
        let mut e=fixture();e.frames[2].mass_cols[0]=f64::NAN;assert!(check(&e).is_none());
        let mut e=fixture();e.frames[2].low_cols[0]=1;assert!(check(&e).is_none());
    }
}
