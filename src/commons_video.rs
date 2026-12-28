//! Keyless, metadata-only Commons original video discovery.
//! The caller owns authorization, bounded HTTP and revision-bound review.
//! Never fetch any media here; no fallback host or arbitrary download URL.
//! API metadata is a conservative eligibility signal, not a proof of container
//! structure: recheck the exact candidate and inspect digest/tracks on import.
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const API: &str = "https://commons.wikimedia.org/w/api.php";
// Broader single-page discovery, still within the stock review cap and
// unchanged strict 1 MiB metadata limit. Never follow continuation tokens.
pub const MAX_RESULTS: usize = 10;
pub const MAX_METADATA_BYTES: usize = 1024 * 1024;
pub const MAX_VIDEO_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_DURATION: f64 = 30.;
pub const MAX_EDGE: u32 = 1920;
pub const MAX_PIXELS: u64 = 1920 * 1080;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommonsVideoCandidate {
    pub title: String,
    pub page_id: u64,
    pub original_url: String,
    pub page_url: String,
    pub sha1: String,
    pub size: u64,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub artist: String,
    pub license: String,
    pub license_url: String,
    pub attribution_required: bool,
}

fn base_url() -> Url {
    let mut u = Url::parse(API).expect("constant Commons API URL");
    u.query_pairs_mut()
        .append_pair("action", "query")
        .append_pair("format", "json")
        .append_pair("formatversion", "2")
        .append_pair("prop", "imageinfo")
        .append_pair("iiprop", "url|size|sha1|mime|mediatype|metadata|extmetadata")
        .append_pair("iilimit", "1")
        .append_pair("iiextmetadatafilter", "LicenseShortName|LicenseUrl|Artist|Attribution|Credit|AttributionRequired|Copyrighted|Restrictions")
        .append_pair("iiextmetadatalanguage", "en");
    u
}

/// One bounded, literal public topic; never URLs, user search operators,
/// paths, email addresses or private files. Caller must authorize transmission.
pub fn search_url(topic: &str) -> Result<String, String> {
    let topic = topic.trim();
    if topic.is_empty() || topic.len() > 640 || topic.chars().count() > 120
        || !topic.chars().any(char::is_alphanumeric)
        || topic.starts_with('-')
        || !topic.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '\'' | '’'))
        || topic.split_whitespace().any(|t| t.starts_with('-') || matches!(t, "OR" | "AND" | "NOT"))
    {
        return Err("Enter a short public topic name, not a URL, operator or file path".into());
    }
    let mut u = base_url();
    u.query_pairs_mut()
        .append_pair("generator", "search")
        .append_pair("gsrnamespace", "6")
        .append_pair("gsrlimit", &MAX_RESULTS.to_string())
        .append_pair("gsrsearch", &format!("{topic} filetype:video"));
    Ok(u.into())
}

/// Recheck one server-admitted page immediately before any authorized import;
/// do not use a client-provided URL or follow a redirect.
pub fn recheck_url(page_id: u64) -> Result<String, String> {
    recheck_urls(&[page_id])
}

pub fn recheck_urls(page_ids: &[u64]) -> Result<String, String> {
    if page_ids.is_empty() || page_ids.len() > 3 ||
        page_ids.iter().any(|id| *id == 0 || *id > i64::MAX as u64)
        || page_ids.iter().collect::<HashSet<_>>().len() != page_ids.len()
    {
        return Err("Invalid Commons page IDs".into());
    }
    let mut u = base_url();
    let ids=page_ids.iter().map(u64::to_string).collect::<Vec<_>>().join("|");
    u.query_pairs_mut().append_pair("pageids", &ids);
    Ok(u.into())
}

fn fields(value: &Value) -> Option<HashMap<&str, &Value>> {
    let mut result = HashMap::new();
    for x in value.as_array()? {
        let item = x.as_object()?;
        if item.len() != 2 { return None; }
        let k = item.get("name")?.as_str()?;
        if result.insert(k, item.get("value")?).is_some() { return None; }
    }
    Some(result)
}

fn same_dimensions(m: &HashMap<&str, &Value>, w: u32, h: u32) -> bool {
    m.get("resolution_x").and_then(|v|v.as_u64()) == Some(w as u64)
        && m.get("resolution_y").and_then(|v|v.as_u64()) == Some(h as u64)
}

fn metadata_silent(i: &Value, bytes: u64, duration: f64, w: u32, h: u32) -> Option<()> {
    let m = fields(i.get("metadata")?)?;
    // Fail closed on unrecognised metadata fields, any audio map, warning or
    // error, even if a file's human-readable description says "audio removed".
    // Known innocuous tags inside matroska comments are ignored, never shown.
    if !m.keys().all(|k| matches!(*k,
        "GETID3_VERSION" | "filesize" | "avdataoffset" | "avdataend" |
        "fileformat" | "video" | "encoding" | "mime_type" | "playtime_seconds" |
        "bitrate" | "playtime_string" | "version" | "matroska"))
        || m.get("GETID3_VERSION")?.as_str()?.is_empty()
        || m.get("filesize")?.as_u64()? != bytes
        || m.get("avdataoffset")?.as_u64()? != 0
        || m.get("avdataend")?.as_u64()? != bytes
        || !matches!(m.get("fileformat")?.as_str()?, "matroska" | "webm")
        || m.get("mime_type")?.as_str()? != "video/webm"
        || (m.get("playtime_seconds")?.as_f64()? - duration).abs() > 0.001
    { return None; }
    if m.get("version")?.as_u64()? != 2 || m.get("encoding")?.as_str()? != "UTF-8"
        || m.get("bitrate")?.as_f64()? <= 0. || m.get("playtime_string")?.as_str()?.is_empty()
    { return None; }
    if let Some(matroska) = m.get("matroska") {
        let comments = fields(matroska)?;
        if !comments.keys().all(|k| *k == "comments") { return None; }
    }
    let v = fields(m.get("video")?)?;
    if !v.keys().all(|k| matches!(*k, "dataformat" | "resolution_x" | "resolution_y" |
        "display_unit" | "display_x" | "display_y" | "frame_rate" | "streams" | "bitrate"))
        || !matches!(v.get("dataformat")?.as_str()?, "vp8" | "V_VP8")
        || !same_dimensions(&v, w, h)
        || v.get("display_x")?.as_u64()? != w as u64
        || v.get("display_y")?.as_u64()? != h as u64
        || !matches!(v.get("display_unit")?.as_str()?, "pixels" | "Display Aspect Ratio")
    { return None; }
    let streams = v.get("streams")?.as_array()?;
    if streams.len() != 1 { return None; }
    let stream = streams[0].as_object()?;
    if stream.len() != 2 { return None; }
    let index = stream.get("name")?;
    if !(index.as_u64()==Some(0) || index.as_str().is_some_and(|s| !s.is_empty() && s.len()<=32 && s.bytes().all(|b|b.is_ascii_hexdigit()))) {
        return None;
    }
    let t = fields(stream.get("value")?)?;
    if !t.keys().all(|k| matches!(*k, "dataformat" | "default" | "resolution_x" | "resolution_y" |
        "display_unit" | "display_x" | "display_y" | "frame_rate" | "bitrate"))
        || t.get("dataformat")?.as_str()? != v.get("dataformat")?.as_str()?
        || !same_dimensions(&t, w, h)
        || t.get("display_x")?.as_u64()? != w as u64
        || t.get("display_y")?.as_u64()? != h as u64
        || t.get("display_unit")?.as_str()? != v.get("display_unit")?.as_str()?
        || t.get("default")?.as_bool() != Some(true)
    { return None; }
    Some(())
}

/// Percent-decode only the single canonical filename path component. Never
/// allow separators inside it, traversal, repeated percent encoding or NUL.
fn filename_component(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let h = std::str::from_utf8(bytes.get(i+1..i+3)?).ok()?;
            out.push(u8::from_str_radix(h,16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let s = String::from_utf8(out).ok()?;
    if s.is_empty() || s=="." || s==".." || s.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | '%' | '?' | '#' | '<' | '>' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
        return None;
    }
    Some(s)
}
fn original_url(raw: &str, name: &str) -> Option<String> {
    // Reject normalization tricks in raw input before parsing. Query is metadata
    // tracking only; never transmit it to the source file host.
    if !raw.starts_with("https://upload.wikimedia.org/wikipedia/commons/") || raw.contains('\\') {
        return None;
    }
    let mut u = crate::sources::https_host(raw, "upload.wikimedia.org")?;
    let parts: Vec<_> = u.path().strip_prefix("/wikipedia/commons/")?.split('/').collect();
    if parts.len()!=3 || parts[0].len()!=1 || parts[1].len()!=2
        || !parts[1].starts_with(parts[0])
        || !parts[1].bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))
        || filename_component(parts[2])? != name
        || !parts[2].to_ascii_lowercase().ends_with(".webm")
        || raw.split('?').next()?.matches('/').count()!=7
    { return None; }
    u.set_query(None);
    Some(u.into())
}
fn page_url(raw: &str, name: &str) -> Option<String> {
    if !raw.starts_with("https://commons.wikimedia.org/wiki/File:") || raw.contains('\\') {
        return None;
    }
    let u = crate::sources::https_host(raw,"commons.wikimedia.org")?;
    if u.query().is_some() || filename_component(u.path().strip_prefix("/wiki/File:")?)? != name {
        return None;
    }
    Some(u.into())
}

fn ext<'a>(x:&'a Value,k:&str)->Option<&'a str> {
    let v = x.get(k)?;
    if v.get("source")?.as_str()? != "commons-desc-page" { return None; }
    v.get("value")?.as_str()
}
fn license(x:&Value)->Option<(String,String,bool)> {
    // Require an explicit empty Restrictions field and exact author/label/url
    // from Commons description metadata. No share-alike/NC/ND or ambiguous PD.
    if !ext(x,"Restrictions")?.trim().is_empty() { return None; }
    let name=ext(x,"LicenseShortName")?;
    let path=match name {
        "CC BY 1.0"=>"licenses/by/1.0/",
        "CC BY 2.0"=>"licenses/by/2.0/",
        "CC BY 2.5"=>"licenses/by/2.5/",
        "CC BY 3.0"=>"licenses/by/3.0/",
        "CC BY 4.0"=>"licenses/by/4.0/",
        "CC0" | "CC0 1.0"=>"publicdomain/zero/1.0/",
        _=>return None
    };
    let required=match ext(x,"AttributionRequired")? {
        "true"|"True"=>true,
        "false"|"False"=>false,
        _=>return None
    };
    if name.starts_with("CC BY") && !required { return None; }
    let raw=ext(x,"LicenseUrl")?;
    let u=Url::parse(raw).ok()?;
    let expected=format!("/{path}");
    let same = u.path().trim_end_matches('/')==expected.trim_end_matches('/')
        || u.path().strip_prefix(&expected).is_some_and(|suffix|
            ["deed","legalcode"].iter().any(|p|suffix==*p || suffix.strip_prefix(&format!("{p}.")).is_some_and(|lang|
                (2..=12).contains(&lang.len()) && lang.bytes().all(|b|b.is_ascii_alphabetic() || b==b'-'))));
    if !matches!(u.scheme(),"http"|"https") || u.host_str()!=Some("creativecommons.org")
        || !u.username().is_empty() || u.password().is_some() || u.port().is_some()
        || u.query().is_some() || u.fragment().is_some() || !same
    { return None; }
    Some((name.into(),format!("https://creativecommons.org/{path}"),required))
}

fn candidate(p: &Value) -> Option<CommonsVideoCandidate> {
    if p.get("missing").is_some() || p["ns"].as_u64()!=Some(6) || p["imagerepository"].as_str()!=Some("local") {
        return None;
    }
    let page_id=p["pageid"].as_u64().filter(|x|*x>0 && *x <= i64::MAX as u64)?;
    let title=p["title"].as_str()?.strip_prefix("File:")?;
    if title.len()>600 || title.chars().count()>150 || title.trim()!=title
        || title.chars().any(|c|c.is_control() || matches!(c, '<' | '>' | '/' | '\\' | '%' | '?' | '#' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        || !title.to_ascii_lowercase().ends_with(".webm")
    { return None; }
    let name=title.replace(' ',"_");
    let list=p["imageinfo"].as_array()?;
    if list.len()!=1 { return None; }
    let i=&list[0];
    if i["mime"].as_str()!=Some("video/webm") || i["mediatype"].as_str()!=Some("VIDEO") { return None; }
    let size=i["size"].as_u64().filter(|n|(1..=MAX_VIDEO_BYTES).contains(n))?;
    let duration=i["duration"].as_f64().filter(|d|d.is_finite() && (1. ..=MAX_DURATION).contains(d))?;
    let width=u32::try_from(i["width"].as_u64()?).ok()?;
    let height=u32::try_from(i["height"].as_u64()?).ok()?;
    if !(64..=MAX_EDGE).contains(&width) || !(64..=MAX_EDGE).contains(&height)
        || u64::from(width)*u64::from(height)>MAX_PIXELS { return None; }
    let sha1=i["sha1"].as_str()?;
    if sha1.len()!=40 || !sha1.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)) { return None; }
    metadata_silent(i,size,duration,width,height)?;
    let original_url=original_url(i["url"].as_str()?,&name)?;
    let page_url=page_url(i["descriptionurl"].as_str()?,&name)?;
    let extmeta=i.get("extmetadata")?;
    let (license,license_url,attribution_required)=license(extmeta)?;
    let mut artist=crate::sources::plain(ext(extmeta,"Artist")?)?;
    if artist.is_empty() || artist.contains(['<','>']) || artist.chars().any(|c|c.is_control())
        || ["unknown","anonymous","not known","unknown author","n/a"].iter().any(|a| artist.eq_ignore_ascii_case(a))
    { return None; }
    // Preserve additional attribution requested on the authoritative file
    // metadata. Never interpret HTML or navigate external links.
    for (field,label) in [("Attribution","Attribution"),("Credit","Credit")] {
        if extmeta.get(field).is_some(){
            let additional=crate::sources::plain(ext(extmeta,field)?)?;
            if additional.contains(['<','>']) || additional.chars().any(char::is_control){return None}
            if !additional.is_empty()&&additional!=artist{
                artist.push_str("; ");artist.push_str(label);artist.push_str(": ");artist.push_str(&additional);
            }
        }
    }
    if artist.chars().count()>500{return None}
    Some(CommonsVideoCandidate{ title:title.into(),page_id,original_url,page_url,sha1:sha1.into(),size,duration,
        width,height,artist,license,license_url,attribution_required })
}

// serde_json::Value normally overwrites duplicate object keys. A conflicting
// earlier audio/metadata field must never disappear before the eligibility gate.
struct UniqueJson(Value);
impl<'de> Deserialize<'de> for UniqueJson {
    fn deserialize<D: serde::Deserializer<'de>>(d:D)->Result<Self,D::Error> {
        use serde::de::{Error, MapAccess, SeqAccess, Visitor};
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value=UniqueJson;
            fn expecting(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result { write!(f,"unique JSON object keys") }
            fn visit_bool<E:Error>(self,x:bool)->Result<UniqueJson,E>{Ok(UniqueJson(Value::Bool(x)))}
            fn visit_i64<E:Error>(self,x:i64)->Result<UniqueJson,E>{Ok(UniqueJson(x.into()))}
            fn visit_u64<E:Error>(self,x:u64)->Result<UniqueJson,E>{Ok(UniqueJson(x.into()))}
            fn visit_f64<E:Error>(self,x:f64)->Result<UniqueJson,E>{serde_json::Number::from_f64(x).map(|n|UniqueJson(Value::Number(n))).ok_or_else(||E::custom("nonfinite number"))}
            fn visit_str<E:Error>(self,x:&str)->Result<UniqueJson,E>{Ok(UniqueJson(Value::String(x.into())))}
            fn visit_string<E:Error>(self,x:String)->Result<UniqueJson,E>{Ok(UniqueJson(Value::String(x)))}
            fn visit_unit<E:Error>(self)->Result<UniqueJson,E>{Ok(UniqueJson(Value::Null))}
            fn visit_none<E:Error>(self)->Result<UniqueJson,E>{Ok(UniqueJson(Value::Null))}
            fn visit_seq<A:SeqAccess<'de>>(self,mut a:A)->Result<UniqueJson,A::Error>{
                let mut list=Vec::new();
                while let Some(x)=a.next_element::<UniqueJson>()? { list.push(x.0); }
                Ok(UniqueJson(Value::Array(list)))
            }
            fn visit_map<A:MapAccess<'de>>(self,mut a:A)->Result<UniqueJson,A::Error>{
                let mut map=serde_json::Map::new();
                while let Some((k,v))=a.next_entry::<String,UniqueJson>()? {
                    if map.insert(k,v.0).is_some(){return Err(A::Error::custom("duplicate JSON key"));}
                }
                Ok(UniqueJson(Value::Object(map)))
            }
        }
        d.deserialize_any(V)
    }
}

/// Exclude candidate-level mismatches. Errors/malformed top-level responses
/// are reported with fixed text; no continuation/retry or provider prose.
pub fn parse_search_response(body: &str)->Result<Vec<CommonsVideoCandidate>,String> {
    if body.len()>MAX_METADATA_BYTES { return Err("Commons metadata response exceeded its limit".into()); }
    let data=serde_json::from_str::<UniqueJson>(body).map_err(|_|"Malformed or duplicate Commons metadata response")?.0;
    if data.get("error").is_some() || data.get("errors").is_some() || data.get("warnings").is_some() {
        return Err("Commons metadata API reported an error or warning; no automatic retry".into());
    }
    let pages=data["query"]["pages"].as_array().ok_or("Malformed Commons metadata response")?;
    if pages.len()>MAX_RESULTS { return Err("Commons metadata returned too many pages".into()); }
    let mut seen=HashSet::new();
    let mut result:Vec<(u64,CommonsVideoCandidate)>=Vec::new();
    for page in pages {
        if let Some(c)=candidate(page){
            if !seen.insert(c.page_id) { return Err("Commons metadata returned duplicate pages".into()); }
            result.push((page["index"].as_u64().unwrap_or(0),c));
        }
    }
    result.sort_by_key(|(rank,_)|*rank);
    Ok(result.into_iter().map(|(_,c)|c).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Exact observed metadata shape for Wikimedia's historical GetID3 1.9.6
    // Dirt jump biking.webm. 53.019s is outside the product's 30s cap. We use
    // its metadata structure for a synthetic in-bounds positive fixture, never
    // misrepresent that fixture as a real downloadable source.
    fn observed_dirt() -> Value {
        json!({
            "batchcomplete": true,
            "query":{"pages":[{
              "pageid":40716769,"ns":6,"title":"File:Dirt jump biking.webm","imagerepository":"local",
              "imageinfo":[{
                "size":12552340,"width":960,"height":720,"duration":53.019,
                "url":"https://upload.wikimedia.org/wikipedia/commons/c/c4/Dirt_jump_biking.webm?utm_source=commons.wikimedia.org&utm_campaign=imageinfo&utm_content=original",
                "descriptionurl":"https://commons.wikimedia.org/wiki/File:Dirt_jump_biking.webm",
                "sha1":"a225226fc7a73b9aee42aa9ab3e52fa2e35c7b33",
                "metadata":[
                  {"name":"GETID3_VERSION","value":"1.9.6-20130603"},
                  {"name":"filesize","value":12552340},
                  {"name":"avdataoffset","value":0},
                  {"name":"avdataend","value":12552340},
                  {"name":"fileformat","value":"matroska"},
                  {"name":"video","value":[
                    {"name":"dataformat","value":"vp8"},
                    {"name":"resolution_x","value":960},{"name":"resolution_y","value":720},
                    {"name":"display_unit","value":"Display Aspect Ratio"},{"name":"display_x","value":960},{"name":"display_y","value":720},
                    {"name":"streams","value":[{"name":0,"value":[
                      {"name":"dataformat","value":"vp8"},{"name":"default","value":true},
                      {"name":"resolution_x","value":960},{"name":"resolution_y","value":720},
                      {"name":"display_unit","value":"Display Aspect Ratio"},{"name":"display_x","value":960},{"name":"display_y","value":720}
                    ]}]},
                    {"name":"bitrate","value":1894013.8440936268}
                  ]},
                  {"name":"encoding","value":"UTF-8"},{"name":"mime_type","value":"video/webm"},
                  {"name":"playtime_seconds","value":53.019},{"name":"bitrate","value":1894013.8440936268},
                  {"name":"playtime_string","value":"0:53"},{"name":"version","value":2}
                ],
                "extmetadata":{
                  "Artist":{"value":"Henry Geer","source":"commons-desc-page"},
                  "Credit":{"value":"<a href=\"https://www.youtube.com/watch?v=f91EE-ienUc\">youtube</a> cut from start to 0:53","source":"commons-desc-page"},
                  "LicenseShortName":{"value":"CC BY 3.0","source":"commons-desc-page","hidden":""},
                  "AttributionRequired":{"value":"true","source":"commons-desc-page","hidden":""},
                  "LicenseUrl":{"value":"https://creativecommons.org/licenses/by/3.0","source":"commons-desc-page"},
                  "Copyrighted":{"value":"True","source":"commons-desc-page","hidden":""},
                  "Restrictions":{"value":"","source":"commons-desc-page","hidden":""}
                },
                "mime":"video/webm","mediatype":"VIDEO"
              }]
            }]}
        })
    }
    fn synthetic() -> Value {
        let mut v=observed_dirt();
        let p=&mut v["query"]["pages"][0];
        p["pageid"]=json!(999);
        p["title"]=json!("File:Synthetic clip.webm");
        let info=&mut p["imageinfo"][0];
        info["url"]=json!("https://upload.wikimedia.org/wikipedia/commons/c/c4/Synthetic_clip.webm?utm_source=test");
        info["descriptionurl"]=json!("https://commons.wikimedia.org/wiki/File:Synthetic_clip.webm");
        info["sha1"]=json!("1234567890123456789012345678901234567890");
        info["duration"]=json!(14.0);
        info["metadata"][8]["value"]=json!(14.0);
        info["metadata"][10]["value"]=json!("0:14");
        info["extmetadata"]["Artist"]["value"]=json!("<a href=\"https://invalid.example\">Synthetic &amp; Author</a>");
        v
    }
    fn parsed(v:&Value)->Vec<CommonsVideoCandidate>{parse_search_response(&v.to_string()).unwrap()}
    fn rejected(mutator:impl FnOnce(&mut Value)){
        let mut v=synthetic();
        mutator(&mut v["query"]["pages"][0]["imageinfo"][0]);
        assert!(parsed(&v).is_empty());
    }
    #[test]
    fn metadata_query_and_recheck_bounded() {
        let u=Url::parse(&search_url("surfing beach").unwrap()).unwrap();
        assert_eq!(u.host_str(),Some("commons.wikimedia.org"));
        assert_eq!(u.path(),"/w/api.php");
        let q:HashMap<_,_>=u.query_pairs().collect();
        assert_eq!(q.get("gsrsearch").unwrap(),"surfing beach filetype:video");
        assert_eq!(q.get("gsrlimit").unwrap(),"10");
        for bad in ["","https://example.test", "foo incategory:bar", "-cats","a OR b","foo/bar","person@example.test","x\ny"] {
            assert!(search_url(bad).is_err(),"{bad}");
        }
        let u=Url::parse(&recheck_urls(&[11,12,13]).unwrap()).unwrap();
        assert_eq!(u.query_pairs().find(|(k,_)|k=="pageids").unwrap().1,"11|12|13");
        for bad in [vec![],vec![0],vec![1,1],vec![1,2,3,4]] { assert!(recheck_urls(&bad).is_err()); }
        assert_eq!(recheck_url(22),recheck_urls(&[22]));
    }
    #[test]
    fn bounded_real_metadata_and_synthetic_positive() {
        assert!(parsed(&observed_dirt()).is_empty());
        let result=parsed(&synthetic());
        assert_eq!(result.len(),1);
        let c=&result[0];
        assert_eq!(c.page_id,999);
        assert!(c.artist.starts_with("Synthetic & Author; Credit:"));
        assert_eq!(c.original_url,"https://upload.wikimedia.org/wikipedia/commons/c/c4/Synthetic_clip.webm");
        assert_eq!(c.license_url,"https://creativecommons.org/licenses/by/3.0/");
        assert_eq!(c.duration,14.);
        assert_eq!(c.width,960);
        assert!(c.attribution_required);
    }
    #[test]
    fn real_eligible_ponte_metadata() {
        // Observed exact Wikimedia metadata-only response, 2026-12-28.
        // No media bytes were requested. Digest is provider-reported.
        let v=json!({"batchcomplete":true,"query":{"pages":[{
          "pageid":46825498,"ns":6,"title":"File:Ponte Rio Paraná - Divisa SP com MS.webm","imagerepository":"local",
          "imageinfo":[{
           "size":4055799,"width":1280,"height":720,"duration":15.248000000000001,
           "url":"https://upload.wikimedia.org/wikipedia/commons/e/ed/Ponte_Rio_Paran%C3%A1_-_Divisa_SP_com_MS.webm?utm_source=commons.wikimedia.org&utm_campaign=imageinfo&utm_content=original",
           "descriptionurl":"https://commons.wikimedia.org/wiki/File:Ponte_Rio_Paran%C3%A1_-_Divisa_SP_com_MS.webm",
           "sha1":"7ed2a96e02de1fa520cb96306261510058da370a",
           "metadata":[{"name":"GETID3_VERSION","value":"1.9.6-20130603"},{"name":"filesize","value":4055799},
             {"name":"avdataoffset","value":0},{"name":"avdataend","value":4055799},{"name":"fileformat","value":"matroska"},
             {"name":"video","value":[{"name":"dataformat","value":"vp8"},{"name":"resolution_x","value":1280},
              {"name":"resolution_y","value":720},{"name":"display_unit","value":"pixels"},{"name":"display_x","value":1280},
              {"name":"display_y","value":720},{"name":"frame_rate","value":29.97},
              {"name":"streams","value":[{"name":0,"value":[{"name":"dataformat","value":"vp8"},{"name":"default","value":true},
               {"name":"resolution_x","value":1280},{"name":"resolution_y","value":720},{"name":"display_unit","value":"pixels"},
               {"name":"display_x","value":1280},{"name":"display_y","value":720},{"name":"frame_rate","value":29.97}]}]},
              {"name":"bitrate","value":2127911.3326337878}]},
             {"name":"encoding","value":"UTF-8"},{"name":"mime_type","value":"video/webm"},
             {"name":"playtime_seconds","value":15.248000000000001},{"name":"bitrate","value":2127911.3326337878},
             {"name":"playtime_string","value":"0:15"},{"name":"version","value":2}],
           "extmetadata":{"Artist":{"value":"Aerialcam","source":"commons-desc-page"},"LicenseShortName":{"value":"CC BY 3.0","source":"commons-desc-page","hidden":""},
             "AttributionRequired":{"value":"true","source":"commons-desc-page","hidden":""},
             "LicenseUrl":{"value":"https://creativecommons.org/licenses/by/3.0","source":"commons-desc-page"},
             "Copyrighted":{"value":"True","source":"commons-desc-page","hidden":""},"Restrictions":{"value":"","source":"commons-desc-page","hidden":""}},
           "mime":"video/webm","mediatype":"VIDEO"
          }]
        }]}});
        let r=parsed(&v);
        assert_eq!(r.len(),1);
        assert_eq!(r[0].artist,"Aerialcam");
        assert_eq!(r[0].page_id,46825498);
        assert_eq!(r[0].sha1,"7ed2a96e02de1fa520cb96306261510058da370a");
        assert_eq!(r[0].size,4055799);
        assert_eq!(r[0].original_url,"https://upload.wikimedia.org/wikipedia/commons/e/ed/Ponte_Rio_Paran%C3%A1_-_Divisa_SP_com_MS.webm");
    }
    #[test]
    fn metadata_audio_and_incomplete_or_ambiguous_rejected() {
        rejected(|i|i["metadata"].as_array_mut().unwrap().push(json!({"name":"audio","value":[{"name":"dataformat","value":"vorbis"},{"name":"streams","value":[{"name":0,"value":[{"name":"dataformat","value":"vorbis"},{"name":"channels","value":2}]}]}]})));
        rejected(|i|i["metadata"].as_array_mut().unwrap().push(json!({"name":"audio","value":[]})));
        rejected(|i|i["metadata"].as_array_mut().unwrap().push(json!({"name":"warning","value":["Unhandled track"]})));
        rejected(|i|i["metadata"].as_array_mut().unwrap().push(json!({"name":"error","value":[] })));
        rejected(|i|i["metadata"].as_array_mut().unwrap().push(json!({"name":"filesize","value":12552340})));
        rejected(|i|i["metadata"][5]["value"][6]["value"].as_array_mut().unwrap().push(json!({"name":1,"value":[]})));
        rejected(|i|i["metadata"][5]["value"][6]["value"]=json!([]));
        rejected(|i|i["metadata"][5]["value"][0]["value"]=json!("vp9"));
        rejected(|i|i["metadata"][5]["value"][6]["value"][0]["value"][0]["value"]=json!("vp9"));
        rejected(|i|i["metadata"][5]["value"][1]["value"]=json!(640));
        rejected(|i|i["metadata"][8]["value"]=json!(14.2));
        rejected(|i|i["metadata"][1]["value"]=json!(100));
        rejected(|i|i["metadata"]=json!([]));
        rejected(|i| {i["metadata"].as_array_mut().unwrap().remove(0);});
    }
    #[test]
    fn source_identity_rights_and_bounds_rejected() {
        for url in [
            "https://evil.test/wikipedia/commons/c/c4/Synthetic_clip.webm",
            "https://upload.wikimedia.org.evil.test/wikipedia/commons/c/c4/Synthetic_clip.webm",
            "https://upload.wikimedia.org/wikipedia/commons/c/c4/other.webm",
            "https://upload.wikimedia.org/wikipedia/commons/thumb/c/c4/Synthetic_clip.webm",
            "https://upload.wikimedia.org/wikipedia/commons/c/c4/a/../Synthetic_clip.webm",
            "https://upload.wikimedia.org/wikipedia/commons/c/c4/Synthetic_clip.webm#x",
            "https://upload.wikimedia.org/wikipedia/commons/c/c4/%2FSynthetic_clip.webm",
            "https://upload.wikimedia.org/wikipedia/commons/d/c4/Synthetic_clip.webm",
        ] { rejected(|i|i["url"]=json!(url)); }
        rejected(|i|i["descriptionurl"]=json!("https://commons.wikimedia.org/wiki/File:Different.webm"));
        rejected(|i|i["extmetadata"]["Restrictions"]["value"]=json!("personality"));
        rejected(|i| {i["extmetadata"].as_object_mut().unwrap().remove("Restrictions");});
        rejected(|i|i["extmetadata"]["LicenseShortName"]["value"]=json!("CC BY-SA 3.0"));
        rejected(|i|i["extmetadata"]["LicenseUrl"]["value"]=json!("https://creativecommons.org.evil.test/licenses/by/3.0"));
        rejected(|i|i["extmetadata"]["LicenseUrl"]["value"]=json!("https://creativecommons.org/licenses/by-nc/3.0"));
        rejected(|i|i["extmetadata"]["AttributionRequired"]["value"]=json!("false"));
        rejected(|i|i["extmetadata"]["Artist"]["value"]=json!("<script>alert(1)</script>"));
        rejected(|i|i["extmetadata"]["Artist"]["value"]=json!(""));
        rejected(|i|i["size"]=json!(MAX_VIDEO_BYTES+1));
        rejected(|i|i["sha1"]=json!("missing"));
        rejected(|i|i["duration"]=json!(30.001));
        rejected(|i|i["width"]=json!(1920));
    }
    #[test]
    fn api_errors_and_duplicate_keys_fail_closed() {
        for body in [r#"{"error":{"code":"cirrussearch-too-busy-error"}}"#,r#"{"query":{}}"#,r#"{"warnings":{},"query":{"pages":[]}}"#,r#"{"query":{"pages":[],"pages":[]}}"#] {
            assert!(parse_search_response(body).is_err());
        }
        let mut v=synthetic();let p=v["query"]["pages"][0].clone();
        v["query"]["pages"].as_array_mut().unwrap().push(p);
        assert!(parse_search_response(&v.to_string()).is_err());
        let body=synthetic().to_string().replace("\"metadata\":[","\"metadata\":{},\"metadata\":[");
        assert!(parse_search_response(&body).is_err());
        assert!(parse_search_response(&" ".repeat(MAX_METADATA_BYTES+1)).is_err());
        // Even ineligible pages count against the bounded query cap.
        let too_many=json!({"query":{"pages":vec![json!({});MAX_RESULTS+1]}});
        assert!(parse_search_response(&too_many.to_string()).is_err());
    }
}
