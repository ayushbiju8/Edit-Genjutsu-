//! Local, data-only sports card analysis. The source is a user supplied or
//! explicitly researched eFHUB snapshot, not a model's invented player data.
//! Validation establishes type, bounds and URL/ID identity, not live truth.
use crate::diagram::{DiagramSpec, Kind, Primitive};
use crate::sports_build::BuildMode;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SportsDataset {
    pub checked_date: String,
    pub condition_note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub community_submissions_observed: Option<u32>,
    pub cards: Vec<SportsCard>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub trained_builds: BTreeMap<String,crate::sports_build::TrainedSnapshot>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SportsCard {
    pub name: String,
    pub efhub_id: String,
    pub role: String,
    pub base_ovr: u16,
    pub playstyle: String,
    pub height_cm: u16,
    pub weight_kg: u16,
    pub age: u16,
    pub foot: String,
    pub live_condition: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub community_tier: Option<String>,
    pub attacking_awareness: u16,
    pub ball_control: u16,
    pub dribbling: u16,
    pub tight_possession: u16,
    pub low_pass: u16,
    pub lofted_pass: u16,
    pub finishing: u16,
    pub heading: u16,
    pub set_piece_taking: u16,
    pub curl: u16,
    pub defensive_awareness: u16,
    pub defensive_engagement: u16,
    pub tackling: u16,
    pub aggression: u16,
    pub gk_awareness: u16,
    pub gk_catching: u16,
    pub gk_parrying: u16,
    pub gk_reflexes: u16,
    pub gk_reach: u16,
    pub speed: u16,
    pub acceleration: u16,
    pub kicking_power: u16,
    pub jumping: u16,
    pub physical_contact: u16,
    pub balance: u16,
    pub stamina: u16,
    pub listed_skills: String,
    pub url: String,
}
/// Explicit mappings only: exact supplied player ID -> one active, local
/// user-imported visual asset. No image fetching or content identification.
pub fn validate_media(
    dataset: &SportsDataset,
    mapping: &BTreeMap<String, String>,
    assets: &[crate::model::Asset],
) -> Result<(), String> {
    validate_media_mode(dataset,mapping,assets,BuildMode::Base)
}
pub fn validate_media_mode(dataset:&SportsDataset,mapping:&BTreeMap<String,String>,assets:&[crate::model::Asset],mode:BuildMode)->Result<(),String>{
    if mapping.len() > dataset.cards.len() {
        return Err("Too many mapped sports captures".into());
    }
    let mut seen = HashSet::new();
    for (id, asset_id) in mapping {
        if !dataset.cards.iter().any(|c| &c.efhub_id == id) || !seen.insert(asset_id) {
            return Err(
                "Each mapped full card screen must use a distinct player ID and local asset".into(),
            );
        }
        let asset = assets
            .iter()
            .find(|a| &a.id == asset_id)
            .ok_or("Mapped sports capture is not an active imported asset")?;
        if let Some(capture) = &asset.efhub_capture {
            let card = dataset
                .cards
                .iter()
                .find(|c| &c.efhub_id == id)
                .ok_or("Mapped player missing")?;
            if mode.is_base() != capture.trained.is_none() || (!mode.is_base() && dataset.trained_builds.get(id)!=capture.trained.as_ref()){
                return Err("Contextual capture does not match the selected exact build snapshot; review or recapture".into())
            }
            if !capture.matches_card(card) {
                return Err("EFHub full-page capture belongs to a different player ID or supplied factual snapshot; review and recapture exact player".into());
            }
        }
        let safe_url = asset
            .url
            .strip_prefix(&format!("/media/{}.", asset.id))
            .is_some_and(|ext| match asset.kind.as_str() {
                "image" => ["png", "jpg", "jpeg", "webp"].contains(&ext),
                "video" => ["mp4", "webm", "mov", "mkv"].contains(&ext),
                _ => false,
            });
        if !crate::proxy::valid_id(&asset.id)
            || !safe_url
            || !["image", "video"].contains(&asset.kind.as_str())
            || asset.source.is_some()
            || asset.voiceover.is_some()
            || (asset.kind == "video" && (!asset.duration.is_finite() || asset.duration <= 0.))
        {
            return Err("Mapped sports capture must be your own imported image/video or exact verified contextual EFHub screenshot, not a generic web asset or audio".into());
        }
    }
    Ok(())
}
pub fn validate_media_files(
    root: &std::path::Path,
    mapping: &BTreeMap<String, String>,
    assets: &[crate::model::Asset],
) -> Result<(), String> {
    for id in mapping.values() {
        let a = assets
            .iter()
            .find(|a| &a.id == id)
            .ok_or("Mapped sports capture missing")?;
        // validate_media verified a strict /media/{id}.{format} route first.
        let filename = a
            .url
            .strip_prefix("/media/")
            .ok_or("Invalid local capture path")?;
        let path = root.join("media").join(filename);
        let stat = std::fs::symlink_metadata(&path)
            .map_err(|_| "Mapped capture file unavailable; re-import the original full screen")?;
        if !stat.file_type().is_file() || stat.len() == 0 || stat.len() > 200 * 1024 * 1024 {
            return Err(
                "Mapped capture must be a regular, nonempty imported file up to 200 MiB".into(),
            );
        }
        if let Some(capture) = &a.efhub_capture {
            if stat.len() != capture.bytes || stat.len() > 5 * 1024 * 1024 {
                return Err(
                    "Mapped EFHub contextual screenshot differs from its captured byte length"
                        .into(),
                );
            }
            let bytes = std::fs::read(&path)
                .map_err(|_| "Could not verify mapped contextual screenshot")?;
            if crate::efhub_capture::digest(&bytes) != capture.sha256 {
                return Err("Mapped EFHub contextual screenshot changed after capture".into());
            }
        }
    }
    Ok(())
}
const ROLES: [&str; 13] = [
    "GK", "CB", "LB", "RB", "DMF", "CMF", "AMF", "LMF", "RMF", "LWF", "RWF", "SS", "CF",
];
fn plain(s: &str, max: usize, required: bool) -> bool {
    (!required || !s.trim().is_empty())
        && s == s.trim()
        && s.chars().count() <= max
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
pub(crate) fn valid_date(s: &str) -> bool {
    if s.len() != 10
        || !s.is_ascii()
        || s.as_bytes()[4] != b'-'
        || s.as_bytes()[7] != b'-'
        || s.bytes()
            .enumerate()
            .any(|(i, c)| i != 4 && i != 7 && !c.is_ascii_digit())
    {
        return false;
    }
    let Some((y, m, d)) = s[..4]
        .parse::<u16>()
        .ok()
        .zip(s[5..7].parse::<u8>().ok())
        .zip(s[8..].parse::<u8>().ok())
        .map(|((y, m), d)| (y, m, d))
    else {
        return false;
    };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    (2000..=2100).contains(&y) && d > 0 && d <= days
}
impl SportsCard {
    fn stats(&self) -> [u16; 26] {
        [
            self.attacking_awareness,
            self.ball_control,
            self.dribbling,
            self.tight_possession,
            self.low_pass,
            self.lofted_pass,
            self.finishing,
            self.heading,
            self.set_piece_taking,
            self.curl,
            self.defensive_awareness,
            self.defensive_engagement,
            self.tackling,
            self.aggression,
            self.gk_awareness,
            self.gk_catching,
            self.gk_parrying,
            self.gk_reflexes,
            self.gk_reach,
            self.speed,
            self.acceleration,
            self.kicking_power,
            self.jumping,
            self.physical_contact,
            self.balance,
            self.stamina,
        ]
    }
    fn skills(&self) -> Vec<&str> {
        self.listed_skills
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    }
    fn validate(&self) -> Result<(), String> {
        if !plain(&self.name, 40, true)
            || !plain(&self.playstyle, 48, true)
            || !ROLES.contains(&self.role.as_str())
            || !["Right", "Left"].contains(&self.foot.as_str())
            || !["A", "B", "C", "D", "E"].contains(&self.live_condition.as_str())
            || !(1..=120).contains(&self.base_ovr)
            || !(140..=220).contains(&self.height_cm)
            || !(40..=150).contains(&self.weight_kg)
            || !(15..=55).contains(&self.age)
            || self.stats().iter().any(|v| *v > 120)
            || !plain(&self.listed_skills, 650, false)
            || self.efhub_id.is_empty()
            || self.efhub_id.len() > 20
            || !self.efhub_id.bytes().all(|c| c.is_ascii_digit())
            || self.url != format!("https://efhub.com/players/{}", self.efhub_id)
        {
            return Err("Invalid sports card facts, role, base attributes or exact eFHUB player ID/source route".into());
        }
        if self.community_tier.as_ref().is_some_and(|r| {
            let b = r.as_bytes();
            b.is_empty()
                || b.len() > 2
                || !b"SABCDEF".contains(&b[0])
                || (b.len() == 2 && !b"+-".contains(&b[1]))
        }) {
            return Err(
                "Invalid community tier; use a supplied S/A/B/C/D/E/F tier (optional +/-)".into(),
            );
        }
        let skills = self.skills();
        let mut seen = HashSet::new();
        if skills.len() > 12
            || skills
                .iter()
                .any(|s| !plain(s, 48, true) || !seen.insert(s.to_lowercase()))
            || (!self.listed_skills.is_empty()
                && self.listed_skills.split(';').count() != skills.len())
        {
            return Err(
                "Listed skills must be distinct, semicolon-separated source labels (max 12)".into(),
            );
        }
        Ok(())
    }
}
impl SportsDataset {
    pub fn validate(&self) -> Result<(), String> {
        let note = self.condition_note.to_lowercase();
        if !valid_date(&self.checked_date)
            || !plain(&self.condition_note, 800, true)
            || !note.contains("zero progression")
            || !note.contains("boosters off")
            || !(1..=10).contains(&self.cards.len())
            || self
                .community_submissions_observed
                .is_some_and(|n| n == 0 || n > 10_000_000)
        {
            return Err("Sports dataset needs a dated 1–10 card base snapshot with zero progression and boosters off".into());
        }
        if let Some(url) = &self.pack_url {
            let Some(id) = url.strip_prefix("https://efhub.com/tier-list/community/") else {
                return Err("Invalid eFHUB community pack route".into());
            };
            if id.is_empty()
                || id.len() > 80
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            {
                return Err("Invalid eFHUB community pack ID".into());
            }
        } else if self.community_submissions_observed.is_some()
            || self.cards.iter().any(|c| c.community_tier.is_some())
        {
            return Err("Community tier/count requires its exact pack source URL".into());
        }
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for c in &self.cards {
            c.validate()?;
            if !ids.insert(&c.efhub_id) || !names.insert(c.name.to_lowercase()) {
                return Err("Duplicate sports player ID or name in supplied snapshot".into());
            }
        }
        if self.trained_builds.len() > self.cards.len() {return Err("Too many Smart build records".into());}
        for (id, build) in &self.trained_builds {
            let c=self.cards.iter().find(|c|&c.efhub_id==id).ok_or("Unknown Smart player ID")?;
            build.validate(c)?;
        }
        Ok(())
    }
    pub fn validate_mode(&self,mode:crate::sports_build::BuildMode)->Result<(),String>{
        self.validate()?;
        if !mode.is_base() && self.trained_builds.len()!=self.cards.len(){return Err("Observe and review an exact Smart build for every player first; no base substitution".into())}
        Ok(())
    }
    pub fn credits(&self,mode:BuildMode) -> String {
        let mut s = format!(
            "SPORTS DATA — user supplied eFHUB snapshot, not independently verified by the editor\nChecked date: {}\nCondition: {}\n",
            self.checked_date, self.condition_note
        );
        if let Some(url) = &self.pack_url {
            s.push_str(&format!("Community pack: {url}\n"))
        }
        if let Some(n) = self.community_submissions_observed {
            s.push_str(&format!("Observed community submissions: {n}\n"))
        }
        for c in &self.cards {
            s.push_str(&format!(
                "{} | {} | base OVR {} | {}\n",
                c.name, c.role, c.base_ovr, c.url
            ))
        }
        if !mode.is_base(){
            s.push_str("SELECTED OVERLAY: observed Smart build (manager / booster settings vary). Unknown fields were not observed. Base facts above are separate references.\n");
            for b in self.trained_builds.values(){s.push_str(&serde_json::to_string(b).unwrap_or_default());s.push('\n');}
            s.push_str("Comparison uses only observed same-role Smart stats; no gameplay ranking.\n");
            return s;
        }
        s.push_str("Analysis graphics are original native shapes. Any mapped full card-screen captures are user supplied; no game artwork fetched. Compare only role-specific supplied base attributes; no gameplay or max-build ranking is asserted. Verify the snapshot and publishing rights before use.\n");
        s
    }
    fn value(&self,mode:BuildMode,c:&SportsCard,s:Stat)->u16 {if mode.is_base(){s.value(c)}else{self.trained_builds[&c.efhub_id].stats[s.key()]}}
    fn ovr(&self,mode:BuildMode,c:&SportsCard)->u16 {if mode.is_base(){c.base_ovr}else{self.trained_builds[&c.efhub_id].display_ovr}}
    fn scale(&self, mode:BuildMode) -> u16 {
        if !mode.is_base(){return if self.trained_builds.values().any(|b|b.stats.values().any(|v|*v>120)){150}else{120}}

        if self
            .cards
            .iter()
            .any(|c| c.stats().iter().any(|v| *v > 100))
        {
            120
        } else {
            100
        }
    }
}
#[derive(Clone, Copy)]
enum Stat {
    Attack,
    Finishing,
    Speed,
    Acceleration,
    Dribbling,
    Tight,
    LowPass,
    LoftedPass,
    DefAwareness,
    Engagement,
    Tackling,
    Aggression,
    Reflexes,
    Reach,
    GkAwareness,
    Stamina,
    Balance,
    Physical,
}
impl Stat {
    fn label(self) -> &'static str {
        match self {
            Self::Attack => "Attacking awareness",
            Self::Finishing => "Finishing",
            Self::Speed => "Speed",
            Self::Acceleration => "Acceleration",
            Self::Dribbling => "Dribbling",
            Self::Tight => "Tight possession",
            Self::LowPass => "Low pass",
            Self::LoftedPass => "Lofted pass",
            Self::DefAwareness => "Defensive awareness",
            Self::Engagement => "Defensive engagement",
            Self::Tackling => "Tackling",
            Self::Aggression => "Aggression",
            Self::Reflexes => "GK reflexes",
            Self::Reach => "GK reach",
            Self::GkAwareness => "GK awareness",
            Self::Stamina => "Stamina",
            Self::Balance => "Balance",
            Self::Physical => "Physical contact",
        }
    }
    fn key(self)-> &'static str {match self {
        Self::Attack=>"attacking_awareness",Self::Finishing=>"finishing",Self::Speed=>"speed",Self::Acceleration=>"acceleration",Self::Dribbling=>"dribbling",Self::Tight=>"tight_possession",Self::LowPass=>"low_pass",Self::LoftedPass=>"lofted_pass",Self::DefAwareness=>"defensive_awareness",Self::Engagement=>"defensive_engagement",Self::Tackling=>"tackling",Self::Aggression=>"aggression",Self::Reflexes=>"gk_reflexes",Self::Reach=>"gk_reach",Self::GkAwareness=>"gk_awareness",Self::Stamina=>"stamina",Self::Balance=>"balance",Self::Physical=>"physical_contact",
    }}
    fn short(self) -> &'static str {
        match self {
            Self::Engagement => "Def. eng.",
            Self::Tackling => "Tackle",
            Self::Reflexes => "Reflexes",
            _ => self.label(),
        }
    }
    fn value(self, c: &SportsCard) -> u16 {
        match self {
            Self::Attack => c.attacking_awareness,
            Self::Finishing => c.finishing,
            Self::Speed => c.speed,
            Self::Acceleration => c.acceleration,
            Self::Dribbling => c.dribbling,
            Self::Tight => c.tight_possession,
            Self::LowPass => c.low_pass,
            Self::LoftedPass => c.lofted_pass,
            Self::DefAwareness => c.defensive_awareness,
            Self::Engagement => c.defensive_engagement,
            Self::Tackling => c.tackling,
            Self::Aggression => c.aggression,
            Self::Reflexes => c.gk_reflexes,
            Self::Reach => c.gk_reach,
            Self::GkAwareness => c.gk_awareness,
            Self::Stamina => c.stamina,
            Self::Balance => c.balance,
            Self::Physical => c.physical_contact,
        }
    }
}
#[derive(Clone, Copy)]
struct Palette {
    category: &'static str,
    bg: &'static str,
    panel: &'static str,
    accent: &'static str,
}
fn palette(role: &str) -> Palette {
    match role {
        "GK" => Palette {
            category: "KEEPER",
            bg: "#101d35",
            panel: "#172843",
            accent: "#82b6ff",
        },
        "CB" | "LB" | "RB" => Palette {
            category: "DEFENCE",
            bg: "#092524",
            panel: "#113534",
            accent: "#47e6b7",
        },
        "CF" | "SS" | "LWF" | "RWF" => Palette {
            category: "ATTACK",
            bg: "#2a1b10",
            panel: "#36291d",
            accent: "#ffb75a",
        },
        "AMF" => Palette {
            category: "CREATIVE MIDFIELD",
            bg: "#221b37",
            panel: "#2f2545",
            accent: "#d5a2ff",
        },
        _ => Palette {
            category: "MIDFIELD",
            bg: "#172233",
            panel: "#233346",
            accent: "#73d9ef",
        },
    }
}
fn role_stat(role: &str) -> Stat {
    match role {
        "GK" => Stat::Reflexes,
        "CB" => Stat::Tackling,
        "LB" | "RB" => Stat::Engagement,
        "DMF" => Stat::Tackling,
        "CMF" | "AMF" | "LMF" | "RMF" => Stat::LowPass,
        "LWF" | "RWF" => Stat::Dribbling,
        _ => Stat::Finishing,
    }
}
fn selected_stats(c: &SportsCard) -> ([Stat; 3], Stat) {
    use Stat::*;
    match c.role.as_str() {
        "GK" => ([Reflexes, Reach, GkAwareness], Speed),
        "CB" => ([Engagement, Tackling, Aggression], Balance),
        "LB" | "RB" => ([Engagement, Speed, Stamina], Physical),
        "CF" | "SS" => ([Attack, Finishing, Speed], Stamina),
        "LWF" | "RWF" => ([Dribbling, Acceleration, Finishing], LowPass),
        "DMF" => ([Engagement, Tackling, LowPass], Speed),
        "CMF" if c.playstyle.eq_ignore_ascii_case("Box-to-Box") => {
            ([LowPass, Stamina, Tackling], Engagement)
        }
        "CMF" => ([LowPass, Tight, LoftedPass], DefAwareness),
        _ => ([LowPass, Tight, Dribbling], DefAwareness),
    }
}
/// All full player names and roles remain visible on the native cards. The
/// spoken cue can use the final exact displayed name component if unique in
/// this supplied set; never guess a surname or invent a skill/ability.
fn card_narration(d: &SportsDataset, c: &SportsCard, mode:BuildMode) -> String {
    let short = c.name.split_whitespace().last().unwrap_or(&c.name);
    let unique = d
        .cards
        .iter()
        .filter(|other| {
            other
                .name
                .split_whitespace()
                .last()
                .is_some_and(|name| name.eq_ignore_ascii_case(short))
        })
        .count()
        == 1;
    let name = if unique { short } else { &c.name };
    let stat = role_stat(&c.role);
    let stat_name = if c.role == "GK" {
        "reflexes".into()
    } else {
        stat.label().to_lowercase()
    };
    if let Some(skill) = selected_skill(d,c,mode) {
        format!("{name}: {} {stat_name}, with {skill}.", d.value(mode,c,stat))
    } else {
        format!("{name}: {} {stat_name}. No skill listed.", d.value(mode,c,stat))
    }
}
fn selected_skill<'a>(d:&'a SportsDataset,c: &'a SportsCard,mode:BuildMode) -> Option<&'a str> {
    let preferred: &[&str] = match c.role.as_str() {
        "GK" => &["GK Penalty Saver", "GK Directing Defence"],
        "CB" | "LB" | "RB" => &["Blocker", "Interception", "Aerial Fort"],
        "CF" | "SS" => &["Phenomenal Finishing", "First-time Shot", "Bullet Header"],
        _ => &[
            "Visionary Pass",
            "Phenomenal Pass",
            "Through Passing",
            "Weighted Pass",
        ],
    };
    let s = if mode.is_base(){c.skills()}else{d.trained_builds[&c.efhub_id].skills()};
    preferred
        .iter()
        .find_map(|x| s.iter().find(|n| n.eq_ignore_ascii_case(x)).copied())
        .or_else(|| s.first().copied())
}

const WHITE: &str = "#f9f1df";
const MUTED: &str = "#bccad4";
const RAIL: &str = "#263b4a";
fn primitive(
    kind: Kind,
    x: f64,
    y: f64,
    x2: f64,
    y2: f64,
    fill: &str,
    stroke: &str,
    text: &str,
    size: u32,
    delay: u32,
    fade: u32,
) -> Primitive {
    Primitive {
        kind,
        x,
        y,
        x2,
        y2,
        fill: fill.into(),
        stroke: stroke.into(),
        stroke_width: 3.,
        text: text.into(),
        font_size: size,
        opacity: 1.,
        enter_frame: delay,
        enter_frames: fade,
        reveal_style: crate::diagram::RevealStyle::Fade,
    }
}
fn rect(x: f64, y: f64, x2: f64, y2: f64, fill: &str, stroke: &str, delay: u32) -> Primitive {
    primitive(
        Kind::Rect,
        x,
        y,
        x2,
        y2,
        fill,
        stroke,
        "",
        40,
        delay,
        if delay == 0 { 0 } else { 6 },
    )
}
fn label(
    x: f64,
    y: f64,
    x2: f64,
    y2: f64,
    text: &str,
    size: u32,
    color: &str,
    delay: u32,
) -> Primitive {
    let mut p=primitive(
        Kind::Label,
        x,
        y,
        x2,
        y2,
        color,
        "none",
        text,
        size,
        delay,
        if delay == 0 { 0 } else { 10 },
    );
    if delay>0{p.reveal_style=crate::diagram::RevealStyle::Lift;}
    p
}
fn line(x: f64, y: f64, x2: f64, y2: f64, color: &str, delay: u32, width: f64) -> Primitive {
    let mut p = primitive(
        Kind::Line,
        x,
        y,
        x2,
        y2,
        "none",
        color,
        "",
        40,
        delay,
        if delay == 0 { 0 } else { 6 },
    );
    p.stroke_width = width;
    p
}
fn split_text(s: &str, max: usize) -> Vec<String> {
    let c = s.chars().collect::<Vec<_>>();
    if c.len() <= max {
        return vec![s.into()];
    }
    // Preserve actual wording, wrapping on the closest space to the middle.
    let middle = c.len() / 2;
    let split = (1..c.len())
        .filter(|i| c[*i] == ' ' && *i <= max && c.len() - *i - 1 <= max)
        .min_by_key(|i| i.abs_diff(middle))
        .unwrap_or(middle);
    vec![
        c[..split].iter().collect::<String>().trim().into(),
        c[split..].iter().collect::<String>().trim().into(),
    ]
}
fn lines(
    p: &mut Vec<Primitive>,
    s: &str,
    x: f64,
    y: f64,
    x2: f64,
    y2: f64,
    max: usize,
    size: u32,
    color: &str,
    delay: u32,
) {
    let chunks = split_text(s, max);
    let h = (y2 - y) / chunks.len() as f64;
    for (i, text) in chunks.iter().enumerate() {
        p.push(label(
            x,
            y + i as f64 * h,
            x2,
            y + (i + 1) as f64 * h,
            text,
            size,
            color,
            delay,
        ))
    }
}
fn footer(mode:BuildMode,date:&str)->String {if mode.is_base(){format!("eFHUB base · boosters off · {date}")}else{"eFHUB Smart · observed full points".into()}}
fn mode_meta(d:&SportsDataset,c:&SportsCard,mode:BuildMode,old:String)->String {
    if mode.is_base(){return old}
    let b=&d.trained_builds[&c.efhub_id];
    let manager=b.manager_name.as_deref().unwrap_or("Manager unknown");
    let value=format!("{} / {} points · {}",b.points_used,b.points_total,manager);
    if value.chars().count()>45 {format!("{} / {} points · manager in credits",b.points_used,b.points_total)}else{value}
}
fn base(p: Palette, date: &str, mode:BuildMode) -> Vec<Primitive> {
    vec![
        rect(0., 0., 1., 1., p.bg, "none", 0),
        rect(0.025, 0.02, 0.975, 0.98, "none", p.panel, 0),
        line(0.055, 0.035, 0.19, 0.035, p.accent, 0, 5.),
        line(0.055, 0.932, 0.945, 0.932, p.panel, 0, 3.),
        label(
            0.07,
            0.935,
            0.93,
            0.975,
            &footer(mode,date),
            31,
            MUTED,
            0,
        ),
    ]
}
// Native wipe clips the exact final metric geometry; values never count up
// through fictitious statistics. Entry animations are frame-relative and editable.
fn metric_fill(x:f64,y:f64,x2:f64,y2:f64,color:&str,delay:u32)->Primitive {
    let mut p=rect(x,y,x2,y2,color,"none",delay);
    p.reveal_style=crate::diagram::RevealStyle::Wipe;
    p.enter_frames=17;
    p
}
fn stat_tile(v:&mut Vec<Primitive>, d:&SportsDataset,c:&SportsCard,mode:BuildMode,s:Stat,
    bounds:(f64,f64,f64,f64),accent:&str,delay:u32,hero:bool) {
    let (x,y,x2,y2)=bounds; let h=y2-y;
    let value=d.value(mode,c,s);
    v.push(rect(x,y,x2,y2,palette(&c.role).panel,RAIL,delay));
    v.push(label(x+0.014,y+0.004,x2-0.014,y+h*0.29,s.label(),if hero{38}else{33},WHITE,delay+2));
    v.push(label(x+0.014,y+h*0.30,x2-0.014,y+h*0.66,&value.to_string(),if hero{128}else{78},accent,delay+3));
    let left=x+0.025;let right=x2-0.025;let top=y2-0.031;
    v.push(rect(left,top,right,y2-0.005,RAIL,"none",delay+1));
    let len=(right-left)*value as f64/d.scale(mode) as f64;
    if len>=0.035 {v.push(metric_fill(left,top,left+len,y2-0.005,accent,delay+4))}
    else if len>=0.015{v.push(line(left,top+0.013,left+len,top+0.013,accent,delay+4,12.))}
}
fn metric_composition(v:&mut Vec<Primitive>,d:&SportsDataset,c:&SportsCard,mode:BuildMode,index:usize,y:f64,end:f64){
    let p=palette(&c.role);
    let (sel,_)=selected_stats(c);
    let primary=role_stat(&c.role);
    // Lead with the exact role-specific statistic used in narration.
    let hero=sel.iter().position(|s|s.key()==primary.key()).unwrap_or(0);
    let other:Vec<Stat>=sel.iter().enumerate().filter_map(|(i,s)|(i!=hero).then_some(*s)).collect();
    let h=end-y;
    let ladder=matches!(c.role.as_str(),"CMF"|"AMF"|"DMF"|"LMF"|"RMF") && index%3==0;
    if ladder{
        for (i,s) in sel.iter().enumerate(){
            let top=y+i as f64*h/3.;
            let row=h/3.;
            v.push(label(0.07,top,0.74,top+row*0.42,s.label(),36,WHITE,5+i as u32*8));
            v.push(label(0.76,top,0.93,top+row*0.42,&d.value(mode,c,*s).to_string(),56,p.accent,5+i as u32*8));
            let rail_y=top+row*0.45;
            v.push(rect(0.08,rail_y,0.92,rail_y+0.026,RAIL,"none",5+i as u32*8));
            let len=0.84*d.value(mode,c,*s) as f64/d.scale(mode) as f64;
            if len>=0.035{v.push(metric_fill(0.08,rail_y,0.08+len,rail_y+0.026,p.accent,9+i as u32*8))}
        }
    }else{
        // Alternate left/right emphasis, not a recoloured repetition.
        let hero_left=index%2==0;
        let (hx,hx2,sx,sx2)=if hero_left{(0.065,0.495,0.515,0.935)}else{(0.505,0.935,0.065,0.485)};
        stat_tile(v,d,c,mode,sel[hero],(hx,y,hx2,end),p.accent,4,true);
        let mid=y+(h-0.012)/2.;
        stat_tile(v,d,c,mode,other[0],(sx,y,sx2,mid),p.accent,12,false);
        stat_tile(v,d,c,mode,other[1],(sx,mid+0.012,sx2,end),p.accent,20,false);
    }
}
#[derive(Clone, Debug)]
pub struct SportsScene {
    pub card_id: Option<String>,
    pub heading: String,
    pub narration: String,
    pub diagrams: Vec<(String, DiagramSpec)>,
}
fn spec(layer: i8, primitives: Vec<Primitive>) -> DiagramSpec {
    DiagramSpec { layer, primitives }
}
fn intro(d: &SportsDataset, mode:BuildMode) -> SportsScene {
    let p = palette("CB");
    let mut v = base(p, &d.checked_date,mode);
    v.push(label(
        0.08,
        0.14,
        0.92,
        0.22,
        "PLAYER CARD ANALYSIS",
        52,
        p.accent,
        0,
    ));
    v.push(label(
        0.08,
        0.27,
        0.92,
        0.39,
        &format!("{} {}", d.cards.len(), if mode.is_base(){"BASE CARDS"}else{"SMART BUILDS"}),
        92,
        WHITE,
        5,
    ));
    v.push(label(
        0.08,
        0.40,
        0.92,
        0.48,
        "WHO FITS YOUR SQUAD?",
        56,
        p.accent,
        10,
    ));
    for (i, (role, text)) in [
        ("CB", "DEFENCE"),
        ("CF", "ATTACK"),
        ("CMF", "MIDFIELD"),
        ("GK", "KEEPER"),
    ]
    .iter()
    .filter(|(role, _)| {
        d.cards.iter().any(|card| {
            let category = palette(&card.role).category;
            if *role == "CMF" {
                matches!(category, "MIDFIELD" | "CREATIVE MIDFIELD")
            } else {
                category == palette(role).category
            }
        })
    })
    .enumerate()
    {
        let c = palette(role);
        let y = 0.53 + i as f64 * 0.082;
        v.push(rect(
            0.19,
            y,
            0.81,
            y + 0.066,
            c.panel,
            c.accent,
            12 + i as u32 * 4,
        ));
        v.push(label(
            0.22,
            y + 0.005,
            0.78,
            y + 0.061,
            text,
            48,
            c.accent,
            12 + i as u32 * 4,
        ));
    }
    v.push(label(
        0.1,
        0.875,
        0.90,
        0.915,
        if mode.is_base(){"Compare roles, not overall ranks"}else{"Managers / boosters may vary"},
        36,
        WHITE,
        20,
    ));
    SportsScene {
        card_id: None,
        heading: "Player card analysis".into(),
        narration: if !mode.is_base(){ format!("{} Smart build{}. Choose by role, not rating.",d.cards.len(),if d.cards.len()==1{""}else{"s"}) } else if d.cards.len() == 1 {
            "One base card. Choose by role, not rating.".into()
        } else {
            let words = [
                "", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten",
            ];
            format!(
                "{} base cards. Choose by role, not rating.",
                words[d.cards.len()]
            )
        },
        diagrams: vec![("Opening".into(), spec(0, v))],
    }
}
fn player(d: &SportsDataset, c: &SportsCard, index: usize, mode:BuildMode) -> SportsScene {
    let p = palette(&c.role);
    let mut h = base(p, &d.checked_date,mode);
    h.push(label(
        0.07,
        0.052,
        0.93,
        0.09,
        &format!("{:02}  /  {}", index + 1, p.category),
        42,
        p.accent,
        0,
    ));
    h.push(rect(0.065, 0.112, 0.19, 0.195, p.panel, p.accent, 0));
    h.push(label(0.07, 0.124, 0.185, 0.183, &c.role, 52, p.accent, 0));
    lines(&mut h, &c.name, 0.20, 0.105, 0.755, 0.185, 20, 58, WHITE, 0);
    h.push(label(
        0.76,
        0.102,
        0.95,
        0.188,
        &d.ovr(mode,c).to_string(),
        110,
        p.accent,
        0,
    ));
    h.push(label(0.76, 0.19, 0.95, 0.226, if mode.is_base(){"BASE OVR"}else{"SMART OVR"}, 30, MUTED, 0));
    lines(
        &mut h,
        &c.playstyle,
        0.20,
        0.19,
        0.755,
        0.248,
        24,
        38,
        MUTED,
        0,
    );
    let meta = if let Some(t) = &c.community_tier {
        format!("{} cm · {} foot · Community {}", c.height_cm, c.foot, t)
    } else {
        format!(
            "{} cm · {} foot · Condition {}",
            c.height_cm, c.foot, c.live_condition
        )
    };
    h.push(label(0.07, 0.25, 0.93, 0.285, &mode_meta(d,c,mode,meta), 36, MUTED, 0));
    h.push(line(0.07, 0.297, 0.93, 0.297, p.accent, 0, 3.));
    let mut stats = vec![label(
        0.08,
        0.31,
        0.92,
        0.35,
        &format!("KEY {} ATTRIBUTES · 0–{}",if mode.is_base(){"BASE"}else{"SMART"}, d.scale(mode)),
        35,
        WHITE,
        0,
    )];
    let (_, other) = selected_stats(c);
    metric_composition(&mut stats,d,c,mode,index,0.36,0.695);
    stats.push(rect(0.09, 0.715, 0.91, 0.835, p.panel, p.accent, 25));
    stats.push(label(
        0.12,
        0.721,
        0.88,
        0.759,
        "LISTED SKILL",
        31,
        MUTED,
        25,
    ));
    let skill = selected_skill(d,c,mode).unwrap_or("No skill listed in snapshot");
    lines(
        &mut stats, skill, 0.12, 0.762, 0.88, 0.823, 26, 44, p.accent, 25,
    );
    stats.push(label(
        0.08,
        0.86,
        0.92,
        0.909,
        &format!("Also check: {} ({})", other.label(), d.value(mode,c,other)),
        36,
        WHITE,
        30,
    ));
    SportsScene {
        card_id: Some(c.efhub_id.clone()),
        heading: c.name.clone(),
        narration: card_narration(d, c,mode),
        diagrams: vec![
            (format!("{} · Card", c.name), spec(0, h)),
            (format!("{} · Stats", c.name), spec(1, stats)),
        ],
    }
}
/// Layout for authorized full card-screen image/video: preserve an uninterrupted
/// aperture across the top. The original aspect ratio is fit by MediaInset,
/// not cropped, traced, re-rendered or isolated from the user's supplied screen.
fn player_with_capture(d: &SportsDataset, c: &SportsCard, index: usize, mode:BuildMode) -> SportsScene {
    let p = palette(&c.role);
    let mut h = vec![
        rect(0., 0., 1., 0.140, p.bg, "none", 0),
        rect(0., 0.49, 1., 1., p.bg, "none", 0),
        rect(0., 0.140, 0.035, 0.49, p.bg, "none", 0),
        rect(0.965, 0.140, 1., 0.49, p.bg, "none", 0),
        rect(0.035, 0.140, 0.965, 0.49, "none", p.accent, 0),
        label(
            0.07,
            0.019,
            0.93,
            0.052,
            &format!("{:02} / {} · {}", index + 1, p.category, c.role),
            35,
            p.accent,
            0,
        ),
    ];
    lines(&mut h, &c.name, 0.065, 0.057, 0.75, 0.134, 20, 57, WHITE, 0);
    h.push(label(
        0.75,
        0.055,
        0.95,
        0.109,
        &d.ovr(mode,c).to_string(),
        88,
        p.accent,
        0,
    ));
    h.push(label(0.75, 0.112, 0.95, 0.139, if mode.is_base(){"BASE OVR"}else{"SMART OVR"}, 29, MUTED, 0));
    h.push(label(
        0.07,
        0.491,
        0.93,
        0.52,
        if mode.is_base(){"User capture · overlay: base"}else{"User capture · overlay: Smart"},
        32,
        p.accent,
        0,
    ));
    let meta = if let Some(t) = &c.community_tier {
        format!("{} cm · {} foot · Community {}", c.height_cm, c.foot, t)
    } else {
        format!(
            "{} cm · {} foot · Condition {}",
            c.height_cm, c.foot, c.live_condition
        )
    };
    h.push(label(0.07, 0.521, 0.93, 0.553, &mode_meta(d,c,mode,meta), 34, MUTED, 0));
    h.push(label(0.07, 0.555, 0.93, 0.585, &c.playstyle, 36, WHITE, 0));
    h.push(label(
        0.07,
        0.935,
        0.93,
        0.975,
        &footer(mode,&d.checked_date),
        31,
        MUTED,
        0,
    ));
    let mut stats = vec![label(
        0.08,
        0.587,
        0.92,
        0.620,
        &format!("{} ATTRIBUTES · 0–{}",if mode.is_base(){"BASE"}else{"SMART"}, d.scale(mode)),
        32,
        p.accent,
        0,
    )];
    let (_, other) = selected_stats(c);
    metric_composition(&mut stats,d,c,mode,index,0.626,0.84);
    let skill = selected_skill(d,c,mode).unwrap_or("No skill listed in snapshot");
    stats.push(label(0.06, 0.844, 0.94, 0.877, skill, 36, p.accent, 24));
    stats.push(label(
        0.08,
        0.884,
        0.92,
        0.921,
        &format!("Also check: {} ({})", other.label(), d.value(mode,c,other)),
        33,
        WHITE,
        28,
    ));
    SportsScene {
        card_id: Some(c.efhub_id.clone()),
        heading: c.name.clone(),
        narration: card_narration(d, c,mode),
        diagrams: vec![
            (format!("{} · Full capture frame", c.name), spec(0, h)),
            (format!("{} · Stats", c.name), spec(1, stats)),
        ],
    }
}
pub fn capture_inset() -> crate::effects::MediaInset {
    crate::effects::MediaInset {
        x: 0.04,
        y: 0.145,
        width: 0.92,
        height: 0.34,
    }
}
fn groups(d: &SportsDataset) -> Vec<(&str, Vec<&SportsCard>)> {
    let mut seen = Vec::<&str>::new();
    let mut map = BTreeMap::<&str, Vec<&SportsCard>>::new();
    for c in &d.cards {
        if !map.contains_key(c.role.as_str()) {
            seen.push(&c.role)
        }
        map.entry(&c.role).or_default().push(c)
    }
    seen.into_iter()
        .map(|r| (r, map.remove(r).unwrap()))
        .collect()
}
fn comparison(d: &SportsDataset, role: &str, cards: &[&SportsCard], mode:BuildMode) -> SportsScene {
    let p = palette(role);
    let mut v = base(p, &d.checked_date,mode);
    let stat = role_stat(role);
    v.push(label(
        0.08,
        0.10,
        0.92,
        0.18,
        &format!("{} COMPARISON", role),
        61,
        p.accent,
        0,
    ));
    v.push(label(
        0.08,
        0.20,
        0.92,
        0.25,
        &format!("{} · {} · 0–{}", stat.label(),mode.label(), d.scale(mode)),
        42,
        WHITE,
        0,
    ));
    v.push(label(
        0.10,
        0.87,
        0.90,
        0.913,
        "Same role, one stat · not a rank",
        35,
        WHITE,
        22,
    ));
    let mut rows = Vec::new();
    for (i, c) in cards.iter().enumerate() {
        let y = 0.30 + i as f64 * 0.133;
        // The player-name column wraps rather than forcing tiny text.
        let delay = 5 + i as u32 * 6;
        let value = d.value(mode,c,stat);
        let dy = y + 0.066;
        lines(
            &mut rows,
            &c.name,
            0.075,
            y,
            0.76,
            y + 0.06,
            24,
            38,
            WHITE,
            delay,
        );
        rows.push(label(
            0.77,
            y,
            0.94,
            y + 0.06,
            &value.to_string(),
            52,
            p.accent,
            delay,
        ));
        rows.push(rect(0.08, dy, 0.92, dy + 0.03, RAIL, "none", delay));
        let len = 0.84 * f64::from(value) / f64::from(d.scale(mode));
        if len >= 0.036 {
            rows.push(metric_fill(0.08,dy,0.08+len,dy+0.03,p.accent,delay+4))
        } else if len >= 0.015 {
            rows.push(line(
                0.08,
                dy + 0.015,
                0.08 + len,
                dy + 0.015,
                p.accent,
                delay + 4,
                18.,
            ))
        }
    }
    SportsScene {
        card_id: None,
        heading: format!("{role} comparison"),
        narration: format!("Compare {} within this role.", stat.label().to_lowercase()),
        diagrams: vec![
            ("Same-role comparison".into(), spec(0, v)),
            ("Comparison bars".into(), spec(1, rows)),
        ],
    }
}
fn closing(d: &SportsDataset, rs: &[(&str, Vec<&SportsCard>)], mode:BuildMode) -> SportsScene {
    let p = palette("CB");
    let mut v = base(p, &d.checked_date,mode);
    v.push(label(
        0.08,
        0.105,
        0.92,
        0.185,
        "PICK FOR YOUR ROLE",
        70,
        WHITE,
        0,
    ));
    v.push(label(
        0.08,
        0.198,
        0.92,
        0.249,
        if mode.is_base(){"Highest listed same-role base stat"}else{"Highest listed same-role Smart stat"},
        40,
        p.accent,
        0,
    ));
    let count = rs.len().min(5);
    let mut matrix = Vec::new();
    for (i, (role, cards)) in rs.iter().take(count).enumerate() {
        let y = 0.29 + i as f64 * 0.112;
        let accent = palette(role).accent;
        let s = role_stat(role);
        let max = cards.iter().map(|c| d.value(mode,c,s)).max().unwrap_or(0);
        let best = cards
            .iter()
            .filter(|c| d.value(mode,c,s) == max)
            .collect::<Vec<_>>();
        matrix.push(rect(
            0.075,
            y,
            0.925,
            y + 0.092,
            p.panel,
            accent,
            5 + i as u32 * 5,
        ));
        matrix.push(label(
            0.09,
            y + 0.008,
            0.43,
            y + 0.084,
            &format!("{} · {} {}", role, s.short(), max),
            33,
            accent,
            5 + i as u32 * 5,
        ));
        let candidate = if best.len() > 1 {
            "Tie · compare cards"
        } else {
            &best[0].name
        };
        lines(
            &mut matrix,
            candidate,
            0.44,
            y + 0.007,
            0.91,
            y + 0.085,
            20,
            41,
            WHITE,
            5 + i as u32 * 5,
        );
    }
    let note = if rs.len() > 5 {
        "First 5 roles shown · review remaining cards"
    } else {
        "One role-specific stat each · no universal rank"
    };
    v.push(label(0.08, 0.865, 0.92, 0.913, note, 32, MUTED, 24));
    SportsScene {
        card_id: None,
        heading: "Role-based choices".into(),
        narration: "Choose the role your squad needs.".into(),
        diagrams: vec![
            ("Role-choice header".into(), spec(0, v)),
            ("Conditional role matrix".into(), spec(1, matrix)),
        ],
    }
}
pub fn build(dataset: &SportsDataset) -> Result<Vec<SportsScene>, String> {
    build_with_media(dataset, &BTreeMap::new())
}
pub fn build_with_media(
    dataset: &SportsDataset,
    mapping: &BTreeMap<String, String>,
) -> Result<Vec<SportsScene>, String> {
    build_mode_with_media(dataset,mapping,BuildMode::Base)
}
pub fn build_mode_with_media(dataset:&SportsDataset,mapping:&BTreeMap<String,String>,mode:BuildMode)->Result<Vec<SportsScene>,String>{
    dataset.validate_mode(mode)?;
    let rs = groups(dataset);
    let mut scenes = vec![intro(dataset,mode)];
    for (i, c) in dataset.cards.iter().enumerate() {
        scenes.push(if mapping.contains_key(&c.efhub_id) {
            player_with_capture(dataset, c, i,mode)
        } else {
            player(dataset, c, i,mode)
        })
    }
    if dataset.cards.len() < 10 {
        if let Some((r, cs)) = rs.iter().find(|(_, v)| (2..=4).contains(&v.len())) {
            scenes.push(comparison(dataset, r, cs,mode))
        }
    }
    scenes.push(closing(dataset, &rs,mode));
    for s in &scenes {
        if !plain(&s.narration, 500, true) || s.narration.len() > 1000 {
            return Err("Generated scene narration exceeds plain text bounds".into());
        }
        for (_, d) in &s.diagrams {
            d.validate()?
        }
    }
    if scenes.len() > 12
        || scenes
            .iter()
            .map(|s| s.narration.chars().count())
            .sum::<usize>()
            > 2000
    {
        return Err("Sports scene script exceeds supported narration batch".into());
    }
    Ok(scenes)
}
/// Allocate reading/narration time on integer frames without knowing or
/// truncating actual Piper output. Every scene gets ≥3s. Additional frames
/// favour longer factual player scripts; brief opening/closing and same-role
/// comparison leave time for exact names/skills. Actual voice lengths are
/// checked by the separate batch action; this is not a speech-speed promise.
pub fn scene_spans(
    scenes: &[SportsScene],
    total: u32,
    fps: u32,
) -> Result<Vec<(u32, u32)>, String> {
    if scenes.is_empty() || fps == 0 || total < scenes.len() as u32 * 3 * fps {
        return Err("Sports scene duration is too short".into());
    }
    let base = 3 * fps;
    let extra = total - base * scenes.len() as u32;
    let weights: Vec<u32> = scenes
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if s.card_id.is_some() {
                (s.narration.chars().count() as u32)
                    .saturating_sub(25)
                    .clamp(18, 70)
            } else if i == 0 {
                10
            } else if i + 1 == scenes.len() {
                3
            } else {
                5
            }
        })
        .collect();
    let sum = weights.iter().sum::<u32>();
    let mut cursor = 0;
    let mut cumulative = 0;
    Ok(weights
        .into_iter()
        .map(|w| {
            let left = cursor;
            let prev = extra * cumulative / sum;
            cumulative += w;
            cursor += base + extra * cumulative / sum - prev;
            (left, cursor)
        })
        .collect())
}
pub fn validate_media_duration(
    scenes: &[SportsScene],
    mapping: &BTreeMap<String, String>,
    assets: &[crate::model::Asset],
    total: u32,
    fps: u32,
) -> Result<(), String> {
    let spans = scene_spans(scenes, total, fps)?;
    for (s, (lo, hi)) in scenes.iter().zip(spans) {
        if let Some(asset_id) = s.card_id.as_ref().and_then(|id| mapping.get(id)) {
            let asset = assets
                .iter()
                .find(|a| &a.id == asset_id)
                .ok_or("Mapped capture missing")?;
            let duration = f64::from(hi - lo) / f64::from(fps);
            if asset.kind == "video" && asset.duration + 1e-6 < duration {
                return Err(format!(
                    "Mapped video for {} is shorter than its {:.2}s card scene; use a full screenshot or a longer clip",
                    s.heading, duration
                ));
            }
        }
    }
    Ok(())
}
pub fn fit_frames(diagram: &mut DiagramSpec, frames: u32) {
    let max = frames.saturating_sub(1) / 3;
    for p in &mut diagram.primitives {
        p.enter_frame = p.enter_frame.min(max);
        p.enter_frames = p.enter_frames.min(max);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Asset;
    fn fixture() -> SportsDataset {
        serde_json::from_str(include_str!("../tests/fixtures/sports_synthetic.json")).unwrap()
    }
    #[test]
    fn smart_build_requires_complete_exact_observed_data_and_preserves_base() {
        let mut d=fixture();
        let base=build(&d).unwrap();
        assert!(build_mode_with_media(&d,&BTreeMap::new(),BuildMode::Smart).is_err());
        for (i,c) in d.cards.iter().enumerate() {
            let stats=crate::sports_build::STATS.iter().map(|k|(k.to_string(),103+i as u16)).collect();
            let allocations=crate::sports_build::ALLOCATIONS.iter().map(|k|(k.to_string(),1)).collect();
            let b=crate::sports_build::TrainedSnapshot{
                build_mode:BuildMode::Smart,player_id:c.efhub_id.clone(),source_url:c.url.clone(),
                checked_date:d.checked_date.clone(),display_ovr:106,points_used:60,points_total:60,
                stats,allocations,stat_bonuses:Default::default(),listed_skills:c.listed_skills.clone(),
                level:None,max_level:Some(30),manager_name:Some("Test Manager".into()),manager_playstyle:None,
                manager_rating:Some(90),manager_proficiencies:Default::default(),boosters:vec![],
                skill_fx_on:None,condition:Some("B".into()),stamina_percent:Some(70),capture_sha256:None,
            };
            d.trained_builds.insert(c.efhub_id.clone(),b);
        }
        let smart=build_mode_with_media(&d,&BTreeMap::new(),BuildMode::Smart).unwrap();
        assert!(smart[1].narration.contains("103 reflexes"));
        assert!(smart[1].diagrams[0].1.primitives.iter().any(|p|p.text=="106"));
        assert!(smart[1].diagrams[0].1.primitives.iter().any(|p|p.text=="SMART OVR"));
        assert!(smart[1].diagrams[1].1.primitives.iter().any(|p|p.text=="KEY SMART ATTRIBUTES · 0–120"));
        assert_eq!(build(&d).unwrap()[1].narration,base[1].narration);
        let first=d.cards[0].efhub_id.clone();
        d.trained_builds.get_mut(&first).unwrap().points_used=59;
        assert!(d.validate_mode(BuildMode::Smart).is_err());
        d.trained_builds.remove(&first);
        assert!(d.validate_mode(BuildMode::Smart).is_err());
        assert!(d.validate_mode(BuildMode::Base).is_ok());
    }
    #[test]
    fn optional_actual_observed_smart_fixture() {
        let Ok(path)=std::env::var("EG_SMART_DATASET_TEST") else{return};
        let d:SportsDataset=serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let scenes=build_mode_with_media(&d,&BTreeMap::new(),BuildMode::Smart).unwrap();
        assert_eq!(scenes.len(),10);
        assert!(scenes[1].narration.contains("102 tackling"));
        for (i,c) in d.cards.iter().enumerate() {
            let observed=d.trained_builds[&c.efhub_id].display_ovr.to_string();
            assert!(scenes[i+1].diagrams[0].1.primitives.iter().any(|p|p.text==observed));
            let label=role_stat(&c.role).label();
            assert!(scenes[i+1].diagrams[1].1.primitives.iter().any(|p|p.text==label));
        }
    }
    #[test]
    fn sports_snapshot_schema_and_exact_role_analysis() {
        let d = fixture();
        assert!(d.validate().is_ok());
        let scenes = build(&d).unwrap();
        assert_eq!(scenes.len(), 6);
        let spans = scene_spans(&scenes, 45 * 30, 30).unwrap();
        assert_eq!(spans.first().unwrap().0, 0);
        assert_eq!(spans.last().unwrap().1, 45 * 30);
        assert!(spans.windows(2).all(|w| w[0].1 == w[1].0));
        assert!(spans.iter().all(|(a, b)| b - a >= 90));
        assert!(scenes[1].narration.contains("GK Penalty Saver"));
        assert!(scenes[1].narration.contains("reflexes"));

        assert_eq!(scenes.iter().filter(|s| s.card_id.is_some()).count(), 3);
        let stats = &scenes[1].diagrams[1].1.primitives;
        let wanted = d.cards[0].gk_reflexes.to_string();
        assert!(stats.iter().any(|p| p.text == "GK reflexes"));
        assert!(stats.iter().any(|p| p.text == wanted));
        let mut bad = d.clone();
        bad.cards[0].url = "https://example.invalid/player".into();
        assert!(bad.validate().is_err());
        bad = d.clone();
        bad.cards[0].gk_reflexes = 121;
        assert!(bad.validate().is_err());
        bad = d.clone();
        bad.cards[1].efhub_id = bad.cards[0].efhub_id.clone();
        assert!(bad.validate().is_err());
        bad = d.clone();
        bad.cards[0].community_tier = Some("S+".into());
        assert!(bad.validate().is_err());
        bad = d.clone();
        bad.checked_date = "2026-02-29".into();
        assert!(bad.validate().is_err());
        bad = d.clone();
        bad.condition_note = "Not base values".into();
        assert!(bad.validate().is_err());
        let mut j = serde_json::to_value(&d).unwrap();
        j["cards"][0]["image_url"] = serde_json::json!("https://example.invalid/art.png");
        assert!(serde_json::from_value::<SportsDataset>(j).is_err());
    }
    #[test]
    fn sports_full_capture_mapping_bounds_and_aperture() {
        let d = fixture();
        let id = "0123456789abcdef0123456789abcdef";
        let a = Asset {
            id: id.into(),
            name: "synthetic full capture.png".into(),
            kind: "image".into(),
            url: format!("/media/{id}.png"),
            duration: 0.,
            source: None,
            voiceover: None,
            efhub_capture: None,
        };
        let m = BTreeMap::from([(d.cards[0].efhub_id.clone(), id.into())]);
        assert!(validate_media(&d, &m, &[a.clone()]).is_ok());
        assert!(capture_inset().validate().is_ok());
        let scenes = build_with_media(&d, &m).unwrap();
        assert!(
            scenes[1].diagrams[0]
                .1
                .primitives
                .iter()
                .all(|p| p.kind != Kind::Rect
                    || p.fill == "none"
                    || p.y2 <= 0.145
                    || p.y >= 0.485
                    || p.x2 <= 0.04
                    || p.x >= 0.96)
        );
        let mut bad = a.clone();
        bad.url = "https://example.invalid/art.png".into();
        assert!(validate_media(&d, &m, &[bad]).is_err());
        let mut bad = a;
        bad.kind = "video".into();
        bad.url = format!("/media/{id}.mp4");
        bad.duration = 0.5;
        assert!(validate_media_duration(&scenes, &m, &[bad], 540, 30).is_err());
    }
}
