//! Reference editing uses only coarse measured style statistics. This record
//! does not contain reference pixels, original audio, text, or timing sequences.
use serde::{Deserialize,Serialize};
use crate::reference_style::ReferenceStyle;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ReferenceEditSnapshot {
    pub reference_asset_id:String,
    pub raw_asset_id:String,
    pub profile:ReferenceStyle,
    pub preserve_original_audio:bool,
    /// Explicit silent short-form montage may move one existing disjoint
    /// raw shot to the hook; omitted for all legacy chronological edits.
    #[serde(default,skip_serializing_if="is_false")]
    pub montage_reordered:bool,
}
fn is_false(v:&bool)->bool{!*v}
fn good_id(s:&str)->bool{s.len()==32&&s.bytes().all(|b|b.is_ascii_hexdigit())}
pub fn validate_snapshot(p:&ReferenceEditSnapshot)->Result<(),String>{
    if !good_id(&p.reference_asset_id)||!good_id(&p.raw_asset_id)||p.reference_asset_id==p.raw_asset_id{
        return Err("Reference edit requires two distinct native video assets".into());
    }
    p.profile.validate_profile()?;
    Ok(())
}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Grade {pub brightness:f64,pub contrast:f64,pub saturation:f64}
/// Bounded relative look transfer. This is a gentle exposure/color adjustment,
/// not image translation or reproduction of the reference's distinctive look.
pub fn grade(p:&ReferenceStyle)->Grade{
    fn ratio(target:f64,source:f64,lo:f64,hi:f64)->f64 {
        if !target.is_finite()||!source.is_finite()||source<0.035||target<0.02{return 1.;}
        // Deliberately only partially correct sparse-sample look differences.
        (1.+0.60*(target/source-1.)).clamp(lo,hi)
    }
    if let Some(raw)=&p.raw_look{
        Grade{brightness:ratio(p.look.brightness,raw.brightness,0.80,1.20),
            contrast:ratio(p.look.contrast,raw.contrast,0.80,1.20),
            saturation:ratio(p.look.saturation,raw.saturation,0.75,1.30)}
    }else{Grade{brightness:1.,contrast:1.,saturation:1.}}
}
/// Corroborated fast pacing is an optional planning policy, not a higher
/// confidence score. Require repeated consistent abrupt interiors and a
/// predominantly short duration distribution. Weak, mixed, gradual, slow
/// and malformed evidence retain the existing source-led cadence.
pub fn fast_cadence_opt_out(brief:&str)->bool{
    let text=format!(" {} ",brief.to_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|w|!w.is_empty()).collect::<Vec<_>>().join(" "));
    ["slow pace","slow pacing","slower pace","slower pacing","slow edit","slower edit","longer shots","fewer cuts","no cuts","uncut"].iter().any(|q|text.contains(&format!(" {q} ")))
}
pub fn corroborated_fast_cadence(p:&ReferenceStyle)->Option<f64>{
    let c=&p.cadence;
    let t=p.transitions.as_ref()?;
    p.validate_profile().ok()?;
    let total=t.abrupt_candidates.checked_add(t.fade_dip_candidates)?.checked_add(t.dissolve_candidates)?;
    if c.confidence<0.75||t.confidence<0.75||c.cut_candidates<6||t.abrupt_candidates<6
        ||total!=c.cut_candidates||t.abrupt_candidates!=total
        ||!(0.65..=1.30).contains(&c.median_shot_seconds)||c.p75_shot_seconds>1.50
        ||c.duration_fractions[0]+c.duration_fractions[1]<0.80
        ||p.duration_seconds<5.||p.sampling_fps<7.95{return None;}
    let mean=p.duration_seconds/(c.cut_candidates as f64+1.);
    if (mean/c.median_shot_seconds-1.).abs()>0.25{return None;}
    Some(c.median_shot_seconds.max(mean).max(0.75))
}
/// Selected-core calibration chooses bounded grades for consistency
/// across cuts/handles, measured against each raw shot for safety.
/// The CSS-like sRGB approximation ranks conservative candidates only;
/// decoded renderer QA, not the approximation, establishes visual parity.
#[derive(Clone,Copy,Debug)]
struct ColorStats{brightness:f64,contrast:f64,saturation:f64,clip:f64,luma_extreme:f64,warm:f64}
fn clipped(x:f64)->bool{x<=0.005||x>=0.995}
fn color_frame(frame:&[u8],g:Grade)->ColorStats{
    let mut lsum=0.;let mut l2=0.;let mut sat=0.;let mut clip=0.;let mut extreme=0.;let mut warm=0.;let mut n=0.;
    for y in (2..48).step_by(4){for x in (2..48).step_by(4){
        let i=(y*48+x)*3;
        let raw=[frame[i]as f64/255.,frame[i+1]as f64/255.,frame[i+2]as f64/255.];
        let mut was=[false;3];let mut v=raw;
        for k in 0..3{was[k]=clipped(v[k]);v[k]=(v[k]*g.brightness).clamp(0.,1.);was[k]|=clipped(v[k]);v[k]=((v[k]-0.5)*g.contrast+0.5).clamp(0.,1.);was[k]|=clipped(v[k]);}
        let a=0.213*v[0]+0.715*v[1]+0.072*v[2];
        for k in 0..3{v[k]=(a+(v[k]-a)*g.saturation).clamp(0.,1.);was[k]|=clipped(v[k]);}
        clip+=was.iter().filter(|v|**v).count()as f64/3.;
        let rmax=raw[0].max(raw[1]).max(raw[2]);let rmin=raw[0].min(raw[1]).min(raw[2]);
        let rs=if rmax>1e-9{(rmax-rmin)/rmax}else{0.};
        let rl=0.213*raw[0]+0.715*raw[1]+0.072*raw[2];
        // A warm-midtones guard only, not face/skin recognition.
        if raw[0]>raw[1]&&raw[1]>raw[2]&&raw[0]-raw[2]>=0.035
            &&raw[1]>=raw[0]*0.65&&raw[1]<=raw[0]*0.95
            &&(0.10..=0.65).contains(&rs)&&(0.2..=0.8).contains(&rl){warm+=1.;}
        let l=0.213*v[0]+0.715*v[1]+0.072*v[2];lsum+=l;l2+=l*l;
        if l<0.02||l>0.98{extreme+=1.;}
        let max=v[0].max(v[1]).max(v[2]);let min=v[0].min(v[1]).min(v[2]);
        sat+=if max>1e-9{(max-min)/max}else{0.};n+=1.;
    }}
    let brightness=lsum/n;
    ColorStats{brightness,contrast:(l2/n-brightness*brightness).max(0.).sqrt(),saturation:sat/n,clip:clip/n,luma_extreme:extreme/n,warm:warm/n}
}
fn median_color(v:&[ColorStats])->ColorStats{
    let med=|f:fn(&ColorStats)->f64|{
        let mut xs=v.iter().map(f).collect::<Vec<_>>();xs.sort_by(|a,b|a.total_cmp(b));xs[xs.len()/2]
    };
    ColorStats{brightness:med(|s|s.brightness),contrast:med(|s|s.contrast),saturation:med(|s|s.saturation),
        clip:med(|s|s.clip),luma_extreme:med(|s|s.luma_extreme),warm:med(|s|s.warm)}
}
fn color_frames(shot:&Option<Vec<u8>>,g:Grade)->Option<Vec<ColorStats>>{
    let data=shot.as_ref()?;if data.len()!=8*48*48*3{return None;}
    Some(data.chunks_exact(48*48*3).map(|f|color_frame(f,g)).collect())
}
fn summarize_colors(frames:&[ColorStats])->ColorStats{
    let mut stat=median_color(frames);
    stat.clip=frames.iter().map(|f|f.clip).fold(0.,f64::max);
    stat.luma_extreme=frames.iter().map(|f|f.luma_extreme).fold(0.,f64::max);
    stat.warm=frames.iter().map(|f|f.warm).fold(0.,f64::max);
    stat
}
#[cfg(test)]
fn shot_color(samples:&[Option<Vec<u8>>],g:Grade)->Option<Vec<ColorStats>>{
    if samples.is_empty()||samples.len()>24{return None;}
    samples.iter().map(|shot|color_frames(shot,g).map(|f|summarize_colors(&f))).collect()
}
/// Compare the same sampled raw frame before/after. Comparing independent
/// maxima would allow a preclipped flash to hide new clipping elsewhere.
fn paired_color_deltas(raw:&[ColorStats],after:&[ColorStats])->Option<(f64,f64,bool)>{
    if raw.is_empty()||raw.len()!=after.len(){return None;}
    let mut clip=0_f64;let mut luma=0_f64;let mut contrast_safe=true;
    for (o,n) in raw.iter().zip(after){
        clip=clip.max((n.clip-o.clip).max(0.));luma=luma.max((n.luma_extreme-o.luma_extreme).max(0.));
        contrast_safe &= n.contrast+0.02>=o.contrast*0.75;
    }
    Some((clip,luma,contrast_safe))
}
pub fn neutral_grade()->Grade{Grade{brightness:1.,contrast:1.,saturation:1.}}
// Natural treatment preserves source subject/background separation. Use one
// common grade for the selected shots; sampled safety is approximate.
pub fn guarded_natural_grade(p:&ReferenceStyle,samples:&[Option<Vec<u8>>],no_desat:bool)->Grade{
    let neutral=neutral_grade();
    if samples.is_empty()||samples.len()>24{return neutral;}
    let Some(raw)=samples.iter().map(|s|color_frames(s,neutral)).collect::<Option<Vec<_>>>() else{return neutral;};
    let base=grade(p);
    let desired=Grade{brightness:base.brightness.clamp(1.,1.04),contrast:base.contrast.clamp(1.,1.04),
        saturation:if no_desat{1.}else{base.saturation.clamp(0.98,1.04)}};
    for a in [1.,0.5,0.25]{
        let g=Grade{brightness:1.+a*(desired.brightness-1.),contrast:1.+a*(desired.contrast-1.),saturation:1.+a*(desired.saturation-1.)};
        if (g.contrast-1.)*0.5>0.012{continue;}
        let ok=samples.iter().zip(&raw).all(|(s,o)|{
            let Some(n)=color_frames(s,g)else{return false;};
            let Some((clip,extreme,contrast_safe))=paired_color_deltas(o,&n)else{return false;};
            clip<=0.005&&extreme<=0.01&&contrast_safe&&o.iter().zip(&n).all(|(x,y)|
                y.contrast+0.003>=x.contrast*0.98 && y.brightness+0.004>=x.brightness)
        });
        if ok{return g;}
    }
    neutral
}
#[derive(Clone,Debug)]
pub struct MutedGradeResult{
    pub grades:Vec<Grade>,pub old_loss:f64,pub new_loss:f64,
    pub raw_saturation:f64,pub old_saturation:f64,pub projected_saturation:f64,
    pub maximum_added_clipping:f64,pub warm_guard:bool,
}
#[derive(Clone,Copy)]
struct GradeOption{grade:Grade,stats:ColorStats,loss:f64,added_clip:f64}
fn grade_distance(a:Grade,b:Grade)->Option<f64>{
    let db=(a.brightness-b.brightness).abs();let dc=(a.contrast-b.contrast).abs();let ds=(a.saturation-b.saturation).abs();
    (db<=0.10+1e-8&&dc<=0.10+1e-8&&ds<=0.15+1e-8).then_some(db+dc+ds)
}
pub fn calibrate_muted_grade(p:&ReferenceStyle,samples:&[Option<Vec<u8>>],cancel:&std::sync::atomic::AtomicBool)->Option<MutedGradeResult>{
    let cancelled=||cancel.load(std::sync::atomic::Ordering::Relaxed);
    if cancelled(){return None;}
    let ev=p.muted_look.as_ref().filter(|x|x.strong())?;
    let neutral=Grade{brightness:1.,contrast:1.,saturation:1.};
    if samples.is_empty()||samples.len()>24{return None;}
    let base=grade(p);
    let original_frames=samples.iter().map(|shot|color_frames(shot,neutral)).collect::<Option<Vec<_>>>()?;
    let old_frames=samples.iter().map(|shot|color_frames(shot,base)).collect::<Option<Vec<_>>>()?;
    let original=original_frames.iter().map(|f|summarize_colors(f)).collect::<Vec<_>>();
    let old_stats=old_frames.iter().map(|f|summarize_colors(f)).collect::<Vec<_>>();
    let orig=median_color(&original);let old=median_color(&old_stats);
    if orig.saturation<ev.saturation+0.10{return None;}
    let warm=original.iter().any(|x|x.warm>=0.10);
    let mut options:Vec<Vec<GradeOption>>=Vec::with_capacity(samples.len());let mut old_loss=0.;
    for i in 0..samples.len(){
        if cancelled(){return None;}
        let raw=original[i];let old=old_stats[i];let sample=&samples[i];
        let target_b=raw.brightness+0.35*(ev.brightness-raw.brightness);
        let target_c=raw.contrast+0.35*(ev.contrast-raw.contrast);
        let target_s=raw.saturation+0.60*(ev.saturation-raw.saturation);
        let loss=|v:ColorStats,g:Grade,added_clip:f64,added_luma:f64|0.8*(v.brightness-target_b).abs()+0.6*(v.contrast-target_c).abs()+1.2*(v.saturation-target_s).abs()
            +0.01*((g.brightness-1.).abs()+(g.contrast-1.).abs()+(g.saturation-1.).abs())+2.*added_clip+added_luma;
        let (old_clip,old_luma,_)=paired_color_deltas(&original_frames[i],&old_frames[i])?;
        let local_old=loss(old,base,old_clip,old_luma);old_loss+=local_old;
        let bs=[0.85,0.90,0.95,1.,1.05,1.10,1.15,1.20,base.brightness.clamp(0.85,1.20),(target_b/raw.brightness.max(0.05)).clamp(0.85,1.20)];
        let cs=[0.85,0.90,0.95,1.,1.05,1.10,1.15,base.contrast.clamp(0.85,1.15),(target_c/raw.contrast.max(0.035)).clamp(0.85,1.15)];
        // A warm-midtones heuristic limits the correction, but is not face recognition.
        // Strong muted evidence still allows modest desaturation of warm scenes.
        let lower=if raw.warm>=0.10{0.60}else{0.45};
        let ss=[0.45_f64,0.50,0.55,0.60,0.65,0.70,0.75,0.80,0.85,0.90,0.95,1.];
        let mut local=Vec::new();
        for b in bs{for c in cs{for s in ss{
            if cancelled(){return None;}
            if s<lower{continue;}
            let g=Grade{brightness:b,contrast:c,saturation:s};
            if local.iter().any(|v:&GradeOption|v.grade==g){continue;}
            let frames=color_frames(sample,g)?;
            let (added_clip,added_luma,contrast_safe)=paired_color_deltas(&original_frames[i],&frames)?;
            let n=summarize_colors(&frames);
            if added_clip>0.005||added_luma>0.01||!contrast_safe{continue;}
            let l=loss(n,g,added_clip,added_luma);
            // Avoid sacrificing an individual shot simply to improve a
            // global color score.
            if l>local_old+0.025{continue;}
            local.push(GradeOption{grade:g,stats:n,loss:l,added_clip});
        }}}
        if local.is_empty(){return None;}options.push(local);
    }
    // One bounded DP over the small deterministic options per shot. The
    // adjacent grade delta gate prevents large color/exposure jumps;
    // grade is held constant for the entire Media clip including handles.
    let mut costs:Vec<f64>=options[0].iter().map(|v|v.loss).collect();
    let mut back=Vec::new();
    for i in 1..options.len(){
        if cancelled(){return None;}
        let mut next=vec![f64::INFINITY;options[i].len()];let mut parent=vec![usize::MAX;options[i].len()];
        for (j,n) in options[i].iter().enumerate(){for(k,o)in options[i-1].iter().enumerate(){
            if let Some(dist)=grade_distance(o.grade,n.grade){
                let score=costs[k]+n.loss+0.02*dist;
                if score<next[j]{next[j]=score;parent[j]=k;}
            }
        }}
        costs=next;back.push(parent);
    }
    let (mut idx,best)=costs.iter().enumerate().min_by(|a,b|a.1.total_cmp(b.1))?;
    if !best.is_finite(){return None;}
    let mut picked=vec![0;options.len()];
    for i in (0..options.len()).rev(){
        if idx>=options[i].len(){return None;}picked[i]=idx;if i>0{idx=back[i-1][idx];}
    }
    let chosen=options.iter().zip(picked).map(|(x,i)|x[i]).collect::<Vec<_>>();
    let new_loss=chosen.iter().map(|x|x.loss).sum::<f64>()/chosen.len()as f64;
    let old_loss=old_loss/chosen.len()as f64;
    let measured=median_color(&chosen.iter().map(|x|x.stats).collect::<Vec<_>>());
    if new_loss+0.015>=old_loss||measured.saturation+0.015>=old.saturation{return None;}
    Some(MutedGradeResult{grades:chosen.iter().map(|x|x.grade).collect(),old_loss,new_loss,raw_saturation:orig.saturation,
        old_saturation:old.saturation,projected_saturation:measured.saturation,maximum_added_clipping:chosen.iter().map(|x|x.added_clip).fold(0.,f64::max),warm_guard:warm})
}
/// Prefer repeatedly supported aggregate transition character over merely
/// guessing from the cadence. Gradual evidence requests native moving
/// dissolves rather than reproducing a particular reference transition.
/// An opening/closing fade alone is not evidence about interior boundaries.
pub fn transition_brief(p:&ReferenceStyle)->&'static str {
    use crate::reference_style::TransitionPreference;
    if p.cadence.cut_candidates>0 {
        match p.transitions.as_ref().and_then(|t|t.preference()) {
            Some(TransitionPreference::Abrupt)=>return "hard cuts",
            Some(TransitionPreference::Gradual)=>return if p.cadence.median_shot_seconds<1.7{"dynamic"}else{"smooth transitions"},
            None=>{}
        }
    }
    if p.cadence.confidence>=0.45&&p.cadence.median_shot_seconds<1.7{"hard cuts"}
    else if p.cadence.confidence>=0.45&&p.cadence.median_shot_seconds>=3.0{"smooth transitions"}
    else{"dynamic"}
}

/// An actionable *unordered* mixture requires repeated evidence of both
/// transition families. A fade/dip is adapted to the existing native moving
/// dissolve, never reconstructed as a distinctive reference transition.
pub fn mixed_gradual_fraction(p:&ReferenceStyle)->Option<f64>{
    let t=p.transitions.as_ref()?;
    let gradual=t.fade_dip_candidates.checked_add(t.dissolve_candidates)?;
    let total=t.abrupt_candidates.checked_add(gradual)?;
    if t.confidence<0.60||!t.confidence.is_finite()||t.abrupt_candidates<2||gradual<2
        ||total<4||total!=p.cadence.cut_candidates{return None;}
    Some(gradual as f64/total as f64)
}

/// Choose a quota from the *raw* plan's real available handles. Even targets
/// over its boundary indices avoid replaying any reference timing/order;
/// ties prefer longer safe handles and then earlier raw boundaries.
pub fn mixed_handles(eligible:&[u32],gradual_fraction:f64)->Vec<u32>{
    let mut out=vec![0;eligible.len()];
    if eligible.len()<2||!gradual_fraction.is_finite()||!(0. ..=1.).contains(&gradual_fraction){return out;}
    let boundaries=eligible.len()-1;
    let mut options=eligible.iter().copied().enumerate().skip(1)
        .filter(|(_,h)|*h>=3).collect::<Vec<_>>();
    let allocated=((gradual_fraction*boundaries as f64).round()as usize).min(options.len());
    for k in 0..allocated{
        let target=0.5+(k as f64+0.5)*boundaries as f64/allocated as f64;
        let Some((index,_))=options.iter().enumerate().min_by(|(_,a),(_,b)|{
            (a.0 as f64-target).abs().total_cmp(&(b.0 as f64-target).abs())
                .then_with(||b.1.cmp(&a.1)).then_with(||a.0.cmp(&b.0))
        })else{break;};
        let (i,h)=options.remove(index);out[i]=h;
    }
    out
}

#[cfg(test)]
mod muted_grade_tests{
    use super::*;
    use crate::reference_style::{Cadence,Look,MutedLookEvidence};
    fn profile()->ReferenceStyle{
        ReferenceStyle{duration_seconds:15.,display_aspect:16./9.,landscape:true,sampling_fps:8.,sample_count:120,
            cadence:Cadence{cut_candidates:4,median_shot_seconds:3.,p25_shot_seconds:2.8,p75_shot_seconds:3.2,shots_per_minute:20.,duration_fractions:[0.,0.,1.,0.],confidence:0.80},
            transitions:None,look:Look{brightness:0.57,contrast:0.17,saturation:0.03,global_motion:0.,motion_samples:0},
            muted_look:Some(MutedLookEvidence{brightness:0.57,contrast:0.17,saturation:0.03,saturation_p75:0.05,usable_frames:90,total_frames:120}),
            motion:None,raw_look:Some(Look{brightness:0.42,contrast:0.18,saturation:0.55,global_motion:0.,motion_samples:0}),
            raw_look_sample_count:36,raw_look_sampled_seconds:Some(36.),audio:None,rhythm:None}
    }
    #[test]
    fn repeated_abrupt_fast_policy_is_strict_and_does_not_change_profile(){
        use crate::reference_style::TransitionCharacter;
        let mut p=profile();
        p.duration_seconds=9.45;p.sample_count=76;p.muted_look=None;
        p.cadence=Cadence{cut_candidates:8,median_shot_seconds:1.,p25_shot_seconds:0.875,p75_shot_seconds:1.,shots_per_minute:60.*9./9.45,duration_fractions:[0.,0.89,0.11,0.],confidence:0.78};
        p.transitions=Some(TransitionCharacter{abrupt_candidates:8,fade_dip_candidates:0,dissolve_candidates:0,fractions:[1.,0.,0.],confidence:0.81});
        let old=p.clone();assert!((corroborated_fast_cadence(&p).unwrap()-1.05).abs()<1e-8);assert_eq!(p,old);
        for brief in ["Slow pace, please","Keep longer shots","slower pacing","No cuts","UNCUT"]{assert!(fast_cadence_opt_out(brief));}
        for brief in ["Fast-paced transition","slow-motion camera","use quick cuts"]{assert!(!fast_cadence_opt_out(brief));}
        let mut invalid=p.clone();invalid.cadence.confidence=0.74;assert!(corroborated_fast_cadence(&invalid).is_none());
        let mut invalid=p.clone();invalid.cadence.p75_shot_seconds=1.51;assert!(corroborated_fast_cadence(&invalid).is_none());
        let mut invalid=p.clone();invalid.transitions.as_mut().unwrap().confidence=0.74;assert!(corroborated_fast_cadence(&invalid).is_none());
        let mut invalid=p.clone();invalid.transitions=Some(TransitionCharacter{abrupt_candidates:6,fade_dip_candidates:0,dissolve_candidates:2,fractions:[0.75,0.,0.25],confidence:0.81});assert!(corroborated_fast_cadence(&invalid).is_none());
        let mut invalid=p.clone();invalid.transitions=None;assert!(corroborated_fast_cadence(&invalid).is_none());
        let mut invalid=p.clone();invalid.cadence.duration_fractions=[0.,0.7,0.3,0.];assert!(corroborated_fast_cadence(&invalid).is_none());
        let mut inconsistent=p.clone();inconsistent.duration_seconds=13.;inconsistent.cadence.shots_per_minute=60.*9./13.;assert!(corroborated_fast_cadence(&inconsistent).is_none());
        let invalid=profile();assert!(corroborated_fast_cadence(&invalid).is_none());
    }
    fn samples(colors:[[u8;3];4])->Vec<Option<Vec<u8>>>{
        let mut frame=Vec::new();for y in 0..48{for x in 0..48{frame.extend_from_slice(&colors[((x/12)+(y/12))%4]);}}
        let mut shot=Vec::new();for _ in 0..8{shot.extend_from_slice(&frame)}
        vec![Some(shot.clone()),Some(shot)]
    }
    #[test]
    fn natural_grade_never_darkens_or_flattens_and_falls_back_without_evidence(){
        let mut p=profile();p.look.brightness=0.30;p.look.contrast=0.10;p.look.saturation=0.05;
        let raw=p.raw_look.as_mut().unwrap();raw.brightness=0.60;raw.contrast=0.25;raw.saturation=0.55;
        let s=samples([[20,33,47],[60,70,83],[220,225,235],[247,246,248]]);
        let old=grade(&p);assert!(old.brightness<0.9&&old.contrast<0.9);
        assert_eq!(guarded_natural_grade(&p,&s,true),neutral_grade());
        assert_eq!(guarded_natural_grade(&p,&[None],true),neutral_grade());
        assert_eq!(guarded_natural_grade(&p,&[Some(vec![0;3])],true),neutral_grade());
        p.look.brightness=0.8;p.look.contrast=0.35;p.look.saturation=0.85;
        let mid=samples([[70,90,100],[140,120,100],[155,170,180],[205,195,180]]);
        let mild=guarded_natural_grade(&p,&mid,true);
        assert!((1.0..=1.04).contains(&mild.brightness));assert!((1.0..=1.024).contains(&mild.contrast));
        assert_eq!(mild.saturation,1.);assert_ne!(mild,neutral_grade(),"safe non-destructive adjustment permitted on moderate original samples");
        let lit=samples([[247,247,247],[249,249,249],[250,250,250],[252,252,252]]);
        let protected=guarded_natural_grade(&p,&lit,true);
        for (shot,orig) in lit.iter().zip(shot_color(&lit,neutral_grade()).unwrap()){
            let after=shot_color(std::slice::from_ref(shot),protected).unwrap()[0];assert!(after.clip<=orig.clip+0.005+1e-9);
        }
    }
    #[test]
    fn muted_grade_is_bounded_and_improves_vivid_selected_core(){
        let p=profile();let s=samples([[26,89,151],[58,142,182],[180,214,220],[20,54,98]]);
        assert!(calibrate_muted_grade(&p,&s,&std::sync::atomic::AtomicBool::new(true)).is_none());
        let r=calibrate_muted_grade(&p,&s,&std::sync::atomic::AtomicBool::new(false)).expect("muted color should improve");
        assert!(r.grades.iter().all(|g|(0.45..=1.).contains(&g.saturation)));assert!(r.grades.iter().any(|g|g.saturation<0.75));
        assert!(r.new_loss+0.015<r.old_loss);assert!(r.projected_saturation<r.old_saturation);
        assert!(r.maximum_added_clipping<=0.005+1e-9);
    }
    #[test]
    fn muted_grade_warm_guard_and_missing_or_mixed_evidence(){
        let p=profile();let s=samples([[170,120,85],[197,146,108],[140,98,66],[40,90,155]]);
        if let Some(r)=calibrate_muted_grade(&p,&s,&std::sync::atomic::AtomicBool::new(false)){assert!(r.warm_guard);assert!(r.grades.iter().all(|g|g.saturation>=0.60));}
        let warm=shot_color(&s,Grade{brightness:1.,contrast:1.,saturation:1.}).unwrap();
        assert!(warm.iter().any(|x|x.warm>=0.1));
        assert!(calibrate_muted_grade(&p,&[None],&std::sync::atomic::AtomicBool::new(false)).is_none());
        let mut mixed=p.clone();mixed.muted_look.as_mut().unwrap().saturation_p75=0.5;
        assert!(calibrate_muted_grade(&mixed,&s,&std::sync::atomic::AtomicBool::new(false)).is_none());
    }
    #[test]
    fn paired_clip_and_contrast_cannot_hide_behind_preclipped_flash(){
        let raw=ColorStats{brightness:0.55,contrast:0.2,saturation:0.4,clip:0.,luma_extreme:0.,warm:0.1};
        let flash=ColorStats{brightness:1.,contrast:0.,saturation:0.,clip:1.,luma_extreme:1.,warm:0.};
        let mut before=vec![raw;8];before[0]=flash;
        let mut after=before.clone();after[3].clip=0.04;after[4].luma_extreme=0.03;after[5].contrast=0.05;
        let (clip,luma,safe)=paired_color_deltas(&before,&after).unwrap();
        assert!((clip-0.04).abs()<1e-8&&(luma-0.03).abs()<1e-8&&!safe);
        assert_eq!(summarize_colors(&before).clip,summarize_colors(&after).clip,"independent maxima conceal added clipping");
        let (clip,luma,safe)=paired_color_deltas(&before,&before).unwrap();assert_eq!((clip,luma,safe),(0.,0.,true));
    }
    #[test]
    fn muted_grade_avoids_new_clipping_and_retains_detail(){
        let p=profile();let s=samples([[245,241,235],[240,190,140],[12,20,52],[35,110,190]]);
        if let Some(r)=calibrate_muted_grade(&p,&s,&std::sync::atomic::AtomicBool::new(false)){
            assert!(r.maximum_added_clipping<=0.005+1e-9);
            let raw=shot_color(&s,Grade{brightness:1.,contrast:1.,saturation:1.}).unwrap();
            let candidate=s.iter().zip(&r.grades).map(|(shot,g)|shot_color(std::slice::from_ref(shot),*g).unwrap()[0]).collect::<Vec<_>>();
            assert!(candidate.iter().zip(raw).all(|(n,o)|n.clip<=o.clip+0.005&&n.contrast+0.02>=o.contrast*0.75));
        }
    }
    #[tokio::test]
    #[ignore="requires verified original CC0 raw and reference inputs"]
    async fn actual_real_muted_grade_fixture(){
        use std::{path::PathBuf,sync::atomic::AtomicBool};
        let raw_path=PathBuf::from(std::env::var("EG_REAL_CADENCE_QA_RAW").unwrap());
        let ref_path=PathBuf::from(std::env::var("EG_REAL_COLOR_QA_REF").unwrap());
        let root=std::env::temp_dir().join(format!("eg-real-muted-{}",uuid::Uuid::new_v4().simple()));
        struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
        let _cleanup=Cleanup(root.clone());std::fs::create_dir_all(root.join("media")).unwrap();
        let raw:crate::model::Asset=serde_json::from_value(serde_json::json!({"id":"11111111111111111111111111111111","name":"raw.webm","kind":"video","url":"/media/11111111111111111111111111111111.webm","duration":36.88})).unwrap();
        let reference:crate::model::Asset=serde_json::from_value(serde_json::json!({"id":"22222222222222222222222222222222","name":"reference.mp4","kind":"video","url":"/media/22222222222222222222222222222222.mp4","duration":14.2})).unwrap();
        std::fs::copy(raw_path,root.join("media/11111111111111111111111111111111.webm")).unwrap();
        std::fs::copy(ref_path,root.join("media/22222222222222222222222222222222.mp4")).unwrap();
        let cancel=AtomicBool::new(false);let profile=crate::reference_style::analyze(&root,&reference,&raw,&cancel).await.unwrap();
        let plan=crate::footage::FootagePlan{shots:[150,255,509,628,778].into_iter().map(|source_in_frames|crate::footage::Shot{source_in_frames,frames:90,score:0.65}).collect(),
            source_frames:1106,sample_count:0,has_audio:false,duration_frames:450,display_aspect:16./9.,landscape:true};
        let samples=crate::reference_style::raw_shot_samples(&root,&raw,&plan,30,&cancel).await.unwrap();
        let result=calibrate_muted_grade(&profile,&samples,&cancel);
        println!("ACTUAL CC0 muted reference {:?} raw opening {:?} calibrated {:?}",profile.muted_look,profile.raw_look,result);
        assert!(profile.muted_look.as_ref().is_some_and(|x|x.strong()));
        let r=result.expect("actual selected raw cores support safe muted grade");
        assert!(r.projected_saturation<r.old_saturation&&r.maximum_added_clipping<=0.005+1e-9);
    }
}
