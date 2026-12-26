//! Local, bounded reference-video style diagnostics. Outputs only aggregate
//! pacing, appearance and motion proxies. Never returns reference frames,
//! source paths, audio, exact cut/onset timestamps, lyrics or melodies.
use crate::model::Asset;
use serde::{Deserialize,Serialize};
use serde_json::Value;
use std::{path::{Path,PathBuf},process::Stdio,sync::atomic::{AtomicBool,Ordering},time::Duration};
use tokio::{io::AsyncReadExt,process::Command,time::{sleep,timeout}};

const SIDE:usize=48;
const PIXELS:usize=SIDE*SIDE;
const RGB:usize=PIXELS*3;
const MAX_SAMPLES:usize=720;
const MAX_REFERENCE_SECONDS:f64=90.;
const MAX_ORIGINAL_SECONDS:f64=300.;
const MAX_BYTES:u64=200*1024*1024;
const AUDIO_RATE:usize=2000;
const FORMATS:&str="mov,mp4,m4a,3gp,3g2,mj2,matroska,webm";
const CANCELLED:&str="Reference-style analysis cancelled";

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Cadence{
    pub cut_candidates:u32,
    pub median_shot_seconds:f64,
    pub p25_shot_seconds:f64,
    pub p75_shot_seconds:f64,
    pub shots_per_minute:f64,
    /// Fractions of estimated shot count in <0.5, 0.5–1.5, 1.5–3, >=3s.
    pub duration_fractions:[f64;4],
    /// Heuristic evidence strength, not calibrated accuracy or probability.
    pub confidence:f64,
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Look{
    /// Median sampled frame luma mean, normalized 0–1.
    pub brightness:f64,
    /// Median within-frame luma standard deviation, normalized 0–1.
    pub contrast:f64,
    /// Median frame mean HSV saturation, normalized 0–1.
    pub saturation:f64,
    /// Mean within-shot compensated whole-image translation proxy, not speed.
    pub global_motion:f64,
    pub motion_samples:u32,
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AudioStyle{
    /// Detected broad energy transients, not musical notes or meter.
    pub onset_events:u32,
    pub onsets_per_second:f64,
    /// Aggregate interval only; no sequence or timeline alignment retained.
    pub median_interval_seconds:Option<f64>,
    pub regularity:f64,
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ReferenceStyle{
    pub duration_seconds:f64,
    pub display_aspect:f64,
    pub landscape:bool,
    pub sampling_fps:f64,
    pub sample_count:usize,
    pub cadence:Cadence,
    pub look:Look,
    /// Optional bounded sample of the opening raw footage (not the reference).
    pub raw_look:Option<Look>,
    pub raw_look_sample_count:usize,
    pub raw_look_sampled_seconds:Option<f64>,
    pub audio:Option<AudioStyle>,
}
impl ReferenceStyle{
    /// Useful approximate pacing target only when enough cut evidence was
    /// found; callers should use their existing source planner otherwise.
    pub fn target_shot_seconds(&self)->Option<f64>{
        (self.cadence.cut_candidates>0&&self.cadence.confidence>=0.45)
            .then_some(self.cadence.median_shot_seconds.clamp(0.75,6.0))
    }
    /// Persist only finite, mutually consistent aggregate values. Also usable
    /// by the project's deserialization/validation boundary on reload.
    pub fn validate_profile(&self)->Result<(),String>{
        let in01=|v:f64|v.is_finite()&&(0.0..=1.0).contains(&v);
        let look_ok=|l:&Look,n:usize|in01(l.brightness)&&in01(l.contrast)&&in01(l.saturation)
            &&in01(l.global_motion)&&l.motion_samples as usize<=n;
        if !self.duration_seconds.is_finite()||!(2.0..=90.).contains(&self.duration_seconds)
            ||!self.display_aspect.is_finite()||!(0.01..=100.).contains(&self.display_aspect)
            ||self.landscape!=(self.display_aspect>1.)||!self.sampling_fps.is_finite()
            ||!(0.1..=8.).contains(&self.sampling_fps)||!(8..=MAX_SAMPLES).contains(&self.sample_count)
            ||(self.sample_count as f64-self.duration_seconds*self.sampling_fps).abs()>3.
            ||!look_ok(&self.look,self.sample_count){
            return Err("Invalid reference aggregate geometry or look".into());
        }
        let c=&self.cadence;
        let valid_shot=|v:f64|v.is_finite()&&v>0.&&v<=self.duration_seconds+1e-6;
        if c.cut_candidates as usize>=self.sample_count
            ||![c.p25_shot_seconds,c.median_shot_seconds,c.p75_shot_seconds].into_iter().all(valid_shot)
            ||c.p25_shot_seconds>c.median_shot_seconds||c.median_shot_seconds>c.p75_shot_seconds
            ||!c.shots_per_minute.is_finite()
            ||(c.shots_per_minute-60.*(c.cut_candidates as f64+1.)/self.duration_seconds).abs()>1e-5
            ||!c.duration_fractions.iter().copied().all(in01)
            ||(c.duration_fractions.iter().sum::<f64>()-1.).abs()>1e-6
            ||!in01(c.confidence)||c.confidence>0.85+1e-6||c.cut_candidates==0&&c.confidence!=0.{
            return Err("Invalid reference aggregate cadence".into());
        }
        match (&self.raw_look,self.raw_look_sampled_seconds){
            (None,None) if self.raw_look_sample_count==0=>{},
            (Some(l),Some(s)) if s.is_finite()&&(1.0..=60.).contains(&s)&&(8..=60).contains(&self.raw_look_sample_count)
                &&look_ok(l,self.raw_look_sample_count)=>{},
            _=>return Err("Invalid optional raw look diagnostic".into()),
        }
        if let Some(a)=&self.audio{
            if a.onset_events as f64>self.duration_seconds*50.+1.
                ||!a.onsets_per_second.is_finite()||(a.onsets_per_second-a.onset_events as f64/self.duration_seconds).abs()>1e-5
                ||!in01(a.regularity)||a.median_interval_seconds.is_some_and(|v|!v.is_finite()||v<0.17||v>self.duration_seconds)
                ||(a.onset_events>=2)!=a.median_interval_seconds.is_some(){
                return Err("Invalid reference energy-transient aggregate".into());
            }
        }
        Ok(())
    }
}

fn stopped(cancel:&AtomicBool)->Result<(),String>{
    if cancel.load(Ordering::Relaxed){Err(CANCELLED.into())}else{Ok(())}
}
async fn cancelled(cancel:&AtomicBool){while !cancel.load(Ordering::Relaxed){sleep(Duration::from_millis(80)).await;}}

fn original_path(root:&Path,a:&Asset,limit:f64)->Result<PathBuf,String>{
    if a.kind!="video"||!crate::proxy::valid_id(&a.id)||a.source.is_some()||a.voiceover.is_some()||a.efhub_capture.is_some()
        ||!a.duration.is_finite()||a.duration<=0.||a.duration>limit{
        return Err("Choose an original, locally imported video within the supported duration".into());
    }
    let name=a.url.strip_prefix("/media/").ok_or("Invalid original video route")?;
    let ext=name.strip_prefix(&format!("{}.",a.id)).ok_or("Invalid original video identity")?;
    if !["mp4","webm","mov","mkv"].contains(&ext){return Err("Unsupported original video format".into());}
    let media=root.join("media");
    if !std::fs::symlink_metadata(&media).is_ok_and(|m|m.file_type().is_dir()){return Err("Original media directory unavailable".into());}
    let path=media.join(name);
    let meta=std::fs::symlink_metadata(&path).map_err(|_|"Original local video unavailable")?;
    if !meta.file_type().is_file()||meta.len()==0||meta.len()>MAX_BYTES{
        return Err("Original local video must be a regular nonempty file up to 200 MiB".into());
    }
    let canonical=path.canonicalize().map_err(|_|"Original media unavailable")?;
    if canonical.parent()!=Some(media.canonicalize().map_err(|_|"Original media unavailable")?.as_path()){
        return Err("Original video leaves its private workspace".into());
    }
    Ok(canonical)
}
fn same_file(a:&std::fs::Metadata,b:&std::fs::Metadata)->bool{
    #[cfg(unix)]{use std::os::unix::fs::MetadataExt;return a.dev()==b.dev()&&a.ino()==b.ino();}
    #[cfg(not(unix))]{let _=(a,b);false}
}
fn unchanged(a:&std::fs::Metadata,b:&std::fs::Metadata)->bool{
    a.file_type().is_file()&&b.file_type().is_file()&&a.len()==b.len()&&a.modified().ok()==b.modified().ok()
        &&{#[cfg(unix)]{same_file(a,b)}#[cfg(not(unix))]{true}}
}
/// Public validation helper so the native generation entrypoint can reject
/// invalid or aliased assets before launching a worker.
pub fn validate_assets(root:&Path,reference:&Asset,raw:&Asset)->Result<(),String>{
    if reference.id==raw.id{return Err("Reference and raw footage must be distinct imported video assets".into());}
    if reference.duration<2.0{return Err("Reference video must be at least two seconds".into());}
    let r=original_path(root,reference,MAX_REFERENCE_SECONDS)?;
    let v=original_path(root,raw,MAX_ORIGINAL_SECONDS)?;
    let rm=std::fs::metadata(&r).map_err(|_|"Reference unavailable")?;
    let vm=std::fs::metadata(&v).map_err(|_|"Raw footage unavailable")?;
    if r==v||same_file(&rm,&vm){return Err("Reference and raw footage point to the same local file".into());}
    Ok(())
}
async fn bounded(cmd:&mut Command,cap:usize,deadline:Duration,cancel:&AtomicBool,label:&str)->Result<Vec<u8>,String>{
    stopped(cancel)?;
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let mut child=cmd.spawn().map_err(|_|format!("Could not start {label}; install FFmpeg/ffprobe"))?;
    let stdout=child.stdout.take().ok_or("Missing bounded reference analysis output")?;
    let work=async{
        let mut bytes=Vec::new();
        stdout.take((cap+1)as u64).read_to_end(&mut bytes).await.map_err(|_|format!("{label} read failed"))?;
        if bytes.len()>cap{return Err(format!("{label} exceeded its output limit"));}
        if !child.wait().await.map_err(|_|format!("{label} process failed"))?.success(){return Err(format!("{label} could not decode reference"));}
        Ok(bytes)
    };
    let result=tokio::select!{
        biased;
        _=cancelled(cancel)=>Err(CANCELLED.into()),
        r=timeout(deadline,work)=>r.unwrap_or_else(|_|Err(format!("{label} exceeded its time limit"))),
    };
    if result.is_err(){let _=child.start_kill();let _=timeout(Duration::from_secs(3),child.wait()).await;}
    result
}
async fn metadata(path:&Path,cancel:&AtomicBool)->Result<Value,String>{
    let mut c=Command::new("ffprobe");
    c.args(["-v","error","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,"-probesize","5000000","-analyzeduration","5000000",
        "-show_entries","format=duration,start_time:stream=codec_type,duration,start_time,width,height,sample_aspect_ratio,display_aspect_ratio:stream_disposition=attached_pic:stream_side_data=rotation",
        "-of","json"]).arg(path);
    let b=bounded(&mut c,32*1024,Duration::from_secs(5),cancel,"Reference metadata").await?;
    serde_json::from_slice(&b).map_err(|_|"Invalid reference metadata".into())
}
fn ratio(v:&Value)->Option<f64>{
    let (a,b)=v.as_str()?.split_once(':')?;
    let x=a.parse::<f64>().ok()?/b.parse::<f64>().ok()?;
    (x.is_finite()&&x>0.).then_some(x)
}
fn aspect(j:&Value)->Result<f64,String>{
    let v=j["streams"].as_array().and_then(|a|a.iter().find(|v|v["codec_type"]=="video"
        &&v["disposition"]["attached_pic"].as_u64().unwrap_or(0)==0&&v["width"].as_u64().unwrap_or(0)>0&&v["height"].as_u64().unwrap_or(0)>0))
        .ok_or("Reference has no decodable visual stream")?;
    let w=v["width"].as_u64().filter(|x|*x<=8192).ok_or("Reference dimensions exceed limit")?;
    let h=v["height"].as_u64().filter(|x|*x<=8192).ok_or("Reference dimensions exceed limit")?;
    if w*h>32_000_000{return Err("Reference exceeds 32-megapixel input limit".into());}
    let r=v["side_data_list"].as_array().and_then(|a|a.iter().find_map(|s|s["rotation"].as_i64())).unwrap_or(0);
    if r.rem_euclid(90)!=0{return Err("Reference rotation is not supported".into());}
    let mut a=ratio(&v["display_aspect_ratio"]).unwrap_or(w as f64/h as f64*ratio(&v["sample_aspect_ratio"]).unwrap_or(1.));
    if r.rem_euclid(180)==90{a=1./a;}
    if !(0.01..=100.).contains(&a){return Err("Invalid reference display aspect".into());}
    Ok(a)
}
fn ffmpeg(path:&Path)->Command{
    let mut c=Command::new("ffmpeg");
    c.args(["-v","error","-nostdin","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,"-i"]).arg(path);
    c
}
async fn pixels(path:&Path,duration:f64,rate:f64,max_samples:usize,deadline:Duration,cancel:&AtomicBool,label:&str)->Result<Vec<u8>,String>{
    let mut c=ffmpeg(path);
    c.args(["-map","0:V:0","-an","-sn","-dn","-filter_threads","1","-t",&format!("{duration:.6}"),
        "-vf",&format!("fps=fps={rate:.8}:start_time=0,scale={SIDE}:{SIDE}:flags=area,format=rgb24"),
        "-frames:v",&max_samples.to_string(),"-pix_fmt","rgb24","-threads:v","1","-f","rawvideo","pipe:1"]);
    let data=bounded(&mut c,max_samples*RGB,deadline,cancel,label).await?;
    let n=data.len()/RGB;
    if data.len()%RGB!=0||n<8||n+2<(duration*rate).floor()as usize{return Err(format!("{label} incomplete"));}
    Ok(data)
}
async fn audio_pcm(path:&Path,duration:f64,cancel:&AtomicBool)->Result<Vec<u8>,String>{
    let mut c=ffmpeg(path);
    c.args(["-map","0:a:0","-vn","-sn","-dn","-t",&format!("{duration:.6}"),"-ac","1",
        "-af","aresample=2000:async=1:first_pts=0","-ar",&AUDIO_RATE.to_string(),"-f","s16le","pipe:1"]);
    bounded(&mut c,((duration*AUDIO_RATE as f64).ceil()as usize+1024)*2,Duration::from_secs(15),cancel,"Reference energy samples").await
}

#[derive(Clone)]
struct FrameStats{hist:[[f64;16];3],gray:Vec<u8>,brightness:f64,contrast:f64,saturation:f64}
fn frame_stats(frame:&[u8])->FrameStats{
    let mut hist=[[0.;16];3];let mut gray=Vec::with_capacity(PIXELS);let mut lmean=0.;let mut lsq=0.;let mut sat=0.;
    for p in frame.chunks_exact(3){
        for k in 0..3{hist[k][p[k]as usize/16]+=1./PIXELS as f64;}
        let (r,g,b)=(p[0]as f64/255.,p[1]as f64/255.,p[2]as f64/255.);
        let l=0.2126*r+0.7152*g+0.0722*b;
        let hi=r.max(g).max(b);let lo=r.min(g).min(b);
        if hi>0.{sat+=(hi-lo)/hi;}
        lmean+=l;lsq+=l*l;gray.push((l*255.).round().clamp(0.,255.)as u8);
    }
    lmean/=PIXELS as f64;
    FrameStats{hist,gray,brightness:lmean.clamp(0.,1.),contrast:(lsq/PIXELS as f64-lmean*lmean).max(0.).sqrt().clamp(0.,1.),saturation:(sat/PIXELS as f64).clamp(0.,1.)}
}
#[derive(Clone,Copy,Default)]
struct Difference{hist:f64,pixel:f64,score:f64}
fn difference(a:&[u8],b:&[u8],sa:&FrameStats,sb:&FrameStats)->Difference{
    let hist=(0..3).map(|k|sa.hist[k].iter().zip(sb.hist[k]).map(|(x,y)|(x-y).abs()).sum::<f64>()*0.5).sum::<f64>()/3.;
    let pixel=a.iter().zip(b).map(|(x,y)|x.abs_diff(*y)as f64/255.).sum::<f64>()/RGB as f64;
    Difference{hist,pixel,score:(0.52*hist+0.48*pixel).clamp(0.,1.)}
}
fn quantile(values:&[f64],q:f64)->f64{
    if values.is_empty(){return 0.;}
    let mut v=values.to_vec();v.sort_by(f64::total_cmp);
    let i=(v.len()-1)as f64*q.clamp(0.,1.);let a=i.floor()as usize;let b=i.ceil()as usize;
    v[a]+(v[b]-v[a])*(i-a as f64)
}
fn cut_candidates(frames:&[&[u8]],stats:&[FrameStats],rate:f64)->Vec<(usize,f64)>{
    let n=frames.len();if n<4{return Vec::new();}
    let distance=|i:usize,j:usize|difference(frames[i],frames[j],&stats[i],&stats[j]);
    let evidence=(1..n).map(|i|distance(i-1,i)).collect::<Vec<_>>();
    let scores=evidence.iter().map(|d|d.score).collect::<Vec<_>>();
    let median=quantile(&scores,0.5);
    let mad=quantile(&scores.iter().map(|x|(x-median).abs()).collect::<Vec<_>>(),0.5);
    // Require a distinct discontinuity relative to normal movement. A hard
    // minimum prevents a low-motion sequence's tiny noise peaks from cuts.
    let threshold=(median+(5.*mad).max(0.075)).clamp(0.155,0.48);
    let flash_span=(rate*0.28).round().clamp(1.,3.)as usize;
    let refractory=(rate*0.25).round().max(2.)as usize;
    let mut suppress=vec![false;n];
    for i in 1..n-1{
        if evidence[i-1].score<threshold{continue;}
        // A short excursion and return to nearly the same prior image is
        // more consistent with a flash than a persistent scene boundary.
        for end in i+1..=(i+flash_span).min(n-1){
            if evidence[end-1].score>=threshold*0.8&&distance(i-1,end).score<=0.055{
                for s in &mut suppress[i..=end]{*s=true;}
                break;
            }
        }
    }
    let mut candidates:Vec<(usize,f64)>=Vec::new();
    for i in 1..n{
        let d=evidence[i-1];
        if suppress[i]||d.score<threshold||d.hist<0.12&&d.pixel<0.20{continue;}
        if i<2||i+1>=n{continue;}
        // Cross-window persistence rejects one-frame noises, while coherent
        // translated texture is discounted instead of being called a cut.
        let cross=[distance(i-2,i).score,distance(i-1,i+1).score,distance(i-2,i+1).score,d.score];
        if quantile(&cross,0.5)<threshold*0.73{continue;}
        if d.hist<0.22{
            if let Some(m)=crate::shot_quality::motion_metrics(&stats[i-1].gray,&stats[i].gray,SIDE){
                if m.global_shift>0.30&&m.residual<0.10{continue;}
            }
        }
        if let Some(last)=candidates.last_mut(){
            if i-last.0<refractory{
                if d.score>last.1{*last=(i,d.score);}
                continue;
            }
        }
        candidates.push((i,d.score));
    }
    candidates
}
fn cadence(cuts:&[(usize,f64)],duration:f64,rate:f64)->Cadence{
    // Temporary boundaries exist only to calculate an unordered distribution.
    // They are not persisted, returned, or replayed in the generated edit.
    let mut lengths=Vec::new();let mut last=0.;
    for &(index,_)in cuts{
        let t=((index as f64-0.5)/rate).clamp(last,duration);
        if t>last{lengths.push(t-last);last=t;}
    }
    if duration>last{lengths.push(duration-last);}
    let mut counts=[0u32;4];
    for &d in &lengths{let k=if d<0.5{0}else if d<1.5{1}else if d<3.{2}else{3};counts[k]+=1;}
    let bins=counts.map(|n|n as f64/lengths.len().max(1)as f64);
    let quality=if cuts.is_empty(){0.}else{
        let mean=cuts.iter().map(|c|c.1).sum::<f64>()/cuts.len()as f64;
        ((0.30+0.17*(cuts.len().min(4)-1)as f64)*(rate/8.).clamp(0.3,1.)
            *(0.72+0.28*(mean/0.45).clamp(0.,1.))).clamp(0.,0.85)
    };
    Cadence{cut_candidates:cuts.len()as u32,median_shot_seconds:quantile(&lengths,0.5),
        p25_shot_seconds:quantile(&lengths,0.25),p75_shot_seconds:quantile(&lengths,0.75),
        shots_per_minute:60.*lengths.len()as f64/duration.max(0.1),duration_fractions:bins,confidence:quality}
}
fn look(stats:&[FrameStats],cuts:&[(usize,f64)],cancel:&AtomicBool)->Result<Look,String>{
    let mut global=Vec::new();
    // Coarse within-shot translation only, excluding accepted boundaries.
    for i in (1..stats.len()).step_by(3){
        stopped(cancel)?;
        if cuts.iter().any(|c|c.0.abs_diff(i)<=1){continue;}
        if let Some(m)=crate::shot_quality::motion_metrics(&stats[i-1].gray,&stats[i].gray,SIDE){
            if m.abrupt<0.65{global.push(m.global_shift);}
        }
    }
    Ok(Look{brightness:quantile(&stats.iter().map(|s|s.brightness).collect::<Vec<_>>(),0.5),
        contrast:quantile(&stats.iter().map(|s|s.contrast).collect::<Vec<_>>(),0.5),
        saturation:quantile(&stats.iter().map(|s|s.saturation).collect::<Vec<_>>(),0.5),
        global_motion:(global.iter().sum::<f64>()/global.len().max(1)as f64).clamp(0.,1.),motion_samples:global.len()as u32})
}
fn audio_style(bytes:&[u8],duration:f64)->Option<AudioStyle>{
    if bytes.len()%2!=0||bytes.len()<AUDIO_RATE*2||duration<=0.{return None;}
    let samples=bytes.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]])as f64/32768.).collect::<Vec<_>>();
    let step=AUDIO_RATE/50;let window=step*2;
    let energy=(0..samples.len().saturating_sub(window)).step_by(step).map(|i|
        (samples[i..i+window].iter().map(|x|x*x).sum::<f64>()/window as f64).sqrt()).collect::<Vec<_>>();
    if energy.len()<10||quantile(&energy,0.95)<0.003{return None;}
    let flux=energy.windows(2).map(|w|((1.+20.*w[1]).ln()-(1.+20.*w[0]).ln()).max(0.)).collect::<Vec<_>>();
    let med=quantile(&flux,0.5);let mad=quantile(&flux.iter().map(|x|(x-med).abs()).collect::<Vec<_>>(),0.5);
    let threshold=(med+5.*mad).max(0.065);
    let refractory=9usize;let mut indices:Vec<usize>=Vec::new();
    for i in 1..flux.len().saturating_sub(1){
        if flux[i]>=threshold&&flux[i]>=flux[i-1]&&flux[i]>flux[i+1]{
            if let Some(last)=indices.last_mut(){
                if i-*last<refractory{if flux[i]>flux[*last]{*last=i;}continue;}
            }
            indices.push(i);
        }
    }
    let intervals=indices.windows(2).map(|w|(w[1]-w[0])as f64/50.).collect::<Vec<_>>();
    let median=(!intervals.is_empty()).then(||quantile(&intervals,0.5));
    let regularity=median.filter(|&v|v>0.).map_or(0.,|v|{
        let mad=quantile(&intervals.iter().map(|x|(x-v).abs()).collect::<Vec<_>>(),0.5);
        (1.-mad/v).clamp(0.,1.)
    });
    // Only unordered energy-transient rate and interval statistics escape.
    // No PCM, exact onset schedule, tonal/chord/melodic analysis or audio asset.
    Some(AudioStyle{onset_events:indices.len()as u32,onsets_per_second:indices.len()as f64/duration.max(0.1),
        median_interval_seconds:median,regularity})
}
fn analyze_pixels(data:&[u8],duration:f64,rate:f64,display_aspect:f64,audio:Option<AudioStyle>,cancel:&AtomicBool)->Result<ReferenceStyle,String>{
    stopped(cancel)?;
    let frames=data.chunks_exact(RGB).collect::<Vec<_>>();
    if frames.len()<8||frames.len()>MAX_SAMPLES||data.len()%RGB!=0{return Err("Invalid reference sample count".into());}
    let stats=frames.iter().map(|f|frame_stats(f)).collect::<Vec<_>>();
    let cuts=cut_candidates(&frames,&stats,rate);
    let cadence=cadence(&cuts,duration,rate);
    let look=look(&stats,&cuts,cancel)?;
    Ok(ReferenceStyle{duration_seconds:duration,display_aspect,landscape:display_aspect>1.,sampling_fps:rate,
        sample_count:frames.len(),cadence,look,raw_look:None,raw_look_sample_count:0,raw_look_sampled_seconds:None,audio})
}
/// Both IDs must be explicitly selected original local assets. Only reference
/// is decoded here; the separate raw source is validated for later editing.
pub async fn analyze(root:&Path,reference:&Asset,raw:&Asset,cancel:&AtomicBool)->Result<ReferenceStyle,String>{
    stopped(cancel)?;validate_assets(root,reference,raw)?;
    let r=original_path(root,reference,MAX_REFERENCE_SECONDS)?;
    let before=std::fs::metadata(&r).map_err(|_|"Reference unavailable")?;
    let info=metadata(&r,cancel).await?;
    let measured=crate::proxy::video_duration(&info)?;
    if !measured.is_finite()||measured<2.||measured>MAX_REFERENCE_SECONDS|| (measured-reference.duration).abs()>0.1{
        return Err("Reference video duration changed or is outside 2–90 seconds; reimport if needed".into());
    }
    let aspect=aspect(&info)?;
    let rate=(MAX_SAMPLES as f64/measured).min(8.);
    let data=pixels(&r,measured,rate,MAX_SAMPLES,Duration::from_secs(45),cancel,"Reference video samples").await?;
    let audio=if info["streams"].as_array().is_some_and(|s|s.iter().any(|v|v["codec_type"]=="audio")){
        match audio_pcm(&r,measured,cancel).await{
            Ok(bytes)=>audio_style(&bytes,measured),Err(e)if e==CANCELLED=>return Err(e),Err(_)=>None,
        }
    }else{None};
    stopped(cancel)?;
    let mut profile=analyze_pixels(&data,measured,rate,aspect,audio,cancel)?;
    // Reference bytes can be dropped before the optional independent raw
    // sample to keep memory bounded. Neither is retained in the profile.
    drop(data);
    let after=std::fs::symlink_metadata(&r).map_err(|_|"Reference changed during analysis")?;
    if !unchanged(&before,&after){return Err("Reference changed during analysis; reimport before using it".into());}
    match sample_raw_look(root,raw,cancel).await{
        Ok((look,count,span))=>{profile.raw_look=Some(look);profile.raw_look_sample_count=count;profile.raw_look_sampled_seconds=Some(span);}
        Err(e)if e==CANCELLED=>return Err(e),
        Err(_)=>{}, // Optional: no comparative grade when raw analysis is unavailable.
    }
    stopped(cancel)?;
    profile.validate_profile()?;
    Ok(profile)
}

/// Very sparse diagnostic of the opening raw footage, not a second source
/// planner. Up to 60 frames within the first 60 seconds and short deadline.
async fn sample_raw_look(root:&Path,raw:&Asset,cancel:&AtomicBool)->Result<(Look,usize,f64),String>{
    stopped(cancel)?;
    let path=original_path(root,raw,MAX_ORIGINAL_SECONDS)?;
    let before=std::fs::metadata(&path).map_err(|_|"Raw footage unavailable")?;
    let info=metadata(&path,cancel).await?;
    let measured=crate::proxy::video_duration(&info)?;
    aspect(&info)?; // preserve the same visual decode bounds
    if !measured.is_finite()||measured<1.||measured>MAX_ORIGINAL_SECONDS||(measured-raw.duration).abs()>0.1{
        return Err("Raw duration outside optional style diagnostic".into());
    }
    let span=measured.min(60.);
    let rate=(60./span).min((8./span).max(1.).min(4.));
    let bytes=pixels(&path,span,rate,60,Duration::from_secs(18),cancel,"Raw color samples").await?;
    let frames=bytes.chunks_exact(RGB).collect::<Vec<_>>();
    let stats=frames.iter().map(|f|frame_stats(f)).collect::<Vec<_>>();
    let cuts=cut_candidates(&frames,&stats,rate);
    let raw_look=look(&stats,&cuts,cancel)?;
    let after=std::fs::symlink_metadata(&path).map_err(|_|"Raw footage changed during optional diagnostic")?;
    if !unchanged(&before,&after){return Err("Raw footage changed during optional diagnostic".into());}
    Ok((raw_look,frames.len(),span))
}

#[cfg(test)]
mod tests{
    use super::*;
    fn solid(rgb:[u8;3])->Vec<u8>{let mut v=Vec::with_capacity(RGB);for _ in 0..PIXELS{v.extend_from_slice(&rgb);}v}
    #[test]
    fn persistent_color_cuts_and_short_flash_are_distinguished(){
        let mut frames=Vec::new();
        for i in 0..24{
            let color=if i==3{[255,255,255]}else if i<8{[255,0,0]}else if i<16{[0,255,0]}else{[0,0,255]};
            frames.extend(solid(color));
        }
        let cancel=AtomicBool::new(false);
        let profile=analyze_pixels(&frames,3.,8.,16./9.,None,&cancel).unwrap();
        assert_eq!(profile.cadence.cut_candidates,2);
        assert!((profile.cadence.median_shot_seconds-1.).abs()<0.15);
        assert!((profile.cadence.duration_fractions.iter().sum::<f64>()-1.).abs()<1e-8);
        assert!(profile.cadence.confidence>=0.45);
        assert!(profile.look.saturation>0.95);
        assert!(profile.look.contrast<0.01);
        assert!(profile.target_shot_seconds().is_some());
        profile.validate_profile().unwrap();
        let mut invalid=profile.clone();invalid.cadence.duration_fractions=[0.;4];
        assert!(invalid.validate_profile().is_err());
        let encoded=serde_json::to_string(&profile).unwrap();
        assert!(!encoded.contains("timestamps")&&!encoded.contains("boundaries")&&!encoded.contains("pixels"));
    }
    #[test]
    fn coherent_pan_does_not_become_a_series_of_cuts(){
        let texture=(0..PIXELS).map(|x|((x as u32).wrapping_mul(1664525).rotate_left(11)>>24)as u8).collect::<Vec<_>>();
        let mut frames=Vec::new();
        for frame in 0..32{
            for y in 0..SIDE{for x in 0..SIDE{
                let v=texture[y*SIDE+(x+frame*2)%SIDE];frames.extend_from_slice(&[v,v,v]);
            }}
        }
        let p=analyze_pixels(&frames,4.,8.,1.,None,&AtomicBool::new(false)).unwrap();
        assert_eq!(p.cadence.cut_candidates,0);
        assert_eq!(p.cadence.confidence,0.);
        assert!(p.target_shot_seconds().is_none());
        assert!(p.look.motion_samples>0);
    }
    #[test]
    fn energy_transient_summary_has_no_exact_timeline_or_melody(){
        let duration=3.;let mut bytes=Vec::new();
        for i in 0..(AUDIO_RATE*3){
            let t=i as f64/AUDIO_RATE as f64;
            let amp=if (t+0.25)%0.5<0.045{if i%2==0{12000_i16}else{-12000_i16}}else{0};
            bytes.extend_from_slice(&amp.to_le_bytes());
        }
        let a=audio_style(&bytes,duration).unwrap();
        assert!((4..=7).contains(&a.onset_events),"{a:?}");
        assert!((a.median_interval_seconds.unwrap()-0.5).abs()<0.08,"{a:?}");
        assert!(a.regularity>0.7);
        assert!(audio_style(&vec![0;AUDIO_RATE*6],3.).is_none());
        let serialized=serde_json::to_string(&a).unwrap();assert!(!serialized.contains("onset_times")&&!serialized.contains("pcm"));
    }
    fn asset(id:&str,duration:f64)->Asset{
        Asset{id:id.into(),name:"Original synthetic fixture".into(),kind:"video".into(),
            url:format!("/media/{id}.mp4"),duration,source:None,voiceover:None,efhub_capture:None}
    }
    #[tokio::test]
    async fn real_ffmpeg_reference_and_distinct_raw_remain_unchanged(){
        let root=std::env::temp_dir().join(format!("eg-style-{}",uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(root.join("media")).unwrap();
        let reference=asset(&"a".repeat(32),6.);let raw=asset(&"b".repeat(32),4.);
        let rp=root.join("media").join(format!("{}.mp4",reference.id));
        let vp=root.join("media").join(format!("{}.mp4",raw.id));
        let proc=std::process::Command::new("ffmpeg").args(["-v","error","-y",
            "-f","lavfi","-i","color=c=red:s=160x90:r=24:d=2",
            "-f","lavfi","-i","color=c=green:s=160x90:r=24:d=2",
            "-f","lavfi","-i","color=c=blue:s=160x90:r=24:d=2",
            "-f","lavfi","-i","aevalsrc=if(lt(mod(t\\,0.5)\\,0.04)\\,0.4*sin(2*PI*120*t)\\,0):s=8000:d=6",
            "-filter_complex_threads","1","-filter_complex","[0:v][1:v][2:v]concat=n=3:v=1:a=0[v]",
            "-map","[v]","-map","3:a","-c:v","libx264","-pix_fmt","yuv420p","-c:a","aac","-threads","1"]).arg(&rp).status().unwrap();
        assert!(proc.success(),"synthetic reference FFmpeg failed");
        let proc=std::process::Command::new("ffmpeg").args(["-v","error","-y","-f","lavfi","-i","color=c=gray:s=90x160:r=24:d=4",
            "-c:v","libx264","-pix_fmt","yuv420p","-threads","1"]).arg(&vp).status().unwrap();
        assert!(proc.success());
        let ref_before=std::fs::read(&rp).unwrap();let raw_before=std::fs::read(&vp).unwrap();
        assert!(validate_assets(&root,&reference,&reference).is_err());
        let p=analyze(&root,&reference,&raw,&AtomicBool::new(false)).await.unwrap();
        assert!(p.landscape&&(p.display_aspect-16./9.).abs()<0.01);
        assert_eq!(p.sample_count,48);
        assert_eq!(p.cadence.cut_candidates,2,"{p:?}");
        assert!((p.cadence.median_shot_seconds-2.).abs()<0.2);
        assert!(p.raw_look.as_ref().is_some_and(|l|l.saturation<0.05));
        assert_eq!(p.raw_look_sampled_seconds,Some(4.));
        assert!(p.audio.as_ref().is_some_and(|a|a.onset_events>=6),"{p:?}");
        assert_eq!(std::fs::read(&rp).unwrap(),ref_before);
        assert_eq!(std::fs::read(&vp).unwrap(),raw_before);
        assert_eq!(analyze(&root,&reference,&raw,&AtomicBool::new(true)).await.unwrap_err(),CANCELLED);
        #[cfg(unix)]{
            let alias=asset(&"c".repeat(32),6.);
            std::fs::hard_link(&rp,root.join("media").join(format!("{}.mp4",alias.id))).unwrap();
            assert!(validate_assets(&root,&reference,&alias).is_err());
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
