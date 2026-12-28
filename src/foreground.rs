//! Selection-only evidence of a localized changing foreground-like region on
//! a largely stationary textured background. This does not identify a rider,
//! bicycle, sport, object identity, action, or permission to crop.
use std::sync::atomic::{AtomicBool,Ordering};
pub const W:usize=160;
pub const H:usize=90;
pub const N:usize=W*H;
pub const CAP:usize=302;

#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Region{pub time:f64,pub l:f64,pub t:f64,pub r:f64,pub b:f64,area:usize}
impl Region{
 fn height(self)->f64{self.b-self.t}
 fn center(self)->(f64,f64){((self.l+self.r)/2.,(self.t+self.b)/2.)}
 fn distance(self,other:Self)->f64{let(a,b)=self.center();let(c,d)=other.center();(a-c).hypot(b-d)}
}
#[derive(Clone,Debug)]
pub struct Phase{pub start:f64,pub end:f64,points:Vec<(f64,Vec<Region>)>}
#[derive(Clone,Debug)]
pub struct Evidence{pub score:f64,pub total:usize,pub active:usize,pub regions:Vec<Region>}
fn med<T:Ord+Copy>(slice:&mut[T])->T{let n=slice.len()/2;*slice.select_nth_unstable(n).1}
fn median_f64(mut a:Vec<f64>)->f64{a.sort_by(f64::total_cmp);a[a.len()/2]}
fn gradient(a:&[u8],i:usize)->(i32,i32){
 let x=i%W;let y=i/W;
 let l=a[y*W+x.saturating_sub(1)]as i32;let r=a[y*W+(x+1).min(W-1)]as i32;
 let t=a[y.saturating_sub(1)*W+x]as i32;let b=a[(y+1).min(H-1)*W+x]as i32;
 (r-l,b-t) // twice the centered gradient
}
fn neighborhood(i:usize)->impl Iterator<Item=usize>{
 let x=i%W;let y=i/W;
 (y.saturating_sub(1)..=(y+1).min(H-1)).flat_map(move|yy|(x.saturating_sub(1)..=(x+1).min(W-1)).map(move|xx|yy*W+xx))
}
fn close(mask:&[bool])->Vec<bool>{
 let d=(0..N).map(|i|neighborhood(i).any(|j|mask[j])).collect::<Vec<_>>();
 (0..N).map(|i|i%W>0&&i%W+1<W&&i/W>0&&i/W+1<H&&neighborhood(i).all(|j|d[j])).collect()
}
fn regions(a:&[u8],bg:&[u8],time:f64)->Vec<Region>{
 let mut signed:Vec<i16>=a.iter().zip(bg).map(|(&x,&y)|x as i16-y as i16).collect();
 let offset=med(&mut signed);if offset.abs()>32{return vec![]}
 // An exposure shift can be tolerated only when enough background remains
 // actually stationary; large changes or textureless quadrants are rejected.
 let diff=a.iter().zip(bg).map(|(&x,&y)|(x as i16-y as i16-offset).unsigned_abs()).collect::<Vec<_>>();
 let mut stable=[0usize;4];let mut textured=[0usize;4];
 for(i,&d)in diff.iter().enumerate(){if d<15{let j=2*(i/W>=H/2)as usize+(i%W>=W/2)as usize;stable[j]+=1;let(x,y)=gradient(bg,i);if x*x+y*y>=16*16{textured[j]+=1}}}
 let quad=N/4;
 if stable.iter().sum::<usize>()*100<N*85||stable.iter().filter(|&&n|n*4>=quad*3).count()<3
 ||textured.iter().filter(|&&n|n*20>=quad).count()<3{return vec![]}
 let raw=diff.iter().map(|&v|v>=30).collect::<Vec<_>>();let mask=close(&raw);
 // Registration check on stationary textured background, using the same
 // interior coordinates for every offset. Require at least three
 // quadrants to agree on a meaningful nonzero translation before veto.
 let mut probes=vec![Vec::<usize>::new();4];
 for y in (3..H-3).step_by(3){for x in (3..W-3).step_by(3){let k=y*W+x;
  let(gx,gy)=gradient(bg,k);if !mask[k]&&gx*gx+gy*gy>=16*16{probes[2*(y>=H/2)as usize+(x>=W/2)as usize].push(k)}
 }}
 let err=|dx:isize,dy:isize|->Vec<f64>{probes.iter().map(|q|{
  if q.len()<20{return f64::INFINITY}q.iter().map(|&k|{
   let n=((k/W)as isize+dy)as usize*W+((k%W)as isize+dx)as usize;
   (a[n]as i16-bg[k]as i16-offset).unsigned_abs()as f64
  }).sum::<f64>()/q.len()as f64
 }).collect()};
 let zero=err(0,0);
 for dy in -2..=2{for dx in -2..=2{if dx==0&&dy==0{continue}
  let e=err(dx,dy);if zero.iter().zip(e).filter(|(z,v)|z.is_finite()&&*v+1.5<**z&&*v<**z*0.80).count()>=3{return vec![]}
 }}

 let mut seen=vec![false;N];let mut out=Vec::<Region>::new();
 for i in 0..N{
  if !mask[i]||seen[i]{continue}seen[i]=true;
  let mut stack=vec![i];let mut area=0;let(mut l,mut r,mut t,mut b)=(W,0,H,0);
  let(mut raw_count,mut bg_texture,mut changed_gradient)=(0,0,0);let mut moments=[0f64;5];
  while let Some(k)=stack.pop(){
   area+=1;let x=k%W;let y=k/W;l=l.min(x);r=r.max(x+1);t=t.min(y);b=b.max(y+1);
   if raw[k]{raw_count+=1;let (v,w)=(bg[k]as f64,a[k]as f64);for(i,x)in [v,w,v*v,w*w,v*w].into_iter().enumerate(){moments[i]+=x}let(x,y)=gradient(bg,k);let(u,v)=gradient(a,k);if x*x+y*y>=16*16{bg_texture+=1}if (u-x)*(u-x)+(v-y)*(v-y)>=24*24{changed_gradient+=1}}
   for j in neighborhood(k){if mask[j]&&!seen[j]{seen[j]=true;stack.push(j)}}
  }
  let(w,h)=(r-l,b-t);
  // Compact bounded region, not upper-edge sky, a giant fade, or a thin
  // stripe. Texture change rejects straightforward brightness-only masks.
  if !(16..=1200).contains(&area)||w<3||h<6||w>W/2||h>3*H/4||area*10<w*h*3||t<2||b*10<H*4
   ||raw_count<12||raw_count*2<area||bg_texture*5<raw_count||changed_gradient*2<raw_count{continue}
  // A localized moving shadow/lighting change preserves the texture
  // under an approximately affine brightness transform. Reject a strong
  // positive affine fit rather than interpreting that as occlusion.
  let n=raw_count as f64;let vx=moments[2]-moments[0]*moments[0]/n;let vy=moments[3]-moments[1]*moments[1]/n;let cov=moments[4]-moments[0]*moments[1]/n;
  if vx>4.*n&&vy>4.*n&&cov>0.&&cov*cov>=0.80*vx*vy&&(0.25..=2.0).contains(&(cov/vx)){continue}
  out.push(Region{time,l:l as f64/W as f64,t:t as f64/H as f64,r:r as f64/W as f64,b:b as f64/H as f64,area});
 }
 out.sort_by(|a,b|b.area.cmp(&a.area));out.truncate(4);
 // Ambiguous simultaneous dominant motion is not one clear foreground.
 if out.get(1).is_some_and(|r|r.area*100>=out[0].area*55&&r.distance(out[0])>=0.10){return vec![]}
 out
}
/// Parse timestamp and geometry proof from the *actual* original frame decode.
/// No frame-rate resampling, inferred timestamps or duplicate observations.
pub fn pts(stderr:&[u8],n:usize,duration:f64)->Option<Vec<f64>>{
 let txt=std::str::from_utf8(stderr).ok()?;
 let mut cfg=txt.lines().filter(|s|s.contains("Parsed_showinfo")&&s.contains("config in time_base:"));
 let raw=cfg.next()?.split_once("config in time_base:")?.1.split(',').next()?.trim();if cfg.next().is_some(){return None}
 let(a,b)=raw.split_once('/')?;let(a,b)=(a.parse::<i64>().ok()?,b.parse::<i64>().ok()?);if !(1..=1_000_000_000).contains(&a)||!(1..=1_000_000_000).contains(&b){return None}
 if !(10..=CAP).contains(&n)||!duration.is_finite()||!(2.0..=60.).contains(&duration){return None}
 let mut result=Vec::new();let mut last_tick=None;
 for line in txt.lines().filter(|l|l.contains("Parsed_showinfo")&&l.contains("pts_time:")){
  let tok=|key:&str|line.split_once(key)?.1.split_whitespace().next();
  if result.len()>=n||tok(" n:")?.parse::<usize>().ok()!=Some(result.len())||tok(" fmt:")?!="gray"||tok(" sar:")?!="1/1"||tok(" s:")?!="160x90"{return None}
  let tick=tok(" pts:")?.parse::<i64>().ok()?;let t=tick as f64*a as f64/b as f64;let shown=tok(" pts_time:")?.parse::<f64>().ok()?;
  if tick<0||last_tick.is_some_and(|x|x>=tick)||!shown.is_finite()||(shown-t).abs()>0.001||t>duration+0.001||result.last().is_some_and(|p:&f64|!(0.17..=0.35).contains(&(t-*p))){return None}
  result.push(t);last_tick=Some(tick);
 }
 (result.len()==n&&result.first().is_some_and(|t|*t<=0.035)&&result.last().is_some_and(|t|duration-*t<=0.35)).then_some(result)
}
/// Build per-cut-phase compact region evidence from exact original samples.
/// Background medians use at most 80 distributed observations per phase.
/// All output frames are still whole-source compositions, never crop proof.
pub fn phases(bytes:&[u8],times:&[f64],cuts:&[(u32,u32)],source:u32,fps:u32,from:f64,cancel:&AtomicBool)->Option<Vec<Phase>>{
 if bytes.len()!=times.len()*N||!(10..=CAP).contains(&times.len())||!matches!(fps,24|25|30)||source==0
 ||times.iter().any(|t|!t.is_finite())||times.windows(2).any(|t|!(0.17..=0.35).contains(&(t[1]-t[0])))||!from.is_finite()||from<0.||from>source as f64/fps as f64
 ||times[0]<0.||times[0]>0.035||times[times.len()-1]>source as f64/fps as f64+1./fps as f64||source as f64/fps as f64-times[times.len()-1]>0.35+1./fps as f64
 ||cuts.iter().any(|&(a,b)|a>=b||b>source)||cuts.windows(2).any(|p|p[0].1>p[1].0){return None}
 let mut ranges=Vec::new();let mut prev=0;
 for &(a,b) in cuts{if a>prev{ranges.push((prev,a))}prev=b}
 if prev<source{ranges.push((prev,source))}
 let mut out=Vec::new();for(a,b)in ranges{
  if cancel.load(Ordering::Relaxed){return None}
  let start=a as f64/fps as f64;let end=b as f64/fps as f64;
  if end<=from||end-start<2.0{continue}
  let ix=times.iter().enumerate().filter(|(_,t)|**t>=start&&**t<end).map(|(i,_)|i).collect::<Vec<_>>();if ix.len()<10{continue}
  let pick=if ix.len()>80{(0..80).map(|j|ix[j*(ix.len()-1)/79]).collect::<Vec<_>>()}else{ix.clone()};
  let mut bg=vec![0u8;N];let mut v=vec![0u8;pick.len()];
  for k in 0..N{if k%W==0&&cancel.load(Ordering::Relaxed){return None}for(j,&i)in pick.iter().enumerate(){v[j]=bytes[i*N+k]}bg[k]=med(&mut v);}
  let mut points=Vec::new();for i in ix{if cancel.load(Ordering::Relaxed){return None}points.push((times[i],regions(&bytes[i*N..(i+1)*N],&bg,times[i])))}
  out.push(Phase{start,end,points});
 }
 Some(out)
}
/// Compare genuinely observed contiguous motion windows, including the old
/// interval. Zero score is a measured abstention, not absent source evidence.
pub fn evidence(p:&Phase,start:f64,end:f64)->Option<Evidence>{
 if !start.is_finite()||!end.is_finite()||start<p.start-1e-7||end>p.end+1e-7||!(1.6..=7.).contains(&(end-start)){return None}
 let rows=p.points.iter().filter(|(t,_)|*t>=start-1e-7&&*t<end-1e-7).collect::<Vec<_>>();
 let total=rows.len();if total<8||rows.first()?.0-start>0.35||end-rows.last()?.0>0.35||rows.windows(2).any(|w|w[1].0-w[0].0>0.35){return None}
 let mut tracks:Vec<Vec<Region>>=vec![];
 for (_,rs)in rows{for &r in rs.iter().take(1){
  let best=tracks.iter().enumerate().filter_map(|(i,tr)|{let q=*tr.last()?;let dt=r.time-q.time;let ratio=r.height()/q.height();let wr=(r.r-r.l)/(q.r-q.l);let ar=r.area as f64/q.area as f64;(dt>0.&&dt<=0.41&&r.distance(q)<=0.14&&(0.45..=2.2).contains(&ratio)&&(0.4..=2.5).contains(&wr)&&(0.3..=3.3).contains(&ar)).then_some((i,r.distance(q)))})
   .min_by(|a,b|a.1.total_cmp(&b.1));
  if let Some((i,_))=best{tracks[i].push(r)}else{tracks.push(vec![r])}
 }}
 let empty=||Evidence{score:0.,total,active:0,regions:vec![]};let mut best=empty();
 for tr in tracks{
  if tr.len()<5||tr.len()*5<total*3{continue}
  let first=*tr.first()?;let last=*tr.last()?;let travel=first.distance(last);
  if first.time-start>0.45||end-last.time>0.50||last.time-first.time<0.80||travel<0.10
   ||tr.iter().filter(|r|r.l>0.02&&r.r<0.98).count()*2<tr.len(){continue}
  let height=median_f64(tr.iter().map(|r|r.height()).collect());if height<0.085{continue}
  let final_count=tr.iter().filter(|r|r.time>=start+(end-start)*2./3.).count();if final_count<2{continue}
  let score=0.4*tr.len()as f64/total as f64+0.30*(height/0.30).min(1.)+0.20*(travel/0.30).min(1.)+0.10*(last.height()/0.25).min(1.);
  if score>best.score{best=Evidence{score,total,active:tr.len(),regions:tr}}
 }
 Some(best)
}
#[cfg(test)]
mod tests{
 use super::*;
 fn bg()->Vec<u8>{(0..N).map(|i|(((i%W)*7+(i/W)*11)%139+75)as u8).collect()}
 fn fixture(kind:u8)->(Vec<u8>,Vec<f64>){
  let bg=bg();let mut bytes=Vec::new();let mut times=Vec::new();
  for i in 0..25{let mut row=bg.clone();let x=35+i*3;let y=42;
   match kind{
    1=>for yy in y..y+20{for xx in x..x+16{row[yy*W+xx]=15}},
    2=>row.iter_mut().for_each(|p|*p=p.saturating_add(((i%7)*5) as u8)),
    3=>for yy in 0..14{for xx in x..x+16{row[yy*W+xx]=15}},
    4=>for yy in 0..H{for xx in 0..W{row[yy*W+xx]=bg[yy*W+(xx+i as usize)%W]}},
    5=>for yy in y..y+20{for xx in x..x+16{row[yy*W+xx]=row[yy*W+xx].saturating_sub(60)}},
    6=>for yy in y..y+20{for xx in x..x+16{row[yy*W+xx]=(row[yy*W+xx]as f64*0.45)as u8}},
    7=>for yy in 25..44{for xx in x..x+16{row[yy*W+xx]=(row[yy*W+xx]as f64*0.50+15.)as u8}},
    8=>for yy in 0..H{for xx in 0..W{let k=1.+i as f64*0.012;let sx=((xx as f64-W as f64/2.)/k+W as f64/2.).clamp(0.,(W-1)as f64)as usize;let sy=((yy as f64-H as f64/2.)/k+H as f64/2.).clamp(0.,(H-1)as f64)as usize;row[yy*W+xx]=bg[sy*W+sx]}},
    _=>{}
   }
   bytes.extend(row);times.push(i as f64/5.)
  }
  (bytes,times)
 }
 #[test]fn requires_actual_compact_travel_over_stationary_texture(){
  for k in 0..=8{let(b,t)=fixture(k);let p=phases(&b,&t,&[],150,30,0.,&AtomicBool::new(false)).unwrap();let e=evidence(&p[0],0.4,3.8).unwrap();if k==1{assert!(e.score>0.55,"{e:?}")}else{assert_eq!(e.score,0.,"negative {k} {e:?}")}}
 }
 #[test]fn actual_timestamp_parser_rejects_missing_duplicates_and_geometry(){
  let mut text=String::from("[Parsed_showinfo_1 @ x] config in time_base: 1/1000, frame_rate: 30/1\n");
  for i in 0..10{text.push_str(&format!("[Parsed_showinfo_1 @ x] n: {i} pts: {} pts_time:{} fmt:gray sar:1/1 s:160x90\n",200*i,i as f64/5.));}
  assert!(pts(text.as_bytes(),10,2.).is_some());
  assert!(pts(text.replace("n: 5 pts: 1000","n: 5 pts: 800").as_bytes(),10,2.).is_none());
  assert!(pts(text.replace("sar:1/1","sar:2/1").as_bytes(),10,2.).is_none());
  assert!(pts(text.as_bytes(),11,2.).is_none());
 }
 #[test]fn rejects_unverified_times_and_cancel(){
  let(b,mut t)=fixture(1);t[3]=t[2];assert!(phases(&b,&t,&[],150,30,0.,&AtomicBool::new(false)).is_none());let(b,t)=fixture(1);assert!(phases(&b,&t,&[],150,30,0.,&AtomicBool::new(true)).is_none())
 }
}
