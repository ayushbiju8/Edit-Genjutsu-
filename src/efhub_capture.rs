//! Explicit optional local browser capture of intact public EFHub context.
//! No artwork extraction, model input, alternate endpoint or claimed licence.
use crate::model::Asset;
use crate::sports::{SportsCard, SportsDataset};
use crate::{Api, App, UploadGuard, busy, conflict, err, event, require_context, save_current};
use axum::{Json, extract::State, http::HeaderMap, response::IntoResponse};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{LazyLock, atomic::Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::{Mutex, watch},
    time::timeout,
};
use uuid::Uuid;
const MAX_BYTES: u64 = 5 * 1024 * 1024;
const WIDTH: u32 = 1440;
const HEIGHT: u32 = 1080;
const MAX_CARDS: usize = 7;
const TOTAL: Duration = Duration::from_secs(300);
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DisplayCondition {
    BaseVerified,
    SmartVerified,
    BoostedObserved,
    UncertainObserved,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub player_id: String,
    pub source_url: String,
    pub captured_unix_secs: u64,
    pub card_sha256: String,
    pub sha256: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub display_condition: DisplayCondition,
    pub display_ovr: u16,
    pub display_role: String,
    pub display_stat_label: String,
    pub display_stat_value: u16,
    pub display_stat_bonus: u16,
    pub boosters_on: u8,
    pub boosters_off: u8,
    pub manager_70: bool,
    pub skill_fx_off: bool,
    pub zero_progression: bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub trained:Option<crate::sports_build::TrainedSnapshot>,
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
pub fn digest(bytes: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}
pub fn card_digest(card: &SportsCard) -> String {
    digest(&serde_json::to_vec(card).expect("bounded serializable sports card"))
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 20
        && !id.starts_with('0')
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u64>().is_ok()
}
fn sha(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
impl Provenance {
    pub fn label(&self) -> &'static str {
        match self.display_condition {
            DisplayCondition::SmartVerified => "EFHub Smart display · Smart overlay",
            DisplayCondition::BaseVerified => "EFHub display: base · overlay: base",
            DisplayCondition::BoostedObserved => "EFHub display: boosted · overlay: base",
            DisplayCondition::UncertainObserved => "EFHub display: uncertain · overlay: base",
        }
    }
    pub fn validate_asset(&self, a: &Asset) -> Result<(), String> {
        if a.kind != "image"
            || a.source.is_some()
            || a.voiceover.is_some()
            || !crate::proxy::valid_id(&a.id)
            || a.url != format!("/media/{}.jpg", a.id)
            || a.duration != 0.
            || !valid_id(&self.player_id)
            || self.source_url != format!("https://efhub.com/players/{}", self.player_id)
            || self.captured_unix_secs == 0
            || !sha(&self.card_sha256)
            || !sha(&self.sha256)
            || self.width != WIDTH
            || self.height != HEIGHT
            || self.bytes == 0
            || self.bytes > MAX_BYTES
            || !(1..=150).contains(&self.display_ovr)
            || ![
                "GK", "CB", "LB", "RB", "DMF", "CMF", "AMF", "LMF", "RMF", "LWF", "RWF", "SS", "CF",
            ]
            .contains(&self.display_role.as_str())
            || !STAT_LABELS
                .iter()
                .any(|(_, v)| *v == self.display_stat_label)
            || self.display_stat_value > 150
            || self.display_stat_bonus > 99
            || if self.display_condition==DisplayCondition::SmartVerified {
                self.zero_progression || self.trained.as_ref().is_none_or(|b| b.player_id!=self.player_id || b.source_url!=self.source_url || b.display_ovr!=self.display_ovr || b.capture_sha256.as_ref()!=Some(&self.sha256) || b.points_used==0 || b.points_used!=b.points_total)
            }else{self.trained.is_some() || self.boosters_on as u16+self.boosters_off as u16!=2 || !self.zero_progression}
            || (self.display_condition == DisplayCondition::BaseVerified
                && (self.boosters_on != 0
                    || !self.manager_70
                    || !self.skill_fx_off
                    || self.display_stat_bonus != 0))
        {
            return Err("Invalid full EFHub contextual capture provenance".into());
        }
        Ok(())
    }
    pub fn matches_card(&self, c: &SportsCard) -> bool {
        self.player_id == c.efhub_id
            && self.source_url == c.url
            && self.card_sha256 == card_digest(c)
    }
}
const STAT_LABELS: [(&str, &str); 26] = [
    ("attacking_awareness", "Attacking Awareness"),
    ("ball_control", "Ball Control"),
    ("dribbling", "Dribbling"),
    ("tight_possession", "Tight Possession"),
    ("low_pass", "Low Pass"),
    ("lofted_pass", "Lofted Pass"),
    ("finishing", "Finishing"),
    ("heading", "Heading"),
    ("set_piece_taking", "Set Piece Taking"),
    ("curl", "Curl"),
    ("defensive_awareness", "Defensive Awareness"),
    ("defensive_engagement", "Defensive Engagement"),
    ("tackling", "Tackling"),
    ("aggression", "Aggression"),
    ("gk_awareness", "GK Awareness"),
    ("gk_catching", "GK Catching"),
    ("gk_parrying", "GK Parrying"),
    ("gk_reflexes", "GK Reflexes"),
    ("gk_reach", "GK Reach"),
    ("speed", "Speed"),
    ("acceleration", "Acceleration"),
    ("kicking_power", "Kicking Power"),
    ("jumping", "Jumping"),
    ("physical_contact", "Physical Contact"),
    ("balance", "Balance"),
    ("stamina", "Stamina"),
];
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    #[serde(default)]
    trained:Option<crate::sports_build::TrainedSnapshot>,
    player_id: String,
    source_url: String,
    display_ovr: u16,
    display_role: String,
    zero_progression: bool,
    boosters_on: u8,
    boosters_off: u8,
    manager_70: bool,
    skill_fx_off: bool,
    stats: BTreeMap<String, u16>,
    bonuses: BTreeMap<String, u16>,
    observed_stat: String,
    card_visible: bool,
    width: u32,
    height: u32,
    bytes: u64,
    sha256: String,
}
fn proof_to_provenance(p: Proof, card: &SportsCard, bytes: &[u8]) -> Result<Provenance, String> {
    if p.player_id != card.efhub_id
        || p.source_url != card.url
        || p.display_role != card.role
        || (p.trained.is_none() && !p.zero_progression) || (p.trained.is_some() && p.zero_progression)
        || !p.card_visible
        || !(1..=if p.trained.is_some(){150}else{120}).contains(&p.display_ovr)
        || (p.trained.is_none() && p.boosters_on as u16+p.boosters_off as u16!=2)
        || p.width != WIDTH
        || p.height != HEIGHT
        || p.bytes != bytes.len() as u64
        || p.bytes == 0
        || p.bytes > MAX_BYTES
        || p.sha256 != digest(bytes)
        || jpeg_dimensions(bytes) != Some((WIDTH, HEIGHT))
        || p.stats
            .iter()
            .any(|(k, v)| *v > (if p.trained.is_some(){150}else{120}) || !STAT_LABELS.iter().any(|(key, _)| key == k))
        || p.bonuses
            .iter()
            .any(|(k, v)| *v == 0 || *v > 99 || !p.stats.contains_key(k))
    {
        return Err(
            "Full contextual capture failed exact player, display, geometry or byte verification"
                .into(),
        );
    }
    let observed_label = STAT_LABELS
        .iter()
        .find(|(k, _)| *k == p.observed_stat.as_str())
        .ok_or("Missing visible observed attribute")?
        .1;
    let observed_value = *p
        .stats
        .get(&p.observed_stat)
        .ok_or("Missing actual observed attribute value")?;
    let observed_bonus = *p.bonuses.get(&p.observed_stat).unwrap_or(&0);
    let expected = serde_json::to_value(card).map_err(|_| "Could not compare card snapshot")?;
    let all_match = STAT_LABELS.iter().all(|(k, _)| {
        p.stats
            .get(*k)
            .is_some_and(|v| expected[*k].as_u64() == Some(u64::from(*v)))
    });
    let condition=if let Some(b)=&p.trained{
        b.validate(card)?;
        if b.capture_sha256.as_ref()!=Some(&p.sha256) || b.display_ovr!=p.display_ovr || b.stats!=p.stats {
            return Err("Captured Smart data and displayed proof mismatch".into())
        }
        DisplayCondition::SmartVerified
    } else if all_match
        && p.display_ovr == card.base_ovr
        && p.boosters_off == 2
        && p.manager_70
        && p.skill_fx_off
        && p.bonuses.is_empty()
    {
        DisplayCondition::BaseVerified
    } else if p.boosters_on > 0 || !p.bonuses.is_empty() {
        DisplayCondition::BoostedObserved
    } else {
        DisplayCondition::UncertainObserved
    };
    Ok(Provenance {
        player_id: card.efhub_id.clone(),
        source_url: card.url.clone(),
        captured_unix_secs: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "System clock unavailable")?
            .as_secs(),
        card_sha256: card_digest(card),
        sha256: p.sha256,
        width: p.width,
        height: p.height,
        bytes: p.bytes,
        display_condition: condition,
        display_ovr: p.display_ovr,
        display_role: p.display_role,
        display_stat_label: observed_label.into(),
        display_stat_value: observed_value,
        display_stat_bonus: observed_bonus,
        boosters_on: p.boosters_on,
        boosters_off: p.boosters_off,
        manager_70: p.manager_70,
        skill_fx_off: p.skill_fx_off,
        zero_progression: p.zero_progression,
        trained:p.trained,
    })
}
/// JPEG SOF dimension check; actual decoder additionally validates the image.
fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 12 || !bytes.starts_with(&[0xff, 0xd8]) || !bytes.ends_with(&[0xff, 0xd9]) {
        return None;
    }
    let mut i = 2;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xff {
            return None;
        }
        while i < bytes.len() && bytes[i] == 0xff {
            i += 1
        }
        let tag = *bytes.get(i)?;
        i += 1;
        if tag == 0xda || tag == 0xd9 || tag == 0x00 {
            return None;
        }
        if matches!(tag, 0x01 | 0xd0..=0xd7) {
            continue;
        }
        let len = u16::from_be_bytes([*bytes.get(i)?, *bytes.get(i + 1)?]) as usize;
        if len < 2 || i.checked_add(len)? > bytes.len() {
            return None;
        }
        if matches!(
            tag,
            0xc0 | 0xc1
                | 0xc2
                | 0xc3
                | 0xc5
                | 0xc6
                | 0xc7
                | 0xc9
                | 0xca
                | 0xcb
                | 0xcd
                | 0xce
                | 0xcf
        ) {
            if len < 8 {
                return None;
            }
            return Some((
                u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32,
                u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32,
            ));
        }
        i += len;
    }
    None
}
fn helper_path() -> Option<PathBuf> {
    if std::env::var("EG_ENABLE_EFHUB_CAPTURE").as_deref() != Ok("1") {
        return None;
    }
    let path = std::env::var_os("EG_EFHUB_CAPTURE_HELPER")
        .map(PathBuf::from)
        .or_else(|| {
            let e = std::env::current_exe().ok()?;
            Some(e.parent()?.join("scripts/efhub-capture.py"))
        })?;
    if !path.is_absolute() {
        return None;
    }
    std::fs::symlink_metadata(&path)
        .ok()
        .filter(|m| m.file_type().is_file() && m.len() > 0 && m.len() <= 128 * 1024)?;
    Some(path)
}
pub fn available() -> bool {
    helper_path().is_some() && crate::efhub_research::browser_research_available()
}
struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Result<Self, String> {
        let p = std::env::temp_dir().join(format!("eg-efhub-capture-{}", Uuid::new_v4().simple()));
        let mut b = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            b.mode(0o700);
        }
        b.create(&p)
            .map_err(|_| "Could not create private contextual capture staging directory")?;
        Ok(Self(p))
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
async fn helper(
    path: &Path,
    card: &SportsCard,
    out: &Path,
    budget: Duration,
    mode:crate::sports_build::BuildMode,
) -> (Result<Proof, String>, Option<u64>) {
    let mut cmd = Command::new("python3");
    // No shell command or request-controlled executable or arbitrary URL.
    cmd.arg(path)
        .arg("--output")
        .arg(out)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if !mode.is_base(){cmd.arg("--smart");}
    // Browser subprocess receives only local runtime/trust/browser settings,
    // never model keys, dataset secrets or a test-fixture routing flag.
    cmd.env_clear();
    for key in [
        "PATH",
        "HOME",
        "USER",
        "LANG",
        "LC_ALL",
        "DISPLAY",
        "XDG_RUNTIME_DIR",
        "LD_LIBRARY_PATH",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "PYTHONPATH",
        "EG_EFHUB_CHROMIUM",
        "EG_EFHUB_BROWSER_PROXY",
        "EG_EFHUB_CAPTURE_NO_SANDBOX",
    ] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    let run = async {
        let mut child = cmd
            .spawn()
            .map_err(|_| "Could not start configured optional Python capture helper")?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or("Could not open capture helper input")?;
        let data =
            serde_json::to_vec(card).map_err(|_| "Could not serialize bounded card reference")?;
        stdin
            .write_all(&data)
            .await
            .map_err(|_| "Could not send local capture input")?;
        drop(stdin);
        let stdout = child
            .stdout
            .take()
            .ok_or("Could not read capture metadata")?;
        let mut bytes = Vec::with_capacity(4096);
        stdout
            .take(32769)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| "Capture metadata unavailable")?;
        if bytes.len() > 32768 {
            let _ = child.kill().await;
            return Err("Invalid bounded capture helper response".to_string());
        }
        let status = child
            .wait()
            .await
            .map_err(|_| "Capture helper unavailable".to_string())?;
        Ok((status, bytes))
    };
    let (status, stdout) = match timeout(budget.min(Duration::from_secs(45)), run).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return (Err(e.into()), None),
        Err(_) => {
            return (
                Err("Bounded full page capture timed out; no retry".into()),
                None,
            );
        }
    };
    if !status.success() {
        let j: Value = serde_json::from_slice(&stdout).unwrap_or_default();
        let status = j["http_status"].as_u64();
        let cooldown = matches!(status, Some(429 | 503))
            .then(|| j["retry_after"].as_u64().unwrap_or(60).max(60));
        let message = j["error"]
            .as_str()
            .filter(|s| s.len() <= 400 && !s.chars().any(char::is_control))
            .unwrap_or("Optional capture helper failed; no assets imported");
        return (Err(message.into()), cooldown);
    }
    (
        serde_json::from_slice::<Proof>(&stdout).map_err(|_| "Invalid fixed capture proof".into()),
        None,
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    request_id: String,
    project_id: String,
    revision: u64,
    dataset: SportsDataset,
    card_ids: Vec<String>,
    rights_confirmed: bool,
    allow_observed_display: bool,
    #[serde(default)]
    build_mode:crate::sports_build::BuildMode,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cancel {
    request_id: String,
    project_id: String,
    revision: u64,
}
struct Active {
    request_id: String,
    project_id: String,
    revision: u64,
    stop: watch::Sender<bool>,
}
static ACTIVE: LazyLock<Mutex<Option<Active>>> = LazyLock::new(|| Mutex::new(None));
struct ActiveGuard(String);
impl Drop for ActiveGuard {
    fn drop(&mut self) {
        if let Ok(mut active) = ACTIVE.try_lock() {
            if active.as_ref().is_some_and(|r| r.request_id == self.0) {
                *active = None
            }
        } else {
            let id = self.0.clone();
            tokio::spawn(async move {
                let mut active = ACTIVE.lock().await;
                if active.as_ref().is_some_and(|r| r.request_id == id) {
                    *active = None
                }
            });
        }
    }
}
fn selected(req: &Request) -> Result<Vec<SportsCard>, String> {
    req.dataset.validate()?;
    if !req.rights_confirmed
        || !crate::proxy::valid_id(&req.request_id)
        || req.card_ids.is_empty()
        || req.card_ids.len() > MAX_CARDS
    {
        return Err("Confirm rights and select one to seven exact supplied player IDs".into());
    }
    let mut seen = HashSet::new();
    req.card_ids
        .iter()
        .map(|id| {
            if !valid_id(id) || !seen.insert(id) {
                return Err("Invalid or duplicate selected EFHub ID".into());
            }
            req.dataset
                .cards
                .iter()
                .find(|c| &c.efhub_id == id)
                .cloned()
                .ok_or("Selected player is not in the supplied reviewed dataset".into())
        })
        .collect()
}
pub async fn capture(
    State(a): State<App>,
    headers: HeaderMap,
    Json(req): Json<Request>,
) -> Api<Value> {
    let helper_path=helper_path().filter(|_|crate::efhub_research::browser_research_available()).ok_or_else(||err("Enable both optional local EFHub capture and browser research helpers in setup; no browser or dependency is installed automatically"))?;
    let cards = selected(&req).map_err(err)?;
    let _upload = {
        let i = a.inner.lock().await;
        require_context(&i, &headers)?;
        if i.active_id != req.project_id || i.p.revision != req.revision {
            return Err(conflict("Project changed; review data again"));
        }
        if busy(&i)
            || a.uploads.load(Ordering::SeqCst) != 0
            || a.proxies.is_busy()
            || a.visual_inspector.is_busy()
        {
            return Err(conflict(
                "Finish active editing, imports or exports before capture",
            ));
        }
        if i.p
            .assets
            .iter()
            .filter(|a| a.source.is_some() || a.efhub_capture.is_some())
            .count()
            + cards.len()
            > crate::sources::MAX_WEB_ASSETS
            || i.p
                .assets
                .iter()
                .filter(|a| ["image", "video"].contains(&a.kind.as_str()))
                .count()
                + cards.len()
                > 30
            || crate::sources::web_disk(&a.root)
                .map_err(err)?
                .saturating_add(MAX_BYTES * cards.len() as u64)
                > crate::sources::MAX_WEB_DISK
        {
            return Err(err(
                "Contextual capture exceeds project visual or sourced-media budget",
            ));
        }
        a.uploads.fetch_add(1, Ordering::SeqCst);
        UploadGuard(a.uploads.clone())
    };
    let (stop, rx) = watch::channel(false);
    {
        let mut current = ACTIVE.lock().await;
        if current.is_some() {
            return Err(conflict("Another contextual capture is running"));
        }
        *current = Some(Active {
            request_id: req.request_id.clone(),
            project_id: req.project_id.clone(),
            revision: req.revision,
            stop,
        });
    }
    let _active = ActiveGuard(req.request_id.clone());
    run_capture(&a, &headers, &req, &cards, &helper_path, rx).await
}
async fn run_capture(
    a: &App,
    headers: &HeaderMap,
    req: &Request,
    cards: &[SportsCard],
    helper_path: &Path,
    rx: watch::Receiver<bool>,
) -> Api<Value> {
    let ids = cards.iter().map(|c| c.efhub_id.clone()).collect::<Vec<_>>();
    let permit = crate::efhub_research::capture_permit(&ids)
        .await
        .map_err(err)?;
    let start = Instant::now();
    let temp = TempDir::new().map_err(err)?;
    let mut staged = crate::sources::Staged::new();
    let mut assets = Vec::new();
    for card in cards {
        if *rx.borrow() {
            return Err(conflict("Capture cancelled; no assets imported"));
        }
        if start.elapsed() > TOTAL {
            return Err(err("Bounded capture action timed out; no assets imported"));
        }
        crate::efhub_research::reserve_reference_slot(permit.delay)
            .await
            .map_err(err)?;
        if *rx.borrow() {
            return Err(conflict("Capture cancelled; no assets imported"));
        }
        let out = temp.0.join(format!("{}.jpg", card.efhub_id));
        let remaining = TOTAL
            .checked_sub(start.elapsed())
            .ok_or_else(|| err("Bounded capture action timed out; no assets imported"))?;
        let (proof, cooldown) = helper(helper_path, card, &out, remaining,req.build_mode).await;
        crate::efhub_research::finish_capture_slot(permit.delay, cooldown).await;
        let proof = proof.map_err(err)?;
        if req.build_mode.is_base()!=proof.trained.is_none(){return Err(err("Unexpected capture build mode; nothing imported"));}
        if *rx.borrow() {
            return Err(conflict("Capture cancelled; no assets imported"));
        }
        let stat =
            std::fs::symlink_metadata(&out).map_err(|_| err("Staged full viewport unavailable"))?;
        if !stat.file_type().is_file() || stat.len() == 0 || stat.len() > MAX_BYTES {
            return Err(err("Invalid staged full viewport file"));
        }
        let bytes = tokio::fs::read(&out).await.map_err(err)?;
        assets.push(
            stage_capture(
                &a.root,
                &mut staged,
                card,
                proof,
                &bytes,
                req.allow_observed_display,
            )
            .await
            .map_err(err)?,
        );
    }
    commit_import(a, headers, req, &rx, assets, staged).await
}
async fn stage_capture(
    root: &Path,
    staged: &mut crate::sources::Staged,
    card: &SportsCard,
    proof: Proof,
    bytes: &[u8],
    allow_observed: bool,
) -> Result<Asset, String> {
    let provenance = proof_to_provenance(proof, card, bytes)?;
    if !matches!(provenance.display_condition,DisplayCondition::BaseVerified|DisplayCondition::SmartVerified) && !allow_observed {
        return Err(format!(
            "{} displayed different or uncertain conditions (OVR {}); enable explicit observed-display review or use a base-verified capture. Nothing imported.",
            card.name, provenance.display_ovr
        ));
    }
    let id = Uuid::new_v4().simple().to_string();
    let file = format!("{id}.jpg");
    let path = root.join("media").join(&file);
    staged
        .create(
            root.join("media").join(format!("{id}.web")),
            bytes.len().to_string().as_bytes(),
        )
        .await?;
    staged.create(path.clone(), bytes).await?;
    crate::sources::validate_image(&path, "jpg").await?;
    let asset = Asset {
        id,
        name: format!("{} · EFHub full page", card.name),
        kind: "image".into(),
        url: format!("/media/{file}"),
        duration: 0.,
        source: None,
        voiceover: None,
        efhub_capture: Some(provenance),
    };
    asset
        .efhub_capture
        .as_ref()
        .unwrap()
        .validate_asset(&asset)?;
    Ok(asset)
}
// Single durable mutation, after every capture in the action has verified
// bytes and a decoded image. Any stale/cancelled/failing action drops staged
// files; no intermediate asset or timeline mutation is exposed.
async fn commit_import(
    a: &App,
    headers: &HeaderMap,
    req: &Request,
    rx: &watch::Receiver<bool>,
    assets: Vec<Asset>,
    mut staged: crate::sources::Staged,
) -> Api<Value> {
    let mut i = a.inner.lock().await;
    require_context(&i, headers)?;
    if *rx.borrow() {
        return Err(conflict("Capture cancelled; no assets imported"));
    }
    if i.active_id != req.project_id
        || i.p.revision != req.revision
        || busy(&i)
        || a.proxies.is_busy()
        || a.visual_inspector.is_busy()
    {
        return Err(conflict(
            "Project changed or became busy; no captures imported",
        ));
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
    staged.keep = true;
    event(
        &mut i,
        "Assets",
        "committed",
        &format!(
            "Imported {} full public EFHub page context captures; review displayed conditions and rights before mapping",
            assets.len()
        ),
        None,
    );
    let mapping = assets
        .iter()
        .map(|a| {
            (
                a.efhub_capture.as_ref().unwrap().player_id.clone(),
                a.id.clone(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let trained_builds=assets.iter().filter_map(|a|a.efhub_capture.as_ref()?.trained.as_ref().map(|b|(b.player_id.clone(),b.clone()))).collect::<BTreeMap<_,_>>();
    Ok(Json(
        json!({"assets":assets,"mapping":mapping,"trained_builds":trained_builds,"project_id":i.active_id,"revision":i.p.revision}),
    ))
}
pub async fn cancel_endpoint(
    State(a): State<App>,
    headers: HeaderMap,
    Json(req): Json<Cancel>,
) -> Api<Value> {
    {
        let i = a.inner.lock().await;
        require_context(&i, &headers)?;
    }
    let active = ACTIVE.lock().await;
    let cancelled = active
        .as_ref()
        .filter(|x| {
            x.request_id == req.request_id
                && x.project_id == req.project_id
                && x.revision == req.revision
        })
        .is_some_and(|x| {
            x.stop.send_replace(true);
            true
        });
    Ok(Json(
        json!({"cancelled":cancelled,"note":"Stops after the current bounded page; no partial import"}),
    ))
}
pub async fn module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/sports-capture.mjs"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize},
    };
    fn dataset() -> SportsDataset {
        serde_json::from_str(include_str!("../tests/fixtures/sports_synthetic.json")).unwrap()
    }
    fn proof(card: &SportsCard, bytes: &[u8]) -> Proof {
        let j = serde_json::to_value(card).unwrap();
        Proof {
            trained:None,
            player_id: card.efhub_id.clone(),
            source_url: card.url.clone(),
            display_ovr: card.base_ovr,
            display_role: card.role.clone(),
            zero_progression: true,
            boosters_on: 0,
            boosters_off: 2,
            manager_70: true,
            skill_fx_off: true,
            stats: STAT_LABELS
                .iter()
                .map(|(key, _)| ((*key).into(), j[*key].as_u64().unwrap() as u16))
                .collect(),
            bonuses: BTreeMap::new(),
            observed_stat: "lofted_pass".into(),
            card_visible: true,
            width: WIDTH,
            height: HEIGHT,
            bytes: bytes.len() as u64,
            sha256: digest(bytes),
        }
    }
    #[test]
    fn exact_capture_proof_and_observed_condition() {
        // Header-only JPEG parser fixture; actual full decoder used separately.
        let bytes = [
            0xff, 0xd8, 0xff, 0xc0, 0x00, 0x08, 0x08, 0x04, 0x38, 0x05, 0xa0, 0x01, 0xff, 0xd9,
        ];
        assert_eq!(jpeg_dimensions(&bytes), Some((1440, 1080)));
        let d = dataset();
        let c = &d.cards[0];
        let base = proof_to_provenance(proof(c, &bytes), c, &bytes).unwrap();
        assert_eq!(base.display_condition, DisplayCondition::BaseVerified);
        assert!(base.matches_card(c));
        let mut changed = c.clone();
        changed.base_ovr += 1;
        assert!(!base.matches_card(&changed));
        let mut boosted = proof(c, &bytes);
        boosted.boosters_on = 1;
        boosted.boosters_off = 1;
        boosted.display_ovr += 3;
        *boosted.stats.get_mut("lofted_pass").unwrap() += 3;
        boosted.bonuses.insert("lofted_pass".into(), 3);
        let observed = proof_to_provenance(boosted, c, &bytes).unwrap();
        assert_eq!(
            observed.display_condition,
            DisplayCondition::BoostedObserved
        );
        assert_eq!(observed.display_ovr, c.base_ovr + 3);
        assert_eq!(observed.display_stat_value, c.lofted_pass + 3);
        assert_eq!(observed.display_stat_bonus, 3);
        assert!(observed.label().contains("boosted"));
        let mut uncertain = proof(c, &bytes);
        uncertain.display_ovr += 1;
        assert_eq!(
            proof_to_provenance(uncertain, c, &bytes)
                .unwrap()
                .display_condition,
            DisplayCondition::UncertainObserved
        );
        let mut bad = proof(c, &bytes);
        bad.player_id = "999".into();
        assert!(proof_to_provenance(bad, c, &bytes).is_err());
        let mut bad = proof(c, &bytes);
        bad.zero_progression = false;
        assert!(proof_to_provenance(bad, c, &bytes).is_err());
        let mut bad = proof(c, &bytes);
        bad.sha256 = "0".repeat(64);
        assert!(proof_to_provenance(bad, c, &bytes).is_err());
    }
    #[tokio::test]
    async fn decoded_local_fixture_capture_import_is_atomic_and_stale_safe() {
        // Test-only original synthetic JPEG; no external URLs, helper or robots bypass.
        let temp = TempDir::new().unwrap();
        let root = temp.0.clone();
        std::fs::create_dir(root.join("media")).unwrap();
        let jpg = root.join("synthetic.jpg");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "color=c=teal:s=1440x1080",
                    "-frames:v",
                    "1",
                    "-threads",
                    "1"
                ])
                .arg(&jpg)
                .status()
                .await
                .unwrap()
                .success()
        );
        let bytes = std::fs::read(&jpg).unwrap();
        let d = dataset();
        let card = &d.cards[0];
        let (active, saved) = crate::projects::open(&root).unwrap();
        let revision = saved.project.revision;
        let a = App {
            root: Arc::new(root.clone()),
            token: Arc::new("fixture".into()),
            cancel: Arc::new(AtomicBool::new(false)),
            uploads: Arc::new(AtomicUsize::new(0)),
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
            proxies: Arc::new(crate::proxy::Manager::new(&root)),
            visual_inspector: Arc::new(crate::visual::Inspector::new()),
            sources: Arc::new(crate::sources::Manager::new()),
            stock_video: Arc::new(crate::stock_video::Manager::new()),
            voiceover: Arc::new(crate::voiceover::Manager::new()),
            topic_research:Arc::new(crate::topic_research::Manager::new()),
        };
        let req = Request {
            request_id: "0".repeat(32),
            project_id: active,
            revision,
            dataset: d.clone(),
            card_ids: vec![card.efhub_id.clone()],
            rights_confirmed: true,
            allow_observed_display: false,
            build_mode:Default::default(),
        };
        assert!(selected(&req).is_ok());
        let mut staged = crate::sources::Staged::new();
        let mut bad = proof(card, &bytes);
        bad.display_ovr += 1;
        assert!(
            stage_capture(&root, &mut staged, card, bad, &bytes, false)
                .await
                .is_err()
        );
        let asset = stage_capture(&root, &mut staged, card, proof(card, &bytes), &bytes, false)
            .await
            .unwrap();
        let file = root.join(asset.url.trim_start_matches('/'));
        let (_tx, rx) = watch::channel(false);
        let Json(result) = commit_import(
            &a,
            &HeaderMap::new(),
            &req,
            &rx,
            vec![asset.clone()],
            staged,
        )
        .await
        .unwrap();
        assert_eq!(result["mapping"][&card.efhub_id], asset.id);
        assert!(file.exists());
        let p = a.inner.lock().await.p.clone();
        assert_eq!(p.revision, revision + 1);
        assert_eq!(p.assets.len(), 1);
        assert!(p.clips.is_empty());
        let mut stale = crate::sources::Staged::new();
        let next = stage_capture(&root, &mut stale, card, proof(card, &bytes), &bytes, false)
            .await
            .unwrap();
        let stale_file = root.join(next.url.trim_start_matches('/'));
        assert!(
            commit_import(&a, &HeaderMap::new(), &req, &rx, vec![next], stale)
                .await
                .is_err()
        );
        assert!(!stale_file.exists());
        assert_eq!(a.inner.lock().await.p, p);
    }
}
