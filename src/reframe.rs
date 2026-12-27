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


// Conservative per-core encoded matte analysis on actual evenly spaced
// 64x64 original luminance samples. No positive result for uncertain,
// varying, asymmetrical or merely dark edges.
pub fn encoded_horizontal_matte(data:&[u8])->Option<crate::effects::ActivePicture>{
    const N:usize=64;const FRAMES:usize=8;
    if data.len()!=N*N*FRAMES{return None}
    let dark=|r:&[u8]|{
        let mut sorted=r.to_vec();sorted.sort_unstable();
        r.iter().filter(|&&v|v<=18).count()>=63&&r.iter().copied().max().unwrap_or(255)<=28
            &&r.iter().map(|&v|v as u32).sum::<u32>()<=16*N as u32&&sorted[60].saturating_sub(sorted[3])<=4
    };
    let boundary=|f:&[u8],r:usize,step:isize|{
        let rows=[r,(r as isize+step)as usize];
        rows.into_iter().any(|i|f[i*N..(i+1)*N].iter().filter(|&&x|x>32).count()>=13
            &&f[i*N..(i+1)*N].iter().map(|&x|x as u32).sum::<u32>()>=28*N as u32)
    };
    let mut measured=Vec::new();let mut all=Vec::new();let mut diverse=0;
    let mut previous:Option<Vec<u8>>=None;
    for f in data.chunks_exact(N*N){
        let top=f.chunks_exact(N).take_while(|r|dark(r)).count();
        let bottom=f.chunks_exact(N).rev().take_while(|r|dark(r)).count();
        all.push((top,bottom));
        let interior=(16..48).flat_map(|y|f[y*N+16..y*N+48].iter().copied()).collect::<Vec<_>>();
        let mut sorted=interior.clone();sorted.sort_unstable();
        if sorted[921]<55||sorted[921].saturating_sub(sorted[102])<25{continue}
        if previous.as_ref().is_none_or(|v|v.iter().zip(&interior).map(|(&a,&b)|a.abs_diff(b)as u32).sum::<u32>()>=8*1024){diverse+=1;previous=Some(interior);}
        if !(2..=13).contains(&top)||!(2..=13).contains(&bottom)||top.abs_diff(bottom)>1{return None}
        measured.push((top,bottom,boundary(f,top,1)&&boundary(f,N-bottom-1,-1)));
    }
    if measured.len()<6||diverse<2||measured.iter().filter(|r|r.2).count()*5<measured.len()*4{return None}
    let mt=measured.iter().map(|r|r.0).min()?;let mb=measured.iter().map(|r|r.1).min()?;
    if measured.iter().any(|r|r.0>mt+1||r.1>mb+1){return None}
    let top=all.iter().map(|r|r.0).min()?.min(mt);let bottom=all.iter().map(|r|r.1).min()?.min(mb);
    if top<2||bottom<2||top+1<mt||bottom+1<mb||top.abs_diff(bottom)>1{return None}
    let active=crate::effects::ActivePicture{top:top as f64/N as f64,bottom:1.-bottom as f64/N as f64};
    active.validate().ok()?;Some(active)
}

#[cfg(test)]
mod matte_tests{
 use super::*;
 fn samples(top:usize,bottom:usize)->Vec<u8>{
    let mut v=vec![0;8*64*64];
    for f in 0..8{for y in top..64-bottom{for x in 0..64{
        v[(f*64+y)*64+x]=if (x/8+f)%2==0{72}else{178};
    }}}
    v
 }
 #[test]
 fn encoded_matte_requires_persistent_symmetric_active_picture(){
    let a=samples(8,8);
    let m=encoded_horizontal_matte(&a).unwrap();
    assert_eq!(m.top,0.125);assert_eq!(m.bottom,0.875);
    assert!(encoded_horizontal_matte(&samples(8,3)).is_none());
    assert!(encoded_horizontal_matte(&vec![0;8*64*64]).is_none());
    let mut mixed=a.clone();mixed[3*64*64..4*64*64].copy_from_slice(&samples(0,0)[..64*64]);
    assert!(encoded_horizontal_matte(&mixed).is_none());
    let mut title=a.clone();title[2*64*64+2*64+20]=235;
    assert!(encoded_horizontal_matte(&title).is_none());
 }
}
