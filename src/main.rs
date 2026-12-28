#![cfg_attr(test, recursion_limit = "256")]
mod audio;
mod creative_qa;
mod creative_repair;
mod auto_polish;
mod diagram;
mod effects;
mod efhub_research;
mod efhub_capture;
mod graphics;
mod footage;
mod portrait_readability;
mod fact_explainer;
mod data_story;
mod research_comparison;
mod topic_research;
mod reference_style;
mod reference_edit;
mod reframe;
mod diversity;
mod detection;
mod subject_track;
mod scoped_fit;
mod scoped_ocr;
mod shortform;
mod footage_audio;
mod semantic;
mod skill_library;
mod shot_quality;
mod foreground;
mod timelapse_window;
mod saliency_fit;
mod saliency_runtime;
mod keyframes;
mod mcp;
mod model;
mod presentation;
mod projects;
mod provider;
mod proxy;
mod native_original;
mod quality;
mod revision;
mod sources;
mod sports;
mod sports_build;
mod stock_video;
mod commons_video;
mod transcribe;
mod transitions;
mod typography;
mod visual;
mod voiceover;
mod elevenlabs;
mod workspace_lock;
mod youtube;
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Multipart, Path, Query, State},
    http::{HeaderMap, Request, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use model::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path as FsPath, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    process::{Child, ChildStdin, Command as Proc},
    sync::{Mutex, watch},
    time::sleep,
};
use tower_http::services::ServeDir;
use uuid::Uuid;
type Api<T> = Result<Json<T>, (StatusCode, Json<Value>)>;
type ErrApi = (StatusCode, Json<Value>);
fn err(s: impl ToString) -> ErrApi {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"error":s.to_string()})),
    )
}
fn conflict(s: &str) -> ErrApi {
    (StatusCode::CONFLICT, Json(json!({"error":s})))
}
#[derive(Clone)]
struct App {
    inner: Arc<Mutex<Inner>>,
    root: Arc<PathBuf>,
    token: Arc<String>,
    cancel: Arc<AtomicBool>,
    uploads: Arc<AtomicUsize>,
    proxies: Arc<proxy::Manager>,
    visual_inspector: Arc<visual::Inspector>,
    sources: Arc<sources::Manager>,
    stock_video: Arc<stock_video::Manager>,
    voiceover: Arc<voiceover::Manager>,
    topic_research: Arc<topic_research::Manager>,
}
struct Inner {
    p: Project,
    active_id: String,
    label: String,
    events: Vec<Event>,
    seq: u64,
    history: Vec<Project>,
    redo: Vec<Project>,
    running: bool,
    exports: HashMap<String, Export>,
}
#[derive(Clone)]
struct Export {
    width: u32,
    height: u32,
    expected: u32,
    creative: creative_qa::CreativeReport,
    scheduled_audible_audio: bool,
    duration_seconds: f64,
    status: String,
    encoder: Arc<Mutex<Encoder>>,
    cancel: watch::Sender<bool>,
    ack_cursor:Arc<AtomicUsize>,
    original:Arc<native_original::Context>,
}
struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    next: u32,
}
impl Encoder {
    async fn stop(&mut self) {
        self.stdin.take();
        let _ = self.child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(5), self.child.wait()).await;
    }
}
async fn cancelled(rx: &mut watch::Receiver<bool>) {
    if !*rx.borrow() {
        let _ = rx.wait_for(|v| *v).await;
    }
}
#[derive(Serialize)]
struct Snapshot {
    project: Option<Project>,
    events: Vec<Event>,
    running: bool,
    revision: u64,
    reset: bool,
    project_id: String,
    project_label: String,
}
#[derive(Deserialize, Default)]
struct SnapshotQuery {
    revision: Option<u64>,
    since: Option<u64>,
    project_id: Option<String>,
}

fn busy(i: &Inner) -> bool {
    i.running
        || i.exports
            .values()
            .any(|x| ["frames", "encoding", "cancelling"].contains(&x.status.as_str()))
}
fn require_context(i: &Inner, headers: &HeaderMap) -> Result<(), ErrApi> {
    if let Some(id) = headers.get("x-eg-project") {
        if id.to_str().ok() != Some(i.active_id.as_str()) {
            return Err(conflict("Project changed; refresh before editing"));
        }
    }
    Ok(())
}
struct UploadGuard(Arc<AtomicUsize>);
impl Drop for UploadGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
fn save_current(
    root: &FsPath,
    i: &Inner,
    project: &Project,
    history: &[Project],
    redo: &[Project],
) -> Result<(), String> {
    projects::save(root, &i.active_id, &i.label, project, history, redo)
}
fn event(i: &mut Inner, w: &str, phase: &str, msg: &str, target: Option<&Clip>) {
    i.seq += 1;
    i.events.push(Event {
        seq: i.seq,
        worker: w.into(),
        phase: phase.into(),
        message: msg.into(),
        revision: i.p.revision,
        target: target.map(|c| c.id.clone()),
        track: target.map(|c| c.track.clone()),
    });
    if i.events.len() > 800 {
        i.events.drain(0..100);
    }
}
fn commit(
    i: &mut Inner,
    root: &FsPath,
    cmd: Command,
    worker: &str,
    msg: &str,
) -> Result<(), String> {
    let target_id = match &cmd {
        Command::Add { clip } | Command::Update { clip } => Some(clip.id.clone()),
        Command::Split { id, .. } | Command::Trim { id, .. } | Command::Remove { id } => {
            Some(id.clone())
        }
        _ => None,
    };
    let next = i.p.apply(cmd)?;
    let target = target_id
        .as_ref()
        .and_then(|id| {
            next.clips
                .iter()
                .find(|c| &c.id == id)
                .or_else(|| i.p.clips.iter().find(|c| &c.id == id))
        })
        .cloned();
    let mut history = i.history.clone();
    history.push(i.p.clone());
    projects::bound(&mut history);
    save_current(root, i, &next, &history, &[])?;
    i.history = history;
    i.redo.clear();
    i.p = next;
    event(i, worker, "committed", msg, target.as_ref());
    Ok(())
}
async fn info(State(a): State<App>) -> Json<Value> {
    Json(
        json!({"token":*a.token,"voiceover":voiceover::available(),"elevenlabs_voiceover":voiceover::elevenlabs_available(),"efhub_capture":efhub_capture::available(),"mcp":std::env::var("EG_ALLOW_MCP").as_deref()==Ok("1"),"providers":{"local":true,"freellm":std::env::var("EG_LLM_KEY").is_ok()&&std::env::var("EG_LLM_MODEL").is_ok(),"antigravity":std::env::var("EG_ALLOW_AGY").as_deref()==Ok("1")}}),
    )
}
async fn snapshot(State(a): State<App>, Query(q): Query<SnapshotQuery>) -> Json<Snapshot> {
    let i = a.inner.lock().await;
    let since = q.since.unwrap_or(0);
    let reset = since > i.seq || q.project_id.as_ref().is_some_and(|id| id != &i.active_id);
    Json(Snapshot {
        project: if !reset && q.revision == Some(i.p.revision) {
            None
        } else {
            Some(i.p.clone())
        },
        events: i
            .events
            .iter()
            .filter(|e| reset || e.seq > since)
            .cloned()
            .collect(),
        running: i.running,
        revision: i.p.revision,
        reset,
        project_id: i.active_id.clone(),
        project_label: i.label.clone(),
    })
}
async fn reference_js_module()->impl IntoResponse{
    ([(axum::http::header::CONTENT_TYPE,"text/javascript; charset=utf-8")],include_str!("../web/reference-edit.mjs"))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReferencePreview{
    reference_asset_id:String,footage_asset_id:String,reference_authorized:bool,project_id:String,revision:u64,
}
async fn reference_preview(State(a):State<App>,headers:HeaderMap,Json(r):Json<ReferencePreview>)->Api<Value>{
    if !r.reference_authorized { return Err(err("Confirm permission to analyze the reference")); }
    let (reference,raw,_guard)={
        let i=a.inner.lock().await;
        require_context(&i,&headers)?;
        if headers.get("x-eg-project").is_none()||i.active_id!=r.project_id||i.p.revision!=r.revision {
            return Err(conflict("Project changed; select the reference and raw footage again"));
        }
        if busy(&i)||a.uploads.load(Ordering::SeqCst)!=0||a.proxies.is_busy()||a.visual_inspector.is_busy(){
            return Err(conflict("Finish the active editing/media job first"));
        }
        let reference=i.p.assets.iter().find(|x|x.id==r.reference_asset_id).cloned().ok_or_else(||err("Reference video not found"))?;
        let raw=i.p.assets.iter().find(|x|x.id==r.footage_asset_id).cloned().ok_or_else(||err("Raw footage not found"))?;
        reference_style::validate_assets(&a.root,&reference,&raw).map_err(err)?;
        a.uploads.fetch_add(1,Ordering::SeqCst);
        (reference,raw,UploadGuard(a.uploads.clone()))
    };
    // Preview is bounded locally and never changes project state.
    let stop=AtomicBool::new(false);
    let profile=reference_style::analyze(&a.root,&reference,&raw,&stop).await.map_err(err)?;
    let i=a.inner.lock().await;
    if i.active_id!=r.project_id||i.p.revision!=r.revision {
        return Err(conflict("Project changed during reference analysis; review again"));
    }
    Ok(Json(json!({"profile":profile})))
}
async fn fact_card_js_module() -> impl IntoResponse {
    ([(axum::http::header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../web/fact-card.mjs"))
}
async fn research_comparison_js_module() -> impl IntoResponse {
    ([(axum::http::header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../web/research-comparison.mjs"))
}
async fn data_story_images_js_module() -> impl IntoResponse {
    ([(axum::http::header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../web/data-story-images.mjs"))
}
async fn data_story_js_module() -> impl IntoResponse {
    ([(axum::http::header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../web/data-story.mjs"))
}
async fn topic_research_js_module() -> impl IntoResponse {
    ([(axum::http::header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../web/topic-research.mjs"))
}
async fn skill_js_module() -> impl IntoResponse {
    ([(axum::http::header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../web/skills.mjs"))
}
async fn gate(
    State(a): State<App>,
    headers: HeaderMap,
    req: Request<Body>,
    next: Next,
) -> Response {
    let host = headers
        .get("host")
        .and_then(|x| x.to_str().ok())
        .unwrap_or("");
    let expected = std::env::var("EG_PORT").unwrap_or("7878".into());
    if host != format!("127.0.0.1:{expected}") && host != format!("localhost:{expected}") {
        return StatusCode::FORBIDDEN.into_response();
    }
    if req.method() != axum::http::Method::GET
        && req.method() != axum::http::Method::HEAD
        && headers.get("x-eg-token").and_then(|x| x.to_str().ok()) != Some(a.token.as_str())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let request_path = req
        .extensions()
        .get::<axum::extract::OriginalUri>()
        .map(|u| u.0.path())
        .unwrap_or_else(|| req.uri().path());
    if request_path.starts_with("/media/") {
        let i = a.inner.lock().await;
        if !i.p.assets.iter().any(|asset| asset.url == request_path) {
            return StatusCode::NOT_FOUND.into_response();
        }
    }
    if request_path.starts_with("/proxies/") {
        let Some(id) = proxy::proxy_asset_id(request_path) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let i = a.inner.lock().await;
        if !i
            .p
            .assets
            .iter()
            .any(|asset| asset.id == id && asset.kind == "video")
        {
            return StatusCode::NOT_FOUND.into_response();
        }
    }
    next.run(req).await
}
#[derive(Deserialize)]
struct Edit {
    revision: u64,
    command: Command,
}
async fn edit(State(a): State<App>, headers: HeaderMap, Json(e): Json<Edit>) -> Api<Value> {
    let mut i = a.inner.lock().await;
    require_context(&i, &headers)?;
    if matches!(&e.command, Command::AddAsset { .. }) {
        return Err(err("Use media import to create assets"));
    }
    if e.revision != i.p.revision {
        return Err(conflict("Project revision changed; refresh and retry"));
    }
    if busy(&i) {
        return Err(conflict(
            "Pause or cancel the active job before manual editing",
        ));
    }
    i.p.validate_context_detail_edit(&e.command).map_err(err)?;
    commit(&mut i, &a.root, e.command, "Human", "Manual edit").map_err(err)?;
    Ok(Json(json!({"revision":i.p.revision})))
}
#[derive(Deserialize)]
struct AgentEdit {
    revision: u64,
    worker: String,
    command: Command,
}
async fn agent_edit(State(a): State<App>, Json(e): Json<AgentEdit>) -> Api<Value> {
    if std::env::var("EG_ALLOW_MCP").as_deref() != Ok("1") {
        return Err(err("MCP is not enabled"));
    }
    if ![
        "Director", "Script", "Assets", "Cut", "Captions", "Motion", "Colour", "Sound", "QA",
    ]
    .contains(&e.worker.as_str())
    {
        return Err(err("Unknown worker"));
    }
    if matches!(&e.command, Command::AddAsset { .. } | Command::Reset { .. } | Command::ResetSports { .. }) {
        return Err(err("Only clip edits are exposed to MCP"));
    }
    let mut i = a.inner.lock().await;
    if busy(&i) || i.p.revision != e.revision {
        return Err(conflict("Busy or stale revision; read project again"));
    }
    i.p.validate_context_detail_edit(&e.command).map_err(err)?;
    commit(
        &mut i,
        &a.root,
        e.command,
        &e.worker,
        "MCP agent committed edit",
    )
    .map_err(err)?;
    Ok(Json(json!({"revision":i.p.revision})))
}
#[derive(Deserialize)]
struct RequestExport {
    revision: u64,
}
async fn agent_export(State(a): State<App>, Json(e): Json<RequestExport>) -> Api<Value> {
    if std::env::var("EG_ALLOW_MCP").as_deref() != Ok("1") {
        return Err(err("MCP is not enabled"));
    }
    let mut i = a.inner.lock().await;
    if busy(&i) || i.p.revision != e.revision {
        return Err(conflict("Busy or stale revision; read project again"));
    }
    event(
        &mut i,
        "QA",
        "export_requested",
        "1080p export requested by MCP agent",
        None,
    );
    Ok(Json(
        json!({"requested":true,"note":"Editor browser must be open and idle; inspect events for outcome"}),
    ))
}
async fn undo(State(a): State<App>, Path(dir): Path<String>, headers: HeaderMap) -> Api<Value> {
    let mut i = a.inner.lock().await;
    require_context(&i, &headers)?;
    if busy(&i)
        || a.uploads.load(Ordering::SeqCst) != 0
        || a.proxies.is_busy()
        || a.visual_inspector.is_busy()
    {
        return Err(conflict(
            "Wait for active jobs, imports, inspection or video proxies",
        ));
    }
    let mut history = i.history.clone();
    let mut redo = i.redo.clone();
    let prior = if dir == "undo" {
        history.pop()
    } else if dir == "redo" {
        redo.pop()
    } else {
        return Err(err("Unknown history operation"));
    };
    if let Some(mut p) = prior {
        let old = i.p.clone();
        p.revision = old
            .revision
            .checked_add(1)
            .ok_or_else(|| err("Revision limit reached"))?;
        if dir == "undo" {
            redo.push(old)
        } else {
            history.push(old)
        }
        projects::bound(&mut history);
        projects::bound(&mut redo);
        save_current(&a.root, &i, &p, &history, &redo).map_err(err)?;
        i.history = history;
        i.redo = redo;
        i.p = p;
        event(&mut i, "Human", "committed", &dir, None);
    }
    Ok(Json(json!({"revision":i.p.revision})))
}
#[derive(Deserialize)]
struct CreateProject {
    label: String,
}
#[derive(Deserialize)]
struct OpenProject {
    id: String,
}
async fn project_list(State(a): State<App>) -> Api<Value> {
    let i = a.inner.lock().await;
    let list = projects::list(&a.root).map_err(err)?;
    Ok(Json(json!({"active":i.active_id,"projects":list})))
}
fn install_project(i: &mut Inner, id: String, saved: projects::Saved) {
    i.active_id = id;
    i.label = saved.label;
    i.p = saved.project;
    i.history = saved.history;
    i.redo = saved.redo;
    i.events.clear();
    i.exports.clear();
    event(i, "Human", "opened", "Project opened", None);
}
fn idle_workspace(a: &App, i: &Inner, headers: &HeaderMap) -> Result<(), ErrApi> {
    require_context(i, headers)?;
    if busy(i)
        || a.uploads.load(Ordering::SeqCst) != 0
        || a.proxies.is_busy()
        || a.visual_inspector.is_busy()
    {
        return Err(conflict(
            "Finish or cancel active jobs, imports, visual inspection and video proxies before switching projects",
        ));
    }
    Ok(())
}
async fn create_project(
    State(a): State<App>,
    headers: HeaderMap,
    Json(x): Json<CreateProject>,
) -> Api<Value> {
    let mut i = a.inner.lock().await;
    idle_workspace(&a, &i, &headers)?;
    let revision =
        i.p.revision
            .checked_add(1)
            .ok_or_else(|| err("Revision limit reached"))?;
    let (id, saved) = projects::create(&a.root, &x.label, revision).map_err(err)?;
    projects::set_active(&a.root, &id).map_err(err)?;
    install_project(&mut i, id, saved);
    Ok(Json(json!({"id":i.active_id,"revision":i.p.revision})))
}
async fn open_project(
    State(a): State<App>,
    headers: HeaderMap,
    Json(x): Json<OpenProject>,
) -> Api<Value> {
    let mut i = a.inner.lock().await;
    idle_workspace(&a, &i, &headers)?;
    if x.id != i.active_id {
        let mut saved = projects::load(&a.root, &x.id).map_err(err)?;
        // Global monotonicity across opens rejects edits from a stale tab,
        // even when the two projects previously shared a local revision.
        saved.project.revision = saved
            .project
            .revision
            .max(i.p.revision)
            .checked_add(1)
            .ok_or_else(|| err("Revision limit reached"))?;
        projects::save(
            &a.root,
            &x.id,
            &saved.label,
            &saved.project,
            &saved.history,
            &saved.redo,
        )
        .map_err(err)?;
        projects::set_active(&a.root, &x.id).map_err(err)?;
        install_project(&mut i, x.id, saved);
    }
    Ok(Json(json!({"id":i.active_id,"revision":i.p.revision})))
}
async fn upload(State(a): State<App>, headers: HeaderMap, mut multipart: Multipart) -> Api<Value> {
    let _upload = {
        let i = a.inner.lock().await;
        require_context(&i, &headers)?;
        if busy(&i) || a.proxies.is_busy() || a.visual_inspector.is_busy() {
            return Err(conflict(
                "Finish active jobs and inspection before importing",
            ));
        }
        a.uploads.fetch_add(1, Ordering::SeqCst);
        UploadGuard(a.uploads.clone())
    };
    let field = multipart
        .next_field()
        .await
        .map_err(err)?
        .ok_or_else(|| err("No file"))?;
    let name = field.file_name().unwrap_or("media").to_string();
    let ext = FsPath::new(&name)
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_lowercase();
    let kind = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" => "image",
        "mp4" | "webm" | "mov" | "mkv" => "video",
        "wav" | "mp3" | "ogg" | "m4a" | "flac" => "audio",
        _ => return Err(err("Unsupported media format")),
    };
    let bytes = field.bytes().await.map_err(err)?;
    if bytes.is_empty() {
        return Err(err("Empty file"));
    }
    let id = Uuid::new_v4().simple().to_string();
    let filename = format!("{id}.{ext}");
    let path = a.root.join("media").join(&filename);
    tokio::fs::write(&path, bytes).await.map_err(err)?;
    let mut probe = Proc::new("ffprobe");
    probe.args(["-v", "error", "-protocol_whitelist", "file,pipe"]);
    if kind == "video" {
        probe.args(["-format_whitelist", "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm"]);
    }
    let o = probe
        .args([
            "-show_entries",
            "format=duration,start_time:stream=codec_type,duration,start_time,width,height:stream_disposition=attached_pic",
            "-of",
            "json",
        ])
        .arg(&path)
        .output()
        .await
        .map_err(err)?;
    if !o.status.success() {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(err("Could not decode media"));
    }
    let j: Value = serde_json::from_slice(&o.stdout).map_err(err)?;
    let duration = if kind == "video" {
        match proxy::video_duration(&j) {
            Ok(v) => v,
            Err(e) => {
                let _ = tokio::fs::remove_file(&path).await;
                return Err(err(e));
            }
        }
    } else {
        j["format"]["duration"]
            .as_str()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.)
    };
    let asset = Asset {
        id,
        name: name.chars().take(150).collect(),
        kind: kind.into(),
        url: format!("/media/{filename}"),
        duration,
        source: None,
        voiceover: None,
        efhub_capture: None,
    };
    let mut i = a.inner.lock().await;
    if busy(&i) {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(conflict("Import before starting workers"));
    }
    commit(
        &mut i,
        &a.root,
        Command::AddAsset {
            asset: asset.clone(),
        },
        "Human",
        "Media imported",
    )
    .map_err(err)?;
    Ok(Json(json!({"asset":asset})))
}
#[derive(Deserialize)]
struct Generate {
    brief: String,
    provider: String,
    duration: f64,
    #[serde(default)]
    share_asset_labels: bool,
    #[serde(default)]
    audio_roles: Option<audio::Assignments>,
    #[serde(default)]
    caption_mode: transcribe::CaptionMode,
    #[serde(default)]
    visual_asset_ids: Option<Vec<String>>,
    #[serde(default)]
    scoped_subject_fit: bool,
    #[serde(default)]
    scoped_sound_design: bool,
    #[serde(default)]
    scoped_concise_edit: bool,
    #[serde(default)]
    scoped_coherent_edit: bool,
    #[serde(default)]
    scoped_source_arc: bool,
    #[serde(default)]
    local_design: typography::LocalDesign,
    #[serde(default)]
    footage_asset_id: Option<String>,
    #[serde(default)]
    highlights_portrait: bool,
    #[serde(default)]
    sports_dataset: Option<sports::SportsDataset>,
    #[serde(default)]
    sports_build_mode:sports_build::BuildMode,
    #[serde(default)]
    sports_media: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    sports_media_confirmed: bool,
    #[serde(default)]
    skill_selections: Vec<skill_library::SkillRevision>,
    #[serde(default)]
    share_skills: bool,
    #[serde(default)]
    topic_fact_pack_id: Option<String>,
    #[serde(default)]
    data_story: Option<data_story::DataStory>,
    #[serde(default)]
    data_story_confirmed: bool,
    #[serde(default)]
    data_story_project_id: Option<String>,
    #[serde(default)]
    data_story_revision: Option<u64>,
    #[serde(default)]
    data_story_images: Vec<data_story::DataStoryImage>,
    #[serde(default)]
    data_story_images_confirmed: bool,
    #[serde(default)]
    research_comparison_review_id: Option<String>,
    #[serde(default)]
    research_comparison_property_id: Option<String>,
    #[serde(default)]
    research_comparison_confirmed: bool,
    #[serde(default)]
    research_comparison_project_id: Option<String>,
    #[serde(default)]
    research_comparison_revision: Option<u64>,
    #[serde(default)]
    reference_asset_id: Option<String>,
    #[serde(default)]
    reference_authorized: bool,
    #[serde(default="preserve_audio_default")]
    preserve_original_audio: bool,
    #[serde(default)]
    reference_soft_backdrop: bool,
    #[serde(default)]
    reference_short_form: bool,
    #[serde(default)]
    reference_hook: Option<String>,
    #[serde(default)]
    reference_fill_crop: bool,
    #[serde(default)]
    reference_smart_fit: bool,
}
fn preserve_audio_default()->bool{true}

/// Explicit per-job snapshot only. Imported instruction text is never added
/// to the durable project brief or worker events. Only the structured chat
/// provider is supported, not a CLI with potentially enabled shell/MCP tools.
fn job_skills(root: &FsPath, provider: &str, selections: &[skill_library::SkillRevision], share: bool) -> Result<Vec<skill_library::SelectedSkill>, String> {
    if selections.is_empty() { return Ok(Vec::new()); }
    if provider != "freellm" {
        return Err("Imported skills require the configured FreeLLMAPI structured planner. The local rule planner cannot interpret arbitrary SKILL.md, and CLI skill injection is not enabled.".into());
    }
    if !share { return Err("Confirm sharing the reviewed skill instructions with your configured planner for this run.".into()); }
    skill_library::selected_context(root, selections)
}
async fn generate(State(a): State<App>, headers: HeaderMap, Json(g): Json<Generate>) -> Api<Value> {
    if (g.brief.trim().is_empty() && !matches!(g.local_design, typography::LocalDesign::Sports | typography::LocalDesign::Highlights | typography::LocalDesign::FactExplainer | typography::LocalDesign::DataStory | typography::LocalDesign::ResearchComparison) && g.footage_asset_id.is_none())
        || g.brief.len() > 8000
        || !g.duration.is_finite()
        || g.duration < 5.
        || g.duration > 60.
    {
        return Err(err("Enter a brief and duration between 5 and 60 seconds"));
    }
    let mut i = a.inner.lock().await;
    require_context(&i, &headers)?;
    if busy(&i)
        || a.uploads.load(Ordering::SeqCst) != 0
        || a.proxies.is_busy()
        || a.visual_inspector.is_busy()
    {
        return Err(conflict(
            "Finish the active job, media import, inspection or video proxy first",
        ));
    }
    if g.provider != "local" && g.local_design != typography::LocalDesign::Classic {
        return Err(err("Local design preset requires the local planner"));
    }
    highlights_portrait_scope(&g).map_err(err)?;
    let skills = job_skills(&a.root, &g.provider, &g.skill_selections, g.share_skills).map_err(err)?;
    let data_plan = if g.local_design == typography::LocalDesign::DataStory {
        if g.provider != "local" || !g.data_story_confirmed || !skills.is_empty() || g.share_skills
            || g.share_asset_labels || g.audio_roles.is_some() || g.visual_asset_ids.is_some()
            || g.footage_asset_id.is_some() || g.caption_mode != transcribe::CaptionMode::Segment {
            return Err(err("Data Story is local-only. Review the comparable values and sources; do not use external skills or other media scopes."));
        }
        if headers.get("x-eg-project").is_none()
            || g.data_story_project_id.as_deref() != Some(i.active_id.as_str())
            || g.data_story_revision != Some(i.p.revision) {
            return Err(conflict("Project or revision changed; review your data again"));
        }
        let story=g.data_story.as_ref().ok_or_else(||err("Import or enter a reviewed Data Story first"))?;
        if g.data_story_images.is_empty() && g.data_story_images_confirmed {
            return Err(err("No reviewed image associations were selected"));
        }
        Some(data_story::compose_with_images(&i.p,story,g.duration,&g.data_story_images,g.data_story_images_confirmed).map_err(err)?)
    } else {
        if g.data_story.is_some() || g.data_story_confirmed || g.data_story_project_id.is_some() || g.data_story_revision.is_some() || !g.data_story_images.is_empty() || g.data_story_images_confirmed {
            return Err(err("Reviewed data belongs to the Data Story local theme"));
        }
        None
    };
    let comparison_plan=if g.local_design==typography::LocalDesign::ResearchComparison {
        if g.provider!="local" || !g.research_comparison_confirmed || !skills.is_empty() || g.share_skills
            || g.share_asset_labels || g.audio_roles.is_some() || g.visual_asset_ids.is_some()
            || g.footage_asset_id.is_some() || g.caption_mode!=transcribe::CaptionMode::Segment {
            return Err(err("Research Comparison is local-only; explicitly review the server-sourced common quantity and do not use unrelated media or model scopes"));
        }
        if headers.get("x-eg-project").is_none() || g.research_comparison_project_id.as_deref()!=Some(i.active_id.as_str())
            || g.research_comparison_revision!=Some(i.p.revision) {
            return Err(conflict("Project or revision changed; research and review the comparison again"));
        }
        let review=g.research_comparison_review_id.as_deref().ok_or_else(||err("Research and review exact public quantities first"))?;
        let property=g.research_comparison_property_id.as_deref().ok_or_else(||err("Choose one common property to compare"))?;
        let snapshot=a.topic_research.selected_comparison(&i.active_id,i.p.revision,review,property).await.map_err(err)?;
        Some(research_comparison::compose(&i.p,&snapshot,g.duration).map_err(err)?)
    }else{
        if g.research_comparison_review_id.is_some()||g.research_comparison_property_id.is_some()||g.research_comparison_confirmed
            ||g.research_comparison_project_id.is_some()||g.research_comparison_revision.is_some(){
            return Err(err("Public comparison review requires the local Research Comparison theme"));
        }
        None
    };
    let fact_plan = if g.local_design == typography::LocalDesign::FactExplainer {
        if g.provider!="local" || !skills.is_empty() || g.footage_asset_id.is_some(){
            return Err(err("Fact Explainer uses the local source-grounded planner with no external skills or footage-scope override"));
        }
        let id=g.topic_fact_pack_id.as_deref().ok_or_else(||err("Research and review a public topic fact pack first"))?;
        let pack=a.topic_research.selected_pack(&i.active_id,i.p.revision,id).await.map_err(err)?;
        Some(fact_explainer::compose(&i.p,&pack,g.duration,g.visual_asset_ids.as_deref()).map_err(err)?)
    } else {
        if g.topic_fact_pack_id.is_some(){return Err(err("Research pack requires Fact Explainer theme"));}
        None
    };
    let reference_pair = if g.local_design==typography::LocalDesign::ReferenceEdit {
        if g.provider!="local"||!g.reference_authorized||g.visual_asset_ids.is_some()
            ||g.share_asset_labels||g.audio_roles.is_some()||!skills.is_empty(){
            return Err(err("Reference Edit is local-only. Confirm reference permission, choose distinct original videos, and do not use external or separate audio/visual scope."));
        }
        if g.reference_fill_crop&&(!g.reference_short_form||g.reference_soft_backdrop){return Err(err("Full-frame crop is optional short-form polish, not a soft backdrop."));}
        if g.reference_smart_fit&&(!g.reference_short_form||!g.reference_fill_crop){return Err(err("Smart subject-safe framing requires the optional short-form fill mode."));}
        if g.reference_hook.as_ref().is_some_and(|t|!g.reference_short_form||t.chars().count()>48||t.chars().any(char::is_control)){
            return Err(err("Short-form hook requires the optional polish mode and up to 48 characters."));
        }
        let ref_id=g.reference_asset_id.as_deref().ok_or_else(||err("Choose a local reference video"))?;
        let raw_id=g.footage_asset_id.as_deref().ok_or_else(||err("Choose raw footage distinct from the reference"))?;
        let reference=i.p.assets.iter().find(|x|x.id==ref_id).cloned().ok_or_else(||err("Reference video not found"))?;
        let raw=i.p.assets.iter().find(|x|x.id==raw_id).cloned().ok_or_else(||err("Raw footage not found"))?;
        reference_style::validate_assets(&a.root,&reference,&raw).map_err(err)?;
        Some((reference,raw))
    }else{
        if g.reference_asset_id.is_some()||g.reference_authorized||g.reference_soft_backdrop||g.reference_short_form||g.reference_hook.is_some()||g.reference_fill_crop||g.reference_smart_fit{return Err(err("Reference options require Reference Edit theme"));}
        None
    };
    let footage = if reference_pair.is_some()||data_plan.is_some()||comparison_plan.is_some(){None}else{highlight_source(&i.p.assets, &g).map_err(err)?};
    if g.local_design == typography::LocalDesign::Sports {
        if g.visual_asset_ids.is_some() {
            return Err(err(
                "Sports theme uses a structured card snapshot, not selected stock visual assets",
            ));
        }
        let dataset = g
            .sports_dataset
            .as_ref()
            .ok_or_else(|| err("Import a Sports dataset before generating"))?;
        if !g.sports_media.is_empty() && !g.sports_media_confirmed {
            return Err(err(
                "Confirm the mapped full card-screen captures are your authorized local files and match each exact player ID",
            ));
        }
        sports::validate_media_mode(dataset, &g.sports_media, &i.p.assets,g.sports_build_mode).map_err(err)?;
        sports::validate_media_files(&a.root, &g.sports_media, &i.p.assets).map_err(err)?;
        let scenes = sports::build_mode_with_media(dataset,&g.sports_media,g.sports_build_mode)
        .map_err(err)?;
        let minimum = 3. * scenes.len() as f64;
        if g.duration < minimum {
            return Err(err(&format!(
                "Sports analysis needs at least {minimum:.0} seconds for {} scenes; choose a longer duration",
                scenes.len()
            )));
        }
        sports::validate_media_duration(
            &scenes,
            &g.sports_media,
            &i.p.assets,
            (g.duration * i.p.fps as f64).round() as u32,
            i.p.fps,
        )
        .map_err(err)?;
    } else if g.sports_dataset.is_some() || !g.sports_media.is_empty() || g.sports_media_confirmed || !g.sports_build_mode.is_base() {
        return Err(err(
            "Sports dataset requires the Sports / Player Card Analysis local theme",
        ));
    }
    let selected_audio=audio::assignments(&i.p.assets, g.audio_roles.as_ref()).map_err(err)?;
    let scoped_visuals=sources::scoped_visuals(&i.p.assets, g.visual_asset_ids.as_deref()).map_err(err)?;
    if g.scoped_source_arc&&!g.scoped_coherent_edit{
        return Err(err("Original source arc requires explicitly enabled coherent local stock-video editing"));
    }
    if (g.scoped_subject_fit||g.scoped_sound_design||g.scoped_concise_edit||g.scoped_coherent_edit||g.scoped_source_arc)&&(!matches!(g.local_design,typography::LocalDesign::Classic|typography::LocalDesign::Editorial|typography::LocalDesign::Cinema|typography::LocalDesign::Technical)
        ||!provider::is_scoped_video_montage(&g.provider,g.visual_asset_ids.is_some(),&scoped_visuals)
        ||scoped_visuals.iter().any(|v|v.voiceover.is_some()||v.efhub_capture.is_some())){
        return Err(err("Optional smart framing, concise edit or original sound design requires an explicitly selected local sourced-video montage"));
    }
    if g.scoped_coherent_edit{
        if g.audio_roles.is_some()&&!selected_audio.is_empty(){return Err(err("Coherent edit conflicts with explicitly selected audio"));}
        if !model::coherent_brief_allowed(&g.brief,g.scoped_concise_edit){return Err(err("Coherent mode requires an explicit time-lapse brief without a conflicting keep-all, uncut or timing instruction"));}
        if g.scoped_source_arc&&!model::source_arc_brief_allowed(&g.brief,g.scoped_concise_edit){return Err(err("Original source arc may retain existing source cuts; it conflicts with a continuous-shot or no-transition instruction"));}
        model::validate_coherent_stock_scope(&scoped_visuals,(g.duration*i.p.fps as f64).round()as u32,i.p.fps,g.scoped_concise_edit).map_err(err)?;
    }else if g.scoped_concise_edit{
        // The stock workflow does not auto-assign unrelated audio. Preserve
        // any explicitly selected audio by refusing duration-changing mode.
        if g.audio_roles.is_some()&&!selected_audio.is_empty(){return Err(err("Concise edit cannot shorten explicitly selected audio; use the standard duration edit instead"));}
        let b=g.brief.to_lowercase();
        if ["no cuts","uncut","keep entire","full footage","exact duration","do not shorten","don't shorten"].iter().any(|p|b.contains(p)){
            return Err(err("Concise edit conflicts with a full-footage or exact-duration request"));
        }
        scoped_concise_video_spans(&scoped_visuals,(g.duration*i.p.fps as f64).round()as u32,i.p.fps).map_err(err)?;
    }
    i.running = true;
    a.cancel.store(false, Ordering::SeqCst);
    event(
        &mut i,
        "Director",
        "planning",
        if reference_pair.is_some() { "Preparing reference-style edit from separate raw footage" } else if fact_plan.is_some() { "Preparing native video from the reviewed public fact pack" } else if data_plan.is_some() { "Preparing a native comparison from reviewed user-supplied values" } else if comparison_plan.is_some() { "Preparing a native comparison from reviewed Wikidata structured quantities" } else if footage.is_some() { "Preparing a local edit of the imported footage" } else { "Reading brief and requesting creative plan" },
        None,
    );
    if !skills.is_empty() { event(&mut i, "Director", "planning", &format!("Loaded {} explicitly approved skill guide(s) for the structured planner", skills.len()), None); }
    drop(i);
    tokio::spawn(async move {
        let r = if let Some((reference,raw))=reference_pair {
            run_reference_workers(&a,g,reference,raw).await
        } else if let Some(plan)=fact_plan {
            run_fact_workers(&a,plan).await
        } else if let Some(plan)=data_plan {
            run_data_workers(&a,plan).await
        } else if let Some(plan)=comparison_plan {
            run_comparison_workers(&a,plan).await
        } else {
            match footage {
                Some(asset) => run_highlight_workers(&a, g, asset).await,
                None => run_workers(&a, g, &skills).await,
            }
        };
        let mut i = a.inner.lock().await;
        if let Err(e) = r {
            event(&mut i, "Director", "failed", &e, None);
        }
        i.running = false;
    });
    Ok(Json(json!({"started":true})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Revise {
    project_id: String,
    revision: u64,
    brief: String,
    provider: String,
    #[serde(default)]
    clip_id: Option<String>,
    #[serde(default)]
    skill_selections: Vec<skill_library::SkillRevision>,
    #[serde(default)]
    share_skills: bool,
}
async fn revise(State(a): State<App>, headers: HeaderMap, Json(r): Json<Revise>) -> Api<Value> {
    if r.brief.trim().is_empty() || r.brief.len() > 3000 {
        return Err(err("Enter a revision instruction up to 3000 bytes"));
    }
    if !["local", "freellm", "antigravity"].contains(&r.provider.as_str()) {
        return Err(err("Unknown revision provider"));
    }
    let mut i = a.inner.lock().await;
    require_context(&i, &headers)?;
    if r.project_id != i.active_id || r.revision != i.p.revision {
        return Err(conflict(
            "Project or revision changed; refresh before refining",
        ));
    }
    if busy(&i)
        || a.uploads.load(Ordering::SeqCst) != 0
        || a.proxies.is_busy()
        || a.visual_inspector.is_busy()
    {
        return Err(conflict("Finish the active job or media import first"));
    }
    if i.p.data_story.is_some() || i.p.research_comparison.is_some() {
        return Err(err("Reviewed comparison stories use local manual clip edits. Review updated source data and generate again instead of automatically rewriting the factual comparison."));
    }
    let skills = job_skills(&a.root, &r.provider, &r.skill_selections, r.share_skills).map_err(err)?;
    let scope = revision::Scope::new(&i.p, r.clip_id.as_deref()).map_err(err)?;
    let snapshot = i.p.clone();
    i.running = true;
    a.cancel.store(false, Ordering::SeqCst);
    event(
        &mut i,
        "Director",
        "planning",
        "Planning revisions to the existing timeline",
        None,
    );
    if !skills.is_empty() { event(&mut i, "Director", "planning", &format!("Loaded {} explicitly approved skill guide(s) for the structured revision", skills.len()), None); }
    drop(i);
    tokio::spawn(async move {
        let result = run_revision(&a, r, snapshot, scope, &skills).await;
        let mut i = a.inner.lock().await;
        if let Err(e) = result {
            event(&mut i, "Director", "failed", &e, None);
        }
        i.running = false;
    });
    Ok(Json(json!({"started":true})))
}
async fn run_revision(
    a: &App,
    r: Revise,
    snapshot: Project,
    scope: revision::Scope,
    skills: &[skill_library::SelectedSkill],
) -> Result<(), String> {
    let plan = if r.provider == "local" {
        revision::local_plan(&snapshot, &scope, &r.brief)?
    } else {
        let prompt = provider::with_skill_guidance(scope.prompt(&snapshot, &r.brief), skills)?;
        let raw = provider::request_plan_json(&prompt, &r.provider).await?;
        revision::parse(&raw)?
    };
    if a.cancel.load(Ordering::SeqCst) {
        return Err("Revision cancelled before any timeline changes".into());
    }
    // Entire plan is validated on a private copy before acquiring the commit lock.
    let (next, changes) = revision::apply(&snapshot, &scope, plan)?;
    let mut i = a.inner.lock().await;
    if a.cancel.load(Ordering::SeqCst) {
        return Err("Revision cancelled before any timeline changes".into());
    }
    if i.active_id != r.project_id || i.p.revision != r.revision {
        return Err("Project changed before revision; no edits applied".into());
    }
    let mut history = i.history.clone();
    history.push(i.p.clone());
    projects::bound(&mut history);
    save_current(&a.root, &i, &next, &history, &[])?;
    i.history = history;
    i.redo.clear();
    i.p = next;
    // Publish events only after the entire transaction is durably accepted.
    let count = changes.len();
    let mut workers = std::collections::BTreeSet::new();
    for change in changes {
        let target = i.p.clips.iter().find(|c| c.id == change.clip_id).cloned();
        event(
            &mut i,
            change.worker,
            "committed",
            change.message,
            target.as_ref(),
        );
        workers.insert(change.worker);
    }
    for worker in workers {
        event(&mut i, worker, "done", "Revision committed", None);
    }
    event(
        &mut i,
        "QA",
        "done",
        "Revision batch validated; one undo restores the prior edit",
        None,
    );
    event(
        &mut i,
        "Director",
        "done",
        &format!("{count} changes applied to the existing timeline"),
        None,
    );
    Ok(())
}
async fn cancel(State(a): State<App>, headers: HeaderMap) -> Api<Value> {
    let i = a.inner.lock().await;
    require_context(&i, &headers)?;
    a.cancel.store(true, Ordering::SeqCst);
    Ok(Json(json!({"cancel_requested":true})))
}
async fn job_event(a: &App, w: &str, phase: &str, msg: &str) {
    let mut i = a.inner.lock().await;
    event(&mut i, w, phase, msg, None)
}
async fn job_commit(a: &App, w: &str, cmd: Command, msg: &str) -> Result<(), String> {
    if a.cancel.load(Ordering::SeqCst) {
        return Err("Editing cancelled; committed changes remain editable".into());
    }
    let mut i = a.inner.lock().await;
    commit(&mut i, &a.root, cmd, w, msg)?;
    drop(i);
    sleep(Duration::from_millis(100)).await;
    Ok(())
}
/// Atomic optional SFX insertion after native picture commits. The new WAV
/// is cleaned up only if its asset and clips were not durably committed.
async fn add_scoped_sound_design(a:&App)->Result<usize,String>{
    let (id,snapshot)={let i=a.inner.lock().await;if a.cancel.load(Ordering::SeqCst){return Err("Editing cancelled".into())}(i.active_id.clone(),i.p.clone())};
    if snapshot.clips.iter().any(|c|matches!(c.track.as_str(),"Voice"|"Music"|"SFX")){return Err("Existing audio must be preserved".into())}
    let asset=shortform::create_audio(&a.root,snapshot.duration)?;
    let result=async{
        let clips=shortform::scoped_sound_clips(&snapshot,&asset)?;
        let mut next=snapshot.clone();next.assets.push(asset.clone());next.clips.extend(clips.iter().cloned());
        next.revision=snapshot.revision.checked_add(1).ok_or("Revision overflow")?;next.validate()?;
        let mut i=a.inner.lock().await;
        if a.cancel.load(Ordering::SeqCst)||i.active_id!=id||i.p.revision!=snapshot.revision{return Err("Editing cancelled or timeline changed before sound design commit".into())}
        let mut history=i.history.clone();history.push(i.p.clone());projects::bound(&mut history);
        save_current(&a.root,&i,&next,&history,&[])?;
        i.p=next;i.history=history;i.redo.clear();
        for c in &clips{event(&mut i,"Sound","committed","Placed original non-musical sound design (not source audio)",Some(c));}
        Ok::<_,String>(clips.len())
    }.await;
    if result.is_err(){shortform::cleanup(&a.root,&asset);}
    result
}
async fn run_comparison_workers(a:&App,plan:research_comparison::ResearchComparisonTimeline)->Result<(),String>{
    job_event(a,"Assets","editing",&format!("Reviewed Wikidata quantity statements from {} distinct public entities; no independent fact verification",plan.rows)).await;
    job_event(a,"Script","editing","Using the exact admitted values, common unit and source identifiers; no invented ranking").await;
    job_event(a,"Motion","editing","Preparing native editable comparison cards and original abstract composition").await;
    let mut i=a.inner.lock().await;
    if a.cancel.load(Ordering::SeqCst)||plan.project.revision!=i.p.revision.checked_add(1).ok_or("Revision overflow")? {
        return Err("Timeline changed or editing was cancelled; previous project preserved".into());
    }
    plan.project.validate()?;
    let mut history=i.history.clone();history.push(i.p.clone());projects::bound(&mut history);
    save_current(&a.root,&i,&plan.project,&history,&[])?;
    i.history=history;i.redo.clear();i.p=plan.project;
    let clips=i.p.clips.clone();
    for c in &clips {
        let (worker,message)=match c.track.as_str(){
            "Scenes"=>("Script","Placed editable common-unit source scene and authored script"),
            "Media"=>("Assets","Placed original native abstract motion"),
            "Graphics" if c.graphic.is_some()=>("Motion","Placed exact editable reviewed Wikidata comparison chart"),
            "Graphics"=>("Motion","Placed exact source value and item/revision attribution"),
            _=>("Motion","Placed native comparison layer"),
        };
        event(&mut i,worker,"committed",message,Some(c));
    }
    event(&mut i,"Script","done","Exact reviewed quantities and authored scripts saved",None);
    event(&mut i,"Assets","done","Original abstract motion only; no invented footage",None);
    event(&mut i,"Motion","done","Zero-based common-unit chart and source cards committed",None);
    event(&mut i,"Captions","done","Exact source values are visible; no inferred speech captions",None);
    event(&mut i,"Colour","done","Native comparison palette applied",None);
    event(&mut i,"Sound","done","No soundtrack invented; optional local authored-script narration can follow",None);
    if i.p.duration+0.001<plan.requested {
        let d=i.p.duration;
        event(&mut i,"Cut","done",&format!("Limited the edit to {d:.1}s of admitted values instead of unsupported filler"),None);
    }else{event(&mut i,"Cut","done","Reviewed Comparison covers the requested frame duration",None);}
    event(&mut i,"QA","done","Validated reviewed source snapshot, common unit and editable chart; export checks follow encoding",None);
    event(&mut i,"Director","done","Reviewed Research Comparison ready",None);
    Ok(())
}

async fn run_data_workers(a:&App,plan:data_story::DataTimeline)->Result<(),String>{
    job_event(a,"Assets","editing",&format!("Reviewed user-supplied comparison: {} rows, {} explicit image association(s). No sources fetched or independently verified.",plan.rows,plan.project.data_story_images.len())).await;
    job_event(a,"Script","editing","Building exact supplied value scenes and a common-unit comparison; no inferred claims").await;
    job_event(a,"Motion","editing","Preparing editable original comparison graphics").await;
    let mut i=a.inner.lock().await;
    if a.cancel.load(Ordering::SeqCst)||plan.project.revision!=i.p.revision.checked_add(1).ok_or("Revision overflow")? {
        return Err("Timeline changed or editing was cancelled; previous project preserved".into());
    }
    plan.project.validate()?;
    let mut history=i.history.clone();history.push(i.p.clone());projects::bound(&mut history);
    save_current(&a.root,&i,&plan.project,&history,&[])?;
    i.history=history;i.redo.clear();i.p=plan.project;
    let clips=i.p.clips.clone();
    for c in &clips{
        let (worker,message)=match c.track.as_str(){
            "Scenes"=>("Script","Placed editable scene and supplied-data narration script"),
            "Media" if !c.asset_id.is_empty()=>("Assets","Placed explicitly associated local illustration; not factual proof"),
            "Media"=>("Assets","Placed original native abstract composition"),
            "Graphics" if c.graphic.is_some()=>("Motion","Placed exact editable common-unit comparison chart"),
            "Graphics"=>("Motion","Placed supplied metric and source disclosure"),
            _=>("Motion","Placed native Data Story layer"),
        };
        event(&mut i,worker,"committed",message,Some(c));
    }
    event(&mut i,"Script","done","Supplied values and scene scripts saved; sources not independently verified",None);
    event(&mut i,"Assets","done","Original abstract motion or explicitly selected local illustrations; no remote media requested",None);
    event(&mut i,"Motion","done","Comparison chart and supplied-data cards committed",None);
    event(&mut i,"Captions","done","Exact supplied values are visible; no inferred speech captions",None);
    event(&mut i,"Colour","done","Native comparison palette applied",None);
    event(&mut i,"Sound","done","No audio invented; optional local authored-script narration can follow",None);
    if i.p.duration+0.001<plan.requested {
        let d=i.p.duration;
        event(&mut i,"Cut","done",&format!("Limited the edit to {d:.1}s of supplied data instead of padding"),None);
    }else{
        event(&mut i,"Cut","done","Data Story covers the reviewed frame duration",None);
    }
    event(&mut i,"QA","done","Validated exact editable data and source snapshot; export checks follow encoding",None);
    event(&mut i,"Director","done","Reviewed Data Story ready",None);
    Ok(())
}

async fn run_fact_workers(a:&App,plan:fact_explainer::FactTimeline)->Result<(),String>{
    job_event(a,"Assets","editing",&format!("Review-bound structured facts: {} rows; {} existing relevant image(s), no synthetic footage claim",plan.selected_facts,plan.visual_count)).await;
    job_event(a,"Script","editing","Placing exact source values and source-attributed plain narration scripts; no invented factual claims").await;
    job_event(a,"Motion","editing","Building restrained native factual-card motion and readable opening typography").await;
    let mut i=a.inner.lock().await;
    if a.cancel.load(Ordering::SeqCst)||plan.project.revision!=i.p.revision.checked_add(1).ok_or("Revision overflow")? {
        return Err("Timeline changed or editing was cancelled; previous project preserved".into());
    }
    plan.project.validate()?;
    let mut history=i.history.clone(); history.push(i.p.clone());projects::bound(&mut history);
    save_current(&a.root,&i,&plan.project,&history,&[])?;
    i.history=history;i.redo.clear();i.p=plan.project;
    let clips=i.p.clips.clone();
    for c in &clips {
        let (worker,message)=match c.track.as_str(){
            "Scenes"=>("Script","Placed editable source-grounded scene and narration script"),
            "Media"=>("Assets","Placed selected local image or original abstract motion"),
            "Graphics" if c.style=="fact_card"=>("Motion","Placed editable source-attributed fact card"),
            _=>("Motion","Placed opening source disclosure"),
        };
        event(&mut i,worker,"committed",message,Some(c));
    }
    event(&mut i,"Script","done","Exact source facts and authored narration scripts saved",None);
    event(&mut i,"Assets","done","Original local source imagery or abstract motion only",None);
    event(&mut i,"Motion","done","Source cards and transition timing committed",None);
    event(&mut i,"Captions","done","Exact source cards are visible; no inferred speech captions",None);
    event(&mut i,"Colour","done","Coherent native source-card palette applied",None);
    event(&mut i,"Sound","done","No soundtrack invented; optional authored-script local narration runs after generation",None);
    if i.p.duration+0.001<plan.requested {
        let d=i.p.duration;
        event(&mut i,"Cut","done",&format!("Limited the edit to {d:.1}s of supported source material instead of padding to the requested duration"),None);
    } else {
        event(&mut i,"Cut","done","Fact beats cover the requested frame duration",None);
    }
    event(&mut i,"QA","done","Validated exact frame coverage, source snapshot, editable factual graphics and script; export checks follow encoding",None);
    event(&mut i,"Director","done","Reviewed Fact Explainer ready",None);
    Ok(())
}

async fn run_sports_workers(a: &App, g: Generate) -> Result<(), String> {
    let dataset = g.sports_dataset.ok_or("Sports dataset missing")?;
    let mapping = g.sports_media;
    let scenes = sports::build_mode_with_media(&dataset, &mapping,g.sports_build_mode)?;
    let snapshot = a.inner.lock().await.p.clone();
    sports::validate_media_mode(&dataset, &mapping, &snapshot.assets,g.sports_build_mode)?;
    sports::validate_media_files(&a.root, &mapping, &snapshot.assets)?;
    let fps = snapshot.fps as f64;
    let total = (g.duration * fps).round() as u32;
    let duration = total as f64 / fps;
    let count = scenes.len() as u32;
    sports::validate_media_duration(&scenes, &mapping, &snapshot.assets, total, snapshot.fps)?;
    if total < count * 3 * snapshot.fps {
        return Err("Sports scene duration is too short".into());
    }
    let assigned = audio::assignments(&snapshot.assets, g.audio_roles.as_ref())?;
    // Allocate exact integer frames while giving longer factual player
    // scripts more room. The optional Piper action measures actual cue length.
    let spans=sports::scene_spans(&scenes,total,snapshot.fps)?;
    let title = "Sports · Player card analysis".to_string();
    let brief = if g.brief.trim().is_empty() {
        format!("Supplied {} card analysis",g.sports_build_mode.label())
    } else {
        g.brief
    };
    job_commit(
        a,
        "Director",
        Command::ResetSports {
            title,
            duration,
            brief,
            dataset,
            mode:g.sports_build_mode,
            media: mapping.clone(),
        },
        &format!("Accepted validated reviewed {} card dataset; no model or external media requested", g.sports_build_mode.label()),
    )
    .await?;
    job_event(
        a,
        "Director",
        "done",
        "Selected original Sports / Player Card Analysis theme",
    )
    .await;
    job_event(
        a,
        "Script",
        "editing",
        "Committing exact factual scene narration and role-aware outline",
    )
    .await;
    for (index, (scene, (lo, hi))) in scenes.iter().zip(&spans).enumerate() {
        let mut c = Clip::new(
            "Scenes",
            *lo as f64 / fps,
            (*hi - *lo) as f64 / fps,
            &scene.heading,
        );
        c.presentation = presentation::ScenePresentation::Clean;
        c.style = "ink".into();
        c.motion = "none".into();
        c.narration = Some(scene.narration.clone());
        // Deliberate transitions at changes of editorial purpose. Most card
        // comparisons retain clean cuts, not an effect at every boundary.
        let kind = if index == 1 {
            transitions::TransitionKind::WipeLeft
        } else if index == scenes.len().saturating_sub(1) {
            transitions::TransitionKind::SplitReveal
        } else if index == scenes.len().saturating_sub(2) && index > 1 {
            transitions::TransitionKind::PushUp
        } else if index > 1 && index % 3 == 0 {
            transitions::TransitionKind::WipeLeft
        } else {
            transitions::TransitionKind::Cut
        };
        if kind != transitions::TransitionKind::Cut {
            c.transition = transitions::SceneTransition { kind, frames: (snapshot.fps / 6).max(1) };
        }
        job_commit(
            a,
            "Script",
            Command::Add { clip: c },
            "Placed editable scene and supplied-fact narration script",
        )
        .await?;
    }
    job_event(
        a,
        "Script",
        "done",
        "Scene scripts saved; optional local narration is a separate explicit action",
    )
    .await;
    if !mapping.is_empty() {
        job_event(
            a,
            "Assets",
            "editing",
            "Placing only explicitly mapped local full card-screen captures",
        )
        .await;
        for (scene, (lo, hi)) in scenes.iter().zip(&spans) {
            if let Some(asset_id) = scene.card_id.as_ref().and_then(|id| mapping.get(id)) {
                let mut c = Clip::new(
                    "Media",
                    *lo as f64 / fps,
                    (*hi - *lo) as f64 / fps,
                    &format!("{} · Full supplied capture", scene.heading),
                );
                c.asset_id = asset_id.clone();
                c.style = "media".into();
                c.motion = "none".into();
                c.effects.fit = "contain".into();
                c.effects.frame = false;
                c.effects.inset = Some(sports::capture_inset());
                job_commit(a,"Assets",Command::Add{clip:c},"Placed mapped full-source local capture; original aspect and complete frame preserved").await?;
            }
        }
    }
    job_event(a,"Assets","done","Mapped local full captures / original neutral role badges; no game art fetch or visual download").await;
    job_event(
        a,
        "Cut",
        "done",
        "Contiguous integer-frame scene allocation without generic template footage",
    )
    .await;
    job_event(
        a,
        "Captions",
        "done",
        "All data labels native and editable; no invented speech captions",
    )
    .await;
    job_event(
        a,
        "Motion",
        "editing",
        "Building native role cards, same-role comparisons and conditional choices",
    )
    .await;
    for (scene, (lo, hi)) in scenes.iter().zip(&spans) {
        for (name, diagram) in &scene.diagrams {
            let mut d = diagram.clone();
            if let Some(capture) = scene
                .card_id
                .as_ref()
                .and_then(|id| mapping.get(id))
                .and_then(|id| snapshot.assets.iter().find(|asset| &asset.id == id))
                .and_then(|asset| asset.efhub_capture.as_ref())
            {
                for primitive in &mut d.primitives {
                    if primitive.text == "User capture · overlay: base" || primitive.text == "User capture · overlay: Smart" {
                        primitive.text = capture.label().into();
                    }
                }
            }
            sports::fit_frames(&mut d, *hi - *lo);
            let mut c = Clip::new("Graphics", *lo as f64 / fps, (*hi - *lo) as f64 / fps, name);
            c.style = "diagram".into();
            c.motion = "none".into();
            c.diagram = Some(d);
            // Deliberate camera-like push on the authored metric layer only.
            // Screenshot aperture and factual source remain untouched.
            if name.ends_with(" · Stats") {
                let last=(*hi-*lo).saturating_sub(1);
                c.keyframes=vec![
                    crate::keyframes::Keyframe::new(crate::keyframes::Property::Scale,0,1.,crate::keyframes::EASE_OUT),
                    crate::keyframes::Keyframe::new(crate::keyframes::Property::Scale,last,1.018,crate::keyframes::LINEAR),
                ];
            }
            job_commit(
                a,
                "Motion",
                Command::Add { clip: c },
                "Committed editable sports card layers and frame-relative stat/label reveals",
            )
            .await?;
        }
    }
    job_event(
        a,
        "Motion",
        "done",
        "Native Graphics layers committed; selected scene data remains editable",
    )
    .await;
    job_event(
        a,
        "Colour",
        "done",
        "Role-specific dark palettes and selected build-stat scale applied",
    )
    .await;
    job_event(
        a,
        "Sound",
        "editing",
        "Inspecting explicitly selected imported audio",
    )
    .await;
    let starts = spans
        .iter()
        .map(|(lo, _)| *lo as f64 / fps)
        .collect::<Vec<_>>();
    for c in audio::plan_audio(&assigned, duration, fps, &starts) {
        job_commit(
            a,
            "Sound",
            Command::Add { clip: c },
            "Placed user-selected imported audio",
        )
        .await?;
    }
    job_event(
        a,
        "Sound",
        "done",
        "No automatic model or music calls; optional explicitly selected voiceover available separately",
    )
    .await;
    job_event(
        a,
        "QA",
        "validating",
        "Checking typed source snapshot, clip geometry and frame coverage",
    )
    .await;
    let p = a.inner.lock().await.p.clone();
    p.validate()?;
    let actual = p
        .clips
        .iter()
        .filter(|c| c.track == "Scenes")
        .map(|c| {
            (
                (c.start * fps).round() as u32,
                ((c.start + c.duration) * fps).round() as u32,
            )
        })
        .collect::<Vec<_>>();
    if actual != spans {
        return Err("Sports scene frame coverage mismatch".into());
    }
    let review = creative_qa::assess(&p);
    job_event(a, "QA", "done", &review.summary()).await;
    job_event(a,"QA","done",&format!("Sports theme complete: reviewed {} stats and conditional role choices, not a verified ranking",g.sports_build_mode.label())).await;
    Ok(())
}
/// Narrow local intent gate. A project with several potential source videos is
/// never silently resolved by file order.
fn requests_footage_edit(brief: &str) -> bool {
    let words = brief
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    let any = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    let pair = |a: &str, z: &str| words.windows(2).any(|w| w[0] == a && w[1] == z);
    let source = any(&["video", "videos", "footage", "clip", "clips", "recording", "upload"]);
    let edit = any(&["edit", "trim", "recut", "cut", "condense", "shorten", "montage", "reel", "highlight", "highlights"]);
    let supplied = any(&["this", "existing", "uploaded", "imported", "my", "our", "attached", "footage"]);
    (source && edit && supplied)
        || (source && edit && words.len() <= 5)
        || pair("birthday", "video")
        || pair("highlight", "reel")
        || pair("highlights", "reel")
}

fn imported_video(asset: &Asset) -> bool {
    asset.kind == "video" && asset.source.is_none() && asset.efhub_capture.is_none()
}

fn highlights_portrait_scope(g:&Generate)->Result<(),String>{
    if g.highlights_portrait&&(g.provider!="local"||g.local_design!=typography::LocalDesign::Highlights||g.visual_asset_ids.is_some()){
        return Err("Portrait Highlights requires the local Highlights theme and an imported original video".into());
    }Ok(())
}
fn highlight_source(assets: &[Asset], g: &Generate) -> Result<Option<Asset>, String> {
    use typography::LocalDesign;
    let explicit = g.local_design == LocalDesign::Highlights || g.footage_asset_id.is_some();
    if g.provider != "local"
        || !matches!(g.local_design, LocalDesign::Classic | LocalDesign::Highlights)
        || g.visual_asset_ids.is_some()
    {
        return if explicit {
            Err("Imported footage editing uses the local Highlights or Classic planner without a web visual scope".into())
        } else {
            Ok(None)
        };
    }
    if !explicit && !requests_footage_edit(&g.brief) {
        return Ok(None);
    }
    if let Some(id) = &g.footage_asset_id {
        return assets.iter().find(|asset| &asset.id == id && imported_video(asset))
            .cloned().map(Some)
            .ok_or_else(|| "Choose a video you imported into this project".into());
    }
    let mut videos = assets.iter().filter(|asset| imported_video(asset));
    match (videos.next(), videos.next()) {
        (Some(asset), None) => Ok(Some(asset.clone())),
        (None, _) if explicit => Err("Import the video you want the local planner to edit first".into()),
        (None, _) => Ok(None),
        _ => Err("Several imported videos are available. Select the exact video to edit".into()),
    }
}

fn highlight_title(brief: &str) -> &'static str {
    if brief.split(|c: char| !c.is_alphanumeric())
        .any(|w| w.eq_ignore_ascii_case("birthday"))
    {
        "Happy Birthday"
    } else {
        "Highlights"
    }
}

fn highlight_overlay(start: f64, duration: f64, text: &str, fps: f64, closing: bool, landscape: bool) -> Clip {
    let mut clip = Clip::new("Graphics", start, duration, text);
    // The native plain Graphics renderer tilts its origin by -0.05 rad.
    clip.rotation = 0.05_f64.to_degrees();
    clip.motion = "none".into();
    clip.y = if landscape { 65. } else { 145. };
    clip.typography = Some(typography::Typography {
        font: "serif".into(),
        size: if closing { 48 } else { 56 },
        weight: 700,
        color: "#fff4e4".into(),
        shadow: true,
        plate: false,
        max_lines: 1,
        enter: "fade".into(),
        enter_frames: (fps * 0.19).round() as u32,
        exit: "fade".into(),
        exit_frames: (fps * 0.2).round() as u32,
        stagger: 0,
        ..typography::Typography::default()
    });
    clip
}

/// Derive a readable label only from a recognizable literal source-title
/// prefix. No species, growth duration or result is inferred from footage.
fn timelapse_source_label(title:&str)->Option<String>{
    if title.chars().any(char::is_control){return None}
    let title=title.trim();let lower=title.to_ascii_lowercase();
    let stem=if lower.ends_with(".webm"){title.get(..title.len()-5)?}else if lower.ends_with(".mp4"){title.get(..title.len()-4)?}else{title};
    let lower=stem.to_ascii_lowercase();
    let label=if let Some(prefix)=["timelapse of ","time-lapse of ","time lapse of "].into_iter().find(|p|lower.starts_with(p)){
        let label=stem.get(prefix.len()..)?.trim();
        label.strip_prefix("a ").or_else(||label.strip_prefix("A ")).unwrap_or(label)
    }else if let Some(suffix)=[" timelapse"," time-lapse"," time lapse"].into_iter().find(|p|lower.ends_with(p)){
        stem.get(..stem.len()-suffix.len())?.trim()
    }else{return None};
    if !(3..=48).contains(&label.chars().count())||label.chars().any(char::is_control){return None}
    let mut chars=label.chars();let first=chars.next()?;
    Some(first.to_uppercase().chain(chars).collect())
}

/// Brief-directed celebration treatment. These are deliberately explicit
/// design motifs, not claims about events or people seen in the footage.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
struct BirthdayTheme{
    enabled:bool, balloons:bool, confetti:bool, glow:bool, stickers:bool, sparkle:bool,
}
impl BirthdayTheme{
    fn from_brief(brief:&str)->Self{
        let words=brief.split(|c:char|!c.is_alphanumeric()).filter(|w|!w.is_empty())
            .map(str::to_lowercase).collect::<Vec<_>>();
        let joined=format!(" {} ",words.join(" "));
        let has=|p:&str|joined.contains(&format!(" {p} "));
        let any=|ps:&[&str]|ps.iter().any(|p|has(p));
        if !has("birthday")||any(&["no effects","without effects","no decorative effects","without decorative effects","no birthday effects","no decorations","without decorations",
            "no animation","no animations","simple","plain","minimal","titles only","text only","just text","just cuts"]){
            return Self::default();
        }
        Self{enabled:true,
            balloons:!any(&["no balloon","no balloons","without balloons"]),
            confetti:!any(&["no confetti","without confetti"]),
            glow:!any(&["no glow","without glow"]),
            stickers:!any(&["no sticker","no stickers","without stickers"]),
            sparkle:!any(&["no sparkle","no sparkles","without sparkle","without sparkles"]),
        }
    }
}
fn is_celebration_style(style:&str)->bool{
    matches!(style,"celebrate_balloons"|"celebrate_confetti"|"celebrate_glow"|"celebrate_sticker"|"celebrate_sparkle")
}
/// Native editable opacity keys wrap a procedural vector effect. No source
/// pixel replacement or baked image asset; every effect can be removed,
/// moved, recolored or retimed by the same Graphics inspector.
fn celebration_clip(style:&str,start:u32,frames:u32,text:&str,color:&str,strength:f64,fps:u32)->Option<Clip>{
    let minimum=((fps as f64*0.42).round()as u32).max(4);
    if frames<minimum{return None;}
    let mut c=Clip::new("Graphics",start as f64/fps as f64,frames as f64/fps as f64,text);
    c.style=style.into();
    c.color=color.into();
    c.motion="none".into();
    c.opacity=strength;
    use keyframes::{Keyframe,Property,LINEAR};
    let last=frames-1;
    let edge=((fps as f64*0.25).round()as u32).max(1).min(last/3);
    let ease=[0.42,0.,0.58,1.];
    c.keyframes=vec![
        Keyframe::new(Property::Opacity,0,0.,ease),
        Keyframe::new(Property::Opacity,edge,strength,LINEAR),
        Keyframe::new(Property::Opacity,last-edge,strength,ease),
        Keyframe::new(Property::Opacity,last,0.,LINEAR),
    ];
    Some(c)
}
fn birthday_theme_graphics(plan:&footage::FootagePlan,theme:BirthdayTheme,fps:u32)->Vec<Clip>{
    if !theme.enabled||plan.shots.is_empty(){return Vec::new();}
    let frames=|sec:f64|(sec*fps as f64).round()as u32;
    let total=plan.duration_frames;
    let open=frames(2.4).min(plan.shots[0].frames).min(total/2);
    let close=if total>=frames(4.0){frames(2.2).min(plan.shots.last().unwrap().frames).min(total/2)}else{0};
    let end_start=total-close;
    let mut out=Vec::new();
    let mut add=|style,start,len,text,color,strength|{
        if let Some(c)=celebration_clip(style,start,len,text,color,strength,fps){out.push(c);}
    };
    // Warm gold and soft rose corner clusters stay brief. The renderer owns
    // aspect-aware edge geometry; no text plate or center-spanning particles.
    if theme.glow {add("celebrate_glow",0,open,"Soft golden glow","#ffc778",0.58);}
    if theme.balloons {add("celebrate_balloons",0,open,"Pastel balloons","#ffa9c9",0.86);}
    if theme.confetti {add("celebrate_confetti",0,open.min(frames(1.35)),"Celebration confetti","#ffcf83",0.76);}
    if theme.sparkle {add("celebrate_sparkle",0,open.min(frames(1.7)),"Gentle sparkles","#fff0bd",0.55);}
    if close>0 {
        if theme.glow {add("celebrate_glow",end_start,close,"Soft golden glow","#ffc778",0.56);}
        if theme.balloons {add("celebrate_balloons",end_start,close,"Pastel balloons","#d4b8ff",0.79);}
        if theme.confetti {let n=close.min(frames(1.3));add("celebrate_confetti",total-n,n,"Celebration confetti","#ffc778",0.70);}
    }
    // Choose at most two well-separated existing scene boundaries, nearest
    // evenly spaced montage beats. We never invent a birthday event or use
    // an arbitrary source-specific time.
    let mut eligible=Vec::new();
    let mut timeline=0u32;
    for (i,shot) in plan.shots.iter().enumerate(){
        let len=frames(1.5).min(shot.frames/2);
        let start=timeline;
        timeline=timeline.saturating_add(shot.frames);
        if i>0&&len>=frames(0.6)&&start>=open.saturating_add(frames(0.45))
            &&start.saturating_add(len).saturating_add(frames(0.35))<=end_start{
            eligible.push((start,len));
        }
    }
    let mut beats:Vec<(u32,u32)>=Vec::new();
    if theme.stickers||theme.sparkle {
        for target in [total/3,total.saturating_mul(2)/3] {
            if let Some(&(start,len))=eligible.iter().filter(|(start,_)|
                beats.iter().all(|(old,_)|start.abs_diff(*old)>=frames(3.0)))
                .min_by_key(|(start,_)|start.abs_diff(target)){
                beats.push((start,len));
            }
        }
        beats.sort_unstable();
        for (i,(start,len)) in beats.iter().copied().enumerate(){
            if theme.stickers{add("celebrate_sticker",start,len,if i==0{"Celebrate!"}else{"Make a wish"},"#ffd59b",0.88);}
            if theme.sparkle{add("celebrate_sparkle",start,len,"Gentle sparkles","#f9c1e3",0.50);}
        }
    }
    // A very short or two-shot montage still gets one small birthday sticker
    // rather than inventing an extra middle scene just for the decoration.
    if beats.is_empty()&&theme.stickers {
        let (start,len)=if close>0{(end_start,close)}else{(0,open)};
        add("celebrate_sticker",start,len.min(frames(1.55)),"Make a wish","#ffd59b",0.83);
    }
    if close>0&&theme.sparkle{add("celebrate_sparkle",end_start,close.min(frames(1.7)),"Gentle sparkles","#fff0bd",0.55);}
    out
}
fn birthday_title(start:u32,frames:u32,text:&str,fps:u32,closing:bool,landscape:bool)->Clip{
    let mut title=highlight_overlay(start as f64/fps as f64,frames as f64/fps as f64,text,fps as f64,closing,landscape);
    let t=title.typography.as_mut().unwrap();
    // Typeface and hierarchy are native typography, not baked pixels.
    t.size=if closing{if landscape{53}else{46}}else if landscape{84}else{74};
    t.weight=if closing{500}else{700};
    t.color=if closing{"#fff2de".into()}else{"#ffe2a8".into()};
    t.stroke=1;
    t.max_lines=if closing{2}else{1};
    t.enter=if closing{"fade".into()}else{"rise".into()};
    t.enter_frames=((fps as f64*0.27).round()as u32).min(frames/3);
    t.exit_frames=((fps as f64*0.24).round()as u32).min(frames/3);
    title
}

/// Extend only into *unused* source frames before the incoming clip.
/// The overlap is outside the selected core intervals and never increases
/// output duration. The two native video layers play distinct moving source
/// times, so no held still frame or substitute footage is required.
fn hard_cut_requested(brief:&str)->bool {
    let words=brief.split(|c:char|!c.is_alphanumeric()).filter(|w|!w.is_empty())
        .map(str::to_lowercase).collect::<Vec<_>>();
    let joined=format!(" {} ",words.join(" "));
    ["uncut","no cuts","full length","entire video","hard cut","hard cuts","straight cut","straight cuts",
        "no transition","no transitions","without transitions","no dissolve","no dissolves","no crossfade","no crossfades",
        "without crossfade","no cross fade","no cross fades"].iter().any(|p|joined.contains(&format!(" {p} ")))
}
// Retain the previous Reference Edit substring opt-out (e.g. "hard
// cutting") in addition to Highlights' exact explicit phrases.
fn reference_hard_cut_requested(brief:&str)->bool{
    let lower=brief.to_lowercase();
    hard_cut_requested(brief)||lower.contains("hard cut")||lower.contains("no transition")||lower.contains("no dissolve")
}
fn highlight_dissolve_handles(plan: &footage::FootagePlan, brief: &str, fps:u32) -> Vec<u32> {
    let words=brief.split(|c:char|!c.is_alphanumeric()).filter(|w|!w.is_empty())
        .map(str::to_lowercase).collect::<Vec<_>>();
    let joined=format!(" {} ",words.join(" "));
    let phrase=|p:&str|joined.contains(&format!(" {p} "));
    let disabled=hard_cut_requested(brief);
    let slow=["birthday","memory","memories","smooth","smoother","soft","gentle","nostalgic","wedding"].iter().any(|p|phrase(p));
    let fast=["fast","dynamic","sport","sports","high energy","energetic","action"].iter().any(|p|phrase(p));
    let target=if disabled{0}else{((if slow{0.42}else if fast{0.24}else{0.32})*fps as f64).round()as u32};
    let mut handles=vec![0;plan.shots.len()];
    for (i,pair) in plan.shots.windows(2).enumerate(){
        let prev=&pair[0];let incoming=&pair[1];
        let gap=incoming.source_in_frames.saturating_sub(prev.source_in_frames.saturating_add(prev.frames));
        let h=target.min(gap).min(prev.frames/4).min(incoming.frames/4);
        if h>=3{handles[i+1]=h;}
    }
    handles
}

fn compose_highlight(
    snapshot: &Project,
    g: &Generate,
    asset: &Asset,
    plan: &footage::FootagePlan,
    source_audio: Option<&Asset>,
) -> Result<Project, String> {
    compose_highlight_with_handles(snapshot,g,asset,plan,source_audio,None)
}
fn compose_highlight_with_handles(
    snapshot:&Project,g:&Generate,asset:&Asset,plan:&footage::FootagePlan,
    source_audio:Option<&Asset>,selected_handles:Option<&[u32]>
)->Result<Project,String>{
    let fps = snapshot.fps as f64;
    let duration = plan.duration_frames as f64 / fps;
    let requested_frames = (g.duration * fps).round() as u32;
    if plan.shots.is_empty()
        || plan.duration_frames < snapshot.fps
        || plan.duration_frames > requested_frames
        || plan.duration_frames > plan.source_frames
    {
        return Err("The local footage analysis produced no valid edit of at least one second".into());
    }
    let title = highlight_title(&g.brief);
    let landscape=plan.landscape&&!g.highlights_portrait;
    let no_title=g.highlights_portrait&&reference_phrase(&g.brief,&["no title","no titles","no text","without title","without titles","without text"]);
    let mut next = snapshot.apply(Command::Reset {
        title: if g.highlights_portrait&&title=="Highlights"{"Portrait edit"}else{title}.into(), duration, brief: g.brief.clone(),
    })?;
    if let Some(audio) = source_audio {
        next = next.apply(Command::AddAsset { asset: audio.clone() })?;
    }
    let mut start_frames: u32 = 0;
    let mut previous_source_end: u32 = 0;
    let mut starts = Vec::with_capacity(plan.shots.len());
    let eligible=if g.highlights_portrait&&reference_hard_cut_requested(&g.brief){vec![0;plan.shots.len()]}else{highlight_dissolve_handles(plan,&g.brief,snapshot.fps)};
    // A reviewed mixture may only *remove* otherwise valid native handle
    // overlaps, never extend beyond the same source/shot safety bounds.
    let handles=if let Some(selected)=selected_handles{
        if selected.len()!=eligible.len()||selected.iter().zip(&eligible).any(|(h,cap)|*h!=0&&h!=cap){
            return Err("Invalid selected native dissolve handles".into());
        }
        selected.to_vec()
    }else{eligible};
    for (index,shot) in plan.shots.iter().enumerate() {
        if shot.frames == 0 || !shot.score.is_finite() || shot.source_in_frames < previous_source_end {
            return Err("Footage analysis returned empty or out-of-order source cuts".into());
        }
        previous_source_end = shot.source_in_frames.checked_add(shot.frames)
            .filter(|end| *end <= plan.source_frames)
            .ok_or("Footage cut exceeds the probed source duration")?;
        let start = start_frames as f64 / fps;
        let len = shot.frames as f64 / fps;
        start_frames = start_frames.checked_add(shot.frames).ok_or("Invalid footage duration")?;
        if start_frames > plan.duration_frames {
            return Err("Footage cuts exceed the planned timeline".into());
        }
        starts.push(start);
        let mut scene = Clip::new("Scenes", start, len, "");
        scene.presentation = presentation::ScenePresentation::Clean;
        scene.style = "ink".into();
        scene.motion = "none".into();
        scene.color = "#e9b78e".into();
        let incoming=handles[index];
        let outgoing=handles.get(index+1).copied().unwrap_or(0);
        let media_start=(start_frames-shot.frames-incoming) as f64/fps;
        let media_len=(shot.frames+incoming) as f64/fps;
        let media_source=(shot.source_in_frames-incoming) as f64/fps;
        let mut media = Clip::new("Media", media_start, media_len, "Imported footage");
        media.asset_id = asset.id.clone();
        media.source_in = media_source;
        if incoming>0 {
            use keyframes::{Keyframe,Property,LINEAR};
            // Later native Media layers render above earlier ones on the
            // same layer index. Their real frames ease in over the previous
            // moving frame, while the outgoing layer remains fully opaque.
            media.keyframes=vec![
                Keyframe::new(Property::Opacity,0,0.,[0.42,0.,0.58,1.]),
                Keyframe::new(Property::Opacity,incoming,1.,LINEAR),
            ];
        }
        media.motion = "none".into();
        media.style = "media".into();
        media.effects.fit = "contain".into();
        media.effects.frame = false;
        media.effects.contrast = 1.025;
        media.effects.saturation = 1.035;
        if g.highlights_portrait{
            media.effects.contrast=1.;media.effects.saturation=1.;
            media.effects.ambient=(plan.display_aspect/(9./16.)-1.).abs()>0.025&&!reference_phrase(&g.brief,&["no backdrop","no blur","no background","without backdrop","without blur"]);
        }
        next.clips.extend([scene, media]);
        if let Some(audio) = source_audio {
            let mut voice = Clip::new("Voice", media_start, media_len, "Original video sound");
            voice.asset_id = audio.id.clone();
            voice.source_in = media_source;
            voice.volume = 0.86;
            // Match the visual handles exactly. Equal-duration linear fades
            // sum to a constant gain for simultaneous incoming/outgoing audio.
            // Retain short click-prevention fades at hard cuts and outer edges.
            voice.fade_in = if incoming>0{incoming as f64/fps}else{0.018_f64.min(len*0.2)};
            voice.fade_out = if outgoing>0{outgoing as f64/fps}else{0.025_f64.min(len*0.2)};
            next.clips.push(voice);
        }
    }
    if start_frames != plan.duration_frames {
        return Err("Footage cuts do not cover the planned timeline exactly".into());
    }
    let mut theme=BirthdayTheme::from_brief(&g.brief);
    if g.highlights_portrait&&reference_phrase(&g.brief,&["no text","without text"]){theme.stickers=false;}
    if theme.enabled{
        // Effects sit below the titles in the native Graphics layer order.
        next.clips.extend(birthday_theme_graphics(plan,theme,snapshot.fps));
        if !no_title{
            let opener=((fps*2.15).round()as u32).min(plan.duration_frames/2).min(plan.shots[0].frames).max(1);
            next.clips.push(birthday_title(0,opener,title,snapshot.fps,false,landscape));
            if plan.duration_frames>=(fps*4.).round()as u32{
                let closer=((fps*1.85).round()as u32).min(plan.duration_frames/2).min(plan.shots.last().unwrap().frames).max(1);
                next.clips.push(birthday_title(plan.duration_frames-closer,closer,"Wishing you a beautiful year",snapshot.fps,true,landscape));
            }
        }
    }else if !no_title&&(!g.highlights_portrait||title=="Happy Birthday"){
        let opener_frames = (fps * 1.65).round() as u32;
        let opener = opener_frames.min(plan.duration_frames / 2).max(1);
        next.clips.push(highlight_overlay(0., opener as f64 / fps, title, fps, false, landscape));
        if title == "Happy Birthday" && plan.duration_frames >= (fps * 4.) as u32 {
            let closer = (fps * 0.95).round() as u32;
            next.clips.push(highlight_overlay(
                (plan.duration_frames - closer) as f64 / fps, closer as f64 / fps, title, fps, true, landscape,
            ));
        }
    }
    // Include supplied timeline audio when explicitly assigned, not temporary
    // derivatives from older generated timelines or invented accompaniment.
    if let Some(roles) = g.audio_roles.as_ref() {
        let assigned = audio::assignments(&snapshot.assets, Some(roles))?
            .into_iter().filter(|(asset, _)| !asset.url.ends_with("-original.wav")).collect::<Vec<_>>();
        let mut additional = audio::plan_audio(&assigned, duration, fps, &starts);
        if source_audio.is_some() {
            for clip in &mut additional {
                if clip.track == "Music" { clip.volume = clip.volume.min(0.22); }
            }
        }
        next.clips.extend(additional);
    }
    if g.highlights_portrait{(next.width,next.height)=(1080,1920);}else if landscape{(next.width,next.height)=(1920,1080);}
    // One transaction, one revision/undo; no partially generated cut in history.
    next.revision = snapshot.revision.checked_add(1).ok_or("Project revision exhausted")?;
    next.validate()?;
    Ok(next)
}

fn reference_motion_disabled(brief:&str)->bool{
    let words=brief.split(|c:char|!c.is_alphanumeric()).filter(|s|!s.is_empty()).map(str::to_lowercase).collect::<Vec<_>>();
    let text=format!(" {} ",words.join(" "));
    ["no motion","no zoom","no camera motion","no camera movement","no movement","no animation",
        "without motion","without zoom","without camera motion","no zooming","static framing","static camera","keep framing"].iter().any(|p|text.contains(&format!(" {p} ")))
}
#[cfg(test)]
fn compose_reference(snapshot:&Project,g:&Generate,raw:&Asset,reference:&Asset,plan:&footage::FootagePlan,
    profile:&reference_style::ReferenceStyle,source_audio:Option<&Asset>)->Result<Project,String>{
    compose_reference_with_motion(snapshot,g,raw,reference,plan,profile,source_audio,&[])
}
fn reference_grade_disabled(brief:&str)->bool{
    let words=brief.to_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|w|!w.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let text=format!(" {} ",words.join(" "));
    ["no grade","no grading","no color grading","no colour grading","no color correction","no colour correction","original colors","original colours","keep colors","keep colours","without grading"].iter().any(|p|text.contains(&format!(" {p} ")))
}
fn reference_phrase(brief:&str,phrases:&[&str])->bool{
    let text=format!(" {} ",brief.to_lowercase().split(|c:char|!c.is_alphanumeric()).filter(|w|!w.is_empty()).collect::<Vec<_>>().join(" "));
    phrases.iter().any(|p|text.contains(&format!(" {p} ")))
}
fn reference_no_desaturation(brief:&str)->bool{
    reference_phrase(brief,&["no desaturation","without desaturation","no desaturating","keep saturation"])
}
fn reference_natural_grade(brief:&str)->bool{
    reference_phrase(brief,&["subtle grade","gentle grade","natural color","natural colour","natural colors","natural colours","natural look","natural lighting","natural tones","keep it natural","preserve skin","preserve skin tones"])
}
fn reference_strong_grade(brief:&str)->bool{
    reference_phrase(brief,&["strong grade","strong color grade","strong colour grade","strong cinematic grade","strong cinematic grading","heavy grade","heavy grading","dramatic grade","dramatic grading","dark moody grade","high contrast grade","aggressive grade"])
}
fn reference_safe_grade(brief:&str)->bool{
    !reference_grade_disabled(brief)&&(reference_natural_grade(brief)||(reference_no_desaturation(brief)&&!reference_strong_grade(brief)))
}
fn reference_muted_grade_disabled(brief:&str)->bool{
    reference_grade_disabled(brief)||reference_natural_grade(brief)||reference_no_desaturation(brief)
}
fn compose_reference_with_motion(
    snapshot:&Project,g:&Generate,raw:&Asset,reference:&Asset,plan:&footage::FootagePlan,
    profile:&reference_style::ReferenceStyle,source_audio:Option<&Asset>,raw_motion:&[Option<reference_style::MotionAggregate>]
)->Result<Project,String>{
    compose_reference_with_analysis(snapshot,g,raw,reference,plan,profile,source_audio,raw_motion,None)
}
fn compose_reference_with_analysis(
    snapshot:&Project,g:&Generate,raw:&Asset,reference:&Asset,plan:&footage::FootagePlan,
    profile:&reference_style::ReferenceStyle,source_audio:Option<&Asset>,raw_motion:&[Option<reference_style::MotionAggregate>],
    grade_override:Option<&[reference_edit::Grade]>
)->Result<Project,String>{
    use reference_edit::{ReferenceEditSnapshot,grade,transition_brief};
    let mut source_plan=plan.clone();
    // Match the reference orientation category, but contain the full raw frame.
    source_plan.landscape=profile.landscape;
    let mut timing_request:Generate=serde_json::from_value(json!({
        "brief":transition_brief(profile),"duration":g.duration,"provider":"local"
    })).map_err(|_|"Reference timing request invalid")?;
    // An explicit user hard-cut preference always takes precedence. A
    // strong mixed aggregate selects a native handle quota, not a copy of
    // the reference's sequence. Existing single-family/fallbacks remain.
    let selected=if reference_hard_cut_requested(&g.brief){
        timing_request.brief="hard cuts".into();None
    }else if let Some(fraction)=reference_edit::mixed_gradual_fraction(profile){
        timing_request.brief=if profile.cadence.median_shot_seconds<1.7{"dynamic"}else{"smooth transitions"}.into();
        let eligible=highlight_dissolve_handles(&source_plan,&timing_request.brief,snapshot.fps);
        Some(reference_edit::mixed_handles(&eligible,fraction))
    }else{None};
    let mut next=compose_highlight_with_handles(snapshot,&timing_request,raw,&source_plan,source_audio,selected.as_deref())?;
    // The Highlights helper authors neutral title overlays; reference mode
    // must not copy a caption or add baseline template text. Keep raw only.
    next.clips.retain(|c|c.track!="Graphics");
    next.title="Reference Edit".into();
    next.brief=if g.brief.trim().is_empty(){"Reference-style raw footage edit".into()}else{g.brief.clone()};
    let neutral_grade=reference_grade_disabled(&g.brief);
    let natural=reference_safe_grade(&g.brief);
    let mut base_adjustment=if neutral_grade||natural{reference_edit::neutral_grade()}else{grade(profile)};
    if reference_no_desaturation(&g.brief){base_adjustment.saturation=1.;}
    let selected_grades=grade_override.filter(|grades|!neutral_grade&&(natural||!reference_muted_grade_disabled(&g.brief))&&grades.len()==plan.shots.len());
    let fps=snapshot.fps;
    let handles=next.clips.iter().filter(|c|c.track=="Media").zip(&plan.shots)
        .map(|(c,shot)|((c.duration*fps as f64).round()as u32).saturating_sub(shot.frames)).collect::<Vec<_>>();
    for (k,c) in next.clips.iter_mut().filter(|c|c.track=="Media").enumerate(){
        let mut adjustment=selected_grades.and_then(|grades|grades.get(k)).copied().unwrap_or(base_adjustment);
        if natural{
            adjustment.brightness=adjustment.brightness.clamp(1.,1.04);
            adjustment.contrast=adjustment.contrast.clamp(1.,1.024);
            adjustment.saturation=adjustment.saturation.clamp(0.98,1.04);
        }
        if reference_no_desaturation(&g.brief){adjustment.saturation=1.;}
        c.effects.brightness=adjustment.brightness;
        c.effects.contrast=adjustment.contrast;
        c.effects.saturation=adjustment.saturation;
        c.effects.fit=if g.reference_fill_crop{"cover"}else{"contain"}.into();
        c.effects.ambient=g.reference_soft_backdrop;
        // Explicit fill can crop content; never silently apply it. Contained
        // motion model is not reused on a cropped clip.

        // Same lag, same spatial resolution; only a reliably stable core
        // receives a bounded contained push. Legacy/incomplete diagnostics
        // never justify animation. Neither incoming nor outgoing dissolve
        // overlap changes scale. No crop, retiming or source replacement.
        if !g.reference_fill_crop&&!reference_motion_disabled(&g.brief)&&raw_motion.len()==plan.shots.len(){
            let core=plan.shots[k].frames;
            let incoming=handles[k];
            let outgoing=handles.get(k+1).copied().unwrap_or(0);
            let last=core+incoming-1;
            let end=last.saturating_sub(outgoing);
            let ramp=end.saturating_sub(incoming);
            if core>=fps&&ramp>=fps/2{
                let seconds=ramp as f64/fps as f64;
                if let Some(amount)=reference_style::contained_motion_amount(profile.motion.as_ref(),raw_motion[k].as_ref(),seconds.max(1.)){
                    use keyframes::{Keyframe,Property,LINEAR};
                    let amount=amount.min(0.035*seconds);
                    let initial=1.-amount;
                    c.keyframes.push(Keyframe::new(Property::Scale,0,initial,if incoming>0{LINEAR}else{[0.42,0.,0.58,1.]}));
                    if incoming>0{c.keyframes.push(Keyframe::new(Property::Scale,incoming,initial,[0.42,0.,0.58,1.]));}
                    c.keyframes.push(Keyframe::new(Property::Scale,end,1.,LINEAR));
                    if end<last{c.keyframes.push(Keyframe::new(Property::Scale,last,1.,LINEAR));}
                }
            }
        }
        if c.asset_id!=raw.id{return Err("Reference analysis attempted to use non-raw media".into());}
    }
    next.reference_edit=Some(ReferenceEditSnapshot{
        reference_asset_id:reference.id.clone(),raw_asset_id:raw.id.clone(),
        profile:profile.clone(),preserve_original_audio:g.preserve_original_audio,montage_reordered:false
    });
    next.validate()?;
    Ok(next)
}
fn reference_rhythm_strength(profile:&reference_style::ReferenceStyle,brief:&str,preserve:bool)->f64{
    let hard=reference_hard_cut_requested(brief)||reference_edit::transition_brief(profile)=="hard cuts";
    // Mixed evidence never enters the hard-only rhythm branch, even if
    // cadence fallback looks fast or the user overrides transitions.
    if preserve&&hard&&reference_edit::mixed_gradual_fraction(profile).is_none(){
        profile.rhythm_strength().unwrap_or(0.)
    }else{0.}
}
// Reference Edit's explicit duration preset is a target, not the ordinary
// Highlights duration ceiling. The source allocator already limits the
// number of genuine cuts by available gaps and merges contiguous windows.
fn reference_duration_target(requested:u32,source_frames:u32)->u32{
    requested.min(source_frames)
}
fn smart_cover_verified(context_only:bool,requires_companion:bool,verified:Option<&subject_track::VerifiedShot>)->bool{
    !context_only&&verified.is_some_and(|v|v.total>=4&&v.tracked==v.total&&v.visible==v.total&&v.minimum>=0.90&&(!requires_companion||v.companion_visible==v.total))
}
async fn run_reference_workers(a:&App,g:Generate,reference:Asset,raw:Asset)->Result<(),String>{
    let snapshot=a.inner.lock().await.p.clone();let fps=snapshot.fps;
    job_event(a,"Assets","editing","Measuring local reference cadence, color, motion and broad audio-energy rhythm; no reference media copied").await;
    let profile=reference_style::analyze(&a.root,&reference,&raw,&a.cancel).await?;
    let target=profile.target_shot_seconds().unwrap_or(4.);
    job_event(a,"Director","planning",&format!("Reference median shot {:.2}s, evidence {:.2}; raw editing target {:.2}s per preferred shot",profile.cadence.median_shot_seconds,profile.cadence.confidence,target)).await;
    if let Some(character)=profile.transitions.as_ref(){
        job_event(a,"Motion","planning",&format!("Measured transition character: {} abrupt, {} fade/dip, {} dissolve candidates; broad evidence {:.2}. Native raw-source transitions remain bounded by available handles.",character.abrupt_candidates,character.fade_dip_candidates,character.dissolve_candidates,character.confidence)).await;
    }
    let requested=(g.duration*fps as f64).round()as u32;
    let source_frames=(raw.duration*fps as f64+1e-6).floor()as u32;
    let want=reference_duration_target(requested,source_frames);
    // A reference-associated energy rhythm is actionable only on actual
    // retained raw audio at native hard cuts, never reference media.
    let rhythm_strength=reference_rhythm_strength(&profile,&g.brief,g.preserve_original_audio);
    let fast_abrupt_target=if rhythm_strength==0.&&!reference_edit::fast_cadence_opt_out(&g.brief){reference_edit::corroborated_fast_cadence(&profile)}else{None};
    let (plan,report,rhythm)=footage::analyze_with_style_and_rhythm(&a.root,&raw,fps,want,&g.brief,&a.cancel,
        target,profile.cadence.confidence,profile.cadence.duration_fractions,rhythm_strength,fast_abrupt_target,g.reference_short_form,if g.reference_short_form&&g.reference_fill_crop{Some(if profile.landscape{16./9.}else{9./16.})}else{None},g.reference_smart_fit).await?;
    if rhythm.quality_trim_frames>0{
        if plan.duration_frames+rhythm.quality_trim_frames!=want||plan.shots.iter().map(|s|s.frames).sum::<u32>()!=plan.duration_frames{return Err("Quality-first frame audit mismatch".into());}
        job_event(a,"Director","planning",&format!("Explicit quality over duration: requested {:.2}s, available planning budget {:.2}s, retained {:.2}s of independently sampled readable framing. Removed {:.2}s of selected unverified ending; no repeat or speed change.",requested as f64/fps as f64,want as f64/fps as f64,plan.duration_frames as f64/fps as f64,rhythm.quality_trim_frames as f64/fps as f64)).await;
    }else if plan.duration_frames<requested{
        job_event(a,"Director","planning",&format!("Requested {:.2}s; verified original footage supplies {:.2}s. Keeping available frames without repetition or retiming.",requested as f64/fps as f64,plan.duration_frames as f64/fps as f64)).await;
    }else if plan.duration_frames>plan.source_frames.saturating_mul(3).saturating_div(4){
        job_event(a,"Director","planning","Honoring the selected duration; limited unused original footage may require fewer genuine cuts than the reference.").await;
    }
    if let Some(obs)=rhythm.detector.as_ref(){
        job_event(a,"Assets","editing",&format!("Local {} visual hypotheses: {} original source samples, {} with requested-class boxes. No identity or action claim.",obs.backend_label(),obs.sample_count,obs.frames.iter().filter(|f|!f.boxes.is_empty()).count())).await;
        if rhythm.detector_applied{let mode=if rhythm.detector_context_only{"Whole-scene bovine proxy selection"}else{"Crop-aware focal selection"};job_event(a,"Cut","planning",&format!("{mode}: bounded observed support {:.3} to {:.3}, {} genuine shots.",rhythm.detector_before,rhythm.detector_after,plan.shots.len())).await;}
        if let Some(dense)=rhythm.detector_dense.as_ref(){
            let note=if rhythm.quality_trim_frames>0{"Measured original candidate timestamps before selecting the shorter exact cores"}else{"Refined actual selected shot cores for local crop tracking"};
            job_event(a,"Motion","editing",&format!("{note}: {} actual source timestamps.",dense.sample_count)).await;
        }
        if rhythm.dense_opener_refined{job_event(a,"Cut","editing","Refined the opening interval using additional actual detected focal coverage; source duration and remaining sequence preserved.").await;}

    }
    if let Some(reason)=rhythm.detector_error{job_event(a,"Assets","editing",&format!("Optional local object detector unavailable ({reason}); retained conservative source analysis.")).await;}
    if let Some(reason)=rhythm.detector_dense_error{job_event(a,"Motion","editing",&format!("Dense crop refinement unavailable ({reason}); retained coarse focal observations.")).await;}
    if rhythm.subject_first_applied{
        job_event(a,"Cut","planning",&format!("Subject-first: selected {} sustained original shots after measured focal-cue improvement {:.3} to {:.3}; no claim of object recognition.",plan.shots.len(),rhythm.subject_before,rhythm.subject_after)).await;
    }
    if rhythm.hook_checked{
        let note=if rhythm.hook_improved{"Selected bounded chronological opener and adjoining shot with readable entry coverage"}else if rhythm.hook_new.is_some_and(|e|e.readable()){"Retained measured readable opening"}else{"No stronger verified first-second hook established; review opening"};
        let counts=rhythm.hook_new.map_or_else(||"no sufficient single-track entry samples".into(),|e|format!("{}/{} readable actual entry samples",e.readable,e.total));
        job_event(a,"Cut","planning",&format!("{note}; {counts}, {} extra original observations. Not action recognition.",rhythm.hook_retry_samples)).await;
    }
    if rhythm.dense_fallback_samples>0{
        let note=if rhythm.dense_fallback_used{"adopted a supported alternate cadence"}else{"no stronger exact-duration cadence established"};
        job_event(a,"Cut","planning",&format!("An additional bounded original-source scan measured {} focal-box observations after the initial plan failed; {note}.",rhythm.dense_fallback_samples)).await;
    }
    if rhythm.companion_pair_samples>0{
        job_event(a,"Assets","planning",&format!("{} original observations show plausible person/equipment proximity; optional positive ranking evidence, not action recognition.",rhythm.companion_pair_samples)).await;
    }
    if rhythm.source_cut_warning{
        job_event(a,"Cut","planning","Original visual discontinuity guard could not verify all selected cores; no claim of uninterrupted shot selection").await;
    }else if rhythm.source_cut_safe&&rhythm.source_cut_bands>0{
        job_event(a,"Cut","planning",&format!("Avoided {} measured abrupt source-change bands inside the selected hard-cut cores",rhythm.source_cut_bands)).await;
    }
    if rhythm.diversity_replaced>0{
        job_event(a,"Cut","planning",&format!("Replaced {} repeated crop layouts with detector-supported distinct nearby source windows, preserving duration and source gaps",rhythm.diversity_replaced)).await;
    }
    if rhythm.existing_cut_splits>0{
        job_event(a,"Cut","planning",&format!("Exposed {} corroborated existing original cut boundaries before the final duration decision; the split itself did not change source frames, and sampled framing was rechecked per core.",rhythm.existing_cut_splits)).await;
    }
    if rhythm.ending_trim_frames>0{
        job_event(a,"Cut","planning",&format!("Excluded {:.2}s of measured static end graphics from source eligibility before the final duration decision.",rhythm.ending_trim_frames as f64/fps as f64)).await;
    }
    if rhythm.opening_trim_frames>0{
        job_event(a,"Cut","planning",&format!("Omitted {:.2}s of a high-confidence static sparse raw opening card while retaining the selected duration.",rhythm.opening_trim_frames as f64/fps as f64)).await;
    }
    if let Some(c)=&rhythm.cadence_fidelity{
        job_event(a,"Cut","planning",&format!("Reference cadence preferred {} shots; canonical {}, selected {}. {}.",c.preferred_shots,c.canonical_shots,c.selected_shots,c.reason)).await;
    }
    if let Some(c)=&rhythm.fast_cadence_fidelity{
        job_event(a,"Cut","planning",&format!("Corroborated fast reference: preferred {} shots; standard {}, selected {}. {}.",c.preferred_shots,c.canonical_shots,c.selected_shots,c.reason)).await;
    }
    if rhythm.considered {job_event(a,"Sound","planning",&format!("Raw audio onset proximity: {} to {} of {} incoming cuts; {}. No reference sound copied.",rhythm.baseline_matches,rhythm.selected_matches,rhythm.cuts,if rhythm.applied{"bounded adjustment adopted"}else{"canonical cadence retained"})).await;}
    else if rhythm_strength>0.{job_event(a,"Sound","planning","Raw audio lacks sufficient regular transient evidence; retained canonical cadence").await;}
    for message in report.messages(){job_event(a,"Assets","editing",&message).await;}
    job_event(a,"Cut","editing",&format!("Selected {} real chronological raw shots, {} raw frames; no repeated footage",plan.shots.len(),plan.duration_frames)).await;
    if g.preserve_original_audio&&plan.has_audio&&raw.duration>120. {
        return Err("Raw original audio extraction supports recordings up to 120 seconds; choose shorter footage or explicitly mute raw audio".into());
    }
    // Same-lag local motion analysis is optional and only triggered by
    // reliable mobile reference evidence; it cannot change source selection.
    let want_motion=!reference_motion_disabled(&g.brief)&&profile.motion.as_ref().is_some_and(|m|m.mobile());
    let want_muted=!reference_muted_grade_disabled(&g.brief)&&profile.muted_look.as_ref().is_some_and(|m|m.strong());
    let want_natural=reference_safe_grade(&g.brief);
    let (raw_motion,grade_override)=if want_motion||want_muted||want_natural{
        job_event(a,"Motion","editing","Measuring bounded selected raw-shot windows locally").await;
        let samples=reference_style::raw_shot_evidence(&a.root,&raw,&plan,fps,&a.cancel).await?;
        let motions=if want_motion{reference_style::motion_from_raw_evidence(&samples,&a.cancel)?}else{vec![]};
        let muted=if want_muted{
            let copy=profile.clone();let cancel=a.cancel.clone();let colors=samples.color_samples.clone();
            tokio::task::spawn_blocking(move||reference_edit::calibrate_muted_grade(&copy,&colors,&cancel))
                .await.map_err(|_|"Muted color analysis worker failed")?
        }else{None};
        if a.cancel.load(Ordering::SeqCst){return Err("Edit cancelled; previous project preserved".into());}
        if let Some(result)=&muted{
            job_event(a,"Colour","editing",&format!("Consistently muted reference: selected raw cores support a bounded grade (raw saturation {:.3}; projected saturation {:.3} to {:.3}, added clipping {:.4}); warm-tone guard {}.",result.raw_saturation,result.old_saturation,result.projected_saturation,result.maximum_added_clipping,if result.warm_guard{"active"}else{"not triggered"})).await;
        }else if want_muted{job_event(a,"Colour","editing","Muted-look calibration lacked a safe comparable alternative; retained conservative grade").await;}
        let grades=if want_natural{
            let g=reference_edit::guarded_natural_grade(&profile,&samples.color_samples,reference_no_desaturation(&g.brief));
            Some(vec![g;plan.shots.len()])
        }else{muted.map(|m|m.grades)};
        (motions,grades)
    }else{(vec![],None)};
    let crop_samples=if g.reference_short_form&&g.reference_fill_crop{
        job_event(a,"Motion","editing","Measuring stable, distinctive raw color clusters for optional crop focus; not subject recognition").await;
        reference_style::raw_crop_samples(&a.root,&raw,&plan,fps,&a.cancel).await?
    }else{vec![]};
    let focus=crop_samples.iter().map(|d|d.as_deref().and_then(reframe::stable_focus)).collect::<Vec<_>>();
    // Measure encoded matte independently of source selection. A tracked crop
    // can use the new active picture only after same-track re-verification.
    let framing_optout=reference_motion_disabled(&g.brief)||reference_phrase(&g.brief,&["keep original framing","preserve original framing","keep black bars","preserve black bars","full source","no crop"]);
    let mattes=if g.reference_short_form&&g.reference_fill_crop&&!framing_optout{
        reference_style::raw_encoded_mattes(&a.root,&raw,&plan,fps,&a.cancel).await?
    }else{vec![]};
    // Validate native clip coverage and aggregate grade BEFORE deriving audio.
    compose_reference_with_analysis(&snapshot,&g,&raw,&reference,&plan,&profile,None,&raw_motion,grade_override.as_deref())?;
    let original=if g.preserve_original_audio&&plan.has_audio{
        job_event(a,"Sound","editing","Extracting only raw original audio locally, reference audio remains analysis-only").await;
        Some(footage_audio::extract(&a.root,&raw,&a.cancel).await?.ok_or("Raw original audio could not be recovered")?)
    }else{None};
    let accents=if g.reference_short_form&&shortform::sound_enabled(&g.brief)&&!a.cancel.load(Ordering::SeqCst){
        match shortform::create_audio(&a.root,plan.duration_frames as f64/fps as f64){
            Ok(asset)=>Some(asset),
            Err(e)=>{if let Some(asset)=original.as_ref(){footage_audio::cleanup(&a.root,asset);}return Err(e);}
        }
    }else{None};
    let result=async{
        let mut next=compose_reference_with_analysis(&snapshot,&g,&raw,&reference,&plan,&profile,original.as_ref(),&raw_motion,grade_override.as_deref())?;
        let mut framing=shortform::FramingReport::default();
        let mut ordered_plan=plan.clone();
        let mut smart_contained=0usize;
        let polish=if g.reference_short_form{
            if g.reference_fill_crop{
                let semantic_order_safe=match &report{semantic::Report::Inferred{relevant,..}=>*relevant==0,_=>true};
                let allow_montage=!g.reference_smart_fit&&rhythm.detector.is_none()&&!plan.has_audio&&semantic_order_safe&&shortform::montage_allowed(&g.brief);
                let diverse=allow_montage&&shortform::diverse_montage_allowed(&g.brief);
                let lower=g.brief.to_lowercase();
                let zoom_allowed=!["no zoom","keep framing","static framing","no crop zoom","no magnification"].iter().any(|x|lower.contains(x));
                (ordered_plan,framing)=shortform::apply_framing(&mut next,&plan,&focus,&crop_samples,allow_montage,diverse,zoom_allowed)?;
                if let Some(obs)=rhythm.detector.as_ref().filter(|_|!rhythm.detector_context_only){
                    let target_aspect=next.width as f64/next.height as f64;
                    let mut tracked=0;
                    let mut static_verified=0;
                    let mut verified_matte_count=0;
                    for c in next.clips.iter_mut().filter(|c|c.track=="Media"&&c.asset_id==raw.id&&c.effects.fit=="cover"&&c.effects.inset.is_none()){
                        let core=plan.shots.iter().position(|s|(s.source_in_frames as f64/fps as f64-c.source_in).abs()<1e-6&&(s.frames as f64/fps as f64-c.duration).abs()<1e-6);
                        let verified=core.and_then(|i|rhythm.verified_framing.get(i)).and_then(|v|v.as_ref());
                        if let Some(original)=verified{
                            // A visual hypothesis belongs to an exact aperture. Do
                            // not silently carry it over to the narrowed crop.
                            let safe_matte=core.filter(|&i|!(i+1==plan.shots.len()&&rhythm.payoff_visual_probes>0)
                                &&!(i>0&&i+1<plan.shots.len()&&rhythm.middle_visual_probes>0))
                                .and_then(|i|mattes.get(i)).and_then(|m|m.as_ref())
                                .and_then(|m|subject_track::reframe_verified_active(original,m,obs.aspect(),target_aspect,c.source_in,c.duration,fps));
                            let v=safe_matte.as_ref().unwrap_or(original);
                            if let Some(active)=v.active_picture.as_ref(){
                                c.effects.active_picture=Some(active.clone());verified_matte_count+=1;
                            }
                            c.effects.crop_zoom=None;c.effects.crop_focus_x=None;c.effects.crop_focus_y=None;c.keyframes.retain(|k|!k.property.is_crop());
                            match &v.crop{
                                subject_track::VerifiedCrop::Static{x,y}=>{c.effects.crop_focus_x=Some(*x);c.effects.crop_focus_y=Some(*y);static_verified+=1;}
                                subject_track::VerifiedCrop::Dynamic{points}=>{
                                    for &(frame,x,y) in points{
                                        c.keyframes.push(crate::keyframes::Keyframe::new(crate::keyframes::Property::CropFocusX,frame,x,crate::keyframes::LINEAR));
                                        c.keyframes.push(crate::keyframes::Keyframe::new(crate::keyframes::Property::CropFocusY,frame,y,crate::keyframes::LINEAR));
                                    }
                                    tracked+=1;
                                }
                            }
                            continue
                        }
                        if let Some(points)=rhythm.detector_dense.as_ref().and_then(|dense|subject_track::crop_path(dense,target_aspect,c.source_in,c.duration,fps)).or_else(||subject_track::crop_path(obs,target_aspect,c.source_in,c.duration,fps)){
                            // Dynamic crop is inside the unchanged aperture.
                            // Clear only automatic crop property keys; source
                            // PTS, layer transforms and prior authored keys remain.
                            c.effects.crop_zoom=None;
                            c.effects.crop_focus_x=None;c.effects.crop_focus_y=None;
                            c.keyframes.retain(|k|!k.property.is_crop());
                            for (frame,x,y) in points{
                                c.keyframes.push(crate::keyframes::Keyframe::new(crate::keyframes::Property::CropFocusX,frame,x,crate::keyframes::LINEAR));
                                c.keyframes.push(crate::keyframes::Keyframe::new(crate::keyframes::Property::CropFocusY,frame,y,crate::keyframes::LINEAR));
                            }
                            tracked+=1;
                        }
                    }
                    if rhythm.payoff_checked {
                        let note=if rhythm.payoff_improved&&rhythm.payoff_readable{"Selected stronger sampled closing-subject readability"}else if rhythm.payoff_improved&&rhythm.payoff_visual_supported{"Selected a dense-track closing crop corroborated by visual evidence; larger subject size not established"}else if rhythm.payoff_readable{"Closing focal-box readability or scale reveal retained"}else{"Closing focal-box readability not established; check visual payoff"};
                        job_event(a,"Cut","editing",&format!("{note}; no claim of completed action." )).await;
                        if let Some(margin)=rhythm.payoff_visual_margin{
                            let evidence=if rhythm.payoff_visual_supported{"requested visual activity corroborated"}else if rhythm.payoff_visual_competing{"competing visual hypotheses; ending remains questionable"}else{"inconclusive visual hypotheses"};
                            job_event(a,"Assets","editing",&format!("Closing local crop probe: {evidence}, median relative cosine margin {margin:.3}, {} total candidate observations. Not action recognition.",rhythm.payoff_visual_probes)).await;
                        }
                    }
                    if rhythm.middle_visual_probes>0{
                        job_event(a,"Assets","editing",&format!("Middle crop visual check: {} sampled candidate apertures; {} corroborated dense-track replacements. Not action recognition.",rhythm.middle_visual_probes,rhythm.middle_replaced)).await;
                    }
                    if !rhythm.verified_framing.is_empty(){
                        let verified=rhythm.verified_framing.iter().filter(|v|v.is_some()).count();
                        job_event(a,"Motion","editing",&format!("Dense focal-box verification: {}/{} cores with one sampled spatial track; {} static apertures, {} rejected-window replacements using {} extra observations. No action or identity claim; remaining cores are unverified.",verified,plan.shots.len(),static_verified,rhythm.dense_replaced,rhythm.dense_retry_samples)).await;
                    }
                    if verified_matte_count>0{
                        job_event(a,"Motion","editing",&format!("Removed measured encoded matte in {verified_matte_count} original cores after preserving the same sampled track and companion visibility. Between-sample coverage unverified.")).await;
                    }
                    if tracked>0{job_event(a,"Motion","editing",&format!("Added editable crop trajectories for {} shots with measured focal-box visibility evidence; no identity claim.",tracked)).await;}
                }
                let mut removed=0;
                if !g.reference_smart_fit&&!rhythm.detector_applied&&!mattes.is_empty(){
                    for c in next.clips.iter_mut().filter(|c|c.track=="Media"&&c.asset_id==raw.id&&c.effects.fit=="cover"&&c.effects.inset.is_none()&&c.effects.crop_focus_x.is_none()&&c.effects.crop_focus_y.is_none()&&c.effects.crop_zoom.is_none()&&!c.keyframes.iter().any(|k|k.property.is_crop())){
                        let matte=plan.shots.iter().position(|s|(s.source_in_frames as f64/fps as f64-c.source_in).abs()<1e-6&&(s.frames as f64/fps as f64-c.duration).abs()<1e-6)
                            .filter(|&i|rhythm.verified_framing.get(i).is_none_or(|v|v.is_none())).and_then(|i|mattes.get(i)).and_then(|v|v.clone());
                        if let Some(matte)=matte {
                            c.effects.active_picture=Some(matte);removed+=1;
                        }
                    }
                }
                if g.reference_smart_fit{
                    let preserve=reference_phrase(&g.brief,&["keep original framing","preserve original framing","keep black bars","preserve black bars","full source"])||(reference_phrase(&g.brief,&["no crop"])&&!reference_phrase(&g.brief,&["no crop zoom"]));
                    let companion=detection::companion_for_brief(&g.brief).is_some();
                    let mut person_panels=0usize;let mut quality_cores=0usize;
                    for c in next.clips.iter_mut().filter(|c|c.track=="Media"&&c.asset_id==raw.id){
                        let index=plan.shots.iter().position(|s|(s.source_in_frames as f64/fps as f64-c.source_in).abs()<1e-6&&(s.frames as f64/fps as f64-c.duration).abs()<1e-6);
                        let verified=index.and_then(|i|rhythm.verified_framing.get(i)).and_then(|v|v.as_ref());
                        if rhythm.quality_trim_frames>0{
                            let i=index.ok_or("Quality-first core changed before native framing")?;
                            let s=&plan.shots[i];
                            if preserve||companion||(next.width as f64/next.height as f64-9./16.).abs()>1e-8{return Err("Quality-first exact portrait framing no longer applicable".into());}
                            let mut candidate=c.clone();candidate.effects.fit="contain".into();candidate.effects.ambient=true;candidate.effects.active_picture=None;candidate.effects.foreground_panel=None;
                            candidate.effects.crop_focus_x=None;candidate.effects.crop_focus_y=None;candidate.effects.crop_zoom=None;candidate.keyframes.retain(|k|!k.property.is_crop());
                            let panel=rhythm.person_panels.get(i).and_then(|p|p.as_ref());
                            let applied=if let Some(p)=panel{scoped_fit::apply_verified_person_panel(&mut candidate,&raw.id,s.source_in_frames,s.frames,fps,p)}
                                else{scoped_fit::apply_verified_crop(&mut candidate,&raw.id,s.source_in_frames,s.frames,fps,false,false,verified)};
                            if !applied{return Err("Quality-first framing could not be committed on its exact core; old project retained".into());}
                            if panel.is_some(){person_panels+=1;}quality_cores+=1;*c=candidate;
                        }else if preserve||!smart_cover_verified(rhythm.detector_context_only,companion,verified){
                            c.effects.fit="contain".into();c.effects.ambient=true;c.effects.active_picture=None;
                            c.effects.crop_focus_x=None;c.effects.crop_focus_y=None;c.effects.crop_zoom=None;c.keyframes.retain(|k|!k.property.is_crop());
                            smart_contained+=1;
                        }
                    }
                    if rhythm.quality_trim_frames>0{
                        if quality_cores!=plan.shots.len(){return Err("Quality-first selected core count changed before commit".into());}
                        job_event(a,"Motion","editing",&format!("Quality-first exact framing applied to {quality_cores} selected cores, including {person_panels} verified dominant-person 4:5 foreground panel(s). Sampled visual geometry only.")).await;
                    }
                    framing.focused=next.clips.iter().filter(|c|c.track=="Media"&&(c.effects.crop_focus_x.is_some()||c.effects.crop_focus_y.is_some()||c.keyframes.iter().any(|k|k.property.is_crop()))).count();
                    framing.zoomed=next.clips.iter().filter(|c|c.track=="Media"&&c.effects.crop_zoom.is_some_and(|z|z>1.)).count();
                    job_event(a,"Motion","editing",&format!("Smart subject-safe framing retained the full original foreground with a soft backdrop on {smart_contained} shots. Other shots have sampled focal-box coverage only; no anatomy or identity claim.")).await;
                }
                if removed>0{
                    framing.focused=next.clips.iter().filter(|c|c.track=="Media"&&(c.effects.crop_focus_x.is_some()||c.effects.crop_focus_y.is_some())).count();
                    framing.zoomed=next.clips.iter().filter(|c|c.track=="Media"&&c.effects.crop_zoom.is_some_and(|z|z>1.)).count();
                    job_event(a,"Motion","editing",&format!("Removed measured encoded horizontal matte on {removed} original cores; centered active-picture framing, subject coverage unverified.")).await;
                }

            }
            let hook=shortform::hook_text(g.reference_hook.as_deref(),&g.brief);
            shortform::apply(&mut next,&ordered_plan,hook.as_deref(),accents.as_ref(),original.is_some())
        }else{shortform::PolishReport::default()};
        next.validate()?;
        let mut i=a.inner.lock().await;
        if a.cancel.load(Ordering::SeqCst)||i.p.revision!=snapshot.revision{
            return Err("Edit cancelled or timeline changed; previous project preserved".into());
        }
        let mut history=i.history.clone();history.push(i.p.clone());projects::bound(&mut history);
        save_current(&a.root,&i,&next,&history,&[])?;
        i.history=history;i.redo.clear();i.p=next;
        let clips=i.p.clips.clone();
        for c in &clips{
            let (worker,msg)=match c.track.as_str(){
                "Scenes"=>("Director","Placed native raw-source scene timed by aggregate reference style"),
                "Media"=>("Cut","Placed non-overlapping original raw footage interval with native grade"),
                "Voice"=>("Sound","Placed synchronized original raw-source audio"),
                "SFX"=>("Sound","Placed original locally synthesized cut accent"),
                _=>("Motion","Placed editable native effect"),
            };
            event(&mut i,worker,"committed",msg,Some(c));
        }
        event(&mut i,"Assets","done",if g.reference_short_form{"Reference measured locally; all picture footage comes from raw source"}else{"Reference measured locally; all timeline media comes from raw source"},None);
        event(&mut i,"Script","done","No reference captions or unsupported event descriptions copied",None);
        event(&mut i,"Captions","done","No invented or copied speech captions",None);
        if reference_grade_disabled(&g.brief){
            event(&mut i,"Colour","done","Original raw colors retained; grading disabled",None);
        }else{
            let effective=clips.iter().filter(|c|c.track=="Media").map(|c|[c.effects.brightness,c.effects.contrast,c.effects.saturation]).collect::<Vec<_>>();
            if !effective.is_empty(){
                let lo=|k:usize|effective.iter().map(|x|x[k]).fold(f64::INFINITY,f64::min);
                let hi=|k:usize|effective.iter().map(|x|x[k]).fold(f64::NEG_INFINITY,f64::max);
                let mode=if reference_safe_grade(&g.brief){"Source-preserving natural grade"}else{"Bounded relative look"};
                event(&mut i,"Colour","done",&format!("{mode}: actual brightness {:.3}–{:.3}, contrast {:.3}–{:.3}, saturation {:.3}–{:.3}; editable source fit",lo(0),hi(0),lo(1),hi(1),lo(2),hi(2)),None);
            }
        }
        if let Some(fraction)=reference_edit::mixed_gradual_fraction(&profile){
            if !reference_hard_cut_requested(&g.brief){
                let boundaries=plan.shots.len().saturating_sub(1);
                let target=(fraction*boundaries as f64).round()as usize;
                let actual=i.p.clips.iter().filter(|c|c.track=="Media"&&c.keyframes.iter().any(|k|k.property==keyframes::Property::Opacity)).count();
                event(&mut i,"Motion","done",&format!("Mixed reference evidence: native moving dissolves {actual}/{boundaries} (target {target}; limited by safe raw handles). Other boundaries stay hard cuts."),None);
            }
        }
        let animated=clips.iter().filter(|c|c.track=="Media"&&c.keyframes.iter().any(|k|k.property==keyframes::Property::Scale)).count();
        event(&mut i,"Motion","done",&format!("Native direct cuts and moving-frame handles follow broad style; {animated} raw shots received evidence-gated contained scale motion (no copied path)."),None);
        if g.reference_soft_backdrop {event(&mut i,"Colour","done","User-enabled soft raw-frame backdrop fills aspect-ratio bars where present; full foreground stays contained",None);}
        if g.reference_fill_crop{
            let note=if g.reference_smart_fit{format!("User-enabled fill framing; {} shots use shifted focus, {} use modest subject-cue magnification, {smart_contained} preserve the full foreground by smart fit. Framing remains editable.",framing.focused,framing.zoomed)}else{format!("User-enabled full-frame crop; {} shots use shifted focus, {} use modest subject-cue magnification. Crop remains editable.",framing.focused,framing.zoomed)};
            event(&mut i,"Motion","done",&note,None);
            if framing.diverse_order{event(&mut i,"Cut","done",&format!("Explicit montage: reduced visually near-repeated cut neighbors from {} to {} using actual sampled apertures; all selected intervals preserved.",framing.near_before,framing.near_after),None);}
            else if framing.reordered{event(&mut i,"Cut","done","Opened on an existing strong measured visual beat; other original montage intervals keep their relative order.",None);}
        }
        if polish.hook{event(&mut i,"Motion","done","Added one original editable hook from the creative brief; no reference text copied",None);}
        if polish.accents>0||polish.ambience{event(&mut i,"Sound","done",&format!("Added {} original non-musical local cut accents{}; no reference sound copied",polish.accents,if polish.ambience{" and a quiet synthetic air texture"}else{""}),None);}
        else{event(&mut i,"Sound","done",if original.is_some(){"Raw original audio follows selected source intervals"}else{"No reference sound or music copied; output silent"},None);}
        if g.reference_short_form&&target<=1.3&&plan.shots.len() as f64/(plan.duration_frames as f64/fps as f64)<0.55{
            event(&mut i,"QA","done","Fast reference pace could not be matched confidently; choose a shorter duration or more varied raw footage. No fake cuts were inserted.",None);
        }
        event(&mut i,"Cut","done",&format!("Actual edit: {} {} source shots, exact {} output frames",plan.shots.len(),if framing.reordered{"disjoint montage"}else{"chronological"},plan.duration_frames),None);
        event(&mut i,"QA","done","Validated reference-independent raw media, source bounds and timing; full decode follows export",None);
        event(&mut i,"Director","done","Reference-style edit ready; local measured approximation, not a cloned video",None);
        Ok(())
    }.await;
    if result.is_err(){if let Some(asset)=original.as_ref(){footage_audio::cleanup(&a.root,asset);}}
    if let Some(asset)=accents.as_ref(){
        if result.is_err(){shortform::cleanup(&a.root,asset);}
    }
    result
}

fn apply_highlight_portrait_crops(next:&mut Project,asset:&Asset,plan:&footage::FootagePlan,brief:&str,cores:&[Option<subject_track::VerifiedShot>],companion:bool)->Result<usize,String>{
    if (next.width,next.height)!=(1080,1920)||cores.len()!=plan.shots.len(){return Err("Portrait crop proof geometry or core count mismatch".into())}
    if !footage::portrait_subject_allowed(brief){return Ok(0)}
    let fps=next.fps;let f=fps as f64;
    let indices=next.clips.iter().enumerate().filter(|(_,c)|c.track=="Media").map(|(i,_)|i).collect::<Vec<_>>();
    if indices.len()!=plan.shots.len(){return Err("Portrait media and source core count mismatch".into())}
    let mut elapsed=0u32;let mut applied=0;
    for(k,(&idx,shot))in indices.iter().zip(&plan.shots).enumerate(){
        let start=elapsed as f64/f;elapsed=elapsed.checked_add(shot.frames).ok_or("Portrait frame overflow")?;
        let end=elapsed as f64/f;let c=&next.clips[idx];
        if footage::portrait_preserve_ending(brief)&&k+1==plan.shots.len(){continue}
        // No proof transfers onto incoming or outgoing dissolve handles.
        if (c.start-start).abs()>1e-6||(c.start+c.duration-end).abs()>1e-6||indices.get(k+1).is_some_and(|&j|next.clips[j].start<end-1e-6){continue}
        if scoped_fit::apply_verified_crop(&mut next.clips[idx],&asset.id,shot.source_in_frames,shot.frames,fps,false,companion,cores[k].as_ref()){applied+=1;}
    }
    next.validate()?;Ok(applied)
}

fn verify_foreground_ending(media:&[&Clip],asset:&Asset,plan:&footage::FootagePlan,fps:u32,exact:(u32,u32))->Result<(),String>{
 let err=||"Contained foreground ending layout could not be applied; previous edit kept".to_owned();
 let(a,n)=exact;let f=fps as f64;let end=plan.duration_frames as f64/f;
 if fps==0||media.len()!=plan.shots.len()||media.len()<3||plan.shots.last().is_none_or(|s|(s.source_in_frames,s.frames)!=exact)||a.checked_add(n).is_none_or(|v|v>plan.source_frames){return Err(err())}
 let c=media.last().ok_or_else(err)?;let e=&c.effects;
 if c.asset_id!=asset.id||(c.source_in-a as f64/f).abs()>1e-6||(c.duration-n as f64/f).abs()>1e-6||(c.start+c.duration-end).abs()>1e-6
  ||media[media.len()-2].start+media[media.len()-2].duration>c.start+1e-6||c.motion!="none"||!c.keyframes.is_empty()||c.x!=0.||c.y!=0.||c.scale!=1.||c.rotation!=0.||c.opacity!=1.
  ||e.fit!="contain"||e.inset.is_some()||e.crop_zoom.is_some()||e.crop_focus_x.is_some()||e.crop_focus_y.is_some()||e.active_picture.is_some()||e.foreground_panel.is_some()||e.context_detail.is_some(){return Err(err())}
 Ok(())
}

async fn run_highlight_workers(a: &App, g: Generate, asset: Asset) -> Result<(), String> {
    let snapshot = a.inner.lock().await.p.clone();
    let fps = snapshot.fps;
    let maximum = (g.duration * fps as f64).round() as u32;
    let source_frames = (asset.duration * fps as f64).floor() as u32;
    let brief = g.brief.to_lowercase();
    let wants_full_source = ["uncut", "full length", "full-length", "no cuts", "entire video"]
        .iter().any(|phrase| brief.contains(phrase));
    // Duration is a ceiling for footage edits. Even if the general creation
    // preset exceeds this source, a request to edit it should select material.
    let requested = if !g.highlights_portrait&&source_frames >= fps * 7 && !wants_full_source {
        maximum.min(source_frames.saturating_mul(3).saturating_div(4).max(fps * 5))
    } else {
        maximum
    };
    job_event(a, "Assets", "editing", "Inspecting local video metadata and bounded frame samples").await;
    let (mut plan,report,portrait)=if g.highlights_portrait{
        // Pacing redistribution cannot disturb explicitly selected external
        // sound, captions or music. Original silent source is checked again.
        let allow_closing_pace=match g.audio_roles.as_ref(){Some(roles)=>audio::assignments(&snapshot.assets,Some(roles))?.into_iter().all(|(asset,_)|asset.url.ends_with("-original.wav")),None=>true};
        let(p,r,proof)=footage::analyze_highlights_portrait(&a.root,&asset,fps,requested,&g.brief,allow_closing_pace,&a.cancel).await?;(p,r,Some(proof))
    }else{
        let(p,r)=footage::analyze_with_brief(&a.root,&asset,fps,requested,&g.brief,&a.cancel).await?;(p,r,None)
    };
    for message in report.messages() { job_event(a, "Assets", "editing", &message).await; }
    if let Some(p)=portrait.as_ref(){
        if let Some(reason)=p.coarse_note{job_event(a,"Assets","editing",&format!("Optional coarse portrait detector unavailable ({reason}); retained conservative source analysis.")).await;}
        if let Some(note)=p.optional_note{job_event(a,"Assets","editing",&format!("Optional portrait same-core detector: {} actual timestamps; {} verified original crop(s). {}.",p.optional_samples,p.optional_slots.len(),note)).await;}
        if p.reveal_samples>0{job_event(a,"Cut","planning",&format!("Original-suffix reveal: {} fresh detector timestamps; applied {}. Exact original timing and final context retained.",p.reveal_samples,p.reveal.is_some())).await;}
        if p.closing_ending_samples>0{job_event(a,"Cut","planning",&format!("Closing pace: {} final-context samples, {} unused original proposals, {} fresh candidate timestamps; adopted {}. {} original output frames reallocated; final source endpoint retained.",p.closing_ending_samples,p.closing_pace_proposals,p.closing_pace_samples,p.closing_pace.is_some(),p.closing_pace.map(|(_,n)|n).unwrap_or(0))).await;}
        if p.foreground_samples>0{job_event(a,"Cut","planning",&format!("Contained foreground payoff: {} actual original timestamps; alternate proposed {}; {} independent spatial anchors; {} exact original analysis tiles; adopted {}. Exact shot duration and full-source framing retained; no recognized event or paired track claim.",p.foreground_samples,p.foreground_proposed,p.foreground_anchors,p.foreground_roi_samples,p.foreground_adopted.is_some())).await;}
        if p.cut_scan_reused{job_event(a,"Assets","editing","Reused the same-job verified original source-change bands; exact-core focal and text checks remain independent.").await;}
        job_event(a,"Assets","editing",&format!("Portrait verification: {} actual sampled timestamps, {} with requested-class boxes; {}. No reference or action recognition.",p.samples,p.box_samples,p.note)).await;
        job_event(a,"Cut","planning",&format!("Portrait middle retry: {} original-window proposals, {} actual additional detector timestamps, {} independently verified exact replacement cores; first/last and durations retained.",p.retry_candidates,p.retry_samples,p.retry_slots.len())).await;
    }
    if wants_full_source&&!g.highlights_portrait {
        plan.shots = vec![footage::Shot {source_in_frames: 0, frames: plan.duration_frames, score: 0.}];
    }
    if plan.has_audio && asset.duration > 120. {
        return Err("Original audio extraction supports source videos up to 120 seconds. Select a shorter video; the previous edit is unchanged".into());
    }
    let composition = if plan.landscape&&!g.highlights_portrait { "landscape" } else { "portrait" };
    job_event(a, "Director", "editing", &format!("Source aspect {:.3}:1; using {composition} composition", plan.display_aspect)).await;
    job_event(a, "Assets", "done", &format!("Inspected {} frame samples; media stayed local", plan.sample_count)).await;
    job_event(a, "Cut", "editing", &format!("Building {} chronological source cuts", plan.shots.len())).await;
    // Validate editable video and typography before extracting or committing audio.
    let mut preflight=compose_highlight(&snapshot,&g,&asset,&plan,None)?;
    if let Some(p)=portrait.as_ref(){
        apply_highlight_portrait_crops(&mut preflight,&asset,&plan,&g.brief,&p.cores,p.companion)?;
        let media=preflight.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
        if p.retry_slots.iter().chain(&p.optional_slots).any(|&k|media.get(k).is_none_or(|c|c.effects.fit!="cover")){return Err("Verified portrait replacement could not be applied; previous edit kept".into())}
        if let Some((k,_))=p.reveal{if media.get(k).is_none_or(|c|c.effects.fit!="contain")||media.get(k+1).is_none_or(|c|c.effects.fit!="cover"){return Err("Verified portrait reveal layout could not be applied; previous edit kept".into())}}
        if let Some((k,_))=p.closing_pace{if media.get(k).is_none_or(|c|c.effects.fit!="cover")||media.last().is_none_or(|c|c.effects.fit!="contain"||c.duration<1.2-1e-6){return Err("Verified closing pace layout could not be applied; previous edit kept".into())}}
        if let Some(exact)=p.foreground_adopted{verify_foreground_ending(&media,&asset,&plan,fps,exact)?;}
        p.verify_identity(&a.root,&asset)?;
    }
    let original = if plan.has_audio {
        job_event(a, "Sound", "editing", "Extracting the original video sound locally").await;
        Some(footage_audio::extract(&a.root, &asset, &a.cancel).await?
            .ok_or("The original audio stream could not be recovered")?)
    } else {
        None
    };
    let result = async {
        let mut next=compose_highlight(&snapshot,&g,&asset,&plan,original.as_ref())?;
        let applied=if let Some(p)=portrait.as_ref(){
            p.verify_identity(&a.root,&asset)?;
            let count=apply_highlight_portrait_crops(&mut next,&asset,&plan,&g.brief,&p.cores,p.companion)?;
            let media=next.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
            if p.retry_slots.iter().chain(&p.optional_slots).any(|&k|media.get(k).is_none_or(|c|c.effects.fit!="cover")){return Err("Verified portrait replacement could not be applied; previous edit kept".into())}
        if let Some((k,_))=p.reveal{if media.get(k).is_none_or(|c|c.effects.fit!="contain")||media.get(k+1).is_none_or(|c|c.effects.fit!="cover"){return Err("Verified portrait reveal layout could not be applied; previous edit kept".into())}}
        if let Some((k,_))=p.closing_pace{if media.get(k).is_none_or(|c|c.effects.fit!="cover")||media.last().is_none_or(|c|c.effects.fit!="contain"||c.duration<1.2-1e-6){return Err("Verified closing pace layout could not be applied; previous edit kept".into())}}
        if let Some(exact)=p.foreground_adopted{verify_foreground_ending(&media,&asset,&plan,fps,exact)?;}
            count
        }else{0};
        job_event(a, "QA", "validating", "Checking source bounds, frame coverage, dissolves and audio timing").await;
        let mut i = a.inner.lock().await;
        if a.cancel.load(Ordering::SeqCst) {
            return Err("Editing cancelled; the previous timeline is unchanged".into());
        }
        if i.p.revision != snapshot.revision {
            return Err("Timeline changed during analysis; generate the footage edit again".into());
        }
        if let Some(p)=portrait.as_ref(){p.verify_identity(&a.root,&asset)?;}
        let mut history = i.history.clone();
        history.push(i.p.clone());
        projects::bound(&mut history);
        save_current(&a.root, &i, &next, &history, &[])?;
        i.history = history;
        i.redo.clear();
        i.p = next;
        let committed = i.p.clips.clone();
        for clip in &committed {
            let (worker, msg) = match clip.track.as_str() {
                "Scenes" => ("Director", "Placed a footage-only scene"),
                "Media" => ("Cut", "Placed chronological, frame-aligned original footage"),
                "Graphics" if is_celebration_style(&clip.style) => ("Motion", "Placed an editable birthday celebration effect"),
                "Graphics" => ("Motion", "Placed an editable brief-based title"),
                _ => ("Sound", "Placed editable audio"),
            };
            event(&mut i, worker, "committed", msg, Some(clip));
        }
        if g.highlights_portrait{
            if let Some(p)=portrait.as_ref(){
                let media=committed.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
                let mut elapsed=0u32;
                if (i.p.width,i.p.height)==(1080,1920)&&media.len()==plan.shots.len()&&p.cores.len()==plan.shots.len()&&fps>0{
                    for(k,(c,shot))in media.iter().zip(&plan.shots).enumerate(){
                        let start=elapsed as f64/fps as f64;elapsed=elapsed.saturating_add(shot.frames);let end=elapsed as f64/fps as f64;
                        let exact=portrait_readability::exact_core(c,&asset.id,shot,fps)&&(c.start-start).abs()<=1e-6&&(c.start+c.duration-end).abs()<=1e-6
                            &&k.checked_sub(1).is_none_or(|j|media[j].start+media[j].duration<=start+1e-6)&&media.get(k+1).is_none_or(|n|n.start>=end-1e-6);
                        let description=if exact&&c.effects.fit=="contain"{
                            p.contain_readability.iter().find(|m|m.matches_contain(c,&asset.id,shot,fps,plan.display_aspect)).map_or_else(||"unknown: no exact dense source measurement".into(),|m|{
                                match m.median_positive_height{Some(h)=>format!("{} class: median positive box height {:.1}% of portrait frame; {}/{} sampled timestamps with positive boxes",m.class.label(),h*100.,m.positive,m.sampled),None=>format!("{} class: median unknown; insufficient dense positive coverage ({}/{} sampled timestamps with positive boxes)",m.class.label(),m.positive,m.sampled)}
                            })
                        }else if exact&&c.effects.fit=="cover"{
                            p.cores[k].as_ref().and_then(|v|portrait_readability::committed_cover_height(c,&asset.id,shot,fps,plan.display_aspect,p.companion,v)).map_or_else(||"unknown: no exact applied crop proof".into(),|(n,h)|format!("verified crop: median sampled subject-box height {:.1}% of portrait frame across {n} verified samples",h*100.))
                        }else{"unknown: non-exact core or overlapping layout".into()};
                        event(&mut i,"QA","done",&format!("Post-fit geometry core {} ({}): {description}. Sampled geometry only; no identity, paired equipment, or action claim.",k+1,c.effects.fit),None);
                    }
                }
            }
            event(&mut i,"Colour","done",&format!("Original color retained; {} exact core(s) with sampled crop clearance, {} full-context core(s)",applied,plan.shots.len()-applied),None);
        }else{event(&mut i, "Colour", "done", "Kept the full source in view with a subtle grade", None);}
        let themed=committed.iter().filter(|c|is_celebration_style(&c.style)).count();
        if themed>0 {
            event(&mut i,"Motion","done",&format!("Added {themed} brief-directed, editable celebration graphics and animated greetings"),None);
        }else if !g.highlights_portrait||committed.iter().any(|c|c.track=="Graphics"){
            event(&mut i, "Motion", "done", "Native title timing added", None);
        }else{event(&mut i,"Motion","done","No generic title over the picture",None);}
        let dissolves=if g.highlights_portrait&&reference_hard_cut_requested(&g.brief){0}else{highlight_dissolve_handles(&plan,&g.brief,fps).into_iter().filter(|h|*h>0).count()};
        event(&mut i, "Cut", "done", "Chronological cuts cover requested timeline", None);
        if dissolves>0 {
            event(&mut i,"Motion","done",&format!("Added {dissolves} editable moving-footage cross-dissolves using unused source handles"),None);
        } else {
            event(&mut i,"Motion","done","Kept direct cuts; no eligible or requested dissolve handles",None);
        }
        event(&mut i, "Captions", "done", "No inferred speech captions or unsupported event descriptions", None);
        let note = if original.is_some() && dissolves>0 { "Original audio follows each source cut, with matched linear crossfades" }
            else if original.is_some() { "Original audio follows the source cuts" } else { "Source has no original audio stream" };
        event(&mut i, "Sound", "done", note, None);
        event(&mut i, "Director", "done", "Local footage edit saved as one undoable action", None);
        event(&mut i, "QA", "done", &format!("Validated {} frames of original footage", plan.duration_frames), None);
        Ok(())
    }.await;
    if result.is_err() {
        if let Some(asset) = original.as_ref() {
            footage_audio::cleanup(&a.root, asset);
        }
    }
    result
}

#[cfg(test)]
mod footage_workflow_tests {
    use super::*;

    fn request(brief: &str) -> Generate {
        serde_json::from_value(json!({"brief":brief, "provider":"local", "duration":15})).unwrap()
    }
    fn asset(id: &str, kind: &str) -> Asset {
        Asset { id:id.into(), name:format!("{kind} fixture"), kind:kind.into(),
            url:format!("/media/{id}.mp4"), duration:12., source:None, voiceover:None, efhub_capture:None }
    }

    #[test]
    fn portrait_reveal_layout_preserves_every_source_frame_and_final_context(){
     let mut g=request("subject first climber hard cuts keep the final context");g.highlights_portrait=true;g.local_design=typography::LocalDesign::Highlights;
     let raw=asset(&"a".repeat(32),"video");let mut snapshot=Project::default();snapshot.assets.push(raw.clone());
     let ss=|start,frames|footage::Shot{source_in_frames:start,frames,score:0.7};let base=footage::FootagePlan{shots:vec![ss(0,60),ss(120,78),ss(240,60)],source_frames:360,sample_count:24,has_audio:false,duration_frames:198,landscape:true,display_aspect:16./9.};let mut split=base.clone();split.shots=vec![ss(0,60),ss(120,18),ss(138,60),ss(240,60)];
     let before=compose_highlight(&snapshot,&g,&raw,&base,None).unwrap();let mut p=compose_highlight(&snapshot,&g,&raw,&split,None).unwrap();
     let samples=[4.6,5.,5.4,5.8,6.2].map(|time|subject_track::FocalSample{time,rect:detection::Box2{l:0.44,t:0.2,r:0.56,b:0.42},confidence:0.8,score:0.8,companion:None}).to_vec();let v=subject_track::VerifiedShot{crop:subject_track::VerifiedCrop::Static{x:0.5,y:0.5},total:5,tracked:5,visible:5,minimum:1.,mean_score:0.8,companion_visible:0,median_height:0.22,opening_height:0.22,closing_height:0.22,probe_times:[5.,5.4,5.8],samples,active_picture:None};
     assert_eq!(apply_highlight_portrait_crops(&mut p,&raw,&split,&g.brief,&[None,None,Some(v),None],false).unwrap(),1);
     let seq=|p:&Project|(0..198u32).map(|f|{let c=p.clips.iter().filter(|c|c.track=="Media").find(|c|{let start=(c.start*30.).round()as u32;let n=(c.duration*30.).round()as u32;f>=start&&f<start+n}).unwrap();(c.source_in*30.).round()as u32+f-(c.start*30.).round()as u32}).collect::<Vec<_>>();assert_eq!(seq(&before),seq(&p));let media=p.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();assert_eq!(media.iter().map(|c|c.effects.fit.as_str()).collect::<Vec<_>>(),vec!["contain","contain","cover","contain"]);assert_eq!(media[3].source_in,8.);assert_eq!(media[3].duration,2.);
    }
    #[test]
    fn portrait_closing_pace_compose_preserves_original_proofs_and_final_endpoint(){
        let mut g=request("subject first climber hard cuts keep the final context");g.highlights_portrait=true;g.local_design=typography::LocalDesign::Highlights;
        let mut raw=asset(&"a".repeat(32),"video");raw.duration=20.;let mut snapshot=Project::default();snapshot.assets.push(raw.clone());
        let s=|start,frames|footage::Shot{source_in_frames:start,frames,score:0.7};
        let base=footage::FootagePlan{shots:vec![s(0,60),s(150,60),s(300,60),s(450,84)],source_frames:600,sample_count:24,has_audio:false,duration_frames:264,landscape:true,display_aspect:16./9.};
        let mut plan=base.clone();plan.shots=vec![s(0,60),s(75,42),s(150,60),s(300,60),s(492,42)];
        let mut p=compose_highlight(&snapshot,&g,&raw,&plan,None).unwrap();
        let make=|lo:f64,n:f64|{let samples=[0.05,0.3,0.55,0.8].map(|f|subject_track::FocalSample{time:lo+n*f,rect:detection::Box2{l:0.44,t:0.2,r:0.56,b:0.42},confidence:0.8,score:0.8,companion:None}).to_vec();subject_track::VerifiedShot{crop:subject_track::VerifiedCrop::Static{x:0.5,y:0.5},total:4,tracked:4,visible:4,minimum:1.,mean_score:0.8,companion_visible:0,median_height:0.22,opening_height:0.22,closing_height:0.22,probe_times:[lo+n*0.2,lo+n*0.5,lo+n*0.8],samples,active_picture:None}};
        let proof=vec![Some(make(0.,2.)),Some(make(2.5,1.4)),Some(make(5.,2.)),Some(make(10.,2.)),None];
        assert_eq!(apply_highlight_portrait_crops(&mut p,&raw,&plan,&g.brief,&proof,false).unwrap(),4);
        let m=p.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
        assert_eq!(m.iter().map(|c|(c.source_in,c.duration)).collect::<Vec<_>>(),vec![(0.,2.),(2.5,1.4),(5.,2.),(10.,2.),(16.4,1.4)]);
        assert_eq!(m.last().unwrap().effects.fit,"contain");assert!((m.last().unwrap().source_in+m.last().unwrap().duration-17.8).abs()<1e-6);
        let expected=plan.shots.iter().flat_map(|s|s.source_in_frames..s.source_in_frames+s.frames).collect::<Vec<_>>();
        let actual=m.iter().flat_map(|c|{let a=(c.source_in*30.).round()as u32;let b=(c.duration*30.).round()as u32;a..a+b}).collect::<Vec<_>>();
        assert_eq!(actual,expected);assert_eq!(actual.len(),264);assert!(actual.windows(2).all(|w|w[0]<w[1]));p.validate().unwrap();
    }
    #[test]
    fn portrait_highlights_is_explicit_and_preserves_legacy(){
        let mut g=request("subject first climber hard cuts");
        assert!(!g.highlights_portrait);assert!(highlights_portrait_scope(&g).is_ok());
        g.highlights_portrait=true;assert!(highlights_portrait_scope(&g).is_err());
        g.local_design=typography::LocalDesign::Highlights;assert!(highlights_portrait_scope(&g).is_ok());
        g.provider="freellm".into();assert!(highlights_portrait_scope(&g).is_err());
        g.provider="local".into();g.visual_asset_ids=Some(vec![]);assert!(highlights_portrait_scope(&g).is_err());g.visual_asset_ids=None;
        let raw=asset(&"a".repeat(32),"video");let mut snapshot=Project::default();snapshot.assets.push(raw.clone());
        let plan=footage::FootagePlan{shots:vec![footage::Shot{source_in_frames:0,frames:60,score:0.8},footage::Shot{source_in_frames:90,frames:90,score:0.8}],source_frames:360,sample_count:24,has_audio:false,duration_frames:150,landscape:true,display_aspect:16./9.};
        let portrait=compose_highlight(&snapshot,&g,&raw,&plan,None).unwrap();assert_eq!((portrait.width,portrait.height),(1080,1920));assert_eq!(portrait.duration,5.);
        assert!(!portrait.clips.iter().any(|c|c.track=="Graphics"));
        assert!(portrait.clips.iter().filter(|c|c.track=="Media").all(|c|c.asset_id==raw.id&&c.effects.fit=="contain"&&c.effects.ambient&&c.effects.contrast==1.&&c.effects.saturation==1.));
        g.highlights_portrait=false;let old=compose_highlight(&snapshot,&g,&raw,&plan,None).unwrap();assert_eq!((old.width,old.height),(1920,1080));assert!(old.clips.iter().any(|c|c.track=="Graphics"&&c.text=="Highlights"));
    }
    #[test]
    fn portrait_highlights_crops_only_exact_dissolve_free_proof(){
        let mut g=request("subject first climber hard cuts");g.highlights_portrait=true;g.local_design=typography::LocalDesign::Highlights;
        let raw=asset(&"a".repeat(32),"video");let mut snapshot=Project::default();snapshot.assets.push(raw.clone());
        let plan=footage::FootagePlan{shots:vec![footage::Shot{source_in_frames:0,frames:60,score:0.8},footage::Shot{source_in_frames:90,frames:90,score:0.8}],source_frames:360,sample_count:24,has_audio:false,duration_frames:150,landscape:true,display_aspect:16./9.};
        let samples=[0.1,0.5,1.0,1.7].map(|time|subject_track::FocalSample{time,rect:detection::Box2{l:0.4,t:0.2,r:0.6,b:0.8},confidence:0.8,score:0.8,companion:None}).to_vec();
        let proof=subject_track::VerifiedShot{crop:subject_track::VerifiedCrop::Static{x:0.5,y:0.5},total:4,tracked:4,visible:4,minimum:0.95,mean_score:0.8,companion_visible:0,median_height:0.6,opening_height:0.6,closing_height:0.6,probe_times:[0.1,1.,1.7],samples,active_picture:None};let proofs=[Some(proof.clone()),None];
        let mut p=compose_highlight(&snapshot,&g,&raw,&plan,None).unwrap();let before=p.clone();
        assert_eq!(apply_highlight_portrait_crops(&mut p,&raw,&plan,&g.brief,&proofs,false).unwrap(),1);
        let media=p.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
        assert_eq!(media[0].effects.fit,"cover");assert_eq!(media[1].effects.fit,"contain");assert_eq!(media[0].source_in,0.);assert_eq!(media[0].duration,2.);assert_eq!(media[1].source_in,3.);assert_eq!(media[1].duration,3.);
        for brief in ["subject first climber no crop","subject first climber no cuts"]{let mut p=before.clone();assert_eq!(apply_highlight_portrait_crops(&mut p,&raw,&plan,brief,&proofs,false).unwrap(),0);assert_eq!(p.clips,before.clips);}
        let mut p=before.clone();assert_eq!(apply_highlight_portrait_crops(&mut p,&raw,&plan,&g.brief,&proofs,true).unwrap(),0);
        let mut stale=proof.clone();stale.samples[0].time=3.1;assert_eq!(apply_highlight_portrait_crops(&mut p,&raw,&plan,&g.brief,&[Some(stale),None],false).unwrap(),0);
        let mut last=proof.clone();for sample in &mut last.samples{sample.time+=3.;}for time in &mut last.probe_times{*time+=3.;}
        let both=[Some(proof),Some(last)];let mut p=before.clone();
        assert_eq!(apply_highlight_portrait_crops(&mut p,&raw,&plan,"subject first climber keep the final context",&both,false).unwrap(),1);
        assert_eq!(p.clips.iter().filter(|c|c.track=="Media").last().unwrap().effects.fit,"contain");
        g.brief="subject first climber smooth".into();let mut p=compose_highlight(&snapshot,&g,&raw,&plan,None).unwrap();
        assert_eq!(apply_highlight_portrait_crops(&mut p,&raw,&plan,&g.brief,&proofs,false).unwrap(),0);
    }
    #[test]
    fn smart_fit_rejects_uncertain_or_context_only_aperture(){
        let mut v=subject_track::VerifiedShot{crop:subject_track::VerifiedCrop::Static{x:0.5,y:0.5},total:5,tracked:5,visible:5,minimum:0.95,mean_score:0.8,companion_visible:0,median_height:0.3,opening_height:0.3,closing_height:0.3,probe_times:[0.2,0.5,0.8],samples:vec![],active_picture:None};
        assert!(smart_cover_verified(false,false,Some(&v)));assert!(!smart_cover_verified(true,false,Some(&v)));assert!(!smart_cover_verified(false,false,None));
        assert!(!smart_cover_verified(false,true,Some(&v)));v.companion_visible=5;assert!(smart_cover_verified(false,true,Some(&v)));
        v.tracked=4;assert!(!smart_cover_verified(false,false,Some(&v)));v.tracked=5;v.minimum=0.89;assert!(!smart_cover_verified(false,false,Some(&v)));
        assert!(!request("legacy").reference_smart_fit);
    }
    #[test]
    fn reference_duration_honors_preset_when_source_is_long_enough(){
        assert_eq!(reference_duration_target(900,1106),900);
        assert_eq!(reference_duration_target(900,900),900);
        assert_eq!(reference_duration_target(900,829),829);
        assert_eq!(reference_duration_target(450,1106),450);
        assert_eq!(reference_duration_target(1800,1106),1106);
        assert_eq!(reference_duration_target(450,0),0);
    }
    #[test]
    fn timelapse_labels_stay_literal_and_reject_ambiguous_source_names(){
        assert_eq!(timelapse_source_label("Timelapse of lettuce emerging"),Some("Lettuce emerging".into()));
        assert_eq!(timelapse_source_label("Time-lapse of a flower blooming.webm"),Some("Flower blooming".into()));
        assert_eq!(timelapse_source_label("Timelapse of Drosera tokaiensis"),Some("Drosera tokaiensis".into()));
        assert_eq!(timelapse_source_label("Oyster Mushroom Timelapse.webm"),Some("Oyster Mushroom".into()));
        assert_eq!(timelapse_source_label("Lentil microgreens growth time lapse.webm"),Some("Lentil microgreens growth".into()));
        assert!(timelapse_source_label("IMG_0123.webm").is_none());
        assert!(timelapse_source_label("Timelapse of \nunknown").is_none());
        assert!(timelapse_source_label("Timelapse of  ").is_none());
    }
    #[test]
    fn reference_edit_contains_only_raw_media_and_aggregate_style(){
        use crate::{footage::{FootagePlan,Shot},reference_style::{ReferenceStyle,Cadence,Look}};
        let reference=asset(&"a".repeat(32),"video");let raw=asset(&"b".repeat(32),"video");
        let original=asset(&"c".repeat(32),"audio");
        let mut snapshot=Project::default();snapshot.assets.extend([reference.clone(),raw.clone()]);
        let profile=ReferenceStyle{
            duration_seconds:8.,display_aspect:9./16.,landscape:false,sampling_fps:8.,sample_count:64,
            cadence:Cadence{cut_candidates:7,median_shot_seconds:1.,p25_shot_seconds:1.,p75_shot_seconds:1.,
                shots_per_minute:60.,duration_fractions:[0.,1.,0.,0.],confidence:0.8},
            transitions:None,
            look:Look{brightness:0.6,contrast:0.25,saturation:0.6,global_motion:0.09,motion_samples:45},
            muted_look:None,motion:None,raw_look:Some(Look{brightness:0.4,contrast:0.2,saturation:0.3,global_motion:0.02,motion_samples:7}),
            raw_look_sample_count:8,raw_look_sampled_seconds:Some(8.),audio:None,rhythm:None,
        };
        profile.validate_profile().unwrap();
        let mut g=request("Reference Edit");g.duration=5.;g.local_design=typography::LocalDesign::ReferenceEdit;
        let plan=FootagePlan{shots:vec![Shot{source_in_frames:0,frames:75,score:0.8},Shot{source_in_frames:120,frames:75,score:0.9}],
            source_frames:360,sample_count:30,has_audio:true,duration_frames:150,landscape:true,display_aspect:16./9.};
        let edited=compose_reference(&snapshot,&g,&raw,&reference,&plan,&profile,Some(&original)).unwrap();
        assert_eq!((edited.width,edited.height),(1080,1920));
        assert_eq!(edited.duration,5.);assert!(edited.clips.iter().all(|c|c.asset_id!=reference.id));
        assert!(!edited.clips.iter().any(|c|c.track=="Graphics"));
        let media=edited.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
        assert_eq!(media.len(),2);assert!(media.iter().all(|c|c.asset_id==raw.id&&c.effects.fit=="contain"&&c.effects.brightness>1.&&c.effects.saturation>1.));
        assert!(media.iter().all(|c|c.keyframes.iter().all(|k|k.property!=keyframes::Property::Scale)));
        assert!(media.iter().all(|c|!c.effects.ambient));
        g.reference_soft_backdrop=true;
        let with_backdrop=compose_reference(&snapshot,&g,&raw,&reference,&plan,&profile,Some(&original)).unwrap();
        assert!(with_backdrop.clips.iter().filter(|c|c.track=="Media").all(|c|c.effects.ambient&&c.effects.fit=="contain"&&c.asset_id==raw.id));
        assert!(with_backdrop.clips.iter().filter(|c|c.track!="Media").all(|c|!c.effects.ambient));
        let mut off=edited.clips.clone();let mut on=with_backdrop.clips.clone();
        for c in &mut off {c.id.clear();}
        for c in &mut on {c.id.clear();c.effects.ambient=false;}
        assert_eq!(off,on,"Backdrop cannot alter raw intervals, audio, motion or text");
        g.reference_soft_backdrop=false;
        let voice=edited.clips.iter().filter(|c|c.track=="Voice").collect::<Vec<_>>();
        assert_eq!(voice.len(),2);assert!(voice.iter().all(|c|c.asset_id==original.id));
        let saved:Project=serde_json::from_str(&serde_json::to_string(&edited).unwrap()).unwrap();saved.validate().unwrap();
        assert!(saved.reference_edit.is_some());
        let normal=saved.apply(Command::Reset{title:"Next".into(),duration:5.,brief:"".into()}).unwrap();
        assert!(normal.reference_edit.is_none());
        let muted=compose_reference(&snapshot,&g,&raw,&reference,&plan,&profile,None).unwrap();
        assert!(!muted.clips.iter().any(|c|c.track=="Voice"));
        // Repeated gradual evidence overrides a fast cadence's usual hard
        // cuts, but the generated dissolve uses only raw source handles.
        let mut gradual=profile.clone();
        gradual.transitions=Some(crate::reference_style::TransitionCharacter{abrupt_candidates:0,fade_dip_candidates:0,dissolve_candidates:2,fractions:[0.,0.,1.],confidence:0.46});
        gradual.validate_profile().unwrap();
        assert_eq!(crate::reference_edit::transition_brief(&gradual),"dynamic");
        let smoothed=compose_reference(&snapshot,&g,&raw,&reference,&plan,&gradual,Some(&original)).unwrap();
        let mut media=smoothed.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
        media.sort_by(|a,b|a.start.total_cmp(&b.start));
        assert_eq!(media.len(),2);assert!(media[1].start<media[0].start+media[0].duration);
        assert!(media.iter().all(|c|c.asset_id==raw.id));
        let mut abrupt=gradual.clone();abrupt.transitions=Some(crate::reference_style::TransitionCharacter{abrupt_candidates:2,fade_dip_candidates:0,dissolve_candidates:0,fractions:[1.,0.,0.],confidence:0.47});
        assert_eq!(crate::reference_edit::transition_brief(&abrupt),"hard cuts");
        g.brief="hard cuts".into();
        let optout=compose_reference(&snapshot,&g,&raw,&reference,&plan,&gradual,None).unwrap();
        let mut cuts=optout.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
        cuts.sort_by(|a,b|a.start.total_cmp(&b.start));
        assert!((cuts[1].start-cuts[0].start-cuts[0].duration).abs()<1e-6);

    }

    #[test]
    fn same_lag_motion_only_stable_core_and_overlap_holds(){
        use crate::{footage::{FootagePlan,Shot},reference_style::MotionAggregate,keyframes::Property};
        let reference=asset(&"a".repeat(32),"video");let raw=asset(&"b".repeat(32),"video");let original=asset(&"c".repeat(32),"audio");
        let mut snapshot=Project::default();snapshot.assets.extend([reference.clone(),raw.clone()]);
        let mut profile=mixed_profile();
        profile.motion=Some(MotionAggregate{median:0.4,p75:0.6,usable_pairs:7,total_pairs:7});
        profile.transitions=Some(reference_style::TransitionCharacter{abrupt_candidates:0,fade_dip_candidates:0,dissolve_candidates:4,fractions:[0.,0.,1.],confidence:0.75});
        profile.validate_profile().unwrap();
        let mut g=request("Reference Edit");g.duration=6.;g.local_design=typography::LocalDesign::ReferenceEdit;
        let plan=FootagePlan{shots:vec![Shot{source_in_frames:0,frames:60,score:0.8},
            Shot{source_in_frames:90,frames:60,score:0.8},Shot{source_in_frames:180,frames:60,score:0.8}],
            source_frames:360,sample_count:20,has_audio:true,duration_frames:180,landscape:true,display_aspect:16./9.};
        let still=MotionAggregate{median:0.,p75:0.,usable_pairs:7,total_pairs:7};
        let mobile=MotionAggregate{median:0.4,p75:0.6,usable_pairs:7,total_pairs:7};
        let q=vec![Some(still.clone()),Some(still),Some(mobile)];
        let canonical=compose_reference(&snapshot,&g,&raw,&reference,&plan,&profile,Some(&original)).unwrap();
        let edited=compose_reference_with_motion(&snapshot,&g,&raw,&reference,&plan,&profile,Some(&original),&q).unwrap();
        let media=edited.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
        let scale=|c:&Clip|c.keyframes.iter().filter(|k|k.property==Property::Scale).map(|k|(k.frame,k.value)).collect::<Vec<_>>();
        assert!(!scale(media[0]).is_empty()&&!scale(media[1]).is_empty()&&scale(media[2]).is_empty());
        for i in 0..2{
            let keys=scale(media[i]);let incoming=(media[i].duration*30.).round()as u32-60;
            let outgoing=(media[i+1].duration*30.).round()as u32-60;
            let last=(media[i].duration*30.).round()as u32-1;
            assert!(keys.iter().all(|(_,v)|(0.94..=1.).contains(v)));
            assert!(keys.windows(2).all(|w|w[0].1<=w[1].1));
            if incoming>0{assert_eq!(keys[0].1,keys[1].1);assert_eq!(keys[1].0,incoming);}
            if outgoing>0{assert_eq!(keys[keys.len()-2],(last-outgoing,1.));assert_eq!(*keys.last().unwrap(),(last,1.));}
        }
        let strip=|p:&Project|{let mut clips=p.clips.clone();for c in &mut clips{c.id.clear();c.keyframes.retain(|k|k.property!=Property::Scale);}clips};
        assert_eq!(strip(&canonical),strip(&edited),"motion must not alter timeline, fades or geometry");
        for brief in ["no-motion","no zoom","without camera motion","static framing"]{
            g.brief=brief.into();
            let no=compose_reference_with_motion(&snapshot,&g,&raw,&reference,&plan,&profile,Some(&original),&q).unwrap();
            assert!(no.clips.iter().all(|c|scale(c).is_empty()),"{brief}");
        }
    }
    fn mixed_profile()->reference_style::ReferenceStyle{
        use reference_style::{ReferenceStyle,Cadence,Look,TransitionCharacter};
        ReferenceStyle{duration_seconds:5.,display_aspect:16./9.,landscape:true,sampling_fps:8.,sample_count:40,
            cadence:Cadence{cut_candidates:4,median_shot_seconds:1.,p25_shot_seconds:1.,p75_shot_seconds:1.,
                shots_per_minute:60.,duration_fractions:[0.,1.,0.,0.],confidence:0.75},
            transitions:Some(TransitionCharacter{abrupt_candidates:2,fade_dip_candidates:0,dissolve_candidates:2,
                fractions:[0.5,0.,0.5],confidence:0.75}),
            look:Look{brightness:0.4,contrast:0.2,saturation:0.3,global_motion:0.,motion_samples:9},
            muted_look:None,motion:None,raw_look:Some(Look{brightness:0.4,contrast:0.2,saturation:0.3,global_motion:0.,motion_samples:9}),
            raw_look_sample_count:12,raw_look_sampled_seconds:Some(12.),audio:None,rhythm:None}
    }
    #[test]
    fn explicit_natural_grade_precedence_and_effective_clip_bounds(){
        use footage::{FootagePlan,Shot};use reference_edit::{Grade,neutral_grade};
        let reference=asset(&"a".repeat(32),"video");let raw=asset(&"b".repeat(32),"video");
        let mut snapshot=Project::default();snapshot.assets.extend([reference.clone(),raw.clone()]);
        let mut p=mixed_profile();p.look.brightness=0.3;p.look.contrast=0.12;p.look.saturation=0.15;
        let r=p.raw_look.as_mut().unwrap();r.brightness=0.6;r.contrast=0.24;r.saturation=0.4;
        let plan=FootagePlan{shots:vec![Shot{source_in_frames:0,frames:75,score:0.8},Shot{source_in_frames:120,frames:75,score:0.9}],source_frames:360,sample_count:30,has_audio:false,duration_frames:150,landscape:true,display_aspect:16./9.};
        let mut g=request("Natural colours and no desaturation");g.duration=5.;
        let grade_for=|g:&Generate,over:Option<&[Grade]>|{
            let out=compose_reference_with_analysis(&snapshot,g,&raw,&reference,&plan,&p,None,&[],over).unwrap();
            out.clips.iter().filter(|c|c.track=="Media").map(|c|Grade{brightness:c.effects.brightness,contrast:c.effects.contrast,saturation:c.effects.saturation}).collect::<Vec<_>>()
        };
        let original=grade_for(&g,None);assert_eq!(original,vec![neutral_grade();2]);
        let over=vec![Grade{brightness:1.02,contrast:1.02,saturation:1.03};2];
        assert_eq!(grade_for(&g,Some(&over)),vec![Grade{brightness:1.02,contrast:1.02,saturation:1.};2]);
        g.brief="natural colours and strong cinematic grade".into();assert!(reference_safe_grade(&g.brief));assert_eq!(grade_for(&g,None),original);
        g.brief="cinematic short, no desaturation".into();assert!(reference_safe_grade(&g.brief));assert_eq!(grade_for(&g,None),original);
        g.brief="strong cinematic grade, no desaturation".into();assert!(!reference_safe_grade(&g.brief));
        assert!(grade_for(&g,None).iter().all(|x|x.brightness<0.9&&x.contrast<0.9&&x.saturation==1.));
        g.brief="no grading, strong cinematic grade".into();assert_eq!(grade_for(&g,Some(&over)),original);
        g.brief="cinematic short".into();assert!(grade_for(&g,None).iter().all(|x|x.brightness<0.9&&x.contrast<0.9&&x.saturation<1.));
    }
    #[test]
    fn mixed_transition_evidence_quota_and_rhythm_gate(){
        use reference_edit::{mixed_gradual_fraction,mixed_handles};
        let profile=mixed_profile();profile.validate_profile().unwrap();
        assert_eq!(mixed_gradual_fraction(&profile),Some(0.5));
        assert_eq!(reference_edit::transition_brief(&profile),"hard cuts","fast cadence normally hard when no mix");
        assert_eq!(reference_rhythm_strength(&profile,"hard cuts",true),0.);
        let mut low=profile.clone();low.transitions.as_mut().unwrap().confidence=0.59;assert_eq!(mixed_gradual_fraction(&low),None);
        let mut missing=profile.clone();missing.transitions=None;assert_eq!(mixed_gradual_fraction(&missing),None);
        let mut edges=profile.clone();edges.transitions.as_mut().unwrap().fade_dip_candidates=2;edges.transitions.as_mut().unwrap().dissolve_candidates=0;
        edges.transitions.as_mut().unwrap().fractions=[0.5,0.5,0.];edges.cadence.cut_candidates=2;
        assert_eq!(mixed_gradual_fraction(&edges),None,"two edge fades aren't interior cadence evidence");
        let mut minority=profile.clone();let t=minority.transitions.as_mut().unwrap();
        t.abrupt_candidates=3;t.dissolve_candidates=1;t.fractions=[0.75,0.,0.25];
        assert_eq!(mixed_gradual_fraction(&minority),None,"a single uncertain gradual candidate is insufficient");
        let mut abrupt=profile.clone();let t=abrupt.transitions.as_mut().unwrap();
        t.abrupt_candidates=4;t.dissolve_candidates=0;t.fractions=[1.,0.,0.];
        abrupt.audio=Some(reference_style::AudioStyle{onset_events:6,onsets_per_second:1.2,median_interval_seconds:Some(0.8),regularity:0.8});
        abrupt.rhythm=Some(reference_style::RhythmCoupling{cut_count:4,matched_cuts:4,chance_fraction:0.2,confidence:0.8});
        abrupt.validate_profile().unwrap();assert_eq!(reference_rhythm_strength(&abrupt,"reference style",true),0.8);
        assert_eq!(reference_rhythm_strength(&abrupt,"reference style",false),0.);
        assert_eq!(mixed_gradual_fraction(&abrupt),None);
        let eligible=[0,7,7,7,7,7];
        let expected=mixed_handles(&eligible,0.5);
        assert_eq!(expected,vec![0,7,0,7,0,7]);assert_eq!(mixed_handles(&eligible,0.5),expected);
        assert_eq!(mixed_handles(&[0,0,4,0,0,0],0.5),vec![0,0,4,0,0,0]);
        assert_eq!(mixed_handles(&[0,7,7],0.),vec![0,0,0]);assert_eq!(mixed_handles(&[0,7,7],1.),vec![0,7,7]);
        assert_eq!(mixed_handles(&[0,7,7],f64::NAN),vec![0,0,0]);
    }
    #[test]
    fn mixed_transition_native_handles_preserve_all_raw_cores_and_audio(){
        use footage::{FootagePlan,Shot};use keyframes::Property;
        let reference=asset(&"a".repeat(32),"video");let raw=asset(&"b".repeat(32),"video");let original=asset(&"c".repeat(32),"audio");
        let mut snapshot=Project::default();snapshot.assets.extend([reference.clone(),raw.clone()]);
        let profile=mixed_profile();let mut g=request("Original reference style");g.duration=9.;
        g.local_design=typography::LocalDesign::ReferenceEdit;
        let mut plan=FootagePlan{shots:(0..6).map(|i|Shot{source_in_frames:i*60,frames:45,score:0.8}).collect(),
            source_frames:360,sample_count:30,has_audio:true,duration_frames:270,landscape:true,display_aspect:16./9.};
        let check=|p:&Project,plan:&FootagePlan,handles:&[u32],audio:bool|{
            assert_eq!(p.duration,plan.duration_frames as f64/30.);
            assert_eq!((p.width,p.height),(1920,1080));
            assert!(p.clips.iter().all(|c|c.asset_id!=reference.id&&c.track!="Graphics"&&c.track!="Captions"));
            assert_eq!(p.reference_edit.as_ref().unwrap().profile,profile);
            let scenes=p.clips.iter().filter(|c|c.track=="Scenes").collect::<Vec<_>>();
            let media=p.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
            let voices=p.clips.iter().filter(|c|c.track=="Voice").collect::<Vec<_>>();
            assert_eq!(scenes.len(),plan.shots.len());assert_eq!(media.len(),scenes.len());
            assert_eq!(voices.len(),if audio{scenes.len()}else{0});
            let frame=|t:f64|(t*30.).round()as u32;let mut total=0;
            for (i,shot) in plan.shots.iter().enumerate(){
                let c=media[i];let scene=scenes[i];let h=handles[i];let out=handles.get(i+1).copied().unwrap_or(0);
                assert_eq!(frame(scene.start),total);assert_eq!(frame(scene.duration),shot.frames);total+=shot.frames;
                assert_eq!(frame(c.start)+h,frame(scene.start));assert_eq!(frame(c.duration),shot.frames+h);
                assert_eq!(frame(c.source_in)+h,shot.source_in_frames);assert_eq!(frame(c.start+c.duration),total);
                assert_eq!(c.asset_id,raw.id);assert_eq!(c.effects.fit,"contain");assert_eq!(c.motion,"none");
                if i>0{assert!(frame(media[i-1].source_in+media[i-1].duration)<=frame(c.source_in));}
                let opacity=|f|keyframes::sample(&c.keyframes,Property::Opacity,1.,f);
                if h>0{
                    assert_eq!(opacity(0.),0.);assert!((opacity(h as f64/2.)-0.5).abs()<1e-6);assert_eq!(opacity(h as f64),1.);
                    assert_eq!(c.keyframes.iter().filter(|k|k.property==Property::Opacity).count(),2);
                }else{assert!(c.keyframes.iter().all(|k|k.property!=Property::Opacity));}
                if audio{
                    let v=voices[i];assert_eq!((v.start,v.duration,v.source_in),(c.start,c.duration,c.source_in));assert_eq!(v.asset_id,original.id);
                    if h>0{assert_eq!(frame(v.fade_in),h);}else{assert!(v.fade_in<1./30.);}
                    if out>0{assert_eq!(frame(v.fade_out),out);}else{assert!(v.fade_out<1./30.);}
                }
            }
            assert_eq!(total,plan.duration_frames);p.validate().unwrap();
        };
        let mix=compose_reference(&snapshot,&g,&raw,&reference,&plan,&profile,Some(&original)).unwrap();
        check(&mix,&plan,&[0,7,0,7,0,7],true);
        let saved:Project=serde_json::from_str(&serde_json::to_string(&mix).unwrap()).unwrap();assert_eq!(saved,mix);
        let mut hard=request("Original reference style");hard.duration=9.;hard.local_design=typography::LocalDesign::ReferenceEdit;
        for brief in ["hard cuts","hard cutting","without transitions","no crossfade","straight cuts"]{
            hard.brief=brief.into();let no=compose_reference(&snapshot,&hard,&raw,&reference,&plan,&profile,Some(&original)).unwrap();
            check(&no,&plan,&[0;6],true);
        }
        // Exactly one genuine raw handle despite target three; don't invent footage.
        for (shot,start) in plan.shots.iter_mut().zip([0,45,105,150,195,240]){shot.source_in_frames=start;}
        let limited=compose_reference(&snapshot,&g,&raw,&reference,&plan,&profile,Some(&original)).unwrap();
        check(&limited,&plan,&[0,0,7,0,0,0],true);
        let mute=compose_reference(&snapshot,&g,&raw,&reference,&plan,&profile,None).unwrap();check(&mute,&plan,&[0,0,7,0,0,0],false);
        let timing=request("dynamic");
        assert!(compose_highlight_with_handles(&snapshot,&timing,&raw,&plan,None,Some(&[0,7,7,0,0,0])).is_err());
    }
    #[test]
    fn existing_video_is_selected_only_when_intent_or_scope_is_explicit() {
        let a = asset("a", "video");
        let b = asset("b", "video");
        let mut g = request("Edit this video. Birthday video.");
        assert_eq!(highlight_source(&[a.clone()], &g).unwrap(), Some(a.clone()));
        assert!(highlight_source(&[a.clone(), b.clone()], &g).is_err());
        g.footage_asset_id = Some(b.id.clone());
        assert_eq!(highlight_source(&[a.clone(), b], &g).unwrap().unwrap().id, "b");
        assert!(highlight_source(&[a.clone()], &request("Create a short welcome video.")).unwrap().is_none());
        g = request("Edit this video");
        g.local_design = typography::LocalDesign::Cinema;
        assert!(highlight_source(&[a], &g).unwrap().is_none());
    }
    #[test]
    fn cuts_remain_frame_aligned_and_each_audio_window_matches_its_video() {
        let src = asset("v", "video");
        let audio = asset("a", "audio");
        let mut p = Project::default();
        p.assets.push(src.clone());
        let g = request("Edit this video. Birthday video.");
        let mut plan = footage::FootagePlan {
            shots:vec![
                footage::Shot {source_in_frames:30,frames:72,score:0.84},
                footage::Shot {source_in_frames:150,frames:78,score:0.82},
            ],
            source_frames:360, sample_count:25, has_audio:true, duration_frames:150, landscape:true, display_aspect:16. / 9.,
        };
        let next = compose_highlight(&p, &g, &src, &plan, Some(&audio)).unwrap();
        assert_eq!(next.revision, p.revision + 1);
        assert_eq!(next.duration, 150. / next.fps as f64);
        assert_eq!((next.width, next.height), (1920, 1080));
        next.validate().unwrap();
        let cuts = next.clips.iter().filter(|c| c.track == "Media").collect::<Vec<_>>();
        let voice = next.clips.iter().filter(|c| c.track == "Voice").collect::<Vec<_>>();
        assert_eq!(cuts.len(), 2);
        for (video, sound) in cuts.iter().zip(voice) {
            assert_eq!((video.start, video.duration, video.source_in), (sound.start, sound.duration, sound.source_in));
            assert_eq!(video.asset_id, src.id);
            assert_eq!(video.effects.fit, "contain");
            assert_eq!(sound.asset_id, audio.id);
        }
        assert!(next.clips.iter().any(|c| c.track == "Graphics" && c.text == "Happy Birthday"));
        assert!(next.clips.iter().all(|c| c.track != "Captions"));
        let fps=next.fps as f64;let h=13./fps;
        let scenes=next.clips.iter().filter(|c|c.track=="Scenes").collect::<Vec<_>>();
        assert_eq!(scenes[1].start,72./fps);
        assert!((cuts[1].start+ h-scenes[1].start).abs()<1e-9);
        assert!((cuts[1].source_in+h-150./fps).abs()<1e-9);
        assert!((cuts[1].duration-h-78./fps).abs()<1e-9);
        assert!((cuts[1].start+cuts[1].duration-next.duration).abs()<1e-9);
        assert!(cuts[0].source_in+cuts[0].duration<=cuts[1].source_in);
        let opacity=|frame|keyframes::sample(&cuts[1].keyframes,keyframes::Property::Opacity,1.,frame);
        assert_eq!(opacity(0.),0.);assert!((opacity(6.5)-0.5).abs()<1e-6);assert_eq!(opacity(13.),1.);
        let voice=next.clips.iter().filter(|c|c.track=="Voice").collect::<Vec<_>>();
        assert_eq!(voice[0].fade_out,h);assert_eq!(voice[1].fade_in,h);
        assert!((voice[1].start + h-(voice[0].start+voice[0].duration)).abs()<1e-9);
        let hard=compose_highlight(&p,&request("Birthday video, hard cuts"),&src,&plan,Some(&audio)).unwrap();
        let hard_media=hard.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
        assert_eq!(hard_media[1].start,scenes[1].start);assert!(hard_media[1].keyframes.is_empty());
        assert_eq!(highlight_dissolve_handles(&plan,"fast sports edit",30),vec![0,7]);
        assert_eq!(highlight_dissolve_handles(&plan,"uncut",30),vec![0,0]);
        plan.shots[1].source_in_frames=107;
        assert_eq!(highlight_dissolve_handles(&plan,"birthday",30),vec![0,5]);
        plan.shots[1].source_in_frames=104;
        assert_eq!(highlight_dissolve_handles(&plan,"birthday",30),vec![0,0]);
        plan.shots[1].source_in_frames = 95;
        assert!(compose_highlight(&p, &g, &src, &plan, Some(&audio)).is_err());
    }
    #[test]
    fn birthday_theme_adds_editable_effects_without_changing_footage_or_audio(){
        let src=asset("v","video");let audio=asset("a","audio");
        let mut p=Project::default();p.assets.push(src.clone());
        let mut plan=footage::FootagePlan{
            shots:vec![footage::Shot{source_in_frames:0,frames:90,score:0.7},
                footage::Shot{source_in_frames:110,frames:90,score:0.8},
                footage::Shot{source_in_frames:220,frames:90,score:0.8}],
            source_frames:360,sample_count:30,has_audio:true,duration_frames:270,landscape:true,display_aspect:16./9.,
        };
        let themed=compose_highlight(&p,&request("Edit this birthday video"),&src,&plan,Some(&audio)).unwrap();
        let simple=compose_highlight(&p,&request("Edit this birthday video no effects"),&src,&plan,Some(&audio)).unwrap();
        let tracks=|p:&Project|p.clips.iter().filter(|c|c.track!="Graphics")
            .map(|c|(c.track.clone(),c.start,c.duration,c.source_in,c.asset_id.clone(),c.fade_in,c.fade_out,c.keyframes.clone())).collect::<Vec<_>>();
        assert_eq!(tracks(&themed),tracks(&simple));
        assert_eq!(themed.duration,simple.duration);
        let effects=themed.clips.iter().filter(|c|is_celebration_style(&c.style)).collect::<Vec<_>>();
        for style in ["celebrate_balloons","celebrate_confetti","celebrate_glow","celebrate_sticker","celebrate_sparkle"]{
            assert!(effects.iter().any(|c|c.style==style),"{style}");
        }
        assert!(effects.iter().all(|c|c.track=="Graphics"&&c.asset_id.is_empty()&&c.start>=0.
            &&c.start+c.duration<=themed.duration+1e-6&&c.keyframes.len()==4&&c.keyframes[0].value==0.
            &&c.keyframes.last().unwrap().value==0.));
        assert!(effects.iter().filter(|c|c.style=="celebrate_sticker").count()<=2);
        assert!(themed.clips.iter().any(|c|c.text=="Wishing you a beautiful year"&&c.typography.is_some()));
        assert!(!simple.clips.iter().any(|c|is_celebration_style(&c.style)));
        let generic=compose_highlight(&p,&request("Edit this video"),&src,&plan,Some(&audio)).unwrap();
        assert!(!generic.clips.iter().any(|c|is_celebration_style(&c.style)));
        plan.landscape=false;plan.display_aspect=9./16.;
        let partial=compose_highlight(&p,&request("Birthday video no balloons no stickers"),&src,&plan,Some(&audio)).unwrap();
        assert_eq!((partial.width,partial.height),(1080,1920));
        assert!(!partial.clips.iter().any(|c|["celebrate_balloons","celebrate_sticker"].contains(&c.style.as_str())));
        assert!(partial.clips.iter().any(|c|c.style=="celebrate_confetti"));
        for plain in ["Birthday video simple","Birthday video no decorations","Birthday video no decorative effects","Birthday video titles only"]{
            assert!(!BirthdayTheme::from_brief(plain).enabled);
        }
        themed.validate().unwrap();partial.validate().unwrap();
    }

}

async fn run_workers(a: &App, g: Generate, skills: &[skill_library::SelectedSkill]) -> Result<(), String> {
    if g.local_design == typography::LocalDesign::Sports {
        return run_sports_workers(a, g).await;
    }
    let (snapshot,snapshot_project_id)={let i=a.inner.lock().await;(i.p.clone(),i.active_id.clone())};
    let fps = snapshot.fps as f64;
    let requested_frames = (g.duration * fps).round() as u32;
    let assets = snapshot.assets;
    let mut visuals = sources::scoped_visuals(&assets, g.visual_asset_ids.as_deref())?;
    let mut coherent_proof=None;
    let mut coherent_arc=None;
    let mut coherent_identity=None;
    if g.scoped_coherent_edit{
        model::validate_coherent_stock_scope(&visuals,requested_frames,snapshot.fps,g.scoped_concise_edit)?;
        let capacities=visuals.iter().map(|a|(a.duration*fps+1e-6).floor()as u32).collect::<Vec<_>>();
        // Arc mode uses a strictly verified local anchor even when its eventual
        // intact original context is longer than the anchor. The exact target
        // is still required unless concise was explicitly enabled.
        let lengths=model::coherent_duration_ladder(requested_frames,snapshot.fps,&capacities,g.scoped_concise_edit||g.scoped_source_arc)?;
        let arc_target=if g.scoped_concise_edit{requested_frames.min(snapshot.fps*15)}else{requested_frames};
        let mut candidates=Vec::new();
        let mut identities=Vec::new();
        for (k,asset) in visuals.iter().enumerate(){
            job_event(a,"Cut","planning","Measuring one candidate original for a localized visual transformation").await;
            let measured=footage::scoped_coherent_candidate(&a.root,asset,&lengths,snapshot.fps,g.scoped_source_arc&&g.scoped_subject_fit,&a.cancel).await?;
            if measured.proofs.is_empty(){job_event(a,"QA","planning",&format!("Original candidate {}: no adequate sampled continuous transformation",k+1)).await;}
            for (n,p) in &measured.proofs{
                job_event(a,"QA","planning",&format!("Original candidate {}: {:.2}s, {} interval(s), localized change {:.3}, sampled quality {:.3}",k+1,*n as f64/fps,p.segments.len(),p.score,p.quality)).await;
                let arc=if g.scoped_source_arc{
                    let Some(arc)=timelapse_window::source_arc(p,measured.capacity,arc_target,snapshot.fps,&measured.cut_bands,measured.arc_floor,g.scoped_concise_edit)else{continue};
                    Some(arc)
                }else{None};
                candidates.push((k,*n,p.clone(),arc));
            }
            identities.push(measured);
        }
        let rank_lengths=if g.scoped_source_arc{
            let mut v=candidates.iter().filter_map(|(_,_,_,arc)|arc.as_ref().map(|a|a.frames)).collect::<Vec<_>>();v.sort_unstable_by(|a,b|b.cmp(a));v.dedup();v
        }else{lengths};
        let mut winner:Option<(usize,u32,timelapse_window::TransformationProof,Option<timelapse_window::SourceArc>)>=None;
        for n in rank_lengths{
            let best=candidates.iter().filter(|(_,len,_,arc)|arc.as_ref().map_or(*len,|a|a.frames)==n).max_by(|(ka,_,a,aa),(kb,_,b,ba)|a.score.total_cmp(&b.score).then(a.quality.total_cmp(&b.quality)).then_with(||if g.scoped_source_arc{aa.as_ref().map(|v|v.start+v.frames).cmp(&ba.as_ref().map(|v|v.start+v.frames))}else{std::cmp::Ordering::Equal}).then(kb.cmp(ka)));
            if let Some((k,n,p,arc))=best{
                if winner.as_ref().is_none_or(|(_,_,old,_)|p.score>=old.score+0.06&&p.score>=old.score*1.25&&p.quality+0.025>=old.quality){
                    winner=Some((*k,*n,p.clone(),arc.clone()));
                }
            }
        }
        let (k,n,proof,arc)=winner.ok_or(if g.scoped_source_arc{"No independently verified anchor supports an intact original source arc at the requested length; previous edit kept"}else{"No candidate supplied a verified coherent visual transformation; previous edit kept"})?;
        if let Some(terminal)=proof.terminal_difference{job_event(a,"QA","planning",&format!("A near-tie two-interval edit retains stronger independently measured later visual-state evidence {:.3}; no inferred completion or identity.",terminal)).await;}
        job_event(a,"QA","planning",&format!("Selected one of {} original candidates: {:.2}s measured anchor, {} interval(s), localized state-change cue {:.3}; other sources kept in the project. No biological stage or identity inferred.",visuals.len(),n as f64/fps,proof.segments.len(),proof.score)).await;
        let identity=identities.into_iter().nth(k).ok_or("Missing coherent source identity")?;
        identity.verify_identity(&a.root,&visuals[k])?;
        if proof.segments.iter().any(|&(start,frames)|frames==0||start.checked_add(frames).is_none_or(|end|end>identity.capacity)){
            return Err("Coherent transformation exceeds measured source capacity".into())
        }
        if let Some(arc)=&arc{
            if timelapse_window::source_arc(&proof,identity.capacity,arc_target,snapshot.fps,&identity.cut_bands,identity.arc_floor,g.scoped_concise_edit).as_ref()!=Some(arc){return Err("Original source arc proof bounds changed; previous edit kept".into())}
            job_event(a,"Cut","planning",&format!("Retaining {:.2}s of intact chronological original footage ending at the verified localized-change anchor. {} measured internal source-change band(s) remain as originally recorded; intervening transformation or identity is not verified.",arc.frames as f64/fps,arc.internal_cut_bands.len())).await;
        }
        visuals=vec![visuals[k].clone()];coherent_proof=Some((n,proof));coherent_arc=arc;coherent_identity=Some(identity);
    }
    let video_montage=provider::is_scoped_video_montage(&g.provider,g.visual_asset_ids.is_some(),&visuals);
    let exact_video_spans=if let Some(arc)=&coherent_arc{Some(vec![(0,arc.frames)])}else if let Some((n,_))=&coherent_proof{Some(vec![(0,*n)])}else if video_montage{Some(if g.scoped_concise_edit{scoped_concise_video_spans(&visuals,requested_frames,snapshot.fps)?}else{scoped_video_spans(&visuals,requested_frames,snapshot.fps)?})}else{None};
    let total_frames=exact_video_spans.as_ref().map_or(requested_frames,|s|s.iter().map(|(_,len)|len).sum());
    let duration=total_frames as f64/fps;
    if video_montage&&g.scoped_concise_edit{
        job_event(a,"Director","planning",&format!("Concise edit selected {:.2}s of the requested {:.2}s across {} distinct original sources; no filler, repeat or speed change.",duration,g.duration,visuals.len())).await;
    }else if video_montage&&total_frames<requested_frames{
        job_event(a,"Director","planning",&format!("Selected original videos supply {:.2}s of the requested {:.2}s. Keeping exact available footage without repeats or filler.",duration,g.duration)).await;
    }
    let assigned_audio=if video_montage&&g.audio_roles.is_none(){Vec::new()}else{audio::assignments(&assets,g.audio_roles.as_ref())?};
    let narration = assigned_audio
        .iter()
        .find(|(_, r)| *r == audio::AudioRole::Narration)
        .map(|(a, _)| *a);
    let photo_montage=provider::is_scoped_photo_montage(&g.provider,g.visual_asset_ids.is_some(),&visuals);
    let (mut plan, used) = provider::plan_with_skills(
        &g.brief,
        &g.provider,
        duration,
        &visuals,
        g.share_asset_labels,
        g.visual_asset_ids.is_some(),
        g.local_design == typography::LocalDesign::Cinema,
        skills,
    )
    .await?;
    if g.provider == "local" && !photo_montage && !video_montage {
        for s in &mut plan.scenes {
            g.local_design.apply(&mut s.creative);
            if g.local_design == typography::LocalDesign::Cinema {
                s.creative.presentation = presentation::ScenePresentation::Cinema;
                s.creative.motion = "none".into();
                s.creative.effects.frame = false;
                s.creative.effects.fit = "cover".into();
            }
        }
    }
    if g.visual_asset_ids.is_some() && !sources::plan_uses_scoped_visual(&plan, &visuals) {
        return Err("The requested planner did not use any selected web visuals; try local planner or refine your brief".into());
    }
    for s in &plan.scenes {
        s.creative.validate(visuals.len())?;
    }
    if photo_montage||video_montage {
        let order=plan.scenes.iter().enumerate().map(|(k,s)|match_visual(s,&visuals,k)
            .ok_or("Sourced montage scene lacks an exact selected visual")).collect::<Result<Vec<_>,_>>()?;
        if order.iter().copied().collect::<std::collections::HashSet<_>>().len()!=visuals.len()
            || visuals.len()>1&&order.windows(2).any(|p|p[0]==p[1])
            || video_montage&&(!order.iter().copied().eq(0..visuals.len())||order.len()!=exact_video_spans.as_ref().map_or(0,Vec::len)){
            return Err("Sourced montage plan does not cover the distinct selected visuals".into());
        }
    }
    // Local fit decisions use explicit cached inspections first, then at most
    // three metadata-only probes for distinct selected unknown sources. This
    // does not decode samples or send media metrics to external providers.
    let local_fit_override = (g.provider == "local")
        .then(|| visual::explicit_fit(&g.brief))
        .flatten();
    let mut local_fits: HashMap<String, Option<(visual::Fit, &'static str)>> = HashMap::new();
    if g.provider == "local" && visual::permits_automatic_fit(&g.brief) {
        let mut probes = 0;
        for (k, scene) in plan.scenes.iter().enumerate() {
            if scene.creative.effects.fit != "cover" || (!scene.creative.presentation.is_legacy()&&!video_montage) {
                continue;
            }
            let Some(asset) = match_visual(scene, &visuals, k)
                .and_then(|idx| visuals.get(idx))
                .filter(|asset| asset.kind != "video" || asset.duration >= 1. / fps)
            else {
                continue;
            };
            if local_fits.contains_key(&asset.id) {
                continue;
            }
            if let Some(fit) = (!video_montage).then(||a.visual_inspector.cached_fit(&a.root,asset)).flatten() {
                local_fits.insert(asset.id.clone(), Some((fit, "local source inspection")));
            } else if probes < 3 {
                probes += 1;
                job_event(
                    a,
                    "Assets",
                    "editing",
                    "Measuring selected source aspect locally (metadata only)",
                )
                .await;
                let measured = tokio::select! {
                    result=async{if video_montage{visual::quick_fit_for_aspect(&a.root,asset,9./16.).await}else{visual::quick_fit(&a.root,asset).await}}=>result.ok(),
                    _=async {while !a.cancel.load(Ordering::SeqCst) {sleep(Duration::from_millis(50)).await;}}=>return Err("Editing cancelled before source metadata completed".into()),
                };
                local_fits.insert(
                    asset.id.clone(),
                    measured.map(|fit| (fit, "bounded local source metadata")),
                );
            } else {
                local_fits.insert(asset.id.clone(), None);
            }
        }
    }
    let mut spans=exact_video_spans.unwrap_or_else(||scene_spans(&plan,total_frames));
    let mut video_source_in=vec![0u32;visuals.len()];
    let mut video_verified_fit=vec![None;visuals.len()];
    let mut video_intermediate=vec![None;visuals.len()];
    let mut video_force_contain=vec![false;visuals.len()];
    let mut video_closing_pair=vec![None;visuals.len()];
    let mut video_saliency:Vec<Vec<Option<saliency_fit::SaliencyProof>>>=vec![vec![];visuals.len()];
    let mut video_context_detail:Vec<Option<effects::ContextDetail>>=vec![None;visuals.len()];
    if video_montage{
        for (k,asset) in visuals.iter().enumerate(){
            job_event(a,"Cut","planning","Measuring bounded original footage windows locally; no inferred action claim").await;
            let smart=g.scoped_subject_fit&&local_fit_override.is_none()&&visual::permits_automatic_fit(&g.brief);
            if let Some(arc)=&coherent_arc{
                if k!=0||arc.frames!=spans[k].1||arc.start.checked_add(arc.frames).is_none_or(|end|end>coherent_identity.as_ref().map_or(0,|v|v.capacity)){return Err("Original source arc frame budget mismatch".into())}
                video_source_in[k]=arc.start;
                // Do not transfer an anchor crop to its unverified context.
                // Preserve full source unless manually requested or the exact
                // complete arc independently qualifies for narrow saliency.
                video_force_contain[k]=local_fit_override.is_none();
                if smart&&snapshot.width as u64*16==snapshot.height as u64*9{
                    if let Some((_,anchor))=&coherent_proof{
                        video_context_detail[k]=footage::scoped_context_detail(&a.root,asset,coherent_identity.as_ref().ok_or("Missing coherent identity")?,anchor,arc,snapshot.fps,&g.brief,&a.cancel).await?;
                        if let Some(p)=&video_context_detail[k]{
                            job_event(a,"QA","planning",&format!("Verified localized same-frame detail over {:.2}s terminal anchor, full original remains visible; no subject identity inferred.",p.anchor_frames as f64/fps)).await;
                        }else{job_event(a,"QA","planning","Optional terminal detail evidence did not qualify; full context retained.").await;}
                    }
                }
                if smart&&video_context_detail[k].is_none()&&arc.internal_cut_bands.is_empty(){
                    let full=footage::scoped_saliency_panel(&a.root,asset,arc.start,arc.frames,snapshot.fps,&g.brief,&a.cancel).await?;
                    if full.is_some(){video_force_contain[k]=false;video_saliency[k].push(full);}
                }
                continue;
            }
            if let Some((n,proof))=&coherent_proof{
                if k!=0||*n!=spans[k].1{return Err("Coherent transformation frame budget mismatch".into())}
                match proof.segments.as_slice(){
                    [(start,frames)] if frames==n=>{video_source_in[k]=*start;if smart{video_saliency[k].push(footage::scoped_saliency_panel(&a.root,asset,*start,*frames,snapshot.fps,&g.brief,&a.cancel).await?);}},
                    [(s,l),(t,r)]=>{
                        let seg=|start,frames|footage::ScopedSegment{start,frames,framing:None,intermediate:None};
                        let pair=[seg(*s,*l),seg(*t,*r)];
                        if !footage::scoped_pair_valid(&pair,*n,coherent_identity.as_ref().ok_or("Missing coherent identity")?.capacity,snapshot.fps){return Err("Invalid coherent original intervals".into())}
                        if smart{for seg in &pair{video_saliency[k].push(footage::scoped_saliency_panel(&a.root,asset,seg.start,seg.frames,snapshot.fps,&g.brief,&a.cancel).await?);}}
                        video_closing_pair[k]=Some(pair);
                    },
                    _=>return Err("Invalid coherent original interval count".into()),
                }
                continue;
            }
            let hook=if smart&&k==0{model::scoped_short_hook_spans(&visuals,&spans,snapshot.fps)}else{None};
            let middle=if smart&&k==1{model::scoped_middle_short_spans(&visuals,&spans,snapshot.fps)}else{None};
            let mut analysed=footage::scoped_video_analysis(&a.root,asset,spans[k].1,snapshot.fps,&g.brief,smart,hook.as_ref().map(|h|h[0].1),middle.as_ref().map(|h|h[k].1),k>0,k+1==visuals.len(),g.scoped_concise_edit,&a.cancel).await?;
            if analysed.short_hook{
                let revised=hook.as_ref().ok_or("Short opener has no verified exact duration allocation")?;
                // Check the exact later clip mutation before accepting new
                // timings. If the cached fit or effects conflict, preserve
                // ordinary allocation and rerun without the short option.
                let mut probe=Clip::new("Media",0.,revised[0].1 as f64/fps,"");
                probe.asset_id=asset.id.clone();probe.motion=plan.scenes[0].creative.motion.clone();
                probe.effects=plan.scenes[0].creative.effects.clone();
                if probe.effects.fit=="cover"&&local_fits.get(&asset.id).and_then(Option::as_ref).is_none_or(|(fit,_)|fit.mode=="contain"){
                    probe.effects.fit="contain".into();probe.effects.ambient=true;
                }
                let preflight=analysed.framing.as_ref().is_some_and(|(v,companion)|scoped_fit::apply_verified_crop(&mut probe,&asset.id,0,revised[0].1,snapshot.fps,false,*companion,Some(v)));
                if preflight{
                    spans=hook.ok_or("Short opener has no verified exact duration allocation")?;
                    job_event(a,"Cut","planning","Verified a readable original opener and redistributed exact frames across the remaining distinct sources.").await;
                }else{
                    analysed=footage::scoped_video_analysis(&a.root,asset,spans[k].1,snapshot.fps,&g.brief,smart,None,None,false,false,false,&a.cancel).await?;
                }
            }
            if !analysed.short_hook&&analysed.selected_frames!=spans[k].1{
                let revised=middle.filter(|m|m[k].1==analysed.selected_frames).ok_or("Selected source interval lacks a verified frame allocation")?;
                spans=revised;
            }
            if let Some(pair)=analysed.closing_pair{
                if !(smart||g.scoped_concise_edit&&analysed.timelapse_pair)||k+1!=visuals.len()||!footage::scoped_pair_valid(&pair,spans[k].1,(asset.duration*fps+1e-6).floor()as u32,snapshot.fps){
                    return Err("Invalid verified distinct closing intervals before project mutation".into());
                }
                video_closing_pair[k]=Some(pair);
                job_event(a,"Cut","planning","Selected two independently supported, non-overlapping original intervals for the final beat; exact duration retained.").await;
            }
            if analysed.subject_selection_note{job_event(a,"Cut","planning","Selected an alternate exact interval with sustained sampled subject/companion evidence; no source speed change.").await;}
            for note in &analysed.selection_diagnostics{job_event(a,"QA","planning",note).await;}
            if smart{job_event(a,"QA","planning",analysed.framing_note).await;}
            if video_closing_pair[k].is_none(){match analysed.window{
                footage::ScopedWindow::Selected(start,before,after)=>{
                    video_source_in[k]=start;
                    job_event(a,"Cut","planning",&format!("Selected a continuous original window at {:.2}s (measured visual cue {:.3} to {:.3}); no retime or repeat.",start as f64/fps,before,after)).await;
                }
                footage::ScopedWindow::Original=>{},
                footage::ScopedWindow::AnalysisUnavailable=>job_event(a,"QA","planning","Optional source window analysis unavailable; retained the validated original start").await,
            }}
            video_verified_fit[k]=analysed.framing;video_intermediate[k]=analysed.intermediate;video_force_contain[k]=analysed.force_contain;
            // Explicit smart-fit, optional pinned local macro evidence; do
            // not override a verified person/equipment path or text veto.
            if smart&&!video_force_contain[k]&&!analysed.subject_selection_note{
                if let Some(pair)=video_closing_pair[k].as_ref(){
                    // Never supersede a selection-only equipment/person pair,
                    // including an earlier paired OCR or semantic veto. Only
                    // explicitly selected, measured time-lapse pairs qualify.
                    if analysed.timelapse_pair{
                        for seg in pair{
                            let proof=if seg.framing.is_none()&&seg.intermediate.is_none(){footage::scoped_saliency_panel(&a.root,asset,seg.start,seg.frames,snapshot.fps,&g.brief,&a.cancel).await?}else{None};
                            video_saliency[k].push(proof);
                        }
                    }
                }else if video_verified_fit[k].is_none()&&video_intermediate[k].is_none(){
                    video_saliency[k].push(footage::scoped_saliency_panel(&a.root,asset,video_source_in[k],spans[k].1,snapshot.fps,&g.brief,&a.cancel).await?);
                }
            }
        }
    }
    let reset=Command::Reset{title:plan.title.clone(),duration,brief:g.brief.clone()};
    let reset_message=format!("Scene plan accepted ({used}): {} creative beats",plan.scenes.len());
    if let Some(identity)=&coherent_identity{
        let mut i=a.inner.lock().await;
        if a.cancel.load(Ordering::SeqCst)||i.active_id!=snapshot_project_id||i.p.revision!=snapshot.revision{
            return Err("Coherent edit cancelled or project changed before Reset; previous edit kept".into());
        }
        identity.verify_identity(&a.root,visuals.first().ok_or("Missing coherent source")?)?;
        commit(&mut i,&a.root,reset,"Director",&reset_message)?;
        drop(i);
        sleep(Duration::from_millis(100)).await;
    }else{job_commit(a,"Director",reset,&reset_message).await?;}
    job_event(
        a,
        "Script",
        "editing",
        if photo_montage||video_montage{"Building a visual sequence from the supplied topic, without inferred factual copy"}else{"Writing scene headlines and supporting copy"},
    )
    .await;
    let n = plan.scenes.len();
    let span = |k: usize| {
        let (start, len) = spans[k];
        (start as f64 / fps, len as f64 / fps)
    };
    for (k, s) in plan.scenes.iter().enumerate() {
        let (start, dur) = span(k);
        let mut c = Clip::new("Scenes", start, dur, &s.headline);
        c.style = s.creative.theme.clone();
        c.layout = s.creative.layout.clone();
        c.presentation = s.creative.presentation;
        c.typography = s.creative.typography.clone();
        c.color = s.creative.accent.clone();
        c.motion = "none".into();
        if k > 0 {
            c.transition = s.creative.transition;
        }
        let message = match c.transition.kind {
            transitions::TransitionKind::Cut => "Created editable story beat",
            transitions::TransitionKind::DipBlack => "Created story beat with dip to black",
            transitions::TransitionKind::DipWhite => "Created story beat with dip to white",
            transitions::TransitionKind::WipeLeft => "Created story beat with directional wipe",
            transitions::TransitionKind::PushUp => "Created story beat with vertical push",
            transitions::TransitionKind::SplitReveal => "Created story beat with split reveal",
        };
        let mut styled_message = message.to_owned();
        if c.typography.is_some() {
            styled_message.push_str("; editable kinetic headline");
        }
        if !c.presentation.is_legacy() {
            styled_message.push_str(&format!(
                "; {} full-bleed presentation",
                c.presentation.label()
            ));
        }
        job_commit(a, "Script", Command::Add { clip: c }, &styled_message).await?;
    }
    job_event(a, "Script", "done", "All scene beats created").await;
    job_event(
        a,
        "Assets",
        "editing",
        if photo_montage{"Placing selected licensed photos in their ordered visual sequence"}else if video_montage{"Placing distinct licensed videos in their exact frame budget; no repeats"}else{"Selecting imported footage and original shape templates"},
    )
    .await;
    for (k, s) in plan.scenes.iter().enumerate() {
        let (start, dur) = span(k);
        if let Some(pair)=video_closing_pair.get(k).and_then(Option::as_ref){
            let asset=visuals.get(k).ok_or("Missing final original video")?;
            let mut timeline=spans[k].0;
            for (seg_idx,seg) in pair.iter().enumerate(){
                let mut c=Clip::new("Media",timeline as f64/fps,seg.frames as f64/fps,"");
                c.asset_id=asset.id.clone();c.style="media".into();c.color=s.creative.accent.clone();
                c.source_in=seg.start as f64/fps;c.motion="none".into();c.effects=s.creative.effects.clone();
                c.effects.fit="contain".into();c.effects.ambient=true;
                if g.scoped_coherent_edit{
                    if let Some(mode)=local_fit_override{c.effects.fit=mode.into();c.effects.ambient=mode=="contain";}
                }
                let can_frame=g.scoped_subject_fit&&local_fit_override.is_none()&&visual::permits_automatic_fit(&g.brief);
                let fitted=can_frame&&seg.framing.as_ref().is_some_and(|(v,companion)|scoped_fit::apply_verified_crop(&mut c,&asset.id,seg.start,seg.frames,snapshot.fps,false,*companion,Some(v)));
                let panel=!fitted&&can_frame&&seg.intermediate.as_ref().is_some_and(|p|scoped_fit::apply_intermediate_panel(&mut c,&asset.id,seg.start,seg.frames,snapshot.fps,p));
                let saliency=video_saliency[k].get(seg_idx).and_then(Option::as_ref);
                let salient=!fitted&&!panel&&can_frame&&saliency.is_some_and(|p|scoped_fit::apply_saliency_panel(&mut c,&asset.id,seg.start,seg.frames,snapshot.fps,p));
                let note=if fitted{"independently verified portrait crop".into()}else if panel{"independently verified intermediate foreground panel".into()}else if salient{
                    let p=saliency.unwrap();format!("sampled local saliency panel, {:.2}x foreground height, {} frames; {}identity and between-sample completeness unverified",p.height_gain(),p.sample_count,if p.touches_vertical_edge{"existing vertical source edge retained; "}else{""})
                }else{"full source retained".into()};
                job_commit(a,"Assets",Command::Add{clip:c},&format!("Closing beat: original disjoint interval {:.2}s, {:.2}s; {}",seg.start as f64/fps,seg.frames as f64/fps,note)).await?;
                timeline+=seg.frames;
            }
            if timeline!=spans[k].0+spans[k].1{return Err("Closing interval frame budget mismatch".into());}
            continue;
        }
        let mut c = Clip::new("Media", start, dur, "");
        let selected = match_visual(s, &visuals, k).and_then(|idx| visuals.get(idx));
        let usable = selected.filter(|asset| asset.kind != "video" || asset.duration >= 1. / fps);
        let visual_name;
        if let Some(asset) = usable {
            c.asset_id = asset.id.clone();
            if asset.kind == "video" {
                let available = ((asset.duration * fps)+if video_montage{1e-6}else{0.}).floor()/fps;
                c.duration = dur.min(available);
                // Reused footage gets a deterministic in-point inside source bounds.
                c.source_in = if video_montage{video_source_in[k]as f64/fps}else{(((available-c.duration)*k as f64/n.max(1)as f64)*fps).floor()/fps};
            }
            c.style = "media".into();
            visual_name = asset.name.clone();
        } else {
            c.style = if SHAPES.contains(&s.creative.visual.as_str()) {
                s.creative.visual.clone()
            } else {
                SHAPES[k % 5].into()
            };
            c.text = (k + 1).to_string();
            visual_name = format!("{} template", c.style);
        }
        c.color = s.creative.accent.clone();
        c.motion = s.creative.motion.clone();
        // Persist validated creative media effects in actual clips.
        c.effects = s.creative.effects.clone();
        let mut fit_note = String::new();
        if usable.is_some()
            && let Some(mode) = local_fit_override
        {
            c.effects.fit = mode.into();
            if mode == "cover" { c.effects.ambient = false; }
            fit_note = format!("; explicit local {mode} fit request");
        } else if c.effects.fit=="cover"&&(s.creative.presentation.is_legacy()||video_montage) {
            if let Some((hint,basis))=usable.and_then(|asset|local_fits.get(&asset.id)).and_then(Option::as_ref){
                if hint.mode=="contain"{
                    c.effects.fit="contain".into();if video_montage{c.effects.ambient=true;}
                    fit_note=format!("; contain from {basis} (estimated cover crop {:.0}%)",hint.cover_crop_pct);
                }
            }else if video_montage{
                c.effects.fit="contain".into();c.effects.ambient=true;
                fit_note="; preserve full source; portrait crop metadata unavailable or uncertain".into();
            }
        }
        if video_montage&&video_force_contain[k]{
            c.effects.fit="contain".into();c.effects.ambient=true;c.effects.frame=false;
            fit_note="; local analysis retained the complete original foreground".into();
        }
        let remaining=dur-c.duration;
        if video_montage&&(usable.is_none()||c.asset_id.is_empty()||remaining.abs()>1e-6||usable.is_some_and(|a|c.source_in+c.duration>a.duration+1e-6)){
            return Err("Sourced-video plan exceeded verified source capacity; no filler inserted".into());
        }
        if video_montage&&g.scoped_subject_fit&&!video_force_contain[k]&&local_fit_override.is_none()&&visual::permits_automatic_fit(&g.brief)&&c.effects.fit=="contain"{
            let asset=usable.ok_or("Missing scoped video")?;
            let applied=video_verified_fit[k].as_ref().is_some_and(|(v,companion)|scoped_fit::apply_verified_crop(&mut c,&asset.id,video_source_in[k],spans[k].1,snapshot.fps,false,*companion,Some(v)));
            if applied{
                let v=&video_verified_fit[k].as_ref().unwrap().0;
                fit_note=format!("; editable subject-safe portrait crop, {}/{} sampled focal boxes, no anatomy/action claim",v.visible,v.total);
            }else if video_intermediate[k].as_ref().is_some_and(|p|scoped_fit::apply_intermediate_panel(&mut c,&asset.id,video_source_in[k],spans[k].1,snapshot.fps,p)){
                let p=video_intermediate[k].as_ref().unwrap();
                fit_note=format!("; verified intermediate {:?} foreground, observed subject {:.2}x larger than contain, {} actual paired samples",c.effects.foreground_panel,p.on_screen_height/p.contain_height.max(1e-6),p.observed_pairs);
            }else if video_saliency[k].first().and_then(Option::as_ref).is_some_and(|p|scoped_fit::apply_saliency_panel(&mut c,&asset.id,video_source_in[k],spans[k].1,snapshot.fps,p)){
                let p=video_saliency[k][0].as_ref().unwrap();fit_note=format!("; sampled local saliency panel, {:.2}x foreground height, {} frames (identity and between-sample completeness unverified)",p.height_gain(),p.sample_count);
            }else{
                fit_note.push_str("; smart framing kept the full foreground because a complete sampled crop was not verified");
            }
        }
        if let Some(detail)=video_context_detail.get(k).and_then(Option::as_ref){
            // The optional layout is an effect on this one original Media
            // clip. Both views use its identical source frame and timestamp.
            if g.scoped_source_arc&&c.effects.fit=="contain"&&c.effects.ambient&&!c.effects.frame&&c.effects.blur==0.
                &&c.effects.inset.is_none()&&c.effects.active_picture.is_none()&&c.effects.foreground_panel.is_none()
                &&c.effects.crop_focus_x.is_none()&&c.effects.crop_focus_y.is_none()&&c.effects.crop_zoom.is_none()
                &&c.motion=="none"&&c.x==0.&&c.y==0.&&c.scale==1.&&c.rotation==0.&&c.keyframes.is_empty()
                &&detail.anchor_offset_frames.checked_add(detail.anchor_frames)==Some(spans[k].1){
                let old=c.effects.clone();c.effects.context_detail=Some(detail.clone());
                if c.effects.validate().is_err(){c.effects=old;}else{fit_note.push_str("; independently measured terminal detail plus intact same-frame source context");}
            }
        }
        let next_start = start + c.duration;
        job_commit(
            a,
            "Assets",
            Command::Add { clip: c },
            &format!("Scene {}: selected {}{}", k + 1, visual_name, fit_note),
        )
        .await?;
        if remaining >= 1. / fps - 1e-6 {
            let mut fill = Clip::new("Media", next_start, remaining, "");
            fill.style = SHAPES[k % 5].into();
            fill.color = s.creative.accent.clone();
            fill.motion = s.creative.motion.clone();
            fill.effects.layer = s.creative.effects.layer;
            job_commit(
                a,
                "Assets",
                Command::Add { clip: fill },
                "Filled short footage with frame-aligned motion graphic",
            )
            .await?;
        }
    }
    job_event(a, "Assets", "done", "Visuals committed").await;
    job_event(a, "Cut", "editing", "Aligning visual clips to scene timing").await;
    let scene_clips = a
        .inner
        .lock()
        .await
        .p
        .clips
        .iter()
        .filter(|c| c.track == "Scenes")
        .cloned()
        .collect::<Vec<_>>();
    for mut c in scene_clips {
        c.start = (c.start * fps).round() / fps;
        c.duration = ((c.start + c.duration).min(duration) - c.start).max(1. / fps);
        job_commit(
            a,
            "Cut",
            Command::Update { clip: c },
            "Snapped scene to frame grid",
        )
        .await?;
    }
    job_event(a, "Cut", "done", "Scene timing aligned").await;
    let (cap_result, motion_result) = tokio::join!(
        async {
            if let Some(audio_asset) = narration {
                if std::env::var("EG_WHISPER_MODEL").is_ok() {
                    job_event(
                        a,
                        "Captions",
                        "editing",
                        "Transcribing audio locally with Whisper",
                    )
                    .await;
                    match transcribe::transcribe(
                        &a.root,
                        audio_asset,
                        duration,
                        fps,
                        g.caption_mode,
                        &a.cancel,
                    )
                    .await
                    {
                        Ok(result) => {
                            let word_mode = result.actual == transcribe::CaptionMode::Word;
                            if g.caption_mode == transcribe::CaptionMode::Word && !word_mode {
                                job_event(a, "Captions", "editing", "Word timing unavailable or invalid; using actual Whisper segment timestamps").await;
                            }
                            for clip in result.clips {
                                job_commit(
                                    a,
                                    "Captions",
                                    Command::Add { clip },
                                    if word_mode {
                                        "Added speech-aligned word-timed caption group"
                                    } else {
                                        "Added speech-aligned caption segment"
                                    },
                                )
                                .await?;
                            }
                            job_event(
                                a,
                                "Captions",
                                "done",
                                if word_mode {
                                    "Whisper word-timed groups added; review transcription accuracy"
                                } else {
                                    "Whisper segments added; review transcription accuracy"
                                },
                            )
                            .await;
                            return Ok::<(), String>(());
                        }
                        Err(reason) => {
                            job_event(a, "Captions", "editing", &format!("Speech recognition unavailable: {reason}. Falling back to planned captions")).await;
                        }
                    }
                }
            }
            if photo_montage||video_montage {
                job_event(a,"Captions","done","No inferred sourced-media captions or factual claims; supplied narration may be transcribed separately").await;
                return Ok::<(),String>(());
            }
            job_event(
                a,
                "Captions",
                "editing",
                "Creating planned captions (not speech-aligned)",
            )
            .await;
            for (k, s) in plan.scenes.iter().enumerate() {
                // An explicitly empty detail on a footage-first scene means
                // no planned caption, not a blank opaque caption plate.
                // Existing legacy generation behavior remains unchanged.
                if !s.creative.presentation.is_legacy() && s.detail.trim().is_empty() {
                    continue;
                }
                let (start, dur) = span(k);
                let pad = (0.15_f64.min(dur / 5.) * fps).floor() / fps;
                let mut c = Clip::new("Captions", start + pad, dur - 2. * pad, &s.detail);
                c.motion = "rise".into();
                job_commit(
                    a,
                    "Captions",
                    Command::Add { clip: c },
                    "Placed editable planned caption",
                )
                .await?;
            }
            job_event(
                a,
                "Captions",
                "done",
                "Planned captions added; verify speech timing if using recorded audio",
            )
            .await;
            Ok::<(), String>(())
        },
        async {
            job_event(
                a,
                "Motion",
                "editing",
                "Adding editable graphic accents and Bézier keyframes",
            )
            .await;
            if photo_montage {
                let mut media=a.inner.lock().await.p.clips.iter().filter(|c|c.track=="Media")
                    .cloned().collect::<Vec<_>>();
                media.sort_by(|a,b|a.start.total_cmp(&b.start));
                for (k,mut c) in media.into_iter().enumerate(){
                    let last=((c.duration*fps).round()as u32).saturating_sub(1);
                    if last>0{
                        use keyframes::{Keyframe,LINEAR,Property};
                        c.motion="none".into();
                        let (lo,hi)=if k%2==0{(0.96,1.)}else{(1.,0.96)};
                        c.keyframes=vec![
                            Keyframe::new(Property::Scale,0,lo,[0.42,0.,0.58,1.]),
                            Keyframe::new(Property::Scale,last,hi,LINEAR),
                        ];
                        job_commit(a,"Motion",Command::Update{clip:c},"Added editable gentle still-image movement without enlarging past the media aperture").await?;
                    }
                }
            }
            if photo_montage||video_montage {
                let b=g.brief.to_lowercase();
                let concise_no_title=(g.scoped_concise_edit||g.scoped_coherent_edit)&&["no text","no title","no captions","without text","without titles"].iter().any(|p|b.contains(p));
                if !concise_no_title{
                    let mut labels=vec![(0,plan.title.clone())];
                    if video_montage&&(g.scoped_concise_edit||g.scoped_coherent_edit)&&["timelapse","time lapse","time-lapse"].iter().any(|p|b.contains(p)){
                        // A title from the supplied source is helpful when a
                        // contained macro beat uses only the center of a tall
                        // canvas. Preserve full picture, avoid covering an
                        // actual portrait crop, and abstain on ambiguous names.
                        let media=a.inner.lock().await.p.clips.iter().filter(|c|c.track=="Media").cloned().collect::<Vec<_>>();
                        let contained=|k:usize|{
                            let (begin,n)=spans[k];let lo=begin as f64/fps;let hi=(begin+n) as f64/fps;
                            let mut overlap=media.iter().filter(|c|c.start<hi-1e-7&&c.start+c.duration>lo+1e-7);
                            overlap.clone().next().is_some()&&overlap.all(|c|c.asset_id==visuals[k].id&&c.effects.fit=="contain")
                        };
                        labels=visuals.iter().enumerate().filter_map(|(k,v)|{
                            if !contained(k){return None}
                            Some((k,v.source.as_ref().and_then(|s|timelapse_source_label(&s.title))?))
                        }).collect();
                        if !labels.iter().any(|(k,_)|*k==0)&&contained(0){labels.insert(0,(0,plan.title.clone()));}
                    }
                    for (k,label) in labels{
                        let opener=((fps*if g.scoped_concise_edit{1.5}else{2.6}).round()as u32).min(spans[k].1).max(1);
                        let mut title=highlight_overlay(spans[k].0 as f64/fps,opener as f64/fps,&label,fps,false,false);
                        let t=title.typography.as_mut().unwrap();
                        if g.scoped_concise_edit{
                            // Keep the actual footage visible from frame zero.
                            // Short, bold label rather than a separate intro slide.
                            t.font="sans".into();t.size=if label.chars().count()>32{56}else{80};
                            t.weight=800;t.color="#ffffff".into();t.enter="none".into();t.enter_frames=0;
                        }else{
                            t.size=if label.chars().count()>42{48}else{64};t.color="#fff1dc".into();t.weight=600;
                        }
                        t.max_lines=2;
                        t.enter_frames=t.enter_frames.min(opener/3);
                        t.exit_frames=t.exit_frames.min(opener/3);
                        job_commit(a,"Motion",Command::Add{clip:title},"Placed editable label drawn only from supplied topic or original source title").await?;
                    }
                }
            } else if g.provider == "local" && g.local_design == typography::LocalDesign::Cinema {
                // A subtle original still-image push-in uses actual Motion worker
                // keyframes and keeps a cover-fitted source edge-to-edge. Do not
                // force crop or redundant camera motion on contains or videos.
                let media = a
                    .inner
                    .lock()
                    .await
                    .p
                    .clips
                    .iter()
                    .filter(|c| {
                        c.track == "Media"
                            && c.effects.fit == "cover"
                            && assets
                                .iter()
                                .any(|a| a.id == c.asset_id && a.kind == "image")
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                for mut c in media {
                    let last = ((c.duration * fps).round() as u32).saturating_sub(1);
                    if last == 0 {
                        continue;
                    }
                    use keyframes::{Keyframe, LINEAR, Property};
                    c.motion = "none".into();
                    c.keyframes = vec![
                        Keyframe::new(Property::Scale, 0, 1., [0.33, 0., 0.67, 1.]),
                        Keyframe::new(Property::Scale, last, 1.08, LINEAR),
                    ];
                    job_commit(
                        a,
                        "Motion",
                        Command::Update { clip: c },
                        "Created editable full-bleed still-image push-in",
                    )
                    .await?;
                }
            }
            for (k, scene) in plan.scenes.iter().enumerate() {
                if let Some(diagram) = &scene.creative.diagram {
                    let (start, dur) = span(k);
                    let frames = (dur * fps).round() as u32;
                    // Use the whole scene and editable primitive reveals.
                    // No generic clip pop/scale/opacity: it would shrink
                    // labels and make the conceptual disclosure disappear.
                    let mut c = Clip::new("Graphics", start, dur, &diagram.title);
                    c.style = "diagram".into();
                    c.color = scene.creative.accent.clone();
                    c.motion = "none".into();
                    c.diagram = Some(diagram.materialize(frames));
                    job_commit(
                        a,
                        "Motion",
                        Command::Add { clip: c },
                        "Created editable conceptual diagram from supplied labels and frame-relative primitive reveals",
                    )
                    .await?;
                    continue;
                }
                if !scene.creative.presentation.is_legacy()
                    && scene.creative.sticker.trim().is_empty()
                    && scene.creative.graphic.is_none()
                {
                    continue;
                }
                let (start, dur) = span(k);
                let sticker = if scene.creative.sticker.is_empty() {
                    format!("{:02}  /  {:02}", k + 1, n)
                } else {
                    scene.creative.sticker.clone()
                };
                let mut c = Clip::new("Graphics", start, (dur - 1. / fps).max(1. / fps), &sticker);
                c.color = scene.creative.accent.clone();
                c.style = "stamp".into();
                c.motion = "none".into();
                if let Some(card) = &scene.creative.graphic {
                    c.text = card.title.clone();
                    c.style = "motion_card".into();
                    let mut spec = card.spec.clone();
                    let last = ((c.duration * fps).ceil() as u32).saturating_sub(1);
                    spec.entry_frames = spec.entry_frames.min(last);
                    c.graphic = Some(spec);
                }
                let settle = ((c.duration * fps).floor() as u32).clamp(1, 16);
                use keyframes::{EASE_OUT, Keyframe, LINEAR, Property};
                c.keyframes = vec![
                    Keyframe::new(
                        Property::Y,
                        0,
                        if scene.creative.motion == "pop" {
                            0.
                        } else {
                            100.
                        },
                        EASE_OUT,
                    ),
                    Keyframe::new(Property::Y, settle, 0., LINEAR),
                    Keyframe::new(
                        Property::Scale,
                        0,
                        if scene.creative.motion == "pop" {
                            0.6
                        } else {
                            0.9
                        },
                        EASE_OUT,
                    ),
                    Keyframe::new(Property::Scale, settle, 1., LINEAR),
                    Keyframe::new(Property::Opacity, 0, 0., EASE_OUT),
                    Keyframe::new(Property::Opacity, settle, 1., LINEAR),
                ];
                job_commit(
                    a,
                    "Motion",
                    Command::Add { clip: c },
                    if scene.creative.graphic.is_some() {
                        "Created editable data card from supplied values and Bézier keyframes"
                    } else {
                        "Animated graphic and six editable keyframes committed"
                    },
                )
                .await?;
            }
            job_event(a, "Motion", "done", "Editable motion keyframes committed").await;
            Ok::<(), String>(())
        }
    );
    cap_result?;
    motion_result?;
    job_event(
        a,
        "Colour",
        "editing",
        "Coordinating palette and accent colours",
    )
    .await;
    let cs = a
        .inner
        .lock()
        .await
        .p
        .clips
        .iter()
        .filter(|c| c.track == "Graphics")
        .cloned()
        .collect::<Vec<_>>();
    for mut c in cs {
        // Nonlegacy scenes may omit the default numbering sticker. Resolve
        // the original scene by frame start, not graphics-clip vector index.
        let start = (c.start * fps).round() as u32;
        let k = spans
            .iter()
            .position(|(s, len)| start >= *s && start < *s + *len)
            .ok_or("Graphic has no owning scene")?;
        c.color = plan.scenes[k].creative.accent.clone();
        job_commit(
            a,
            "Colour",
            Command::Update { clip: c },
            "Palette accent committed",
        )
        .await?;
    }
    job_event(a, "Colour", "done", "Palette reviewed").await;
    job_event(a, "Sound", "editing", "Inspecting local audio assets").await;
    let scene_starts = (0..plan.scenes.len())
        .map(|k| span(k).0)
        .collect::<Vec<_>>();
    let audio_clips = audio::plan_audio(&assigned_audio, duration, fps, &scene_starts);
    let mut synthesized=false;
    if video_montage&&assigned_audio.is_empty()&&shortform::scoped_sound_requested(&g.brief,g.scoped_sound_design){
        match add_scoped_sound_design(a).await{
            Ok(n)=>{synthesized=true;job_event(a,"Sound","done",&format!("Added {n} editable original non-musical accents/ambience layers at actual picture cuts.")).await;}
            Err(e)=>{if a.cancel.load(Ordering::SeqCst){return Err(e)}job_event(a,"Sound","waiting","Optional local sound design unavailable; retained the silent picture edit.").await;}
        }
    }else if video_montage&&g.scoped_sound_design&&!assigned_audio.is_empty(){job_event(a,"Sound","editing","Kept selected audio; optional original sound design not layered over it.").await;}
    if audio_clips.is_empty()&&!synthesized {
        job_event(
            a,
            "Sound",
            "waiting",
            "No selected audio; output will be silent",
        )
        .await;
    }
    for c in audio_clips {
        let message = format!("Placed imported audio on {} at {:.2}s", c.track, c.start);
        job_commit(a, "Sound", Command::Add { clip: c }, &message).await?;
    }
    job_event(a, "Sound", "done", "Audio pass complete").await;
    job_event(
        a,
        "QA",
        "validating",
        "Checking clip bounds and project structure",
    )
    .await;
    let i = a.inner.lock().await;
    i.p.validate()?;
    for track in ["Scenes", "Media"] {
        let mut spans =
            i.p.clips
                .iter()
                .filter(|c| c.track == track)
                .map(|c| {
                    (
                        (c.start * fps).round() as u32,
                        ((c.start + c.duration) * fps).round() as u32,
                    )
                })
                .collect::<Vec<_>>();
        spans.sort_unstable();
        let mut end = 0;
        for (start, next) in spans {
            if start != end || next <= start {
                return Err(format!("QA found a gap or overlap in {track}"));
            }
            end = next;
        }
        if end != total_frames {
            return Err(format!("QA found incomplete {track} coverage"));
        }
    }
    if photo_montage||video_montage {
        let mut media=i.p.clips.iter().filter(|c|c.track=="Media").collect::<Vec<_>>();
        media.sort_by(|a,b|a.start.total_cmp(&b.start));
        let expected=visuals.iter().map(|v|v.id.as_str()).collect::<std::collections::HashSet<_>>();
        let used=media.iter().map(|c|c.asset_id.as_str()).collect::<std::collections::HashSet<_>>();
        let exact_video_plan=if video_montage{
            let mut expected_clips=Vec::new();
            for (k,v) in visuals.iter().enumerate(){
                if let Some(pair)=video_closing_pair[k].as_ref(){
                    let mut t=spans[k].0;
                    for seg in pair{expected_clips.push((v.id.as_str(),t,seg.frames,seg.start));t+=seg.frames;}
                }else{expected_clips.push((v.id.as_str(),spans[k].0,spans[k].1,video_source_in[k]));}
            }
            media.len()==expected_clips.len()&&media.iter().zip(expected_clips).all(|(c,(id,start,n,source))|c.asset_id==id&&(c.start*fps-start as f64).abs()<1e-5&&(c.duration*fps-n as f64).abs()<1e-5&&(c.source_in*fps-source as f64).abs()<1e-5)
        }else{true};
        if used!=expected||!video_montage&&visuals.len()>1&&media.windows(2).any(|p|p[0].asset_id==p[1].asset_id)||!exact_video_plan{
            return Err("QA found missing, unselected, or repeated sourced visuals".into());
        }
    }
    let count = i.p.clips.len();
    let creative_project = i.p.clone();
    drop(i);
    let creative_report = creative_qa::assess(&creative_project);
    if video_montage{
        let weak=creative_project.clips.iter().filter(|c|c.track=="Media"&&c.effects.fit=="contain"&&local_fits.get(&c.asset_id).and_then(Option::as_ref).is_some_and(|(f,_)|f.cover_crop_pct>=45.)).count();
        if weak>0{job_event(a,"QA","done",&format!("Creative advisory: {weak} retained wide-source beat(s) may appear small on a phone; review the actual subject framing before publishing.")).await;}
        if shortform::scoped_sound_requested(&g.brief,true)&&!creative_project.clips.iter().any(|c|matches!(c.track.as_str(),"Voice"|"Music"|"SFX")){job_event(a,"QA","done","Creative advisory: this edit is silent; optional original non-musical sound design is available.").await;}
    }
    job_event(a,"QA","done",&creative_report.summary()).await;
    for advisory in creative_report.advisories().iter().take(3) {
        job_event(a,"QA","done",&format!("Creative advisory: {}",advisory.message)).await;
    }
    job_event(
        a,
        "QA",
        "done",
        &format!("Validated {count} clips and full scene/media frame coverage; export checks follow encoding"),
    )
    .await;
    job_event(
        a,
        "Director",
        "done",
        "Edit ready. Preview, adjust or export.",
    )
    .await;
    Ok(())
}
#[derive(Deserialize)]
struct StartExport {
    revision: u64,
    quality: String,
    #[serde(default="default_original_mode")]
    original_decoder:String,
}
fn default_original_mode()->String{"auto".into()}
fn spawn_encoder(
    root: &FsPath,
    out: &FsPath,
    project: &Project,
    width: u32,
    height: u32,
) -> Result<Encoder, ErrApi> {
    let mut cmd = Proc::new("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-framerate",
        &project.fps.to_string(),
        "-f",
        "image2pipe",
        "-vcodec",
        "mjpeg",
        "-i",
    ])
    .arg("pipe:0");
    let mut mix = vec![];
    let mut idx = 1;
    for c in &project.clips {
        if ["Voice", "Music", "SFX"].contains(&c.track.as_str()) && !c.asset_id.is_empty() {
            if let Some(asset) = project.assets.iter().find(|z| z.id == c.asset_id) {
                let name = asset
                    .url
                    .strip_prefix("/media/")
                    .ok_or_else(|| err("Invalid media reference"))?;
                if name.contains('/') || name.contains("..") {
                    return Err(err("Invalid media reference"));
                }
                cmd.arg("-i").arg(root.join("media").join(name));
                mix.push(audio::export_filter(c, idx));
                idx += 1;
            }
        }
    }
    cmd.args(["-map", "0:v:0"]);
    if !mix.is_empty() {
        let ins = (1..idx).map(|i| format!("[a{i}]")).collect::<String>();
        mix.push(format!(
            "{ins}amix=inputs={}:normalize=0,alimiter=limit=0.95:level=0:latency=1,apad[mix]",
            idx - 1
        ));
        cmd.args([
            "-filter_complex",
            &mix.join(";"),
            "-map",
            "[mix]",
            "-c:a",
            "aac",
            "-b:a",
            "160k",
        ]);
    } else {
        cmd.arg("-an");
    }
    cmd.args([
        "-filter_threads",
        "2",
        "-filter_complex_threads",
        "2",
        "-vf",
        &format!("scale={}:{}", width, height),
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "20",
        "-pix_fmt",
        "yuv420p",
        "-threads",
        "3",
        "-t",
        &project.duration.to_string(),
        "-movflags",
        "+faststart",
    ])
    .arg(out)
    .stdin(Stdio::piped())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|_| err("Could not start FFmpeg"))?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| err("Could not open encoder input"))?;
    Ok(Encoder {
        child,
        stdin: Some(stdin),
        next: 0,
    })
}

async fn start_export(State(a): State<App>, headers:HeaderMap, Json(x): Json<StartExport>) -> Api<Value> {
    if !["auto","browser","native"].contains(&x.original_decoder.as_str()){return Err(err("Unknown original decoder mode"))}
    let i = a.inner.lock().await;
    require_context(&i,&headers)?;
    if a.proxies.is_busy() || a.visual_inspector.is_busy() {
        return Err(conflict(
            "Finish or cancel video proxy / visual inspection before exporting",
        ));
    }
    if i.running || a.uploads.load(Ordering::SeqCst) != 0 || i.p.revision != x.revision {
        return Err(conflict("Wait for workers and refresh the project"));
    }
    if i.exports
        .values()
        .any(|x| ["frames", "encoding", "cancelling"].contains(&x.status.as_str()))
    {
        return Err(conflict("Another export is running"));
    }
    i.p.validate().map_err(err)?;
    let id = Uuid::new_v4().simple().to_string();
    let (width, height) = i.p.export_dimensions(&x.quality).ok_or_else(|| err("Unknown quality"))?;
    let expected = (i.p.duration * i.p.fps as f64).round() as u32;
    let p = i.p.clone();
    let project_id=i.active_id.clone();
    // Original-only presentation indexes are bounded local metadata. Reserve
    // the media operation while probing outside the editor state lock, then
    // recheck the exact snapshot before starting the encoder.
    a.uploads.fetch_add(1,Ordering::SeqCst);
    let timing_guard=UploadGuard(a.uploads.clone());
    drop(i);
    let video_timing=tokio::time::timeout(Duration::from_secs(45),proxy::export_video_timing(&a.root,&p,&x.original_decoder)).await
        .map_err(|_|err("Original video timing inspection exceeded 45 seconds"))?.map_err(err)?;
    let mut i=a.inner.lock().await;
    require_context(&i,&headers)?;
    if i.active_id!=project_id||i.p!=p||i.running||a.uploads.load(Ordering::SeqCst)!=1||a.proxies.is_busy()||a.visual_inspector.is_busy()
        ||i.exports.values().any(|x|["frames","encoding","cancelling"].contains(&x.status.as_str())){
        return Err(conflict("Project changed during original video timing inspection; export again"));
    }
    drop(timing_guard);
    let dir = a.root.join("frames").join(&id);
    std::fs::create_dir_all(&dir).map_err(err)?;
    let encoder = match spawn_encoder(&a.root, &dir.join("render.mp4"), &p, width, height) {
        Ok(e) => e,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e);
        }
    };
    let (cancel, _) = watch::channel(false);
    // Keep only the active job. Completed files remain on disk.
    i.exports.clear();
    i.exports.insert(
        id.clone(),
        Export {
            width,
            height,
            expected,
            creative: creative_qa::assess(&p),
            scheduled_audible_audio:p.clips.iter().any(|c| ["Voice","Music","SFX"].contains(&c.track.as_str()) && !c.asset_id.is_empty() && c.volume>0. && p.assets.iter().any(|a|a.id==c.asset_id&&a.kind=="audio")),
            duration_seconds:p.duration,
            status: "frames".into(),
            encoder: Arc::new(Mutex::new(encoder)),
            cancel,
            ack_cursor:Arc::new(AtomicUsize::new(0)),
            original:Arc::new(native_original::Context{project_id,project:p.clone(),direct_stream:native_original::direct_stream_requested(&x.original_decoder),sources:video_timing.clone(),cache:Arc::new(Mutex::new(native_original::Cache::default())),response_permit:Arc::new(tokio::sync::Semaphore::new(1))}),
        },
    );
    event(
        &mut i,
        "QA",
        "rendering",
        "Capturing and encoding composition frames",
        None,
    );
    let watch_app = a.clone();
    let watch_id = id.clone();
    tokio::spawn(async move {
        reap_abandoned_export(watch_app, watch_id).await;
    });
    Ok(Json(
        json!({"id":id,"project":p,"width":width,"height":height,"frames":expected,"video_timing":video_timing}),
    ))
}
// A browser tab may disappear without sending abort. Never leave a stalled
// child or an incomplete output running indefinitely. A live frame write or
// finalization holds the encoder lock, so the watchdog cannot interrupt it.
async fn reap_abandoned_export(a: App, id: String) {
    let mut previous = None;
    let mut idle = 0;
    loop {
        sleep(Duration::from_secs(30)).await;
        let Ok(job) = export_job(&a, &id).await else {
            return;
        };
        if !["frames", "encoding"].contains(&job.status.as_str()) {
            return;
        }
        let Ok(encoder) = job.encoder.try_lock() else {
            idle = 0;
            continue;
        };
        if previous == Some(encoder.next) {
            idle += 1;
        } else {
            idle = 0;
        }
        previous = Some(encoder.next);
        drop(encoder);
        if idle >= 4 {
            let _ = abort_export(State(a), Path(id)).await;
            return;
        }
    }
}
async fn export_job(a: &App, id: &str) -> Result<Export, ErrApi> {
    a.inner
        .lock()
        .await
        .exports
        .get(id)
        .cloned()
        .ok_or_else(|| err("Unknown export"))
}
fn validate_original_job(i:&Inner,headers:&HeaderMap,id:&str,r:&native_original::FrameRequest)->Result<Export,ErrApi>{
    let exp=i.exports.get(id).ok_or_else(||err("Unknown export"))?;
    let requested=headers.get("x-eg-project").and_then(|v|v.to_str().ok());
    if requested!=Some(exp.original.project_id.as_str())||i.active_id!=exp.original.project_id||i.p.revision!=exp.original.project.revision{
        return Err(conflict("Native source export project changed or missing"))
    }
    let next=exp.ack_cursor.load(Ordering::SeqCst);
    let output=r.output_frame as usize;
    if exp.status!="frames"||*exp.cancel.borrow()||r.output_frame>=exp.expected||output<next||output>next.saturating_add(1){
        return Err(conflict("Native frame is outside the active export window"))
    }
    Ok(exp.clone())
}
async fn original_frame(State(a):State<App>,Path(id):Path<String>,headers:HeaderMap,Json(r):Json<native_original::FrameRequest>)->Result<Response,ErrApi>{
    let exp={let i=a.inner.lock().await;validate_original_job(&i,&headers,&id,&r)?};
    let (asset_id,time)=native_original::clip_for_frame(&exp.original.project,&r).map_err(err)?;
    let timing=exp.original.sources.get(asset_id).ok_or_else(||err("Native source timing is unavailable"))?;
    let source=timing.native_source.as_ref().ok_or_else(||err("Original asset is not eligible for the native decoder"))?;
    let index=source.expected_index(time,&timing.pts).ok_or_else(||err("Native original presentation index is unavailable"))?;
    if r.expected_index!=index{return Err(err("Native original presentation index does not match the requested composition"))}
    let permit=exp.original.response_permit.clone().try_acquire_owned().map_err(|_|conflict("Native original frame response is already active"))?;
    let mut cache=exp.original.cache.try_lock().map_err(|_|conflict("Native original decoder is already active"))?;
    // Verify again before decode (a concurrent abort or submitted encoder frame
    // must not authorize a stale request), and before serving original pixels.
    {let i=a.inner.lock().await;validate_original_job(&i,&headers,&id,&r)?;}
    cache.reserve_request(&r,exp.ack_cursor.load(Ordering::SeqCst) as u32).map_err(err)?;
    let bytes=if let Some(end)=native_original::stream_clip_end(&exp.original.project,&r,source,&timing.pts,exp.original.direct_stream){
        cache.stream_frame(asset_id,source,index,end,exp.cancel.subscribe()).await.map_err(err)?
    }else{cache.frame(asset_id,source,index,exp.cancel.subscribe()).await.map_err(err)?};
    {let i=a.inner.lock().await;validate_original_job(&i,&headers,&id,&r)?;}
    let mut response=Response::new(Body::from(Bytes::from_owner(native_original::ResponseBytes{bytes,_permit:permit})));
    let h=response.headers_mut();
    h.insert(axum::http::header::CONTENT_TYPE,axum::http::HeaderValue::from_static("image/png"));
    h.insert(axum::http::header::CACHE_CONTROL,axum::http::HeaderValue::from_static("no-store"));
    for (key,value) in [("x-eg-source-index",index.to_string()),("x-eg-source-pts",timing.pts[index].to_string()),("x-eg-source-width",source.info.width.to_string()),("x-eg-source-height",source.info.height.to_string())]{
        h.insert(key,axum::http::HeaderValue::from_str(&value).map_err(err)?);
    }
    Ok(response)
}
async fn frame(
    State(a): State<App>,
    Path((id, n)): Path<(String, u32)>,
    bytes: Bytes,
) -> Api<Value> {
    if bytes.len() < 4
        || bytes.len() > 3_000_000
        || !bytes.starts_with(&[0xff, 0xd8])
        || !bytes.ends_with(&[0xff, 0xd9])
    {
        return Err(err("Expected JPEG frame"));
    }
    let exp = export_job(&a, &id).await?;
    let mut encoder = exp.encoder.lock().await;
    let mut rx = exp.cancel.subscribe();
    if *rx.borrow() || exp.status != "frames" || n != encoder.next || n >= exp.expected {
        return Err(conflict("Unexpected frame index or inactive export"));
    }
    let stdin = encoder
        .stdin
        .as_mut()
        .ok_or_else(|| conflict("Encoder input is closed"))?;
    let result = tokio::select! {
        _ = cancelled(&mut rx) => Err(conflict("Export cancelled")),
        r = tokio::time::timeout(Duration::from_secs(45), stdin.write_all(&bytes)) =>
            match r { Ok(Ok(())) => Ok(()), _ => Err(err("Encoder input failed or timed out")) }
    };
    if let Err(e) = result {
        // A partial write cannot be retried safely; abort the whole stream.
        exp.cancel.send_replace(true);
        encoder.stop().await;
        exp.original.cache.lock().await.clear().await;
        let _ = std::fs::remove_dir_all(a.root.join("frames").join(&id));
        if let Some(job) = a.inner.lock().await.exports.get_mut(&id) {
            job.status = "failed".into();
        }
        return Err(e);
    }
    encoder.next += 1;
    exp.ack_cursor.store(encoder.next as usize,Ordering::SeqCst);
    Ok(Json(json!({"next":encoder.next})))
}
async fn abort_export(State(a): State<App>, Path(id): Path<String>) -> Api<Value> {
    let exp = {
        let mut i = a.inner.lock().await;
        let job = i
            .exports
            .get_mut(&id)
            .ok_or_else(|| err("Unknown export"))?;
        if job.status == "done" {
            return Err(conflict("Export already completed"));
        }
        job.status = "cancelling".into();
        job.cancel.send_replace(true);
        job.clone()
    };
    let mut encoder = exp.encoder.lock().await;
    encoder.stop().await;
    exp.original.cache.lock().await.clear().await;
    let _ = std::fs::remove_dir_all(a.root.join("frames").join(&id));
    let mut i = a.inner.lock().await;
    if let Some(job) = i.exports.get_mut(&id) {
        job.status = "cancelled".into();
        event(
            &mut i,
            "QA",
            "cancelled",
            "Export cancelled; temporary output removed",
            None,
        );
    }
    Ok(Json(json!({"cancelled":true})))
}
async fn finish(State(a): State<App>, Path(id): Path<String>) -> Api<Value> {
    let exp = export_job(&a, &id).await?;
    let mut encoder = exp.encoder.lock().await;
    {
        let mut i = a.inner.lock().await;
        let job = i
            .exports
            .get_mut(&id)
            .ok_or_else(|| err("Unknown export"))?;
        if job.status != "frames" || encoder.next != exp.expected {
            return Err(conflict("Incomplete frame sequence"));
        }
        job.status = "encoding".into();
    }
    exp.original.cache.lock().await.clear().await;
    // EOF completes image2pipe. The encoder has already processed frames during capture.
    encoder.stdin.take();
    let mut rx = exp.cancel.subscribe();
    let completed = tokio::select! {
        _ = cancelled(&mut rx) => false,
        r = tokio::time::timeout(Duration::from_secs(600), encoder.child.wait()) =>
            matches!(r, Ok(Ok(status)) if status.success())
    };
    if !completed {
        encoder.stop().await;
    }
    let tmp = a.root.join("frames").join(&id).join("render.mp4");
    let out = a.root.join("exports").join(format!("{id}.mp4"));
    let probe = if completed && !*rx.borrow() {
        let mut cmd = Proc::new("ffprobe");
        cmd.args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,nb_frames",
            "-of",
            "json",
        ])
        .arg(&tmp)
        .kill_on_drop(true);
        tokio::select! {
            _ = cancelled(&mut rx) => None,
            result = tokio::time::timeout(Duration::from_secs(20), cmd.output()) => result.ok().and_then(Result::ok)
        }
    } else {
        None
    };
    let mut verified = probe
        .as_ref()
        .filter(|o| o.status.success())
        .and_then(|o| serde_json::from_slice::<Value>(&o.stdout).ok())
        .is_some_and(|v| {
            let s = &v["streams"][0];
            s["width"].as_u64() == Some(exp.width as u64)
                && s["height"].as_u64() == Some(exp.height as u64)
                && s["nb_frames"].as_str().and_then(|x| x.parse::<u32>().ok()) == Some(exp.expected)
        });
    let audit = if verified && !*rx.borrow() {
        tokio::select! {
            _ = cancelled(&mut rx) => None,
            result = quality::inspect(&tmp,exp.creative.dips()) => Some(result),
        }
    } else {
        None
    };
    if matches!(audit, Some(quality::VideoAudit::DecodeError)) {
        verified = false;
    }
    let audio_audit=if verified && !*rx.borrow(){
      tokio::select! {
        _ = cancelled(&mut rx) => None,
        result=quality::inspect_audio(&tmp,exp.scheduled_audible_audio,exp.duration_seconds)=>Some(result),
      }
    }else{None};
    let mut i = a.inner.lock().await;
    let job = i
        .exports
        .get_mut(&id)
        .ok_or_else(|| err("Unknown export"))?;
    let was_cancelled = *rx.borrow() || job.status == "cancelling";
    let credits = sources::credits(&i.p);
    let credits_path = a.root.join("exports").join(format!("{id}.credits.txt"));
    let mut credits_created = false;
    if verified && !was_cancelled {
        if let Some(text) = &credits {
            use std::io::Write;
            verified = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&credits_path)
                .and_then(|mut f| {
                    credits_created = true;
                    f.write_all(text.as_bytes())
                })
                .is_ok();
        }
    }
    verified = verified && !was_cancelled && std::fs::rename(&tmp, &out).is_ok();
    if !verified && credits_created {
        let _ = std::fs::remove_file(&credits_path);
    }
    let job = i
        .exports
        .get_mut(&id)
        .ok_or_else(|| err("Unknown export"))?;
    job.status = if verified {
        "done"
    } else if was_cancelled {
        "cancelled"
    } else {
        "failed"
    }
    .into();
    let _ = std::fs::remove_dir_all(a.root.join("frames").join(&id));
    if !verified {
        if was_cancelled {
            return Err(conflict("Export cancelled"));
        }
        event(
            &mut i,
            "QA",
            "failed",
            "Encoding, frame-count or decoded-video validation failed",
            None,
        );
        return Err(err(
            "Export failed encoding, frame-count or decoded-video validation",
        ));
    }
    event(
        &mut i,
        "QA",
        "done",
        &format!(
            "Export validated: {} frames at {}×{}",
            exp.expected, exp.width, exp.height
        ),
        None,
    );
    event(&mut i,"QA","done",&exp.creative.summary(),None);
    for advisory in exp.creative.advisories().iter().take(3) {
        event(&mut i,"QA","done",&format!("Creative advisory: {}",advisory.message),None);
    }
    let decoded_advisories = audit.as_ref().map(|r|r.creative_advisories()).unwrap_or_default();
    if let Some(report) = &audit {
        event(&mut i, "QA", "done", &report.summary(), None);
        for advisory in &decoded_advisories {
            event(&mut i,"QA","done",&format!("Decoded advisory: {advisory}"),None);
        }
    }
    let audio_advisories=audio_audit.as_ref().map(|r|r.advisories()).unwrap_or_default();
    if let Some(report)=&audio_audit {
      event(&mut i,"QA","done",&report.summary(),None);
      for advisory in &audio_advisories {event(&mut i,"QA","done",&format!("Audio advisory: {advisory}"),None);}
    }
    Ok(Json(
        json!({"audio_quality":audio_audit,"audio_advisories":audio_advisories,"url":format!("/exports/{id}.mp4"),"frames":exp.expected,"width":exp.width,"height":exp.height,"quality":audit,"creative_review":exp.creative,"decoded_advisories":decoded_advisories,"credits_url":credits_created.then(||format!("/exports/{id}.credits.txt"))}),
    ))
}
async fn video_proxy_status(State(a): State<App>) -> Api<Value> {
    let (id, assets) = {
        let i = a.inner.lock().await;
        (i.active_id.clone(), i.p.assets.clone())
    };
    let (busy, items) = a.proxies.statuses(&assets).await;
    Ok(Json(json!({"project_id":id,"items":items,"busy":busy})))
}
async fn start_video_proxy(
    State(a): State<App>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Api<Value> {
    let i = a.inner.lock().await;
    require_context(&i, &headers)?;
    if busy(&i) || a.uploads.load(Ordering::SeqCst) != 0 || a.visual_inspector.is_busy() {
        return Err(conflict(
            "Finish active jobs, inspection and imports before creating a proxy",
        ));
    }
    let asset =
        i.p.assets
            .iter()
            .find(|x| x.id == id && x.kind == "video")
            .ok_or_else(|| err("Unknown video asset"))?;
    let status = a.proxies.start(asset).await.map_err(err)?;
    Ok(Json(json!(status)))
}
async fn cancel_video_proxy(
    State(a): State<App>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Api<Value> {
    let i = a.inner.lock().await;
    require_context(&i, &headers)?;
    if !i.p.assets.iter().any(|x| x.id == id && x.kind == "video") {
        return Err(err("Unknown video asset"));
    }
    let status = a.proxies.cancel(&id).await.map_err(err)?;
    Ok(Json(json!(status)))
}
async fn inspect_visual_asset(
    State(a): State<App>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Api<Value> {
    let (asset, project_id, _lease) = {
        let i = a.inner.lock().await;
        require_context(&i, &headers)?;
        if busy(&i) || a.uploads.load(Ordering::SeqCst) != 0 || a.proxies.is_busy() {
            return Err(conflict(
                "Finish active jobs and imports before inspecting media",
            ));
        }
        let asset =
            i.p.assets
                .iter()
                .find(|x| x.id == id && ["image", "video"].contains(&x.kind.as_str()))
                .cloned()
                .ok_or_else(|| err("Unknown visual asset"))?;
        let lease = a.visual_inspector.try_begin().map_err(|e| conflict(&e))?;
        (asset, i.active_id.clone(), lease)
    };
    let (report, cached) = a
        .visual_inspector
        .inspect(&a.root, &asset)
        .await
        .map_err(err)?;
    let i = a.inner.lock().await;
    if i.active_id != project_id || !i.p.assets.iter().any(|x| x.id == id && x.url == asset.url) {
        return Err(conflict("Project or source changed; reopen its inspection"));
    }
    Ok(Json(json!({"report":report,"cached":cached})))
}
async fn audio_waveform(
    State(a): State<App>,
    Path(id): Path<String>,
    Query(q): Query<audio::WaveQuery>,
) -> Api<Value> {
    let asset = {
        let i = a.inner.lock().await;
        i.p.assets
            .iter()
            .find(|asset| asset.id == id && asset.kind == "audio")
            .cloned()
    }
    .ok_or_else(|| err("Unknown audio asset"))?;
    let peaks = audio::waveform(&a.root, &asset, q).await.map_err(err)?;
    Ok(Json(json!({"peaks":peaks})))
}
async fn audio_module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/audio.mjs"),
    )
}
async fn index() -> Html<&'static str> {
    Html(include_str!("../web/index.html"))
}
async fn css() -> impl IntoResponse {
    (
        [(axum::http::header::CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("../web/style.css"),
    )
}
async fn js() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/app.js"),
    )
}
async fn creative_qa_module() -> impl IntoResponse {
    ([(axum::http::header::CONTENT_TYPE, "application/javascript; charset=utf-8")],
    include_str!("../web/creative-qa.mjs"))
}
async fn motion_module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/motion.mjs"),
    )
}
async fn presentation_module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/presentation.mjs"),
    )
}
async fn diagram_module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/diagram.mjs"),
    )
}
async fn sports_module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/sports.mjs"),
    )
}
async fn graphics_module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/graphics.mjs"),
    )
}
async fn celebration_module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/celebration.mjs"),
    )
}
async fn effects_module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/effects.mjs"),
    )
}
async fn typography_module() -> impl IntoResponse {
    (
        [(axum::http::header::CONTENT_TYPE, "application/javascript")],
        include_str!("../web/typography.mjs"),
    )
}
async fn transitions_module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/transitions.mjs"),
    )
}
async fn presence_module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/presence.mjs"),
    )
}
async fn timeline_module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/timeline.mjs"),
    )
}
async fn export_pipeline_module() -> impl IntoResponse {
    ([(axum::http::header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../web/export-pipeline.mjs"))
}
async fn proxy_module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/proxy.mjs"),
    )
}
async fn visual_module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/visual.mjs"),
    )
}
#[tokio::main]
async fn main() {
    if std::env::args().any(|s| s == "--mcp") {
        mcp::serve().await;
        return;
    }
    // Reserve the port before any workspace initialization or cleanup. An
    // older same-port service may not implement the workspace lock yet.
    let port = std::env::var("EG_PORT")
        .unwrap_or("7878".into())
        .parse::<u16>()
        .expect("valid EG_PORT");
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("Port unavailable");
    let root = PathBuf::from(std::env::var("EG_DATA").unwrap_or(".edit-genjutsu".into()));
    // Keep the open file for the entire lifetime of the server.
    let _workspace_lock = workspace_lock::acquire(&root).unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(1);
    });
    for d in ["media", "frames", "exports", "proxies"] {
        std::fs::create_dir_all(root.join(d)).expect("Data directory")
    }
    let recovered = workspace_lock::cleanup_frames(&root);
    if recovered > 0 {
        eprintln!("Removed {recovered} abandoned frame-job scratch directories");
    }
    let (active_id, saved) = projects::open(&root).expect("Could not open saved workspace");
    let a = App {
        inner: Arc::new(Mutex::new(Inner {
            p: saved.project,
            active_id,
            label: saved.label,
            events: vec![],
            seq: 0,
            history: saved.history,
            redo: saved.redo,
            running: false,
            exports: HashMap::new(),
        })),
        root: Arc::new(root.clone()),
        token: Arc::new(Uuid::new_v4().to_string()),
        cancel: Arc::new(AtomicBool::new(false)),
        uploads: Arc::new(AtomicUsize::new(0)),
        proxies: Arc::new(proxy::Manager::new(&root)),
        visual_inspector: Arc::new(visual::Inspector::new()),
        sources: Arc::new(sources::Manager::new()),
        stock_video: Arc::new(stock_video::Manager::new()),
        voiceover: Arc::new(voiceover::Manager::new()),
        topic_research:Arc::new(topic_research::Manager::new()),
    };
    let app = Router::new()
        .route("/", get(index))
        .route("/style.css", get(css))
        .route("/app.js", get(js))
        .route("/creative-qa.mjs", get(creative_qa_module))
        .route("/creative-repair.mjs", get(creative_repair::module))
        .route("/api/creative-repair/preview", post(creative_repair::preview))
        .route("/api/creative-repair/apply", post(creative_repair::apply))
        .route("/api/creative-repair/apply-motion", post(creative_repair::apply_motion))
        .route("/motion.mjs", get(motion_module))
        .route("/effects.mjs", get(effects_module))
        .route("/graphics.mjs", get(graphics_module))
        .route("/celebration.mjs", get(celebration_module))
        .route("/sports.mjs", get(sports_module))
        .route("/diagram.mjs", get(diagram_module))
        .route("/presentation.mjs", get(presentation_module))
        .route("/transitions.mjs", get(transitions_module))
        .route("/typography.mjs", get(typography_module))
        .route("/presence.mjs", get(presence_module))
        .route("/timeline.mjs", get(timeline_module))
        .route("/audio.mjs", get(audio_module))
        .route("/voiceover.mjs", get(voiceover::module))
        .route("/proxy.mjs", get(proxy_module))
        .route("/export-pipeline.mjs", get(export_pipeline_module))
        .route("/visual.mjs", get(visual_module))
        .route("/api/visual/{id}/inspect", post(inspect_visual_asset))
        .route("/sources.mjs", get(sources::module))
        .route("/youtube.mjs", get(youtube::module))
        .route("/api/sources/youtube", post(youtube::search))
        .route("/reference-edit.mjs",get(reference_js_module))
        .route("/api/reference/analyze",post(reference_preview).layer(DefaultBodyLimit::max(4096)))
        .route("/fact-card.mjs", get(fact_card_js_module))
        .route("/topic-research.mjs", get(topic_research_js_module))
        .route("/data-story.mjs", get(data_story_js_module))
        .route("/data-story-images.mjs", get(data_story_images_js_module))
        .route("/research-comparison.mjs", get(research_comparison_js_module))
        .route("/api/topic-research/search", post(topic_research::search).layer(DefaultBodyLimit::max(4096)))
        .route("/api/topic-research/resolve", post(topic_research::resolve).layer(DefaultBodyLimit::max(4096)))
        .route("/api/research-comparison/research", post(topic_research::research_comparison).layer(DefaultBodyLimit::max(4096)))
        .route("/skills.mjs", get(skill_js_module))
        .route("/api/skills", get(skill_library::list))
        .route("/api/skills/detail", post(skill_library::detail))
        .route("/api/skills/delete", post(skill_library::delete))
        .route("/api/skills/import", post(skill_library::import).layer(DefaultBodyLimit::max(512 * 1024)))
        .route("/api/skills/import-zip", post(skill_library::import_zip).layer(DefaultBodyLimit::max(12 * 1024 * 1024)))
        .route("/api/sources/search", post(sources::search))
        .route("/api/sources/import", post(sources::import))
        .route("/api/stock-video/search", post(stock_video::search))
        .route("/sports-research.mjs", get(efhub_research::module))
        .route("/sports-capture.mjs", get(efhub_capture::module))
        .route(
            "/api/sports-capture/efhub",
            post(efhub_capture::capture).layer(DefaultBodyLimit::max(65536)),
        )
        .route(
            "/api/sports-capture/cancel",
            post(efhub_capture::cancel_endpoint).layer(DefaultBodyLimit::max(1024)),
        )
        .route("/api/sports-research/efhub", post(efhub_research::research_endpoint))
        .route("/api/sports-research/cancel", post(efhub_research::cancel_endpoint))
        .route("/api/stock-video/import", post(stock_video::import))
        .route("/api/video/proxies", get(video_proxy_status))
        .route("/api/video/{id}/proxy", post(start_video_proxy))
        .route("/api/video/{id}/proxy/cancel", post(cancel_video_proxy))
        .route("/api/audio/{id}/waveform", get(audio_waveform))
        .route("/api/voiceover", post(voiceover::generate).layer(DefaultBodyLimit::max(4096)))
        .route("/api/voiceover/cancel", post(voiceover::cancel).layer(DefaultBodyLimit::max(4096)))
        .route("/api/voiceover/scenes", post(voiceover::narrate_scenes).layer(DefaultBodyLimit::max(1024)))
        .route("/api/voiceover/progress", post(voiceover::progress).layer(DefaultBodyLimit::max(1024)))
        .route("/api/projects", get(project_list).post(create_project))
        .route("/api/projects/open", post(open_project))
        .route("/api/session", get(info))
        .route("/api/state", get(snapshot))
        .route("/api/edit", post(edit))
        .route("/api/agent-edit", post(agent_edit))
        .route("/api/agent-export", post(agent_export))
        .route("/api/history/{dir}", post(undo))
        .route(
            "/api/upload",
            post(upload).layer(DefaultBodyLimit::max(200 * 1024 * 1024)),
        )
        .route("/api/generate", post(generate))
        .route("/api/revise", post(revise))
        .route("/api/cancel", post(cancel))
        .route("/api/export", post(start_export))
        .route(
            "/api/export/{id}/frame/{n}",
            post(frame).layer(DefaultBodyLimit::max(3_000_000)),
        )
        .route("/api/export/{id}/original-frame", post(original_frame).layer(DefaultBodyLimit::max(4096)))
        .route("/api/export/{id}/finish", post(finish))
        .route("/api/export/{id}/abort", post(abort_export))
        .nest_service("/media", ServeDir::new(root.join("media")))
        .nest_service("/proxies", ServeDir::new(root.join("proxies")))
        .nest_service("/exports", ServeDir::new(root.join("exports")))
        .layer(middleware::from_fn_with_state(a.clone(), gate))
        .with_state(a);
    println!("Edit Genjutsu: http://127.0.0.1:{port}");
    axum::serve(listener, app).await.unwrap()
}
