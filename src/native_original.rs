//! Export-only original VP8 frame decoding. No preview proxy or caller path.
//! A job pins a validated timing index and source identity, then uses a
//! seekable regular-file descriptor and verifies *decoded* PTS and lossless BGR24 BMP frames.
use axum::body::Bytes;
use serde::{Deserialize,Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,fs,io,
    path::{Path,PathBuf},
    process::Stdio,
    sync::Arc,
    time::{Duration,Instant},
};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(target_os="linux")]
use std::os::unix::fs::OpenOptionsExt;
use tokio::{io::AsyncReadExt,process::Command,sync::{Mutex,Semaphore,OwnedSemaphorePermit,watch},time::timeout};
use crate::{model::Project,transitions::TransitionKind};
const MAX_FRAME_BYTES:usize=32*1024*1024;
const MAX_BATCH_BYTES:usize=48*1024*1024;
const MAX_BATCH_FRAMES:usize=8;
const MAX_PIXELS:u64=8_294_400;
const DECODE_BUDGET:Duration=Duration::from_secs(25);
const BATCH_SOFT_BUDGET:Duration=Duration::from_secs(14);
#[derive(Debug)]
enum DecodeFailure { Timeout, Rejected(String) }
impl From<String> for DecodeFailure{fn from(s:String)->Self{Self::Rejected(s)}}
impl From<&str> for DecodeFailure{fn from(s:&str)->Self{Self::Rejected(s.into())}}
impl DecodeFailure{fn message(self)->String{match self{
    Self::Timeout=>"Native original decoder exceeded 25 seconds".into(),
    Self::Rejected(s)=>s,
}}}


#[derive(Clone,Debug,Serialize)]
pub struct NativeInfo { pub width:u32,pub height:u32,pub duration:f64 }
#[derive(Clone,Debug,PartialEq,Eq)]
struct Identity { len:u64, modified:Option<std::time::SystemTime>, dev:u64,ino:u64,ctime:i64,ctime_nsec:i64 }
impl Identity{
    fn from(m:&fs::Metadata)->Self{
        #[cfg(unix)] let (dev,ino,ctime,ctime_nsec)=(m.dev(),m.ino(),m.ctime(),m.ctime_nsec());
        #[cfg(not(unix))] let (dev,ino,ctime,ctime_nsec)=(0,0,0,0);
        Self{len:m.len(),modified:m.modified().ok(),dev,ino,ctime,ctime_nsec}
    }
}
pub(crate) fn open_pinned_file(path:&Path,before:&fs::Metadata)->Result<fs::File,String>{
    let mut opts=fs::OpenOptions::new();opts.read(true);
    #[cfg(target_os="linux")] opts.custom_flags(0o400000);
    let file=opts.open(path).map_err(|_|"Could not open original video descriptor")?;
    let m=file.metadata().map_err(|_|"Could not inspect original source descriptor")?;
    if !m.is_file()||m.modified().is_err()||Identity::from(&m)!=Identity::from(before){return Err("Original source descriptor changed".into())}
    Ok(file)
}
pub(crate) fn same_identity(a:&fs::Metadata,b:&fs::Metadata)->bool{
    a.is_file()&&b.is_file()&&a.modified().is_ok()&&b.modified().is_ok()&&Identity::from(a)==Identity::from(b)
}
#[derive(Clone,Debug)]
pub struct NativeSource{
    pub info:NativeInfo,
    path:PathBuf,
    original_path:PathBuf,
    media_dir:PathBuf,
    identity:Identity,
    ticks:Vec<i64>,
    tb:(i64,i64),
}
fn num(v:&Value)->Option<f64>{v.as_str().and_then(|s|s.parse::<f64>().ok()).or_else(||v.as_f64()).filter(|x|x.is_finite())}
fn integer(v:&Value)->Option<i64>{v.as_i64().or_else(||v.as_str()?.parse().ok())}
fn rational(s:&str)->Option<(i64,i64)>{
    let (a,b)=s.split_once('/')?;let a:i64=a.parse().ok()?;let b:i64=b.parse().ok()?;
    (a>0&&b>0&&a<=1_000_000_000&&b<=1_000_000_000).then_some((a,b))
}
fn known_sdr(stream:&Value)->bool{
    let known=|key:&str,values:&[&str]|stream[key].as_str().is_none_or(|s|values.contains(&s));
    known("color_range",&["unknown","unspecified","tv","pc"])
    &&known("color_space",&["unknown","unspecified","bt709","bt470bg","smpte170m","smpte240m","fcc"])
    &&known("color_transfer",&["unknown","unspecified","bt709","gamma22","gamma28","smpte170m","smpte240m","iec61966-2-1"])
    &&known("color_primaries",&["unknown","unspecified","bt709","bt470bg","smpte170m","smpte240m","bt470m"])
}
impl NativeSource{
    /// Small pilot: regular Linux WebM/Matroska VP8, square progressive SDR
    /// YUV420P, no rotation/other side data and exact zero origin. Other
    /// original formats retain the existing strict browser path.
    pub fn qualify(data:&Value,origin:f64,pts:&[f64],path:&Path,original_path:&Path,media_dir:&Path,before:&fs::Metadata)->Option<Self>{
        if !cfg!(target_os="linux")||before.modified().is_err()||origin.abs()>1e-9||!matches!(path.extension().and_then(|v|v.to_str()),Some("webm"|"mkv")){return None}
        let stream=data["streams"].as_array()?.first()?;
        if stream["codec_name"].as_str()!=Some("vp8")||stream["pix_fmt"].as_str()!=Some("yuv420p")
            ||stream["sample_aspect_ratio"].as_str()!=Some("1:1")||!known_sdr(stream)
            ||stream["field_order"].as_str().is_some_and(|s|!["progressive","unknown"].contains(&s))
            ||stream["side_data_list"].as_array().is_some_and(|a|!a.is_empty())
            ||stream["tags"]["rotate"].as_str().is_some_and(|s|s!="0"){return None}
        let w=stream["width"].as_u64()?;let h=stream["height"].as_u64()?;
        if w==0||h==0||w>3840||h>3840||w.checked_mul(h)?>MAX_PIXELS{return None}
        let duration=num(&data["format"]["duration"])?;
        if !(0.001..=300.).contains(&duration){return None}
        let tb=rational(stream["time_base"].as_str()?)?;
        let packets=data["packets"].as_array()?;
        let mut ticks=Vec::with_capacity(pts.len());
        for p in packets{
            if p["flags"].as_str().is_some_and(|s|s.contains('D')){continue}
            let tick=integer(&p["pts"])?;if tick<0{return None}ticks.push(tick);
        }
        ticks.sort_unstable();
        if ticks.len()!=pts.len()||ticks.windows(2).any(|w|w[1]<=w[0])||ticks.iter().zip(pts).any(|(&t,&s)|(t as f64*tb.0 as f64/tb.1 as f64-s).abs()>0.000_001)||*pts.last()?>duration{return None}
        Some(Self{info:NativeInfo{width:w as u32,height:h as u32,duration},path:path.to_owned(),original_path:original_path.to_owned(),media_dir:media_dir.to_owned(),identity:Identity::from(before),ticks,tb})
    }
    fn check_identity(&self)->Result<(),String>{
        if !fs::symlink_metadata(&self.media_dir).is_ok_and(|m|m.file_type().is_dir())
            ||!fs::symlink_metadata(&self.original_path).is_ok_and(|m|m.file_type().is_file())
            ||self.original_path.canonicalize().ok().as_ref()!=Some(&self.path)
            ||self.path.parent()!=self.media_dir.canonicalize().ok().as_deref()
            ||fs::metadata(&self.path).ok().as_ref().map(Identity::from)!=Some(self.identity.clone()){
            return Err("Original source changed during native export; reimport it".into())
        }
        Ok(())
    }
    fn open_pinned(&self)->Result<fs::File,String>{
        self.check_identity()?;
        let mut opts=fs::OpenOptions::new();opts.read(true);
        // Linux O_NOFOLLOW on the final component. Decode from the opened
        // regular file descriptor, never from a caller path or symlink.
        #[cfg(target_os="linux")] opts.custom_flags(0o400000);
        let f=opts.open(&self.original_path).map_err(|_|"Could not open original video for native export")?;
        let m=f.metadata().map_err(|_|"Could not inspect original source descriptor")?;
        if !m.is_file()||Identity::from(&m)!=self.identity{return Err("Original source descriptor changed".into())}
        Ok(f)
    }
    pub fn expected_index(&self,t:f64,pts:&[f64])->Option<usize>{
        if !t.is_finite()||pts.len()!=self.ticks.len(){return None}
        let target=(if t<0.{0.}else{t+0.001}).clamp(0.,(self.info.duration-self.info.duration.min(0.002)*0.5).max(0.));
        pts.partition_point(|p|*p<=target+0.00025).checked_sub(1)
    }
    fn batch_count(&self,index:usize)->usize{
        // Fixed-size uncompressed BGR24 BMP; stride includes row padding.
        let Some((_,per))=bmp_lengths(&self.info)else{return 0};
        MAX_BATCH_FRAMES.min(MAX_BATCH_BYTES/per).min(self.ticks.len().saturating_sub(index))
    }
    async fn decode_batch(&self,index:usize,n:usize,budget:Duration,mut cancel:watch::Receiver<bool>)->Result<Vec<Bytes>,DecodeFailure>{
        if *cancel.borrow(){return Err("Export cancelled".into())}
        if n==0||n>self.batch_count(index){return Err("Invalid original presentation index".into())}
        let expected=&self.ticks[index..index+n];
        let first=expected[0];let last=expected[n-1];
        // ffmpeg's accurate input seek starts from a valid preceding
        // keyframe. Floor the exact stream PTS to its microsecond unit,
        // rather than backing up 500ms and potentially crossing another GOP.
        let seek=seek_floor(first,self.tb).ok_or("Invalid original seek timestamp")?;
        let filter=format!("select='between(pts,{first},{last})',showinfo");
        let file=self.open_pinned()?;
        let mut cmd=Command::new("ffmpeg");
        cmd.args(["-hide_banner","-nostdin","-v","info","-protocol_whitelist","fd","-f","matroska","-threads","2",
            "-ss",&seek,"-copyts","-fd","0","-i","fd:","-map","0:V:0","-an","-sn","-dn",
            "-filter_threads","1","-vf",&filter,"-frames:v",&n.to_string(),"-fps_mode","passthrough","-pix_fmt","bgr24","-threads","2",
            // No compression or color quantization: the BGR24 bitmap
            // transports the same 8-bit RGB samples in reverse channel order.
            "-c:v","bmp","-f","image2pipe","pipe:1"])
            .stdin(Stdio::from(file)).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        let mut child=cmd.spawn().map_err(|_|"Could not start native original decoder")?;
        let stdout=child.stdout.take().ok_or("Native decoder stdout unavailable")?;
        let stderr=child.stderr.take().ok_or("Native decoder diagnostics unavailable")?;
        let result:Result<Vec<Bytes>,DecodeFailure>=tokio::select!{
            biased;
            _=cancel.wait_for(|x|*x)=>Err("Export cancelled".into()),
            outcome=timeout(budget,async{
                let (image,log)=tokio::try_join!(bounded_read(stdout,MAX_BATCH_BYTES),bounded_read(stderr,256*1024)).map_err(|_|"Native frame decode exceeded bounded output")?;
                if !child.wait().await.map_err(|_|"Native original decoder failed")?.success(){return Err("Native original decoder failed".into())}
                verify_diagnostics(&log,expected,self.tb,&self.info)?;
                split_bmps(image,n,&self.info)
            })=>match outcome{Ok(x)=>x.map_err(DecodeFailure::Rejected),Err(_)=>Err(DecodeFailure::Timeout)}
        };
        if result.is_err(){
            let _=child.start_kill();
            // Retry only when the old child has exited. A stuck teardown is
            // a terminal error, not a second simultaneous decoder.
            if !matches!(timeout(Duration::from_secs(2),child.wait()).await,Ok(Ok(_))){
                return Err("Native original decoder could not be reaped".into())
            }
        }
        self.check_identity()?;
        result
    }
}
async fn bounded_read<R:tokio::io::AsyncRead+Unpin>(r:R,max:usize)->io::Result<Vec<u8>>{
    let mut out=Vec::new();r.take(max as u64+1).read_to_end(&mut out).await?;
    if out.len()>max{return Err(io::Error::other("output exceeds limit"))}Ok(out)
}
fn token_after<'a>(line:&'a str,label:&str)->Option<&'a str>{line.split_once(label)?.1.split_whitespace().next()}
fn verify_diagnostics(log:&[u8],expected:&[i64],tb:(i64,i64),info:&NativeInfo)->Result<(),String>{
    let text=std::str::from_utf8(log).map_err(|_|"Invalid native decoder diagnostics")?;
    let mut tb_in=None;let mut count=0usize;
    for line in text.lines().filter(|l|l.contains("Parsed_showinfo")){
        if let Some(raw)=token_after(line,"config in time_base: "){
            let value=rational(raw.trim_end_matches(',')).ok_or("Invalid decoded frame time base")?;
            if tb_in.replace(value).is_some(){return Err("Ambiguous native decoder time base".into())}
        }
        if !line.contains(" pts_time:"){continue}
        let actual: i64=token_after(line," pts:").and_then(|x|x.parse().ok()).ok_or("Missing decoded native PTS")?;
        let n:usize=token_after(line," n:").and_then(|x|x.parse().ok()).ok_or("Missing decoded frame index")?;
        let t=tb_in.ok_or("Missing decoded native time base")?;
        let want=*expected.get(count).ok_or("Extra decoded original frame")?;
        let matches=actual as i128*t.0 as i128*tb.1 as i128==want as i128*tb.0 as i128*t.1 as i128;
        if !matches||n!=count||token_after(line," fmt:")!=Some("yuv420p")||token_after(line," sar:")!=Some("1/1")||token_after(line," i:")!=Some("P")||token_after(line," s:")!=Some(format!("{}x{}",info.width,info.height).as_str()){
            return Err("Native original presentation timestamp or dimensions did not match".into())
        }
        count+=1;
    }
    if count!=expected.len(){return Err("Missing verified decoded original presentation frame".into())}Ok(())
}
fn seek_floor(tick:i64,tb:(i64,i64))->Option<String>{
    if tick<0||tb.0<=0||tb.1<=0{return None}
    let u=(tick as i128).checked_mul(tb.0 as i128)?.checked_mul(1_000_000)?/(tb.1 as i128);
    let u=u64::try_from(u).ok()?;
    Some(format!("{}.{:06}",u/1_000_000,u%1_000_000))
}
fn u32_le(b:&[u8],i:usize)->Option<u32>{Some(u32::from_le_bytes(b.get(i..i+4)?.try_into().ok()?))}
fn u16_le(b:&[u8],i:usize)->Option<u16>{Some(u16::from_le_bytes(b.get(i..i+2)?.try_into().ok()?))}
fn bmp_lengths(info:&NativeInfo)->Option<(usize,usize)>{
    if info.width==0||info.height==0||u64::from(info.width)*u64::from(info.height)>MAX_PIXELS{return None}
    let stride=(info.width as usize).checked_mul(3)?.checked_add(3)?&!3;
    let pixels=stride.checked_mul(info.height as usize)?;
    let frame=54usize.checked_add(pixels)?;
    (frame<=MAX_FRAME_BYTES).then_some((pixels,frame))
}
fn split_bmps(data:Vec<u8>,count:usize,info:&NativeInfo)->Result<Vec<Bytes>,String>{
    let (pixels,stride)=bmp_lengths(info).ok_or("Native bitmap dimensions exceed bounds")?;
    if count==0||count>MAX_BATCH_FRAMES||stride.checked_mul(count)!=Some(data.len())||data.len()>MAX_BATCH_BYTES{
        return Err("Native bitmap count or byte length does not match original".into())
    }
    let b=Bytes::from(data);let mut out=Vec::with_capacity(count);
    for i in 0..count{
        let start=i*stride;let v=b.slice(start..start+stride);
        // FFmpeg's fixed BITMAPINFOHEADER, no compression, palette,
        // bitfields, alternate header, metadata, or variable payload.
        if v.get(..2)!=Some(b"BM")||u32_le(&v,2)!=Some(stride as u32)
            ||u32_le(&v,6)!=Some(0)||u32_le(&v,10)!=Some(54)||u32_le(&v,14)!=Some(40)
            ||u32_le(&v,18)!=Some(info.width)||u32_le(&v,22)!=Some(info.height)
            ||u16_le(&v,26)!=Some(1)||u16_le(&v,28)!=Some(24)||u32_le(&v,30)!=Some(0)
            ||u32_le(&v,34)!=Some(pixels as u32)||u32_le(&v,46)!=Some(0)||u32_le(&v,50)!=Some(0){
            return Err("Invalid native BGR24 bitmap header".into())
        }
        out.push(v);
    }
    Ok(out)
}
// A soft timeout on speculative batch prefetch may retry *only* the same
// requested original PTS with fewer frames. Both attempts share one wall
// budget; no retry of corruption, mismatch, identity or cancellation errors.
async fn decode_with_recovery<F,Fut>(count:usize,cancel:watch::Receiver<bool>,mut decode:F)->Result<(Vec<Bytes>,Option<usize>),DecodeFailure>
where F:FnMut(usize,Duration,watch::Receiver<bool>)->Fut,Fut:std::future::Future<Output=Result<Vec<Bytes>,DecodeFailure>>{
    if count==0||*cancel.borrow(){return Err("Invalid or cancelled native decode".into())}
    let start=Instant::now();
    let initial=if count>1{BATCH_SOFT_BUDGET}else{DECODE_BUDGET};
    match decode(count,initial,cancel.clone()).await{
        Ok(frames)=>Ok((frames,None)),
        Err(DecodeFailure::Timeout) if count>1&&!(*cancel.borrow())=>{
            let remaining=DECODE_BUDGET.saturating_sub(start.elapsed());
            if remaining.is_zero(){return Err(DecodeFailure::Timeout)}
            let reduced=(count/2).max(1);
            let frames=decode(reduced,remaining,cancel.clone()).await?;
            if *cancel.borrow(){return Err("Export cancelled".into())}
            Ok((frames,Some(reduced)))
        }
        Err(e)=>Err(e),
    }
}
/// Exactly one native decoder runs per export. Cache owns at most one
/// verified bounded batch, not a persistent disk proxy. Drop on finish.
#[derive(Default)]
pub struct Cache{asset:String,first:usize,frames:Vec<Bytes>,requests:HashSet<(u32,u32,String)>,adaptive_limit:Option<usize>}
impl Cache{
    pub fn clear(&mut self){self.frames.clear();self.asset.clear();self.first=0;self.requests.clear();self.adaptive_limit=None;}
    pub fn reserve_request(&mut self,r:&FrameRequest,next:u32)->Result<(),String>{
        self.requests.retain(|(out,_,_)|*out>=next);
        if self.requests.len()>=512||!self.requests.insert((r.output_frame,r.composition_frame,r.clip_id.clone())){
            return Err("Duplicate or excessive native original frame request".into())
        }
        Ok(())
    }
    pub async fn frame(&mut self,id:&str,source:&NativeSource,index:usize,cancel:watch::Receiver<bool>)->Result<Bytes,String>{
        if *cancel.borrow(){return Err("Export cancelled".into())}
        source.check_identity()?;
        if self.asset==id&&index>=self.first{if let Some(b)=self.frames.get(index-self.first){return Ok(b.clone())}}
        // Drop old batch before allocating bounded new output.
        self.frames.clear();self.asset.clear();
        let count=source.batch_count(index).min(self.adaptive_limit.unwrap_or(MAX_BATCH_FRAMES));
        let (frames,next_limit)=decode_with_recovery(count,cancel.clone(),|n,budget,rx|source.decode_batch(index,n,budget,rx)).await.map_err(DecodeFailure::message)?;
        if let Some(limit)=next_limit{self.adaptive_limit=Some(limit);}
        if *cancel.borrow(){return Err("Export cancelled".into())}
        self.asset=id.to_owned();self.first=index;self.frames=frames;
        self.frames.first().cloned().ok_or("Native original frame unavailable".into())
    }
}
pub async fn available()->bool{
    if !cfg!(target_os="linux"){return false}
    for program in ["ffmpeg","ffprobe"]{
        let mut cmd=Command::new(program);cmd.args(["-hide_banner","-protocols"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
        let Ok(mut child)=cmd.spawn()else{return false};let Some(stdout)=child.stdout.take()else{return false};
        let result=timeout(Duration::from_secs(3),async{let out=bounded_read(stdout,16384).await.ok()?;let status=child.wait().await.ok()?;Some(status.success()&&String::from_utf8_lossy(&out).lines().any(|l|l.trim()=="fd"))}).await;
        if result.ok().flatten()!=Some(true){return false}
    }
    true
}

#[derive(Deserialize,Debug)]
#[serde(deny_unknown_fields)]
pub struct FrameRequest{pub output_frame:u32,pub composition_frame:u32,pub clip_id:String,pub expected_index:usize}
/// Mirror web/transitions.mjs. Only the exact legal held opposing frame of
/// the first active composite transition can request a second composition.
fn opposite_frame(p:&Project,output:u32)->Option<u32>{
    let fps=p.fps as f64;let f=|t:f64|(t*fps).round() as i64;let exact=|t:f64|(t*fps-(t*fps).round()).abs()<1e-4;
    for c in &p.clips{
        if c.track!="Scenes"||c.transition.kind==TransitionKind::Cut||!exact(c.start)||!exact(c.start+c.duration){continue}
        let cut=f(c.start);let end=f(c.start+c.duration);
        let prev=p.clips.iter().filter(|x|x.track=="Scenes"&&x.id!=c.id&&exact(x.start+x.duration)&&f(x.start+x.duration)==cut).collect::<Vec<_>>();
        if prev.len()!=1||!exact(prev[0].start){continue}
        let half=60i64.min(c.transition.frames as i64).min((cut-f(prev[0].start))/2).min((end-cut)/2);
        if half<1||p.clips.iter().any(|x|x.track=="Scenes"&&x.id!=c.id&&x.id!=prev[0].id&&x.start*fps<(cut+half)as f64-1e-4&&(x.start+x.duration)*fps>(cut-half)as f64+1e-4){continue}
        if ((output as i64)-cut).abs()>=half{continue}
        return match c.transition.kind{TransitionKind::WipeLeft|TransitionKind::PushUp|TransitionKind::SplitReveal=>u32::try_from(if (output as i64)<cut{cut}else{cut-1}).ok(),_=>None}
    }
    None
}
pub fn clip_for_frame<'a>(p:&'a Project,r:&FrameRequest)->Result<(&'a str,f64),String>{
    let total=(p.duration*p.fps as f64).round() as u32;
    if r.clip_id.is_empty()||r.clip_id.len()>128||r.output_frame>=total||r.composition_frame>=total||(r.composition_frame!=r.output_frame&&opposite_frame(p,r.output_frame)!=Some(r.composition_frame)){
        return Err("Invalid native original composition frame".into())
    }
    let t=r.composition_frame as f64/p.fps as f64;
    let clip=p.clips.iter().find(|c|c.id==r.clip_id&&c.track=="Media"&&t>=c.start-1e-7&&t<c.start+c.duration-1e-7)
        .ok_or("Native frame must belong to the active original media clip")?;
    Ok((&clip.asset_id,clip.source_in+t-clip.start))
}
pub struct Context{
    pub project_id:String,
    pub project:Project,
    pub sources:std::collections::BTreeMap<String,crate::proxy::VideoTiming>,
    pub cache:Arc<Mutex<Cache>>,
    pub response_permit:Arc<Semaphore>,
}
/// Keep the per-export single-response permit for the lifetime of the HTTP
/// Bytes allocation, including clones made while sending the image body.
pub struct ResponseBytes{pub bytes:Bytes,pub _permit:OwnedSemaphorePermit}
impl AsRef<[u8]> for ResponseBytes{fn as_ref(&self)->&[u8]{self.bytes.as_ref()}}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::model::{Asset,Clip,Project};
    fn info()->NativeInfo{NativeInfo{width:320,height:180,duration:1.}}
    fn log_at(pts:i64,n:usize)->String{
        format!("[Parsed_showinfo_1 @ 0xabc] n: {n} pts: {pts} pts_time:0.04 duration:40 duration_time:0.04 fmt:yuv420p cl:unspecified sar:1/1 s:320x180 i:P iskey:0 type:P checksum:1234\n")
    }
    #[test]
    fn diagnostic_proof_is_exact_rational_not_timestamp_tolerance(){
        let mut log="[Parsed_showinfo_1 @ 0xabc] config in time_base: 1/1000, frame_rate: 25/1\n".to_string();
        log.push_str(&log_at(40,0));log.push_str(&log_at(80,1));
        assert!(verify_diagnostics(log.as_bytes(),&[40,80],(1,1000),&info()).is_ok());
        assert!(verify_diagnostics(log.as_bytes(),&[4,8],(1,100),&info()).is_ok());
        assert!(verify_diagnostics(log.as_bytes(),&[41,80],(1,1000),&info()).is_err());
        assert!(verify_diagnostics(log.as_bytes(),&[40],(1,1000),&info()).is_err());
        let wrong=log.replace("s:320x180","s:320x181");assert!(verify_diagnostics(wrong.as_bytes(),&[40,80],(1,1000),&info()).is_err());
        let wrong=log.replace("fmt:yuv420p","fmt:yuv420p10le");assert!(verify_diagnostics(wrong.as_bytes(),&[40,80],(1,1000),&info()).is_err());
        assert!(verify_diagnostics(log_at(40,0).as_bytes(),&[40],(1,1000),&info()).is_err());
    }
    #[test]
    fn active_media_and_opposing_composition_are_bound_to_snapshot(){
        let mut p=Project::default();p.duration=4.;p.fps=30;
        let a=Clip::new("Scenes",0.,2.,"a");let mut b=Clip::new("Scenes",2.,2.,"b");b.transition=crate::transitions::SceneTransition{kind:TransitionKind::WipeLeft,frames:6};
        let mut m=Clip::new("Media",0.,2.,"a");m.asset_id="rawA".into();m.source_in=2.;
        let mut n=Clip::new("Media",2.,2.,"b");n.asset_id="rawB".into();n.source_in=5.;
        let m_id=m.id.clone();let n_id=n.id.clone();p.clips=vec![a,b,m,n];
        let mut r=FrameRequest{output_frame:59,composition_frame:60,clip_id:n_id.clone(),expected_index:0};
        assert_eq!(clip_for_frame(&p,&r).unwrap(),("rawB",5.));
        r.composition_frame=61;assert!(clip_for_frame(&p,&r).is_err());
        r.composition_frame=59;r.clip_id=m_id;assert!((clip_for_frame(&p,&r).unwrap().1-(2.+59./30.)).abs()<1e-9);
        r.output_frame=0;r.composition_frame=60;r.clip_id=n_id;assert!(clip_for_frame(&p,&r).is_err());
    }
    #[test]
    fn request_window_duplicate_and_memory_are_bounded(){
        let mut c=Cache::default();let r=FrameRequest{output_frame:0,composition_frame:0,clip_id:"clip".into(),expected_index:0};
        assert!(c.reserve_request(&r,0).is_ok());assert!(c.reserve_request(&r,0).is_err());
        let r2=FrameRequest{output_frame:1,..r};assert!(c.reserve_request(&r2,1).is_ok());assert_eq!(c.requests.len(),1);
    }
    #[test]
    fn exact_seek_floor_and_uncompressed_bitmap_bounds(){
        assert_eq!(seek_floor(18120,(1,1000)).as_deref(),Some("18.120000"));
        assert_eq!(seek_floor(1,(1,30000)).as_deref(),Some("0.000033"));
        assert_eq!(seek_floor(0,(1,1000)).as_deref(),Some("0.000000"));
        assert!(seek_floor(-1,(1,1000)).is_none());
        let info=NativeInfo{width:3,height:2,duration:1.};
        assert_eq!(bmp_lengths(&info),Some((24,78)));
        let mut b=vec![0u8;78];b[..2].copy_from_slice(b"BM");
        for (offset,value) in [(2,78u32),(10,54),(14,40),(18,3),(22,2),(34,24)]{
            b[offset..offset+4].copy_from_slice(&value.to_le_bytes());
        }
        b[26..28].copy_from_slice(&1u16.to_le_bytes());b[28..30].copy_from_slice(&24u16.to_le_bytes());
        assert_eq!(split_bmps([b.clone(),b.clone()].concat(),2,&info).unwrap().len(),2);
        assert!(split_bmps(b[..77].to_vec(),1,&info).is_err());
        assert!(split_bmps([b.clone(),vec![0]].concat(),1,&info).is_err());
        for i in [2,6,10,14,18,22,26,28,30,34,46,50]{
            let mut invalid=b.clone();invalid[i]^=1;
            assert!(split_bmps(invalid,1,&info).is_err());
        }
    }
    #[tokio::test]
    async fn native_batch_recovery_retries_only_a_soft_timeout_with_smaller_count(){
        let (_tx,rx)=watch::channel(false);
        let mut calls=Vec::new();
        let (result,limit)=decode_with_recovery(7,rx,|n,budget,_|{
            calls.push((n,budget));
            std::future::ready(if n==7{Err(DecodeFailure::Timeout)}else{Ok(vec![Bytes::from_static(b"same-verified-frame")])})
        }).await.unwrap();
        assert_eq!(calls.len(),2);assert_eq!(calls[0],(7,BATCH_SOFT_BUDGET));
        assert_eq!(calls[1].0,3);assert!(calls[1].1<=DECODE_BUDGET);
        assert_eq!(limit,Some(3));assert_eq!(result[0],Bytes::from_static(b"same-verified-frame"));
        let (_tx,rx)=watch::channel(false);let mut calls=0;
        let failure=decode_with_recovery(7,rx,|_,_,_|{calls+=1;std::future::ready(Err(DecodeFailure::Rejected(String::from("PTS mismatch"))))}).await;
        assert_eq!(calls,1);assert!(matches!(failure,Err(DecodeFailure::Rejected(_))));
        let (_tx,rx)=watch::channel(false);let mut calls=0;
        let failure=decode_with_recovery(1,rx,|_,_,_|{calls+=1;std::future::ready(Err(DecodeFailure::Timeout))}).await;
        assert_eq!(calls,1);assert!(matches!(failure,Err(DecodeFailure::Timeout)));
        let (tx,rx)=watch::channel(false);let mut calls=0;
        let failure=decode_with_recovery(7,rx,|_,_,_|{calls+=1;tx.send_replace(true);std::future::ready(Err(DecodeFailure::Timeout))}).await;
        assert_eq!(calls,1);assert!(failure.is_err());
    }
    #[tokio::test]
    #[ignore="requires verified original real VP8 fixture and ffmpeg fd protocol"]
    async fn actual_real_native_batch_exact_and_identity_guard(){
        let source=std::path::PathBuf::from(std::env::var("EG_REAL_NATIVE_ORIGINAL_RAW").expect("verified raw"));
        let root=std::env::temp_dir().join(format!("eg-native-original-{}",uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(root.join("media")).unwrap();
        let id="11111111111111111111111111111111";let name=format!("{id}.webm");
        let path=root.join("media").join(&name);fs::copy(&source,&path).unwrap();
        struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let _cleanup=Cleanup(root.clone());
        let a:Asset=serde_json::from_value(serde_json::json!({"id":id,"name":"raw.webm","kind":"video","url":format!("/media/{name}"),"duration":36.88})).unwrap();
        let mut p=Project::default();let mut c=Clip::new("Media",0.,1.,"raw");c.asset_id=id.into();c.source_in=7.;p.clips=vec![c];p.assets=vec![a];
        let timing=crate::proxy::export_video_timing(&root,&p,"native").await.unwrap();
        let t=&timing[id];let s=t.native_source.as_ref().expect("eligible verified source");
        assert_eq!(s.expected_index(7.,&t.pts),Some(175));
        let (cancel,rx)=watch::channel(false);let mut cache=Cache::default();
        let f=cache.frame(id,s,175,rx.clone()).await.unwrap();
        let g=cache.frame(id,s,176,rx.clone()).await.unwrap();
        assert!(!f.is_empty()&&!g.is_empty()&&f!=g);
        assert_eq!(cache.first,175);assert!(cache.frames.len()>1);
        for (idx,actual) in [(175,&f),(176,&g)]{
            // Verify decoded RGB independent of lossless BMP representation.
            let bmp=root.join(format!("verified-{idx}.bmp"));
            fs::write(&bmp,actual.as_ref()).unwrap();
            let decoded=Command::new("ffmpeg").args(["-v","error","-i"]).arg(&bmp)
                .args(["-frames:v","1","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1"]).output().await.unwrap();
            let result=Command::new("ffmpeg").args(["-v","error","-threads","1","-i"]).arg(&source).args(["-map","0:V:0","-an","-vf",&format!("select='eq(n,{idx})'"),"-frames:v","1","-fps_mode","passthrough","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1"]).output().await.unwrap();
            assert!(decoded.status.success()&&result.status.success());
            assert_eq!(result.stdout.len(),s.info.width as usize*s.info.height as usize*3);
            assert_eq!(decoded.stdout,result.stdout,"exact independent original RGB at frame {idx}");
        }
        cancel.send_replace(true);assert!(cache.frame(id,s,175,rx.clone()).await.is_err());
        cancel.send_replace(false);
        use std::io::Write;
        fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"changed").unwrap();
        assert!(cache.frame(id,s,175,rx).await.is_err(),"cached native frame cannot bypass source identity check");
        println!("Verified native original batch frames 175–176, independent exact RGB, cancel and cached mutation refusal");
    }
}
