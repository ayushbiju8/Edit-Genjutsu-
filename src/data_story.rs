//! Local, user-supplied quantitative storytelling. No retrieval, inferred
//! ranking, unit conversion, interpolation or claim of independent verification.
use crate::{graphics::{GraphicEase,GraphicItem,GraphicKind,GraphicLayout,GraphicSpec,GraphicTheme},
    model::{Asset,Clip,Command,Project},presentation::ScenePresentation,typography::Typography};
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
/// Explicitly reviewed association with already-imported image media.
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct DataStoryImage {
    pub row_index:usize,
    pub asset_id:String,
}

fn eligible_image(a:&Asset)->bool{
    let id=&a.id;
    let id_valid=id.len()==32&&id.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b));
    let exact_url=id_valid&&["png","jpg","jpeg","webp"].iter().any(|ext|a.url==format!("/media/{id}.{ext}"));
    a.kind=="image"&&exact_url&&clean(&a.name,512)&&a.efhub_capture.is_none()&&a.voiceover.is_none()
        &&a.source.as_ref().is_none_or(|s|[&s.author,&s.license,&s.title,&s.source_id,&s.page,&s.license_url].iter().all(|x|clean(x,512)))
}

pub fn validate_images(story:&DataStory,assets:&[Asset],mappings:&[DataStoryImage],confirmed:bool)->Result<(),String>{
    if mappings.len()>4||mappings.len()>story.rows.len()||(!mappings.is_empty()&&!confirmed){
        return Err("Review and confirm all row-image associations; choose at most one illustration per row".into());
    }
    let mut rows=HashSet::new();
    let mut ids=HashSet::new();
    for m in mappings{
        if m.row_index>=story.rows.len()||!rows.insert(m.row_index)||!ids.insert(&m.asset_id){
            return Err("Each illustration needs a distinct valid row and current-project image".into());
        }
        let mut matching=assets.iter().filter(|a|a.id==m.asset_id);
        if !matching.next().is_some_and(eligible_image)||matching.next().is_some(){
            return Err("Illustrations must be eligible current-project images with valid local import URLs".into());
        }
    }
    Ok(())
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
    compose_with_images(snapshot,story,requested,&[],false)
}
pub fn compose_with_images(snapshot:&Project,story:&DataStory,requested:f64,mappings:&[DataStoryImage],confirmed:bool)->Result<DataTimeline,String>{
    validate(story)?;
    validate_images(story,&snapshot.assets,mappings,confirmed)?;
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
    p.data_story=Some(story.clone());
    p.data_story_images=mappings.to_vec();
    p.data_story_images.sort_by_key(|m|m.row_index);
    let mut start=0u32;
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
            let hero=i%2==1;
            let mut row_card=card(at,dur,&r.label,&display_value(r.value,&story.unit),
                &format!("User-supplied · Source: {}",r.source_title),accent,hero);
            if let Some(m)=mappings.iter().find(|m|m.row_index==i-1){
                // Native fact-card aperture, independent from the reviewed source
                // card. Keep the entire original foreground, never cover/crop.
                let mut image=Clip::new("Media",at,dur,"");
                image.asset_id=m.asset_id.clone();image.style="media".into();
                image.motion="none".into();image.color=accent.into();
                image.effects.fit="contain".into();image.effects.frame=false;
                image.effects.inset=Some(if hero{
                    crate::effects::MediaInset{x:0.07,y:0.46,width:0.86,height:0.46}
                }else{
                    crate::effects::MediaInset{x:0.07,y:0.07,width:0.86,height:0.49}
                });
                // Bounded scale keyframes preserve contain-fit at all frames.
                let (from,to)=if hero{(0.96,1.)}else{(1.,0.96)};
                image.keyframes=vec![
                    crate::keyframes::Keyframe::new(crate::keyframes::Property::Scale,0,from,[0.42,0.,0.58,1.]),
                    crate::keyframes::Keyframe::new(crate::keyframes::Property::Scale,len-1,to,crate::keyframes::LINEAR),
                ];
                p.clips.push(image);
                row_card.y=0.;row_card.scale=1.;
                p.clips.push(row_card);
                // Distinguish illustration from evidence on the face of the
                // video; the label lives in the gap between photo and card.
                let mut label=Clip::new("Graphics",at,dur,"USER-SELECTED ILLUSTRATION");
                label.style="paper".into();label.motion="none".into();label.rotation=0.05_f64.to_degrees();
                label.y=if hero{-551.}else{-241.};
                label.typography=Some(Typography{size:32,weight:700,color:"#f6f4ec".into(),plate:false,shadow:true,max_lines:1,
                    enter:"none".into(),enter_frames:0,exit:"none".into(),exit_frames:0,..Typography::default()});
                p.clips.push(label);
            }else{
            p.clips.push(row_card);
            // Metric sits above/below the central card's safe zone; exact
            // row label and value remain intact on the card.
            let mut heading=Clip::new("Graphics",at,dur,&story.metric);
            heading.style="paper".into();heading.motion="none".into();heading.rotation=0.05_f64.to_degrees();
            heading.y=-890.;
            heading.typography=Some(Typography{size:64,weight:700,color:"#f6f4ec".into(),plate:false,shadow:true,
                max_lines:2,enter:"rise".into(),enter_frames:14,..Typography::default()});
            p.clips.push(heading);
            }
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
    if !project.data_story_images.is_empty(){
        out.push_str("\nUSER-SELECTED ILLUSTRATIONS (ASSOCIATED BY THE USER, NOT FACTUAL PROOF)\nThese associations reflect the reviewed input snapshot, not verification of the image, its depicted subject, edited timeline or numeric claim. Existing licensed image attribution appears separately if applicable.\n");
        for m in &project.data_story_images{
            if let Some(row)=story.rows.get(m.row_index){
                out.push_str(&format!("{}: user-selected illustration\n",row.label));
            }
        }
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
    fn image(n:u8)->Asset{
        let id=format!("{n:032x}");
        Asset{id:id.clone(),name:format!("Private photo {n}.png"),kind:"image".into(),url:format!("/media/{id}.png"),
            duration:0.,source:None,efhub_capture:None,voiceover:None}
    }
    fn map(i:usize,a:&Asset)->DataStoryImage{DataStoryImage{row_index:i,asset_id:a.id.clone()}}
    #[test]fn strict_associations(){
        let s=fixture();let mut p=Project::default();
        let a=image(1);let b=image(2);p.assets=vec![a.clone(),b.clone()];
        let good=vec![map(0,&a),map(2,&b)];
        assert!(validate_images(&s,&p.assets,&good,true).is_ok());
        assert!(validate_images(&s,&p.assets,&good,false).is_err());
        assert!(validate_images(&s,&p.assets,&[],false).is_ok());
        for mappings in [vec![map(0,&a),map(0,&b)],vec![map(0,&a),map(1,&a)],vec![map(3,&a)],vec![map(0,&image(8))]]{
            assert!(validate_images(&s,&p.assets,&mappings,true).is_err());
        }
        for bad in [Asset{kind:"video".into(),..a.clone()},Asset{url:"https://example.org/x.png".into(),..a.clone()},
            Asset{url:format!("/media/{}.png?x",a.id),..a.clone()},Asset{url:b.url.clone(),..a.clone()},
            Asset{url:format!("/media/{}.svg",a.id),..a.clone()},Asset{name:"\nInjected".into(),..a.clone()}]{
            assert!(validate_images(&s,&[bad,b.clone()],&good,true).is_err());
        }
        assert!(validate_images(&s,&[a.clone(),a.clone(),b.clone()],&good,true).is_err());
        assert!(serde_json::from_value::<DataStoryImage>(serde_json::json!({"row_index":0,"asset_id":a.id,"remote_url":"https://example.org/x"})).is_err());
        let mut orphan=p.clone();orphan.data_story_images=good.clone();assert!(orphan.validate().is_err());
        assert_eq!(p,Project{assets:vec![a,b],..Project::default()});
    }
    #[test]fn mapped_illustrations_preserve_exact_scenes_and_snapshot(){
        let s=fixture();let a=image(1);let b=image(2);let unused=image(3);
        let snapshot=Project{assets:vec![a.clone(),b.clone(),unused.clone()],..Project::default()};
        for fps in [24,25,30]{
            let mut before=snapshot.clone();before.fps=fps;
            let plain=compose(&before,&s,60.).unwrap().project;
            let mapped=compose_with_images(&before,&s,60.,&[map(1,&b),map(0,&a)],true).unwrap().project;
            assert_eq!(before.assets,mapped.assets);
            assert_eq!(mapped.data_story_images,[map(0,&a),map(1,&b)]);
            let scenes=mapped.clips.iter().filter(|c|c.track=="Scenes").collect::<Vec<_>>();
            let old_scenes=plain.clips.iter().filter(|c|c.track=="Scenes").collect::<Vec<_>>();
            assert_eq!(scenes.iter().map(|c|(c.start,c.duration,&c.text,&c.narration)).collect::<Vec<_>>(),
                old_scenes.iter().map(|c|(c.start,c.duration,&c.text,&c.narration)).collect::<Vec<_>>());
            assert_eq!(mapped.duration,plain.duration);
            for (row,img) in [(0,&a),(1,&b)]{
                let c=mapped.clips.iter().find(|c|c.asset_id==img.id).unwrap();
                assert_eq!((c.start,c.duration),(scenes[row+1].start,scenes[row+1].duration));
                assert_eq!(c.effects.fit,"contain");assert!(!c.effects.frame);assert!(c.effects.inset.is_some());
                assert!(c.keyframes.iter().all(|k|k.value>=0.96&&k.value<=1.));
                assert!(mapped.clips.iter().any(|v|v.text=="USER-SELECTED ILLUSTRATION"&&v.start==c.start&&v.duration==c.duration));
            }
            assert!(!mapped.clips.iter().any(|c|c.asset_id==unused.id));
            assert_eq!(mapped.clips.iter().filter(|c|!c.asset_id.is_empty()).count(),2);
            let chart=|p:&Project|p.clips.iter().find_map(|c|c.graphic.clone()).unwrap();
            assert_eq!(chart(&mapped),chart(&plain));assert!(plain.data_story_images.is_empty());
            let credits=crate::sources::credits(&mapped).unwrap();assert!(credits.contains("NOT FACTUAL PROOF"));
            for img in [&a,&b,&unused]{assert!(!credits.contains(&img.name));assert!(!credits.contains(&img.id));}
            assert!(credits.contains("Alpha: user-selected illustration")&&credits.contains("Beta: user-selected illustration"));
            assert!(!credits.contains("Gamma: user-selected illustration"));
            let restored:Project=serde_json::from_str(&serde_json::to_string(&mapped).unwrap()).unwrap();assert_eq!(restored,mapped);
            let reset=mapped.apply(Command::Reset{title:"New".into(),duration:20.,brief:"".into()}).unwrap();
            assert!(reset.data_story.is_none()&&reset.data_story_images.is_empty());
            assert!(reset.clips.is_empty());assert_eq!(reset.assets,mapped.assets);
        }
    }
    #[test]fn associated_licensed_and_local_credit_separation(){
        // Original fixture provenance, no external URL is fetched. A real
        // source import is validated by the separate Commons import tests.
        let local=image(1);
        let licensed=Asset{source:Some(crate::sources::Provenance{
            source_id:"commons:42".into(),title:"Synthetic licensed illustration".into(),
            author:"Fixture creator".into(),page:"https://commons.wikimedia.org/wiki/File:Synthetic-fixture.png".into(),
            license:"CC BY 4.0".into(),license_url:"https://creativecommons.org/licenses/by/4.0/".into(),
        }),..image(2)};
        let unrelated=Asset{source:Some(crate::sources::Provenance{
            title:"Unrelated licensed fixture".into(),..licensed.source.clone().unwrap()
        }),..image(3)};
        let snapshot=Project{assets:vec![local.clone(),licensed.clone(),unrelated.clone()],..Project::default()};
        let story=fixture();
        let p=compose_with_images(&snapshot,&story,60.,&[map(0,&local),map(1,&licensed)],true).unwrap().project;
        let out=crate::sources::credits(&p).unwrap();
        assert!(out.contains("Synthetic licensed illustration")&&out.contains("Fixture creator")
            &&out.contains("CC BY 4.0")&&out.contains("https://creativecommons.org/licenses/by/4.0/"));
        assert!(out.contains("Alpha: user-selected illustration")&&out.contains("Beta: user-selected illustration")&&out.contains("NOT FACTUAL PROOF"));
        assert!(!out.contains(&unrelated.source.unwrap().title));
        for asset in [&local,&licensed]{assert!(!out.contains(&asset.id)&&!out.contains(&asset.name));}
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
