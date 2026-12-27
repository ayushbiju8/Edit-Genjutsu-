//! Pure comparison of individually reviewed server-admitted Wikidata packs.
//! No retrieval, inferred ranking, unit conversion, rounding or verification.
use crate::{
    graphics::{GraphicEase,GraphicItem,GraphicKind,GraphicLayout,GraphicPlan,GraphicSpec,GraphicTheme},
    topic_research::{FactPack,ValueKind},
    model::{Clip,Command,Project},presentation::ScenePresentation,typography::Typography,
};
use serde::{Deserialize,Serialize};
use std::collections::HashSet;
pub const DISCLOSURE:&str="Reviewed Wikidata entries · not independently verified";
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct ResearchRow{pub source:FactPack,pub hundredths:u64}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct ResearchComparison{pub property_id:String,pub metric:String,pub unit:String,pub rows:Vec<ResearchRow>}
#[derive(Clone,Debug,PartialEq)]
pub struct LayoutRow{
    pub label:String,pub original_value:String,pub display_value:String,pub source_title:String,
    pub source_url:String,pub narration:String,
}
#[derive(Clone,Debug,PartialEq)]
pub struct ComparisonLayout{
    pub title:String,pub metric:String,pub unit:String,pub disclosure:String,pub opening_narration:String,
    pub rows:Vec<LayoutRow>,pub chart:GraphicPlan,pub closing_narration:String,
}
fn metric_and_units(pid:&str)->Option<(&'static str,&'static [&'static str])>{
    Some(match pid{
        "P2048"=>("Height",&["m","cm","mm"]),
        "P2044"=>("Elevation above sea level",&["m","km"]),
        "P2046"=>("Area",&["km²","m²","ha"]),
        "P2043"=>("Length",&["m","cm","mm","km"]),
        "P2049"=>("Width",&["m","cm","mm"]),
        "P2067"=>("Mass",&["kg","g"]),
        _=>return None,
    })
}
fn plain(s:&str,max:usize)->bool{
    !s.is_empty()&&s==s.trim()&&s.chars().count()<=max&&!s.chars().any(|c|
        c.is_control()||matches!(c,'\u{00ad}'|'\u{061c}'|'\u{180e}'|'\u{200b}'..='\u{200f}'|
            '\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'))
}
fn exact_hundredths(s:&str)->Option<u64>{
    // Check decimal digits without floating tolerance. Preserve original
    // significant/trailing zeros in the source snapshot and row cards.
    if s.len()>24||s.is_empty(){return None;}
    let (whole,frac)=s.split_once('.').unwrap_or((s,""));
    if whole.is_empty()||whole.len()>15||!whole.bytes().all(|b|b.is_ascii_digit())
        ||frac.len()>8||!frac.bytes().all(|b|b.is_ascii_digit())||s.ends_with('.') {return None;}
    let f=frac.trim_end_matches('0');if f.len()>2{return None;}
    let whole=whole.parse::<u64>().ok()?;
    let decimal=if f.is_empty(){0}else{f.parse::<u64>().ok()?*if f.len()==1{10}else{1}};
    let n=whole.checked_mul(100)?.checked_add(decimal)?;
    (n<=100_000_000_000).then_some(n)
}
fn statement_ok(entity:&str,id:&str)->bool{
    id.split_once('$').is_some_and(|(prefix,tail)|prefix.eq_ignore_ascii_case(entity)&&
        (8..=64).contains(&tail.len())&&tail.bytes().all(|b|b.is_ascii_hexdigit()||b==b'-'))
}
/// Only server-bound reviewed packs may reach this function. Syntactic
/// validation cannot establish review or authenticity of arbitrary client JSON.
pub fn derive(packs:&[FactPack],property_id:&str)->Result<ResearchComparison,String>{
    if !(2..=4).contains(&packs.len()){return Err("Choose two to four distinct reviewed Wikidata entities".into());}
    let (metric,allowed)=metric_and_units(property_id).ok_or("Choose a supported scalar Wikidata quantity property")?;
    let mut labels=HashSet::new();let mut ids=HashSet::new();let mut pack_ids=HashSet::new();
    let mut common_unit:Option<String>=None;let mut rows=vec![];
    for p in packs{
        crate::fact_explainer::validate_pack(p)?;
        if !ids.insert(&p.entity_id)||!pack_ids.insert(&p.id)||!plain(&p.label,20)
            ||!labels.insert(p.label.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()){
            return Err("Chart labels must be complete distinct entity labels of at most 20 characters; no aliases or truncation".into());
        }
        let matching=p.facts.iter().filter(|f|f.property_id==property_id).collect::<Vec<_>>();
        if matching.len()!=1{return Err(format!("{} must have exactly one admitted {metric} statement",p.label));}
        let f=matching[0];
        if f.label!=metric||f.value_kind!=ValueKind::Quantity||f.value_entity_id.is_some()
            ||!statement_ok(&p.entity_id,&f.statement_id){
            return Err(format!("{} does not contain the admitted scalar quantity statement",p.label));
        }
        let unit=f.unit.as_deref().filter(|u|allowed.contains(u)).ok_or("Missing or unsupported exact Wikidata unit")?;
        if common_unit.as_deref().is_some_and(|u|u!=unit){return Err("All compared statements must use the exact same unit; no conversion".into());}
        common_unit=Some(unit.into());
        let n=exact_hundredths(&f.value).ok_or("Quantity must be exact, nonnegative, at most 1 billion, with no information beyond two decimals")?;
        let mut source=p.clone();source.facts=vec![f.clone()];
        rows.push(ResearchRow{source,hundredths:n});
    }
    Ok(ResearchComparison{property_id:property_id.into(),metric:metric.into(),unit:common_unit.unwrap(),rows})
}
pub fn validate(snapshot:&ResearchComparison)->Result<(),String>{
    let packs=snapshot.rows.iter().map(|r|r.source.clone()).collect::<Vec<_>>();
    if packs.iter().any(|p|p.facts.len()!=1)||derive(&packs,&snapshot.property_id)?!=*snapshot{
        return Err("Invalid or modified comparison snapshot".into());
    }
    Ok(())
}
/// Similar native layout inputs to DataStory, but origin is not user-supplied.
pub fn layout(snapshot:&ResearchComparison)->Result<ComparisonLayout,String>{
    validate(snapshot)?;
    let title=format!("{} comparison",snapshot.metric);let mut rows=vec![];
    for r in &snapshot.rows{
        let p=&r.source;let f=&p.facts[0];
        let display=format!("{} {}",f.value,snapshot.unit);
        let source_title=format!("Wikidata · {} · rev {}",p.entity_id,p.entity_revision);
        if !plain(&source_title,60){return Err("Complete source title exceeds card limit".into());}
        let narration=format!("{}: {}. Wikidata.",p.label,display);
        crate::voiceover::valid_text(&narration)?;
        rows.push(LayoutRow{label:p.label.clone(),original_value:f.value.clone(),display_value:display,
            source_title,source_url:f.source_url.clone(),narration});
    }
    let chart=GraphicPlan{title:snapshot.metric.clone(),spec:GraphicSpec{
        kind:GraphicKind::Comparison,layout:GraphicLayout::PortraitColumns,
        items:snapshot.rows.iter().map(|r|GraphicItem{label:r.source.label.clone(),value:r.hundredths as f64/100.}).collect(),
        source:DISCLOSURE.into(),subtitle:"Same reported unit; no conversion".into(),
        unit:snapshot.unit.clone(),theme:GraphicTheme::Ink,anchor_x:0.5,anchor_y:0.5,width:0.86,
        layer:0,entry_frames:18,entry_ease:GraphicEase::EaseOut,
    }};
    chart.validate()?;
    let opening_narration=format!("{title}. Reviewed Wikidata values, not independently verified.");
    let closing_narration=format!("{} in {}. Reviewed Wikidata entries.",snapshot.metric,snapshot.unit);
    crate::voiceover::valid_text(&opening_narration)?;crate::voiceover::valid_text(&closing_narration)?;
    Ok(ComparisonLayout{title,metric:snapshot.metric.clone(),unit:snapshot.unit.clone(),disclosure:DISCLOSURE.into(),
        opening_narration,rows,chart,closing_narration})
}
pub fn credits(snapshot:&ResearchComparison)->Result<String,String>{
    validate(snapshot)?;
    let mut result=format!("RESEARCH COMPARISON — REVIEWED WIKIDATA STRUCTURED DATA\n{} ({}) · {}\nNot independently verified. Exact selected statement values; no unit conversion or inferred ranking. Sources were reviewed at their recorded entity revisions; no common measurement date is claimed.\n\n",snapshot.metric,snapshot.property_id,snapshot.unit);
    for r in &snapshot.rows{result.push_str(&crate::fact_explainer::credits(&r.source));}Ok(result)
}
fn reading(s:&str,fps:u32,min:f64)->u32{
    let words=s.split_whitespace().count()as f64;
    let digits=s.chars().filter(|c|c.is_ascii_digit()).count()as f64;
    ((words/2.+0.9).max(s.chars().count()as f64/11.+0.5)
        .max(min).max(words/2.+0.16*digits+1.0)*fps as f64).ceil()as u32
}
fn card(at:f64,dur:f64,label:&str,value:&str,source:&str,accent:&str,hero:bool)->Clip{
    let mut c=Clip::new("Graphics",at,dur,&format!("{label}\n{value}\n{source}"));
    c.style="fact_card".into();c.motion="none".into();c.color=accent.into();
    c.layout=if hero{"hero"}else{"poster"}.into();
    c.y=if hero{0.23*1920.}else{-0.24*1920.};c.scale=1.06;c
}
pub struct ResearchComparisonTimeline{pub project:Project,pub requested:f64,pub rows:usize}
pub fn compose(snapshot:&Project,comparison:&ResearchComparison,requested:f64)->Result<ResearchComparisonTimeline,String>{
    let design=layout(comparison)?;
    if snapshot.is_landscape(){return Err("Research Comparison requires portrait 9:16 format".into());}
    if !requested.is_finite()||!(15. ..=60.).contains(&requested)||![24,25,30].contains(&snapshot.fps){
        return Err("Research Comparison requires 15–60 seconds at a supported frame rate".into());
    }
    let fps=snapshot.fps;let f=fps as f64;let target=(requested*f).round()as u32;
    let scripts=std::iter::once(design.opening_narration.as_str())
        .chain(design.rows.iter().map(|r|r.narration.as_str()))
        .chain(std::iter::once(design.closing_narration.as_str())).collect::<Vec<_>>();
    let mut lengths=scripts.iter().enumerate().map(|(i,s)|
        reading(s,fps,if i==0{4.5}else if i==scripts.len()-1{5.5}else{5.})).collect::<Vec<_>>();
    let used=lengths.iter().sum::<u32>();
    if used>target{return Err(format!("Every reviewed source value requires at least {:.1} seconds; choose a longer duration",used as f64/f));}
    let core=lengths.clone();
    let caps=core.iter().enumerate().map(|(i,n)|(*n).max(((if i==0{9.5}else if i==scripts.len()-1{8.}else{8.5})*f).round()as u32)).collect::<Vec<_>>();
    let total=target.min(caps.iter().sum());let mut surplus=total-used;
    while surplus>0{
        let i=(0..lengths.len()).filter(|&i|lengths[i]<caps[i]).min_by(|&a,&b|{
            let r=|i:usize|(lengths[i]-core[i])as f64/(caps[i]-core[i]).max(1)as f64;
            r(a).total_cmp(&r(b))
        }).ok_or("Research Comparison frame allocation failed")?;
        lengths[i]+=1;surplus-=1;
    }
    let mut p=snapshot.apply(Command::Reset{title:design.title.clone(),duration:total as f64/f,brief:"Reviewed Wikidata comparison (not independently verified)".into()})?;
    p.research_comparison=Some(comparison.clone());
    let accents=["#69e7ce","#8ab9ff","#e4bd82","#c4a9ff"];let mut start=0u32;
    for (i,&len) in lengths.iter().enumerate(){
        let at=start as f64/f;let dur=len as f64/f;let intro=i==0;let finale=i==scripts.len()-1;
        let accent=accents[i%accents.len()];
        let label=if intro{&design.title}else if finale{&design.metric}else{&design.rows[i-1].label};
        let mut scene=Clip::new("Scenes",at,dur,label);scene.presentation=ScenePresentation::Clean;
        scene.style="ink".into();scene.color=accent.into();scene.motion="none".into();
        scene.narration=Some(scripts[i].into());p.clips.push(scene);
        let mut backdrop=Clip::new("Media",at,dur,"");backdrop.style=if i%2==0{"orbit"}else{"rings"}.into();
        backdrop.motion="none".into();backdrop.color=accent.into();p.clips.push(backdrop);
        if intro{p.clips.push(card(at,dur,&design.metric,&design.title,&design.disclosure,accent,true));}
        else if finale{
            let mut chart=Clip::new("Graphics",at,dur,&design.chart.title);
            chart.motion="none".into();chart.style="paper".into();chart.color=accent.into();
            let mut spec=design.chart.spec.clone();spec.entry_frames=fps.min(30);
            chart.graphic=Some(spec);p.clips.push(chart);
        }else{
            let r=&design.rows[i-1];p.clips.push(card(at,dur,&r.label,&r.display_value,&r.source_title,accent,i%2==1));
            let mut heading=Clip::new("Graphics",at,dur,&design.metric);
            heading.style="paper".into();heading.motion="none".into();heading.rotation=0.05_f64.to_degrees();heading.y=-890.;
            heading.typography=Some(Typography{size:64,weight:700,color:"#f6f4ec".into(),plate:false,shadow:true,
                max_lines:2,enter:"rise".into(),enter_frames:14,..Typography::default()});
            p.clips.push(heading);
        }
        start+=len;
    }
    if start!=total{return Err("Research Comparison did not cover exact allocated frames".into());}
    p.validate()?;Ok(ResearchComparisonTimeline{project:p,requested,rows:comparison.rows.len()})
}
pub fn credits_for_project(comparison:&ResearchComparison,project:&Project)->Result<String,String>{
    let mut text=credits(comparison)?;let design=layout(comparison)?;
    let chart_matches=project.clips.iter().any(|c|c.track=="Graphics"&&c.text==design.chart.title
        &&c.graphic.as_ref().is_some_and(|g|g.kind==design.chart.spec.kind&&g.layout==design.chart.spec.layout
            &&g.unit==design.chart.spec.unit&&g.items==design.chart.spec.items
            &&g.source==design.chart.spec.source&&g.subtitle==design.chart.spec.subtitle));
    let cards_match=design.rows.iter().all(|r|project.clips.iter().any(|c|c.track=="Graphics"&&c.style=="fact_card"
        &&c.text==format!("{}\n{}\n{}",r.label,r.display_value,r.source_title)));
    if chart_matches&&cards_match{text.push_str("Snapshot check: matching original comparison chart and row cards remain in the timeline. This does not independently verify the source claims or check later edits, visibility or narration. Re-review before publishing.\n");}
    else{text.push_str("WARNING: The original chart or row cards are missing or no longer match the reviewed Wikidata snapshot. Re-review edited claims; these references do not establish the edited values.\n");}
    Ok(text)
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::topic_research::Fact;
    fn pack(q:&str,label:&str,value:&str,unit:&str)->FactPack{
        let rev=100+q[1..].parse::<u64>().unwrap();
        let url=format!("https://www.wikidata.org/wiki/{q}");
        FactPack{id:format!("{rev:032x}"),topic:label.into(),entity_id:q.into(),label:label.into(),source_url:url.clone(),
            entity_revision:rev,data_url:format!("https://www.wikidata.org/wiki/Special:EntityData/{q}.json?revision={rev}"),
            license:"CC0".into(),retrieved_unix_seconds:1234,
            facts:vec![Fact{id:"fact_1".into(),property_id:"P2048".into(),label:"Height".into(),value:value.into(),
                unit:Some(unit.into()),source_url:format!("{url}#P2048"),statement_id:format!("{q}$12345678-abcd"),
                reference_count:1,reference_urls:vec!["https://www.iana.org/domains/reserved".into()],rank:"normal".into(),
                value_kind:ValueKind::Quantity,value_entity_id:None}]}
    }
    #[test]fn exact_reviewed_layout(){
        let packs=vec![pack("Q1001","Fixture tower A","123.4500","m"),pack("Q1002","Fixture tower B","0.00","m"),pack("Q1003","Fixture tower C","1000000000","m")];
        let s=derive(&packs,"P2048").unwrap();validate(&s).unwrap();
        assert_eq!(s.rows.iter().map(|r|r.hundredths).collect::<Vec<_>>(),vec![12345,0,100_000_000_000]);
        assert_eq!(s.rows[0].source,packs[0]);let l=layout(&s).unwrap();
        assert_eq!(l.rows[0].original_value,"123.4500");assert_eq!(l.rows[0].display_value,"123.4500 m");
        assert_eq!(l.chart.spec.items[0].value,123.45);assert_eq!(l.chart.spec.items[2].value,1e9);
        assert_eq!(l.chart.spec.items.iter().map(|x|x.label.as_str()).collect::<Vec<_>>(),vec!["Fixture tower A","Fixture tower B","Fixture tower C"]);
        assert!(l.disclosure.contains("not independently verified"));
        let c=credits(&s).unwrap();assert!(c.contains("123.4500")&&c.contains("Q1001$12345678-abcd")&&c.contains("revision=1101")&&c.contains("Q1001#P2048"));
        let encoded=serde_json::to_string(&s).unwrap();let restored:ResearchComparison=serde_json::from_str(&encoded).unwrap();assert_eq!(restored,s);
        let mut tampered=s.clone();tampered.rows[0].hundredths+=1;assert!(validate(&tampered).is_err());
        let mut tampered=s.clone();tampered.unit="cm".into();assert!(validate(&tampered).is_err());
    }
    #[test]fn reject_ambiguity_missing_units_precision_sources(){
        let a=pack("Q1001","Tower A","12.34","m");let b=pack("Q1002","Tower B","56.00","m");
        let good=vec![a.clone(),b.clone()];assert!(derive(&good,"P2048").is_ok());
        assert!(derive(&good,"P31").is_err());assert!(derive(&[a.clone()],"P2048").is_err());
        assert!(derive(&[a.clone(),a.clone()],"P2048").is_err());
        for value in ["12.34000001","12.345","-1","-0.0","+12","1e2","NaN","Infinity","1000000000.01","1.","1.2.3"]{
            let mut p=b.clone();p.facts[0].value=value.into();assert!(derive(&[a.clone(),p],"P2048").is_err(),"{value}");
        }
        for unit in [None,Some("cm"),Some("meters"),Some("kg")]{
            let mut p=b.clone();p.facts[0].unit=unit.map(str::to_owned);assert!(derive(&[a.clone(),p],"P2048").is_err());
        }
        let mut p=b.clone();p.label="Tower  A".into();assert!(derive(&[a.clone(),p],"P2048").is_err());
        let mut p=b.clone();p.label="A very long exact entity label".into();assert!(derive(&[a.clone(),p],"P2048").is_err());
        let mut p=b.clone();let mut duplicate=p.facts[0].clone();duplicate.id="fact_2".into();p.facts.push(duplicate);assert!(derive(&[a.clone(),p],"P2048").is_err());
        let mut p=b.clone();p.facts[0].property_id="P2049".into();p.facts[0].source_url=format!("{}#P2049",p.source_url);assert!(derive(&[a.clone(),p],"P2048").is_err());
        let mut p=b.clone();p.facts[0].source_url="https://www.iana.org".into();assert!(derive(&[a.clone(),p],"P2048").is_err());
        let mut p=b.clone();p.facts[0].label="Unsupported property gloss".into();assert!(derive(&[a.clone(),p],"P2048").is_err());
        let mut p=b.clone();p.facts[0].statement_id="Q1002$bad".into();assert!(derive(&[a.clone(),p],"P2048").is_err());
        let mut p=b;p.label="Tower\u{061c}B".into();assert!(derive(&[a,p],"P2048").is_err());
    }
    #[test]fn native_composition_all_rows_exact_frames_credits(){
        let packs=vec![pack("Q1001","Fixture tower A","123.4500","m"),pack("Q1002","Fixture tower B","0.00","m"),
            pack("Q1003","Fixture tower C","1000000000","m"),pack("Q1004","Fixture tower D","17.5","m")];
        for fps in [24,25,30]{
            let mut original=Project::default();original.fps=fps;
            original.assets.push(crate::model::Asset{id:"unreviewed".into(),name:"Unknown image".into(),kind:"image".into(),url:"/media/unreviewed".into(),duration:0.,
                source:None,voiceover:None,efhub_capture:None});
            for n in 2..=4{
                let s=derive(&packs[..n],"P2048").unwrap();let design=layout(&s).unwrap();
                let request=if n==2{30.}else{45.};
                let result=compose(&original,&s,request).unwrap();assert_eq!(result.rows,n);assert_eq!(result.requested,request);
                let p=result.project;assert_eq!(p.research_comparison,Some(s.clone()));assert!(p.duration<=request);
                assert_eq!(p.assets,original.assets);assert!(p.clips.iter().all(|c|c.asset_id.is_empty()));
                let scenes=p.clips.iter().filter(|c|c.track=="Scenes").collect::<Vec<_>>();
                assert_eq!(scenes.len(),n+2);let mut end=0;
                for c in scenes{assert_eq!((c.start*fps as f64).round()as u32,end);end+=(c.duration*fps as f64).round()as u32;}
                assert_eq!(end,(p.duration*fps as f64).round()as u32);
                for r in &design.rows{
                    assert!(p.clips.iter().any(|c|c.style=="fact_card"&&c.text==format!("{}\n{}\n{}",r.label,r.display_value,r.source_title)));
                    assert!(p.clips.iter().any(|c|c.narration.as_deref()==Some(r.narration.as_str())));
                }
                assert!(p.clips.iter().any(|c|c.graphic.as_ref().is_some_and(|g|g.items==design.chart.spec.items)));
                let credits=crate::sources::credits(&p).unwrap();
                assert!(credits.contains("REVIEWED WIKIDATA STRUCTURED DATA")&&credits.contains("123.4500")&&credits.contains("matching original comparison chart"));
                let mut modified=p.clone();let chart=modified.clips.iter_mut().find_map(|c|c.graphic.as_mut()).unwrap();
                chart.items[0].value+=1.;assert!(crate::sources::credits(&modified).unwrap().contains("WARNING:"));
                let mut modified=p.clone();modified.clips.retain(|c|c.text!=format!("{}\n{}\n{}",design.rows[0].label,design.rows[0].display_value,design.rows[0].source_title));
                assert!(crate::sources::credits(&modified).unwrap().contains("WARNING:"));
                let round:Project=serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();assert_eq!(p,round);
                let reset=p.apply(Command::Reset{title:"Other".into(),duration:15.,brief:"".into()}).unwrap();assert!(reset.research_comparison.is_none());
                let mut invalid=p.clone();invalid.fact_research=Some(packs[0].clone());assert!(invalid.validate().is_err());
                let mut wide=original.clone();wide.width=1920;wide.height=1080;assert!(compose(&wide,&s,request).is_err());
                assert!(compose(&original,&s,15.).is_err());
            }
        }
    }
}
#[cfg(test)]
mod fixture_tests {
    use super::*;
    use crate::topic_research::Fact;
    /// Explicit test-only fictional native snapshot; no production injection.
    #[test]
    #[ignore = "writes the explicitly requested synthetic native QA snapshot"]
    fn write_synthetic_native_comparison_fixture() {
        let destination=std::env::var_os("EG_COMPARE_QA_FIXTURE").expect("explicit QA fixture path required");
        let pack=|q:&str,label:&str,value:&str| {
            let rev=100+q[1..].parse::<u64>().unwrap();
            let url=format!("https://www.wikidata.org/wiki/{q}");
            FactPack{id:format!("{rev:032x}"),topic:label.into(),entity_id:q.into(),label:label.into(),source_url:url.clone(),
                entity_revision:rev,data_url:format!("https://www.wikidata.org/wiki/Special:EntityData/{q}.json?revision={rev}"),
                license:"CC0".into(),retrieved_unix_seconds:1234,
                facts:vec![Fact{id:"fact_1".into(),property_id:"P2048".into(),label:"Height".into(),value:value.into(),unit:Some("m".into()),
                    source_url:format!("{url}#P2048"),statement_id:format!("{q}$12345678-abcd"),
                    reference_count:1,reference_urls:vec!["https://www.iana.org/domains/reserved".into()],rank:"normal".into(),
                    value_kind:ValueKind::Quantity,value_entity_id:None}]}
        };
        let packs=vec![pack("Q1001","Synthetic Tower A","25.25"),pack("Q1002","Synthetic Tower B","50.50"),pack("Q1003","Synthetic Tower C","100.75")];
        let snapshot=derive(&packs,"P2048").unwrap();
        let p=compose(&Project::default(),&snapshot,45.).unwrap().project;
        assert_eq!(p.research_comparison,Some(snapshot));p.validate().unwrap();
        std::fs::write(destination,serde_json::to_vec_pretty(&p).unwrap()).unwrap();
    }
}
