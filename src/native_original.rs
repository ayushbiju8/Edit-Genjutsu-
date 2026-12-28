//! Export-only original VP8 frame decoding. No preview proxy or caller path.
//! A job pins a validated timing index and source identity, then uses a
//! seekable regular-file descriptor and verifies *decoded* PTS and PNGs.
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
use tokio::{io::{AsyncReadExt,AsyncBufReadExt,BufReader},process::{Command,Child,ChildStdout,ChildStderr},sync::{Mutex,Semaphore,OwnedSemaphorePermit,watch},time::timeout};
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
        // Lossless RGB rows plus generous PNG/filter overhead. Hard
        // stdout cap remains independent of this conservative estimate.
        let per=(self.info.width as usize*self.info.height as usize*3).saturating_add(256*1024);
        MAX_BATCH_FRAMES.min((MAX_BATCH_BYTES/per).max(1)).min(self.ticks.len().saturating_sub(index))
    }
    async fn decode_batch(&self,index:usize,n:usize,budget:Duration,cancel:watch::Receiver<bool>)->Result<Vec<Bytes>,DecodeFailure>{
        self.decode_batch_from(index,n,index,budget,cancel).await
    }
    // The caller may rewind only to a bounded, previously verified cache
    // start. The select filter and every required output PTS stay unchanged.
    async fn decode_batch_from(&self,index:usize,n:usize,seek_index:usize,budget:Duration,mut cancel:watch::Receiver<bool>)->Result<Vec<Bytes>,DecodeFailure>{
        let started=Instant::now();
        if *cancel.borrow(){return Err("Export cancelled".into())}
        if n==0||n>self.batch_count(index){return Err("Invalid original presentation index".into())}
        if seek_index!=index&&(n!=1||earlier_verified_seek(&self.ticks,self.tb,seek_index,index)!=Some(seek_index)){
            return Err("Invalid bounded original recovery seek".into())
        }
        let expected=&self.ticks[index..index+n];
        let first=expected[0];let last=expected[n-1];
        // Accurate demux seek starts from a valid preceding keyframe.
        // Floor the exact PTS to ffmpeg microseconds without backing into
        // an unnecessary earlier GOP. Decoded timestamp proof stays strict.
        let seek=seek_floor(self.ticks[seek_index],self.tb).ok_or("Invalid original seek timestamp")?;
        let filter=format!("select='between(pts,{first},{last})',showinfo");
        let file=self.open_pinned()?;
        let mut cmd=Command::new("ffmpeg");
        cmd.args(["-hide_banner","-nostdin","-v","info","-protocol_whitelist","fd","-f","matroska","-threads","2",
            "-ss",&seek,"-copyts","-fd","0","-i","fd:","-map","0:V:0","-an","-sn","-dn",
            "-filter_threads","1","-vf",&filter,"-frames:v",&n.to_string(),"-fps_mode","passthrough","-pix_fmt","rgb24","-threads","2",
            // Faster DEFLATE is still lossless RGB8. Keep the exact PTS,
            // dimension, frame-count and byte-limit checks unchanged.
            "-c:v","png","-compression_level","1","-f","image2pipe","pipe:1"])
            .stdin(Stdio::from(file)).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        let mut child=cmd.spawn().map_err(|_|"Could not start native original decoder")?;
        let stdout=child.stdout.take().ok_or("Native decoder stdout unavailable")?;
        let stderr=child.stderr.take().ok_or("Native decoder diagnostics unavailable")?;
        let result:Result<Vec<Bytes>,DecodeFailure>=tokio::select!{
            biased;
            _=cancel.wait_for(|x|*x)=>Err("Export cancelled".into()),
            outcome=timeout(budget.saturating_sub(started.elapsed()),async{
                let (image,log)=tokio::try_join!(bounded_read(stdout,MAX_BATCH_BYTES),bounded_read(stderr,256*1024)).map_err(|_|"Native frame decode exceeded bounded output")?;
                if !child.wait().await.map_err(|_|"Native original decoder failed")?.success(){return Err("Native original decoder failed".into())}
                verify_diagnostics(&log,expected,self.tb,&self.info)?;
                split_pngs(image,n,&self.info)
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
        if std::env::var("EG_NATIVE_DECODE_DIAGNOSTICS").as_deref()==Ok("1"){
            let outcome=match &result{Ok(_)=>"verified",Err(DecodeFailure::Timeout)=>"timeout",Err(DecodeFailure::Rejected(_))=>"rejected"};
            eprintln!("Native original batch: count={n} seek_back={} outcome={outcome} elapsed_ms={}",index-seek_index,started.elapsed().as_millis());
        }
        result
    }
}
/// Only a previous actual validated cache start from this same source may
/// serve as a recovery seek. Bound both presentation steps and time distance,
/// including VFR. A nearby PTS cannot be invented from nominal FPS.
fn earlier_verified_seek(ticks:&[i64],tb:(i64,i64),previous_first:usize,index:usize)->Option<usize>{
    if previous_first>=index||index-previous_first>MAX_BATCH_FRAMES||tb.0<=0||tb.1<=0{return None}
    let earlier=*ticks.get(previous_first)?;let wanted=*ticks.get(index)?;
    let dt=wanted as i128-earlier as i128;
    if earlier<0||dt<=0||dt*tb.0 as i128*2>tb.1 as i128{return None}
    Some(previous_first)
}
// Long chronological Reference Edit clips can amortize seek/process startup.
// A child emits at most 128 exact source frames, consumed one at a time;
// stdout/stderr pipe backpressure bounds decoded data. No disk proxy.
const STREAM_MAX_FRAMES:usize=128;
const STREAM_MAX_SKIP:usize=4;
const STREAM_LINE_BYTES:u64=16*1024;
const STREAM_DIAG_BYTES:usize=2*1024*1024;
struct NativeStream{
    child:Child,stdout:ChildStdout,stderr:BufReader<ChildStderr>,
    first:usize,next:usize,last:usize,tb_in:Option<(i64,i64)>,diag_bytes:usize,
}
impl NativeStream{
    fn start(source:&NativeSource,first:usize,last:usize)->Result<Self,DecodeFailure>{
        if first>last||last>=source.ticks.len()||last-first+1>STREAM_MAX_FRAMES{return Err("Invalid native stream interval".into())}
        let t0=source.ticks[first];let t1=source.ticks[last];
        let seek=seek_floor(t0,source.tb).ok_or("Invalid native stream seek")?;
        let count=(last-first+1).to_string();let filter=format!("select='between(pts,{t0},{t1})',showinfo");
        let file=source.open_pinned()?;
        let mut cmd=Command::new("ffmpeg");
        cmd.args(["-hide_banner","-nostdin","-nostats","-v","info","-protocol_whitelist","fd","-f","matroska","-threads","2",
            "-ss",&seek,"-copyts","-fd","0","-i","fd:","-map","0:V:0","-an","-sn","-dn","-filter_threads","1",
            "-vf",&filter,"-frames:v",&count,"-fps_mode","passthrough","-pix_fmt","rgb24","-threads","2",
            "-c:v","png","-compression_level","1","-pred","up","-f","image2pipe","pipe:1"])
            .stdin(Stdio::from(file)).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        let mut child=cmd.spawn().map_err(|_|"Could not start native original stream")?;
        let stdout=child.stdout.take().ok_or("Native stream stdout unavailable")?;
        let stderr=BufReader::new(child.stderr.take().ok_or("Native stream diagnostics unavailable")?);
        Ok(Self{child,stdout,stderr,first,next:first,last,tb_in:None,diag_bytes:0})
    }
    async fn stop(&mut self)->Result<(),String>{
        let _=self.child.start_kill();
        let reaped=matches!(timeout(Duration::from_secs(2),self.child.wait()).await,Ok(Ok(_)));
        if std::env::var("EG_NATIVE_DECODE_DIAGNOSTICS").as_deref()==Ok("1"){
            eprintln!("Native original stream stop: consumed={} planned={} reaped={reaped}",self.next.saturating_sub(self.first),self.last-self.first+1);
        }
        if reaped{Ok(())}else{Err("Native original stream could not be reaped".into())}
    }
    async fn one(&mut self,source:&NativeSource)->Result<Bytes,String>{
        let index=self.next;
        if index>self.last{return Err("Native original stream exhausted".into())}
        let (image,())=tokio::try_join!(
            read_stream_png(&mut self.stdout,&source.info),
            read_stream_diagnostic(&mut self.stderr,&mut self.tb_in,&mut self.diag_bytes,index-self.first,source.ticks[index],source.tb,&source.info)
        )?;
        self.next+=1;Ok(image)
    }
    async fn finish(&mut self)->Result<(),String>{
        // Both pipes must terminate, no extra PNG or presentation frame.
        let mut extra=[0u8;1];
        let ((),tail)=tokio::try_join!(
            async{
                let n=self.stdout.read(&mut extra).await.map_err(|_|"Native stream stdout failed".to_string())?;
                if n!=0{return Err("Extra native original stream frame".into())}
                Ok::<(),String>(())
            },
            async{bounded_read(&mut self.stderr,256*1024).await.map_err(|_|"Native stream diagnostic tail exceeded bounds".to_string())}
        )?;
        verify_stream_tail(&tail)?;
        if !self.child.wait().await.map_err(|_|"Native stream process failed")?.success(){return Err("Native stream process failed".into())}
        eprintln!("Native original stream completed: {} source frames",self.last-self.first+1);
        Ok(())
    }
}
fn verify_stream_tail(tail:&[u8])->Result<(),String>{
    let text=std::str::from_utf8(tail).map_err(|_|"Invalid native stream diagnostic tail")?;
    if text.lines().any(|l|l.contains("Parsed_showinfo")&&(l.contains(" pts_time:")||l.contains("config in time_base: "))){
        return Err("Extra native original stream presentation diagnostic".into())
    }
    Ok(())
}
async fn read_stream_png(stdout:&mut ChildStdout,info:&NativeInfo)->Result<Bytes,String>{
    let mut sig=[0u8;8];stdout.read_exact(&mut sig).await.map_err(|_|"Missing native stream PNG")?;
    if &sig!=b"\x89PNG\r\n\x1a\n"{return Err("Invalid native stream PNG signature".into())}
    let mut data=sig.to_vec();
    loop{
        let mut h=[0u8;8];stdout.read_exact(&mut h).await.map_err(|_|"Truncated native stream PNG")?;
        let len=u32::from_be_bytes(h[..4].try_into().unwrap())as usize;
        let end=data.len().checked_add(12).and_then(|x|x.checked_add(len)).filter(|x|*x<=MAX_FRAME_BYTES).ok_or("Native stream PNG exceeds frame bounds")?;
        data.reserve_exact(end-data.len());
        data.extend_from_slice(&h);let at=data.len();data.resize(end,0);
        stdout.read_exact(&mut data[at..]).await.map_err(|_|"Truncated native stream PNG payload")?;
        if &h[4..]==b"IEND"{break}
    }
    split_pngs(data,1,info)?.pop().ok_or("Missing native stream frame".into())
}
async fn read_stream_diagnostic(stderr:&mut BufReader<ChildStderr>,tb_in:&mut Option<(i64,i64)>,bytes:&mut usize,ordinal:usize,want:i64,tb:(i64,i64),info:&NativeInfo)->Result<(),String>{
    loop{
        let mut line=Vec::new();
        let n=(&mut *stderr).take(STREAM_LINE_BYTES).read_until(b'\n',&mut line).await.map_err(|_|"Native stream diagnostic read failed")?;
        *bytes=bytes.checked_add(n).filter(|v|*v<=STREAM_DIAG_BYTES).ok_or("Native stream diagnostics exceeded bounds")?;
        if n==0||line.last()!=Some(&b'\n'){return Err("Missing or oversized native stream diagnostic".into())}
        let text=std::str::from_utf8(&line).map_err(|_|"Invalid native stream diagnostics")?;
        if !text.contains("Parsed_showinfo"){continue}
        if let Some(raw)=token_after(text,"config in time_base: "){
            let value=rational(raw.trim_end_matches(',')).ok_or("Invalid native stream time base")?;
            if tb_in.replace(value).is_some(){return Err("Ambiguous native stream time base".into())}continue
        }
        if !text.contains(" pts_time:"){continue}
        let actual:i64=token_after(text," pts:").and_then(|x|x.parse().ok()).ok_or("Missing native stream PTS")?;
        let n:usize=token_after(text," n:").and_then(|x|x.parse().ok()).ok_or("Missing native stream index")?;
        let t=tb_in.ok_or("Missing native stream time base")?;
        let matches=actual as i128*t.0 as i128*tb.1 as i128==want as i128*tb.0 as i128*t.1 as i128;
        if !matches||n!=ordinal||token_after(text," fmt:")!=Some("yuv420p")||token_after(text," sar:")!=Some("1/1")||token_after(text," i:")!=Some("P")||token_after(text," s:")!=Some(format!("{}x{}",info.width,info.height).as_str()){
            return Err("Native original stream PTS or dimensions did not match".into())
        }
        return Ok(())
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
fn u32_at(b:&[u8],i:usize)->Option<u32>{Some(u32::from_be_bytes(b.get(i..i+4)?.try_into().ok()?))}
fn split_pngs(data:Vec<u8>,count:usize,info:&NativeInfo)->Result<Vec<Bytes>,String>{
    let b=Bytes::from(data);let mut out=Vec::with_capacity(count);let mut pos=0usize;
    for _ in 0..count{
        let start=pos;if b.get(pos..pos+8)!=Some(b"\x89PNG\r\n\x1a\n"){return Err("Invalid native PNG signature".into())}pos+=8;
        if b.get(pos+4..pos+8)!=Some(b"IHDR")||u32_at(&b,pos)!=Some(13)||u32_at(&b,pos+8)!=Some(info.width)||u32_at(&b,pos+12)!=Some(info.height)||b.get(pos+16..pos+21)!=Some(&[8,2,0,0,0]){return Err("Native PNG dimensions or RGB8 format do not match original".into())}
        let mut idat=false;
        loop{
            let len=u32_at(&b,pos).ok_or("Truncated native PNG")? as usize;
            let kind=b.get(pos+4..pos+8).ok_or("Truncated native PNG chunk")?;
            let end=pos.checked_add(12).and_then(|p|p.checked_add(len)).filter(|e|*e<=b.len()&&*e-start<=MAX_FRAME_BYTES).ok_or("Native PNG exceeds frame bounds")?;
            if u32_at(&b,end-4)!=Some(crc32fast::hash(&b[pos+4..end-4])){return Err("Native PNG chunk CRC mismatch".into())}
            if kind==b"IDAT"&&len>0{idat=true}
            if kind==b"IEND"{if len!=0||!idat{return Err("Invalid native PNG end".into())}pos=end;break}
            pos=end;
        }
        out.push(b.slice(start..pos));
    }
    if pos!=b.len(){return Err("Unexpected extra native PNG data".into())}
    Ok(out)
}
// A soft timeout on speculative batch prefetch may retry *only* the same
// requested original PTS. When a previously verified nearby seek start is
// available, seek from that earlier original PTS and decode just one exact
// frame; otherwise retain the existing reduced-batch same-seek recovery.
// Both attempts share one wall budget; no retry of corruption, mismatch,
// identity, reaping or cancellation errors.
async fn decode_with_recovery<F,Fut>(count:usize,prior:Option<usize>,cancel:watch::Receiver<bool>,mut decode:F)->Result<(Vec<Bytes>,Option<usize>),DecodeFailure>
where F:FnMut(usize,Option<usize>,Duration,watch::Receiver<bool>)->Fut,Fut:std::future::Future<Output=Result<Vec<Bytes>,DecodeFailure>>{
    if count==0||*cancel.borrow(){return Err("Invalid or cancelled native decode".into())}
    let start=Instant::now();
    let initial=if count>1{BATCH_SOFT_BUDGET}else{DECODE_BUDGET};
    match decode(count,None,initial,cancel.clone()).await{
        Ok(frames)=>Ok((frames,None)),
        Err(DecodeFailure::Timeout) if count>1&&!(*cancel.borrow())=>{
            let remaining=DECODE_BUDGET.saturating_sub(start.elapsed());
            if remaining.is_zero(){return Err(DecodeFailure::Timeout)}
            let reduced=(count/2).max(1);
            let recovery_count=if prior.is_some(){1}else{reduced};
            let frames=decode(recovery_count,prior,remaining,cancel.clone()).await?;
            if *cancel.borrow(){return Err("Export cancelled".into())}
            // The returned one-frame cache contains only the requested
            // source index; later independent misses can use reduced batches.
            Ok((frames,Some(reduced)))
        }
        Err(e)=>Err(e),
    }
}
/// Exactly one native decoder runs per export. Cache owns at most one
/// verified bounded batch, not a persistent disk proxy. Drop on finish.
#[derive(Default)]
pub struct Cache{asset:String,first:usize,frames:Vec<Bytes>,requests:HashSet<(u32,u32,String)>,adaptive_limit:Option<usize>,stream:Option<NativeStream>,stream_disabled:bool}
impl Cache{
    pub async fn clear(&mut self){
        if let Some(mut stream)=self.stream.take(){if stream.stop().await.is_err(){eprintln!("Native original stream teardown did not complete within guard");}}
        self.frames.clear();self.asset.clear();self.first=0;self.requests.clear();self.adaptive_limit=None;self.stream_disabled=false;
    }
    pub fn reserve_request(&mut self,r:&FrameRequest,next:u32)->Result<(),String>{
        self.requests.retain(|(out,_,_)|*out>=next);
        if self.requests.len()>=512||!self.requests.insert((r.output_frame,r.composition_frame,r.clip_id.clone())){
            return Err("Duplicate or excessive native original frame request".into())
        }
        Ok(())
    }
    /// Only called with a clip end derived by the immutable server snapshot.
    /// Each HTTP response retains the same original source/index proof.
    pub async fn stream_frame(&mut self,id:&str,source:&NativeSource,index:usize,end:usize,mut cancel:watch::Receiver<bool>)->Result<Bytes,String>{
        if *cancel.borrow(){
            if let Some(mut old)=self.stream.take(){old.stop().await?;}
            return Err("Export cancelled".into())
        }
        if let Err(e)=source.check_identity(){
            if let Some(mut old)=self.stream.take(){old.stop().await?;}
            return Err(e)
        }
        if self.stream_disabled{return self.frame(id,source,index,cancel).await}
        if self.asset==id&&index==self.first&&self.frames.len()==1{return Ok(self.frames[0].clone())}
        let start=Instant::now();
        let reuse=self.asset==id&&self.stream.as_ref().is_some_and(|s|index>=s.next&&index<=s.last&&index-s.next<=STREAM_MAX_SKIP);
        if !reuse{
            if let Some(mut old)=self.stream.take(){old.stop().await?;}
            self.frames.clear();self.asset.clear();
            let last=end.min(index.saturating_add(STREAM_MAX_FRAMES-1));
            self.stream=Some(NativeStream::start(source,index,last).map_err(DecodeFailure::message)?);
            eprintln!("Native original stream started: {} source frames",last-index+1);
        }
        self.frames.clear();
        let result=tokio::select!{
            biased;
            _=cancel.wait_for(|x|*x)=>Err(DecodeFailure::Rejected("Export cancelled".into())),
            r=timeout(BATCH_SOFT_BUDGET.saturating_sub(start.elapsed()),async{
                let stream=self.stream.as_mut().ok_or("Missing native stream")?;
                while stream.next<index{drop(stream.one(source).await?);}
                let frame=stream.one(source).await?;
                if stream.next>stream.last{stream.finish().await?;}
                Ok::<Bytes,String>(frame)
            })=>match r{Ok(v)=>v.map_err(DecodeFailure::Rejected),Err(_)=>Err(DecodeFailure::Timeout)}
        };
        let frame=match result{
            Ok(v)=>{if self.stream.as_ref().is_some_and(|s|s.next>s.last){self.stream=None;}v}
            Err(e)=>{
                if let Some(mut stream)=self.stream.take(){stream.stop().await?;}
                if !matches!(e,DecodeFailure::Timeout)||*cancel.borrow(){return Err(e.message())}
                // Discard the partial stream. Try just the same requested
                // original frame within the unchanged aggregate deadline.
                self.stream_disabled=true;
                let remaining=DECODE_BUDGET.saturating_sub(start.elapsed());
                if remaining.is_zero(){return Err(DecodeFailure::Timeout.message())}
                let one=source.decode_batch(index,1,remaining,cancel.clone()).await.map_err(DecodeFailure::message)?;
                eprintln!("Native original stream recovered to exact compact batch path");
                one.into_iter().next().ok_or("Missing native recovery frame")?
            }
        };
        if let Err(e)=source.check_identity(){
            if let Some(mut old)=self.stream.take(){old.stop().await?;}
            return Err(e)
        }
        if *cancel.borrow()||frame.is_empty(){
            if let Some(mut old)=self.stream.take(){old.stop().await?;}
            return Err("Native stream cancelled or empty".into())
        }
        self.asset=id.to_owned();self.first=index;self.frames=vec![frame.clone()];Ok(frame)
    }
    pub async fn frame(&mut self,id:&str,source:&NativeSource,index:usize,cancel:watch::Receiver<bool>)->Result<Bytes,String>{
        if *cancel.borrow(){return Err("Export cancelled".into())}
        source.check_identity()?;
        if self.asset==id&&index>=self.first{if let Some(b)=self.frames.get(index-self.first){return Ok(b.clone())}}
        // Never retain a running stream when switching to batch decode.
        if let Some(mut old)=self.stream.take(){old.stop().await?;}
        // Save at most one earlier exact decoded index, only from the same
        // verified source cache. Do not retain any old pixel allocation.
        let prior=if self.asset==id&&!self.frames.is_empty(){
            earlier_verified_seek(&source.ticks,source.tb,self.first,index)
        }else{None};
        // Drop old batch before allocating bounded new output.
        self.frames.clear();self.asset.clear();
        let count=source.batch_count(index).min(self.adaptive_limit.unwrap_or(MAX_BATCH_FRAMES));
        let (frames,next_limit)=decode_with_recovery(count,prior,cancel.clone(),|n,earlier,budget,rx|
            source.decode_batch_from(index,n,earlier.unwrap_or(index),budget,rx)).await.map_err(DecodeFailure::message)?;
        if let Some(limit)=next_limit{
            // Only record counts, never source paths or media contents.
            eprintln!("Native original decoder recovered: batch {count} -> {limit}");
            self.adaptive_limit=Some(limit);
        }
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
/// Stream bounded hard-cut Reference Edits with contiguous output and
/// disjoint original source ranges. Sustained action (four or more cuts
/// across ten seconds) also benefits: the old batch decoder timed out on
/// an actual five-shot 15-second native plan. Preserve every existing
/// source, exact-frame, transition, and disjointness gate.
pub fn direct_stream_requested(decoder:&str)->bool{decoder=="native"}
pub fn stream_clip_end(p:&Project,r:&FrameRequest,source:&NativeSource,pts:&[f64],direct:bool)->Option<usize>{
    // The server binds this explicit native-decoder option when it
    // freezes the export snapshot. Auto and Reference Edit behavior stay
    // unchanged. No editable project flag, title or brief is trusted.
    stream_clip_end_policy(p,r,source,pts,direct)
}
fn stream_clip_end_policy(p:&Project,r:&FrameRequest,source:&NativeSource,pts:&[f64],direct:bool)->Option<usize>{
    if p.reference_edit.is_none(){
        return if direct{direct_raw_stream_end(p,r,source,pts)}else{None};
    }
    let reference=p.reference_edit.as_ref()?;
    let fps=p.fps as f64;
    if r.output_frame!=r.composition_frame||
        p.clips.iter().any(|c|c.track=="Scenes"&&c.transition.kind!=TransitionKind::Cut){return None}
    let mut clips=p.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
    if (p.duration*fps).round()<600.&&clips.len()<8&&!((p.duration*fps).round()>=300.&&clips.len()>=4){return None}
    clips.sort_by(|a,b|a.start.total_cmp(&b.start));
    let exact=|t:f64|(t*fps-(t*fps).round()).abs()<1e-4;
    if clips.is_empty()||clips.iter().any(|c|c.asset_id!=reference.raw_asset_id||!exact(c.start)||!exact(c.duration)||!exact(c.source_in)||c.duration*fps<1.||c.source_in<0.)
        ||clips[0].start.abs()>1e-7||((clips.last()?.start+clips.last()?.duration)*fps-(p.duration*fps).round()).abs()>1e-4
        ||clips.windows(2).any(|w|(w[0].start+w[0].duration-w[1].start).abs()>1e-7){return None}
    if reference.montage_reordered{
        let mut ranges=clips.clone();ranges.sort_by(|a,b|a.source_in.total_cmp(&b.source_in));
        if ranges.windows(2).any(|w|w[0].source_in+w[0].duration>w[1].source_in+1e-7){return None}
    }else if clips.windows(2).any(|w|w[0].source_in+w[0].duration>w[1].source_in+1e-7){return None}
    let c=clips.iter().find(|c|c.id==r.clip_id)?;
    let last_output=(c.start*fps).round()+(c.duration*fps).round()-1.;
    let last_time=c.source_in+last_output/fps-c.start;
    source.expected_index(last_time,pts)
}
/// Transport admission only, not a claim of how the timeline was produced.
/// One already-qualified, directly imported original plays in exact,
/// chronological, non-overlapping cores with one matching full-bleed scene
/// each. Every response still uses clip_for_frame, the immutable server
/// project/timing index, pinned source identity and decoded PNG+PTS proof.
fn direct_raw_stream_end(p:&Project,r:&FrameRequest,source:&NativeSource,pts:&[f64])->Option<usize>{
    if p.reference_edit.is_some()||(p.width,p.height)!=(1080,1920)
        ||!matches!(p.fps,24|25|30)||!p.duration.is_finite()||!(1.0..=120.).contains(&p.duration)
        ||p.fact_research.is_some()||p.data_story.is_some()||p.research_comparison.is_some()||p.sports_dataset.is_some()
        ||!p.data_story_images.is_empty()||!p.sports_media.is_empty()||!p.sports_build_mode.is_base()
        ||r.output_frame!=r.composition_frame{return None}
    let f=p.fps as f64;
    let exact=|t:f64|t.is_finite()&&t>=0.&&(t*f-(t*f).round()).abs()<1e-4;
    let total=(p.duration*f).round();
    if !exact(p.duration)||total<300.{return None}
    let mut clips=p.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
    let mut scenes=p.clips.iter().filter(|c|c.track=="Scenes").collect::<Vec<_>>();
    // Deliberately narrow direct-original pilot for sustained exact cuts.
    // Do not broaden to single-scene, arbitrary large or layered projects.
    if !(4..=24).contains(&clips.len())||scenes.len()!=clips.len(){return None}
    let asset_id=clips.first()?.asset_id.as_str();
    if !crate::proxy::valid_id(asset_id){return None}
    let mut matches=p.assets.iter().filter(|a|a.id==asset_id);
    let asset=matches.next()?;
    if matches.next().is_some()||asset.kind!="video"||asset.source.is_some()||asset.voiceover.is_some()||asset.efhub_capture.is_some()
        ||!asset.duration.is_finite()||asset.duration<=0.||!source.info.duration.is_finite()||source.info.duration<=0.{return None}
    let filename=asset.url.strip_prefix("/media/")?;
    let extension=filename.strip_prefix(&format!("{asset_id}."))?;
    if !matches!(extension,"webm"|"mkv")
        ||source.original_path.file_name().and_then(|n|n.to_str())!=Some(filename)
        ||source.path.extension().and_then(|e|e.to_str())!=Some(extension){return None}
    // A duplicate ID (even on a different track) must not make request
    // target selection ambiguous. The export snapshot normally rejects it.
    let mut ids=HashSet::new();
    if p.clips.iter().any(|c|!ids.insert(c.id.as_str())){return None}
    if clips.iter().any(|c|c.asset_id!=asset_id||!exact(c.start)||!exact(c.duration)||!exact(c.source_in)
        ||c.duration*f<1.||c.source_in+c.duration>asset.duration.min(source.info.duration)+1e-6)
        ||scenes.iter().any(|s|s.presentation!=crate::presentation::ScenePresentation::Clean
            ||s.transition.kind!=TransitionKind::Cut||!exact(s.start)||!exact(s.duration)||s.duration*f<1.){return None}
    clips.sort_by(|a,b|a.start.total_cmp(&b.start));
    scenes.sort_by(|a,b|a.start.total_cmp(&b.start));
    if clips[0].start.abs()>1e-7
        ||((clips.last()?.start+clips.last()?.duration)*f-total).abs()>1e-4
        ||clips.windows(2).any(|w|(w[0].start+w[0].duration-w[1].start).abs()>1e-7
            ||w[0].source_in+w[0].duration>w[1].source_in+1e-7)
        ||clips.iter().zip(&scenes).any(|(c,s)|(c.start-s.start).abs()>1e-7||(c.duration-s.duration).abs()>1e-7){return None}
    let (active_asset,time)=clip_for_frame(p,r).ok()?;
    if active_asset!=asset_id{return None}
    let current=source.expected_index(time,pts)?;
    if r.expected_index!=current{return None}
    let c=clips.iter().find(|c|c.id==r.clip_id)?;
    let last_output=(c.start*f).round()+(c.duration*f).round()-1.;
    let last_time=c.source_in+last_output/f-c.start;
    let end=source.expected_index(last_time,pts)?;
    (end>=current).then_some(end)
}
pub struct Context{
    pub project_id:String,
    pub project:Project,
    pub direct_stream:bool,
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
    #[test]
    fn native_png_rejects_crc_and_incomplete_frames(){
        let mut b=b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk=|kind:&[u8;4],data:&[u8]|{
            b.extend_from_slice(&(data.len()as u32).to_be_bytes());let at=b.len();b.extend_from_slice(kind);b.extend_from_slice(data);
            let crc=crc32fast::hash(&b[at..]);b.extend_from_slice(&crc.to_be_bytes());
        };
        let mut ihdr=Vec::new();ihdr.extend_from_slice(&1u32.to_be_bytes());ihdr.extend_from_slice(&1u32.to_be_bytes());ihdr.extend_from_slice(&[8,2,0,0,0]);
        chunk(b"IHDR",&ihdr);chunk(b"IDAT",&[0x78,0x9c,0x63,0x10,0x32,0x09,0x03,0x00,0x00,0xF8,0x00,0x9D]);chunk(b"IEND",&[]);
        let info=NativeInfo{width:1,height:1,duration:1.};
        assert!(split_pngs(b.clone(),1,&info).is_ok());
        let mut corrupt=b.clone();corrupt[45]^=1;assert!(split_pngs(corrupt,1,&info).is_err());
        let mut truncated=b.clone();truncated.pop();assert!(split_pngs(truncated,1,&info).is_err());
        let mut extra=b.clone();extra.push(0);assert!(split_pngs(extra,1,&info).is_err());
    }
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
    fn direct_stream_fixture()->(Project,NativeSource,Vec<f64>){
        let mut p=Project::default();p.duration=15.;p.fps=30;
        let asset_id="11111111111111111111111111111111";
        let filename=format!("{asset_id}.webm");
        let media_dir=PathBuf::from("/fixture/media");
        let path=media_dir.join(&filename);
        p.assets.push(Asset{id:asset_id.into(),name:"Raw".into(),kind:"video".into(),
            url:format!("/media/{filename}"),duration:50.007,source:None,voiceover:None,efhub_capture:None});
        let mut frame=0u32;
        for (source_in,frames) in [(0u32,54u32),(255,78),(540,78),(792,78),(1323,78),(1416,84)]{
            let start=frame as f64/30.;let duration=frames as f64/30.;frame+=frames;
            let mut scene=Clip::new("Scenes",start,duration,"");
            scene.presentation=crate::presentation::ScenePresentation::Clean;
            let mut media=Clip::new("Media",start,duration,"");
            media.asset_id=asset_id.into();media.source_in=source_in as f64/30.;media.style="media".into();
            media.motion="none".into();
            p.clips.extend([scene,media]);
        }
        let ticks=(0..1199).map(|i|i as i64*1001/24).collect::<Vec<_>>();
        let pts=ticks.iter().map(|&t|t as f64/1000.).collect::<Vec<_>>();
        let source=NativeSource{info:NativeInfo{width:1920,height:1012,duration:50.007},
            path:path.clone(),original_path:path,media_dir,
            identity:Identity{len:1,modified:None,dev:0,ino:0,ctime:0,ctime_nsec:0},ticks,tb:(1,1000)};
        (p,source,pts)
    }
    fn direct_request(p:&Project,source:&NativeSource,pts:&[f64],clip_idx:usize,output_frame:u32)->FrameRequest{
        let c=&p.clips[clip_idx];
        let t=c.source_in+output_frame as f64/p.fps as f64-c.start;
        FrameRequest{output_frame,composition_frame:output_frame,clip_id:c.id.clone(),expected_index:source.expected_index(t,pts).unwrap()}
    }
    #[test]
    fn direct_raw_stream_pilot_only_admits_exact_active_source_cores(){
        let (p,source,pts)=direct_stream_fixture();
        assert!(direct_stream_requested("native"));
        for mode in ["auto","browser","unknown",""]{assert!(!direct_stream_requested(mode));}
        assert!(p.validate().is_ok());
        for (i,c) in p.clips.iter().enumerate().filter(|(_,c)|c.track=="Media"){
            let first=(c.start*30.).round() as u32;
            let last=((c.start+c.duration)*30.).round() as u32-1;
            let end=source.expected_index(c.source_in+last as f64/30.-c.start,&pts).unwrap();
            for n in [first,first+1,last]{
                let r=direct_request(&p,&source,&pts,i,n);
                assert_eq!(stream_clip_end_policy(&p,&r,&source,&pts,false),None);
                assert_eq!(stream_clip_end_policy(&p,&r,&source,&pts,true),Some(end));
            }
        }
        // Lower source FPS can repeat the same exact original presentation
        // across adjacent output frames. Never extend beyond this clip.
        let a=direct_request(&p,&source,&pts,1,0);
        let b=direct_request(&p,&source,&pts,1,1);
        assert_eq!(a.expected_index,b.expected_index);
        assert_eq!(direct_raw_stream_end(&p,&a,&source,&pts),direct_raw_stream_end(&p,&b,&source,&pts));
    }
    #[test]
    fn direct_raw_stream_pilot_refuses_invalid_scope_and_timing(){
        let (p,source,pts)=direct_stream_fixture();
        let r=direct_request(&p,&source,&pts,1,0);
        for case in 0..22{
            let mut bad=p.clone();
            match case{
                0=>bad.assets[0].source=Some(crate::sources::Provenance{source_id:"commons-video:1".into(),title:"x".into(),author:"x".into(),page:"https://example.invalid".into(),license:"CC0".into(),license_url:"https://creativecommons.org/publicdomain/zero/1.0/".into()}),
                1=>bad.assets[0].kind="image".into(),
                2=>bad.assets[0].url="/media/not-the-original.webm".into(),
                3=>bad.assets.push(bad.assets[0].clone()),
                4=>bad.clips[3].asset_id="22222222222222222222222222222222".into(),
                5=>bad.clips[3].start+=1./30.,
                6=>bad.clips[3].start-=1./30.,
                7=>bad.clips[3].source_in+=0.01,
                8=>bad.clips[3].source_in=1.,
                9=>bad.clips[3].source_in=49.,
                10=>bad.clips[3].duration+=0.01,
                11=>bad.clips[3].id=bad.clips[1].id.clone(),
                12=>bad.clips[2].presentation=crate::presentation::ScenePresentation::Legacy,
                13=>bad.clips[2].transition=crate::transitions::SceneTransition{kind:TransitionKind::WipeLeft,frames:6},
                14=>bad.clips[2].duration-=1./30.,
                15=>{bad.clips.remove(2);},
                16=>bad.clips.push(Clip::new("Media",0.,1.,"extra")),
                17=>bad.width=1920,
                18=>bad.duration=5.,
                19=>bad.assets[0].duration=49.,
                20=>bad.assets[0].voiceover=Some(crate::voiceover::Provenance{engine:crate::voiceover::VoiceEngine::Piper,synthetic:true,sample_rate:16000,channels:1,original_samples:16000,padded_samples:16000,processing:None}),
                21=>bad.assets[0].efhub_capture=Some(crate::efhub_capture::Provenance{player_id:"1".into(),source_url:"https://example.invalid".into(),captured_unix_secs:0,card_sha256:String::new(),sha256:String::new(),width:1,height:1,bytes:1,display_condition:crate::efhub_capture::DisplayCondition::BaseVerified,display_ovr:1,display_role:String::new(),display_stat_label:String::new(),display_stat_value:1,display_stat_bonus:0,boosters_on:0,boosters_off:0,manager_70:false,skill_fx_off:false,zero_progression:false,trained:None}),
                _=>unreachable!(),
            };
            assert!(direct_raw_stream_end(&bad,&r,&source,&pts).is_none(),"case {case}");
        }
        let wrong=FrameRequest{output_frame:0,composition_frame:1,clip_id:r.clip_id.clone(),expected_index:r.expected_index};
        assert!(direct_raw_stream_end(&p,&wrong,&source,&pts).is_none());
        let wrong=FrameRequest{output_frame:0,composition_frame:0,clip_id:r.clip_id.clone(),expected_index:r.expected_index+1};
        assert!(direct_raw_stream_end(&p,&wrong,&source,&pts).is_none());
        let wrong=FrameRequest{output_frame:54,composition_frame:54,clip_id:r.clip_id.clone(),expected_index:r.expected_index};
        assert!(direct_raw_stream_end(&p,&wrong,&source,&pts).is_none());
        let mut wrong_source=source.clone();wrong_source.original_path=PathBuf::from("/fixture/media/other.webm");
        assert!(direct_raw_stream_end(&p,&r,&wrong_source,&pts).is_none());
    }

    #[tokio::test]
    #[ignore="requires verified original CC0 ice excerpt and local ffmpeg fd protocol"]
    async fn actual_direct_ice_stream_matches_independent_original_rgb(){
        let source_file=PathBuf::from(std::env::var("EG_REAL_ICE_SOURCE").expect("verified original ice excerpt"));
        let root=std::env::temp_dir().join(format!("eg-direct-ice-{}",uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(root.join("media")).unwrap();
        struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
        let _cleanup=Cleanup(root.clone());
        let (p,_,_)=direct_stream_fixture();
        let asset=&p.assets[0];let id=asset.id.as_str();
        let path=root.join("media").join(format!("{id}.webm"));fs::copy(&source_file,&path).unwrap();
        let timing=crate::proxy::export_video_timing(&root,&p,"native").await.unwrap();
        let t=&timing[id];let source=t.native_source.as_ref().expect("actual eligible original");
        assert_eq!((source.info.width,source.info.height),(1920,1012));
        let mut requests=Vec::new();
        for k in [0u32,1,84,124,426,449]{
            let c=p.clips.iter().find(|c|c.track=="Media"&&c.start*30.<=k as f64+1e-6&&(c.start+c.duration)*30.>k as f64+1e-6).unwrap();
            let time=c.source_in+k as f64/30.-c.start;
            let r=FrameRequest{output_frame:k,composition_frame:k,clip_id:c.id.clone(),expected_index:source.expected_index(time,&t.pts).unwrap()};
            let end=stream_clip_end_policy(&p,&r,source,&t.pts,true).expect("direct source geometry must qualify");
            requests.push((r,end));
        }
        assert_eq!(requests.iter().map(|(r,_)|r.expected_index).collect::<Vec<_>>(),vec![0,0,227,259,1179,1198]);
        let indices=requests.iter().map(|(r,_)|r.expected_index).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>();
        let expr=indices.iter().map(|i|format!("eq(n,{i})")).collect::<Vec<_>>().join("+");
        let truth=timeout(Duration::from_secs(180),Command::new("ffmpeg").args(["-v","error","-nostdin","-threads","1","-i"]).arg(&source_file)
            .args(["-map","0:V:0","-an","-vf",&format!("select='{expr}'"),"-frames:v",&indices.len().to_string(),"-fps_mode","passthrough","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1"])
            .kill_on_drop(true).output()).await.unwrap().unwrap();
        assert!(truth.status.success());
        let pixels=source.info.width as usize*source.info.height as usize*3;
        assert_eq!(truth.stdout.len(),pixels*indices.len());
        let (cancel,rx)=watch::channel(false);let mut cache=Cache::default();
        for (r,end) in requests{
            let i=r.expected_index;
            let png=cache.stream_frame(id,source,i,end,rx.clone()).await.unwrap();
            assert_eq!(cache.frames.len(),1);
            let image=root.join(format!("verified-{i}.png"));fs::write(&image,png.as_ref()).unwrap();
            let decoded=Command::new("ffmpeg").args(["-v","error","-nostdin","-i"]).arg(&image)
                .args(["-frames:v","1","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1"]).output().await.unwrap();
            assert!(decoded.status.success());let n=indices.binary_search(&i).unwrap();
            assert_eq!(decoded.stdout.as_slice(),&truth.stdout[n*pixels..(n+1)*pixels],"independent original RGB at source {i}");
        }
        assert!(!cache.stream_disabled);
        cache.stream_frame(id,source,211,250,rx.clone()).await.unwrap();assert!(cache.stream.is_some());
        cancel.send_replace(true);assert!(cache.stream_frame(id,source,212,250,rx).await.is_err());assert!(cache.stream.is_none());
        println!("Verified actual original RGB at ice source indices {:?}; exact repeat/skip/context and active cancellation",indices);
    }
    #[test]
    fn native_stream_tail_rejects_extra_or_invalid_diagnostics(){
        assert!(verify_stream_tail(b"[out#0/image2pipe] normal completion\n").is_ok());
        assert!(verify_stream_tail(b"[Parsed_showinfo_1] n: 128 pts: 5120 pts_time:5.12\n").is_err());
        assert!(verify_stream_tail(b"[Parsed_showinfo_1] config in time_base: 1/1000\n").is_err());
        assert!(verify_stream_tail(&[0xff]).is_err());
    }
    #[test]
    fn exact_seek_floor_preserves_noninteger_stream_pts(){
        assert_eq!(seek_floor(18120,(1,1000)).as_deref(),Some("18.120000"));
        assert_eq!(seek_floor(1,(1,30000)).as_deref(),Some("0.000033"));
        assert_eq!(seek_floor(0,(1,1000)).as_deref(),Some("0.000000"));
        assert!(seek_floor(-1,(1,1000)).is_none());
    }
    #[test]
    fn native_earlier_recovery_seek_is_bounded_actual_presentation(){
        let ticks=[0,40,80,120,160,200,240,280,320,600,1000];
        assert_eq!(earlier_verified_seek(&ticks,(1,1000),0,8),Some(0));
        assert_eq!(earlier_verified_seek(&ticks,(1,1000),8,9),Some(8));
        for (prior,index) in [(0,9),(8,8),(9,8),(8,10),(10,11)]{
            assert!(earlier_verified_seek(&ticks,(1,1000),prior,index).is_none());
        }
        assert_eq!(earlier_verified_seek(&ticks,(1,1000),9,10),Some(9));
        assert_eq!(earlier_verified_seek(&[0,500],(1,1000),0,1),Some(0));
        assert!(earlier_verified_seek(&[0,501],(1,1000),0,1).is_none());
        assert!(earlier_verified_seek(&[0,0],(1,1000),0,1).is_none());
        assert!(earlier_verified_seek(&[-1,0],(1,1000),0,1).is_none());
    }
    #[tokio::test]
    async fn native_batch_recovery_retries_only_a_soft_timeout_with_smaller_count(){
        let (_tx,rx)=watch::channel(false);
        let mut calls=Vec::new();
        let (result,limit)=decode_with_recovery(7,Some(1171),rx,|n,prior,budget,_|{
            calls.push((n,prior,budget));
            std::future::ready(if n==7{Err(DecodeFailure::Timeout)}else{Ok(vec![Bytes::from_static(b"same-verified-frame")])})
        }).await.unwrap();
        assert_eq!(calls.len(),2);assert_eq!(calls[0],(7,None,BATCH_SOFT_BUDGET));
        assert_eq!(calls[1].0,1);assert_eq!(calls[1].1,Some(1171));assert!(calls[1].2<=DECODE_BUDGET);
        assert_eq!(limit,Some(3));assert_eq!(result.len(),1);assert_eq!(result[0],Bytes::from_static(b"same-verified-frame"));
        let (_tx,rx)=watch::channel(false);let mut calls=Vec::new();
        let (_,limit)=decode_with_recovery(7,None,rx,|n,prior,_,_|{
            calls.push((n,prior));std::future::ready(if n==7{Err(DecodeFailure::Timeout)}else{Ok(vec![Bytes::from_static(b"verified");n])})
        }).await.unwrap();assert_eq!(calls,vec![(7,None),(3,None)]);assert_eq!(limit,Some(3));
        let (_tx,rx)=watch::channel(false);let mut calls=0;
        let failure=decode_with_recovery(7,Some(1171),rx,|_,_,_,_|{calls+=1;std::future::ready(Err(DecodeFailure::Rejected(String::from("PTS mismatch"))))}).await;
        assert_eq!(calls,1);assert!(matches!(failure,Err(DecodeFailure::Rejected(_))));
        let (_tx,rx)=watch::channel(false);let mut calls=0;
        let failure=decode_with_recovery(1,Some(1171),rx,|_,_,_,_|{calls+=1;std::future::ready(Err(DecodeFailure::Timeout))}).await;
        assert_eq!(calls,1);assert!(matches!(failure,Err(DecodeFailure::Timeout)));
        let (_tx,rx)=watch::channel(false);let mut calls=0;
        let failure=decode_with_recovery(7,Some(1171),rx,|_,_,_,_|{calls+=1;std::future::ready(Err(DecodeFailure::Timeout))}).await;
        assert_eq!(calls,2);assert!(matches!(failure,Err(DecodeFailure::Timeout)));
        let (tx,rx)=watch::channel(false);let mut calls=0;
        let failure=decode_with_recovery(7,Some(1171),rx,|_,_,_,_|{calls+=1;tx.send_replace(true);std::future::ready(Err(DecodeFailure::Timeout))}).await;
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
            // Verify the *decoded pixels*, not the PNG representation:
            // lower compression changes bytes but must not change the RGB.
            let png=root.join(format!("verified-{idx}.png"));
            fs::write(&png,actual.as_ref()).unwrap();
            let decoded=Command::new("ffmpeg").args(["-v","error","-i"]).arg(&png)
                .args(["-frames:v","1","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1"]).output().await.unwrap();
            let result=Command::new("ffmpeg").args(["-v","error","-threads","1","-i"]).arg(&source).args(["-map","0:V:0","-an","-vf",&format!("select='eq(n,{idx})'"),"-frames:v","1","-fps_mode","passthrough","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1"]).output().await.unwrap();
            assert!(decoded.status.success()&&result.status.success());
            assert_eq!(result.stdout.len(),s.info.width as usize*s.info.height as usize*3);
            assert_eq!(decoded.stdout,result.stdout,"exact independent original RGB at frame {idx}");
        }
        // Exact streaming path must cross multiple old batch boundaries,
        // repeat an already verified frame, skip a presentation, and reap.
        let mut stream_cache=Cache::default();
        for idx in [175,176,176,178,179,180,181,182,183,184,185,186,187,188,189,190]{
            let streamed=stream_cache.stream_frame(id,s,idx,190,rx.clone()).await.unwrap();
            assert_eq!(stream_cache.frames.len(),1);
            if [175,176,190].contains(&idx){
                let png=root.join(format!("streamed-{idx}.png"));fs::write(&png,streamed.as_ref()).unwrap();
                let actual=Command::new("ffmpeg").args(["-v","error","-i"]).arg(&png)
                    .args(["-frames:v","1","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1"]).output().await.unwrap();
                let truth=Command::new("ffmpeg").args(["-v","error","-threads","1","-i"]).arg(&source)
                    .args(["-map","0:V:0","-an","-vf",&format!("select='eq(n,{idx})'"),"-frames:v","1","-fps_mode","passthrough","-pix_fmt","rgb24","-threads","1","-f","rawvideo","pipe:1"]).output().await.unwrap();
                assert!(actual.status.success()&&truth.status.success());
                assert_eq!(actual.stdout,truth.stdout,"streamed original RGB at {idx}");
            }
        }
        assert!(stream_cache.stream.is_none());assert!(!stream_cache.stream_disabled);
        stream_cache.stream_frame(id,s,191,220,rx.clone()).await.unwrap();
        assert!(stream_cache.stream.is_some());
        cancel.send_replace(true);assert!(cache.frame(id,s,175,rx.clone()).await.is_err());
        assert!(stream_cache.stream_frame(id,s,191,220,rx.clone()).await.is_err());
        assert!(stream_cache.stream.is_none(),"active cancelled stream is reaped");
        cancel.send_replace(false);
        stream_cache.stream_frame(id,s,192,220,rx.clone()).await.unwrap();
        // Reopen a genuinely active stream before mutating the private copy.
        assert!(stream_cache.stream.is_some());
        use std::io::Write;
        fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"changed").unwrap();
        assert!(stream_cache.stream_frame(id,s,193,220,rx.clone()).await.is_err());
        assert!(stream_cache.stream.is_none(),"active mutated stream is reaped");
        stream_cache.clear().await;
        println!("Verified sequential original stream, repeat, skip, exact RGB, bounded cache, active cancellation and mutation teardown");
        assert!(cache.frame(id,s,175,rx).await.is_err(),"cached native frame cannot bypass source identity check");
        println!("Verified native original batch frames 175–176, independent exact RGB, cancel and cached mutation refusal");
    }
}
