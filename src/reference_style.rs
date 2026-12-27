//! Local, bounded reference-video style diagnostics. Outputs only aggregate
//! pacing, appearance and motion proxies. Never returns reference frames,
//! source paths, audio, exact cut/onset timestamps, lyrics or melodies.
use crate::model::Asset;
use serde::{Deserialize,Serialize};
use serde_json::Value;
use std::{path::{Path,PathBuf},process::Stdio,sync::atomic::{AtomicBool,Ordering},time::{Duration,Instant}};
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
    /// Estimated interior scene boundaries; repeated samples of a confidently
    /// detected gradual transition are grouped before this count.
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
/// Conservative aggregate visual transition hypotheses. Individual candidate
/// positions, source frames, exact timing or ordering never leave analysis.
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TransitionCharacter{
    pub abrupt_candidates:u32,
    pub fade_dip_candidates:u32,
    pub dissolve_candidates:u32,
    /// Unordered fraction of detected abrupt / fade-dip / dissolve candidates.
    pub fractions:[f64;3],
    /// Heuristic evidence strength, not a calibrated classifier probability.
    pub confidence:f64,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum TransitionPreference{Abrupt,Gradual}
impl TransitionCharacter{
    /// Only expose a broad actionable preference when repeated evidence
    /// dominates. Missing/ambiguous measurements must retain the prior
    /// source-led transition policy.
    pub fn preference(&self)->Option<TransitionPreference>{
        if self.confidence<0.45{return None;}
        if self.fractions[0]>=0.72{Some(TransitionPreference::Abrupt)}
        else if self.fractions[1]+self.fractions[2]>=0.72{Some(TransitionPreference::Gradual)}
        else{None}
    }
    fn valid(&self,n:usize)->bool{
        let Some(total)=self.abrupt_candidates.checked_add(self.fade_dip_candidates).and_then(|x|x.checked_add(self.dissolve_candidates))else{return false};
        if total==0||total as usize>=n||!self.confidence.is_finite()||self.confidence<=0.
            ||self.confidence>(0.30+0.17*(total.min(4)-1) as f64).min(0.85)+1e-6{return false;}
        let counts=[self.abrupt_candidates,self.fade_dip_candidates,self.dissolve_candidates];
        self.fractions.iter().zip(counts).all(|(&v,c)|v.is_finite()&&(0.0..=1.0).contains(&v)&&(v-c as f64/total as f64).abs()<1e-6)
    }
}
/// Aggregate association only; neither the cut nor onset sequence persists.
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RhythmCoupling{
    pub cut_count:u32,
    pub matched_cuts:u32,
    pub chance_fraction:f64,
    pub confidence:f64,
}
const COUPLING_TOLERANCE:f64=0.085;
impl RhythmCoupling{
    fn valid(&self,p:&ReferenceStyle)->bool{
        let Some(audio)=p.audio.as_ref()else{return false};
        let Some(transitions)=p.transitions.as_ref()else{return false};
        self.cut_count>=4&&self.cut_count==p.cadence.cut_candidates&&self.cut_count==transitions.abrupt_candidates
            &&transitions.fade_dip_candidates==0&&transitions.dissolve_candidates==0&&transitions.confidence>=0.45
            &&audio.onset_events>=6&&audio.regularity>=0.55&&p.sampling_fps>=6.
            &&self.matched_cuts<=self.cut_count
            &&self.chance_fraction.is_finite()&&(0. ..=1.).contains(&self.chance_fraction)
            &&self.confidence.is_finite()&&(0.35..=0.85).contains(&self.confidence)
            &&(self.matched_cuts as f64/self.cut_count as f64)>=0.75
            &&self.matched_cuts as f64/self.cut_count as f64-self.chance_fraction>=0.35
            &&(self.confidence-(self.matched_cuts as f64/self.cut_count as f64-self.chance_fraction).min(0.85)).abs()<1e-6
    }
}
/// Same-lag coherent translation proxy: all pairs use 48px samples at
/// 8fps. A reliable still is zero; untrackable motion is not mistaken for
/// a still. No physical velocity, camera direction or path is retained.
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MotionAggregate{
    pub median:f64,pub p75:f64,pub usable_pairs:u32,pub total_pairs:u32,
}
const MOTION_RATE:f64=8.;
const MAX_MOTION_SHOTS:usize=24;
const MAX_RAW_MOTION_FRAMES:usize=192;
impl MotionAggregate{
    fn valid(&self,max:usize)->bool{
        self.total_pairs>=4&&self.total_pairs as usize<=max&&self.usable_pairs>=4
            &&self.usable_pairs<=self.total_pairs&&self.usable_pairs as f64/self.total_pairs as f64>=0.60
            &&self.median.is_finite()&&self.p75.is_finite()&&(0. ..=1.).contains(&self.median)
            &&(self.median..=1.).contains(&self.p75)
    }
    pub fn mobile(&self)->bool{self.valid(MAX_SAMPLES)&&self.median>=0.14&&self.p75>=0.22}
}
/// Robust broad color evidence from non-transition reference samples.
/// Aggregate statistics only, never source pixels, hues or timestamps.
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MutedLookEvidence{
    pub brightness:f64,pub contrast:f64,pub saturation:f64,pub saturation_p75:f64,
    pub usable_frames:u32,pub total_frames:u32,
}
impl MutedLookEvidence{
    fn valid(&self,n:usize)->bool{
        let bounded=|x:f64|x.is_finite()&&(0.0..=1.0).contains(&x);
        self.total_frames as usize==n&&self.usable_frames>=12&&self.usable_frames<=self.total_frames
            &&self.usable_frames as f64/self.total_frames.max(1)as f64>=0.50
            &&[self.brightness,self.contrast,self.saturation,self.saturation_p75].into_iter().all(bounded)
            &&self.saturation_p75>=self.saturation
    }
    pub fn strong(&self)->bool{self.valid(self.total_frames as usize)&&self.saturation<=0.10&&self.saturation_p75<=0.16}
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
    /// Optional visual-character diagnostic; old reference profiles omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transitions:Option<TransitionCharacter>,
    pub look:Look,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub muted_look:Option<MutedLookEvidence>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub motion:Option<MotionAggregate>,
    /// Optional bounded sample of the opening raw footage (not the reference).
    pub raw_look:Option<Look>,
    pub raw_look_sample_count:usize,
    pub raw_look_sampled_seconds:Option<f64>,
    pub audio:Option<AudioStyle>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub rhythm:Option<RhythmCoupling>,
}
impl ReferenceStyle{
    pub fn rhythm_strength(&self)->Option<f64>{self.rhythm.as_ref().filter(|r|r.valid(self)).map(|r|r.confidence)}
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
        if self.muted_look.as_ref().is_some_and(|m|!m.valid(self.sample_count)){return Err("Invalid reference muted-look aggregate".into());}
        if self.motion.as_ref().is_some_and(|m|!m.valid(self.sample_count)|| (self.sampling_fps-MOTION_RATE).abs()>1e-6){return Err("Invalid same-lag reference motion aggregate".into());}
        if self.transitions.as_ref().is_some_and(|t|!t.valid(self.sample_count)){
            return Err("Invalid reference transition-character aggregate".into());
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
        if self.rhythm.as_ref().is_some_and(|r|!r.valid(self)){return Err("Invalid reference rhythm aggregate".into());}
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
// Compact RGB block means tolerate local moving detail during a dissolve.
// These temporary descriptors are never serialized or attached to media.
const COARSE_SIDE:usize=8;
const COARSE_VALUES:usize=COARSE_SIDE*COARSE_SIDE*3;
type Coarse=[f64;COARSE_VALUES];
fn coarse_rgb(frame:&[u8])->Coarse{
    let mut out=[0.;COARSE_VALUES];let step=SIDE/COARSE_SIDE;
    let scale=1./((step*step) as f64*255.);
    for y in 0..SIDE{for x in 0..SIDE{
        let from=(y*SIDE+x)*3;let to=((y/step)*COARSE_SIDE+x/step)*3;
        for k in 0..3{out[to+k]+=frame[from+k] as f64*scale;}
    }}
    out
}
fn coarse_distance(a:&Coarse,b:&Coarse)->f64{
    (a.iter().zip(b).map(|(x,y)|(x-y).powi(2)).sum::<f64>()/COARSE_VALUES as f64).sqrt()
}
fn hist_distance(a:&FrameStats,b:&FrameStats)->f64{
    (0..3).map(|k|a.hist[k].iter().zip(b.hist[k]).map(|(x,y)|(x-y).abs()).sum::<f64>()*0.5).sum::<f64>()/3.
}
/// Reject single-scene exposure/color changes: endpoint spatial structure
/// should change after fitting a per-channel affine intensity transform.
fn structural_change(a:&Coarse,b:&Coarse)->f64{
    let count=(COARSE_SIDE*COARSE_SIDE) as f64;
    let mut residual=0.;
    for k in 0..3{
        let ma=a.iter().skip(k).step_by(3).sum::<f64>()/count;
        let mb=b.iter().skip(k).step_by(3).sum::<f64>()/count;
        let mut va=0.;let mut vb=0.;let mut cov=0.;
        for i in (k..COARSE_VALUES).step_by(3){
            let x=a[i]-ma;let y=b[i]-mb;va+=x*x;vb+=y*y;cov+=x*y;
        }
        let fitted=if va>1e-7{cov*cov/va}else{0.};
        residual+=(vb-fitted).max(0.)/count;
    }
    (residual/3.).sqrt()
}
/// Only near-neutral black/white, not a dark saturated blue scene.
fn neutral(c:&Coarse,stats:&FrameStats)->i8{
    if stats.contrast>=0.07{return 0;}
    let n=(COARSE_SIDE*COARSE_SIDE) as f64;
    let channels:[f64;3]=core::array::from_fn(|k|c.iter().skip(k).step_by(3).sum::<f64>()/n);
    if channels.iter().all(|v|*v<0.10){-1}
    else if channels.iter().all(|v|*v>0.90){1}else{0}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum GradualKind{FadeDip,Dissolve}
#[derive(Clone,Copy,Debug)]
struct GradualCandidate{
    lo:usize,hi:usize,quality:f64,kind:GradualKind,
    // Temporary sampled boundary estimate only. Opening/closing fades have
    // no interior scene boundary; this field is never serialized.
    boundary:Option<usize>,
    corroborated:bool,
}
fn overlaps_candidate(a:GradualCandidate,b:GradualCandidate)->bool{
    !(a.hi.saturating_add(1)<b.lo||b.hi.saturating_add(1)<a.lo)
}
fn contains_boundary(a:GradualCandidate,index:usize)->bool{
    index.saturating_add(1)>=a.lo&&index<=a.hi.saturating_add(1)
}
/// A brightness ramp from a content frame toward a neutral endpoint. At
/// least two sampled intermediate values are needed on a gradual side;
/// a one-frame excursion is insufficient. Small motion noise is tolerated.
fn ramp(stats:&[FrameStats],start:usize,end:usize,polarity:i8)->Option<usize>{
    let value=|i:usize|if polarity>0{1.-stats[i].brightness}else{stats[i].brightness};
    let first=value(start);let last=value(end);let delta=first-last;
    if delta<0.14||start==end{return None;}
    let mut previous=0.;let mut middle=0usize;let mut min_mid=1.0_f64;let mut max_mid=0.0_f64;
    let steps=start.abs_diff(end);
    for k in 1..=steps{
        let i=if start<end{start+k}else{start-k};
        let q=(first-value(i))/delta;
        if q<previous-0.13||!(-0.12..=1.12).contains(&q){return None;}
        if q>0.12&&q<0.88{middle+=1;min_mid=min_mid.min(q);max_mid=max_mid.max(q);}
        previous=q;
    }
    Some(if middle>=2&&max_mid-min_mid<0.18{0}else{middle})
}
fn neutral_runs(polarity:&[i8])->Vec<(usize,usize,i8)>{
    let mut runs=Vec::new();let mut i=0;
    while i<polarity.len(){
        let p=polarity[i];if p==0{i+=1;continue;}
        let lo=i;while i+1<polarity.len()&&polarity[i+1]==p{i+=1;}
        runs.push((lo,i,p));i+=1;
    }
    runs
}
fn fade_candidates(coarse:&[Coarse],stats:&[FrameStats],polarity:&[i8],rate:f64)->Vec<GradualCandidate>{
    let n=stats.len();let reach=(rate*1.0).round().clamp(3.,8.) as usize;
    let max_neutral=(rate*0.75).round().clamp(2.,6.) as usize;
    let mut out=Vec::new();
    for (lo,hi,p) in neutral_runs(polarity){
        let mut best:Option<GradualCandidate>=None;
        // Opening/closing fades: an actual multistep ramp from/to neutral,
        // never a single dark/bright frame or a long unchanging blank clip.
        if lo==0||hi+1==n{
            let edge=if lo==0{hi}else{lo};
            let range=if lo==0{hi+1..(hi+1+reach).min(n)}else{lo.saturating_sub(reach)..lo};
            for content in range{
                if polarity[content]!=0{continue;}
                let Some(middle)=ramp(stats,content,edge,p)else{continue};
                if middle<2{continue;}
                let q=0.65+0.25*(middle as f64/4.).min(1.);
                let c=GradualCandidate{lo:content.min(edge),hi:content.max(edge),quality:q,kind:GradualKind::FadeDip,boundary:None,corroborated:false};
                if best.is_none_or(|b|q>b.quality){best=Some(c);}
            }
        }else if hi-lo+1<=max_neutral{
            // Interior dip must have visibly different persistent content on
            // both sides; a same-scene flash/exposure dip is ambiguous.
            for s in lo.saturating_sub(reach)..lo{
                if polarity[s]!=0{continue;}
                let Some(left)=ramp(stats,s,lo,p)else{continue};
                for e in hi+1..(hi+1+reach).min(n){
                    if polarity[e]!=0{continue;}
                    let Some(right)=ramp(stats,e,hi,p)else{continue};
                    if left.max(right)<2{continue;}
                    let d=coarse_distance(&coarse[s],&coarse[e]);let h=hist_distance(&stats[s],&stats[e]);
                    if d<0.18||h<0.18{continue;}
                    let q=(d/0.35).min(1.)*(h/0.3).min(1.)*((left+right) as f64/4.).min(1.);
                    if q<0.50{continue;}
                    let c=GradualCandidate{lo:s,hi:e,quality:q,kind:GradualKind::FadeDip,boundary:Some((lo+hi+1)/2),corroborated:false};
                    if best.is_none_or(|b|q>b.quality||q==b.quality&&e-s<b.hi-b.lo){best=Some(c);}
                }
            }
        }
        if let Some(c)=best{out.push(c);}
    }
    out
}
/// Blend evidence must contain actual intermediate frames close to a
/// smooth mixture of distinct endpoint structure. A single-step cut,
/// global exposure ramp, neutral dip, or weak/ambiguous blend is rejected.
fn blend_quality(coarse:&[Coarse],stats:&[FrameStats],polarity:&[i8],s:usize,e:usize)->Option<(f64,usize)>{
    if polarity[s..=e].iter().any(|&p|p!=0){return None;}
    let a=&coarse[s];let b=&coarse[e];
    let d=coarse_distance(a,b);let h=hist_distance(&stats[s],&stats[e]);
    // Strong endpoint histogram separation conservatively rejects most pans
    // and similar-looking moving scenes; such ambiguous dissolves abstain.
    if d<0.18||h<0.26
        ||coarse_distance(&coarse[s-1],a)>0.075_f64.max(0.45*d)
        ||coarse_distance(b,&coarse[e+1])>0.075_f64.max(0.45*d)
        ||structural_change(a,b)<0.055_f64.max(0.15*d){return None;}
    let delta:Coarse=core::array::from_fn(|i|b[i]-a[i]);
    let norm=delta.iter().map(|v|v*v).sum::<f64>();
    if norm<1e-9{return None;}
    let mut previous=0.;let mut middle=0usize;let mut min_mid=1.;let mut max_mid=0.;let mut residual=0.;let mut boundary=e;
    for (k,frame) in coarse[s+1..e].iter().enumerate(){
        let t=(0..COARSE_VALUES).map(|i|(frame[i]-a[i])*delta[i]).sum::<f64>()/norm;
        if !(-0.08..=1.08).contains(&t)||t<previous-0.08||t-previous>0.60{return None;}
        if t>=0.5&&boundary==e{boundary=s+k+1;}
        previous=t;
        if t>0.12&&t<0.88{middle+=1;min_mid=f64::min(min_mid,t);max_mid=f64::max(max_mid,t);}
        let error=((0..COARSE_VALUES).map(|i|(frame[i]-(a[i]+t*delta[i])).powi(2)).sum::<f64>()/norm).sqrt();
        if error>0.52{return None;}
        residual+=error;
    }
    let mean=residual/(e-s-1) as f64;
    if 1.-previous>0.60||middle<2||max_mid-min_mid<0.22||mean>0.36{return None;}
    Some(((1.-mean)*(d/0.35).min(1.)*(h/0.3).min(1.),boundary))
}
/// Check a few multi-sample translations, not every candidate/window pair.
/// A coherent pan can otherwise look like a coarse linear crossfade.
fn coherent_motion(stats:&[FrameStats],c:GradualCandidate)->bool{
    let span=c.hi-c.lo;let step=(span/3).max(2).min(4).min(span);
    let mut coherent=0;
    for start in [c.lo,c.lo+(span-step)/2,c.hi-step]{
        if let Some(m)=crate::shot_quality::motion_metrics(&stats[start].gray,&stats[start+step].gray,SIDE){
            if m.global_shift>0.32&&m.residual<0.12{coherent+=1;}
        }
    }
    coherent>=2
}
/// A second fit with shifted *both* endpoints can corroborate a marginal
/// accepted blend. It must independently meet all existing blend-quality
/// tests, lead to essentially the same crossing, and cover much of the
/// same envelope. Overlapping fits are corroboration, not independent
/// statistical samples or a reason to relax the primary quality gate.
fn corroborates(a:GradualCandidate,b:GradualCandidate)->bool{
    if a.kind!=GradualKind::Dissolve||b.kind!=GradualKind::Dissolve
        ||a.quality<0.60||b.quality<0.60||a.lo==b.lo||a.hi==b.hi{return false;}
    let (Some(x),Some(y))=(a.boundary,b.boundary)else{return false;};
    let overlap=a.hi.min(b.hi).saturating_sub(a.lo.max(b.lo));
    let shorter=(a.hi-a.lo).min(b.hi-b.lo);
    x.abs_diff(y)<=1&&a.lo.abs_diff(b.lo)<=2&&a.hi.abs_diff(b.hi)<=2
        &&overlap*4>=shorter*3
}
/// Temporary cadence correction. Only repeated, reliable aggregate visual
/// evidence and individually strong gradual hypotheses can alter the old
/// cut-detector result. Positions exist solely in this local computation;
/// the persisted profile still contains only unordered durations/counts.
struct TransitionAnalysis{
    character:Option<TransitionCharacter>,
    corrected:Option<(Vec<(usize,f64)>,f64)>,
    motion_excluded:Vec<(usize,usize)>,
}
fn correct_cadence(
    cuts:&[(usize,f64)],gradual:&[GradualCandidate],hard:&[usize],isolated:&[usize],
    character:&TransitionCharacter,rate:f64
)->Option<(Vec<(usize,f64)>,f64)>{
    if character.confidence<0.45{return None;}
    let radius=(rate*0.25).round().clamp(1.,2.) as usize;
    let mut boundaries=cuts.to_vec();let mut inserted=Vec::new();let mut changed=false;
    for &c in gradual{
        let usual=c.quality>=0.65;
        let inside=|i:usize|i>=c.lo&&i<=c.hi;
        // Marginal but corroborated blends may only consolidate *multiple
        // existing* nearby ambiguous firings, never add a new scene cut or
        // remove a separately supported isolated jump. No surrounding
        // radius removal on this narrower path.
        let duplicate_only=!usual&&c.kind==GradualKind::Dissolve&&c.quality>=0.60
            &&c.corroborated&&c.boundary.is_some()
            &&boundaries.iter().filter(|(i,_)|inside(*i)).count()>=2
            &&!isolated.iter().any(|&i|inside(i));
        if !usual&&!duplicate_only{continue;}
        let before=boundaries.len();
        // A gradual sequence often fires the abrupt detector at several
        // adjacent samples. Remove those inside the envelope and adjacent
        // weak firings. Preserve a separately supported abrupt cut outside
        // that envelope, even if close to the gradual boundary.
        boundaries.retain(|&(i,_)|{
            if duplicate_only{return !inside(i);}
            let nearby=i>=c.lo.saturating_sub(radius)&&i<=c.hi.saturating_add(radius);
            let independently_hard=hard.contains(&i)&&!contains_boundary(c,i);
            !nearby||independently_hard
        });
        let removed=before-boundaries.len();
        if removed>0{changed=true;}
        if let Some(index)=c.boundary{
            // A strong actual blend/dip may have no sharp sampled peak. In
            // that case require stronger individual evidence before adding
            // one estimate, never invent a boundary from target shot length.
            if removed>0||c.quality>=0.75{
                // Gradual evidence is not pixel jump magnitude. Give the
                // existing cadence confidence formula a conservative score
                // and cap its result by the aggregate transition evidence.
                inserted.push((index,0.45*(0.85+0.15*c.quality)));
                changed=true;
            }
        }
        // An edge fade has no interior cut, so only removal is permitted.
    }
    if !changed{return None;}
    boundaries.extend(inserted);
    boundaries.sort_by(|a,b|a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
    boundaries.dedup_by(|a,b|a.0==b.0);
    Some((boundaries,character.confidence))
}
fn transition_character(frames:&[&[u8]],stats:&[FrameStats],cuts:&[(usize,f64)],rate:f64,cancel:&AtomicBool)->Result<TransitionAnalysis,String>{
    // At least four samples/s; shorter than about 0.4 s gradual transitions
    // and visually weak/similar endpoint blends remain unknown.
    if rate<4.||frames.len()<8{return Ok(TransitionAnalysis{character:None,corrected:None,motion_excluded:vec![]});}
    let coarse=frames.iter().map(|f|coarse_rgb(f)).collect::<Vec<_>>();
    let polarity=coarse.iter().zip(stats).map(|(c,s)|neutral(c,s)).collect::<Vec<_>>();
    let mut selected=fade_candidates(&coarse,stats,&polarity,rate);
    selected.sort_by(|a,b|b.quality.total_cmp(&a.quality).then(a.lo.cmp(&b.lo)));
    let mut unique:Vec<GradualCandidate>=Vec::new();
    for c in selected{if !unique.iter().any(|&b|overlaps_candidate(c,b)){unique.push(c);}}
    let mut blends=Vec::new();
    let max_span=(rate*1.25).round().clamp(4.,10.) as usize;
    let min_span=(rate*0.375).ceil().clamp(3.,4.) as usize;
    for s in 1..frames.len().saturating_sub(min_span+1){
        stopped(cancel)?;
        for e in s+min_span..=(s+max_span).min(frames.len()-2){
            let c=GradualCandidate{lo:s,hi:e,quality:0.,kind:GradualKind::Dissolve,boundary:None,corroborated:false};
            if unique.iter().any(|&b|overlaps_candidate(c,b)){continue;}
            if let Some((q,index))=blend_quality(&coarse,stats,&polarity,s,e){if q>=0.46{blends.push(GradualCandidate{quality:q,boundary:Some(index),..c});}}
        }
    }
    blends.sort_by(|a,b|b.quality.total_cmp(&a.quality).then(a.lo.cmp(&b.lo)));
    // Bound optional translation checks even on extremely repetitive inputs.
    let mut checks=0usize;let check_limit=frames.len().min(128);
    for &c in &blends{
        stopped(cancel)?;
        if unique.iter().any(|&b|overlaps_candidate(c,b)){continue;}
        if checks>=check_limit{break;}
        checks+=1;
        if !coherent_motion(stats,c){unique.push(c);}
    }
    // Keep the original classification and its score. Corroboration is
    // only a temporary condition for the duplicate-consolidation path;
    // it never changes the published transition fraction or confidence.
    for c in &mut unique{
        stopped(cancel)?;
        if c.quality>=0.65||c.quality<0.60||c.kind!=GradualKind::Dissolve
            ||cuts.iter().filter(|(i,_)|*i>=c.lo&&*i<=c.hi).count()<2{continue;}
        for &other in &blends{
            if !corroborates(*c,other){continue;}
            if checks>=check_limit{break;}
            checks+=1;
            if !coherent_motion(stats,other){c.corroborated=true;break;}
        }
    }
    let mut counts=[0u32;3];let mut evidence=Vec::new();
    for c in &unique{
        let index=if c.kind==GradualKind::FadeDip{1}else{2};counts[index]+=1;evidence.push(c.quality);
    }
    let runs=neutral_runs(&polarity);let mut hard=Vec::new();let mut isolated=Vec::new();
    for &(i,score) in cuts{
        stopped(cancel)?;
        if i<2||i+1>=frames.len(){continue;}
        // A brief neutral excursion with a return is ambiguous (flash or
        // very short insert), not sufficient evidence of hard-cut style.
        if runs.iter().any(|&(lo,hi,_)|hi-lo+1<=(rate*0.30).round().max(1.) as usize
            && (lo..=hi+1).contains(&i)){continue;}
        let before=difference(frames[i-2],frames[i-1],&stats[i-2],&stats[i-1]).score;
        let after=difference(frames[i],frames[i+1],&stats[i],&stats[i+1]).score;
        if score<0.155_f64.max(1.35*before.max(after)){continue;}
        isolated.push(i);
        if unique.iter().any(|&c|contains_boundary(c,i)){continue;}
        counts[0]+=1;hard.push(i);evidence.push((score/0.38).clamp(0.45,1.));
    }
    let total=counts.iter().sum::<u32>();
    if total==0{return Ok(TransitionAnalysis{character:None,corrected:None,motion_excluded:vec![]});}
    let quality=evidence.iter().sum::<f64>()/evidence.len() as f64;
    let confidence=((0.30+0.17*(total.min(4)-1) as f64)*(rate/8.).clamp(0.5,1.)*(0.90+0.10*quality)).clamp(0.,0.85);
    let character=TransitionCharacter{abrupt_candidates:counts[0],fade_dip_candidates:counts[1],dissolve_candidates:counts[2],
        fractions:counts.map(|n|n as f64/total as f64),confidence};
    let corrected=correct_cadence(cuts,&unique,&hard,&isolated,&character,rate);
    Ok(TransitionAnalysis{character:Some(character),corrected,motion_excluded:unique.iter().map(|c|(c.lo,c.hi)).collect()})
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
fn motion_aggregate(stats:&[FrameStats],excluded:&[(usize,f64)],cancel:&AtomicBool)->Result<Option<MotionAggregate>,String>{
    let mut accepted=Vec::new();let mut total=0u32;
    // Adjacent pairs have the identical lag on both reference and raw.
    // Exclude near known boundaries; the denominator measures failures
    // among remaining within-shot opportunities.
    for i in 1..stats.len(){
        stopped(cancel)?;
        if excluded.iter().any(|c|c.0.abs_diff(i)<=1){continue;}
        total+=1;
        let (a,b)=(&stats[i-1],&stats[i]);
        if a.contrast<0.05||b.contrast<0.05{continue;}
        let Some(e)=crate::shot_quality::translation_evidence(&a.gray,&b.gray,SIDE)else{continue};
        let m=e.metrics;
        if m.residual>0.055||m.abrupt>0.15||e.search_edge{continue;}
        // Exact/near static high-detail texture is reliable; if not static,
        // demand a trustworthy coherent fit rather than treating failed
        // matching as zero motion.
        if e.zero_error<=0.012 {accepted.push(0.);}
        else if e.confidence>=0.55&&m.global_shift>0.01{accepted.push(m.global_shift);}
    }
    let a=MotionAggregate{median:quantile(&accepted,0.5),p75:quantile(&accepted,0.75),
        usable_pairs:accepted.len()as u32,total_pairs:total};
    Ok(a.valid(stats.len()).then_some(a))
}
/// The 8fps reference is already sampled. Global motion from the older
/// Look structure remains a diagnostic only, never compared across rates.
fn reference_motion(stats:&[FrameStats],cuts:&[(usize,f64)],rate:f64,cancel:&AtomicBool)->Result<Option<MotionAggregate>,String>{
    if (rate-MOTION_RATE).abs()>1e-6{return Ok(None);}
    motion_aggregate(stats,cuts,cancel)
}
/// Relative missing motion, not a physical camera simulation. Strong
/// reference evidence and a reliable *local* stable raw shot are required.
pub fn contained_motion_amount(reference:Option<&MotionAggregate>,raw:Option<&MotionAggregate>,seconds:f64)->Option<f64>{
    let (r,q)=(reference?,raw?);
    if !r.mobile()||!q.valid(8)||q.p75>0.14|| !seconds.is_finite()||seconds<1.{return None;}
    let deficit=r.p75-q.p75;
    if deficit<0.08{return None;}
    Some((0.015+(deficit-0.08)*0.07).clamp(0.015,0.06).min(0.035*seconds))
}
/// Shared local energy detector. Times live only in this analysis/planning
/// stack and are never returned or serialized as reference evidence.
pub(crate) fn energy_transients(bytes:&[u8],duration:f64)->Option<(AudioStyle,Vec<f64>)>{
    if bytes.len()%2!=0||bytes.len()<AUDIO_RATE*2||!duration.is_finite()||!(1. ..=300.).contains(&duration)||bytes.len()>2*(AUDIO_RATE*300+1024){return None;}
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
    let transients=indices.iter().map(|i|(*i as f64+2.)/50.).filter(|t|*t<duration).collect::<Vec<_>>();
    // The cap and refractory period bound the returned vector. Clip tail
    // padding can be present, and must not create a synthetic onset.
    if transients.len()!=indices.len(){return None;}
    Some((AudioStyle{onset_events:indices.len()as u32,onsets_per_second:indices.len()as f64/duration.max(0.1),
        median_interval_seconds:median,regularity},transients))
}
#[cfg(test)]
fn audio_style(bytes:&[u8],duration:f64)->Option<AudioStyle>{energy_transients(bytes,duration).map(|(a,_)|a)}
pub(crate) fn full_audio_span(bytes:&[u8],duration:f64)->bool{
    bytes.len()%2==0&&(bytes.len() as f64/(2.*AUDIO_RATE as f64)-duration).abs()<=0.20
}
fn coupling(cuts:&[(usize,f64)],rate:f64,duration:f64,audio:&AudioStyle,onsets:&[f64])->Option<RhythmCoupling>{
    if cuts.len()<4||rate<6.||audio.onset_events<6||audio.regularity<0.55||onsets.len()!=audio.onset_events as usize{return None;}
    let period=audio.median_interval_seconds?;
    if !period.is_finite()||!(0.22..=2.).contains(&period){return None;}
    let cut_times=cuts.iter().map(|(i,_)|((*i as f64-0.5)/rate).clamp(0.,duration)).collect::<Vec<_>>();
    let matched=|offset:f64|cut_times.iter().filter(|&&cut|{
        onsets.iter().any(|&onset|{
            let shifted=(onset+offset).rem_euclid(duration);
            (cut-shifted).abs()<=COUPLING_TOLERANCE
        })
    }).count();
    let count=matched(0.);
    // Deterministic null phases across one measured broad interval, not
    // shuffled onsets, to prevent a merely dense train appearing coupled.
    let phase_null=(1..16).map(|i|matched(period*i as f64/16.)as f64/cuts.len()as f64).sum::<f64>()/15.;
    let coverage=(2.*COUPLING_TOLERANCE*onsets.len()as f64/duration).min(1.);
    let chance=phase_null.max(coverage);
    let fraction=count as f64/cuts.len()as f64;let excess=fraction-chance;
    if fraction<0.75||excess<0.35{return None;}
    Some(RhythmCoupling{cut_count:cuts.len()as u32,matched_cuts:count as u32,chance_fraction:chance,confidence:excess.min(0.85)})
}
fn usable_color_sample(stats:&[FrameStats],excluded:&[(usize,f64)],i:usize,margin:usize)->bool{
    (0.07..=0.94).contains(&stats[i].brightness)&&!excluded.iter().any(|(k,_)|i.abs_diff(*k)<=margin)
}
fn muted_look_evidence(stats:&[FrameStats],excluded:&[(usize,f64)],rate:f64)->Option<MutedLookEvidence>{
    muted_look_with_margin(stats,excluded,(rate*0.25).ceil().max(1.)as usize)
}
fn muted_look_with_margin(stats:&[FrameStats],excluded:&[(usize,f64)],margin:usize)->Option<MutedLookEvidence>{
    let usable=stats.iter().enumerate().filter(|(i,_)|usable_color_sample(stats,excluded,*i,margin)).map(|(_,f)|f).collect::<Vec<_>>();
    if usable.len()<12||usable.len()*2<stats.len(){return None;}
    let v=MutedLookEvidence{
        brightness:quantile(&usable.iter().map(|f|f.brightness).collect::<Vec<_>>(),0.5),
        contrast:quantile(&usable.iter().map(|f|f.contrast).collect::<Vec<_>>(),0.5),
        saturation:quantile(&usable.iter().map(|f|f.saturation).collect::<Vec<_>>(),0.5),
        saturation_p75:quantile(&usable.iter().map(|f|f.saturation).collect::<Vec<_>>(),0.75),
        usable_frames:usable.len()as u32,total_frames:stats.len()as u32,
    };
    v.valid(stats.len()).then_some(v)
}
/// Strongly corroborated all-abrupt fast cuts do not contain a gradual
/// transition envelope. If the normal exclusion leaves too few samples,
/// retain one sample's margin only for color, never motion or cut timing.
/// Every measured shot must contribute at least two valid interior color
/// samples and pass muted median/p75 checks; sub-sample inserts may still
/// escape detection and this is not a guarantee about all video frames.
fn fast_muted_look_fallback(stats:&[FrameStats],cuts:&[(usize,f64)],analysis:&TransitionAnalysis,cadence:&Cadence,duration:f64,rate:f64)->Option<MutedLookEvidence>{
    let t=analysis.character.as_ref()?;
    if rate<7.95||duration<5.||cadence.confidence<0.75||t.confidence<0.75||cuts.len()<6
        ||t.abrupt_candidates as usize!=cuts.len()||cadence.cut_candidates as usize!=cuts.len()
        ||t.fade_dip_candidates!=0||t.dissolve_candidates!=0||!analysis.motion_excluded.is_empty()||analysis.corrected.is_some()
        ||!(0.65..=1.30).contains(&cadence.median_shot_seconds)||cadence.p75_shot_seconds>1.50
        ||cadence.duration_fractions[0]+cadence.duration_fractions[1]<0.80{return None}
    let mean=duration/(cuts.len()+1)as f64;
    if (mean/cadence.median_shot_seconds-1.).abs()>0.25{return None}
    let mut lo=0usize;
    for hi in cuts.iter().map(|(i,_)|*i).chain(std::iter::once(stats.len())){
        if hi<=lo||hi>stats.len(){return None}
        let saturation=(lo..hi).filter(|&i|usable_color_sample(stats,cuts,i,1)).map(|i|stats[i].saturation).collect::<Vec<_>>();
        if saturation.len()<2||quantile(&saturation,0.5)>0.16||quantile(&saturation,0.75)>0.22{return None}
        lo=hi;
    }
    muted_look_with_margin(stats,cuts,1).filter(|m|m.strong())
}
fn analyze_pixels(data:&[u8],duration:f64,rate:f64,display_aspect:f64,audio:Option<(AudioStyle,Vec<f64>)>,cancel:&AtomicBool)->Result<ReferenceStyle,String>{
    stopped(cancel)?;
    let frames=data.chunks_exact(RGB).collect::<Vec<_>>();
    if frames.len()<8||frames.len()>MAX_SAMPLES||data.len()%RGB!=0{return Err("Invalid reference sample count".into());}
    let stats=frames.iter().map(|f|frame_stats(f)).collect::<Vec<_>>();
    let cuts=cut_candidates(&frames,&stats,rate);
    let analysis=transition_character(&frames,&stats,&cuts,rate,cancel)?;
    let mut cadence=if let Some((boundaries,cap))=analysis.corrected.as_ref(){
        let mut measured=cadence(boundaries,duration,rate);
        measured.confidence=measured.confidence.min(*cap);measured
    }else{cadence(&cuts,duration,rate)};
    // A fade-in/out-only reference estimates one uninterrupted scene;
    // don't assign confidence to a nonexistent interior boundary.
    if cadence.cut_candidates==0{cadence.confidence=0.;}
    let rhythm=audio.as_ref().and_then(|(a,onsets)|{
        let t=analysis.character.as_ref()?;
        // Only genuinely abrupt, unambiguous boundaries participate.
        if t.abrupt_candidates as usize!=cuts.len()||t.fade_dip_candidates!=0||t.dissolve_candidates!=0||t.confidence<0.45
            ||cadence.cut_candidates as usize!=cuts.len(){return None;}
        coupling(&cuts,rate,duration,a,onsets)
    });
    let mut excluded=cuts.clone();
    for &(lo,hi) in &analysis.motion_excluded{excluded.extend((lo..=hi).map(|i|(i,0.)));}
    if let Some((corrected,_))=&analysis.corrected{excluded.extend(corrected.iter().copied());}
    let motion=reference_motion(&stats,&excluded,rate,cancel)?;
    let muted_look=muted_look_evidence(&stats,&excluded,rate).or_else(||fast_muted_look_fallback(&stats,&cuts,&analysis,&cadence,duration,rate));
    let look=look(&stats,&cuts,cancel)?;
    Ok(ReferenceStyle{duration_seconds:duration,display_aspect,landscape:display_aspect>1.,sampling_fps:rate,
        sample_count:frames.len(),cadence,transitions:analysis.character,look,muted_look,motion,raw_look:None,raw_look_sample_count:0,raw_look_sampled_seconds:None,audio:audio.map(|(a,_)|a),rhythm})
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
            Ok(bytes)=>{let complete=full_audio_span(&bytes,measured);energy_transients(&bytes,measured).map(|(a,onsets)|(a,if complete{onsets}else{Vec::new()}))},Err(e)if e==CANCELLED=>return Err(e),Err(_)=>None,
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

/// Measure only selected raw core intervals, at the reference's exact
/// sampling lag and resolution. At most 24 × 8 frames, local only. The
/// temporary per-shot aggregates are never written into the style profile.
pub struct RawShotEvidence{
    pub color_samples:Vec<Option<Vec<u8>>>,
    pub stable_motion:Vec<bool>,
}
pub async fn raw_shot_evidence(root:&Path,raw:&Asset,plan:&crate::footage::FootagePlan,fps:u32,cancel:&AtomicBool)->Result<RawShotEvidence,String>{
    stopped(cancel)?;
    let mut result=RawShotEvidence{color_samples:vec![None;plan.shots.len()],stable_motion:vec![false;plan.shots.len()]};
    if ![24,25,30].contains(&fps)||plan.shots.is_empty()||plan.shots.len()>MAX_MOTION_SHOTS{return Ok(result);}
    let path=original_path(root,raw,MAX_ORIGINAL_SECONDS)?;
    let before=std::fs::metadata(&path).map_err(|_|"Raw footage unavailable")?;
    let deadline=Instant::now()+Duration::from_secs(30);let mut frames=0usize;
    for (i,shot) in plan.shots.iter().enumerate(){
        stopped(cancel)?;
        let Some(end)=shot.source_in_frames.checked_add(shot.frames)else{return Err("Invalid raw motion source range".into())};
        if end>plan.source_frames||end as f64/fps as f64>raw.duration+1e-6{return Err("Invalid raw motion source range".into());}
        if shot.frames<fps{continue;}
        let Some(left)=deadline.checked_duration_since(Instant::now())else{break;};
        if left<Duration::from_millis(250)||frames+8>MAX_RAW_MOTION_FRAMES{break;}
        let midpoint=(shot.source_in_frames as f64+(shot.frames-fps)as f64/2.)/fps as f64;
        // Accurate input seek, fixed rate and size. Eight decoded samples
        // lie wholly inside the selected original core (not handle frames).
        let mut c=Command::new("ffmpeg");
        c.args(["-v","error","-nostdin","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,
            "-ss",&format!("{midpoint:.8}"),"-i"]).arg(&path);
        c.args(["-map","0:V:0","-an","-sn","-dn","-filter_threads","1","-t","1.0",
            "-vf","fps=fps=8:start_time=0,scale=48:48:flags=area,format=rgb24",
            "-frames:v","8","-pix_fmt","rgb24","-threads:v","1","-f","rawvideo","pipe:1"]);
        frames+=8;
        let data=match bounded(&mut c,8*RGB,left.min(Duration::from_secs(5)),cancel,"Raw shot motion sample").await{
            Ok(data) if data.len()==8*RGB=>data,
            Err(e) if e==CANCELLED=>return Err(e),
            _=>continue,
        };
        let pixels=data.chunks_exact(RGB).collect::<Vec<_>>();let stats=pixels.iter().map(|f|frame_stats(f)).collect::<Vec<_>>();
        let cuts=cut_candidates(&pixels,&stats,MOTION_RATE);
        // A cut/flash inside a selected core is not a stable-motion
        // window. Color uses actual original frames including any such
        // transition: the grade solver checks worst clipping/extreme luma
        // across every sampled frame and keeps a constant grade per clip.
        // Never treat those samples as reliable camera-motion evidence.
        result.stable_motion[i]=cuts.is_empty();
        result.color_samples[i]=Some(data);
    }
    stopped(cancel)?;
    let after=std::fs::symlink_metadata(&path).map_err(|_|"Raw footage changed during motion analysis")?;
    if !unchanged(&before,&after){return Err("Raw footage changed during motion analysis; reimport before editing".into());}
    Ok(result)
}

/// Bounded actual RGB samples for optional explicit cover reframing.
pub async fn raw_crop_samples(root:&Path,raw:&Asset,plan:&crate::footage::FootagePlan,fps:u32,cancel:&AtomicBool)->Result<Vec<Option<Vec<u8>>>,String>{
    stopped(cancel)?;
    let mut result=vec![None;plan.shots.len()];
    if ![24,25,30].contains(&fps)||plan.shots.is_empty()||plan.shots.len()>MAX_MOTION_SHOTS{return Ok(result)}
    let path=original_path(root,raw,MAX_ORIGINAL_SECONDS)?;
    let before=std::fs::metadata(&path).map_err(|_|"Raw footage unavailable")?;
    let deadline=Instant::now()+Duration::from_secs(40);
    for (i,shot) in plan.shots.iter().enumerate(){
        stopped(cancel)?;
        let end=shot.source_in_frames.checked_add(shot.frames).ok_or("Invalid crop source interval")?;
        if end>plan.source_frames||end as f64/fps as f64>raw.duration+1e-6{return Err("Invalid crop source range".into())}
        if shot.frames<fps{continue}
        let Some(left)=deadline.checked_duration_since(Instant::now())else{break;};
        if left<Duration::from_millis(250){break}
        let midpoint=(shot.source_in_frames as f64+(shot.frames-fps)as f64/2.)/fps as f64;
        let mut c=Command::new("ffmpeg");
        c.args(["-v","error","-nostdin","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,
            "-ss",&format!("{midpoint:.8}"),"-i"]).arg(&path);
        c.args(["-map","0:V:0","-an","-sn","-dn","-filter_threads","1","-t","1.0",
            "-vf","fps=fps=4:start_time=0,scale=96:96:flags=area,format=rgb24","-frames:v","4","-pix_fmt","rgb24","-threads:v","1","-f","rawvideo","pipe:1"]);
        let n=4*crate::reframe::RGB_BYTES;
        match bounded(&mut c,n,left.min(Duration::from_secs(5)),cancel,"Raw crop evidence").await{
            Ok(data) if data.len()==n=>result[i]=Some(data),
            Err(e) if e==CANCELLED=>return Err(e),
            _=>{}
        }
    }
    stopped(cancel)?;
    let after=std::fs::symlink_metadata(&path).map_err(|_|"Raw footage changed during crop analysis")?;
    if !unchanged(&before,&after){return Err("Raw footage changed during crop analysis; reimport before editing".into())}
    Ok(result)
}

/// Optional per-core encoded horizontal matte evidence, from eight actual
/// original samples across each selected source interval.
pub async fn raw_encoded_mattes(root:&Path,raw:&Asset,plan:&crate::footage::FootagePlan,fps:u32,cancel:&AtomicBool)->Result<Vec<Option<crate::effects::ActivePicture>>,String>{
    stopped(cancel)?;
    let mut result=vec![None;plan.shots.len()];
    if ![24,25,30].contains(&fps)||plan.shots.is_empty()||plan.shots.len()>MAX_MOTION_SHOTS{return Ok(result)}
    let path=original_path(root,raw,MAX_ORIGINAL_SECONDS)?;
    let before=std::fs::metadata(&path).map_err(|_|"Raw footage unavailable")?;
    let deadline=Instant::now()+Duration::from_secs(35);
    for (i,shot) in plan.shots.iter().enumerate(){
        stopped(cancel)?;
        let end=shot.source_in_frames.checked_add(shot.frames).ok_or("Invalid matte source interval")?;
        if end>plan.source_frames||end as f64/fps as f64>raw.duration+1e-6{return Err("Invalid matte source range".into())}
        if shot.frames<fps{continue}
        let Some(left)=deadline.checked_duration_since(Instant::now())else{break;};
        if left<Duration::from_millis(250){break}
        let start=shot.source_in_frames as f64/fps as f64;
        let span=shot.frames as f64/fps as f64;
        let mut c=Command::new("ffmpeg");
        c.args(["-v","error","-nostdin","-threads","2","-protocol_whitelist","file,pipe","-format_whitelist",FORMATS,
            "-ss",&format!("{start:.8}"),"-i"]).arg(&path);
        c.args(["-map","0:V:0","-an","-sn","-dn","-filter_threads","1","-t",&format!("{span:.8}"),
            "-vf",&format!("fps=fps={:.8}:start_time=0,scale=64:64:flags=area,format=gray",8./span),
            "-frames:v","8","-pix_fmt","gray","-threads:v","1","-f","rawvideo","pipe:1"]);
        let n=8*64*64;
        match bounded(&mut c,n,left.min(Duration::from_secs(5)),cancel,"Raw encoded matte evidence").await{
            Ok(data) if data.len()==n=>result[i]=crate::reframe::encoded_horizontal_matte(&data),
            Err(e) if e==CANCELLED=>return Err(e),
            _=>{}
        }
    }
    stopped(cancel)?;
    let after=std::fs::symlink_metadata(&path).map_err(|_|"Raw footage changed during matte analysis")?;
    if !unchanged(&before,&after){return Err("Raw footage changed during matte analysis; reimport before editing".into())}
    Ok(result)
}
/// Preserve the previous stable-only sample contract for motion callers.
pub async fn raw_shot_samples(root:&Path,raw:&Asset,plan:&crate::footage::FootagePlan,fps:u32,cancel:&AtomicBool)->Result<Vec<Option<Vec<u8>>>,String>{
    let evidence=raw_shot_evidence(root,raw,plan,fps,cancel).await?;
    Ok(evidence.color_samples.into_iter().zip(evidence.stable_motion).map(|(samples,stable)|if stable{samples}else{None}).collect())
}
pub fn motion_from_raw_evidence(evidence:&RawShotEvidence,cancel:&AtomicBool)->Result<Vec<Option<MotionAggregate>>,String>{
    let stable=evidence.color_samples.iter().zip(&evidence.stable_motion).map(|(samples,&stable)|if stable{samples.clone()}else{None}).collect::<Vec<_>>();
    motion_from_raw_samples(&stable,cancel)
}
pub fn motion_from_raw_samples(samples:&[Option<Vec<u8>>],cancel:&AtomicBool)->Result<Vec<Option<MotionAggregate>>,String>{
    let mut result=Vec::with_capacity(samples.len());
    for data in samples{
        stopped(cancel)?;
        let measured=if let Some(data)=data{
            if data.len()!=8*RGB{None}else{
                let stats=data.chunks_exact(RGB).map(frame_stats).collect::<Vec<_>>();
                motion_aggregate(&stats,&[],cancel)?
            }
        }else{None};
        result.push(measured);
    }
    Ok(result)
}
pub async fn raw_shot_motion(root:&Path,raw:&Asset,plan:&crate::footage::FootagePlan,fps:u32,cancel:&AtomicBool)->Result<Vec<Option<MotionAggregate>>,String>{
    let samples=raw_shot_samples(root,raw,plan,fps,cancel).await?;
    motion_from_raw_samples(&samples,cancel)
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
    #[tokio::test]
    #[ignore="requires actual generated ice-climbing native project and original CC0 excerpt"]
    async fn actual_ice_focus_samples(){
        let project_path=std::path::PathBuf::from(std::env::var("EG_CREATIVE_QA_PROJECT").unwrap());
        let raw_path=std::path::PathBuf::from(std::env::var("EG_CREATIVE_QA_RAW").unwrap());
        let p:crate::model::Project=serde_json::from_slice(&std::fs::read(project_path).unwrap()).unwrap();
        let reference=p.reference_edit.as_ref().unwrap();let raw=p.assets.iter().find(|a|a.id==reference.raw_asset_id).unwrap().clone();
        let root=std::env::temp_dir().join(format!("eg-ice-focus-{}",uuid::Uuid::new_v4().simple()));
        struct Cleanup(std::path::PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let _cleanup=Cleanup(root.clone());std::fs::create_dir_all(root.join("media")).unwrap();
        std::fs::copy(raw_path,root.join(raw.url.trim_start_matches('/'))).unwrap();
        let mut clips=p.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();clips.sort_by(|a,b|a.start.total_cmp(&b.start));
        let shots=clips.iter().map(|c|crate::footage::Shot{source_in_frames:(c.source_in*30.).round()as u32,frames:(c.duration*30.).round()as u32,score:0.8}).collect();
        let plan=crate::footage::FootagePlan{shots,source_frames:(raw.duration*30.).floor()as u32,sample_count:100,has_audio:false,duration_frames:450,display_aspect:1920./1012.,landscape:true};
        let cancel=AtomicBool::new(false);let f=raw_crop_samples(&root,&raw,&plan,30,&cancel).await.unwrap().iter().map(|d|d.as_deref().and_then(crate::reframe::stable_focus)).collect::<Vec<_>>();
        println!("ICE FOCUS {:?}",f);assert_eq!(f.len(),14);assert!(f.iter().flatten().count()>=1);
    }
    #[test]
    fn dense_abrupt_muted_measurement_retains_coverage_only_when_all_shots_muted(){
        let mut stats=(0..72).map(|i|FrameStats{hist:[[0.;16];3],gray:vec![],brightness:0.5,contrast:0.17,saturation:if i/8%2==0{0.03}else{0.10}}).collect::<Vec<_>>();
        let cuts=(1..9).map(|i|(i*8,0.4)).collect::<Vec<_>>();
        let c=cadence(&cuts,9.,8.);
        let mut analysis=TransitionAnalysis{character:Some(TransitionCharacter{abrupt_candidates:8,fade_dip_candidates:0,dissolve_candidates:0,fractions:[1.,0.,0.],confidence:0.80}),corrected:None,motion_excluded:vec![]};
        assert!(muted_look_evidence(&stats,&cuts,8.).is_none());
        let good=fast_muted_look_fallback(&stats,&cuts,&analysis,&c,9.,8.).expect("fast all-muted evidence");
        assert!(good.strong()&&good.usable_frames>=36);
        for f in &mut stats[16..24]{f.saturation=0.35;}
        assert!(fast_muted_look_fallback(&stats,&cuts,&analysis,&c,9.,8.).is_none(),"one colorful shot must not be hidden by global median");
        for f in &mut stats[16..24]{f.saturation=0.04;f.brightness=0.99;}
        assert!(fast_muted_look_fallback(&stats,&cuts,&analysis,&c,9.,8.).is_none(),"every shot needs usable support");
        for f in &mut stats[16..24]{f.brightness=0.5;}
        analysis.character.as_mut().unwrap().confidence=0.74;
        assert!(fast_muted_look_fallback(&stats,&cuts,&analysis,&c,9.,8.).is_none());
        analysis.character.as_mut().unwrap().confidence=0.80;analysis.motion_excluded.push((4,6));
        assert!(fast_muted_look_fallback(&stats,&cuts,&analysis,&c,9.,8.).is_none());
    }
    #[tokio::test]
    #[ignore="requires verified original real VP8 raw and independent dense CC0 reference"]
    async fn actual_real_fast_muted_reference_fixture(){
        let root=std::env::temp_dir().join(format!("eg-fast-muted-{}",uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(root.join("media")).unwrap();
        struct Cleanup(std::path::PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let _cleanup=Cleanup(root.clone());
        let raw_src=std::path::PathBuf::from(std::env::var("EG_REAL_NATIVE_ORIGINAL_RAW").unwrap());
        let ref_src=std::path::PathBuf::from(std::env::var("EG_REAL_FAST_REFERENCE").unwrap());
        let rawid="11111111111111111111111111111111";let refid="22222222222222222222222222222222";
        let rawpath=format!("{rawid}.webm");let refpath=format!("{refid}.mp4");
        std::fs::copy(raw_src,root.join("media").join(&rawpath)).unwrap();std::fs::copy(ref_src,root.join("media").join(&refpath)).unwrap();
        let raw:crate::model::Asset=serde_json::from_value(serde_json::json!({"id":rawid,"name":"raw.webm","kind":"video","url":format!("/media/{rawpath}"),"duration":36.88})).unwrap();
        let reference:crate::model::Asset=serde_json::from_value(serde_json::json!({"id":refid,"name":"fast.mp4","kind":"video","url":format!("/media/{refpath}"),"duration":9.533333})).unwrap();
        let cancel=std::sync::atomic::AtomicBool::new(false);let profile=analyze(&root,&reference,&raw,&cancel).await.unwrap();
        println!("ACTUAL FAST MUTED PROFILE {:?}",profile.muted_look);
        assert!(profile.muted_look.as_ref().is_some_and(|m|m.strong()));
        let cores=[(150,31),(196,39),(250,31),(296,39),(389,31),(495,31),(541,31),(628,31),(674,31),(778,31),(824,31),(870,31),(939,31),(985,31)];
        let plan=crate::footage::FootagePlan{shots:cores.into_iter().map(|(source_in_frames,frames)|crate::footage::Shot{source_in_frames,frames,score:0.7}).collect(),source_frames:1106,sample_count:0,has_audio:false,duration_frames:450,display_aspect:16./9.,landscape:true};
        let samples=raw_shot_evidence(&root,&raw,&plan,30,&cancel).await.unwrap();
        println!("ACTUAL FAST RAW SAMPLE COVERAGE {:?}, stability {:?}",samples.color_samples.iter().map(|s|s.as_ref().map(|b|b.len())).collect::<Vec<_>>(),samples.stable_motion);
        let motion=motion_from_raw_evidence(&samples,&cancel).unwrap();
        assert!(motion.iter().zip(&samples.stable_motion).all(|(m,&stable)|stable||m.is_none()));
        let grade=crate::reference_edit::calibrate_muted_grade(&profile,&samples.color_samples,&cancel);
        println!("ACTUAL FAST GRADE {:?}",grade);
        let result=grade.expect("actual color samples support safe grade");assert!(result.projected_saturation<result.old_saturation&&result.maximum_added_clipping<=0.005+1e-9);
    }

    use super::*;

    fn texture_frames(n:usize,shift:usize)->Vec<u8>{
        let mut seed=731u32;let mut tex=Vec::new();
        for _ in 0..96*96{seed=seed.wrapping_mul(1664525).wrapping_add(1013904223);tex.push((seed>>24)as u8);}
        let mut frames=Vec::new();
        for k in 0..n{for y in 0..SIDE{for x in 0..SIDE{
            let v=tex[y*96+(x+k*shift)%96];frames.extend([v,v,v]);
        }}}
        frames
    }
    fn aggregate_fixture(frames:&[u8],rate:f64)->Option<MotionAggregate>{
        let stats=frames.chunks_exact(RGB).map(frame_stats).collect::<Vec<_>>();
        reference_motion(&stats,&[],rate,&AtomicBool::new(false)).unwrap()
    }
    #[test]
    fn same_lag_coherent_motion_and_abstention(){
        let mobile=aggregate_fixture(&texture_frames(8,2),8.).unwrap();
        let static_raw=aggregate_fixture(&texture_frames(8,0),8.).unwrap();
        println!("same-lag mobile {mobile:?}, still {static_raw:?}");
        assert!(mobile.mobile());assert_eq!(static_raw.p75,0.);
        assert!(contained_motion_amount(Some(&mobile),Some(&static_raw),2.).is_some_and(|v|(0.015..=0.06).contains(&v)));
        assert!(contained_motion_amount(Some(&mobile),Some(&mobile),2.).is_none());
        assert!(contained_motion_amount(Some(&static_raw),Some(&static_raw),2.).is_none());
        // Same physical motion measured with unmatched sampling is forbidden,
        // not divided by rate or interpreted as a still.
        assert!(aggregate_fixture(&texture_frames(8,2),1.).is_none());
        assert!(aggregate_fixture(&texture_frames(8,10),8.).is_none());
        assert!(aggregate_fixture(&[128;RGB*8],8.).is_none());
        assert!(contained_motion_amount(Some(&mobile),Some(&static_raw),0.65).is_none());
        let mut unreliable=static_raw.clone();unreliable.usable_pairs=2;
        assert!(contained_motion_amount(Some(&mobile),Some(&unreliable),2.).is_none());
        let mut local=texture_frames(8,0);
        for k in 1..8{for y in 0..SIDE/2{for x in 0..SIDE/2{let j=k*RGB+(y*SIDE+x)*3;local[j..j+3].fill(if k%2==0{240}else{5});}}}
        // High residual from foreground activity is not misreported as a
        // still that would justify extra motion.
        assert!(aggregate_fixture(&local,8.).is_none());
    }
    #[tokio::test]
    async fn actual_ffmpeg_same_lag_selected_raw_windows(){
        // Original technical RGB frame sequence at 8fps. First 2 seconds
        // still, second 2 seconds has a known pixel translation per sample.
        // Encoding and native bounded seeking/decoding are genuine.
        let root=std::env::temp_dir().join(format!("eg-motion-fixture-{}",uuid::Uuid::new_v4().simple()));
        struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let _cleanup=Cleanup(root.clone());std::fs::create_dir_all(root.join("media")).unwrap();
        let id="abcdef1234567890abcdef1234567890".to_string();
        let rgb=root.join("original.rgb");let mut bytes=texture_frames(16,0);bytes.extend(texture_frames(16,2));std::fs::write(&rgb,&bytes).unwrap();
        let path=root.join("media").join(format!("{id}.mp4"));
        assert!(std::process::Command::new("ffmpeg").args(["-v","error","-y","-f","rawvideo","-pixel_format","rgb24","-video_size","48x48","-framerate","8","-i"]).arg(&rgb)
            .args(["-c:v","libx264","-crf","0","-pix_fmt","yuv420p","-threads","1"]).arg(&path).status().unwrap().success());
        let asset=Asset{id:id.clone(),name:"Original synthetic translation".into(),kind:"video".into(),url:format!("/media/{id}.mp4"),duration:4.,source:None,voiceover:None,efhub_capture:None};
        let plan=crate::footage::FootagePlan{shots:vec![
            crate::footage::Shot{source_in_frames:0,frames:48,score:0.8},
            crate::footage::Shot{source_in_frames:72,frames:48,score:0.8}],
            source_frames:120,sample_count:8,has_audio:false,duration_frames:96,display_aspect:1.,landscape:false};
        let cancel=AtomicBool::new(false);let original=std::fs::read(&path).unwrap();
        let measured=raw_shot_motion(&root,&asset,&plan,30,&cancel).await.unwrap();
        println!("actual decoded shot-local motion {measured:?}");
        assert_eq!(measured.len(),2);
        assert_eq!(measured[0].as_ref().unwrap().p75,0.);
        assert!(measured[1].as_ref().unwrap().mobile());
        let reference=aggregate_fixture(&texture_frames(8,2),8.).unwrap();
        assert!(contained_motion_amount(Some(&reference),measured[0].as_ref(),1.6).is_some());
        assert!(contained_motion_amount(Some(&reference),measured[1].as_ref(),1.6).is_none());
        assert_eq!(original,std::fs::read(&path).unwrap());
        let mut short=plan.clone();short.shots[0].frames=20;
        assert!(raw_shot_motion(&root,&asset,&short,30,&cancel).await.unwrap()[0].is_none());
        cancel.store(true,Ordering::Relaxed);
        assert_eq!(raw_shot_motion(&root,&asset,&plan,30,&cancel).await.unwrap_err(),CANCELLED);
    }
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
        let t=profile.transitions.as_ref().unwrap();assert_eq!((t.abrupt_candidates,t.fade_dip_candidates,t.dissolve_candidates),(2,0,0));assert_eq!(t.preference(),Some(TransitionPreference::Abrupt));
        assert!((profile.cadence.median_shot_seconds-1.).abs()<0.15);
        assert!((profile.cadence.duration_fractions.iter().sum::<f64>()-1.).abs()<1e-8);
        assert!(profile.cadence.confidence>=0.45);
        assert!(profile.look.saturation>0.95);
        assert!(profile.look.contrast<0.01);
        assert!(profile.target_shot_seconds().is_some());
        profile.validate_profile().unwrap();
        let mut old=serde_json::to_value(&profile).unwrap();old.as_object_mut().unwrap().remove("transitions");
        let legacy:ReferenceStyle=serde_json::from_value(old).unwrap();assert!(legacy.transitions.is_none());legacy.validate_profile().unwrap();
        let mut bad_transition=profile.clone();bad_transition.transitions.as_mut().unwrap().fractions=[0.,1.,0.];assert!(bad_transition.validate_profile().is_err());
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
        assert!(p.transitions.is_none());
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

    fn calibration_pulses(duration:usize,phase:f64)->Vec<u8>{
        let mut bytes=Vec::new();
        for i in 0..AUDIO_RATE*duration{
            let t=i as f64/AUDIO_RATE as f64;
            let amp=if (t-phase).rem_euclid(0.5)<0.045{if i%2==0{12000_i16}else{-12000_i16}}else{0};
            bytes.extend_from_slice(&amp.to_le_bytes());
        }bytes
    }
    #[test]
    fn actual_synthetic_cuts_on_vs_off_regular_transients(){
        let mut frames=Vec::new();
        let colors=[[255,0,0],[0,255,0],[0,0,255],[255,255,0],[0,255,255],[255,0,255]];
        for i in 0..48{frames.extend(solid(colors[i/8]));}
        let cancel=AtomicBool::new(false);
        let aligned=analyze_pixels(&frames,6.,8.,1.,energy_transients(&calibration_pulses(6,0.),6.),&cancel).unwrap();
        let shifted=analyze_pixels(&frames,6.,8.,1.,energy_transients(&calibration_pulses(6,0.25),6.),&cancel).unwrap();
        println!("aligned {:?}; shifted {:?}",aligned.rhythm,shifted.rhythm);
        assert_eq!(aligned.cadence.cut_candidates,5);
        let r=aligned.rhythm.as_ref().expect("repeated coincident hard cuts");
        assert_eq!(r.cut_count,5);assert!(r.matched_cuts>=4);assert!(aligned.rhythm_strength().is_some());
        assert!(shifted.rhythm.is_none());aligned.validate_profile().unwrap();
        let mut wrong=aligned.clone();wrong.rhythm.as_mut().unwrap().matched_cuts=6;assert!(wrong.validate_profile().is_err());
        let mut json=serde_json::to_value(&aligned).unwrap();
        let aggregate=json["rhythm"].as_object().unwrap();assert_eq!(aggregate.len(),4);
        assert!(!aggregate.contains_key("onsets")&&!aggregate.contains_key("timestamps"));
        json.as_object_mut().unwrap().remove("rhythm");
        let legacy:ReferenceStyle=serde_json::from_value(json).unwrap();legacy.validate_profile().unwrap();assert!(legacy.rhythm.is_none());
        assert!(analyze_pixels(&frames,6.,8.,1.,None,&cancel).unwrap().rhythm.is_none());
        // A regular signal alone does not imply visual coupling.
        let still=solid([255,0,0]).repeat(48);
        assert!(analyze_pixels(&still,6.,8.,1.,energy_transients(&calibration_pulses(6,0.),6.),&cancel).unwrap().rhythm.is_none());
    }
    fn encode_fixture(path:&Path,kind:&str){
        let mut cmd=std::process::Command::new("ffmpeg");
        cmd.args(["-v","error","-nostdin","-y"]);
        match kind{
            "pan_flash"=>{cmd.args(["-f","lavfi","-i","testsrc=size=384x108:rate=24:duration=8",
                "-vf","crop=w=192:h=108:x='min(192,t*24)':y=0,drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable='between(t,3.0,3.09)'"]);},
            "edge_fades"=>{cmd.args(["-f","lavfi","-i","testsrc2=size=192x108:rate=24:duration=6",
                "-vf","fade=t=in:st=0:d=1,fade=t=out:st=5:d=1"]);},
            "short_gradient"=>{cmd.args(["-f","lavfi","-i","testsrc2=size=192x108:rate=24:duration=8",
                "-vf","eq=brightness='if(between(t,3,3.5),0.12*(t-3)/0.5,if(between(t,3.5,4),0.12*(4-t)/0.5,0))':eval=frame"]);},
            "adjacent_hard"=>{
                for duration in ["4","1.5","3"]{cmd.args(["-f","lavfi","-i",&format!("testsrc2=size=192x108:rate=24:duration={duration}")]);}
                cmd.args(["-filter_complex_threads","1","-filter_complex",
                    "[0:v]hue=h=0:s=1,setsar=1[a];[1:v]hue=h=120:s=1,hflip,setsar=1[b];[2:v]hue=h=240:s=1,vflip,setsar=1[c];[a][b]xfade=transition=fade:duration=1:offset=3[ab];[ab][c]concat=n=2:v=1:a=0[v]","-map","[v]"]);
            },
            _=>{
                for _ in 0..if kind=="four_dissolves"{4}else{3}{cmd.args(["-f","lavfi","-i","testsrc2=size=192x108:rate=24:duration=4"]);}
                let transition:String=match kind{
                    "hard"=>"[a][b][c]concat=n=3:v=1:a=0[v]".into(),
                    "dissolve"=>"[a][b]xfade=transition=fade:duration=1:offset=3[ab];[ab][c]xfade=transition=fade:duration=1:offset=6[v]".into(),
                    "dip"=>"[a][b]xfade=transition=fadeblack:duration=1:offset=3[ab];[ab][c]xfade=transition=fadeblack:duration=1:offset=6[v]".into(),
                    "four_dissolves"=>"[3:v]hue=h=60:s=1,hflip,vflip,setsar=1[d];[a][b]xfade=transition=fade:duration=1:offset=3[ab];[ab][c]xfade=transition=fade:duration=1:offset=6[abc];[abc][d]xfade=transition=fade:duration=1:offset=9[v]".into(),
                    _=>panic!("Unknown original synthetic fixture"),
                };
                let filters=format!("[0:v]hue=h=0:s=1,setsar=1[a];[1:v]hue=h=120:s=1,hflip,setsar=1[b];[2:v]hue=h=240:s=1,vflip,setsar=1[c];{transition}");
                cmd.args(["-filter_complex_threads","1","-filter_complex",&filters,"-map","[v]"]);
            }
        }
        assert!(cmd.args(["-c:v","libx264","-pix_fmt","yuv420p","-threads","1"]).arg(path).status().unwrap().success(),"FFmpeg synthetic fixture {kind}");
    }
    #[test]
    fn only_reliable_gradual_evidence_collapses_cadence_and_preserves_hard(){
        let cuts=vec![(2,0.2),(10,0.2),(11,0.3),(14,0.2),(17,0.5),(30,0.5)];
        let gradual=[
            GradualCandidate{lo:0,hi:5,quality:0.9,kind:GradualKind::FadeDip,boundary:None,corroborated:false},
            GradualCandidate{lo:9,hi:15,quality:0.8,kind:GradualKind::Dissolve,boundary:Some(12),corroborated:false},
        ];
        let mut character=TransitionCharacter{abrupt_candidates:2,fade_dip_candidates:1,dissolve_candidates:1,fractions:[0.5,0.25,0.25],confidence:0.3};
        // Low-confidence character returns exact old cadence, no correction.
        assert!(correct_cadence(&cuts,&gradual,&[17,30],&[17,30],&character,8.).is_none());
        character.confidence=0.7;
        let (adjusted,cap)=correct_cadence(&cuts,&gradual,&[17,30],&[17,30],&character,8.).unwrap();
        assert_eq!(adjusted.iter().map(|c|c.0).collect::<Vec<_>>(),vec![12,17,30]);
        assert_eq!(cap,0.7);
        assert!(correct_cadence(&[],&[GradualCandidate{quality:0.7,..gradual[1]}],&[],&[],&character,8.).is_none());
        let (added,_)=correct_cadence(&[],&[gradual[1]],&[],&[],&character,8.).unwrap();
        assert_eq!(added.len(),1);assert_eq!(added[0].0,12);
    }
    #[test]
    fn corroborated_marginal_blend_only_consolidates_multiple_nonisolated_firings(){
        let c=GradualCandidate{lo:9,hi:15,quality:0.635,kind:GradualKind::Dissolve,boundary:Some(12),corroborated:true};
        let alt=GradualCandidate{lo:8,hi:16,quality:0.629,boundary:Some(12),..c};
        assert!(corroborates(c,alt));
        assert!(!corroborates(c,GradualCandidate{lo:9,..alt})); // same endpoint is insufficient
        assert!(!corroborates(c,GradualCandidate{boundary:Some(14),..alt})); // inconsistent crossing
        let ch=TransitionCharacter{abrupt_candidates:2,fade_dip_candidates:0,dissolve_candidates:1,
            fractions:[2./3.,0.,1./3.],confidence:0.7};
        let cuts=vec![(8,0.55),(10,0.18),(12,0.17),(14,0.16),(16,0.55)];
        let (fixed,_)=correct_cadence(&cuts,&[c],&[8,16],&[8,16],&ch,8.).unwrap();
        assert_eq!(fixed.iter().map(|v|v.0).collect::<Vec<_>>(),vec![8,12,16]);
        assert!(correct_cadence(&cuts,&[GradualCandidate{corroborated:false,..c}],&[8,16],&[8,16],&ch,8.).is_none());
        assert!(correct_cadence(&cuts,&[c],&[8,16],&[8,12,16],&ch,8.).is_none());
        assert!(correct_cadence(&[(12,0.18)],&[c],&[],&[],&ch,8.).is_none());
        assert!(correct_cadence(&[],&[c],&[],&[],&ch,8.).is_none());
    }
    #[tokio::test]
    async fn actual_hard_fade_dip_moving_dissolve_and_pan_flash_character(){
        let root=std::env::temp_dir().join(format!("eg-transition-character-{}",uuid::Uuid::new_v4().simple()));
        struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        std::fs::create_dir(&root).unwrap();let _cleanup=Cleanup(root.clone());
        let cancel=AtomicBool::new(false);
        // All moving patterns are original technical FFmpeg fixtures, not
        // copyrighted examples or user media. Same source content, separate
        // actual transition operators; no fixture timestamps reach profile.
        for (kind,duration,expected) in [
            ("hard",12.,Some((2,0,0,Some(TransitionPreference::Abrupt)))),
            ("dissolve",10.,Some((0,0,2,Some(TransitionPreference::Gradual)))),
            ("dip",10.,Some((0,2,0,Some(TransitionPreference::Gradual)))),
            ("four_dissolves",13.,Some((0,0,3,Some(TransitionPreference::Gradual)))),
            ("short_gradient",8.,Some((2,0,0,Some(TransitionPreference::Abrupt)))),
            ("adjacent_hard",7.5,Some((1,0,1,None))),
            ("edge_fades",6.,Some((0,2,0,Some(TransitionPreference::Gradual)))),
            ("pan_flash",8.,None),
        ]{
            let path=root.join(format!("{kind}.mp4"));encode_fixture(&path,kind);
            let bytes=pixels(&path,duration,8.,MAX_SAMPLES,Duration::from_secs(12),&cancel,"Synthetic transition samples").await.unwrap();
            let original_frames=bytes.chunks_exact(RGB).collect::<Vec<_>>();
            let original_stats=original_frames.iter().map(|f|frame_stats(f)).collect::<Vec<_>>();
            let old_count=cut_candidates(&original_frames,&original_stats,8.).len();
            let profile=analyze_pixels(&bytes,duration,8.,16./9.,None,&cancel).unwrap();
            println!("{kind}: {:?}; raw cut candidates={} -> estimated interior boundaries={}, median {:.3}s, cadence confidence {:.3}",profile.transitions,old_count,profile.cadence.cut_candidates,profile.cadence.median_shot_seconds,profile.cadence.confidence);
            profile.validate_profile().unwrap();
            match kind{
                "hard"=>{assert_eq!(profile.cadence.cut_candidates,2);assert!((profile.cadence.median_shot_seconds-4.).abs()<0.20);},
                "dissolve"=>{assert_eq!(profile.cadence.cut_candidates,2);assert!((profile.cadence.median_shot_seconds-3.5).abs()<0.30);assert!(old_count>2);},
                "dip"=>{assert_eq!(profile.cadence.cut_candidates,2);assert!((profile.cadence.median_shot_seconds-3.5).abs()<0.45);assert!(old_count>2);},
                "four_dissolves"=>{assert_eq!(profile.cadence.cut_candidates,3);assert!((profile.cadence.median_shot_seconds-3.25).abs()<0.30);assert!(old_count>3);},
                "edge_fades"=>{assert_eq!(profile.cadence.cut_candidates,0);assert_eq!(profile.cadence.median_shot_seconds,6.);assert_eq!(profile.cadence.confidence,0.);assert!(profile.target_shot_seconds().is_none());},
                "pan_flash"=>{assert_eq!(profile.cadence.cut_candidates as usize,old_count);assert!(profile.target_shot_seconds().is_none());},
                "short_gradient"=>{assert_eq!(profile.cadence.cut_candidates as usize,old_count);assert!(profile.target_shot_seconds().is_none());},
                "adjacent_hard"=>{assert_eq!(profile.cadence.cut_candidates,2);},
                _=>unreachable!(),
            }
            if let Some((hard,fade,dissolve,preference))=expected{
                let t=profile.transitions.as_ref().unwrap_or_else(||panic!("No transition evidence for {kind}"));
                assert_eq!((t.abrupt_candidates,t.fade_dip_candidates,t.dissolve_candidates),(hard,fade,dissolve),"{kind}");
                assert_eq!(t.preference(),preference,"{kind} confidence {}",t.confidence);
            }else{assert!(profile.transitions.is_none(),"Unexpected transition evidence for {kind}");}
            let encoded=serde_json::to_string(&profile).unwrap();
            assert!(!encoded.contains("timestamps")&&!encoded.contains("boundaries")&&!encoded.contains("pixels")&&!encoded.contains("source_in"));
        }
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
