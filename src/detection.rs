//! Optional, trusted local NanoDet detector. Observations are class/box
//! hypotheses, not verified identity, activity or action recognition.
use serde::Deserialize;
use std::{path::{Path,PathBuf},process::Stdio,sync::atomic::{AtomicBool,Ordering},time::Duration};
use tokio::{io::AsyncReadExt,process::Command,time::{sleep,timeout}};

const MODEL:&str="opencv-nanodet-2022nov-fp32-v1";
const MAX_OUTPUT:usize=256*1024;
const MAX_SAMPLES:u32=120;
const MODEL_BYTES:u64=3_800_954;
const YOLOX_MODEL:&str="opencv-yolox-s-2022nov-fp32-v1";
const YOLOX_BYTES:u64=35_858_002;
const CANCELLED:&str="Footage analysis cancelled";

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum SubjectClass{Person,Bicycle,Car,Motorcycle,Surfboard,Bovine}
impl SubjectClass{
    pub fn id(self)->u32{match self{Self::Person=>0,Self::Bicycle=>1,Self::Car=>2,Self::Motorcycle=>3,Self::Surfboard=>37,Self::Bovine=>19}}
    pub fn label(self)->&'static str{match self{Self::Person=>"person",Self::Bicycle=>"bicycle",Self::Car=>"car",Self::Motorcycle=>"motorcycle",Self::Surfboard=>"surfboard",Self::Bovine=>"cow"}}
}
fn bicycle_activity(t:&str)->bool{
    let has=|xs:&[&str]|xs.iter().any(|x|t.contains(&format!(" {x} ")));
    let object_only=has(&["no rider","without rider","bicycle showroom","bike showroom","bicycle product","bike product","bicycle only","bike only","product showcase","bicycle review","bike review","parked bicycle","parked bike"]);
    !object_only&&(has(&["cycling","cyclist","cyclists","bicycle riding","riding a bicycle","riding bicycle","mountain biking","mountain biker","mountain bikers","bmx riding","bmx rider","bmx riders"])
        ||has(&["rider","riders","riding"])&&has(&["bicycle","bicycles","mountain bike","mountain bikes","bmx"]))
}
/// Only known explicit topics select a detector class. A generic graphic or
/// abstract product brief does not imply a detectable person or vehicle.
pub fn class_for_brief(brief:&str)->Option<SubjectClass>{
    let t=format!(" {} ",brief.to_ascii_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|x|!x.is_empty()).collect::<Vec<_>>().join(" "));
    let has=|xs:&[&str]|xs.iter().any(|x|t.contains(&format!(" {x} ")));
    if has(&["motorcycle","motorbike","motorcycles","motorbikes","rx100"]){Some(SubjectClass::Motorcycle)}
    else if bicycle_activity(&t){Some(SubjectClass::Person)}
    else if has(&["bicycle","bicycles","cycling","cyclist","cyclists","mountain bike","mountain bikes","bmx"]){Some(SubjectClass::Bicycle)}
    else if has(&["car","cars","automobile"]){Some(SubjectClass::Car)}
    else if has(&["bison","wisent","cattle","cow","cows"]){Some(SubjectClass::Bovine)}
    else if has(&["person","people","climber","climbers","climbing","hiker","hiking","runner","running","athlete","athletes","surfing","surfer","surfers","surfboard","dancer","dancing","birthday"]){Some(SubjectClass::Person)}
    else{None}
}
/// Positive equipment hint only for an explicit supported topic.
pub fn companion_for_brief(brief:&str)->Option<SubjectClass>{
    let t=format!(" {} ",brief.to_ascii_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|w|!w.is_empty()).collect::<Vec<_>>().join(" "));
    if class_for_brief(brief)!=Some(SubjectClass::Person){return None}
    if bicycle_activity(&t){Some(SubjectClass::Bicycle)}
    else{[" surfing "," surfer "," surfers "," surfboard "].iter().any(|w|t.contains(w)).then_some(SubjectClass::Surfboard)}
}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Box2{pub l:f64,pub t:f64,pub r:f64,pub b:f64}
impl Box2{
    pub fn w(self)->f64{self.r-self.l}
    pub fn h(self)->f64{self.b-self.t}
    pub fn center(self)->(f64,f64){((self.l+self.r)*0.5,(self.t+self.b)*0.5)}
    pub fn intersection(self,other:Self)->f64{(self.r.min(other.r)-self.l.max(other.l)).max(0.)*(self.b.min(other.b)-self.t.max(other.t)).max(0.)}
    pub fn iou(self,other:Self)->f64{let i=self.intersection(other);i/(self.w()*self.h()+other.w()*other.h()-i).max(1e-9)}
    pub fn visible_in(self,crop:Self)->f64{self.intersection(crop)/(self.w()*self.h()).max(1e-9)}
}
#[derive(Clone,Debug,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ObservationBox{pub class_id:u32,pub label:String,pub score:f64,pub x1:f64,pub y1:f64,pub x2:f64,pub y2:f64}
impl ObservationBox{pub fn rect(&self)->Box2{Box2{l:self.x1,t:self.y1,r:self.x2,b:self.y2}}}
#[derive(Clone,Debug,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FrameObservation{pub time:f64,pub boxes:Vec<ObservationBox>}
#[derive(Clone,Debug,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Observations{pub model:String,pub sample_count:u32,pub display_width:u32,pub display_height:u32,pub frames:Vec<FrameObservation>,#[serde(skip)] pub primary:Option<SubjectClass>}
impl Observations{
    pub fn decode(bytes:&[u8],duration:f64,class:SubjectClass)->Result<Self,()>{
        Self::decode_classes(bytes,duration,&[class])
    }
    fn decode_classes(bytes:&[u8],duration:f64,classes:&[SubjectClass])->Result<Self,()>{
        Self::decode_model(bytes,duration,classes,MODEL)
    }
    fn decode_model(bytes:&[u8],duration:f64,classes:&[SubjectClass],model:&str)->Result<Self,()>{
        if classes.len()!=1&&classes!=[SubjectClass::Person,SubjectClass::Surfboard]&&classes!=[SubjectClass::Person,SubjectClass::Bicycle]{return Err(())}
        if bytes.len()>MAX_OUTPUT||!duration.is_finite()||duration<=0.||duration>300.{return Err(())}
        let mut o:Self=serde_json::from_slice(bytes).map_err(|_|())?;o.primary=Some(classes[0]);
        if o.model!=model||o.sample_count==0||o.sample_count>MAX_SAMPLES||o.frames.len()!=o.sample_count as usize||
          !(1..=32768).contains(&o.display_width)||!(1..=32768).contains(&o.display_height){return Err(())}
        let mut previous=-1.;
        for f in &o.frames{
            if !f.time.is_finite()||f.time<0.||f.time>duration+0.05||f.time<=previous||f.boxes.len()>12{return Err(())}
            previous=f.time;
            for b in &f.boxes{
                if !classes.iter().any(|class|b.class_id==class.id()&&b.label==class.label())||!b.score.is_finite()||!(0.35..=1.).contains(&b.score)
                    ||![b.x1,b.y1,b.x2,b.y2].iter().all(|x|x.is_finite()&&(0.0..=1.0).contains(x))
                    ||b.x2-b.x1<0.0039||b.y2-b.y1<0.0039{return Err(())}
            }
        }
        Ok(o)
    }
    pub fn aspect(&self)->f64{self.display_width as f64/self.display_height as f64}
    pub fn backend_label(&self)->&'static str{if self.model==YOLOX_MODEL{"YOLOX-s FP32 optional recovery"}else{"NanoDet"}}
}
fn regular(path:&Path,limit:u64,suffix:Option<&str>)->Result<PathBuf,()>{
    if !path.is_absolute()||suffix.is_some_and(|x|path.extension().and_then(|e|e.to_str())!=Some(x)){return Err(())}
    let meta=std::fs::symlink_metadata(path).map_err(|_|())?;
    if !meta.file_type().is_file()||meta.len()==0||meta.len()>limit{return Err(())}
    path.canonicalize().map_err(|_|())
}
async fn cancelled(cancel:&AtomicBool){while !cancel.load(Ordering::Relaxed){sleep(Duration::from_millis(100)).await;}}
/// No user text or keys delivered to the helper. Only explicit trusted
/// configuration, the selected original source, and a fixed class label.
pub async fn infer(path:&Path,duration:f64,class:SubjectClass,cancel:&AtomicBool)->Result<Result<Observations,&'static str>,String>{
    infer_impl(path,duration,class,None,None,false,false,None,cancel).await
}
pub async fn infer_with_companion(path:&Path,duration:f64,class:SubjectClass,companion:Option<SubjectClass>,cancel:&AtomicBool)->Result<Result<Observations,&'static str>,String>{
    infer_impl(path,duration,class,companion,None,false,false,None,cancel).await
}
pub async fn infer_ranges(path:&Path,duration:f64,class:SubjectClass,ranges:&[(f64,f64)],cancel:&AtomicBool)->Result<Result<Observations,&'static str>,String>{
    infer_ranges_with_companion(path,duration,class,None,ranges,cancel).await
}
pub async fn infer_ranges_with_companion(path:&Path,duration:f64,class:SubjectClass,companion:Option<SubjectClass>,ranges:&[(f64,f64)],cancel:&AtomicBool)->Result<Result<Observations,&'static str>,String>{
    if ranges.is_empty()||ranges.len()>24||ranges.iter().any(|&(a,b)|!a.is_finite()||!b.is_finite()||a<0.||b<=a||b>duration+1e-6)||ranges.windows(2).any(|p|p[0].1>p[1].0+1e-6)||ranges.iter().map(|p|p.1-p.0).sum::<f64>()>60.00001{return Ok(Err("invalid detector source intervals"))}
    infer_impl(path,duration,class,companion,Some(ranges),false,false,None,cancel).await
}
/// Optional trusted model; never automatically downloads or replaces the
/// existing NanoDet route. Only short exact person recovery intervals.
pub async fn infer_yolox_ranges(path:&Path,duration:f64,ranges:&[(f64,f64)],cancel:&AtomicBool)->Result<Result<Observations,&'static str>,String>{
    if !duration.is_finite()||duration<=0.||duration>30.||ranges.is_empty()||ranges.len()>6||ranges.iter().any(|&(a,b)|!a.is_finite()||!b.is_finite()||a<0.||b<=a||b>duration+1e-6)||ranges.windows(2).any(|p|p[0].1>p[1].0+1e-6)||ranges.iter().map(|p|p.1-p.0).sum::<f64>()>30.00001{return Ok(Err("invalid optional recovery intervals"))}
    infer_impl(path,duration,SubjectClass::Person,None,Some(ranges),true,false,None,cancel).await
}
fn portrait_recovery_ranges_ok(duration:f64,ranges:&[(f64,f64)])->bool{
    duration.is_finite()&&duration>0.&&duration<=60.&&!ranges.is_empty()&&ranges.len()<=3
        &&ranges.iter().all(|&(a,b)|a.is_finite()&&b.is_finite()&&a>=0.&&b>a&&b<=duration+1e-6&&b-a>=0.8&&b-a<=7.000001)
        &&ranges.windows(2).all(|p|p[0].1<=p[1].0+1e-6)&&ranges.iter().map(|p|p.1-p.0).sum::<f64>()<=18.000001
}
/// Optional direct-portrait same-core person recovery only; the older
/// short-reference optional detector retains its original scope.
pub async fn infer_yolox_portrait_ranges(path:&Path,duration:f64,ranges:&[(f64,f64)],cancel:&AtomicBool)->Result<Result<Observations,&'static str>,String>{
    if !portrait_recovery_ranges_ok(duration,ranges){return Ok(Err("invalid optional portrait recovery intervals"))}
    infer_impl(path,duration,SubjectClass::Person,None,Some(ranges),true,true,None,cancel).await
}
fn foreground_regions_ok(duration:f64,regions:&[[f64;5]])->bool{
 duration.is_finite()&&(2.0..=60.).contains(&duration)&&(5..=16).contains(&regions.len())
 &&regions.iter().all(|&[t,l,y,r,b]|[t,l,y,r,b].iter().all(|v|v.is_finite())&&t>=0.&&t<duration&&l>=0.&&r<=1.&&y>=0.&&b<=1.&&(0.015..=0.500001).contains(&(r-l))&&(0.06..=0.750001).contains(&(b-y)))
 &&regions.windows(2).all(|w|(0.169999..=0.500001).contains(&(w[1][0]-w[0][0])))
 &&(0.799999..=5.000001).contains(&(regions.last().unwrap()[0]-regions[0][0]))
}
// Dedicated selection evidence, deliberately not an Observations value
// accepted by the existing crop/track geometry APIs.
fn foreground_tile_boxes_ok(o:&Observations,regions:&[[f64;5]])->bool{
 if o.frames.len()!=regions.len()||!(1.5..=2.0).contains(&o.aspect())||o.display_width==0||o.display_height==0{return false}
 let scale=(832./o.display_width.max(o.display_height)as f64).min(1.);
 let w=(o.display_width as f64*scale).round().max(1.);let h=(o.display_height as f64*scale).round().max(1.);
 let eps=2./w.min(h);
 for(f,&[t,l,y,r,b])in o.frames.iter().zip(regions){
  if (f.time-t).abs()>1e-6{return false}
  let extent=(w*0.20).round().max((((r-l)*w).max((b-y)*h)*1.6).ceil().min(w.min(h)));
  let x=(((l+r)*w/2.-extent/2.).round()).clamp(0.,w-extent);let q=(((y+b)*h/2.-extent/2.).round()).clamp(0.,h-extent);
  let tile=Box2{l:x/w,t:q/h,r:(x+extent)/w,b:(q+extent)/h};
  if l<tile.l-eps||y<tile.t-eps||r>tile.r+eps||b>tile.b+eps||f.boxes.iter().any(|p|p.class_id!=0||p.score<0.42||p.x1<tile.l-eps||p.y1<tile.t-eps||p.x2>tile.r+eps||p.y2>tile.b+eps){return false}
 }
 true
}
pub struct ForegroundTileObservations{pub frames:Vec<FrameObservation>,pub display_width:u32,pub display_height:u32}
impl ForegroundTileObservations{pub fn aspect(&self)->f64{self.display_width as f64/self.display_height.max(1)as f64}}
pub async fn infer_foreground_regions(path:&Path,duration:f64,companion:SubjectClass,regions:&[[f64;5]],cancel:&AtomicBool)->Result<Result<ForegroundTileObservations,&'static str>,String>{
 if !foreground_regions_ok(duration,regions)||!matches!(companion,SubjectClass::Bicycle|SubjectClass::Surfboard){return Ok(Err("invalid foreground observation tiles"))}
 let result=infer_impl(path,duration,SubjectClass::Person,Some(companion),None,false,false,Some(regions),cancel).await?;
 Ok(result.and_then(|o|{
  if !foreground_tile_boxes_ok(&o,regions){return Err("invalid selection-only tile observations")}
  Ok(ForegroundTileObservations{frames:o.frames,display_width:o.display_width,display_height:o.display_height})
 }))
}
async fn infer_impl(path:&Path,duration:f64,class:SubjectClass,companion:Option<SubjectClass>,ranges:Option<&[(f64,f64)]>,yolox:bool,portrait_recovery:bool,foreground:Option<&[[f64;5]]>,cancel:&AtomicBool)->Result<Result<Observations,&'static str>,String>{
    if cancel.load(Ordering::Relaxed){return Err(CANCELLED.into())}
    let (helper_var,model_var,model_bytes,expected_model)=if yolox{("EG_YOLOX_HELPER","EG_YOLOX_MODEL",YOLOX_BYTES,YOLOX_MODEL)}else{("EG_DETECTOR_HELPER","EG_DETECTOR_MODEL",MODEL_BYTES,MODEL)};
    let config=(std::env::var_os("EG_DETECTOR_PYTHON"),std::env::var_os(helper_var),std::env::var_os(model_var));
    let (Some(py),Some(helper),Some(model))=config else{return Ok(Err("local detector not configured"))};
    let (py,helper,model)=(PathBuf::from(py),PathBuf::from(helper),PathBuf::from(model));
    if py.canonicalize().ok().filter(|p|regular(p,128_000_000,None).is_ok()).is_none()||regular(&helper,1_000_000,Some("py")).is_err()||regular(&model,model_bytes,Some("onnx")).is_err()||!std::fs::symlink_metadata(&model).is_ok_and(|m|m.len()==model_bytes){return Ok(Err("invalid local detector configuration"))}
    let path=match regular(path,200*1024*1024,None){Ok(p)=>p,Err(_)=>return Ok(Err("invalid original source"))};
    // Bounded coarse source scan; exact actual source sample times go back
    // through JSON. More detailed shot-local tracking can refine separately.
    if companion.is_some()&&(class!=SubjectClass::Person||!matches!(companion,Some(SubjectClass::Surfboard|SubjectClass::Bicycle))){return Ok(Err("invalid companion detector classes"))}
    let mut allowed=vec![class];if let Some(c)=companion{allowed.push(c);}
    let labels=allowed.iter().map(|c|c.label()).collect::<Vec<_>>().join(",");
    let samples=if foreground.is_some(){16}else if ranges.is_some(){96}else{if duration<=60.{((duration/1.6).ceil()as u32).clamp(8,32)}else{((duration/2.).ceil()as u32).clamp(16,48)}};
    let mut cmd=Command::new(py);
    cmd.args(["-I","-B"]).arg(helper).arg("--video").arg(path).arg("--model").arg(model)
        .arg("--duration").arg(format!("{duration:.6}")).arg("--max-samples").arg(samples.to_string())
        .arg("--classes").arg(labels).arg("--tiled");
    if let Some(ranges)=ranges{cmd.arg("--ranges").arg(serde_json::to_string(ranges).map_err(|_|"Invalid detector ranges")?);}
    if let Some(regions)=foreground{if ranges.is_some()||yolox||portrait_recovery||companion.is_none(){return Ok(Err("invalid foreground detector route"))}cmd.arg("--foreground-regions").arg(serde_json::to_string(regions).map_err(|_|"Invalid detector tiles")?);}
    if portrait_recovery {if !yolox{return Ok(Err("invalid detector recovery route"))}cmd.arg("--portrait-recovery");}
    cmd.env_clear();
    for key in ["PATH","LD_LIBRARY_PATH","LANG","LC_ALL","SystemRoot"]{if let Some(x)=std::env::var_os(key){cmd.env(key,x);}}
    cmd.env("ORT_DISABLE_TELEMETRY","1").env("OMP_NUM_THREADS","2").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    if let Some(regions)=foreground{
        // The exact tile helper owns a dedicated process group; FFmpeg
        // descendants are terminated and the leader reaped on timeout/cancel
        // or output-limit breach. Ordinary detector paths are unchanged.
        #[cfg(unix)] cmd.process_group(0);
        let mut child=match cmd.spawn(){Ok(v)=>v,Err(_)=>return Ok(Err("foreground detector could not start"))};
        let result={
          let task=async{
            let out=child.stdout.take().ok_or("missing foreground output")?;
            let mut bytes=Vec::new();out.take((MAX_OUTPUT+1)as u64).read_to_end(&mut bytes).await.map_err(|_|"foreground output unreadable")?;
            if bytes.len()>MAX_OUTPUT{return Err("foreground output exceeded limit")}
            if !child.wait().await.map_err(|_|"foreground inference incomplete")?.success(){return Err("foreground helper did not finish")}
            let o=Observations::decode_model(&bytes,duration,&allowed,expected_model).map_err(|_|"invalid foreground observations")?;
            if !foreground_tile_boxes_ok(&o,regions){return Err("foreground observations do not match exact tiles")}
            Ok(o)
          };
          tokio::select!{biased;_=cancelled(cancel)=>Err(CANCELLED.into()),v=timeout(Duration::from_secs(112),task)=>Ok(v.unwrap_or(Err("foreground detector exceeded time limit")))}
        };
        if let Some(id)=child.id(){
            #[cfg(unix)]{if let Ok(pid)=i32::try_from(id){if pid>1{unsafe{libc::kill(-pid,libc::SIGKILL);}}}}
            let _=child.start_kill();
            if !matches!(timeout(Duration::from_secs(3),child.wait()).await,Ok(Ok(_))){return Err("Foreground detector cancellation could not be reaped".into())}
        }
        return result
    }
    let task=async{
        let mut child=cmd.spawn().map_err(|_|"detector helper could not start")?;
        let out=child.stdout.take().ok_or("missing detector output")?;
        let mut bytes=Vec::new();out.take((MAX_OUTPUT+1)as u64).read_to_end(&mut bytes).await.map_err(|_|"detector output unreadable")?;
        if bytes.len()>MAX_OUTPUT{return Err("detector output exceeded limit")}
        if !child.wait().await.map_err(|_|"detector process incomplete")?.success(){return Err("detector helper did not finish")}
        let obs=Observations::decode_model(&bytes,duration,&allowed,expected_model).map_err(|_|"invalid detector observations")?;
        if ranges.is_some_and(|ranges|obs.frames.iter().any(|f|!ranges.iter().any(|&(a,b)|f.time>=a-1e-6&&f.time<b+1e-6))){return Err("detected frame outside selected range")}
        Ok(obs)
    };
    tokio::select!{biased;_=cancelled(cancel)=>Err(CANCELLED.into()),v=timeout(Duration::from_secs(112),task)=>Ok(v.unwrap_or(Err("local detector exceeded time limit")))}
}
#[cfg(test)]mod tests{
 #[test]fn foreground_regions_are_bounded_and_exact(){
  let mut r=(0..5).map(|i|[1.+i as f64*0.20,0.4,0.4,0.5,0.6]).collect::<Vec<_>>();
  assert!(foreground_regions_ok(10.,&r));assert!(!foreground_regions_ok(61.,&r));
  let mut o=Observations{model:MODEL.into(),sample_count:5,display_width:1280,display_height:720,primary:Some(SubjectClass::Person),frames:r.iter().map(|x|FrameObservation{time:x[0],boxes:vec![ObservationBox{class_id:0,label:"person".into(),score:0.6,x1:0.42,y1:0.42,x2:0.48,y2:0.58}]}).collect()};
  assert!(foreground_tile_boxes_ok(&o,&r));o.frames[1].time+=0.001;assert!(!foreground_tile_boxes_ok(&o,&r));o.frames[1].time=r[1][0];o.frames[1].boxes[0].x1=0.1;assert!(!foreground_tile_boxes_ok(&o,&r));
  r[1][0]=r[0][0];assert!(!foreground_regions_ok(10.,&r));r[1][0]=1.2;r[1][3]=f64::NAN;assert!(!foreground_regions_ok(10.,&r));
 }
 #[test]fn optional_portrait_recovery_is_exact_bounded_and_disjoint(){
  assert!(portrait_recovery_ranges_ok(50.007,&[(18.,20.6),(44.1,46.7)]));
  assert!(!portrait_recovery_ranges_ok(61.,&[(2.,4.)]));assert!(!portrait_recovery_ranges_ok(50.,&[(2.,2.7)]));
  assert!(!portrait_recovery_ranges_ok(50.,&[(2.,10.)]));assert!(!portrait_recovery_ranges_ok(50.,&[(3.,7.),(6.,9.)]));
  assert!(!portrait_recovery_ranges_ok(50.,&[(2.,8.5),(10.,16.5),(20.,26.5)]));assert!(!portrait_recovery_ranges_ok(50.,&[(1.,2.),(3.,4.),(5.,6.),(7.,8.)]));
 }
 #[test]
 #[ignore="requires exact locally authorized held-out original detector observations"]
 fn actual_optional_portrait_weak_original_track_proof(){
  let root=std::env::var("EG_YOLOX_OBSERVATION_DIR").expect("authorized local observations");
  let b=std::fs::read(std::path::Path::new(&root).join("yolox-weak.json")).unwrap();let n=Observations::decode_model(&b,50.007,&[SubjectClass::Person],YOLOX_MODEL).unwrap();
  let first=crate::subject_track::verify_shot(&n,9./16.,18.,2.6,30,true).expect("actual first geometry");
  assert!(crate::scoped_fit::complete_track(&first,false));assert!(first.median_height>=0.08);
  println!("actual optional complete interior track: {} samples / height {:.3} / minimum {:.3}",first.total,first.median_height,first.minimum);
  assert!(crate::subject_track::verify_shot(&n,9./16.,44.1,2.6,30,true).is_none_or(|v|!crate::scoped_fit::complete_track(&v,false)));
 }
 use super::*;
 #[test]fn requested_classes_and_bbox_visibility(){
  assert_eq!(class_for_brief("ice climbing in Norway"),Some(SubjectClass::Person));
  assert_eq!(class_for_brief("European bison in woodland"),Some(SubjectClass::Bovine));assert_eq!(SubjectClass::Bovine.label(),"cow");assert_eq!(SubjectClass::Bovine.id(),19);assert_eq!(class_for_brief("RX100 cinematic"),Some(SubjectClass::Motorcycle));assert_eq!(class_for_brief("abstract title sequence"),None);assert_eq!(class_for_brief("dirt jump cycling"),Some(SubjectClass::Person));assert_eq!(companion_for_brief("dirt jump cycling"),Some(SubjectClass::Bicycle));assert_eq!(class_for_brief("bicycle showroom"),Some(SubjectClass::Bicycle));assert_eq!(companion_for_brief("bicycle showroom no rider"),None);
  let a=Box2{l:0.1,t:0.1,r:0.3,b:0.3};let b=Box2{l:0.2,t:0.,r:0.4,b:0.4};
  assert!((a.visible_in(b)-0.5).abs()<1e-6);assert!((a.iou(a)-1.).abs()<1e-6);
 }
 #[test]fn explicit_companion_classes_are_narrow_and_strict(){
   assert_eq!(class_for_brief("surfing at the beach"),Some(SubjectClass::Person));
   assert_eq!(companion_for_brief("surfing at the beach"),Some(SubjectClass::Surfboard));
   assert_eq!(companion_for_brief("ice climbing athletes"),None);
   let j=br#"{"model":"opencv-nanodet-2022nov-fp32-v1","sample_count":1,"display_width":1920,"display_height":1080,"frames":[{"time":0,"boxes":[{"class_id":0,"label":"person","score":0.8,"x1":0.4,"y1":0.3,"x2":0.5,"y2":0.65},{"class_id":37,"label":"surfboard","score":0.5,"x1":0.36,"y1":0.60,"x2":0.55,"y2":0.67}]}]}"#;
   assert!(Observations::decode_classes(j,5.,&[SubjectClass::Person,SubjectClass::Surfboard]).is_ok());
   assert!(Observations::decode(j,5.,SubjectClass::Person).is_err());
   assert!(Observations::decode_classes(j,5.,&[SubjectClass::Person,SubjectClass::Car]).is_err());
   let bike=std::str::from_utf8(j).unwrap().replace("37,\"label\":\"surfboard\"","1,\"label\":\"bicycle\"");
   let o=Observations::decode_classes(bike.as_bytes(),5.,&[SubjectClass::Person,SubjectClass::Bicycle]).unwrap();
   assert_eq!(o.primary,Some(SubjectClass::Person));
   assert!(Observations::decode_classes(bike.as_bytes(),5.,&[SubjectClass::Bicycle,SubjectClass::Person]).is_err());
   assert_eq!(class_for_brief("cycling bicycle review"),Some(SubjectClass::Bicycle));
   assert_eq!(companion_for_brief("cycling bicycle review"),None);
 }
 #[test]fn optional_model_identity_is_not_interchangeable(){
  let j=br#"{"model":"opencv-yolox-s-2022nov-fp32-v1","sample_count":1,"display_width":1920,"display_height":1080,"frames":[{"time":0,"boxes":[{"class_id":0,"label":"person","score":0.9,"x1":0.4,"y1":0.3,"x2":0.6,"y2":0.9}]}]}"#;
  assert!(Observations::decode(j,5.,SubjectClass::Person).is_err());
  let o=Observations::decode_model(j,5.,&[SubjectClass::Person],YOLOX_MODEL).unwrap();
  assert_eq!(o.backend_label(),"YOLOX-s FP32 optional recovery");
  let q=std::str::from_utf8(j).unwrap().replace("fp32-v1","int8-v1");
  assert!(Observations::decode_model(q.as_bytes(),5.,&[SubjectClass::Person],YOLOX_MODEL).is_err());
  assert!(Observations::decode_model(j,5.,&[SubjectClass::Car],YOLOX_MODEL).is_err());
 }
 #[tokio::test]
 #[ignore="requires separately verified optional local YOLOX model, runtime and silent licensed footage"]
 async fn verified_optional_yolox_recovers_actual_sports_first_core(){
  let raw=PathBuf::from(std::env::var_os("EG_END_CARD_SOURCE").expect("authorized source"));
  let cancel=AtomicBool::new(false);
  let obs=infer_yolox_ranges(&raw,19.252,&[(0.,6.3),(6.3,15.)],&cancel).await.unwrap().unwrap();
  assert_eq!(obs.backend_label(),"YOLOX-s FP32 optional recovery");
  let v=crate::subject_track::verify_shot(&obs,9./16.,0.,6.3,30,true).unwrap();
  assert!(crate::scoped_fit::complete_track(&v,false));
  assert!(v.median_height>=0.35);
  assert!(crate::subject_track::verify_shot(&obs,9./16.,6.3,8.7,30,true).is_none());
  println!("Verified optional recovery {}/{} first-core samples; min aperture {:.3}; second core remains unverified",v.visible,v.total,v.minimum);
 }
 #[test]fn strict_observations(){
  let j=br#"{"model":"opencv-nanodet-2022nov-fp32-v1","sample_count":1,"display_width":1920,"display_height":1012,"frames":[{"time":0,"boxes":[{"class_id":0,"label":"person","score":0.6,"x1":0.4,"y1":0.3,"x2":0.6,"y2":0.9}]}]}"#;
  assert!(Observations::decode(j,5.,SubjectClass::Person).is_ok());
  assert!(Observations::decode(j,5.,SubjectClass::Car).is_err());
  let bad=std::str::from_utf8(j).unwrap().replace("\"x2\":0.6","\"x2\":0.2");assert!(Observations::decode(bad.as_bytes(),5.,SubjectClass::Person).is_err());
 }
}
