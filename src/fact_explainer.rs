//! Deterministic, source-scoped explainer. The only factual input is the
//! server-resolved Wikidata pack; the native timeline never invents values.
use crate::{
    model::{Asset,Clip,Command,Project},
    presentation::ScenePresentation,
    topic_research::{Fact,FactPack,ValueKind},
    transitions::{SceneTransition,TransitionKind},
    typography::Typography,
};
use std::collections::HashSet;

fn qid(s:&str,prefix:char)->bool {
    s.strip_prefix(prefix).is_some_and(|n|!n.is_empty()&&n.len()<=12
        &&!n.starts_with('0')&&n.bytes().all(|b|b.is_ascii_digit()))
}
fn clean(s:&str,max:usize)->bool {
    !s.trim().is_empty()&&s.chars().count()<=max
        &&!s.chars().any(|c|c.is_control()||matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
fn safe_reference(s:&str)->bool {
    if s.len()>512||s.chars().any(char::is_control){return false;}
    reqwest::Url::parse(s).is_ok_and(|u|u.scheme()=="https"&&u.username().is_empty()&&u.password().is_none()
        &&u.port().is_none()&&u.domain().is_some_and(|d|d.contains('.')&&!d.ends_with(".localhost")&&!d.ends_with(".local")&&!d.ends_with(".internal")))
}
/// Persisted snapshot is a bounded public-source record, not permission to
/// request arbitrary URLs. A saved project's clips may have been edited; the
/// export attaches the research snapshot for human verification.
pub fn validate_pack(p:&FactPack)->Result<(),String>{
    if !qid(&p.entity_id,'Q')||!clean(&p.label,120)||!clean(&p.topic,120)
        ||p.entity_revision==0||p.license!="CC0"||p.facts.is_empty()||p.facts.len()>7
        ||p.id.len()!=32||!p.id.bytes().all(|b|b.is_ascii_hexdigit())
        ||p.source_url!=format!("https://www.wikidata.org/wiki/{}",p.entity_id)
        ||p.data_url!=format!("https://www.wikidata.org/wiki/Special:EntityData/{}.json?revision={}",p.entity_id,p.entity_revision){
        return Err("Invalid saved research entity or source".into());
    }
    let mut ids=HashSet::new();
    for f in &p.facts{
        if !ids.insert(&f.id)||!clean(&f.id,40)||!qid(&f.property_id,'P')||!clean(&f.label,100)||!clean(&f.value,120)
            ||f.unit.as_ref().is_some_and(|u|!clean(u,40))
            ||f.source_url!=format!("{}#{}",p.source_url,f.property_id)
            ||!f.statement_id.to_ascii_lowercase().starts_with(&format!("{}$",p.entity_id.to_ascii_lowercase()))||!clean(&f.statement_id,100)
            ||!matches!(f.rank.as_str(),"normal"|"preferred")||f.reference_urls.len()>4
            ||f.reference_urls.iter().any(|u|!safe_reference(u))
            ||(f.value_kind==ValueKind::Quantity)!=f.unit.is_some()
            ||(f.value_kind==ValueKind::Entity)!=f.value_entity_id.is_some()
            ||f.value_entity_id.as_ref().is_some_and(|id|!qid(id,'Q')){
            return Err("Invalid saved fact or provenance".into());
        }
    }
    Ok(())
}
pub fn display_value(f:&Fact)->String{
    match &f.unit{Some(u)=>format!("{} {}",f.value,u),None=>f.value.clone()}
}
fn script(f:&Fact)->String{format!("{}: {}.",f.label,display_value(f))}
fn spoken_frames(s:&str,fps:u32,min_seconds:f64)->u32{
    // Conservative allocation, not a measurement of synthesized speech.
    // Piper measures the actual audio and rejects an overlong cue atomically.
    let words=s.split_whitespace().count().max(1);
    let chars=s.chars().count();
    let approx= (words as f64/2.0+0.9).max(chars as f64/11.+0.5).max(min_seconds);
    (approx*fps as f64).ceil()as u32
}
fn relevant_visuals<'a>(p:&'a Project,pack:&FactPack,scope:Option<&[String]>)->Result<Vec<&'a Asset>,String>{
    if let Some(ids)=scope {
        // Only explicitly imported validated source images; never fabricate a
        // visual or imply an unreviewed image is evidence for a specific fact.
        let ordered=crate::sources::scoped_visuals(&p.assets,Some(ids))?;
        let mut out=Vec::new();
        for selected in ordered{
            let a=p.assets.iter().find(|x|x.id==selected.id).unwrap();
            if a.kind!="image"{return Err("Fact Explainer currently accepts explicitly selected scoped images, not unreviewed stock-video excerpts".into());}
            out.push(a);
        }
        return Ok(out);
    }
    let words=pack.label.to_lowercase().split(|c:char|!c.is_alphanumeric())
        .filter(|s|s.chars().count()>=3).map(str::to_owned).collect::<HashSet<_>>();
    // Do not fall back to every unrelated image in the user's workspace.
    // Unscoped visual use is conservative, from the exact entity/topic label.
    let mut scored=p.assets.iter().filter(|a|a.kind=="image").filter_map(|a|{
        let name=a.name.to_lowercase();
        let n=name.split(|c:char|!c.is_alphanumeric()).filter(|s|words.contains(*s)).count();
        (n>0&&n*2>=words.len()).then_some((a,n))
    }).collect::<Vec<_>>();
    scored.sort_by(|a,b|b.1.cmp(&a.1));Ok(scored.into_iter().take(3).map(|x|x.0).collect())
}
pub struct FactTimeline{pub project:Project,pub selected_facts:usize,pub visual_count:usize,pub requested:f64}
pub fn compose(snapshot:&Project,pack:&FactPack,requested:f64,scope:Option<&[String]>)->Result<FactTimeline,String>{
    validate_pack(pack)?;
    if !requested.is_finite()||!(15. ..=60.).contains(&requested){return Err("Fact Explainer requires 15–60 seconds".into());}
    let fps=snapshot.fps;let f=fps as f64;let target=(requested*f).round()as u32;
    let intro_script=format!("{}. Selected entries from Wikidata.",pack.label);
    crate::voiceover::valid_text(&intro_script)?;
    let core_intro=spoken_frames(&intro_script,fps,3.0);
    if core_intro>=target{return Err("The subject name exceeds the selected narration budget; choose a longer duration".into());}
    let mut used=core_intro;let mut selected=Vec::new();let mut lengths=vec![core_intro];
    for fact in &pack.facts{
        let narration=script(fact);crate::voiceover::valid_text(&narration)?;
        let n=spoken_frames(&narration,fps,3.3);
        if used+n>target {continue;}
        used+=n;selected.push(fact.clone());lengths.push(n);
    }
    if selected.is_empty(){return Err("The available fact text does not fit the selected duration; choose a longer duration".into());}
    // A small pack cannot justify a padded 60-second video. Cap surplus time
    // across the actual source-backed beats, with no filler or invented facts.
    let per_scene=(8.*f)as u32;
    let max_total=lengths.iter().map(|n|(*n).max(per_scene)).sum::<u32>();
    let total=target.min(max_total);
    let mut remaining=total-used;
    while remaining>0{
        let Some(k)=lengths.iter().enumerate().filter(|(_,n)|**n<per_scene).min_by_key(|(_,n)|**n).map(|(k,_)|k)else{break};
        lengths[k]+=1;remaining-=1;
    }
    if remaining!=0{return Err("Fact scene duration could not be allocated".into());}
    let visuals=relevant_visuals(snapshot,pack,scope)?;
    let visual_ids=visuals.iter().map(|a|a.id.clone()).collect::<Vec<_>>();
    let mut next=snapshot.apply(Command::Reset{
        title:pack.label.clone(),duration:total as f64/f,brief:format!("Selected Wikidata entries for {}",pack.label)
    })?;
    if snapshot.is_landscape(){(next.width,next.height)=(1920,1080);}
    let mut used_pack=pack.clone();used_pack.facts=selected.clone();next.fact_research=Some(used_pack);
    let palette=["#69e7ce","#8ab9ff","#e4bd82"];
    let shapes=["orbit","rings","spark","cards","steps"];
    let mut start=0u32;
    for (k,&count) in lengths.iter().enumerate(){
        let at=start as f64/f;let dur=count as f64/f;let fact=if k==0{None}else{Some(&selected[k-1])};
        let accent=palette[k%palette.len()];
        let title=if let Some(f)=fact{f.label.clone()}else{pack.label.clone()};
        let narration=if let Some(f)=fact{script(f)}else{intro_script.clone()};
        let mut scene=Clip::new("Scenes",at,dur,&title);
        scene.style="ink".into();scene.color=accent.into();scene.motion="none".into();
        scene.presentation=if k==0{ScenePresentation::Cinema}else{ScenePresentation::Clean};scene.narration=Some(narration);
        if k==0{
            scene.layout="hero".into();
            scene.typography=Some(Typography{font:"serif".into(),size:if next.is_landscape(){88}else{96},
                weight:800,color:"#f6f4ec".into(),shadow:true,enter:"rise".into(),enter_frames:14,
                exit_frames:6,max_lines:2,..Typography::default()});
        }
        if k==1||k==lengths.len().saturating_sub(1)&&k>1{
            scene.transition=SceneTransition{kind:if k==1{TransitionKind::WipeLeft}else{TransitionKind::SplitReveal},frames:(fps/6).max(1)};
        }
        next.clips.push(scene);
        let mut media=Clip::new("Media",at,dur,"");media.color=accent.into();media.motion="drift".into();
        if visual_ids.is_empty(){
            media.style=shapes[k%shapes.len()].into();
        }else{
            media.asset_id=visual_ids[k%visual_ids.len()].clone();media.style="media".into();
            media.effects.fit="contain".into();media.effects.frame=false;media.effects.ambient=true;media.motion="none".into();
            let last=count.saturating_sub(1);
            if last>0{use crate::keyframes::{Keyframe,Property,LINEAR};
                media.keyframes=vec![Keyframe::new(Property::Scale,0,0.96,[0.42,0.,0.58,1.]),Keyframe::new(Property::Scale,last,1.,LINEAR)];
            }
        }
        next.clips.push(media);
        if let Some(fact)=fact{
            let mut card=Clip::new("Graphics",at,dur,&format!("{}\n{}\nWikidata · {}",fact.label,display_value(fact),pack.entity_id));
            card.style="fact_card".into();card.color=accent.into();card.motion="none".into();
            next.clips.push(card);
        }else{
            let mut opening=Clip::new("Graphics",at,dur,&format!("SELECTED WIKIDATA ENTRIES · {}",pack.entity_id));
            opening.style="paper".into();opening.color=accent.into();opening.motion="none".into();
            opening.y=if next.is_landscape(){115.}else{250.};
            opening.typography=Some(Typography{font:"sans".into(),size:if next.is_landscape(){34}else{38},
                weight:600,color:"#dce8e8".into(),plate:true,plate_color:"#142331".into(),
                enter:"fade".into(),enter_frames:12,max_lines:2,..Typography::default()});
            next.clips.push(opening);
        }
        start+=count;
    }
    if start!=total{return Err("Fact Explainer does not cover exact allocated frames".into());}
    next.validate()?;
    Ok(FactTimeline{project:next,selected_facts:selected.len(),visual_count:visual_ids.len(),requested})
}
pub fn credits(pack:&FactPack)->String{
    let mut out=format!("RESEARCH — SELECTED WIKIDATA STATEMENTS\n{} ({})\nEntity: {}\nExact retrieved entity revision: {}\nData: {}\nLicense: CC0 https://creativecommons.org/publicdomain/zero/1.0/\nRetrieved Unix time: {}\nThese are selected structured statements reported by Wikidata, not an independently verified or exhaustive account. Any editing after generation should be rechecked.\n\n",pack.label,pack.entity_id,pack.source_url,pack.entity_revision,pack.data_url,pack.retrieved_unix_seconds);
    for f in &pack.facts{
        out.push_str(&format!("{}: {}\n{}\nStatement: {} · {} rank · {} reference(s) in Wikidata\n",f.label,display_value(f),f.source_url,f.statement_id,f.rank,f.reference_count));
        for r in &f.reference_urls{out.push_str(&format!("Reference listed by Wikidata (not independently fetched): {r}\n"));}
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests{
    use super::*;
    fn fixture()->FactPack{
        FactPack{id:"a".repeat(32),topic:"Synthetic Observatory".into(),entity_id:"Q123".into(),
            label:"Synthetic Observatory".into(),source_url:"https://www.wikidata.org/wiki/Q123".into(),
            entity_revision:42,data_url:"https://www.wikidata.org/wiki/Special:EntityData/Q123.json?revision=42".into(),
            license:"CC0".into(),retrieved_unix_seconds:1,
            facts:vec![
                Fact{id:"fact_1".into(),property_id:"P31".into(),label:"Instance of".into(),value:"observatory".into(),unit:None,
                    source_url:"https://www.wikidata.org/wiki/Q123#P31".into(),statement_id:"q123$12345678-abcd".into(),
                    reference_count:1,reference_urls:vec!["https://www.wikidata.org/wiki/Q999".into()],rank:"normal".into(),
                    value_kind:ValueKind::Entity,value_entity_id:Some("Q999".into())},
                Fact{id:"fact_2".into(),property_id:"P2048".into(),label:"Height".into(),value:"12".into(),unit:Some("metre".into()),
                    source_url:"https://www.wikidata.org/wiki/Q123#P2048".into(),statement_id:"Q123$87654321-abcd".into(),
                    reference_count:0,reference_urls:vec![],rank:"preferred".into(),value_kind:ValueKind::Quantity,value_entity_id:None},
            ]}
    }
    #[test]
    fn native_fact_timeline_exact_text_atomic_frame_budget_and_credits(){
        let pack=fixture();let snapshot=Project::default();
        let plan=compose(&snapshot,&pack,15.,None).unwrap();
        assert_eq!(plan.selected_facts,2);assert_eq!(plan.project.duration,15.);
        assert_eq!(plan.project.revision,snapshot.revision+1);
        let facts=plan.project.clips.iter().filter(|c|c.style=="fact_card").map(|c|c.text.as_str()).collect::<Vec<_>>();
        assert_eq!(facts,vec!["Instance of\nobservatory\nWikidata · Q123","Height\n12 metre\nWikidata · Q123"]);
        let scenes=plan.project.clips.iter().filter(|c|c.track=="Scenes").collect::<Vec<_>>();
        assert_eq!(scenes.len(),3);
        assert_eq!(scenes[2].narration.as_deref(),Some("Height: 12 metre."));
        assert_eq!(scenes.iter().map(|c|(c.duration*30.).round()as u32).sum::<u32>(),450);
        assert!(scenes.windows(2).all(|p|(p[0].start+p[0].duration-p[1].start).abs()<1e-6));
        assert!(plan.project.clips.iter().filter(|c|c.track=="Media").all(|c|c.asset_id.is_empty()));
        let c=crate::sources::credits(&plan.project).unwrap();
        assert!(c.contains("Height: 12 metre")&&c.contains("Q123#P2048")&&c.contains("Q123.json?revision=42"));
        let saved:Project=serde_json::from_str(&serde_json::to_string(&plan.project).unwrap()).unwrap();
        saved.validate().unwrap();assert_eq!(saved.fact_research,plan.project.fact_research);
        let ordinary=saved.apply(Command::Reset{title:"Normal".into(),duration:15.,brief:"Normal".into()}).unwrap();
        assert!(ordinary.fact_research.is_none());
        assert!(compose(&snapshot,&pack,5.,None).is_err());
        // One short source pack cannot silently pad a full minute.
        let longer=compose(&snapshot,&pack,60.,None).unwrap();assert!(longer.project.duration<60.);
        let mut wide=Project::default();wide.width=1920;wide.height=1080;let landscape=compose(&wide,&pack,15.,None).unwrap();assert!(landscape.project.is_landscape());
    }
    #[test]
    fn rejects_bad_provenance_and_unrelated_assets(){
        let pack=fixture();let mut malformed=pack.clone();malformed.facts[0].source_url="https://example.com/Q123".into();
        assert!(compose(&Project::default(),&malformed,15.,None).is_err());
        let mut p=Project::default();p.assets.push(Asset{id:"arbitrary".into(),name:"Unrelated portrait".into(),kind:"image".into(),
            url:"/media/arbitrary.png".into(),duration:0.,source:None,voiceover:None,efhub_capture:None});
        let plan=compose(&p,&pack,15.,None).unwrap();
        assert_eq!(plan.visual_count,0);
        assert!(compose(&p,&pack,15.,Some(&["arbitrary".into()])).is_err());
    }
}
