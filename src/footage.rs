//! Bounded local footage-only analysis and chronological highlight selection.
//! Descriptive pixel/audio heuristics plus optional local action-model
//! predictions; no confirmed identity, speech recognition or aesthetic score. The
//! original imported bytes are never changed or sent to a service.
use crate::model::Asset;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{io::{AsyncReadExt,AsyncWriteExt}, process::Command, time::{sleep, timeout}};

const SIDE: usize = 64;
const PIXELS: usize = SIDE * SIDE;
const MAX_SAMPLES: usize = 240;
const MAX_SOURCE_SECONDS: f64 = 300.;
const MAX_SOURCE_BYTES: u64 = 200 * 1024 * 1024;
const AUDIO_RATE: usize = 2000;
const FORMATS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm";
const CANCELLED: &str = "Footage analysis cancelled";

#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    pub source_in_frames: u32,
    pub frames: u32,
    /// Relative measured selection salience [0,1], not a quality rating.
    pub score: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct FootagePlan {
    pub shots: Vec<Shot>,
    pub source_frames: u32,
    pub sample_count: usize,
    /// True when the original has an audio stream, whether RMS was usable
    /// or not; no promise that it contains speech or suitable music.
    pub has_audio: bool,
    pub duration_frames: u32,
    /// Actual display aspect including sample aspect ratio and right-angle rotation.
    pub display_aspect: f64,
    pub landscape: bool,
}
fn stopped(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) { Err(CANCELLED.into()) } else { Ok(()) }
}
async fn await_cancel(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Relaxed) { sleep(Duration::from_millis(100)).await; }
}
fn source_path(root:&Path,asset:&Asset)->Result<PathBuf,String>{source_path_for_mode(root,asset,false)}
/// The explicit sourced-video montage is separate from the original-import
/// Highlights/Reference workflows. Both enforce the same exact local media
/// filename, regular-file and same-workspace checks.
fn source_path_for_mode(root:&Path,asset:&Asset,sourced:bool)->Result<PathBuf,String>{
    if asset.kind!="video"||!crate::proxy::valid_id(&asset.id)
        || asset.source.is_some()!=sourced || asset.voiceover.is_some() || asset.efhub_capture.is_some()
        || !asset.duration.is_finite() || asset.duration <= 0.
    { return Err("Choose one original imported local video".into()); }
    let name = asset.url.strip_prefix("/media/").ok_or("Invalid original media route")?;
    let ext = name.strip_prefix(&format!("{}.", asset.id)).ok_or("Invalid original media ID")?;
    if !["mp4","webm","mov","mkv"].contains(&ext) { return Err("Unsupported original video format".into()); }
    let media = root.join("media");
    if !std::fs::symlink_metadata(&media).is_ok_and(|m| m.file_type().is_dir()) {
        return Err("Original media directory unavailable".into());
    }
    let path=media.join(name);
    let meta=std::fs::symlink_metadata(&path).map_err(|_|"Original imported media unavailable")?;
    if !meta.file_type().is_file() || meta.len()==0 || meta.len()>MAX_SOURCE_BYTES {
        return Err("Original footage must be a regular nonempty local video up to 200 MiB".into());
    }
    // The app workspace is private; additionally refuse an escaped media
    // path or symlink target instead of passing arbitrary input to FFmpeg.
    let canonical=path.canonicalize().map_err(|_|"Original media path unavailable")?;
    if canonical.parent()!=Some(media.canonicalize().map_err(|_|"Original media directory unavailable")?.as_path()) {
        return Err("Original media path leaves its workspace".into());
    }
    Ok(path)
}
async fn bounded(cmd: &mut Command, cap:usize, deadline:Duration, cancel:&AtomicBool, label:&str)->Result<Vec<u8>,String>{
    stopped(cancel)?;
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let job=async {
        let mut child=cmd.spawn().map_err(|_|format!("Could not start {label}; install FFmpeg/ffprobe"))?;
        let stdout=child.stdout.take().ok_or("Missing bounded analysis output")?;
        let mut data=Vec::new();
        stdout.take((cap+1) as u64).read_to_end(&mut data).await.map_err(|_|format!("Could not read {label}"))?;
        if data.len()>cap {return Err(format!("{label} exceeded the bounded analysis size"));}
        let status=child.wait().await.map_err(|_|format!("Could not finish {label}"))?;
        if !status.success(){return Err(format!("{label} could not decode the original video"));}
        Ok(data)
    };
    tokio::select! {
        biased;
        _=await_cancel(cancel)=>Err(CANCELLED.into()),
        result=timeout(deadline,job)=>result.map_err(|_|format!("{label} exceeded the bounded analysis time"))?,
    }
}
async fn metadata(path:&Path,cancel:&AtomicBool)->Result<Value,String>{
    let mut cmd=Command::new("ffprobe");
    cmd.args(["-v","error","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,
      "-probesize","5000000","-analyzeduration","5000000","-show_entries",
      "format=duration,start_time,format_name:stream=codec_type,codec_name,pix_fmt,duration,start_time,width,height,sample_aspect_ratio,display_aspect_ratio:stream_disposition=attached_pic:stream_side_data=rotation:stream_tags=rotate","-of","json"]).arg(path);
    let data=bounded(&mut cmd,32*1024,Duration::from_secs(5),cancel,"Footage metadata probe").await?;
    serde_json::from_slice(&data).map_err(|_|"Invalid local video metadata".into())
}
fn ratio(v:&Value)->Option<f64>{
    let (a,b)=v.as_str()?.split_once(':')?;
    let a=a.parse::<f64>().ok()?;let b=b.parse::<f64>().ok()?;
    let ratio=a/b;
    (ratio.is_finite()&&ratio>0.).then_some(ratio)
}
fn display_aspect(info:&Value)->Result<f64,String>{
    let stream=info["streams"].as_array().and_then(|a|a.iter().find(|v|
        v["codec_type"]=="video"&&v["disposition"]["attached_pic"].as_u64().unwrap_or(0)==0
        &&v["width"].as_u64().unwrap_or(0)>0&&v["height"].as_u64().unwrap_or(0)>0))
        .ok_or("No original visual stream")?;
    let w=stream["width"].as_u64().filter(|x|*x<=8192).ok_or("Original video exceeds bounded image dimensions")?;
    let h=stream["height"].as_u64().filter(|x|*x<=8192).ok_or("Original video exceeds bounded image dimensions")?;
    if w*h>32_000_000{return Err("Original video exceeds 32-megapixel analysis limit".into());}
    let angle=stream["side_data_list"].as_array().and_then(|a|a.iter().find_map(|s|s["rotation"].as_i64())).unwrap_or(0);
    if angle.rem_euclid(90)!=0{return Err("Unsupported non-right-angle source display rotation".into());}
    let mut aspect=ratio(&stream["display_aspect_ratio"]).unwrap_or(w as f64/h as f64*ratio(&stream["sample_aspect_ratio"]).unwrap_or(1.));
    if angle.rem_euclid(180)==90{aspect=1./aspect;}
    if !(0.01..=100.).contains(&aspect){return Err("Invalid original video display aspect".into());}
    Ok(aspect)
}
fn ffmpeg(path:&Path)->Command{
    let mut cmd=Command::new("ffmpeg");
    cmd.args(["-v","error","-nostdin","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,"-i"]).arg(path);
    cmd
}
// Optional OCR is local and observational only. Keep decoder and OCR
// output bounded; no source text, path or frame is sent to any service.
// A supervisor owns the child and this permit until it has exited. The
// outer OCR job also has a deadline and can drop its awaiting future; a
// dropped stop sender requests teardown rather than allowing overlapping
// decoders/recognizers. A truly unreapable child disables further launches
// for this process (fail closed until restart).
static OCR_CHILD_GATE:tokio::sync::Semaphore=tokio::sync::Semaphore::const_new(1);
const OCR_CHILD_REAP:Duration=Duration::from_secs(2);
// Release only after a proven exit. Unexpected supervisor teardown/panic
// must not make another launch possible before an unknown child exits.
struct OcrChildLease(Option<tokio::sync::SemaphorePermit<'static>>);
impl OcrChildLease{
    fn release(mut self){drop(self.0.take());}
}
impl Drop for OcrChildLease{
    fn drop(&mut self){if let Some(permit)=self.0.take(){permit.forget();}}
}
async fn bounded_ocr_child(cmd:&mut Command,input:Option<Vec<u8>>,out_cap:usize,err_cap:usize,deadline:Duration,cancel:&AtomicBool)->Result<(Vec<u8>,Vec<u8>),String>{
    stopped(cancel)?;
    let started=std::time::Instant::now();
    let permit=tokio::select!{
        biased;
        _=await_cancel(cancel)=>return Err(CANCELLED.into()),
        r=timeout(deadline,OCR_CHILD_GATE.acquire())=>match r{
            Ok(Ok(p))=>p,
            _=>return Err("Optional OCR timeout".into()),
        }
    };
    stopped(cancel)?;
    if deadline.saturating_sub(started.elapsed()).is_zero(){return Err("Optional OCR timeout".into())}
    cmd.env_clear();
    for key in ["PATH","LANG","LC_ALL","LD_LIBRARY_PATH"]{if let Some(v)=std::env::var_os(key){cmd.env(key,v);}}
    cmd.env("OMP_THREAD_LIMIT","1").stdin(if input.is_some(){Stdio::piped()}else{Stdio::null()}).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child=cmd.spawn().map_err(|_|"Optional OCR process unavailable")?;
    let lease=OcrChildLease(Some(permit));
    let remaining=deadline.saturating_sub(started.elapsed());
    let (stop_tx,mut stop_rx)=tokio::sync::oneshot::channel::<()>();
    // No await between successful spawn and transfer to the supervisor.
    // It remains responsible even if the awaiting parent is dropped.
    let mut supervisor=tokio::spawn(async move{
        let job=async{
            let mut stdin=child.stdin.take();let stdout=child.stdout.take().ok_or("Missing OCR output")?;let stderr=child.stderr.take().ok_or("Missing OCR diagnostics")?;
            let send=async{if let Some(data)=input{stdin.as_mut().ok_or("Missing OCR input")?.write_all(&data).await.map_err(|_|"OCR input failed")?;}drop(stdin);Ok::<(),&str>(())};
            let receive=async{let mut a=Vec::new();stdout.take((out_cap+1)as u64).read_to_end(&mut a).await.map_err(|_|"OCR output read failed")?;if a.len()>out_cap{return Err("OCR output limit")}Ok(a)};
            let diagnostics=async{let mut a=Vec::new();stderr.take((err_cap+1)as u64).read_to_end(&mut a).await.map_err(|_|"OCR diagnostics read failed")?;if a.len()>err_cap{return Err("OCR diagnostics limit")}Ok(a)};
            let (_,out,err)=tokio::try_join!(send,receive,diagnostics)?;
            if !child.wait().await.map_err(|_|"OCR process incomplete")?.success(){return Err("OCR process failed")}
            Ok((out,err))
        };
        let result:Result<(Vec<u8>,Vec<u8>),String>=tokio::select!{
            biased;
            // Both an explicit stop signal and sender drop mean the caller
            // no longer needs this exact observational result.
            _=&mut stop_rx=>Err(CANCELLED.into()),
            v=timeout(remaining,job)=>match v{
                Ok(r)=>r.map_err(str::to_string),
                Err(_)=>Err("Optional OCR timeout".into()),
            }
        };
        if result.is_err(){
            let _=child.start_kill();
            if !matches!(timeout(OCR_CHILD_REAP,child.wait()).await,Ok(Ok(_))){
                // No next child may race a process whose exit was not verified.
                // kill_on_drop remains a final guard; the lease forgets its permit.
                return Err("Optional OCR process could not be reaped".into());
            }
        }
        lease.release();
        result
    });
    let outcome=tokio::select!{
        biased;
        _=await_cancel(cancel)=>None,
        r=&mut supervisor=>Some(r),
    };
    match outcome{
        Some(r)=>{drop(stop_tx);stopped(cancel)?;r.map_err(|_|"Optional OCR supervisor failed".to_string())?},
        None=>{
            let _=stop_tx.send(());
            // Normally wait for confirmed teardown before returning. If the
            // entire enclosing future is dropped, the supervisor still owns
            // the gate and completes teardown independently.
            let _=supervisor.await;
            Err(CANCELLED.into())
        }
    }
}
#[cfg(all(test,unix))]
mod ocr_child_reap_tests{
    use super::*;
    async fn good(cancel:&AtomicBool)->Result<(Vec<u8>,Vec<u8>),String>{
        let mut cmd=Command::new("/bin/echo");cmd.arg("verified");
        bounded_ocr_child(&mut cmd,None,32,32,Duration::from_secs(4),cancel).await
    }
    #[tokio::test]
    async fn bounded_ocr_child_supervisor_reaps_timeout_cancel_and_excess(){
        let cancel=AtomicBool::new(false);
        let (out,err)=good(&cancel).await.unwrap();assert_eq!(out,b"verified\n");assert!(err.is_empty());
        let mut cmd=Command::new("/bin/echo");cmd.arg("bounded");
        assert_eq!(bounded_ocr_child(&mut cmd,None,2,32,Duration::from_secs(4),&cancel).await.unwrap_err(),"OCR output limit");
        assert_eq!(good(&cancel).await.unwrap().0,b"verified\n");
        let mut cmd=Command::new("/bin/sleep");cmd.arg("30");
        assert_eq!(bounded_ocr_child(&mut cmd,None,32,32,Duration::from_millis(100),&cancel).await.unwrap_err(),"Optional OCR timeout");
        assert_eq!(good(&cancel).await.unwrap().0,b"verified\n");
        let mut cmd=Command::new("/bin/sleep");cmd.arg("30");
        let (result,())=tokio::join!(
            bounded_ocr_child(&mut cmd,None,32,32,Duration::from_secs(4),&cancel),
            async{sleep(Duration::from_millis(100)).await;cancel.store(true,Ordering::SeqCst);}
        );
        assert_eq!(result.unwrap_err(),CANCELLED);
        cancel.store(false,Ordering::SeqCst);
        assert_eq!(good(&cancel).await.unwrap().0,b"verified\n");
        let mut cmd=Command::new("/bin/sleep");cmd.arg("30");
        assert!(timeout(Duration::from_millis(100),
            bounded_ocr_child(&mut cmd,None,32,32,Duration::from_secs(30),&cancel)).await.is_err());
        // The abandoned caller cannot release the child gate early. A next
        // observational child can proceed only after the supervisor reaps.
        assert_eq!(good(&cancel).await.unwrap().0,b"verified\n");
    }
}

fn ocr_observed_pts(stderr:&[u8],requested:f64,lo:f64,hi:f64,w:u32,h:u32)->Option<f64>{
    let text=std::str::from_utf8(stderr).ok()?;
    let mut lines=text.lines().filter(|l|l.contains("Parsed_showinfo")&&l.contains("pts_time:"));
    let line=lines.next()?;if lines.next().is_some(){return None}
    if !line.contains(&format!("s:{w}x{h}"))||!line.contains("sar:1/1"){return None}
    let v=line.split_once("pts_time:")?.1.split_whitespace().next()?.parse::<f64>().ok()?;
    (v.is_finite()&&v>=lo&&v<hi&&(v-requested).abs()<=0.15).then_some(v)
}
fn ocr_pgm_valid(data:&[u8],w:u32,h:u32)->bool{
    // FFmpeg pgm uses an uncompressed P5 header, then exact bytes. Avoid
    // passing external-format metadata or arbitrarily large images to OCR.
    let header=format!("P5
{w} {h}
255
");
    data.starts_with(header.as_bytes())&&data.len()==header.len()+w as usize*h as usize
}
/// Deterministic equivalent of the existing grayscale FFmpeg LUT. The
/// verified original PGM header is kept verbatim; only its raster changes.
fn ocr_white_overlay(image:&[u8],w:u32,h:u32)->Option<Vec<u8>>{
    if !ocr_pgm_valid(image,w,h){return None}
    let offset=image.len()-w as usize*h as usize;
    let mut result=image.to_vec();
    for pixel in &mut result[offset..]{*pixel=if *pixel>=220{0}else{255};}
    Some(result)
}
fn ocr_child_code(error:&str,decode:bool)->&'static str{
    match (decode,error){
        (true,"Optional OCR timeout")=>"decode_timeout",
        (false,"Optional OCR timeout")=>"recognizer_timeout",
        (true,"OCR output limit"|"OCR diagnostics limit")=>"decode_output_limit",
        (false,"OCR output limit"|"OCR diagnostics limit")=>"recognizer_output_limit",
        (true,_)=>"decode_child_failed",
        (false,_)=>"recognizer_child_failed",
    }
}
#[derive(Default)]
struct OcrRecoveryTimings{
    elapsed:[Duration;4], // decode, version, gray, white
    active:Option<(usize,std::time::Instant)>,
}
impl OcrRecoveryTimings{
    fn finish(&mut self){
        if let Some((slot,since))=self.active.take(){self.elapsed[slot]+=since.elapsed();}
    }
}
async fn ocr_timed<T>(clock:&mut OcrRecoveryTimings,slot:usize,job:impl std::future::Future<Output=T>)->T{
    clock.active=Some((slot,std::time::Instant::now()));
    let result=job.await;
    clock.finish();
    result
}
fn ocr_diagnostic(started:std::time::Instant,code:&'static str,phase:&'static str,decoded:usize,recognized:usize){
    ocr_diagnostic_runtime(started,code,phase,decoded,recognized,None)
}
fn ocr_diagnostic_runtime(started:std::time::Instant,code:&'static str,phase:&'static str,decoded:usize,recognized:usize,runtime:Option<&OcrRecoveryTimings>){
    if std::env::var("EG_OCR_DIAGNOSTICS").as_deref()==Ok("1"){
        // Fixed reason/phase labels, counts and monotonic elapsed only.
        // Never print paths, timestamps, raster data or recognized text.
        if let Some(t)=runtime{
            eprintln!("Optional local OCR: code={code} phase={phase} decoded={decoded} recognized={recognized} elapsed_ms={} decode_ms={} version_ms={} gray_ms={} white_ms={}",started.elapsed().as_millis(),t.elapsed[0].as_millis(),t.elapsed[1].as_millis(),t.elapsed[2].as_millis(),t.elapsed[3].as_millis());
        }else{
            eprintln!("Optional local OCR: code={code} phase={phase} decoded={decoded} recognized={recognized} elapsed_ms={}",started.elapsed().as_millis());
        }
    }
}
async fn ocr_decode_frame(path:&Path,source_aspect:f64,requested:f64,lo:f64,hi:f64,cancel:&AtomicBool)->Result<(f64,u32,u32,Vec<u8>),&'static str>{
    // Square-pixel, display-oriented coordinates, using the same original.
    // Bound the resampled display-oriented long edge.
    if !source_aspect.is_finite()||!(0.2..=5.).contains(&source_aspect)||!requested.is_finite()||requested<lo||requested>=hi{return Err("decode_geometry")}
    let (w,h)=if source_aspect>=1.{(960,(960./source_aspect).round()as u32)}else{((960.*source_aspect).round()as u32,960)};
    let mut cmd=Command::new("ffmpeg");
    cmd.args(["-hide_banner","-loglevel","info","-nostdin","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,"-ss",&format!("{requested:.6}"),"-copyts","-i"]).arg(path);
    let filter=format!("scale={w}:{h}:flags=area,setsar=1,format=gray,showinfo");
    cmd.args(["-map","0:V:0","-an","-sn","-dn","-filter_threads","1","-vf",&filter,"-frames:v","1","-threads:v","1","-f","image2pipe","-vcodec","pgm","pipe:1"]);
    let (image,err)=bounded_ocr_child(&mut cmd,None,2*1024*1024,48*1024,Duration::from_secs(3),cancel).await.map_err(|e|ocr_child_code(&e,true))?;
    let time=ocr_observed_pts(&err,requested,lo,hi,w,h).ok_or("decode_pts_unverified")?;
    if !ocr_pgm_valid(&image,w,h){return Err("decode_pgm_unverified")}
    Ok((time,w,h,image))
}
fn ocr_batch_allowed(info:&Value,aspect:f64)->bool{
    let zero=|x:&Value|x.as_str().and_then(|s|s.parse::<f64>().ok()).is_some_and(|v|v.is_finite()&&v.abs()<=1e-9);
    if !zero(&info["format"]["start_time"])||info["format"]["format_name"]!="matroska,webm"||!aspect.is_finite(){return false}
    let Some(streams)=info["streams"].as_array()else{return false};
    if streams.len()!=1{return false}
    let v=&streams[0];
    let (Some(w),Some(h))=(v["width"].as_u64(),v["height"].as_u64())else{return false};
    if w==0||h==0||w>8192||h>8192||w*h>32_000_000||(w as f64/h as f64-aspect).abs()>1e-8{return false}
    v["codec_type"]=="video"&&v["codec_name"]=="vp8"&&v["pix_fmt"]=="yuv420p"&&zero(&v["start_time"])
        &&v["sample_aspect_ratio"]=="1:1"&&v["disposition"]["attached_pic"].as_u64()==Some(0)
        &&(v["tags"]["rotate"].is_null()||v["tags"]["rotate"]=="0")
        &&(v["side_data_list"].is_null()||v["side_data_list"].as_array().is_some_and(|items|items.iter().all(|s|s["rotation"].as_i64()==Some(0))))
}
const OCR_STRATA:[f64;5]=[0.10,0.30,0.50,0.70,0.90];
fn ocr_batch_observed_pts(stderr:&[u8],requested:&[f64;5],lo:f64,hi:f64,w:u32,h:u32)->Option<[f64;5]>{
    let text=std::str::from_utf8(stderr).ok()?;
    let mut config=text.lines().filter(|l|l.contains("Parsed_showinfo")&&l.contains("config in time_base:"));
    let value=config.next()?.split_once("config in time_base:")?.1.split(',').next()?.trim();
    if config.next().is_some(){return None}
    let (num,den)=value.split_once('/')?;
    let num=num.parse::<i64>().ok()?;let den=den.parse::<i64>().ok()?;
    if !(1..=1_000_000_000).contains(&num)||!(1..=1_000_000_000).contains(&den){return None}
    let tb=num as f64/den as f64;
    let mut lines=text.lines().filter(|l|l.contains("Parsed_showinfo")&&l.contains("pts_time:"));
    let size=format!("{w}x{h}");
    let mut pts=[0.;5];let mut last_tick=None;
    for i in 0..5{
        let line=lines.next()?;
        let token=|key:&str|line.split_once(key)?.1.split_whitespace().next();
        if token(" n:")?.parse::<usize>().ok()!=Some(i)||token(" fmt:")?!="gray"||token(" sar:")?!="1/1"||token(" s:")?!=size.as_str(){return None}
        let tick=token(" pts:")?.parse::<i64>().ok()?;
        let reported=token(" pts_time:")?.parse::<f64>().ok()?;
        let t=tick as f64*tb;
        // Same six-decimal seek thresholds as the original independent
        // decodes. Integer original ticks are authoritative; showinfo's
        // printed seconds are only a corroborating rounded representation.
        let threshold=format!("{:.6}",requested[i]).parse::<f64>().ok()?;
        if tick<0||last_tick.is_some_and(|p|p>=tick)||!reported.is_finite()||!t.is_finite()
            ||(t-reported).abs()>0.001||t<lo||t>=hi||t+1e-6<threshold||(t-requested[i]).abs()>0.15
            // If an earlier selection was already at the next requested
            // threshold, independent first-frame semantics are ambiguous.
            ||i>0&&pts[i-1]+1e-6>=threshold{return None}
        pts[i]=t;last_tick=Some(tick);
    }
    if lines.next().is_some(){return None}
    Some(pts)
}
fn ocr_split_pgm_batch(data:Vec<u8>,w:u32,h:u32)->Option<Vec<Vec<u8>>>{
    if w==0||h==0||w>960||h>960{return None}
    let header=format!("P5\n{w} {h}\n255\n");
    let stride=header.len().checked_add((w as usize).checked_mul(h as usize)?)?;
    if data.len()!=stride.checked_mul(5)?{return None}
    let mut out=Vec::with_capacity(5);
    for pgm in data.chunks_exact(stride){
        if !ocr_pgm_valid(pgm,w,h){return None}
        out.push(pgm.to_vec());
    }
    Some(out)
}
async fn ocr_decode_batch(path:&Path,source_aspect:f64,lo:f64,d:f64,cancel:&AtomicBool)->Result<Vec<(f64,u32,u32,Vec<u8>)>,&'static str>{
    let hi=lo+d;
    if !source_aspect.is_finite()||!(0.2..=5.).contains(&source_aspect)||!lo.is_finite()||lo<0.
        ||!d.is_finite()||!(0.5..=7.).contains(&d)||!hi.is_finite(){return Err("decode_geometry")}
    let (w,h)=if source_aspect>=1.{(960,(960./source_aspect).round()as u32)}else{((960.*source_aspect).round()as u32,960)};
    let requested=OCR_STRATA.map(|f|lo+d*f);
    // At most five selections, one first accurate source seek and one
    // sequential original decode. selected_n increases only after a
    // selected actual frame. No fps resampling, interpolation or fallback.
    let select=requested.iter().enumerate().map(|(i,t)|format!("eq(selected_n,{i})*gte(t,{t:.6})")).collect::<Vec<_>>().join("+");
    let filter=format!("select='{select}',scale={w}:{h}:flags=area,setsar=1,format=gray,showinfo");
    let mut cmd=Command::new("ffmpeg");
    cmd.args(["-hide_banner","-loglevel","info","-nostdin","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,"-ss",&format!("{:.6}",requested[0]),"-copyts","-i"]).arg(path);
    cmd.args(["-map","0:V:0","-an","-sn","-dn","-filter_threads","1","-vf",&filter,"-frames:v","5","-fps_mode","passthrough","-threads:v","1","-f","image2pipe","-vcodec","pgm","pipe:1"]);
    // No more aggregate decode time/output than the original five children.
    let cap=5*(format!("P5\n{w} {h}\n255\n").len()+w as usize*h as usize);
    let (images,err)=bounded_ocr_child(&mut cmd,None,cap,5*48*1024,Duration::from_secs(15),cancel).await.map_err(|e|ocr_child_code(&e,true))?;
    let times=ocr_batch_observed_pts(&err,&requested,lo,hi,w,h).ok_or("decode_pts_unverified")?;
    let images=ocr_split_pgm_batch(images,w,h).ok_or("decode_pgm_unverified")?;
    Ok(times.into_iter().zip(images).map(|(t,image)|(t,w,h,image)).collect())
}
// Insert into src/footage.rs beside the existing ocr_pgm_valid helper.
// No file IO, TIFF reader, external metadata, or new dependencies.
const OCR_PAGE_COUNT:usize=5;
const OCR_PAGE_TSV_CAP:usize=64*1024;
const OCR_PAGE_TSV_ROWS:usize=512;
const OCR_TSV_HEADER:&str="level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext";
// Narrow optional YOLOX same-core OCR transport helper.
// Insert into footage.rs beside ocr_white_overlay/multipage helpers.
// Existing caller must choose padded white representation before OCR,
// only on the positive verified batch route; no retry after uncertainty.
const OCR_WHITE_BORDER:u32=16;
const OCR_PADDED_MAX_EDGE:u32=960+2*OCR_WHITE_BORDER;

fn ocr_pad_white_pgm(image:&[u8],w:u32,h:u32)->Option<Vec<u8>>{
    if !(2..=960).contains(&w)||!(2..=960).contains(&h)||!ocr_pgm_valid(image,w,h){return None}
    let n=(w as usize).checked_mul(h as usize)?;
    let pixels=&image[image.len()-n..];
    // Only the established thresholded representation is eligible, not an
    // accidental grayscale input. No pixel of the verified raster changes.
    if pixels.iter().any(|&x|x!=0&&x!=255){return None}
    let pw=w.checked_add(2*OCR_WHITE_BORDER)?;
    let ph=h.checked_add(2*OCR_WHITE_BORDER)?;
    if pw>OCR_PADDED_MAX_EDGE||ph>OCR_PADDED_MAX_EDGE{return None}
    let header=format!("P5\n{pw} {ph}\n255\n");
    let new_n=(pw as usize).checked_mul(ph as usize)?;
    let offset=header.len();
    let mut out=header.into_bytes();
    out.resize(offset.checked_add(new_n)?,255);
    for (y,row) in pixels.chunks_exact(w as usize).enumerate(){
        let at=offset+(y+OCR_WHITE_BORDER as usize)*pw as usize+OCR_WHITE_BORDER as usize;
        out[at..at+w as usize].copy_from_slice(row);
    }
    ocr_pgm_valid(&out,pw,ph).then_some(out)
}

/// Translate one already split page of a padded-white batch back to the
/// exact original source pixel coordinate system. Fail closed if ANY
/// non-page bounding box crosses the synthetic white border. No clipping,
/// invented coordinates or dropping a recognized word. OCR confidence,
/// hierarchy IDs, word order and text remain untouched.
fn ocr_unpad_white_tsv(data:&[u8],w:u32,h:u32)->Option<Vec<u8>>{
    if !(2..=960).contains(&w)||!(2..=960).contains(&h)||data.len()>OCR_PAGE_TSV_CAP{return None}
    let b=OCR_WHITE_BORDER;let pw=w.checked_add(2*b)?;let ph=h.checked_add(2*b)?;
    let text=std::str::from_utf8(data).ok()?;let mut rows=text.lines();
    if rows.next()?!=OCR_TSV_HEADER{return None}
    let mut out=String::with_capacity(data.len());
    out.push_str(OCR_TSV_HEADER);out.push('\n');
    let mut count=0usize;
    for row in rows{
        count+=1;
        if count>OCR_PAGE_TSV_ROWS||row.is_empty(){return None}
        let c=row.splitn(12,'\t').collect::<Vec<_>>();
        if c.len()!=12||c[1]!="1"{return None}
        let level=c[0].parse::<u8>().ok()?;
        if !(1..=5).contains(&level)||c[0]!=level.to_string(){return None}
        let left=c[6].parse::<u32>().ok()?;let top=c[7].parse::<u32>().ok()?;
        let bw=c[8].parse::<u32>().ok()?;let bh=c[9].parse::<u32>().ok()?;
        let conf=c[10].parse::<f64>().ok()?;
        if !conf.is_finite(){return None}
        let (x,y,ww,hh)=if level==1{
            if count!=1||c[2..8].iter().any(|v|*v!="0")||bw!=pw||bh!=ph||conf!=-1.||!c[11].is_empty(){return None}
            (0,0,w,h)
        }else{
            if count==1||bw==0||bh==0||left<b||top<b
                ||left.checked_add(bw)?>b.checked_add(w)?||top.checked_add(bh)?>b.checked_add(h)?{return None}
            // Strict hierarchy/word metadata. Existing scoped_ocr consumes
            // level5 rows only, but refuse unexpected malformed ancestry
            // rather than silently accepting a partially malformed page.
            if c[2..6].iter().any(|v|v.parse::<u32>().is_err()){return None}
            if level==5{
                if !(0.0..=100.).contains(&conf)||c[11].len()>256{return None}
            }else if conf!=-1.||!c[11].is_empty(){return None}
            (left-b,top-b,bw,bh)
        };
        // Rewrite only geometry: page width/height, or translated left/top.
        // IDs, hierarchy, confidence string, and recognized text unchanged.
        out.push_str(&c[..6].join("\t"));
        out.push_str(&format!("\t{x}\t{y}\t{ww}\t{hh}\t{}\t{}\n",c[10],c[11]));
        if out.len()>OCR_PAGE_TSV_CAP{return None}
    }
    (count>0).then(||out.into_bytes())
}

#[cfg(test)]
mod ocr_white_padding_tests{
    use super::*;
    #[test]
    fn white_padding_exact_binary_raster_and_fixed_border(){
        let mut image=b"P5\n3 2\n255\n".to_vec();
        image.extend([0,255,0,255,0,255]);
        let padded=ocr_pad_white_pgm(&image,3,2).unwrap();
        let pw=35usize;let ph=34usize;
        assert!(ocr_pgm_valid(&padded,pw as u32,ph as u32));
        let body=&padded[padded.len()-pw*ph..];
        for y in 0..ph{for x in 0..pw{
            let expected=if (16..19).contains(&x)&&(16..18).contains(&y){
                image[image.len()-6+(y-16)*3+x-16]
            }else{255};
            assert_eq!(body[y*pw+x],expected);
        }}
        let mut gray=image.clone();*gray.last_mut().unwrap()=128;
        assert!(ocr_pad_white_pgm(&gray,3,2).is_none());
        let mut malformed=image.clone();malformed.pop();
        assert!(ocr_pad_white_pgm(&malformed,3,2).is_none());
        assert!(ocr_pad_white_pgm(&image,2,3).is_none());
        assert!(ocr_pad_white_pgm(&image,961,2).is_none());
    }
    #[test]
    fn unpad_word_rows_exact_original_edges_and_refuse_uncertainty(){
        let source=format!("{OCR_TSV_HEADER}\n1\t1\t0\t0\t0\t0\t0\t0\t992\t752\t-1\t\n2\t1\t1\t0\t0\t0\t16\t16\t960\t720\t-1\t\n5\t1\t1\t1\t1\t1\t16\t16\t120\t32\t95.25\tLeft edge\n5\t1\t1\t1\t1\t2\t936\t704\t40\t32\t96.0\tRight edge\n");
        let normalized=ocr_unpad_white_tsv(source.as_bytes(),960,720).unwrap();
        let expected=format!("{OCR_TSV_HEADER}\n1\t1\t0\t0\t0\t0\t0\t0\t960\t720\t-1\t\n2\t1\t1\t0\t0\t0\t0\t0\t960\t720\t-1\t\n5\t1\t1\t1\t1\t1\t0\t0\t120\t32\t95.25\tLeft edge\n5\t1\t1\t1\t1\t2\t920\t688\t40\t32\t96.0\tRight edge\n");
        assert_eq!(normalized,expected.as_bytes());
        let check=|s:&str|ocr_unpad_white_tsv(s.as_bytes(),960,720);
        assert!(check(&source.replace("\t16\t16\t120","\t15\t16\t120")).is_none());
        assert!(check(&source.replace("\t936\t704\t40","\t937\t704\t40")).is_none());
        assert!(check(&source.replace("\t936\t704\t40","\t4294967295\t704\t40")).is_none());
        assert!(check(&source.replace("\t95.25\t","\tNaN\t")).is_none());
        assert!(check(&source.replace("\t992\t752\t","\t991\t752\t")).is_none());
        assert!(check(&source.replace("5\t1\t1","5\t2\t1")).is_none());
        assert!(check(&(source.clone()+source.lines().nth(1).unwrap())).is_none());
        let blank=format!("{OCR_TSV_HEADER}\n1\t1\t0\t0\t0\t0\t0\t0\t992\t752\t-1\t\n");
        assert!(check(&blank).is_some());
        assert!(check(OCR_TSV_HEADER).is_none());
    }
}


/// Fixed, uncompressed, little-endian TIFF containing exactly five
/// single-channel 8-bit BlackIsZero pages. Only already verified PGM
/// raster bytes enter the TIFF; no DPI, EXIF, arbitrary tags or paths.
fn ocr_tiff_five(images:&[&[u8]],w:u32,h:u32)->Option<Vec<u8>>{ocr_tiff_five_cap(images,w,h,false)}
fn ocr_tiff_five_cap(images:&[&[u8]],w:u32,h:u32,padded_white:bool)->Option<Vec<u8>>{
    let max=if padded_white{OCR_PADDED_MAX_EDGE}else{960};
    if images.len()!=OCR_PAGE_COUNT||!(2..=max).contains(&w)||!(2..=max).contains(&h)
        ||images.iter().any(|img|!ocr_pgm_valid(img,w,h)){return None}
    const TAGS:usize=10;
    const IFD_BYTES:usize=2+TAGS*12+4;
    const FIRST_IFD:usize=8;
    const STRIP_START:usize=FIRST_IFD+IFD_BYTES*OCR_PAGE_COUNT;
    let pixels=(w as usize).checked_mul(h as usize)?;
    let stride=pixels.checked_add(1)?&!1usize; // word-aligned strip starts
    let total=STRIP_START.checked_add(stride.checked_mul(OCR_PAGE_COUNT)?)?;
    if total>5*(max as usize)*(max as usize)+1024{return None}
    let mut out=Vec::with_capacity(total);
    out.extend_from_slice(b"II");
    out.extend_from_slice(&42u16.to_le_bytes());
    out.extend_from_slice(&(FIRST_IFD as u32).to_le_bytes());
    for i in 0..OCR_PAGE_COUNT{
        let at=FIRST_IFD+i*IFD_BYTES;
        if out.len()!=at{return None}
        let strip=u32::try_from(STRIP_START+i*stride).ok()?;
        let next=if i+1==OCR_PAGE_COUNT{0}else{u32::try_from(at+IFD_BYTES).ok()?};
        // All entries are sorted and fit their inline 4-byte value field.
        // SHORT values occupy the low two bytes; all others use LONG.
        let entries:[
            (u16,u16,u32);TAGS
        ]=[
            (256,4,w), // ImageWidth
            (257,4,h), // ImageLength
            (258,3,8), // BitsPerSample
            (259,3,1), // Compression: none
            (262,3,1), // PhotometricInterpretation: BlackIsZero
            (273,4,strip), // StripOffsets
            (277,3,1), // SamplesPerPixel
            (278,4,h), // RowsPerStrip: exactly one full page strip
            (279,4,u32::try_from(pixels).ok()?), // StripByteCounts
            (284,3,1), // PlanarConfiguration: chunky
        ];
        out.extend_from_slice(&(TAGS as u16).to_le_bytes());
        for (tag,kind,value) in entries{
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&kind.to_le_bytes());
            out.extend_from_slice(&1u32.to_le_bytes()); // exactly one value
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&next.to_le_bytes());
    }
    if out.len()!=STRIP_START{return None}
    for img in images{
        out.extend_from_slice(&img[img.len()-pixels..]); // exact verified PGM bytes
        if stride>pixels{out.push(0)}
    }
    (out.len()==total).then_some(out)
}

/// Require one positive, exact level-1 page geometry row before any
/// subrows, strictly ordered pages 1..=5. Never infer an empty page from
/// missing OCR output. Normalize only the page_num field; leave all text,
/// geometry, confidence, hierarchy, and row order for the existing parser.
fn ocr_split_five_tsv(data:&[u8],w:u32,h:u32)->Option<Vec<Vec<u8>>>{ocr_split_five_tsv_cap(data,w,h,false)}
fn ocr_split_five_tsv_cap(data:&[u8],w:u32,h:u32,padded_white:bool)->Option<Vec<Vec<u8>>>{
    let max=if padded_white{OCR_PADDED_MAX_EDGE}else{960};
    if !(2..=max).contains(&w)||!(2..=max).contains(&h)||data.len()>OCR_PAGE_COUNT*OCR_PAGE_TSV_CAP{return None}
    let text=std::str::from_utf8(data).ok()?;
    let mut rows=text.lines();
    if rows.next()?!=OCR_TSV_HEADER{return None}
    let mut pages:Vec<Vec<u8>>=Vec::with_capacity(OCR_PAGE_COUNT);
    let mut count=0usize;
    for row in rows{
        if row.is_empty(){return None}
        let c=row.splitn(12,'\t').collect::<Vec<_>>();
        if c.len()!=12{return None}
        let level=c[0].parse::<u8>().ok()?;
        let page=c[1].parse::<usize>().ok()?;
        if !(1..=5).contains(&level)||c[0]!=level.to_string()||c[1]!=page.to_string()
            ||!(1..=OCR_PAGE_COUNT).contains(&page){return None}
        if level==1{
            if page!=pages.len()+1||c[2..8].iter().any(|x|*x!="0")
                ||c[8].parse::<u32>().ok()!=Some(w)||c[9].parse::<u32>().ok()!=Some(h)
                ||c[10].parse::<f64>().ok()!=Some(-1.)||!c[11].is_empty(){return None}
            let mut p=Vec::with_capacity(1024);
            p.extend_from_slice(OCR_TSV_HEADER.as_bytes());p.push(b'\n');
            pages.push(p);
            count=0;
        }else if page!=pages.len(){return None}
        count+=1;
        if count>OCR_PAGE_TSV_ROWS{return None}
        let out=pages.last_mut()?;
        // Exact input row minus page number, plus canonical "1".
        // Construct only from the fixed first two TSV columns, preserving
        // trailing text verbatim (even text containing further tabs).
        let (_,rest)=row.split_once('\t')?;
        let (_,tail)=rest.split_once('\t')?;
        let added=c[0].len().checked_add(3)?.checked_add(tail.len())?.checked_add(1)?;
        if out.len().checked_add(added)?>OCR_PAGE_TSV_CAP{return None}
        out.extend_from_slice(c[0].as_bytes());out.extend_from_slice(b"\t1\t");
        out.extend_from_slice(tail.as_bytes());out.push(b'\n');
    }
    (pages.len()==OCR_PAGE_COUNT).then_some(pages)
}

// Only the verified local recognizer version used in the actual identical-TSV
// tests may use the optional multipage route. Other versions keep independent
// page recognition; no retry/fallback after a chosen batch fails.
async fn ocr_multipage_supported(cancel:&AtomicBool)->bool{
 let mut cmd=Command::new("/usr/bin/tesseract");cmd.arg("--version");
 let Ok((out,err))=bounded_ocr_child(&mut cmd,None,8*1024,4*1024,Duration::from_secs(2),cancel).await else{return false};
 err.is_empty()&&std::str::from_utf8(&out).ok().and_then(|s|s.lines().next())==Some("tesseract 5.5.0")
}
fn ocr_multipage_diagnostics_valid(bytes:&[u8])->bool{
 let Ok(s)=std::str::from_utf8(bytes)else{return false};let mut page=0;
 for line in s.lines(){let line=line.trim();if line.is_empty(){continue}
  if let Some(n)=line.strip_prefix("Page "){if n.parse::<usize>().ok()!=Some(page+1)||page>=OCR_PAGE_COUNT{return false}page+=1;continue}
  if page==0{return false}
  if let Some(n)=line.strip_prefix("Estimating resolution as "){if n.parse::<u32>().ok().is_some_and(|n|n>0&&n<=10000){continue}}
  if line=="Empty page!!"{continue}
  return false // includes unknown option, decoder warnings or other uncertainty
 }
 page==OCR_PAGE_COUNT
}
// Optional recovery alone may rebalance the already permitted 2*10s
// recognition envelope. Reserve five seconds for the mandatory second
// representation; no child may borrow more than five seconds. Time spent
// decoding, preparing images or parsing never expands the 25s outer cap.
fn ocr_recovery_recognition_budget(available:Duration,elapsed:Duration,white:bool)->Option<Duration>{
 let left=available.min(Duration::from_secs(20)).checked_sub(elapsed)?;
 let left=if white{left}else{left.checked_sub(Duration::from_secs(5))?};
 let deadline=left.min(Duration::from_secs(15));
 (!deadline.is_zero()).then_some(deadline)
}
async fn ocr_recognize_five(images:&[&[u8]],w:u32,h:u32,cancel:&AtomicBool)->Result<Vec<Vec<u8>>,&'static str>{ocr_recognize_five_impl(images,w,h,false,Duration::from_secs(10),cancel).await}
async fn ocr_recognize_five_impl(images:&[&[u8]],w:u32,h:u32,padded_white:bool,deadline:Duration,cancel:&AtomicBool)->Result<Vec<Vec<u8>>,&'static str>{
 if deadline.is_zero()||deadline>Duration::from_secs(15){return Err("recognizer_budget_exhausted")}
 let tiff=if padded_white{ocr_tiff_five_cap(images,w,h,true)}else{ocr_tiff_five(images,w,h)}.ok_or("multipage_raster_unverified")?;
 let mut cmd=Command::new("/usr/bin/tesseract");
 // Both documented adaptive-classifier switches were verified supported in
 // the exact local version. No image may see another image's learned state.
 cmd.args(["stdin","stdout","-l","eng","--psm","11","-c","classify_enable_learning=0","-c","classify_enable_adaptive_matcher=0","tsv"]);
 let (tsv,err)=bounded_ocr_child(&mut cmd,Some(tiff),OCR_PAGE_COUNT*OCR_PAGE_TSV_CAP,OCR_PAGE_COUNT*16*1024,deadline,cancel).await.map_err(|e|ocr_child_code(&e,false))?;
 if !ocr_multipage_diagnostics_valid(&err){return Err("multipage_diagnostics_unverified")}
 if padded_white{ocr_split_five_tsv_cap(&tsv,w,h,true)}else{ocr_split_five_tsv(&tsv,w,h)}.ok_or("multipage_tsv_unverified")
}
async fn ocr_recognize_padded_white(images:&[&[u8]],w:u32,h:u32,deadline:Duration,cancel:&AtomicBool)->Result<Vec<Vec<u8>>,&'static str>{
 if images.len()!=OCR_PAGE_COUNT{return Err("padded_white_raster_unverified")}
 let padded=images.iter().map(|img|ocr_pad_white_pgm(img,w,h)).collect::<Option<Vec<_>>>().ok_or("padded_white_raster_unverified")?;
 let refs=padded.iter().map(Vec::as_slice).collect::<Vec<_>>();
 let normalized=ocr_recognize_five_impl(&refs,w+2*OCR_WHITE_BORDER,h+2*OCR_WHITE_BORDER,true,deadline,cancel).await?;
 normalized.iter().map(|tsv|ocr_unpad_white_tsv(tsv,w,h)).collect::<Option<Vec<_>>>().ok_or("padded_white_geometry_unverified")
}
#[cfg(test)]
mod ocr_multipage_tests{
    use super::*;
    fn pgm(w:u32,h:u32,seed:u8)->Vec<u8>{
        let mut v=format!("P5\n{w} {h}\n255\n").into_bytes();
        v.extend((0..w*h).map(|i|seed.wrapping_add(i as u8)));v
    }
    fn word_tsv(page:usize)->String{
        format!("1\t{page}\t0\t0\t0\t0\t0\t0\t960\t720\t-1\t\n5\t{page}\t1\t1\t1\t1\t2\t3\t10\t10\t95.0\tword\t{page}\n")
    }
    fn tsv()->String{
        let mut s=format!("{OCR_TSV_HEADER}\n");
        for p in 1..=5{s.push_str(&word_tsv(p));}s
    }
    #[test]
    fn multipage_diagnostics_requires_all_pages_and_no_unknown_options(){
        let ok=b"Page 1\nEstimating resolution as 70\nPage 2\nPage 3\nEmpty page!!\nPage 4\nPage 5\n";
        assert!(ocr_multipage_diagnostics_valid(ok));assert!(!ocr_multipage_diagnostics_valid(b"Page 1\nPage 2\nPage 3\nPage 4\n"));
        assert!(!ocr_multipage_diagnostics_valid(b"Could not set option: foo\nPage 1\nPage 2\nPage 3\nPage 4\nPage 5\n"));
        assert!(!ocr_multipage_diagnostics_valid(b"Page 1\nPage 2\nPage 2\nPage 4\nPage 5\n"));
        assert!(!ocr_multipage_diagnostics_valid(b"Page 1\nPage 2\nPage 3\nPage 4\nPage 5\nPage 6\n"));
    }
    #[test]
    fn five_page_tiff_exact_rasters_and_no_extra_metadata(){
        let input=(0..5).map(|i|pgm(3,3,i*13)).collect::<Vec<_>>();
        let refs=input.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let t=ocr_tiff_five(&refs,3,3).unwrap();
        let u16at=|i:usize|u16::from_le_bytes(t[i..i+2].try_into().unwrap());
        let u32at=|i:usize|u32::from_le_bytes(t[i..i+4].try_into().unwrap())as usize;
        assert_eq!(&t[..4],b"II*\0");
        let mut offset=u32at(4);let mut last_raster=0;
        for (i,img) in input.iter().enumerate(){
            assert_eq!(u16at(offset),10);
            let entries=(0..10).map(|j|{
                let at=offset+2+j*12;
                assert_eq!(u32at(at+4),1);
                (u16at(at),u16at(at+2),u32at(at+8))
            }).collect::<Vec<_>>();
            assert_eq!(entries.iter().map(|e|e.0).collect::<Vec<_>>(),[256,257,258,259,262,273,277,278,279,284]);
            let strip=entries[5].2;
            assert_eq!(strip%2,0);
            assert_eq!(entries[8].2,9);
            assert_eq!(&t[strip..strip+9],&img[img.len()-9..]);
            assert!(strip>last_raster);last_raster=strip;
            offset=u32at(offset+2+10*12);
            assert_eq!(offset==0,i==4);
        }
        assert_eq!(t.len(),last_raster+10);
        assert!(ocr_tiff_five(&refs[..4],3,3).is_none());
        assert!(ocr_tiff_five(&refs,2,3).is_none());
        let mut corrupt=input[0].clone();corrupt.pop();
        let mut invalid=refs.clone();invalid[0]=&corrupt;
        assert!(ocr_tiff_five(&invalid,3,3).is_none());
        let mut extra=input[0].clone();extra.push(0);
        invalid[0]=&extra;assert!(ocr_tiff_five(&invalid,3,3).is_none());
    }
    #[test]
    fn normalized_tsv_preserves_rows_and_checks_all_page_headers(){
        let input=tsv();
        let pages=ocr_split_five_tsv(input.as_bytes(),960,720).unwrap();
        assert_eq!(pages.len(),5);
        for (i,page) in pages.iter().enumerate(){
            let p=i+1;
            let expected=format!("{OCR_TSV_HEADER}\n1\t1\t0\t0\t0\t0\t0\t0\t960\t720\t-1\t\n5\t1\t1\t1\t1\t1\t2\t3\t10\t10\t95.0\tword\t{p}\n");
            assert_eq!(page,expected.as_bytes());
        }
        let check=|s:&str|ocr_split_five_tsv(s.as_bytes(),960,720);
        assert!(check(&input.replace(&word_tsv(3),"")).is_none());
        assert!(check(&input.replace(&word_tsv(3),&word_tsv(2))).is_none());
        assert!(check(&(input.clone()+&word_tsv(6))).is_none());
        assert!(check(&input.replace("1\t3\t0\t0","1\t3\t1\t0")).is_none());
        assert!(check(&input.replace("960\t720\t-1","960\t721\t-1")).is_none());
        assert!(check(&input.replace("5\t3\t1","5\t2\t1")).is_none());
        assert!(check(&input.replace("1\t3\t0\t0","2\t3\t0\t0")).is_none());
        assert!(check(&input.replace("word\t3",&"x".repeat(64*1024))).is_none());
        // Blank pages are valid only with positive complete level-1 rows.
        let mut blank=format!("{OCR_TSV_HEADER}\n");
        for p in 1..=5{blank.push_str(&format!("1\t{p}\t0\t0\t0\t0\t0\t0\t960\t720\t-1\t\n"));}
        assert_eq!(check(&blank).unwrap().len(),5);
    }
}

fn ocr_recognizer_budget(verified_batch:bool)->Duration{Duration::from_secs(if verified_batch{4}else{2})}
async fn ocr_recognize_frame(image:Vec<u8>,verified_batch:bool,cancel:&AtomicBool)->Result<Vec<u8>,&'static str>{
    let mut ocr=Command::new("/usr/bin/tesseract");
    ocr.args(["stdin","stdout","-l","eng","--psm","11","tsv"]);
    let (tsv,_)=bounded_ocr_child(&mut ocr,Some(image),64*1024,16*1024,ocr_recognizer_budget(verified_batch),cancel).await.map_err(|e|ocr_child_code(&e,false))?;
    Ok(tsv)
}
// Return a positive veto only from actual, time-correlated OCR boxes.
// A missing executable, unreadable script, malformed output or timeout is
// explicitly unverified, not a statement that no text occurs in the shot.
async fn scoped_text_veto(path:&Path,info:&Value,source_aspect:f64,target:f64,lo:f64,d:f64,fps:u32,verified:&crate::subject_track::VerifiedShot,cancel:&AtomicBool)->Result<Option<bool>,String>{
    scoped_text_veto_with_aperture(path,info,source_aspect,lo,d,|t|verified.aperture_at_time(source_aspect,target,lo,d,fps,t),cancel).await
}
// Optional stronger same-core detector uses the fixed non-destructive white
// border representation upfront, never as a retry around an OCR failure.
async fn scoped_text_veto_optional_recovery(path:&Path,info:&Value,source_aspect:f64,target:f64,lo:f64,d:f64,fps:u32,verified:&crate::subject_track::VerifiedShot,cancel:&AtomicBool)->Result<Option<bool>,String>{
    scoped_text_veto_with_aperture_mode(path,info,source_aspect,lo,d,|t|verified.aperture_at_time(source_aspect,target,lo,d,fps,t),true,cancel).await
}
async fn scoped_text_veto_with_aperture(path:&Path,info:&Value,source_aspect:f64,lo:f64,d:f64,aperture:impl FnMut(f64)->Option<crate::detection::Box2>,cancel:&AtomicBool)->Result<Option<bool>,String>{
    scoped_text_veto_with_aperture_mode(path,info,source_aspect,lo,d,aperture,false,cancel).await
}
async fn scoped_text_veto_with_aperture_mode(path:&Path,info:&Value,source_aspect:f64,lo:f64,d:f64,mut aperture:impl FnMut(f64)->Option<crate::detection::Box2>,pad_white:bool,cancel:&AtomicBool)->Result<Option<bool>,String>{
    stopped(cancel)?;
    let started=std::time::Instant::now();
    if !Path::new("/usr/bin/tesseract").is_file(){ocr_diagnostic(started,"recognizer_missing","preflight",0,0);return Ok(None)}
    let near_zero=|x:&Value|x.as_str().and_then(|v|v.parse::<f64>().ok()).is_some_and(|v|v.is_finite()&&v.abs()<=0.001);
    if !near_zero(&info["format"]["start_time"])||!info["streams"].as_array().is_some_and(|s|s.len()==1&&near_zero(&s[0]["start_time"]))||d<0.5||d>7.||!lo.is_finite()||lo<0.{
        ocr_diagnostic(started,"scope_unverified","preflight",0,0);return Ok(None)
    }
    let mut decoded=0usize;let mut recognized=0usize;let mut phase="decode_gray";
    let mut runtime=OcrRecoveryTimings::default();
    let job=async{
        let mut samples=Vec::with_capacity(10);
        // Keep exactly five already verified grayscale images; the second
        // fixed luminance representation reuses each actual PTS, not a
        // duplicate seek. Long edge 960 bounds the cache to <4.7 MiB.
        let mut batched=if ocr_batch_allowed(info,source_aspect){
            phase="decode_gray_batch";
            // For an eligible batch, failure stays unverified. Never
            // retry with weaker or duplicate independent observations.
            let actual=if pad_white{ocr_timed(&mut runtime,0,ocr_decode_batch(path,source_aspect,lo,d,cancel)).await?}
                else{ocr_decode_batch(path,source_aspect,lo,d,cancel).await?};
            decoded=actual.len();
            // Positive source batch and known local version only. Preserve
            // all same five gray + five independently transformed observations.
            let supported=if pad_white{
                phase="recognizer_version";ocr_timed(&mut runtime,1,ocr_multipage_supported(cancel)).await
            }else{ocr_multipage_supported(cancel).await};
            if supported{
                let (_,w,h,_)=actual.first().ok_or("decode_pgm_unverified")?;let (w,h)=(*w,*h);
                if actual.len()!=OCR_PAGE_COUNT||actual.iter().any(|(_,a,b,_)|*a!=w||*b!=h){return Err("multipage_geometry_unverified")}
                phase="recognize_gray_multipage";
                let images=actual.iter().map(|(_,_,_,p)|p.as_slice()).collect::<Vec<_>>();
                let recognition_started=std::time::Instant::now();
                let recognition_available=Duration::from_secs(25).saturating_sub(started.elapsed()).min(Duration::from_secs(20));
                let normalized=if pad_white{
                    let deadline=ocr_recovery_recognition_budget(recognition_available,recognition_started.elapsed(),false).ok_or("recognizer_budget_exhausted")?;
                    timeout(deadline,ocr_timed(&mut runtime,2,ocr_recognize_five_impl(&images,w,h,false,deadline,cancel))).await.map_err(|_|"recognizer_timeout")??
                }else{ocr_recognize_five(&images,w,h,cancel).await?};
                if normalized.len()!=OCR_PAGE_COUNT{return Err("multipage_tsv_unverified")}
                for ((t,_,_,_),tsv) in actual.iter().zip(&normalized){
                    let frame=crate::scoped_ocr::parse_tsv(tsv,w,h,*t).ok_or("tsv_unverified")?;
                    recognized+=1;samples.push(frame);
                }
                phase="corroborate_gray";
                let observed=crate::scoped_ocr::corroborated_boxes(&samples);
                if crate::scoped_ocr::would_cut_text(&observed,&mut aperture).ok_or("aperture_unverified")?{return Ok::<bool,&'static str>(true)}
                drop(normalized);drop(images);
                phase="white_overlay";
                let mut times=Vec::with_capacity(OCR_PAGE_COUNT);let mut whites=Vec::with_capacity(OCR_PAGE_COUNT);
                for (t,w,h,image) in actual{times.push(t);whites.push(ocr_white_overlay(&image,w,h).ok_or("overlay_pgm_unverified")?)}
                phase=if pad_white{"recognize_white_multipage_padded"}else{"recognize_white_multipage"};
                let refs=whites.iter().map(Vec::as_slice).collect::<Vec<_>>();
                let normalized=if pad_white{
                    let deadline=ocr_recovery_recognition_budget(recognition_available,recognition_started.elapsed(),true).ok_or("recognizer_budget_exhausted")?;
                    timeout(deadline,ocr_timed(&mut runtime,3,ocr_recognize_padded_white(&refs,w,h,deadline,cancel))).await.map_err(|_|"recognizer_timeout")??
                }else{ocr_recognize_five(&refs,w,h,cancel).await?};
                if normalized.len()!=OCR_PAGE_COUNT{return Err("multipage_tsv_unverified")}
                for (t,tsv) in times.into_iter().zip(&normalized){
                    let frame=crate::scoped_ocr::parse_tsv(tsv,w,h,t).ok_or("tsv_unverified")?;
                    recognized+=1;samples.push(frame);
                }
                if pad_white&&recognition_started.elapsed()>recognition_available{return Err("recognizer_budget_exhausted")}
                phase=if pad_white{"corroborate_white_padded"}else{"corroborate_white_multipage"};
                let observed=crate::scoped_ocr::corroborated_boxes(&samples);
                return crate::scoped_ocr::would_cut_text(&observed,&mut aperture).ok_or("aperture_unverified")
            }
            Some(actual.into_iter())
        }else{None};
        let verified_batch=batched.is_some();
        let mut original_frames=Vec::with_capacity(5);
        for f in OCR_STRATA{
            let (t,w,h,image)=match &mut batched{
                Some(it)=>it.next().ok_or("decode_pgm_unverified")?,
                None=>{
                    phase="decode_gray";
                    let actual=if pad_white{ocr_timed(&mut runtime,0,ocr_decode_frame(path,source_aspect,lo+d*f,lo,lo+d,cancel)).await?}
                        else{ocr_decode_frame(path,source_aspect,lo+d*f,lo,lo+d,cancel).await?};
                    decoded+=1;actual
                }
            };
            phase="recognize_gray";
            let tsv=if pad_white{ocr_timed(&mut runtime,2,ocr_recognize_frame(image.clone(),verified_batch,cancel)).await?}
                else{ocr_recognize_frame(image.clone(),verified_batch,cancel).await?};
            let frame=crate::scoped_ocr::parse_tsv(&tsv,w,h,t).ok_or("tsv_unverified")?;
            recognized+=1;
            samples.push(frame);
            original_frames.push((t,w,h,image));
        }
        phase="corroborate_gray";
        let observed=crate::scoped_ocr::corroborated_boxes(&samples);
        if crate::scoped_ocr::would_cut_text(&observed,&mut aperture).ok_or("aperture_unverified")?{
            return Ok::<bool,&'static str>(true)
        }
        // Preserve the original combined corroboration across both
        // luminance passes. Consume the cache as the second pass progresses; no second source
        // frame seek, no additional decoded image retained.
        for (t,w,h,image) in original_frames{
            phase="white_overlay";
            let white=ocr_white_overlay(&image,w,h).ok_or("overlay_pgm_unverified")?;
            drop(image);
            phase="recognize_white";
            let tsv=if pad_white{ocr_timed(&mut runtime,3,ocr_recognize_frame(white,verified_batch,cancel)).await?}
                else{ocr_recognize_frame(white,verified_batch,cancel).await?};
            let frame=crate::scoped_ocr::parse_tsv(&tsv,w,h,t).ok_or("tsv_unverified")?;
            recognized+=1;
            samples.push(frame);
        }
        phase="corroborate_white";
        let observed=crate::scoped_ocr::corroborated_boxes(&samples);
        crate::scoped_ocr::would_cut_text(&observed,&mut aperture).ok_or("aperture_unverified")
    };
    // One bounded five-frame decode (or five legacy decodes), at most two
    // multi-page recognizers for the verified route, or unchanged individual
    // recognizers. Base remains 10s each; optional recovery shares the same
    // existing 20s recognition envelope, never expands the 25s aggregate.
    // On chosen batch failure never retry or infer clear.
    let checked=timeout(Duration::from_secs(25),job).await;
    // On an outer deadline the active future was dropped before its timing
    // helper returned. Finish the active monotonic measurement here.
    runtime.finish();
    stopped(cancel)?;
    let timing=pad_white.then_some(&runtime);
    match checked{
        Ok(Ok(v))=>{ocr_diagnostic_runtime(started,if v{"text_veto"}else{"verified_clear"},phase,decoded,recognized,timing);Ok(Some(v))},
        Ok(Err(code))=>{ocr_diagnostic_runtime(started,code,phase,decoded,recognized,timing);Ok(None)},
        Err(_)=>{ocr_diagnostic_runtime(started,"aggregate_timeout",phase,decoded,recognized,timing);Ok(None)},
    }
}
/// Narrow opt-in local macro/plant framing. Saliency alone never identifies
/// a subject; each exact original interval must retain the observed mask and
/// pass the existing local source-text veto. No model install or download.
fn narrow_saliency_brief(brief:&str)->bool{
    let tokens=brief.to_ascii_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|s|!s.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let query=format!(" {} ",tokens.join(" "));
    let has=|p:&str|query.contains(&format!(" {p} "));
    crate::visual::permits_automatic_fit(brief)&&crate::detection::class_for_brief(brief).is_none()&&!crate::semantic::scoped_broad_outdoor_request(brief)&&
        ["macro","plant","plants","flower","flowers","seedling","seedlings","blossom","blossoms"].iter().any(|p|has(p))&&
        !["landscape","wide","establishing","full context","keep entire","no crop","do not crop","people","person","human","portrait","adventure","climbing","surfing","cycling","rider","athlete","football","sport","sports","equipment","vehicle","motorcycle","bicycle","bike","bikes","machinery","plantation"].iter().any(|p|has(p))
}
pub async fn scoped_saliency_panel(root:&Path,asset:&Asset,start:u32,frames:u32,fps:u32,brief:&str,cancel:&AtomicBool)->Result<Option<crate::saliency_fit::SaliencyProof>,String>{
    stopped(cancel)?;
    if ["EG_SALIENCY_PYTHON","EG_SALIENCY_HELPER","EG_SALIENCY_MODEL"].iter().any(|k|std::env::var_os(k).is_none()){return Ok(None)}
    if !narrow_saliency_brief(brief)||!matches!(fps,24|25|30)||frames<(fps*3).div_ceil(2)||frames>fps*6{return Ok(None)}
    let path=source_path_for_mode(root,asset,true)?;
    let initial=std::fs::symlink_metadata(&path).map_err(|_|"Original saliency source unavailable")?;
    let info=match metadata(&path,cancel).await{
        Ok(v)=>v,
        Err(_)=>{
            stopped(cancel)?;
            let current=source_path_for_mode(root,asset,true)?;
            if current!=path||!std::fs::symlink_metadata(&current).is_ok_and(|m|crate::native_original::same_identity(&initial,&m)){
                return Err("Original saliency source changed during analysis; reimport it".into());
            }
            // Optional re-probe failure must not discard a valid baseline.
            return Ok(None)
        }
    };
    let Some(stream)=info["streams"].as_array().filter(|s|s.len()==1).and_then(|s|s.first()).filter(|v|v["codec_type"]=="video")else{return Ok(None)};
    let Ok(aspect)=display_aspect(&info)else{return Ok(None)};
    let Ok(duration)=crate::proxy::video_duration(&info)else{return Ok(None)};let duration=duration.min(asset.duration);
    let lo=start as f64/fps as f64;let d=frames as f64/fps as f64;
    if lo+d>duration+1e-6||!duration.is_finite()||duration>30.1||aspect<1.05{return Ok(None)}
    let checked=async{
        let Ok(bytes)=crate::saliency_runtime::infer(&path,start,frames,fps,cancel).await? else{return Ok::<_,String>(None)};
        let Ok(e)=serde_json::from_slice::<crate::saliency_fit::SaliencySamples>(&bytes)else{return Ok(None)};
        if stream["width"].as_u64()!=Some(e.width as u64)||stream["height"].as_u64()!=Some(e.height as u64){return Ok(None)}
        let Some(proof)=crate::saliency_fit::verify_panel(&e,start,frames,fps,aspect)else{return Ok(None)};
        let [l,t,r,b]=proof.aperture();let rect=crate::detection::Box2{l,t,r,b};
        if scoped_text_veto_with_aperture(&path,&info,aspect,lo,d,|_|Some(rect),cancel).await?!=Some(false){return Ok(None)}
        Ok(Some(proof))
    }.await;
    stopped(cancel)?;
    let final_path=source_path_for_mode(root,asset,true)?;
    if final_path!=path||!std::fs::symlink_metadata(&final_path).is_ok_and(|m|crate::native_original::same_identity(&initial,&m)){
        return Err("Original saliency source changed during analysis; reimport it".into());
    }
    checked
}
async fn video_samples(path:&Path,duration:f64,cancel:&AtomicBool)->Result<Vec<u8>,String>{
    // Decode the actual first non-attached video stream once. Sampling is
    // deliberately low resolution and limited even for a long input.
    let rate=(MAX_SAMPLES as f64/duration).min(2.).max(1./duration);
    let mut cmd=ffmpeg(path);
    cmd.args(["-map","0:V:0","-an","-sn","-dn","-filter_threads","1","-t",&format!("{duration:.6}"),
       "-vf",&format!("fps=fps={rate:.8}:start_time=0,scale={SIDE}:{SIDE}:flags=area,format=gray"),
       "-frames:v",&MAX_SAMPLES.to_string(),"-pix_fmt","gray","-threads:v","1","-f","rawvideo","pipe:1"]);
    let data=bounded(&mut cmd,MAX_SAMPLES*PIXELS,Duration::from_secs(60),cancel,"Footage pixel sampling").await?;
    let n=data.len()/PIXELS;
    // FFmpeg resampling can differ by a sample at the end. Reject materially
    // incomplete decode rather than assigning late time windows guessed pixels.
    if data.len()%PIXELS!=0 || n==0 || n+2< (duration*rate).floor() as usize{
        return Err("Original video did not produce a complete bounded sample sequence".into());
    }
    Ok(data)
}
async fn audio_samples(path:&Path,duration:f64,cancel:&AtomicBool)->Result<Vec<u8>,String>{
    let mut cmd=ffmpeg(path);
    cmd.args(["-map","0:a:0","-vn","-sn","-dn","-t",&format!("{duration:.6}"),"-ac","1",
       "-af","aresample=2000:async=1:first_pts=0","-ar",&AUDIO_RATE.to_string(),"-f","s16le","pipe:1"]);
    let cap=((duration*AUDIO_RATE as f64).ceil() as usize+1024)*2;
    bounded(&mut cmd,cap,Duration::from_secs(24),cancel,"Footage audio-energy sampling").await
}
fn frame_quality(frame:&[u8])->f64{
    let n=frame.len() as f64;
    let mean=frame.iter().map(|&x|x as f64/255.).sum::<f64>()/n;
    let std=(frame.iter().map(|&x|(x as f64/255.-mean).powi(2)).sum::<f64>()/n).sqrt();
    let mut edges=0u64;let mut count=0u64;
    for y in 0..SIDE {for x in 0..SIDE{
        let k=y*SIDE+x;
        if x+1<SIDE{edges+=frame[k].abs_diff(frame[k+1]) as u64;count+=1;}
        if y+1<SIDE{edges+=frame[k].abs_diff(frame[k+SIDE]) as u64;count+=1;}
    }}
    let grad=edges as f64/(count as f64*255.);
    // Low signal/excessively bright, detail-poor images are less useful
    // for this generic selection. Darkness/texture can also be intentional.
    let light=((mean-0.035)/0.14).clamp(0.,1.)*((0.98-mean)/0.14).clamp(0.,1.);
    let detail=0.65*((grad-0.003)/0.045).clamp(0.,1.)+0.35*((std-0.01)/0.12).clamp(0.,1.);
    light*(0.25+0.75*detail)
}
/// Conservative grayscale evidence for a sparse, two-band static opening
/// card. This is NOT OCR or a generic darkness/scene classifier.
fn sparse_title_card(frame:&[u8])->bool{
    if frame.len()!=PIXELS{return false}
    let mut dark=0usize;let mut bright=0usize;let mut rows=[0usize;SIDE];
    let(mut xmin,mut ymin,mut xmax,mut ymax)=(SIDE,SIDE,0usize,0usize);
    for (i,&v) in frame.iter().enumerate(){
        if v<=12{dark+=1;}
        if v>=60{
            bright+=1;let x=i%SIDE;let y=i/SIDE;
            rows[y]+=1;xmin=xmin.min(x);xmax=xmax.max(x);ymin=ymin.min(y);ymax=ymax.max(y);
        }
    }
    let n=PIXELS as f64;
    if (dark as f64)/n<0.95||!(0.003..=0.06).contains(&(bright as f64/n))
        ||xmin<SIDE/8||xmax>=SIDE-SIDE/8||ymin<SIDE/5||ymax>=SIDE-SIDE/5
        ||xmax-xmin+1<8||ymax-ymin+1>24{return false}
    // Distinct horizontal rows of mostly central bright glyph-like pixels.
    // A single small central light, moving darkness or full-frame fade is
    // not enough. Require two runs separated by >=2 mostly-dark rows.
    let mut bands=Vec::new();let mut y=0;
    while y<SIDE{
        if rows[y]<2{y+=1;continue}
        let start=y;while y<SIDE&&rows[y]>=2{y+=1}
        if y-start>=2{
            let mut columns=[false;SIDE];let mut points=0usize;
            for row in start..y{for x in 0..SIDE{if frame[row*SIDE+x]>=60{columns[x]=true;points+=1;}}}
            if points>=10&&columns.iter().filter(|&&x|x).count()>=8{bands.push((start,y));}
        }
    }
    bands.windows(2).any(|w|w[1].0>=w[0].1+2)
}
fn static_same_title(a:&[u8],b:&[u8])->bool{
    if a.len()!=PIXELS||b.len()!=PIXELS{return false}
    let (diff,masks)=a.iter().zip(b).fold((0u64,0usize),|(sum,mask),(&x,&y)|(sum+x.abs_diff(y)as u64,mask+usize::from((x>=60)!=(y>=60))));
    diff as f64/(PIXELS as f64*255.)<=0.003 && masks as f64/PIXELS as f64<=0.002
}
fn keep_reference_opening(brief:&str)->bool{
    let lower=brief.to_lowercase();
    ["keep intro","keep the intro","keep opening","keep the opening","preserve intro","preserve the intro",
     "keep title","keep the title","preserve title","preserve the title","keep credits","keep the credits",
     "preserve credits","preserve the credits","keep all footage","uncut","full length","full-length","no cuts","entire video"]
        .iter().any(|phrase|lower.contains(phrase))
}
fn opening_trim_allowed(brief:Option<&str>,has_audio:bool,reference:bool,protected:&[(u32,u32,f64)],trim:u32)->bool{
    reference&&!has_audio&&brief.is_some_and(|b|!keep_reference_opening(b))
        &&!protected.iter().any(|&(lo,hi,_)|hi>0&&lo<trim)
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct IntroTrim{skip_samples:usize,card_end_frame:u32,trim_frames:u32}
#[derive(Clone,Copy,Debug,PartialEq)]
struct EndingTrim{keep_samples:usize,available_frames:u32}
fn explicitly_avoid_end_card(brief:Option<&str>)->bool{
    let Some(b)=brief else{return false};
    let text=b.to_ascii_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|w|!w.is_empty()).collect::<Vec<_>>().join(" ");
    let text=format!(" {text} ");
    let has=|xs:&[&str]|xs.iter().any(|s|text.contains(&format!(" {s} ")));
    !has(&["keep the outro","keep outro","keep ending","keep the ending","keep end card","preserve outro","preserve end card","keep title cards","preserve title cards"])&&
        has(&["avoid static title cards","avoid title cards","no title cards","skip outro","skip the outro","remove end card","remove the end card","no outro","no end card","avoid static end cards"])
}
/// A static end graphic needs a compact bright central cluster and
/// comparatively smooth surrounding background. Not OCR, identity, or
/// a generic low-motion/low-light test.
fn centered_graphic_plate(f:&[u8])->bool{
    if f.len()!=PIXELS{return false}
    let mut bg=Vec::new();let mut center=Vec::new();
    for (i,&v) in f.iter().enumerate(){let x=i%SIDE;let y=i/SIDE;if (12..52).contains(&x)&&(12..52).contains(&y){center.push(v as f64)}else{bg.push(v as f64)}}
    let stats=|x:&[f64]|{let mean=x.iter().sum::<f64>()/x.len()as f64;let std=(x.iter().map(|v|(v-mean).powi(2)).sum::<f64>()/x.len()as f64).sqrt();(mean,std)};
    let (base,bg_std)=stats(&bg);let(_,mid_std)=stats(&center);
    let bright=|x:&[f64]|x.iter().filter(|v|**v>=base+35.).count()as f64/x.len()as f64;
    bg_std<=12.&&mid_std>=22.&&mid_std>=bg_std*2.5&&(0.025..=0.25).contains(&bright(&center))&&bright(&bg)<=0.012
}
fn reference_static_ending(pixels:&[u8],duration:f64,source:u32,target:u32,fps:u32)->Option<EndingTrim>{
    if pixels.len()%PIXELS!=0||!duration.is_finite()||duration<=0.||source<target||fps==0{return None}
    let f=pixels.chunks_exact(PIXELS).collect::<Vec<_>>();let n=f.len();
    if n<9{return None}let dt=duration/n as f64;if !(0.25..=0.8).contains(&dt){return None}
    let diff=|a:&[u8],b:&[u8]|a.iter().zip(b).map(|(x,y)|x.abs_diff(*y)as f64).sum::<f64>()/PIXELS as f64;
    let mean=|a:&[u8]|a.iter().map(|x|*x as f64).sum::<f64>()/PIXELS as f64;
    // Last 6 seconds only. A new active scene or a non-fading tail vetoes.
    for start in (n.saturating_sub((6./dt).ceil()as usize)).max(3)..n.saturating_sub(3){
        if !centered_graphic_plate(f[start])||diff(f[start-1],f[start])<24.||diff(f[start-2],f[start-1])<10.{continue}
        let mut end=start+1;
        while end<n&&centered_graphic_plate(f[end])&&diff(f[start],f[end])<=2.5&&diff(f[end-1],f[end])<=2.5{end+=1}
        if (end-start)as f64*dt<1.6||end-start<4||n-end>3{continue}
        let base=mean(f[end-1]);
        if base<8.||f[end..].iter().enumerate().any(|(j,a)|{
            let m=mean(a);let alpha=(m/base).clamp(0.,1.);
            let residue=a.iter().zip(f[end-1]).map(|(x,y)|(*x as f64-*y as f64*alpha).abs()).sum::<f64>()/PIXELS as f64;
            m>base+1.5||(j>0&&m>mean(f[end+j-1])+1.5)||residue>4.
        }){continue}
        // Leave one measured sample of source before the observed plate
        // rather than claim its precise transition frame from 2fps data.
        let keep_samples=start-1;
        let available_frames=((keep_samples as f64/n as f64)*source as f64).floor()as u32;
        if available_frames>=target&&source-available_frames>=fps{return Some(EndingTrim{keep_samples,available_frames})}
    }
    None
}
fn reference_title_prefix(pixels:&[u8],quality:&[f64],duration:f64,source:u32,target:u32,fps:u32)->Option<IntroTrim>{
    if !duration.is_finite()||duration<=0.||source==0||target==0||source<target||fps==0||pixels.len()%PIXELS!=0{return None}
    let frames=pixels.chunks_exact(PIXELS).collect::<Vec<_>>();
    let n=frames.len();if n<5||quality.len()!=n{return None}
    let rate=(MAX_SAMPLES as f64/duration).min(2.).max(1./duration);
    if rate<1.||!sparse_title_card(frames[0]){return None}
    let count=frames.iter().take_while(|f|sparse_title_card(f)&&static_same_title(frames[0],f)).count();
    let secs=count as f64/rate;
    if count<3||secs<1.5||secs>8.||secs>duration*0.25||count+2>=n{return None}
    // Abruptly exit to two confident normal content samples. Reject fades,
    // moving low-light imagery and an unresolved all-title/black source.
    for k in count..count+2{
        let mean=frames[k].iter().map(|&v|v as f64).sum::<f64>()/(PIXELS as f64*255.);
        if mean<=0.12||quality[k]<=0.25||!quality[k].is_finite(){return None}
    }
    // Round conservatively against both sample-count and nominal rate;
    // retain one confirmed content sample of margin beyond the title.
    let to_frame=|k:usize|((k as f64*source as f64/n as f64).max(k as f64*fps as f64/rate)).ceil()as u32;
    let card_end_frame=to_frame(count);
    let skip_samples=count+1;let trim_frames=to_frame(skip_samples);
    if trim_frames<=card_end_frame||trim_frames>source-target{return None}
    Some(IntroTrim{skip_samples,card_end_frame,trim_frames})
}
fn energy(audio:&[u8],n:usize,duration:f64)->Vec<f64>{
    // Coarse RMS against timeline-normalized samples; missing/short audio is
    // neutral instead of stretching audio to match the video or inventing data.
    let pcm_count=audio.len()/2;
    if pcm_count==0 || audio.len()%2!=0{return vec![0.5;n];}
    let expected=(duration*AUDIO_RATE as f64).ceil() as usize;
    let mut rms=Vec::with_capacity(n);
    for i in 0..n {
        let lo=(i*expected/n).min(pcm_count);let hi=((i+1)*expected/n).min(pcm_count);
        if lo>=hi{rms.push(None);continue;}
        let sq=audio[lo*2..hi*2].chunks_exact(2).map(|b|{
            let x=i16::from_le_bytes([b[0],b[1]]) as f64/32768.;x*x
        }).sum::<f64>();
        rms.push(Some((sq/(hi-lo) as f64).sqrt()));
    }
    let mut sorted=rms.iter().flatten().copied().collect::<Vec<_>>();
    sorted.sort_by(f64::total_cmp);
    let reference=sorted.get((sorted.len().saturating_sub(1)*9)/10).copied().unwrap_or(0.);
    rms.into_iter().map(|x|if reference<0.003 {0.5} else{x.map_or(0.5,|v|0.25+0.75*(v/reference).clamp(0.,1.).sqrt())}).collect()
}
fn scores(pixels:&[u8],audio:&[u8],duration:f64)->Vec<f64>{
    signal_analysis(pixels,audio,duration).0
}
fn signal_analysis(pixels:&[u8],audio:&[u8],duration:f64)->(Vec<f64>,Vec<f64>,Vec<crate::shot_quality::MotionMetrics>){
    let frames=pixels.chunks_exact(PIXELS).collect::<Vec<_>>();
    let n=frames.len();let rms=energy(audio,n,duration);
    let metrics=frames.windows(2).map(|w|crate::shot_quality::motion_metrics(w[0],w[1],SIDE).unwrap_or_default()).collect::<Vec<_>>();
    let qualities=frames.iter().map(|f|frame_quality(f)).collect::<Vec<_>>();
    let values=qualities.iter().enumerate().map(|(i,&quality)|{
        let prev=if i>0{metrics[i-1]}else{metrics.first().copied().unwrap_or_default()};
        let next=metrics.get(i).copied().unwrap_or(prev);
        let motion=(crate::shot_quality::motion_salience(prev)+crate::shot_quality::motion_salience(next))*0.5;
        let score=0.65*quality+0.23*motion+0.12*rms[i];
        (score*(0.42+0.58*quality)).clamp(0.,1.)
    }).collect();
    (values,qualities,metrics)
}

fn window_score(values:&[f64],source:u32,start:u32,len:u32)->f64{
    let n=values.len() as f64;
    let lo=start as f64*n/source as f64;
    let hi=(start+len) as f64*n/source as f64;
    let mut sum=0.;let mut weight=0.;let mut poor=0.;
    for i in lo.floor() as usize..(hi.ceil() as usize).min(values.len()){
        let overlap=(hi.min(i as f64+1.)-lo.max(i as f64)).max(0.);
        sum+=overlap*values[i];weight+=overlap;
        if values[i]<0.22 {poor+=overlap;}
    }
    if weight==0.{0.}else{(sum/weight-0.12*poor/weight).clamp(0.,1.)}
}
/// A single contiguous source window for an already verified sourced video.
/// Do not repeat, stretch, infer actions or replace footage with graphics.
/// Prefer the original opening unless a bounded measured alternative wins.
fn choose_scoped_window(values:&[f64],quality:&[f64],source:u32,len:u32,fps:u32,cuts:&[(u32,u32)],skip_prefix:u32)->Option<(u32,f64,f64)>{
    if values.is_empty()||values.len()!=quality.len()||len==0||len>source||fps==0||values.iter().chain(quality).any(|v|!v.is_finite()){return None}
    let cap=source-len;if cap<fps/4{return None}
    let hook=len.min(fps);
    let measure=|start|0.75*window_score(values,source,start,len)+0.25*window_score(values,source,start,hook);
    let baseline=measure(0);let quality0=window_score(quality,source,0,len);
    let mut best=None;let step=(fps/3).max((cap/96).max(1));
    let mut starts=(0..=cap).step_by(step as usize).chain(std::iter::once(cap)).collect::<Vec<_>>();
    if skip_prefix<=cap{starts.push(skip_prefix);}
    for &(lo,hi) in cuts{if hi<=cap{starts.push(hi);}if let Some(t)=lo.checked_sub(len){if t<=cap{starts.push(t);}}}
    starts.sort_unstable();starts.dedup();
    for start in starts{
        if start==0||start<skip_prefix||!source_window_clear(cuts,start,len){continue}
        let v=measure(start);let q=window_score(quality,source,start,len);
        let skip_title=skip_prefix>0&&start>=skip_prefix;
        if v<0.22||q+0.025<quality0||(!skip_title&&v<baseline+0.055)||(skip_title&&v+0.025<baseline){continue;}
        if best.as_ref().is_none_or(|&(_,_,score)|v>score+1e-9){best=Some((start,baseline,v));}
    }
    best
}
type ScopedHint=(crate::detection::SubjectClass,Option<crate::detection::SubjectClass>);
#[derive(Clone,Copy,Debug,PartialEq)]
struct ScopedCandidate{start:u32,len:u32,hint:ScopedHint,rank:f64}
/// Two bounded candidate windows, selected from real source continuity and
/// accepted local visual activity support. A display report or source
/// filename is never a class hint. Each duration is searched independently.
fn scoped_subject_candidates(r:&crate::semantic::Ranked,quality:&[f64],source:u32,len:u32,alt:Option<u32>,fps:u32,cuts:&[(u32,u32)],skip:u32,baseline:u32,brief:&str)->Vec<ScopedCandidate>{
    if r.subject_support.len()!=r.values.len()||quality.len()!=r.values.len()||r.values.is_empty()||len==0||len>source||fps==0{return vec![]}
    let baseline_q=window_score(quality,source,baseline,len);
    let mut out=Vec::new();
    for n in [Some(len),alt].into_iter().flatten(){
        if n<fps||n>len||n>source{continue}
        let cap=source-n;let step=(fps/3).max((cap/96).max(1));
        let mut starts=(0..=cap).step_by(step as usize).chain([cap,skip.min(cap)]).collect::<Vec<_>>();
        for &(lo,hi) in cuts{if hi<=cap{starts.push(hi)}if let Some(t)=lo.checked_sub(n){if t<=cap{starts.push(t)}}}
        starts.sort_unstable();starts.dedup();
        let mut candidates=Vec::new();
        for start in starts{
            if start<skip||!source_window_clear(cuts,start,n)||(start==baseline&&n==len){continue}
            let q=window_score(quality,source,start,n);
            if q<0.40||q+0.12<baseline_q{continue}
            let support=window_score(&r.subject_support,source,start,n);
            if support<0.14{continue}
            let lo=start as f64/fps as f64;let hi=(start+n)as f64/fps as f64;
            let Some(hint)=r.scoped_hint(brief,lo,hi)else{continue};
            if hint.0!=crate::detection::SubjectClass::Person{continue}
            let v=window_score(&r.values,source,start,n);
            let rank=0.65*support+0.35*v;
            candidates.push(ScopedCandidate{start,len:n,hint,rank});
        }
        candidates.sort_by(|a,b|b.rank.total_cmp(&a.rank).then(a.start.cmp(&b.start)));
        if let Some(c)=candidates.first(){out.push(*c)}
    }
    // A heterogeneous source whose best candidates imply distinct fixed
    // companion classes stays unchanged, rather than guessing the subject.
    if out.windows(2).any(|w|w[0].hint!=w[1].hint){return vec![]}
    out
}
fn scoped_phase(cuts:&[(u32,u32)],start:u32)->usize{cuts.iter().filter(|(_,hi)|*hi<=start).count()}
/// Keep the top-ranked proposal, then deliberately test a different final
/// source phase if available. Two near-identical coarse peaks in one
/// phase are not independent candidate evidence.
fn scoped_phase_diverse_pairs(pairs:&[(ScopedCandidate,ScopedCandidate)],cuts:&[(u32,u32)])->Vec<(ScopedCandidate,ScopedCandidate)>{
    let Some(&first)=pairs.first()else{return vec![]};
    let phase=|c:ScopedCandidate|scoped_phase(cuts,c.start);
    let other=pairs.iter().copied().skip(1).find(|(_,b)|phase(*b)!=phase(first.1))
        .or_else(||pairs.iter().copied().skip(1).find(|(a,_)|phase(*a)!=phase(first.0)))
        .or_else(||pairs.iter().copied().skip(1).find(|p|*p!=first));
    std::iter::once(first).chain(other).collect()
}
/// Coarse detector evidence proposes windows only. A single positive
/// spatial equipment association can justify checking an interval; sparse
/// misses are not absence evidence, and no candidate can win without the
/// later same-track dense verification.
fn scoped_coarse_candidates(o:&crate::detection::Observations,values:&[f64],quality:&[f64],duration:f64,source:u32,len:u32,alt:Option<u32>,fps:u32,cuts:&[(u32,u32)],skip:u32,baseline:u32,hint:ScopedHint,extra_phases:usize,phase_diverse:bool)->Vec<ScopedCandidate>{
    if values.is_empty()||values.len()!=quality.len()||len==0||len>source||fps==0||hint.1.is_none(){return vec![]}
    let support=crate::subject_track::support_grid(o,o.aspect(),duration,values.len());
    let pair=crate::subject_track::companion_grid(o,duration,values.len());
    if support.len()!=values.len()||pair.len()!=values.len(){return vec![]}
    let baseline_q=window_score(quality,source,baseline,len);
    let mut out=Vec::new();
    for n in [Some(len),alt].into_iter().flatten(){
        if n<fps||n>len||n>source{continue}
        let cap=source-n;let step=(fps/3).max((cap/120).max(1));
        let mut starts=(0..=cap).step_by(step as usize).chain([cap,skip.min(cap)]).collect::<Vec<_>>();
        for &(lo,hi) in cuts{if hi<=cap{starts.push(hi)}if let Some(t)=lo.checked_sub(n){if t<=cap{starts.push(t)}}}
        starts.sort_unstable();starts.dedup();let mut options=Vec::new();
        for start in starts{
            if start<skip||!source_window_clear(cuts,start,n)||(start==baseline&&n==len){continue}
            let q=window_score(quality,source,start,n);if q<0.40||q+0.12<baseline_q{continue}
            let lo=start as f64/fps as f64;let hi=(start+n)as f64/fps as f64;
            let frames=o.frames.iter().filter(|f|f.time>=lo&&f.time<hi).cloned().collect::<Vec<_>>();
            let local=crate::detection::Observations{model:o.model.clone(),sample_count:frames.len()as u32,display_width:o.display_width,display_height:o.display_height,frames,primary:o.primary};
            if crate::subject_track::companion_observations(&local)==0{continue}
            let rank=0.55*window_score(&pair,source,start,n)+0.30*window_score(&support,source,start,n)+0.15*window_score(values,source,start,n);
            options.push(ScopedCandidate{start,len:n,hint,rank});
        }
        options.sort_by(|a,b|b.rank.total_cmp(&a.rank).then(a.start.cmp(&b.start)));
        if let Some(c)=options.first(){out.push(*c)}
        // If no alternate duration is possible, test a second genuinely
        // different continuous phase rather than trusting one coarse peak.
        if alt.is_none(){for _ in 0..extra_phases.min(3){
            let disjoint=|c:&&ScopedCandidate|out.iter().all(|p|c.start+c.len<=p.start||p.start+p.len<=c.start);
            let next=if phase_diverse{options.iter().filter(disjoint).find(|c|out.iter().all(|p|scoped_phase(cuts,c.start)!=scoped_phase(cuts,p.start)))}else{None}
                .or_else(||options.iter().find(disjoint));
            if let Some(c)=next{out.push(*c)}else{break}
        }}
    }
    out
}
fn scoped_contain_track_score(v:&crate::subject_track::VerifiedShot,companion:bool,closing:bool,lo:f64,hi:f64)->Option<f64>{
    if v.total<4||v.visible*5<v.total*4||v.tracked*5<v.total*4||v.median_height<0.065||v.opening_height<0.055||v.closing_height<0.055||!(hi>lo){return None}
    let mut third=[0usize;3];let mut equipment=[0usize;3];
    for s in &v.samples{
        let i=(((s.time-lo)/(hi-lo)*3.).floor()as usize).min(2);
        third[i]+=1;if s.companion.is_some(){equipment[i]+=1;}
    }
    // Positive equipment samples corroborate subject selection; unlike
    // crop safety this is not a claim that the equipment is continuously
    // visible. A coherent person track must cover the whole interval.
    if third.contains(&0)||companion&&(equipment.iter().sum::<usize>()<2||closing&&equipment[1]+equipment[2]==0){return None}
    let coverage=v.visible as f64/v.total as f64;
    let equip=v.companion_visible as f64/v.total as f64;
    let height=(v.median_height/0.25).clamp(0.,1.);
    let endpoint=((if closing{v.closing_height}else{v.opening_height.min(v.closing_height)})/0.25).clamp(0.,1.);
    Some(0.5*coverage+0.20*height+0.15*endpoint+if companion{0.15*equip}else{0.15*coverage})
}
/// Stricter selection-only evidence for a generic-person similarity conflict.
/// No competing equipment hypothesis is overridden and this is never a
/// crop permission. Both endpoint coverage and repeated observed pairing
/// must be substantial before departing from the ordinary window.
fn scoped_adjudicated_track_score(v:&crate::subject_track::VerifiedShot,closing:bool,lo:f64,hi:f64)->Option<f64>{
    let score=scoped_contain_track_score(v,true,closing,lo,hi)?;
    if v.total<10||v.tracked*10<v.total*9||v.visible*100<v.total*85||v.companion_visible<4||v.companion_visible*5<v.tracked*2{return None}
    let mut third=[0usize;3];
    for sample in &v.samples{if sample.companion.is_some(){let i=(((sample.time-lo)/(hi-lo)*3.).floor()as usize).min(2);third[i]+=1;}}
    if third.iter().filter(|x|**x>0).count()<2||closing&&third[2]==0{return None}
    Some(score)
}
/// Scoped source selection is advisory, but integrity/capacity checks are
/// mandatory even when the user opts out of analysis or an optional model
/// or sampling helper fails. Only a stable, still valid original may fall
/// back to its opening.
#[derive(Debug,PartialEq)]
pub enum ScopedWindow{
    Original,
    AnalysisUnavailable,
    Selected(u32,f64,f64),
}
#[derive(Clone,Debug)]
pub struct ScopedSegment{
    pub start:u32,pub frames:u32,pub framing:Option<(crate::subject_track::VerifiedShot,bool)>,pub intermediate:Option<crate::subject_track::IntermediateCrop>
}
pub fn scoped_pair_valid(pair:&[ScopedSegment;2],total:u32,capacity:u32,fps:u32)->bool{
    let (a,b)=(&pair[0],&pair[1]);
    fps>0&&a.frames>=fps&&b.frames>=fps&&a.frames.checked_add(b.frames)==Some(total)
        &&a.start.checked_add(a.frames).and_then(|x|x.checked_add(fps/4)).is_some_and(|end|end<=b.start)
        &&b.start.checked_add(b.frames).is_some_and(|end|end<=capacity)
        &&pair.iter().all(|s|!(s.framing.is_some()&&s.intermediate.is_some())&&s.intermediate.as_ref().is_none_or(|p|p.source_in_frames==s.start&&p.frames==s.frames&&p.fps==fps))
}
/// Crop verification must preserve the same sampled primary geometry used
/// by coherent selection, not quietly switch to another plausible person.
fn scoped_same_observed_track(a:&crate::subject_track::VerifiedShot,b:&crate::subject_track::VerifiedShot)->bool{
    if a.samples.len()<4||b.samples.len()<4{return false}
    let mut comparable=0usize;let mut matched=0usize;
    for s in &a.samples{if let Some(t)=b.samples.iter().find(|t|(t.time-s.time).abs()<1e-6){
        comparable+=1;
        if s.rect.iou(t.rect)>=0.60&&match(s.companion,t.companion){(Some((x,_)),Some((y,_)))=>x.iou(y)>=0.50,(Some(_),None)=>false,_=>true}{matched+=1;}
    }}
    comparable>=4&&comparable*10>=a.samples.len()*9&&matched*10>=comparable*9
}
pub struct ScopedAnalysis{
    pub window:ScopedWindow,
    pub framing:Option<(crate::subject_track::VerifiedShot,bool)>,
    pub short_hook:bool,
    pub framing_note:&'static str,
    pub selected_frames:u32,
    pub subject_selection_note:bool,
    pub closing_pair:Option<[ScopedSegment;2]>,
    pub timelapse_pair:bool,
    pub intermediate:Option<crate::subject_track::IntermediateCrop>,
    pub force_contain:bool,
    pub selection_diagnostics:Vec<String>,
}
/// Positive sampled transformation proof from one untouched silent original.
pub struct CoherentSourceProofs{
    pub proofs:Vec<(u32,crate::timelapse_window::TransformationProof)>,
    pub capacity:u32,
    pub arc_floor:u32,
    pub cut_bands:Vec<(u32,u32)>,
    details:Vec<crate::timelapse_window::LocalizedDetailProof>,
    path:PathBuf,
    original:std::fs::Metadata,
}
impl CoherentSourceProofs{
    pub fn verify_identity(&self,root:&Path,asset:&Asset)->Result<(),String>{
        let path=source_path_for_mode(root,asset,true)?;
        if path!=self.path||!std::fs::symlink_metadata(&path).is_ok_and(|m|crate::native_original::same_identity(&self.original,&m)){
            return Err("Original coherent source changed after analysis; previous edit kept".into());
        }
        Ok(())
    }
}
pub async fn scoped_coherent_candidate(root:&Path,asset:&Asset,lengths:&[u32],fps:u32,detail:bool,cancel:&AtomicBool)->Result<CoherentSourceProofs,String>{
    stopped(cancel)?;
    let path=source_path_for_mode(root,asset,true)?;
    let initial=std::fs::symlink_metadata(&path).map_err(|_|"Original sourced footage unavailable")?;
    let info=metadata(&path,cancel).await?;
    if !info["streams"].as_array().is_some_and(|s|s.len()==1&&s[0]["codec_type"]=="video"&&s[0]["disposition"]["attached_pic"].as_u64().unwrap_or(0)==0){
        return Err("Coherent edit requires exactly one video stream and no audio".into());
    }
    let duration=crate::proxy::video_duration(&info)?.min(asset.duration);
    if !duration.is_finite()||duration<=0.||duration>120.{return Err("Invalid coherent source duration".into())}
    let source=(duration*fps as f64+1e-6).floor()as u32;
    let mut proofs=Vec::new();let mut arc_floor=0;let mut cut_bands=vec![];let mut details=vec![];
    let aspect=detail.then(||display_aspect(&info).ok()).flatten();
    if lengths.iter().any(|&n|n<=source){
        let pixels=video_samples(&path,duration,cancel).await?;
        let(_,quality,_)=signal_analysis(&pixels,&[],duration);
        let cuts=source_discontinuities(&path,duration,source,fps,cancel).await?;
        arc_floor=reference_title_prefix(&pixels,&quality,duration,source,5*fps,fps).map_or(0,|t|t.trim_frames);
        for &n in lengths.iter().filter(|&&n|n<=source){
            stopped(cancel)?;
            let skip=reference_title_prefix(&pixels,&quality,duration,source,n,fps).map_or(0,|t|t.trim_frames);
            if let Some(proof)=crate::timelapse_window::best_transform(&pixels,&quality,source,n,fps,&cuts,skip){
                if let Some(aspect)=aspect{if let Some(p)=crate::timelapse_window::localized_detail(&pixels,&quality,source,fps,&cuts,skip,&proof,aspect){details.push(p);}}
                proofs.push((n,proof));
            }
        }
        cut_bands=cuts;
    }
    stopped(cancel)?;
    let checked=source_path_for_mode(root,asset,true)?;
    if checked!=path||!std::fs::symlink_metadata(&checked).is_ok_and(|m|crate::native_original::same_identity(&initial,&m)){
        return Err("Original coherent source changed during analysis; reimport it".into());
    }
    Ok(CoherentSourceProofs{proofs,capacity:source,arc_floor,cut_bands,details,path,original:initial})
}
/// Proof of a localized square detail only during the exact terminal
/// anchor. Full original context remains visible; no subject identity
/// or complete foreground crop claim. OCR uncertainty retains contain.
pub async fn scoped_context_detail(root:&Path,asset:&Asset,identity:&CoherentSourceProofs,anchor:&crate::timelapse_window::TransformationProof,arc:&crate::timelapse_window::SourceArc,fps:u32,brief:&str,cancel:&AtomicBool)->Result<Option<crate::effects::ContextDetail>,String>{
    stopped(cancel)?;
    let started=std::time::Instant::now();
    let abstain=|code:&'static str|->Result<Option<crate::effects::ContextDetail>,String>{ocr_diagnostic(started,code,"detail_preflight",0,0);Ok(None)};
    if !narrow_saliency_brief(brief){return abstain("detail_brief_ineligible")}
    if anchor.segments.len()!=1{return abstain("detail_anchor_not_single")}
    let (start,frames)=anchor.segments[0];
    let Some(offset)=start.checked_sub(arc.start)else{return abstain("detail_anchor_bounds")};
    if offset<fps*3||offset.checked_add(frames)!=Some(arc.frames){return abstain("detail_anchor_bounds")}
    let Some(p)=identity.details.iter().find(|p|p.source_in_frames==start&&p.frames==frames&&p.fps==fps&&(p.score-anchor.score).abs()<=1e-9)else{return abstain("detail_localized_proof_missing")};
    identity.verify_identity(root,asset)?;
    let path=source_path_for_mode(root,asset,true)?;
    let info=match metadata(&path,cancel).await{Ok(v)=>v,Err(_)=>{stopped(cancel)?;identity.verify_identity(root,asset)?;return abstain("detail_metadata_unavailable")}};
    let checked=async{
        let Some(stream)=info["streams"].as_array().filter(|s|s.len()==1).and_then(|s|s.first()).filter(|v|v["codec_type"]=="video")else{return abstain("detail_stream_unverified")};
        let Ok(aspect)=display_aspect(&info)else{return abstain("detail_aspect_unverified")};
        let (Some(w),Some(h))=(stream["width"].as_u64(),stream["height"].as_u64())else{return abstain("detail_geometry_unverified")};
        if w==0||h<480||(aspect/p.source_aspect-1.).abs()>0.01||(w as f64/h as f64/aspect-1.).abs()>0.01{return abstain("detail_geometry_unverified")}
        let half=0.5/aspect;
        let rect=crate::detection::Box2{l:p.focus_x-half,t:0.,r:p.focus_x+half,b:1.};
        let lo=start as f64/fps as f64;let d=frames as f64/fps as f64;
        if scoped_text_veto_with_aperture(&path,&info,aspect,lo,d,|_|Some(rect),cancel).await?!=Some(false){return Ok(None)}
        let effect=crate::effects::ContextDetail{anchor_offset_frames:offset,anchor_frames:frames,source_aspect:p.source_aspect,focus_x:p.focus_x};
        if effect.validate().is_err(){return abstain("detail_effect_unverified")}
        Ok(Some(effect))
    }.await;
    stopped(cancel)?;identity.verify_identity(root,asset)?;
    checked
}
pub async fn scoped_video_window(root:&Path,asset:&Asset,len:u32,fps:u32,brief:&str,cancel:&AtomicBool)->Result<ScopedWindow,String>{
    scoped_video_analysis(root,asset,len,fps,brief,false,None,None,false,false,false,cancel).await.map(|a|a.window)
}
pub async fn scoped_video_analysis(root:&Path,asset:&Asset,len:u32,fps:u32,brief:&str,smart_fit:bool,hook_frames:Option<u32>,later_alt:Option<u32>,later_subject:bool,closing:bool,concise:bool,cancel:&AtomicBool)->Result<ScopedAnalysis,String>{
    stopped(cancel)?;
    if len==0||!matches!(fps,24|25|30|60){return Err("Invalid sourced video frame budget".into());}
    let path=source_path_for_mode(root,asset,true)?;
    let initial=std::fs::symlink_metadata(&path).map_err(|_|"Original sourced footage unavailable")?;
    let info=metadata(&path,cancel).await?;
    if !info["streams"].as_array().is_some_and(|s|s.len()==1&&s[0]["codec_type"]=="video"&&s[0]["disposition"]["attached_pic"].as_u64().unwrap_or(0)==0){
        return Err("Sourced footage must still contain exactly one video stream and no audio".into());
    }
    let aspect=display_aspect(&info)?;
    let duration=crate::proxy::video_duration(&info)?.min(asset.duration);
    if !duration.is_finite()||duration<=0.||duration>120.{return Err("Sourced footage duration is invalid or exceeds the analysis budget".into())}
    let source=(duration*fps as f64+1e-6).floor()as u32;
    if source<len{return Err("Original sourced footage no longer covers its assigned duration; reimport it".into());}
    let choice=async{
        // Only the same landscape mismatch for which the normal scoped
        // planner would preserve the whole frame. Short clips and explicit
        // manual fit/crop instructions keep their existing behavior.
        let crop_requested=smart_fit&&crate::visual::permits_automatic_fit(brief)
            &&(aspect/(9./16.)).min((9./16.)/aspect)<0.8&&len>=fps/2&&len<=fps*7;
        let choose=!keep_reference_opening(brief)&&source-len>=fps/4;
        if !choose&&!crop_requested{return Ok(ScopedAnalysis{window:ScopedWindow::Original,framing:None,short_hook:false,framing_note:"not requested",selected_frames:len,subject_selection_note:false,closing_pair:None,timelapse_pair:false,intermediate:None,force_contain:false,selection_diagnostics:vec![]})}
        let pixels=video_samples(&path,duration,cancel).await?;
        let (raw,quality,_)=signal_analysis(&pixels,&[],duration);
        let canonical=path.canonicalize().map_err(|_|"Original sourced footage unavailable")?;
        let ranked=match crate::semantic::infer(&canonical,duration,cancel).await?{
            Ok(data)=>Some(crate::semantic::rank(&raw,duration,source,brief,data)),
            Err(_)=>None,
        };
        let values=ranked.as_ref().map(|r|r.values.as_slice()).unwrap_or(&raw);
        let cuts=source_discontinuities(&path,duration,source,fps,cancel).await?;
        let skip=reference_title_prefix(&pixels,&quality,duration,source,len,fps).map_or(0,|t|t.trim_frames);
        let mut window=if choose{match choose_scoped_window(values,&quality,source,len,fps,&cuts,skip){
            Some((start,before,after))=>ScopedWindow::Selected(start,before,after),
            None=>ScopedWindow::Original,
        }}else{ScopedWindow::Original};
        // For an explicitly requested time-lapse, ordinary frame quality
        // can favor the unchanged opening. Prefer an equally long real
        // interval with sustained localized state-change evidence, never
        // create a growth/action claim or skip an explicit retained opening.
        let topic=brief.to_lowercase();
        let timelapse= ["timelapse","time-lapse","time lapse"].iter().any(|p|topic.contains(p))&&
            !["no timelapse","no time-lapse","no time lapse","not a timelapse","not a time-lapse","not a time lapse"].iter().any(|p|topic.contains(p));
        let mut timelapse_note=None;
        if choose&&timelapse{
            let baseline=match window{ScopedWindow::Selected(s,_,_)=>s,_=>0};
            if let Some((s,before,after))=crate::timelapse_window::choose(&pixels,&quality,source,len,fps,&cuts,baseline,skip){
                if source_window_clear(&cuts,s,len){
                    window=ScopedWindow::Selected(s,before,after);
                    timelapse_note=Some(format!("Measured localized time-lapse state-change cue {:.3} to {:.3} in an equal-length original interval; not action recognition.",before,after));
                }
            }
        }
        if smart_fit&&choose&&later_subject&&matches!(window,ScopedWindow::Original)&&!source_window_clear(&cuts,0,len){
            let cap=source-len;let mut starts=(0..=cap).step_by((fps/3).max((cap/96).max(1))as usize).chain([cap]).collect::<Vec<_>>();
            for &(lo,hi) in &cuts{if hi<=cap{starts.push(hi)}if let Some(t)=lo.checked_sub(len){if t<=cap{starts.push(t)}}}
            let baseline=window_score(values,source,0,len);
            let best=starts.into_iter().filter(|&s|s>=skip&&source_window_clear(&cuts,s,len)&&window_score(&quality,source,s,len)>=0.40)
                .map(|s|(s,window_score(values,source,s,len))).filter(|(_,v)|*v+0.10>=baseline)
                .max_by(|a,b|a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
            if let Some((s,v))=best{window=ScopedWindow::Selected(s,baseline,v);}
        }
        let mut start=match window{ScopedWindow::Selected(s,_,_)=>s,_=>0};
        let mut selected_frames=len;let mut subject_selection_note=false;let mut verified_equipment_route=None;let mut closing_coarse=None;let mut closing_pair=None;let mut closing_adjudication=false;let mut force_contain=false;let mut selection_diagnostics=Vec::new();
        if let Some(note)=timelapse_note{selection_diagnostics.push(note);}
        if smart_fit&&choose&&later_subject&&len<=fps*7{
            if let Some(r)=ranked.as_ref(){
                let mut candidates=scoped_subject_candidates(r,&quality,source,len,later_alt,fps,&cuts,skip,start,brief);
                // A unique metadata route can add one genuinely different
                // coarse proposal, but never override a conflicting local
                // visual hypothesis. Every candidate still receives the
                // same independent dense verification below.
                if let Some(route)=asset.source.as_ref().and_then(|p|crate::semantic::scoped_source_equipment_route(brief,p)).filter(|route|candidates.iter().all(|c|c.hint==*route)&&!r.scoped_route_conflicts(brief,start as f64/fps as f64,(start+len)as f64/fps as f64,*route)){
                    let samples=if closing&&duration<=60.{crate::detection::infer_ranges_with_companion(&canonical,duration,route.0,route.1,&[(0.,duration)],cancel).await?}
                    else{crate::detection::infer_with_companion(&canonical,duration,route.0,route.1,cancel).await?};
                    if let Ok(o)=samples{
                        if (o.aspect()/aspect-1.).abs()<=0.025{
                            if closing&&len>=fps*5&&len<=fps*7{closing_coarse=Some((o.clone(),route));}
                            for c in scoped_coarse_candidates(&o,values,&quality,duration,source,len,later_alt,fps,&cuts,skip,start,route,1,false){
                                if candidates.len()>=4{break}
                                if !r.scoped_route_conflicts(brief,c.start as f64/fps as f64,(c.start+c.len)as f64/fps as f64,c.hint)&&!candidates.iter().any(|p|p.start==c.start&&p.len==c.len){candidates.push(c)}
                            }
                        }
                    }
                }
                // Compare equal-length alternatives first, so shorter
                // timing must beat an available full-length result.
                candidates.sort_by(|a,b|b.len.cmp(&a.len).then(b.rank.total_cmp(&a.rank)));
                selection_diagnostics.push(format!("Local subject selection proposed {} continuous window(s); dense verification required.",candidates.len()));
                if let Some(first)=candidates.first().filter(|first|r.scoped_hint(brief,start as f64/fps as f64,(start+len)as f64/fps as f64).is_none_or(|hint|hint==first.hint)&&!r.scoped_route_conflicts(brief,start as f64/fps as f64,(start+len)as f64/fps as f64,first.hint)){
                    let (class,companion)=first.hint;
                    // All candidate intervals and the previous window are
                    // measured in one capped local detector scan. Merge only
                    // overlapping observation ranges, never source clips.
                    let mut ranges=candidates.iter().map(|c|(c.start,c.start+c.len)).chain(std::iter::once((start,start+len))).collect::<Vec<_>>();
                    ranges.sort_unstable();let mut merged=Vec::<(u32,u32)>::new();
                    for (lo,hi) in ranges{if let Some(last)=merged.last_mut(){if lo<=last.1{last.1=last.1.max(hi);continue}}merged.push((lo,hi));}
                    let ranges=merged.iter().map(|&(lo,hi)|(lo as f64/fps as f64,hi as f64/fps as f64)).collect::<Vec<_>>();
                    if let Ok(o)=crate::detection::infer_ranges_with_companion(&canonical,duration,class,companion,&ranges,cancel).await?{
                        if (o.aspect()/aspect-1.).abs()<=0.025{
                            let measure=|s:u32,n:u32|{
                                let lo=s as f64/fps as f64;let d=n as f64/fps as f64;
                                crate::subject_track::verify_shot(&o,o.aspect(),lo,d,fps,false).and_then(|v|scoped_contain_track_score(&v,companion.is_some(),closing,lo,lo+d))
                            };
                            let baseline=if source_window_clear(&cuts,start,len){measure(start,len)}else{None};let mut best=None;
                            for c in candidates{
                                let measured=measure(c.start,c.len);
                                selection_diagnostics.push(format!("Candidate {:.2}s + {:.2}s: {}",c.start as f64/fps as f64,c.len as f64/fps as f64,measured.map_or_else(||"no coherent sampled track".into(),|v|format!("sampled readability {:.3}",v))));
                                if let Some(score)=measured{
                                    let margin=if c.len<len{0.12}else{0.07};
                                    if baseline.is_some_and(|old|score<old+margin){continue}
                                    if best.as_ref().is_none_or(|&(prior,old):&(ScopedCandidate,f64)|score>old+if c.len<prior.len{0.05}else{1e-9}){best=Some((c,score));}
                                }
                            }
                            if let Some((c,_))=best{
                                let before=window_score(values,source,start,len);let after=window_score(values,source,c.start,c.len);
                                start=c.start;selected_frames=c.len;window=ScopedWindow::Selected(c.start,before,after);subject_selection_note=true;
                                if c.hint.1.is_some(){verified_equipment_route=Some(c.hint);}
                            }
                        }
                    }
                }
            }
        }
        // A generic-person visual similarity in the old window cannot
        // prohibit probing a different, cut-separated source phase. If
        // the ordinary final-beat selection could not even route a probe,
        // allow one bounded independent equipment scan for an explicitly
        // broad outdoor topic. Candidate hard conflicts remain forbidden,
        // and this path can only select contained footage, never crop.
        if smart_fit&&choose&&later_subject&&closing&&!subject_selection_note&&closing_coarse.is_none()&&len>=fps*5&&len<=fps*7&&crate::semantic::scoped_broad_outdoor_request(brief){
            if let Some(route)=asset.source.as_ref().and_then(|p|crate::semantic::scoped_source_equipment_route(brief,p)).filter(|route|ranked.as_ref().is_some_and(|r|r.scoped_route_conflict_level(brief,start as f64/fps as f64,(start+len)as f64/fps as f64,*route)==crate::semantic::ScopedRouteConflict::GenericPerson)){
                let samples=if duration<=60.{crate::detection::infer_ranges_with_companion(&canonical,duration,route.0,route.1,&[(0.,duration)],cancel).await?}
                    else{crate::detection::infer_with_companion(&canonical,duration,route.0,route.1,cancel).await?};
                if let Ok(o)=samples{if (o.aspect()/aspect-1.).abs()<=0.025{
                    closing_coarse=Some((o,route));closing_adjudication=true;
                    selection_diagnostics.push("Independent equipment probe for alternate closing phases; selection-only, no crop permission inferred.".into());
                }}
            }
        }
        // A final beat can contain two genuine disjoint original
        // intervals only when neither the ordinary full window nor a
        // continuous alternative has established adequate subject evidence.
        // Exact requested frames and source chronology remain invariant.
        if smart_fit&&choose&&closing&&!subject_selection_note{
            if let Some((coarse,route))=closing_coarse{
                if let Some(r)=ranked.as_ref(){
                    let admissible=|c:&ScopedCandidate|{
                        let level=r.scoped_route_conflict_level(brief,c.start as f64/fps as f64,(c.start+c.len)as f64/fps as f64,route);
                        if closing_adjudication{level!=crate::semantic::ScopedRouteConflict::Hard}else{level==crate::semantic::ScopedRouteConflict::None}
                    };
                    let full=if closing_adjudication{scoped_coarse_candidates(&coarse,values,&quality,duration,source,len,None,fps,&cuts,skip,start,route,1,true).into_iter().filter(admissible).collect::<Vec<_>>()}else{vec![]};
                    let mut splits=vec![len/2,fps*2,len-fps*2];if len>=fps*6{splits.extend([fps*3,len-fps*3]);}
                    splits.sort_unstable();splits.dedup();let mut pairs=Vec::new();
                    for first_len in splits{
                        let second_len=len-first_len;
                        if first_len<fps*2||second_len<fps*2{continue}
                        let first=scoped_coarse_candidates(&coarse,values,&quality,duration,source,first_len,None,fps,&cuts,skip,start,route,3,closing_adjudication);
                        let second=scoped_coarse_candidates(&coarse,values,&quality,duration,source,second_len,None,fps,&cuts,skip,start,route,3,closing_adjudication);
                        for a in &first{for b in &second{
                            if a.start+a.len+fps/4>b.start||!admissible(a)||!admissible(b){continue}
                            pairs.push((*a,*b));
                        }}
                    }
                    // Prefer positive closing evidence, but test at most two
                    // alternative pair plans in one capped dense scan.
                    pairs.sort_by(|(a,b),(c,d)|(0.45*c.rank+0.55*d.rank).total_cmp(&(0.45*a.rank+0.55*b.rank)));
                    pairs.dedup_by(|(a,b),(c,d)|a.start==c.start&&a.len==c.len&&b.start==d.start&&b.len==d.len);
                    if closing_adjudication{pairs=scoped_phase_diverse_pairs(&pairs,&cuts);}else{pairs.truncate(2);}
                    selection_diagnostics.push(format!("Closing beat: {} disjoint pair proposal(s); dense verification required.",pairs.len()));
                    if !pairs.is_empty()||!full.is_empty(){
                        // Coarse sampling proposes a phase, not the exact
                        // boundary. For selection-only adjudication acquire
                        // modest original-source handles within the same
                        // detected uninterrupted phase; refine exact frame
                        // windows only from those dense positive samples.
                        let handles=|c:ScopedCandidate|{
                            let mut lo=c.start;let mut hi=c.start+c.len;
                            if closing_adjudication{
                                for _ in 0..fps/2{if lo>skip&&source_window_clear(&cuts,lo-1,hi-lo+1){lo-=1}else{break}}
                                for _ in 0..fps{if hi<source&&source_window_clear(&cuts,lo,hi-lo+1){hi+=1}else{break}}
                            }
                            (lo,hi)
                        };
                        let mut ranges=pairs.iter().flat_map(|(a,b)|[handles(*a),handles(*b)]).chain(full.iter().map(|c|handles(*c))).chain(std::iter::once((start,start+len))).collect::<Vec<_>>();
                        ranges.sort_unstable();let mut merged=Vec::<(u32,u32)>::new();
                        for (lo,hi) in ranges{if let Some(last)=merged.last_mut(){if lo<=last.1{last.1=last.1.max(hi);continue}}merged.push((lo,hi));}
                        let ranges=merged.iter().map(|&(lo,hi)|(lo as f64/fps as f64,hi as f64/fps as f64)).collect::<Vec<_>>();
                        if let Ok(o)=crate::detection::infer_ranges_with_companion(&canonical,duration,route.0,route.1,&ranges,cancel).await?{
                            if (o.aspect()/aspect-1.).abs()<=0.025{
                                let measure=|s:u32,n:u32,last:bool|{
                                    let lo=s as f64/fps as f64;let d=n as f64/fps as f64;
                                    let track=crate::subject_track::verify_shot(&o,o.aspect(),lo,d,fps,false).and_then(|v|if closing_adjudication{scoped_adjudicated_track_score(&v,last,lo,lo+d)}else{scoped_contain_track_score(&v,true,last,lo,lo+d)});
                                    // A selection-only interval may feature a
                                    // different rider in different snapshots.
                                    // Repeated actual paired geometry suffices
                                    // to review a full-source cut, but NOT to
                                    // authorize tracking crop or identity.
                                    track.or_else(||if closing_adjudication{crate::subject_track::contained_equipment_evidence(&o,lo,d,last).map(|v|v.readability)}else{None})
                                };
                                let baseline=if source_window_clear(&cuts,start,len){measure(start,len,true)}else{None};
                                let mut full_best=None;
                                for c in full{if let Some(score)=measure(c.start,c.len,true){if baseline.is_none_or(|z|score>=z+0.12)&&full_best.as_ref().is_none_or(|&(_,old)|score>old){full_best=Some((c,score));}}}
                                let mut best=None;
                                let mut cache=std::collections::HashMap::<(u32,u32,bool),Option<f64>>::new();
                                let mut cached=|s:u32,n:u32,last:bool|*cache.entry((s,n,last)).or_insert_with(||measure(s,n,last));
                                let mut checked=0usize;let mut accepted=0usize;
                                for (a,b) in pairs{
                                    selection_diagnostics.push(format!("Closing coarse pair {:.2}+{:.2}s and {:.2}+{:.2}s.",a.start as f64/fps as f64,a.len as f64/fps as f64,b.start as f64/fps as f64,b.len as f64/fps as f64));
                                    let ha=handles(a);let hb=handles(b);
                                    let step=(fps/6).max(1);
                                    let mut lengths=vec![a.len];
                                    if closing_adjudication{
                                        lengths.extend([a.len.saturating_sub(fps/2),a.len.saturating_add(fps/2),a.len.saturating_sub(fps),a.len.saturating_add(fps)]);
                                    }
                                    lengths.sort_unstable();lengths.dedup();
                                    for n in lengths{
                                        if n<fps*2||n>len-fps*2{continue}
                                        let m=len-n;let mut aa=vec![a.start];let mut bb=vec![b.start];
                                        if closing_adjudication{
                                            if ha.1-ha.0>=n{aa.extend((ha.0..=ha.1-n).step_by(step as usize));}
                                            if hb.1-hb.0>=m{bb.extend((hb.0..=hb.1-m).step_by(step as usize));}
                                        }
                                        aa.sort_unstable();aa.dedup();bb.sort_unstable();bb.dedup();
                                        for x in aa{
                                            let ca=ScopedCandidate{start:x,len:n,..a};
                                            if x<ha.0||x+n>ha.1||!admissible(&ca)||!source_window_clear(&cuts,x,n){continue}
                                            let q=window_score(&quality,source,x,n);
                                            if closing_adjudication&&(q<0.40||q+0.12<window_score(&quality,source,start,n)){continue}
                                            let Some(sx)=cached(x,n,false)else{checked+=1;continue};
                                            for y in &bb{
                                                let cb=ScopedCandidate{start:*y,len:m,..b};
                                                if *y<hb.0||*y+m>hb.1||x+n+fps/4>*y||!admissible(&cb)||!source_window_clear(&cuts,*y,m){continue}
                                                let q=window_score(&quality,source,*y,m);
                                                if closing_adjudication&&(q<0.40||q+0.12<window_score(&quality,source,start,m)){continue}
                                                checked+=1;let Some(sy)=cached(*y,m,true)else{continue};
                                                accepted+=1;let score=0.45*sx+0.55*sy;
                                                if baseline.is_some_and(|z|score<z+0.12){continue}
                                                if best.as_ref().is_none_or(|&(_,_,prior)|score>prior){best=Some((ca,cb,score))}
                                            }
                                        }
                                    }
                                }
                                selection_diagnostics.push(format!("Closing dense interval comparisons: {accepted} jointly supported of {checked} bounded candidates."));
                                if let Some((c,score))=full_best{if best.as_ref().is_none_or(|&(_,_,pair_score)|pair_score<score+0.08){
                                    let before=window_score(values,source,start,len);let after=window_score(values,source,c.start,c.len);
                                    start=c.start;window=ScopedWindow::Selected(c.start,before,after);force_contain=true;subject_selection_note=true;best=None;
                                }}
                                if let Some((a,b,_))=best{
                                    let segment=|c:ScopedCandidate,last:bool|{
                                        let lo=c.start as f64/fps as f64;let d=c.len as f64/fps as f64;
                                        let mut framing=None;let mut intermediate=None;
                                        // Selection (including a generic-conflict probe)
                                        // never authorizes crop. A frozen exact segment
                                        // needs its own accepted local route, no conflict,
                                        // independently coherent selection evidence, and
                                        // independently verified same-track crop geometry.
                                        if crop_requested&&route.1.is_some()&&r.scoped_local_hint(brief,lo,lo+d)==Some(route)
                                            &&r.scoped_route_conflict_level(brief,lo,lo+d,route)==crate::semantic::ScopedRouteConflict::None
                                            &&source_window_clear(&cuts,c.start,c.len){
                                            if let Some(base)=crate::subject_track::verify_shot(&o,o.aspect(),lo,d,fps,false)
                                                .filter(|v|if closing_adjudication{scoped_adjudicated_track_score(v,last,lo,lo+d).is_some()}else{scoped_contain_track_score(v,true,last,lo,lo+d).is_some()}){
                                                framing=crate::subject_track::verify_shot(&o,9./16.,lo,d,fps,true).filter(|v|crate::scoped_fit::complete_track(v,true)&&scoped_same_observed_track(&base,v)).map(|v|(v,true));
                                                if framing.is_none(){intermediate=crate::subject_track::verify_intermediate(&o,lo,d,fps).filter(|p|scoped_same_observed_track(&base,&p.verified));}
                                            }
                                        }
                                        ScopedSegment{start:c.start,frames:c.len,framing,intermediate}
                                    };
                                    let pair=[segment(a,false),segment(b,true)];
                                    if scoped_pair_valid(&pair,len,source,fps){closing_pair=Some(pair);}
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut framing=None;let mut intermediate=None;let mut short_hook=false;let mut framing_note=if closing_pair.is_some()&&closing_adjudication{"independent repeated equipment geometry selected two original intervals; only separately verified exact segments may use a crop"}else if closing_pair.is_some(){"two independent closing intervals selected; each keeps full context unless separately crop-verified"}else if crop_requested{"detected cut intersects selected interval"}else{"outside bounded smart framing eligibility"};
        let hint=|lo,hi|ranked.as_ref().map_or_else(||crate::semantic::scoped_crop_hint(brief,None,lo,hi),|r|r.scoped_hint(brief,lo,hi));
        if force_contain{framing_note="independent paired equipment evidence selected a contained original interval; no crop permission inferred";}
        if closing_pair.is_none()&&!force_contain&&crop_requested&&source_window_clear(&cuts,start,selected_frames){
            let lo=start as f64/fps as f64;let hi=(start+selected_frames)as f64/fps as f64;
            framing_note="no unambiguous accepted subject hint in the selected window";
            let crop_hint=match verified_equipment_route{Some(route) if hint(lo,hi).is_none_or(|h|h==route)&&ranked.as_ref().is_none_or(|r|!r.scoped_route_conflicts(brief,lo,hi,route))=>Some(route),Some(_)=>None,None=>hint(lo,hi)};
            if let Some((class,companion))=crop_hint{
                framing_note="local detector unavailable or incomplete sampled track";
                if let Ok(o)=crate::detection::infer_ranges_with_companion(&canonical,duration,class,companion,&[(lo,hi)],cancel).await?{
                    framing_note="subject could not be continuously verified in the chosen crop";
                    if (o.aspect()/aspect-1.).abs()<=0.025{
                        if let Some(v)=crate::subject_track::verify_shot(&o,9./16.,lo,selected_frames as f64/fps as f64,fps,true){
                            if crate::scoped_fit::complete_track(&v,companion.is_some()){
                                framing=Some((v,companion.is_some()));framing_note="complete sampled crop verified";
                            }
                        }
                        if framing.is_none()&&companion.is_some(){
                            intermediate=crate::subject_track::verify_intermediate(&o,lo,selected_frames as f64/fps as f64,fps);
                            if intermediate.is_some(){framing_note="verified intermediate foreground plate enlarges the observed subject and preserves observed equipment";}
                        }
                    }
                }
            }
        }
        // Only the first beat may become shorter, and only when a caller
        // has proven that all remaining frames fit in the other distinct
        // assets. No content-dependent hard-coded source time: compare the
        // original opener, not a hand-selected edit. Keep the original
        // selected window if that opener cannot be strictly verified.
        if crop_requested&&choose&&framing.is_none()&&intermediate.is_none()&&skip==0{
            if let Some(n)=hook_frames.filter(|n|*n==fps*5/2&&*n+fps<=len&&source_window_clear(&cuts,0,*n)){
                let end=n as f64/fps as f64;
                if window_score(&quality,source,0,n)>=0.40{
                    if let Some((class,companion))=hint(0.,end){
                        if let Ok(o)=crate::detection::infer_ranges_with_companion(&canonical,duration,class,companion,&[(0.,end)],cancel).await?{
                            if (o.aspect()/aspect-1.).abs()<=0.025{
                                if let Some(v)=crate::subject_track::verify_shot(&o,9./16.,0.,end,fps,true){
                                    if crate::scoped_fit::complete_track(&v,companion.is_some())&&v.opening_height>=0.20&&v.median_height>=0.20{
                                        framing=Some((v,companion.is_some()));window=ScopedWindow::Original;selected_frames=n;short_hook=true;framing_note="verified readable subject in a shorter original opener";
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        // Crop evidence alone cannot justify clipping an existing title.
        // Check only exact approved original apertures; no reselection or
        // retiming. Full portrait and intermediate panels are both covered.
        let text_note=|v:Option<bool>|match v{
            Some(true)=>"Observed high-confidence source text would be cropped; full source retained.",
            Some(false)=>"No qualifying source text veto in bounded OCR samples (not an all-frame guarantee).",
            None=>"Optional source OCR unavailable; source text unverified."
        };
        if let Some(pair)=closing_pair.as_mut(){
            for segment in pair.iter_mut(){
                let candidate=segment.framing.as_ref().map(|(v,_)|(v,9./16.)).or_else(||segment.intermediate.as_ref().map(|p|(&p.verified,p.aspect)));
                if let Some((v,target))=candidate{
                    let check=scoped_text_veto(&canonical,&info,aspect,target,segment.start as f64/fps as f64,segment.frames as f64/fps as f64,fps,v,cancel).await?;
                    selection_diagnostics.push(text_note(check).into());
                    if check==Some(true){segment.framing=None;segment.intermediate=None;}
                }
            }
        }else{
            let candidate=framing.as_ref().map(|(v,_)|(v,9./16.)).or_else(||intermediate.as_ref().map(|p|(&p.verified,p.aspect)));
            if let Some((v,target))=candidate{
                let lo=if short_hook{0.}else{start as f64/fps as f64};
                let check=scoped_text_veto(&canonical,&info,aspect,target,lo,selected_frames as f64/fps as f64,fps,v,cancel).await?;
                selection_diagnostics.push(text_note(check).into());
                if check==Some(true){
                    framing=None;intermediate=None;force_contain=true;
                    framing_note="observed source text would be cropped; full source retained";
                    // Keep short_hook set so the existing exact-duration
                    // preflight falls back to the original allocation.
                }
            }
        }
        let mut timelapse_pair=false;
        if concise&&closing&&timelapse&&choose&&closing_pair.is_none()&&framing.is_none()&&intermediate.is_none()&&!short_hook&&!force_contain&&!subject_selection_note{
            let baseline=match window{ScopedWindow::Selected(s,_,_)=>s,_=>0};
            if let Some((parts,before,after))=crate::timelapse_window::choose_closing_pair(&pixels,&quality,source,len,fps,&cuts,baseline,skip){
                let pair=parts.map(|(start,frames)|ScopedSegment{start,frames,framing:None,intermediate:None});
                if scoped_pair_valid(&pair,len,source,fps)&&pair.iter().all(|p|source_window_clear(&cuts,p.start,p.frames)){
                    timelapse_pair=true;closing_pair=Some(pair);
                    framing_note="two ordered original time-lapse intervals; complete foreground retained";
                    selection_diagnostics.push(format!("Measured separated closing visual-state cue {:.3} to {:.3}; exact original segment budget, no speed change or action/identity claim.",before,after));
                }
            }
        }
        Ok::<_,String>(ScopedAnalysis{window,framing,short_hook,framing_note,selected_frames,subject_selection_note,closing_pair,timelapse_pair,intermediate,force_contain,selection_diagnostics})
    }.await;
    stopped(cancel)?;
    let checked=source_path_for_mode(root,asset,true)?;
    let final_meta=std::fs::symlink_metadata(&checked).map_err(|_|"Original sourced footage disappeared")?;
    if checked!=path||!crate::native_original::same_identity(&initial,&final_meta){
        return Err("Original sourced footage changed during analysis; reimport it".into());
    }
    Ok(choice.unwrap_or(ScopedAnalysis{window:ScopedWindow::AnalysisUnavailable,framing:None,short_hook:false,framing_note:"optional source analysis unavailable",selected_frames:len,subject_selection_note:false,closing_pair:None,timelapse_pair:false,intermediate:None,force_contain:false,selection_diagnostics:vec![]}))
}
fn select_windows(values:&[f64],source:u32,target:u32,fps:u32)->Vec<Shot>{
    select_protected_windows(values,source,target,fps,&[],&[],&[])
}
/// Aggregate reference cadence; no reference frames, source timecodes, or
/// ordering are accepted. Low-confidence or malformed measurements fall
/// back to the ordinary Highlights planner exactly.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ReferenceCadence {
    target_seconds:f64,
    confidence:f64,
    tempo_fractions:[f64;4],
    // Separate policy gate, never a change to the measured confidence.
    fast_abrupt_target:Option<f64>,
    // An explicit short-form polish job values its first visible beat.
    hook_priority:bool,
}
const REFERENCE_MIN_CONFIDENCE:f64=0.45;
const REFERENCE_FULL_CONFIDENCE:f64=0.85;
const REFERENCE_MAX_SHOTS:u32=24;

fn ordinary_lengths(target:u32,gap:u32,fps:u32)->Vec<u32>{
    let mut n=(target.div_ceil(4*fps)).clamp(1,12);
    n=n.min((target/(2*fps)).max(1));
    if gap<fps{n=1;}
    (0..n).map(|i|target/n+u32::from(i<target%n)).collect()
}

/// Use aggregate proportions to give the source optimizer a bounded set of
/// *preferred* durations. Quantile buckets are interleaved, not copied from
/// reference shot ordering. The exact frame budget is distributed using
/// deterministic largest remainders, and selected adjacent windows merge.
fn reference_lengths(target:u32,gap:u32,fps:u32,c:ReferenceCadence)->Option<(Vec<u32>,u32)>{
    reference_lengths_with_floor(target,gap,fps,c,0.)
}
fn reference_lengths_with_floor(target:u32,gap:u32,fps:u32,c:ReferenceCadence,strength_floor:f64)->Option<(Vec<u32>,u32)>{
    if !c.confidence.is_finite()||!(REFERENCE_MIN_CONFIDENCE..=1.).contains(&c.confidence)
       || !c.target_seconds.is_finite()||c.target_seconds<=0.
       || c.tempo_fractions.iter().any(|v|!v.is_finite()||*v<0.||*v>1.){
        return None;
    }
    let sum=c.tempo_fractions.iter().sum::<f64>();
    if !(0.90..=1.10).contains(&sum){return None;}
    // The confidence weight makes uncertain measurements progressively
    // approach the existing four-second default, rather than forcing fast
    // cuts based on weak evidence.
    let strength=((c.confidence-REFERENCE_MIN_CONFIDENCE)/(REFERENCE_FULL_CONFIDENCE-REFERENCE_MIN_CONFIDENCE)).clamp(0.,1.).max(strength_floor);
    if strength<=0.{return None;}
    let seconds=(4.*(1.-strength)+c.target_seconds.clamp(0.65,6.)*strength).clamp(0.65,6.);
    let min_len=(0.65*fps as f64).ceil() as u32;
    // A reference-inspired cut must skip meaningful real source material,
    // not create a one-frame discontinuity. Contiguous windows are allowed
    // and will be merged; short raw footage remains a continuous trim.
    let min_gap=(0.5*fps as f64).ceil() as u32;
    if gap<fps.max(target/10)||target<min_len.saturating_mul(2){return Some((vec![target],min_gap));}
    let mut n=(target as f64/(seconds*fps as f64)).round().max(1.) as u32;
    n=n.min(REFERENCE_MAX_SHOTS).min((target/min_len).max(1)).min(1+gap/min_gap);
    if n<=1{return Some((vec![target],min_gap));}
    let mut weights=Vec::with_capacity(n as usize);
    let mut acc=[0.;4];
    for i in 0..4 {acc[i]=(if i==0{0.}else{acc[i-1]})+c.tempo_fractions[i]/sum;}
    // Short-to-long qualitative cadence buckets, not measured individual
    // shot lengths. Interleave low/high quantiles for source-led variation.
    // Measured bins: <0.5s, 0.5–<1.5s, 1.5–<3s, >=3s.
    // The first preference is deliberately clamped away from microcuts.
    let centers=[0.65_f64,1.0,2.25,4.5];
    for i in 0..n {
        let q=if i%2==0{i/2}else{n-1-i/2};
        let quantile=(q as f64+0.5)/n as f64;
        let bucket=acc.iter().position(|a|quantile<=*a).unwrap_or(3);
        // Moderate the distribution so the average cadence remains the
        // primary target and long buckets do not consume the whole edit.
        weights.push(1.+strength*0.55*(centers[bucket]/seconds-1.).clamp(-0.8,1.8));
    }
    let spare=target-n*min_len;
    let total_weight=weights.iter().sum::<f64>();
    let mut lengths=Vec::with_capacity(n as usize);
    let mut fractions=Vec::with_capacity(n as usize);
    for (i,w) in weights.into_iter().enumerate() {
        let exact=spare as f64*w/total_weight;
        lengths.push(min_len+exact.floor() as u32);
        fractions.push((i,exact-exact.floor()));
    }
    let assigned=lengths.iter().sum::<u32>();
    // Refuse an anomalous floating-point allocation instead of subtracting
    // an invalid remainder or emitting a frame-budget mismatch.
    let remaining=target.checked_sub(assigned)?;
    if remaining>n{return None;}
    fractions.sort_by(|a,b|b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    for &(i,_) in fractions.iter().take(remaining as usize){lengths[i]+=1;}
    debug_assert_eq!(lengths.iter().sum::<u32>(),target);
    Some((lengths,min_gap))
}
fn select_protected_windows(values:&[f64],source:u32,target:u32,fps:u32,protected:&[(u32,u32,f64)],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics])->Vec<Shot>{
    select_with_cadence(values,source,target,fps,protected,quality,motion,None)
}
fn select_with_cadence(values:&[f64],source:u32,target:u32,fps:u32,protected:&[(u32,u32,f64)],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],cadence:Option<ReferenceCadence>)->Vec<Shot>{
    select_with_rhythm(values,source,target,fps,protected,quality,motion,cadence,&[],None)
}
/// Conservative frame bands around high-scoring abrupt source changes.
/// These are measured discontinuities, not guaranteed semantic scene cuts.
fn parse_source_discontinuities(data:&[u8],duration:f64,source:u32,fps:u32)->Result<Vec<(u32,u32)>,String>{
    let text=std::str::from_utf8(data).map_err(|_|"Invalid local scene metadata")?;
    let mut lines=text.lines().filter(|l|!l.trim().is_empty());
    let mut bands:Vec<(u32,u32)>=Vec::new();let mut last=0.;let mut count=0;
    while let Some(frame)=lines.next(){
        let time=frame.split_whitespace().find_map(|s|s.strip_prefix("pts_time:")).and_then(|s|s.parse::<f64>().ok()).ok_or("Invalid local scene timestamp")?;
        let score=lines.next().and_then(|l|l.trim().strip_prefix("lavfi.scene_score=")).and_then(|s|s.parse::<f64>().ok()).ok_or("Invalid local scene score")?;
        count+=1;
        if !time.is_finite()||time<=last||time>duration+0.05||!score.is_finite()||score<0.30||score>1.||count>1024{return Err("Invalid bounded scene evidence".into())}
        last=time;
        let lo=(time*fps as f64).floor() as u32;
        let hi=(time*fps as f64).ceil() as u32;
        let (lo,hi)=(lo.saturating_sub(1).min(source),hi.saturating_add(1).min(source));
        if hi<=lo{continue}
        if let Some(b)=bands.last_mut().filter(|b|lo<=b.1.saturating_add((fps/10).max(1))){b.1=b.1.max(hi);}
        else{bands.push((lo,hi));}
    }
    Ok(bands)
}
async fn source_discontinuities(path:&Path,duration:f64,source:u32,fps:u32,cancel:&AtomicBool)->Result<Vec<(u32,u32)>,String>{
    let mut cmd=Command::new("ffmpeg");
    cmd.args(["-v","error","-nostdin","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,
        "-t",&format!("{duration:.6}"),"-i"]).arg(path);
    cmd.args(["-map","0:V:0","-an","-sn","-dn","-filter_threads","1",
        "-vf","setpts=PTS-STARTPTS,scale=320:180:flags=area,select='gt(scene,0.30)',metadata=print:key=lavfi.scene_score:file=-",
        "-f","null","-"]);
    let data=bounded(&mut cmd,128*1024,Duration::from_secs(45),cancel,"Original abrupt source-change scan").await?;
    parse_source_discontinuities(&data,duration,source,fps)
}
// Additional, conservative evidence for splitting a nearly-full,
// already-edited short source without changing its source frame sequence.
// This is NOT a replacement for the existing discontinuity band guard.
const EXACT_CUT_SIDE:usize=160*90*3;
fn parse_exact_candidates(bytes:&[u8],duration:f64)->Option<Vec<f64>>{
    let text=std::str::from_utf8(bytes).ok()?;let mut lines=text.lines().filter(|l|!l.trim().is_empty());
    let mut out=Vec::new();let mut prev=0.;
    while let Some(frame)=lines.next(){
        let t=frame.split_whitespace().find_map(|s|s.strip_prefix("pts_time:"))?.parse::<f64>().ok()?;
        let score=lines.next()?.trim().strip_prefix("lavfi.scene_score=")?.parse::<f64>().ok()?;
        if !t.is_finite()||t<=prev||t>duration+0.05||!score.is_finite()||!(0.12..=1.).contains(&score)||out.len()>=64{return None}
        out.push(t);prev=t;
    }
    Some(out)
}
fn exact_cut_pts(stderr:&[u8],n:usize,duration:f64)->Option<Vec<f64>>{
    let text=std::str::from_utf8(stderr).ok()?;let mut out=Vec::<f64>::new();
    for line in text.lines().filter(|l|l.contains("Parsed_showinfo")&&l.contains("pts_time:")){
        if out.len()>=n||!line.contains("s:160x90")||!line.contains("fmt:rgb24"){return None}
        let t=line.split_once("pts_time:")?.1.split_whitespace().next()?.parse::<f64>().ok()?;
        if !t.is_finite()||t<0.||t>duration+0.05||out.last().is_some_and(|x|t<=*x){return None}
        out.push(t);
    }
    (out.len()==n&&out.first().is_some_and(|t|t.abs()<=0.00125)).then_some(out)
}
fn corroborated_exact_cuts(rgb:&[u8],pts:&[f64],candidates:&[f64],fps:u32,source:u32)->Vec<u32>{
    if rgb.len()!=pts.len()*EXACT_CUT_SIDE||pts.len()<25||fps==0{return vec![]}
    let frames=rgb.chunks_exact(EXACT_CUT_SIDE).collect::<Vec<_>>();
    let d=frames.windows(2).map(|f|f[0].iter().zip(f[1]).map(|(a,b)|a.abs_diff(*b)as u64).sum::<u64>()as f64/(EXACT_CUT_SIDE as f64*255.)).collect::<Vec<_>>();
    let mut cuts=Vec::new();
    for &t in candidates{
        let Some((i,_))=pts.iter().enumerate().min_by(|(_,a),(_,b)|(*a-t).abs().total_cmp(&(*b-t).abs()))else{continue};
        if i<13||i+12>=pts.len()||(pts[i]-t).abs()>0.00125{continue}
        let k=i-1;let current=d[k];let mut nearby=(k-12..=k+12).filter(|j|*j!=k).map(|j|d[j]).collect::<Vec<_>>();
        nearby.sort_by(f64::total_cmp);let median=nearby[nearby.len()/2];
        // A one-frame flash or a burst of motion normally has another
        // substantial adjacent jump; a genuine isolated cut does not.
        if current<0.075||current<3.*median.max(0.005)||(k-3..=k+3).any(|j|j!=k&&d[j]>=current*0.70){continue}
        let side_med=|a:&[f64]|{let mut v=a.to_vec();v.sort_by(f64::total_cmp);v[1]};
        if current<1.5*side_med(&d[k-3..k])||current<1.5*side_med(&d[k+1..=k+3]){continue}
        let cross=|a:&[u8],b:&[u8]|a.iter().zip(b).map(|(x,y)|x.abs_diff(*y)as u64).sum::<u64>()as f64/(EXACT_CUT_SIDE as f64*255.);
        if (i-3..i).any(|a|(i..i+3).any(|b|cross(frames[a],frames[b])<0.75*current)){continue}
        let f=((pts[i]-0.00125)*fps as f64).ceil().max(0.) as u32;
        if f>0&&f<source&&cuts.last().is_none_or(|a:&u32|f>*a+fps/4){cuts.push(f)}
        if cuts.len()>=6{break}
    }
    cuts
}
async fn measured_exact_raw_cuts(path:&Path,duration:f64,source:u32,fps:u32,cancel:&AtomicBool)->Result<Option<Vec<u32>>,String>{
    stopped(cancel)?;if !(0.5..=30.).contains(&duration){return Ok(None)}
    let mut c=ffmpeg(path);c.args(["-map","0:V:0","-an","-sn","-dn","-filter_threads","1","-vf","setpts=PTS-STARTPTS,scale=320:180:flags=area,select='gt(scene,0.12)',metadata=print:key=lavfi.scene_score:file=-","-f","null","-"]);
    let bytes=match bounded(&mut c,64*1024,Duration::from_secs(20),cancel,"Candidate original cut scan").await{Ok(b)=>b,Err(e) if e==CANCELLED=>return Err(e),Err(_)=>return Ok(None)};
    let Some(candidates)=parse_exact_candidates(&bytes,duration)else{return Ok(None)};
    if candidates.is_empty(){return Ok(Some(vec![]))}
    let mut c=Command::new("ffmpeg");
    c.args(["-hide_banner","-loglevel","info","-nostdin","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,"-i"]).arg(path);
    c.args(["-map","0:V:0","-an","-sn","-dn","-filter_threads","1","-t",&format!("{duration:.6}"),"-vf","setpts=PTS-STARTPTS,scale=160:90:flags=area,setsar=1,format=rgb24,showinfo","-fps_mode","passthrough","-pix_fmt","rgb24","-threads:v","1","-f","rawvideo","pipe:1"]);
    let (rgb,stderr)=match bounded_ocr_child(&mut c,None,1200*EXACT_CUT_SIDE,1024*1024,Duration::from_secs(20),cancel).await{Ok(v)=>v,Err(e) if e==CANCELLED=>return Err(e),Err(_)=>return Ok(None)};
    if rgb.len()%EXACT_CUT_SIDE!=0{return Ok(None)}
    let Some(pts)=exact_cut_pts(&stderr,rgb.len()/EXACT_CUT_SIDE,duration)else{return Ok(None)};
    Ok(Some(corroborated_exact_cuts(&rgb,&pts,&candidates,fps,source)))
}
fn split_preserved_source(shots:&[Shot],cuts:&[u32],fps:u32,source:u32,values:&[f64])->Vec<Shot>{
    let min=(fps*4).div_ceil(5);let mut out=Vec::new();
    for s in shots{
        let end=s.source_in_frames+s.frames;let mut start=s.source_in_frames;
        for &cut in cuts{
            if cut>=start+min&&cut<=end.saturating_sub(min){
                out.push(Shot{source_in_frames:start,frames:cut-start,score:window_score(values,source,start,cut-start)});start=cut;
            }
        }
        out.push(Shot{source_in_frames:start,frames:end-start,score:window_score(values,source,start,end-start)});
    }
    if out.len()>12||out.iter().map(|s|s.frames).sum::<u32>()!=shots.iter().map(|s|s.frames).sum::<u32>(){return shots.to_vec()}
    // Every output source index must remain identical; no missing frame,
    // repeat, reorder, retime, or inferred new source phase.
    let a=shots.iter().flat_map(|s|s.source_in_frames..s.source_in_frames+s.frames);
    let b=out.iter().flat_map(|s|s.source_in_frames..s.source_in_frames+s.frames);
    if !a.eq(b){shots.to_vec()}else{out}
}
fn source_window_clear(cuts:&[(u32,u32)],start:u32,len:u32)->bool{
    let Some(end)=start.checked_add(len)else{return false};
    !cuts.iter().any(|&(lo,hi)|start<hi&&end>lo)
}
fn adjacent_same_source_scene(shots:&[Shot],cuts:&[(u32,u32)])->usize{
    if cuts.is_empty(){return 0}
    shots.windows(2).filter(|w|!cuts.iter().any(|&(lo,hi)|lo<w[1].source_in_frames&&hi>w[0].source_in_frames+w[0].frames)).count()
}
fn select_with_rhythm(values:&[f64],source:u32,target:u32,fps:u32,protected:&[(u32,u32,f64)],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],cadence:Option<ReferenceCadence>,rhythm:&[f64],fixed_lengths:Option<&[u32]>)->Vec<Shot>{
    select_supported_rhythm(values,source,target,fps,protected,quality,motion,cadence,rhythm,fixed_lengths,None,&[])
}
fn positive_fraction(support:&[f64],source:u32,start:u32,len:u32)->f64{
    if support.is_empty()||len==0{return 0.}
    let lo=start as f64*support.len()as f64/source as f64;
    let hi=(start+len)as f64*support.len()as f64/source as f64;
    let mut seen=0.;let mut all=0.;
    for i in lo.floor()as usize..(hi.ceil()as usize).min(support.len()){
        let w=(hi.min(i as f64+1.)-lo.max(i as f64)).max(0.);
        all+=w;if support[i]>=0.18{seen+=w;}
    }
    if all>0.{seen/all}else{0.}
}
fn select_supported_rhythm(values:&[f64],source:u32,target:u32,fps:u32,protected:&[(u32,u32,f64)],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],cadence:Option<ReferenceCadence>,rhythm:&[f64],fixed_lengths:Option<&[u32]>,support:Option<&[f64]>,cuts:&[(u32,u32)])->Vec<Shot>{

    debug_assert!(target>0&&target<=source&&!values.is_empty());
    if target==source{return if source_window_clear(cuts,0,target){vec![Shot{source_in_frames:0,frames:target,score:window_score(values,source,0,target)}]}else{vec![]};}
    let gap=source-target;
    // Default Highlights remain byte-for-byte equivalent in shot selection.
    let style=cadence.and_then(|c|reference_lengths(target,gap,fps,c));
    let preferred=style.is_some()||fixed_lengths.is_some();
    let (lengths,min_gap)=if let Some(lengths)=fixed_lengths{
        // Rhythm must preserve the canonical *actual* shot durations, not
        // pre-merge nominal windows. Every canonical neighboring pair was
        // already separated by this genuine source gap.
        (lengths.to_vec(),(0.5*fps as f64).ceil()as u32)
    }else{style.unwrap_or_else(||(ordinary_lengths(target,gap,fps),0))};
    let n=lengths.len() as u32;
    // A monotone dynamic program selects real disjoint starts globally.
    // Soft temporal-bin preference covers diverse moments but may relocate
    // a window if its nominal region is black or devoid of usable signal.
    // At most 24 × 9,001 states on the allowed five-minute source;
    // ordinary Highlights keep their existing 12-window maximum.
    let size=source as usize+1;
    let mut cut_penalty=vec![0.0_f64;size];
    for &(lo,hi,confidence) in protected {
        if hi<=lo||hi>source{continue;}
        for frame in lo+1..hi {
            let edge_distance=(frame-lo).min(hi-frame) as f64;
            let penalty=0.25*confidence*(edge_distance/(0.65*fps as f64)).clamp(0.,1.);
            cut_penalty[frame as usize]=cut_penalty[frame as usize].max(penalty);
        }
    }
    let mut previous=vec![f64::NEG_INFINITY;size];
    let mut back=Vec::with_capacity(n as usize);
    let mut used=0u32;let mut bin=0u32;
    for (i,&len) in lengths.iter().enumerate(){
        let slack=gap/n+u32::from((i as u32)<gap%n);
        let width=len+slack;
        let center=bin as f64+width as f64*0.5;
        let mut next=vec![f64::NEG_INFINITY;size];
        let mut parent=vec![u32::MAX;size];
        let mut best_previous=f64::NEG_INFINITY;let mut best_start=0u32;
        let lo=used;let hi=source-(target-used);
        for start in lo..=hi{
            let mut chosen_previous=0u32;
            let prior=if i==0{0.}else{
                let candidate=start-lengths[i-1];
                // Running maximum of prior disjoint starts; no overlapping
                // source intervals can enter the recurrence. If the two
                // windows physically touch there is no actual cut in the
                // final timeline, so refund their shared semantic edge cost.
                let v=previous[candidate as usize];
                if candidate>=min_gap{
                    let separated=candidate-min_gap;
                    let eligible=previous[separated as usize];
                    if eligible>best_previous{best_previous=eligible;best_start=separated;}
                }
                let contiguous=if fixed_lengths.is_some(){f64::NEG_INFINITY}else{v+2.*cut_penalty[start as usize]};
                // Only a real separated incoming cut gets a bounded reward.
                // A contiguous interval would merge and is never "synced".
                let bonus=if preferred&&min_gap>0&&cut_penalty[start as usize]<=0.05
                    &&!quality.is_empty()&&quality[((start as u64*quality.len()as u64/source as u64)as usize).min(quality.len()-1)]>=0.50{
                    rhythm.get(start as usize).copied().unwrap_or(0.)
                }else{0.};
                let separated=best_previous+bonus;
                if contiguous>separated {chosen_previous=candidate;contiguous}
                else{chosen_previous=best_start;separated}
            };
            if !prior.is_finite()||!source_window_clear(cuts,start,len){continue;}
            // In explicit detector-led subject mode, every selected shot
            // must have measured focal support for most of its duration.
            // No constraint is added to ordinary/reference legacy callers.
            if let Some(s)=support{
                if positive_fraction(s,source,start,len)<0.52||
                   (i==0&&window_score(s,source,start,len.min(fps))<0.25){continue}
            }
            let v=window_score(values,source,start,len)*if preferred{len as f64*n as f64/target as f64}else{1.};
            let displacement=(start as f64+len as f64*0.5-center)/width as f64;
            let diversity_penalty=(0.08*displacement.powi(2)).min(0.13);
            let preference=if i==0&&cadence.is_some_and(|c|c.hook_priority&&c.confidence>=0.45){
                // First half-second must earn the opening on measured raw
                // salience, not simply being frame zero. No subject claims.
                let opening=window_score(values,source,start,len.min((fps/2).max(1)));
                0.22*opening
            }else if i==0&&start==0||i+1==lengths.len()&&start+len==source{0.045}else{0.};
            next[start as usize]=prior+v-diversity_penalty+preference-cut_penalty[start as usize]-cut_penalty[(start+len) as usize]-crate::shot_quality::boundary_penalty(quality,motion,source,start,len);
            if i>0{parent[start as usize]=chosen_previous;}
        }
        previous=next;back.push(parent);used+=len;bin+=width;
    }
    let mut last=0u32;let mut rank=f64::NEG_INFINITY;
    for (i,&v) in previous.iter().enumerate(){if v>rank{rank=v;last=i as u32;}}
    if !rank.is_finite(){return vec![];}
    let mut starts=vec![0;n as usize];
    for i in (0..lengths.len()).rev(){
        if last>source{return vec![];}
        starts[i]=last;if i>0{last=back[i][last as usize];}
    }
    let mut result:Vec<Shot>=Vec::with_capacity(n as usize);
    for (&best,&len) in starts.iter().zip(&lengths){
        let score=window_score(values,source,best,len);
        if let Some(last)=result.last_mut().filter(|r|r.source_in_frames+r.frames==best){
            // Adjacent windows are one shot, because no actual edit exists.
            last.score=(last.score*last.frames as f64+score*len as f64)/(last.frames+len) as f64;
            last.frames+=len;
        }else{result.push(Shot{source_in_frames:best,frames:len,score});}
    }
    result
}
pub async fn analyze(root:&Path,asset:&Asset,fps:u32,requested_frames:u32,cancel:&AtomicBool)->Result<FootagePlan,String>{
    analyze_inner(root,asset,fps,requested_frames,None,cancel,None,0.,None,false,true).await.map(|(plan,_,_)|plan)
}
pub async fn analyze_with_brief(root:&Path,asset:&Asset,fps:u32,requested_frames:u32,brief:&str,cancel:&AtomicBool)->Result<(FootagePlan,crate::semantic::Report),String>{
    analyze_inner(root,asset,fps,requested_frames,Some(brief),cancel,None,0.,None,false,true).await.map(|(plan,report,_)|(plan,report))
}
/// Reference-inspired cadence only; raw source salience/semantic and
/// boundary quality analysis are reused. No reference media or exact
/// shot boundaries enter this function.
pub async fn analyze_with_style(root:&Path,asset:&Asset,fps:u32,requested_frames:u32,brief:&str,cancel:&AtomicBool,target_shot_seconds:f64,confidence:f64,tempo_fractions:[f64;4])->Result<(FootagePlan,crate::semantic::Report),String>{
    analyze_inner(root,asset,fps,requested_frames,Some(brief),cancel,Some(ReferenceCadence{target_seconds:target_shot_seconds,confidence,tempo_fractions,fast_abrupt_target:None,hook_priority:false}),0.,None,false,true).await.map(|(plan,report,_)|(plan,report))
}
/// Counts compare against the unchanged native cadence result; these are
/// measured proximity hints, not beat detection or a guarantee of musicality.
#[derive(Clone,Debug,PartialEq)]
struct PortraitRetrySignal{raw:Vec<f64>,quality:Vec<f64>,motion:Vec<crate::shot_quality::MotionMetrics>,protected:Vec<(u32,u32,f64)>,cells:Vec<[f64;64]>}
// Private, same-analysis proof only; never persisted or accepted from UI.
#[derive(Clone,Debug)]
struct PortraitCutEvidence{path:PathBuf,metadata:std::fs::Metadata,duration_bits:u64,source_frames:u32,fps:u32,bands:Vec<(u32,u32)>}
impl PartialEq for PortraitCutEvidence{
 fn eq(&self,other:&Self)->bool{self.path==other.path&&crate::native_original::same_identity(&self.metadata,&other.metadata)&&self.duration_bits==other.duration_bits&&self.source_frames==other.source_frames&&self.fps==other.fps&&self.bands==other.bands}
}
impl PortraitCutEvidence{
 fn matches(&self,path:&Path,metadata:&std::fs::Metadata,duration:f64,source_frames:u32,fps:u32)->bool{
  self.path==path&&crate::native_original::same_identity(&self.metadata,metadata)&&self.duration_bits==duration.to_bits()&&self.source_frames==source_frames&&self.fps==fps&&fps>0&&source_frames>0&&duration.is_finite()&&duration>0.
   &&self.bands.iter().all(|&(a,b)|a<b&&b<=source_frames)&&self.bands.windows(2).all(|v|v[0].1<v[1].0)
 }
}
#[derive(Clone,Debug,Default,PartialEq)]
pub struct RhythmReport{pub considered:bool,pub applied:bool,pub cuts:usize,pub baseline_matches:usize,pub selected_matches:usize,pub cadence_fidelity:Option<CadenceFidelityReport>,pub fast_cadence_fidelity:Option<CadenceFidelityReport>,pub opening_trim_frames:u32,pub ending_trim_frames:u32,pub existing_cut_splits:usize,pub quality_trim_frames:u32,pub person_panels:Vec<Option<crate::subject_track::PersonPanelProof>>,pub diversity_replaced:usize,pub subject_first_applied:bool,pub subject_before:f64,pub subject_after:f64,pub detector:Option<crate::detection::Observations>,pub detector_class:Option<crate::detection::SubjectClass>,pub detector_applied:bool,pub detector_before:f64,pub detector_after:f64,pub detector_dense:Option<crate::detection::Observations>,pub dense_opener_refined:bool,pub detector_error:Option<&'static str>,pub detector_dense_error:Option<&'static str>,pub source_cut_bands:usize,pub source_cut_safe:bool,pub source_cut_warning:bool,pub verified_framing:Vec<Option<crate::subject_track::VerifiedShot>>,pub dense_replaced:usize,pub dense_retry_samples:usize,pub companion_pair_samples:usize,pub payoff_checked:bool,pub payoff_improved:bool,pub payoff_readable:bool,pub payoff_visual_probes:usize,pub payoff_visual_margin:Option<f64>,pub payoff_visual_supported:bool,pub payoff_visual_competing:bool,pub middle_visual_probes:usize,pub middle_replaced:usize,pub dense_fallback_samples:usize,pub dense_fallback_used:bool,pub hook_checked:bool,pub hook_improved:bool,pub hook_old:Option<crate::subject_track::HookEvidence>,pub hook_new:Option<crate::subject_track::HookEvidence>,pub hook_retry_samples:usize,pub detector_context_only:bool,portrait_retry:Option<PortraitRetrySignal>,portrait_cut_evidence:Option<PortraitCutEvidence>}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct CadenceFidelityReport{
    pub preferred_shots:usize,pub canonical_shots:usize,pub selected_shots:usize,
    pub applied:bool,pub reason:&'static str,
}
fn raw_rhythm(audio:&[u8],duration:f64,source:u32,fps:u32,strength:f64)->Option<Vec<f64>>{
    if !strength.is_finite()||!(0.35..=0.85).contains(&strength)||!crate::reference_style::full_audio_span(audio,duration){return None;}
    let (style,onsets)=crate::reference_style::energy_transients(audio,duration)?;
    if style.onset_events<6||style.regularity<0.55||!style.median_interval_seconds.is_some_and(|v|(0.22..=2.).contains(&v)){return None;}
    let mut k=0;let mut bonuses=vec![0.;source as usize+1];
    for frame in 0..=source{
        let t=frame as f64/fps as f64;
        while k<onsets.len()&&onsets[k]<t{k+=1;}
        if k<onsets.len(){
            let dt=onsets[k]-t;
            if dt<=0.085 {
                // Incoming audio has an existing <=18ms click-prevention
                // fade. Prefer an onset just after the cut, not one erased
                // by trimming the raw signal or landing beneath the fade.
                let proximity=1.-((dt-0.025).abs()/0.085).min(1.);
                bonuses[frame as usize]=0.075*strength/0.85*proximity;
            }
        }
    }
    Some(bonuses)
}
fn rhythm_matches(shots:&[Shot],bonuses:&[f64])->usize{
    shots.iter().skip(1).filter(|s|bonuses.get(s.source_in_frames as usize).is_some_and(|b|*b>0.)).count()
}
fn average_quality(shots:&[Shot],target:u32)->f64{
    shots.iter().map(|s|s.score*s.frames as f64).sum::<f64>()/target.max(1)as f64
}
// A high-confidence cadence may lose genuine beats when the canonical
// optimizer merges touching source windows. Consider a strictly separated
// alternate only if sampled source quality and protected semantics remain
// comparable. Reference times, frames and shot order never enter this gate.
fn low_quality_fraction(shots:&[Shot],quality:&[f64],source:u32,target:u32)->f64{
    let n=quality.len()as f64;
    let mut poor=0.;
    for s in shots{
        let lo=s.source_in_frames as f64*n/source as f64;
        let hi=(s.source_in_frames+s.frames)as f64*n/source as f64;
        for i in lo.floor()as usize..(hi.ceil()as usize).min(quality.len()){
            if quality[i]<0.35{poor+=(hi.min(i as f64+1.)-lo.max(i as f64)).max(0.);}
        }
    }
    (poor/(target as f64*n/source as f64).max(f64::EPSILON)).clamp(0.,1.)
}
fn protected_coverage(shots:&[Shot],lo:u32,hi:u32)->u32{
    shots.iter().map(|s|(s.source_in_frames+s.frames).min(hi).saturating_sub(s.source_in_frames.max(lo))).sum()
}
fn boundary_stats(shots:&[Shot],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],source:u32)->(f64,f64){
    let mut sum=0.;let mut count=0;let mut maximum=0_f64;
    for s in shots{
        let edges=u32::from(s.source_in_frames>0)+u32::from(s.source_in_frames+s.frames<source);
        if edges>0{
            let cost=crate::shot_quality::boundary_penalty(quality,motion,source,s.source_in_frames,s.frames);
            maximum=maximum.max(cost/edges as f64);sum+=cost;count+=edges;
        }
    }
    (sum/count.max(1)as f64,maximum)
}
fn cadence_quality_rejection_with_tradeoff(baseline:&[Shot],candidate:&[Shot],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],protected:&[(u32,u32,f64)],source:u32,target:u32,style_tradeoff:bool)->Option<&'static str>{
    let old=average_quality(baseline,target);
    // Explicit fast cadence may trade a bounded salience difference, but
    // every other source-quality and semantic guard remains unchanged.
    let tolerance=if style_tradeoff{0.08_f64.min(old*0.20)}else{0.02};
    quality_rejection_with_tolerance(baseline,candidate,quality,motion,protected,source,target,tolerance)
}
fn quality_rejection_with_tolerance(baseline:&[Shot],candidate:&[Shot],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],protected:&[(u32,u32,f64)],source:u32,target:u32,tolerance:f64)->Option<&'static str>{
    let old=average_quality(baseline,target);let new=average_quality(candidate,target);
    if new+tolerance<old{return Some("alternate salience loss");}
    if candidate.iter().any(|s|s.score<0.22){return Some("alternate contains a low-salience shot");}
    if low_quality_fraction(candidate,quality,source,target)>low_quality_fraction(baseline,quality,source,target)+0.03{return Some("alternate contains more low-quality source samples");}
    let edges=|s:&Shot|[s.source_in_frames,s.source_in_frames+s.frames];
    let old_edges=baseline.iter().flat_map(edges).collect::<Vec<_>>();
    for &(lo,hi,confidence) in protected {
        if confidence<0.60||hi<=lo||hi>source{continue;}
        if candidate.iter().flat_map(edges).any(|e|lo<e&&e<hi&&!old_edges.contains(&e)){return Some("alternate cuts a protected source moment");}
        let tolerance=((hi-lo)as f64*0.03).ceil()as u32;
        if protected_coverage(candidate,lo,hi).saturating_add(tolerance)<protected_coverage(baseline,lo,hi){return Some("alternate reduces protected source coverage");}
    }
    let (old_mean,old_max)=boundary_stats(baseline,quality,motion,source);
    let (new_mean,new_max)=boundary_stats(candidate,quality,motion,source);
    if new_mean>old_mean+0.025||new_max>old_max+0.04{return Some("alternate introduces weaker sampled boundaries");}
    None
}
#[cfg(test)]
fn cadence_quality_rejection(baseline:&[Shot],candidate:&[Shot],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],protected:&[(u32,u32,f64)],source:u32,target:u32)->Option<&'static str>{
    cadence_quality_rejection_with_tradeoff(baseline,candidate,quality,motion,protected,source,target,false)
}
fn choose_cadence_fidelity(values:&[f64],source:u32,target:u32,fps:u32,protected:&[(u32,u32,f64)],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],cadence:Option<ReferenceCadence>,baseline:Vec<Shot>)->(Vec<Shot>,Option<CadenceFidelityReport>){
    let Some(c)=cadence.filter(|c|c.confidence>=0.75)else{return(baseline,None)};
    let Some((lengths,min_gap))=reference_lengths(target,source-target,fps,c)else{return(baseline,None)};
    choose_fixed_cadence(values,source,target,fps,protected,quality,motion,c,baseline,lengths,min_gap)
}
fn choose_fixed_cadence(values:&[f64],source:u32,target:u32,fps:u32,protected:&[(u32,u32,f64)],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],c:ReferenceCadence,baseline:Vec<Shot>,lengths:Vec<u32>,min_gap:u32)->(Vec<Shot>,Option<CadenceFidelityReport>){
    if lengths.len()<=baseline.len()||lengths.len()<2{return(baseline,None);}
    let mut report=CadenceFidelityReport{preferred_shots:lengths.len(),canonical_shots:baseline.len(),selected_shots:baseline.len(),applied:false,reason:"canonical retained"};
    if quality.is_empty()||motion.len()+1!=quality.len()||quality.iter().any(|x|!x.is_finite()||!(0.0..=1.0).contains(x)){
        report.reason="insufficient reliable raw quality samples";return(baseline,Some(report));
    }
    if source-target<min_gap.saturating_mul((lengths.len()-1)as u32){report.reason="insufficient genuine source gaps";return(baseline,Some(report));}
    let candidate=select_with_rhythm(values,source,target,fps,protected,quality,motion,Some(c),&[],Some(&lengths));
    if candidate.len()!=lengths.len()||!candidate.iter().map(|s|s.frames).eq(lengths.iter().copied())
        ||candidate.iter().map(|s|s.frames).sum::<u32>()!=target
        ||candidate.iter().any(|s|s.frames==0||s.source_in_frames.saturating_add(s.frames)>source)
        ||!candidate.windows(2).all(|w|w[0].source_in_frames+w[0].frames+min_gap<=w[1].source_in_frames){
        report.reason="no valid strictly separated source plan";return(baseline,Some(report));
    }
    let old_error=(median_shot_seconds(&baseline,fps)-c.target_seconds).abs();
    let new_error=(median_shot_seconds(&candidate,fps)-c.target_seconds).abs();
    let tradeoff=c.hook_priority&&c.confidence>=0.75&&c.target_seconds<=1.30
        &&candidate.len()>=baseline.len()+2&&new_error+0.15<=old_error;
    let old_score=average_quality(&baseline,target);let new_score=average_quality(&candidate,target);
    eprintln!("Reference cadence candidate: {} -> {} shots, salience {:.4} -> {:.4}, bounded tradeoff {}",baseline.len(),candidate.len(),old_score,new_score,tradeoff);
    if let Some(reason)=cadence_quality_rejection_with_tradeoff(&baseline,&candidate,quality,motion,protected,source,target,tradeoff){
        report.reason=reason;return(baseline,Some(report));
    }
    report.applied=true;report.selected_shots=candidate.len();
    report.reason=if tradeoff&&new_score+0.02<old_score{"explicit short-form pace within bounded measured salience tradeoff"}else{"quality-gated genuine source cuts"};
    (candidate,Some(report))
}
fn median_shot_seconds(shots:&[Shot],fps:u32)->f64{
    let mut d=shots.iter().map(|s|s.frames).collect::<Vec<_>>();d.sort_unstable();
    if d.is_empty(){return 0.;}
    let k=d.len()/2;
    (if d.len()%2==0{(d[k-1]as f64+d[k]as f64)*0.5}else{d[k]as f64})/fps as f64
}
/// A repeated, strongly abrupt fast reference supports less conservative
/// duration weighting. Test one deterministic alternate plan
/// against the already accepted ordinary reference edit; don't change the
/// measured confidence, selection constraints, or original-audio rhythm.
fn choose_fast_cadence(values:&[f64],source:u32,target:u32,fps:u32,protected:&[(u32,u32,f64)],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],cadence:Option<ReferenceCadence>,baseline:Vec<Shot>)->(Vec<Shot>,Option<CadenceFidelityReport>){
    let Some(c)=cadence.filter(|c|c.confidence>=0.75&&(0.75..=1.30).contains(&c.target_seconds))else{return(baseline,None)};
    let Some(fast_target)=c.fast_abrupt_target.filter(|v|v.is_finite()&&*v>=c.target_seconds&&*v<=c.target_seconds*1.25)else{return(baseline,None)};
    let old_error=(median_shot_seconds(&baseline,fps)-c.target_seconds).abs();
    if old_error<0.12{return(baseline,None);}
    let alternate=ReferenceCadence{target_seconds:fast_target,..c};
    let Some((lengths,gap))=reference_lengths_with_floor(target,source-target,fps,alternate,1.)else{return(baseline,None)};
    if lengths.len()<=baseline.len(){return(baseline,None);}
    // A fast raw edit requires enough measured source quality opportunities
    // per proposed core. Retain the standard edit on sparsely sampled raw.
    if lengths.iter().any(|n|*n as f64*quality.len()as f64/(source as f64)<1.5){
        let report=CadenceFidelityReport{preferred_shots:lengths.len(),canonical_shots:baseline.len(),selected_shots:baseline.len(),applied:false,reason:"insufficient raw quality sampling density for fast cuts"};
        return(baseline,Some(report));
    }
    let (candidate,report)=choose_fixed_cadence(values,source,target,fps,protected,quality,motion,alternate,baseline.clone(),lengths,gap);
    if let Some(mut r)=report{
        if r.applied{
            let new_error=(median_shot_seconds(&candidate,fps)-c.target_seconds).abs();
            let duration=target as f64/fps as f64;
            let old_mean_error=(duration/baseline.len()as f64-fast_target).abs();
            let new_mean_error=(duration/candidate.len()as f64-fast_target).abs();
            if new_error+0.10<=old_error&&new_mean_error<old_mean_error{
                if r.reason!="explicit short-form pace within bounded measured salience tradeoff"{r.reason="corroborated fast cadence; source quality retained";}
                return(candidate,Some(r));
            }
            r.applied=false;r.selected_shots=baseline.len();r.reason="alternate does not materially improve cadence";
        }
        return(baseline,Some(r));
    }
    (baseline,None)
}
fn choose_rhythm_plan(values:&[f64],source:u32,target:u32,fps:u32,protected:&[(u32,u32,f64)],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],cadence:Option<ReferenceCadence>,bonuses:Option<&[f64]>)->(Vec<Shot>,RhythmReport){
    let baseline=select_with_cadence(values,source,target,fps,protected,quality,motion,cadence);
    // Keep the already validated raw-audio rhythm optimizer's canonical
    // shot-count contract unchanged; alternate cadence fidelity is a
    // conservative non-rhythm path (including silent/mixed references).
    let Some(bonuses)=bonuses else{
        let (plan,cadence_fidelity)=choose_cadence_fidelity(values,source,target,fps,protected,quality,motion,cadence,baseline);
        let (plan,fast_cadence_fidelity)=choose_fast_cadence(values,source,target,fps,protected,quality,motion,cadence,plan);
        return (plan,RhythmReport{cadence_fidelity,fast_cadence_fidelity,..Default::default()});
    };
    if baseline.len()<2{return (baseline,RhythmReport::default());}
    let before=rhythm_matches(&baseline,bonuses);
    let mut report=RhythmReport{considered:true,applied:false,cuts:baseline.len()-1,baseline_matches:before,selected_matches:before,cadence_fidelity:None,fast_cadence_fidelity:None,opening_trim_frames:0,ending_trim_frames:0,existing_cut_splits:0,quality_trim_frames:0,person_panels:vec![],diversity_replaced:0,subject_first_applied:false,subject_before:0.,subject_after:0.,detector:None,detector_class:None,detector_applied:false,detector_before:0.,detector_after:0.,detector_dense:None,dense_opener_refined:false,detector_error:None,detector_dense_error:None,source_cut_bands:0,source_cut_safe:false,source_cut_warning:false,verified_framing:vec![],dense_replaced:0,dense_retry_samples:0,companion_pair_samples:0,payoff_checked:false,payoff_improved:false,payoff_readable:false,payoff_visual_probes:0,payoff_visual_margin:None,payoff_visual_supported:false,payoff_visual_competing:false,middle_visual_probes:0,middle_replaced:0,dense_fallback_samples:0,dense_fallback_used:false,hook_checked:false,hook_improved:false,hook_old:None,hook_new:None,hook_retry_samples:0,detector_context_only:false,portrait_retry:None,portrait_cut_evidence:None};
    // The canonical cadence may merge touching nominal windows. Searching
    // those nominal lengths could unmerge them, only to fail the real-shot
    // guard. Reoptimize the real canonical lengths, with no touching starts,
    // and preserve the published duration/count without weakening guards.
    let lengths=baseline.iter().map(|shot|shot.frames).collect::<Vec<_>>();
    let candidate=select_with_rhythm(values,source,target,fps,protected,quality,motion,cadence,bonuses,Some(&lengths));
    let after=rhythm_matches(&candidate,bonuses);
    if candidate.len()==baseline.len()&&candidate.iter().map(|s|s.frames).eq(lengths.iter().copied())&&after>before
        &&average_quality(&candidate,target)+0.02>=average_quality(&baseline,target)
        &&candidate.iter().map(|s|s.frames).sum::<u32>()==target
        &&candidate.windows(2).all(|w|w[0].source_in_frames+w[0].frames<w[1].source_in_frames){
        report.applied=true;report.selected_matches=after;(candidate,report)
    }else{(baseline,report)}
}
pub async fn analyze_with_style_and_rhythm(root:&Path,asset:&Asset,fps:u32,requested_frames:u32,brief:&str,cancel:&AtomicBool,target_shot_seconds:f64,confidence:f64,tempo_fractions:[f64;4],rhythm_strength:f64,fast_abrupt_target:Option<f64>,hook_priority:bool,detector_aspect:Option<f64>,smart_fit:bool)->Result<(FootagePlan,crate::semantic::Report,RhythmReport),String>{
    analyze_inner(root,asset,fps,requested_frames,Some(brief),cancel,Some(ReferenceCadence{target_seconds:target_shot_seconds,confidence,tempo_fractions,fast_abrupt_target,hook_priority}),rhythm_strength,detector_aspect,smart_fit,true).await
}


pub fn portrait_keep_sequence(brief:&str)->bool{
 let b=brief.to_ascii_lowercase(); ["uncut","no cuts","no cutting","do not cut","don't cut","without cuts","no trim","no trimming","do not trim","don't trim","one continuous shot","uninterrupted","full length","full-length","entire video","keep entire","full footage","keep all footage","keep the whole video","whole video","keep original sequence","keep the original sequence","preserve original sequence","preserve the original sequence"].iter().any(|p|b.contains(p))
}
fn portrait_keep_entire(brief:&str)->bool{
 let b=brief.to_ascii_lowercase();
 ["full length","full-length","entire video","keep entire","full footage","keep all footage","keep the whole video","whole video"].iter().any(|p|b.contains(p))
}
pub fn portrait_subject_allowed(brief:&str)->bool{
 let b=brief.to_ascii_lowercase();!portrait_keep_sequence(brief)&&crate::visual::permits_automatic_fit(brief)&&!crate::reference_motion_disabled(brief)&&
 !["full context","keep whole","keep entire","wide shot","wide view","no reframing","no reframe","birthday","no people","without people","no subject first","no subject-first","not subject first","not subject-first","do not prioritize the subject","don't prioritize the subject","do not prioritize subject","don't prioritize subject","no climber","without climber","no athlete","without athlete","no car","without car","no motorcycle","without motorcycle","no bicycle","without bicycle"].iter().any(|p|b.contains(p))
 &&crate::detection::class_for_brief(brief).is_some_and(|c|c!=crate::detection::SubjectClass::Bovine)
}
/// A final contextual view is an explicit editorial instruction, not a
/// lower-confidence crop. Never let the optional crop override it.
pub fn portrait_preserve_ending(brief:&str)->bool{
 let b=brief.to_ascii_lowercase();
 ["keep the final context","keep final context","wide ending","wide final shot","scenic reveal","landscape reveal","pull back","pull-back","zoom out","establishing ending"].iter().any(|p|b.contains(p))
}

fn portrait_old_contained_height(o:&crate::detection::Observations,s:&Shot,fps:u32,class:crate::detection::SubjectClass)->Option<f64>{
 let lo=s.source_in_frames as f64/fps as f64;let hi=(s.source_in_frames+s.frames)as f64/fps as f64;
 let f=o.frames.iter().filter(|f|f.time>=lo-1e-6&&f.time<hi).collect::<Vec<_>>();
 if f.len()<4||f.first()?.time-lo>0.4||hi-f.last()?.time>0.45||f.windows(2).any(|w|w[1].time-w[0].time>0.55){return None}
 // Max relevant box per observed frame, including zero for missing boxes.
 // Failed coherent tracking cannot overstate the new subject-size gain.
 let mut h=f.iter().map(|f|f.boxes.iter().filter(|b|b.class_id==class.id()).map(|b|b.rect().h()).fold(0.,f64::max)).collect::<Vec<_>>();h.sort_by(f64::total_cmp);
 Some(h[h.len()/2]*(9./16./o.aspect()).min(1.))
}
fn portrait_retry_bounds(shots:&[Shot],i:usize,fps:u32)->Option<(u32,u32)>{
 if i==0||i+1>=shots.len()||fps==0{return None}let gap=(fps/2).max(1);
 let lo=shots[i-1].source_in_frames.checked_add(shots[i-1].frames)?.checked_add(gap)?;
 let hi=shots[i+1].source_in_frames.checked_sub(shots[i].frames.checked_add(gap)?)?;
 (lo<=hi).then_some((lo,hi))
}
fn portrait_retry_safe(original:&[Shot],current:&[Shot],i:usize,s:&Shot,signal:&PortraitRetrySignal,source:u32,target:u32,fps:u32,cuts:&[(u32,u32)])->bool{
 let Some((lo,hi))=portrait_retry_bounds(original,i,fps)else{return false};let Some((now_lo,now_hi))=portrait_retry_bounds(current,i,fps)else{return false};
 if s.frames!=original[i].frames||s.source_in_frames<lo.max(now_lo)||s.source_in_frames>hi.min(now_hi)||s.source_in_frames.abs_diff(original[i].source_in_frames)<(fps/4).max(1)||!source_window_clear(cuts,s.source_in_frames,s.frames){return false}
 let q=|s:&Shot|window_score(&signal.quality,source,s.source_in_frames,s.frames);let oldq=q(&original[i]);let newq=q(s);if newq<0.40||newq+0.025<oldq{return false}
 let raw=|s:&Shot|Shot{score:window_score(&signal.raw,source,s.source_in_frames,s.frames),..s.clone()};let base=original.iter().map(raw).collect::<Vec<_>>();let mut trial=current.iter().map(raw).collect::<Vec<_>>();trial[i]=raw(s);
 if trial[i].score<0.22||trial[i].score+0.04<base[i].score||adjacent_same_source_scene(&trial,cuts)>adjacent_same_source_scene(&base,cuts){return false}
 quality_rejection_with_tolerance(&base,&trial,&signal.quality,&signal.motion,&signal.protected,source,target,0.02).is_none()
}
fn portrait_middle_pool(shots:&[Shot],weak:&[(usize,f64)],coarse:&crate::detection::Observations,signal:&PortraitRetrySignal,source:u32,target:u32,fps:u32,cuts:&[(u32,u32)],companion:bool)->Vec<(usize,Shot)>{
 if signal.raw.is_empty()||signal.quality.len()!=signal.raw.len()||signal.motion.len()+1!=signal.raw.len()||signal.cells.len()!=signal.raw.len()||weak.is_empty(){return vec![]}
 let focus=crate::subject_track::focal_samples(coarse,9./16.);if focus.len()!=coarse.frames.len(){return vec![]}
 let base_desc=shots.iter().map(|s|appearance(&signal.cells,source,s,fps)).collect::<Vec<_>>();let base_repeat=repeated_appearance(&base_desc);
 let mut all=Vec::new();for &(i,_) in weak.iter().take(3){let Some((lo,hi))=portrait_retry_bounds(shots,i,fps)else{continue};let len=shots[i].frames;
  let step=(fps/4).max((hi-lo)/64).max(1);let mut starts=(lo..=hi).step_by(step as usize).chain([hi]).collect::<Vec<_>>();
  for &(a,b) in cuts{if (lo..=hi).contains(&b){starts.push(b)}if let Some(s)=a.checked_sub(len).filter(|s|(lo..=hi).contains(s)){starts.push(s)}}
  starts.sort_unstable();starts.dedup();let mut ranked=Vec::new();
  for start in starts{let s=Shot{source_in_frames:start,frames:len,score:window_score(&signal.raw,source,start,len)};
   if !portrait_retry_safe(shots,shots,i,&s,signal,source,target,fps,cuts){continue}
   let a=start as f64/fps as f64;let b=(start+len)as f64/fps as f64;
   let observed=coarse.frames.iter().zip(&focus).filter(|(f,_)|f.time>=a&&f.time<b).collect::<Vec<_>>();if observed.is_empty(){continue}
   let positive=observed.iter().filter_map(|(_,v)|v.as_ref()).filter(|v|v.rect.h()>=0.10&&(!companion||v.companion.is_some())).collect::<Vec<_>>();
   if positive.is_empty()||positive.len()*3<observed.len()*2||(observed.len()==1&&positive[0].confidence<0.65){continue}
   let height=positive.iter().map(|v|v.rect.h()).sum::<f64>()/positive.len()as f64;
   let mut desc=base_desc.clone();desc[i]=appearance(&signal.cells,source,&s,fps);
   let repetition=(repeated_appearance(&desc)-base_repeat).max(0.);
   let rank=0.58*(height/0.30).min(1.)+0.25*positive.len()as f64/observed.len()as f64+0.17*s.score-0.04*repetition;
   ranked.push((rank,s));
  }
  ranked.sort_by(|a,b|b.0.total_cmp(&a.0).then(a.1.source_in_frames.cmp(&b.1.source_in_frames)));
  let mut selected=Vec::<Shot>::new();for (_,s) in ranked{if selected.iter().any(|p|p.source_in_frames.abs_diff(s.source_in_frames)<(fps/2).max(1)){continue}selected.push(s);if selected.len()==2{break}}
  all.push((i,selected));
 }
 // One slot before second proposals. Bounded merged union <=18s for
 // the existing dense runtime, not an assumed sample rate.
 let mut out=Vec::new();for round in 0..2{for(i,choices)in &all{if let Some(s)=choices.get(round){let mut trial=out.clone();trial.push((*i,s.clone()));if merged_retry_ranges(&trial,fps).iter().map(|(a,b)|b-a).sum::<f64>()<=18.000001{out=trial;}}}}
 out
}

// Explicit native pacing choice: keep a positively established weak wide
// ending as a shorter full-source context, and spend the exact transferred
// duration on one independently verified NEW original interval. No new
// crop or duplicate of the final source, and no previous proof is rebound.
#[derive(Clone,Debug,PartialEq)]
struct PortraitClosingPace{before:usize,shot:Shot,trim:u32}
fn portrait_closing_pace_requested(brief:&str)->bool{
 let b=brief.to_lowercase().replace(['’','‘'],"'");
 // Normalize phrasing only for this opt-in gate; contradictory directions
 // must abstain, even if the positive phrase appears later.
 let normalized=format!(" {} ",b.split(|c:char|!c.is_alphanumeric()).filter(|s|!s.is_empty()).collect::<Vec<_>>().join(" "));
 let phrase=|p:&str|normalized.contains(&format!(" {p} "));
 portrait_subject_allowed(&b)&&subject_first_requested(&b)&&portrait_preserve_ending(&b)&&crate::reference_hard_cut_requested(&b)
 &&["keep the final context","keep final context"].iter().any(|p|phrase(p))
 &&crate::detection::class_for_brief(brief)==Some(crate::detection::SubjectClass::Person)&&crate::detection::companion_for_brief(brief).is_none()
 &&!["keep final duration","keep the final duration","keep ending duration","keep the ending duration","hold the ending","hold final","long ending","long final shot","no shortening","do not shorten","don't shorten","keep the full ending","keep full ending","no additional cuts","no more cuts","do not add cuts","don't add cuts","no extra cuts","no hard cuts","no hard cutting","avoid hard cuts","without hard cuts","soft transitions","cross dissolves","only wide","just wide","wide shot only","keep the final context intact","keep final context intact","preserve final length","preserve the final length","preserve ending length","preserve the ending length","hold final shot","hold the final shot"].iter().any(|p|b.contains(p))
 &&!["do not keep final context","do not keep the final context","don t keep final context","don t keep the final context","no need to keep final context","no need to keep the final context","keep final context exactly","keep the final context exactly","keep original ending","keep the original ending","preserve original ending","preserve the original ending","keep final shot","keep the final shot","keep last shot","keep the last shot","keep last shot unchanged","final shot unchanged","ending unchanged","preserve last shot","preserve the last shot","do not change final shot","do not change the final shot","don t change final shot","don t change the final shot","do not change the ending","don t change the ending","never shorten","no extra scene changes","no scene changes","single shot","continuous shot","no cut","not hard cuts","do not use hard cuts","don t use hard cuts","without hard cutting","avoid hard cutting","not subject first","no subject first","do not add a cut","don t add a cut"].iter().any(|p|phrase(p))
}
fn portrait_ending_weak(s:&Shot,fps:u32,o:&crate::detection::Observations,class:crate::detection::SubjectClass)->bool{
 if o.primary!=Some(class)||fps==0||!o.aspect().is_finite(){return false}
 let lo=s.source_in_frames as f64/fps as f64;let d=s.frames as f64/fps as f64;
 // Coherent actual dense subject track, not missing detection, establishes
 // that the full-width contained landscape makes the subject very small.
 if !crate::subject_track::verify_shot(o,o.aspect(),lo,d,fps,false).is_some_and(|v|crate::scoped_fit::complete_track(&v,false)){return false}
 portrait_old_contained_height(o,s,fps,class).is_some_and(|h|h.is_finite()&&h<=0.075&&h>0.)
}
fn closing_reserved_clear(reserved:&[(u32,u32)],start:u32,len:u32,source:u32)->bool{
 let Some(end)=start.checked_add(len)else{return false};
 end<=source&&reserved.iter().all(|&(a,b)|a<b&&b<=source&&(end<=a||start>=b))
}
fn portrait_closing_pace_plan(original:&[Shot],p:&PortraitClosingPace,signal:&PortraitRetrySignal,source:u32,target:u32,fps:u32,cuts:&[(u32,u32)],reserved:&[(u32,u32)])->Option<Vec<Shot>>{
 if !(3..=11).contains(&original.len())||!matches!(fps,24|25|30)||source==0||p.before==0||p.before>=original.len()-1||p.trim!=p.shot.frames||p.trim<(fps*12).div_ceil(10)||p.trim>fps*14/10
  ||signal.raw.is_empty()||signal.quality.len()!=signal.raw.len()||signal.motion.len()+1!=signal.raw.len()||signal.cells.len()!=signal.raw.len()
  ||signal.raw.iter().chain(&signal.quality).any(|x|!x.is_finite()||!(0.0..=1.).contains(x))
  ||signal.cells.iter().flatten().any(|x|!x.is_finite()||!(0.0..=1.000001).contains(x))
  ||cuts.iter().any(|&(a,b)|a>=b||b>source)||signal.protected.iter().any(|&(a,b,c)|a>=b||b>source||!c.is_finite()||!(0.0..=1.).contains(&c))
  ||original.iter().any(|s|s.frames==0||!s.score.is_finite()||s.source_in_frames.checked_add(s.frames).is_none_or(|end|end>source))
  ||original.windows(2).any(|w|w[0].source_in_frames+w[0].frames>w[1].source_in_frames)
  ||original.iter().map(|s|s.frames as u64).sum::<u64>()!=target as u64{return None}
 let old=original.last()?;let tail_len=old.frames.checked_sub(p.trim)?;if tail_len<(fps*12).div_ceil(10)||!source_window_clear(cuts,old.source_in_frames,old.frames){return None}
 let tail_start=old.source_in_frames.checked_add(p.trim)?;let gap=(fps/2).max(1);let prev=&original[p.before-1];let next=&original[p.before];let start=p.shot.source_in_frames;let end=start.checked_add(p.trim)?;
 if start<prev.source_in_frames.checked_add(prev.frames)?.checked_add(gap)?||end.checked_add(gap)?>next.source_in_frames||end>old.source_in_frames||!source_window_clear(cuts,start,p.trim)||!source_window_clear(cuts,tail_start,tail_len)
  ||!closing_reserved_clear(reserved,start,p.trim,source){return None}
 if signal.protected.iter().any(|&(lo,hi,c)|c>=0.60&&lo<tail_start&&hi>old.source_in_frames){return None}
 let q=|a,n|window_score(&signal.quality,source,a,n);let raw=|a,n|window_score(&signal.raw,source,a,n);
 if q(start,p.trim)<0.40||q(start,p.trim)+0.025<q(old.source_in_frames,p.trim)||raw(start,p.trim)<0.22||raw(start,p.trim)+0.04<raw(old.source_in_frames,p.trim)||q(tail_start,tail_len)+0.025<q(old.source_in_frames,old.frames){return None}
 let d=appearance(&signal.cells,source,&p.shot,fps);let l=appearance(&signal.cells,source,prev,fps);let r=appearance(&signal.cells,source,next,fps);
 let cut_between=|a:u32,b:u32|cuts.iter().any(|&(lo,hi)|lo<b&&hi>a);
 if luma_distance(&d.mean,&l.mean)<0.035||luma_distance(&d.mean,&r.mean)<0.035
  ||(!cut_between(prev.source_in_frames+prev.frames,start)&&luma_distance(&l.exit,&d.entry)<0.035)
  ||(!cut_between(end,next.source_in_frames)&&luma_distance(&d.exit,&r.entry)<0.035){return None}
 let mut trial=original.to_vec();let k=trial.len()-1;trial[k]=Shot{source_in_frames:tail_start,frames:tail_len,score:raw(tail_start,tail_len)};trial.insert(p.before,Shot{source_in_frames:start,frames:p.trim,score:raw(start,p.trim)});
 if trial.iter().map(|s|s.frames as u64).sum::<u64>()!=target as u64||trial.windows(2).any(|w|w[0].source_in_frames+w[0].frames>w[1].source_in_frames)||trial.last()?.source_in_frames+trial.last()?.frames!=old.source_in_frames+old.frames||trial.iter().any(|s|s.source_in_frames+s.frames>source){return None}
 // Normalized repetition avoids rejecting a new real cut merely because
 // the edit contains another interval; each new boundary must still pass.
 let penalty=|shots:&[Shot]|{let desc=shots.iter().map(|s|appearance(&signal.cells,source,s,fps)).collect::<Vec<_>>();let n=desc.len()as f64;let max=2.8*(n-1.)+0.4*(n*(n-1.)/2.-(n-1.));repeated_appearance(&desc)/max.max(1.)};
 if penalty(&trial)>penalty(original)+0.025{return None}
 let normalized=|s:&Shot|Shot{score:raw(s.source_in_frames,s.frames),..s.clone()};let base=original.iter().map(normalized).collect::<Vec<_>>();let check=trial.iter().map(normalized).collect::<Vec<_>>();
 if quality_rejection_with_tolerance(&base,&check,&signal.quality,&signal.motion,&signal.protected,source,target,0.02).is_some(){return None}Some(trial)
}
fn portrait_closing_pace_pool(original:&[Shot],coarse:&crate::detection::Observations,ending:&crate::detection::Observations,signal:&PortraitRetrySignal,source:u32,target:u32,fps:u32,cuts:&[(u32,u32)],reserved:&[(u32,u32)])->Vec<PortraitClosingPace>{
 let Some(last)=original.last()else{return vec![]};if !(3..=11).contains(&original.len())||!matches!(fps,24|25|30)||coarse.primary!=Some(crate::detection::SubjectClass::Person)||!portrait_ending_weak(last,fps,ending,crate::detection::SubjectClass::Person){return vec![]}
 let min=(fps*12).div_ceil(10);let cap=(fps*14/10).min(last.frames.saturating_sub(min));if cap<min{return vec![]}
 let focus=crate::subject_track::focal_samples(coarse,9./16.);if focus.len()!=coarse.frames.len(){return vec![]}let gap=(fps/2).max(1);let mut ranked=Vec::new();let mut lengths=vec![cap,min];lengths.dedup();
 for len in lengths{for i in 1..original.len()-1{let Some(lo)=original[i-1].source_in_frames.checked_add(original[i-1].frames).and_then(|x|x.checked_add(gap))else{continue};let Some(hi)=original[i].source_in_frames.checked_sub(len+gap)else{continue};if hi<lo{continue}
  let step=(fps/4).max((hi-lo)/48).max(1);let mut starts=(lo..=hi).step_by(step as usize).chain([hi]).collect::<Vec<_>>();
  for (f,v)in coarse.frames.iter().zip(&focus){if v.is_none(){continue}let t=(f.time*fps as f64).round()as u32;for s in [t,t.saturating_sub(len/2),t.saturating_sub(len.saturating_sub(1))]{if (lo..=hi).contains(&s){starts.push(s)}}}
  for &(a,b)in cuts{if (lo..=hi).contains(&b){starts.push(b)}if let Some(s)=a.checked_sub(len).filter(|s|(lo..=hi).contains(s)){starts.push(s)}}starts.sort_unstable();starts.dedup();
  for start in starts{let p=PortraitClosingPace{before:i,shot:Shot{source_in_frames:start,frames:len,score:window_score(&signal.raw,source,start,len)},trim:len};if portrait_closing_pace_plan(original,&p,signal,source,target,fps,cuts,reserved).is_none(){continue}
   let a=start as f64/fps as f64;let b=(start+len)as f64/fps as f64;let obs=coarse.frames.iter().zip(&focus).filter(|(f,_)|f.time>=a&&f.time<b).collect::<Vec<_>>();if obs.is_empty(){continue}
   let pos=obs.iter().filter_map(|(_,v)|v.as_ref()).filter(|v|v.rect.h()>=0.12).collect::<Vec<_>>();if pos.is_empty()||pos.len()*3<obs.len()*2||(obs.len()==1&&pos[0].confidence<0.65){continue}
   let h=pos.iter().map(|v|v.rect.h()).sum::<f64>()/pos.len()as f64;let d=appearance(&signal.cells,source,&p.shot,fps);let novelty=[appearance(&signal.cells,source,&original[i-1],fps),appearance(&signal.cells,source,&original[i],fps)].iter().map(|n|luma_distance(&d.mean,&n.mean)).fold(1.,f64::min);
   let rank=0.52*(h/0.30).min(1.)+0.23*pos.len()as f64/obs.len()as f64+0.15*(novelty/0.15).min(1.)+0.10*p.shot.score;ranked.push((rank,p));
  }
 }}ranked.sort_by(|a,b|b.0.total_cmp(&a.0).then(b.1.trim.cmp(&a.1.trim)).then(a.1.shot.source_in_frames.cmp(&b.1.shot.source_in_frames)).then(a.1.before.cmp(&b.1.before)));
 // Candidates must be disjoint, so the next exact check never searches
 // around an OCR failure within an already examined source window.
 let mut out=Vec::<PortraitClosingPace>::new();for (_,p)in ranked{if out.iter().any(|x|p.shot.source_in_frames<x.shot.source_in_frames+x.trim&&p.shot.source_in_frames+p.trim>x.shot.source_in_frames){continue}out.push(p);if out.len()==2{break}}out
}

// Independent positive spatial corroboration, never blending boxes or
// inventing an absent optional observation. A persistent rival abstains.
fn portrait_optional_spatial_corroboration(samples:&[crate::subject_track::FocalSample],original:&crate::detection::Observations)->bool{
 let mut observed=0usize;let mut compatible=0usize;let mut rivals=0usize;
 let mut used=std::collections::BTreeSet::new();
 for sample in samples{
  let Some((i,frame))=original.frames.iter().enumerate().min_by(|a,b|(a.1.time-sample.time).abs().total_cmp(&(b.1.time-sample.time).abs()))else{continue};
  if (frame.time-sample.time).abs()>0.08||!used.insert(i){continue}
  let boxes=frame.boxes.iter().filter(|b|b.class_id==crate::detection::SubjectClass::Person.id()).collect::<Vec<_>>();if boxes.is_empty(){continue}
  observed+=1;let (sx,sy)=sample.rect.center();let sh=sample.rect.h();if sh<=0.{return false}
  let near=|r:crate::detection::Box2|{let(x,y)=r.center();let ratio=r.h()/sh;((x-sx).hypot(y-sy)<=0.05||r.iou(sample.rect)>=0.30)&&(0.5..=2.).contains(&ratio)};
  if boxes.iter().any(|b|near(b.rect())){compatible+=1;}
  if boxes.iter().any(|b|{let r=b.rect();let(x,y)=r.center();!near(r)&&(x-sx).hypot(y-sy)>0.07&&r.h()>=sh*0.7}){rivals+=1;}
 }
 observed>=3&&observed*2>=samples.len()&&compatible*3>=observed*2&&rivals*3<observed
}
fn portrait_optional_track_readable(v:&crate::subject_track::VerifiedShot,old:f64)->bool{
 old.is_finite()&&old>=0.&&crate::scoped_fit::complete_track(v,false)
  &&v.median_height>=0.08&&v.opening_height>=0.07&&v.closing_height>=0.07&&v.median_height>=old+0.04&&v.median_height>=old*1.5
}
// A real visible reveal only: preserve the original sequence exactly and
// independently clear the shorter suffix before applying any new crop.
fn portrait_reveal_track(v:&crate::subject_track::VerifiedShot,old:f64)->bool{
 portrait_optional_track_readable(v,old)&&v.median_height>=0.12&&v.opening_height>=0.10&&v.closing_height>=0.08
}
fn portrait_reveal_parts(s:&Shot,prefix:u32,fps:u32)->Option<(Shot,Shot)>{
 if fps==0||prefix<(fps+1)/2||prefix>fps*9/10||s.frames.checked_sub(prefix)?<(fps*14).div_ceil(10){return None}
 let tail=s.source_in_frames.checked_add(prefix)?;s.source_in_frames.checked_add(s.frames)?;
 Some((Shot{frames:prefix,..s.clone()},Shot{source_in_frames:tail,frames:s.frames-prefix,..s.clone()}))
}
fn portrait_reveal_candidate(s:&Shot,fps:u32,original:&crate::detection::Observations,recovery:&crate::detection::Observations,cuts:&[(u32,u32)])->Option<(u32,f64)>{
 use crate::detection::SubjectClass::Person;
 if fps==0||original.primary!=Some(Person)||recovery.primary!=Some(Person)||(recovery.aspect()/original.aspect()-1.).abs()>0.025||!source_window_clear(cuts,s.source_in_frames,s.frames){return None}
 let lo=s.source_in_frames as f64/fps as f64;let d=s.frames as f64/fps as f64;
 // Only actual optional full-track failure, specifically a missing initial
 // sampled person. Never split to route around an OCR/readability rejection.
 if crate::subject_track::verify_shot(recovery,9./16.,lo,d,fps,true).is_some_and(|v|crate::scoped_fit::complete_track(&v,false)){return None}
 let frames=recovery.frames.iter().filter(|f|f.time>=lo-1e-6&&f.time<lo+d).collect::<Vec<_>>();let first=*frames.first()?;
 if frames.len()<5||first.time-lo>0.30||first.boxes.iter().any(|b|b.class_id==Person.id()){return None}
 for f in frames.iter().skip(1).filter(|f|f.boxes.iter().any(|b|b.class_id==Person.id())){
  let start=(f.time*fps as f64+1e-5).floor()as u32;let Some(prefix)=start.checked_sub(s.source_in_frames)else{continue};let Some((_,suffix))=portrait_reveal_parts(s,prefix,fps)else{continue};
  let a=suffix.source_in_frames as f64/fps as f64;let n=suffix.frames as f64/fps as f64;
  let Some(old)=portrait_old_contained_height(original,&suffix,fps,Person)else{continue};
  if let Some(v)=crate::subject_track::verify_shot(recovery,9./16.,a,n,fps,true){
   if portrait_reveal_track(&v,old)&&portrait_optional_spatial_corroboration(&v.samples,original)&&v.samples.first().is_some_and(|x|x.time-a<=0.20){return Some((prefix,old))}
  }
 }
 None
}

// Full context ending may move to a later unselected scene only when the
// explicitly requested paired-subject edit asks for clear action. Static
// foreground evidence is selection-only, never a crop or activity claim.
fn portrait_foreground_payoff_requested(brief:&str)->bool{
 let b=brief.to_lowercase().replace(['’','‘'],"'");
 portrait_subject_allowed(brief)&&subject_first_requested(brief)&&crate::reference_hard_cut_requested(brief)
 &&crate::detection::companion_for_brief(brief).is_some()
 &&["keep the final context","keep final context"].iter().any(|p|b.contains(p))
 &&["show ","action","payoff","highlight","trick"].iter().any(|p|b.contains(p))
 &&!["keep original ending","keep the original ending","keep the last shot","keep last shot","last shot unchanged","ending unchanged","final shot unchanged","preserve original ending","preserve the original ending","preserve final source","keep exact ending","keep final context intact","keep the final context intact","do not change the ending","don't change the ending","do not replace","don't replace","no changes to the ending","same ending","hold the ending","original final shot","keep final duration","keep ending duration","no more cuts","no additional cuts","no hard cuts","no hard cutting","without hard cuts","avoid hard cuts","avoid hard cutting","do not use hard cuts","don't use hard cuts","not hard cuts","soft transitions","cross dissolves","do not keep final context","do not keep the final context","don't keep final context","don't keep the final context","no need to keep the final context","scenic reveal","landscape reveal","no motion","keep final context exactly","keep the final context exactly","keep final shot","keep the final shot","preserve last shot","preserve the last shot","do not change the final shot","don't change the final shot","no scene changes","single shot","continuous shot","do not show","don't show"].iter().any(|p|b.contains(p))
}
async fn original_foreground_frames(path:&Path,duration:f64,cancel:&AtomicBool)->Result<Option<(Vec<u8>,Vec<f64>)>,String>{
 use crate::foreground::{CAP,N,pts};
 if !(2.0..=60.).contains(&duration){return Ok(None)}
 let mut c=Command::new("ffmpeg");
 c.args(["-hide_banner","-loglevel","info","-nostdin","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,"-i"]).arg(path);
 // select existing actual source frames using actual PTS; no fps filter,
 // interpolation, duplication, or guessed sampling clock.
 c.args(["-map","0:V:0","-an","-sn","-dn","-filter_threads","1","-t",&format!("{duration:.6}"),"-vf","setpts=PTS-STARTPTS,select='isnan(prev_selected_t)+gte(t-prev_selected_t,0.199)',scale=160:90:flags=area,setsar=1,format=gray,showinfo","-frames:v",&CAP.to_string(),"-fps_mode","passthrough","-pix_fmt","gray","-threads:v","1","-f","rawvideo","pipe:1"]);
 let (bytes,stderr)=match bounded_ocr_child(&mut c,None,CAP*N,512*1024,Duration::from_secs(30),cancel).await{Ok(v)=>v,Err(e)if e==CANCELLED=>return Err(e),Err(_)=>return Ok(None)};
 if bytes.len()%N!=0{return Ok(None)}
 let Some(t)=pts(&stderr,bytes.len()/N,duration)else{return Ok(None)};Ok(Some((bytes,t)))
}
fn portrait_foreground_candidate(original:&[Shot],phases:&[crate::foreground::Phase],signal:&PortraitRetrySignal,source:u32,target:u32,fps:u32,cuts:&[(u32,u32)],reserved:&[(u32,u32)])->Option<(Shot,crate::foreground::Evidence,f64)>{
 if original.len()<3||original.len()>12||!matches!(fps,24|25|30)||source==0||signal.raw.is_empty()||signal.quality.len()!=signal.raw.len()||signal.motion.len()+1!=signal.raw.len()||signal.cells.len()!=signal.raw.len()
 ||original.iter().any(|s|s.frames==0||s.source_in_frames.checked_add(s.frames).is_none_or(|n|n>source))||original.iter().map(|s|s.frames as u64).sum::<u64>()!=target as u64||original.windows(2).any(|p|p[0].source_in_frames+p[0].frames>p[1].source_in_frames){return None}
 let old=original.last()?;let end=old.source_in_frames.checked_add(old.frames)?;
 if old.frames<fps*2||old.frames>fps*5||!source_window_clear(cuts,old.source_in_frames,old.frames)||signal.protected.iter().any(|&(lo,hi,c)|c>=0.60&&lo<end&&hi>old.source_in_frames){return None}
 let lo=old.source_in_frames as f64/fps as f64;let hi=end as f64/fps as f64;
 let measured=phases.iter().find_map(|p|crate::foreground::evidence(p,lo,hi))?;
 if measured.score>0.4{return None}
 let lower=end.checked_add((fps/2).max(1))?;let upper=source.checked_sub(old.frames)?;if lower>upper{return None}
 let raw=|s:&Shot|Shot{score:window_score(&signal.raw,source,s.source_in_frames,s.frames),..s.clone()};let base=original.iter().map(raw).collect::<Vec<_>>();
 let old_raw=base.last()?.score;let old_q=window_score(&signal.quality,source,old.source_in_frames,old.frames);
 // Enumerate bounded exact-frame candidates only *after* the previously
 // chosen source endpoint, separated by an observed abrupt change.
 let step=(fps/6).max(1);let mut starts=(lower..=upper).step_by(step as usize).chain([upper]).collect::<Vec<_>>();for &(_,b)in cuts{if (lower..=upper).contains(&b){starts.push(b)}}starts.sort_unstable();starts.dedup();
 let mut best:Option<(Shot,crate::foreground::Evidence,f64)>=None;let old_cells=appearance(&signal.cells,source,old,fps);
 for start in starts{
  let n=old.frames;let finish=start+n;
  if !cuts.iter().any(|&(a,b)|a>=end&&b<=start)||!source_window_clear(cuts,start,n)||!closing_reserved_clear(reserved,start,n,source){continue}
  let a=start as f64/fps as f64;let b=finish as f64/fps as f64;
  let Some(e)=phases.iter().find_map(|p|crate::foreground::evidence(p,a,b))else{continue};
  if e.score<0.65||e.score<measured.score+0.25{continue}
  let s=Shot{source_in_frames:start,frames:n,score:window_score(&signal.raw,source,start,n)};
  let q=window_score(&signal.quality,source,start,n);if q<0.40||q+0.025<old_q||s.score<0.22||s.score+0.04<old_raw{continue}
  let cells=appearance(&signal.cells,source,&s,fps);if luma_distance(&cells.mean,&old_cells.mean)<0.035{continue}
  let mut trial=base.clone();*trial.last_mut()?=s.clone();
  if adjacent_same_source_scene(&trial,cuts)>adjacent_same_source_scene(&base,cuts)||quality_rejection_with_tolerance(&base,&trial,&signal.quality,&signal.motion,&signal.protected,source,target,0.02).is_some(){continue}
  if best.as_ref().is_none_or(|(prior,v,_)|e.score>v.score+1e-9||(e.score-v.score).abs()<1e-9&&s.score>prior.score){best=Some((s,e,measured.score))}
 }
 best
}
fn foreground_spatial_anchors(frames:&[crate::detection::FrameObservation],e:&crate::foreground::Evidence,s:&Shot,fps:u32)->usize{
 if fps==0{return 0}
 let lo=s.source_in_frames as f64/fps as f64;let hi=(s.source_in_frames+s.frames)as f64/fps as f64;
 let mut confirmed=Vec::<(usize,f64,f64)>::new();
 for f in frames.iter().filter(|f|f.time>=lo&&f.time<hi){
  let Some((i,r))=e.regions.iter().enumerate().min_by(|(_,a),(_,b)|(a.time-f.time).abs().total_cmp(&(b.time-f.time).abs()))else{continue};
  if (r.time-f.time).abs()>0.100001||confirmed.iter().any(|(j,_,_)|*j==i){continue}
  let region=crate::detection::Box2{l:r.l,t:r.t,r:r.r,b:r.b};
  if let Some(p)=f.boxes.iter().filter(|p|p.class_id==0&&p.score>=0.42).filter(|p|{
   let rect=p.rect();let(x,y)=rect.center();x>=region.l&&x<=region.r&&y>=region.t&&y<=region.b&&rect.visible_in(region)>=0.50&&region.visible_in(rect)>=0.20
  }).max_by(|a,b|a.score.total_cmp(&b.score)){confirmed.push((i,f.time,p.score))}
 }
 // At least two separate measured positive hypotheses, one reasonably
 // confident; no cross-model, cross-frame equipment pair, or inferred event.
 if confirmed.len()>=2&&confirmed.iter().any(|(_,_,c)|*c>=0.50)&&confirmed.last().unwrap().1-confirmed.first().unwrap().1>=0.50{confirmed.len()}else{0}
}

pub struct PortraitHighlightProofs{
 pub cores:Vec<Option<crate::subject_track::VerifiedShot>>,
 pub contain_readability:Vec<crate::portrait_readability::ContainMeasurement>,
 pub retry_samples:u32,pub retry_candidates:usize,pub retry_slots:Vec<usize>,
 pub samples:u32,pub box_samples:usize,pub companion:bool,
 pub reveal:Option<(usize,u32)>,pub reveal_samples:u32,
 pub closing_pace:Option<(usize,u32)>,pub closing_pace_samples:u32,pub closing_pace_proposals:usize,pub closing_ending_samples:u32,
 pub foreground_samples:usize,pub foreground_proposed:bool,pub foreground_anchors:usize,pub foreground_roi_samples:usize,pub foreground_adopted:Option<(u32,u32)>,
 pub optional_samples:u32,pub optional_slots:Vec<usize>,pub optional_note:Option<&'static str>,
 pub cut_scan_reused:bool,pub coarse_note:Option<&'static str>,
 pub note:&'static str,
 path:PathBuf,original:std::fs::Metadata,
}
impl PortraitHighlightProofs{
 pub fn verify_identity(&self,root:&Path,asset:&Asset)->Result<(),String>{
  let path=source_path(root,asset)?;
  if path!=self.path||!std::fs::symlink_metadata(&path).is_ok_and(|m|crate::native_original::same_identity(&self.original,&m)){return Err("Original footage changed during portrait analysis; previous edit kept".into())}Ok(())
 }
}
/// Explicit portrait Highlights uses no reference measurements. Exact duration
/// and chronological original cores are preserved. Fresh local dense samples
/// authorize only matching cut-clear cores with positive OCR clearance.
pub async fn analyze_highlights_portrait(root:&Path,asset:&Asset,fps:u32,requested:u32,brief:&str,allow_closing_pace:bool,cancel:&AtomicBool)->Result<(FootagePlan,crate::semantic::Report,PortraitHighlightProofs),String>{
 let path=source_path(root,asset)?;let original=std::fs::symlink_metadata(&path).map_err(|_|"Original footage unavailable")?;
 let allowed=portrait_subject_allowed(brief);
 let cadence=allowed.then_some(ReferenceCadence{target_seconds:2.65,confidence:0.,tempo_fractions:[0.;4],fast_abrupt_target:None,hook_priority:true});
 // The user's explicit portrait subject-safe option is an editorial
 // subject-first preference for a supported literal topic, not a
 // detected event or a reconstructed reference. Keep the original brief
 // unchanged in the project; only local analysis receives this cue.
 let editorial_brief=if allowed&&!subject_first_requested(brief){format!("{brief}. Subject first.")}else{brief.to_owned()};
 let (mut plan,report,rhythm)=analyze_inner(root,asset,fps,requested,Some(&editorial_brief),cancel,cadence,0.,allowed.then_some(9./16.),allowed,false).await?;
 if plan.duration_frames!=requested.min(plan.source_frames)||rhythm.quality_trim_frames!=0{return Err("Portrait Highlights exact-duration audit failed; previous edit kept".into())}
 if portrait_keep_entire(brief)&&requested<plan.source_frames{return Err("The requested duration cannot retain the entire original; choose a longer duration. Previous edit kept.".into())}
 if portrait_keep_sequence(brief){plan.shots=vec![Shot{source_in_frames:0,frames:plan.duration_frames,score:0.}];}
 let mut proof=PortraitHighlightProofs{cores:vec![None;plan.shots.len()],contain_readability:vec![],retry_samples:0,retry_candidates:0,retry_slots:vec![],samples:0,box_samples:0,companion:false,reveal:None,reveal_samples:0,closing_pace:None,closing_pace_samples:0,closing_pace_proposals:0,closing_ending_samples:0,foreground_samples:0,foreground_proposed:false,foreground_anchors:0,foreground_roi_samples:0,foreground_adopted:None,optional_samples:0,optional_slots:vec![],optional_note:None,cut_scan_reused:false,coarse_note:rhythm.detector_error,note:"No explicit supported subject-first portrait request; full source retained",path:path.clone(),original};
 proof.verify_identity(root,asset)?;
 if !allowed||plan.display_aspect<=9./16.+0.01{return Ok((plan,report,proof))}
 let verified=async{
  let Some(class)=crate::detection::class_for_brief(brief)else{return Ok::<_,String>(())};
  let companion=crate::detection::companion_for_brief(brief);proof.companion=companion.is_some();
  proof.note="Optional subject model, continuity or source OCR did not establish a safe portrait crop";
  let info=metadata(&path,cancel).await?;let aspect=display_aspect(&info)?;
  let duration=crate::proxy::video_duration(&info)?.min(asset.duration);
  if !duration.is_finite()||duration<0.5||duration>MAX_SOURCE_SECONDS||(aspect/plan.display_aspect-1.).abs()>0.001||(duration*fps as f64+1e-6).floor() as u32!=plan.source_frames{return Err("Original portrait source metadata changed; previous edit kept".into())}
  proof.verify_identity(root,asset)?;
  let cuts=if let Some(verified)=rhythm.portrait_cut_evidence.as_ref(){
   let current=std::fs::symlink_metadata(&path).map_err(|_|"Original portrait source unavailable")?;
   if !verified.matches(&path,&current,duration,plan.source_frames,fps){return Err("Original portrait cut evidence no longer matches source; previous edit kept".into())}
   proof.cut_scan_reused=true;verified.bands.clone()
  }else{match source_discontinuities(&path,duration,plan.source_frames,fps,cancel).await{
   Ok(c)=>c,Err(e) if e==CANCELLED=>return Err(e),Err(_)=>{proof.note="Original abrupt source-change scan unavailable; full context retained";return Ok(())}
  }};
  proof.verify_identity(root,asset)?;
  let preserve_ending=portrait_preserve_ending(brief);
  // Reserve the original pre-alternate selected source windows and any
  // later uncertain/rejected text intervals from a new pacing insertion.
  let mut reserved_pace=plan.shots.iter().map(|s|(s.source_in_frames,s.source_in_frames+s.frames)).collect::<Vec<_>>();
  // Bounded exact core subset: first at most six cut-safe cores of 0.8–7s.
  let cores=plan.shots.iter().enumerate().filter(|(i,s)|!(preserve_ending&&*i+1==plan.shots.len())&&s.frames>=fps*4/5&&s.frames<=fps*7&&source_window_clear(&cuts,s.source_in_frames,s.frames)).take(6).collect::<Vec<_>>();
  if cores.is_empty(){proof.note="No exact cut-clear portrait core eligible for focal verification";return Ok(())}
  let ranges=cores.iter().map(|(_,s)|(s.source_in_frames as f64/fps as f64,(s.source_in_frames+s.frames) as f64/fps as f64)).collect::<Vec<_>>();
  let canonical=path.canonicalize().map_err(|_|"Original portrait source unavailable")?;
  let obs=match crate::detection::infer_ranges_with_companion(&canonical,duration,class,companion,&ranges,cancel).await?{Ok(o)=>o,Err(reason)=>{proof.note=reason;return Ok(())}};
  proof.samples=obs.sample_count;proof.box_samples=obs.frames.iter().filter(|f|f.boxes.iter().any(|b|b.class_id==class.id())).count();
  if obs.primary!=Some(class)||(obs.aspect()/aspect-1.).abs()>0.025{return Ok(())}
  let mut weak=Vec::new();
  for(i,s)in cores{
   if let Some(m)=crate::portrait_readability::measure_contain(&asset.id,s,fps,aspect,class,&obs){proof.contain_readability.push(m);}
   let lo=s.source_in_frames as f64/fps as f64;let d=s.frames as f64/fps as f64;
   let Some(v)=crate::subject_track::verify_shot(&obs,9./16.,lo,d,fps,true).filter(|v|crate::scoped_fit::complete_track(v,companion.is_some()))else{
    if i>0&&i+1<plan.shots.len(){if let Some(h)=portrait_old_contained_height(&obs,s,fps,class){weak.push((i,h));}}
    continue
   };
   if scoped_text_veto(&path,&info,aspect,9./16.,lo,d,fps,&v,cancel).await?==Some(false){proof.cores[i]=Some(v);}
   // OCR veto or uncertainty on valid geometry never triggers a replacement.
  }
  let mut reveal_proposal:Option<(usize,Shot,u32,f64)>=None;let mut alternate_text_blocked=Vec::<usize>::new();
  // Independently verified same-core recovery only for original person
  // geometry failures, never on an OCR veto/uncertainty, approved crop,
  // first/last context, or a paired-equipment request. No mixed track.
  if crate::reference_hard_cut_requested(brief)&&class==crate::detection::SubjectClass::Person&&companion.is_none()&&!rhythm.detector_context_only&&!weak.is_empty()&&duration<=60.
   &&std::env::var_os("EG_YOLOX_MODEL").is_some()&&std::env::var_os("EG_YOLOX_HELPER").is_some(){
   weak.sort_by(|a,b|a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
   let mut selected=weak.iter().take(3).copied().collect::<Vec<_>>();selected.sort_by_key(|x|x.0);
   while selected.iter().map(|(i,_)|plan.shots[*i].frames as f64/fps as f64).sum::<f64>()>18.000001{selected.pop();}
   let ranges=selected.iter().map(|(i,_)|{let s=&plan.shots[*i];(s.source_in_frames as f64/fps as f64,(s.source_in_frames+s.frames)as f64/fps as f64)}).collect::<Vec<_>>();
   let mut text_blocked=Vec::new();
   if !ranges.is_empty(){match crate::detection::infer_yolox_portrait_ranges(&canonical,duration,&ranges,cancel).await?{
    Ok(recovery) if recovery.primary==Some(class)&&(recovery.aspect()/aspect-1.).abs()<=0.025=>{
     proof.optional_samples=recovery.sample_count;proof.optional_note=Some("Independent optional same-core detector sampled; no mixed tracks or inferred event");
     for (i,old) in selected{let s=&plan.shots[i];if proof.cores[i].is_some()||!source_window_clear(&cuts,s.source_in_frames,s.frames){continue}
      let lo=s.source_in_frames as f64/fps as f64;let d=s.frames as f64/fps as f64;
      let geometry=crate::subject_track::verify_shot(&recovery,9./16.,lo,d,fps,true).filter(|v|crate::scoped_fit::complete_track(v,false));
      let Some(v)=geometry else{
       if preserve_ending&&!plan.has_audio&&i+2==plan.shots.len(){if let Some((prefix,baseline))=portrait_reveal_candidate(s,fps,&obs,&recovery,&cuts){reveal_proposal=Some((i,s.clone(),prefix,baseline));}}
       continue
      };
      if !portrait_optional_track_readable(&v,old)||!portrait_optional_spatial_corroboration(&v.samples,&obs){continue}
      if scoped_text_veto_optional_recovery(&path,&info,aspect,9./16.,lo,d,fps,&v,cancel).await?!=Some(false){text_blocked.push(i);continue}
      let mut clip=crate::model::Clip::new("Media",0.,d,"");clip.asset_id=asset.id.clone();clip.source_in=lo;clip.motion="none".into();clip.effects.fit="contain".into();
      if !crate::scoped_fit::apply_verified_crop(&mut clip,&asset.id,s.source_in_frames,s.frames,fps,false,false,Some(&v)){continue}
      proof.cores[i]=Some(v);proof.optional_slots.push(i);
     }
    },Ok(_)=>proof.optional_note=Some("Independent optional detector geometry mismatch"),Err(reason)=>proof.optional_note=Some(reason)
   }}
   // An uncertain or vetoed source-text check never turns into an alternate;
   // approved slots are also excluded from subsequent independent proposals.
   weak.retain(|(i,_)|proof.cores[*i].is_none()&&!text_blocked.contains(i));
  }
  if crate::reference_hard_cut_requested(brief)&&!weak.is_empty()&&!rhythm.detector_context_only{
   if let (Some(signal),Some(coarse))=(rhythm.portrait_retry.as_ref(),rhythm.detector.as_ref().filter(|o|o.primary==Some(class)&&(o.aspect()/aspect-1.).abs()<=0.025)){
    weak.sort_by(|a,b|a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));weak.truncate(3);
    let original=plan.shots.clone();
    let pool=portrait_middle_pool(&original,&weak,coarse,signal,plan.source_frames,plan.duration_frames,fps,&cuts,companion.is_some());proof.retry_candidates=pool.len();
    let ranges=merged_retry_ranges(&pool,fps);
    if !ranges.is_empty(){if let Ok(retry)=crate::detection::infer_ranges_with_companion(&canonical,duration,class,companion,&ranges,cancel).await?{
     proof.retry_samples=retry.sample_count;
     if retry.primary==Some(class)&&(retry.aspect()/aspect-1.).abs()<=0.025{
      let mut options=Vec::new();
      for (i,s) in pool{let lo=s.source_in_frames as f64/fps as f64;let d=s.frames as f64/fps as f64;let old=weak.iter().find(|x|x.0==i).map(|x|x.1).unwrap_or(1.);
       if let Some(v)=crate::subject_track::verify_shot(&retry,9./16.,lo,d,fps,true).filter(|v|crate::scoped_fit::complete_track(v,companion.is_some())&&v.median_height>=0.12&&v.opening_height>=0.10&&v.closing_height>=0.08&&v.median_height>=old+0.05&&v.median_height>=old*1.5){let gain=v.median_height-old;options.push((i,s,v,gain));}
      }
      options.sort_by(|a,b|b.3.total_cmp(&a.3).then(a.0.cmp(&b.0)).then(a.1.source_in_frames.cmp(&b.1.source_in_frames)));
      for (i,s,v,_) in options{if proof.cores[i].is_some()||!portrait_retry_safe(&original,&plan.shots,i,&s,signal,plan.source_frames,plan.duration_frames,fps,&cuts){continue}
       let lo=s.source_in_frames as f64/fps as f64;let d=s.frames as f64/fps as f64;
       if scoped_text_veto(&path,&info,aspect,9./16.,lo,d,fps,&v,cancel).await?!=Some(false){alternate_text_blocked.push(i);reserved_pace.push((s.source_in_frames,s.source_in_frames+s.frames));continue}
       let mut clip=crate::model::Clip::new("Media",0.,d,"");clip.asset_id=asset.id.clone();clip.source_in=lo;clip.motion="none".into();clip.effects.fit="contain".into();
       if !crate::scoped_fit::apply_verified_crop(&mut clip,&asset.id,s.source_in_frames,s.frames,fps,false,companion.is_some(),Some(&v)){continue}
       plan.shots[i]=s;proof.cores[i]=Some(v);proof.retry_slots.push(i);
      }
     }
    }}
   }
  }
  if let Some((i,old,prefix,baseline))=reveal_proposal{
   // One unchanged original penultimate weak core, silent hard-cut only,
   // never an OCR veto/uncertain or accepted alternate. All other cores
   // remain untouched, including the explicitly requested wide final shot.
   if preserve_ending&&!plan.has_audio&&i+2==plan.shots.len()&&weak.iter().any(|x|x.0==i)&&!alternate_text_blocked.contains(&i)&&proof.cores[i].is_none()&&plan.shots[i].source_in_frames==old.source_in_frames&&plan.shots[i].frames==old.frames&&source_window_clear(&cuts,old.source_in_frames,old.frames){
    if let Some((head,tail))=portrait_reveal_parts(&old,prefix,fps){
     let a=tail.source_in_frames as f64/fps as f64;let n=tail.frames as f64/fps as f64;
     proof.verify_identity(root,asset)?;
     if let Ok(fresh)=crate::detection::infer_yolox_portrait_ranges(&canonical,duration,&[(a,a+n)],cancel).await?{
      proof.reveal_samples=fresh.sample_count;
      if fresh.primary==Some(class)&&(fresh.aspect()/aspect-1.).abs()<=0.025{
       if let Some(v)=crate::subject_track::verify_shot(&fresh,9./16.,a,n,fps,true).filter(|v|portrait_reveal_track(v,baseline)&&portrait_optional_spatial_corroboration(&v.samples,&obs)&&v.samples.first().is_some_and(|x|x.time-a<=0.20)){
        if scoped_text_veto_optional_recovery(&path,&info,aspect,9./16.,a,n,fps,&v,cancel).await?==Some(false){
         let mut clip=crate::model::Clip::new("Media",0.,n,"");clip.asset_id=asset.id.clone();clip.source_in=a;clip.motion="none".into();clip.effects.fit="contain".into();
         if crate::scoped_fit::apply_verified_crop(&mut clip,&asset.id,tail.source_in_frames,tail.frames,fps,false,false,Some(&v)){
          proof.verify_identity(root,asset)?;
          plan.shots[i]=head;plan.shots.insert(i+1,tail);proof.cores.insert(i+1,Some(v));
          for k in proof.retry_slots.iter_mut().chain(proof.optional_slots.iter_mut()){if *k>i{*k+=1}}
          proof.reveal=Some((i,prefix));
          if plan.shots.iter().map(|s|s.frames).sum::<u32>()!=plan.duration_frames||proof.cores.len()!=plan.shots.len(){return Err("Portrait reveal exact frame audit failed; previous edit kept".into())}
         }
        }
       }
      }
     }
    }
   }
  }
  if allow_closing_pace&&portrait_closing_pace_requested(brief)&&!plan.has_audio&&!rhythm.detector_context_only&&proof.cores.last().is_some_and(|v|v.is_none())&&(3..=11).contains(&plan.shots.len()){
   if let (Some(signal),Some(coarse),Some(last))=(rhythm.portrait_retry.as_ref(),rhythm.detector.as_ref().filter(|o|o.primary==Some(class)&&(o.aspect()/aspect-1.).abs()<=0.025),plan.shots.last().filter(|s|s.frames>=2*(fps*12).div_ceil(10)&&source_window_clear(&cuts,s.source_in_frames,s.frames))){
    // Measure the weakness of the existing whole-source final interval
    // independently. This observation authorizes no crop, OCR override
    // or reuse of that source interval in the proposed added shot.
    let lo=last.source_in_frames as f64/fps as f64;let d=last.frames as f64/fps as f64;proof.verify_identity(root,asset)?;
    if let Ok(ending)=crate::detection::infer_ranges_with_companion(&canonical,duration,class,None,&[(lo,lo+d)],cancel).await?{
     proof.closing_ending_samples=ending.sample_count;
     if ending.primary==Some(class)&&(ending.aspect()/aspect-1.).abs()<=0.025{
      let original=plan.shots.clone();let pool=portrait_closing_pace_pool(&original,coarse,&ending,signal,plan.source_frames,plan.duration_frames,fps,&cuts,&reserved_pace);
      proof.closing_pace_proposals=pool.len();
      let flat=pool.iter().map(|p|(p.before,p.shot.clone())).collect::<Vec<_>>();let ranges=merged_retry_ranges(&flat,fps);
      if !ranges.is_empty(){proof.verify_identity(root,asset)?;
       if let Ok(fresh)=crate::detection::infer_ranges_with_companion(&canonical,duration,class,None,&ranges,cancel).await?{
        proof.closing_pace_samples=fresh.sample_count;
        if fresh.primary==Some(class)&&(fresh.aspect()/aspect-1.).abs()<=0.025{
         let mut options=pool.into_iter().filter_map(|p|{let a=p.shot.source_in_frames as f64/fps as f64;let n=p.shot.frames as f64/fps as f64;let v=crate::subject_track::verify_shot(&fresh,9./16.,a,n,fps,true).filter(|v|crate::scoped_fit::complete_track(v,false)&&v.median_height>=0.15&&v.opening_height>=0.10&&v.closing_height>=0.10)?;Some((p,v))}).collect::<Vec<_>>();
         options.sort_by(|a,b|b.1.median_height.total_cmp(&a.1.median_height).then(a.0.shot.source_in_frames.cmp(&b.0.shot.source_in_frames)));
         for (p,v)in options{
          let Some(trial)=portrait_closing_pace_plan(&original,&p,signal,plan.source_frames,plan.duration_frames,fps,&cuts,&reserved_pace)else{continue};
          let lo=p.shot.source_in_frames as f64/fps as f64;let d=p.shot.frames as f64/fps as f64;
          // One exact text attempt on the chosen unused interval. No
          // searching around text uncertainty to force a new cut.
          if scoped_text_veto(&path,&info,aspect,9./16.,lo,d,fps,&v,cancel).await?!=Some(false){break}
          let mut clip=crate::model::Clip::new("Media",0.,d,"");clip.asset_id=asset.id.clone();clip.source_in=lo;clip.motion="none".into();clip.effects.fit="contain".into();
          if !crate::scoped_fit::apply_verified_crop(&mut clip,&asset.id,p.shot.source_in_frames,p.shot.frames,fps,false,false,Some(&v)){break}
          proof.verify_identity(root,asset)?;let i=p.before;plan.shots=trial;proof.cores.insert(i,Some(v));
          for k in proof.retry_slots.iter_mut().chain(proof.optional_slots.iter_mut()){if *k>=i{*k+=1}}if let Some((k,_))=proof.reveal.as_mut(){if *k>=i{*k+=1}}
          proof.closing_pace=Some((i,p.trim));if proof.cores.len()!=plan.shots.len()||plan.shots.iter().map(|s|s.frames).sum::<u32>()!=plan.duration_frames{return Err("Portrait closing pace frame audit failed; previous edit kept".into())}break
         }
        }
       }
      }
     }
    }
   }
  }
  // This distinct path is available only for paired-subject context edits,
  // after all focal/crop decisions. Keep the original wide geometry and the
  // exact count/lengths. Never use it to rescue an OCR-rejected crop.
  if allow_closing_pace&&portrait_foreground_payoff_requested(brief)&&!plan.has_audio&&!rhythm.detector_context_only&&duration<=60.&&
   (1.5..=2.0).contains(&aspect)&&proof.cores.last().is_some_and(|v|v.is_none())&&class==crate::detection::SubjectClass::Person{
   if let (Some(signal),Some(last))=(rhythm.portrait_retry.as_ref(),plan.shots.last().cloned()){
    let start=last.source_in_frames as f64/fps as f64;let d=last.frames as f64/fps as f64;
    if last.source_in_frames+last.frames+fps/2<plan.source_frames&&source_window_clear(&cuts,last.source_in_frames,last.frames){
     proof.verify_identity(root,asset)?;
     if let Some((pixels,times))=original_foreground_frames(&canonical,duration,cancel).await?{
      proof.foreground_samples=times.len();proof.verify_identity(root,asset)?;
      if let Some(phases)=crate::foreground::phases(&pixels,&times,&cuts,plan.source_frames,fps,start,cancel){
       stopped(cancel)?;
       if let Some((new,e,old_score))=portrait_foreground_candidate(&plan.shots,&phases,signal,plan.source_frames,plan.duration_frames,fps,&cuts,&reserved_pace){
        proof.foreground_proposed=true;
        let a=new.source_in_frames as f64/fps as f64;let b=a+d;
        eprintln!("Contained foreground candidate: measured old {:.3}, new {:.3}, {}/{} actual foreground samples",old_score,e.score,e.active,e.total);
        // One independent exact-source detector scan for spatial anchoring;
        // do not claim a paired track or permit reframing from this evidence.
        if let Ok(fresh)=crate::detection::infer_ranges_with_companion(&canonical,duration,class,companion,&[(start,start+d),(a,b)],cancel).await?{
         if fresh.primary==Some(class)&&(fresh.aspect()/aspect-1.).abs()<=0.025{
          let existing=fresh.frames.iter().filter(|f|f.time>=start&&f.time<start+d).map(|f|f.time).collect::<Vec<_>>();
          let mut gaps=existing.windows(2).map(|w|w[1]-w[0]).collect::<Vec<_>>();gaps.sort_by(f64::total_cmp);
          let measured=existing.len()>=((d*3.).ceil()as usize).max(8)&&existing.first().is_some_and(|t|*t-start<=0.35)&&existing.last().is_some_and(|t|start+d-*t<=0.40)
           &&gaps.iter().all(|g|*g>0.&&*g<=0.5)&&gaps.get(gaps.len()/2).is_some_and(|g|*g<=0.333334);
          let old_paired=crate::subject_track::contained_equipment_evidence(&fresh,start,d,true).is_some();
          // A zero foreground cue is an abstention, not proof of weak
          // imagery. Require independently observed small subject size
          // in the existing full-context composition as well.
          let old_weak=portrait_old_contained_height(&fresh,&last,fps,class).is_some_and(|h|h>0.&&h<=0.075);
          proof.foreground_anchors=foreground_spatial_anchors(&fresh.frames,&e,&new,fps);
          // One predetermined exact original tile pass if full-display
          // subject anchors were insufficient. The entire region sample
          // list is derived from measured geometry, not detector output.
          // Never combine full-display and tile observations or retry
          // different tile geometries to force a positive result.
          if measured&&old_weak&&!old_paired&&proof.foreground_anchors<2{
           if let Some(companion)=companion{
            let n=e.regions.len();let pick=if n>16{(0..16).map(|i|i*(n-1)/15).collect::<Vec<_>>()}else{(0..n).collect()};
            let tiles=pick.into_iter().map(|i|{let r=e.regions[i];[r.time,r.l,r.t,r.r,r.b]}).collect::<Vec<_>>();
            proof.verify_identity(root,asset)?;
            if let Ok(local)=crate::detection::infer_foreground_regions(&canonical,duration,companion,&tiles,cancel).await?{
             if (local.aspect()/aspect-1.).abs()<=0.025{
              proof.foreground_roi_samples=local.frames.len();
              // Replace, don't accumulate or combine spatial hypotheses.
              proof.foreground_anchors=foreground_spatial_anchors(&local.frames,&e,&new,fps);
             }
            }
           }
          }
          if measured&&old_weak&&!old_paired&&proof.foreground_anchors>=2{
           proof.verify_identity(root,asset)?;
           if let Some(m)=crate::portrait_readability::measure_contain(&asset.id,&new,fps,aspect,class,&fresh){proof.contain_readability.push(m);}
           let i=plan.shots.len()-1;plan.shots[i]=new;
           proof.foreground_adopted=Some((plan.shots[i].source_in_frames,plan.shots[i].frames));
           if proof.cores.len()!=plan.shots.len()||proof.cores[i].is_some()||plan.shots.iter().map(|s|s.frames).sum::<u32>()!=plan.duration_frames{return Err("Contained foreground selection frame audit failed; previous edit kept".into())}
          }
         }
        }
       }
      }
     }
    }
   }
  }
  if proof.cores.iter().any(|v|v.is_some()){proof.note="At least one exact core passed sampled focal-track and bounded OCR clearance";}Ok(())
 }.await;
 proof.verify_identity(root,asset)?;stopped(cancel)?;verified?;
 Ok((plan,report,proof))
}

async fn raw_subject_cues(path:&Path,duration:f64,cancel:&AtomicBool)->Result<Vec<f64>,String>{
    let rate=(MAX_SAMPLES as f64/duration).min(2.).max(1./duration);
    let mut cmd=ffmpeg(path);
    cmd.args(["-map","0:V:0","-an","-sn","-dn","-filter_threads","1","-t",&format!("{duration:.6}"),
        "-vf",&format!("fps=fps={rate:.8}:start_time=0,scale=96:96:flags=area,format=rgb24"),"-frames:v",&MAX_SAMPLES.to_string(),
        "-pix_fmt","rgb24","-threads:v","1","-f","rawvideo","pipe:1"]);
    let data=bounded(&mut cmd,MAX_SAMPLES*crate::reframe::RGB_BYTES,Duration::from_secs(35),cancel,"Raw focal-cue sampling").await?;
    Ok(crate::reframe::cue_strengths(&data))
}
fn subject_first_requested(brief:&str)->bool{
    let b=brief.to_ascii_lowercase();
    ["subject first","subject-first","prioritize subject","prioritize the subject","prioritize athlete","prioritize the athlete","athlete first","athlete-first","prioritize the player","story first","story-first","prioritize story","action first","action-first"].iter().any(|p|b.contains(p))
        && !["no cuts","uncut","keep entire","full footage"].iter().any(|p|b.contains(p))
}
fn quality_duration_requested(brief:&str)->bool{
    let normalized=format!(" {} ",brief.to_ascii_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|s|!s.is_empty()).collect::<Vec<_>>().join(" "));
    let has=|x:&str|normalized.contains(&format!(" {x} "));
    ["quality over duration","allow shorter","allow a shorter edit"].iter().any(|x|has(x))
        &&has("hard cuts")&&!crate::shortform::sound_enabled(brief)&&subject_first_requested(brief)
        &&!["no shortening","no shorter","do not shorten","don t shorten","do not allow shorter","don t allow shorter","never shorten","exact duration","exact requested duration","keep duration","keep exact duration","keep the duration","keep original duration","keep entire","full footage","uncut","no cuts","no hard cuts","avoid hard cuts","without hard cuts","cross dissolve","dissolves","soft transitions"].iter().any(|x|has(x))
}
#[derive(Clone)]
enum QualityCore{Portrait(crate::subject_track::VerifiedShot),Panel(crate::subject_track::PersonPanelProof)}
impl QualityCore{fn verified(&self)->&crate::subject_track::VerifiedShot{match self{Self::Portrait(v)=>v,Self::Panel(p)=>&p.verified}}}
fn quality_final_candidates(o:&crate::detection::Observations,old:&Shot,source:u32,fps:u32,values:&[f64],quality:&[f64],protected:&[(u32,u32,f64)],earlier:u32,target:u32)->Vec<(Shot,QualityCore,f64)>{
    if fps==0||old.frames<fps*3/2||earlier+old.frames!=target||o.primary!=Some(crate::detection::SubjectClass::Person){return vec![]}
    let min=fps*3/2;let max=(fps*3).min(old.frames);let step=(fps/5).max(1);let end=old.source_in_frames+old.frames;
    let mut out=Vec::new();
    for n in (min..=max).step_by(step as usize).chain(std::iter::once(max)){
        if earlier+n<(fps*15/2).max(target.div_ceil(2))||earlier+n+fps/2>target{continue}
        for start in (old.source_in_frames..=end-n).step_by(step as usize).chain(std::iter::once(end-n)){
            if protected.iter().any(|&(a,b,_)|b>old.source_in_frames&&(a<start||b>start+n)){continue}
            let q=window_score(quality,source,start,n);if q<0.40{continue}
            let lo=start as f64/fps as f64;let d=n as f64/fps as f64;
            let portrait=crate::subject_track::verify_shot(o,9./16.,lo,d,fps,true)
                .filter(|v|crate::scoped_fit::complete_track(v,false)&&v.median_height>=0.18&&v.closing_height>=0.12
                    &&crate::subject_track::dominant_person_track(o,v,lo,d,9./16.).is_some()).map(QualityCore::Portrait);
            let core=portrait.or_else(||crate::subject_track::verify_person_panel(o,start,n,fps).map(QualityCore::Panel));
            if let Some(core)=core{
                let height=match &core{QualityCore::Portrait(v)=>v.median_height,QualityCore::Panel(p)=>p.on_screen_height};
                let p=if matches!(&core,QualityCore::Panel(_)){0.035}else{0.};
                let score=0.45*n as f64/(fps*3)as f64+0.35*height.min(1.)+0.20*window_score(values,source,start,n)-p;
                out.push((Shot{source_in_frames:start,frames:n,score:window_score(values,source,start,n)},core,score));
            }
        }
    }
    out.sort_by(|a,b|b.2.total_cmp(&a.2).then(a.0.source_in_frames.cmp(&b.0.source_in_frames)));
    out.dedup_by(|a,b|a.0.source_in_frames==b.0.source_in_frames&&a.0.frames==b.0.frames);
    out.truncate(3);out
}
fn average_cue(shots:&[Shot],cue:&[f64],source:u32,target:u32)->f64{
    shots.iter().map(|s|window_score(cue,source,s.source_in_frames,s.frames)*s.frames as f64).sum::<f64>()/target.max(1)as f64
}
fn subject_first_candidate(values:&[f64],cues:&[f64],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],protected:&[(u32,u32,f64)],source:u32,target:u32,fps:u32,baseline:&[Shot],cadence:Option<ReferenceCadence>)->Option<(Vec<Shot>,f64,f64)>{
    if cues.len()!=values.len()||quality.len()!=values.len()||quality.len()<3||motion.len()+1!=quality.len()||baseline.len()<4||source<target.saturating_mul(2)||
       cues.iter().filter(|&&x|x>=0.25).count()<5||target<fps*8||target>fps*60{return None}
    let n=((target as f64/(fps as f64*2.65)).round()as u32).clamp(3,12).min((baseline.len()as u32).saturating_sub(1));
    if n<3||source-target<(n-1)*(fps/2){return None}
    let lengths=(0..n).map(|i|target/n+u32::from(i<target%n)).collect::<Vec<_>>();
    // Distinct from grayscale novelty: when coherent focal evidence exists,
    // prioritize longer windows containing it. This also preserves the
    // semantic ranked values and protected moment constraints.
    let weighted=values.iter().zip(cues).map(|(v,c)|(0.52*v+0.48*c).clamp(0.,1.)).collect::<Vec<_>>();
    let mut candidate=select_with_rhythm(&weighted,source,target,fps,protected,quality,motion,cadence,&[],Some(&lengths));
    if candidate.len()!=lengths.len()||candidate.iter().map(|s|s.frames).sum::<u32>()!=target||
       candidate.windows(2).any(|p|p[0].source_in_frames+p[0].frames+(fps/2)>p[1].source_in_frames){return None}
    for s in &mut candidate{s.score=window_score(values,source,s.source_in_frames,s.frames);}
    let before=average_cue(baseline,cues,source,target);
    let after=average_cue(&candidate,cues,source,target);
    // Require measurable actual cue gain, not simply fewer cuts. Normal
    // quality floor, protected coverage and boundary constraints remain.
    let hook=|s:&Shot|window_score(cues,source,s.source_in_frames,s.frames.min(fps));
    if after<before+0.07||candidate.first().zip(baseline.first()).is_none_or(|(a,b)|hook(a)+0.03<hook(b)||hook(a)<0.12)||candidate.iter().map(|s|window_score(cues,source,s.source_in_frames,s.frames)).filter(|&v|v>=0.18).count()*2<candidate.len()
        ||cadence_quality_rejection_with_tradeoff(baseline,&candidate,quality,motion,protected,source,target,true).is_some(){return None}
    Some((candidate,before,after))
}
fn refine_detected_opening(shots:&mut[Shot],dense:&crate::detection::Observations,target_aspect:f64,raw:&[f64],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],source:u32,total:u32,fps:u32,earliest:u32,cuts:&[(u32,u32)])->bool{
    let Some(old)=shots.first().cloned()else{return false};
    if earliest>=old.source_in_frames{return false}
    let focal=crate::subject_track::focal_samples(dense,target_aspect);
    let evidence=|start:u32,len:u32|{
        let a=start as f64/fps as f64;let b=(start+len)as f64/fps as f64;
        let mut count=0usize;let mut positive=0usize;let mut sum=0.;
        for (f,v) in dense.frames.iter().zip(&focal){
            if f.time>=a&&f.time<b{count+=1;if let Some(s)=v{positive+=1;sum+=s.score;}}
        }
        if count<4{(0.,0.)}else{(positive as f64/count as f64,sum/count as f64)}
    };
    let (old_cov,old_score)=evidence(old.source_in_frames,old.frames);
    if old_cov>=0.9{return false}
    let before=shots.to_vec();let mut best=(old.clone(),old_cov,old_score);
    for start in (earliest..old.source_in_frames).step_by((fps/8).max(1)as usize){
        if !source_window_clear(cuts,start,old.frames){continue}
        let (cov,score)=evidence(start,old.frames);
        if cov<old_cov+0.12||cov<0.78||score+0.04<old_score||cov+0.01<best.1||cov<=best.1+0.01&&score<=best.2+0.01{continue}
        let s=Shot{source_in_frames:start,frames:old.frames,score:window_score(raw,source,start,old.frames)};
        if s.score<0.22{continue}
        shots[0]=s.clone();
        if quality_rejection_with_tolerance(&before,shots,quality,motion,&[],source,total,0.055).is_none(){best=(s,cov,score)}
    }
    shots[0]=best.0;
    shots[0].source_in_frames!=old.source_in_frames
}
/// Candidate shot plans from actual target-crop-compatible detector
/// hypotheses. The previous full-frame visual model is auxiliary here;
/// it cannot force a low-visibility viewport into the output.
fn detector_candidate(raw:&[f64],ranked:&[f64],support:&[f64],companion:&[f64],cells:&[[f64;64]],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],source:u32,target:u32,fps:u32,baseline:&[Shot],cadence:Option<ReferenceCadence>,cuts:&[(u32,u32)],shorter:bool)->Option<(Vec<Shot>,f64,f64)>{
    if raw.len()!=support.len()||ranked.len()!=raw.len()||raw.len()!=quality.len()||motion.len()+1!=quality.len()||source<target.saturating_mul(2)||target<fps*8||target>fps*60||support.iter().filter(|&&x|x>0.24).count()<5{return None}
    let before=average_cue(baseline,support,source,target);
    let hook_score=|s:&Shot|window_score(support,source,s.source_in_frames,s.frames.min(fps));
    let old_hook=baseline.first().map_or(0.,hook_score);
    let mut old=baseline.to_vec();for s in &mut old{s.score=window_score(raw,source,s.source_in_frames,s.frames);}
    let weight=raw.iter().zip(ranked).zip(support).enumerate().map(|(i,((a,b),s))|(0.30*a+0.12*b+0.58*s+0.10*companion.get(i).copied().unwrap_or(0.)).clamp(0.,1.)).collect::<Vec<_>>();
    let desired=(target as f64/(fps as f64*2.8)).round()as u32;
    let (nmin,nmax)=if shorter{
        let n=((target as f64/fps as f64/1.65).round()as u32).clamp(5,10);
        (n.saturating_sub(1).max(4),(n+1).min(12))
    }else{(desired.saturating_sub(1).clamp(3,10),(desired+1).clamp(3,12))};
    let mut best:Option<(Vec<Shot>,f64,f64)>=None;
    for n in nmin..=nmax{
        if source-target<(n-1)*(fps/2){continue}
        let lengths=if shorter{
            // A bounded dense fallback can use complete shorter action
            // windows only after the requested longer plan was impossible.
            (0..n).map(|i|target/n+u32::from(i<target%n)).collect::<Vec<_>>()
        }else{
            let opening=(fps as f64*1.8).round()as u32;
            let end=(fps as f64*2.8).round()as u32;
            if target<=opening+end+(n-2)*fps{continue}
            let rem=target-opening-end;
            let mut lengths=vec![opening];
            lengths.extend((0..n-2).map(|i|rem/(n-2)+u32::from(i<rem%(n-2))));
            lengths.push(end);lengths
        };
        if lengths.iter().any(|&l|l>fps*4){continue}
        // The optional full-frame hypotheses contribute score, but cannot
        // protect visibly empty crop windows in explicit subject-first mode.
        // Preserve source frame and actual image quality guards instead.
        let mut s=select_supported_rhythm(&weight,source,target,fps,&[],quality,motion,cadence,&[],Some(&lengths),Some(support),cuts);
        if s.len()!=lengths.len()||s.iter().map(|v|v.frames).sum::<u32>()!=target||s.windows(2).any(|w|w[0].source_in_frames+w[0].frames+fps/2>w[1].source_in_frames){eprintln!("Crop-aware candidate {} has no supported exact path",n);continue}
        // Prefer an earlier equally supported opening within a bounded
        // three-second neighborhood. This retains natural action lead-in
        // rather than beginning mid-motion merely for raw pixel salience.
        let opener=s[0].clone();
        let first_support=window_score(support,source,opener.source_in_frames,opener.frames);
        let first_hook=hook_score(&opener);
        let earliest=opener.source_in_frames.saturating_sub(fps*3);
        for start in (earliest..opener.source_in_frames).step_by((fps/6).max(1)as usize){
            if !source_window_clear(cuts,start,opener.frames){continue}
            let alt=Shot{source_in_frames:start,frames:opener.frames,score:window_score(raw,source,start,opener.frames)};
            if alt.score>=0.22&&positive_fraction(support,source,start,opener.frames)>=0.85
                &&window_score(support,source,start,opener.frames)+0.04>=first_support&&hook_score(&alt)+0.035>=first_hook{
                s[0]=alt;break;
            }
        }
        for shot in &mut s{shot.score=window_score(raw,source,shot.source_in_frames,shot.frames);}
        let after=average_cue(&s,support,source,target);let hook=hook_score(&s[0]);
        // Raw luma/motion salience is a proxy, not subject visibility. A
        // confirmed large increase in actual crop-compatible box support
        // can trade at most 0.12 of raw salience, but no absolute quality,
        // weak-sample or bad-boundary tolerance is relaxed.
        let tolerance=if after>=before+0.22&&hook>=old_hook+0.20{0.12_f64.min(average_quality(&old,target)*0.20)}else{0.08_f64.min(average_quality(&old,target)*0.20)};
        let rejection=quality_rejection_with_tolerance(&old,&s,quality,motion,&[],source,target,tolerance);
        eprintln!("Crop-aware candidate {} support {:.3}->{:.3} hook {:.3}->{:.3}, raw salience {:.3}->{:.3}, guard {:?}, windows {:?}",n,before,after,old_hook,hook,average_quality(&old,target),average_quality(&s,target),rejection,s.iter().map(|x|(x.source_in_frames,x.frames,positive_fraction(support,source,x.source_in_frames,x.frames))).collect::<Vec<_>>());
        if hook<0.30||hook+0.03<old_hook||after<before+0.06||
            s.iter().any(|v|positive_fraction(support,source,v.source_in_frames,v.frames)<0.52||!source_window_clear(cuts,v.source_in_frames,v.frames))||
            rejection.is_some(){continue}
        // Prefer a candidate with genuine adjacent viewpoint contrast,
        // strictly after meeting detector support and raw quality gates.
        // Normalizing by pair count avoids penalizing a longer sequence
        // simply for containing more real shots.
        let repeat=if cells.len()==raw.len(){
            let a=s.iter().map(|v|appearance(cells,source,v,fps)).collect::<Vec<_>>();
            let n=s.len()as f64;let max=2.8*(n-1.)+0.4*(n*(n-1.)/2.-(n-1.));
            repeated_appearance(&a)/max.max(1.)
        }else{0.};
        let companion_bonus=if companion.len()==support.len(){0.12*average_cue(&s,companion,source,target)}else{0.};
        let merit=after+0.25*hook+0.06*window_score(support,source,s.last().unwrap().source_in_frames,s.last().unwrap().frames)-0.19*repeat+companion_bonus;
        eprintln!("Crop-aware candidate {} normalized repeat {:.3}, merit {:.3}",n,repeat,merit);
        if best.as_ref().is_none_or(|x|merit>x.2){best=Some((s,after,merit));}
    }
    best.map(|(s,a,_)|(s,before,a))
}

// Describe the actual anticipated portrait aperture, not the full wide
// source frame. Detector evidence is a bounded focal-cue hypothesis. The
// appearance descriptor is only a secondary diversity tie-break.
fn crop_luma_cells(pixels:&[u8],obs:&crate::detection::Observations,target:f64,duration:f64)->Vec<[f64;64]>{
    let n=pixels.len()/PIXELS;if n==0{return vec![]}
    let focus=crate::subject_track::focal_samples(obs,target);
    let w=(target/obs.aspect()).min(1.);let h=(obs.aspect()/target).min(1.);
    let step=if obs.frames.len()>1{(obs.frames.last().unwrap().time-obs.frames[0].time)/(obs.frames.len()-1)as f64}else{0.5};
    pixels.chunks_exact(PIXELS).enumerate().map(|(i,f)|{
        let t=(i as f64+0.5)*duration/n as f64;
        let p=obs.frames.iter().enumerate().min_by(|(_,a),(_,b)|(a.time-t).abs().total_cmp(&(b.time-t).abs()))
            .and_then(|(j,a)|if (a.time-t).abs()<=step.min(2.)*0.65{focus.get(j).copied().flatten()}else{None});
        let (cx,cy)=p.map_or((0.5,0.5),|p|p.rect.center());
        let x0=(cx-w/2.).clamp(0.,1.-w);let y0=(cy-h/2.).clamp(0.,1.-h);
        let mut d=[0.;64];
        for cy in 0..8{for cx in 0..8{for sy in 0..4{for sx in 0..4{
            let x=((x0+w*(cx as f64+(sx as f64+0.5)/4.)/8.)*SIDE as f64).floor()as usize;
            let y=((y0+h*(cy as f64+(sy as f64+0.5)/4.)/8.)*SIDE as f64).floor()as usize;
            d[cy*8+cx]+=f[y.min(SIDE-1)*SIDE+x.min(SIDE-1)]as f64/(16.*255.);
        }}}}d
    }).collect()
}
#[derive(Clone,Copy)]
struct ShotAppearance{mean:[f64;64],entry:[f64;64],exit:[f64;64]}
fn appearance(cells:&[[f64;64]],source:u32,s:&Shot,fps:u32)->ShotAppearance{
    let edge=(fps/2).max(1).min(s.frames);
    ShotAppearance{mean:window_cells(cells,source,s.source_in_frames,s.frames),
        entry:window_cells(cells,source,s.source_in_frames,edge),
        exit:window_cells(cells,source,s.source_in_frames+s.frames-edge,edge)}
}
fn repeated_appearance(a:&[ShotAppearance])->f64{
    let near=|d:f64|(1.-d/0.115).clamp(0.,1.);
    let mut total=0.;
    for i in 0..a.len(){for j in i+1..a.len(){
        total+=if j==i+1{1.2*near(luma_distance(&a[i].mean,&a[j].mean))+1.6*near(luma_distance(&a[i].exit,&a[j].entry))}
            else{0.4*near(luma_distance(&a[i].mean,&a[j].mean))};
    }}total
}
fn diversify_supported_windows(cells:&[[f64;64]],raw:&[f64],support:&[f64],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],source:u32,target:u32,fps:u32,baseline:&[Shot],cuts:&[(u32,u32)])->(Vec<Shot>,usize){
    if cells.len()!=raw.len()||support.len()!=raw.len()||baseline.len()<4||baseline.len()>12{return(baseline.to_vec(),0)}
    let mut shots=baseline.to_vec();
    let mut desc=shots.iter().map(|s|appearance(cells,source,s,fps)).collect::<Vec<_>>();
    let initial=repeated_appearance(&desc);let mut penalty=initial;
    let initial_support=average_cue(baseline,support,source,target);
    for _ in 0..2{for i in 1..shots.len()-1{
        let old=shots[i].clone();let old_desc=desc[i];let old_support=window_score(support,source,old.source_in_frames,old.frames);
        let gap=(fps/2).max(1);
        let lo=shots[i-1].source_in_frames+shots[i-1].frames+gap;
        let Some(hi)=shots[i+1].source_in_frames.checked_sub(old.frames+gap)else{continue};
        if hi<lo||old.source_in_frames<lo||old.source_in_frames>hi{continue}
        let step=(fps/3).max((hi-lo)/48).max(1);
        let mut chosen=(old.clone(),old_desc,penalty);
        for start in (lo..=hi).step_by(step as usize).chain(std::iter::once(hi)){
            if !source_window_clear(cuts,start,old.frames){continue}
            let coverage=positive_fraction(support,source,start,old.frames);
            let supported_delta=if coverage>=0.85{0.14}else{0.06};
            if start.abs_diff(old.source_in_frames)<fps/2||coverage<0.66||
                window_score(support,source,start,old.frames)+supported_delta<old_support{continue}
            let s=Shot{source_in_frames:start,frames:old.frames,score:window_score(raw,source,start,old.frames)};
            if s.score<0.22{continue}
            let a=appearance(cells,source,&s,fps);desc[i]=a;
            let new=repeated_appearance(&desc);
            if new+0.10>=chosen.2{continue}
            shots[i]=s.clone();
            if average_cue(&shots,support,source,target)+0.04>=initial_support&&
                quality_rejection_with_tolerance(baseline,&shots,quality,motion,&[],source,target,0.06).is_none(){chosen=(s,a,new);}
        }
        shots[i]=chosen.0;desc[i]=chosen.1;penalty=chosen.2;
    }}
    let changed=shots.iter().zip(baseline).filter(|(a,b)|a.source_in_frames!=b.source_in_frames).count();
    if changed==0||initial-penalty<0.20||(average_cue(&shots,support,source,target)+0.04)<initial_support||
       quality_rejection_with_tolerance(baseline,&shots,quality,motion,&[],source,target,0.06).is_some(){(baseline.to_vec(),0)}else{(shots,changed)}
}
// Low-resolution luma layout from already decoded original source frames.
// Only explicit silent montage can exchange a low-novelty window for an
// unused, similarly salient nearby source interval; this is not semantics.
fn visual_luma_cells(pixels:&[u8])->Vec<[f64;64]>{
    pixels.chunks_exact(PIXELS).map(|f|{
        let mut cells=[0.;64];
        for y in 0..SIDE{for x in 0..SIDE{
            cells[(y/8)*8+x/8]+=f[y*SIDE+x]as f64/(64.*255.);
        }}
        cells
    }).collect()
}
fn window_cells(cells:&[[f64;64]],source:u32,start:u32,len:u32)->[f64;64]{
    let lo=start as f64*cells.len()as f64/source as f64;
    let hi=(start+len)as f64*cells.len()as f64/source as f64;
    let mut a=[0.;64];let mut weight=0.;
    for i in lo.floor()as usize..(hi.ceil()as usize).min(cells.len()){
        let w=(hi.min(i as f64+1.)-lo.max(i as f64)).max(0.);
        for k in 0..64{a[k]+=cells[i][k]*w;}weight+=w;
    }
    if weight>0.{for x in &mut a{*x/=weight;}}a
}
fn luma_distance(a:&[f64;64],b:&[f64;64])->f64{
    // Spatial layout, not only overall brightness.
    let ma=a.iter().sum::<f64>()/64.;let mb=b.iter().sum::<f64>()/64.;
    0.75*a.iter().zip(b).map(|(x,y)|((x-ma)-(y-mb)).abs()).sum::<f64>()/64.
        +0.25*(ma-mb).abs()
}
#[cfg(test)]
fn novelty_penalty(descriptors:&[[f64;64]])->f64{
    let mut p=0.;
    for i in 0..descriptors.len(){for j in i+1..descriptors.len(){
        let d=luma_distance(&descriptors[i],&descriptors[j]);
        let weight=if j==i+1{2.0}else{0.5};
        p+=weight*(1.-d/0.115).clamp(0.,1.);
    }}p
}
#[cfg(test)]
fn diversify_windows(pixels:&[u8],values:&[f64],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],source:u32,target:u32,fps:u32,baseline:&[Shot])->(Vec<Shot>,usize){
    let cells=visual_luma_cells(pixels);
    if cells.len()!=values.len()||quality.len()!=values.len()||motion.len()+1!=quality.len()||baseline.len()<5||baseline.len()>24||source<target.saturating_mul(2){return(baseline.to_vec(),0)}
    let mut shots=baseline.to_vec();
    let mut descriptors=shots.iter().map(|s|window_cells(&cells,source,s.source_in_frames,s.frames)).collect::<Vec<_>>();
    let initial=novelty_penalty(&descriptors);let mut best=initial;let mut moved=0;
    let gap=(fps/2).max(1);
    // Preserve first/last source windows, exact lengths and protected
    // chronological gaps. Two passes are enough; bounded candidates.
    for _ in 0..2{
        for i in 1..shots.len()-1{
            let old=shots[i].clone();let old_desc=descriptors[i];
            let lo=shots[i-1].source_in_frames+shots[i-1].frames+gap;
            let Some(hi)=shots[i+1].source_in_frames.checked_sub(old.frames+gap)else{continue};
            if hi<=lo||old.source_in_frames<lo||old.source_in_frames>hi{continue}
            let step=(fps/3).max((hi-lo)/32).max(1);
            let mut chosen=(old.clone(),old_desc,best);
            for start in (lo..=hi).step_by(step as usize).chain(std::iter::once(hi)){
                if start.abs_diff(old.source_in_frames)<fps/2{continue}
                let score=window_score(values,source,start,old.frames);
                if score<0.22||score+0.08<old.score{continue}
                let d=window_cells(&cells,source,start,old.frames);
                descriptors[i]=d;
                let penalty=novelty_penalty(&descriptors);
                if penalty+0.12>=chosen.2{continue}
                shots[i]=Shot{source_in_frames:start,frames:old.frames,score};
                if cadence_quality_rejection_with_tradeoff(baseline,&shots,quality,motion,&[],source,target,false).is_none(){
                    chosen=(shots[i].clone(),d,penalty);
                }
            }
            shots[i]=chosen.0;descriptors[i]=chosen.1;best=chosen.2;
            if shots[i].source_in_frames!=old.source_in_frames{moved+=1;}
        }
    }
    if initial-best<0.25||moved==0||shots.iter().map(|s|s.frames).sum::<u32>()!=target||
        shots.windows(2).any(|w|w[0].source_in_frames+w[0].frames+gap>w[1].source_in_frames)||
        cadence_quality_rejection_with_tradeoff(baseline,&shots,quality,motion,&[],source,target,false).is_some(){
        (baseline.to_vec(),0)
    }else{
        let changed=shots.iter().zip(baseline).filter(|(a,b)|a.source_in_frames!=b.source_in_frames).count();
        (shots,changed)
    }
}
// Retry only unverified selected windows, with immutable shot durations and
// chronological gaps. No dense alternate is adopted on coarse scores alone.
fn scene_safe_activity_grid(spans:&[(u32,u32,f64)],cuts:&[(u32,u32)],source:u32,n:usize)->Vec<f64>{
    if cuts.is_empty()||spans.is_empty()||source==0||n==0{return vec![]}
    let mut grid=vec![0_f64;n];
    for &(lo,hi,score) in spans{
        if hi<=lo||hi>source||!score.is_finite()||!source_window_clear(cuts,lo,hi-lo){continue;}
        for (i,v) in grid.iter_mut().enumerate(){
            let frame=(i as f64+0.5)*source as f64/n as f64;
            if frame>=lo as f64&&frame<hi as f64{*v=v.max(score.clamp(0.,1.));}
        }
    }
    grid
}
fn joint_opening_requested(brief:&str)->bool{
    let b=brief.to_ascii_lowercase();
    subject_first_requested(brief)&&!keep_reference_opening(brief)&&!crate::reference_motion_disabled(brief)
        &&["visible action","complete visible maneuvers","complete visible manoeuvres","prioritize the riders","prioritize riders","action first","action-first","strong hook","clear subject"].iter().any(|p|b.contains(p))
        &&!["wide establishing","establishing shot","start wide","wide opening","slow reveal","keep original framing","no crop"].iter().any(|p|b.contains(p))
}
#[derive(Clone,Debug,PartialEq)]
struct OpeningPair{first:Shot,second:Shot}
fn joint_opening_pool(shots:&[Shot],raw:&[f64],support:&[f64],activity:&[f64],companion:&[f64],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],protected:&[(u32,u32,f64)],cuts:&[(u32,u32)],source:u32,target:u32,fps:u32)->Vec<OpeningPair>{
    if shots.len()<3||fps==0||raw.len()!=support.len(){return vec![]}
    let a=&shots[0];let b=&shots[1];let gap=(fps/2).max(1);
    if a.frames<fps||b.frames<fps{return vec![]}
    let Some(end)=shots[2].source_in_frames.checked_sub(gap)else{return vec![]};
    let Some(hi)=end.checked_sub(a.frames+b.frames+gap)else{return vec![]};
    let lo=a.source_in_frames.saturating_sub(fps*3);let hi=hi.min(a.source_in_frames.saturating_add(fps*12));if hi<lo{return vec![]}
    let optional=|grid:&[f64],start:u32,len:u32|if grid.len()==raw.len(){window_score(grid,source,start,len)}else{0.};
    let rs=|start:u32,len:u32|window_score(raw,source,start,len);
    let ss=|start:u32,len:u32|window_score(support,source,start,len);
    let mut firsts=Vec::new();let step=(fps/4).max((hi-lo)/64).max(1);
    let mut starts=(lo..=hi).step_by(step as usize).chain(std::iter::once(hi)).collect::<Vec<_>>();
    for &(l,r) in cuts{if (lo..=hi).contains(&r){starts.push(r);}if let Some(t)=l.checked_sub(a.frames){if (lo..=hi).contains(&t){starts.push(t);}}}
    starts.sort_unstable();starts.dedup();
    for start in starts{
        if start.abs_diff(a.source_in_frames)<(fps/4).max(1)||!source_window_clear(cuts,start,a.frames)||positive_fraction(support,source,start,a.frames)<0.65||ss(start,a.frames.min(fps))<0.25||rs(start,a.frames)<0.22{continue}
        let head=a.frames.min(fps);let m=0.50*ss(start,head)+0.22*ss(start,a.frames)+0.14*rs(start,a.frames)+0.08*optional(activity,start,head)+0.06*optional(companion,start,head);
        firsts.push((m,Shot{source_in_frames:start,frames:a.frames,score:rs(start,a.frames)}));
    }
    firsts.sort_by(|a,b|b.0.total_cmp(&a.0).then(a.1.source_in_frames.cmp(&b.1.source_in_frames)));firsts.truncate(18);
    let mut ranked=Vec::new();
    for (m,first) in firsts{
        let lo=first.source_in_frames+first.frames+gap;let Some(hi)=end.checked_sub(b.frames)else{continue};if hi<lo{continue}
        let step=(fps/4).max((hi-lo)/64).max(1);
        let mut starts=(lo..=hi).step_by(step as usize).chain(std::iter::once(hi)).chain(std::iter::once(b.source_in_frames).filter(|x|*x>=lo&&*x<=hi)).collect::<Vec<_>>();
        for &(l,r) in cuts{if (lo..=hi).contains(&r){starts.push(r);}if let Some(t)=l.checked_sub(b.frames){if (lo..=hi).contains(&t){starts.push(t);}}}
        starts.sort_unstable();starts.dedup();
        for start in starts{
            if !source_window_clear(cuts,start,b.frames)||positive_fraction(support,source,start,b.frames)<0.65||rs(start,b.frames)<0.22||rs(start,b.frames)+0.06<rs(b.source_in_frames,b.frames){continue}
            let second=Shot{source_in_frames:start,frames:b.frames,score:rs(start,b.frames)};
            let mut trial=shots.to_vec();trial[0]=first.clone();trial[1]=second.clone();
            if adjacent_same_source_scene(&trial,cuts)>adjacent_same_source_scene(shots,cuts)||quality_rejection_with_tolerance(shots,&trial,quality,motion,protected,source,target,0.06).is_some(){continue;}
            let q=0.55*ss(start,b.frames)+0.25*rs(start,b.frames)+0.12*optional(activity,start,b.frames)+0.08*optional(companion,start,b.frames);
            // An unchanged second shot preserves its measured quality and
            // existing full-shot evidence; don't needlessly replace it.
            ranked.push((0.65*m+0.35*q+if start==b.source_in_frames{0.015}else{0.},OpeningPair{first:first.clone(),second}));
        }
    }
    ranked.sort_by(|a,b|b.0.total_cmp(&a.0).then(a.1.first.source_in_frames.cmp(&b.1.first.source_in_frames)).then(a.1.second.source_in_frames.cmp(&b.1.second.source_in_frames)));
    let mut out=Vec::<OpeningPair>::new();
    for (_,p) in ranked{
        if out.len()>=3{break;}
        if out.iter().any(|x|x.first.source_in_frames.abs_diff(p.first.source_in_frames)<(fps/2).max(1)){continue;}
        let flat=out.iter().chain(std::iter::once(&p)).flat_map(|x|[(0,x.first.clone()),(1,x.second.clone())]).collect::<Vec<_>>();
        let span=merged_retry_ranges(&flat,fps).iter().map(|(a,b)|b-a).sum::<f64>();
        if span<=12.000001{out.push(p);}
    }
    out
}
fn second_track_preserved(old:&crate::subject_track::VerifiedShot,new:&crate::subject_track::VerifiedShot)->bool{
    let f=|v:&crate::subject_track::VerifiedShot|v.visible as f64/v.total.max(1)as f64;
    let c=|v:&crate::subject_track::VerifiedShot|v.companion_visible as f64/v.total.max(1)as f64;
    f(new)+0.05>=f(old)&&new.median_height+0.03>=old.median_height&&new.mean_score+0.05>=old.mean_score&&c(new)+0.15>=c(old)
}
fn readable_action_payoff_requested(brief:&str)->bool{
    let lower=brief.to_ascii_lowercase();
    let preserve=["wide ending","wide final shot","scenic reveal","landscape reveal","pull back","pull-back","zoom out","establishing ending"].iter().any(|p|lower.contains(p));
    !preserve&&["visible maneuvers","visible manoeuvres","complete maneuvers","complete manoeuvres","action payoff","action-focused","complete visible action","complete the action","ride-out","ride out"].iter().any(|p|lower.contains(p))
}
fn dense_retry_pool(shots:&[Shot],verified:&[Option<crate::subject_track::VerifiedShot>],raw:&[f64],ranked:&[f64],support:&[f64],companion:&[f64],activity:&[f64],quality:&[f64],motion:&[crate::shot_quality::MotionMetrics],cuts:&[(u32,u32)],source:u32,target:u32,fps:u32,weak_last:bool,middle_only:bool)->Vec<(usize,Shot)>{
    if shots.len()!=verified.len()||shots.is_empty()||raw.len()!=ranked.len(){return vec![]}
    let mut candidates=Vec::<(usize,Shot)>::new();let gap=(fps/2).max(1);let mut budget=0u32;
    let last=shots.len()-1;
    let mut indexes=if middle_only{vec![]}else if weak_last{vec![last,0]}else{vec![0,last]};
    indexes.extend(1..last);indexes.dedup();
    for i in indexes{
        if (verified[i].is_some()&&!(weak_last&&i+1==shots.len()))||candidates.iter().any(|(j,_)|*j==i)||candidates.len()>=8{continue;}
        let old=&shots[i];let lo=if i==0{0}else{shots[i-1].source_in_frames+shots[i-1].frames+gap};
        let hi=if i+1==shots.len(){source.checked_sub(old.frames)}else{shots[i+1].source_in_frames.checked_sub(old.frames+gap)};
        let Some(hi)=hi else{continue;};if hi<lo{continue;}
        let ending=weak_last&&i==last;
        let phases=ending||middle_only;
        let step=(if phases{fps/5}else{fps/4}).max((hi-lo)/if phases{100}else{80}).max(1);
        let mut options=Vec::new();
        let mut starts=(lo..=hi).step_by(step as usize).chain(std::iter::once(hi)).collect::<Vec<_>>();
        if phases{
            // Scene starts and scene tails are distinct phases of an
            // uninterrupted action. Include measured boundaries exactly,
            // instead of hoping a coarse stride happens to hit the rideout.
            for &(cut_lo,cut_hi) in cuts{
                if (lo..=hi).contains(&cut_hi){starts.push(cut_hi);}
                if let Some(tail)=cut_lo.checked_sub(old.frames){if (lo..=hi).contains(&tail){starts.push(tail);}}
            }
            starts.sort_unstable();starts.dedup();
        }
        for start in starts{
            let shift=if phases{(fps/4).max(1)}else{old.frames/2};
            let floor=if ending{0.32}else if middle_only{0.45}else{0.65};
            if start.abs_diff(old.source_in_frames)<shift||!source_window_clear(cuts,start,old.frames)||positive_fraction(support,source,start,old.frames)<floor{continue;}
            let shot=Shot{source_in_frames:start,frames:old.frames,score:window_score(raw,source,start,old.frames)};
            if shot.score<0.22{continue;}
            let mut trial=shots.to_vec();trial[i]=shot.clone();
            if adjacent_same_source_scene(&trial,cuts)>adjacent_same_source_scene(shots,cuts)||quality_rejection_with_tolerance(shots,&trial,quality,motion,&[],source,target,0.06).is_some(){continue;}
            let scene_activity=if activity.len()==support.len(){window_score(activity,source,start,old.frames)}else{0.};
            let context=if phases{shot.score}else{window_score(ranked,source,start,old.frames)};
            let metric=0.60*window_score(support,source,start,old.frames)+0.25*context+0.15*shot.score
                +if companion.len()==support.len(){0.12*window_score(companion,source,start,old.frames)}else{0.}
                +if phases{0.10*scene_activity}else{0.};
            options.push((metric,shot));
        }
        options.sort_by(|a,b|b.0.total_cmp(&a.0).then(a.1.source_in_frames.cmp(&b.1.source_in_frames)));
        if phases&&!cuts.is_empty(){
            // Reserve distinct measured source scenes before choosing a
            // second window from any scene; coarse evidence cannot exclude
            // all alternate viewpoints from the bounded dense retry.
            let scene_of=|shot:&Shot|cuts.partition_point(|&(_,hi)|hi<=shot.source_in_frames);
            let mut seen=std::collections::HashSet::new();let mut first=Vec::new();let mut rest=Vec::new();
            for option in options{
                if seen.insert(scene_of(&option.1)){first.push(option);}else{rest.push(option);}
            }
            // A second candidate from the same source scene may overlap the
            // first candidate because these are alternatives, never adjacent
            // timeline clips. The decoder only samples their merged union.
            let mut tails=Vec::new();
            for (_,head) in &first{
                let scene=scene_of(head);
                if let Some(tail)=rest.iter().filter(|(_,s)|scene_of(s)==scene&&s.source_in_frames.abs_diff(head.source_in_frames)>=(fps/2).max(1)).max_by_key(|(_,s)|s.source_in_frames){
                    tails.push(tail.clone());
                }
            }
            first.extend(tails);first.extend(rest);options=first;
        }
        let mut placed=0;
        for (_,shot) in options{
            if placed>=if ending{5}else{2}||candidates.len()>=8||budget+shot.frames>fps*24{break;}
            let spacing=if phases{(fps/2).max(1)}else{shot.frames};
            if candidates.iter().any(|(j,q)|*j==i&&q.source_in_frames.abs_diff(shot.source_in_frames)<spacing){continue;}
            budget+=shot.frames;placed+=1;candidates.push((i,shot));
        }
    }
    candidates
}
fn merged_retry_ranges(pool:&[(usize,Shot)],fps:u32)->Vec<(f64,f64)>{
    let mut intervals=pool.iter().map(|(_,s)|(s.source_in_frames,s.source_in_frames+s.frames)).collect::<Vec<_>>();intervals.sort_unstable();
    let mut merged:Vec<(u32,u32)>=vec![];
    for (a,b) in intervals{if let Some(last)=merged.last_mut().filter(|x|a<=x.1){last.1=last.1.max(b);}else{merged.push((a,b));}}
    merged.into_iter().map(|(a,b)|(a as f64/fps as f64,b as f64/fps as f64)).collect()
}
async fn closing_crop_evidence(path:&Path,duration:f64,activity:&str,aspect:f64,target:f64,fps:u32,last:usize,baseline:Option<(&Shot,&crate::subject_track::VerifiedShot)>,options:&[(usize,Shot,crate::subject_track::VerifiedShot)],cancel:&AtomicBool)->Result<(std::collections::BTreeMap<u32,crate::semantic::CropEvidence>,usize),String>{
    let mut groups=Vec::new();let mut frames=Vec::new();
    for (shot,v) in baseline.into_iter().chain(options.iter().filter(|(i,_,_)|*i==last).map(|(_,s,v)|(s,v))){
        if frames.len()+3>24||groups.contains(&shot.source_in_frames){continue}
        if let Some(probes)=v.crop_probes(aspect,target,shot.source_in_frames as f64/fps as f64,shot.frames as f64/fps as f64,fps,frames.len()as u16){
            groups.push(shot.source_in_frames);frames.extend(probes);
        }
    }
    let mut out=std::collections::BTreeMap::new();
    if frames.is_empty(){return Ok((out,0))}
    let Ok(scores)=crate::semantic::infer_crop_probes(path,duration,activity,aspect,&frames,cancel).await? else{return Ok((out,0))};
    for (&start,values) in groups.iter().zip(scores.chunks_exact(3)){
        if let Some(ev)=crate::semantic::CropEvidence::from_three(values){out.insert(start,ev);}
    }
    Ok((out,frames.len()))
}
async fn middle_crop_evidence(path:&Path,duration:f64,activity:&str,aspect:f64,target:f64,fps:u32,options:&[(usize,Shot,crate::subject_track::VerifiedShot)],cancel:&AtomicBool)->Result<(std::collections::BTreeMap<(usize,u32),crate::semantic::CropEvidence>,usize),String>{
    let mut groups=Vec::new();let mut frames=Vec::new();
    for (i,shot,v) in options{
        let key=(*i,shot.source_in_frames);
        if frames.len()+3>24||groups.contains(&key){continue}
        if let Some(probes)=v.crop_probes(aspect,target,shot.source_in_frames as f64/fps as f64,shot.frames as f64/fps as f64,fps,frames.len()as u16){
            groups.push(key);frames.extend(probes);
        }
    }
    let mut out=std::collections::BTreeMap::new();
    if frames.is_empty(){return Ok((out,0))}
    let Ok(scores)=crate::semantic::infer_crop_probes(path,duration,activity,aspect,&frames,cancel).await? else{return Ok((out,0))};
    for (&key,values) in groups.iter().zip(scores.chunks_exact(3)){
        if let Some(ev)=crate::semantic::CropEvidence::from_three(values){out.insert(key,ev);}
    }
    Ok((out,frames.len()))
}
fn fair_middle_pool(pool:Vec<(usize,Shot)>,fps:u32)->Vec<(usize,Shot)>{
    let mut seen=std::collections::HashSet::new();let(mut first,mut rest)=(vec![],vec![]);
    for entry in pool{
        if seen.insert(entry.0){first.push(entry);}else{rest.push(entry);}
    }
    first.extend(rest);
    let mut budget=0u32;
    first.into_iter().filter(|(_,s)|{
        if budget+s.frames>fps*18{return false}
        budget+=s.frames;true
    }).take(6).collect()
}
async fn analyze_inner(root:&Path,asset:&Asset,fps:u32,requested_frames:u32,brief:Option<&str>,cancel:&AtomicBool,cadence:Option<ReferenceCadence>,rhythm_strength:f64,detector_aspect:Option<f64>,smart_fit:bool,allow_quality_trim:bool)->Result<(FootagePlan,crate::semantic::Report,RhythmReport),String>{
    stopped(cancel)?;
    if ![24,25,30].contains(&fps)||requested_frames==0||requested_frames>120*fps{
        return Err("Choose a valid footage duration and project frame rate".into());
    }
    let path=source_path(root,asset)?;
    let initial=std::fs::metadata(&path).map_err(|_|"Original media unavailable")?;
    let info=metadata(&path,cancel).await?;
    let display_aspect=display_aspect(&info)?;
    let duration=crate::proxy::video_duration(&info)?.min(asset.duration);
    if !duration.is_finite()||duration<=0.||duration>MAX_SOURCE_SECONDS{
        return Err("Footage analysis supports an original video up to 5 minutes".into());
    }
    let source_frames=(duration*fps as f64+1e-6).floor() as u32;
    if source_frames==0{return Err("Original video is shorter than one project frame".into());}
    let mut target=requested_frames.min(source_frames);
    let has_audio=info["streams"].as_array().is_some_and(|s|s.iter().any(|v|v["codec_type"]=="audio"));
    let pixels=video_samples(&path,duration,cancel).await?;
    let audio=if has_audio{
        match audio_samples(&path,duration,cancel).await{
            Ok(data)=>data,Err(e) if e==CANCELLED=>return Err(e),Err(_)=>Vec::new(),
        }
    }else{Vec::new()};
    stopped(cancel)?;
    let (values,quality,motion)=signal_analysis(&pixels,&audio,duration);
    let original_values=values.clone();
    let (values,protected,report,subject_support,activity_spans)=if let Some(brief)=brief{
        match crate::semantic::infer(&path.canonicalize().map_err(|_|"Original media unavailable")?,duration,cancel).await? {
            Ok(data)=>{let ranked=crate::semantic::rank(&values,duration,source_frames,brief,data);(ranked.values,ranked.protected,ranked.report,ranked.subject_support,ranked.activity_spans)},
            Err(reason)=>(values,Vec::new(),crate::semantic::Report::SignalOnly(reason),Vec::new(),Vec::new()),
        }
    }else{(values,Vec::new(),crate::semantic::Report::SignalOnly("not requested"),Vec::new(),Vec::new())};
    stopped(cancel)?;
    let final_meta=std::fs::symlink_metadata(&path).map_err(|_|"Original media unavailable after analysis")?;
    if !crate::native_original::same_identity(&initial,&final_meta){return Err("Original video changed during analysis; review again".into());}
    let bonuses=if cadence.is_some_and(|c|c.confidence>=REFERENCE_MIN_CONFIDENCE){
        raw_rhythm(&audio,duration,source_frames,fps,rhythm_strength)
    }else{None};
    let (mut shots,mut rhythm_report)=choose_rhythm_plan(&values,source_frames,target,fps,&protected,&quality,&motion,cadence,bonuses.as_deref());
    // Do not disturb an accepted plan that already avoids the title. Only
    // silent Reference Edit can adopt this bounded alternate, never ordinary
    // Highlights, protected semantics, or explicit opening-preservation.
    if opening_trim_allowed(brief,has_audio,cadence.is_some(),&[],0){
        if let Some(trim)=reference_title_prefix(&pixels,&quality,duration,source_frames,target,fps){
            let skip=trim.skip_samples;
            if values.len()==quality.len()&&motion.len()+1==quality.len()&&skip<values.len()
                &&shots.iter().any(|s|s.source_in_frames<trim.card_end_frame)
                &&opening_trim_allowed(brief,has_audio,true,&protected,trim.trim_frames){
                let available=source_frames-trim.trim_frames;
                let shifted=protected.iter().filter(|&&(lo,hi,_)|hi>lo&&hi>trim.trim_frames)
                    .map(|&(lo,hi,c)|(lo.saturating_sub(trim.trim_frames),hi-trim.trim_frames,c)).collect::<Vec<_>>();
                let(mut alternate,mut candidate_report)=choose_rhythm_plan(&values[skip..],available,target,fps,&shifted,&quality[skip..],&motion[skip..],cadence,None);
                if alternate.iter().all(|s|s.frames>0&&s.source_in_frames<=available&&s.frames<=available-s.source_in_frames)
                    &&alternate.iter().map(|s|s.frames).sum::<u32>()==target
                    &&alternate.windows(2).all(|w|w[0].source_in_frames+w[0].frames<=w[1].source_in_frames){
                    for s in &mut alternate{
                        s.source_in_frames+=trim.trim_frames;
                        s.score=window_score(&values,source_frames,s.source_in_frames,s.frames);
                    }
                    // A verified dead opening is an editorial defect, not
                    // merely a low-scoring sample. Permit a narrowly
                    // bounded salience tradeoff only when the opening itself
                    // improves substantially, while preserving all duration
                    // and protected/source constraints.
                    let old_quality=average_quality(&shots,target);
                    let new_quality=average_quality(&alternate,target);
                    let opening=|s:&Shot|window_score(&values,source_frames,s.source_in_frames,s.frames.min(fps.max(1)));
                    let improved=shots.first().zip(alternate.first()).is_some_and(|(old,new)|opening(new)>=opening(old)+0.20);
                    if new_quality+0.025>=old_quality||(improved&&new_quality+0.12>=old_quality){
                        candidate_report.opening_trim_frames=trim.trim_frames;
                        shots=alternate;rhythm_report=candidate_report;
                    }
                }
            }
        }
    }
    // Explicit subject-first mode with optional offline detector. Only the
    // selected original is passed; no reference or user brief leaves Rust.
    if !has_audio&&bonuses.is_none()&&rhythm_report.opening_trim_frames==0&&cadence.is_some_and(|c|c.hook_priority)&&brief.is_some_and(subject_first_requested){
        if let (Some(aspect),Some(class))=(detector_aspect,brief.and_then(crate::detection::class_for_brief).filter(|class|*class!=crate::detection::SubjectClass::Bovine||smart_fit)){
            // COCO cow is only a coarse bovine-presence proxy. A narrow
            // detected box may represent a cropped animal. Use full-scene
            // geometry for that explicit smart-fit mode, never a body crop.
            let context_only=class==crate::detection::SubjectClass::Bovine;
            let aspect=if context_only{display_aspect}else{aspect};
            rhythm_report.detector_context_only=context_only;
            if aspect.is_finite()&&aspect>0.{
                let companion=brief.and_then(crate::detection::companion_for_brief);
                match crate::detection::infer_with_companion(&path.canonicalize().map_err(|_|"Original media unavailable")?,duration,class,companion,cancel).await?{
                    Ok(mut obs) if (obs.aspect()/display_aspect-1.).abs()<0.025=>{
                        let mut support=crate::subject_track::support_grid(&obs,aspect,duration,values.len());
                        let mut companion_grid=if companion.is_some(){crate::subject_track::companion_grid(&obs,duration,values.len())}else{vec![]};
                        if companion.is_some(){rhythm_report.companion_pair_samples=crate::subject_track::companion_observations(&obs);}
                        let mut cells=crop_luma_cells(&pixels,&obs,aspect,duration);
                        // Exact hard-cut subject-first mode: scan the original
                        // only for abrupt changes and constrain whole windows.
                        // Smooth transition mode needs separate handle-aware
                        // validation and remains unchanged.
                        let cut_requested=brief.is_some_and(crate::reference_hard_cut_requested);
                        let cuts=if cut_requested{
                            if !allow_quality_trim {let before=std::fs::symlink_metadata(&path).map_err(|_|"Original footage unavailable before source cut scan")?;if !crate::native_original::same_identity(&initial,&before){return Err("Original footage changed before source cut scan; review again".into())}}
                            match source_discontinuities(&path,duration,source_frames,fps,cancel).await{
                                Ok(cuts)=>{
                                    // For this exact direct portrait analysis only, retain the already
                                    // completed original scan after checking the same source identity.
                                    if !allow_quality_trim {
                                        let scan_meta=std::fs::symlink_metadata(&path).map_err(|_|"Original footage changed during source cut scan")?;
                                        if !crate::native_original::same_identity(&initial,&scan_meta){return Err("Original footage changed during source cut scan; review again".into())}
                                        rhythm_report.portrait_cut_evidence=Some(PortraitCutEvidence{path:path.clone(),metadata:scan_meta,duration_bits:duration.to_bits(),source_frames,fps,bands:cuts.clone()});
                                    }
                                    cuts
                                },
                                Err(e) if e==CANCELLED=>return Err(e),
                                Err(_)=>{rhythm_report.source_cut_warning=true;vec![]},
                            }
                        }else{vec![]};
                        rhythm_report.source_cut_bands=cuts.len();
                        let mut selected=detector_candidate(&original_values,&values,&support,&companion_grid,&cells,&quality,&motion,source_frames,target,fps,&shots,cadence,&cuts,false);
                        if selected.is_none()&&cut_requested&&!rhythm_report.source_cut_warning&&duration<=60.00001&&source_frames>=2*target{
                            // Coarse sampling can miss fast action on a short
                            // source. One bounded denser scan of the original
                            // may establish actual supported shorter windows.
                            // Never weaken raw quality, exact bounds or cuts.
                            if let Ok(dense)=crate::detection::infer_ranges_with_companion(&path.canonicalize().map_err(|_|"Original media unavailable")?,duration,class,companion,&[(0.,duration)],cancel).await?{
                                if (dense.aspect()/display_aspect-1.).abs()<0.025&&dense.frames.len()>obs.frames.len(){
                                    rhythm_report.dense_fallback_samples=dense.frames.len();
                                    let new_support=crate::subject_track::support_grid(&dense,aspect,duration,values.len());
                                    let new_companion=if companion.is_some(){crate::subject_track::companion_grid(&dense,duration,values.len())}else{vec![]};
                                    let new_cells=crop_luma_cells(&pixels,&dense,aspect,duration);
                                    let alternate=detector_candidate(&original_values,&values,&new_support,&new_companion,&new_cells,&quality,&motion,source_frames,target,fps,&shots,cadence,&cuts,false)
                                        .or_else(||detector_candidate(&original_values,&values,&new_support,&new_companion,&new_cells,&quality,&motion,source_frames,target,fps,&shots,cadence,&cuts,true));
                                    if alternate.is_some(){
                                        support=new_support;companion_grid=new_companion;cells=new_cells;obs=dense;selected=alternate;rhythm_report.dense_fallback_used=true;
                                        if companion.is_some(){rhythm_report.companion_pair_samples=crate::subject_track::companion_observations(&obs);}
                                    }
                                }
                            }
                        }
                        if let Some((candidate,before,after))=selected{
                            shots=candidate;rhythm_report.detector_applied=true;rhythm_report.detector_before=before;rhythm_report.detector_after=after;
                            let (varied,changed)=diversify_supported_windows(&cells,&original_values,&support,&quality,&motion,source_frames,target,fps,&shots,&cuts);
                            shots=varied;rhythm_report.diversity_replaced=changed;
                            rhythm_report.detector_after=average_cue(&shots,&support,source_frames,target);
                            let mut ranges=shots.iter().map(|s|(s.source_in_frames as f64/fps as f64,(s.source_in_frames+s.frames)as f64/fps as f64)).collect::<Vec<_>>();
                            // Expand the first measured interval by at most two
                            // seconds of available source context. Refine only
                            // when dense evidence proves a more visible opener.
                            let extra=(60.-target as f64/fps as f64).max(0.).min(2.);
                            if let Some(first)=ranges.first_mut(){first.0=(first.0-extra).max(0.);}
                            let earliest=(ranges[0].0*fps as f64).ceil()as u32;
                            match crate::detection::infer_ranges_with_companion(&path.canonicalize().map_err(|_|"Original media unavailable")?,duration,class,companion,&ranges,cancel).await?{
                                Ok(dense) if (dense.aspect()/display_aspect-1.).abs()<0.025=>{
                                    rhythm_report.dense_opener_refined=refine_detected_opening(&mut shots,&dense,aspect,&original_values,&quality,&motion,source_frames,target,fps,earliest,&cuts);
                                    rhythm_report.detector_after=average_cue(&shots,&support,source_frames,target);
                                    // Scoped hard-cut mode only: no overlap handles, no
                                    // framing opt-out, exact same duration. Dense local
                                    // box verification does not claim action recognition.
                                    if cut_requested&&!rhythm_report.source_cut_warning
                                        &&!brief.is_some_and(crate::reference_motion_disabled)
                                        &&shots.iter().all(|s|source_window_clear(&cuts,s.source_in_frames,s.frames)){
                                        let assess=|obs:&crate::detection::Observations,s:&Shot|crate::subject_track::verify_shot(obs,aspect,s.source_in_frames as f64/fps as f64,s.frames as f64/fps as f64,fps,true);
                                        let mut verified=shots.iter().map(|s|assess(&dense,s)).collect::<Vec<_>>();
                                        if brief.is_some_and(joint_opening_requested)&&shots.len()>=3{
                                            rhythm_report.hook_checked=true;
                                            let hook=|obs:&crate::detection::Observations,s:&Shot,v:&crate::subject_track::VerifiedShot|
                                                crate::subject_track::first_second_hook(v,obs,aspect,s.source_in_frames as f64/fps as f64,s.frames as f64/fps as f64,fps);
                                            let old=verified[0].as_ref().and_then(|v|hook(&dense,&shots[0],v));
                                            rhythm_report.hook_old=old;rhythm_report.hook_new=old;
                                            if !old.is_some_and(|e|e.readable()){
                                                let activity_grid=scene_safe_activity_grid(&activity_spans,&cuts,source_frames,values.len());
                                                let pool=joint_opening_pool(&shots,&original_values,&support,&activity_grid,&companion_grid,&quality,&motion,&protected,&cuts,source_frames,target,fps);
                                                let flat=pool.iter().flat_map(|p|[(0,p.first.clone()),(1,p.second.clone())]).collect::<Vec<_>>();
                                                let ranges=merged_retry_ranges(&flat,fps);
                                                eprintln!("Bounded joint opening candidates: {:?}",pool.iter().map(|p|(p.first.source_in_frames,p.second.source_in_frames)).collect::<Vec<_>>());
                                                if !ranges.is_empty(){
                                                    if let Ok(retry)=crate::detection::infer_ranges_with_companion(&path,duration,class,companion,&ranges,cancel).await?{
                                                        if (retry.aspect()/display_aspect-1.).abs()<0.025{
                                                            rhythm_report.hook_retry_samples=retry.frames.len();
                                                            let mut best:Option<(OpeningPair,crate::subject_track::VerifiedShot,crate::subject_track::VerifiedShot,crate::subject_track::HookEvidence)>=None;
                                                            for pair in pool{
                                                                let Some(first)=assess(&retry,&pair.first)else{continue};
                                                                let Some(e)=hook(&retry,&pair.first,&first)else{continue};
                                                                if !e.readable()||old.is_some_and(|o|e.score()<o.score()+0.12){continue;}
                                                                let second=if pair.second.source_in_frames==shots[1].source_in_frames{verified[1].clone().or_else(||assess(&retry,&pair.second))}else{assess(&retry,&pair.second)};
                                                                let Some(second)=second else{continue};
                                                                if verified[1].as_ref().is_some_and(|old|!second_track_preserved(old,&second)){continue;}
                                                                let mut trial=shots.clone();trial[0]=pair.first.clone();trial[1]=pair.second.clone();
                                                                if !trial.iter().map(|s|s.frames).eq(shots.iter().map(|s|s.frames))
                                                                    ||trial.windows(2).any(|w|w[0].source_in_frames+w[0].frames+(fps/2).max(1)>w[1].source_in_frames)
                                                                    ||trial.iter().any(|s|!source_window_clear(&cuts,s.source_in_frames,s.frames))
                                                                    ||adjacent_same_source_scene(&trial,&cuts)>adjacent_same_source_scene(&shots,&cuts)
                                                                    ||quality_rejection_with_tolerance(&shots,&trial,&quality,&motion,&protected,source_frames,target,0.06).is_some(){continue;}
                                                                if best.as_ref().is_none_or(|(_,_,b,ev)|e.score()>ev.score()+1e-9||((e.score()-ev.score()).abs()<1e-9&&second.mean_score>b.mean_score)){best=Some((pair,first,second,e));}
                                                            }
                                                            if let Some((pair,first,second,e))=best{
                                                                shots[0]=pair.first;shots[1]=pair.second;verified[0]=Some(first);verified[1]=Some(second);
                                                                rhythm_report.hook_improved=true;rhythm_report.hook_new=Some(e);
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        let original=shots.clone();
                                        let payoff=brief.is_some_and(readable_action_payoff_requested);
                                        rhythm_report.payoff_checked=payoff;
                                        let weak_last=payoff&&verified.last().and_then(|v|v.as_ref()).is_none_or(|v|!v.readable_payoff());
                                        let activity=if payoff{brief.and_then(crate::semantic::crop_activity)}else{None};
                                        let probe_last=activity.is_some();
                                        let mut visual=std::collections::BTreeMap::new();let mut probe_attempted=false;
                                        let activity_grid=scene_safe_activity_grid(&activity_spans,&cuts,source_frames,values.len());
                                        let pool=dense_retry_pool(&shots,&verified,&original_values,&values,&support,&companion_grid,&activity_grid,&quality,&motion,&cuts,source_frames,target,fps,weak_last||probe_last,false);
                                        let retry_ranges=merged_retry_ranges(&pool,fps);
                                        if payoff{eprintln!("Bounded closing retry candidates: {:?}",pool.iter().filter(|(i,_)|*i+1==shots.len()).map(|(_,s)|(s.source_in_frames,s.frames)).collect::<Vec<_>>());}
                                        if !retry_ranges.is_empty(){
                                            let retry_companion=if probe_last{None}else{companion};
                                            if let Ok(retry)=crate::detection::infer_ranges_with_companion(&path.canonicalize().map_err(|_|"Original media unavailable")?,duration,class,retry_companion,&retry_ranges,cancel).await?{
                                                if (retry.aspect()/display_aspect-1.).abs()<0.025{
                                                    rhythm_report.dense_retry_samples=retry.frames.len();
                                                    let mut options=pool.iter().filter_map(|(i,s)|assess(&retry,s).map(|v|(*i,s.clone(),v))).collect::<Vec<_>>();
                                                    if let Some(activity)=activity{
                                                        probe_attempted=true;
                                                        let orig=shots.last().zip(verified.last().and_then(|v|v.as_ref()));
                                                        let (observations,count)=closing_crop_evidence(&path,duration,activity,display_aspect,aspect,fps,shots.len()-1,orig,&options,cancel).await?;
                                                        visual=observations;rhythm_report.payoff_visual_probes=count;
                                                        eprintln!("Closing crop hypotheses: {:?}",visual);
                                                    }
                                                    options.sort_by(|a,b|a.0.cmp(&b.0).then_with(||{
                                                        if payoff&&a.0==shots.len()-1&&b.0==a.0{
                                                            let av=visual.get(&a.1.source_in_frames).is_some_and(|v|v.corroborated());
                                                            let bv=visual.get(&b.1.source_in_frames).is_some_and(|v|v.corroborated());
                                                            bv.cmp(&av).then(b.2.payoff_score().total_cmp(&a.2.payoff_score()))
                                                        }else{std::cmp::Ordering::Equal}
                                                    }).then((b.2.visible as f64/b.2.total as f64).total_cmp(&(a.2.visible as f64/a.2.total as f64))).then(b.2.mean_score.total_cmp(&a.2.mean_score)));
                                                    for (i,s,v) in options{
                                                        let closing=payoff&&i+1==shots.len();
                                                        if closing{
                                                            let before=visual.get(&shots[i].source_in_frames).copied();
                                                            let after=visual.get(&s.source_in_frames).copied();
                                                            let geometry_gain=weak_last&&v.readable_payoff()&&verified[i].as_ref().is_none_or(|old|!old.readable_payoff()&&v.payoff_score()>=old.payoff_score()+0.10);
                                                            let visual_gain=v.readable_payoff()&&after.is_some_and(|new|new.corroborated()&&before.is_some_and(|old|old.competing()&&new.margin-old.margin>=0.03))
                                                                &&verified[i].as_ref().is_none_or(|old|v.payoff_score()+0.10>=old.payoff_score());
                                                            // Do not leave a wholly unverified ending when
                                                            // an alternate has a verified dense spatial track
                                                            // AND all three exact crop samples strongly
                                                            // corroborate the requested visual activity.
                                                            // This is not a size certification or action proof.
                                                            let corroborated_alternate=verified[i].is_none()&&after.is_some_and(|new|new.positive==3&&new.margin>=0.030);
                                                            if after.is_some_and(|e|e.competing())||before.is_some_and(|e|e.corroborated())&&!after.is_some_and(|e|e.corroborated())||!(geometry_gain||visual_gain||corroborated_alternate){continue;}
                                                        }else if verified[i].is_some(){continue;}
                                                        let mut trial=shots.clone();trial[i]=s;
                                                        if trial.windows(2).any(|w|w[0].source_in_frames+w[0].frames+(fps/2).max(1)>w[1].source_in_frames)
                                                            ||trial.iter().any(|s|!source_window_clear(&cuts,s.source_in_frames,s.frames))
                                                            ||adjacent_same_source_scene(&trial,&cuts)>adjacent_same_source_scene(&original,&cuts)
                                                            ||quality_rejection_with_tolerance(&original,&trial,&quality,&motion,&[],source_frames,target,0.06).is_some(){continue;}
                                                        shots=trial;verified[i]=Some(v);rhythm_report.dense_replaced+=1;if closing{rhythm_report.payoff_improved=true;}
                                                    }
                                                }
                                            }
                                        }
                                        // The closing candidate budget must not crowd
                                        // out unverified middle action. One additional
                                        // bounded pass allocates a candidate per weak
                                        // middle slot before a second; adopt only dense
                                        // verified + crop-specific positive alternatives.
                                        if let Some(activity)=activity{
                                            if crate::semantic::crop_probe_available()&&verified.iter().enumerate().any(|(i,v)|i>0&&i+1<shots.len()&&v.is_none()){
                                                let pool=fair_middle_pool(dense_retry_pool(&shots,&verified,&original_values,&values,&support,&companion_grid,&activity_grid,&quality,&motion,&cuts,source_frames,target,fps,false,true),fps);
                                                let ranges=merged_retry_ranges(&pool,fps);
                                                if !ranges.is_empty(){
                                                    eprintln!("Bounded middle activity candidates: {:?}",pool.iter().map(|(i,s)|(*i,s.source_in_frames,s.frames)).collect::<Vec<_>>());
                                                    if let Ok(retry)=crate::detection::infer_ranges(&path.canonicalize().map_err(|_|"Original media unavailable")?,duration,class,&ranges,cancel).await?{
                                                        if (retry.aspect()/display_aspect-1.).abs()<0.025{
                                                            rhythm_report.dense_retry_samples+=retry.frames.len();
                                                            let mut options=pool.iter().filter_map(|(i,s)|assess(&retry,s).map(|v|(*i,s.clone(),v))).collect::<Vec<_>>();
                                                            let (evidence,count)=middle_crop_evidence(&path,duration,activity,display_aspect,aspect,fps,&options,cancel).await?;
                                                            rhythm_report.middle_visual_probes=count;
                                                            eprintln!("Middle crop activity hypotheses: {:?}",evidence);
                                                            options.sort_by(|a,b|a.0.cmp(&b.0).then_with(||{
                                                                let margin=|i:usize,s:&Shot|evidence.get(&(i,s.source_in_frames)).map_or(-2.,|v|v.margin);
                                                                margin(b.0,&b.1).total_cmp(&margin(a.0,&a.1))
                                                            }).then(b.2.mean_score.total_cmp(&a.2.mean_score)));
                                                            for (i,s,v) in options{
                                                                if verified[i].is_some()||!evidence.get(&(i,s.source_in_frames)).is_some_and(|ev|ev.corroborated()){continue;}
                                                                let mut trial=shots.clone();trial[i]=s;
                                                                if trial.windows(2).any(|w|w[0].source_in_frames+w[0].frames+(fps/2).max(1)>w[1].source_in_frames)
                                                                    ||trial.iter().any(|s|!source_window_clear(&cuts,s.source_in_frames,s.frames))
                                                                    ||adjacent_same_source_scene(&trial,&cuts)>adjacent_same_source_scene(&original,&cuts)
                                                                    ||quality_rejection_with_tolerance(&original,&trial,&quality,&motion,&[],source_frames,target,0.06).is_some(){continue;}
                                                                shots=trial;verified[i]=Some(v);rhythm_report.middle_replaced+=1;rhythm_report.dense_replaced+=1;
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        if !probe_attempted{
                                            if let Some(activity)=activity{
                                                let orig=shots.last().zip(verified.last().and_then(|v|v.as_ref()));
                                                let (observations,count)=closing_crop_evidence(&path,duration,activity,display_aspect,aspect,fps,shots.len()-1,orig,&[],cancel).await?;
                                                visual=observations;rhythm_report.payoff_visual_probes=count;
                                            }
                                        }
                                        rhythm_report.payoff_readable=payoff&&verified.last().and_then(|v|v.as_ref()).is_some_and(|v|v.readable_payoff());
                                        if let Some(ev)=shots.last().and_then(|s|visual.get(&s.source_in_frames)){
                                            rhythm_report.payoff_visual_margin=Some(ev.margin);
                                            rhythm_report.payoff_visual_supported=ev.corroborated();
                                            rhythm_report.payoff_visual_competing=ev.competing();
                                        }
                                        rhythm_report.verified_framing=verified;
                                        rhythm_report.detector_after=average_cue(&shots,&support,source_frames,target);
                                    }
                                    rhythm_report.detector_dense=Some(dense);
                                }
                                Ok(_)=>rhythm_report.detector_dense_error=Some("detector display geometry mismatch"),
                                Err(reason)=>rhythm_report.detector_dense_error=Some(reason),
                            }
                        }
                        if cut_requested&&!rhythm_report.source_cut_warning{
                            rhythm_report.source_cut_safe=shots.iter().all(|s|source_window_clear(&cuts,s.source_in_frames,s.frames));
                            if !rhythm_report.source_cut_safe{rhythm_report.source_cut_warning=true;}
                        }
                        rhythm_report.detector=Some(obs);rhythm_report.detector_class=Some(class);
                    }
                    Ok(_)=>rhythm_report.detector_error=Some("detector display geometry mismatch"),
                    Err(reason)=>rhythm_report.detector_error=Some(reason),
                }
                let final_meta=std::fs::symlink_metadata(&path).map_err(|_|"Original footage changed during detector analysis")?;
                if !crate::native_original::same_identity(&initial,&final_meta){return Err("Original video changed during detector analysis; review again".into())}
            }
        }
    }
    // Subject-first mode is explicit. The actual local color cue is a
    // bounded supplement to any model ranking; an uncertain or weak cue
    // must retain the normal plan. Never exchange shots for grayscale
    // novelty alone (that demonstrably lost subjects on the v48 fixture).
    if rhythm_report.detector.is_none()&&!has_audio&&bonuses.is_none()&&rhythm_report.opening_trim_frames==0
        &&cadence.is_some_and(|c|c.hook_priority)
        &&brief.is_some_and(subject_first_requested){
        match raw_subject_cues(&path,duration,cancel).await{
            Ok(mut cues)=>{
                // A requested local visual hypothesis strengthens measured
                // focal evidence; it is not a confirmed subject/action or
                // grounds for replacing a visible cue by scenery.
                if subject_support.len()==cues.len()&&subject_support.iter().any(|&v|v>0.){
                    for (c,s) in cues.iter_mut().zip(&subject_support){*c=(*c*(0.75+0.25*s.clamp(0.,1.))).clamp(0.,1.);}
                }
                if let Some((candidate,before,after))=subject_first_candidate(&values,&cues,&quality,&motion,&protected,source_frames,target,fps,&shots,cadence){
                    shots=candidate;rhythm_report.subject_first_applied=true;rhythm_report.subject_before=before;rhythm_report.subject_after=after;
                }
            }
            Err(e) if e==CANCELLED=>return Err(e),
            _=>{}
        }
        let final_meta=std::fs::symlink_metadata(&path).map_err(|_|"Original footage changed during subject cue analysis")?;
        if !crate::native_original::same_identity(&initial,&final_meta){return Err("Original video changed during subject cue analysis; review again".into())}
    }
    // Explicit end-card exclusion, silent reference edit only. If a static
    // graphic ending was positively measured and the exact requested frames
    // still fit, replan entirely in the safe earlier source range. Do not
    // carry any former per-shot detector/crop assertions onto new windows.
    if !has_audio&&cadence.is_some()&&explicitly_avoid_end_card(brief)&&rhythm_report.opening_trim_frames==0{
        if let Some(trim)=reference_static_ending(&pixels,duration,source_frames,target,fps){
            let n=trim.keep_samples;let available=trim.available_frames;
            if n>1&&values.len()==quality.len()&&motion.len()+1==values.len()&&n<=values.len()
                &&shots.iter().any(|s|s.source_in_frames+s.frames>available)
                &&protected.iter().all(|&(_,hi,_)|hi<=available){
                let (mut alternate,mut rr)=choose_rhythm_plan(&values[..n],available,target,fps,&protected,&quality[..n],&motion[..n-1],cadence,None);
                if alternate.iter().all(|s|s.frames>0&&s.source_in_frames<=available&&s.frames<=available-s.source_in_frames)
                    &&alternate.iter().map(|s|s.frames).sum::<u32>()==target&&alternate.windows(2).all(|w|w[0].source_in_frames+w[0].frames<=w[1].source_in_frames){
                    for s in &mut alternate{s.score=window_score(&values,source_frames,s.source_in_frames,s.frames)}
                    rr.ending_trim_frames=source_frames-available;shots=alternate;rhythm_report=rr;
                }
            }
        }
    }
    // Near-full silent short, where there isn't enough unused footage
    // for meaningful new cuts: retain the exact selected source sequence
    // and expose only corroborated existing visual boundaries. Independently
    // remeasure each resulting exact core before any crop is authorized.
    if !has_audio&&smart_fit&&cadence.is_some_and(|c|c.hook_priority)&&brief.is_some_and(subject_first_requested)
        &&brief.is_some_and(crate::visual::permits_automatic_fit)&&source_frames>=target&&source_frames-target<=6*fps&&target*10>=source_frames*7
        &&rhythm_report.verified_framing.iter().all(|v|v.is_none())&&duration<=30.
        &&info["format"]["start_time"].as_str().and_then(|x|x.parse::<f64>().ok()).is_some_and(|x|x.is_finite()&&x.abs()<=0.00125)
        &&info["streams"].as_array().is_some_and(|v|v.len()==1&&v[0]["codec_type"]=="video"&&v[0]["start_time"].as_str().and_then(|x|x.parse::<f64>().ok()).is_some_and(|x|x.is_finite()&&x.abs()<=0.00125)){
        if let (Some(aspect),Some(class))=(detector_aspect,brief.and_then(crate::detection::class_for_brief).filter(|c|*c==crate::detection::SubjectClass::Person)){
            let companion=brief.and_then(crate::detection::companion_for_brief);
            if let Some(cuts)=measured_exact_raw_cuts(&path,duration,source_frames,fps,cancel).await?{
                let split=split_preserved_source(&shots,&cuts,fps,source_frames,&values);
                if split.len()>shots.len(){
                    let old_count=shots.len();shots=split;rhythm_report.existing_cut_splits=shots.len()-old_count;
                    // Discard prior shot-specific evidence not measured on
                    // the new exact cores; each crop must stand on its own.
                    rhythm_report.verified_framing=vec![None;shots.len()];rhythm_report.detector=None;rhythm_report.detector_dense=None;rhythm_report.detector_applied=false;rhythm_report.source_cut_safe=false;
                    let ranges=shots.iter().map(|s|(s.source_in_frames as f64/fps as f64,(s.source_in_frames+s.frames)as f64/fps as f64)).collect::<Vec<_>>();
                    if let Ok(obs)=crate::detection::infer_ranges_with_companion(&path.canonicalize().map_err(|_|"Original media unavailable")?,duration,class,companion,&ranges,cancel).await?{
                        if (obs.aspect()/display_aspect-1.).abs()<=0.025{
                            for (i,s) in shots.iter().enumerate(){
                                let lo=s.source_in_frames as f64/fps as f64;let d=s.frames as f64/fps as f64;
                                if let Some(v)=crate::subject_track::verify_shot(&obs,aspect,lo,d,fps,true).filter(|v|crate::scoped_fit::complete_track(v,companion.is_some())){
                                    let veto=scoped_text_veto(&path,&info,display_aspect,aspect,lo,d,fps,&v,cancel).await?;
                                    if veto!=Some(true){rhythm_report.verified_framing[i]=Some(v)}
                                }
                            }
                            rhythm_report.detector=Some(obs.clone());rhythm_report.detector_dense=Some(obs);rhythm_report.detector_class=Some(class);
                        }
                    }
                    // Optional stronger model is a separate bounded CPU
                    // recovery, never a default replacement or a download.
                    // Do not mix crop assertions from different detectors.
                    if companion.is_none()&&rhythm_report.verified_framing.iter().all(|v|v.is_none())
                        &&std::env::var_os("EG_YOLOX_MODEL").is_some()&&std::env::var_os("EG_YOLOX_HELPER").is_some(){
                        if let Ok(obs)=crate::detection::infer_yolox_ranges(&path.canonicalize().map_err(|_|"Original media unavailable")?,duration,&ranges,cancel).await?{
                            if (obs.aspect()/display_aspect-1.).abs()<=0.025{
                                let mut verified=vec![None;shots.len()];
                                for (i,s) in shots.iter().enumerate(){
                                    let lo=s.source_in_frames as f64/fps as f64;let d=s.frames as f64/fps as f64;
                                    if let Some(v)=crate::subject_track::verify_shot(&obs,aspect,lo,d,fps,true).filter(|v|crate::scoped_fit::complete_track(v,false)){
                                        let veto=scoped_text_veto(&path,&info,display_aspect,aspect,lo,d,fps,&v,cancel).await?;
                                        if veto!=Some(true){verified[i]=Some(v)}
                                    }
                                }
                                if verified.iter().any(|v|v.is_some()){
                                    rhythm_report.verified_framing=verified;rhythm_report.detector=Some(obs.clone());rhythm_report.detector_dense=Some(obs);rhythm_report.detector_class=Some(class);
                                }
                            }
                        }
                    }
                    let final_meta=std::fs::symlink_metadata(&path).map_err(|_|"Original media unavailable after exact-cut analysis")?;
                    if !crate::native_original::same_identity(&initial,&final_meta){return Err("Original video changed during exact-cut analysis; review again".into())}
                }
            }
        }
    }
    // Quality over duration is a separate explicit silent hard-cut
    // option. Preserve every earlier verified core, and shorten only the
    // final unverified source interval if an independently dominant person
    // aperture can replace it. The default exact-duration path never trims.
    if allow_quality_trim&&!has_audio&&smart_fit&&target==requested_frames&&cadence.is_some_and(|c|c.hook_priority)&&brief.is_some_and(quality_duration_requested)
        &&rhythm_report.existing_cut_splits>0&&shots.len()>=2&&rhythm_report.verified_framing.len()==shots.len()
        &&rhythm_report.verified_framing.last().is_some_and(|v|v.is_none())
        &&rhythm_report.verified_framing[..shots.len()-1].iter().all(|v|v.as_ref().is_some_and(|v|crate::scoped_fit::complete_track(v,false)))
        &&rhythm_report.detector_class==Some(crate::detection::SubjectClass::Person)
        &&brief.and_then(crate::detection::companion_for_brief).is_none()&&detector_aspect.is_some_and(|a|(a-9./16.).abs()<1e-8){
        if let Some(obs)=rhythm_report.detector_dense.as_ref(){
            let last=shots.len()-1;let earlier=shots[..last].iter().map(|s|s.frames).sum::<u32>();
            for (candidate,core,_) in quality_final_candidates(obs,&shots[last],source_frames,fps,&values,&quality,&protected,earlier,target){
                let lo=candidate.source_in_frames as f64/fps as f64;let d=candidate.frames as f64/fps as f64;
                let aperture=if matches!(&core,QualityCore::Panel(_)){0.8}else{9./16.};
                if scoped_text_veto(&path,&info,display_aspect,aperture,lo,d,fps,core.verified(),cancel).await?==Some(true){continue}
                // Validate exact neutral clip mutation before accepting any
                // change of requested frame budget. Actual compose rechecks.
                let mut probe=crate::model::Clip::new("Media",earlier as f64/fps as f64,d,"");
                probe.asset_id=asset.id.clone();probe.source_in=lo;probe.motion="none".into();probe.effects.fit="contain".into();probe.effects.ambient=true;
                let accepted=match &core{
                    QualityCore::Portrait(v)=>crate::scoped_fit::apply_verified_crop(&mut probe,&asset.id,candidate.source_in_frames,candidate.frames,fps,false,false,Some(v)),
                    QualityCore::Panel(p)=>crate::scoped_fit::apply_verified_person_panel(&mut probe,&asset.id,candidate.source_in_frames,candidate.frames,fps,p),
                };
                if !accepted{continue}
                let next=earlier+candidate.frames;let trimmed=target-next;
                shots[last]=candidate;rhythm_report.person_panels=vec![None;shots.len()];
                match core{QualityCore::Portrait(v)=>rhythm_report.verified_framing[last]=Some(v),QualityCore::Panel(p)=>rhythm_report.person_panels[last]=Some(p)}
                rhythm_report.quality_trim_frames=trimmed;target=next;break;
            }
        }
    }
    if !allow_quality_trim {
        rhythm_report.portrait_retry=Some(PortraitRetrySignal{raw:original_values,quality,motion,protected,cells:visual_luma_cells(&pixels)});
    }
    stopped(cancel)?;
    Ok((FootagePlan{shots,source_frames,sample_count:values.len(),has_audio,duration_frames:target,display_aspect,landscape:display_aspect>1.},report,rhythm_report))
}

#[cfg(test)]
mod tests {


    #[test]fn foreground_payoff_is_explicit_and_respects_user_intent(){
     let b="Cinematic cycling short, subject first, purposeful hard cuts, show rider and bicycle clearly, keep the final context";
     assert!(portrait_foreground_payoff_requested(b));
     for veto in ["no hard cuts","avoid hard cuts","keep the original ending","keep final context intact","no additional cuts","do not replace final shot","no crop","no cuts","no motion","soft transitions","scenic reveal","birthday","do not keep the final context"]{assert!(!portrait_foreground_payoff_requested(&format!("{b}, {veto}")),"{veto}");}
     assert!(!portrait_foreground_payoff_requested("Cinematic ice climbing short, subject first, purposeful hard cuts, show climber clearly, keep final context"));
    }
    #[test]fn foreground_payoff_preserves_exact_duration_protected_content_and_spatial_anchors(){
     use crate::foreground::{W,N};
     let (source,fps)=(300,30);let times=(0..50).map(|i|i as f64/5.).collect::<Vec<_>>();
     let bg=(0..N).map(|i|(((i%W)*7+(i/W)*11)%139+75)as u8).collect::<Vec<_>>();
     let mut bytes=Vec::new();for i in 0..50{let mut a=bg.clone();if i>=31{let x=30+(i-31)*4;for y in 40..60{for xx in x..x+16{a[y*W+xx]=10;}}}bytes.extend(a)}
     let cuts=[(179,181)];let phases=crate::foreground::phases(&bytes,&times,&cuts,source,fps,3.,&AtomicBool::new(false)).unwrap();
     let s=|a,b|Shot{source_in_frames:a,frames:b,score:0.7};let old=vec![s(0,36),s(51,36),s(90,78)];let target=150;
     let mut signal=PortraitRetrySignal{raw:vec![0.7;50],quality:vec![0.8;50],motion:vec![crate::shot_quality::MotionMetrics::default();49],protected:vec![],cells:(0..50).map(|i|[if i<30{0.2}else{0.8};64]).collect()};
     let reserved=old.iter().map(|s|(s.source_in_frames,s.source_in_frames+s.frames)).collect::<Vec<_>>();
     let (new,e,old_score)=portrait_foreground_candidate(&old,&phases,&signal,source,target,fps,&cuts,&reserved).expect("measured later distinct motion");
     assert_eq!(new.frames,78);assert!(new.source_in_frames>=181);assert!(new.source_in_frames+new.frames<=source);assert_eq!(old_score,0.);
     let mut observed=crate::detection::Observations{model:"synthetic test only".into(),display_width:160,display_height:90,primary:Some(crate::detection::SubjectClass::Person),sample_count:0,frames:vec![]};
     for r in [&e.regions[0],&e.regions[e.regions.len()-1]]{observed.frames.push(crate::detection::FrameObservation{time:r.time,boxes:vec![crate::detection::ObservationBox{class_id:0,label:"person".into(),score:0.7,x1:r.l,y1:r.t,x2:r.r,y2:r.b}]});}
     assert_eq!(foreground_spatial_anchors(&observed.frames,&e,&new,fps),2);observed.frames[1].boxes.clear();assert_eq!(foreground_spatial_anchors(&observed.frames,&e,&new,fps),0);observed.frames.clear();assert_eq!(foreground_spatial_anchors(&observed.frames,&e,&new,fps),0);
     signal.protected.push((90,168,0.9));assert!(portrait_foreground_candidate(&old,&phases,&signal,source,target,fps,&cuts,&reserved).is_none());signal.protected.clear();
     signal.quality[30..].fill(0.1);assert!(portrait_foreground_candidate(&old,&phases,&signal,source,target,fps,&cuts,&reserved).is_none());
    }
    #[test]fn portrait_closing_pace_transfers_exact_frames_to_unused_distinct_earlier_interval(){
     use crate::detection::{Observations,FrameObservation,ObservationBox,SubjectClass};
     let s=|start,frames|Shot{source_in_frames:start,frames,score:0.7};let original=vec![s(0,60),s(150,60),s(300,60),s(450,84)];let(source,target,fps)=(600,264,30);
     let mut cells=vec![[0.5;64];40];for c in &mut cells[5..8]{for (i,v)in c.iter_mut().enumerate(){*v=if i%8<4{0.2}else{0.8}}}
     let signal=PortraitRetrySignal{raw:vec![0.7;40],quality:vec![0.8;40],motion:vec![crate::shot_quality::MotionMetrics::default();39],protected:vec![],cells};
     let reserved=original.iter().map(|s|(s.source_in_frames,s.source_in_frames+s.frames)).collect::<Vec<_>>();
     let p=PortraitClosingPace{before:1,shot:s(75,42),trim:42};
     let plan=portrait_closing_pace_plan(&original,&p,&signal,source,target,fps,&[],&reserved).expect("distinct unused earlier source");assert_eq!(plan.iter().map(|s|(s.source_in_frames,s.frames)).collect::<Vec<_>>(),vec![(0,60),(75,42),(150,60),(300,60),(492,42)]);assert_eq!(plan.iter().map(|s|s.frames).sum::<u32>(),target);assert_eq!(plan.last().unwrap().source_in_frames+plan.last().unwrap().frames,534);assert_eq!(&plan[2..4],&original[1..3]);
     let reject=|sig:&PortraitRetrySignal,cuts:&[(u32,u32)],blocked:&[(u32,u32)]|portrait_closing_pace_plan(&original,&p,sig,source,target,fps,cuts,blocked).is_none();
     let mut bad=signal.clone();bad.protected=vec![(450,470,1.)];assert!(reject(&bad,&[],&reserved));let mut poor=signal.clone();poor.quality[5..8].fill(0.1);assert!(reject(&poor,&[],&reserved));let mut repeat=signal.clone();repeat.cells.fill([0.5;64]);assert!(reject(&repeat,&[],&reserved));assert!(reject(&signal,&[(90,91)],&reserved));assert!(reject(&signal,&[(500,501)],&reserved));assert!(portrait_closing_pace_plan(&original,&PortraitClosingPace{shot:s(40,42),..p.clone()},&signal,source,target,fps,&[],&reserved).is_none());assert!(portrait_closing_pace_plan(&original,&PortraitClosingPace{before:3,shot:s(465,42),trim:42},&signal,source,target,fps,&[],&reserved).is_none());
     let mut blocked=reserved.clone();blocked.push((80,90));assert!(reject(&signal,&[],&blocked));let mut malformed=signal.clone();malformed.protected=vec![(470,450,1.)];assert!(reject(&malformed,&[],&reserved));assert!(reject(&signal,&[(91,90)],&reserved));
     let bx=|h|ObservationBox{class_id:0,label:"person".into(),score:0.8,x1:0.45,x2:0.55,y1:0.2,y2:0.2+h};let coarse=Observations{model:"test".into(),sample_count:20,display_width:1920,display_height:1080,primary:Some(SubjectClass::Person),frames:(0..20).map(|i|FrameObservation{time:i as f64+0.25,boxes:if i==3{vec![bx(0.3)]}else{vec![]}}).collect()};
     let ending=Observations{model:"test".into(),sample_count:14,display_width:1920,display_height:1080,primary:Some(SubjectClass::Person),frames:(0..14).map(|i|FrameObservation{time:15.+i as f64*0.2,boxes:vec![bx(0.12)]}).collect()};
     let pool=portrait_closing_pace_pool(&original,&coarse,&ending,&signal,source,target,fps,&[],&reserved);assert!(!pool.is_empty());assert!(pool.len()<=2);assert_eq!(pool,portrait_closing_pace_pool(&original,&coarse,&ending,&signal,source,target,fps,&[],&reserved));assert!(pool.iter().all(|p|portrait_closing_pace_plan(&original,p,&signal,source,target,fps,&[],&reserved).is_some()));let mut blind=ending.clone();for f in &mut blind.frames{f.boxes.clear();}assert!(portrait_closing_pace_pool(&original,&coarse,&blind,&signal,source,target,fps,&[],&reserved).is_empty());
    }
    #[test]fn portrait_closing_pace_is_explicit_and_respects_requested_ending(){
     let b="Ice climbing, subject first, purposeful hard cuts, keep the final context";
     assert!(portrait_closing_pace_requested(b));
     for veto in ["no hard cuts","avoid hard cuts","hold the ending","keep final duration","no shortening","no crop","no cuts","keep entire","soft transitions","no additional cuts","don’t shorten","do not add cuts","don’t add cuts","keep the final context intact","preserve final length","no hard cutting"]{assert!(!portrait_closing_pace_requested(&format!("{b}, {veto}")));}
     for veto in ["do not keep the final context","DON’T keep final context","no need to keep final context","keep the final context exactly","keep original ending","do not change the final shot","keep final shot unchanged","no extra scene changes","single shot","no cut","keep the last shot","preserve original ending","never shorten","not hard cuts","don’t use hard cuts","not subject-first","do not add a cut"]{
         assert!(!portrait_closing_pace_requested(&format!("{b}, {veto}")),"{veto}");
         assert!(!portrait_closing_pace_requested(&format!("{veto}; {b}")),"{veto}");
     }
     assert!(!portrait_closing_pace_requested("subject first mountain biking hard cuts keep the final context"));
     assert!(!portrait_closing_pace_requested("subject first ice climbing hard cuts"));assert!(!portrait_closing_pace_requested("ice climbing hard cuts keep the final context"));
    }

    #[test]
    fn portrait_reveal_only_splits_measured_missing_prefix_and_complete_suffix(){
     use crate::detection::{Observations,FrameObservation,ObservationBox,SubjectClass};
     let s=Shot{source_in_frames:300,frames:78,score:0.7};let bx=||ObservationBox{class_id:0,label:"person".into(),score:0.8,x1:0.43,x2:0.57,y1:0.2,y2:0.42};
     let optional=Observations{model:"test-yolox".into(),sample_count:13,display_width:1920,display_height:1080,primary:Some(SubjectClass::Person),frames:(0..13).map(|i|FrameObservation{time:10.+i as f64*0.2,boxes:if i==0{vec![]}else{vec![bx()]}}).collect()};
     let mut original=optional.clone();original.model="test-nanodet".into();original.frames[2].boxes.clear();
     let (prefix,old)=portrait_reveal_candidate(&s,30,&original,&optional,&[]).expect("measured missing entry; complete readable suffix");assert_eq!(prefix,18);let(head,tail)=portrait_reveal_parts(&s,prefix,30).unwrap();assert_eq!((head.source_in_frames,head.frames,tail.source_in_frames,tail.frames),(300,18,318,60));assert_eq!(head.frames+tail.frames,s.frames);assert_eq!(tail.source_in_frames+tail.frames,s.source_in_frames+s.frames);
     let mut full=optional.clone();full.frames[0].boxes=vec![bx()];assert!(portrait_reveal_candidate(&s,30,&original,&full,&[]).is_none());let mut missing=optional.clone();missing.frames[9].boxes.clear();assert!(portrait_reveal_candidate(&s,30,&original,&missing,&[]).is_none());assert!(portrait_reveal_candidate(&s,30,&original,&optional,&[(320,321)]).is_none());assert!(portrait_reveal_parts(&s,14,30).is_none());assert!(portrait_reveal_parts(&s,28,30).is_none());assert!(portrait_reveal_parts(&Shot{frames:50,..s.clone()},18,30).is_none());
     let mut conflict=original.clone();for f in &mut conflict.frames{for b in &mut f.boxes{b.x1=0.08;b.x2=0.22}}assert!(portrait_reveal_candidate(&s,30,&conflict,&optional,&[]).is_none());
     let mut fresh=optional.clone();fresh.frames.retain(|f|f.time>=10.6-1e-6);fresh.sample_count=fresh.frames.len()as u32;let v=crate::subject_track::verify_shot(&fresh,9./16.,10.6,2.,30,true).unwrap();assert!(portrait_reveal_track(&v,old));assert!(portrait_optional_spatial_corroboration(&v.samples,&original));fresh.frames[0].boxes.clear();assert!(!crate::subject_track::verify_shot(&fresh,9./16.,10.6,2.,30,true).is_some_and(|v|portrait_reveal_track(&v,old)));
    }
    #[test]
    #[ignore="requires exact locally authorized original detector observations"]
    fn actual_portrait_reveal_candidate_from_measured_original(){
     use crate::detection::{Observations,SubjectClass};
     let dir=PathBuf::from(std::env::var_os("EG_REVEAL_OBSERVATION_DIR").expect("authorized observations"));
     let bounds:Vec<u32>=serde_json::from_str(&std::env::var("EG_REVEAL_CORE_GRID").expect("fixture source grid")).unwrap();assert_eq!(bounds.len(),2);
     let load=|name:&str|{let mut o:Observations=serde_json::from_slice(&std::fs::read(dir.join(name)).unwrap()).unwrap();o.primary=Some(SubjectClass::Person);o};
     let original=load("nanodet-weak.json");let optional=load("yolox-weak.json");let s=Shot{source_in_frames:bounds[0],frames:bounds[1],score:0.7};
     let (prefix,old)=portrait_reveal_candidate(&s,30,&original,&optional,&[]).expect("actual measured candidate");let(head,tail)=portrait_reveal_parts(&s,prefix,30).unwrap();assert_eq!(head.frames+tail.frames,s.frames);
     println!("actual measured candidate prefix {} frames; suffix original {}+{}; old contain height {:.3}",prefix,tail.source_in_frames,tail.frames,old);
    }
    #[test]
    #[ignore="requires independently profiled exact original OCR TSVs and local detector observations"]
    fn actual_optional_reveal_ocr_evidence_parses_and_matches_aperture(){
     use crate::detection::{Observations,SubjectClass};
     let dir=PathBuf::from(std::env::var_os("EG_OCR_PROOF_DIR").expect("authorized local OCR proof"));
     let detector=PathBuf::from(std::env::var_os("EG_OCR_PROOF_DETECTOR").expect("authorized local observation file"));
     let bounds:Vec<(String,u32,u32)>=serde_json::from_str(&std::env::var("EG_OCR_PROOF_GRID").expect("explicit local diagnostic grid")).unwrap();
     let mut optional:Observations=serde_json::from_slice(&std::fs::read(detector).unwrap()).unwrap();optional.primary=Some(SubjectClass::Person);
     let report:Vec<Value>=serde_json::from_slice(&std::fs::read(dir.join("profile.json")).unwrap()).unwrap();
     let (w,h)=(960u32,(960./optional.aspect()).round()as u32);
     for(name,start,frames)in bounds{
      let (lo,d)=(start as f64/30.,frames as f64/30.);
      let v=crate::subject_track::verify_shot(&optional,9./16.,lo,d,30,true).filter(|v|crate::scoped_fit::complete_track(v,false)).expect("measured candidate aperture");
      let mut parsed=Vec::new();
      for (variant,padded) in [("gray",false),("padded-white",true)]{
       let row=report.iter().find(|r|r["case"]==name&&r["variant"]==variant).unwrap();
       assert_eq!(row["code"],0);let pts:Vec<f64>=serde_json::from_value(row["source_pts"].clone()).unwrap();assert_eq!(pts.len(),5);
       let data=std::fs::read(dir.join(format!("{name}-{variant}.tsv"))).unwrap();
       let logs=std::fs::read(dir.join(format!("{name}-{variant}.log"))).unwrap();assert!(ocr_multipage_diagnostics_valid(&logs));
       let pages=if padded{ocr_split_five_tsv_cap(&data,w+2*OCR_WHITE_BORDER,h+2*OCR_WHITE_BORDER,true).and_then(|p|p.iter().map(|r|ocr_unpad_white_tsv(r,w,h)).collect::<Option<Vec<_>>>())}else{ocr_split_five_tsv(&data,w,h)}.expect("positive exact five-page validation");
       for (t,p) in pts.iter().zip(&pages){assert!(*t>=lo&&*t<lo+d);parsed.push(crate::scoped_ocr::parse_tsv(p,w,h,*t).expect("valid exact OCR page"));}
       let observed=crate::scoped_ocr::corroborated_boxes(&parsed);
       assert_eq!(crate::scoped_ocr::would_cut_text(&observed,|t|v.aperture_at_time(optional.aspect(),9./16.,lo,d,30,t)),Some(false),"observed text not clear for {name}/{variant}");
      }
      assert_eq!(parsed.len(),10);println!("exact local proof {name}: 5 gray and 5 padded pages validated and sampled aperture clear");
     }
    }
    #[test]
    fn optional_portrait_recovery_spatial_corroboration_is_positive_and_rejects_rivals(){
        use crate::detection::{Box2,ObservationBox,FrameObservation,Observations,SubjectClass};
        let r=Box2{l:0.45,t:0.3,r:0.55,b:0.46};
        let samples=(0..5).map(|i|crate::subject_track::FocalSample{time:i as f64*0.2,rect:r,confidence:0.8,score:0.8,companion:None}).collect::<Vec<_>>();
        let bx=|dx:f64|ObservationBox{class_id:0,label:"person".into(),score:0.8,x1:r.l+dx,y1:r.t,x2:r.r+dx,y2:r.b};
        let mut o=Observations{model:"test".into(),sample_count:5,display_width:1920,display_height:1012,primary:Some(SubjectClass::Person),frames:samples.iter().map(|s|FrameObservation{time:s.time,boxes:vec![bx(0.01)]}).collect()};
        assert!(portrait_optional_spatial_corroboration(&samples,&o));
        for f in &mut o.frames{f.boxes.push(bx(0.2))}assert!(!portrait_optional_spatial_corroboration(&samples,&o));
        for f in &mut o.frames{f.boxes=vec![bx(0.2)]}assert!(!portrait_optional_spatial_corroboration(&samples,&o));
        for f in &mut o.frames{f.boxes.clear()}o.frames[0].boxes=vec![bx(0.)];o.frames[1].boxes=vec![bx(0.)];assert!(!portrait_optional_spatial_corroboration(&samples,&o));
    }
    #[test]
    fn portrait_cut_evidence_is_bound_to_exact_original_grid_and_valid_bands(){
        let p=PathBuf::from("Cargo.toml");let meta=std::fs::symlink_metadata(&p).unwrap();let other=std::fs::symlink_metadata("README.md").unwrap();let c=PortraitCutEvidence{path:p.clone(),metadata:meta.clone(),duration_bits:50.007f64.to_bits(),source_frames:1500,fps:30,bands:vec![(230,235),(420,425)]};
        assert!(c.matches(&p,&meta,50.007,1500,30));assert!(!c.matches(&p,&other,50.007,1500,30));assert!(!c.matches(&p,&meta,50.008,1500,30));assert!(!c.matches(&p,&meta,50.007,1499,30));assert!(!c.matches(&p,&meta,50.007,1500,25));assert!(!c.matches(Path::new("other.webm"),&meta,50.007,1500,30));
        let mut bad=c.clone();bad.bands=vec![(1,1)];assert!(!bad.matches(&p,&meta,50.007,1500,30));bad.bands=vec![(5,10),(9,15)];assert!(!bad.matches(&p,&meta,50.007,1500,30));bad.bands=vec![(1499,1501)];assert!(!bad.matches(&p,&meta,50.007,1500,30));
        let mut empty=c.clone();empty.bands.clear();assert!(empty.matches(&p,&meta,50.007,1500,30));
    }
    #[test]
    fn portrait_middle_retry_keeps_original_neighbor_bounds_and_joint_gaps(){
        use super::*;
        let shots=[0,120,240,360,480].map(|s|Shot{source_in_frames:s,frames:60,score:0.7}).to_vec();
        let source=600;let target=300;let fps=30;
        let signal=PortraitRetrySignal{raw:vec![0.7;40],quality:vec![0.8;40],motion:vec![crate::shot_quality::MotionMetrics::default();39],protected:vec![],cells:vec![[0.5;64];40]};
        assert_eq!(portrait_retry_bounds(&shots,1,fps),Some((75,165)));assert_eq!(portrait_retry_bounds(&shots,0,fps),None);assert_eq!(portrait_retry_bounds(&shots,4,fps),None);
        let alt=|s|Shot{source_in_frames:s,frames:60,score:0.7};
        assert!(portrait_retry_safe(&shots,&shots,1,&alt(150),&signal,source,target,fps,&[]));
        assert!(!portrait_retry_safe(&shots,&shots,1,&alt(166),&signal,source,target,fps,&[]));
        assert!(!portrait_retry_safe(&shots,&shots,1,&alt(150),&signal,source,target,fps,&[(160,161)]));
        let mut current=shots.clone();current[1]=alt(165);
        assert!(!portrait_retry_safe(&shots,&current,2,&alt(210),&signal,source,target,fps,&[]));
        assert!(portrait_retry_safe(&shots,&current,2,&alt(270),&signal,source,target,fps,&[]));
        let mut protected=signal.clone();protected.protected=vec![(120,180,1.)];
        assert!(!portrait_retry_safe(&shots,&shots,1,&alt(150),&protected,source,target,fps,&[]));
        let mut poor=signal.clone();poor.quality[10..14].fill(0.1);
        assert!(!portrait_retry_safe(&shots,&shots,1,&alt(150),&poor,source,target,fps,&[]));
        let coarse=crate::detection::Observations{model:"test".into(),sample_count:20,display_width:1920,display_height:1080,primary:Some(crate::detection::SubjectClass::Person),frames:(0..20).map(|i|crate::detection::FrameObservation{time:i as f64+0.25,boxes:vec![crate::detection::ObservationBox{class_id:0,label:"person".into(),score:0.8,x1:0.45,x2:0.55,y1:0.2,y2:0.5}]}).collect()};
        let weak=[(1,0.02),(2,0.03),(3,0.04)];
        let pool=portrait_middle_pool(&shots,&weak,&coarse,&signal,source,target,fps,&[],false);
        assert!(!pool.is_empty());assert!(pool.len()<=6);
        for(i,s)in &pool{assert!((1..4).contains(i));assert_eq!(s.frames,shots[*i].frames);assert!(portrait_retry_safe(&shots,&shots,*i,s,&signal,source,target,fps,&[]));assert!(pool.iter().filter(|(j,_)|j==i).count()<=2);}
        assert!(merged_retry_ranges(&pool,fps).iter().map(|(a,b)|b-a).sum::<f64>()<=18.000001);
        assert_eq!(portrait_middle_pool(&shots,&weak,&coarse,&signal,source,target,fps,&[],false),pool);
        let mut empty=coarse.clone();for f in &mut empty.frames{f.boxes.clear();}
        assert!(portrait_middle_pool(&shots,&weak,&empty,&signal,source,target,fps,&[],false).is_empty());
    }
    #[test]
    fn portrait_subject_policy_honors_explicit_context(){
        assert!(super::portrait_subject_allowed("subject first climber hard cuts"));
        assert!(super::portrait_subject_allowed("Ice climbing hard cuts"));
        assert!(!super::portrait_subject_allowed("Ice climbing, do not prioritize the subject"));
        assert!(super::portrait_keep_sequence("keep original sequence"));
        for phrase in ["do not cut","don't cut","without cuts","no trim","one continuous shot","uninterrupted"]{assert!(super::portrait_keep_sequence(phrase));assert!(!super::portrait_subject_allowed(&format!("Ice climbing {phrase}")));}
        assert!(super::portrait_keep_entire("keep the whole video"));
        assert!(!super::portrait_keep_entire("no cuts"));
        for brief in ["tiny wildlife in motion","subject first climber no crop","subject first climber full context","subject first bison","subject first birthday","subject first climber keep entire"]{
            assert!(!super::portrait_subject_allowed(brief),"{brief}");
        }
        assert!(super::portrait_preserve_ending("subject first climber wide ending"));
        assert!(super::portrait_preserve_ending("subject first climber keep the final context"));
        assert!(!super::portrait_preserve_ending("subject first climber hard cuts"));
    }
    #[test]
    fn coherent_source_identity_rejects_replaced_winner(){
        let root=std::env::temp_dir().join(format!("eg-coherent-{}",uuid::Uuid::new_v4().simple()));
        struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let _cleanup=Cleanup(root.clone());std::fs::create_dir_all(root.join("media")).unwrap();
        let id="1234567890abcdef1234567890abcdef".to_string();
        let path=root.join("media").join(format!("{id}.webm"));
        std::fs::write(&path,b"first original").unwrap();
        let asset=Asset{id:id.clone(),name:"fixture".into(),kind:"video".into(),url:format!("/media/{id}.webm"),duration:8.,source:Some(crate::sources::Provenance{source_id:"commons-video:123".into(),title:"fixture".into(),author:"fixture".into(),page:"https://example.invalid".into(),license:"CC0".into(),license_url:"https://creativecommons.org/publicdomain/zero/1.0/".into()}),voiceover:None,efhub_capture:None};
        let identity=CoherentSourceProofs{proofs:vec![],capacity:240,arc_floor:0,cut_bands:vec![],details:vec![],path:path.clone(),original:std::fs::symlink_metadata(&path).unwrap()};
        assert!(identity.verify_identity(&root,&asset).is_ok());
        std::fs::write(root.join("new"),b"other original").unwrap();
        std::fs::rename(root.join("new"),&path).unwrap();
        assert!(identity.verify_identity(&root,&asset).is_err());
    }

    #[test]
    fn saliency_scope_does_not_override_people_equipment_or_context(){
        assert!(super::narrow_saliency_brief("Plant timelapse"));
        assert!(super::narrow_saliency_brief("Macro flowers blooming"));
        for brief in ["plant machinery", "flower with person", "outdoor adventure macro flower", "wide shot flowers", "plant no crop", "plantation", "bike flower", "landscape macro"]{
            assert!(!super::narrow_saliency_brief(brief),"{brief}");
        }
    }
    #[test]
    fn quality_duration_choice_is_explicit_silent_and_hard_cut_only(){
        assert!(quality_duration_requested("Subject first, quality over duration, allow shorter, hard cuts, no sound"));
        assert!(quality_duration_requested("Prioritize the athlete; allow a shorter edit, hard cuts, silence no audio"));
        assert!(!quality_duration_requested("Subject first, hard cuts, no sound"));
        assert!(!quality_duration_requested("Quality over duration, subject first, hard cuts"));
        assert!(!quality_duration_requested("Subject first, quality over duration, hard cuts, no sound, exact duration"));
        assert!(!quality_duration_requested("Subject first, allow shorter, hard cuts, no sound, keep the duration"));
        assert!(!quality_duration_requested("Subject first, allow shorter, hard cuts, no sound, soft transitions"));
        assert!(!quality_duration_requested("Subject first, do not allow shorter, hard cuts, no sound"));
        assert!(!quality_duration_requested("Subject first, allow shorter, no hard cuts, no sound"));
    }
    #[test]
    #[ignore="requires local actual YOLOX observations from independently licensed sports source"]
    fn quality_candidate_keeps_verified_earlier_core_and_only_selects_inside_final(){
        let raw=std::env::var("EG_SPORT_OBSERVATIONS").expect("authorized local observed JSON");
        let mut obs:crate::detection::Observations=serde_json::from_slice(&std::fs::read(raw).unwrap()).unwrap();
        assert_eq!(obs.model,"opencv-yolox-s-2022nov-fp32-v1");obs.primary=Some(crate::detection::SubjectClass::Person);
        let old=Shot{source_in_frames:189,frames:261,score:0.5};
        let vals=vec![0.8;39];let q=vec![0.8;39];let options=quality_final_candidates(&obs,&old,577,30,&vals,&q,&[],189,450);
        assert!(!options.is_empty());
        for (candidate,core,_) in &options{
            assert!(candidate.source_in_frames>=189&&candidate.source_in_frames+candidate.frames<=450&&candidate.frames>=45);
            assert!(189+candidate.frames>=225&&189+candidate.frames<450);
            assert!(crate::scoped_fit::complete_track(core.verified(),false));
            println!("actual quality candidate {}+{}; panel {}",candidate.source_in_frames,candidate.frames,matches!(core,QualityCore::Panel(_)));
        }
        assert!(quality_final_candidates(&obs,&old,577,30,&vals,&q,&[(189,450,0.9)],189,450).is_empty());
    }
    #[test]
    fn source_boundary_split_preserves_every_index_and_requires_substantial_cores(){
        let s=vec![Shot{source_in_frames:3,frames:60,score:0.5},Shot{source_in_frames:90,frames:60,score:0.5}];
        let vals=vec![0.5;30];
        let out=split_preserved_source(&s,&[12,33,120],30,200,&vals);
        assert_eq!(out.iter().map(|s|(s.source_in_frames,s.frames)).collect::<Vec<_>>(),vec![(3,30),(33,30),(90,30),(120,30)]);
        assert!(split_preserved_source(&s,&[10,25,145],30,200,&vals).iter().map(|s|(s.source_in_frames,s.frames)).eq(s.iter().map(|s|(s.source_in_frames,s.frames))));
        assert!(subject_first_requested("Prioritize the athlete and actual athletic movement"));
        assert!(!subject_first_requested("Prioritize the athlete but keep entire footage"));
    }
    #[test]
    fn exact_cut_requires_isolated_persistent_picture_change_not_flash(){
        let pts=(0..60).map(|i|i as f64/30.).collect::<Vec<_>>();
        let mut rgb=Vec::new();
        for i in 0..60{rgb.extend(vec![if i<30{60u8+(i%3)as u8}else{140u8+(i%3)as u8};EXACT_CUT_SIDE]);}
        assert_eq!(corroborated_exact_cuts(&rgb,&pts,&[1.],30,60),vec![30]);
        let mut flash=vec![60u8;60*EXACT_CUT_SIDE];flash[30*EXACT_CUT_SIDE..31*EXACT_CUT_SIDE].fill(230);
        assert!(corroborated_exact_cuts(&flash,&pts,&[1.],30,60).is_empty());
        assert!(corroborated_exact_cuts(&rgb,&pts,&[0.90],30,60).is_empty());
    }
    #[tokio::test]
    #[ignore="requires a locally provided silent CC BY sports clip"]
    async fn actual_sports_source_boundary_matches_native_frame_grid(){
        let path=PathBuf::from(std::env::var_os("EG_END_CARD_SOURCE").expect("authorized test path"));
        let cancel=AtomicBool::new(false);let info=metadata(&path,&cancel).await.unwrap();
        let duration=crate::proxy::video_duration(&info).unwrap();let source=(duration*30.+1e-6).floor()as u32;
        let cuts=measured_exact_raw_cuts(&path,duration,source,30,&cancel).await.unwrap().unwrap();
        assert_eq!(cuts,vec![189]);
        let base=vec![Shot{source_in_frames:3,frames:450,score:0.5}];
        let split=split_preserved_source(&base,&cuts,30,source,&vec![0.5;40]);
        assert_eq!(split.iter().map(|s|(s.source_in_frames,s.frames)).collect::<Vec<_>>(),vec![(3,186),(189,264)]);
    }
    #[test]
    fn explicit_static_end_card_requires_graphic_temporal_evidence_and_available_frames(){
        assert!(explicitly_avoid_end_card(Some("Short video, avoid static title cards.")));
        assert!(!explicitly_avoid_end_card(Some("Avoid title cards but keep the outro")));
        assert!(!explicitly_avoid_end_card(Some("Cinematic documentary highlights")));
        let mut plate=vec![36u8;PIXELS];for y in 24..40{for x in 24..38{plate[y*SIDE+x]=130;}}
        assert!(centered_graphic_plate(&plate));
        let active=(0..PIXELS).map(|i|if i%2==0{160}else{90}).collect::<Vec<u8>>();
        let active2=active.iter().map(|v|250-*v).collect::<Vec<_>>();
        let mut pixels=Vec::new();for i in 0..32{pixels.extend(if i%2==0{&active}else{&active2})}
        for _ in 0..5{pixels.extend(&plate)}
        pixels.extend(plate.iter().map(|v|v/2));pixels.extend(plate.iter().map(|v|v/20));
        let t=reference_static_ending(&pixels,19.5,585,450,30).unwrap();
        assert!(t.available_frames>=450&&t.available_frames<480);
        assert!(reference_static_ending(&pixels,19.5,585,480,30).is_none());
        // A dark new image is not an observed fade of the plate.
        let mut new_scene=pixels.clone();let n=new_scene.len();for i in n-PIXELS..n{new_scene[i]=if i%2==0{0}else{10}}
        assert!(reference_static_ending(&new_scene,19.5,585,450,30).is_none());
        let still=plate.repeat(39);assert!(reference_static_ending(&still,19.5,585,450,30).is_none());
    }
    #[tokio::test]
    #[ignore="requires a locally provided silent CC BY sports clip"]
    async fn actual_static_sports_end_card_can_be_excluded_at_exact_duration(){
        let path=PathBuf::from(std::env::var_os("EG_END_CARD_SOURCE").expect("authorized test path"));
        let cancel=AtomicBool::new(false);let info=metadata(&path,&cancel).await.unwrap();
        assert!(info["streams"].as_array().unwrap().iter().all(|v|v["codec_type"]=="video"));
        let duration=crate::proxy::video_duration(&info).unwrap();
        let pixels=video_samples(&path,duration,&cancel).await.unwrap();let source=(duration*30.+1e-6).floor()as u32;
        let t=reference_static_ending(&pixels,duration,source,450,30).unwrap();
        assert!(t.available_frames>=450&&t.available_frames<=470);println!("Safe measured source end {:.3}s",t.available_frames as f64/30.);
    }
    #[test]
    fn optional_ocr_requires_one_actual_display_pts_and_exact_pgm(){
        use super::*;
        let valid=b"[Parsed_showinfo_3 @ x] n: 0 pts: 7608 pts_time:7.608 fmt:gray sar:1/1 s:960x720";
        assert_eq!(ocr_observed_pts(valid,7.58,7.,8.,960,720),Some(7.608));
        assert_eq!(ocr_observed_pts(valid,7.58,7.,7.60,960,720),None);
        assert_eq!(ocr_observed_pts(valid,7.58,7.,8.,720,960),None);
        assert_eq!(ocr_observed_pts(valid,7.20,7.,8.,960,720),None);
        assert_eq!(ocr_observed_pts(&[valid.as_slice(),b"
",valid.as_slice()].concat(),7.58,7.,8.,960,720),None);
        assert!(ocr_pgm_valid(b"P5
2 2
255
1234",2,2));
        assert!(!ocr_pgm_valid(b"P5
2 2
255
12345",2,2));
    }
    #[tokio::test]
    async fn optional_ocr_timing_records_completed_and_dropped_phases_without_content(){
        let mut t=OcrRecoveryTimings::default();
        assert_eq!(ocr_timed(&mut t,0,async{42}).await,42);
        assert!(t.active.is_none());
        {
            let mut incomplete=Box::pin(ocr_timed(&mut t,2,std::future::pending::<()>()));
            let result=tokio::time::timeout(Duration::from_millis(2),&mut incomplete).await;
            assert!(result.is_err());
        }
        assert_eq!(t.active.as_ref().map(|v|v.0),Some(2));
        t.finish();
        assert!(t.active.is_none()&&t.elapsed[2]>=Duration::from_millis(1));
    }
    #[test]
    fn optional_ocr_recovery_redistributes_only_existing_shared_budget(){
        let sec=Duration::from_secs;
        assert_eq!(ocr_recovery_recognition_budget(sec(20),sec(0),false),Some(sec(15)));
        assert_eq!(ocr_recovery_recognition_budget(sec(25),sec(0),false),Some(sec(15)));
        assert_eq!(ocr_recovery_recognition_budget(sec(20),sec(12),true),Some(sec(8)));
        assert_eq!(ocr_recovery_recognition_budget(sec(20),sec(15),true),Some(sec(5)));
        assert_eq!(ocr_recovery_recognition_budget(sec(13),sec(0),false),Some(sec(8)));
        assert_eq!(ocr_recovery_recognition_budget(sec(13),sec(8),true),Some(sec(5)));
        assert_eq!(ocr_recovery_recognition_budget(sec(20),sec(2),true),Some(sec(15)));
        assert!(ocr_recovery_recognition_budget(sec(5),sec(0),false).is_none());
        assert!(ocr_recovery_recognition_budget(sec(20),sec(20),true).is_none());
        assert!(ocr_recovery_recognition_budget(sec(20),sec(21),true).is_none());
        assert_eq!(ocr_recovery_recognition_budget(Duration::from_millis(15300),Duration::from_millis(4300),true),Some(sec(11)));
    }
    #[test]
    fn batch_ocr_recognizer_budget_preserves_legacy_and_is_bounded(){
        assert_eq!(ocr_recognizer_budget(false),Duration::from_secs(2));
        assert_eq!(ocr_recognizer_budget(true),Duration::from_secs(4));
    }
    #[test]
    fn batch_ocr_only_zero_start_square_pixel_unrotated_single_vp8(){
        let base=serde_json::json!({"format":{"start_time":"0.000000","format_name":"matroska,webm"},"streams":[
            {"codec_type":"video","codec_name":"vp8","pix_fmt":"yuv420p","start_time":"0.000000",
                "width":1920,"height":1012,"sample_aspect_ratio":"1:1","disposition":{"attached_pic":0}}]});
        let aspect=1920./1012.;
        assert!(ocr_batch_allowed(&base,aspect));
        let mut bad=base.clone();bad["streams"][0]["codec_name"]=serde_json::json!("h264");assert!(!ocr_batch_allowed(&bad,aspect));
        bad=base.clone();bad["format"]["format_name"]=serde_json::json!("mov,mp4,m4a,3gp,3g2,mj2");assert!(!ocr_batch_allowed(&bad,aspect));
        bad=base.clone();bad["streams"][0]["pix_fmt"]=serde_json::json!("yuv444p");assert!(!ocr_batch_allowed(&bad,aspect));
        bad=base.clone();bad["streams"][0]["sample_aspect_ratio"]=serde_json::json!("4:3");assert!(!ocr_batch_allowed(&bad,aspect));
        bad=base.clone();bad["streams"][0]["side_data_list"]=serde_json::json!([{"rotation":90}]);assert!(!ocr_batch_allowed(&bad,aspect));
        bad=base.clone();bad["streams"][0]["start_time"]=serde_json::json!("0.0005");assert!(!ocr_batch_allowed(&bad,aspect));
        bad=base.clone();bad["format"]["start_time"]=serde_json::json!("0.0005");assert!(!ocr_batch_allowed(&bad,aspect));
        bad=base.clone();bad["streams"].as_array_mut().unwrap().push(serde_json::json!({"codec_type":"audio"}));assert!(!ocr_batch_allowed(&bad,aspect));
        assert!(!ocr_batch_allowed(&base,9./16.));
    }
    #[test]
    fn batch_ocr_requires_all_five_exact_distinct_timestamps_and_pgm_boundaries(){
        let requested=[7.1,7.3,7.5,7.7,7.9];
        let log=|ticks:[i64;5]|{
            let mut s=String::from("[Parsed_showinfo_1 @ x] config in time_base: 1/1000, frame_rate: 25/1\n");
            for (i,tick) in ticks.into_iter().enumerate(){
                s.push_str(&format!("[Parsed_showinfo_1 @ x] n: {i} pts: {tick} pts_time:{} fmt:gray sar:1/1 s:960x720\n",tick as f64/1000.));
            }s
        };
        let valid=log([7120,7320,7520,7720,7920]);
        let check=|s:&str|ocr_batch_observed_pts(s.as_bytes(),&requested,7.,8.,960,720);
        let got=check(&valid).unwrap();
        assert!(got.iter().zip([7.12,7.32,7.52,7.72,7.92]).all(|(a,b)|(*a-b).abs()<1e-9));
        assert!(check(&log([7120,7320,7320,7720,7920])).is_none());
        assert!(check(&log([7120,7320,7500,7499,7920])).is_none());
        assert!(check(&log([7140,7280,7520,7720,7920])).is_none()); // before requested
        assert!(check(&log([7120,7320,7520,7720,8000])).is_none()); // exclusive shot end
        assert!(check(&valid.replace("n: 4","n: 3")).is_none());
        assert!(check(&valid.replace("fmt:gray","fmt:yuv420p")).is_none());
        assert!(check(&valid.replace("sar:1/1","sar:2/1")).is_none());
        assert!(check(&valid.replace("s:960x720","s:960x721")).is_none());
        assert!(check(&valid.replace("pts_time:7.12","pts_time:7.13")).is_none());
        assert!(check(&valid.lines().take(5).collect::<Vec<_>>().join("\n")).is_none());
        assert!(check(&(valid.clone()+valid.lines().last().unwrap())).is_none());
        let image=b"P5\n2 2\n255\nP5\nX".to_vec();
        let batch=image.repeat(5);
        assert_eq!(ocr_split_pgm_batch(batch.clone(),2,2),Some(vec![image;5]));
        let mut malformed=batch.clone();malformed[batch.len()/5]=b'X';
        assert!(ocr_split_pgm_batch(malformed,2,2).is_none());
        assert!(ocr_split_pgm_batch(batch[..batch.len()-1].to_vec(),2,2).is_none());
        assert!(ocr_split_pgm_batch([batch,vec![0]].concat(),2,2).is_none());
    }
    #[test]
    fn verified_ocr_white_overlay_preserves_exact_pgm_header_and_threshold(){
        let mut original=b"P5\n2 3\n255\n".to_vec();original.extend([0u8,219,220,221,254,255]);
        let mut expected=b"P5\n2 3\n255\n".to_vec();expected.extend([255u8,255,0,0,0,0]);
        assert_eq!(ocr_white_overlay(&original,2,3),Some(expected.clone()));
        assert_eq!(&original[original.len()-6..],&[0,219,220,221,254,255]);
        assert!(ocr_pgm_valid(&expected,2,3));
        assert!(ocr_white_overlay(&original,3,2).is_none());
        let mut truncated=original.clone();truncated.pop();assert!(ocr_white_overlay(&truncated,2,3).is_none());
        let mut oversized=original.clone();oversized.push(0);assert!(ocr_white_overlay(&oversized,2,3).is_none());
        let mut wrong_magic=original.clone();wrong_magic[1]=b'2';assert!(ocr_white_overlay(&wrong_magic,2,3).is_none());
        assert_eq!(ocr_child_code("Optional OCR timeout",true),"decode_timeout");
        assert_eq!(ocr_child_code("Optional OCR timeout",false),"recognizer_timeout");
        assert_eq!(ocr_child_code("opaque diagnostic",false),"recognizer_child_failed");
    }
    #[tokio::test]
    #[ignore="requires local Tesseract English and verified silent CC BY source"]
    async fn actual_scoped_ocr_veto_for_existing_source_title(){
        use super::*;
        use crate::subject_track::{VerifiedShot,VerifiedCrop};
        let path=PathBuf::from(std::env::var_os("EG_OCR_TEST_SOURCE").expect("authorized test path"));
        let cancel=AtomicBool::new(false);
        let info=metadata(&path,&cancel).await.unwrap();
        let aspect=display_aspect(&info).unwrap();
        assert!((aspect-4./3.).abs()<0.01);
        let v=VerifiedShot{crop:VerifiedCrop::Static{x:0.5,y:0.5},total:4,tracked:4,visible:4,minimum:1.,mean_score:1.,companion_visible:4,median_height:0.2,opening_height:0.2,closing_height:0.2,probe_times:[6.8,7.5,8.3],samples:vec![],active_picture:None};
        assert_eq!(scoped_text_veto(&path,&info,aspect,0.8,190./30.,75./30.,30,&v,&cancel).await.unwrap(),Some(true));
        assert_eq!(scoped_text_veto(&path,&info,aspect,aspect,190./30.,75./30.,30,&v,&cancel).await.unwrap(),Some(false));
        cancel.store(true,Ordering::Relaxed);
        assert!(scoped_text_veto(&path,&info,aspect,0.8,190./30.,75./30.,30,&v,&cancel).await.is_err());
    }
    use super::*;
    #[test]
    fn activity_prior_does_not_smear_across_detected_cut(){
        let grid=scene_safe_activity_grid(&[(10,50,0.8),(80,120,0.9)],&[(95,97)],200,20);
        assert!(grid[1..5].iter().all(|x|*x==0.8));
        assert!(grid[8..12].iter().all(|x|*x==0.));
        assert!(scene_safe_activity_grid(&[(10,50,0.8)],&[],200,20).is_empty());
        assert!(readable_action_payoff_requested("complete visible maneuvers and wave context"));
        assert!(!readable_action_payoff_requested("complete visible maneuvers, wide ending"));
        assert!(!readable_action_payoff_requested("natural ice, subject first, scenic reveal"));
    }
    #[test]
    fn retry_cannot_increase_adjacent_same_original_scene(){
        let cuts=[(80,82),(200,202),(320,322)];
        let shot=|i|Shot{source_in_frames:i,frames:30,score:0.9};
        let old=vec![shot(10),shot(105),shot(230),shot(325)];
        let new=vec![shot(10),shot(45),shot(230),shot(325)];
        assert_eq!(adjacent_same_source_scene(&old,&cuts),0);
        assert_eq!(adjacent_same_source_scene(&new,&cuts),1);
        assert_eq!(adjacent_same_source_scene(&new,&[]),0);
    }
    #[test]
    fn middle_pool_reserves_one_candidate_per_weak_slot(){
        let s=|i,start|(i,Shot{source_in_frames:start,frames:90,score:0.9});
        let pool=fair_middle_pool(vec![s(1,10),s(1,30),s(2,150),s(2,200),s(3,250),s(3,300),s(4,400),s(4,450)],30);
        assert_eq!(pool.len(),6);assert_eq!(pool.iter().take(4).map(|p|p.0).collect::<Vec<_>>(),vec![1,2,3,4]);
        assert!(pool.iter().map(|p|p.1.frames).sum::<u32>()<=540);
        let shots=vec![40,220,400,600].into_iter().map(|i|Shot{source_in_frames:i,frames:60,score:0.9}).collect::<Vec<_>>();
        let raw=vec![0.9;60];let motion=vec![crate::shot_quality::MotionMetrics::default();59];
        let options=dense_retry_pool(&shots,&[None,None,None,None],&raw,&raw,&raw,&[],&[],&raw,&motion,&[],860,240,30,false,true);
        assert!(!options.is_empty());assert!(options.iter().all(|(i,_)|*i==1||*i==2));
    }
    #[test]
    fn closing_pool_includes_later_phase_of_same_original_scene(){
        let shot=|i|Shot{source_in_frames:i,frames:60,score:0.9};
        let shots=vec![shot(20),shot(180),shot(400)];
        let ok=crate::subject_track::VerifiedShot{crop:crate::subject_track::VerifiedCrop::Static{x:0.5,y:0.5},total:8,tracked:8,visible:8,minimum:1.,mean_score:0.9,companion_visible:0,median_height:0.2,opening_height:0.2,closing_height:0.2,probe_times:[0.2,0.5,0.8],samples:vec![],active_picture:None};
        let verified=vec![Some(ok.clone()),Some(ok),None];
        let cuts=[(320,322),(700,702),(780,782)];
        let raw=vec![0.9;60];let motion=vec![crate::shot_quality::MotionMetrics::default();59];
        let pool=dense_retry_pool(&shots,&verified,&raw,&raw,&raw,&[],&[],&raw,&motion,&cuts,860,180,30,true,false);
        let scene=|s:&Shot|cuts.partition_point(|&(_,hi)|hi<=s.source_in_frames);
        assert!(pool.iter().all(|(i,s)|*i==2&&source_window_clear(&cuts,s.source_in_frames,s.frames)));
        assert!(pool.iter().any(|(_,s)|s.source_in_frames==640)); // exact scene-tail alternative
        assert!(pool.iter().filter(|(_,s)|scene(s)==1).count()>=2);
        assert!(pool.len()<=5);
    }
    #[test]
    fn dense_retry_pool_respects_existing_verified_windows_and_budget(){
        use crate::subject_track::{VerifiedCrop,VerifiedShot};
        let shots=vec![120,300,480,660].into_iter().map(|i|Shot{source_in_frames:i,frames:60,score:0.9}).collect::<Vec<_>>();
        let ok=VerifiedShot{crop:VerifiedCrop::Static{x:0.5,y:0.5},total:8,tracked:8,visible:8,minimum:1.,mean_score:0.9,companion_visible:0,median_height:0.2,opening_height:0.2,closing_height:0.2,probe_times:[0.2,0.5,0.8],samples:vec![],active_picture:None};
        let verified=vec![None,Some(ok.clone()),Some(ok),None];
        let raw=vec![0.9;60];let motion=vec![crate::shot_quality::MotionMetrics::default();59];let cuts=[(90,92),(845,848)];
        let pool=dense_retry_pool(&shots,&verified,&raw,&raw,&raw,&[],&[],&raw,&motion,&cuts,900,240,30,false,false);
        assert!(!pool.is_empty()&&pool.len()<=8);
        assert!(pool.iter().all(|(i,s)|(i==&0||i==&3)&&s.frames==shots[*i].frames&&source_window_clear(&cuts,s.source_in_frames,s.frames)));
        assert!(pool.iter().all(|(i,s)|if *i==0{s.source_in_frames+s.frames+15<=shots[1].source_in_frames}else{s.source_in_frames>=shots[2].source_in_frames+shots[2].frames+15}));
        assert!(pool.iter().map(|(_,s)|s.frames).sum::<u32>()<=720);
        assert_eq!(pool,dense_retry_pool(&shots,&verified,&raw,&raw,&raw,&[],&[],&raw,&motion,&cuts,900,240,30,false,false));
        let merged=merged_retry_ranges(&pool,30);
        assert!(merged.windows(2).all(|w|w[0].1<w[1].0));
        assert!(merged.iter().map(|(a,b)|b-a).sum::<f64>()<=24.0001);
    }
    #[test]
    fn source_discontinuity_metadata_is_bounded_and_windows_do_not_cross(){
        let data=b"frame:0 pts:120 pts_time:4.0\nlavfi.scene_score=0.74\nframe:1 pts:121 pts_time:4.04\nlavfi.scene_score=0.58\nframe:2 pts:240 pts_time:8.0\nlavfi.scene_score=0.8\n";
        let cuts=parse_source_discontinuities(data,12.,360,30).unwrap();
        assert_eq!(cuts,vec![(119,123),(239,241)]);
        assert!(source_window_clear(&cuts,50,69));
        assert!(!source_window_clear(&cuts,50,70));
        assert!(!source_window_clear(&cuts,120,90));
        assert!(source_window_clear(&cuts,123,116));
        assert!(!source_window_clear(&cuts,u32::MAX,2));
        assert!(parse_source_discontinuities(b"frame:0 pts_time:NaN\nlavfi.scene_score=0.8",12.,360,30).is_err());
        assert!(parse_source_discontinuities(b"frame:0 pts_time:4.0\nlavfi.scene_score=0.1",12.,360,30).is_err());
        assert!(parse_source_discontinuities(b"frame:0 pts_time:4.0",12.,360,30).is_err());
        assert!(parse_source_discontinuities(b"frame:0 pts_time:4.0\nlavfi.scene_score=0.8\nframe:1 pts_time:3.0\nlavfi.scene_score=0.9",12.,360,30).is_err());
        assert!(parse_source_discontinuities(b"",12.,360,30).unwrap().is_empty());
        let values=vec![0.9;24];let support=vec![0.9;24];let quality=vec![0.9;24];
        let selected=select_supported_rhythm(&values,360,180,30,&[],&quality,&[],None,&[],Some(&[60,60,60]),Some(&support),&cuts);
        assert_eq!(selected.iter().map(|s|s.frames).sum::<u32>(),180);
        assert!(selected.iter().all(|s|source_window_clear(&cuts,s.source_in_frames,s.frames)));
        assert!(selected.windows(2).all(|w|w[0].source_in_frames+w[0].frames+15<=w[1].source_in_frames));
        assert!(select_supported_rhythm(&values,360,360,30,&[],&quality,&[],None,&[],None,Some(&support),&cuts).is_empty());
    }
    #[tokio::test]
    #[ignore="requires actual CC0 original and validated local detector probe"]
    async fn actual_crop_aware_detector_candidate(){
        let raw=PathBuf::from(std::env::var("EG_DETECTOR_QA_RAW").unwrap());let probe=PathBuf::from(std::env::var("EG_DETECTOR_QA_PROBE").unwrap());
        let cancel=AtomicBool::new(false);let info=metadata(&raw,&cancel).await.unwrap();let duration=crate::proxy::video_duration(&info).unwrap();
        let pixels=video_samples(&raw,duration,&cancel).await.unwrap();let (values,quality,motion)=signal_analysis(&pixels,&[],duration);
        let source=(duration*30.+1e-6).floor()as u32;let target=450;
        let o=crate::detection::Observations::decode(&std::fs::read(probe).unwrap(),duration,crate::detection::SubjectClass::Person).unwrap();
        let support=crate::subject_track::support_grid(&o,9./16.,duration,values.len());
        let c=ReferenceCadence{target_seconds:1.,confidence:0.792799104,tempo_fractions:[0.,8./9.,1./9.,0.],fast_abrupt_target:None,hook_priority:true};
        let (base,_)=choose_rhythm_plan(&values,source,target,30,&[],&quality,&motion,Some(c),None);
        let cells=crop_luma_cells(&pixels,&o,9./16.,duration);
        let candidate=detector_candidate(&values,&values,&support,&[],&cells,&quality,&motion,source,target,30,&base,Some(c),&[],false);
        println!("ACTUAL DETECTOR SUPPORT {} POSITIVE OF {}, BASE {:?}",support.iter().filter(|&&v|v>0.2).count(),support.len(),base.iter().map(|s|(s.source_in_frames,s.frames)).collect::<Vec<_>>());
        println!("ACTUAL DETECTOR CANDIDATE {:?}",candidate);
        if let Some((shots,b,a))=candidate{
            assert_eq!(shots.iter().map(|s|s.frames).sum::<u32>(),target);assert!(a>b);
            let cells=crop_luma_cells(&pixels,&o,9./16.,duration);
            let (varied,changed)=diversify_supported_windows(&cells,&values,&support,&quality,&motion,source,target,30,&shots,&[]);
            println!("CROP-AWARE DIVERSITY {} {:?}, support {}",changed,varied.iter().map(|s|(s.source_in_frames,s.frames)).collect::<Vec<_>>(),average_cue(&varied,&support,source,target));
            for shot in varied{println!("CROP PATH AT {} {:?}",shot.source_in_frames,crate::subject_track::crop_path(&o,9./16.,shot.source_in_frames as f64/30.,shot.frames as f64/30.,30));}
        }
    }
    #[test]
    fn scoped_window_prefers_measured_original_activity_without_crossing_cut(){
        let mut scores=vec![0.18;20];for v in &mut scores[7..15]{*v=0.8;}
        let quality=vec![0.8;20];let cuts=[(180,185),(450,455)];
        let (start,before,after)=choose_scoped_window(&scores,&quality,600,90,30,&cuts,0).unwrap();
        assert!(start>=185&&start+90<=450&&after>before+0.055&&source_window_clear(&cuts,start,90));
        assert!(choose_scoped_window(&quality,&quality,600,90,30,&cuts,0).is_none());
        let (start,_,_)=choose_scoped_window(&quality,&quality,600,90,30,&cuts,120).unwrap();
        assert!(start>=120&&source_window_clear(&cuts,start,90));
    }
    #[test]
    fn adjudicated_selection_requires_strong_same_track_and_observed_equipment(){
        use crate::{detection::Box2,subject_track::{FocalSample,VerifiedCrop,VerifiedShot}};
        let rect=Box2{l:0.4,t:0.2,r:0.5,b:0.55};let bike=Box2{l:0.35,t:0.44,r:0.55,b:0.7};
        let samples=(0..12).map(|k|FocalSample{time:k as f64*0.25,rect,confidence:0.8,score:0.7,companion:if [0,1,4,5,9,10].contains(&k){Some((bike,0.7))}else{None}}).collect::<Vec<_>>();
        let mut v=VerifiedShot{crop:VerifiedCrop::Static{x:0.5,y:0.5},total:12,tracked:12,visible:12,minimum:1.,mean_score:0.7,companion_visible:6,median_height:0.35,opening_height:0.35,closing_height:0.35,probe_times:[0.,1.,2.],samples,active_picture:None};
        assert!(scoped_adjudicated_track_score(&v,true,0.,3.).is_some());
        assert!(scoped_same_observed_track(&v,&v));
        let mut switched=v.clone();for sample in &mut switched.samples{sample.rect.l+=0.2;sample.rect.r+=0.2;}
        assert!(!scoped_same_observed_track(&v,&switched));
        let mut missing=v.clone();missing.samples.truncate(9);assert!(!scoped_same_observed_track(&v,&missing));
        let mut wrong_pair=v.clone();for sample in &mut wrong_pair.samples{if let Some((b,_))=sample.companion.as_mut(){b.l+=0.3;b.r+=0.3;}}
        assert!(!scoped_same_observed_track(&v,&wrong_pair));

        v.tracked=10;assert!(scoped_adjudicated_track_score(&v,true,0.,3.).is_none());v.tracked=12;
        v.companion_visible=3;assert!(scoped_adjudicated_track_score(&v,true,0.,3.).is_none());v.companion_visible=6;
        for s in &mut v.samples{if s.time>=2.{s.companion=None;}}
        assert!(scoped_adjudicated_track_score(&v,true,0.,3.).is_none());
    }
    #[test]
    fn coarse_closing_pairs_test_distinct_final_source_phases(){
        let hint=(crate::detection::SubjectClass::Person,Some(crate::detection::SubjectClass::Bicycle));
        let c=|start,len,rank|ScopedCandidate{start,len,hint,rank};
        let first=(c(100,60,0.9),c(600,150,0.9));
        let same_phase=(c(110,150,0.88),c(650,60,0.85));
        let alternate=(c(120,90,0.75),c(850,120,0.75));
        let cuts=[(300,310),(800,810)];
        assert_eq!(scoped_phase_diverse_pairs(&[first,same_phase,alternate],&cuts),vec![first,alternate]);
        assert_eq!(scoped_phase_diverse_pairs(&[first,same_phase],&cuts),vec![first,same_phase]);
        assert!(scoped_phase_diverse_pairs(&[],&cuts).is_empty());
    }
    #[test]
    fn scoped_closing_pair_guards_exact_duration_order_gap_and_capacity(){
        let segment=|start,frames|ScopedSegment{start,frames,framing:None,intermediate:None};
        assert!(scoped_pair_valid(&[segment(90,90),segment(240,97)],187,600,30));
        assert!(!scoped_pair_valid(&[segment(90,90),segment(180,97)],187,600,30));
        assert!(!scoped_pair_valid(&[segment(240,90),segment(90,97)],187,600,30));
        assert!(!scoped_pair_valid(&[segment(90,90),segment(540,97)],187,600,30));
        assert!(!scoped_pair_valid(&[segment(90,90),segment(240,96)],187,600,30));
        assert!(!scoped_pair_valid(&[segment(90,20),segment(240,167)],187,600,30));
    }
    #[test]
    fn scoped_window_candidates_require_accepted_subject_and_continuity(){
        use crate::semantic::{Inference,Backend,Window,Label};
        let base=vec![0.60;60];let quality=vec![0.80;60];
        let label=|name:&str,score:f64|Label{label:name.into(),score};
        let data=Inference{backend:Backend::Clip,model:"fixture".into(),sample_count:12,windows:vec![
            Window{start:0.,end:4.,labels:vec![label("empty snowy landscape",0.80),label("surfing",0.02)]},
            Window{start:6.,end:10.,labels:vec![label("surfing",0.75),label("empty snowy landscape",0.01)]},
            Window{start:10.,end:14.,labels:vec![label("surfing",0.65),label("empty snowy landscape",0.02)]},
            Window{start:16.,end:20.,labels:vec![label("empty snowy landscape",0.80),label("surfing",0.02)]}
        ]};
        let r=crate::semantic::rank(&base,20.,600,"Outdoor adventures",data);
        let cuts=[(170,180),(420,430)];
        let c=scoped_subject_candidates(&r,&quality,600,180,Some(150),30,&cuts,0,0,"Outdoor adventures");
        assert!(!c.is_empty()&&c.len()<=2);
        for c in c{assert!(c.start>=180&&c.start+c.len<=420&&source_window_clear(&cuts,c.start,c.len));assert_eq!(c.hint,(crate::detection::SubjectClass::Person,Some(crate::detection::SubjectClass::Surfboard)));}
        assert!(scoped_subject_candidates(&r,&quality,600,180,Some(150),30,&cuts,431,0,"Outdoor adventures").is_empty());
    }
    #[test]
    fn joint_opening_search_preserves_exact_source_and_bounded_scan(){
        let shots=vec![Shot{source_in_frames:0,frames:54,score:0.8},Shot{source_in_frames:69,frames:78,score:0.8},Shot{source_in_frames:300,frames:90,score:0.8}];
        let raw=vec![0.8;120];let quality=raw.clone();let motion=vec![crate::shot_quality::MotionMetrics::default();119];let cuts=vec![(190,194)];
        let pool=joint_opening_pool(&shots,&raw,&raw,&[],&[],&quality,&motion,&[],&cuts,600,222,30);
        assert!(!pool.is_empty()&&pool.len()<=3);
        assert_eq!(pool,joint_opening_pool(&shots,&raw,&raw,&[],&[],&quality,&motion,&[],&cuts,600,222,30));
        for p in &pool{
            assert_eq!((p.first.frames,p.second.frames),(54,78));
            assert!(p.first.source_in_frames>0&&p.second.source_in_frames>=p.first.source_in_frames+54+15);
            assert!(p.second.source_in_frames+78+15<=300);
            assert!(source_window_clear(&cuts,p.first.source_in_frames,54)&&source_window_clear(&cuts,p.second.source_in_frames,78));
        }
        let flat=pool.iter().flat_map(|p|[(0,p.first.clone()),(1,p.second.clone())]).collect::<Vec<_>>();
        assert!(merged_retry_ranges(&flat,30).iter().map(|(a,b)|b-a).sum::<f64>()<=12.00001);
        assert!(joint_opening_requested("subject first, visible action"));
        assert!(!joint_opening_requested("subject first, start wide, visible action"));
        assert!(!joint_opening_requested("subject first, uncut, visible action"));
        assert!(!joint_opening_requested("generic cinematic"));
    }
    #[test]
    fn subject_first_needs_real_cue_gain_and_preserves_duration(){
        let fps=30;let source=1800;let target=450;
        let quality=vec![0.8;120];let motion=vec![crate::shot_quality::MotionMetrics::default();119];let values=vec![0.8;120];
        let baseline=(0..10).map(|i|Shot{source_in_frames:i*180,frames:45,score:0.8}).collect::<Vec<_>>();
        let mut cues=vec![0.;120];
        for (i,v) in cues.iter_mut().enumerate(){if (5..13).contains(&(i%20)){*v=0.9;}}
        let c=ReferenceCadence{target_seconds:1.,confidence:0.8,tempo_fractions:[0.,1.,0.,0.],fast_abrupt_target:Some(1.),hook_priority:true};
        let (out,b,a)=subject_first_candidate(&values,&cues,&quality,&motion,&[],source,target,fps,&baseline,Some(c)).expect("strong cue-led alternative");
        assert_eq!(out.iter().map(|s|s.frames).sum::<u32>(),target);
        assert!(a>b+0.07&&out.len()<baseline.len());
        assert!(out.windows(2).all(|w|w[0].source_in_frames+w[0].frames+15<=w[1].source_in_frames));
        assert!(subject_first_candidate(&values,&vec![0.;120],&quality,&motion,&[],source,target,fps,&baseline,Some(c)).is_none());
        assert!(subject_first_requested("subject first montage"));assert!(!subject_first_requested("subject first uncut"));
    }
    #[test]
    fn visual_window_diversity_preserves_exact_disjoint_source_and_quality(){
        // Thirty 1s source cells, six selected one-second clips, repeated
        // bright left/right layouts, and unused distinct alternatives.
        let frame=|shift:usize| {let mut p=vec![35u8;PIXELS];for y in 0..SIDE{for x in 0..SIDE{
            if ((x/8+y/8*3+shift)%8)<3{p[y*SIDE+x]=220;}
        }}p};
        let mut pixels=Vec::new();
        for i in 0..30{let n=if [0,5,10,15,20,25].contains(&i){0}else{i%7+1};pixels.extend(frame(n));}
        let values=vec![0.8;30];let quality=vec![0.8;30];
        let motion=vec![crate::shot_quality::MotionMetrics::default();29];
        let baseline=(0..6).map(|i|Shot{source_in_frames:i*150,frames:30,score:0.8}).collect::<Vec<_>>();
        let (out,changed)=diversify_windows(&pixels,&values,&quality,&motion,900,180,30,&baseline);
        assert!(changed>0);assert_eq!(out.iter().map(|s|s.frames).sum::<u32>(),180);
        assert_eq!(out.first(),baseline.first());assert_eq!(out.last(),baseline.last());
        assert!(out.windows(2).all(|p|p[0].source_in_frames+p[0].frames+15<=p[1].source_in_frames));
        let (same,n)=diversify_windows(&frame(0).repeat(30),&values,&quality,&motion,900,180,30,&baseline);
        assert_eq!(same,baseline);assert_eq!(n,0);
    }
    #[test]
    fn long_reference_target_keeps_exact_budget_and_only_genuine_gaps(){
        let source=1106;let target=900;let fps=30;
        let c=ReferenceCadence{target_seconds:1.,confidence:0.783,
            tempo_fractions:[0.,8./9.,1./9.,0.],fast_abrupt_target:Some(1.),hook_priority:false};
        let values=(0..37).map(|i|0.45+((i*13)%17)as f64/40.).collect::<Vec<_>>();
        let quality=vec![0.9;values.len()];
        let (shots,_)=choose_rhythm_plan(&values,source,target,fps,&[],&quality,&[],Some(c),None);
        assert_eq!(shots.iter().map(|s|s.frames).sum::<u32>(),900);
        assert!(shots.iter().all(|s|s.frames>0&&s.source_in_frames+s.frames<=source));
        assert!(shots.windows(2).all(|w|w[0].source_in_frames+w[0].frames+15<=w[1].source_in_frames));
        let (near,_)=choose_rhythm_plan(&values,source,1080,fps,&[],&quality,&[],Some(c),None);
        assert_eq!(near.len(),1);
        assert_eq!(near[0].frames,1080);
        let (full,_)=choose_rhythm_plan(&values,source,source,fps,&[],&quality,&[],Some(c),None);
        assert_eq!(full.len(),1);assert_eq!(full[0].source_in_frames,0);assert_eq!(full[0].frames,source);
    }
    fn title_frame()->Vec<u8>{
        let mut d=vec![0u8;PIXELS];
        for y in [29,30,31,37,38,39]{for x in 24..39{if x%3!=2{d[y*SIDE+x]=160;}}}
        d
    }
    fn title_fixture()->Vec<u8>{
        let mut p=Vec::new();let title=title_frame();
        for _ in 0..10{p.extend_from_slice(&title)}
        for n in 0..64{for i in 0..PIXELS{p.push(80+((i*31+n*17)%120)as u8)}}
        p
    }
    #[tokio::test]
    #[ignore="requires verified CC0 ice action excerpt and actual measured portrait profile"]
    async fn actual_shortform_cadence_quality_candidate(){
        let path=PathBuf::from(std::env::var("EG_CREATIVE_QA_RAW").unwrap());
        let profile_path=PathBuf::from(std::env::var("EG_CREATIVE_QA_PROFILE").unwrap());
        let profile:crate::reference_style::ReferenceStyle=serde_json::from_slice(&std::fs::read(profile_path).unwrap()).unwrap();
        let cancel=AtomicBool::new(false);let info=metadata(&path,&cancel).await.unwrap();let duration=crate::proxy::video_duration(&info).unwrap();
        let pixels=video_samples(&path,duration,&cancel).await.unwrap();let (values,quality,motion)=signal_analysis(&pixels,&[],duration);
        let source=(duration*30.+1e-6).floor()as u32;let target=450;
        let c=ReferenceCadence{target_seconds:profile.target_shot_seconds().unwrap(),confidence:profile.cadence.confidence,
            tempo_fractions:profile.cadence.duration_fractions,fast_abrupt_target:crate::reference_edit::corroborated_fast_cadence(&profile),hook_priority:true};
        let (candidate,report)=choose_rhythm_plan(&values,source,target,30,&[],&quality,&motion,Some(c),None);
        println!("CREATIVE PLAN {} shots, median {}, longest {} frames, {:?}, reports {:?} {:?}",candidate.len(),median_shot_seconds(&candidate,30),candidate.iter().map(|s|s.frames).max().unwrap(),candidate.iter().map(|x|(x.source_in_frames,x.frames,x.score)).collect::<Vec<_>>(),report.cadence_fidelity,report.fast_cadence_fidelity);
        assert_eq!(candidate.iter().map(|s|s.frames).sum::<u32>(),450);
        assert!(candidate.len()>=10&&median_shot_seconds(&candidate,30)<=1.5&&candidate.iter().all(|s|s.frames<=90),"creative pace gate");
        let (diverse,changed)=diversify_windows(&pixels,&values,&quality,&motion,source,target,30,&candidate);
        println!("DIVERSE WINDOW PLAN {} changes: {:?}",changed,diverse.iter().map(|s|(s.source_in_frames,s.frames,s.score)).collect::<Vec<_>>());
        assert_eq!(diverse.iter().map(|s|s.frames).sum::<u32>(),450);
        assert_eq!(diverse.iter().map(|s|s.frames).collect::<Vec<_>>(),candidate.iter().map(|s|s.frames).collect::<Vec<_>>());
        let cues=raw_subject_cues(&path,duration,&cancel).await.unwrap();
        println!("RAW FOCAL CUES {} of {} >=.25",cues.iter().filter(|&&x|x>=0.25).count(),cues.len());
        let subject=subject_first_candidate(&values,&cues,&quality,&motion,&[],source,target,30,&candidate,Some(c));
        println!("SUBJECT CANDIDATE {:?}",subject);
        if let Some((s,b,a))=subject{assert_eq!(s.iter().map(|x|x.frames).sum::<u32>(),450);assert!(a>b);}


    }
    #[test]
    fn explicit_shortform_tradeoff_never_admits_low_quality_or_protected_loss(){
        let old=vec![Shot{source_in_frames:0,frames:60,score:0.60},Shot{source_in_frames:90,frames:60,score:0.60}];
        let new=vec![Shot{source_in_frames:0,frames:30,score:0.55},Shot{source_in_frames:45,frames:30,score:0.55},
            Shot{source_in_frames:90,frames:30,score:0.55},Shot{source_in_frames:135,frames:30,score:0.55}];
        let quality=vec![0.9;60];let motion=vec![crate::shot_quality::MotionMetrics::default();59];
        assert_eq!(cadence_quality_rejection_with_tradeoff(&old,&new,&quality,&motion,&[],180,120,false),Some("alternate salience loss"));
        assert!(cadence_quality_rejection_with_tradeoff(&old,&new,&quality,&motion,&[],180,120,true).is_none());
        assert!(cadence_quality_rejection_with_tradeoff(&old,&new,&quality,&motion,&[(0,60,0.95)],180,120,true).is_some());
        let mut bad=new.clone();bad[0].score=0.15;assert!(cadence_quality_rejection_with_tradeoff(&old,&bad,&quality,&motion,&[],180,120,true).is_some());
        let mut poor=quality.clone();poor[15..25].fill(0.1);assert!(cadence_quality_rejection_with_tradeoff(&old,&new,&poor,&motion,&[],180,120,true).is_some());
    }
    #[test]
    fn conservative_title_prefix_requires_static_central_bands_and_real_exit(){
        let p=title_fixture();let (_,q,_)=signal_analysis(&p,&[],36.88);
        let t=reference_title_prefix(&p,&q,36.88,1106,900,30).unwrap();
        assert_eq!(t.skip_samples,11);assert_eq!(t.card_end_frame,150);assert_eq!(t.trim_frames,165);
        assert!(reference_title_prefix(&p,&q,36.88,1106,1000,30).is_none());
        let mut dark=vec![0u8;PIXELS];for y in 28..34{for x in 28..34{dark[y*SIDE+x]=190;}}
        assert!(!sparse_title_card(&dark));assert!(!sparse_title_card(&vec![0;PIXELS]));
        assert!(!sparse_title_card(&vec![18;PIXELS]));
        let mut off=title_frame();for i in 0..SIDE{off[i]=120;}assert!(!sparse_title_card(&off));
        let mut moving=p.clone();moving[PIXELS..2*PIXELS].copy_from_slice(&title_frame().iter().cycle().skip(5).take(PIXELS).copied().collect::<Vec<_>>());
        let (_,q,_)=signal_analysis(&moving,&[],36.88);assert!(reference_title_prefix(&moving,&q,36.88,1106,900,30).is_none());
        let mut fade=p.clone();fade[10*PIXELS..11*PIXELS].fill(15);
        let (_,q,_)=signal_analysis(&fade,&[],36.88);assert!(reference_title_prefix(&fade,&q,36.88,1106,900,30).is_none());
        assert!(keep_reference_opening("Keep the intro and titles"));assert!(keep_reference_opening("uncut"));assert!(!keep_reference_opening("Fast coastal edit"));
        assert!(opening_trim_allowed(Some("Fast coastal edit"),false,true,&[(220,250,0.9)],165));
        assert!(!opening_trim_allowed(Some("Fast coastal edit"),false,true,&[(100,190,0.9)],165));
        assert!(!opening_trim_allowed(Some("Fast coastal edit"),true,true,&[],165));
        assert!(!opening_trim_allowed(Some("Fast coastal edit"),false,false,&[],165));
        assert!(!opening_trim_allowed(Some("Keep the intro"),false,true,&[],165));
    }
    #[tokio::test]
    #[ignore="requires verified real coastal raw with opening card"]
    async fn actual_coastal_opening_card_detection(){
        let raw=std::path::PathBuf::from(std::env::var("EG_REAL_NATIVE_ORIGINAL_RAW").expect("verified raw"));
        let cancel=AtomicBool::new(false);
        let pixels=video_samples(&raw,36.88,&cancel).await.unwrap();
        let (_,q,_)=signal_analysis(&pixels,&[],36.88);
        let t=reference_title_prefix(&pixels,&q,36.88,1106,900,30).unwrap();
        assert_eq!(t.card_end_frame,150);assert_eq!(t.trim_frames,165);
        println!("Verified high-confidence static raw opening, card end {}, safe source start {}",t.card_end_frame,t.trim_frames);
    }
    #[test]
    fn exact_lengths_bounds_and_temporal_coverage(){
        for fps in [24,25,30]{
            for source in [fps,9*fps,31*fps+2,300*fps]{
                for target in [1,source/2,source-1,source]{
                    if target==0{continue;}
                    let values=(0..121).map(|i|((i*13)%100) as f64/100.).collect::<Vec<_>>();
                    let shots=select_windows(&values,source,target,fps);
                    assert_eq!(shots.iter().map(|s|s.frames).sum::<u32>(),target);
                    assert!(shots.iter().all(|s|s.frames>0&&s.source_in_frames+s.frames<=source&&(0.0..=1.0).contains(&s.score)));
                    assert!(shots.windows(2).all(|w|w[0].source_in_frames+w[0].frames<w[1].source_in_frames));
                    assert_eq!(shots,select_windows(&values,source,target,fps));
                }
            }
        }
        let source=30*30;let target=12*30;
        let shots=select_windows(&[0.7;60],source,target,30);
        assert_eq!(shots.first().unwrap().source_in_frames,0);
        assert_eq!(shots.last().unwrap().source_in_frames+shots.last().unwrap().frames,source);
    }
    fn pace(seconds:f64,confidence:f64,fractions:[f64;4])->ReferenceCadence{
        ReferenceCadence{target_seconds:seconds,confidence,tempo_fractions:fractions,fast_abrupt_target:None,hook_priority:false}
    }
    fn valid_plan(shots:&[Shot],source:u32,target:u32,min_gap:u32){
        assert_eq!(shots.iter().map(|s|s.frames).sum::<u32>(),target);
        assert!(shots.iter().all(|s|s.frames>0&&s.source_in_frames+s.frames<=source&&(0.0..=1.0).contains(&s.score)));
        assert!(shots.windows(2).all(|w|w[1].source_in_frames>=w[0].source_in_frames+w[0].frames+min_gap));
    }
    #[test]
    fn reference_aggregate_fast_vs_slow_and_low_confidence(){
        let fps=30;let source=30*fps;let target=12*fps;
        let values=vec![0.7;60];
        let fast=pace(0.85,0.85,[0.2,0.75,0.05,0.]);
        let slow=pace(5.5,0.85,[0.,0.,0.1,0.9]);
        let fs=select_with_cadence(&values,source,target,fps,&[],&[],&[],Some(fast));
        let ss=select_with_cadence(&values,source,target,fps,&[],&[],&[],Some(slow));
        assert!(fs.len()>ss.len(),"fast {} vs slow {}",fs.len(),ss.len());
        assert!(fs.len()<=24);
        valid_plan(&fs,source,target,15);
        valid_plan(&ss,source,target,15);
        let default=select_windows(&values,source,target,fps);
        let low=pace(0.65,0.3,[1.,0.,0.,0.]);
        assert_eq!(select_with_cadence(&values,source,target,fps,&[],&[],&[],Some(low)),default);
        let invalid=pace(f64::NAN,0.85,[1.,0.,0.,0.]);
        assert_eq!(select_with_cadence(&values,source,target,fps,&[],&[],&[],Some(invalid)),default);
        assert_eq!(select_with_cadence(&values,source,target,fps,&[],&[],&[],Some(fast)),fs);
        println!("same source/target: fast {} vs slow {} disjoint real scenes",fs.len(),ss.len());
    }
    #[test]
    fn reference_lengths_exact_bounds_no_artificial_tiny_gap(){
        for fps in [24,25,30]{
            for target in [1,3*fps+1,12*fps,60*fps,120*fps]{
                for gap in [1,fps-1,fps,4*fps,100*fps]{
                    let source=target+gap;let values=vec![0.8;120];
                    let c=pace(0.05,0.85,[0.4,0.3,0.2,0.1]);
                    let (lengths,min_gap)=reference_lengths(target,gap,fps,c).unwrap();
                    assert_eq!(lengths.iter().sum::<u32>(),target);
                    assert!(lengths.len()<=24);
                    if lengths.len()>1{assert!(lengths.iter().all(|v|*v>=(0.65*fps as f64).ceil() as u32));}
                    let shots=select_with_cadence(&values,source,target,fps,&[],&[],&[],Some(c));
                    valid_plan(&shots,source,target,min_gap);
                    if gap<fps.max(target/10){assert_eq!(shots.len(),1);}
                }
            }
            let source=12*fps;
            let full=select_with_cadence(&[0.8;24],source,source,fps,&[],&[],&[],Some(pace(0.65,0.85,[1.,0.,0.,0.])));
            assert_eq!(full.len(),1);assert_eq!(full[0].source_in_frames,0);
        }
        // A mixed duration distribution produces varied preferred lengths,
        // while equal short/long weights never impose the reference order.
        let (lengths,_)=reference_lengths(360,540,30,pace(1.6,0.85,[0.25,0.25,0.25,0.25])).unwrap();
        assert!(lengths.windows(2).any(|p|p[0]!=p[1]));
    }

    #[test]
    fn cadence_fidelity_accepts_bounded_genuine_separated_alternate(){
        let (source,target,fps)=(900,450,30);let values=vec![0.8;90];let quality=vec![0.9;90];
        let motion=vec![crate::shot_quality::MotionMetrics::default();89];
        let c=Some(pace(2.875,0.80,[0.,0.,1.,0.]));
        let baseline=vec![Shot{source_in_frames:0,frames:180,score:0.8},Shot{source_in_frames:310,frames:90,score:0.8},Shot{source_in_frames:600,frames:180,score:0.8}];
        let (candidate,r)=choose_cadence_fidelity(&values,source,target,fps,&[],&quality,&motion,c,baseline.clone());
        let r=r.unwrap();assert!(r.applied,"{r:?}");assert_eq!(r.preferred_shots,5);assert_eq!(candidate.len(),5);valid_plan(&candidate,source,target,15);
        assert_eq!(candidate.iter().map(|x|x.frames).collect::<Vec<_>>(),reference_lengths(target,source-target,fps,c.unwrap()).unwrap().0);
        let (unchanged,r)=choose_cadence_fidelity(&values,source,target,fps,&[],&quality,&motion,Some(pace(2.875,0.60,[0.,0.,1.,0.])),baseline.clone());
        assert_eq!(unchanged,baseline);assert!(r.is_none());
        let (unchanged,r)=choose_cadence_fidelity(&values,source,target,fps,&[],&[],&[],c,baseline.clone());
        assert_eq!(unchanged,baseline);assert!(!r.unwrap().applied);
    }
    #[test]
    fn cadence_fidelity_rejects_quality_and_protected_moment_loss(){
        let source=900;let target=450;let fps=30;
        let baseline=vec![Shot{source_in_frames:0,frames:180,score:0.9},Shot{source_in_frames:310,frames:90,score:0.9},Shot{source_in_frames:600,frames:180,score:0.9}];
        let values=(0..90).map(|i|if i<18||(31..40).contains(&i)||(60..78).contains(&i){0.9}else{0.05}).collect::<Vec<_>>();
        let quality=values.clone();let motion=vec![crate::shot_quality::MotionMetrics::default();89];
        let c=Some(pace(2.875,0.80,[0.,0.,1.,0.]));
        let (chosen,r)=choose_cadence_fidelity(&values,source,target,fps,&[(0,180,0.9),(310,400,0.9),(600,780,0.9)],&quality,&motion,c,baseline.clone());
        assert_eq!(chosen,baseline);assert!(!r.unwrap().applied);
        let bad=vec![Shot{source_in_frames:30,frames:180,score:0.9},Shot{source_in_frames:310,frames:90,score:0.9},Shot{source_in_frames:600,frames:180,score:0.9}];
        assert!(cadence_quality_rejection(&baseline,&bad,&[0.9;90],&motion,&[(0,180,0.9)],source,target).is_some());
    }
    /// Actual CC0 fixture provided externally only to this test; never
    /// production source injection or any new media download.
    #[tokio::test]
    #[ignore="requires EG_REAL_CADENCE_QA_RAW verified original CC0 aerial source"]
    async fn actual_real_reference_cadence_fidelity(){
        let path=PathBuf::from(std::env::var("EG_REAL_CADENCE_QA_RAW").expect("verified original raw clip"));
        let cancel=AtomicBool::new(false);let info=metadata(&path,&cancel).await.unwrap();let duration=crate::proxy::video_duration(&info).unwrap();
        let pixels=video_samples(&path,duration,&cancel).await.unwrap();
        let (values,quality,motion)=signal_analysis(&pixels,&[],duration);
        let (source,target,fps)=((duration*30.+1e-6).floor()as u32,450,30);
        let c=Some(pace(2.875,0.7961442352485101,[0.,0.,1.,0.]));
        let baseline=select_with_cadence(&values,source,target,fps,&[],&quality,&motion,c);
        let (selected,r)=choose_cadence_fidelity(&values,source,target,fps,&[],&quality,&motion,c,baseline.clone());
        println!("ACTUAL REAL CADENCE {:?} canonical {:?} selected {:?}; scores {:.6} {:.6}; poor quality {:.6} {:.6}; boundaries {:?} {:?}",r,baseline.iter().map(|x|(x.source_in_frames,x.frames)).collect::<Vec<_>>(),selected.iter().map(|x|(x.source_in_frames,x.frames)).collect::<Vec<_>>(),average_quality(&baseline,target),average_quality(&selected,target),low_quality_fraction(&baseline,&quality,source,target),low_quality_fraction(&selected,&quality,source,target),boundary_stats(&baseline,&quality,&motion,source),boundary_stats(&selected,&quality,&motion,source));
        assert_eq!(baseline.len(),3,"original actual fixture must reproduce canonical three-shot result");
        valid_plan(&selected,source,target,15);
        if let Some(r)=r{if r.applied{assert_eq!(selected.len(),5)}else{assert_eq!(selected,baseline)}}
    }

    #[test]
    fn corroborated_fast_alternate_compares_against_standard_and_keeps_guards(){
        let (source,target,fps)=(1106,450,30);let values=vec![0.8;120];let quality=vec![0.9;120];
        let motion=vec![crate::shot_quality::MotionMetrics::default();119];
        let normal=pace(1.,0.783,[0.,0.89,0.11,0.]);let fast=ReferenceCadence{fast_abrupt_target:Some(1.0592592222222222),..normal};
        let (baseline,_)=choose_rhythm_plan(&values,source,target,fps,&[],&quality,&motion,Some(normal),None);
        let (candidate,r)=choose_rhythm_plan(&values,source,target,fps,&[],&quality,&motion,Some(fast),None);
        assert!(r.fast_cadence_fidelity.as_ref().is_some_and(|v|v.applied));assert!(candidate.len()>baseline.len());
        valid_plan(&candidate,source,target,15);assert!(median_shot_seconds(&candidate,fps)<median_shot_seconds(&baseline,fps));
        assert!(cadence_quality_rejection(&baseline,&candidate,&quality,&motion,&[],source,target).is_none());
        let (unchanged,r)=choose_fast_cadence(&values,source,target,fps,&[],&[],&[],Some(fast),baseline.clone());
        assert_eq!(unchanged,baseline);assert!(!r.unwrap().applied);
        let (unchanged,r)=choose_fast_cadence(&values,source,target,fps,&[(0,source,0.9)],&quality,&motion,Some(fast),baseline.clone());
        assert_eq!(unchanged,baseline);assert!(!r.unwrap().applied);
        let (short,r)=choose_rhythm_plan(&values,target+1,target,fps,&[],&quality,&motion,Some(fast),None);
        assert_eq!(short.len(),1);assert!(r.fast_cadence_fidelity.is_none());
        // Original-audio rhythm retains the same shot-count contract even
        // when the corroborated-fast flag was set by a caller.
        let bonuses=vec![0.;source as usize+1];
        let (before,_)=choose_rhythm_plan(&values,source,target,fps,&[],&quality,&motion,Some(normal),Some(&bonuses));
        let (after,r)=choose_rhythm_plan(&values,source,target,fps,&[],&quality,&motion,Some(fast),Some(&bonuses));
        assert_eq!(before,after);assert!(r.fast_cadence_fidelity.is_none());
    }
    #[tokio::test]
    #[ignore="requires EG_REAL_CADENCE_QA_RAW and EG_REAL_FAST_STYLE_REF verified separate original silent CC0 inputs"]
    async fn actual_real_fast_reference_cadence_fidelity(){
        let raw_path=PathBuf::from(std::env::var("EG_REAL_CADENCE_QA_RAW").unwrap());
        let ref_path=PathBuf::from(std::env::var("EG_REAL_FAST_STYLE_REF").unwrap());
        let cancel=AtomicBool::new(false);let info=metadata(&raw_path,&cancel).await.unwrap();let duration=crate::proxy::video_duration(&info).unwrap();
        let pixels=video_samples(&raw_path,duration,&cancel).await.unwrap();
        let (values,quality,motion)=signal_analysis(&pixels,&[],duration);
        let root=std::env::temp_dir().join(format!("eg-real-fast-cadence-{}",uuid::Uuid::new_v4().simple()));
        struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let _cleanup=Cleanup(root.clone());std::fs::create_dir_all(root.join("media")).unwrap();
        let raw:Asset=serde_json::from_value(serde_json::json!({"id":"11111111111111111111111111111111","name":"raw.webm","kind":"video","url":"/media/11111111111111111111111111111111.webm","duration":duration})).unwrap();
        let reference:Asset=serde_json::from_value(serde_json::json!({"id":"22222222222222222222222222222222","name":"fast.mp4","kind":"video","url":"/media/22222222222222222222222222222222.mp4","duration":286./30.})).unwrap();
        std::fs::copy(raw_path,root.join("media/11111111111111111111111111111111.webm")).unwrap();
        std::fs::copy(ref_path,root.join("media/22222222222222222222222222222222.mp4")).unwrap();
        let profile=crate::reference_style::analyze(&root,&reference,&raw,&cancel).await.unwrap();
        let fast_target=crate::reference_edit::corroborated_fast_cadence(&profile).expect("real profile should support fast cadence");
        let c=pace(profile.target_shot_seconds().unwrap(),profile.cadence.confidence,profile.cadence.duration_fractions);
        let (source,target,fps)=((duration*30.+1e-6).floor()as u32,450,30);
        let (baseline,_)=choose_rhythm_plan(&values,source,target,fps,&[],&quality,&motion,Some(c),None);
        let (candidate,r)=choose_rhythm_plan(&values,source,target,fps,&[],&quality,&motion,Some(ReferenceCadence{fast_abrupt_target:Some(fast_target),..c}),None);
        println!("ACTUAL FAST {:?} baseline {:?} candidate {:?}; scores {:.6} {:.6}; poor quality {:.6} {:.6}; boundaries {:?} {:?}",r.fast_cadence_fidelity,baseline.iter().map(|x|(x.source_in_frames,x.frames)).collect::<Vec<_>>(),candidate.iter().map(|x|(x.source_in_frames,x.frames)).collect::<Vec<_>>(),average_quality(&baseline,target),average_quality(&candidate,target),low_quality_fraction(&baseline,&quality,source,target),low_quality_fraction(&candidate,&quality,source,target),boundary_stats(&baseline,&quality,&motion,source),boundary_stats(&candidate,&quality,&motion,source));
        assert_eq!(baseline.len(),10);assert!(r.fast_cadence_fidelity.as_ref().is_some_and(|v|v.applied),"actual source quality must support improvement");
        assert!(candidate.len()>baseline.len());valid_plan(&candidate,source,target,15);
    }

    #[test]
    fn raw_rhythm_incoming_cuts_only_and_stable_opt_out(){
        let fps=30;let source=900;let target=360;let values=vec![0.8;60];let quality=vec![0.9;60];
        let c=Some(pace(1.2,0.85,[0.,1.,0.,0.]));
        let baseline=select_with_cadence(&values,source,target,fps,&[],&quality,&[],c);
        let mut bytes=Vec::new();
        for i in 0..30*AUDIO_RATE{
            let t=i as f64/AUDIO_RATE as f64;
            let sample=if (t-0.173).rem_euclid(0.7)<0.045{if i%2==0{12000_i16}else{-12000_i16}}else{0};
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        let bonuses=raw_rhythm(&bytes,30.,source,fps,0.65).expect("regular independent raw pulses");
        let (chosen,report)=choose_rhythm_plan(&values,source,target,fps,&[],&quality,&[],c,Some(&bonuses));
        println!("raw incoming cut alignment: {:?}",report);
        assert!(report.applied&&report.selected_matches>report.baseline_matches);
        assert_eq!(chosen.len(),baseline.len());valid_plan(&chosen,source,target,15);
        assert_eq!(chosen,choose_rhythm_plan(&values,source,target,fps,&[],&quality,&[],c,Some(&bonuses)).0);
        assert_eq!(baseline,choose_rhythm_plan(&values,source,target,fps,&[],&quality,&[],c,None).0);
        assert!(raw_rhythm(&bytes,30.,source,fps,0.2).is_none());
        assert!(raw_rhythm(&bytes[..bytes.len()/2],30.,source,fps,0.65).is_none());
        assert!(raw_rhythm(&vec![0;30*AUDIO_RATE*2],30.,source,fps,0.65).is_none());
        let dark=vec![0.2;60];
        let b=select_with_cadence(&values,source,target,fps,&[],&dark,&[],c);
        assert_eq!(b,choose_rhythm_plan(&values,source,target,fps,&[],&dark,&[],c,Some(&bonuses)).0);
        let full=choose_rhythm_plan(&values,source,source,fps,&[],&quality,&[],c,Some(&bonuses));
        assert_eq!(full.0.len(),1);assert!(!full.1.applied);
    }

    #[test]
    fn rhythm_preserves_canonical_merged_actual_lengths(){
        // Construct a long high-value island so nominal windows are allowed
        // to merge. Then reoptimize the real lengths without unmerging.
        let fps=30;let source=960;let target=450;
        let cadence=Some(pace(1.,0.81,[0.,1.,0.,0.]));
        let (nominal,_)=reference_lengths(target,source-target,fps,cadence.unwrap()).unwrap();
        let mut merged_case=None;
        for phase in 0..8{
            let values=(0..64).map(|i|if (i+phase)%8<5{0.85}else{0.05}).collect::<Vec<_>>();
            let quality=values.iter().map(|&v|if v>0.5{0.9}else{0.2}).collect::<Vec<_>>();
            let b=select_with_cadence(&values,source,target,fps,&[],&quality,&[],cadence);
            if b.len()<nominal.len()&&b.len()>1{merged_case=Some((values,quality,b));break;}
        }
        let (values,quality,baseline)=merged_case.expect("nominal cadence must contain real merged source windows");
        let lengths=baseline.iter().map(|s|s.frames).collect::<Vec<_>>();
        let mut bytes=Vec::new();
        for i in 0..32*AUDIO_RATE{
            let t=i as f64/AUDIO_RATE as f64;
            let sample=if (t-0.173).rem_euclid(0.7)<0.045{if i%2==0{12000_i16}else{-12000_i16}}else{0};
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        let bonuses=raw_rhythm(&bytes,32.,source,fps,0.65).unwrap();
        let (chosen,report)=choose_rhythm_plan(&values,source,target,fps,&[],&quality,&[],cadence,Some(&bonuses));
        assert_eq!(chosen.iter().map(|s|s.frames).collect::<Vec<_>>(),lengths);
        valid_plan(&chosen,source,target,15);
        assert!(average_quality(&chosen,target)+0.02>=average_quality(&baseline,target));
        assert_eq!(chosen,choose_rhythm_plan(&values,source,target,fps,&[],&quality,&[],cadence,Some(&bonuses)).0);
        println!("nominal {} → canonical actual {}: {:?}",nominal.len(),baseline.len(),report);
    }
    /// Exact external test-only synthetic barcode/pulse fixture produced by
    /// reference_rhythm_native_browser.py, never a production override.
    #[tokio::test]
    #[ignore="requires EG_RHYTHM_QA_RAW original synthetic browser fixture"]
    async fn actual_merged_rhythm_fixture(){
        let path=std::env::var("EG_RHYTHM_QA_RAW").expect("synthetic fixture path");
        let root=std::env::temp_dir().join(format!("eg-raw-rhythm-{}",uuid::Uuid::new_v4().simple()));
        struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let _cleanup=Cleanup(root.clone());std::fs::create_dir_all(root.join("media")).unwrap();
        let id="abcdef1234567890abcdef1234567890".to_string();let dst=root.join("media").join(format!("{id}.mp4"));
        std::fs::copy(path,&dst).unwrap();let cancel=AtomicBool::new(false);
        let pixels=video_samples(&dst,32.,&cancel).await.unwrap();
        let audio=audio_samples(&dst,32.,&cancel).await.unwrap();
        let (values,quality,motion)=signal_analysis(&pixels,&audio,32.);
        let c=Some(pace(1.,0.81,[0.,1.,0.,0.]));
        let bonuses=raw_rhythm(&audio,32.,960,30,0.6883333333333332).unwrap();
        let baseline=select_with_cadence(&values,960,450,30,&[],&quality,&motion,c);
        let previous=select_with_rhythm(&values,960,450,30,&[],&quality,&motion,c,&bonuses,None);
        let (chosen,r)=choose_rhythm_plan(&values,960,450,30,&[],&quality,&motion,c,Some(&bonuses));
        println!("Actual exact synthetic fixture canonical {:?} prior nominal {:?} chosen {:?} report {:?}, score {:.6} vs {:.6}",
            baseline.iter().map(|x|x.frames).collect::<Vec<_>>(),previous.iter().map(|x|x.frames).collect::<Vec<_>>(),
            chosen.iter().map(|x|x.frames).collect::<Vec<_>>(),r,average_quality(&baseline,450),average_quality(&chosen,450));
        assert_eq!(baseline.len(),11);assert!(r.applied&&r.selected_matches>r.baseline_matches);
        assert_eq!(chosen.iter().map(|s|s.frames).collect::<Vec<_>>(),baseline.iter().map(|s|s.frames).collect::<Vec<_>>());
        valid_plan(&chosen,960,450,15);
    }
    #[tokio::test]
    async fn actual_synthetic_raw_video_reference_cadence(){
        if std::process::Command::new("ffmpeg").arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_err(){return;}
        let root=std::env::temp_dir().join(format!("eg-reference-pace-{}",uuid::Uuid::new_v4().simple()));
        struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let _cleanup=Cleanup(root.clone());std::fs::create_dir_all(root.join("media")).unwrap();
        let id="abcdef1234567890abcdef1234567890".to_string();let path=root.join("media").join(format!("{id}.mp4"));
        // Original synthetic source: a moving test pattern interspersed with
        // dim intervals. The reference is only aggregate cadence, not media.
        let status=std::process::Command::new("ffmpeg").args(["-v","error","-y","-f","lavfi","-i","testsrc2=size=128x96:rate=30:duration=30",
           "-vf","drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill:enable='lt(mod(t,2.5),0.5)'","-c:v","mpeg4","-q:v","4","-threads","1"]).arg(&path).status().unwrap();
        assert!(status.success());
        let asset=Asset{id:id.clone(),name:"Synthetic cadence footage".into(),kind:"video".into(),url:format!("/media/{id}.mp4"),duration:30.,source:None,voiceover:None,efhub_capture:None};
        let stop=AtomicBool::new(false);
        let (fast,_)=analyze_with_style(&root,&asset,30,360,"Original synthetic footage",&stop,0.85,0.85,[0.2,0.75,0.05,0.]).await.unwrap();
        let (slow,_)=analyze_with_style(&root,&asset,30,360,"Original synthetic footage",&stop,5.5,0.85,[0.,0.,0.1,0.9]).await.unwrap();
        valid_plan(&fast.shots,900,360,15);valid_plan(&slow.shots,900,360,15);
        assert!(fast.shots.len()>slow.shots.len(),"actual decoded fast {} vs slow {}",fast.shots.len(),slow.shots.len());
        println!("actual FFmpeg synthetic source: {} fast vs {} slow scenes, {} raw samples",fast.shots.len(),slow.shots.len(),fast.sample_count);
        stop.store(true,Ordering::Relaxed);assert_eq!(analyze_with_style(&root,&asset,30,360,"",&stop,0.85,0.85,[1.,0.,0.,0.]).await.unwrap_err(),CANCELLED);
    }
    #[test]
    fn avoids_dark_spans_and_uses_measured_movement(){
        let black=vec![0;PIXELS];
        let detail=(0..PIXELS).map(|i|if (i/SIDE+i%SIDE)%2==0{65}else{190}).collect::<Vec<_>>();
        let shifted=(0..PIXELS).map(|i|if (i/SIDE+i%SIDE)%3==0{75}else{185}).collect::<Vec<_>>();
        let mut data=Vec::new();
        for i in 0..24{data.extend_from_slice(if i<6||i>=18{&black}else if i%2==0{&detail}else{&shifted});}
        let values=scores(&data,&[],12.);
        assert!(values[10]>values[1]+0.3);
        let shots=select_windows(&values,360,120,30);
        assert_eq!(shots.len(),1);assert!(shots[0].source_in_frames>=90&&shots[0].source_in_frames+shots[0].frames<=270);
        assert_eq!(energy(&[],24,12.),vec![0.5;24]);
        // Two nominal bins are allowed to move out of an entirely black
        // early half when there is enough later usable material.
        let values=(0..60).map(|i|if i<30{0.02}else{0.85}).collect::<Vec<_>>();
        let relocated=select_windows(&values,900,240,30);
        assert!(relocated.first().unwrap().source_in_frames>=450);
        assert_eq!(relocated.iter().map(|s|s.frames).sum::<u32>(),240);
    }
    #[test]
    fn orientation_from_real_metadata(){
        let mut info=serde_json::json!({"streams":[{"codec_type":"video","width":1920,"height":1080,"sample_aspect_ratio":"1:1","display_aspect_ratio":"16:9"}]});
        assert!((display_aspect(&info).unwrap()-16./9.).abs()<1e-6);
        info["streams"][0]["side_data_list"]=serde_json::json!([{"rotation":-90}]);
        assert!((display_aspect(&info).unwrap()-9./16.).abs()<1e-6);
    }
    #[test]
    fn cancellation_checked_before_any_path_access(){
        let stop=AtomicBool::new(true);assert_eq!(stopped(&stop).unwrap_err(),CANCELLED);
    }
    #[tokio::test]
    async fn actual_original_video_samples_exact_duration_and_cancellation(){
        if std::process::Command::new("ffmpeg").arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_err(){return;}
        let root=std::env::temp_dir().join(format!("eg-footage-test-{}",uuid::Uuid::new_v4().simple()));
        struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let _cleanup=Cleanup(root.clone());std::fs::create_dir_all(root.join("media")).unwrap();
        let id="1234567890abcdef1234567890abcdef".to_string();let path=root.join("media").join(format!("{id}.mp4"));
        let status=std::process::Command::new("ffmpeg").args(["-v","error","-y","-f","lavfi","-i","testsrc2=size=96x64:rate=30:duration=5","-f","lavfi","-i","sine=frequency=320:sample_rate=8000:duration=5","-c:v","mpeg4","-q:v","4","-c:a","aac","-threads","1","-shortest"]).arg(&path).status().unwrap();
        assert!(status.success());
        let asset=Asset{id:id.clone(),name:"Synthetic original footage".into(),kind:"video".into(),url:format!("/media/{id}.mp4"),duration:5.,source:None,voiceover:None,efhub_capture:None};
        let stop=AtomicBool::new(false);
        let plan=analyze(&root,&asset,30,90,&stop).await.unwrap();
        assert!(plan.has_audio&&plan.landscape);assert!((plan.display_aspect-1.5).abs()<1e-6);assert_eq!(plan.source_frames,150);assert_eq!(plan.duration_frames,90);assert_eq!(plan.shots.iter().map(|s|s.frames).sum::<u32>(),90);assert!((8..=12).contains(&plan.sample_count));
        let full=analyze(&root,&asset,30,180,&stop).await.unwrap();
        assert_eq!(full.duration_frames,150);assert_eq!(full.shots.len(),1);assert_eq!(full.shots[0].source_in_frames,0);
        stop.store(true,Ordering::Relaxed);assert_eq!(analyze(&root,&asset,30,90,&stop).await.unwrap_err(),CANCELLED);
        let mut invalid=asset.clone();invalid.url=format!("/media/{id}.mp4/../../x");
        assert!(source_path(&root,&invalid).is_err());
        let mut sourced=asset.clone();sourced.source=Some(crate::sources::Provenance{
            source_id:"fixture:1".into(),title:"fixture".into(),author:"fixture".into(),
            page:"https://example.invalid/fixture".into(),license:"CC0".into(),
            license_url:"https://creativecommons.org/publicdomain/zero/1.0/".into()});
        assert!(source_path(&root,&sourced).is_err());
        assert!(source_path_for_mode(&root,&asset,true).is_err());
        assert_eq!(source_path_for_mode(&root,&sourced,true).unwrap(),path);
        // The original fixture contains audio. Scoped providers admit silent
        // originals only, including in a keep-opening request.
        stop.store(false,Ordering::Relaxed);
        assert!(scoped_video_window(&root,&sourced,90,30,"keep original opening",&stop).await.is_err());
        let mut missing=sourced.clone();missing.id="cccccccccccccccccccccccccccccccc".into();
        missing.url=format!("/media/{}.mp4",missing.id);
        assert!(scoped_video_window(&root,&missing,90,30,"keep original opening",&stop).await.is_err());
        let mut bad_route=sourced.clone();bad_route.url=format!("/media/{id}.mp4/../../x");
        assert!(source_path_for_mode(&root,&bad_route,true).is_err());
        #[cfg(unix)]{
            let mut bad=sourced;bad.id="bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into();
            bad.url=format!("/media/{}.mp4",bad.id);
            std::os::unix::fs::symlink(&path,root.join("media").join(format!("{}.mp4",bad.id))).unwrap();
            assert!(source_path_for_mode(&root,&bad,true).is_err());
        }
        #[cfg(unix)] {let bad=root.join("media").join("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.mp4");std::os::unix::fs::symlink(&path,&bad).unwrap();let mut symlink=asset;symlink.id="aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into();symlink.url=format!("/media/{}.mp4",symlink.id);assert!(source_path(&root,&symlink).is_err());}
    }
}
