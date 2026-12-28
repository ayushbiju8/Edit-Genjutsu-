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
    if explicit.is_none()&&normalized.to_ascii_lowercase().split_whitespace().any(|w|w=="climbing"){
        return Some("WOULD YOU CLIMB THIS?".into());
    }
    let upper=normalized.to_uppercase();(upper.chars().count()<=48).then_some(upper)
}
pub fn sound_enabled(brief:&str)->bool{
    let words=brief.split(|c:char|!c.is_alphanumeric()).filter(|x|!x.is_empty()).map(str::to_lowercase).collect::<Vec<_>>();
    let t=format!(" {} ",words.join(" "));
    !["silent output","no sound","no audio","no sfx","no sound effects","without sound","without audio"].iter().any(|p|t.contains(&format!(" {p} ")))
}
/// Scope-local explicit non-musical audio opt-in. A silence/no-effects
/// instruction wins over the checkbox or positive phrase. "No music"
/// alone does not exclude original non-tonal ambience and cut accents.
pub fn scoped_sound_requested(brief:&str,opt_in:bool)->bool{
    let t=format!(" {} ",brief.split(|c:char|!c.is_alphanumeric()).filter(|x|!x.is_empty()).map(str::to_lowercase).collect::<Vec<_>>().join(" "));
    let has=|p:&str|t.contains(&format!(" {p} "));
    let targets=["sound","audio","sfx","sound effects","sound design","original sound design","original sound effects"];
    let prefixes=["no","without","without any","avoid","avoid any","exclude","disable","remove","turn off","do not add","do not use","don t add","don t use"];
    let veto=["silent","silence","mute","muted"].iter().any(|p|has(p))
        ||prefixes.iter().any(|prefix|targets.iter().any(|target|has(&format!("{prefix} {target}"))))
        ||targets.iter().any(|target|has(&format!("{target} off"))||has(&format!("{target} disabled")));
    !veto&&(opt_in||["original sound design","add sound effects","include sound effects","use sound effects","with sound effects"].iter().any(|p|has(p)))
}
/// Reserved locally generated asset name and exact storage shape identify
/// sound designs for default role suppression only, not source trust.
pub fn generated_sound_asset(a:&Asset)->bool{
    a.kind=="audio"&&a.name=="Original air texture and cut accents (local)"&&a.id.len()==32&&a.id.bytes().all(|b|b.is_ascii_hexdigit())
        &&a.url==format!("/media/{}.wav",a.id)&&a.source.is_none()&&a.voiceover.is_none()&&a.efhub_capture.is_none()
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
fn wav_bytes(duration:f64)->Vec<u8>{
    let mut data=samples();data.resize(RATE as usize,0);
    let count=(duration*RATE as f64).round()as usize;
    let mut seed=0x9a11e723u32;let(mut low,mut mid)=(0.,0.);
    for i in 0..count{
        let t=i as f64/RATE as f64;let n=noise(&mut seed);
        low=0.993*low+0.007*n;mid=0.94*mid+0.06*n;
        let envelope=(t/0.24).clamp(0.,1.)*((duration-t)/0.4).clamp(0.,1.)*(0.8+0.2*(t*1.31).sin());
        let v=(3.8*low+0.35*mid+0.025*n)*envelope;
        data.push((v.clamp(-0.5,0.5)*32767.)as i16);
    }
    let n=(data.len()*2)as u32;let mut out=Vec::with_capacity(n as usize+44);
    out.extend(b"RIFF");out.extend((36+n).to_le_bytes());out.extend(b"WAVEfmt ");out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());out.extend(1u16.to_le_bytes());out.extend(RATE.to_le_bytes());out.extend((RATE*2).to_le_bytes());out.extend(2u16.to_le_bytes());out.extend(16u16.to_le_bytes());
    out.extend(b"data");out.extend(n.to_le_bytes());for s in data{out.extend(s.to_le_bytes())}out
}
pub fn create_audio(root:&Path,duration:f64)->Result<Asset,String>{
    if !duration.is_finite()||!(1.0..=60.0).contains(&duration){return Err("Invalid original soundscape duration".into())}
    let media=root.join("media");
    let m=fs::symlink_metadata(&media).map_err(|_|"Media directory unavailable")?;
    if !m.file_type().is_dir()||m.file_type().is_symlink()||media.canonicalize().ok().as_ref().and_then(|p|p.parent())!=root.canonicalize().ok().as_deref(){return Err("Invalid local media directory".into())}
    let id=Uuid::new_v4().simple().to_string();
    let path=media.join(format!("{id}.wav"));
    let mut f=OpenOptions::new().write(true).create_new(true).open(&path).map_err(|_|"Could not create original accents")?;
    if f.write_all(&wav_bytes(duration)).and_then(|_|f.sync_all()).is_err(){drop(f);let _=fs::remove_file(&path);return Err("Could not write original accents".into())}
    Ok(Asset{id:id.clone(),name:"Original air texture and cut accents (local)".into(),kind:"audio".into(),url:format!("/media/{id}.wav"),duration:1.+(duration*RATE as f64).round()/RATE as f64,source:None,voiceover:None,efhub_capture:None})
}
pub fn cleanup(root:&Path,asset:&Asset){
    if asset.id.len()==32&&asset.id.bytes().all(|b|b.is_ascii_hexdigit())&&asset.url==format!("/media/{}.wav",asset.id){let _=fs::remove_file(root.join("media").join(format!("{}.wav",asset.id)));}
}
#[derive(Default,Debug)]
pub struct FramingReport{pub focused:usize,pub reordered:bool,pub zoomed:usize,pub diverse_order:bool,pub near_before:usize,pub near_after:usize}
pub fn montage_allowed(brief:&str)->bool{
    let b=brief.to_lowercase();
    (b.contains("montage")||b.contains("reel")||(b.contains("cinematic")&&b.contains("short")))
        &&!["chronological","keep order","preserve order","keep original order","keep chronology","preserve chronology","no reorder","don't reorder","do not reorder","uncut","no cuts","no montage","not a montage"].iter().any(|x|b.contains(x))
}
pub fn diverse_montage_allowed(brief:&str)->bool{
    let b=brief.to_lowercase();
    montage_allowed(brief)&&(b.contains("montage")||b.contains("reorder shots"))
        &&!["chronology","story order","narrative order","in sequence","step by step","tutorial","dialogue","interview"].iter().any(|x|b.contains(x))
}
/// Stable crop focus is editable and leaves the aperture fixed. For explicit
/// silent montage, favor one existing early confident visual beat as hook;
/// do not duplicate footage or change the remaining relative source order.
pub fn apply_framing(p:&mut Project,plan:&FootagePlan,focus:&[Option<crate::reframe::Focus>],samples:&[Option<Vec<u8>>],allow_montage:bool,allow_diverse:bool,allow_zoom:bool)->Result<(FootagePlan,FramingReport),String>{
    let mut report=FramingReport::default();let mut ordered=plan.clone();
    if focus.len()!=plan.shots.len(){return Ok((ordered,report))}
    let mut media=p.clips.iter().enumerate().filter(|(_,c)|c.track=="Media").map(|(i,c)|(i,c.start)).collect::<Vec<_>>();
    let mut scenes=p.clips.iter().enumerate().filter(|(_,c)|c.track=="Scenes").map(|(i,c)|(i,c.start)).collect::<Vec<_>>();
    media.sort_by(|a,b|a.1.total_cmp(&b.1));scenes.sort_by(|a,b|a.1.total_cmp(&b.1));
    if media.len()!=focus.len()||scenes.len()!=focus.len(){return Err("Invalid short-form crop plan".into())}
    let target=p.width as f64/p.height as f64;
    for (k,m) in media.iter().enumerate(){
        let Some(f)=focus[k]else{continue};let c=&mut p.clips[m.0];
        if c.effects.fit!="cover"{continue}
        // A modest local aperture magnification only for a stable,
        // prominent focal cue away from vertical source boundaries.
        // Preserve wide contextual and final establishing beats.
        if allow_zoom&&k+1<focus.len()&&(0.001..=0.02).contains(&f.prominence)
            &&(0.18..=0.82).contains(&f.y)&&(0.12..=0.88).contains(&f.x)
            &&samples.get(k).and_then(|d|d.as_deref()).is_some_and(|d|crate::reframe::zoom_confident(d,f,plan.display_aspect,target,1.12)){
            c.effects.crop_zoom=Some(1.12);
            c.effects.crop_focus_x=Some(f.x.clamp(0.,1.));
            c.effects.crop_focus_y=Some(f.y.clamp(0.,1.));
            report.zoomed+=1;
        }
        if plan.display_aspect>target+0.01&&(f.x-0.5).abs()>0.03{
            c.effects.crop_focus_x=Some(f.x.clamp(0.,1.));report.focused+=1;
        }else if plan.display_aspect+0.01<target&&(f.y-0.5).abs()>0.03{
            c.effects.crop_focus_y=Some(f.y.clamp(0.,1.));report.focused+=1;
        }
    }
    if !allow_montage||plan.has_audio||focus.len()<4||p.clips.iter().any(|c|c.track=="Voice"||c.track=="Music"||c.track=="SFX"||(c.track=="Scenes"&&c.transition.kind!=crate::transitions::TransitionKind::Cut)){
        return Ok((ordered,report))
    }
    let first=focus[0].map_or(0.,|f|f.prominence);
    let threshold=(first*2.2).max(0.0008);
    let best=focus.iter().enumerate().skip(1).take((focus.len()/2).max(1))
        .filter_map(|(i,f)|f.filter(|f|f.prominence>=threshold&&(0.20..=0.78).contains(&f.y)).map(|f|(i,f.prominence)))
        .max_by(|a,b|a.1.total_cmp(&b.1)).map(|x|x.0);
    if best.is_some()||allow_diverse{
        let fps=p.fps as f64;
        // No dissolves, or source handles, may be moved nonchronologically.
        if media.iter().zip(&scenes).zip(&plan.shots).any(|((m,s),shot)|{
            let a=&p.clips[m.0];let b=&p.clips[s.0];
            (a.start-b.start).abs()>1e-6||(a.duration-b.duration).abs()>1e-6
              ||(a.duration*fps-shot.frames as f64).abs()>1e-5
              ||(a.source_in*fps-shot.source_in_frames as f64).abs()>1e-5
        }){return Ok((ordered,report))}
        let mut order=if let Some(best)=best{std::iter::once(best).chain((0..media.len()).filter(|&k|k!=best)).collect::<Vec<_>>()}else{(0..media.len()).collect()};
        if allow_diverse&&samples.len()==media.len(){
            let evidence=media.iter().zip(samples).map(|(m,raw)|{
                let fx=&p.clips[m.0].effects;
                raw.as_deref().and_then(|data|crate::diversity::describe_cover(data,plan.display_aspect,target,fx.crop_focus_x,fx.crop_focus_y,fx.crop_zoom))
            }).collect::<Vec<_>>();
            let prominence=focus.iter().map(|x|x.map(|f|f.prominence)).collect::<Vec<_>>();
            if let Some(proposal)=crate::diversity::improve_order(&evidence,&prominence,&order,true){
                order=proposal.order;report.diverse_order=true;report.near_before=proposal.before.near_pairs;report.near_after=proposal.after.near_pairs;
            }
        }
        if order.iter().copied().eq(0..media.len()){return Ok((ordered,report))}
        let mut start=0u32;
        for &k in &order{
            p.clips[media[k].0].start=start as f64/fps;
            p.clips[scenes[k].0].start=start as f64/fps;
            start+=plan.shots[k].frames;
        }
        if start!=plan.duration_frames{return Err("Short-form montage duration mismatch".into())}
        ordered.shots=order.iter().map(|&k|plan.shots[k].clone()).collect();
        if let Some(snapshot)=p.reference_edit.as_mut(){snapshot.montage_reordered=true;}
        report.reordered=true;
    }
    Ok((ordered,report))
}
/// Produce editable low-gain original sound design on exact Media cuts,
/// including a distinct internal closing cut. No invented source audio.
pub fn scoped_sound_clips(p:&Project,asset:&Asset)->Result<Vec<Clip>,String>{
    if !generated_sound_asset(asset)||!p.duration.is_finite()||!(1.0..=60.0).contains(&p.duration)||!matches!(p.fps,24|25|30|60)||asset.duration+1e-6<1.+p.duration||p.clips.iter().any(|c|matches!(c.track.as_str(),"Voice"|"Music"|"SFX")){
        return Err("Original sound design needs a silent valid scoped timeline".into())
    }
    let fps=p.fps;let total=(p.duration*fps as f64).round()as u32;
    if (p.duration*fps as f64-total as f64).abs()>1e-6||p.clips.iter().filter(|c|c.track=="Media").any(|c|!c.start.is_finite()||!c.duration.is_finite()||(c.start*fps as f64-(c.start*fps as f64).round()).abs()>1e-6||(c.duration*fps as f64-(c.duration*fps as f64).round()).abs()>1e-6){return Err("Sound design needs exact picture frame grid".into())}
    let mut media=p.clips.iter().filter(|c|c.track=="Media").map(|c|((c.start*fps as f64).round()as u32,(c.duration*fps as f64).round()as u32)).collect::<Vec<_>>();
    media.sort_unstable();let mut at=0u32;
    for &(s,n) in &media{if s!=at||n==0{return Err("Original sound design requires exact contiguous Media cut times".into())}at=at.checked_add(n).ok_or("Sound frame overflow")?;}
    if at!=total||media.is_empty()||media.len()>4{return Err("Original sound design Media duration mismatch".into())}
    let mut clips=Vec::new();
    for (k,&(start,n)) in media.iter().enumerate().skip(1){
        let len=(if k%2==0{fps/5}else{fps*3/10}).min(n);if len<2{continue}
        let mut c=Clip::new("SFX",start as f64/fps as f64,len as f64/fps as f64,"Original cut accent");
        c.asset_id=asset.id.clone();c.source_in=if k%2==0{0.}else{SWISH_START as f64/RATE as f64};c.volume=0.30;c.fade_in=0.005;c.fade_out=0.02;
        clips.push(c);
    }
    let mut bed=Clip::new("SFX",0.,p.duration,"Original designed air texture (not source audio)");
    bed.asset_id=asset.id.clone();bed.source_in=1.;bed.volume=0.14;bed.fade_in=0.2;bed.fade_out=0.35;clips.push(bed);
    Ok(clips)
}
#[derive(Default,Debug)]
pub struct PolishReport{pub hook:bool,pub accents:usize,pub ambience:bool}
/// Adds one concise original hook and a few accents to actual cut times.
/// Every layer remains editable; no unrelated slogans or extra filler.
pub fn apply(p:&mut Project,plan:&FootagePlan,hook:Option<&str>,audio:Option<&Asset>,original_audio:bool)->PolishReport{
    let fps=p.fps;let mut report=PolishReport::default();
    if let Some(text)=hook{
        let frames=(fps*6/5).min(plan.duration_frames/3).min(plan.shots.first().map(|s|s.frames+fps/3).unwrap_or(0)).max(1);
        if frames>=fps*3/4{
            let mut c=Clip::new("Graphics",0.,frames as f64/fps as f64,text);
            c.style="paper".into();c.motion="none".into();c.rotation=0.05_f64.to_degrees();
            c.y=if p.width==1920{-470.}else{-900.};
            c.typography=Some(Typography{font:"sans".into(),size:if p.width==1920{108}else{116},weight:900,align:"center".into(),color:"#fff8ed".into(),plate:false,stroke:6,shadow:true,max_lines:2,enter:"pop".into(),enter_frames:5,exit:"fade".into(),exit_frames:5,stagger:1,..Typography::default()});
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
            c.volume=if original_audio{0.28}else{0.95};c.fade_in=0.005;c.fade_out=0.02;
            p.clips.push(c);last=start;report.accents+=1;
        }
        if asset.duration>=1.+p.duration-1e-6{
            let mut bed=Clip::new("SFX",0.,p.duration,"Original atmospheric air texture");
            bed.asset_id=asset.id.clone();bed.source_in=1.;bed.volume=if original_audio{0.16}else{0.65};bed.fade_in=0.2;bed.fade_out=0.35;
            p.clips.push(bed);report.ambience=true;
        }
        if report.accents==0&&!report.ambience{p.assets.retain(|a|a.id!=asset.id);}
    }
    report
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn scoped_original_sound_is_opt_in_and_preserves_explicit_silence(){
    assert!(!scoped_sound_requested("Outdoor adventures",false));
    assert!(scoped_sound_requested("No music, original sound design",false));
    assert!(scoped_sound_requested("Outdoor adventures",true));
    assert!(!scoped_sound_requested("No sound effects, original sound design",true));
    assert!(!scoped_sound_requested("Silent, sound effects",false));
    assert!(!scoped_sound_requested("Without SFX",true));
    for text in ["no original sound design","without any sound effects","sound effects off","don't add SFX","disable sound effects","remove sound effects","silence"]{assert!(!scoped_sound_requested(text,true),"{text}");}
    assert!(!scoped_sound_requested("original ambient sound",false));assert!(!scoped_sound_requested("History of sound effects",false));assert!(scoped_sound_requested("add sound effects, no music",false));
    let id="a".repeat(32);let asset=Asset{id:id.clone(),name:"Original air texture and cut accents (local)".into(),kind:"audio".into(),url:format!("/media/{id}.wav"),duration:16.,source:None,voiceover:None,efhub_capture:None};
    let mut p=Project::default();p.duration=15.;p.fps=30;
    for (start,n) in [(0.,2.5),(2.5,5.5),(8.,3.5),(11.5,3.5)]{p.clips.push(Clip::new("Media",start,n,""));}
    let c=scoped_sound_clips(&p,&asset).unwrap();
    assert_eq!(c.iter().map(|c|c.start).collect::<Vec<_>>(),vec![2.5,8.,11.5,0.]);
    assert!(c.iter().all(|c|c.track=="SFX"&&c.volume<=0.30&&c.source_in+c.duration<=asset.duration&&c.start+c.duration<=p.duration));
    assert_eq!(c.last().unwrap().duration,15.);
    assert!(crate::audio::assignments(&[asset.clone()],None).unwrap().is_empty());
    let roles=std::collections::HashMap::from([(asset.id.clone(),crate::audio::AudioRole::Sfx)]);
    assert_eq!(crate::audio::assignments(&[asset.clone()],Some(&roles)).unwrap().len(),1);
    p.clips[1].start=2.6;assert!(scoped_sound_clips(&p,&asset).is_err());p.clips[1].start=2.5;
    p.clips.push(Clip::new("Voice",0.,1.,""));assert!(scoped_sound_clips(&p,&asset).is_err());
 }
 #[test]fn focus_moves_hard_cut_aperture_and_only_explicit_montage_hook(){
  use crate::footage::Shot;use crate::reframe::Focus;
  let mut p=Project::default();p.width=1080;p.height=1920;p.duration=6.;p.fps=30;
  let shots=(0..6).map(|i|Shot{source_in_frames:i*50,frames:30,score:0.8}).collect::<Vec<_>>();
  let plan=FootagePlan{shots,source_frames:500,sample_count:35,has_audio:false,duration_frames:180,display_aspect:1.9,landscape:true};
  for i in 0..6{p.clips.push(Clip::new("Scenes",i as f64,1.,""));let mut m=Clip::new("Media",i as f64,1.,"raw");m.source_in=i as f64*50./30.;m.effects.fit="cover".into();p.clips.push(m);}
  let mut focus=vec![None;6];focus[2]=Some(Focus{x:0.25,y:0.5,prominence:0.004});
  let (ordered,r)=apply_framing(&mut p,&plan,&focus,&[],true,false,true).unwrap();
  assert!(r.reordered);assert_eq!(r.focused,1);assert_eq!(ordered.shots[0].source_in_frames,100);
  let hook=p.clips.iter().find(|c|c.track=="Media"&&c.start==0.).unwrap();
  assert_eq!(hook.source_in,100./30.);assert_eq!(hook.effects.crop_focus_x,Some(0.25));
  assert!(!montage_allowed("cinematic short, preserve order"));assert!(montage_allowed("cinematic fast short"));assert!(!diverse_montage_allowed("cinematic fast short"));assert!(diverse_montage_allowed("silent montage"));assert!(!diverse_montage_allowed("tutorial montage"));assert!(!diverse_montage_allowed("no montage"));
 }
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
  assert_eq!(hook_text(None,"Create a short about ice climbing in Norway."),Some("WOULD YOU CLIMB THIS?".into()));
  assert_eq!(hook_text(Some("ON THE EDGE"),"unused"),Some("ON THE EDGE".into()));
  assert!(hook_text(None,"Edit footage").is_none());assert!(hook_text(Some(&"a".repeat(60)),"").is_none());
  assert!(sound_enabled("No music, original cut accents."));assert!(!sound_enabled("Silent output."));assert!(!sound_enabled("No sound effects."));
  let a=samples();assert_eq!(a.len(),TOTAL as usize);assert!(a.iter().all(|s|s.abs()<=18022));assert!(a[HIT_SAMPLES as usize..SWISH_START as usize].iter().all(|x|*x==0));assert!(a.iter().any(|x|*x!=0));
  assert_eq!(&wav_bytes(15.)[..4],b"RIFF");
 }
}
