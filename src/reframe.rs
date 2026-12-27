//! Conservative static crop suggestions from bounded actual-source RGB samples.
//! A rare, coherent chroma cluster is a visual salience cue, NOT person detection,
//! identity, action recognition, or a claim about a scene's subject.
const SIDE:usize=96;
const PIXELS:usize=SIDE*SIDE;
pub const RGB_BYTES:usize=PIXELS*3;
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Focus{pub x:f64,pub y:f64,pub prominence:f64}
#[derive(Clone,Copy)]
struct Cluster{x:f64,y:f64,score:f64,hue:usize,area:usize}
fn hue(r:u8,g:u8,b:u8)->usize{
    let(r,g,b)=(r as f64,g as f64,b as f64);let max=r.max(g).max(b);let d=max-r.min(g).min(b);
    if d==0.{return 0}
    let v=if max==r{((g-b)/d).rem_euclid(6.)}else if max==g{(b-r)/d+2.}else{(r-g)/d+4.};
    ((v*2.).floor()as usize).min(11)
}
fn hue_distance(a:usize,b:usize)->usize{a.abs_diff(b).min(12-a.abs_diff(b))}
fn one(frame:&[u8])->Option<Cluster>{
    if frame.len()!=RGB_BYTES{return None}
    let mut hue_bins=[0usize;12];let mut mask=vec![None;PIXELS];let mut strength=vec![0f64;PIXELS];
    for (i,p) in frame.chunks_exact(3).enumerate(){
        let max=*p.iter().max()?;let min=*p.iter().min()?;let c=max-min;
        if max>=75&&c>=60&&(c as f64/max as f64)>=0.45{
            let h=hue(p[0],p[1],p[2]);hue_bins[h]+=1;mask[i]=Some(h);strength[i]=c as f64/255.;
        }
    }
    let total=hue_bins.iter().sum::<usize>();
    if total<3||total>PIXELS*15/100{return None}
    for i in 0..PIXELS{
        if let Some(h)=mask[i]{
            let neighbors=hue_bins[h]+hue_bins[(h+1)%12]+hue_bins[(h+11)%12];
            if neighbors>PIXELS*8/100{mask[i]=None;}
        }
    }
    let mut seen=vec![false;PIXELS];let mut candidates=Vec::new();
    for i in 0..PIXELS{
        let Some(h)=mask[i]else{continue};if seen[i]{continue}
        let mut todo=vec![i];seen[i]=true;let mut count=0usize;let mut sx=0.;let mut sy=0.;let mut w=0.;
        while let Some(j)=todo.pop(){
            let x=j%SIDE;let y=j/SIDE;let v=strength[j];
            count+=1;sx+=(x as f64+0.5)*v;sy+=(y as f64+0.5)*v;w+=v;
            for (dx,dy) in [(-1isize,0isize),(1,0),(0,-1),(0,1)]{
                let(nx,ny)=(x as isize+dx,y as isize+dy);
                if nx<0||ny<0||nx>=SIDE as isize||ny>=SIDE as isize{continue}
                let k=ny as usize*SIDE+nx as usize;
                if !seen[k]&&mask[k].is_some_and(|v|hue_distance(h,v)<=1){seen[k]=true;todo.push(k);}
            }
        }
        if (3..=300).contains(&count)&&w>0.{
            candidates.push(Cluster{x:sx/w/SIDE as f64,y:sy/w/SIDE as f64,score:w,hue:h,area:count});
        }
    }
    candidates.sort_by(|a,b|b.score.total_cmp(&a.score));
    let best=*candidates.first()?;
    if candidates.iter().skip(1).any(|c|c.score>=best.score*0.60&&(c.x-best.x).hypot(c.y-best.y)>0.20){return None}
    Some(best)
}
pub fn stable_focus(pixels:&[u8])->Option<Focus>{
    if pixels.len()!=4*RGB_BYTES{return None}
    let found=pixels.chunks_exact(RGB_BYTES).filter_map(one).collect::<Vec<_>>();
    if found.len()<3{return None}
    // Require a mostly stable cluster, not a proxy for a tracked subject.
    // Disagreement or competing colors/positions means neutral framing.
    if found.iter().any(|a|found.iter().any(|b|(a.x-b.x).abs()>0.12||(a.y-b.y).abs()>0.18||hue_distance(a.hue,b.hue)>1)){return None}
    let median=|mut v:Vec<f64>|{v.sort_by(f64::total_cmp);v[v.len()/2]};
    Some(Focus{x:median(found.iter().map(|a|a.x).collect()),y:median(found.iter().map(|a|a.y).collect()),
        prominence:median(found.iter().map(|a|a.area as f64/PIXELS as f64).collect())})
}

/// Local temporal color-cue proxy for subject-first window selection. This
/// measures coherent rare-color evidence, not recognized objects or people.
pub fn cue_strengths(data:&[u8])->Vec<f64>{
    if data.is_empty()||data.len()%RGB_BYTES!=0{return vec![]}
    let clusters=data.chunks_exact(RGB_BYTES).map(one).collect::<Vec<_>>();
    clusters.iter().enumerate().map(|(i,c)|{
        let Some(c)=c else{return 0.};
        let compatible=|d:&Cluster|hue_distance(c.hue,d.hue)<=1&&(c.x-d.x).abs()<=0.20&&(c.y-d.y).abs()<=0.20;
        if !i.checked_sub(1).and_then(|j|clusters.get(j)).and_then(|d|d.as_ref()).is_some_and(compatible)
            && !clusters.get(i+1).and_then(|d|d.as_ref()).is_some_and(compatible){return 0.}
        let area=c.area as f64/PIXELS as f64;
        // Avoid saturated scenery dominating the rank. Tiny stable cues
        // still give useful evidence but remain deliberately bounded.
        ((area/0.004).sqrt()).clamp(0.,1.)
    }).collect()
}

/// Approve small crop magnification only when all measured matching color
/// observations remain inside a margin of the proposed clamped aperture.
pub fn zoom_confident(pixels:&[u8],focus:Focus,source_aspect:f64,target_aspect:f64,zoom:f64)->bool{
    if pixels.len()!=4*RGB_BYTES||!source_aspect.is_finite()||!target_aspect.is_finite()||source_aspect<=0.||target_aspect<=0.||!(1.0..=1.18).contains(&zoom){return false}
    let w=(target_aspect/source_aspect).min(1.)/zoom;
    let h=(source_aspect/target_aspect).min(1.)/zoom;
    let left=(focus.x-w/2.).clamp(0.,1.-w);
    let top=(focus.y-h/2.).clamp(0.,1.-h);
    let found=pixels.chunks_exact(RGB_BYTES).filter_map(one).collect::<Vec<_>>();
    found.len()>=3&&found.iter().all(|c|c.x>=left+w*0.10&&c.x<=left+w*0.90&&c.y>=top+h*0.10&&c.y<=top+h*0.90)
}

#[cfg(test)]
mod tests{
 use super::*;
 fn picture(cx:usize,cy:usize)->Vec<u8>{
  let mut a=vec![210u8;RGB_BYTES];
  for y in cy..cy+5{for x in cx..cx+4{a[(y*SIDE+x)*3..(y*SIDE+x)*3+3].copy_from_slice(&[220,35,25]);}}
  a
 }
 #[test]fn stable_rare_cluster_and_ambiguous_fallback(){
  let data=[picture(18,40),picture(20,40),picture(21,41),picture(22,42)].concat();
  let f=stable_focus(&data).unwrap();assert!(f.x<0.30&&f.x>0.16&&f.y>0.40&&f.y<0.6);
  assert!(stable_focus(&[picture(18,30),picture(20,30),picture(70,30),picture(72,30)].concat()).is_none());
  let gray=vec![38u8;RGB_BYTES*4];assert!(stable_focus(&gray).is_none());
  let mut competing=picture(10,10);for y in 70..75{for x in 75..79{competing[(y*SIDE+x)*3..(y*SIDE+x)*3+3].copy_from_slice(&[220,35,25]);}}
  assert!(stable_focus(&competing.repeat(4)).is_none());
  let mut full=vec![];for _ in 0..PIXELS{full.extend([10,120,250]);}assert!(stable_focus(&full.repeat(4)).is_none());
 }
}
