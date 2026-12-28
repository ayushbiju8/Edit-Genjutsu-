//! Optional local temporal action classifier. Only an explicitly configured
//! trusted local Python/helper/model/label file is run, with no text or URI
//! input from the brief. The Rust caller validates all returned observations.
use serde::{Deserialize,Serialize};
use std::{
    collections::HashMap, path::{Path, PathBuf}, process::Stdio,
    sync::atomic::{AtomicBool, Ordering}, time::Duration,
};
use tokio::{io::AsyncReadExt, process::Command, time::{sleep, timeout}};
const MAX_OUTPUT: usize = 96 * 1024;
const MAX_WINDOWS: usize = 24;
const MAX_MODEL: u64 = 50_000_000;
const BUNDLED_MODEL_SHA256: &str = "6125b36e2485eeb5cc1fd6206cf5e5d70235593fbc84610d1dce97fe3aa9c2ac";
const BUNDLED_LABELS_SHA256: &str = "8dfca4202520ea8291ce0242ef33b006d0a0772b409663c090a2876bc1978dcf";
fn sha_matches(path:&Path,expected:&str)->bool{
    use std::io::Read;
    let Ok(mut file)=std::fs::File::open(path) else{return false;};
    let mut hash=ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf=[0u8;32768];
    loop {match file.read(&mut buf){Ok(0)=>break,Ok(n)=>hash.update(&buf[..n]),Err(_)=>return false}}
    let actual=hash.finish();let actual=actual.as_ref().iter().map(|b|format!("{b:02x}")).collect::<String>();
    actual==expected
}
pub const CANCELLED: &str = "Footage analysis cancelled";

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Label { pub label: String, pub score: f64 }
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window { pub start: f64, pub end: f64, pub labels: Vec<Label> }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend { #[default] Action, Clip }
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inference { pub model: String, pub sample_count: usize, pub windows: Vec<Window>, #[serde(skip)] pub backend:Backend }
#[derive(Clone, Debug)]
pub enum Report {
    SignalOnly(&'static str),
    Inferred { backend:Backend, model: String, windows: usize, sampled_frames: usize, relevant: usize, evidence: Vec<Observed> },
}
#[derive(Clone, Debug)]
pub struct Observed { pub start:f64,pub end:f64,pub label:String,pub score:f64,pub used:bool }
impl Report {
    pub fn messages(&self)->Vec<String>{
        match self {
            Self::SignalOnly(reason)=>vec![format!("Local action model unavailable ({reason}); using signal-only footage analysis")],
            Self::Inferred {backend,model,windows,sampled_frames,relevant,evidence}=>{
                let (kind,meaning,score_name)=match backend{
                    Backend::Action=>("Local action model","model predictions, not confirmed events","model score"),
                    Backend::Clip=>("Local visual similarity model","relative visual hypotheses, not action probabilities or confirmed events","relative similarity score"),
                };
                let mut out=vec![format!("{kind} {model}: {windows} temporal windows, {sampled_frames} sampled frames; {relevant} windows used in ranking ({meaning})")];
                if *relevant==0 {out.push(match backend{
                    Backend::Action=>"No action window met the relevance threshold; using signal-only selection".into(),
                    Backend::Clip=>"No visual hypothesis met the relevance threshold; using signal-only selection".into(),
                });}
                for e in evidence {
                    let mode=if e.used{"used in ranking"}else{"not used in ranking"};
                    out.push(format!("Candidate {:.2}–{:.2}s: {} ({score_name} {:.3}; {mode})",e.start,e.end,e.label,e.score));
                }
                out
            }
        }
    }
}
struct Config { backend:Backend, python:PathBuf,helper:PathBuf,model:PathBuf,labels:PathBuf }
fn local_file(value:&Path,max:u64,suffix:Option<&str>)->Result<PathBuf,()>{
    if !value.is_absolute() || suffix.is_some_and(|ext|value.extension().and_then(|s|s.to_str())!=Some(ext)){return Err(());}
    let path=value.canonicalize().map_err(|_|())?;
    let meta=std::fs::metadata(&path).map_err(|_|())?;
    if !meta.is_file()||meta.len()==0||meta.len()>max{return Err(());}
    Ok(path)
}
fn read_regular_bounded(path:&Path,max:u64)->Option<Vec<u8>>{
    let m=std::fs::symlink_metadata(path).ok()?;
    if !m.is_file()||m.len()==0||m.len()>max{return None;}
    let data=std::fs::read(path).ok()?;
    if data.len()as u64>max{return None;}
    Some(data)
}
fn setup_ready(install:&Path)->bool{
    let venv=install.join(".action-venv");
    if std::fs::symlink_metadata(&venv).map(|m|m.is_dir()).unwrap_or(false)==false{return false;}
    let Some(marker)=read_regular_bounded(&venv.join("genjutsu-action-ready"),200)else{return false;};
    let Some(manifest)=read_regular_bounded(&install.join("scripts/action-assets.json"),64_000)else{return false;};
    let Some(requirements)=read_regular_bounded(&install.join("scripts/action-requirements.txt"),64_000)else{return false;};
    let Some(cfg)=read_regular_bounded(&venv.join("pyvenv.cfg"),4096)else{return false;};
    let mut hash=ring::digest::Context::new(&ring::digest::SHA256);
    hash.update(&manifest);hash.update(&requirements);
    let expected=hash.finish().as_ref().iter().map(|b|format!("{b:02x}")).collect::<String>();
    std::str::from_utf8(&marker).ok().is_some_and(|s|s.trim()==expected)
        &&std::str::from_utf8(&cfg).ok().is_some_and(|s|s.to_ascii_lowercase().contains("include-system-site-packages = false"))
}
impl Config {
    fn load()->Result<Option<Self>,()>{
        let names=["EG_ACTION_PYTHON","EG_ACTION_HELPER","EG_ACTION_MODEL","EG_ACTION_LABELS"];
        let values=names.map(std::env::var_os);
        let backend=match std::env::var("EG_ACTION_BACKEND").as_deref(){
            Err(std::env::VarError::NotPresent)|Ok("movinet")|Ok("action")=>Backend::Action,
            Ok("clip")=>Backend::Clip,
            _=>return Err(()),
        };
        // A different local model architecture must be explicitly configured.
        // Never reinterpret the bundled action checkpoint as a CLIP model.
        let explicit=values.iter().all(Option::is_some);
        let automatic=values.iter().all(Option::is_none);
        if (!explicit&&!automatic)||(backend==Backend::Clip&&!explicit){return Err(());}

        let exe=std::env::current_exe().map_err(|_|())?;
        let install=exe.parent().ok_or(())?;
        let files=["scripts/local-action-analysis.py","models/movinet_a0_stream_int8.tflite","models/kinetics_600_labels.txt"];
        let bundled=files.map(|path|install.join(path));
        let present=bundled.iter().all(|path|path.is_file());
        if automatic&&(!present||!setup_ready(install)){return Ok(None);}
        let runtime=install.join(".action-venv/bin/python");
        if values[0].is_none()&&!runtime.is_file(){
            return if values.iter().all(Option::is_none) {Ok(None)} else {Err(())};
        }
        let py=values[0].clone().map(PathBuf::from).unwrap_or(runtime);
        let helper=values[1].clone().map(PathBuf::from).unwrap_or_else(||bundled[0].clone());
        let model=values[2].clone().map(PathBuf::from).unwrap_or_else(||bundled[1].clone());
        let labels=values[3].clone().map(PathBuf::from).unwrap_or_else(||bundled[2].clone());
        let python=local_file(Path::new(&py),128_000_000,None)?;
        #[cfg(unix)] {use std::os::unix::fs::PermissionsExt;if std::fs::metadata(&python).map_err(|_|())?.permissions().mode()&0o111==0{return Err(());}}
        // Preserve the configured executable's venv invocation path rather
        // than canonicalizing away its venv. Canonical target was verified.
        let helper=local_file(Path::new(&helper),1_000_000,Some("py"))?;
        let (model_ext,labels_ext,labels_cap)=match backend{
            Backend::Action=>("tflite","txt",250_000),
            Backend::Clip=>("onnx","json",5_000_000),
        };
        let model=local_file(Path::new(&model),MAX_MODEL,Some(model_ext))?;
        let labels=local_file(Path::new(&labels),labels_cap,Some(labels_ext))?;
        if values[2].is_none()&&!sha_matches(&model,BUNDLED_MODEL_SHA256)
            ||values[3].is_none()&&!sha_matches(&labels,BUNDLED_LABELS_SHA256){return Err(());}
        Ok(Some(Self {backend,python:py,helper,model,labels}))
    }
}
fn acceptable(s:&str,max:usize)->bool{
    !s.is_empty() && s.len()<=max && s.chars().all(|c|c.is_ascii_alphanumeric()||" _-.,()/:+'".contains(c))
}
fn decode(bytes:&[u8],duration:f64,backend:Backend)->Result<Inference,()>{
    let mut data:Inference=serde_json::from_slice(bytes).map_err(|_|())?;
    data.backend=backend;
    let label_limit=if backend==Backend::Clip{64}else{12};
    if !acceptable(&data.model,128)||data.sample_count==0||data.sample_count>4096
        ||data.windows.is_empty()||data.windows.len()>MAX_WINDOWS{return Err(());}
    let mut last=-1.;
    for w in &data.windows {
        if !w.start.is_finite()||!w.end.is_finite()||w.start<0.||w.end<=w.start||w.end>duration+0.05
            ||w.start<=last||w.labels.is_empty()||w.labels.len()>label_limit{return Err(());}
        last=w.start;
        let mut labels=std::collections::HashSet::new();
        for label in &w.labels {
            if !acceptable(&label.label,128)||!label.score.is_finite()||!(0.0..=1.0).contains(&label.score)
                ||!labels.insert(label.label.to_ascii_lowercase()){return Err(());}
        }
    }
    Ok(data)
}
async fn await_cancel(cancel:&AtomicBool){while !cancel.load(Ordering::Relaxed){sleep(Duration::from_millis(100)).await;}}

pub async fn infer(path:&Path,duration:f64,cancel:&AtomicBool)->Result<Result<Inference,&'static str>,String>{
    if cancel.load(Ordering::Relaxed){return Err(CANCELLED.into());}
    let config=match Config::load(){Ok(Some(c))=>c,Ok(None)=>return Ok(Err("not configured")),Err(())=>return Ok(Err("invalid or incomplete local configuration"))};
    let duration_arg=format!("{duration:.6}");
    let mut cmd=Command::new(&config.python);
    cmd.args(["-I","-B"]).arg(&config.helper).arg("--video").arg(path)
        .arg("--model").arg(&config.model).arg("--labels").arg(&config.labels).args(["--duration",&duration_arg,"--max-windows","24"]);
    // Do not pass API keys or broad application configuration, and never pass
    // the user's brief. Only the selected local original path is delivered.
    cmd.env_clear();
    for key in ["PATH","LD_LIBRARY_PATH","LANG","LC_ALL","SystemRoot"]{
        if let Some(value)=std::env::var_os(key){cmd.env(key,value);}
    }
    cmd.env("ORT_DISABLE_TELEMETRY","1").env("OMP_NUM_THREADS","2").env("TF_CPP_MIN_LOG_LEVEL","2");
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let task=async{
        let mut child=cmd.spawn().map_err(|_|"helper could not start")?;
        let output=child.stdout.take().ok_or("missing helper output")?;
        let mut bytes=Vec::new();
        output.take((MAX_OUTPUT+1) as u64).read_to_end(&mut bytes).await.map_err(|_|"helper output unreadable")?;
        if bytes.len()>MAX_OUTPUT{return Err("helper output exceeded limit");}
        let status=child.wait().await.map_err(|_|"helper process incomplete")?;
        if !status.success(){return Err("local helper or inference failed");}
        decode(&bytes,duration,config.backend).map_err(|_|"invalid helper observations")
    };
    tokio::select!{
        biased;
        _=await_cancel(cancel)=>Err(CANCELLED.into()),
        v=timeout(Duration::from_secs(95),task)=>Ok(v.unwrap_or(Err("local inference exceeded time limit"))),
    }
}

/// Numeric-only hypotheses for prospective displayed apertures. The helper
/// uses fixed local prompts and returns relative cosine margins, not action
/// probabilities or confirmation that a maneuver occurred.
#[derive(Clone,Debug,Serialize,PartialEq)]
pub struct CropProbe{pub id:u16,pub time:f64,pub rect:[f64;4]}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CropObservation{id:u16,time:f64,actual_time:f64,scores:[f64;6]}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CropProbeResponse{model:String,version:u8,activity:String,display_width:u32,display_height:u32,observations:Vec<CropObservation>}
pub fn crop_probe_available()->bool{
    Config::load().ok().flatten().is_some_and(|c|c.backend==Backend::Clip)
}
pub fn crop_activity(brief:&str)->Option<&'static str>{
    let labels=outdoor_activities(&normalized(brief));
    if labels.len()==1&&matches!(labels[0],"surfing"|"ice climbing"){Some(labels[0])}else if !labels.is_empty()&&labels.iter().all(|l|matches!(*l,"cycling"|"mountain biking")){Some("cycling")}else{None}
}
fn valid_crop_probes(frames:&[CropProbe],duration:f64)->bool{
    let mut ids=std::collections::HashSet::new();
    !frames.is_empty()&&frames.len()<=24&&duration.is_finite()&&(0.0..=300.).contains(&duration)
        &&frames.iter().all(|p|ids.insert(p.id)&&p.time.is_finite()&&p.time>=0.&&p.time<duration
            &&p.rect.iter().all(|v|v.is_finite()&&(0.0..=1.0).contains(v))
            &&p.rect[2]-p.rect[0]>=0.08&&p.rect[3]-p.rect[1]>=0.08)
}
fn decode_crop_response(bytes:&[u8],activity:&str,frames:&[CropProbe],aspect:f64,duration:f64)->Result<Vec<f64>,()>{
    if bytes.len()>64*1024||!aspect.is_finite()||aspect<=0.||!valid_crop_probes(frames,duration){return Err(())}
    let r:CropProbeResponse=serde_json::from_slice(bytes).map_err(|_|())?;
    if r.model!="tinyclip-vit8m-16-text3m-yfcc15m-int8-v1"||r.version!=1||r.activity!=activity
        ||!(1..=32768).contains(&r.display_width)||!(1..=32768).contains(&r.display_height)
        ||(r.display_width as f64/r.display_height as f64/aspect-1.).abs()>=0.025
        ||r.observations.len()!=frames.len(){return Err(())}
    let mut margins=Vec::with_capacity(frames.len());
    for (answer,probe) in r.observations.iter().zip(frames){
        if answer.id!=probe.id||!answer.time.is_finite()||(answer.time-probe.time).abs()>1e-6
            ||!answer.actual_time.is_finite()||answer.actual_time<0.||answer.actual_time>duration+0.02
            ||(answer.actual_time-probe.time).abs()>0.075||answer.scores.iter().any(|x|!x.is_finite()||!(-1.0..=1.0).contains(x)){return Err(())}
        let negative=answer.scores[1..].iter().copied().fold(-1.,f64::max);
        margins.push(answer.scores[0]-negative);
    }
    Ok(margins)
}
pub async fn infer_crop_probes(path:&Path,duration:f64,activity:&str,aspect:f64,frames:&[CropProbe],cancel:&AtomicBool)->Result<Result<Vec<f64>,&'static str>,String>{
    if cancel.load(Ordering::Relaxed){return Err(CANCELLED.into())}
    if !matches!(activity,"surfing"|"ice climbing"|"cycling")||!valid_crop_probes(frames,duration){return Ok(Err("invalid crop activity probes"))}
    let config=match Config::load(){Ok(Some(c)) if c.backend==Backend::Clip=>c,_=>return Ok(Err("local crop visual model unavailable"))};
    if !aspect.is_finite()||aspect<=0.{return Ok(Err("invalid crop display aspect"))}
    let original=path.to_owned();
    let before=match std::fs::symlink_metadata(&original){Ok(m) if m.file_type().is_file()=>m,_=>return Ok(Err("invalid original crop source"))};
    let path=match local_file(&original,200*1024*1024,None){Ok(p)=>p,Err(_)=>return Ok(Err("invalid original crop source"))};
    if !std::fs::symlink_metadata(&path).is_ok_and(|m|crate::native_original::same_identity(&before,&m)){return Ok(Err("original crop source changed"))}
    let request=serde_json::to_string(&serde_json::json!({"version":1,"activity":activity,"frames":frames})).map_err(|_|"Invalid local crop observations")?;
    if request.len()>16384{return Ok(Err("local crop request too large"))}
    let mut cmd=Command::new(&config.python);
    cmd.args(["-I","-B"]).arg(&config.helper).arg("--video").arg(&path).arg("--model").arg(&config.model).arg("--labels").arg(&config.labels)
        .arg("--duration").arg(format!("{duration:.6}")).arg("--crop-probe").arg(request);
    cmd.env_clear();
    for key in ["PATH","LD_LIBRARY_PATH","LANG","LC_ALL","SystemRoot"]{if let Some(v)=std::env::var_os(key){cmd.env(key,v);}}
    cmd.env("ORT_DISABLE_TELEMETRY","1").env("OMP_NUM_THREADS","2").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    #[cfg(unix)] cmd.process_group(0);
    let mut child=match cmd.spawn(){Ok(c)=>c,Err(_)=>return Ok(Err("crop visual helper could not start"))};
    let result={
        let task=async{
            let out=child.stdout.take().ok_or("missing crop visual helper output")?;
            let mut bytes=Vec::new();out.take((64*1024+1)as u64).read_to_end(&mut bytes).await.map_err(|_|"crop helper unreadable")?;
            if bytes.len()>64*1024{return Err("crop helper output exceeded limit")}
            if !child.wait().await.map_err(|_|"crop helper process incomplete")?.success(){return Err("crop helper inference unavailable")}
            decode_crop_response(&bytes,activity,frames,aspect,duration).map_err(|_|"invalid crop observations")
        };
        tokio::select!{biased;_=await_cancel(cancel)=>Err(CANCELLED.into()),v=timeout(Duration::from_secs(45),task)=>Ok(v.unwrap_or(Err("crop inference exceeded time limit")))}
    };
    // On cancellation, timeout, or a capped read, the unreaped child is
    // still our explicitly created process-group leader. Stop its decoder
    // children as well, and reap it before returning.
    terminate_crop_group(&mut child).await;
    if result.is_ok()&&(!std::fs::symlink_metadata(&original).is_ok_and(|m|crate::native_original::same_identity(&before,&m))
        ||!std::fs::symlink_metadata(&path).is_ok_and(|m|crate::native_original::same_identity(&before,&m))){
        return Ok(Err("original crop source changed during inference"))
    }
    result
}
async fn terminate_crop_group(child:&mut tokio::process::Child){
    if let Some(id)=child.id(){
        #[cfg(unix)] {
            if let Ok(pid)=i32::try_from(id){
                // The helper was started in a dedicated group (PGID=PID);
                // never target the application's own process group.
                if pid>1{unsafe{libc::kill(-pid,libc::SIGKILL);}}
            }
        }
        let _=child.start_kill();
        let _=timeout(Duration::from_secs(3),child.wait()).await;
    }
}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct CropEvidence{pub margin:f64,pub positive:usize,pub negative:usize}
impl CropEvidence{
    pub fn from_three(scores:&[f64])->Option<Self>{
        if scores.len()!=3||scores.iter().any(|s|!s.is_finite()){return None}
        let mut v=scores.to_vec();v.sort_by(f64::total_cmp);
        Some(Self{margin:v[1],positive:v.iter().filter(|&&x|x>=0.015).count(),negative:v.iter().filter(|&&x|x<=-0.015).count()})
    }
    pub fn corroborated(self)->bool{self.positive>=2}
    pub fn competing(self)->bool{self.negative>=2}
}
fn tokens(s:&str)->Vec<String>{
    s.split(|c:char|!c.is_alphanumeric()).filter(|s|!s.is_empty()).map(str::to_ascii_lowercase).collect()
}
fn normalized(s:&str)->String{tokens(s).join(" ")}
fn phrase(hay:&str,needle:&str)->bool{
    let h=format!(" {} ",hay);let n=format!(" {} ",needle);h.contains(&n)
}
const BIRTHDAY_CUES:&[(&str,f64)]=&[
    ("blowing out candles",1.),("blowing candles",1.),("eating cake",1.),
    ("making a cake",0.78),("decorating a cake",0.78),("cutting cake",1.),("sharing cake",1.),
    ("birthday party",1.),("opening present",0.9),("opening presents",0.9),("opening gifts",0.9),
    ("clapping",0.66),("hugging",0.60),("singing",0.58),("celebrating",0.7),
    ("lighting candle",0.85),("lighting candles",0.85),("tasting food",0.66),
    ("birthday cake",0.68),("family gathering",0.65),("group portrait",0.55),
];
const GENERIC:&[&str]=&["a","an","the","this","that","my","our","your","me","make","create","edit","cut","clip","clips","video","videos","footage","short","shorter","shorten","trim","montage","reel","highlight","highlights","cinematic","movie","please","beautiful","best","good","great","with","and","from","for","of","to","in","on","using","it","uploaded","imported","existing","recording","keep","full","length","uncut","entire"];
fn brief_terms(brief:&str)->(String,Vec<String>,bool){
    let words=tokens(brief);let birthday=words.iter().any(|s|s=="birthday");
    let specific=words.iter().filter(|w|w.len()>2&&!GENERIC.contains(&w.as_str())&&w.as_str()!="birthday").cloned().collect();
    (words.join(" "),specific,birthday)
}
fn affinity(label:&str,brief:&str,specific:&[String],birthday:bool)->f64{
    let label=normalized(label);
    if phrase(brief,&label){return 1.;}
    // The generic visual animal cue is context only, not species identity.
    if label=="animal"&&["animals","wildlife","bison","wisent","cattle","cows","elephant","elephants","zebra","zebras","giraffe","giraffes"].iter().any(|word|phrase(brief,word)){return 0.82;}
    if birthday {
        let best=BIRTHDAY_CUES.iter().filter(|(cue,_)|phrase(&label,cue)).map(|(_,w)|*w).fold(0.,f64::max);
        if best>0.{return best;}
    }
    let label_words=tokens(&label);
    let hits=specific.iter().filter(|w|label_words.contains(w)).count();
    if hits>0{return if hits>=2{0.95}else{0.72};}
    if specific.is_empty()&&!birthday{0.35}else{0.}
}
// Visual activity aliases are deliberately separate from the temporal
// action backend. "Ice" or "mountains" alone are scenery, not an action
// request; a generic person or an empty landscape never proves an activity.
const OUTDOOR_ACTIVITIES:&[(&str,&[&str])]=&[
    ("ice climbing",&["ice climbing","ice climb","ice climber","climbing ice","frozen waterfall climbing"]),
    ("rock climbing",&["rock climbing","rock climb","rock climber","climbing rocks","bouldering"]),
    ("mountaineering",&["mountaineering","mountaineer","alpinism","alpine climbing"]),
    ("hiking",&["hiking","hike","hiker","trekking","trek","backpacking"]),
    ("cycling",&["cycling","cyclist","bicycling","bicycle ride","bike riding"]),
    ("mountain biking",&["mountain biking","mountain bike","mountainbike","mountainbiking","mtb"]),
    ("trail running",&["trail running","trail runner","trail run"]),
    ("running",&["running","runner","jogging","jog","sprinting"]),
    ("skiing",&["skiing","skier","ski"]),
    ("snowboarding",&["snowboarding","snowboard","snowboarder"]),
    ("kayaking",&["kayaking","kayak","kayaker"]),
    ("surfing",&["surfing","surfer","surf"]),
];
fn outdoor_activities(brief:&str)->Vec<&'static str>{
    let mut labels:Vec<_>=OUTDOOR_ACTIVITIES.iter()
        .filter(|(_,cues)|cues.iter().any(|cue|phrase(brief,cue)))
        .map(|(label,_)|*label).collect();
    // More specific requests trump overlapping generic variants.
    if labels.contains(&"trail running"){labels.retain(|l|*l!="running");}
    // An explicit generic climbing clause must remain in a mixed-activity
    // brief. Do not let the cycling detector become a global route simply
    // because mountain biking was more specifically named. Preserve specific
    // climbing variants when they were explicitly requested, however.
    if !labels.iter().any(|l|matches!(*l,"ice climbing"|"rock climbing"|"mountaineering"))
        &&["climbing","climb","climber"].iter().any(|cue|phrase(brief,cue)) {
        labels.extend(["ice climbing","rock climbing","mountaineering"]);
    }
    if labels.is_empty()&&["outdoor adventure","outdoor adventures","outdoor action","adventure sports","outdoor sports","adventure video","adventure montage","adventure film"].iter().any(|cue|phrase(brief,cue)){
        labels.extend(OUTDOOR_ACTIVITIES.iter().map(|(label,_)|*label));
    }
    labels
}
fn scoped_activity_negation(brief:&str)->bool{
    ["no","without","avoid","exclude"].iter().any(|prefix|["surf","surfing","surfers","surfboard","cycling","biking","bicycles","mountain biking","mountainbike","mountainbiking","bikes","bicycle","climbing","ice climbing","hiking","running","skiing","snowboarding","kayaking"].iter().any(|word|phrase(brief,&format!("{prefix} {word}"))))
}
/// Source titles are untrusted display metadata. For a requested outdoor
/// activity only, a unique fixed title token may route a local equipment
/// detector. It is not evidence of a subject, action, or crop safety; the
/// downstream exact dense detector must establish positive geometry.
pub fn scoped_equipment_route(brief:&str,title:&str)->Option<(crate::detection::SubjectClass,Option<crate::detection::SubjectClass>)>{
    use crate::detection::SubjectClass;
    if title.len()>512{return None}
    let brief=normalized(brief);let label=normalized(title);let outdoors=outdoor_activities(&brief);
    if scoped_activity_negation(&brief){return None}
    if ["birthday","crowd","group","herd","family gathering","no rider","without rider"].iter().any(|p|phrase(&brief,p)){return None}
    let excluded=|words:&[&str]|["no","without","avoid","exclude"].iter().any(|prefix|words.iter().any(|word|phrase(&brief,&format!("{prefix} {word}"))));
    let surf=!excluded(&["surf","surfing","surfers","surfboard"])&&outdoors.contains(&"surfing")&&["surf","surfing","surfer","surfboard"].iter().any(|p|phrase(&label,p));
    let bike=!excluded(&["cycling","biking","bicycles","mountain biking","mountainbike","mountainbiking","bikes","bicycle"])&&(outdoors.contains(&"cycling")||outdoors.contains(&"mountain biking"))&&["cycling","cyclist","mountain bike","mountain biking","mountainbike","mountainbiking","dirt jump biking","dirt jump cycling","dirt biking","bicycle","bmx"].iter().any(|p|phrase(&label,p));
    match(surf,bike){(true,false)=>Some((SubjectClass::Person,Some(SubjectClass::Surfboard))),(false,true)=>Some((SubjectClass::Person,Some(SubjectClass::Bicycle))),_=>None}
}
/// Pexels' API presents a generic display title, but its already validated
/// public video page may have an ASCII descriptive slug. Parse only that
/// fixed host/path/ID pattern locally; never retrieve the page or send the
/// title/slug to any model. Other reviewed sources have bounded titles.
pub fn scoped_source_equipment_route(brief:&str,p:&crate::sources::Provenance)->Option<(crate::detection::SubjectClass,Option<crate::detection::SubjectClass>)>{
    if let Some(id)=p.source_id.strip_prefix("pexels:"){
        if id.parse::<u64>().ok().filter(|&n|n>0).is_none(){return None}
        let page=crate::sources::https_host(&p.page,"www.pexels.com")?;
        let slug=page.path().strip_prefix("/video/")?.trim_end_matches('/');
        if slug.len()>256||!slug.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'){return None}
        let prefix=slug.strip_suffix(id)?.strip_suffix('-')?;
        return scoped_equipment_route(brief,prefix);
    }
    scoped_equipment_route(brief,&p.title)
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ScopedRouteConflict{None,GenericPerson,Hard}
/// A broad explicit outdoor topic may ask for several human activities.
/// No title token alone expands an unrelated or explicitly excluded brief.
pub fn scoped_broad_outdoor_request(brief:&str)->bool{
    let text=normalized(brief);
    !scoped_activity_negation(&text)&&outdoor_activities(&text).len()>1
}
/// A controlled local visual label may suggest which fixed detector to
/// run on an exact montage window. It never proves identity or activity.
pub fn scoped_crop_hint(brief:&str,report:Option<&Report>,start:f64,end:f64)->Option<(crate::detection::SubjectClass,Option<crate::detection::SubjectClass>)>{
    use crate::detection::{class_for_brief,companion_for_brief,SubjectClass};
    if !start.is_finite()||!end.is_finite()||start<0.||end<=start{return None}
    let brief=normalized(brief);
    if scoped_activity_negation(&brief)||["birthday","crowd","group","herd","family gathering"].iter().any(|p|phrase(&brief,p)){return None}
    let outdoors=outdoor_activities(&brief);
    let hint=|label:&str|{
        let class=class_for_brief(label)?;
        (class!=SubjectClass::Bovine).then_some((class,companion_for_brief(label)))
    };
    if outdoors.len()<=1{
        if let Some(explicit)=hint(&brief){return Some(explicit)}
    }
    // For a heterogeneous topic, require a relevant accepted local
    // hypothesis overlapping the chosen source window. Do not read
    // arbitrary source titles or pass text to the detector.
    let Some(Report::Inferred{backend:Backend::Clip,evidence,..})=report else{return None};
    scoped_crop_hint_from_evidence(&brief,&outdoors,evidence,start,end)
}
fn scoped_crop_hint_from_evidence(brief:&str,outdoors:&[&str],evidence:&[Observed],start:f64,end:f64)->Option<(crate::detection::SubjectClass,Option<crate::detection::SubjectClass>)>{
    use crate::detection::{class_for_brief,companion_for_brief,SubjectClass};
    if !start.is_finite()||!end.is_finite()||start<0.||end<=start||outdoors.is_empty(){return None}
    if scoped_activity_negation(brief)||["birthday","crowd","group","herd","family gathering"].iter().any(|p|phrase(brief,p)){return None}
    let hint=|label:&str|{let class=class_for_brief(label)?;(class!=SubjectClass::Bovine).then_some((class,companion_for_brief(label)))};
    let mut result=None;
    for e in evidence{
        let label=normalized(&e.label);
        if !e.used||!outdoors.contains(&label.as_str())||!e.start.is_finite()||!e.end.is_finite(){continue}
        let overlap=(end.min(e.end)-start.max(e.start)).max(0.);
        if overlap<(0.60_f64.max((end-start)*0.25)){continue}
        let Some(h)=hint(&label)else{continue};
        if result.is_some_and(|old|old!=h){return None}
        result=Some(h);
    }
    result
}
fn absent_or_distant_subject(label:&str)->bool{
    matches!(label,"empty rocky terrain"|"empty snowy landscape"|"distant person landscape")
}
fn outdoor_scene(label:&str)->bool{
    matches!(label,"mountain landscape"|"forest"|"beach"|"water"|"road travel"|"person outdoors")
}
fn clip_affinity(label:&str,brief:&str,specific:&[String],birthday:bool,outdoors:&[&str])->f64{
    let label=normalized(label);
    if outdoors.is_empty(){return affinity(&label,brief,specific,birthday);}
    if absent_or_distant_subject(&label){return 0.;}
    if outdoors.contains(&label.as_str()){return 1.;}
    // Related scenery/visible person can support a genuine visual peak,
    // but remain context and can never qualify as a protected action cue.
    if outdoor_scene(&label){return 0.62;}
    if OUTDOOR_ACTIVITIES.iter().any(|(x,_)|*x==label){return 0.;}
    affinity(&label,brief,specific,birthday)
}
fn visual_context(label:&str)->bool{
    matches!(normalized(label).as_str(),"birthday party"|"birthday cake"|"family gathering"|"group portrait"|"sports event"|"mountain landscape"|"forest"|"beach"|"water"|"building"|"animal"|"car"|"motorcycle"|"city street"|"road travel"|"food on table"|"person outdoors"|"empty rocky terrain"|"empty snowy landscape"|"distant person landscape")
}
fn visual_neutral(label:&str)->bool{
    matches!(normalized(label).as_str(),"abstract pattern"|"blank frame"|"text or screen"|"empty indoor room")
}
#[derive(Clone,Copy)]
struct TemporalProfile{median:f64,upper:f64,peak:f64}
fn clip_profiles(windows:&[Window])->HashMap<String,TemporalProfile>{
    let mut by_label:HashMap<String,Vec<f64>>=HashMap::new();
    let mut valid_windows=0;
    for w in windows{
        let top=w.labels.iter().map(|l|l.score).fold(0.,f64::max);
        let neutral=w.labels.iter().filter(|l|visual_neutral(&l.label)).map(|l|l.score).fold(0.,f64::max);
        if neutral>=0.15||neutral>=top*0.8{continue;}
        valid_windows+=1;
        for l in &w.labels{by_label.entry(normalized(&l.label)).or_default().push(l.score);}
    }
    by_label.into_iter().filter_map(|(label,mut values)|{
        // Do not infer a low baseline from omitted labels. Full fixed label
        // coverage is required for temporal comparison.
        if values.len()!=valid_windows||values.len()<3{return None;}
        values.sort_by(f64::total_cmp);
        let n=values.len();
        let median=(values[(n-1)/2]+values[n/2])*0.5;
        let upper=values[((n-1)*3+3)/4];
        let peak=values[n-1];
        Some((label,TemporalProfile{median,upper,peak}))
    }).collect()
}
pub struct Ranked {
    pub values:Vec<f64>, pub protected:Vec<(u32,u32,f64)>, pub report:Report,
    /// Positive similarity support only for requested outdoor activity
    /// hypotheses, on the same grid as values. Empty when not applicable;
    /// zero is lack of accepted support, not evidence that a person is absent.
    pub subject_support:Vec<f64>,
    pub activity_spans:Vec<(u32,u32,f64)>,
    // Only locally accepted, brief-relevant action hypotheses, before the
    // user-facing report is truncated to six high-scoring observations.
    scoped_activity_evidence:Vec<Observed>,
}
impl Ranked {
    /// Unlike the display hint, this distinguishes absent evidence from
    /// any contradictory accepted visual activity over the exact interval.
    pub fn scoped_route_conflicts(&self,brief:&str,start:f64,end:f64,route:(crate::detection::SubjectClass,Option<crate::detection::SubjectClass>))->bool{
        self.scoped_route_conflict_level(brief,start,end,route)!=ScopedRouteConflict::None
    }
    pub fn scoped_route_conflict_level(&self,brief:&str,start:f64,end:f64,route:(crate::detection::SubjectClass,Option<crate::detection::SubjectClass>))->ScopedRouteConflict{
        use crate::detection::SubjectClass;
        if !start.is_finite()||!end.is_finite()||start<0.||end<=start{return ScopedRouteConflict::Hard}
        let text=normalized(brief);let outdoors=outdoor_activities(&text);
        if scoped_activity_negation(&text){return ScopedRouteConflict::Hard}
        let mut result=ScopedRouteConflict::None;
        for e in &self.scoped_activity_evidence{
            let label=normalized(&e.label);let overlap=(end.min(e.end)-start.max(e.start)).max(0.);
            if !e.used||!outdoors.contains(&label.as_str())||overlap<0.60_f64.max((end-start)*0.25){continue}
            let hint=crate::detection::class_for_brief(&label).map(|class|(class,crate::detection::companion_for_brief(&label)));
            if hint==Some(route){continue}
            if route.0==SubjectClass::Person&&route.1.is_some()&&hint==Some((SubjectClass::Person,None)){result=ScopedRouteConflict::GenericPerson;}
            else{return ScopedRouteConflict::Hard}
        }
        result
    }
    /// Exact accepted local activity evidence only, never a title or
    /// explicit-topic fallback. Used for independent split reframing.
    pub fn scoped_local_hint(&self,brief:&str,start:f64,end:f64)->Option<(crate::detection::SubjectClass,Option<crate::detection::SubjectClass>)>{
        let text=normalized(brief);let outdoors=outdoor_activities(&text);
        scoped_crop_hint_from_evidence(&text,&outdoors,&self.scoped_activity_evidence,start,end)
    }
    pub fn scoped_hint(&self,brief:&str,start:f64,end:f64)->Option<(crate::detection::SubjectClass,Option<crate::detection::SubjectClass>)>{
        let text=normalized(brief);
        let outdoors=outdoor_activities(&text);
        // Use the complete accepted activity evidence for a heterogeneous
        // source. The shortened display report is not an analysis boundary.
        if outdoors.len()>1{return scoped_crop_hint_from_evidence(&text,&outdoors,&self.scoped_activity_evidence,start,end)}
        scoped_crop_hint(brief,Some(&self.report),start,end)
    }
}
pub fn rank(base:&[f64],duration:f64,source:u32,brief:&str,data:Inference)->Ranked{
    let (brief,specific,birthday)=brief_terms(brief);
    let is_specific=!specific.is_empty()||birthday;
    let backend=data.backend;
    let outdoors=if backend==Backend::Clip{outdoor_activities(&brief)}else{Vec::new()};
    let relevant_affinity=|label:&str|if backend==Backend::Clip{clip_affinity(label,&brief,&specific,birthday,&outdoors)}else{affinity(label,&brief,&specific,birthday)};
    let profiles=if backend==Backend::Clip{clip_profiles(&data.windows)}else{HashMap::new()};
    let mut matches=Vec::new();
    let mut observed_counts:HashMap<String,usize>=HashMap::new();
    for w in &data.windows{
        let top=w.labels.iter().map(|label|label.score).fold(0.,f64::max);
        let best=w.labels.iter().filter_map(|label|{
            let a=relevant_affinity(&label.label);
            // Broad birthday-adjacent behavior (e.g. singing or hugging)
            // is less diagnostic than a direct cake/candle/action cue.
            // Demand stronger evidence instead of treating every weak
            // classifier guess as a relevant event.
            let evidence=match backend{
                Backend::Action=>{
                    let floor=if !is_specific{0.20}else if a>=0.78{0.045}else{0.12_f64.max(top*0.55)};
                    if a>0.&&label.score>=floor{Some(a*label.score)}else{None}
                },
                Backend::Clip=>{
                    // Relative similarities only compare hypotheses within an
                    // observation. Don't treat them as calibrated probabilities.
                    // Require a specific requested cue, and separation from the
                    // competing non-relevant visual hypotheses.
                    let negative=w.labels.iter().filter(|l|relevant_affinity(&l.label)==0.).map(|l|l.score).fold(0.,f64::max);
                    let has_negative=w.labels.iter().any(|l|relevant_affinity(&l.label)==0.);
                    let margin=label.score-negative;
                    let context=visual_context(&label.label);
                    let (floor,top_fraction,margin_floor)=if context||a<0.78{(0.12,0.75,0.035)}else{(0.045,0.15,0.020)};
                    let neutral=w.labels.iter().filter(|l|visual_neutral(&l.label)).map(|l|l.score).fold(0.,f64::max);
                    // Keep neutral/graphic frames out even when a visually
                    // adjacent action label happens to spike.
                    let distant=w.labels.iter().filter(|l|absent_or_distant_subject(&normalized(&l.label))).map(|l|l.score).fold(0.,f64::max);
                    let subject=w.labels.iter().filter(|l|outdoors.contains(&normalized(&l.label).as_str())||normalized(&l.label)=="person outdoors").map(|l|l.score).fold(0.,f64::max);
                    // Absence/distance is itself a model hypothesis, not a
                    // negative human detector. Only veto on a strong lead;
                    // a requested foreground activity can still win.
                    let subject_ok=outdoors.is_empty()||distant<0.12||distant<subject*1.4;
                    let neutral_ok=neutral<0.15&&neutral<top*0.8&&subject_ok;
                    let direct=if is_specific&&a>=0.60&&has_negative&&neutral_ok&&label.score>=floor&&label.score>=top*top_fraction
                        &&margin>=margin_floor&&label.score>=negative*1.4 {
                        let relative=(margin*4.).clamp(0.,1.);
                        a*if context||a<0.78{relative*0.12}else{relative*0.75+0.09}
                    }else{0.};
                    // In a brief-relevant scene, individual visual hypotheses
                    // can be weak in absolute terms yet peak distinctly
                    // relative to themselves elsewhere in the *same* video.
                    // This is a temporal salience hint, not action detection.
                    let scene=w.labels.iter().filter(|l|visual_context(&l.label)&&relevant_affinity(&l.label)>=0.60)
                        .map(|l|l.score).fold(0.,f64::max);
                    let rare=if is_specific&&a>=0.60&&!context&&neutral_ok&&has_negative&&scene>=0.07&&scene>=negative*0.65 {
                        if let Some(p)=profiles.get(&normalized(&label.label)){
                            let rise=label.score-p.median;
                            if label.score>=0.025&&rise>=0.012&&label.score>=p.median*1.45
                                &&label.score>=p.upper&&label.score>=p.peak*0.80&&p.peak-p.median>=0.02{
                                a*(0.18+rise*4.+(rise/(p.median+0.025))*0.18).clamp(0.,0.75)
                            }else{0.}
                        }else{0.}
                    }else{0.};
                    let value=direct.max(rare);
                    if value>0.{Some(value)}else{None}
                },
            };
            evidence.map(|v|(label,v))
        }).max_by(|a,b|a.1.total_cmp(&b.1));
        if let Some((l,v))=best{
            *observed_counts.entry(l.label.to_ascii_lowercase()).or_default()+=1;
            matches.push((w,l,v));
        }
    }
    let mut weights=vec![0.0_f64;base.len()];
    let mut subject_support=if outdoors.is_empty(){Vec::new()}else{vec![0.0_f64;base.len()]};
    let mut protected=Vec::new();let mut activity_spans=Vec::new();
    let mut evidence=Vec::<Observed>::new();
    for (window,label,relevance) in &matches{
        // Confidence is the model's score, not a verified occurrence. A
        // strong observed relevant class may outweigh pixel movement.
        let rarity=1./(observed_counts[&label.label.to_ascii_lowercase()] as f64).sqrt();
        let strength=(relevance*if is_specific{3.}else{1.8}).clamp(0.,1.);
        let selection=strength*(0.85+0.15*rarity);
        for (i,v) in weights.iter_mut().enumerate(){
            let t=(i as f64+0.5)*duration/base.len() as f64;
            if t>=window.start&&t<=window.end{
                *v=v.max(selection);
                if outdoors.contains(&normalized(&label.label).as_str()){
                    subject_support[i]=subject_support[i].max(selection);
                }
            }
        }
        let lo=(window.start/duration*source as f64).floor() as u32;
        let hi=(window.end/duration*source as f64).ceil().min(source as f64) as u32;
        if strength>=0.30&&hi>lo&&outdoors.contains(&normalized(&label.label).as_str()){activity_spans.push((lo,hi,selection));}
        if strength>=0.30&&hi>lo&&(outdoors.is_empty()||!visual_context(&label.label)){
            protected.push((lo,hi,strength));
        }
        evidence.push(Observed{start:window.start,end:window.end,label:label.label.clone(),score:label.score,used:true});
    }
    // Preserve poorly lit/empty source rejection; do not invent an action
    // in a pixel region without overlap with a validated observed window.
    let values=base.iter().zip(weights).map(|(&x,w)|{
        (x+(1.-x)*w*0.92*(0.30+0.70*x)).clamp(0.,1.)
    }).collect();
    if evidence.is_empty() {
        for w in &data.windows {
            if let Some(label)=w.labels.iter().max_by(|a,b|a.score.total_cmp(&b.score)){
                evidence.push(Observed{start:w.start,end:w.end,label:label.label.clone(),score:label.score,used:false});
            }
        }
    }
    let scoped_activity_evidence=if backend==Backend::Clip{evidence.iter().filter(|e|e.used&&outdoors.contains(&normalized(&e.label).as_str())).cloned().collect()}else{Vec::new()};
    evidence.sort_by(|a,b|b.score.total_cmp(&a.score));evidence.truncate(6);evidence.sort_by(|a,b|a.start.total_cmp(&b.start));
    Ranked{values,protected,subject_support,activity_spans,scoped_activity_evidence,report:Report::Inferred{backend,model:data.model,windows:data.windows.len(),sampled_frames:data.sample_count,relevant:matches.len(),evidence}}
}

#[cfg(test)]
mod tests {
 use super::*;
 #[test]fn scoped_crop_hint_is_conservative_and_source_window_specific(){
    use crate::detection::SubjectClass;
    assert_eq!(scoped_crop_hint("surfing",None,0.,5.),Some((SubjectClass::Person,Some(SubjectClass::Surfboard))));
    assert_eq!(scoped_crop_hint("Outdoor adventures",None,0.,5.),None);
    assert_eq!(scoped_crop_hint("birthday group",None,0.,5.),None);
    let mk=|label:&str,start:f64,end:f64,used:bool|Observed{label:label.into(),start,end,score:0.3,used};
    let report=|evidence|Report::Inferred{backend:Backend::Clip,model:"fixture".into(),windows:3,sampled_frames:6,relevant:1,evidence};
    let r=report(vec![mk("surfing",10.,15.,true),mk("ice climbing",0.,5.,true),mk("cycling",10.,15.,false)]);
    assert_eq!(scoped_crop_hint("Outdoor adventures",Some(&r),10.,15.),Some((SubjectClass::Person,Some(SubjectClass::Surfboard))));
    assert_eq!(scoped_crop_hint("Outdoor adventures",Some(&r),20.,25.),None);
    let conflict=report(vec![mk("surfing",0.,5.,true),mk("cycling",0.,5.,true)]);
    assert_eq!(scoped_crop_hint("Outdoor adventures",Some(&conflict),0.,5.),None);
 }
 #[test]fn untrusted_source_title_can_only_route_fixed_detector_for_matching_topic(){
    use crate::detection::SubjectClass;
    assert_eq!(scoped_equipment_route("Outdoor adventures","UCF Surf Team"),Some((SubjectClass::Person,Some(SubjectClass::Surfboard))));
    assert_eq!(scoped_equipment_route("Outdoor adventures","Dirt jump biking"),Some((SubjectClass::Person,Some(SubjectClass::Bicycle))));
    assert_eq!(scoped_equipment_route("mountain biking","surf competition"),None);
    assert_eq!(scoped_equipment_route("Outdoor climbing and mountain biking","Long manuals on a mountainbike"),Some((SubjectClass::Person,Some(SubjectClass::Bicycle))));
    assert_eq!(scoped_equipment_route("Outdoor adventures","Surfing and mountain biking"),None);
    assert_eq!(scoped_equipment_route("birthday","surf competition"),None);
    assert_eq!(scoped_equipment_route("Outdoor adventures group","surf competition"),None);
    assert_eq!(scoped_equipment_route("Outdoor adventures no surfing","surf competition"),None);
    assert_eq!(scoped_equipment_route("Outdoor adventures avoid mountain biking","dirt biking"),None);
    assert_eq!(scoped_equipment_route("Outdoor adventures avoid mountainbike","Long manuals on a mountainbike"),None);
    let mut p=crate::sources::Provenance{source_id:"pexels:123".into(),title:"Pexels video 123".into(),author:"fixture".into(),page:"https://www.pexels.com/video/surfing-waves-123/".into(),license:"Pexels License".into(),license_url:"https://www.pexels.com/license/".into()};
    assert_eq!(scoped_source_equipment_route("Outdoor adventures",&p),Some((SubjectClass::Person,Some(SubjectClass::Surfboard))));
    p.page="https://example.invalid/video/surfing-waves-123/".into();assert_eq!(scoped_source_equipment_route("Outdoor adventures",&p),None);
    p.page="https://www.pexels.com/video/123/".into();assert_eq!(scoped_source_equipment_route("Outdoor adventures",&p),None);

 }
 #[test]fn scoped_full_ranked_evidence_not_display_report(){
    use crate::detection::SubjectClass;
    let ranked=Ranked{values:vec![0.5],protected:vec![],subject_support:vec![],activity_spans:vec![],report:Report::Inferred{backend:Backend::Clip,model:"fixture".into(),windows:8,sampled_frames:16,relevant:7,evidence:vec![]},scoped_activity_evidence:vec![Observed{start:0.,end:4.,label:"ice climbing".into(),score:0.3,used:true}]};
    assert_eq!(scoped_crop_hint("Outdoor adventures",Some(&ranked.report),0.,2.5),None);
    assert_eq!(ranked.scoped_hint("Outdoor adventures",0.,2.5),Some((SubjectClass::Person,None)));
    assert_eq!(ranked.scoped_hint("Outdoor adventures",10.,12.5),None);
    assert!(ranked.scoped_route_conflicts("Outdoor adventures",0.,2.5,(SubjectClass::Person,Some(SubjectClass::Surfboard))));
    assert_eq!(ranked.scoped_route_conflict_level("Outdoor adventures",0.,2.5,(SubjectClass::Person,Some(SubjectClass::Surfboard))),ScopedRouteConflict::GenericPerson);
    assert_eq!(ranked.scoped_route_conflict_level("Outdoor adventures",10.,12.5,(SubjectClass::Person,Some(SubjectClass::Surfboard))),ScopedRouteConflict::None);
    assert_eq!(ranked.scoped_route_conflict_level("Outdoor adventures no surfing",10.,12.5,(SubjectClass::Person,Some(SubjectClass::Surfboard))),ScopedRouteConflict::Hard);

    assert!(!ranked.scoped_route_conflicts("Outdoor adventures",10.,12.5,(SubjectClass::Person,Some(SubjectClass::Surfboard))));

 }
 #[cfg(target_os="linux")]
 #[tokio::test]
 async fn cancelled_crop_helper_terminates_its_decoder_group(){
   use tokio::io::{AsyncBufReadExt,BufReader};
   let mut command=Command::new("/bin/sh");
   command.args(["-c","sleep 30 & echo $!; wait"]).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true).process_group(0);
   let mut child=command.spawn().unwrap();
   let mut reader=BufReader::new(child.stdout.take().unwrap());
   let mut line=String::new();
   timeout(Duration::from_secs(2),reader.read_line(&mut line)).await.unwrap().unwrap();
   let pid:u32=line.trim().parse().unwrap();
   terminate_crop_group(&mut child).await;
   assert!(child.id().is_none());
   let proc=std::path::PathBuf::from(format!("/proc/{pid}/stat"));
   for _ in 0..20{
       if std::fs::read_to_string(&proc).ok().is_none_or(|s|s.rsplit_once(") ").is_some_and(|(_,fields)|fields.starts_with("Z "))){return}
       sleep(Duration::from_millis(25)).await;
   }
   panic!("crop decoder survived its cancelled process group");
 }
 #[test]
 fn crop_probe_correlates_numeric_request_and_fixed_margins(){
   let frames=vec![CropProbe{id:1,time:1.0,rect:[0.2,0.0,0.51640625,1.0]}];
   let mut j=serde_json::json!({"model":"tinyclip-vit8m-16-text3m-yfcc15m-int8-v1","version":1,"activity":"surfing","display_width":1280,"display_height":720,"observations":[{"id":1,"time":1.0,"actual_time":1.033,"scores":[0.2,0.14,0.15,0.12,0.13,0.12]}]});
   let decode=|j:&serde_json::Value|decode_crop_response(&serde_json::to_vec(j).unwrap(),"surfing",&frames,16./9.,10.);
   assert!((decode(&j).unwrap()[0]-0.05).abs()<1e-9);
   j["observations"][0]["id"]=2.into();assert!(decode(&j).is_err());
   j["observations"][0]["id"]=1.into();j["observations"][0]["actual_time"]=1.4.into();assert!(decode(&j).is_err());
   j["observations"][0]["actual_time"]=1.033.into();j["observations"][0]["scores"][2]=1.5.into();assert!(decode(&j).is_err());
   assert!(CropEvidence::from_three(&[0.025,0.030,-0.005]).unwrap().corroborated());
   assert!(CropEvidence::from_three(&[-0.03,0.002,-0.02]).unwrap().competing());
   assert!(!CropEvidence::from_three(&[0.2,0.001,-0.005]).unwrap().corroborated());
   assert_eq!(crop_activity("surfing at the beach"),Some("surfing"));assert_eq!(crop_activity("ice climbing expedition"),Some("ice climbing"));
   assert_eq!(crop_activity("hiking and surfing"),None);assert_eq!(crop_activity("generic sports"),None);
 }
 #[test]
 fn strict_observations_and_bounds(){
   let ok=br#"{"model":"movinet-a0","sample_count":12,"windows":[{"start":0,"end":2,"labels":[{"label":"blowing out candles","score":0.4}]}]}"#;
   assert!(decode(ok,2.,Backend::Action).is_ok());assert!(decode(ok,1.,Backend::Action).is_err());
   let mut j:serde_json::Value=serde_json::from_slice(ok).unwrap();j["windows"][0]["labels"][0]["score"]=2.into();
   assert!(decode(&serde_json::to_vec(&j).unwrap(),2.,Backend::Action).is_err());
   j["windows"][0]["labels"][0]["score"]=0.4.into();j["windows"][0]["labels"][0]["label"]="Injected\nmessage".into();
   assert!(decode(&serde_json::to_vec(&j).unwrap(),2.,Backend::Action).is_err());
 }
 #[test]
 fn actual_labels_rank_brief_without_faking_semantics(){
   let base=vec![0.6;40];let data=Inference{backend:Backend::Action,model:"test".into(),sample_count:16,windows:vec![
       Window{start:0.,end:4.,labels:vec![Label{label:"dribbling basketball".into(),score:0.8}]},
       Window{start:8.,end:12.,labels:vec![Label{label:"blowing out candles".into(),score:0.4}]},
   ]};
   let r=rank(&base,20.,600,"Edit this birthday video",data);
   assert!(r.values[19]>r.values[1]+0.2);assert_eq!(r.values[1],base[1]);assert_eq!(r.protected.len(),1);
   assert_eq!(r.protected[0].0,240);assert_eq!(r.protected[0].1,360);
 }
 #[test]
 fn clip_requires_relative_visual_evidence(){
   let base=vec![0.5;20];
   let data=Inference{backend:Backend::Clip,model:"test-clip".into(),sample_count:12,windows:vec![
       Window{start:0.,end:4.,labels:vec![Label{label:"playing basketball".into(),score:0.70}, Label{label:"cutting cake".into(),score:0.69}]},
       Window{start:8.,end:12.,labels:vec![Label{label:"cutting cake".into(),score:0.75}, Label{label:"empty room".into(),score:0.50}]},
       Window{start:12.,end:16.,labels:vec![Label{label:"cutting cake".into(),score:0.80}]},
   ]};
   let r=rank(&base,20.,600,"Edit this birthday video",data.clone());
   assert_eq!(r.values[0],base[0]); assert!(r.values[9]>base[9]); assert_eq!(r.values[13],base[13]);
   assert_eq!(r.protected.len(),1);
   assert!(r.report.messages()[0].contains("relative visual hypotheses"));
   let generic=rank(&base,20.,600,"Edit this video",data);
   assert_eq!(generic.values,base);
 }

 #[test]
 fn relative_peaks_keep_distinct_actions_under_dominant_context(){
   let base=vec![0.5;40];
   // Both specific hypotheses peak at different times but remain weaker
   // than a standing-person distractor. One graphic-style window has an
   // even larger false event score and must not receive an action boost.
   let values=[(0.020,0.020,0.24,0.22,0.01),(0.090,0.022,0.26,0.21,0.01),(0.023,0.020,0.27,0.20,0.02),(0.025,0.095,0.27,0.24,0.01),(0.100,0.100,0.08,0.10,0.60)];
   let windows=values.iter().enumerate().map(|(i,(a,b,scene,other,blank))|Window{
       start:(i*4)as f64,end:((i+1)*4)as f64,
       labels:vec![Label{label:"cutting cake".into(),score:*a},Label{label:"sharing cake".into(),score:*b},
         Label{label:"family gathering".into(),score:*scene},Label{label:"person standing".into(),score:*other},Label{label:"blank frame".into(),score:*blank}],
   }).collect();
   let data=Inference{model:"test-clip".into(),backend:Backend::Clip,sample_count:30,windows};
   let r=rank(&base,20.,600,"Edit birthday video",data);
   assert!(r.values[9]>base[9]+0.1);assert!(r.values[25]>base[25]+0.1);
   assert_eq!(r.values[33],base[33]);assert_eq!(r.values[1],base[1]);
 }

 #[test]
 fn outdoor_aliases_and_context_do_not_invent_actions(){
   assert_eq!(outdoor_activities("short of ice climbing in the mountains"),vec!["ice climbing"]);
   assert_eq!(outdoor_activities("hiking trail montage"),vec!["hiking"]);
   assert_eq!(outdoor_activities("trail running highlights"),vec!["trail running"]);
   assert_eq!(outdoor_activities("mountain biking adventure"),vec!["mountain biking"]);
   assert_eq!(outdoor_activities("Outdoor climbing and mountain biking"),vec!["mountain biking","ice climbing","rock climbing","mountaineering"]);
   assert_eq!(outdoor_activities("ice climbing and mountain biking"),vec!["ice climbing","mountain biking"]);
   // No exact activity hypothesis, no global equipment route on a mixed brief.
   assert_eq!(scoped_crop_hint("Outdoor climbing and mountain biking",None,0.,5.),None);
   assert_eq!(scoped_crop_hint("ice climbing and mountain biking",None,0.,5.),None);
   assert!(outdoor_activities("mountains and snow cinematic").is_empty());
   assert!(outdoor_activities("ice and rock scenery").is_empty());
   let base=vec![0.5;20];
   let labels=|items:&[(&str,f64)]|items.iter().map(|(s,n)|Label{label:s.to_string(),score:*n}).collect();
   let data=Inference{backend:Backend::Clip,model:"test".into(),sample_count:24,windows:vec![
       Window{start:0.,end:4.,labels:labels(&[("ice climbing",0.12),("empty snowy landscape",0.60),("person outdoors",0.08),("mountain landscape",0.15)])},
       Window{start:4.,end:8.,labels:labels(&[("ice climbing",0.52),("empty snowy landscape",0.08),("person outdoors",0.20),("mountain landscape",0.11)])},
       Window{start:8.,end:12.,labels:labels(&[("ice climbing",0.04),("empty snowy landscape",0.03),("person outdoors",0.62),("mountain landscape",0.20)])},
       Window{start:12.,end:16.,labels:labels(&[("rock climbing",0.65),("ice climbing",0.08),("empty rocky terrain",0.02),("person outdoors",0.11)])},
   ]};
   let r=rank(&base,20.,600,"make a short of ice climbing",data.clone());
   assert_eq!(r.values[1],base[1]);assert!(r.values[5]>base[5]+0.15);
   assert_eq!(r.protected.len(),1);assert_eq!((r.protected[0].0,r.protected[0].1),(120,240));
   assert_eq!(r.subject_support[1],0.);assert!(r.subject_support[5]>0.5);
   assert_eq!(r.subject_support[9],0.);assert_eq!(r.subject_support[13],0.);
   let generic=rank(&base,20.,600,"Edit this video",data);
   assert!(generic.subject_support.is_empty());assert!(generic.protected.is_empty());
 }
 #[test]
 fn bundled_runtime_requires_matching_marker(){
   let root=std::env::temp_dir().join(format!("eg-action-marker-{}",uuid::Uuid::new_v4()));
   std::fs::create_dir_all(root.join(".action-venv")).unwrap();std::fs::create_dir_all(root.join("scripts")).unwrap();
   std::fs::write(root.join("scripts/action-assets.json"),b"manifest").unwrap();
   std::fs::write(root.join("scripts/action-requirements.txt"),b"requirements").unwrap();
   std::fs::write(root.join(".action-venv/pyvenv.cfg"),b"include-system-site-packages = false").unwrap();
   assert!(!setup_ready(&root));
   let h=ring::digest::digest(&ring::digest::SHA256,b"manifestrequirements");
   let marker=h.as_ref().iter().map(|b|format!("{b:02x}")).collect::<String>();
   std::fs::write(root.join(".action-venv/genjutsu-action-ready"),marker).unwrap();
   assert!(setup_ready(&root));
   std::fs::write(root.join("scripts/action-requirements.txt"),b"changed").unwrap();
   assert!(!setup_ready(&root));
   std::fs::remove_dir_all(root).unwrap();
 }

}
