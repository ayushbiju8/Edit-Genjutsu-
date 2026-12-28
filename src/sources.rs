//! Explicit visual web sourcing, not a generic URL fetcher. Commons metadata is
//! treated as untrusted. Only the bounded search's opaque candidate IDs can be
//! imported, and verified original bytes are added as ordinary local assets.
use crate::model::{Asset, Project};
use crate::{Api, App, UploadGuard, busy, conflict, err, event, require_context, save_current};
use axum::{Json, extract::State, http::HeaderMap, response::IntoResponse};
use reqwest::{Client, Response, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use tokio::{
    io::AsyncWriteExt,
    process::Command,
    sync::{Mutex, Semaphore},
    time::timeout,
};
use uuid::Uuid;

const MAX_RESULTS: usize = 12;
const MAX_IMPORT: usize = 3;
pub(crate) const MAX_WEB_ASSETS: usize = 24;
const MAX_BYTES: usize = 12 * 1024 * 1024;
const MAX_METADATA: usize = 1024 * 1024;
const MAX_PIXELS: u64 = 24_000_000;
const MAX_ASSET_DIM: u64 = 8000;
pub(crate) const MAX_WEB_DISK: u64 = 256 * 1024 * 1024;
const COMMONS_API: &str = "https://commons.wikimedia.org/w/api.php";
const OPENVERSE_API: &str = "https://api.openverse.org/v1/images/";
const UA: &str =
    "Edit-Genjutsu/0.7 (https://github.com/ayushbiju8/Edit-Genjutsu-; local visual sourcing)";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Provenance {
    pub source_id: String,
    pub title: String,
    pub author: String,
    pub page: String,
    pub license: String,
    pub license_url: String,
}

#[derive(Clone, Serialize, Debug)]
struct Candidate {
    id: String,
    width: u64,
    height: u64,
    bytes: usize,
    source: Provenance,
    // Never expose a fetch URL to the client as an import parameter.
    #[serde(skip)]
    download: Url,
    #[serde(skip)]
    ext: &'static str,
    #[serde(skip)]
    sha1: String,
}
struct Search {
    id: String,
    project_id: String,
    revision: u64,
    created: Instant,
    candidates: Vec<Candidate>,
}
pub struct Manager {
    pub(crate) permit: Semaphore,
    search: Mutex<Option<Search>>,
    // Unit-test-only transport fixture. No runtime override of HTTPS hosts,
    // license metadata or downloads is compiled into the shipped binary.
    #[cfg(test)]
    fixture: Mutex<Option<(Value, std::collections::HashMap<String, Vec<u8>>)>>,
}
impl Manager {
    pub fn new() -> Self {
        Self {
            permit: Semaphore::new(1),
            search: Mutex::new(None),
            #[cfg(test)]
            fixture: Mutex::new(None),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchRequest {
    query: String,
    project_id: String,
    revision: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportRequest {
    search_id: String,
    ids: Vec<String>,
    project_id: String,
    revision: u64,
}
pub(crate) fn system_trust(mut builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    use std::io::Read;
    // Static rustls builds start with public WebPKI roots. On a Linux system
    // with a properly installed enterprise/network CA, use its standard
    // trusted bundle as well, just as the host browser does. Never turn off TLS
    // verification and never read a query-supplied or arbitrary certificate path.
    const MAX_CA_BUNDLE: u64 = 1024 * 1024;
    for path in [
        "/etc/ssl/certs/ca-certificates.crt",
        "/etc/pki/tls/certs/ca-bundle.crt",
        "/etc/ssl/ca-bundle.pem",
    ] {
        let Ok(file) = fs::File::open(path) else {
            continue;
        };
        if !file
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= MAX_CA_BUNDLE)
        {
            continue;
        }
        let mut bytes = Vec::new();
        if file
            .take(MAX_CA_BUNDLE + 1)
            .read_to_end(&mut bytes)
            .is_err()
            || bytes.len() > MAX_CA_BUNDLE as usize
        {
            continue;
        }
        let Ok(certs) = reqwest::Certificate::from_pem_bundle(&bytes) else {
            continue;
        };
        if certs.is_empty() {
            continue;
        }
        for cert in certs {
            builder = builder.add_root_certificate(cert);
        }
        break;
    }
    builder
}
pub(crate) fn client() -> Result<Client, String> {
    system_trust(Client::builder())
        .user_agent(UA)
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|_| "Could not initialize web sourcing".into())
}
pub(crate) fn valid_query(query: &str) -> Result<String, String> {
    let q = query.trim();
    if q.is_empty() || q.chars().count() > 160 || q.chars().any(char::is_control) {
        return Err("Enter an explicit topic of 1–160 characters".into());
    }
    Ok(q.into())
}
pub(crate) fn https_host(s: &str, host: &str) -> Option<Url> {
    let u = Url::parse(s).ok()?;
    if u.scheme() == "https"
        && u.host_str() == Some(host)
        && u.port().is_none()
        && u.username().is_empty()
        && u.password().is_none()
        && u.fragment().is_none()
        && u.as_str().len() <= 2000
    {
        Some(u)
    } else {
        None
    }
}
// Wikimedia includes parsed HTML in extmetadata. Do not pass this HTML into the
// UI, a prompt, or a file. Plain text creator/attribution/title are extracted
// conservatively; unsupported entities or overlong values fail closed.
pub(crate) fn plain(s: &str) -> Option<String> {
    if s.len() > 8192 {
        return None;
    }
    let mut o = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '<' => {
                let mut quote = None;
                let mut ended = false;
                let mut tag = String::new();
                for t in chars.by_ref() {
                    if let Some(q) = quote {
                        if t == q {
                            quote = None
                        }
                    } else if t == '\'' || t == '"' {
                        quote = Some(t)
                    } else if t == '>' {
                        ended = true;
                        break;
                    } else {
                        tag.push(t)
                    }
                }
                if !ended
                    || tag.trim_start().to_lowercase().starts_with("script")
                    || tag.trim_start().to_lowercase().starts_with("style")
                {
                    return None;
                }
                if tag.starts_with("br")
                    || tag.starts_with("/li")
                    || tag.starts_with("/p")
                    || tag.starts_with("/div")
                {
                    o.push(' ')
                }
            }
            '&' => {
                let mut e = String::new();
                while chars
                    .peek()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '#')
                    && e.len() < 12
                {
                    e.push(chars.next().unwrap());
                }
                if chars.peek() == Some(&';') {
                    chars.next();
                    let decoded = match e.as_str() {
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        "nbsp" => Some(' '),
                        "ndash" => Some('–'),
                        "mdash" => Some('—'),
                        _ => {
                            if let Some(hex) = e.strip_prefix("#x").or_else(|| e.strip_prefix("#X"))
                            {
                                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                            } else if let Some(dec) = e.strip_prefix('#') {
                                dec.parse::<u32>().ok().and_then(char::from_u32)
                            } else {
                                None
                            }
                        }
                    }?;
                    o.push(decoded);
                } else {
                    o.push('&');
                    o.push_str(&e);
                }
            }
            _ => o.push(c),
        }
    }
    // Reject hidden control/format chars (including bidi overrides), normalize whitespace.
    if o.chars().any(|c| {
        (c.is_control() && !c.is_whitespace())
            || ('\u{202A}'..='\u{202E}').contains(&c)
            || ('\u{2066}'..='\u{2069}').contains(&c)
    }) {
        return None;
    }
    let s = o.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > 400 {
        None
    } else {
        Some(s)
    }
}
fn meta<'a>(m: &'a Value, key: &str) -> &'a str {
    m[key]["value"].as_str().unwrap_or("")
}
fn accepted_license(m: &Value) -> Option<(String, String)> {
    let name = meta(m, "LicenseShortName").trim();
    let raw = meta(m, "LicenseUrl").trim();
    // Require exact label AND canonical URL. Exclude share-alike, noncommercial,
    // no-derivatives, ambiguous PD claims and regional/custom licenses.
    let expected = match name {
        "CC BY 1.0" => "licenses/by/1.0/",
        "CC BY 2.0" => "licenses/by/2.0/",
        "CC BY 2.5" => "licenses/by/2.5/",
        "CC BY 3.0" => "licenses/by/3.0/",
        "CC BY 4.0" => "licenses/by/4.0/",
        "CC0" | "CC0 1.0" => "publicdomain/zero/1.0/",
        "Public domain" if meta(m, "Copyrighted").eq_ignore_ascii_case("false") => {
            "publicdomain/mark/1.0/"
        }
        _ => return None,
    };
    if !raw.is_empty() {
        let u = Url::parse(raw).ok()?;
        let base = format!("/{expected}");
        let path = u.path().trim_end_matches('/');
        let same_license = path == base.trim_end_matches('/')
            || path.strip_prefix(&base).is_some_and(|suffix| {
                // Commons sometimes supplies the official translated deed or
                // legalcode URI (e.g. CC0 /deed.en), not just the base license.
                ["deed", "legalcode"].iter().any(|prefix| {
                    suffix == *prefix
                        || suffix
                            .strip_prefix(&format!("{prefix}."))
                            .is_some_and(|lang| {
                                (2..=12).contains(&lang.len())
                                    && lang.bytes().all(|c| c.is_ascii_alphabetic() || c == b'-')
                            })
                })
            });
        if !["https", "http"].contains(&u.scheme())
            || u.host_str() != Some("creativecommons.org")
            || u.port().is_some()
            || !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
            || !same_license
        {
            return None;
        }
        return Some((
            name.into(),
            format!("https://creativecommons.org/{expected}"),
        ));
    }
    // Commons may omit URL for explicitly marked public domain. Require both
    // Public domain label and Copyrighted=False, and retain Commons policy link.
    if name == "Public domain" {
        Some((
            name.into(),
            "https://commons.wikimedia.org/wiki/Help:Public_domain".into(),
        ))
    } else {
        None
    }
}
fn dimensions_ok(w: u64, h: u64) -> bool {
    (32..=MAX_ASSET_DIM).contains(&w)
        && (32..=MAX_ASSET_DIM).contains(&h)
        && w.checked_mul(h).is_some_and(|n| n <= MAX_PIXELS)
}
fn parse_candidates(v: &Value) -> Vec<Candidate> {
    let Some(pages) = v["query"]["pages"].as_array() else {
        return vec![];
    };
    let mut candidates: Vec<(u64, Candidate)> = pages
        .iter()
        .filter_map(|p| {
            if p["ns"].as_u64() != Some(6) || p["imagerepository"].as_str() != Some("local") {
                return None;
            }
            let pageid = p["pageid"].as_u64().filter(|x| *x > 0)?;
            let title = p["title"].as_str()?.strip_prefix("File:")?;
            if title.is_empty()
                || title.chars().count() > 150
                || title.chars().any(char::is_control)
            {
                return None;
            }
            let info = p["imageinfo"].as_array()?.first()?;
            let ext = match info["mime"].as_str()? {
                "image/jpeg" => "jpg",
                "image/png" => "png",
                "image/webp" => "webp",
                _ => return None,
            };
            let bytes = usize::try_from(info["size"].as_u64()?).ok()?;
            let sha1 = info["sha1"].as_str()?.to_ascii_lowercase();
            if !((sha1.len() == 40 && sha1.bytes().all(|c| c.is_ascii_hexdigit()))
                || (sha1.len() <= 31
                    && !sha1.is_empty()
                    && sha1
                        .bytes()
                        .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())))
            {
                return None;
            }
            let (w, h) = (info["width"].as_u64()?, info["height"].as_u64()?);
            if bytes == 0 || bytes > MAX_BYTES || !dimensions_ok(w, h) {
                return None;
            }
            let mut download = https_host(info["url"].as_str()?, "upload.wikimedia.org")?;
            if !download.path().starts_with("/wikipedia/commons/")
                || download.path().contains("/thumb/")
                || !download.path().to_ascii_lowercase().ends_with(match ext {
                    "jpg" => ".jpg",
                    "png" => ".png",
                    _ => ".webp",
                }) && !(ext == "jpg" && download.path().to_ascii_lowercase().ends_with(".jpeg"))
            {
                return None;
            }
            // Drop tracking parameters and don't forward any metadata-supplied query.
            download.set_query(None);
            let m = &info["extmetadata"];
            if !m["Restrictions"]["value"]
                .as_str()
                .is_some_and(|r| r.trim().is_empty())
            {
                return None;
            }
            let (license, license_url) = accepted_license(m)?;
            let author = plain(if meta(m, "Attribution").trim().is_empty() {
                meta(m, "Artist")
            } else {
                meta(m, "Attribution")
            })?;
            if license.starts_with("CC BY")
                && (author.is_empty() || author.to_lowercase() == "unknown")
            {
                return None;
            }
            let page = https_host(info["descriptionurl"].as_str()?, "commons.wikimedia.org")?;
            if !page.path().starts_with("/wiki/File:") || page.query().is_some() {
                return None;
            }
            let source = Provenance {
                source_id: format!("commons:{pageid}"),
                title: title.to_owned(),
                author,
                page: page.into(),
                license,
                license_url,
            };
            Some((
                p["index"].as_u64().unwrap_or(u64::MAX),
                Candidate {
                    id: Uuid::new_v4().simple().to_string(),
                    width: w,
                    height: h,
                    bytes,
                    source,
                    download,
                    ext,
                    sha1,
                },
            ))
        })
        .collect();
    candidates.sort_by_key(|(index, _)| *index);
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .map(|(_, c)| c)
        .filter(|c| seen.insert(c.source.source_id.clone()))
        .take(MAX_RESULTS)
        .collect()
}
// Metadata-only recommendations for explicitly requested visual sourcing.
// Upstream results remain in their original order for manual review. These
// local lexical hints do not imply visual similarity or subject recognition.
fn word_key(raw: &str) -> String {
    let mut w = raw.to_lowercase();
    // Narrow English plural normalization, preserving all non-ASCII tokens
    // and numbers. This is lexical matching, not language translation.
    if w.is_ascii()
        && w.len() > 4
        && w.ends_with('s')
        && !w.ends_with("ss")
        && !w.ends_with("us")
        && !w.ends_with("is")
    {
        w.pop();
    }
    w
}
fn title_terms(text: &str, query: Option<&HashSet<String>>) -> HashSet<String> {
    const GLUE: &[&str] = &[
        "a", "an", "the", "and", "or", "of", "in", "on", "at", "to", "for", "from", "with",
        "by", "is", "it", "this", "that", "de", "la", "le", "der", "die", "das", "und",
    ];
    const FILE_WORDS: &[&str] = &[
        "file", "jpg", "jpeg", "png", "webp", "image", "photo", "picture", "photograph",
        "crop", "cropped", "edit", "edited", "copy", "version", "resized", "resize",
        "thumbnail", "rotated", "original", "final", "dsc", "img", "pxl", "dcim",
    ];
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(word_key)
        .filter(|w| {
            // A query-provided model number (e.g. 390 or 210) is meaningful,
            // whereas an unrelated numeric filename serial is not.
            if query.is_some_and(|q| q.contains(w)) {
                return true;
            }
            if w.chars().count() < 2 || GLUE.contains(&w.as_str()) || FILE_WORDS.contains(&w.as_str()) {
                return false;
            }
            if query.is_some() && w.chars().all(|c| c.is_numeric()) {
                return false;
            }
            !["img", "dsc", "pxl", "dcim", "copy", "crop", "edit"]
                .iter()
                .any(|p| w.strip_prefix(p).is_some_and(|tail| !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit())))
        })
        .collect()
}
fn canonical_sha1(raw: &str) -> Option<[u8;20]> {
    // Both formats are accepted by the existing MediaWiki checksum verifier.
    // Equal bytes must not be selected twice simply because one is base36.
    let mut out=[0u8;20];
    if raw.len()==40 {
        for (i,v) in out.iter_mut().enumerate() {
            *v=u8::from_str_radix(raw.get(i*2..i*2+2)?,16).ok()?;
        }
        return Some(out);
    }
    if raw.is_empty()||raw.len()>31{return None;}
    for c in raw.bytes() {
        let mut carry=match c { b'0'..=b'9'=>(c-b'0') as u32,b'a'..=b'z'=>(c-b'a'+10) as u32,_=>return None };
        for b in out.iter_mut().rev(){
            carry+=(*b as u32)*36;*b=(carry%256) as u8;carry/=256;
        }
        if carry!=0{return None;}
    }
    Some(out)
}
fn title_similarity(a:&HashSet<String>,b:&HashSet<String>,query:&HashSet<String>)->(f64,bool){
    if a.is_empty()||b.is_empty(){return (0.,false);}
    let common=a.intersection(b).count();
    let union=a.union(b).count();
    let jaccard=common as f64/union as f64;
    // Ignore superficial crop/version/serial differences. Containment with
    // only one extra title word is likely redundant, but a different
    // viewpoint/subject descriptor is allowed when it changes the token set.
    let near=a==b||jaccard>=0.85||
        (common>=3&&common==a.len().min(b.len())&&a.len().abs_diff(b.len())<=1
            &&a.intersection(b).any(|w|!query.contains(w)));
    (jaccard,near)
}
fn recommended_ids(query:&str,candidates:&[Candidate])->Vec<String>{
    let q=title_terms(query,None);
    let terms=candidates.iter().map(|c|title_terms(&c.source.title,Some(&q))).collect::<Vec<_>>();
    let hashes=candidates.iter().map(|c|canonical_sha1(&c.sha1)).collect::<Vec<_>>();
    let cover=terms.iter().map(|t| if q.is_empty(){0.}else{t.intersection(&q).count() as f64/q.len() as f64}).collect::<Vec<_>>();
    let best_coverage=cover.iter().copied().fold(0.,f64::max);
    let mut chosen=Vec::<usize>::new();
    let mut seen_terms=HashSet::<String>::new();
    for _ in 0..MAX_IMPORT {
        let mut best=None::<(usize,f64)>;
        for (i,c) in candidates.iter().enumerate(){
            if chosen.contains(&i){continue;}
            // If there is meaningful title evidence, do not import an
            // explicitly nonmatching title just to reach three. The user
            // can still inspect and choose any upstream result.
            if best_coverage>0. && (cover[i]==0.||cover[i]+0.5<best_coverage){continue;}
            let mut similarity=0.;
            let mut duplicate=false;
            for &j in &chosen {
                if c.sha1==candidates[j].sha1||(hashes[i].is_some()&&hashes[i]==hashes[j]) {
                    duplicate=true;break;
                }
                let (sim,near)=title_similarity(&terms[i],&terms[j],&q);
                if near{duplicate=true;break;}
                similarity=f64::max(similarity,sim);
            }
            if duplicate{continue;}
            let rank=1.-i as f64/candidates.len().saturating_sub(1).max(1) as f64;
            // Prefer a useful minimum dimension, not the largest file or
            // raw byte size. Saturate at full-HD short-side resolution.
            let resolution=(c.width.min(c.height) as f64/1080.).clamp(0.,1.);
            let distinct=terms[i].difference(&q).collect::<Vec<_>>();
            let novelty=if chosen.is_empty()||distinct.is_empty(){0.}else{
                distinct.iter().filter(|w|!seen_terms.contains(**w)).count() as f64/distinct.len() as f64
            };
            let base=if best_coverage>0. {
                0.65*cover[i]+0.24*rank+0.11*resolution
            }else{
                // Opaque/local-language titles may carry no lexical
                // evidence. Preserve upstream rank as the dominant fallback.
                0.85*rank+0.15*resolution
            };
            let score=base+0.10*novelty-0.20*similarity;
            if best.is_none_or(|(_,v)|score>v+1e-9){best=Some((i,score));}
        }
        let Some((i,_))=best else{break;};
        chosen.push(i);
        seen_terms.extend(terms[i].iter().cloned());
    }
    chosen.into_iter().map(|i|candidates[i].id.clone()).collect()
}
pub(crate) async fn read_bounded(mut r: Response, limit: usize) -> Result<Vec<u8>, String> {
    if !r.status().is_success() {
        return Err(format!(
            "Visual source returned HTTP {}; no automatic retry",
            r.status().as_u16()
        ));
    }
    if r.content_length().is_some_and(|n| n > limit as u64) {
        return Err("Visual source exceeds size limit".into());
    }
    let mut b = Vec::new();
    while let Some(chunk) = r
        .chunk()
        .await
        .map_err(|_| "Visual source connection interrupted")?
    {
        if chunk.len() > limit.saturating_sub(b.len()) {
            return Err("Visual source exceeds size limit".into());
        }
        b.extend_from_slice(&chunk)
    }
    Ok(b)
}
async fn commons_search(query: &str) -> Result<Vec<Candidate>, String> {
    let c = client()?;
    let terms = format!("{query} filetype:bitmap");
    let r = c
        .get(COMMONS_API)
        .query(&[
            ("action", "query"),
            ("generator", "search"),
            ("gsrsearch", &terms),
            ("gsrnamespace", "6"),
            ("gsrlimit", "30"),
            ("prop", "imageinfo"),
            ("iiprop", "url|mime|size|sha1|extmetadata"),
            (
                "iiextmetadatafilter",
                "LicenseShortName|LicenseUrl|Artist|Attribution|Restrictions|Copyrighted",
            ),
            ("format", "json"),
            ("formatversion", "2"),
            ("maxlag", "5"),
        ])
        .send()
        .await
        .map_err(|_| "Wikimedia Commons is not reachable")?;
    let data = read_bounded(r, MAX_METADATA).await?;
    let v: Value = serde_json::from_slice(&data).map_err(|_| "Invalid Wikimedia metadata")?;
    if v.get("error").is_some() {
        return Err("Wikimedia Commons could not complete the search; try later".into());
    }
    Ok(parse_candidates(&v))
}
// Openverse is a discovery-only fallback when the Commons full-text index is
// unavailable or yields no eligible candidates. Do not fetch any URL returned
// by Openverse. Its official search endpoint can identify Commons page IDs;
// authoritative Commons imageinfo still supplies/validates file metadata.
fn openverse_ids(v: &Value) -> Vec<String> {
    let mut seen = HashSet::new();
    v["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            if r["source"].as_str() != Some("wikimedia")
                || r["provider"].as_str() != Some("wikimedia")
                || r["mature"].as_bool() != Some(false)
                || !matches!(r["license"].as_str(), Some("by" | "cc0" | "pdm"))
            {
                return None;
            }
            let page = https_host(r["foreign_landing_url"].as_str()?, "commons.wikimedia.org")?;
            if page.path() != "/w/index.php" {
                return None;
            }
            let params = page.query_pairs().collect::<Vec<_>>();
            if params.len() != 1 || params[0].0 != "curid" {
                return None;
            }
            let id = params[0].1.parse::<u64>().ok().filter(|id| *id > 0)?;
            Some(id.to_string())
        })
        .filter(|id| seen.insert(id.clone()))
        .take(MAX_RESULTS)
        .collect()
}
async fn commons_pages(c: &Client, pageids: &str) -> Result<Vec<Candidate>, String> {
    let r = c
        .get(COMMONS_API)
        .query(&[
            ("action", "query"),
            ("pageids", pageids),
            ("prop", "imageinfo"),
            ("iiprop", "url|mime|size|sha1|extmetadata"),
            (
                "iiextmetadatafilter",
                "LicenseShortName|LicenseUrl|Artist|Attribution|Restrictions|Copyrighted",
            ),
            ("format", "json"),
            ("formatversion", "2"),
            ("maxlag", "5"),
        ])
        .send()
        .await
        .map_err(|_| "Could not verify Commons source rights")?;
    let data = read_bounded(r, MAX_METADATA).await?;
    let v: Value = serde_json::from_slice(&data).map_err(|_| "Invalid Wikimedia metadata")?;
    if v.get("error").is_some() {
        return Err("Commons rights verification unavailable".into());
    }
    Ok(parse_candidates(&v))
}
async fn openverse_search(query: &str) -> Result<Vec<Candidate>, String> {
    let c = client()?;
    let r = c
        .get(OPENVERSE_API)
        .query(&[
            ("q", query),
            ("source", "wikimedia"),
            ("license", "by,cc0,pdm"),
            ("page_size", "12"),
            ("mature", "false"),
            ("filter_dead", "true"),
        ])
        .send()
        .await
        .map_err(|_| "Openverse discovery unavailable")?;
    let data = read_bounded(r, MAX_METADATA).await?;
    let v: Value = serde_json::from_slice(&data).map_err(|_| "Invalid Openverse metadata")?;
    let ids = openverse_ids(&v);
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let mut candidates = commons_pages(&c, &ids.join("|")).await?;
    // Enforce intersection and preserve the discovery ranking, regardless of
    // how Commons orders the authoritative response.
    candidates.retain(|a| {
        ids.iter()
            .any(|x| a.source.source_id == format!("commons:{x}"))
    });
    candidates.sort_by_key(|a| {
        ids.iter()
            .position(|x| a.source.source_id == format!("commons:{x}"))
            .unwrap_or(usize::MAX)
    });
    Ok(candidates)
}
async fn discovery_search(query: &str) -> Result<(Vec<Candidate>, &'static str), String> {
    match commons_search(query).await {
        Ok(results) if !results.is_empty() => Ok((results, "Wikimedia Commons")),
        // Respect an explicit HTTP rate limit; do not contact other services
        // then hit the same provider again to work around it.
        Err(e) if e.contains("HTTP 429") => Err(e),
        original => match openverse_search(query).await {
            Ok(results) => Ok((results, "Openverse discovery; Wikimedia verified")),
            Err(e) => match original {
                Ok(_) => Err(format!(
                    "No eligible Commons results; Openverse fallback unavailable: {e}"
                )),
                Err(orig) => Err(format!("{orig}; Openverse fallback unavailable: {e}")),
            },
        },
    }
}
// Revalidate current file metadata and restrictions in one bounded request
// before performing any media download. Any stale source or changed license
// aborts the entire batch and requires a new explicit search.
fn rechecked(chosen: &[Candidate], current: &[Candidate]) -> Result<(), String> {
    for old in chosen {
        let new = current
            .iter()
            .find(|c| c.source.source_id == old.source.source_id)
            .ok_or(
                "A selected source is unavailable or no longer license-eligible; search again",
            )?;
        if old.source != new.source
            || old.width != new.width
            || old.height != new.height
            || old.bytes != new.bytes
            || old.ext != new.ext
            || old.download != new.download
            || old.sha1 != new.sha1
        {
            return Err("Source metadata or license changed; search again".into());
        }
    }
    Ok(())
}
async fn revalidate(c: &Client, chosen: &[Candidate]) -> Result<(), String> {
    let pageids = chosen
        .iter()
        .map(|x| x.source.source_id.strip_prefix("commons:").unwrap_or(""))
        .collect::<Vec<_>>()
        .join("|");
    let current = commons_pages(c, &pageids).await?;
    rechecked(chosen, &current)
}
pub(crate) fn sha_matches(bytes: &[u8], expected: &str) -> bool {
    // MediaWiki stores SHA-1 in base36; current API typically exposes hex.
    // Match either representation of the exact returned content digest.
    let h = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, bytes);
    let digest = h.as_ref();
    let hex = digest
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if expected.len() == 40 {
        return hex == expected;
    }
    let mut digits = vec![0u8]; // little-endian base36, no third-party conversion crate
    for b in digest {
        let mut carry = *b as u32;
        for d in &mut digits {
            carry += (*d as u32) * 256;
            *d = (carry % 36) as u8;
            carry /= 36;
        }
        while carry > 0 {
            digits.push((carry % 36) as u8);
            carry /= 36;
        }
    }
    let base36 = digits
        .iter()
        .rev()
        .map(|&d| {
            if d < 10 {
                (b'0' + d) as char
            } else {
                (b'a' + d - 10) as char
            }
        })
        .collect::<String>();
    let e = expected.trim_start_matches('0');
    base36.trim_start_matches('0') == e
}
pub(crate) fn exact_context(
    i: &crate::Inner,
    headers: &HeaderMap,
    project_id: &str,
    revision: u64,
) -> Result<(), crate::ErrApi> {
    require_context(i, headers)?;
    if i.active_id != project_id || i.p.revision != revision {
        return Err(conflict("Project changed; search again"));
    }
    Ok(())
}
pub(crate) fn web_idle(a: &App, i: &crate::Inner) -> Result<(), crate::ErrApi> {
    if busy(i)
        || a.uploads.load(Ordering::SeqCst) != 0
        || a.proxies.is_busy()
        || a.visual_inspector.is_busy()
    {
        return Err(conflict(
            "Finish active editing, exports and imports before web sourcing",
        ));
    }
    Ok(())
}
pub async fn search(
    State(a): State<App>,
    headers: HeaderMap,
    Json(req): Json<SearchRequest>,
) -> Api<Value> {
    let query = valid_query(&req.query).map_err(err)?;
    let _permit = a
        .sources
        .permit
        .try_acquire()
        .map_err(|_| conflict("Another web source request is running"))?;
    {
        let i = a.inner.lock().await;
        exact_context(&i, &headers, &req.project_id, req.revision)?;
        web_idle(&a, &i)?;
    }
    // Failed/changed searches invalidate any earlier selection.
    *a.sources.search.lock().await = None;
    #[cfg(test)]
    let mock = a
        .sources
        .fixture
        .lock()
        .await
        .as_ref()
        .map(|(v, _)| v.clone());
    #[cfg(not(test))]
    let mock: Option<Value> = None;
    let (candidates, discovery) = if let Some(v) = mock {
        (parse_candidates(&v), "Synthetic fixture")
    } else {
        discovery_search(&query).await.map_err(err)?
    };
    let i = a.inner.lock().await;
    exact_context(&i, &headers, &req.project_id, req.revision)?;
    web_idle(&a, &i)?;
    let candidates: Vec<_> = candidates
        .into_iter()
        .filter(|c| {
            !i.p.assets.iter().any(|x| {
                x.source
                    .as_ref()
                    .is_some_and(|s| s.source_id == c.source.source_id)
            })
        })
        .collect();
    let id = Uuid::new_v4().simple().to_string();
    let mut youtube = Url::parse("https://www.youtube.com/results").unwrap();
    youtube
        .query_pairs_mut()
        .append_pair("search_query", &query);
    let mut commons_video =
        Url::parse("https://commons.wikimedia.org/wiki/Special:MediaSearch").unwrap();
    commons_video
        .query_pairs_mut()
        .append_pair("type", "video")
        .append_pair("search", &query);
    let recommended_ids = recommended_ids(&query, &candidates);
    let result = json!({"search_id":id,"candidates":candidates,"recommended_ids":recommended_ids,"discovery":discovery,"reference_links":{"youtube":youtube.as_str(),"commons_video":commons_video.as_str()}});
    *a.sources.search.lock().await = Some(Search {
        id,
        project_id: req.project_id,
        revision: req.revision,
        created: Instant::now(),
        candidates,
    });
    Ok(Json(result))
}
fn selected(search: Search, req: &ImportRequest) -> Result<Vec<Candidate>, String> {
    if search.id != req.search_id
        || search.project_id != req.project_id
        || search.revision != req.revision
        || search.created.elapsed() > Duration::from_secs(600)
    {
        return Err(
            "Search expired or belongs to a different project/revision; search again".into(),
        );
    }
    if req.ids.is_empty() || req.ids.len() > MAX_IMPORT {
        return Err("Choose one to three eligible results".into());
    }
    let mut seen = HashSet::new();
    req.ids
        .iter()
        .map(|id| {
            if !seen.insert(id) {
                return Err("Duplicate result ID".into());
            }
            search
                .candidates
                .iter()
                .find(|c| &c.id == id)
                .cloned()
                .ok_or_else(|| "Unknown source result ID; search again".into())
        })
        .collect()
}
fn image_signature(bytes: &[u8], ext: &str) -> bool {
    match ext {
        "jpg" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "webp" => bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        _ => false,
    }
}
fn image_format(ext: &str) -> &str {
    match ext {
        "jpg" => "jpeg_pipe",
        "png" => "png_pipe",
        "webp" => "webp_pipe",
        _ => "invalid",
    }
}
pub(crate) async fn validate_image(path: &Path, ext: &str) -> Result<(), String> {
    // Force still-image demuxers only; no playlists, SVG or network protocols.
    let fmt = image_format(ext);
    let mut p = Command::new("ffprobe");
    p.args([
        "-v",
        "error",
        "-protocol_whitelist",
        "file,pipe",
        "-f",
        fmt,
        "-show_entries",
        "stream=codec_type,width,height",
        "-of",
        "json",
    ])
    .arg(path)
    .kill_on_drop(true)
    .stderr(Stdio::null());
    let o = timeout(Duration::from_secs(8), p.output())
        .await
        .map_err(|_| "Image probe timed out")?
        .map_err(|_| "FFprobe unavailable")?;
    if !o.status.success() || o.stdout.len() > 8192 {
        return Err("Could not probe sourced image".into());
    }
    let v: Value = serde_json::from_slice(&o.stdout).map_err(|_| "Invalid image metadata")?;
    let s = v["streams"]
        .as_array()
        .filter(|x| x.len() == 1)
        .and_then(|x| x.first())
        .ok_or("Expected one still visual stream")?;
    if s["codec_type"].as_str() != Some("video")
        || !dimensions_ok(
            s["width"].as_u64().unwrap_or(0),
            s["height"].as_u64().unwrap_or(0),
        )
    {
        return Err("Image dimensions exceed limits or data is invalid".into());
    }
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-xerror",
        "-protocol_whitelist",
        "file,pipe",
        "-f",
        fmt,
        "-threads",
        "1",
        "-max_pixels",
        &MAX_PIXELS.to_string(),
        "-i",
    ])
    .arg(path)
    .args(["-frames:v", "1", "-an", "-f", "null", "-"])
    .kill_on_drop(true)
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    let o = timeout(Duration::from_secs(10), cmd.status())
        .await
        .map_err(|_| "Image decoding timed out")?
        .map_err(|_| "FFmpeg unavailable")?;
    if !o.success() {
        return Err("Could not decode sourced image".into());
    }
    Ok(())
}
// Files have regular local media IDs (compatible with existing code); a
// dedicated .web marker records accounting even across undo/project switches.
pub(crate) struct Staged {
    paths: Vec<PathBuf>,
    pub(crate) keep: bool,
}
impl Staged {
    pub(crate) fn new() -> Self {
        Self {
            paths: vec![],
            keep: false,
        }
    }
    pub(crate) async fn create(&mut self, path: PathBuf, bytes: &[u8]) -> Result<(), String> {
        let mut f = tokio::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .await
            .map_err(|_| "Could not reserve sourced media file")?;
        self.paths.push(path);
        f.write_all(bytes)
            .await
            .map_err(|_| "Could not write sourced media file")?;
        f.flush()
            .await
            .map_err(|_| "Could not flush sourced media file")?;
        Ok(())
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        if !self.keep {
            for p in &self.paths {
                let _ = fs::remove_file(p);
            }
        }
    }
}
// Count marker sizes of all sourced assets, including undone media. No hidden
// reclamation/deletion of originals or existing local imports.
pub(crate) fn web_disk(root: &Path) -> Result<u64, String> {
    let mut size = 0u64;
    for entry in fs::read_dir(root.join("media")).map_err(|_| "Could not inspect media budget")? {
        let entry = entry.map_err(|_| "Could not inspect media budget")?;
        let name = entry.file_name();
        let Some(n) = name.to_str().and_then(|n| n.strip_suffix(".web")) else {
            continue;
        };
        if n.len() != 32
            || !n
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            continue;
        }
        let md = entry
            .metadata()
            .map_err(|_| "Could not inspect source marker")?;
        if !entry.file_type().is_ok_and(|x| x.is_file()) || md.len() > 16 {
            return Err("Invalid sourced media marker".into());
        }
        let bytes = fs::read_to_string(entry.path())
            .map_err(|_| "Invalid sourced media marker")?
            .parse::<u64>()
            .map_err(|_| "Invalid sourced media marker")?;
        size = size.saturating_add(bytes);
        if size > MAX_WEB_DISK {
            return Err("Web-source workspace storage limit reached".into());
        }
    }
    Ok(size)
}
async fn fetch_candidate(c: &Client, d: &Candidate) -> Result<Vec<u8>, String> {
    let r = c
        .get(d.download.clone())
        .send()
        .await
        .map_err(|_| "Visual download unavailable")?;
    let expected = match d.ext {
        "jpg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        _ => return Err("Unsupported visual format".into()),
    };
    let actual = r
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|x| x.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim();
    if actual != expected {
        return Err("Unexpected visual download content type".into());
    }
    let bytes = read_bounded(r, MAX_BYTES).await?;
    check_download(d, bytes)
}
fn check_download(d: &Candidate, bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    // Exact original length and digest match the HTTPS source metadata.
    if bytes.len() != d.bytes || !image_signature(&bytes, d.ext) || !sha_matches(&bytes, &d.sha1) {
        return Err("Visual download differs from the licensed search result".into());
    }
    Ok(bytes)
}
pub async fn import(
    State(a): State<App>,
    headers: HeaderMap,
    Json(req): Json<ImportRequest>,
) -> Api<Value> {
    let _permit = a
        .sources
        .permit
        .try_acquire()
        .map_err(|_| conflict("Another web source request is running"))?;
    let chosen = {
        let mut cache = a.sources.search.lock().await;
        selected(
            cache
                .take()
                .ok_or_else(|| err("Search again before importing"))?,
            &req,
        )
        .map_err(err)?
    };
    let _guard = {
        let i = a.inner.lock().await;
        exact_context(&i, &headers, &req.project_id, req.revision)?;
        web_idle(&a, &i)?;
        if i.p
            .assets
            .iter()
            .filter(|x| x.source.is_some() || x.efhub_capture.is_some())
            .count()
            + chosen.len()
            > MAX_WEB_ASSETS
            || i.p
                .assets
                .iter()
                .filter(|x| ["image", "video"].contains(&x.kind.as_str()))
                .count()
                + chosen.len()
                > 30
        {
            return Err(err("This project has reached its web/visual asset limit"));
        }
        if chosen.iter().any(|c| {
            i.p.assets.iter().any(|x| {
                x.source
                    .as_ref()
                    .is_some_and(|s| s.source_id == c.source.source_id)
            })
        }) {
            return Err(err("A selected source is already imported"));
        }
        let projected = chosen.iter().map(|c| c.bytes as u64).sum::<u64>();
        if web_disk(&a.root).map_err(err)?.saturating_add(projected) > MAX_WEB_DISK {
            return Err(err("Web-source workspace storage limit reached"));
        }
        a.uploads.fetch_add(1, Ordering::SeqCst);
        UploadGuard(a.uploads.clone())
    };
    let client = client().map_err(err)?;
    #[cfg(test)]
    let fixture = a.sources.fixture.lock().await.clone();
    #[cfg(not(test))]
    let fixture: Option<(Value, std::collections::HashMap<String, Vec<u8>>)> = None;
    if let Some((v, _)) = &fixture {
        rechecked(&chosen, &parse_candidates(v)).map_err(err)?
    } else {
        revalidate(&client, &chosen).await.map_err(err)?;
    }
    let mut staged = Staged::new();
    let mut assets = Vec::new();
    for d in chosen {
        let bytes = if let Some((_, media)) = &fixture {
            check_download(
                &d,
                media
                    .get(&d.source.source_id)
                    .cloned()
                    .ok_or_else(|| err("Fixture missing"))?,
            )
            .map_err(err)?
        } else {
            fetch_candidate(&client, &d).await.map_err(err)?
        };
        let id = Uuid::new_v4().simple().to_string();
        let filename = format!("{id}.{}", d.ext);
        let path = a.root.join("media").join(&filename);
        // Reserve accounting first; an interrupted process cannot invisibly
        // bypass the persistent sourced-media budget on its next startup.
        staged
            .create(
                a.root.join("media").join(format!("{id}.web")),
                bytes.len().to_string().as_bytes(),
            )
            .await
            .map_err(err)?;
        staged.create(path.clone(), &bytes).await.map_err(err)?;
        validate_image(&path, d.ext).await.map_err(err)?;
        assets.push(Asset {
            id,
            name: d.source.title.clone(),
            kind: "image".into(),
            url: format!("/media/{filename}"),
            duration: 0.,
            source: Some(d.source),
            voiceover: None,
            efhub_capture: None,
        });
    }
    let mut i = a.inner.lock().await;
    exact_context(&i, &headers, &req.project_id, req.revision)?;
    if busy(&i) || a.proxies.is_busy() || a.visual_inspector.is_busy() {
        return Err(conflict("Project became busy; sources were not added"));
    }
    let mut next = i.p.clone();
    next.assets.extend(assets.iter().cloned());
    next.validate().map_err(err)?;
    next.revision = next
        .revision
        .checked_add(1)
        .ok_or_else(|| err("Revision limit reached"))?;
    let mut history = i.history.clone();
    history.push(i.p.clone());
    crate::projects::bound(&mut history);
    save_current(&a.root, &i, &next, &history, &[]).map_err(err)?;
    i.history = history;
    i.redo.clear();
    i.p = next;
    // No await or fallible operation between durable save and releasing cleanup.
    staged.keep = true;
    event(
        &mut i,
        "Assets",
        "committed",
        &format!(
            "Imported {} licensed web visuals with source credits",
            assets.len()
        ),
        None,
    );
    Ok(Json(json!({"assets":assets,"revision":i.p.revision})))
}
/// Scoped web generation must use exactly these freshly imported visuals as
/// its candidate inventory, not the first 30 old visuals in the workspace.
pub fn scoped_visuals(assets: &[Asset], ids: Option<&[String]>) -> Result<Vec<Asset>, String> {
    let Some(ids) = ids else {
        return Ok(assets
            .iter()
            .filter(|a| ["image", "video"].contains(&a.kind.as_str()))
            .take(30)
            .cloned()
            .collect());
    };
    if ids.is_empty() || ids.len() > MAX_IMPORT {
        return Err("Select one to three imported web visuals".into());
    }
    let mut seen = HashSet::new();
    ids.iter()
        .map(|id| {
            if !seen.insert(id) {
                return Err("Duplicate visual scope ID".into());
            }
            assets
                .iter()
                .find(|a| {
                    a.id == *id
                        && a.source.is_some()
                        && ["image", "video"].contains(&a.kind.as_str())
                })
                .cloned()
                .ok_or_else(|| {
                    "Scoped visual is missing from this project or is not sourced media".into()
                })
        })
        .collect()
}
pub fn plan_uses_scoped_visual(plan: &crate::model::Plan, visuals: &[Asset]) -> bool {
    plan.scenes
        .iter()
        .enumerate()
        .any(|(idx, s)| crate::model::match_visual(s, visuals, idx).is_some())
}
pub fn credits(project: &Project) -> Option<String> {
    let used: HashSet<_> = project
        .clips
        .iter()
        .filter(|c| c.track == "Media")
        .map(|c| c.asset_id.as_str())
        .collect();
    let mut out = String::from(
        "EDIT GENJUTSU — WEB SOURCE CREDITS\n\nMedia may have been cropped, resized, recolored, animated or otherwise edited. Include these credits and relevant source links when publishing the video. Verify rights and other restrictions for your intended use.\n\n",
    );
    let mut count = 0;
    for asset in &project.assets {
        if !used.contains(asset.id.as_str()) {
            continue;
        }
        if let Some(c) = &asset.efhub_capture {
            count += 1;
            out.push_str(&format!("{}\nFull public viewport reference: {}\n{}; observed OVR {} {}, {} {} (bonus {}).\nCapture SHA-256: {}\nNo artwork reuse license verified. Review publication rights and compare displayed condition to selected overlay.\n\n",asset.name,c.source_url,c.label(),c.display_ovr,c.display_role,c.display_stat_label,c.display_stat_value,c.display_stat_bonus,c.sha256));
        }
        if let Some(s) = &asset.source {
            count += 1;
            out.push_str(&format!(
                "{}\nCreator/credit: {}\nSource: {}\nLicense: {} — {}\n\n",
                s.title,
                if s.author.is_empty() {
                    "Unspecified"
                } else {
                    &s.author
                },
                s.page,
                s.license,
                s.license_url
            ));
        }
    }
    if let Some(dataset) = &project.sports_dataset {
        count += 1;
        out.push_str(&dataset.credits(project.sports_build_mode));
        if !project.sports_media.is_empty() {
            out.push_str("User explicitly mapped local full card-screen captures (including contextual page captures when present) to player IDs; no isolated artwork was fetched or extracted. Verify publishing rights for these captures.\n");
        }
    }
    if let Some(pack)=&project.fact_research{
        count+=1;
        out.push_str(&crate::fact_explainer::credits(pack));
    }
    if let Some(story)=&project.data_story {
        count+=1;
        out.push_str(&crate::data_story::credits_for_project(story,project));
    }
    if let Some(comparison)=&project.research_comparison {
        count+=1;
        match crate::research_comparison::credits_for_project(comparison,project) {
            Ok(credits)=>out.push_str(&credits),
            Err(_)=>out.push_str("WARNING: Research comparison snapshot invalid; no source claim is established.\n"),
        }
    }
    (count > 0).then_some(out)
}
pub async fn module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/sources.mjs"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn page(id: u64, license: &str, license_url: &str, download: &str) -> Value {
        json!({"pageid":id,"ns":6,"title":format!("File:Fixture {id}.png"),"index":id,"imagerepository":"local",
        "imageinfo":[{"size":128,"width":64,"height":96,"mime":"image/png","sha1":"0123456789012345678901234567890123456789",
         "url":download,"descriptionurl":format!("https://commons.wikimedia.org/wiki/File:Fixture_{id}.png"),
         "extmetadata":{"LicenseShortName":{"value":license},"LicenseUrl":{"value":license_url},
         "Artist":{"value":"<a href=\"//example.com/artist\">Test &amp; Author</a>"},
         "Copyrighted":{"value":"True"},"Restrictions":{"value":""}}}]})
    }
    const URL: &str = "https://upload.wikimedia.org/wikipedia/commons/a/ab/Fixture.png?tracking=1";
    const LICENSE: &str = "https://creativecommons.org/licenses/by/4.0/";
    fn named_page(id:u64,title:&str,hash:&str,w:u64,h:u64)->Value {
        let mut p=page(id,"CC BY 4.0",LICENSE,URL);
        p["title"]=json!(format!("File:{title}.png"));
        p["imageinfo"][0]["sha1"]=json!(hash);
        p["imageinfo"][0]["width"]=json!(w);
        p["imageinfo"][0]["height"]=json!(h);
        p
    }
    #[test]
    fn recommendations_use_real_ids_and_avoid_redundant_or_off_topic_defaults(){
        let h=|n:u64|format!("{n:040x}");
        let pages=vec![
            named_page(1,"Actor studio portrait",&h(1),1600,1200),
            named_page(2,"Kerala monsoon waterfalls Athirappilly",&h(2),160,100),
            named_page(3,"Kerala monsoon waterfalls Athirappilly cropped 2025",&h(3),1800,1200),
            named_page(4,"Kerala monsoon waterfalls lush river duplicate",&h(3),1800,1200),
            named_page(5,"Kerala monsoon waterfalls Vazhachal rocky stream",&h(5),1200,1600),
            named_page(6,"Kerala monsoon waterfalls Meenmutty rainforest",&h(6),1440,1800),
            named_page(7,"Kerala monsoon waterfalls Athirappilly copy 2",&h(7),1200,1200),
        ];
        let candidates=parse_candidates(&json!({"query":{"pages":pages}}));
        let ids=recommended_ids("Kerala monsoon waterfalls",&candidates);
        assert_eq!(ids.len(),3);
        assert_eq!(ids,recommended_ids("Kerala monsoon waterfalls",&candidates));
        let names=ids.iter().map(|id|candidates.iter().find(|c|c.id==*id).unwrap().source.source_id.as_str()).collect::<Vec<_>>();
        assert_eq!(names,["commons:3","commons:5","commons:6"]);
        // Complete result set stays available for explicit manual review.
        assert_eq!(candidates.len(),7);
        assert_eq!(candidates[0].source.source_id,"commons:1");
    }
    #[test]
    fn recommendations_canonical_sha1_and_sparse_title_evidence(){
        let hex="a9993e364706816aba3e25717850c26c9cd0d89d";
        let base36="jt72fo5t4yobf0qugwuczbwj07max7h";
        assert_eq!(canonical_sha1(hex),canonical_sha1(base36));
        let v=json!({"query":{"pages":[
           named_page(1,"Hidden archive 2024",hex,900,900),
           named_page(2,"Different archival title",base36,900,900),
           named_page(3,"Landscape postcard","0000000000000000000000000000000000000003",900,900)
        ]}});
        let candidates=parse_candidates(&v);
        let ids=recommended_ids("東京",&candidates);
        assert_eq!(ids,vec![candidates[0].id.clone(),candidates[2].id.clone()]);
        assert!(recommended_ids("topic",&[]).is_empty());
        let terms=title_terms("KTM 390 Adventure X",None);
        assert!(terms.contains("390"));
        assert!(!title_terms("KTM 390 Adventure 2025 cropped",Some(&terms)).contains("2025"));
    }
    #[test]
    fn recommendations_do_not_confuse_generic_query_words_with_duplicate_subjects(){
        let h=|n:u64|format!("{n:040x}");
        let candidates=parse_candidates(&json!({"query":{"pages":[
            named_page(1,"Kerala waterfall",&h(1),1000,1000),
            named_page(2,"Kerala waterfall Athirappilly",&h(2),1000,1000),
            named_page(3,"Kerala waterfall Vazhachal",&h(3),1000,1000),
            named_page(4,"Actor studio portrait",&h(4),1800,1800)
        ]}}));
        let ids=recommended_ids("Kerala waterfall",&candidates);
        assert_eq!(ids.len(),3);
        assert!(!ids.contains(&candidates[3].id));
    }
    #[test]
    fn metadata_is_fail_closed_and_sorted() {
        let mut restricted = page(1, "CC BY 4.0", LICENSE, URL);
        restricted["imageinfo"][0]["extmetadata"]["Restrictions"]["value"] = json!("trademark");
        let mut too_large = page(2, "CC BY 4.0", LICENSE, URL);
        too_large["imageinfo"][0]["size"] = json!(MAX_BYTES + 1);
        let mut too_many_pixels = page(3, "CC BY 4.0", LICENSE, URL);
        too_many_pixels["imageinfo"][0]["width"] = json!(MAX_ASSET_DIM + 1);
        let mut missing_credit = page(4, "CC BY 4.0", LICENSE, URL);
        missing_credit["imageinfo"][0]["extmetadata"]["Artist"]["value"] = json!("");
        let v = json!({"query":{"pages":[
          page(20,"CC BY 4.0",LICENSE,URL),
          page(10,"CC BY 4.0",LICENSE,URL),
          page(5,"CC BY-SA 4.0","https://creativecommons.org/licenses/by-sa/4.0/",URL),
          page(6,"CC BY 4.0","https://creativecommons.org/licenses/by-nc/4.0/",URL),
          page(7,"CC BY 4.0",LICENSE,"https://upload.wikimedia.org.evil.test/wikipedia/commons/a.png"),
          page(8,"CC BY 4.0",LICENSE,"http://upload.wikimedia.org/wikipedia/commons/a.png"),
          page(9,"CC BY 4.0",LICENSE,"https://upload.wikimedia.org@127.0.0.1/wikipedia/commons/a.png"),
          page(11,"CC BY 4.0",LICENSE,"https://upload.wikimedia.org/wikipedia/commons/thumb/a.png"),
          restricted,too_large,too_many_pixels,missing_credit
        ]}});
        let found = parse_candidates(&v);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].source.source_id, "commons:10");
        assert_eq!(found[0].source.author, "Test & Author");
        assert_eq!(
            found[0].download.as_str(),
            "https://upload.wikimedia.org/wikipedia/commons/a/ab/Fixture.png"
        );
        let j = serde_json::to_value(&found).unwrap();
        assert!(j[0].get("download").is_none());
        assert!(j[0].get("ext").is_none());
        assert!(plain("<script>alert(1)</script>").is_none());
        let cc0 = page(
            21,
            "CC0",
            "http://creativecommons.org/publicdomain/zero/1.0/deed.en",
            URL,
        );
        let accepted = parse_candidates(&json!({"query":{"pages":[cc0]}}));
        assert_eq!(
            accepted[0].source.license_url,
            "https://creativecommons.org/publicdomain/zero/1.0/"
        );
        let fake = page(
            22,
            "CC0",
            "https://creativecommons.org/publicdomain/zero/1.0/deed.en/unknown",
            URL,
        );
        assert!(parse_candidates(&json!({"query":{"pages":[fake]}})).is_empty());
        assert!(rechecked(&found, &found).is_ok());
        let mut changed = found.clone();
        changed[0].source.author = "Different".into();
        assert!(rechecked(&found, &changed).is_err());
        let mut missing = page(8, "CC BY 4.0", LICENSE, URL);
        missing["imageinfo"][0]["extmetadata"]
            .as_object_mut()
            .unwrap()
            .remove("Restrictions");
        assert!(parse_candidates(&json!({"query":{"pages":[missing]}})).is_empty());
        assert!(sha_matches(
            b"abc",
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        ));
        assert!(!sha_matches(
            b"abc",
            "b9993e364706816aba3e25717850c26c9cd0d89d"
        ));
        assert!(plain("x&#x202E;y").is_none());
        assert_eq!(plain("A &lt; B &amp; C").as_deref(), Some("A < B & C"));
    }
    #[test]
    fn openverse_is_discovery_only_and_whitelisted() {
        let r = |u: &str, license: &str, source: &str, mature: bool| json!({"source":source,"provider":source,"mature":mature,"license":license,"foreign_landing_url":u,"url":"http://127.0.0.1/ignored.png"});
        let result = json!({"results":[
          r("https://commons.wikimedia.org/w/index.php?curid=2","cc0","wikimedia",false),
          r("https://commons.wikimedia.org/w/index.php?curid=1","by","wikimedia",false),
          r("https://commons.wikimedia.org/w/index.php?curid=2","cc0","wikimedia",false),
          r("https://commons.wikimedia.org/w/index.php?curid=4","by-sa","wikimedia",false),
          r("https://commons.wikimedia.org.evil.test/w/index.php?curid=5","by","wikimedia",false),
          r("https://commons.wikimedia.org/w/index.php?curid=6&redirect=1","by","wikimedia",false),
          r("https://commons.wikimedia.org/w/index.php?curid=7","by","flickr",false),
          r("https://commons.wikimedia.org/w/index.php?curid=8","by","wikimedia",true)
        ]});
        assert_eq!(openverse_ids(&result), vec!["2", "1"]);
    }
    #[test]
    fn ids_revision_expiry_and_query_only() {
        let c = parse_candidates(&json!({"query":{"pages":[page(1,"CC BY 4.0",LICENSE,URL)]}}))
            .remove(0);
        let req = |ids, revision| ImportRequest {
            search_id: "fixture".into(),
            ids,
            project_id: "project".into(),
            revision,
        };
        let cache = |created| Search {
            id: "fixture".into(),
            project_id: "project".into(),
            revision: 12,
            created,
            candidates: vec![c.clone()],
        };
        assert!(selected(cache(Instant::now()), &req(vec![c.id.clone()], 12)).is_ok());
        assert!(selected(cache(Instant::now()), &req(vec![c.id.clone()], 13)).is_err());
        assert!(
            selected(
                cache(Instant::now()),
                &req(vec![c.id.clone(), c.id.clone()], 12)
            )
            .is_err()
        );
        assert!(
            selected(
                cache(Instant::now()),
                &req(vec!["https://evil.test/a.png".into()], 12)
            )
            .is_err()
        );
        assert!(
            selected(
                cache(Instant::now() - Duration::from_secs(601)),
                &req(vec![c.id], 12)
            )
            .is_err()
        );
        assert!(valid_query("   ").is_err());
        assert!(valid_query(&"a".repeat(161)).is_err());
        assert_eq!(valid_query(" waterfall ").unwrap(), "waterfall");
        assert!(serde_json::from_value::<ImportRequest>(json!({"search_id":"x","ids":[],"project_id":"p","revision":1,"url":"http://localhost"})).is_err());
    }
    #[test]
    fn provenance_roundtrip_and_credits_only_used_assets() {
        let c = parse_candidates(
            &json!({"query":{"pages":[page(1,"CC BY 4.0",LICENSE,URL),page(2,"CC BY 4.0",LICENSE,URL)]}}),
        );
        let mut p = Project::default();
        for (idx, c) in c.into_iter().enumerate() {
            p.assets.push(Asset {
                id: idx.to_string(),
                name: c.source.title.clone(),
                kind: "image".into(),
                url: format!("/media/{idx}.png"),
                duration: 0.,
                source: Some(c.source),
                voiceover: None,
                efhub_capture: None,
            })
        }
        assert!(credits(&p).is_none());
        let mut clip = crate::model::Clip::new("Media", 0., 1., "");
        clip.asset_id = "1".into();
        p.clips.push(clip);
        let round: Project = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(round, p);
        let out = credits(&round).unwrap();
        assert!(out.contains("Fixture 2.png"));
        assert!(!out.contains("Fixture 1.png"));
        assert!(out.contains(LICENSE));
        let chosen = scoped_visuals(&round.assets, Some(&["1".into()])).unwrap();
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].id, "1");
        assert!(scoped_visuals(&round.assets, Some(&["missing".into()])).is_err());
        assert!(scoped_visuals(&round.assets, Some(&["1".into(), "1".into()])).is_err());
        let mut plan = crate::model::rule_plan("fixture");
        assert!(plan_uses_scoped_visual(&plan, &chosen));
        for scene in &mut plan.scenes {
            scene.creative.visual = "orbit".into();
        }
        assert!(!plan_uses_scoped_visual(&plan, &chosen));
        let old: Asset = serde_json::from_value(
            json!({"id":"old","name":"old","kind":"image","url":"/media/old.png","duration":0}),
        )
        .unwrap();
        assert!(old.source.is_none());
    }
    #[tokio::test]
    async fn real_decode_and_staging_cleanup() {
        let root = std::env::temp_dir().join(format!("eg-source-test-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let path = root.join("fixture.png");
        // Actual locally generated still-image fixture, not a fetched work.
        let status = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=red:s=64x96",
                "-frames:v",
                "1",
                "-threads",
                "1",
            ])
            .arg(&path)
            .status()
            .await
            .unwrap();
        assert!(status.success());
        let bytes = fs::read(&path).unwrap();
        assert!(image_signature(&bytes, "png"));
        assert!(!image_signature(b"<html>wrong</html>", "png"));
        assert!(validate_image(&path, "png").await.is_ok());
        assert!(validate_image(&path, "jpg").await.is_err());
        let s = root.join("staged.png");
        {
            let mut staged = Staged::new();
            staged.create(s.clone(), &bytes).await.unwrap();
            assert!(s.exists());
        }
        assert!(!s.exists());
        fs::remove_dir_all(root).unwrap();
    }
    #[tokio::test]
    async fn handler_import_from_mock_metadata_and_original_bytes() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, AtomicUsize},
        };
        let root = std::env::temp_dir().join(format!("eg-source-handler-{}", Uuid::new_v4()));
        fs::create_dir_all(root.join("media")).unwrap();
        let path = root.join("fixture.png");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=red:s=64x96",
                    "-frames:v",
                    "1",
                    "-threads",
                    "1"
                ])
                .arg(&path)
                .status()
                .await
                .unwrap()
                .success()
        );
        let bytes = fs::read(path).unwrap();
        let h = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, &bytes);
        let hash = h
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let mut p = page(1, "CC BY 4.0", LICENSE, URL);
        p["imageinfo"][0]["size"] = json!(bytes.len());
        p["imageinfo"][0]["sha1"] = json!(hash);
        let fixture = json!({"query":{"pages":[p]}});
        let (active, saved) = crate::projects::open(&root).unwrap();
        let revision = saved.project.revision;
        let manager = Arc::new(Manager::new());
        *manager.fixture.lock().await = Some((
            fixture.clone(),
            std::collections::HashMap::from([("commons:1".into(), bytes.clone())]),
        ));
        let a = App {
            inner: Arc::new(Mutex::new(crate::Inner {
                p: saved.project,
                active_id: active.clone(),
                label: saved.label,
                events: vec![],
                seq: 0,
                history: saved.history,
                redo: saved.redo,
                running: false,
                exports: std::collections::HashMap::new(),
            })),
            root: Arc::new(root.clone()),
            token: Arc::new("fixture".into()),
            cancel: Arc::new(AtomicBool::new(false)),
            uploads: Arc::new(AtomicUsize::new(0)),
            proxies: Arc::new(crate::proxy::Manager::new(&root)),
            sources: manager.clone(),
            stock_video: Arc::new(crate::stock_video::Manager::new()),
            voiceover: Arc::new(crate::voiceover::Manager::new()),
            topic_research:Arc::new(crate::topic_research::Manager::new()),
            visual_inspector: Arc::new(crate::visual::Inspector::new()),
        };
        let search_req = || SearchRequest {
            query: "public synthetic fixture".into(),
            project_id: active.clone(),
            revision,
        };
        let Json(results) = search(State(a.clone()), HeaderMap::new(), Json(search_req()))
            .await
            .unwrap();
        assert_eq!(results["recommended_ids"],json!([results["candidates"][0]["id"].as_str().unwrap()]));
        let req = || ImportRequest {
            search_id: results["search_id"].as_str().unwrap().into(),
            ids: vec![results["candidates"][0]["id"].as_str().unwrap().into()],
            project_id: active.clone(),
            revision,
        };
        // Recheck detects stale rights before the fixture can be downloaded.
        let mut changed = fixture.clone();
        changed["query"]["pages"][0]["imageinfo"][0]["extmetadata"]["LicenseShortName"]["value"] =
            json!("CC BY-SA 4.0");
        *manager.fixture.lock().await = Some((
            changed,
            std::collections::HashMap::from([("commons:1".into(), bytes.clone())]),
        ));
        assert!(
            import(State(a.clone()), HeaderMap::new(), Json(req()))
                .await
                .is_err()
        );
        assert_eq!(a.inner.lock().await.p.revision, revision);
        assert_eq!(fs::read_dir(root.join("media")).unwrap().count(), 0);
        *manager.fixture.lock().await = Some((
            fixture,
            std::collections::HashMap::from([("commons:1".into(), bytes.clone())]),
        ));
        let Json(results) = search(State(a.clone()), HeaderMap::new(), Json(search_req()))
            .await
            .unwrap();
        let req = ImportRequest {
            search_id: results["search_id"].as_str().unwrap().into(),
            ids: vec![results["candidates"][0]["id"].as_str().unwrap().into()],
            project_id: active.clone(),
            revision,
        };
        let Json(imported) = import(State(a.clone()), HeaderMap::new(), Json(req))
            .await
            .unwrap();
        assert_eq!(imported["revision"], revision + 1);
        let s = crate::projects::load(&root, &active).unwrap();
        assert_eq!(s.project.assets.len(), 1);
        assert_eq!(s.history.len(), 1);
        let asset = &s.project.assets[0];
        assert_eq!(asset.source.as_ref().unwrap().license, "CC BY 4.0");
        let local = root.join(asset.url.strip_prefix('/').unwrap());
        assert_eq!(fs::read(local).unwrap(), bytes);
        assert_eq!(web_disk(&root).unwrap(), bytes.len() as u64);
        assert_eq!(a.uploads.load(Ordering::SeqCst), 0);
        drop(a);
        fs::remove_dir_all(root).unwrap();
    }
}
