//! Explicit local, text-only Agent Skills library. Imported Markdown and
//! references are untrusted planning data, never executable tools or paths.
use crate::{App,Api,ErrApi,busy,err,conflict,require_context};
use axum::{Json,extract::{State,Multipart},http::{HeaderMap,StatusCode}};
use serde::{Deserialize,Serialize};
use serde_json::{Value,json};
use std::{collections::{BTreeMap,HashSet},fs::{self,File,OpenOptions},io::{Read,Write,Cursor},path::Path};

const MAX_MARKDOWN:usize=64*1024;
const MAX_FRONTMATTER:usize=16*1024;
const MAX_REFERENCE:usize=48*1024;
const MAX_TEXT:usize=192*1024;
const MAX_FILES:usize=40;
const MAX_SKILLS:usize=32;
const MAX_STORE:usize=12*1024*1024;
const MAX_ZIP:usize=10*1024*1024;
const MAX_EXPANDED:u64=20*1024*1024;
const MAX_ZIP_ENTRIES:usize=128;
const MAX_CONTEXT:usize=64*1024;
const MAX_SELECTED:usize=2;
const STORE_NAME:&str="skill-library-v1.json";
const EMPTY:&str="A skill needs a YAML frontmatter with name and description.";

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct SkillRevision{pub id:String,pub revision:u64,pub hash:String}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillId{pub id:String}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Resource{pub path:String,pub text:String}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct FileInfo{pub path:String,pub bytes:u64,pub supported:bool}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct SkillMetadata {
    pub id:String,pub name:String,pub description:String,pub revision:u64,pub hash:String,
    #[serde(skip_serializing_if="Option::is_none")] pub license:Option<String>,
    #[serde(skip_serializing_if="Option::is_none")] pub compatibility:Option<String>,
    #[serde(default,skip_serializing_if="BTreeMap::is_empty")] pub metadata:BTreeMap<String,String>,
    #[serde(skip_serializing_if="Option::is_none")] pub allowed_tools:Option<String>,
    pub files:Vec<FileInfo>,
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
struct Record{
    meta:SkillMetadata,
    markdown:String,resources:Vec<Resource>,
}

#[derive(Clone,Debug,Serialize)]
pub struct SelectedSkill {
    pub id:String,pub name:String,pub description:String,pub revision:u64,pub hash:String,
    pub markdown:String,pub resources:Vec<Resource>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileInput{path:String,text:Option<String>,bytes:Option<u64>}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportSkill{
    authorized:bool,markdown:String,
    #[serde(default)] files:Vec<FileInput>,
    replace:Option<SkillRevision>,
}

#[derive(Deserialize)]
struct Frontmatter{
    name:String,description:String,
    license:Option<String>,compatibility:Option<String>,
    #[serde(default)] metadata:BTreeMap<String,String>,
    #[serde(rename="allowed-tools")] allowed_tools:Option<String>,
}

#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Library{schema:u32,revision:u64,skills:Vec<Record>}
impl Default for Library{fn default()->Self{Self{schema:1,revision:0,skills:Vec::new()}}}

fn hash(data:&[u8])->String{
    ring::digest::digest(&ring::digest::SHA256,data).as_ref().iter().map(|b|format!("{b:02x}")).collect()
}
fn valid_digest(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
fn valid_revision(r:&SkillRevision)->bool{valid_digest(&r.id)&&valid_digest(&r.hash)&&r.revision>0}
fn valid_name(name:&str)->bool{
    !name.is_empty()&&name.len()<=64&&!name.starts_with('-')&&!name.ends_with('-')&&!name.contains("--")
        &&name.bytes().all(|b|b.is_ascii_lowercase()||b.is_ascii_digit()||b==b'-')
}
fn valid_text(s:&str,max:usize)->bool{
    s.len()<=max&&!s.chars().any(|c|c.is_control()&&!matches!(c,'\r'|'\n'|'\t'))
}
fn field_text(s:&str,max:usize)->bool{
    !s.trim().is_empty()&&s.chars().count()<=max&&valid_text(s,max*4)
}
fn frontmatter(markdown:&str)->Result<Frontmatter,String>{
    if !valid_text(markdown,MAX_MARKDOWN){return Err("SKILL.md exceeds 64 KiB or contains invalid text".into());}
    let mut lines=markdown.strip_prefix('\u{feff}').unwrap_or(markdown).split_inclusive('\n');
    fn line(s:&str)->&str{s.trim_end_matches(['\r','\n'])}
    if lines.next().map(line)!=Some("---"){return Err(EMPTY.into());}
    let mut header=String::new();let mut closed=false;
    for raw in lines{
        if line(raw)=="---"{closed=true;break;}
        if header.len()+raw.len()>MAX_FRONTMATTER{return Err("Skill YAML frontmatter exceeds 16 KiB".into());}
        header.push_str(raw);
    }
    if !closed{return Err(EMPTY.into());}
    let mut budget=serde_saphyr::Budget::default();
    budget.max_events=512;budget.max_depth=8;budget.max_nodes=256;budget.max_documents=1;
    budget.max_aliases=0;budget.max_anchors=0;budget.flow_nesting_limit=8;
    budget.max_total_scalar_bytes=MAX_FRONTMATTER;
    let mut options=serde_saphyr::Options::default();
    options.budget=Some(budget);options.emit_comments=false;
    options.duplicate_keys=serde_saphyr::DuplicateKeyPolicy::Error;options.reject_unsupported_tags=true;
    let front:Frontmatter=serde_saphyr::from_str_with_options(&header,options)
        .map_err(|_|"Invalid or unsupported skill YAML frontmatter")?;
    if !valid_name(&front.name){
        return Err("Skill name must be 1–64 lowercase ASCII letters/digits/hyphens, with no leading, trailing or consecutive hyphens".into());
    }
    if !field_text(&front.description,1024){return Err("Skill description must be 1–1024 characters".into());}
    if front.license.as_ref().is_some_and(|s|!field_text(s,512))
        ||front.compatibility.as_ref().is_some_and(|s|!field_text(s,500))
        ||front.allowed_tools.as_ref().is_some_and(|s|!field_text(s,1024))
        ||front.metadata.len()>32||front.metadata.iter().any(|(k,v)|!field_text(k,128)||!valid_text(v,2048)){
        return Err("Skill optional metadata exceeds supported text limits".into());
    }
    Ok(front)
}

fn safe_path(path:&str)->bool{
    !path.is_empty()&&path.len()<=240&&!path.contains(['\\',':'])&&!path.chars().any(|c|c.is_control())
        &&path.split('/').all(|p|!p.is_empty()&&!p.starts_with('.')&&p.trim()==p&&!p.ends_with('.'))
}
fn supported_reference(path:&str)->bool{
    path.starts_with("references/")&&path.rsplit_once('.').is_some_and(|(_,e)|
        ["md","txt","json","yaml","yml","csv","tsv"].contains(&e.to_ascii_lowercase().as_str()))
}
fn nested_package(path:&str)->bool{
    let name=path.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    name=="skill.md"||name.ends_with(".zip")
}
fn paths_collide(paths:&HashSet<String>,path:&str)->bool{
    // Reject file-versus-directory ambiguity as well as identical names.
    paths.iter().any(|p|p==path||p.strip_prefix(path).is_some_and(|s|s.starts_with('/'))
        ||path.strip_prefix(p).is_some_and(|s|s.starts_with('/')))
}
fn record(markdown:String,files:Vec<FileInput>,revision:u64)->Result<Record,String>{
    let front=frontmatter(&markdown)?;
    if files.len()>MAX_FILES{return Err("A skill may contain at most 40 resource files".into());}
    let mut seen=HashSet::new();let mut inventory=Vec::new();let mut resources=Vec::new();
    let mut total=markdown.len();let mut declared_total=markdown.len()as u64;
    for f in files{
        let key=f.path.to_lowercase();
        if !safe_path(&f.path)||nested_package(&f.path)||paths_collide(&seen,&key){
            return Err("Unsafe, duplicate, overlapping or nested skill resource path".into());
        }
        seen.insert(key);
        let supported=supported_reference(&f.path);
        let bytes=if supported{
            let text=f.text.ok_or("A supported reference requires explicit UTF-8 text")?;
            if !valid_text(&text,MAX_REFERENCE){return Err("Reference exceeds 48 KiB or contains invalid text".into());}
            let bytes=text.len()as u64;
            if f.bytes.is_some_and(|n|n!=bytes){return Err("Reference byte count does not match text".into());}
            total=total.checked_add(text.len()).ok_or("Skill text too large")?;
            if total>MAX_TEXT{return Err("Combined skill text exceeds 192 KiB".into());}
            resources.push(Resource{path:f.path.clone(),text});bytes
        }else{
            if f.text.is_some(){return Err("Scripts, assets and unsupported files are inventory only; send no contents".into());}
            f.bytes.ok_or("Unsupported file requires declared byte count")?
        };
        declared_total=declared_total.checked_add(bytes).ok_or("Resource inventory too large")?;
        if declared_total>MAX_EXPANDED{return Err("Resource inventory exceeds 20 MiB".into());}
        inventory.push(FileInfo{path:f.path,bytes,supported});
    }
    inventory.sort_by(|a,b|a.path.cmp(&b.path));resources.sort_by(|a,b|a.path.cmp(&b.path));
    let hash=hash(&serde_json::to_vec(&(&markdown,&inventory,&resources)).map_err(|_|"Skill hash failed")?);
    let meta=SkillMetadata{id:crate::skill_library::hash(front.name.as_bytes()),name:front.name,description:front.description,
        revision,hash,license:front.license,compatibility:front.compatibility,metadata:front.metadata,
        allowed_tools:front.allowed_tools,files:inventory};
    Ok(Record{meta,markdown,resources})
}

fn load(root:&Path)->Result<Library,String>{
    let path=root.join(STORE_NAME);
    let info=match fs::symlink_metadata(&path){
        Ok(m)=>m,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(Library::default()),
        Err(_)=>return Err("Skill library is unavailable".into())
    };
    if !info.is_file()||info.len()>MAX_STORE as u64{return Err("Skill library is not a bounded regular file".into());}
    let mut bytes=Vec::new();File::open(path).map_err(|_|"Skill library unavailable")?
        .take((MAX_STORE+1)as u64).read_to_end(&mut bytes).map_err(|_|"Skill library read failed")?;
    if bytes.len()>MAX_STORE{return Err("Skill library exceeds storage limit".into());}
    let library:Library=serde_json::from_slice(&bytes).map_err(|_|"Skill library is invalid; no changes made")?;
    if library.schema!=1||library.skills.len()>MAX_SKILLS{return Err("Skill library schema or inventory invalid".into());}
    let mut ids=HashSet::new();
    for skill in &library.skills{
        let m=&skill.meta;
        if !ids.insert(&m.id)||!valid_digest(&m.id)||!valid_digest(&m.hash)||m.revision==0||m.revision>library.revision
            ||m.files.len()>MAX_FILES||skill.resources.len()>MAX_FILES{
            return Err("Stored skill identity or inventory is invalid".into());
        }
        let files=m.files.iter().map(|f|FileInput{path:f.path.clone(),bytes:Some(f.bytes),
            text:skill.resources.iter().find(|r|r.path==f.path).map(|r|r.text.clone())}).collect();
        let rebuilt=record(skill.markdown.clone(),files,m.revision)?;
        if &rebuilt!=skill{return Err("Stored skill checksum or metadata does not match".into());}
    }
    Ok(library)
}
fn save(root:&Path,library:&Library)->Result<(),String>{
    let bytes=serde_json::to_vec(library).map_err(|_|"Skill library encoding failed")?;
    if bytes.len()>MAX_STORE{return Err("Skill library storage limit reached".into());}
    let path=root.join(STORE_NAME);
    let temp=root.join(format!(".skill-save-{}.tmp",uuid::Uuid::new_v4().simple()));
    let result=(||->Result<(),String>{
        let mut opts=OpenOptions::new();opts.write(true).create_new(true);
        #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
        let mut f=opts.open(&temp).map_err(|_|"Skill library temporary save unavailable")?;
        f.write_all(&bytes).map_err(|_|"Skill library write failed")?;
        f.sync_all().map_err(|_|"Skill library sync failed")?;
        fs::rename(&temp,&path).map_err(|_|"Skill library atomic save failed")?;
        if let Err(e)=File::open(root).and_then(|d|d.sync_all()){eprintln!("Skill directory sync unavailable: {e}");}
        Ok(())
    })();
    if result.is_err(){let _=fs::remove_file(temp);}
    result
}
fn metadata_list(l:&Library)->Vec<&SkillMetadata>{
    let mut m=l.skills.iter().map(|r|&r.meta).collect::<Vec<_>>();
    m.sort_by(|a,b|a.name.cmp(&b.name));m
}
fn match_revision(m:&SkillMetadata,r:&SkillRevision)->bool{
    m.id==r.id&&m.hash==r.hash&&m.revision==r.revision
}
fn gate(a:&App,i:&crate::Inner,headers:&HeaderMap)->Result<(),ErrApi>{
    if headers.get("x-eg-token").and_then(|v|v.to_str().ok())!=Some(a.token.as_str()){
        return Err((StatusCode::FORBIDDEN,Json(json!({"error":"Skill library requires local session authorization"}))));
    }
    if headers.get("x-eg-project").is_none(){return Err(conflict("Refresh the active project before opening the skill library"));}
    require_context(i,headers)
}
fn apply_import(root:&Path,request:ImportSkill)->Result<Value,ErrApi>{
    if !request.authorized{return Err(err("Confirm you are authorized to import and use this skill"));}
    let mut l=load(root).map_err(err)?;
    let revision=l.revision.checked_add(1).ok_or_else(||err("Skill library revision exhausted"))?;
    let candidate=record(request.markdown,request.files,revision).map_err(err)?;
    let existing=l.skills.iter().position(|s|s.meta.id==candidate.meta.id);
    match (existing,request.replace){
        (Some(k),Some(expected)) if valid_revision(&expected)&&match_revision(&l.skills[k].meta,&expected)=>{
            l.skills[k]=candidate.clone();
        }
        (Some(_),_)=>return Err(conflict("Skill name already exists; explicitly replace its exact current revision")),
        (None,Some(_))=>return Err(conflict("Skill to replace is missing or has a different name")),
        (None,None)=>{
            if l.skills.len()>=MAX_SKILLS{return Err(err("Skill library supports at most 32 skills"));}
            l.skills.push(candidate.clone());
        }
    }
    l.revision=revision;save(root,&l).map_err(err)?;
    Ok(json!({"skill":candidate.meta,"skills":metadata_list(&l),"library_revision":l.revision}))
}
pub async fn list(State(a):State<App>,headers:HeaderMap)->Api<Value>{
    let i=a.inner.lock().await;gate(&a,&i,&headers)?;
    let l=load(&a.root).map_err(err)?;
    Ok(Json(json!({"skills":metadata_list(&l),"library_revision":l.revision})))
}
pub async fn detail(State(a):State<App>,headers:HeaderMap,Json(r):Json<SkillId>)->Api<Value>{
    let i=a.inner.lock().await;gate(&a,&i,&headers)?;
    if !valid_digest(&r.id){return Err(err("Invalid skill ID"));}
    let l=load(&a.root).map_err(err)?;
    let skill=l.skills.iter().find(|s|s.meta.id==r.id).ok_or_else(||err("Unknown skill"))?;
    let mut preview=serde_json::to_value(&skill.meta).map_err(|_|err("Skill preview unavailable"))?;
    preview["markdown"]=json!(skill.markdown);
    preview["resources"]=json!(skill.resources);
    Ok(Json(json!({"skill":preview})))
}
pub async fn import(State(a):State<App>,headers:HeaderMap,Json(r):Json<ImportSkill>)->Api<Value>{
    let i=a.inner.lock().await;gate(&a,&i,&headers)?;
    if busy(&i){return Err(conflict("Wait for the active editing or export job"));}
    apply_import(&a.root,r).map(Json)
}
pub async fn delete(State(a):State<App>,headers:HeaderMap,Json(r):Json<SkillRevision>)->Api<Value>{
    let i=a.inner.lock().await;gate(&a,&i,&headers)?;
    if busy(&i){return Err(conflict("Wait for the active editing or export job"));}
    if !valid_revision(&r){return Err(err("Invalid skill revision"));}
    let mut l=load(&a.root).map_err(err)?;
    let k=l.skills.iter().position(|s|match_revision(&s.meta,&r)).ok_or_else(||conflict("Skill changed; refresh before deleting"))?;
    l.skills.remove(k);l.revision=l.revision.checked_add(1).ok_or_else(||err("Skill library revision exhausted"))?;
    save(&a.root,&l).map_err(err)?;
    Ok(Json(json!({"skills":metadata_list(&l),"library_revision":l.revision})))
}

/// Snapshot explicitly selected revisions before any planner starts. No
/// unsupported files, tool authorizations or external filesystem reads.
pub fn selected_context(root:&Path,selections:&[SkillRevision])->Result<Vec<SelectedSkill>,String>{
    if selections.is_empty(){return Ok(Vec::new());}
    if selections.len()>MAX_SELECTED{return Err("Select at most two local skills".into());}
    let l=load(root)?;let mut seen=HashSet::new();let mut total=0usize;let mut out=Vec::new();
    for r in selections{
        if !valid_revision(r)||!seen.insert(&r.id){return Err("Invalid or duplicate selected skill revision".into());}
        let s=l.skills.iter().find(|s|match_revision(&s.meta,r)).ok_or("Selected skill changed or was removed; refresh before generating")?;
        total=total.checked_add(s.markdown.len()).and_then(|v|s.resources.iter().try_fold(v,|v,r|v.checked_add(r.path.len()+r.text.len())))
            .ok_or("Selected skill context exceeds limit")?;
        if total>MAX_CONTEXT{return Err("Selected skill context exceeds 64 KiB; choose fewer skills or reduce their text".into());}
        out.push(SelectedSkill{id:s.meta.id.clone(),name:s.meta.name.clone(),description:s.meta.description.clone(),
            revision:s.meta.revision,hash:s.meta.hash.clone(),markdown:s.markdown.clone(),resources:s.resources.clone()});
    }
    // The planner commonly serializes these records to JSON; include escaping
    // and duplicated metadata in the actual transport budget as well.
    if serde_json::to_vec(&out).map_err(|_|"Selected skill context serialization failed")?.len()>MAX_CONTEXT{
        return Err("Selected skill context exceeds 64 KiB; choose fewer skills or reduce their text".into());
    }
    Ok(out)
}

fn read_zip_text<R:Read>(mut file:R,declared:u64,max:usize)->Result<String,String>{
    if declared>max as u64{return Err("ZIP text member exceeds allowed size".into());}
    let mut bytes=Vec::new();file.by_ref().take((max+1)as u64).read_to_end(&mut bytes).map_err(|_|"ZIP member could not be decoded")?;
    if bytes.len()>max||bytes.len()as u64!=declared{return Err("ZIP member expanded size mismatch or limit exceeded".into());}
    String::from_utf8(bytes).map_err(|_|"Skill ZIP supported text must be UTF-8".into())
}
/// Read only the ordinary single-disk end/central-directory geometry first.
/// This rejects a large claimed entry count before ZipArchive allocates its
/// index. ZIP64 and spanned archives are unnecessary for our 10 MiB limit.
fn zip_index_preflight(bytes:&[u8])->Result<usize,String>{
    if bytes.len()<22{return Err("Incomplete ZIP end record".into());}
    let get16=|at:usize|u16::from_le_bytes([bytes[at],bytes[at+1]])as usize;
    let get32=|at:usize|u32::from_le_bytes([bytes[at],bytes[at+1],bytes[at+2],bytes[at+3]])as usize;
    let start=bytes.len().saturating_sub(22+65535);
    let mut eocd=None;
    for i in (start..=bytes.len()-22).rev(){
        if &bytes[i..i+4]==b"PK\x05\x06"&&i+22+get16(i+20)==bytes.len(){
            if eocd.replace(i).is_some(){return Err("Ambiguous ZIP end records".into());}
        }
    }
    let end=eocd.ok_or("ZIP end record not found")?;
    let count=get16(end+10);
    if get16(end+4)!=0||get16(end+6)!=0||get16(end+8)!=count||count==0||count>MAX_ZIP_ENTRIES{
        return Err("ZIP must be single-disk with 1–128 entries".into());
    }
    let offset=get32(end+16);let size=get32(end+12);
    if offset.checked_add(size)!=Some(end)||size<46*count{
        return Err("Unsupported ZIP64, spanned or inconsistent central directory".into());
    }
    let mut cursor=offset;
    for _ in 0..count{
        if cursor.checked_add(46).is_none_or(|v|v>end)||&bytes[cursor..cursor+4]!=b"PK\x01\x02"{
            return Err("Invalid ZIP central-directory entry".into());
        }
        let len=46+get16(cursor+28)+get16(cursor+30)+get16(cursor+32);
        cursor=cursor.checked_add(len).filter(|v|*v<=end).ok_or("ZIP central-directory length overflow")?;
    }
    if cursor!=end{return Err("ZIP central-directory entry count mismatch".into());}
    Ok(count)
}
fn parse_zip(bytes:Vec<u8>,replace:Option<SkillRevision>)->Result<ImportSkill,String>{
    use zip::{ZipArchive,CompressionMethod};
    if !bytes.starts_with(b"PK\x03\x04")||bytes.len()>MAX_ZIP{return Err("Skill ZIP must be a nonempty ordinary ZIP of at most 10 MiB".into());}
    let expected=zip_index_preflight(&bytes)?;
    let mut archive=ZipArchive::new(Cursor::new(bytes)).map_err(|_|"Invalid skill ZIP archive")?;
    if archive.len()!=expected||archive.has_duplicate_names(){
        return Err("Skill ZIP has too many entries, duplicate names or is empty".into());
    }
    archive.validate_header_consistency().map_err(|_|"ZIP has ambiguous, inconsistent or overlapping headers")?;
    let mut seen=HashSet::new();let mut files=Vec::new();let mut dirs=Vec::new();
    let mut declared=0u64;let mut manifests=Vec::new();
    for i in 0..archive.len(){
        let e=archive.by_index_data(i).map_err(|_|"Invalid ZIP entry")?;
        // Use the raw UTF-8 path. Never trust sanitized or decoded fallback names.
        let raw=std::str::from_utf8(e.name_raw()).map_err(|_|"ZIP member paths must be UTF-8")?;
        let path=if e.is_dir(){raw.strip_suffix('/').unwrap_or(raw)}else{raw};
        if !safe_path(path)||!seen.insert(path.to_lowercase())||e.is_symlink()||e.encrypted()
            ||!matches!(e.compression(),CompressionMethod::Stored|CompressionMethod::Deflated)
            ||e.unix_mode().is_some_and(|m|{let kind=m&0o170000;kind!=0&&kind!=0o100000&&kind!=0o040000}){
            return Err("ZIP has unsafe paths, duplicates, encryption, links or unsupported compression".into());
        }
        declared=declared.checked_add(e.size()).ok_or("ZIP expanded size overflow")?;
        if declared>MAX_EXPANDED{return Err("ZIP declared expanded size exceeds 20 MiB".into());}
        if e.is_dir(){
            if e.size()!=0{return Err("ZIP directory contains data".into());}
            dirs.push(path.to_owned());continue;
        }
        if path.rsplit('/').next().is_some_and(|p|p.eq_ignore_ascii_case("skill.md")){
            if !path.ends_with("SKILL.md"){return Err("Use exact SKILL.md manifest filename".into());}
            manifests.push((i,path.to_owned()));
        }
        if path.to_ascii_lowercase().ends_with(".zip"){return Err("Nested ZIP archives are not supported".into());}
        files.push((i,path.to_owned(),e.size()));
    }
    if manifests.len()!=1{return Err("ZIP must contain exactly one SKILL.md".into());}
    let (manifest_idx,manifest_path)=manifests.remove(0);
    let wrapper=if manifest_path=="SKILL.md"{None}else{
        let prefix=manifest_path.strip_suffix("/SKILL.md").ok_or("Invalid skill ZIP root")?;
        if prefix.contains('/')||!valid_name(prefix){return Err("ZIP must have one named skill folder or root SKILL.md".into());}
        Some(prefix)
    };
    if files.len()>MAX_FILES+1{return Err("Skill ZIP has more than 40 resource files".into());}
    let mut file_seen=HashSet::new();
    for (_,path,_) in &files{
        let p=path.to_lowercase();
        if paths_collide(&file_seen,&p){return Err("ZIP contains overlapping file and directory paths".into());}
        file_seen.insert(p);
    }
    for d in &dirs{
        let lower=d.to_lowercase();
        if file_seen.iter().any(|p|lower==*p||lower.strip_prefix(p).is_some_and(|tail|tail.starts_with('/'))){
            return Err("ZIP contains overlapping file and directory paths".into());
        }
        if let Some(w)=wrapper{
            if d!=w&&!d.strip_prefix(w).is_some_and(|tail|tail.starts_with('/')){return Err("ZIP has files outside its single skill folder".into());}
        }
    }
    let manifest_bytes=files.iter().find(|(i,_,_)|*i==manifest_idx).unwrap().2;
    let markdown=read_zip_text(archive.by_index(manifest_idx).map_err(|_|"Cannot read SKILL.md")?,manifest_bytes,MAX_MARKDOWN)?;
    let front=frontmatter(&markdown)?;
    if wrapper.is_some_and(|w|w!=front.name){return Err("ZIP skill folder name must match frontmatter name".into());}
    let mut resources=Vec::new();let mut text_total=markdown.len();
    for (idx,path,size) in files{
        if idx==manifest_idx{continue;}
        let path=if let Some(w)=wrapper{path.strip_prefix(w).and_then(|p|p.strip_prefix('/')).ok_or("ZIP has files outside its single skill folder")?.to_owned()}else{path};
        if !safe_path(&path)||nested_package(&path){return Err("Unsafe skill resource in ZIP".into());}
        let text=if supported_reference(&path){
            let s=read_zip_text(archive.by_index(idx).map_err(|_|"Cannot read ZIP reference")?,size,MAX_REFERENCE)?;
            text_total+=s.len();if text_total>MAX_TEXT{return Err("Combined skill text exceeds 192 KiB".into());}Some(s)
        }else{None};
        resources.push(FileInput{path,text,bytes:Some(size)});
    }
    Ok(ImportSkill{authorized:true,markdown,files:resources,replace})
}

pub async fn import_zip(State(a):State<App>,headers:HeaderMap,mut multipart:Multipart)->Api<Value>{
    // Verify before accepting data or parsing an archive. Recheck after parsing
    // because project selection and busy state may have changed during upload.
    {let i=a.inner.lock().await;gate(&a,&i,&headers)?;if busy(&i){return Err(conflict("Wait for active editing or export"));}}
    let mut file=None;let mut authorized=None;let mut replace=None;
    while let Some(mut field)=multipart.next_field().await.map_err(|_|err("Invalid skill ZIP multipart"))?{
        let name=field.name().unwrap_or("").to_owned();
        let cap=match name.as_str(){"file" if file.is_none()=>MAX_ZIP,"authorized" if authorized.is_none()=>8,
            "replace" if replace.is_none()=>1024,_=>return Err(err("Unexpected or duplicate ZIP upload field"))};
        let mut data=Vec::new();
        while let Some(chunk)=field.chunk().await.map_err(|_|err("Skill ZIP upload failed"))?{
            if data.len().saturating_add(chunk.len())>cap{return Err(err("Skill ZIP upload field too large"));}
            data.extend_from_slice(&chunk);
        }
        match name.as_str(){
            "file"=>file=Some(data),
            "authorized"=>authorized=Some(data==b"true"),
            "replace"=>replace=Some(serde_json::from_slice(&data).map_err(|_|err("Invalid skill replacement revision"))?),
            _=>unreachable!()
        }
    }
    if authorized!=Some(true){return Err(err("Confirm you are authorized to import and use this skill"));}
    let zip=file.ok_or_else(||err("Select a ZIP archive"))?;
    let parsed=tokio::task::spawn_blocking(move||parse_zip(zip,replace)).await.map_err(|_|err("Skill ZIP processing failed"))?.map_err(err)?;
    let i=a.inner.lock().await;gate(&a,&i,&headers)?;if busy(&i){return Err(conflict("Wait for active editing or export"));}
    apply_import(&a.root,parsed).map(Json)
}

#[cfg(test)]
mod tests{
    use super::*;
    const MD:&str="---\nname: test-skill\ndescription: >-\n  A focused editing guide.\n  Use for test scenes.\nlicense: MIT\ncompatibility: Local text only\nmetadata:\n  author: fixture\n  version: '1.2'\nallowed-tools: Bash Read\n---\n# Instructions\nUse simple readable titles.\n";
    fn temp()->std::path::PathBuf{
        let p=std::env::temp_dir().join(format!("eg-skill-test-{}",uuid::Uuid::new_v4().simple()));
        fs::create_dir(&p).unwrap();p
    }
    fn req(markdown:&str,files:Vec<FileInput>)->ImportSkill{
        ImportSkill{authorized:true,markdown:markdown.into(),files,replace:None}
    }
    fn text(path:&str,value:&str)->FileInput{FileInput{path:path.into(),text:Some(value.into()),bytes:None}}
    fn inv(path:&str,bytes:u64)->FileInput{FileInput{path:path.into(),text:None,bytes:Some(bytes)}}
    fn revision(v:&Value)->SkillRevision{serde_json::from_value(json!({"id":v["id"],"revision":v["revision"],"hash":v["hash"]})).unwrap()}

    #[test]
    fn yaml_standard_fields_and_untrusted_frontmatter_limits(){
        let f=frontmatter(MD).unwrap();
        assert_eq!(f.name,"test-skill");assert_eq!(f.description,"A focused editing guide. Use for test scenes.");
        assert_eq!(f.metadata["version"],"1.2");assert_eq!(f.allowed_tools.as_deref(),Some("Bash Read"));
        assert!(frontmatter(&format!("\u{feff}{}",MD.replace('\n',"\r\n"))).is_ok());
        for bad in [
            "---\nname: Upper-Case\ndescription: x\n---\n",
            "---\nname: bad--name\ndescription: x\n---\n",
            "---\nname: test\nname: other\ndescription: x\n---\n",
            "---\nname: &a test\ndescription: *a\n---\n",
            "---\nname: test\ndescription: !include /etc/passwd\n---\n",
            "---\nname: test\ndescription: ''\n---\n",
            "---\nname: test\n---\n",
            "name: test\ndescription: x\n",
        ]{assert!(frontmatter(bad).is_err(),"{bad}");}
        assert!(frontmatter(&format!("---\nname: test\ndescription: {}\n---\n","x".repeat(1025))).is_err());
    }
    #[test]
    fn file_policy_hash_and_inventory(){
        let a=record(MD.into(),vec![text("references/a.md","a"),inv("scripts/run.py",512),inv("assets/logo.png",100)],1).unwrap();
        let b=record(MD.into(),vec![inv("assets/logo.png",100),text("references/a.md","a"),inv("scripts/run.py",512)],9).unwrap();
        assert_eq!(a.meta.id,b.meta.id);assert_eq!(a.meta.hash,b.meta.hash);
        assert_eq!(a.resources.len(),1);assert_eq!(a.resources[0].path,"references/a.md");
        assert_eq!(a.meta.files.iter().filter(|f|f.supported).count(),1);
        for path in ["../a.md","references/../a.md","/references/a.md","C:/a.md","references\\a.md","references//a.md","references/.env","reference.zip","sub/SKILL.md"]{
            assert!(record(MD.into(),vec![inv(path,1)],1).is_err(),"{path}");
        }
        assert!(record(MD.into(),vec![text("scripts/test.py","print(1)")],1).is_err());
        assert!(record(MD.into(),vec![text("references/x.md","a"),text("references/X.md","b")],1).is_err());
        assert!(record(MD.into(),vec![inv("misc",1),inv("misc/file",1)],1).is_err());
        assert!(record(MD.into(),vec![text("references/large.md",&"x".repeat(MAX_REFERENCE+1))],1).is_err());
    }
    #[test]
    fn persistent_metadata_replacement_and_exact_selection(){
        let root=temp();
        let mut unauthorized=req(MD,vec![]);unauthorized.authorized=false;
        assert!(apply_import(&root,unauthorized).is_err());assert!(!root.join(STORE_NAME).exists());
        let first=apply_import(&root,req(MD,vec![text("references/guide.md","Specific reference"),inv("scripts/run.py",128)])).unwrap();
        let key=revision(&first["skill"]);
        let l=load(&root).unwrap();assert_eq!(l.revision,1);
        let summary=serde_json::to_string(&metadata_list(&l)).unwrap();
        assert!(!summary.contains("Use simple readable titles")&&!summary.contains("Specific reference"));
        let ctx=selected_context(&root,&[key.clone()]).unwrap();
        assert!(ctx[0].markdown.contains("Use simple readable titles"));assert_eq!(ctx[0].resources.len(),1);
        assert!(apply_import(&root,req(MD,vec![])).is_err());
        let mut replace=req(&MD.replace("readable","legible"),vec![]);replace.replace=Some(key.clone());
        let second=apply_import(&root,replace).unwrap();
        let updated=revision(&second["skill"]);assert!(updated.revision>key.revision&&updated.hash!=key.hash);
        assert_eq!(key.id,updated.id);assert!(selected_context(&root,&[key]).is_err());
        assert!(selected_context(&root,&[updated.clone(),updated]).is_err());
        let mut l=load(&root).unwrap();l.skills.clear();l.revision+=1;save(&root,&l).unwrap();
        assert_eq!(load(&root).unwrap().skills.len(),0);
        let long=format!("{MD}{}", "x".repeat(60*1024));
        let imported=apply_import(&root,req(&long,vec![text("references/r.txt",&"x".repeat(12*1024))])).unwrap();
        assert!(selected_context(&root,&[revision(&imported["skill"])]).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    fn archive(items:&[(&str,&[u8])])->Vec<u8>{
        use zip::{ZipWriter,CompressionMethod,write::SimpleFileOptions};
        let mut w=ZipWriter::new(Cursor::new(Vec::new()));
        for (name,data) in items{
            w.start_file(*name,SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }
    #[test]
    fn zip_single_skill_metadata_only_unsupported(){
        let b=archive(&[("test-skill/SKILL.md",MD.as_bytes()),("test-skill/references/guide.md",b"Guide"),("test-skill/scripts/run.sh",b"never execute")]);
        let a=parse_zip(b,None).unwrap();assert!(a.authorized);assert_eq!(a.files.len(),2);
        let result=record(a.markdown,a.files,1).unwrap();
        assert_eq!(result.resources[0].text,"Guide");
        assert!(result.meta.files.iter().any(|x|x.path=="scripts/run.sh"&&!x.supported));
        assert!(parse_zip(archive(&[("SKILL.md",MD.as_bytes())]),None).is_ok());
        // ZIP comments may contain arbitrary bytes resembling an EOCD.
        // Ignore incidental signatures; a second exact terminal record is
        // genuinely ambiguous and must be refused.
        let mut commented=archive(&[("SKILL.md",MD.as_bytes())]);
        let e=commented.len()-22;
        let comment=b"ordinary comment PK\x05\x06 followed by non-footer bytes 0123456789";
        commented[e+20..e+22].copy_from_slice(&(comment.len()as u16).to_le_bytes());
        commented.extend_from_slice(comment);
        assert_eq!(zip_index_preflight(&commented).unwrap(),1);
        assert!(parse_zip(commented,None).is_ok());
        let mut ambiguous=archive(&[("SKILL.md",MD.as_bytes())]);
        let e=ambiguous.len()-22;ambiguous[e+20..e+22].copy_from_slice(&22u16.to_le_bytes());
        ambiguous.extend_from_slice(b"PK\x05\x06");ambiguous.extend_from_slice(&[0;18]);
        assert!(zip_index_preflight(&ambiguous).is_err());
    }
    #[test]
    fn zip_rejects_traversal_duplicates_ambiguous_links_and_bombs(){
        assert!(parse_zip(archive(&[("SKILL.md",MD.as_bytes()),("other/SKILL.md",MD.as_bytes())]),None).is_err());
        assert!(parse_zip(archive(&[("wrong/SKILL.md",MD.as_bytes())]),None).is_err());
        assert!(parse_zip(archive(&[("test-skill/SKILL.md",MD.as_bytes()),("elsewhere.txt",b"x")]),None).is_err());
        assert!(parse_zip(archive(&[("SKILL.md",MD.as_bytes()),("references/child.zip",b"x")]),None).is_err());
        let mut claimed=archive(&[("SKILL.md",MD.as_bytes())]);
        let e=claimed.windows(4).rposition(|x|x==b"PK\x05\x06").unwrap();
        claimed[e+8..e+12].copy_from_slice(&[129,0,129,0]);
        assert!(zip_index_preflight(&claimed).is_err());
        assert!(parse_zip(claimed,None).is_err());
        let mut traversal=archive(&[("SKILL.md",MD.as_bytes()),("aa/evil.txt",b"x")]);
        let needle=b"aa/evil.txt";let replace=b"../evil.txt";
        for i in 0..=traversal.len()-needle.len(){if &traversal[i..i+needle.len()]==needle{traversal[i..i+needle.len()].copy_from_slice(replace);}}
        assert!(parse_zip(traversal,None).is_err());
        let mut duplicate=archive(&[("SKILL.md",MD.as_bytes()),("references/a.md",b"x"),("references/b.md",b"y")]);
        let needle=b"references/b.md";let replace=b"references/a.md";
        for i in 0..=duplicate.len()-needle.len(){if &duplicate[i..i+needle.len()]==needle{duplicate[i..i+needle.len()].copy_from_slice(replace);}}
        assert!(parse_zip(duplicate,None).is_err());
        use zip::{ZipWriter,write::SimpleFileOptions};
        let mut w=ZipWriter::new(Cursor::new(Vec::new()));
        w.start_file("SKILL.md",SimpleFileOptions::default()).unwrap();w.write_all(MD.as_bytes()).unwrap();
        w.add_symlink("references/linked.md","../../outside",SimpleFileOptions::default()).unwrap();
        assert!(parse_zip(w.finish().unwrap().into_inner(),None).is_err());
        let bomb=vec![0u8;MAX_EXPANDED as usize+1];
        assert!(parse_zip(archive(&[("SKILL.md",MD.as_bytes()),("assets/large.bin",&bomb)]),None).is_err());
        let huge=vec![b'x';MAX_REFERENCE+1];
        assert!(parse_zip(archive(&[("SKILL.md",MD.as_bytes()),("references/large.txt",&huge)]),None).is_err());
    }
}
