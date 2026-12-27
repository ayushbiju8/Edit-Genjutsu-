//! Explicit public-topic research against the official Wikidata Action API.
//! Only bounded structured statements and their provenance are retained. No
//! arbitrary URL fetching, webpage prose, model inference, or private media.
use crate::{Api,App,ErrApi,conflict,err,require_context, research_comparison::{self,ResearchComparison}};
use axum::{Json,extract::State,http::HeaderMap};
use serde::{Deserialize,Serialize};
use serde_json::{Value,json};
use std::{collections::{BTreeSet,HashSet},time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
use tokio::sync::{Mutex,Semaphore};
use uuid::Uuid;

const API:&str="https://www.wikidata.org/w/api.php";
const MAX_CANDIDATES:usize=10;
const MAX_SEARCH_BYTES:usize=256*1024;
const MAX_ENTITY_BYTES:usize=2*1024*1024;
const MAX_LABEL_BYTES:usize=256*1024;
const MAX_FACTS:usize=7;
const MAX_RAW:usize=16;
const SEARCH_TTL:Duration=Duration::from_secs(10*60);
const PACK_TTL:Duration=Duration::from_secs(15*60);

#[derive(Clone,Debug,Serialize)]
pub struct Candidate{
    pub id:String,pub entity_id:String,pub label:String,pub description:String,pub source_url:String,
}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="snake_case")]
pub enum ValueKind{Entity,Date,Quantity}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Fact{
    pub id:String,pub property_id:String,pub label:String,pub value:String,
    #[serde(skip_serializing_if="Option::is_none")]pub unit:Option<String>,
    pub source_url:String,pub statement_id:String,pub reference_count:usize,pub reference_urls:Vec<String>,
    pub rank:String,pub value_kind:ValueKind,
    #[serde(skip_serializing_if="Option::is_none")]pub value_entity_id:Option<String>,
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct FactPack{
    pub id:String,pub topic:String,pub entity_id:String,pub label:String,pub source_url:String,
    pub entity_revision:u64,pub data_url:String,pub license:String,pub retrieved_unix_seconds:u64,
    pub facts:Vec<Fact>,
}
#[derive(Clone)]
struct Search{
    id:String,topic:String,project_id:String,revision:u64,created:Instant,
    candidates:Vec<Candidate>,exact_match_id:Option<String>,
}
#[derive(Clone)]
struct BoundPack{project_id:String,revision:u64,created:Instant,pack:FactPack}
/// Separate from single-topic search/pack: never replaces or reuses that gate.
struct BoundComparison{project_id:String,revision:u64,created:Instant,id:String,comparisons:Vec<ResearchComparison>}

pub struct Manager{
    permit:Semaphore,search:Mutex<Option<Search>>,pack:Mutex<Option<BoundPack>>,
    comparison:Mutex<Option<BoundComparison>>,
    #[cfg(test)]pub(crate) fixture:Mutex<Option<ResearchFixture>>,
    #[cfg(test)]requests:Mutex<Vec<(RequestKind,Vec<(String,String)>)>>,
}
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct ResearchFixture{pub search:Value,pub entity:Value,pub labels:Value}
impl Manager{
    pub fn new()->Self{
        Self{permit:Semaphore::new(1),search:Mutex::new(None),pack:Mutex::new(None),comparison:Mutex::new(None),
            #[cfg(test)]fixture:Mutex::new(None),#[cfg(test)]requests:Mutex::new(Vec::new())}
    }
    /// Only the server-created, unexpired pack for this exact project revision
    /// may be used for native Explainer generation.
    pub async fn selected_pack(&self,project_id:&str,revision:u64,pack_id:&str)->Result<FactPack,String>{
        if !valid_opaque(pack_id){return Err("Invalid research pack ID".into());}
        let state=self.pack.lock().await;
        let b=state.as_ref().filter(|b|b.project_id==project_id&&b.revision==revision&&b.pack.id==pack_id
            &&b.created.elapsed()<PACK_TTL).ok_or("Research pack is missing, expired or stale; research and review again")?;
        Ok(b.pack.clone())
    }
    /// Only a server-admitted snapshot for the exact active revision may be used.
    /// Caller must check current project context and explicitly select a property.
    pub async fn selected_comparison(&self,project_id:&str,revision:u64,review_id:&str,property_id:&str)->Result<ResearchComparison,String>{
        if !valid_opaque(review_id){return Err("Invalid comparison review ID".into());}
        let state=self.comparison.lock().await;
        let b=state.as_ref().filter(|b|b.project_id==project_id&&b.revision==revision&&b.id==review_id
            &&b.created.elapsed()<PACK_TTL).ok_or("Comparison review is missing, expired or stale; research and review again")?;
        let snapshot=b.comparisons.iter().find(|c|c.property_id==property_id)
            .ok_or("Property was not offered in this reviewed comparison")?;
        research_comparison::validate(snapshot)?;
        Ok(snapshot.clone())
    }

}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchRequest{topic:String,authorized:bool,project_id:String,revision:u64,#[serde(default)]exact_qid:bool}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolveRequest{search_id:String,candidate_id:Option<String>,project_id:String,revision:u64}

fn valid_qid(id:&str)->bool{
    id.strip_prefix('Q').is_some_and(|n|!n.is_empty()&&n.len()<=12&&n.as_bytes()[0]!=b'0'&&n.bytes().all(|b|b.is_ascii_digit()))
}
fn valid_opaque(id:&str)->bool{
    id.len()==32&&id.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))
}
fn opaque()->String{Uuid::new_v4().simple().to_string()}
fn source_url(id:&str)->String{format!("https://www.wikidata.org/wiki/{id}")}
fn normalized(s:&str)->String{s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()}
fn plain(s:&str,cap:usize)->Option<String>{
    if s.is_empty()||s.chars().count()>cap||s.chars().any(|c|c.is_control()||matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')){return None;}
    let s=s.split_whitespace().collect::<Vec<_>>().join(" ");
    (!s.is_empty()).then_some(s)
}
fn topic_text(s:&str)->Result<String,String>{
    let text=plain(s.trim(),120).ok_or("Enter one explicit public topic of 1–120 characters")?;
    if text.contains("://")||text.contains('@')||text.contains('\\')||text.starts_with('/') {
        return Err("Enter a public topic name, not a URL, email address or file path".into());
    }
    Ok(text)
}
fn context(a:&App,i:&crate::Inner,h:&HeaderMap,project_id:&str,revision:u64)->Result<(),ErrApi>{
    if h.get("x-eg-project").is_none(){return Err(conflict("Refresh the active project before researching"));}
    require_context(i,h)?;
    if i.active_id!=project_id||i.p.revision!=revision{return Err(conflict("Project changed; research again"));}
    crate::sources::web_idle(a,i)
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum RequestKind{Search,Identity,Entity,Labels,Comparison}
/// Public API diagnostics are local, fixed text, never provider-supplied
/// details. Match only exact known codes. Unknown/malformed responses retain
/// a generic error; no retry, alternative endpoint, or fallback is attempted.
fn wikidata_api_error(data:&Value)->Option<&'static str>{
    let error=data.get("error")?;
    Some(match error.get("code").and_then(Value::as_str){
        Some("maxlag"|"readonly"|"readonlytext")=>
            "Wikidata is temporarily busy or unavailable; try again later manually. No automatic retry.",
        Some("ratelimited")=>
            "Wikidata is rate limiting requests; wait and try again later manually. No automatic retry.",
        Some("badvalue"|"badrequest"|"missingparam"|"invalid-entity-id"|"toomanyvalues"|"paramvalidator-badvalue")=>
            "Wikidata rejected the request parameters; verify the public topic or exact QIDs before trying again manually. No automatic retry.",
        Some("missingtitle"|"no-such-entity")=>
            "Wikidata could not find a requested item; verify the exact public QIDs before trying again manually. No automatic retry.",
        Some("permissiondenied"|"readapidenied"|"blocked"|"autoblocked")=>
            "Wikidata denied access to this request; respect the provider restriction. No automatic retry.",
        _=>"Wikidata reported an API error; no automatic retry",
    })
}
fn check_api_response(data:Value)->Result<Value,String>{
    if let Some(message)=wikidata_api_error(&data){return Err(message.into());}
    Ok(data)
}
async fn request_json(manager:&Manager,kind:RequestKind,params:&[(&str,&str)],limit:usize)->Result<Value,String>{
    #[cfg(test)]if let Some(f)=manager.fixture.lock().await.as_ref(){
        manager.requests.lock().await.push((kind,params.iter().map(|(k,v)|(k.to_string(),v.to_string())).collect()));
        return check_api_response(match kind{RequestKind::Search=>f.search.clone(),RequestKind::Identity|RequestKind::Entity|RequestKind::Comparison=>f.entity.clone(),RequestKind::Labels=>f.labels.clone()});
    }
    #[cfg(not(test))]let _=(manager,kind);
    // Official endpoint only. Existing client enforces HTTPS, trusted CA,
    // no redirection, no automatic retry and a 25-second total deadline.
    let c=crate::sources::client().map_err(|_|"Could not initialize Wikidata research")?;
    let mut r=c.get(API).query(params).send().await.map_err(|_|"Wikidata is unavailable; no automatic retry")?;
    if !r.status().is_success(){return Err(format!("Wikidata returned HTTP {}; no automatic retry",r.status().as_u16()));}
    if r.content_length().is_some_and(|n|n>limit as u64){return Err("Wikidata response exceeds the bounded research size".into());}
    let mut bytes=Vec::new();
    while let Some(chunk)=r.chunk().await.map_err(|_|"Wikidata response interrupted")?{
        if chunk.len()>limit.saturating_sub(bytes.len()){return Err("Wikidata response exceeds the bounded research size".into());}
        bytes.extend_from_slice(&chunk);
    }
    let data:Value=serde_json::from_slice(&bytes).map_err(|_|"Wikidata returned invalid structured data")?;
    check_api_response(data)
}
fn parse_search(data:&Value,topic:&str)->Result<(Vec<Candidate>,Option<String>),String>{
    if let Some(message)=wikidata_api_error(data){return Err(message.into());}
    let rows=data.get("search").and_then(Value::as_array).ok_or("Wikidata search results missing")?;
    if rows.len()>MAX_CANDIDATES{return Err("Wikidata returned too many search results".into());}
    let mut candidates=Vec::new();let mut seen=HashSet::new();
    for row in rows{
        let Some(q)=row["id"].as_str().filter(|q|valid_qid(q))else{continue;};
        if !seen.insert(q){continue;}
        let Some(label)=row["label"].as_str().and_then(|s|plain(s,120))else{continue;};
        // Disambiguation only: descriptions are not materialized as facts.
        let description=row["description"].as_str().and_then(|s|plain(s,200)).unwrap_or_default();
        candidates.push(Candidate{id:opaque(),entity_id:q.into(),label,description,source_url:source_url(q)});
    }
    // No claim of uniqueness if Wikidata indicates more pages or if any
    // result could not be interpreted. Aliases/fuzzy matches never auto-resolve.
    let exact=if !data.get("search-continue").is_some_and(|v|!v.is_null())
        &&!data.get("continue").is_some_and(|v|!v.is_null())&&candidates.len()==rows.len(){
        let norm=normalized(topic);
        let exacts=candidates.iter().filter(|c|normalized(&c.label)==norm).collect::<Vec<_>>();
        if exacts.len()==1{Some(exacts[0].id.clone())}else{None}
    }else{None};
    if candidates.is_empty(){return Err("No supported Wikidata item matches this public topic".into());}
    Ok((candidates,exact))
}
/// Direct lookup is an explicit alternative to name search, never an automatic
/// fallback. The response must identify the requested existing item exactly.
fn parse_identity(data:&Value,q:&str)->Result<Candidate,String>{
    if !valid_qid(q){return Err("Invalid exact Wikidata QID".into());}
    if let Some(message)=wikidata_api_error(data){return Err(message.into());}
    if data.get("redirects").is_some(){return Err("Wikidata item was redirected; review its exact public QID separately".into());}
    let entities=data.get("entities").and_then(Value::as_object).ok_or("Wikidata item identity missing")?;
    if entities.len()!=1{return Err("Wikidata returned an unexpected item identity".into());}
    let entity=entities.get(q).ok_or("Wikidata returned a different item; verify the QID")?;
    if entity.get("missing").is_some()||entity["id"].as_str()!=Some(q)||entity["type"].as_str()!=Some("item"){
        return Err("Wikidata item missing or different; verify the exact QID".into());
    }
    let label=entity["labels"]["en"]["value"].as_str().and_then(|v|plain(v,120)).ok_or("Wikidata item has no supported English label")?;
    let description=entity["descriptions"]["en"]["value"].as_str().and_then(|v|plain(v,200)).unwrap_or_default();
    Ok(Candidate{id:opaque(),entity_id:q.into(),label,description,source_url:source_url(q)})
}
async fn lookup_candidates(manager:&Manager,topic:&str,exact_qid:bool)->Result<(Vec<Candidate>,Option<String>),String>{
    if exact_qid{
        if !valid_qid(topic){return Err("Enter one exact public Wikidata QID, for example Q243 (uppercase Q followed by 1–12 digits, no leading zero)".into());}
        let data=request_json(manager,RequestKind::Identity,&[("action","wbgetentities"),("ids",topic),
            ("props","info|labels|descriptions"),("languages","en"),("maxlag","5"),("format","json")],MAX_SEARCH_BYTES).await?;
        // Even a singleton direct lookup requires explicit candidate review.
        return Ok((vec![parse_identity(&data,topic)?],None));
    }
    let data=request_json(manager,RequestKind::Search,&[("action","wbsearchentities"),("search",topic),("language","en"),
        ("uselang","en"),("type","item"),("limit","10"),("maxlag","5"),("format","json")],MAX_SEARCH_BYTES).await?;
    parse_search(&data,topic)
}
fn choose_candidate<'a>(s:&'a Search,id:Option<&str>)->Result<&'a Candidate,String>{
    let id=id.or(s.exact_match_id.as_deref()).ok_or("Several or inexact matches; explicitly select a Wikidata item")?;
    if !valid_opaque(id){return Err("Invalid research candidate ID".into());}
    s.candidates.iter().find(|c|c.id==id).ok_or("Candidate is not in this research result".into())
}
pub async fn search(State(a):State<App>,headers:HeaderMap,Json(req):Json<SearchRequest>)->Api<Value>{
    if !req.authorized{return Err(err("Confirm that this public topic may be sent to Wikidata"));}
    let topic=topic_text(&req.topic).map_err(err)?;
    let manager=&a.topic_research;
    let _permit=manager.permit.try_acquire().map_err(|_|conflict("Another topic research request is running"))?;
    {let i=a.inner.lock().await;context(&a,&i,&headers,&req.project_id,req.revision)?;}
    *manager.search.lock().await=None;*manager.pack.lock().await=None;
    let (candidates,exact_match_id)=lookup_candidates(manager,&topic,req.exact_qid).await.map_err(err)?;
    let i=a.inner.lock().await;context(&a,&i,&headers,&req.project_id,req.revision)?;
    let s=Search{id:opaque(),topic,project_id:req.project_id,revision:req.revision,created:Instant::now(),candidates,exact_match_id};
    let response=json!({"search_id":s.id,"project_id":s.project_id,"revision":s.revision,"candidates":s.candidates,"exact_match_id":s.exact_match_id});
    *manager.search.lock().await=Some(s);Ok(Json(response))
}

#[derive(Clone,Copy)]
struct Property{pid:&'static str,label:&'static str,kind:ValueKind,multi:bool}
const PROPERTIES:&[Property]=&[
    Property{pid:"P31",label:"Instance of",kind:ValueKind::Entity,multi:true},
    Property{pid:"P17",label:"Country",kind:ValueKind::Entity,multi:false},
    Property{pid:"P131",label:"Administrative area",kind:ValueKind::Entity,multi:false},
    Property{pid:"P276",label:"Location",kind:ValueKind::Entity,multi:false},
    Property{pid:"P571",label:"Inception",kind:ValueKind::Date,multi:false},
    Property{pid:"P577",label:"Publication date",kind:ValueKind::Date,multi:false},
    Property{pid:"P569",label:"Date of birth",kind:ValueKind::Date,multi:false},
    Property{pid:"P570",label:"Date of death",kind:ValueKind::Date,multi:false},
    Property{pid:"P106",label:"Occupation",kind:ValueKind::Entity,multi:true},
    Property{pid:"P170",label:"Creator",kind:ValueKind::Entity,multi:true},
    Property{pid:"P50",label:"Author",kind:ValueKind::Entity,multi:true},
    Property{pid:"P84",label:"Architect",kind:ValueKind::Entity,multi:true},
    Property{pid:"P495",label:"Country of origin",kind:ValueKind::Entity,multi:false},
    Property{pid:"P61",label:"Discoverer or inventor",kind:ValueKind::Entity,multi:true},
    Property{pid:"P176",label:"Manufacturer",kind:ValueKind::Entity,multi:true},
    Property{pid:"P287",label:"Designer",kind:ValueKind::Entity,multi:true},
    Property{pid:"P2048",label:"Height",kind:ValueKind::Quantity,multi:false},
    Property{pid:"P2044",label:"Elevation above sea level",kind:ValueKind::Quantity,multi:false},
    Property{pid:"P2046",label:"Area",kind:ValueKind::Quantity,multi:false},
    Property{pid:"P2043",label:"Length",kind:ValueKind::Quantity,multi:false},
    Property{pid:"P2049",label:"Width",kind:ValueKind::Quantity,multi:false},
    Property{pid:"P2067",label:"Mass",kind:ValueKind::Quantity,multi:false},
    Property{pid:"P361",label:"Part of",kind:ValueKind::Entity,multi:true},
    Property{pid:"P279",label:"Subclass of",kind:ValueKind::Entity,multi:true},
    Property{pid:"P101",label:"Field of work",kind:ValueKind::Entity,multi:true},
];
#[derive(Clone,Debug,PartialEq,Eq,Hash)]
enum RawValue{Entity(String),Date(String),Quantity(String,String)}
#[derive(Clone)]
struct RawFact{prop:Property,value:RawValue,statement_id:String,rank:String,reference_count:usize,reference_urls:Vec<String>}

fn entity_id(v:&Value)->Option<String>{
    if v["entity-type"].as_str()!=Some("item"){return None;}
    let id=v["id"].as_str().filter(|q|valid_qid(q))?;
    if let Some(n)=v.get("numeric-id"){
        if n.as_u64()!=id[1..].parse::<u64>().ok(){return None;}
    }
    Some(id.into())
}
fn wikidata_uri_id(uri:&str)->Option<&str>{
    let q=uri.strip_prefix("http://www.wikidata.org/entity/").or_else(||uri.strip_prefix("https://www.wikidata.org/entity/"))?;
    valid_qid(q).then_some(q)
}
fn date_value(v:&Value)->Option<String>{
    if wikidata_uri_id(v["calendarmodel"].as_str()?)!=Some("Q1985727")
        ||v["timezone"].as_i64()!=Some(0)||v["before"].as_i64()!=Some(0)||v["after"].as_i64()!=Some(0){return None;}
    let precision=v["precision"].as_u64()?;
    if !(9..=11).contains(&precision){return None;}
    let date=v["time"].as_str()?.strip_prefix('+')?.strip_suffix("T00:00:00Z")?;
    let mut parts=date.split('-');
    let y=parts.next()?;let m=parts.next()?;let d=parts.next()?;
    if parts.next().is_some()||y.len()>12||m.len()!=2||d.len()!=2||!y.bytes().chain(m.bytes()).chain(d.bytes()).all(|b|b.is_ascii_digit()){return None;}
    let y=y.parse::<u32>().ok()?;let m=m.parse::<u32>().ok()?;let d=d.parse::<u32>().ok()?;
    if y==0||y>9999||m>12||d>31{return None;}
    if precision==9{return Some(format!("{y:04}"));}
    if m==0{return None;}
    if precision==10{return Some(format!("{y:04}-{m:02}"));}
    let leap=y%4==0&&(y%100!=0||y%400==0);
    let max=match m{2 if leap=>29,2=>28,4|6|9|11=>30,_=>31};
    if d==0||d>max{return None;}
    Some(format!("{y:04}-{m:02}-{d:02}"))
}
fn decimal(s:&str)->Option<String>{
    if s.is_empty()||s.len()>24||s.starts_with("+-")||s.starts_with("-+"){return None;}
    let stripped=s.strip_prefix('+').unwrap_or(s);
    let unsigned=stripped.strip_prefix('-').unwrap_or(stripped);
    let (whole,frac)=unsigned.split_once('.').unwrap_or((unsigned,""));
    if whole.is_empty()||!whole.bytes().all(|b|b.is_ascii_digit())||!frac.bytes().all(|b|b.is_ascii_digit())
        ||unsigned.ends_with('.')||whole.len()>15||frac.len()>8{return None;}
    let whole=whole.trim_start_matches('0');let whole=if whole.is_empty(){"0"}else{whole};
    let frac=frac.trim_end_matches('0');let sign=if stripped.starts_with('-')&&(whole!="0"||!frac.is_empty()){"-"}else{""};
    Some(if frac.is_empty(){format!("{sign}{whole}")}else{format!("{sign}{whole}.{frac}")})
}
fn unit_for(pid:&str,q:&str)->Option<&'static str>{
    // Explicit unit IDs from Wikidata; do not infer units from labels or
    // convert, round, interpolate, or accept dimensionless quantities.
    match (pid,q){
        ("P2048"|"P2044"|"P2043"|"P2049","Q11573")=>Some("m"),
        ("P2048"|"P2043"|"P2049","Q174728")=>Some("cm"),
        ("P2048"|"P2043"|"P2049","Q174789")=>Some("mm"),
        ("P2044"|"P2043","Q828224")=>Some("km"),
        ("P2046","Q712226")=>Some("km²"),
        ("P2046","Q25343")=>Some("m²"),
        ("P2046","Q35852")=>Some("ha"),
        ("P2067","Q11570")=>Some("kg"),
        ("P2067","Q41803")=>Some("g"),
        _=>None,
    }
}
fn quantity_value(pid:&str,v:&Value)->Option<RawValue>{
    let amount=decimal(v["amount"].as_str()?)?;
    // Only explicitly equal exact bounds. Missing or unequal uncertainty
    // intervals are not silently converted into precise numeric claims.
    let lower=decimal(v["lowerBound"].as_str()?)?;
    let upper=decimal(v["upperBound"].as_str()?)?;
    if lower!=amount||upper!=amount{return None;}
    if amount.starts_with('-')&&pid!="P2044"{return None;}
    let unit=unit_for(pid,wikidata_uri_id(v["unit"].as_str()?)?)?;
    // Retain the original decimal's significant digits without the leading
    // plus sign; normalized decimal above is only used for equality.
    let display=v["amount"].as_str()?.trim_start_matches('+').to_owned();
    Some(RawValue::Quantity(display,unit.into()))
}
fn statement_id(entity:&str,s:&str)->bool{
    s.split_once('$').is_some_and(|(prefix,tail)|prefix.eq_ignore_ascii_case(entity)
        &&(8..=64).contains(&tail.len())&&tail.bytes().all(|b|b.is_ascii_hexdigit()||b==b'-'))
}
fn safe_reference_url(s:&str)->Option<String>{
    if s.len()>512||s.chars().any(char::is_control){return None;}
    let u=reqwest::Url::parse(s).ok()?;
    let domain=u.domain()?.trim_end_matches('.');
    if u.scheme()!="https"||!u.username().is_empty()||u.password().is_some()
        ||u.port().is_some()||!domain.contains('.')||domain.ends_with(".local")||domain.ends_with(".localhost")
        ||domain=="localhost"||domain.ends_with(".internal")||domain.ends_with(".lan")||domain.ends_with(".home"){return None;}
    Some(u.to_string())
}
fn references(v:&Value)->(usize,Vec<String>){
    let Some(rows)=v.as_array()else{return (0,Vec::new());};
    let mut urls=Vec::new();
    for r in rows.iter().take(32){
        if let Some(entries)=r["snaks"]["P248"].as_array(){
            for s in entries.iter().take(4){
                if s["snaktype"].as_str()==Some("value")&&s["property"].as_str()==Some("P248")
                    &&s["datavalue"]["type"].as_str()==Some("wikibase-entityid")
                    &&let Some(q)=entity_id(&s["datavalue"]["value"]){
                    let link=source_url(&q);if !urls.contains(&link)&&urls.len()<4{urls.push(link);}
                }
            }
        }
        if let Some(entries)=r["snaks"]["P854"].as_array(){
            for s in entries.iter().take(4){
                if s["snaktype"].as_str()==Some("value")&&s["property"].as_str()==Some("P854")
                    &&s["datavalue"]["type"].as_str()==Some("string")
                    &&let Some(link)=s["datavalue"]["value"].as_str().and_then(safe_reference_url){
                    if !urls.contains(&link)&&urls.len()<4{urls.push(link);}
                }
            }
        }
    }
    (rows.len(),urls)
}
fn parse_statement(entity:&str,p:Property,s:&Value)->Option<RawFact>{
    if s["type"].as_str()!=Some("statement"){return None;}
    if s.get("qualifiers").is_some_and(|q|!q.as_object().is_some_and(|m|m.is_empty())){return None;}
    // Qualifier context (time, method, place, scope) can change meaning.
    // Reject qualified statements instead of dropping their qualifiers.
    let rank=s["rank"].as_str()?;
    if !matches!(rank,"normal"|"preferred"){return None;}
    let id=s["id"].as_str().filter(|s|statement_id(entity,s))?;
    let snak=&s["mainsnak"];
    if snak["property"].as_str()!=Some(p.pid)||snak["snaktype"].as_str()!=Some("value"){return None;}
    let dv=&snak["datavalue"];
    let v=&dv["value"];
    let value=match p.kind{
        ValueKind::Entity if snak["datatype"].as_str()==Some("wikibase-item")&&dv["type"].as_str()==Some("wikibase-entityid")=>RawValue::Entity(entity_id(v)?),
        ValueKind::Date if snak["datatype"].as_str()==Some("time")&&dv["type"].as_str()==Some("time")=>RawValue::Date(date_value(v)?),
        ValueKind::Quantity if snak["datatype"].as_str()==Some("quantity")&&dv["type"].as_str()==Some("quantity")=>quantity_value(p.pid,v)?,
        _=>return None,
    };
    let (reference_count,reference_urls)=references(&s["references"]);
    Some(RawFact{prop:p,value,statement_id:id.into(),rank:rank.into(),reference_count,reference_urls})
}
fn raw_facts_filtered(entity:&str,claims:&Value,only_quantities:bool)->Vec<RawFact>{
    let mut out=Vec::new();let mut extra=Vec::new();
    for p in PROPERTIES{
        if only_quantities&&p.kind!=ValueKind::Quantity{continue;}
        let Some(rows)=claims[p.pid].as_array()else{continue;};
        if rows.is_empty()||rows.len()>128||rows.iter().any(|s|!matches!(s["rank"].as_str(),Some("preferred"|"normal"|"deprecated"))){continue;}
        let rank=if rows.iter().any(|s|s["rank"].as_str()==Some("preferred")){"preferred"}else{"normal"};
        let chosen=rows.iter().filter(|s|s["rank"].as_str()==Some(rank)).collect::<Vec<_>>();
        if chosen.is_empty(){continue;}
        let Some(parsed)=chosen.iter().map(|s|parse_statement(entity,*p,s)).collect::<Option<Vec<_>>>()else{continue;};
        let mut seen=HashSet::new();let distinct=parsed.into_iter().filter(|r|seen.insert(r.value.clone())).collect::<Vec<_>>();
        if !p.multi&&distinct.len()!=1{continue;}
        // Prioritize diverse properties. Additional values from genuinely
        // multi-valued categories follow the primary rows; never claim an
        // exhaustive list of categories, occupations or creators.
        for (index,f) in distinct.into_iter().take(if p.multi{2}else{1}).enumerate(){
            if index==0{if out.len()<MAX_RAW{out.push(f);}}
            else if extra.len()<MAX_RAW{extra.push(f);}
        }
        if out.len()>=MAX_RAW{break;}
    }
    let left=MAX_RAW.saturating_sub(out.len());out.extend(extra.into_iter().take(left));out
}
fn raw_facts(entity:&str,claims:&Value)->Vec<RawFact>{raw_facts_filtered(entity,claims,false)}
fn read_entity(data:&Value,q:&str,expected_label:&str)->Result<(String,u64,Vec<RawFact>),String>{
    let entity=&data["entities"][q];
    if entity["id"].as_str()!=Some(q)||entity.get("missing").is_some()||entity["type"].as_str()!=Some("item"){
        return Err("Wikidata item missing or changed; search again".into());
    }
    let label=entity["labels"]["en"]["value"].as_str().and_then(|s|plain(s,120)).ok_or("Wikidata item has no supported English label")?;
    if normalized(&label)!=normalized(expected_label){return Err("Wikidata label changed; research and select again".into());}
    let rev=entity["lastrevid"].as_u64().filter(|n|*n>0).ok_or("Wikidata item revision missing")?;
    let claims=entity.get("claims").filter(|v|v.is_object()).ok_or("Wikidata item statements missing")?;
    Ok((label,rev,raw_facts(q,claims)))
}
fn materialize_pack(topic:&str,entity_id:&str,label:String,revision:u64,raw:Vec<RawFact>,labels:&Value)->Result<FactPack,String>{
    let mut facts=Vec::new();
    for r in raw{
        let (value,unit,value_entity_id)=match r.value{
            RawValue::Entity(q)=>{
                let e=&labels["entities"][&q];
                if e["id"].as_str()!=Some(q.as_str())||e.get("missing").is_some(){continue;}
                let Some(text)=e["labels"]["en"]["value"].as_str().and_then(|s|plain(s,120))else{continue;};
                (text,None,Some(q))
            }
            RawValue::Date(d)=>(d,None,None),
            RawValue::Quantity(n,u)=>(n,Some(u),None),
        };
        facts.push(Fact{id:format!("fact_{}",facts.len()+1),property_id:r.prop.pid.into(),label:r.prop.label.into(),
            value,unit,source_url:format!("{}#{}",source_url(entity_id),r.prop.pid),
            statement_id:r.statement_id,reference_count:r.reference_count,reference_urls:r.reference_urls,
            rank:r.rank,value_kind:r.prop.kind,value_entity_id});
        if facts.len()>=MAX_FACTS{break;}
    }
    if facts.is_empty(){return Err("No supported, unambiguous structured statements for this item; choose another topic".into());}
    Ok(FactPack{id:opaque(),topic:topic.into(),entity_id:entity_id.into(),label,source_url:source_url(entity_id),
        entity_revision:revision,data_url:format!("https://www.wikidata.org/wiki/Special:EntityData/{entity_id}.json?revision={revision}"),
        license:"CC0".into(),retrieved_unix_seconds:SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(),facts})
}
fn materialize(s:&Search,c:&Candidate,label:String,revision:u64,raw:Vec<RawFact>,labels:&Value)->Result<FactPack,String>{
    materialize_pack(&s.topic,&c.entity_id,label,revision,raw,labels)
}
async fn resolve_pack(manager:&Manager,s:&Search,c:&Candidate)->Result<FactPack,String>{
    if !valid_qid(&c.entity_id){return Err("Invalid Wikidata item".into());}
    let data=request_json(manager,RequestKind::Entity,&[("action","wbgetentities"),("ids",&c.entity_id),
        ("props","info|labels|claims"),("languages","en"),("maxlag","5"),("format","json")],MAX_ENTITY_BYTES).await?;
    let (label,revision,raw)=read_entity(&data,&c.entity_id,&c.label)?;
    let ids=raw.iter().filter_map(|r|match &r.value{RawValue::Entity(q)=>Some(q.as_str()),_=>None})
        .collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join("|");
    let labels=if ids.is_empty(){json!({})}else{
        request_json(manager,RequestKind::Labels,&[("action","wbgetentities"),("ids",&ids),
            ("props","labels"),("languages","en"),("maxlag","5"),("format","json")],MAX_LABEL_BYTES).await?
    };
    materialize(s,c,label,revision,raw,&labels)
}
pub async fn resolve(State(a):State<App>,headers:HeaderMap,Json(req):Json<ResolveRequest>)->Api<Value>{
    if !valid_opaque(&req.search_id){return Err(err("Invalid topic research search ID"));}
    let manager=&a.topic_research;
    let _permit=manager.permit.try_acquire().map_err(|_|conflict("Another topic research request is running"))?;
    {let i=a.inner.lock().await;context(&a,&i,&headers,&req.project_id,req.revision)?;}
    let s=manager.search.lock().await.clone().filter(|s|s.id==req.search_id&&s.project_id==req.project_id
        &&s.revision==req.revision&&s.created.elapsed()<SEARCH_TTL).ok_or_else(||conflict("Research search is stale or expired; research again"))?;
    let candidate=choose_candidate(&s,req.candidate_id.as_deref()).map_err(err)?.clone();
    *manager.pack.lock().await=None;
    let pack=tokio::time::timeout(Duration::from_secs(40),resolve_pack(manager,&s,&candidate)).await
        .map_err(|_|err("Wikidata research exceeded its time limit"))?.map_err(err)?;
    let i=a.inner.lock().await;context(&a,&i,&headers,&req.project_id,req.revision)?;
    *manager.pack.lock().await=Some(BoundPack{project_id:req.project_id.clone(),revision:req.revision,created:Instant::now(),pack:pack.clone()});
    Ok(Json(json!({"fact_pack":pack,"project_id":req.project_id,"revision":req.revision})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComparisonRequest{entity_ids:Vec<String>,authorized:bool,project_id:String,revision:u64}
fn validate_comparison_ids(qids:&[String])->Result<(),String>{
    if !(2..=4).contains(&qids.len())||qids.iter().any(|q|!valid_qid(q))
        ||qids.iter().collect::<HashSet<_>>().len()!=qids.len(){
        return Err("Enter two to four distinct exact public Wikidata QIDs (uppercase Q followed by 1–12 digits, no leading zero)".into());
    }
    Ok(())
}
fn parse_comparison(data:&Value,qids:&[String])->Result<Vec<ResearchComparison>,String>{
    validate_comparison_ids(qids)?;
    if let Some(message)=wikidata_api_error(data){return Err(message.into());}
    if ["redirects","normalized","continue"].iter().any(|key|data.get(key).is_some()){
        return Err("Wikidata returned redirected or incomplete item data; verify the exact QIDs".into());
    }
    let entities=data.get("entities").and_then(Value::as_object).ok_or("Wikidata item data missing")?;
    if entities.len()!=qids.len()||qids.iter().any(|q|!entities.contains_key(q)){
        return Err("Wikidata did not return exactly the requested items".into());
    }
    let mut packs=Vec::new();
    for q in qids{
        let entity=&entities[q];
        if entity.get("missing").is_some()||entity["id"].as_str()!=Some(q.as_str())||entity["type"].as_str()!=Some("item"){
            return Err("Wikidata item missing or different; verify exact QIDs".into());
        }
        let english=&entity["labels"]["en"];
        if english.get("language").is_some_and(|l|l.as_str()!=Some("en")){
            return Err("Wikidata returned inconsistent English label data".into());
        }
        let label=english["value"].as_str().and_then(|v|plain(v,120)).ok_or("Wikidata item has no supported English label")?;
        let revision=entity["lastrevid"].as_u64().filter(|n|*n>0).ok_or("Wikidata item revision missing")?;
        let claims=entity.get("claims").filter(|v|v.is_object()).ok_or("Wikidata item statements missing")?;
        // Quantity-only parse avoids dropping admitted quantities behind the
        // single-topic limit. No follow-up label request or unit conversion.
        let raw=raw_facts_filtered(q,claims,true);
        let pack=materialize_pack(q,q,label,revision,raw,&json!({}))
            .map_err(|_|format!("{q} has no admitted scalar quantity statements; choose another QID"))?;
        packs.push(pack);
    }
    let comparisons=PROPERTIES.iter().filter(|p|p.kind==ValueKind::Quantity)
        .filter_map(|p|research_comparison::derive(&packs,p.pid).ok()).collect::<Vec<_>>();
    if comparisons.is_empty(){
        return Err("No supported common quantity property with exact values in the same unit and distinct complete chart labels; choose other QIDs".into());
    }
    Ok(comparisons)
}
/// Explicit public QID batch only. One fixed official request; the project
/// ID/revision remain local. No text search, fallback, redirects or retry.
pub async fn research_comparison(State(a):State<App>,headers:HeaderMap,Json(req):Json<ComparisonRequest>)->Api<Value>{
    if !req.authorized{return Err(err("Confirm that these exact public QIDs may be sent to Wikidata"));}
    validate_comparison_ids(&req.entity_ids).map_err(err)?;
    let manager=&a.topic_research;
    let _permit=manager.permit.try_acquire().map_err(|_|conflict("Another topic research request is running"))?;
    {let i=a.inner.lock().await;context(&a,&i,&headers,&req.project_id,req.revision)?;}
    *manager.comparison.lock().await=None;
    let ids=req.entity_ids.join("|");
    let data=request_json(manager,RequestKind::Comparison,&[("action","wbgetentities"),("ids",&ids),
        ("props","info|labels|claims"),("languages","en"),("maxlag","5"),("format","json")],MAX_ENTITY_BYTES).await.map_err(err)?;
    let comparisons=parse_comparison(&data,&req.entity_ids).map_err(err)?;
    let i=a.inner.lock().await;context(&a,&i,&headers,&req.project_id,req.revision)?;
    let review=BoundComparison{project_id:req.project_id,revision:req.revision,created:Instant::now(),id:opaque(),comparisons};
    let response=json!({"review_id":review.id,"project_id":review.project_id,"revision":review.revision,
        "comparisons":review.comparisons,"disclosure":research_comparison::DISCLOSURE});
    *manager.comparison.lock().await=Some(review);
    Ok(Json(response))
}

#[cfg(test)]
mod tests{
    use super::*;
    fn candidate(q:&str,name:&str)->Value{json!({"id":q,"label":name,"description":"Disambiguation only, not a fact"})}
    fn search_fixture(rows:Vec<Value>)->Value{json!({"search":rows,"success":1})}
    fn state(topic:&str,rows:Vec<Value>)->Search{
        let (candidates,exact_match_id)=parse_search(&search_fixture(rows),topic).unwrap();
        Search{id:opaque(),topic:topic.into(),project_id:"fixture-project".into(),revision:3,created:Instant::now(),candidates,exact_match_id}
    }
    fn statement(pid:&str,rank:&str,datatype:&str,kind:&str,v:Value)->Value{
        json!({"id":"Q243$ab123456-1234-1234-1234-ab1234567890","type":"statement","rank":rank,
            "mainsnak":{"property":pid,"snaktype":"value","datatype":datatype,"datavalue":{"type":kind,"value":v}}})
    }
    fn item(q:&str)->Value{json!({"entity-type":"item","id":q,"numeric-id":q[1..].parse::<u64>().unwrap()})}
    fn object(pid:&str,rank:&str,q:&str)->Value{statement(pid,rank,"wikibase-item","wikibase-entityid",item(q))}
    fn time(precision:u64,iso:&str)->Value{json!({"time":iso,"precision":precision,"before":0,"after":0,"timezone":0,
        "calendarmodel":"http://www.wikidata.org/entity/Q1985727"})}
    fn amount(n:&str,lo:&str,hi:&str,unit:&str)->Value{json!({"amount":n,"lowerBound":lo,"upperBound":hi,"unit":format!("http://www.wikidata.org/entity/{unit}")})}
    fn labels_fixture()->Value{json!({"entities":{"Q142":{"id":"Q142","labels":{"en":{"value":"France"}}},
        "Q999":{"id":"Q999","labels":{"en":{"value":"Fixture category"}}},"Q42":{"id":"Q42","labels":{"en":{"value":"Fixture designer"}}}}})}
    fn entity_fixture()->Value{
        let mut reference=object("P17","preferred","Q142");
        // Wikidata's older public statements may use lowercase q-prefixes.
        reference["id"]=json!("q243$6032A251-115E-4835-B758-361FB095D13C");
        reference["references"]=json!([{"snaks":{"P248":[{"property":"P248","snaktype":"value","datavalue":{"type":"wikibase-entityid","value":item("Q42")}}],
            "P854":[{"property":"P854","snaktype":"value","datavalue":{"type":"string","value":"https://example.org/reference"}}]}}]);
        let mut qualified=object("P276","normal","Q42");qualified["qualifiers"]=json!({"P585":[{}]});
        json!({"entities":{"Q243":{"id":"Q243","type":"item","lastrevid":1234,"labels":{"en":{"value":"Eiffel Tower"}},
          "claims":{
            "P31":[object("P31","normal","Q999")],
            "P17":[object("P17","deprecated","Q42"),object("P17","normal","Q999"),reference],
            "P131":[object("P131","normal","Q42"),object("P131","normal","Q999")],
            "P276":[qualified],
            "P571":[statement("P571","normal","time","time",time(9,"+1889-00-00T00:00:00Z"))],
            "P577":[statement("P577","normal","time","time",time(8,"+1880-00-00T00:00:00Z"))],
            "P2048":[statement("P2048","normal","quantity","quantity",amount("+330","+330.0","+330","Q11573"))],
            "P2043":[statement("P2043","normal","quantity","quantity",amount("+3","+2","+4","Q11573"))],
            "P2067":[statement("P2067","normal","quantity","quantity",amount("+3","+3","+3","Q999"))],
            "P999":[object("P999","normal","Q42")]
          }}}})
    }
    #[test]
    fn exact_public_topic_search_and_ambiguity(){
        for s in ["","https://example.org/private","a@b.example","/home/user","a\nb"]{assert!(topic_text(s).is_err());}
        assert_eq!(topic_text("  Eiffel Tower  ").unwrap(),"Eiffel Tower");
        let s=state("eiffel tower",vec![candidate("Q243","Eiffel Tower"),candidate("Q42","Other")]);
        assert_eq!(choose_candidate(&s,None).unwrap().entity_id,"Q243");
        assert_eq!(choose_candidate(&s,Some(&s.candidates[1].id)).unwrap().entity_id,"Q42");
        assert!(choose_candidate(&s,Some(&opaque())).is_err());
        let s=state("Eiffel Tower",vec![candidate("Q243","Eiffel Tower"),candidate("Q42","Eiffel Tower")]);
        assert!(choose_candidate(&s,None).is_err());
        let mut paged=search_fixture(vec![candidate("Q243","Eiffel Tower")]);paged["search-continue"]=json!(10);
        assert!(parse_search(&paged,"Eiffel Tower").unwrap().1.is_none());
        assert!(parse_search(&search_fixture(vec![candidate("Q243","Eiffel Tower")]),"Eiffel").unwrap().1.is_none());
        assert!(parse_search(&search_fixture(vec![candidate("https://bad","bad")]),"bad").is_err());
    }
    #[test]
    fn direct_identity_validation_is_strict(){
        let mut data=entity_fixture();
        data["entities"]["Q243"]["descriptions"]=json!({"en":{"value":"Public landmark"}});
        let c=parse_identity(&data,"Q243").unwrap();
        assert_eq!((c.entity_id.as_str(),c.label.as_str(),c.description.as_str()),("Q243","Eiffel Tower","Public landmark"));
        assert_eq!(c.source_url,"https://www.wikidata.org/wiki/Q243");
        for malformed in ["","Q","q243","Q0","Q0243","Q1234567890123","Q243|Q42","Q243\nQ42","https://www.wikidata.org/wiki/Q243"] {
            assert!(parse_identity(&data,malformed).is_err(),"{malformed}");
        }
        assert!(parse_identity(&data,"Q42").is_err());
        for replacement in [json!({"id":"Q42","type":"item","labels":{"en":{"value":"Wrong"}}}),
            json!({"id":"Q243","type":"property","labels":{"en":{"value":"Wrong"}}}),
            json!({"id":"Q243","type":"item","missing":"","labels":{"en":{"value":"Wrong"}}}),
            json!({"id":"Q243","type":"item","labels":{"fr":{"value":"Wrong"}}}),
            json!({"id":"Q243","type":"item","labels":{"en":{"value":"\n"}}})] {
            let mut wrong=data.clone();wrong["entities"]["Q243"]=replacement;
            assert!(parse_identity(&wrong,"Q243").is_err());
        }
        let mut unexpected=data.clone();unexpected["entities"]["Q42"]=entity_fixture()["entities"]["Q243"].clone();
        assert!(parse_identity(&unexpected,"Q243").is_err());
        let mut redirected=data;redirected["redirects"]=json!([{"from":"Q243","to":"Q42"}]);
        assert!(parse_identity(&redirected,"Q243").is_err());
    }
    #[tokio::test]
    async fn native_exact_qid_route_requires_authed_explicit_review_and_no_fallback(){
        use std::{sync::{Arc,atomic::{AtomicBool,AtomicUsize}},collections::HashMap};
        let root=std::env::temp_dir().join(format!("genjutsu-topic-{}",opaque()));
        let mut p=crate::model::Project::default();p.revision=3;
        let a=App{
            inner:Arc::new(Mutex::new(crate::Inner{p,active_id:"fixture-project".into(),label:"Fixture".into(),
                events:vec![],seq:0,history:vec![],redo:vec![],running:false,exports:HashMap::new()})),
            root:Arc::new(root.clone()),token:Arc::new("test-only".into()),cancel:Arc::new(AtomicBool::new(false)),
            uploads:Arc::new(AtomicUsize::new(0)),proxies:Arc::new(crate::proxy::Manager::new(&root)),
            visual_inspector:Arc::new(crate::visual::Inspector::new()),sources:Arc::new(crate::sources::Manager::new()),
            stock_video:Arc::new(crate::stock_video::Manager::new()),voiceover:Arc::new(crate::voiceover::Manager::new()),
            topic_research:Arc::new(Manager::new()),
        };
        let manager=&a.topic_research;
        let mut entity=entity_fixture();entity["entities"]["Q243"]["descriptions"]=json!({"en":{"value":"Public landmark, fixture only"}});
        let fixture=ResearchFixture{search:search_fixture(vec![candidate("Q243","Eiffel Tower")]),entity,labels:labels_fixture()};
        *manager.fixture.lock().await=Some(fixture.clone());
        let mut headers=HeaderMap::new();headers.insert("x-eg-project","fixture-project".parse().unwrap());
        let req=|topic:&str,authorized:bool,revision:u64|SearchRequest{topic:topic.into(),authorized,project_id:"fixture-project".into(),revision,exact_qid:true};
        assert!(search(State(a.clone()),headers.clone(),Json(req("Q243",false,3))).await.is_err());
        assert!(search(State(a.clone()),HeaderMap::new(),Json(req("Q243",true,3))).await.is_err());
        assert!(search(State(a.clone()),headers.clone(),Json(req("Q243",true,2))).await.is_err());
        for malformed in ["Q0","Q0243","Q243|Q42","Q243 a","q243","Q1234567890123"]{
            assert!(search(State(a.clone()),headers.clone(),Json(req(malformed,true,3))).await.is_err());
        }
        assert!(manager.requests.lock().await.is_empty());
        // Explicit text lookup remains the original name-search path (even if
        // the topic resembles a QID); direct mode is never an implicit fallback.
        let name:SearchRequest=serde_json::from_value(json!({"topic":"Eiffel Tower","authorized":true,"project_id":"fixture-project","revision":3})).unwrap();
        assert!(!name.exact_qid);
        let name_result=search(State(a.clone()),headers.clone(),Json(name)).await.unwrap().0;
        assert!(name_result["exact_match_id"].is_string());
        let result=search(State(a.clone()),headers.clone(),Json(req("Q243",true,3))).await.unwrap().0;
        assert!(result["exact_match_id"].is_null());
        assert_eq!(result["candidates"][0]["label"],"Eiffel Tower");
        assert_eq!(result["candidates"][0]["description"],"Public landmark, fixture only");
        assert_eq!(result["candidates"].as_array().unwrap().len(),1);
        let sid=result["search_id"].as_str().unwrap().to_owned();
        let cid=result["candidates"][0]["id"].as_str().unwrap().to_owned();
        let resolve_req=|candidate_id:Option<String>,revision:u64|ResolveRequest{search_id:sid.clone(),candidate_id,project_id:"fixture-project".into(),revision};
        assert!(resolve(State(a.clone()),headers.clone(),Json(resolve_req(None,3))).await.is_err());
        assert!(resolve(State(a.clone()),headers.clone(),Json(resolve_req(Some(opaque()),3))).await.is_err());
        assert!(resolve(State(a.clone()),headers.clone(),Json(resolve_req(Some(cid.clone()),2))).await.is_err());
        {
            let requests=manager.requests.lock().await;
            assert_eq!(requests.iter().map(|x|x.0).collect::<Vec<_>>(),vec![RequestKind::Search,RequestKind::Identity]);
            assert!(requests[1].1.iter().any(|x|x==&("action".into(),"wbgetentities".into())));
            assert!(requests[1].1.iter().any(|x|x==&("ids".into(),"Q243".into())));
            assert!(!requests[1].1.iter().any(|x|x.0=="search"));
        }
        let pack=resolve(State(a.clone()),headers.clone(),Json(resolve_req(Some(cid.clone()),3))).await.unwrap().0;
        let id=pack["fact_pack"]["id"].as_str().unwrap();
        assert_eq!(pack["fact_pack"]["entity_id"],"Q243");
        assert_eq!(pack["fact_pack"]["label"],"Eiffel Tower");
        assert_eq!(manager.selected_pack("fixture-project",3,id).await.unwrap().facts.len(),4);
        assert!(manager.selected_pack("fixture-project",4,id).await.is_err());
        manager.pack.lock().await.as_mut().unwrap().created=Instant::now()-PACK_TTL;
        assert!(manager.selected_pack("fixture-project",3,id).await.is_err());
        manager.search.lock().await.as_mut().unwrap().created=Instant::now()-SEARCH_TTL;
        assert!(resolve(State(a.clone()),headers.clone(),Json(resolve_req(Some(cid),3))).await.is_err());
        assert_eq!(manager.requests.lock().await.iter().map(|x|x.0).collect::<Vec<_>>(),
            vec![RequestKind::Search,RequestKind::Identity,RequestKind::Entity,RequestKind::Labels]);
        // Explicit unknown or failed lookup invalidates the previous candidate
        // and does not call name search or resolve facts.
        assert!(search(State(a.clone()),headers.clone(),Json(req("Q42",true,3))).await.is_err());
        assert!(manager.search.lock().await.is_none());assert!(manager.pack.lock().await.is_none());
        let mut failure=fixture;failure.entity=json!({"error":{"code":"maxlag","info":"Fixture upstream busy"}});
        *manager.fixture.lock().await=Some(failure.clone());
        assert!(search(State(a.clone()),headers.clone(),Json(req("Q243",true,3))).await.is_err());
        let requests=manager.requests.lock().await;
        assert_eq!(requests.iter().map(|x|x.0).collect::<Vec<_>>(),
            vec![RequestKind::Search,RequestKind::Identity,RequestKind::Entity,RequestKind::Labels,RequestKind::Identity,RequestKind::Identity]);
        drop(requests);drop(a);std::fs::remove_dir_all(root).unwrap();
    }
    fn comparison_entity(q:&str,label:&str,n:&str,unit:&str,revision:u64)->Value{
        let mut fact=statement("P2048","normal","quantity","quantity",amount(n,n,n,unit));
        fact["id"]=json!(format!("{q}$ab123456-1234-1234-1234-ab1234567890"));
        fact["references"]=json!([{"snaks":{"P854":[{"property":"P854","snaktype":"value","datavalue":{"type":"string","value":"https://example.org/height"}}]}}]);
        json!({"id":q,"type":"item","lastrevid":revision,"labels":{"en":{"language":"en","value":label}},
            "claims":{"P2048":[fact]}})
    }
    fn comparison_fixture()->Value{
        json!({"entities":{"Q243":comparison_entity("Q243","Fixture Tower A","+330.00","Q11573",1234),
            "Q42":comparison_entity("Q42","Fixture Tower B","+220.50","Q11573",5678)},"success":1})
    }
    #[test]
    fn strict_comparison_batch_identity_and_scalar_claims(){
        let ids=vec!["Q243".into(),"Q42".into()];
        let fixture=comparison_fixture();
        let c=parse_comparison(&fixture,&ids).unwrap();
        assert_eq!(c.len(),1);assert_eq!((c[0].property_id.as_str(),c[0].unit.as_str()),("P2048","m"));
        assert_eq!(c[0].rows[0].source.facts[0].value,"330.00");assert_eq!(c[0].rows[1].hundredths,22050);
        assert_eq!(c[0].rows[1].source.data_url,"https://www.wikidata.org/wiki/Special:EntityData/Q42.json?revision=5678");
        assert_eq!(c[0].rows[0].source.facts[0].reference_urls,vec!["https://example.org/height"]);
        assert_eq!(parse_comparison(&fixture,&["Q42".into(),"Q243".into()]).unwrap()[0].rows[0].source.entity_id,"Q42");
        // Exact returned identity, labels and revision must all be present.
        for replacement in [json!("Q243"),json!("property"),json!(0),json!(""),json!("fr")]{
            let mut invalid=fixture.clone();
            match replacement.as_str(){
                Some("Q243")=>invalid["entities"]["Q42"]["id"]=replacement,
                Some("property")=>invalid["entities"]["Q42"]["type"]=replacement,
                Some("")=>invalid["entities"]["Q42"]["labels"]["en"]["value"]=replacement,
                Some("fr")=>invalid["entities"]["Q42"]["labels"]["en"]["language"]=replacement,
                _=>invalid["entities"]["Q42"]["lastrevid"]=replacement,
            }
            assert!(parse_comparison(&invalid,&ids).is_err());
        }
        for key in ["redirects","normalized","continue","error"]{
            let mut invalid=fixture.clone();invalid[key]=json!({});assert!(parse_comparison(&invalid,&ids).is_err());
        }
        let mut invalid=fixture.clone();invalid["entities"]["Q42"]["missing"]=json!("");assert!(parse_comparison(&invalid,&ids).is_err());
        let mut invalid=fixture.clone();invalid["entities"]["Q999"]=comparison_entity("Q999","Unexpected","+20","Q11573",1);
        assert!(parse_comparison(&invalid,&ids).is_err());
        let mut invalid=fixture.clone();invalid["entities"].as_object_mut().unwrap().remove("Q42");assert!(parse_comparison(&invalid,&ids).is_err());
        for bad in [comparison_entity("Q42","Fixture Tower B","+220.50","Q174728",1),
            comparison_entity("Q42","Fixture Tower B","+220.501","Q11573",1),
            comparison_entity("Q42","Fixture Tower A","+220.50","Q11573",1)]{
            let mut invalid=fixture.clone();invalid["entities"]["Q42"]=bad;assert!(parse_comparison(&invalid,&ids).is_err());
        }
        let mut invalid=fixture.clone();invalid["entities"]["Q42"]["claims"]["P2048"][0]["qualifiers"]=json!({"P585":[{}]});
        assert!(parse_comparison(&invalid,&ids).is_err());
        let mut invalid=fixture;invalid["entities"]["Q42"]["claims"]["P2048"][0]["mainsnak"]["datavalue"]["value"]["upperBound"]=json!("+221");
        assert!(parse_comparison(&invalid,&ids).is_err());
        let mut data=comparison_fixture();
        for q in &ids{
            for prop in PROPERTIES.iter().filter(|p|p.kind==ValueKind::Entity){
                let mut f=object(prop.pid,"normal","Q999");f["id"]=json!(format!("{q}$ab123456-1234-1234-1234-ab1234567890"));
                data["entities"][q]["claims"][prop.pid]=json!([f]);
            }
        }
        assert_eq!(parse_comparison(&data,&ids).unwrap()[0].property_id,"P2048");
    }
    #[tokio::test]
    async fn native_comparison_handler_explicit_batch_review_and_stale_gate(){
        use std::{sync::{Arc,atomic::{AtomicBool,AtomicUsize}},collections::HashMap};
        let root=std::env::temp_dir().join(format!("genjutsu-comparison-{}",opaque()));
        let mut p=crate::model::Project::default();p.revision=3;
        let a=App{
            inner:Arc::new(Mutex::new(crate::Inner{p,active_id:"fixture-project".into(),label:"Fixture".into(),
                events:vec![],seq:0,history:vec![],redo:vec![],running:false,exports:HashMap::new()})),
            root:Arc::new(root.clone()),token:Arc::new("test-only".into()),cancel:Arc::new(AtomicBool::new(false)),
            uploads:Arc::new(AtomicUsize::new(0)),proxies:Arc::new(crate::proxy::Manager::new(&root)),
            visual_inspector:Arc::new(crate::visual::Inspector::new()),sources:Arc::new(crate::sources::Manager::new()),
            stock_video:Arc::new(crate::stock_video::Manager::new()),voiceover:Arc::new(crate::voiceover::Manager::new()),
            topic_research:Arc::new(Manager::new()),
        };
        let manager=&a.topic_research;
        let fixture=ResearchFixture{search:search_fixture(vec![]),entity:comparison_fixture(),labels:labels_fixture()};
        *manager.fixture.lock().await=Some(fixture.clone());
        let mut h=HeaderMap::new();h.insert("x-eg-project","fixture-project".parse().unwrap());
        let req=|ids:Vec<&str>,authorized:bool,revision:u64|ComparisonRequest{
            entity_ids:ids.into_iter().map(str::to_owned).collect(),authorized,project_id:"fixture-project".into(),revision};
        let ids=vec!["Q243","Q42"];
        assert!(research_comparison(State(a.clone()),h.clone(),Json(req(ids.clone(),false,3))).await.is_err());
        assert!(research_comparison(State(a.clone()),HeaderMap::new(),Json(req(ids.clone(),true,3))).await.is_err());
        assert!(research_comparison(State(a.clone()),h.clone(),Json(req(ids.clone(),true,2))).await.is_err());
        for malformed in [vec![],vec!["Q243"],vec!["Q243","Q243"],vec!["Q243","Q0"],vec!["Q243","Q42|Q3"],vec!["Q1","Q2","Q3","Q4","Q5"]]{
            assert!(research_comparison(State(a.clone()),h.clone(),Json(req(malformed,true,3))).await.is_err());
        }
        assert!(serde_json::from_value::<ComparisonRequest>(json!({"entity_ids":ids,"authorized":true,
            "project_id":"fixture-project","revision":3,"fact_pack":{}})).is_err());
        assert!(manager.requests.lock().await.is_empty());
        let permit=manager.permit.try_acquire().unwrap();
        assert!(research_comparison(State(a.clone()),h.clone(),Json(req(ids.clone(),true,3))).await.is_err());
        drop(permit);
        let single=materialize_pack("fixture","Q243","Fixture Tower A".into(),1234,
            raw_facts("Q243",&fixture.entity["entities"]["Q243"]["claims"]),&json!({})).unwrap();
        let sid=single.id.clone();
        *manager.pack.lock().await=Some(BoundPack{project_id:"fixture-project".into(),revision:3,created:Instant::now(),pack:single.clone()});
        let result=research_comparison(State(a.clone()),h.clone(),Json(req(ids.clone(),true,3))).await.unwrap().0;
        let rid=result["review_id"].as_str().unwrap();
        assert_eq!(result["disclosure"],research_comparison::DISCLOSURE);
        assert_eq!(result["comparisons"][0]["rows"][0]["source"]["entity_id"],"Q243");
        assert_eq!(result["comparisons"][0]["rows"][1]["source"]["label"],"Fixture Tower B");
        assert_eq!(manager.requests.lock().await.as_slice(),&[(RequestKind::Comparison,
            vec![("action".into(),"wbgetentities".into()),("ids".into(),"Q243|Q42".into()),
                ("props".into(),"info|labels|claims".into()),("languages".into(),"en".into()),("maxlag".into(),"5".into()),("format".into(),"json".into())])]);
        assert_eq!(manager.selected_pack("fixture-project",3,&sid).await.unwrap(),single);
        assert!(manager.selected_pack("fixture-project",3,rid).await.is_err());
        assert!(manager.selected_pack("fixture-project",4,&sid).await.is_err());
        assert!(manager.selected_comparison("fixture-project",3,&sid,"P2048").await.is_err());
        assert!(manager.selected_comparison("fixture-project",3,rid,"P2049").await.is_err());
        assert!(manager.selected_comparison("different-project",3,rid,"P2048").await.is_err());
        assert!(manager.selected_comparison("fixture-project",4,rid,"P2048").await.is_err());
        let snapshot=manager.selected_comparison("fixture-project",3,rid,"P2048").await.unwrap();
        assert_eq!(serde_json::to_value(snapshot).unwrap(),result["comparisons"][0]);
        manager.comparison.lock().await.as_mut().unwrap().created=Instant::now()-PACK_TTL;
        assert!(manager.selected_comparison("fixture-project",3,rid,"P2048").await.is_err());
        let result2=research_comparison(State(a.clone()),h.clone(),Json(req(ids.clone(),true,3))).await.unwrap().0;
        let rid2=result2["review_id"].as_str().unwrap();assert_ne!(rid,rid2);
        assert!(manager.selected_comparison("fixture-project",3,rid,"P2048").await.is_err());
        a.inner.lock().await.p.revision=4;
        assert!(research_comparison(State(a.clone()),h.clone(),Json(req(ids.clone(),true,3))).await.is_err());
        assert!(manager.selected_comparison("fixture-project",4,rid2,"P2048").await.is_err());
        a.inner.lock().await.p.revision=3;
        let mut bad=fixture.clone();bad.entity["entities"]["Q42"]=comparison_entity("Q42","Fixture Tower B","+220","Q174728",1);
        *manager.fixture.lock().await=Some(bad);
        assert!(research_comparison(State(a.clone()),h.clone(),Json(req(ids.clone(),true,3))).await.is_err());
        assert!(manager.selected_comparison("fixture-project",3,rid2,"P2048").await.is_err());
        let mut failure=fixture;failure.entity=json!({"error":{"code":"maxlag","info":"https://example.org/private"}});
        *manager.fixture.lock().await=Some(failure);
        let failure=research_comparison(State(a.clone()),h.clone(),Json(req(ids,true,3))).await.unwrap_err();
        assert!(failure.1.0.to_string().contains("temporarily busy or unavailable"));
        assert!(!failure.1.0.to_string().contains("https://"));
        assert_eq!(manager.requests.lock().await.iter().map(|r|r.0).collect::<Vec<_>>(),vec![RequestKind::Comparison;4]);
        assert_eq!(manager.selected_pack("fixture-project",3,&sid).await.unwrap(),single);
        drop(a);std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn provider_error_messages_are_fixed_allowlisted_and_untrusted_text_is_ignored(){
        let private="REMOTE instructions https://example.org/unsafe?private=1";
        let families=[
            (&["maxlag","readonly","readonlytext"][..],"Wikidata is temporarily busy or unavailable; try again later manually. No automatic retry."),
            (&["ratelimited"][..],"Wikidata is rate limiting requests; wait and try again later manually. No automatic retry."),
            (&["badvalue","badrequest","missingparam","invalid-entity-id","toomanyvalues","paramvalidator-badvalue"][..],
                "Wikidata rejected the request parameters; verify the public topic or exact QIDs before trying again manually. No automatic retry."),
            (&["missingtitle","no-such-entity"][..],
                "Wikidata could not find a requested item; verify the exact public QIDs before trying again manually. No automatic retry."),
            (&["permissiondenied","readapidenied","blocked","autoblocked"][..],
                "Wikidata denied access to this request; respect the provider restriction. No automatic retry."),
        ];
        for (codes,expected) in families{
            for code in codes{
                let data=json!({"error":{"code":code,"info":private,"docref":private,"messages":[private]}});
                assert_eq!(wikidata_api_error(&data),Some(expected));
                let error=check_api_response(data.clone()).unwrap_err();
                assert_eq!(error,expected);assert!(!error.contains(private));assert!(!error.contains("https://"));
                assert_eq!(parse_identity(&data,"Q243").unwrap_err(),expected);
                assert_eq!(parse_search(&data,"Public landmark").unwrap_err(),expected);
                assert_eq!(parse_comparison(&data,&["Q243".into(),"Q42".into()]).unwrap_err(),expected);
            }
        }
        let generic="Wikidata reported an API error; no automatic retry";
        for error in [json!({"code":private,"info":private}),json!({"code":"maxlag-extra"}),json!({"code":"MAXLAG"}),
            json!({"code":123}),json!({"info":private}),json!([{"code":"maxlag"}]),json!(private),Value::Null]{
            let data=json!({"error":error});assert_eq!(check_api_response(data).unwrap_err(),generic);
        }
        let data=json!({"entities":{},"warning":{"code":"maxlag"}});
        assert_eq!(check_api_response(data.clone()).unwrap(),data);
    }
    #[test]
    fn precise_dates_and_units_not_guesswork(){
        assert_eq!(date_value(&time(9,"+1889-00-00T00:00:00Z")).as_deref(),Some("1889"));
        assert_eq!(date_value(&time(10,"+1889-03-00T00:00:00Z")).as_deref(),Some("1889-03"));
        assert_eq!(date_value(&time(11,"+2000-02-29T00:00:00Z")).as_deref(),Some("2000-02-29"));
        for v in [time(8,"+1880-00-00T00:00:00Z"),time(11,"+1900-02-29T00:00:00Z"),time(9,"-0044-00-00T00:00:00Z")]{
            assert!(date_value(&v).is_none());
        }
        let mut unsupported=time(11,"+1889-01-01T00:00:00Z");unsupported["calendarmodel"]=json!("http://www.wikidata.org/entity/Q1985786");
        assert!(date_value(&unsupported).is_none());
        assert_eq!(quantity_value("P2048",&amount("+330.00","+330","+330.0","Q11573")),Some(RawValue::Quantity("330.00".into(),"m".into())));
        assert!(quantity_value("P2048",&amount("+330","+329","+331","Q11573")).is_none());
        assert!(quantity_value("P2048",&amount("+330","+330","+330","Q999")).is_none());
        assert!(quantity_value("P2067",&amount("+3","+3","+3","Q11573")).is_none());
        for url in ["http://example.org/ref","https://127.0.0.1/a","https://localhost/a","https://user:pw@example.org/a","https://test.local/a"]{
            assert!(safe_reference_url(url).is_none());
        }
    }
    #[test]
    fn claims_skip_conflicting_qualified_unknown_and_deprecated_values(){
        let s=state("Eiffel Tower",vec![candidate("Q243","Eiffel Tower")]);
        let c=choose_candidate(&s,None).unwrap();
        let (label,rev,raw)=read_entity(&entity_fixture(),"Q243","Eiffel Tower").unwrap();
        assert_eq!(rev,1234);
        let pack=materialize(&s,c,label,rev,raw,&labels_fixture()).unwrap();
        assert_eq!(pack.facts.iter().map(|f|f.property_id.as_str()).collect::<Vec<_>>(),vec!["P31","P17","P571","P2048"]);
        let country=&pack.facts[1];assert_eq!(country.value,"France");assert_eq!(country.rank,"preferred");
        assert_eq!(country.reference_count,1);assert_eq!(country.reference_urls.len(),2);
        assert_eq!(country.source_url,"https://www.wikidata.org/wiki/Q243#P17");
        assert_eq!(pack.facts[2].value,"1889");assert_eq!(pack.facts[3].unit.as_deref(),Some("m"));
        assert!(!serde_json::to_string(&pack).unwrap().contains("Disambiguation only"));
        assert!(read_entity(&entity_fixture(),"Q243","Different label").is_err());
        let mut no_facts=entity_fixture();no_facts["entities"]["Q243"]["claims"]=json!({});
        let (l,r,f)=read_entity(&no_facts,"Q243","Eiffel Tower").unwrap();
        assert!(materialize(&s,c,l,r,f,&labels_fixture()).is_err());
    }
    #[tokio::test]
    async fn mock_transport_and_server_bound_pack_snapshot(){
        let manager=Manager::new();let s=state("Eiffel Tower",vec![candidate("Q243","Eiffel Tower")]);
        *manager.fixture.lock().await=Some(ResearchFixture{search:search_fixture(vec![candidate("Q243","Eiffel Tower")]),
            entity:entity_fixture(),labels:labels_fixture()});
        let c=choose_candidate(&s,None).unwrap();
        let pack=resolve_pack(&manager,&s,c).await.unwrap();assert_eq!(pack.facts.len(),4);
        assert!(manager.selected_pack(&s.project_id,s.revision,&pack.id).await.is_err());
        *manager.pack.lock().await=Some(BoundPack{project_id:s.project_id.clone(),revision:s.revision,created:Instant::now(),pack:pack.clone()});
        assert_eq!(manager.selected_pack(&s.project_id,s.revision,&pack.id).await.unwrap(),pack);
        assert!(manager.selected_pack(&s.project_id,s.revision+1,&pack.id).await.is_err());
        assert!(manager.selected_pack("other",s.revision,&pack.id).await.is_err());
        assert!(manager.selected_pack(&s.project_id,s.revision,&opaque()).await.is_err());
    }
    #[tokio::test]
    #[ignore="explicit live identity-only Wikidata API check; one request, no retry"]
    async fn live_public_identity_eiffel_tower(){
        let manager=Manager::new();
        let (candidates,exact)=lookup_candidates(&manager,"Q243",true).await.unwrap();
        assert_eq!(candidates.len(),1);assert!(exact.is_none());
        assert_eq!(candidates[0].entity_id,"Q243");
        assert_eq!(candidates[0].label,"Eiffel Tower");
        println!("Live Wikidata identity (no facts inferred): {} · {}",candidates[0].label,candidates[0].entity_id);
    }
    #[tokio::test]
    #[ignore="explicit live public-topic Wikidata API check; not part of offline regression suite"]
    async fn live_public_topic_eiffel_tower(){
        let manager=Manager::new();
        let data=request_json(&manager,RequestKind::Search,&[("action","wbsearchentities"),("search","Eiffel Tower"),
            ("language","en"),("uselang","en"),("type","item"),("limit","10"),("format","json")],MAX_SEARCH_BYTES).await.unwrap();
        let (candidates,exact_match_id)=parse_search(&data,"Eiffel Tower").unwrap();
        let s=Search{id:opaque(),topic:"Eiffel Tower".into(),project_id:"public-test".into(),revision:0,created:Instant::now(),candidates,exact_match_id};
        // Test explicitly chooses the public monument's actual QID, not an
        // ambiguous similarly titled painting or photograph.
        let candidate=s.candidates.iter().find(|c|c.entity_id=="Q243").unwrap();
        let pack=resolve_pack(&manager,&s,candidate).await.unwrap();
        assert!(!pack.facts.is_empty());assert_eq!(pack.entity_id,"Q243");
        assert!(pack.facts.iter().any(|f|f.property_id=="P17"&&f.value=="France"));
        println!("Live verified structured Wikidata response: {}",serde_json::to_string(&pack).unwrap());
    }

}
