//! Bounded localized state-change selection for explicit silent timelapse edits.
const SIDE:usize=64;const PIXELS:usize=SIDE*SIDE;
fn median(v:&mut [f64])->f64{let n=v.len();if n==0{return 0.}let(left,mid,_)=v.select_nth_unstable_by(n/2,f64::total_cmp);if n%2==1{*mid}else{(left.iter().copied().max_by(f64::total_cmp).unwrap_or(*mid)+*mid)*0.5}}
fn border(i:usize)->bool{let x=i%SIDE;let y=i/SIDE;x<12||x>=52||y<12||y>=52}
fn quality_window(v:&[f64],source:u32,start:u32,len:u32)->f64{
 let lo=start as f64*v.len()as f64/source as f64;let hi=(start+len)as f64*v.len()as f64/source as f64;
 let(mut sum,mut weight,mut poor)=(0.,0.,0.);for i in lo.floor()as usize..(hi.ceil()as usize).min(v.len()){
  let z=(hi.min(i as f64+1.)-lo.max(i as f64)).max(0.);sum+=z*v[i];weight+=z;if v[i]<0.22{poor+=z}
 }if weight>0.{(sum/weight-0.12*poor/weight).clamp(0.,1.)}else{0.}
}
fn selected_samples(n:usize,source:u32,start:u32,len:u32)->Vec<usize>{
 (0..n).filter(|&i|{let t=(i as f64+0.5)*source as f64/n as f64;t>=start as f64&&t<(start+len)as f64}).collect()
}
// A rigid image translation that explains most of the endpoint residual is
// camera-motion evidence. Uniform exposure change is removed before comparing.
fn translation_veto(early:&[f64],late:&[f64])->bool{
 let mut residual=Vec::with_capacity(48*48);
 let mut measure=|dx:isize,dy:isize|{residual.clear();for y in 8..56{for x in 8..56{
  let k=((y as isize+dy)as usize)*SIDE+(x as isize+dx)as usize;residual.push(late[y*SIDE+x]-early[k]);
 }}let m=median(&mut residual);residual.iter().map(|x|(x-m).abs()).sum::<f64>()/residual.len()as f64};
 let zero=measure(0,0);if zero<0.008{return false}
 for dy in -5..=5{for dx in -5..=5{if dx==0&&dy==0{continue}let z=measure(dx,dy);if zero-z>=0.006&&z<=zero*0.55{return true}}}false
}
#[derive(Clone,Copy)]struct Patch{cx:usize,cy:usize,size:usize,score:f64}
fn indices(p:Patch)->impl Iterator<Item=usize>{let y0=p.cy-p.size/2;let x0=p.cx-p.size/2;(y0..y0+p.size).flat_map(move |y|(x0..x0+p.size).map(move |x|y*SIDE+x))}
fn state_patch_policy(pixels:&[u8],sample_ids:&[usize],persistent:bool)->Option<Patch>{
 // Two actual samples at each endpoint, with at least one interior sample.
 // Do not extrapolate sparse or over-budget evidence.
 let n=sample_ids.len();if !(5..=64).contains(&n){return None}
 let frame=|i:usize|&pixels[sample_ids[i]*PIXELS..(sample_ids[i]+1)*PIXELS];
 let early=(0..PIXELS).map(|i|(frame(0)[i]as f64+frame(1)[i]as f64)/510.).collect::<Vec<_>>();
 let late=(0..PIXELS).map(|i|(frame(n-2)[i]as f64+frame(n-1)[i]as f64)/510.).collect::<Vec<_>>();
 let mut ring=Vec::with_capacity(PIXELS);let offsets=(0..n).map(|j|{
  ring.clear();ring.extend((0..PIXELS).filter(|&i|border(i)).map(|i|frame(j)[i]as f64/255.-early[i]));median(&mut ring)
 }).collect::<Vec<_>>();
 let last_offset=(offsets[n-2]+offsets[n-1])*0.5;
 let delta=(0..PIXELS).map(|i|late[i]-early[i]-last_offset).collect::<Vec<_>>();
 let outer_n=(0..PIXELS).filter(|&i|border(i)).count();let outer=(0..PIXELS).filter(|&i|border(i)).map(|i|delta[i].abs()).sum::<f64>()/outer_n as f64;
 if outer>0.05{return None}
 let mut patches=Vec::new();for size in [8usize,12,16]{for cy in (16..=48).step_by(4){for cx in (16..=48).step_by(4){
  let mut p=Patch{cx,cy,size,score:0.};let count=indices(p).filter(|&i|delta[i].abs()>0.03).count();let m=indices(p).map(|i|delta[i].abs()).sum::<f64>()/(size*size)as f64;
  if count<6||count*10<size*size||m<0.014||m<1.4*outer{continue}
  p.score=m*(1.-0.45*(outer/(m+0.001)).clamp(0.,1.));patches.push(p);
 }}}
 patches.sort_by(|a,b|b.score.total_cmp(&a.score).then(a.size.cmp(&b.size)).then(a.cy.cmp(&b.cy)).then(a.cx.cmp(&b.cx)));
 for p in patches.into_iter().take(24){let norm=indices(p).map(|i|delta[i]*delta[i]).sum::<f64>();if norm<1e-8{continue}
  let projection=(0..n).map(|j|indices(p).map(|i|(frame(j)[i]as f64/255.-early[i]-offsets[j])*delta[i]).sum::<f64>()/norm).collect::<Vec<_>>();
  let (mut positive,mut backwards,mut jump)=(0usize,0.0_f64,0.0_f64);
  for w in projection.windows(2){let d=w[1]-w[0];if d>0.07{positive+=1}backwards+=(-d).max(0.);jump=jump.max(d);}
  // Reject one-frame flashes/jumps and repeated reversals. Endpoint
  // averages alone cannot be considered temporal progression.
  if positive<2||backwards>0.40||jump>0.68{continue}
  if persistent{
   let corr=|j:usize,i:usize|frame(j)[i]as f64/255.-early[i]-offsets[j];
   let local=indices(p).map(|i|delta[i].abs()).sum::<f64>()/(p.size*p.size)as f64;
   let mut min_cross=1.0_f64;for j in [0,1]{for k in [n-2,n-1]{min_cross=min_cross.min(indices(p).map(|i|(corr(j,i)-corr(k,i)).abs()).sum::<f64>()/(p.size*p.size)as f64);}}
   if projection[..2].iter().any(|v|v.abs()>0.25)||projection[n-2..].iter().any(|v|(v-1.).abs()>0.25)||min_cross<0.75*local{continue}
  }
  if translation_veto(&early,&late){return None}return Some(p);
 }None
}
fn state_score_policy(pixels:&[u8],sample_ids:&[usize],persistent:bool)->f64{state_patch_policy(pixels,sample_ids,persistent).map_or(0.,|p|p.score)}
fn state_score(pixels:&[u8],sample_ids:&[usize])->f64{state_score_policy(pixels,sample_ids,false)}
/// Caller supplies only measured original pixels, quality and cut bands.
/// Baseline is the existing plan's source-in; None leaves it unchanged.
pub fn choose(pixels:&[u8],quality:&[f64],source:u32,len:u32,fps:u32,cuts:&[(u32,u32)],baseline:u32,skip_prefix:u32)->Option<(u32,f64,f64)>{
 if !(24..=60).contains(&fps)||source==0||source>fps*120||len<fps||len>source||baseline>source-len||skip_prefix>source-len||pixels.len()%PIXELS!=0{return None}
 let n=pixels.len()/PIXELS;if !(5..=240).contains(&n)||quality.len()!=n||quality.iter().any(|v|!v.is_finite()||!(0.0..=1.).contains(v)){return None}
 let clear=|s:u32|s>=skip_prefix&&s<=source-len&&!cuts.iter().any(|&(lo,hi)|lo>=hi||hi>source||s<hi&&s+len>lo);
 if !clear(baseline){return None}
 let before=state_score(pixels,&selected_samples(n,source,baseline,len));let q0=quality_window(quality,source,baseline,len);let cap=source-len;
 if cap<fps/4{return None}
 let stride=n.div_ceil(96).max(1);let mut starts=(0..n).step_by(stride).map(|i|(i as f64*source as f64/n as f64).round()as u32).filter(|&s|s<=cap).collect::<Vec<_>>();starts.extend([cap,skip_prefix]);starts.sort_unstable();starts.dedup();
 let mut best:Option<(u32,f64,f64)>=None;
 for s in starts{if s==baseline||!clear(s){continue}let q=quality_window(quality,source,s,len);if q<0.40||q+0.025<q0{continue}
  let score=state_score(pixels,&selected_samples(n,source,s,len));if score<0.04||score<before+0.025||score<before*1.12{continue}
  if best.is_none_or(|old|score>old.2+1e-9){best=Some((s,before,score))}
 }best
}
#[cfg(test)]mod tests{
 use super::*;
 fn packed(n:usize,f:impl Fn(usize,usize,usize)->u8)->Vec<u8>{let mut a=Vec::with_capacity(n*PIXELS);for i in 0..n{for y in 0..SIDE{for x in 0..SIDE{a.push(f(i,x,y))}}}a}
 #[test]fn localized_progress_beats_opening_exact_duration(){
  let a=packed(20,|i,x,y|if (28..36).contains(&x)&&(28..36).contains(&y){80+(i.saturating_sub(9).min(7)*21)as u8}else{80});
  let q=vec![0.9;20];let result=choose(&a,&q,300,75,30,&[],0,0).expect("localized sustained change");assert!(result.0>=120&&result.0+75<=300);assert!(result.2>result.1+0.025);assert_eq!(choose(&a,&q,300,75,30,&[],0,0),Some(result));
  assert!(choose(&a,&q,300,75,30,&[(120,300)],0,0).is_none());
  let mut poor=q.clone();poor[9..].fill(0.6);assert!(choose(&a,&poor,300,75,30,&[],0,0).is_none());
 }
 #[test]fn uniform_exposure_flash_and_static_do_not_create_story(){
  let uniform=packed(20,|i,_,_|if i==13{200}else{80+(i*4)as u8});let q=vec![1.;20];assert!(choose(&uniform,&q,300,75,30,&[],0,0).is_none());
  let flash=packed(20,|i,x,y|if i==13&&(28..36).contains(&x)&&(28..36).contains(&y){245}else{80});assert!(choose(&flash,&q,300,75,30,&[],0,0).is_none());
  let static_=vec![100;20*PIXELS];assert!(choose(&static_,&q,300,75,30,&[],0,0).is_none());
 }
 #[test]fn rigid_translation_and_malformed_evidence_are_rejected(){
  let a=(0..PIXELS).map(|i|if (25..33).contains(&(i%SIDE))&&(28..36).contains(&(i/SIDE)){0.9}else{0.2}).collect::<Vec<_>>();
  let b=(0..PIXELS).map(|i|if (29..37).contains(&(i%SIDE))&&(28..36).contains(&(i/SIDE)){0.9}else{0.2}).collect::<Vec<_>>();assert!(translation_veto(&a,&b));
  assert!(choose(&[0;17],&[],300,75,30,&[],0,0).is_none());
  assert!(choose(&vec![100;20*PIXELS],&vec![f64::NAN;20],300,75,30,&[],0,0).is_none());
 }
}
fn pair_state_score(pixels:&[u8],a:&[usize],b:&[usize])->f64{
 if a.len()<3||b.len()<3||a.len()+b.len()>64{return 0.}
 let ids=a.iter().chain(b).copied().collect::<Vec<_>>();let n=ids.len();let m=a.len();
 let frame=|j:usize|&pixels[ids[j]*PIXELS..(ids[j]+1)*PIXELS];
 let early=(0..PIXELS).map(|i|(frame(0)[i]as f64+frame(1)[i]as f64)/510.).collect::<Vec<_>>();
 let late=(0..PIXELS).map(|i|(frame(n-2)[i]as f64+frame(n-1)[i]as f64)/510.).collect::<Vec<_>>();
 let mut ring=Vec::with_capacity(PIXELS);let offsets=(0..n).map(|j|{ring.clear();ring.extend((0..PIXELS).filter(|&i|border(i)).map(|i|frame(j)[i]as f64/255.-early[i]));median(&mut ring)}).collect::<Vec<_>>();
 let offset=(offsets[n-2]+offsets[n-1])*0.5;
 let delta=(0..PIXELS).map(|i|late[i]-early[i]-offset).collect::<Vec<_>>();
 let outer_n=(0..PIXELS).filter(|&i|border(i)).count();let outer=(0..PIXELS).filter(|&i|border(i)).map(|i|delta[i].abs()).sum::<f64>()/outer_n as f64;
 if outer>0.05{return 0.}
 let mut patches=Vec::new();for size in [8usize,12,16]{for cy in (16..=48).step_by(4){for cx in (16..=48).step_by(4){
  let mut p=Patch{cx,cy,size,score:0.};let count=indices(p).filter(|&i|delta[i].abs()>0.03).count();let d=indices(p).map(|i|delta[i].abs()).sum::<f64>()/(size*size)as f64;
  if count<6||count*10<size*size||d<0.04||d<1.4*outer{continue}
  p.score=d*(1.-0.45*(outer/(d+0.001)).clamp(0.,1.));patches.push(p);
 }}}
 patches.sort_by(|a,b|b.score.total_cmp(&a.score).then(a.size.cmp(&b.size)).then(a.cy.cmp(&b.cy)).then(a.cx.cmp(&b.cx)));
 for p in patches.into_iter().take(24){let norm=indices(p).map(|i|delta[i]*delta[i]).sum::<f64>();if norm<1e-8{continue}
  let corr=|j:usize,i:usize|frame(j)[i]as f64/255.-early[i]-offsets[j];
  let proj=(0..n).map(|j|indices(p).map(|i|corr(j,i)*delta[i]).sum::<f64>()/norm).collect::<Vec<_>>();
  let local=indices(p).map(|i|delta[i].abs()).sum::<f64>()/(p.size*p.size)as f64;
  let mut min_cross=1.0_f64;for j in [0,1]{for k in [n-2,n-1]{min_cross=min_cross.min(indices(p).map(|i|(corr(j,i)-corr(k,i)).abs()).sum::<f64>()/(p.size*p.size)as f64);}}
  let progression_ok=|v:&[f64]|{let mut back=0.0_f64;let mut jump=0.0_f64;for w in v.windows(2){let d=w[1]-w[0];back+=(-d).max(0.);jump=jump.max(d);}back<=0.40&&jump<=0.68};
  if proj[..2].iter().any(|v|v.abs()>0.25)||proj[n-2..].iter().any(|v|(v-1.).abs()>0.25)||min_cross<0.75*local
   ||proj[m]-proj[m-1]<0.12||((proj[m-1]-proj[0])<0.10&&(proj[n-1]-proj[m])<0.10)
   ||!progression_ok(&proj[..m])||!progression_ok(&proj[m..]){continue}
  if translation_veto(&early,&late){return 0.}return p.score;
 }0.
}
/// Two disjoint source-state intervals, not a claim of continuity across the gap.
/// Only caller-approved explicit concise silent timelapse closing may use it.
pub fn choose_closing_pair(pixels:&[u8],quality:&[f64],source:u32,len:u32,fps:u32,cuts:&[(u32,u32)],baseline:u32,skip_prefix:u32)->Option<([(u32,u32);2],f64,f64)>{
 if !(24..=60).contains(&fps)||source==0||source>fps*120||len<fps*3||len>fps*7||len>source||baseline>source-len||skip_prefix>source-len||pixels.len()%PIXELS!=0||cuts.is_empty()||cuts.len()>16||cuts.iter().any(|&(lo,hi)|lo>=hi||hi>source)||cuts.windows(2).any(|p|p[0].1>p[1].0){return None}
 let n=pixels.len()/PIXELS;if !(6..=240).contains(&n)||quality.len()!=n||quality.iter().any(|v|!v.is_finite()||!(0.0..=1.).contains(v)){return None}
 let clear=|s:u32,l:u32|s>=skip_prefix&&l<=source&&s<=source-l&&!cuts.iter().any(|&(lo,hi)|s<hi&&s+l>lo);
 if !clear(baseline,len){return None}
 let before=state_score(pixels,&selected_samples(n,source,baseline,len));let q0=quality_window(quality,source,baseline,len);
 let min=(3*fps).div_ceil(2);let step=(fps/2).max(1);if min*2>len{return None}
 let mut splits=(min..=len-min).step_by(step as usize).collect::<Vec<_>>();splits.push(len-min);splits.sort_unstable();splits.dedup();splits.sort_by_key(|&x|(x.abs_diff(len/2),x));
 let windows=|l:u32|{
  let stride=n.div_ceil(32).max(1);let cap=source-l;
  let mut starts=(0..n).step_by(stride).map(|i|(i as f64*source as f64/n as f64).round()as u32).filter(|&s|s<=cap).collect::<Vec<_>>();starts.extend([cap,skip_prefix]);for &(lo,hi) in cuts{if hi<=cap{starts.push(hi)}if let Some(x)=lo.checked_sub(l){if x<=cap{starts.push(x)}}}starts.sort_unstable();starts.dedup();
  starts.into_iter().filter(|&s|clear(s,l)).filter_map(|s|{let q=quality_window(quality,source,s,l);let ids=selected_samples(n,source,s,l);(q>=0.40&&q+0.025>=q0&&ids.len()>=3).then_some((s,ids))}).collect::<Vec<_>>()
 };
 let mut best:Option<([(u32,u32);2],f64,f64)>=None;
 for l in splits{let r=len-l;let a=windows(l);let b=windows(r);let mut pairs=Vec::new();
  for (i,(s,_)) in a.iter().enumerate(){for(j,(t,_))in b.iter().enumerate(){let end=*s+l;if *t<end+(fps/2)||*t-end>fps*30||!cuts.iter().any(|&(lo,hi)|end<=lo&&hi<=*t){continue}pairs.push((i,j));}}
  let stride=pairs.len().div_ceil(256).max(1);
  for (i,j) in pairs.into_iter().step_by(stride){let(s,ids_a)=&a[i];let(t,ids_b)=&b[j];let score=(pair_state_score(pixels,ids_a,ids_b)-0.02).max(0.);if score<before+0.04||score<before*1.12{continue}
   if best.is_none_or(|old|score>old.2+1e-9){best=Some(([(*s,l),(*t,r)],before,score));}
  }
 }best
}
#[cfg(test)]mod closing_pair_tests{
 use super::*;
 fn packed(n:usize,mode:u8)->Vec<u8>{let mut a=Vec::with_capacity(n*PIXELS);for i in 0..n{for y in 0..SIDE{for x in 0..SIDE{
  let center=(28..36).contains(&x)&&(28..36).contains(&y);
  let v=match mode{0 if center=>if i<12{80+(i*2)as u8}else{(140+(i-12)*5).min(230)as u8},1 if center&&i==20=>245,2=>80+(i*3)as u8,_=>80};a.push(v)
 }}}a}
 #[test]fn closing_pair_observes_two_states_without_crossing_cut(){
  let a=packed(30,0);let q=vec![0.9;30];let cut=[(180,185)];
  let (p,before,after)=choose_closing_pair(&a,&q,450,135,30,&cut,0,0).expect("cut-separated local progression");
  assert_eq!(p[0].1+p[1].1,135);assert!(p[0].1>=45&&p[1].1>=45);assert!(p[0].0+p[0].1<=180&&p[1].0>=185&&p[0].0+p[0].1+15<=p[1].0&&p[1].0+p[1].1<=450);assert!(after>=before+0.04);assert_eq!(choose_closing_pair(&a,&q,450,135,30,&cut,0,0),Some((p,before,after)));
  assert!(choose_closing_pair(&a,&q,450,135,30,&[],0,0).is_none());let mut bad=q.clone();bad[12..].fill(0.55);assert!(choose_closing_pair(&a,&bad,450,135,30,&cut,0,0).is_none());
 }
 #[test]fn closing_pair_rejects_flash_exposure_static_and_bad_cuts(){
  let q=vec![0.9;30];for mode in [1,2,3]{assert!(choose_closing_pair(&packed(30,mode),&q,450,135,30,&[(180,185)],0,0).is_none());}
  assert!(choose_closing_pair(&packed(30,0),&q,450,135,30,&[(185,180)],0,0).is_none());
  assert!(choose_closing_pair(&packed(30,0),&q,450,135,30,&[(90,100)],0,0).is_none());
 }
}
/// A sampled visual-state transformation in one original source. Segments
/// are (source-in frames, length frames); no identity or life-cycle claim.
#[derive(Clone,Debug,PartialEq)]
pub struct TransformationProof{pub segments:Vec<(u32,u32)>,pub score:f64,pub quality:f64,pub terminal_difference:Option<f64>}
/// Absolute, comparable localized visual evidence at the requested exact
/// frame budget. The caller explicitly authorizes choosing one source.
/// No duration reduction, new media, motion synthesis, overlap or retime.
pub fn best_transform(pixels:&[u8],quality:&[f64],source:u32,len:u32,fps:u32,cuts:&[(u32,u32)],skip_prefix:u32)->Option<TransformationProof>{
 if !(24..=60).contains(&fps)||source==0||source>fps*120||len<fps||len>source||skip_prefix>source-len||pixels.len()%PIXELS!=0||cuts.len()>32||cuts.iter().any(|&(lo,hi)|lo>=hi||hi>source)||cuts.windows(2).any(|p|p[0].1>p[1].0){return None}
 let n=pixels.len()/PIXELS;if !(5..=240).contains(&n)||quality.len()!=n||quality.iter().any(|v|!v.is_finite()||!(0.0..=1.0).contains(v)){return None}
 let clear=|s:u32,l:u32|s>=skip_prefix&&l<=source&&s<=source-l&&!cuts.iter().any(|&(lo,hi)|s<hi&&s+l>lo);
 let q0=quality_window(quality,source,skip_prefix,len);
 let windows=|l:u32,max_starts:usize,min_samples:usize|{
  if l==0||l>source{return Vec::new()}
  let stride=n.div_ceil(max_starts).max(1);let cap=source-l;
  let mut starts=(0..n).step_by(stride).map(|i|(i as f64*source as f64/n as f64).round()as u32).filter(|&s|s<=cap).collect::<Vec<_>>();starts.extend([cap,skip_prefix]);for &(lo,hi) in cuts{if hi<=cap{starts.push(hi)}if let Some(x)=lo.checked_sub(l){if x<=cap{starts.push(x)}}}starts.sort_unstable();starts.dedup();
  starts.into_iter().filter(|&s|clear(s,l)).filter_map(|s|{let q=quality_window(quality,source,s,l);let ids=selected_samples(n,source,s,l);(q>=0.40&&q+0.025>=q0&&ids.len()>=min_samples&&ids.len()<=64).then_some((s,q,ids))}).collect::<Vec<_>>()
 };
 let mut continuous:Option<TransformationProof>=None;
 for (s,q,ids) in windows(len,96,5){let score=state_score_policy(pixels,&ids,true);if score<0.04{continue}
  if continuous.as_ref().is_none_or(|p|score>p.score+1e-9){continuous=Some(TransformationProof{segments:vec![(s,len)],score,quality:q,terminal_difference:None});}
 }
 if cuts.is_empty()||cuts.len()>16||len<fps*3||len>fps*7{return continuous}
 let min=(3*fps).div_ceil(2);let step=(fps/2).max(1);if min*2>len{return continuous}
 let mut splits=(min..=len-min).step_by(step as usize).collect::<Vec<_>>();splits.push(len-min);splits.sort_unstable();splits.dedup();splits.sort_by_key(|&x|(x.abs_diff(len/2),x));
 let mut pair:Option<TransformationProof>=None;
 for l in splits{let r=len-l;let a=windows(l,32,3);let b=windows(r,32,3);let mut proposals=Vec::new();
  for(i,(s,_,_))in a.iter().enumerate(){for(j,(t,_,_))in b.iter().enumerate(){let end=*s+l;if *t<end+fps/2||*t-end>fps*30||!cuts.iter().any(|&(lo,hi)|end<=lo&&hi<=*t){continue}proposals.push((i,j));}}
  let stride=proposals.len().div_ceil(256).max(1);
  for (i,j) in proposals.into_iter().step_by(stride){let(s,qa,ids_a)=&a[i];let(t,qb,ids_b)=&b[j];let score=(pair_state_score(pixels,ids_a,ids_b)-0.02).max(0.);if score<0.04{continue}
   let segments=vec![(*s,l),(*t,r)];let q=(*qa*l as f64+*qb*r as f64)/len as f64;let mut terminal_difference=None;
   if let Some(p)=&continuous{
    if score<p.score+0.04{
     // Near-tie preference does not weaken the independent pair proof:
     // require positive absolute/relative score gain AND stronger measured
     // later terminal state, with no quality loss or reused terminal samples.
     let (old_start,old_len)=p.segments[0];let old_end=old_start+old_len;
     if score<p.score+0.025||score<p.score*1.10||q+0.025<p.quality||*t<old_end+fps/4{continue}
     let prior=selected_samples(n,source,old_start,old_len);let terminal=terminal_difference_score(pixels,&prior,ids_b);
     if terminal<0.10||terminal<p.score*0.35{continue}terminal_difference=Some(terminal);
    }
   }
   let earlier=|p:&TransformationProof|(segments[0].0,segments[1].0,segments[0].1)<(p.segments[0].0,p.segments[1].0,p.segments[0].1);
   if pair.as_ref().is_none_or(|p|score>p.score+1e-9||(score-p.score).abs()<=1e-9&&(terminal_difference.unwrap_or(0.)>p.terminal_difference.unwrap_or(0.)+1e-9||(terminal_difference.unwrap_or(0.)-p.terminal_difference.unwrap_or(0.)).abs()<=1e-9&&earlier(p))){pair=Some(TransformationProof{segments,score,quality:q,terminal_difference});}
  }
 }pair.or(continuous)
}
#[cfg(test)]mod best_transform_tests{
 use super::*;
 fn packed(n:usize,f:impl Fn(usize,usize,usize)->u8)->Vec<u8>{let mut a=Vec::with_capacity(n*PIXELS);for i in 0..n{for y in 0..SIDE{for x in 0..SIDE{a.push(f(i,x,y))}}}a}
 fn center(x:usize,y:usize)->bool{(28..36).contains(&x)&&(28..36).contains(&y)}
 #[test]fn coherent_absolute_best_and_earliest_tie(){
  let a=packed(40,|i,x,y|if center(x,y){if i<10{80+(i*12)as u8}else if (20..30).contains(&i){80+((i-20)*12)as u8}else{80}}else{80});
  let q=vec![0.9;40];let cuts=[(150,165),(285,300),(450,465)];
  let p=best_transform(&a,&q,600,150,30,&cuts,0).expect("absolute visual progression");assert_eq!(p.segments,vec![(0,150)]);assert!(p.score>=0.04&&p.quality>=0.89);assert_eq!(best_transform(&a,&q,600,150,30,&cuts,0),Some(p));
 }
 #[test]fn coherent_pair_requires_stronger_cut_separated_progress(){
  let a=packed(30,|i,x,y|if center(x,y){if i<12{80+(i*2)as u8}else{(140+(i-12)*4).min(230)as u8}}else{80});let q=vec![0.9;30];let cuts=[(180,195)];
  let p=best_transform(&a,&q,450,150,30,&cuts,0).expect("strong sampled progression");assert_eq!(p.segments.len(),2);assert_eq!(p.segments.iter().map(|s|s.1).sum::<u32>(),150);assert!(p.segments[0].1>=45&&p.segments[1].1>=45);assert!(p.segments[0].0+p.segments[0].1<=180&&p.segments[1].0>=195&&p.segments[0].0+p.segments[0].1+15<=p.segments[1].0&&p.segments[1].0+p.segments[1].1<=450);assert!(p.score>=0.04);
 }
 #[test]fn coherent_static_flash_exposure_quality_and_hidden_cut_fail(){
  let q=vec![0.9;30];let static_=packed(30,|_,_,_|100);let flash=packed(30,|i,x,y|if i==20&&center(x,y){245}else{80});let exposure=packed(30,|i,_,_|80+(i*3)as u8);
  for a in [&static_,&flash,&exposure]{assert!(best_transform(a,&q,450,150,30,&[(180,195)],0).is_none());}
  let growth=packed(30,|i,x,y|if center(x,y){80+(i.saturating_sub(15).min(10)*14)as u8}else{80});let mut bad=q.clone();bad[12..].fill(0.55);assert!(best_transform(&growth,&bad,450,150,30,&[(180,195)],0).is_none());
  let tiny_phases=(30..450).step_by(30).map(|s|(s,s+2)).collect::<Vec<_>>();assert!(best_transform(&growth,&q,450,150,30,&tiny_phases,0).is_none());
  assert!(best_transform(&growth,&q,450,150,30,&[(200,180)],0).is_none());assert!(best_transform(&growth,&q,450,451,30,&[],0).is_none());
 }
}

/// Independently compare a previously verified continuous terminal state
/// with actual later closing samples. No claim of same identity/completion.
fn terminal_difference_score(pixels:&[u8],prior:&[usize],closing:&[usize])->f64{
 if prior.len()<2||closing.len()<3||closing.len()>62||prior.last()>=closing.first(){return 0.}
 let ids=prior[prior.len()-2..].iter().chain(closing).copied().collect::<Vec<_>>();let n=ids.len();
 let frame=|j:usize|&pixels[ids[j]*PIXELS..(ids[j]+1)*PIXELS];
 let early=(0..PIXELS).map(|i|(frame(0)[i]as f64+frame(1)[i]as f64)/510.).collect::<Vec<_>>();
 let late=(0..PIXELS).map(|i|(frame(n-2)[i]as f64+frame(n-1)[i]as f64)/510.).collect::<Vec<_>>();
 let mut ring=Vec::with_capacity(PIXELS);let offsets=(0..n).map(|j|{ring.clear();ring.extend((0..PIXELS).filter(|&i|border(i)).map(|i|frame(j)[i]as f64/255.-early[i]));median(&mut ring)}).collect::<Vec<_>>();
 let offset=(offsets[n-2]+offsets[n-1])*0.5;
 let delta=(0..PIXELS).map(|i|late[i]-early[i]-offset).collect::<Vec<_>>();
 let outer_n=(0..PIXELS).filter(|&i|border(i)).count();let outer=(0..PIXELS).filter(|&i|border(i)).map(|i|delta[i].abs()).sum::<f64>()/outer_n as f64;if outer>0.05{return 0.}
 let mut patches=Vec::new();for size in [8usize,12,16]{for cy in (16..=48).step_by(4){for cx in (16..=48).step_by(4){
  let mut p=Patch{cx,cy,size,score:0.};let count=indices(p).filter(|&i|delta[i].abs()>0.03).count();let d=indices(p).map(|i|delta[i].abs()).sum::<f64>()/(size*size)as f64;
  if count<6||count*10<size*size||d<0.10||d<1.4*outer{continue}p.score=d*(1.-0.45*(outer/(d+0.001)).clamp(0.,1.));patches.push(p);
 }}}
 patches.sort_by(|a,b|b.score.total_cmp(&a.score).then(a.size.cmp(&b.size)).then(a.cy.cmp(&b.cy)).then(a.cx.cmp(&b.cx)));
 for p in patches.into_iter().take(24){let norm=indices(p).map(|i|delta[i]*delta[i]).sum::<f64>();if norm<1e-8{continue}
  let corr=|j:usize,i:usize|frame(j)[i]as f64/255.-early[i]-offsets[j];
  let proj=(0..n).map(|j|indices(p).map(|i|corr(j,i)*delta[i]).sum::<f64>()/norm).collect::<Vec<_>>();
  let local=indices(p).map(|i|delta[i].abs()).sum::<f64>()/(p.size*p.size)as f64;
  let mut min_cross=1.0_f64;for j in [0,1]{for k in [n-2,n-1]{min_cross=min_cross.min(indices(p).map(|i|(corr(j,i)-corr(k,i)).abs()).sum::<f64>()/(p.size*p.size)as f64);}}
  if proj[..2].iter().any(|v|v.abs()>0.25)||proj[n-2..].iter().any(|v|(v-1.).abs()>0.25)||min_cross<0.75*local{continue}
  // Evidence must progress inside the later clip; a difference between
  // disconnected static images or one transient flash isn't enough.
  let(mut positive,mut back,mut jump)=(0usize,0.0_f64,0.0_f64);for w in proj[2..].windows(2){let d=w[1]-w[0];if d>0.07{positive+=1}back+=(-d).max(0.);jump=jump.max(d);}
  if positive<2||proj[n-1]-proj[2]<0.15||back>0.40||jump>0.68{continue}if translation_veto(&early,&late){return 0.}return p.score;
 }0.
}
#[cfg(test)]mod terminal_evidence_tests{
 use super::*;
 fn packed(n:usize,f:impl Fn(usize,usize,usize)->u8)->Vec<u8>{let mut a=Vec::with_capacity(n*PIXELS);for i in 0..n{for y in 0..SIDE{for x in 0..SIDE{a.push(f(i,x,y))}}}a}
 fn center(x:usize,y:usize)->bool{(28..36).contains(&x)&&(28..36).contains(&y)}
 #[test]fn terminal_positive_vs_equal_flash_exposure_translation(){
  let ids=[0,1];let late=[2,3,4,5,6];
  let positive=packed(7,|i,x,y|if center(x,y){[80,80,105,128,148,171,173][i]}else{80});assert!(terminal_difference_score(&positive,&ids,&late)>=0.10);
  let equal=packed(7,|_,x,y|if center(x,y){160}else{80});assert_eq!(terminal_difference_score(&equal,&ids,&late),0.);
  let flash=packed(7,|i,x,y|if i==6&&center(x,y){245}else{80});assert_eq!(terminal_difference_score(&flash,&ids,&late),0.);
  let exposure=packed(7,|i,x,y|if center(x,y){100+(i*10)as u8}else{60+(i*10)as u8});assert_eq!(terminal_difference_score(&exposure,&ids,&late),0.);
  let pan=packed(7,|i,x,y|{let shift=i.saturating_sub(1).min(4);if (28+shift..36+shift).contains(&x)&&(28..36).contains(&y){220}else{80}});assert_eq!(terminal_difference_score(&pan,&ids,&late),0.);
  assert_eq!(terminal_difference_score(&positive,&[0,1,3],&late),0.);
 }
 #[test]fn coherent_near_tie_pair_has_independent_later_state(){
  let a=packed(30,|i,x,y|{
   if (24..32).contains(&x)&&(24..32).contains(&y){80+(i.min(9)*10)as u8}
   else if (40..48).contains(&x)&&(32..40).contains(&y)&&i>=13{(125+((i-13)*12)).min(175)as u8}else{80}
  });let q=vec![0.9;30];let p=best_transform(&a,&q,450,150,30,&[(180,195)],0).expect("supported positive transformation");
  assert_eq!(p.segments.len(),2);assert_eq!(p.segments.iter().map(|s|s.1).sum::<u32>(),150);assert!(p.segments[0].0+p.segments[0].1+15<=p.segments[1].0);assert!(p.terminal_difference.is_some_and(|v|v>=0.10));assert!(p.score<0.354&&p.score>0.338);
 }
}

/// Original context ending at the last independently verified anchor.
/// Internal source-cut bands remain untouched, in original source frames.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct SourceArc{pub start:u32,pub frames:u32,pub internal_cut_bands:Vec<(u32,u32)>}
/// Explicit opt-in source-context mode only. Never infer the missing time
/// before an anchor, append a later tail, retime, or remove internal edits.
pub fn source_arc(anchor:&TransformationProof,source:u32,requested:u32,fps:u32,cuts:&[(u32,u32)],skip_prefix:u32,concise:bool)->Option<SourceArc>{
 if !matches!(fps,24|25|30|60)||source==0||source>fps*120||requested<fps*5||skip_prefix>=source||!(1..=2).contains(&anchor.segments.len())||!anchor.score.is_finite()||!(0.04..=1.).contains(&anchor.score)||!anchor.quality.is_finite()||!(0.40..=1.).contains(&anchor.quality)||cuts.len()>1024||cuts.iter().any(|&(lo,hi)|lo>=hi||hi>source)||cuts.windows(2).any(|p|p[0].1>p[1].0){return None}
 let clear=|s:u32,n:u32|n>0&&s>=skip_prefix&&s.checked_add(n).is_some_and(|end|end<=source&&!cuts.iter().any(|&(lo,hi)|s<hi&&end>lo));
 if anchor.segments.iter().any(|&(s,n)|!clear(s,n)){return None}
 let first=anchor.segments[0].0;let (last,n)=*anchor.segments.last()?;let end=last.checked_add(n)?;
 if anchor.segments.len()==1&&n<fps{return None}
 if anchor.segments.len()==2{
  let (s,a)=anchor.segments[0];let a_end=s.checked_add(a)?;let minimum=(fps*3).div_ceil(2);
  if a<minimum||n<minimum||a_end.checked_add(fps/2).is_none_or(|min_start|last<min_start)||!cuts.iter().any(|&(lo,hi)|a_end<=lo&&hi<=last){return None}
 }
 // Arc ends exactly on latest verified anchor endpoint. Never use spare
 // original frames after that endpoint as duration filler.
 let available=end.checked_sub(skip_prefix)?;let wanted=if available>=requested{requested}else if concise{available}else{return None};
 let mut start=end.checked_sub(wanted)?;if start>first{return None}
 // Avoid opening inside a measured source-change band. With explicit
 // concise permission choose the largest allowed shorter arc instead.
 if let Some(&(_,hi))=cuts.iter().find(|&&(lo,hi)|start>=lo&&start<hi){if !concise{return None}start=hi;}
 let frames=end.checked_sub(start)?;if start>first||frames<fps*5||frames>requested||(!concise&&frames!=requested){return None}
 let internal_cut_bands=cuts.iter().copied().filter(|&(lo,hi)|start<hi&&end>lo).collect::<Vec<_>>();
 if internal_cut_bands.iter().any(|&(lo,hi)|lo<start||hi>end){return None}
 Some(SourceArc{start,frames,internal_cut_bands})
}
#[cfg(test)]mod source_arc_tests{
 use super::*;
 fn anchor(segments:Vec<(u32,u32)>)->TransformationProof{TransformationProof{segments,score:0.24,quality:0.9,terminal_difference:None}}
 #[test]fn exact_arc_extends_backward_preserving_all_internal_source_cuts(){
  let a=anchor(vec![(420,150)]);let cuts=[(240,243),(370,373)];
  let arc=source_arc(&a,620,450,30,&cuts,0,false).unwrap();assert_eq!(arc,SourceArc{start:120,frames:450,internal_cut_bands:cuts.to_vec()});assert_eq!(arc.start+arc.frames,570);
  let pair=anchor(vec![(300,60),(420,90)]);let arc=source_arc(&pair,620,450,30,&cuts,0,false).unwrap();assert_eq!(arc.start+arc.frames,510);assert!(arc.start<=300&&arc.frames==450);
  assert!(source_arc(&pair,620,150,30,&cuts,0,false).is_none());assert!(source_arc(&pair,620,150,30,&cuts,0,true).is_none());
 }
 #[test]fn only_explicit_concise_may_reduce_context_for_title_or_cut_boundary(){
  let a=anchor(vec![(420,150)]);assert!(source_arc(&a,620,450,30,&[],140,false).is_none());assert_eq!(source_arc(&a,620,450,30,&[],140,true).unwrap().frames,430);
  let cuts=[(119,125),(240,243)];assert!(source_arc(&a,620,450,30,&cuts,0,false).is_none());let arc=source_arc(&a,620,450,30,&cuts,0,true).unwrap();assert_eq!((arc.start,arc.frames),(125,445));assert_eq!(arc.internal_cut_bands,vec![(240,243)]);
  let early=anchor(vec![(10,150)]);assert!(source_arc(&early,620,450,30,&[],0,false).is_none());assert_eq!(source_arc(&early,620,450,30,&[],0,true).unwrap().frames,160);
 }
 #[test]fn no_unverified_or_bad_anchor_and_no_cut_crossed_by_anchor(){
  let mut a=anchor(vec![(420,150)]);a.score=0.;assert!(source_arc(&a,620,450,30,&[],0,true).is_none());a.score=0.24;a.quality=0.2;assert!(source_arc(&a,620,450,30,&[],0,true).is_none());
  let a=anchor(vec![(420,150)]);assert!(source_arc(&a,620,450,30,&[(450,453)],0,false).is_none());assert!(source_arc(&a,560,450,30,&[],0,false).is_none());
  let overlap=anchor(vec![(300,120),(400,90)]);assert!(source_arc(&overlap,620,450,30,&[(360,363)],0,true).is_none());let unsupported_pair=anchor(vec![(300,60),(420,90)]);assert!(source_arc(&unsupported_pair,620,450,30,&[],0,true).is_none());
 }
}

#[derive(Clone,Debug,PartialEq)]
pub struct LocalizedDetailProof {
 pub source_in_frames:u32,pub frames:u32,pub fps:u32,
 pub source_aspect:f64,pub panel_aspect:f64,pub focus_x:f64,
 pub patch_bounds:(usize,usize,usize,usize), // half-open x0,y0,x1,y1 in 64x64 normalized raster
 pub score:f64,pub sample_count:usize,
}
/// Only a strict localized CHANGE patch, not subject detection or identity.
pub fn localized_detail(pixels:&[u8],quality:&[f64],source:u32,fps:u32,cuts:&[(u32,u32)],skip_prefix:u32,anchor:&TransformationProof,source_aspect:f64)->Option<LocalizedDetailProof>{
 if !matches!(fps,24|25|30|60)||source==0||source>fps*120||!source_aspect.is_finite()||!(1.5..=2.4).contains(&source_aspect)||pixels.len()%PIXELS!=0||anchor.segments.len()!=1||anchor.terminal_difference.is_some()||!anchor.score.is_finite()||!(0.12..=1.).contains(&anchor.score)||!anchor.quality.is_finite()||!(0.40..=1.).contains(&anchor.quality)||cuts.len()>32||cuts.iter().any(|&(lo,hi)|lo>=hi||hi>source)||cuts.windows(2).any(|p|p[0].1>p[1].0){return None}
 let n=pixels.len()/PIXELS;if !(5..=240).contains(&n)||quality.len()!=n||quality.iter().any(|v|!v.is_finite()||!(0.0..=1.).contains(v)){return None}
 let(s,l)=anchor.segments[0];if l<(3*fps).div_ceil(2)||l>fps*6||l>source||s<skip_prefix||s>source-l||skip_prefix>source-l||cuts.iter().any(|&(lo,hi)|s<hi&&s+l>lo){return None}
 let q=quality_window(quality,source,s,l);let q0=quality_window(quality,source,skip_prefix,l);if q<0.40||q+0.025<q0||(q-anchor.quality).abs()>1e-9{return None}
 let ids=selected_samples(n,source,s,l);let p=state_patch_policy(pixels,&ids,true)?;
 if p.score<0.12||(p.score-anchor.score).abs()>1e-9{return None}
 let(x0,y0)=(p.cx-p.size/2,p.cy-p.size/2);let (x1,y1)=(x0+p.size,y0+p.size);
 let half=0.5/source_aspect;let margin=2.0/SIDE as f64;
 let focus_x=(p.cx as f64/SIDE as f64).clamp(half,1.-half);
 if x0 as f64/(SIDE as f64)<focus_x-half+margin||x1 as f64/(SIDE as f64)>focus_x+half-margin{return None}
 Some(LocalizedDetailProof{source_in_frames:s,frames:l,fps,source_aspect,panel_aspect:1.,focus_x,patch_bounds:(x0,y0,x1,y1),score:p.score,sample_count:ids.len()})
}
#[cfg(test)]mod localized_detail_tests{
 use super::*;
 fn fixture()->(Vec<u8>,Vec<f64>){let steps=[0u8,0,20,40,60,80,100,120,120,120];let mut pixels=Vec::new();for d in steps{for y in 0..SIDE{for x in 0..SIDE{pixels.push(if (36..44).contains(&x)&&(28..36).contains(&y){80+d}else{80})}}}(pixels,vec![0.9;10])}
 #[test]fn detail_uses_real_accepted_patch_not_center_guess(){let (px,q)=fixture();let a=best_transform(&px,&q,150,150,30,&[],0).unwrap();let p=localized_detail(&px,&q,150,30,&[],0,&a,16./9.).unwrap();assert_eq!(p.score,a.score);assert_eq!(p.sample_count,10);assert_eq!(p.patch_bounds,(36,28,44,36));assert_eq!(p.focus_x,40./64.);assert_eq!(p.panel_aspect,1.);assert_eq!((p.source_in_frames,p.frames),(0,150));}
 #[test]fn detail_rejects_fake_stale_cut_bad_aspect_and_pair(){let(px,q)=fixture();let a=best_transform(&px,&q,150,150,30,&[],0).unwrap();assert!(localized_detail(&px,&q,150,30,&[(30,31)],0,&a,1.8).is_none());assert!(localized_detail(&px,&q,150,30,&[],1,&a,1.8).is_none());for ar in [1.4,2.5,f64::NAN]{assert!(localized_detail(&px,&q,150,30,&[],0,&a,ar).is_none());}let mut bad=a.clone();bad.score+=0.001;assert!(localized_detail(&px,&q,150,30,&[],0,&bad,1.8).is_none());bad=a.clone();bad.quality-=0.01;assert!(localized_detail(&px,&q,150,30,&[],0,&bad,1.8).is_none());bad=a.clone();bad.segments=vec![(0,45),(75,75)];assert!(localized_detail(&px,&q,150,30,&[],0,&bad,1.8).is_none());let static_=vec![100;px.len()];assert!(localized_detail(&static_,&q,150,30,&[],0,&a,1.8).is_none());}
}
