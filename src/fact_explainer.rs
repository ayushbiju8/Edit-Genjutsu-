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
/// Presentation choices describe the visual composition, not the meaning
/// of a source statement. All factual text remains unchanged.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum FactLayout{Hero,Poster}
impl FactLayout{
    fn name(self)->&'static str{match self{Self::Hero=>"hero",Self::Poster=>"poster"}}
}
fn fact_layout(fact:&Fact,previous:Option<FactLayout>,index:usize)->FactLayout{
    let preferred=match fact.value_kind{
        ValueKind::Date|ValueKind::Quantity=>FactLayout::Hero,
        ValueKind::Entity=>if index%2==1{FactLayout::Poster}else{FactLayout::Hero},
    };
    // Switch layout after another beat of the same design; repeated long
    // source lists do not become one identical plate after another.
    if previous==Some(preferred){match preferred{FactLayout::Hero=>FactLayout::Poster,FactLayout::Poster=>FactLayout::Hero}}else{preferred}
}
fn photo_aperture(wide:bool,layout:Option<FactLayout>)->crate::effects::MediaInset{
    use crate::effects::MediaInset;
    // Matched to fact-card.mjs normalized card bounds. No photo foreground
    // shares the title or card area, regardless of image aspect ratio.
    match (wide,layout){
        (true,None)=>MediaInset{x:0.51,y:0.10,width:0.45,height:0.80},
        (true,Some(FactLayout::Hero))=>MediaInset{x:0.51,y:0.10,width:0.45,height:0.80},
        (true,Some(FactLayout::Poster))=>MediaInset{x:0.04,y:0.10,width:0.45,height:0.80},
        (false,None)=>MediaInset{x:0.07,y:0.29,width:0.86,height:0.50},
        (false,Some(FactLayout::Hero))=>MediaInset{x:0.07,y:0.46,width:0.86,height:0.46},
        (false,Some(FactLayout::Poster))=>MediaInset{x:0.07,y:0.07,width:0.86,height:0.49},
    }
}
fn photo_motion(media:&mut Clip,count:u32,index:usize){
    use crate::keyframes::{Keyframe,Property,LINEAR};
    let last=count.saturating_sub(1);
    let (from,to)=if index%2==0{(0.96,1.)}else{(1.,0.96)};
    media.motion="none".into();
    if last>0{
        media.keyframes=vec![
            Keyframe::new(Property::Scale,0,from,[0.42,0.,0.58,1.]),
            Keyframe::new(Property::Scale,last,to,LINEAR),
        ];
    }
}
fn opening_title(pack:&FactPack,wide:bool,at:f64,dur:f64)->Clip{
    let mut c=Clip::new("Graphics",at,dur,&pack.label);
    c.motion="none".into();c.style="paper".into();c.rotation=0.05_f64.to_degrees();
    // Native Graphics typography uses an 860px text box. Explicit x/y
    // offsets put the title into the reserved matte, not onto the photo.
    c.x=if wide{-480.}else{0.};
    c.y=if wide{-280.}else{-1120.}; // editorial baseline 704 / 1450
    c.typography=Some(Typography{font:"serif".into(),size:if wide{82}else{78},weight:700,
        color:"#f6f4ec".into(),plate:false,shadow:true,max_lines:if pack.label.chars().count()>65{4}else{2},
        enter:"rise".into(),enter_frames:14,exit:"fade".into(),exit_frames:6,..Typography::default()});
    c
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
    // Let the actual facts breathe rather than holding the introduction for
    // as long as each source value. Allocate surplus in proportion to each
    // beat's remaining reading budget; never add fictional filler.
    let core=lengths.clone();
    let mut caps=vec![core_intro.max((4.8*f).round()as u32)];
    for (k,fact) in selected.iter().enumerate(){
        let seconds=match fact.value_kind{ValueKind::Entity=>8.,ValueKind::Date=>7.5,ValueKind::Quantity=>7.5};
        caps.push(core[k+1].max((seconds*f).round()as u32));
    }
    let max_total=caps.iter().sum::<u32>();
    let total=target.min(max_total);
    let mut remaining=total-used;
    while remaining>0{
        let Some(k)=(0..lengths.len()).filter(|&k|lengths[k]<caps[k]).min_by(|&a,&b|{
            let progress=|i:usize|(lengths[i]-core[i])as f64/(caps[i]-core[i]).max(1)as f64;
            progress(a).total_cmp(&progress(b))
        })else{break};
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
    let has_photos=!visual_ids.is_empty();let wide=next.is_landscape();
    let mut start=0u32;let mut prior_layout=None;let mut photo_index=0usize;
    for (k,&count) in lengths.iter().enumerate(){
        let at=start as f64/f;let dur=count as f64/f;let fact=if k==0{None}else{Some(&selected[k-1])};
        let layout=fact.map(|fact|fact_layout(fact,prior_layout,k));
        if layout.is_some(){prior_layout=layout;}
        let accent=if let Some(f)=fact{match f.value_kind{ValueKind::Entity=>palette[0],ValueKind::Date=>palette[1],ValueKind::Quantity=>palette[2]}}else{palette[2]};
        let title=if let Some(f)=fact{f.label.clone()}else{pack.label.clone()};
        let narration=if let Some(f)=fact{script(f)}else{intro_script.clone()};
        let mut scene=Clip::new("Scenes",at,dur,&title);
        scene.style="ink".into();scene.color=accent.into();scene.motion="none".into();
        scene.presentation=if k==0&&!has_photos{ScenePresentation::Cinema}else{ScenePresentation::Clean};
        scene.narration=Some(narration);
        if k==0&&!has_photos{
            scene.layout="hero".into();
            scene.typography=Some(Typography{font:"serif".into(),size:if wide{88}else{96},
                weight:800,color:"#f6f4ec".into(),shadow:true,plate:false,enter:"rise".into(),enter_frames:14,
                exit_frames:6,max_lines:if pack.label.chars().count()>65{4}else{2},..Typography::default()});
        }
        if k==1{
            scene.transition=SceneTransition{kind:TransitionKind::DipBlack,frames:(fps/8).max(1)};
        }
        next.clips.push(scene);
        if has_photos{
            // The sole edge case (three reviewed photos and only two
            // available narrative beats) uses two sequential opening views,
            // not a hidden/unused selected asset or an extra factual scene.
            let views=if k==0&&visual_ids.len()>lengths.len(){2}else{1};
            let mut part=0u32;
            for j in 0..views{
                let end=count*(j as u32+1)/views as u32;
                let n=end-part;
                let mut media=Clip::new("Media",(start+part)as f64/f,n as f64/f,"");
                media.asset_id=visual_ids[photo_index%visual_ids.len()].clone();media.style="media".into();
                media.color=accent.into();media.effects.fit="contain".into();media.effects.frame=false;
                media.effects.inset=Some(photo_aperture(wide,layout));
                photo_motion(&mut media,n,photo_index);
                next.clips.push(media);
                photo_index+=1;part=end;
            }
        }else{
            let mut media=Clip::new("Media",at,dur,"");media.color=accent.into();media.motion="none".into();
            // Decorative, original motion motifs, not fake charts or maps.
            media.style=match fact.map(|f|f.value_kind){Some(ValueKind::Entity)=>if k%2==0{"rings"}else{"orbit"},
                Some(ValueKind::Date)=>"rings",Some(ValueKind::Quantity)=>"spark",None=>"orbit"}.into();
            next.clips.push(media);
        }
        if let Some(fact)=fact{
            let mut card=Clip::new("Graphics",at,dur,&format!("{}\n{}\nWikidata · {}",fact.label,display_value(fact),pack.entity_id));
            card.style="fact_card".into();card.color=accent.into();card.motion="none".into();
            let layout=layout.unwrap();card.layout=layout.name().into();
            if !has_photos&&layout==FactLayout::Hero{
                // With no image to protect, make the exact value an actual
                // typographic centrepiece over the original abstract motion.
                if wide{card.x=0.26*1920.;card.scale=1.22;}else{card.y=0.23*1920.;card.scale=1.08;}
            }
            next.clips.push(card);
        }else{
            if has_photos{next.clips.push(opening_title(pack,wide,at,dur));}
            let mut opening=Clip::new("Graphics",at,dur,&format!("SELECTED WIKIDATA ENTRIES · {}",pack.entity_id));
            opening.style="paper".into();opening.color=accent.into();opening.motion="none".into();
            opening.rotation=0.05_f64.to_degrees();
            if has_photos{
                opening.x=if wide{-480.}else{0.};
                opening.y=if wide{0.}else{245.};
            }else{
                opening.y=if wide{115.}else{250.};
            }
            opening.typography=Some(Typography{font:"sans".into(),size:if wide{34}else{38},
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
    fn extended_fixture()->FactPack{
        let mut p=fixture();
        let mut date=p.facts[0].clone();
        date.id="fact_3".into();date.property_id="P571".into();date.label="Inception".into();date.value="1984".into();
        date.source_url="https://www.wikidata.org/wiki/Q123#P571".into();date.statement_id="Q123$98765432-abcd".into();
        date.value_kind=ValueKind::Date;date.value_entity_id=None;
        let mut entity=p.facts[0].clone();
        entity.id="fact_4".into();entity.property_id="P17".into();entity.label="Country".into();entity.value="Fixture country".into();
        entity.source_url="https://www.wikidata.org/wiki/Q123#P17".into();entity.statement_id="Q123$12349876-abcd".into();
        p.facts.extend([date,entity]);p
    }
    fn photo_fixture(wide:bool)->(Project,Vec<String>){
        let mut p=Project::default();
        if wide{p.width=1920;p.height=1080;}
        let mut ids=Vec::new();
        for (i,letter)in ["a","b","c"].into_iter().enumerate(){
            let id=letter.repeat(32);
            let name=format!("Synthetic Observatory — QA photo {}",i+1);
            p.assets.push(Asset{id:id.clone(),name:name.clone(),kind:"image".into(),url:format!("/media/{id}.png"),
                duration:0.,source:Some(crate::sources::Provenance{source_id:format!("synthetic-fixture-{i}"),title:name,
                    author:"Original synthetic QA fixture".into(),page:format!("https://commons.wikimedia.org/wiki/File:Synthetic_fixture_{i}.png"),
                    license:"CC0".into(),license_url:"https://creativecommons.org/publicdomain/zero/1.0/".into()}),
                voiceover:None,efhub_capture:None});
            ids.push(id);
        }
        (p,ids)
    }
    #[test]
    fn varied_factual_layouts_keep_selected_photo_and_text_apertures_separate(){
        let pack=extended_fixture();
        for wide in [false,true]{
            let (snapshot,ids)=photo_fixture(wide);
            for duration in [15.,30.,60.]{
                let timeline=compose(&snapshot,&pack,duration,Some(&ids)).unwrap();
                let p=&timeline.project;
                assert!(p.duration<=duration+1e-6);
                let cards=p.clips.iter().filter(|c|c.style=="fact_card").collect::<Vec<_>>();
                assert_eq!(cards.len(),timeline.selected_facts);
                assert!(cards.windows(2).all(|w|w[0].layout!=w[1].layout));
                assert!(cards.iter().all(|c|matches!(c.layout.as_str(),"poster"|"hero")));
                assert!(cards.iter().zip(&p.fact_research.as_ref().unwrap().facts).all(|(c,f)|c.text==format!("{}\n{}\nWikidata · {}",f.label,display_value(f),pack.entity_id)));
                let media=p.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
                let used=media.iter().map(|c|c.asset_id.clone()).collect::<HashSet<_>>();
                assert_eq!(used,ids.iter().cloned().collect());
                assert!(media.windows(2).all(|w|(w[0].start+w[0].duration-w[1].start).abs()<1e-8&&w[0].asset_id!=w[1].asset_id));
                assert!(media.iter().all(|c|c.effects.fit=="contain"&&!c.effects.frame&&!c.effects.ambient
                    &&c.keyframes.iter().all(|k|k.property==crate::keyframes::Property::Scale&&k.value<=1.)));
                for card in cards{
                    let image=media.iter().find(|m|(m.start-card.start).abs()<1e-8).unwrap();
                    let a=image.effects.inset.as_ref().unwrap();
                    // Same normalized bounds as fact-card.mjs; include its
                    // entire entrance rise in the separation check.
                    let hero=card.layout=="hero";
                    if wide{
                        let x=if hero{0.24}else{0.76};
                        let lo=x-0.43/2.;let hi=x+0.43/2.;
                        assert!(hi<a.x||lo>a.x+a.width);
                    }else{
                        let (y,h)=if hero{(0.27,0.25)}else{(0.74,0.22)};
                        let lo=y-h/2.;let hi=y+h/2.+h*0.077;
                        assert!(hi<a.y||lo>a.y+a.height);
                    }
                }
                p.validate().unwrap();
                let scenes=p.clips.iter().filter(|c|c.track=="Scenes").collect::<Vec<_>>();
                assert!(scenes.windows(2).all(|w|(w[0].start+w[0].duration-w[1].start).abs()<1e-8));
                assert_eq!(scenes.iter().map(|c|(c.duration*p.fps as f64).round()as u32).sum::<u32>(),(p.duration*p.fps as f64).round()as u32);
                assert!(scenes[0].duration<=(4.8_f64.max(spoken_frames(scenes[0].narration.as_deref().unwrap(),p.fps,3.)as f64/p.fps as f64))+1e-6);
            }
            // One factual beat still places every explicitly selected image,
            // with two real opening image views rather than an omitted source.
            let mut one=pack.clone();one.facts.truncate(1);
            let short=compose(&snapshot,&one,15.,Some(&ids)).unwrap();
            assert_eq!(short.project.clips.iter().filter(|c|c.track=="Media").count(),3);
            assert_eq!(short.project.clips.iter().filter(|c|c.track=="Scenes").count(),2);
        }
    }
    #[test]
    #[ignore="explicit synthetic project fixture export for browser/package QA"]
    fn emit_native_browser_fixtures(){
        let root=std::path::PathBuf::from(std::env::var("EG_FACT_FIXTURE_DIR").expect("set EG_FACT_FIXTURE_DIR"));
        let pack=extended_fixture();
        let duration=std::env::var("EG_FACT_FIXTURE_DURATION").ok().and_then(|s|s.parse::<f64>().ok()).unwrap_or(15.);
        for (name,wide,photos) in [("portrait-photo",false,true),("landscape-photo",true,true),("portrait-abstract",false,false),("landscape-abstract",true,false)]{
            let (mut p,ids)=photo_fixture(wide);if !photos{p.assets.clear();}
            let timeline=compose(&p,&pack,duration,if photos{Some(ids.as_slice())}else{None}).unwrap();
            let target=root.join(name);std::fs::create_dir_all(target.join("media")).unwrap();
            std::fs::write(target.join("project.json"),serde_json::to_vec_pretty(&timeline.project).unwrap()).unwrap();
            println!("Fixture {name}: {} selected facts, {} visual sources, {:.2}s",timeline.selected_facts,timeline.visual_count,timeline.project.duration);
        }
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
