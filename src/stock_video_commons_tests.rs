//! Independent, synthetic Commons video handler tests. No live API, network
//! media or real source claims: the transport fixture serves generated VP8.
use super::*;
use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize},
    },
};

struct TempRoot(PathBuf);
impl TempRoot {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("eg-commons-video-test-{}", Uuid::new_v4()));
        fs::create_dir_all(p.join("media")).unwrap();
        Self(p)
    }
}
impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn test_app(root: &Path) -> (App, String, u64) {
    let (active, saved) = crate::projects::open(root).unwrap();
    let revision = saved.project.revision;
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
            exports: HashMap::new(),
        })),
        root: Arc::new(root.to_path_buf()),
        token: Arc::new("synthetic-fixture".into()),
        cancel: Arc::new(AtomicBool::new(false)),
        uploads: Arc::new(AtomicUsize::new(0)),
        proxies: Arc::new(crate::proxy::Manager::new(root)),
        visual_inspector: Arc::new(crate::visual::Inspector::new()),
        sources: Arc::new(sources::Manager::new()),
        stock_video: Arc::new(Manager::new()),
        voiceover: Arc::new(crate::voiceover::Manager::new()),
        topic_research: Arc::new(crate::topic_research::Manager::new()),
    };
    (a, active, revision)
}

fn sha1(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
}

// Exact audited GetID3 name/value structure. Titles, page IDs and file
// metadata are fictional; bytes are from the generated local fixture.
fn page(page_id: u64, bytes: &[u8]) -> Value {
    let size = bytes.len();
    let title = format!("Synthetic clip {page_id}.webm");
    let filename = title.replace(' ', "_");
    let track = json!([
        {"name":"dataformat","value":"vp8"},{"name":"default","value":true},
        {"name":"resolution_x","value":320},{"name":"resolution_y","value":180},
        {"name":"display_unit","value":"Display Aspect Ratio"},
        {"name":"display_x","value":320},{"name":"display_y","value":180}
    ]);
    let video = json!([
        {"name":"dataformat","value":"vp8"},
        {"name":"resolution_x","value":320},{"name":"resolution_y","value":180},
        {"name":"display_unit","value":"Display Aspect Ratio"},
        {"name":"display_x","value":320},{"name":"display_y","value":180},
        {"name":"streams","value":[{"name":0,"value":track}]},
        {"name":"bitrate","value":size * 4}
    ]);
    let metadata = json!([
        {"name":"GETID3_VERSION","value":"1.9.6-20130603"},
        {"name":"filesize","value":size},
        {"name":"avdataoffset","value":0},
        {"name":"avdataend","value":size},
        {"name":"fileformat","value":"matroska"},
        {"name":"video","value":video},
        {"name":"encoding","value":"UTF-8"},
        {"name":"mime_type","value":"video/webm"},
        {"name":"playtime_seconds","value":2.0},
        {"name":"bitrate","value":size * 4},
        {"name":"playtime_string","value":"0:02"},
        {"name":"version","value":2}
    ]);
    let rights = json!({
        "Artist":{"value":"Synthetic fixture author","source":"commons-desc-page"},
        "LicenseShortName":{"value":"CC BY 3.0","source":"commons-desc-page"},
        "LicenseUrl":{"value":"https://creativecommons.org/licenses/by/3.0","source":"commons-desc-page"},
        "AttributionRequired":{"value":"true","source":"commons-desc-page"},
        "Copyrighted":{"value":"True","source":"commons-desc-page"},
        "Restrictions":{"value":"","source":"commons-desc-page"}
    });
    let info = json!({
        "size": size, "width": 320, "height": 180, "duration": 2.0,
        "url": format!("https://upload.wikimedia.org/wikipedia/commons/c/c4/{filename}?utm_source=synthetic"),
        "descriptionurl": format!("https://commons.wikimedia.org/wiki/File:{filename}"),
        "sha1": sha1(bytes), "mime": "video/webm", "mediatype": "VIDEO",
        "metadata": metadata, "extmetadata": rights
    });
    json!({
        "pageid": page_id, "ns": 6, "title": format!("File:{title}"),
        "imagerepository": "local", "index": page_id, "imageinfo": [info]
    })
}

fn response(pages: Vec<Value>) -> Value {
    json!({"batchcomplete":true,"query":{"pages":pages}})
}
fn media_map(items: &[(u64, &[u8])]) -> HashMap<String, Vec<u8>> {
    items
        .iter()
        .map(|(id, bytes)| (format!("commons-video:{id}"), bytes.to_vec()))
        .collect()
}

async fn fixture_bytes(root: &Path, audio: bool) -> Vec<u8> {
    // Test media is outside the application's media directory, so failed
    // imports can assert there are literally no staged files or markers.
    let path = root.join(if audio { "audio-input.webm" } else { "silent-input.webm" });
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-v", "error", "-nostdin", "-f", "lavfi", "-i",
        "testsrc2=s=320x180:r=24:d=2",
    ]);
    if audio {
        cmd.args([
            "-f", "lavfi", "-i", "anullsrc=r=48000:cl=mono",
            "-shortest", "-c:a", "libopus",
        ]);
    } else {
        cmd.arg("-an");
    }
    assert!(
        cmd.args([
            "-c:v", "libvpx", "-threads", "1", "-pix_fmt", "yuv420p",
            "-vf", "setsar=1", "-deadline", "realtime", "-cpu-used", "8",
            "-t", "2",
        ])
        .arg(&path)
        .status()
        .await
        .unwrap()
        .success(),
        "synthetic VP8 fixture could not be encoded"
    );
    let bytes = fs::read(path).unwrap();
    assert!(webm_header(&bytes));
    bytes
}

async fn set_fixture(a: &App, meta: Value, bytes: HashMap<String, Vec<u8>>) {
    *a.stock_video.fixture.lock().await = Some((meta, bytes));
}

async fn find(a: &App, active: &str, revision: u64) -> Value {
    let Json(result) = search(
        State(a.clone()),
        HeaderMap::new(),
        Json(SearchRequest {
            query: "synthetic public fixture".into(),
            provider: Provider::CommonsVideo,
            project_id: active.into(),
            revision,
            target_duration: Some(15.),
            commons_page_ids: None,
        }),
    )
    .await
    .unwrap();
    assert_eq!(result["discovery"], "Wikimedia Commons videos");
    // Only reviewed provenance/opaque identifiers are visible to the UI.
    let text = result.to_string();
    assert!(!text.contains("upload.wikimedia.org"));
    assert!(!text.contains("\"sha1\""));
    assert!(!text.contains("utm_source"));
    assert!(result["search_id"].as_str().is_some_and(crate::proxy::valid_id));
    for c in result["candidates"].as_array().unwrap() {
        assert!(c["id"].as_str().is_some_and(crate::proxy::valid_id));
    }
    result
}
fn request(result: &Value, active: &str, revision: u64, ids: Vec<String>) -> ImportRequest {
    ImportRequest {
        search_id: result["search_id"].as_str().unwrap().into(),
        ids,
        project_id: active.into(),
        revision,
    }
}
fn ids(result: &Value) -> Vec<String> {
    result["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().into())
        .collect()
}
async fn rejected(a: &App, req: ImportRequest, message: &str) {
    let err = import(State(a.clone()), HeaderMap::new(), Json(req))
        .await
        .expect_err("synthetic invalid Commons import unexpectedly succeeded");
    assert!(
        err.1.0["error"].as_str().unwrap_or("").contains(message),
        "unexpected rejection: {:?}", err
    );
}
async fn assert_untouched(a: &App, active: &str, revision: u64) {
    assert_eq!(a.uploads.load(Ordering::SeqCst), 0);
    assert_eq!(fs::read_dir(a.root.join("media")).unwrap().count(), 0);
    assert_eq!(sources::web_disk(&a.root).unwrap(), 0);
    let saved = crate::projects::load(&a.root, active).unwrap();
    assert_eq!(saved.project.revision, revision);
    assert!(saved.project.assets.is_empty());
    assert!(saved.history.is_empty() && saved.redo.is_empty());
    let i = a.inner.lock().await;
    assert_eq!(i.p.revision, revision);
    assert!(i.p.assets.is_empty() && i.history.is_empty() && i.redo.is_empty());
}

#[tokio::test]
async fn commons_handlers_verify_recheck_bytes_audio_and_atomic_rollback() {
    let tmp = TempRoot::new();
    let (a, active, revision) = test_app(&tmp.0);
    let silent = fixture_bytes(&tmp.0, false).await;
    let audio = fixture_bytes(&tmp.0, true).await;
    let good = page(901, &silent);
    // A lying metadata response claims a VP8-only stream but authenticates
    // an actual VP8+Opus file; independent decoding must reject the audio.
    let lying_audio = page(902, &audio);
    let both = response(vec![good.clone(), lying_audio.clone()]);
    let one = response(vec![good.clone()]);

    // One-shot opaque scope: duplicate/stale IDs cannot reach file import.
    set_fixture(&a, one.clone(), media_map(&[(901, &silent)])).await;
    let result = find(&a, &active, revision).await;
    let chosen = ids(&result);
    assert_eq!(chosen.len(), 1);
    assert_eq!(result["recommended_ids"], json!(chosen));
    rejected(&a, request(&result, &active, revision, vec![chosen[0].clone(), chosen[0].clone()]), "Duplicate").await;
    // Failed selection consumes cache, even with a once-valid ID.
    rejected(&a, request(&result, &active, revision, chosen), "Search stock footage again").await;
    assert_untouched(&a, &active, revision).await;

    let result = find(&a, &active, revision).await;
    rejected(&a, request(&result, &active, revision, vec!["f".repeat(32)]), "Unknown stock candidate").await;
    assert_untouched(&a, &active, revision).await;

    let result = find(&a, &active, revision).await;
    rejected(&a, request(&result, &active, revision + 1, ids(&result)), "expired or invalid").await;
    assert_untouched(&a, &active, revision).await;

    let result = find(&a, &active, revision).await;
    rejected(&a, request(&result, &"e".repeat(32), revision, ids(&result)), "expired or invalid").await;
    assert_untouched(&a, &active, revision).await;

    let result = find(&a, &active, revision).await;
    a.stock_video.search.lock().await.as_mut().unwrap().created = Instant::now() - Duration::from_secs(601);
    rejected(&a, request(&result, &active, revision, ids(&result)), "expired or invalid").await;
    assert_untouched(&a, &active, revision).await;

    // Recheck all selected metadata BEFORE fetching any bytes. Only the
    // second admitted page changes, and our media map is deliberately
    // empty: a regression fetching the first file early gets a different
    // rejection ("Unknown fixture bytes"), failing the exact assertion.
    set_fixture(&a, both.clone(), HashMap::new()).await;
    let result = find(&a, &active, revision).await;
    assert_eq!(ids(&result).len(), 2);
    let mut changed = both.clone();
    changed["query"]["pages"][1]["imageinfo"][0]["extmetadata"]["Artist"]["value"] = json!("Changed synthetic author");
    set_fixture(&a, changed, HashMap::new()).await;
    rejected(&a, request(&result, &active, revision, ids(&result)), "metadata changed").await;
    assert_untouched(&a, &active, revision).await;

    // Correct length and WebM header, wrong SHA-1.
    let mut bad_digest = silent.clone();
    let last = bad_digest.len() - 1;
    bad_digest[last] ^= 1;
    assert!(webm_header(&bad_digest) && bad_digest.len() == silent.len());
    set_fixture(&a, one.clone(), media_map(&[(901, &bad_digest)])).await;
    let result = find(&a, &active, revision).await;
    rejected(&a, request(&result, &active, revision, ids(&result)), "differs from verified metadata").await;
    assert_untouched(&a, &active, revision).await;

    // Truncated file cannot match exact published length.
    set_fixture(&a, one.clone(), media_map(&[(901, &silent[..silent.len()-1])])).await;
    let result = find(&a, &active, revision).await;
    rejected(&a, request(&result, &active, revision, ids(&result)), "differs from verified metadata").await;
    assert_untouched(&a, &active, revision).await;

    // Metadata contains audio => excluded before any file is fetched.
    let mut declared_audio = lying_audio.clone();
    declared_audio["imageinfo"][0]["metadata"].as_array_mut().unwrap().push(
        json!({"name":"audio","value":[{"name":"dataformat","value":"opus"}]})
    );
    set_fixture(&a, response(vec![declared_audio]), HashMap::new()).await;
    let result = find(&a, &active, revision).await;
    assert!(ids(&result).is_empty());
    assert_untouched(&a, &active, revision).await;

    // First selected original successfully validates; second contains audio
    // despite the metadata/hash being internally consistent. Both staged
    // originals and accounting markers must roll back, not just the second.
    set_fixture(&a, both, media_map(&[(901, &silent), (902, &audio)])).await;
    let result = find(&a, &active, revision).await;
    let chosen = ids(&result);
    assert_eq!(chosen.len(), 2);
    assert_eq!(result["candidates"][0]["source"]["source_id"], "commons-video:901");
    rejected(&a, request(&result, &active, revision, chosen), "exactly one stream and no audio").await;
    assert_untouched(&a, &active, revision).await;

    // Successful import retains original bytes, exact provenance and one
    // atomic durable revision, not a transcode or partial metadata result.
    set_fixture(&a, one.clone(), media_map(&[(901, &silent)])).await;
    let result = find(&a, &active, revision).await;
    let chosen = ids(&result);
    let Json(imported) = import(State(a.clone()), HeaderMap::new(), Json(request(&result, &active, revision, chosen.clone())))
        .await.unwrap();
    assert_eq!(imported["revision"], revision + 1);
    assert_eq!(a.uploads.load(Ordering::SeqCst), 0);
    let saved = crate::projects::load(&a.root, &active).unwrap();
    assert_eq!(saved.project.revision, revision + 1);
    assert_eq!(saved.project.assets.len(), 1);
    assert_eq!(saved.history.len(), 1);
    assert!(saved.history[0].assets.is_empty() && saved.redo.is_empty());
    let asset = &saved.project.assets[0];
    assert_eq!(asset.kind, "video");
    assert_eq!(asset.url, format!("/media/{}.webm",asset.id));
    assert!((asset.duration - 2.).abs() < 0.05);
    assert_eq!(fs::read(a.root.join(asset.url.trim_start_matches('/'))).unwrap(), silent);
    assert_eq!(sources::web_disk(&a.root).unwrap(), silent.len() as u64);
    assert_eq!(fs::read_dir(a.root.join("media")).unwrap().count(), 2);
    let src = asset.source.as_ref().unwrap();
    assert_eq!(src.source_id, "commons-video:901");
    assert_eq!(src.author, "Synthetic fixture author");
    assert_eq!(src.license, "CC BY 3.0");
    assert_eq!(src.license_url, "https://creativecommons.org/licenses/by/3.0/");
    assert_eq!(src.page, "https://commons.wikimedia.org/wiki/File:Synthetic_clip_901.webm");
    let mut p = saved.project.clone();
    let mut c = crate::model::Clip::new("Media", 0., 1., "");
    c.asset_id = asset.id.clone();
    p.clips.push(c);
    let credits = sources::credits(&p).unwrap();
    assert!(credits.contains("Synthetic fixture author"));
    assert!(credits.contains(&src.license_url));
    assert!(credits.contains(&src.page));

    // Previously consumed result and fresh search of the same imported
    // source cannot duplicate an existing durable video.
    rejected(&a, request(&result, &active, revision + 1, chosen), "Search stock footage again").await;
    let result = find(&a, &active, revision + 1).await;
    assert!(ids(&result).is_empty());
    let after = crate::projects::load(&a.root, &active).unwrap();
    assert_eq!(after.project.revision, revision + 1);
    assert_eq!(after.project.assets, saved.project.assets);
    assert_eq!(a.uploads.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn commons_known_catalog_lookup_exact_order_and_fail_closed() {
    let tmp=TempRoot::new();
    let (a,active,revision)=test_app(&tmp.0);
    // Metadata-only fixtures; the empty byte map ensures lookup never
    // fetches or stages any video. No network requests are made.
    let first=page(801,&[1;1024]);
    let second=page(802,&[2;1024]);
    let both=response(vec![first.clone(),second.clone()]);
    let lookup=|provider,page_ids|SearchRequest{
        query:"local manual catalog topic".into(),provider,project_id:active.clone(),revision,
        target_duration:Some(15.),commons_page_ids:Some(page_ids),
    };
    set_fixture(&a,both.clone(),HashMap::new()).await;
    let Json(result)=search(State(a.clone()),HeaderMap::new(),Json(lookup(Provider::CommonsVideo,vec![802,801]))).await.unwrap();
    assert_eq!(result["discovery"],"Wikimedia Commons manual catalog lookup");
    assert_eq!(result["candidates"][0]["source"]["source_id"],"commons-video:802");
    assert_eq!(result["candidates"][1]["source"]["source_id"],"commons-video:801");
    assert_eq!(result["recommended_ids"],json!(ids(&result)));
    assert!(!result.to_string().contains("upload.wikimedia.org"));
    assert!(!result.to_string().contains("\"sha1\""));
    assert_untouched(&a,&active,revision).await;

    // Every invalid exact lookup invalidates the previous same-project
    // review, leaving no actionable cache or partial match.
    for (provider,page_ids) in [
        (Provider::Pexels,vec![801]),(Provider::CommonsVideo,vec![]),
        (Provider::CommonsVideo,vec![0]),(Provider::CommonsVideo,vec![801,801]),
        (Provider::CommonsVideo,vec![801,802,803,804]),
        (Provider::CommonsVideo,vec![u64::MAX]),
    ] {
        set_fixture(&a,both.clone(),HashMap::new()).await;
        let prior=find(&a,&active,revision).await;
        assert!(!ids(&prior).is_empty());
        assert!(search(State(a.clone()),HeaderMap::new(),Json(lookup(provider,page_ids))).await.is_err());
        assert!(a.stock_video.search.lock().await.is_none());
        rejected(&a,request(&prior,&active,revision,ids(&prior)),"Search stock footage again").await;
    }

    // Missing, wrong, duplicate or ineligible raw pages are not accepted
    // as a partial result. Even an ineligible extra page is rejected.
    let mut ineligible=second.clone();
    ineligible["imageinfo"][0]["mime"]=json!("video/mp4");
    let mut ineligible_extra=page(803,&[3;1024]);
    ineligible_extra["imageinfo"][0]["mime"]=json!("video/mp4");
    for bad in [
        response(vec![first.clone()]),
        response(vec![first.clone(),page(803,&[3;1024])]),
        response(vec![first.clone(),first.clone()]),
        response(vec![first.clone(),ineligible]),
        response(vec![first.clone(),second.clone(),ineligible_extra]),
    ]{
        set_fixture(&a,both.clone(),HashMap::new()).await;
        let prior=find(&a,&active,revision).await;
        set_fixture(&a,bad,HashMap::new()).await;
        assert!(search(State(a.clone()),HeaderMap::new(),Json(lookup(Provider::CommonsVideo,vec![801,802]))).await.is_err());
        assert!(a.stock_video.search.lock().await.is_none());
        rejected(&a,request(&prior,&active,revision,ids(&prior)),"Search stock footage again").await;
        assert_untouched(&a,&active,revision).await;
    }
    set_fixture(&a,both.clone(),HashMap::new()).await;
    let Json(result)=search(State(a.clone()),HeaderMap::new(),Json(lookup(Provider::CommonsVideo,vec![802,801]))).await.unwrap();
    let mut changed=both;
    changed["query"]["pages"][1]["imageinfo"][0]["extmetadata"]["Artist"]["value"]=json!("Changed synthetic author");
    set_fixture(&a,changed,HashMap::new()).await;
    rejected(&a,request(&result,&active,revision,ids(&result)),"metadata changed").await;
    assert!(a.stock_video.search.lock().await.is_none());
    assert_untouched(&a,&active,revision).await;
}
