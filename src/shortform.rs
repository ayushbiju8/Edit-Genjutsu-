//! Explicit optional short-form treatment. Original editable hook text and
//! non-musical noise/transient accents, no reference pixels/audio/lyrics.
use crate::{model::{Asset,Clip,Project},typography::Typography,footage::FootagePlan};
use std::{fs::{self,OpenOptions},io::Write,path::Path};
use uuid::Uuid;

const RATE:u32=48_000;
const HIT_SAMPLES:u32=9_600; // 0.20s
const SWISH_START:u32=19_200; // 0.40s
const TOTAL:u32=33_600; // 0.70s

pub fn hook_text(explicit:Option<&str>,brief:&str)->Option<String>{
    let text=explicit.map(str::trim).filter(|x|!x.is_empty()).or_else(||{
        let lower=brief.to_lowercase();
        let pos=lower.find("about ")?;
        // Byte offsets are safe only for ASCII prompt prefix. For other
        // alphabets the explicit hook field remains available.
        let head=brief.get(..pos)?;
        if !head.is_ascii(){return None}
        let tail=brief.get(pos+6..)?;
        Some(tail.split(|c:char|matches!(c,'.'|'!'|'?'|'\n'|';')).next()?.trim())
    })?;
    let normalized=text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty()||normalized.chars().count()>48||normalized.chars().any(char::is_control){return None}
    let upper=normalized.to_uppercase();(upper.chars().count()<=48).then_some(upper)
}
pub fn sound_enabled(brief:&str)->bool{
    let words=brief.split(|c:char|!c.is_alphanumeric()).filter(|x|!x.is_empty()).map(str::to_lowercase).collect::<Vec<_>>();
    let t=format!(" {} ",words.join(" "));
    !["silent output","no sound","no audio","no sfx","no sound effects","without sound","without audio"].iter().any(|p|t.contains(&format!(" {p} ")))
}
fn noise(seed:&mut u32)->f64{
    *seed^=*seed<<13;*seed^=*seed>>17;*seed^=*seed<<5;
    (*seed as f64/u32::MAX as f64)*2.-1.
}
/// Original non-tonal Foley-like accents: compact thump and air swish.
fn samples()->Vec<i16>{
    let mut out=vec![0i16;TOTAL as usize];let mut seed=0x5E71A22Bu32;let mut low=0.;let mut smooth=0.;
    for i in 0..HIT_SAMPLES{
        let r=noise(&mut seed);low=0.94*low+0.06*r;
        let t=i as f64/RATE as f64;let attack=(t/0.008).clamp(0.,1.);let env=attack*(-t/0.052).exp()*(1.-t/0.2).clamp(0.,1.);
        let x=(2.5*low+0.16*r)*env*0.63;
        out[i as usize]=(x.clamp(-0.55,0.55)*32767.)as i16;
    }
    low=0.;
    for i in SWISH_START..TOTAL{
        let r=noise(&mut seed);let t=(i-SWISH_START)as f64/(TOTAL-SWISH_START)as f64;
        low=0.92*low+0.08*r;smooth=0.89*smooth+0.11*(r-low);
        let env=(std::f64::consts::PI*t).sin().powi(2);
        let x=(0.20*(r-low)+0.75*smooth)*env;
        out[i as usize]=(x.clamp(-0.45,0.45)*32767.)as i16;
    }
    out
}
fn wav_bytes()->Vec<u8>{
    let data=samples();let n=(data.len()*2)as u32;let mut out=Vec::with_capacity(n as usize+44);
    out.extend(b"RIFF");out.extend((36+n).to_le_bytes());out.extend(b"WAVEfmt ");out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());out.extend(1u16.to_le_bytes());out.extend(RATE.to_le_bytes());out.extend((RATE*2).to_le_bytes());out.extend(2u16.to_le_bytes());out.extend(16u16.to_le_bytes());
    out.extend(b"data");out.extend(n.to_le_bytes());for s in data{out.extend(s.to_le_bytes())}out
}
pub fn create_audio(root:&Path)->Result<Asset,String>{
    let media=root.join("media");
    let m=fs::symlink_metadata(&media).map_err(|_|"Media directory unavailable")?;
    if !m.file_type().is_dir()||m.file_type().is_symlink()||media.canonicalize().ok().as_ref().and_then(|p|p.parent())!=root.canonicalize().ok().as_deref(){return Err("Invalid local media directory".into())}
    let id=Uuid::new_v4().simple().to_string();
    let path=media.join(format!("{id}.wav"));
    let mut f=OpenOptions::new().write(true).create_new(true).open(&path).map_err(|_|"Could not create original accents")?;
    if f.write_all(&wav_bytes()).is_err(){drop(f);let _=fs::remove_file(&path);return Err("Could not write original accents".into())}
    Ok(Asset{id:id.clone(),name:"Original short-form accents (local)".into(),kind:"audio".into(),url:format!("/media/{id}.wav"),duration:TOTAL as f64/RATE as f64,source:None,voiceover:None,efhub_capture:None})
}
pub fn cleanup(root:&Path,asset:&Asset){
    if asset.id.len()==32&&asset.id.bytes().all(|b|b.is_ascii_hexdigit())&&asset.url==format!("/media/{}.wav",asset.id){let _=fs::remove_file(root.join("media").join(format!("{}.wav",asset.id)));}
}
#[derive(Default,Debug)]
pub struct PolishReport{pub hook:bool,pub accents:usize}
/// Adds one concise original hook and a few accents to actual cut times.
/// Every layer remains editable; no unrelated slogans or extra filler.
pub fn apply(p:&mut Project,plan:&FootagePlan,hook:Option<&str>,audio:Option<&Asset>,original_audio:bool)->PolishReport{
    let fps=p.fps;let mut report=PolishReport::default();
    if let Some(text)=hook{
        let frames=(fps*6/5).min(plan.duration_frames/3).min(plan.shots.first().map(|s|s.frames+fps/3).unwrap_or(0)).max(1);
        if frames>=fps*3/4{
            let mut c=Clip::new("Graphics",0.,frames as f64/fps as f64,text);
            c.style="paper".into();c.motion="none".into();c.rotation=0.05_f64.to_degrees();
            c.y=if p.width==1920{70.}else{100.};
            c.typography=Some(Typography{font:"sans".into(),size:if p.width==1920{100}else{90},weight:900,align:"center".into(),color:"#fff8ed".into(),plate:false,stroke:4,shadow:true,max_lines:2,enter:"pop".into(),enter_frames:5,exit:"fade".into(),exit_frames:5,stagger:1,..Typography::default()});
            p.clips.push(c);report.hook=true;
        }
    }
    if let Some(asset)=audio{
        p.assets.push(asset.clone());let mut position=0u32;let mut last=0u32;
        let max=if plan.duration_frames>=fps*20{7}else{5};
        for (i,shot) in plan.shots.iter().enumerate(){
            let start=position;position+=shot.frames;
            if report.accents>=max{break}
            if i!=0&&(i%3!=0||start-last<fps*13/10){continue}
            let len=(if i%2==0{fps/5}else{fps*3/10}).min(plan.duration_frames.saturating_sub(start));
            if len<2{continue}
            let mut c=Clip::new("SFX",start as f64/fps as f64,len as f64/fps as f64,"Original cut accent");
            c.asset_id=asset.id.clone();c.source_in=if i%2==0{0.}else{SWISH_START as f64/RATE as f64};
            c.volume=if original_audio{0.28}else{0.62};c.fade_in=0.005;c.fade_out=0.02;
            p.clips.push(c);last=start;report.accents+=1;
        }
        if report.accents==0{p.assets.retain(|a|a.id!=asset.id);}
    }
    report
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn edit_layers_are_bounded_and_cut_aligned(){
  use crate::footage::Shot;
  let mut p=Project::default();p.duration=15.;p.fps=30;
  let shots=(0..15).map(|i|Shot{source_in_frames:i*50,frames:30,score:0.8}).collect::<Vec<_>>();
  let plan=FootagePlan{shots,source_frames:900,sample_count:70,has_audio:false,duration_frames:450,display_aspect:16./9.,landscape:true};
  let asset=Asset{id:"a".repeat(32),name:"Original accents".into(),kind:"audio".into(),url:format!("/media/{}.wav","a".repeat(32)),duration:0.7,source:None,voiceover:None,efhub_capture:None};
  let r=apply(&mut p,&plan,Some("ICE CLIMBING"),Some(&asset),false);
  assert!(r.hook);assert_eq!(r.accents,5);
  assert_eq!(p.clips.iter().filter(|c|c.track=="Graphics").count(),1);
  for c in p.clips.iter().filter(|c|c.track=="SFX"){
   assert!(c.start.fract()==0.&&c.duration<=0.3&&c.source_in+c.duration<=asset.duration+1e-6);
   assert_eq!(c.asset_id,asset.id);
  }
  p.validate().unwrap();
 }
 #[test]fn hook_and_sound_are_explicit_and_bounded(){
  assert_eq!(hook_text(None,"Create a short about ice climbing in Norway."),Some("ICE CLIMBING IN NORWAY".into()));
  assert_eq!(hook_text(Some("ON THE EDGE"),"unused"),Some("ON THE EDGE".into()));
  assert!(hook_text(None,"Edit footage").is_none());assert!(hook_text(Some(&"a".repeat(60)),"").is_none());
  assert!(sound_enabled("No music, original cut accents."));assert!(!sound_enabled("Silent output."));assert!(!sound_enabled("No sound effects."));
  let a=samples();assert_eq!(a.len(),TOTAL as usize);assert!(a.iter().all(|s|s.abs()<=18022));assert!(a[HIT_SAMPLES as usize..SWISH_START as usize].iter().all(|x|*x==0));assert!(a.iter().any(|x|*x!=0));
  assert_eq!(&wav_bytes()[..4],b"RIFF");
 }
}
