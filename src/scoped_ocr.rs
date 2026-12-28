//! Optional bounded OCR geometry guard. Observed boxes, not exact
//! transcription or guaranteed text absence.
use crate::detection::Box2;
use std::collections::BTreeMap;
const HEADER:&str="level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext";
#[derive(Clone,PartialEq)]
struct Word{token:String,confidence:f64,rect:Box2}
#[derive(Clone,PartialEq)]
struct Line{words:Vec<Word>,rect:Box2,strong_rect:Box2,strong:bool,exceptional:bool}
#[derive(Clone,PartialEq)]
pub struct TextFrame{time:f64,width:u32,height:u32,lines:Vec<Line>}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct ObservedText{pub time:f64,pub rect:Box2}
fn union(a:Box2,b:Box2)->Box2{Box2{l:a.l.min(b.l),t:a.t.min(b.t),r:a.r.max(b.r),b:a.b.max(b.b)}}
impl TextFrame{pub fn has_high_candidate(&self)->bool{self.lines.iter().any(|l|l.strong)}}
pub fn parse_tsv(bytes:&[u8],width:u32,height:u32,actual_time:f64)->Option<TextFrame>{
    if bytes.len()>64*1024||!(2..=4096).contains(&width)||!(2..=4096).contains(&height)||!actual_time.is_finite()||actual_time<0. {return None}
    let text=std::str::from_utf8(bytes).ok()?;let mut rows=text.lines();if rows.next()?!=HEADER{return None}
    let mut groups=BTreeMap::<(u32,u32,u32,u32),Vec<Word>>::new();
    for (i,row) in rows.enumerate(){
        if i>=512{return None}if row.is_empty(){continue}
        let c=row.splitn(12,'\t').collect::<Vec<_>>();if c.len()!=12{return None}
        let level=c[0].parse::<u8>().ok()?;if !(1..=5).contains(&level){return None}if level!=5{continue}
        let key=(c[1].parse::<u32>().ok()?,c[2].parse::<u32>().ok()?,c[3].parse::<u32>().ok()?,c[4].parse::<u32>().ok()?);let _word_num=c[5].parse::<u32>().ok()?;
        let l=c[6].parse::<u32>().ok()?;let t=c[7].parse::<u32>().ok()?;let w=c[8].parse::<u32>().ok()?;let h=c[9].parse::<u32>().ok()?;
        let r=l.checked_add(w)?;let b=t.checked_add(h)?;let conf=c[10].parse::<f64>().ok()?;
        if w==0||h==0||r>width||b>height||!conf.is_finite()||!(0.0..=100.).contains(&conf)||c[11].len()>256{return None}
        let token=c[11].chars().filter(|ch|ch.is_ascii_alphanumeric()).map(|ch|ch.to_ascii_lowercase()).collect::<String>();
        // Weak words only corroborate a separately high-confidence line.
        if token.len()<2||token.len()>48||conf<15.{continue}
        let rect=Box2{l:l as f64/width as f64,t:t as f64/height as f64,r:r as f64/width as f64,b:b as f64/height as f64};
        let group=groups.entry(key).or_default();if group.len()>=32{return None};group.push(Word{token,confidence:conf,rect});
    }
    let mut lines=Vec::new();
    for (_,mut words) in groups{if words.is_empty(){continue}words.sort_by(|a,b|a.rect.l.total_cmp(&b.rect.l));
        let rect=words.iter().map(|w|w.rect).reduce(union)?;
        if rect.w()<0.08||rect.h()<0.018||rect.h()>0.35{continue}
        let high=words.iter().filter(|w|w.confidence>=80.).collect::<Vec<_>>();
        let chars=high.iter().map(|w|w.token.len()).sum::<usize>();let avg=high.iter().map(|w|w.token.len()as f64*w.confidence).sum::<f64>()/chars.max(1)as f64;
        let strong_rect=high.iter().map(|w|w.rect).reduce(union).unwrap_or(rect);
        let strong=(high.len()>=2&&chars>=6&&avg>=85.&&strong_rect.w()>=0.08&&strong_rect.h()>=0.018)||(words.len()==1&&words[0].token.len()>=5&&words[0].confidence>=90.);
        let exceptional=high.len()>=2&&high.iter().all(|w|w.confidence>=95.)&&strong_rect.w()>=0.20&&strong_rect.h()>=0.025;
        lines.push(Line{words,rect,strong_rect,strong,exceptional});
    }
    Some(TextFrame{time:actual_time,width,height,lines})
}
fn similar(a:&str,b:&str)->bool{
    if a==b{return true}if a.len().min(b.len())<4||a.len().abs_diff(b.len())>1{return false}
    let(a,b)=(a.as_bytes(),b.as_bytes());
    if a.len()==b.len(){return a.iter().zip(b).filter(|(x,y)|x!=y).count()<=1}
    let(short,long)=if a.len()<b.len(){(a,b)}else{(b,a)};let(mut x,mut y,mut skipped)=(0,0,false);
    while x<short.len()&&y<long.len(){if short[x]==long[y]{x+=1;y+=1}else if !skipped{skipped=true;y+=1}else{return false}}true
}
fn same_line(a:&Line,b:&Line)->bool{
    if a.words.len()!=b.words.len()||a.rect.iou(b.rect)<0.60{return false}
    let mut anchor=false;
    for(x,y)in a.words.iter().zip(&b.words){
        if !similar(&x.token,&y.token)||x.rect.iou(y.rect)<0.50{return false}
        if x.token==y.token&&x.confidence>=90.&&y.confidence>=90.{anchor=true;}
    }
    anchor
}
fn padded(f:&TextFrame,r:Box2)->Box2{
    let(x,y)=(2./f.width as f64,2./f.height as f64);
    Box2{l:(r.l-x).max(0.),t:(r.t-y).max(0.),r:(r.r+x).min(1.),b:(r.b+y).min(1.)}
}
pub fn corroborated_boxes(frames:&[TextFrame])->Vec<ObservedText>{
    if frames.len()>24{return vec![]}
    let mut out=Vec::<ObservedText>::new();
    let mut push=|f:&TextFrame,r:Box2|{
        let rect=padded(f,r);
        if let Some(old)=out.iter_mut().find(|o|(o.time-f.time).abs()<1e-6&&o.rect.iou(rect)>0.80){old.rect=union(old.rect,rect)}else{out.push(ObservedText{time:f.time,rect});}
    };
    for f in frames{for line in f.lines.iter().filter(|l|l.strong){
        let mut matched=false;
        for other in frames{let dt=(other.time-f.time).abs();if !(0.08..=2.).contains(&dt)||other.width!=f.width||other.height!=f.height{continue}
            for alt in other.lines.iter().filter(|a|same_line(line,a)){
                matched=true;push(other,alt.rect);
            }
        }
        if matched{push(f,line.rect)}else if line.exceptional{push(f,line.strong_rect)}
    }}
    out.sort_by(|a,b|a.time.total_cmp(&b.time));out
}
/// None means aperture evaluation failed, not a proven clear crop.
pub fn would_cut_text(observed:&[ObservedText],mut aperture:impl FnMut(f64)->Option<Box2>)->Option<bool>{
    for o in observed{let c=aperture(o.time)?;let r=o.rect;
        if ![c.l,c.t,c.r,c.b].iter().all(|v|v.is_finite())||c.w()<=0.||c.h()<=0.{return None}
        if r.l<c.l-1e-7||r.t<c.t-1e-7||r.r>c.r+1e-7||r.b>c.b+1e-7{return Some(true)}
    }Some(false)
}
#[cfg(test)]mod tests{
    use super::*;
    fn fixture(t:f64,word:&str,conf:f64)->TextFrame{
        let s=format!("{HEADER}\n5\t1\t1\t1\t1\t1\t258\t338\t180\t102\t95.0\tDirt\n5\t1\t1\t1\t1\t2\t478\t345\t9\t8\t65.0\t|\n5\t1\t1\t1\t1\t3\t548\t342\t280\t109\t{conf}\t{word}\n");
        parse_tsv(s.as_bytes(),960,720,t).unwrap()
    }
    #[test]fn strong_anchor_and_approximate_secondary_word_corroborate_actual_box(){
        let rows=[fixture(7.08,"Biking",22.),fixture(7.58,"Diking",85.),fixture(8.08,"Biking",33.)];
        let boxes=corroborated_boxes(&rows);assert_eq!(boxes.len(),3);assert!(boxes.iter().all(|o|o.rect.r>0.86&&o.rect.l<0.27));
        assert_eq!(would_cut_text(&boxes,|_|Some(Box2{l:0.2,t:0.,r:0.8,b:1.})),Some(true));
        assert_eq!(would_cut_text(&boxes,|_|Some(Box2{l:0.,t:0.,r:1.,b:1.})),Some(false));assert_eq!(would_cut_text(&boxes,|_|None),None);
    }
    #[test]fn single_noisy_or_same_time_not_temporally_corroborated(){
        assert!(corroborated_boxes(&[fixture(7.58,"Diking",85.)]).is_empty());
        assert!(corroborated_boxes(&[fixture(7.58,"Diking",85.),fixture(7.58,"Biking",22.)]).is_empty());
        assert!(corroborated_boxes(&[fixture(7.58,"Diking",85.),fixture(8.08,"Clouds",22.)]).is_empty());
        assert!(!corroborated_boxes(&[fixture(7.58,"Biking",96.)]).is_empty());
    }
    #[test]fn malformed_tsv_rejected_and_tiny_noise_does_not_erase_real_line(){
        assert!(parse_tsv(b"bad",960,720,1.).is_none());
        let bad=format!("{HEADER}\n5\t1\t1\t1\t1\t1\t990\t20\t20\t20\t96\tfoo\n");assert!(parse_tsv(bad.as_bytes(),960,720,1.).is_none());
        let s=format!("{HEADER}\n5\t1\t1\t1\t1\t1\t0\t0\t3\t3\t99\txy\n5\t1\t2\t1\t1\t1\t258\t338\t180\t102\t95\tDirt\n5\t1\t2\t1\t1\t2\t548\t342\t280\t109\t96\tBiking\n");assert!(parse_tsv(s.as_bytes(),960,720,2.).unwrap().has_high_candidate());
    }
}
