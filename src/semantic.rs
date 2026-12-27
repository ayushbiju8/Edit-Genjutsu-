//! Optional local temporal action classifier. Only an explicitly configured
//! trusted local Python/helper/model/label file is run, with no text or URI
//! input from the brief. The Rust caller validates all returned observations.
use serde::Deserialize;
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
    ("mountain biking",&["mountain biking","mountain bike","mtb"]),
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
    if labels.is_empty()&&["climbing","climb","climber"].iter().any(|cue|phrase(brief,cue)) {
        labels.extend(["ice climbing","rock climbing","mountaineering"]);
    }
    if labels.is_empty()&&["outdoor adventure","outdoor action","adventure sports","outdoor sports","adventure video","adventure montage","adventure film"].iter().any(|cue|phrase(brief,cue)){
        labels.extend(OUTDOOR_ACTIVITIES.iter().map(|(label,_)|*label));
    }
    labels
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
    let mut protected=Vec::new();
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
    evidence.sort_by(|a,b|b.score.total_cmp(&a.score));evidence.truncate(6);evidence.sort_by(|a,b|a.start.total_cmp(&b.start));
    Ranked{values,protected,subject_support,report:Report::Inferred{backend,model:data.model,windows:data.windows.len(),sampled_frames:data.sample_count,relevant:matches.len(),evidence}}
}

#[cfg(test)]
mod tests {
 use super::*;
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
