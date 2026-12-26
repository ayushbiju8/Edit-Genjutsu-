//! Extract the first embedded audio stream of an already imported local video.
//! Source timeline is the container's presentation origin (as in proxy.rs).
//! Preserve delayed/short audio as silence at the beginning/end instead of
//! shifting speech. No network, no synthesis, no modification of the source.
use crate::model::Asset;
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{io::AsyncReadExt, process::Command, time::{sleep,timeout}};
use uuid::Uuid;

const RATE:u32=48_000;
const CHANNELS:u16=2;
const MAX_SECONDS:f64=120.;
const MAX_SOURCE:u64=200*1024*1024;
const MAX_WAV:u64=RATE as u64*CHANNELS as u64*2*120+64*1024;
const MAX_PROBE:usize=256*1024;
const INPUT_FORMATS:&str="mov,mp4,m4a,3gp,3g2,mj2,matroska,webm";
fn valid_id(id:&str)->bool {id.len()==32 && id.bytes().all(|b|b.is_ascii_hexdigit())}
fn check_cancel(cancel:&AtomicBool)->Result<(),String>{
    if cancel.load(Ordering::Acquire){Err("Original audio extraction cancelled".into())}else{Ok(())}
}
fn regular_media(root:&Path, asset:&Asset)->Result<PathBuf,String>{
    if asset.kind!="video" || !valid_id(&asset.id) || !asset.duration.is_finite()
        || !(0.05..=MAX_SECONDS).contains(&asset.duration) {
        return Err("Original audio extraction requires a local video between 0.05 and 120 seconds".into())
    }
    let ext=asset.url.rsplit_once('.').map(|(_,x)|x).unwrap_or("");
    if !matches!(ext,"mp4"|"mov"|"mkv"|"webm") || asset.url!=format!("/media/{}.{ext}",asset.id){
        return Err("Original audio extraction requires a validated imported video path".into())
    }
    let media=root.join("media");
    let m=fs::symlink_metadata(&media).map_err(|_|"Video media folder missing")?;
    if !m.file_type().is_dir() || m.file_type().is_symlink(){return Err("Invalid video media folder".into())}
    let path=crate::audio::local_media_path(root,asset)?;
    let meta=fs::symlink_metadata(&path).map_err(|_|"Original video is missing")?;
    if !meta.file_type().is_file() || meta.len()==0 || meta.len()>MAX_SOURCE {
        return Err("Original video must be a regular file within the import size limit".into())
    }
    Ok(path)
}
async fn cancelled(cancel:&AtomicBool) {
    while !cancel.load(Ordering::Acquire){sleep(Duration::from_millis(50)).await}
}
/// Bounded stdout; cancellation terminates and reaps the subprocess. Never
/// return stderr or source filenames to the application event stream.
async fn run(mut command:Command,cancel:&AtomicBool,limit:Duration,max:usize,label:&str)->Result<Vec<u8>,String>{
    check_cancel(cancel)?;
    let mut child=command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true)
        .spawn().map_err(|_|format!("{label} unavailable"))?;
    let stdout=child.stdout.take().ok_or_else(||format!("{label} output unavailable"))?;
    let work=async {
        let mut bytes=Vec::new();
        stdout.take((max+1) as u64).read_to_end(&mut bytes).await.map_err(|_|format!("{label} output unavailable"))?;
        if bytes.len()>max{return Err(format!("{label} exceeded output limit"))}
        if !child.wait().await.map_err(|_|format!("{label} failed"))?.success(){return Err(format!("{label} failed"))}
        Ok(bytes)
    };
    let result=tokio::select! {
        biased;
        _=cancelled(cancel)=>Err("Original audio extraction cancelled".into()),
        r=timeout(limit,work)=>r.unwrap_or_else(|_|Err(format!("{label} timed out")))
    };
    if result.is_err() {
        let _=child.start_kill();
        let _=timeout(Duration::from_secs(5),child.wait()).await;
    }
    result
}
fn number(v:&Value)->Option<f64>{v.as_f64().or_else(||v.as_str()?.parse().ok()).filter(|x|x.is_finite())}
fn probe_timing(j:&Value,expected:f64)->Result<bool,String>{
    let duration=crate::proxy::video_duration(j)?;
    if (duration-expected).abs()>0.05 {
        return Err("Original video duration changed; reimport before extracting audio".into())
    }
    let streams=j["streams"].as_array().ok_or("Missing video stream metadata")?;
    let Some(audio)=streams.iter().find(|s|s["codec_type"]=="audio") else {return Ok(false)};
    // Input seek origin must be known. Reject pathological or unrepresentable
    // offsets rather than shift audio against the video's timeline.
    let origin=number(&j["format"]["start_time"]).ok_or("Unknown source timeline origin; cannot preserve audio sync")?;
    let begin=number(&audio["start_time"]).ok_or("Unknown embedded audio start; cannot preserve sync")?;
    let offset=begin-origin;
    if origin.abs()>86400. || begin.abs()>86400. || offset < -0.05 || offset>=expected {
        return Err("Embedded audio is outside the source video timeline; cannot preserve sync".into());
    }
    if let Some(d)=number(&audio["duration"]) {
        if d<=0. || d>MAX_SECONDS+1.{
            return Err("Embedded audio duration outside extraction limit".into())
        }
        // Source may legitimately have a longer audio tail than video. Trim
        // exactly at the imported video end (no visual footage beyond it).
    }
    Ok(true)
}
struct Scratch(PathBuf);
impl Scratch {
    fn create(root:&Path)->Result<Self,String>{
        let path=root.join(format!(".footage-audio-{}",Uuid::new_v4().simple()));
        let mut b=fs::DirBuilder::new();
        #[cfg(unix)] {use std::os::unix::fs::DirBuilderExt;b.mode(0o700);}
        b.create(&path).map_err(|_|"Could not create private original audio staging folder")?;
        Ok(Self(path))
    }
}
impl Drop for Scratch {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
// Verify a complete uncompressed WAV without reading the entire media into
// memory. Extra metadata chunks are allowed; length and sample count are exact.
fn verify_wav(path:&Path,samples:u64)->Result<(),String>{
    let meta=fs::symlink_metadata(path).map_err(|_|"Extracted original audio missing")?;
    if !meta.file_type().is_file() || meta.len()<44 || meta.len()>MAX_WAV {
        return Err("Invalid extracted audio size".into())
    }
    let mut f=File::open(path).map_err(|_|"Cannot validate extracted original audio")?;
    let mut head=[0u8;12];f.read_exact(&mut head).map_err(|_|"Incomplete WAV header")?;
    if &head[..4]!=b"RIFF" || &head[8..]!=b"WAVE" || u32::from_le_bytes(head[4..8].try_into().unwrap()) as u64+8!=meta.len(){
        return Err("Malformed extracted WAV".into())
    }
    let mut pos=12u64;let mut fmt=false;let mut data=false;let mut chunks=0;
    while pos<meta.len(){
        chunks+=1;if chunks>128{return Err("Excessive WAV chunks".into())}
        let mut h=[0u8;8];f.read_exact(&mut h).map_err(|_|"Incomplete WAV chunk")?;
        let n=u32::from_le_bytes(h[4..8].try_into().unwrap()) as u64;
        let start=pos+8;let end=start+n+(n&1);
        if end>meta.len(){return Err("Truncated extracted audio".into())}
        match &h[..4]{
            b"fmt "=>{
                let mut b=[0u8;16];
                if fmt||n<16{return Err("Invalid WAV format".into())}
                f.read_exact(&mut b).map_err(|_|"Incomplete WAV format")?;
                let word=|i:usize|u16::from_le_bytes(b[i..i+2].try_into().unwrap());
                let long=|i:usize|u32::from_le_bytes(b[i..i+4].try_into().unwrap());
                if word(0)!=1 || word(2)!=CHANNELS || long(4)!=RATE || long(8)!=RATE*CHANNELS as u32*2 || word(12)!=CHANNELS*2 || word(14)!=16 {
                    return Err("Extracted audio is not expected 48kHz stereo PCM".into())
                }
                fmt=true;
            },
            b"data"=>{
                if data||n!=samples*CHANNELS as u64*2{return Err("Extracted audio sample count differs from source timeline".into())}
                data=true;
            },
            _=>{}
        }
        f.seek(SeekFrom::Start(end)).map_err(|_|"Invalid WAV chunk offset")?;pos=end;
    }
    if !fmt||!data{return Err("Missing extracted WAV format or samples".into())}
    Ok(())
}

/// Returns None only when the valid input has no embedded audio stream.
/// Caller owns the newly published asset and must call cleanup if an atomic
/// project transaction is declined, cancelled, or fails. Source is untouched.
pub async fn extract(root:&Path,asset:&Asset,cancel:&AtomicBool)->Result<Option<Asset>,String>{
    check_cancel(cancel)?;
    let source=regular_media(root,asset)?;
    let mut probe=Command::new("ffprobe");
    probe.args(["-v","error","-protocol_whitelist","file,pipe","-format_whitelist",INPUT_FORMATS,
        "-probesize","8388608","-analyzeduration","5000000","-show_entries",
        "format=duration,start_time:stream=codec_type,duration,start_time,width,height:stream_disposition=attached_pic","-of","json"]).arg(&source);
    let bytes=run(probe,cancel,Duration::from_secs(15),MAX_PROBE,"Original audio probe").await?;
    let j:Value=serde_json::from_slice(&bytes).map_err(|_|"Invalid original video metadata")?;
    if !probe_timing(&j,asset.duration)?{return Ok(None)}
    let scratch=Scratch::create(root)?;
    let temp=scratch.0.join("audio.wav");
    // Sample rounding is <= one 48k frame. FFmpeg resamples against original
    // normalized timestamps, inserting silence for late packets and gaps;
    // apad fills a short tail, atrim clips anything after video ends.
    let samples=(asset.duration*RATE as f64).round() as u64;
    let af=format!("aresample={RATE}:async=1:first_pts=0,apad=whole_len={samples},atrim=end_sample={samples}");
    let mut ff=Command::new("ffmpeg");
    ff.args(["-v","error","-nostdin","-n","-xerror","-threads","1","-protocol_whitelist","file,pipe",
        "-format_whitelist",INPUT_FORMATS,"-copyts","-start_at_zero","-i"]).arg(&source)
        .args(["-map","0:a:0","-vn","-sn","-dn","-filter_threads","1","-af",&af,
        "-ac","2","-ar","48000","-c:a","pcm_s16le","-map_metadata","-1","-fs",&MAX_WAV.to_string(),"-f","wav"]).arg(&temp);
    run(ff,cancel,Duration::from_secs(90),1024,"Original audio extraction").await?;
    check_cancel(cancel)?;
    verify_wav(&temp,samples)?;
    let id=Uuid::new_v4().simple().to_string();
    let file=format!("{id}-original.wav");
    let dest=root.join("media").join(&file);
    // A hard link is an atomic publish without overwriting an existing import.
    // Private staging resides under the same workspace filesystem; Drop
    // removes staging on all exits while the final link survives success.
    fs::hard_link(&temp,&dest).map_err(|_|"Could not publish original audio asset")?;
    let a=Asset{id,name:"Original footage audio".into(),kind:"audio".into(),url:format!("/media/{file}"),
        duration:samples as f64/RATE as f64,source:None,voiceover:None,efhub_capture:None};
    if let Err(e)=check_cancel(cancel){cleanup(root,&a);return Err(e)}
    Ok(Some(a))
}
/// Only generated original-audio filenames may be removed. Call exclusively
/// on a staged result of extract() which did not enter the committed project.
pub fn cleanup(root:&Path,a:&Asset){
    if a.kind=="audio" && valid_id(&a.id) && a.url==format!("/media/{}-original.wav",a.id) {
        if let Ok(path)=crate::audio::local_media_path(root,a){let _=fs::remove_file(path);}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command as SyncCommand;
    fn fixture(root:&Path,with_audio:bool,offset:f64)->Asset {
        fs::create_dir_all(root.join("media")).unwrap();
        let id=Uuid::new_v4().simple().to_string();let filename=format!("{id}.mkv");
        let mut cmd=SyncCommand::new("ffmpeg");
        cmd.args(["-v","error","-nostdin","-y","-f","lavfi","-i","color=c=blue:s=128x96:r=30:d=3"]);
        if with_audio{
            cmd.args(["-itsoffset",&offset.to_string(),"-f","lavfi","-i","sine=frequency=700:sample_rate=48000:duration=1.2","-map","0:v:0","-map","1:a:0","-c:a","pcm_s16le"]);
        }else{cmd.args(["-map","0:v:0","-an"]);}
        assert!(cmd.args(["-c:v","mpeg4","-threads","1"]).arg(root.join("media").join(&filename)).status().unwrap().success());
        Asset{id,name:"synthetic test fixture".into(),kind:"video".into(),url:format!("/media/{filename}"),duration:3.,source:None,voiceover:None,efhub_capture:None}
    }
    fn read_samples(path:&Path)->Vec<i16>{
        let b=fs::read(path).unwrap();let mut pos=12;
        loop{
            let n=u32::from_le_bytes(b[pos+4..pos+8].try_into().unwrap()) as usize;
            if &b[pos..pos+4]==b"data"{return b[pos+8..pos+8+n].chunks_exact(2).map(|s|i16::from_le_bytes([s[0],s[1]])).collect()}
            pos+=8+n+(n&1);
        }
    }
    #[tokio::test]
    async fn extract_real_delayed_audio_exact_source_clock_and_cleanup(){
        let dir=Scratch::create(&std::env::temp_dir()).unwrap();
        let a=fixture(&dir.0,true,0.65);
        let before=fs::read(crate::audio::local_media_path(&dir.0,&a).unwrap()).unwrap();
        let cancel=AtomicBool::new(false);
        let out=extract(&dir.0,&a,&cancel).await.unwrap().unwrap();
        assert_eq!(out.duration,3.);assert_eq!(out.kind,"audio");
        let path=crate::audio::local_media_path(&dir.0,&out).unwrap();
        verify_wav(&path,144000).unwrap();
        let pcm=read_samples(&path);
        assert_eq!(pcm.len(),288000);
        // Audio should begin at 0.65 seconds and end at 1.85. No shifting
        // early or deleting the silent video lead/tail.
        let first=pcm.iter().position(|v|v.unsigned_abs()>100).unwrap() as f64/96000.;
        let last=pcm.iter().rposition(|v|v.unsigned_abs()>100).unwrap() as f64/96000.;
        assert!((first-0.65).abs()<0.015,"first={first}");
        assert!((last-1.85).abs()<0.015,"last={last}");
        assert_eq!(before,fs::read(crate::audio::local_media_path(&dir.0,&a).unwrap()).unwrap());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(),1,"scratch leaked");
        cleanup(&dir.0,&a);assert!(crate::audio::local_media_path(&dir.0,&a).unwrap().exists());
        cleanup(&dir.0,&out);assert!(!path.exists());
    }
    #[tokio::test]
    async fn no_audio_and_invalid_or_cancelled_never_publish(){
        let dir=Scratch::create(&std::env::temp_dir()).unwrap();
        let a=fixture(&dir.0,false,0.);
        let cancel=AtomicBool::new(false);
        assert!(extract(&dir.0,&a,&cancel).await.unwrap().is_none());
        let mut bad=a.clone();bad.url="/media/../../bad.mp4".into();
        assert!(extract(&dir.0,&bad,&cancel).await.is_err());
        let mut bad=a.clone();bad.duration=4.;
        assert!(extract(&dir.0,&bad,&cancel).await.is_err());
        let mut bad=a.clone();bad.duration=121.;
        assert!(extract(&dir.0,&bad,&cancel).await.is_err());
        cancel.store(true,Ordering::Release);
        assert!(extract(&dir.0,&a,&cancel).await.unwrap_err().contains("cancelled"));
        assert_eq!(fs::read_dir(dir.0.join("media")).unwrap().count(),1);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(),1);
    }
    #[tokio::test]
    async fn cancellation_reaps_running_decoder(){
        let cancel=AtomicBool::new(false);
        let mut command=Command::new("ffmpeg");
        // Real local synthetic stream running at playback rate, no files.
        command.args(["-v","error","-nostdin","-re","-f","lavfi","-i","sine=duration=10","-f","null","-"]);
        let now=std::time::Instant::now();
        let (r,_)=tokio::join!(run(command,&cancel,Duration::from_secs(20),1024,"Synthetic decoder"),async{
            sleep(Duration::from_millis(250)).await;cancel.store(true,Ordering::Release)
        });
        assert!(r.unwrap_err().contains("cancelled"));assert!(now.elapsed()<Duration::from_secs(3));
    }
    #[test]
    fn malformed_wav_rejected(){
        let dir=Scratch::create(&std::env::temp_dir()).unwrap();
        let f=dir.0.join("bad.wav");fs::write(&f,[0u8;100]).unwrap();
        assert!(verify_wav(&f,100).is_err())
    }
}
