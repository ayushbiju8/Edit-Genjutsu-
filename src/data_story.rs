//! Local, user-supplied quantitative storytelling. No retrieval, inferred
//! ranking, unit conversion, interpolation or claim of independent verification.
use crate::{graphics::{GraphicEase,GraphicItem,GraphicKind,GraphicLayout,GraphicSpec,GraphicTheme},
    model::{Clip,Command,Project},presentation::ScenePresentation,typography::Typography};
use serde::{Deserialize,Serialize};
use std::collections::HashSet;

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DataStory {
    pub title:String,
    pub metric:String,
    pub unit:String,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub as_of:Option<String>,
    pub rows:Vec<DataRow>,
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DataRow {
    pub label:String,
    pub value:f64,
    pub source_title:String,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub source_url:Option<String>,
}
fn clean(s:&str,max:usize)->bool{
    !s.is_empty() && s==s.trim() && s.chars().count()<=max
        && !s.chars().any(|c|c.is_control()||matches!(c,
            '\u{00ad}'|'\u{061c}'|'\u{180e}'|'\u{200b}'..='\u{200f}'|
            '\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'))
}
fn public_https(s:&str)->bool{
    if s.len()>512||!s.is_ascii()||!s.starts_with("https://")||
        s.bytes().any(|b|b.is_ascii_control()||b.is_ascii_whitespace()||b==b'\\'){return false;}
    // Reject *explicit* ports (including default 443 which Url normalizes).
    let authority=s[8..].split(['/', '?','#']).next().unwrap_or("");
    if authority.contains(['@',':','%']) {return false;}
    reqwest::Url::parse(s).is_ok_and(|u|{
        if u.scheme()!="https"||!u.username().is_empty()||u.password().is_some(){return false;}
        let Some(d)=u.domain()else{return false};
        let parts=d.split('.').collect::<Vec<_>>();
        let tld=parts.last().copied().unwrap_or("");
        parts.len()>=2 && d.len()<=253
            && parts.iter().all(|l|!l.is_empty()&&l.len()<=63&&!l.starts_with('-')&&!l.ends_with('-')
                &&l.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'))
            && (tld.len()>=2&&tld.bytes().all(|b|b.is_ascii_alphabetic())||tld.starts_with("xn--"))
            && !matches!(tld,"localhost"|"local"|"internal"|"test"|"invalid"|"example"|"onion"|"lan"|"home"|"corp")
    })
}
pub fn validate(story:&DataStory)->Result<(),String>{
    if !clean(&story.title,42)||!clean(&story.metric,42)||!clean(&story.unit,12)
        ||story.as_of.as_ref().is_some_and(|s|!clean(s,40))||!(2..=4).contains(&story.rows.len()){
        return Err("Data Story needs a title, metric, common unit and 2–4 reviewed rows (optional as-of text); use bounded plain text".into());
    }
    let mut labels=HashSet::new();
    for r in &story.rows{
        if !clean(&r.label,20)||!clean(&r.source_title,60)
            || !labels.insert(r.label.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase())
            || !r.value.is_finite()||!(0. ..=1_000_000_000.).contains(&r.value)
            ||(r.value*100.-(r.value*100.).round()).abs()>0.00002
            ||(story.unit=="%"&&r.value>100.)
            ||r.source_url.as_ref().is_some_and(|s|!public_https(s)){
            return Err("Data Story rows require distinct labels, 0–1 billion values (max two decimals, percent 0–100), source title, and optional public HTTPS URL without credentials or port".into());
        }
    }
    Ok(())
}
fn number(n:f64)->String{
    if n==0.{return "0".into();}
    format!("{:.2}",n).trim_end_matches('0').trim_end_matches('.').into()
}
pub fn display_value(value:f64,unit:&str)->String{format!("{} {}",number(value),unit)}
fn reading(s:&str,fps:u32,min:f64)->u32{
    // Digits, decimals and units may expand into several spoken words.
    // Reserve modest extra time per digit; real Piper still measures each
    // cue atomically, and no silent or time-stretched fallback is allowed.
    let digits=s.chars().filter(|c|c.is_ascii_digit()).count() as f64;
    ((s.split_whitespace().count() as f64/2.+0.9)
        .max(s.chars().count()as f64/11.+0.5).max(min).max(s.split_whitespace().count() as f64/2.+0.11*digits+1.0)*fps as f64).ceil()as u32
}
fn scene(at:f64,dur:f64,title:&str,script:&str,accent:&str)->Clip{
    let mut c=Clip::new("Scenes",at,dur,title);
    c.presentation=ScenePresentation::Clean;c.style="ink".into();
    c.color=accent.into();c.motion="none".into();c.narration=Some(script.into());c
}
fn backdrop(at:f64,dur:f64,style:&str,accent:&str)->Clip{
    let mut c=Clip::new("Media",at,dur,"");
    c.style=style.into();c.color=accent.into();c.motion="none".into();c
}
fn card(at:f64,dur:f64,label:&str,value:&str,source:&str,accent:&str,hero:bool)->Clip{
    let mut c=Clip::new("Graphics",at,dur,&format!("{label}\n{value}\n{source}"));
    c.style="fact_card".into();c.motion="none".into();c.color=accent.into();
    c.layout=if hero{"hero"}else{"poster"}.into();c.y=if hero{0.23*1920.}else{-0.24*1920.};
    c.scale=1.06;c
}
pub struct DataTimeline{pub project:Project,pub requested:f64,pub rows:usize}
pub fn compose(snapshot:&Project,story:&DataStory,requested:f64)->Result<DataTimeline,String>{
    validate(story)?;
    if snapshot.is_landscape(){return Err("Data Story uses portrait format; choose 9:16 before generating".into());}
    if !requested.is_finite()||!(15. ..=60.).contains(&requested)||![24,25,30].contains(&snapshot.fps){
        return Err("Data Story requires 15–60 seconds at a supported frame rate".into());
    }
    let fps=snapshot.fps;let f=fps as f64;let target=(requested*f).round()as u32;
    // The supplied as-of text remains exact on screen and in credits.
    // Avoid speaking arbitrary date formats: a real Piper cue for a short
    // numeric date was longer than the available opening scene.
    let opening=format!("{}. {}. User-supplied data, not independently verified.",story.title,story.metric);
    let mut scripts=vec![opening];
    for row in &story.rows{
        scripts.push(format!("{}: {}. Supplied source: {}.",row.label,display_value(row.value,&story.unit),row.source_title));
    }
    scripts.push(format!("{} in {}. User-supplied comparison.",story.metric,story.unit));
    let mut lengths=vec![];
    for (i,s) in scripts.iter().enumerate(){crate::voiceover::valid_text(s)?;lengths.push(reading(s,fps,if i==scripts.len()-1{5.5}else{3.5}));}
    let used=lengths.iter().sum::<u32>();
    if used>target{return Err(format!("All reviewed rows and their source titles require at least {:.1} seconds; choose a longer duration or shorten the text",used as f64/f));}
    let core=lengths.clone();
    let caps=core.iter().enumerate().map(|(i,n)|(*n).max(((if i==0{10.5}else if i==scripts.len()-1{8.}else{9.})*f).round()as u32)).collect::<Vec<_>>();
    let total=target.min(caps.iter().sum());
    let mut surplus=total-used;
    while surplus>0{
        let i=(0..lengths.len()).filter(|&i|lengths[i]<caps[i]).min_by(|&a,&b|{
            let r=|i:usize|(lengths[i]-core[i])as f64/(caps[i]-core[i]).max(1)as f64;
            r(a).total_cmp(&r(b))
        }).ok_or("Data Story frame allocation failed")?;
        lengths[i]+=1;surplus-=1;
    }
    let mut p=snapshot.apply(Command::Reset{title:story.title.clone(),duration:total as f64/f,brief:"User-reviewed Data Story (not independently verified)".into()})?;
    p.data_story=Some(story.clone());let mut start=0u32;
    let accents=["#69e7ce","#8ab9ff","#e4bd82","#c4a9ff"];
    for (i,&len) in lengths.iter().enumerate(){
        let at=start as f64/f;let dur=len as f64/f;
        let intro=i==0;let finale=i==scripts.len()-1;let accent=accents[i%accents.len()];
        let label=if intro{&story.title}else if finale{&story.metric}else{&story.rows[i-1].label};
        p.clips.push(scene(at,dur,label,&scripts[i],accent));
        p.clips.push(backdrop(at,dur,if i%2==0{"orbit"}else{"rings"},accent));
        if intro{
            p.clips.push(card(at,dur,&story.metric,&story.title,
                &match &story.as_of{Some(d)=>format!("User-supplied · unverified · As of {d}"),None=>"User-supplied · unverified".into()},accent,true));
        }else if finale{
            let mut chart=Clip::new("Graphics",at,dur,&story.metric);
            chart.motion="none".into();chart.style="paper".into();chart.color=accent.into();
            chart.graphic=Some(GraphicSpec{
                kind:GraphicKind::Comparison,layout:GraphicLayout::PortraitColumns,source:"User-supplied · unverified; row sources in credits".into(),
                items:story.rows.iter().map(|r|GraphicItem{label:r.label.clone(),value:r.value}).collect(),
                subtitle:story.as_of.as_ref().map(|d|format!("As of {d}")).unwrap_or_default(),
                unit:story.unit.clone(),theme:GraphicTheme::Ink,anchor_x:0.5,anchor_y:0.5,width:0.86,
                layer:0,entry_frames:fps.min(30),entry_ease:GraphicEase::EaseOut,
            });
            p.clips.push(chart);
        }else{
            let r=&story.rows[i-1];
            p.clips.push(card(at,dur,&r.label,&display_value(r.value,&story.unit),
                &format!("User-supplied · Source: {}",r.source_title),accent,i%2==1));
            // Metric sits above/below the central card's safe zone; exact
            // row label and value remain intact on the card.
            let mut heading=Clip::new("Graphics",at,dur,&story.metric);
            heading.style="paper".into();heading.motion="none".into();heading.rotation=0.05_f64.to_degrees();
            heading.y=-890.;
            heading.typography=Some(Typography{size:64,weight:700,color:"#f6f4ec".into(),plate:false,shadow:true,
                max_lines:2,enter:"rise".into(),enter_frames:14,..Typography::default()});
            p.clips.push(heading);
        }
        start+=len;
    }
    if start!=total{return Err("Data Story did not cover exact allocated frames".into());}
    p.validate()?;
    Ok(DataTimeline{project:p,requested,rows:story.rows.len()})
}
pub fn credits(story:&DataStory)->String{
    let mut text=format!("DATA STORY — USER-SUPPLIED, NOT INDEPENDENTLY VERIFIED\n{}\nMetric: {}\nUnit: {}\n",story.title,story.metric,story.unit);
    if let Some(date)=&story.as_of{text.push_str(&format!("As of (user supplied): {date}\n"));}
    text.push_str("These are the original reviewed input values, not an attestation of the current edited video or independently researched claims. Source titles and URLs were supplied by the user and not fetched. Recheck any changed claims, narration and graphics before publishing.\n\n");
    for r in &story.rows{
        text.push_str(&format!("{}: {}\nSupplied source: {}\n",r.label,display_value(r.value,&story.unit),r.source_title));
        if let Some(url)=&r.source_url{text.push_str(&format!("Supplied URL: {url}\n"));}
        text.push('\n');
    }
    text
}

/// Advisory comparison to the original reviewed data. Manual edits remain
/// allowed. Never present the saved source snapshot as provenance for changed
/// on-screen values or claim that arbitrary later edits were checked.
pub fn credits_for_project(story:&DataStory,project:&Project)->String{
    let mut out=credits(story);
    let chart_matches=project.clips.iter().any(|c|c.track=="Graphics"&&c.text==story.metric&&
        c.graphic.as_ref().is_some_and(|g|g.kind==GraphicKind::Comparison&&g.unit==story.unit&&
            g.items.len()==story.rows.len()&&g.items.iter().zip(&story.rows).all(|(item,row)|item.label==row.label&&item.value==row.value)));
    let rows_match=story.rows.iter().all(|r|project.clips.iter().any(|c|c.track=="Graphics"&&c.style=="fact_card"&&
        c.text==format!("{}\n{}\nUser-supplied · Source: {}",r.label,display_value(r.value,&story.unit),r.source_title)));
    if !chart_matches||!rows_match{
        out.push_str("WARNING: The original comparison chart or row cards are missing or no longer match the reviewed input snapshot. Re-review edited claims; the supplied references do not establish the edited values.\n");
    }else{
        out.push_str("Snapshot check: matching original comparison chart and row cards remain in the timeline. This does not verify the source claims, later edits, visibility or narration.\n");
    }
    out
}

#[cfg(test)]
mod tests{
    use super::*;
    fn fixture()->DataStory{DataStory{title:"Synthetic lab output".into(),metric:"Measured throughput".into(),unit:"units/s".into(),as_of:Some("Synthetic fixture".into()),
        rows:vec![
            DataRow{label:"Alpha".into(),value:25.25,source_title:"Lab sheet A".into(),source_url:Some("https://www.iana.org/domains/reserved".into())},
            DataRow{label:"Beta".into(),value:50.5,source_title:"Lab sheet B".into(),source_url:None},
            DataRow{label:"Gamma".into(),value:100.75,source_title:"Lab sheet C".into(),source_url:None},
        ]}}
    #[test]fn exact_values_strict_input_and_url(){
        let s=fixture();validate(&s).unwrap();
        assert_eq!(display_value(50.5,"units/s"),"50.5 units/s");
        assert_eq!(display_value(0.,"%"),"0 %");
        assert_eq!(display_value(1_000_000_000.,"m"),"1000000000 m");
        for link in ["file:///tmp/x","http://www.iana.org","https://localhost/x","https://a.local/x","https://10.0.0.1","https://[::1]","https://a@iana.org","https://iana.org:443","https://iana.org./","https://a.test","https://iana.org\\x","https://iana.org/x\n","https://0x7f000001"]{
            let mut x=s.clone();x.rows[0].source_url=Some(link.into());assert!(validate(&x).is_err(),"{link}");
        }
        for value in [f64::NAN,f64::INFINITY,-1.,1.123,1e9+1.]{
            let mut x=s.clone();x.rows[0].value=value;assert!(validate(&x).is_err(),"{value}");
        }
        let mut x=s.clone();x.rows[0].label="beta".into();assert!(validate(&x).is_err());
        let mut x=s.clone();x.unit="%".into();assert!(validate(&x).is_err());
        let mut x=s.clone();x.rows[0].source_title="a\u{061c}b".into();assert!(validate(&x).is_err());
        let mut j=serde_json::to_value(&s).unwrap();j["rows"][0]["unknown"]=serde_json::json!(true);
        assert!(serde_json::from_value::<DataStory>(j).is_err());
    }
    #[test]fn native_frame_coverage_and_credit_snapshot(){
        let s=fixture();
        for fps in [24,25,30]{
            let mut original=Project::default();original.fps=fps;
            original.assets.push(crate::model::Asset{id:"unused".into(),name:"Unrelated photo".into(),kind:"image".into(),url:"/media/unused".into(),duration:0.,source:None,efhub_capture:None,voiceover:None});
            let original_copy=original.clone();assert!(compose(&original,&s,15.).is_err());
            let result=compose(&original,&s,60.).unwrap();
            let p=result.project;assert_eq!(result.rows,3);assert_eq!(result.requested,60.);
            assert_eq!(original,original_copy);assert_eq!(p.assets,original.assets);assert_eq!(p.data_story,Some(s.clone()));
            assert!(p.duration<=60.&&p.duration>=15.);
            assert!(p.clips.iter().all(|c|c.asset_id.is_empty()));
            let scenes=p.clips.iter().filter(|c|c.track=="Scenes").collect::<Vec<_>>();
            assert_eq!(scenes.len(),5);
            let mut end=0;
            for c in scenes{assert_eq!((c.start*fps as f64).round()as u32,end);end+=(c.duration*fps as f64).round()as u32;}
            assert_eq!(end,(p.duration*fps as f64).round()as u32);
            let chart=p.clips.iter().find_map(|c|c.graphic.as_ref()).unwrap();
            assert_eq!(chart.kind,GraphicKind::Comparison);assert_eq!(chart.layout,GraphicLayout::PortraitColumns);
            assert_eq!(chart.items.iter().map(|r|(&r.label,r.value)).collect::<Vec<_>>(),s.rows.iter().map(|r|(&r.label,r.value)).collect::<Vec<_>>());
            for r in &s.rows{
                assert!(p.clips.iter().any(|c|c.style=="fact_card"&&c.text==format!("{}\n{}\nUser-supplied · Source: {}",r.label,display_value(r.value,&s.unit),r.source_title)));
                assert!(p.clips.iter().any(|c|c.narration.as_ref().is_some_and(|n|n.contains(&r.source_title)&&n.contains(&display_value(r.value,&s.unit)))));
            }
            let credits=crate::sources::credits(&p).unwrap();
            assert!(credits.contains("matching original comparison chart and row cards"));
            let mut changed=p.clone();
            changed.clips.iter_mut().find_map(|c|c.graphic.as_mut()).unwrap().items[0].value=1.;
            assert!(crate::sources::credits(&changed).unwrap().contains("WARNING:"));

            assert!(credits.contains("USER-SUPPLIED, NOT INDEPENDENTLY VERIFIED")&&credits.contains("https://www.iana.org/domains/reserved"));
            let restored:Project=serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();assert_eq!(p,restored);
            let reset=p.apply(Command::Reset{title:"Other".into(),duration:15.,brief:"".into()}).unwrap();assert!(reset.data_story.is_none());
            let mut landscape=original.clone();landscape.width=1920;landscape.height=1080;assert!(compose(&landscape,&s,60.).is_err());
        }
    }
}
