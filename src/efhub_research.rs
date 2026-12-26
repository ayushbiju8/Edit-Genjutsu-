//! Optional user-invoked EFHub factual reference reader. No general fetcher,
//! external model input, media download, account, hidden API, or bulk crawl.
//! Strict public SSR/embedded-data cross-check; unsupported markup fails closed.
use crate::sports::{SportsCard, SportsDataset};
use crate::{Api, App, busy, conflict, err, require_context};
use axum::{Json, extract::State, http::HeaderMap, response::IntoResponse};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    process::Stdio,
    sync::{LazyLock, atomic::Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    sync::{Mutex, Semaphore, watch},
    time::{sleep, timeout},
};

const HOST: &str = "efhub.com";
const UA: &str = "Edit-Genjutsu/0.11 (local user-invoked factual reference reader)";
const MAX_HTML: usize = 2 * 1024 * 1024;
const MAX_ROBOTS: usize = 64 * 1024;
const MAX_NODES: usize = 40000;
const MAX_CARDS: usize = 7;
const MIN_DELAY: Duration = Duration::from_secs(5);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(125);
static RUN: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(1));
static LAST_REQUEST: LazyLock<Mutex<Option<(Instant, Duration)>>> =
    LazyLock::new(|| Mutex::new(None));
static RATE_LIMIT_UNTIL: LazyLock<Mutex<Option<Instant>>> = LazyLock::new(|| Mutex::new(None));
struct ActiveResearch {
    request_id: String,
    project_id: String,
    revision: u64,
    cancel: watch::Sender<bool>,
}
static ACTIVE: LazyLock<Mutex<Option<ActiveResearch>>> = LazyLock::new(|| Mutex::new(None));
fn valid_request_id(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

const PLAYER_PREFIX: &str = "/players/";
const TIER_PREFIX: &str = "/tier-list/community/";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    request_id: String,
    project_id: String,
    revision: u64,
    query: String,
    #[serde(default)]
    mode: ResearchMode,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ResearchMode {
    #[default]
    NativeBase,
    BrowserBase,
    BrowserSmart,
}
impl ResearchMode {
    fn browser(self) -> bool {
        self != Self::NativeBase
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Query {
    Tier(String),
    Players(Vec<String>),
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 20
        && !id.starts_with('0')
        && id.bytes().all(|b| b.is_ascii_digit())
        && id.parse::<u64>().is_ok()
}
fn valid_tier_id(id: &str) -> bool {
    (1..=80).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn canonical_url(path: &str) -> String {
    format!("https://{HOST}{path}")
}
fn exact_path(raw: &str) -> Result<String, String> {
    let u = Url::parse(raw).map_err(|_| "Enter an exact public EFHub URL")?;
    if u.scheme() != "https"
        || u.host_str() != Some(HOST)
        || u.port().is_some()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
        || raw != format!("https://{HOST}{}", u.path())
    {
        return Err(
            "Only canonical HTTPS efhub.com player or community tier-list URLs are accepted".into(),
        );
    }
    Ok(u.path().into())
}
fn parse_query(raw: &str) -> Result<Query, String> {
    if raw.len() > 1400
        || raw
            .chars()
            .any(|c| c.is_control() && !c.is_ascii_whitespace())
    {
        return Err("Enter one tier-list URL or one to seven exact player IDs/URLs".into());
    }
    let entries: Vec<_> = raw
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|s| !s.is_empty())
        .collect();
    if entries.is_empty() || entries.len() > MAX_CARDS {
        return Err("Enter one tier-list URL or one to seven exact player IDs/URLs".into());
    }
    let mut ids = Vec::new();
    for x in &entries {
        let id = if valid_id(x) {
            x.to_string()
        } else {
            let path = exact_path(x)?;
            if let Some(tier) = path.strip_prefix(TIER_PREFIX) {
                if entries.len() != 1 || !valid_tier_id(tier) {
                    return Err("Enter one exact community tier-list URL on its own".into());
                }
                return Ok(Query::Tier(tier.into()));
            }
            path.strip_prefix(PLAYER_PREFIX)
                .filter(|id| valid_id(id))
                .ok_or("Only exact EFHub player IDs or player pages are accepted")?
                .into()
        };
        if ids.contains(&id) {
            return Err("Duplicate player ID; review exact variants".into());
        }
        ids.push(id);
    }
    Ok(Query::Players(ids))
}

// Minimal bounded DOM reader for actual SSR markup. No JS execution, external
// assets, arbitrary selectors or HTML material exposed to the caller.
#[derive(Default)]
struct Node {
    tag: String,
    text: String,
    parent: Option<usize>,
    children: Vec<usize>,
    attrs: HashMap<String, String>,
}
struct Dom(Vec<Node>);
fn normalized(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn entities(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        if let Some(j) = rest.find(';').filter(|j| *j <= 12) {
            let k = &rest[..j];
            let c = match k {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                "rsquo" => Some('’'),
                "lsquo" => Some('‘'),
                "hellip" => Some('…'),
                _ if k.starts_with("#x") || k.starts_with("#X") => u32::from_str_radix(&k[2..], 16)
                    .ok()
                    .and_then(char::from_u32),
                _ if k.starts_with('#') => k[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = c {
                out.push(c);
                rest = &rest[j + 1..];
                continue;
            }
        }
        out.push('&');
    }
    out.push_str(rest);
    out
}
fn attribute_map(mut s: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    while !s.trim_start().is_empty() {
        s = s.trim_start();
        if s.starts_with('/') {
            break;
        }
        let end = s
            .find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/')
            .unwrap_or(s.len());
        if end == 0 {
            break;
        }
        let key = s[..end].to_ascii_lowercase();
        s = s[end..].trim_start();
        let mut value = "";
        if let Some(rest) = s.strip_prefix('=') {
            s = rest.trim_start();
            if s.starts_with('"') || s.starts_with('\'') {
                let q = s.as_bytes()[0] as char;
                s = &s[1..];
                if let Some(i) = s.find(q) {
                    value = &s[..i];
                    s = &s[i + 1..]
                } else {
                    break;
                }
            } else {
                let end = s.find(char::is_whitespace).unwrap_or(s.len());
                value = &s[..end];
                s = &s[end..];
            }
        }
        if matches!(
            key.as_str(),
            "id" | "class"
                | "data-tier"
                | "src"
                | "alt"
                | "title"
                | "aria-pressed"
                | "href"
                | "rel"
        ) && value.len() <= 2048
        {
            out.insert(key, entities(value));
        }
    }
    out
}
impl Dom {
    fn parse(html: &str) -> Result<Self, String> {
        if html.len() > MAX_HTML {
            return Err("Public page exceeds HTML limit".into());
        }
        let mut nodes = vec![Node::default()];
        let mut stack = vec![0usize];
        let mut rest = html;
        while !rest.is_empty() {
            let parent = *stack.last().ok_or("HTML parser lost root")?;
            let Some(i) = rest.find('<') else {
                nodes[parent].text.push_str(&entities(rest));
                break;
            };
            if i > 0 {
                nodes[parent].text.push_str(&entities(&rest[..i]));
                rest = &rest[i..];
            }
            if rest.starts_with("<!--") {
                let n = rest.find("-->").ok_or("Incomplete public HTML comment")?;
                rest = &rest[n + 3..];
                continue;
            }
            let mut quoted = None;
            let mut end = None;
            for (i, c) in rest.char_indices().skip(1) {
                if let Some(q) = quoted {
                    if c == q {
                        quoted = None
                    }
                } else if c == '\'' || c == '"' {
                    quoted = Some(c)
                } else if c == '>' {
                    end = Some(i);
                    break;
                }
            }
            let i = end.ok_or("Incomplete public HTML tag")?;
            let tag = rest[1..i].trim();
            rest = &rest[i + 1..];
            if tag.starts_with('!') || tag.starts_with('?') {
                continue;
            }
            if let Some(close) = tag.strip_prefix('/') {
                let name = close.trim().to_ascii_lowercase();
                if let Some(n) = stack.iter().rposition(|&i| nodes[i].tag == name) {
                    if n > 0 {
                        stack.truncate(n)
                    }
                }
                continue;
            }
            let name_end = tag
                .find(|c: char| c.is_ascii_whitespace() || c == '/')
                .unwrap_or(tag.len());
            let name = tag[..name_end].to_ascii_lowercase();
            if name.is_empty() {
                continue;
            }
            if ["script", "style", "template"].contains(&name.as_str()) {
                let marker = format!("</{name}>");
                let i = rest
                    .find(&marker)
                    .ok_or("Unsupported public HTML script/template")?;
                rest = &rest[i + marker.len()..];
                continue;
            }
            if nodes.len() >= MAX_NODES || stack.len() > 160 {
                return Err("Public HTML structure exceeds limits".into());
            }
            let void = [
                "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta",
                "param", "source", "track", "wbr",
            ]
            .contains(&name.as_str());
            let idx = nodes.len();
            nodes.push(Node {
                tag: name,
                attrs: attribute_map(&tag[name_end..]),
                parent: Some(parent),
                ..Node::default()
            });
            nodes[parent].children.push(idx);
            if !void && !tag.ends_with('/') {
                stack.push(idx)
            }
        }
        Ok(Self(nodes))
    }
    fn attr(&self, i: usize, k: &str) -> Option<&str> {
        self.0[i].attrs.get(k).map(String::as_str)
    }
    fn direct(&self, i: usize) -> String {
        normalized(&self.0[i].text)
    }
    fn descendants(&self, i: usize) -> Vec<usize> {
        let mut order = Vec::new();
        let mut stack = vec![i];
        while let Some(i) = stack.pop() {
            order.push(i);
            stack.extend(self.0[i].children.iter().rev().copied())
        }
        order
    }
    fn text(&self, i: usize) -> String {
        let mut out = String::new();
        for i in self.descendants(i) {
            let t = self.direct(i);
            if !t.is_empty() {
                out.push(' ');
                out.push_str(&t)
            }
        }
        normalized(&out)
    }
    fn only(&self, root: usize, p: impl Fn(usize) -> bool) -> Result<usize, String> {
        let mut it = self.descendants(root).into_iter().filter(|&i| p(i));
        let i = it.next().ok_or("Required public page element missing")?;
        if it.next().is_some() {
            return Err("Ambiguous public page element".into());
        }
        Ok(i)
    }
    fn parent(&self, i: usize) -> Result<usize, String> {
        self.0[i]
            .parent
            .ok_or("Public element missing expected parent".into())
    }
}
// Decode only Next SSR text chunks as JSON strings; never evaluate script.
// Do not retain unrelated page data or inspect account-specific props.
fn flight(html: &str) -> Result<String, String> {
    const MARK: &str = "<script>self.__next_f.push(";
    const END: &str = ")</script>";
    let mut out = String::new();
    let mut rest = html;
    for _ in 0..128 {
        let Some(i) = rest.find(MARK) else { break };
        rest = &rest[i + MARK.len()..];
        let n = rest.find(END).ok_or("Invalid embedded reference chunk")?;
        let v: Value =
            serde_json::from_str(&rest[..n]).map_err(|_| "Invalid embedded reference JSON")?;
        if v[0].as_u64() == Some(1) {
            let s = v[1].as_str().ok_or("Invalid embedded text chunk")?;
            if out.len() + s.len() > MAX_HTML {
                return Err("Embedded reference data exceeds limit".into());
            }
            out.push_str(s);
        }
        rest = &rest[n + END.len()..];
    }
    if out.is_empty() {
        return Err("Public page no longer exposes supported embedded reference facts".into());
    }
    Ok(out)
}
fn field_matching(
    raw: &str,
    key: &str,
    start: char,
    accept: impl Fn(&Value) -> bool,
) -> Result<Value, String> {
    let marker = format!("\"{key}\":");
    let mut found = None;
    let mut scans = 0;
    for (i, _) in raw.match_indices(&marker) {
        let s = raw[i + marker.len()..].trim_start();
        if !s.starts_with(start) {
            continue;
        }
        scans += 1;
        if scans > 12 {
            return Err("Ambiguous embedded field".into());
        }
        let v = serde_json::Deserializer::from_str(s)
            .into_iter::<Value>()
            .next()
            .ok_or("Missing embedded field")?
            .map_err(|_| "Invalid embedded field")?;
        if accept(&v) {
            if found.is_some() {
                return Err("Ambiguous embedded reference facts".into());
            }
            found = Some(v)
        }
    }
    found.ok_or_else(|| "Required embedded reference facts missing".into())
}
fn str_field<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v[key]
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 180 && !s.chars().any(char::is_control))
        .ok_or_else(|| format!("Missing/invalid factual field {key}"))
}
fn num(v: &Value, key: &str) -> Result<u16, String> {
    v[key]
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .ok_or_else(|| format!("Missing/invalid numeric field {key}"))
}
fn integer(text: &str) -> Result<u16, String> {
    text.parse::<u16>()
        .map_err(|_| "Invalid rendered number".into())
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct TierItem {
    id: String,
    tier: String,
    name: String,
    role: String,
    ovr: u16,
}
#[derive(Clone, Debug)]
struct TierList {
    submissions: u32,
    items: Vec<TierItem>,
}
fn parse_tier(html: &str, exact: &str) -> Result<TierList, String> {
    let d = Dom::parse(html)?;
    // Current public tier pages omit canonical link; if one exists it must
    // match. The fixed HTTPS request + exact embedded list ID and visible
    // complete roster are mandatory regardless.
    let canonical: Vec<_> = d
        .descendants(0)
        .into_iter()
        .filter(|&i| d.0[i].tag == "link" && d.attr(i, "rel") == Some("canonical"))
        .collect();
    if canonical.len() > 1
        || canonical.first().is_some_and(|&i| {
            d.attr(i, "href") != Some(canonical_url(&format!("{TIER_PREFIX}{exact}")).as_str())
        })
    {
        return Err("Tier page canonical identity differs from requested URL".into());
    }
    let f = flight(html)?;
    let list = field_matching(&f, "list", '{', |v| {
        v["id"].as_str() == Some(exact) && v["playerIDs"].is_array()
    })?;
    let title = str_field(&list, "title")?;
    let title_node = d.only(0, |i| d.0[i].tag == "title")?;
    if d.text(title_node) != format!("{title} | eFHUB") {
        return Err("Rendered campaign title differs from exact list reference".into());
    }
    let ids = list["playerIDs"]
        .as_array()
        .ok_or("Missing exact player IDs")?;
    if ids.is_empty() || ids.len() > MAX_CARDS {
        return Err(
            "Tier list must contain one to seven exact cards; use manual JSON for larger sets"
                .into(),
        );
    }
    let mut expected = HashSet::new();
    for id in ids {
        if !expected.insert(
            id.as_str()
                .filter(|s| valid_id(s))
                .ok_or("Invalid tier card ID")?,
        ) {
            return Err("Duplicate tier card ID".into());
        }
    }
    let submissions = list["submissionCount"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or("Invalid observed community submission count")?;
    let counts = d
        .descendants(0)
        .into_iter()
        .filter(|&i| d.0[i].tag == "span")
        .map(|i| d.text(i).replace(',', ""))
        .collect::<Vec<_>>();
    if !counts
        .iter()
        .any(|t| t == &format!("{} players", ids.len()))
        || !counts
            .iter()
            .any(|t| t == &format!("{submissions} submissions"))
    {
        return Err("Rendered community counts differ from embedded public snapshot".into());
    }
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    // Visible tier rows contain exact card IDs in SSR markup. Inspect only
    // the numeric identifier, never request or return image URLs.
    for i in d.descendants(0) {
        let Some(tier) = d.attr(i, "data-tier") else {
            continue;
        };
        if !["S+", "S", "A", "B", "C", "D", "E", "F"].contains(&tier) {
            continue;
        }
        if d.direct(i) != tier && d.text(i) != tier {
            continue;
        }
        let row = d.parent(i)?;
        for image in d
            .descendants(row)
            .into_iter()
            .filter(|&n| d.0[n].tag == "img")
        {
            let Some(src) = d.attr(image, "src") else {
                continue;
            };
            let Some(id) = src
                .strip_prefix("https://efimg.com/efootballhub22/images/player_cards/")
                .and_then(|s| s.strip_suffix("_l.png"))
            else {
                continue;
            };
            if !expected.contains(id) || !seen.insert(id) {
                return Err("Tier card markup differs from exact unique public IDs".into());
            }
            let card_parent = d.parent(image)?;
            let text = d.text(card_parent);
            let mut tokens = text.split_whitespace();
            let ovr = integer(tokens.next().ok_or("Missing visible tier OVR")?)?;
            let role = tokens
                .next()
                .ok_or("Missing visible tier role")?
                .to_string();
            let name = tokens.collect::<Vec<_>>().join(" ");
            if name.is_empty() || d.attr(image, "alt") != Some(name.as_str()) {
                return Err("Ambiguous rendered tier card name".into());
            }
            items.push(TierItem {
                id: id.into(),
                tier: tier.into(),
                name,
                role,
                ovr,
            });
        }
    }
    if seen != expected || items.len() != ids.len() {
        return Err("Could not verify all exact rendered tier cards".into());
    }
    Ok(TierList { submissions, items })
}
const STATS: [(&str, &str, &str); 26] = [
    (
        "attacking_awareness",
        "offensiveAwareness",
        "Attacking Awareness",
    ),
    ("ball_control", "ballControl", "Ball Control"),
    ("dribbling", "dribbling", "Dribbling"),
    ("tight_possession", "tightPossession", "Tight Possession"),
    ("low_pass", "lowPass", "Low Pass"),
    ("lofted_pass", "loftedPass", "Lofted Pass"),
    ("finishing", "finishing", "Finishing"),
    ("heading", "heading", "Heading"),
    ("set_piece_taking", "setPieceTaking", "Set Piece Taking"),
    ("curl", "curl", "Curl"),
    (
        "defensive_awareness",
        "defensiveAwareness",
        "Defensive Awareness",
    ),
    (
        "defensive_engagement",
        "defensiveEngagement",
        "Defensive Engagement",
    ),
    ("tackling", "ballWinning", "Tackling"),
    ("aggression", "aggression", "Aggression"),
    ("gk_awareness", "gkAwareness", "GK Awareness"),
    ("gk_catching", "gkCatching", "GK Catching"),
    ("gk_parrying", "gkClearing", "GK Parrying"),
    ("gk_reflexes", "gkReflexes", "GK Reflexes"),
    ("gk_reach", "gkReach", "GK Reach"),
    ("speed", "speed", "Speed"),
    ("acceleration", "acceleration", "Acceleration"),
    ("kicking_power", "kickingPower", "Kicking Power"),
    ("jumping", "jump", "Jumping"),
    ("physical_contact", "physicalContact", "Physical Contact"),
    ("balance", "balance", "Balance"),
    ("stamina", "stamina", "Stamina"),
];
fn visible_pair(d: &Dom, root: usize, label: &str) -> Result<String, String> {
    let i = d.only(root, |i| d.0[i].tag == "p" && d.direct(i) == label)?;
    let p = d.parent(i)?;
    let child = &d.0[p].children;
    if child.len() != 2 || child[0] != i || d.0[child[1]].tag != "p" {
        return Err(format!("Ambiguous visible {label}"));
    }
    Ok(d.text(child[1]))
}
fn visible_stat(d: &Dom, root: usize, label: &str) -> Result<u16, String> {
    let mut values = Vec::new();
    for i in d.descendants(root) {
        if d.0[i].tag != "span" || d.direct(i) != label {
            continue;
        }
        let p = d.parent(i)?;
        let child = &d.0[p].children;
        if child.len() != 2 || child[0] != i || d.0[child[1]].tag != "div" {
            continue;
        }
        if let Ok(n) = integer(&d.text(child[1])) {
            values.push(n)
        }
    }
    if values.len() != 1 {
        return Err(format!("Missing or ambiguous rendered stat {label}"));
    }
    Ok(values[0])
}
fn parse_player(html: &str, id: &str, tier: Option<&TierItem>) -> Result<SportsCard, String> {
    let d = Dom::parse(html)?;
    let canonical = d.only(0, |i| {
        d.0[i].tag == "link" && d.attr(i, "rel") == Some("canonical")
    })?;
    let url = canonical_url(&format!("{PLAYER_PREFIX}{id}"));
    if d.attr(canonical, "href") != Some(url.as_str()) {
        return Err("Player canonical identity does not match exact requested card".into());
    }
    let root = d.only(0, |i| d.attr(i, "id") == Some("player-screenshot-root"))?;
    let f = flight(html)?;
    let player = field_matching(&f, "player", '{', |v| {
        v["id"].as_str() == Some(id) && v["playerId"].as_str() == Some(id)
    })?;
    let base = field_matching(&f, "baseStats", '{', |v| v["offensiveAwareness"].is_u64())?;
    let skill_keys = field_matching(&f, "playerSkills", '[', |v| {
        v.as_array()
            .is_some_and(|a| !a.is_empty() && a.iter().all(Value::is_string))
    })?;
    let name = str_field(&player, "name")?;
    let role = str_field(&player, "position")?;
    let ovr = num(&player, "overallRating")?;
    let title = d.only(0, |i| d.0[i].tag == "title")?;
    if d.text(title) != format!("{name} — {ovr} OVR | eFHUB") {
        return Err("Rendered base OVR or exact player name differs from embedded facts".into());
    }
    if let Some(t) = tier {
        if t.id != id || t.name != name || t.role != role || t.ovr != ovr {
            return Err(
                "Tier roster and exact player page disagree; review current variants".into(),
            );
        }
    }
    let mut styles = HashSet::new();
    for h1 in d
        .descendants(root)
        .into_iter()
        .filter(|&i| d.0[i].tag == "h1")
    {
        if d.text(h1) != name {
            return Err("Ambiguous rendered player heading".into());
        }
        let p = d.parent(h1)?;
        let ps: Vec<_> = d.0[p]
            .children
            .iter()
            .copied()
            .filter(|&i| d.0[i].tag == "p")
            .collect();
        // Responsive desktop may combine offensive + defensive style labels
        // in one paragraph while mobile renders two. Preserve both visible
        // labels in order and require the responsive variants to agree.
        let mut style_labels = Vec::new();
        for p in ps {
            let mut leaf: Vec<String> = d
                .descendants(p)
                .into_iter()
                .filter(|&i| {
                    d.0[i].tag == "span" && !d.direct(i).is_empty() && d.0[i].children.is_empty()
                })
                .map(|i| d.direct(i))
                .collect();
            if leaf.is_empty() {
                leaf.push(d.text(p))
            }
            style_labels.extend(leaf);
        }
        if !(1..=2).contains(&style_labels.len()) || style_labels.iter().any(|s| s.is_empty()) {
            return Err("Missing or ambiguous rendered playing style".into());
        }
        styles.insert(style_labels.join(" / "));
    }
    if styles.len() != 1 {
        return Err("Missing or ambiguous playing style".into());
    }
    let style = styles.into_iter().next().unwrap();
    if style.trim().is_empty() {
        return Err("Empty playing style".into());
    }
    let verified_role = d.descendants(root).into_iter().any(|i| {
        let children = &d.0[i].children;
        children.len() == 2
            && d.0[children[0]].tag == "span"
            && d.0[children[1]].tag == "span"
            && d.direct(children[0]) == ovr.to_string()
            && d.direct(children[1]) == role
    });
    if !verified_role {
        return Err("Rendered rating/position pair missing".into());
    }
    let height = num(&player, "height")?;
    let weight = num(&player, "weight")?;
    let age = num(&player, "age")?;
    let foot = str_field(&player, "preferredFoot")?;
    if visible_pair(&d, root, "Height")? != format!("{height}cm")
        || visible_pair(&d, root, "Weight")? != format!("{weight}kg")
        || visible_pair(&d, root, "Age")? != age.to_string()
        || visible_pair(&d, root, "Foot")? != foot
    {
        return Err("Rendered player facts differ from embedded metadata".into());
    }
    let live = visible_pair(&d, root, "Condition")?;
    if !["A", "B", "C", "D", "E"].contains(&live.as_str()) {
        return Err("Unknown visible live condition".into());
    }
    let points = d.only(root, |i| d.0[i].tag == "span" && d.direct(i) == "Points")?;
    if d.0[points]
        .children
        .first()
        .is_none_or(|&i| d.text(i) != "0")
    {
        return Err("Progression points are not verified zero".into());
    }
    let offs: Vec<_> = d
        .descendants(root)
        .into_iter()
        .filter(|&i| d.0[i].tag == "img" && d.attr(i, "alt") == Some("Booster off"))
        .collect();
    if offs.len() != 2
        || offs.iter().any(|&i| {
            d.parent(i).ok().is_none_or(|p| {
                d.0[p].tag != "button" || d.attr(p, "aria-pressed") != Some("false")
            })
        })
    {
        return Err("Both boosters must visibly be off".into());
    }
    let managers: Vec<_> = d
        .descendants(root)
        .into_iter()
        .filter(|&i| d.0[i].tag == "p" && d.direct(i) == "Select a Manager")
        .collect();
    // Responsive desktop/mobile views may duplicate the same control. Both
    // must agree, never silently choose conflicting build state.
    if managers.is_empty() || managers.len() > 2 {
        return Err("Default manager display missing or ambiguous".into());
    }
    for manager in managers {
        if d.text(d.parent(d.parent(manager)?)?) != "70 Select a Manager" {
            return Err("Default manager display not verified".into());
        }
    }
    let fx = d.only(root, |i| d.0[i].tag == "button" && d.text(i) == "Skill FX")?;
    if d.attr(fx, "aria-pressed") != Some("false") {
        return Err("Skill FX not verified off".into());
    }
    let heading = d.only(root, |i| d.0[i].tag == "h3" && d.text(i) == "Skills")?;
    let skills_root = d.parent(d.parent(heading)?)?;
    let mut labels = Vec::new();
    for i in d
        .descendants(skills_root)
        .into_iter()
        .filter(|&i| d.0[i].tag == "button")
    {
        let spans: Vec<_> = d.0[i]
            .children
            .iter()
            .copied()
            .filter(|&i| d.0[i].tag == "span" && !d.text(i).is_empty())
            .collect();
        if spans.len() == 1 {
            let label = d.text(spans[0]);
            if labels.contains(&label) || label.len() > 100 {
                return Err("Ambiguous visible skills".into());
            }
            labels.push(label);
        }
    }
    let keys = skill_keys.as_array().ok_or("Missing base skill list")?;
    if labels.is_empty() || labels.len() != keys.len() || labels.len() > 30 {
        return Err("Rendered skills do not match exact embedded base skill count".into());
    }
    let mut card = json!({
       "name":name,"efhub_id":id,"role":role,"base_ovr":ovr,"playstyle":style,
       "height_cm":height,"weight_kg":weight,"age":age,"foot":foot,"live_condition":live,
       "listed_skills":labels.join("; "),"url":url
    });
    if let Some(t) = tier {
        card["community_tier"] = json!(t.tier)
    }
    for (flat, embedded, label) in STATS {
        let n = num(&base, embedded)?;
        if visible_stat(&d, root, label)? != n {
            return Err(format!(
                "Rendered {label} differs from base stat; no adjusted builds accepted"
            ));
        }
        card[flat] = json!(n);
    }
    serde_json::from_value(card)
        .map_err(|_| "Extracted card does not match the strict sports dataset schema".into())
}

// Reference-only access with explicit crawl-delay adherence. Conservative
// robots interpretation: a matching deny or changed use signal fails closed;
// no challenge solving, private APIs, authentication or redirects.
#[derive(Default)]
struct RobotsGroup {
    agents: Vec<String>,
    directives: Vec<(String, String)>,
}
struct RobotsPolicy {
    delay: Duration,
    denied: Vec<String>,
}
impl RobotsPolicy {
    fn allows(&self, path: &str) -> bool {
        !self.denied.iter().any(|rule| {
            let prefix = rule.split('*').next().unwrap_or("").trim_end_matches('$');
            if rule.ends_with('$') && !rule.contains('*') {
                path == prefix
            } else {
                path.starts_with(prefix)
            }
        })
    }
}
fn parse_robots(text: &str) -> Result<RobotsPolicy, String> {
    let mut groups = Vec::new();
    let mut group = RobotsGroup::default();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let value = v.trim().to_string();
        if key == "user-agent" {
            if !group.directives.is_empty() {
                groups.push(std::mem::take(&mut group))
            }
            group.agents.push(value.to_ascii_lowercase());
        } else if !group.agents.is_empty() {
            group.directives.push((key, value))
        }
    }
    if !group.agents.is_empty() {
        groups.push(group)
    }
    let mut matched = false;
    let mut allow = false;
    let mut denied = Vec::new();
    let mut delay = MIN_DELAY;
    for g in groups.into_iter().filter(|g| {
        g.agents
            .iter()
            .any(|a| a == "*" || a == "edit-genjutsu" || a.starts_with("edit-genjutsu/"))
    }) {
        matched = true;
        for (k, v) in g.directives {
            match k.as_str() {
                "allow" if v == "/" => allow = true,
                "disallow" if !v.is_empty() => denied.push(v),
                "crawl-delay" => {
                    let seconds = v
                        .parse::<f64>()
                        .ok()
                        .filter(|n| n.is_finite() && (0. ..=10.).contains(n))
                        .ok_or("Public reference crawl-delay exceeds bounded reader policy")?;
                    delay = delay.max(Duration::from_secs_f64(seconds));
                }
                "content-signal" => {
                    for signal in v.split(',') {
                        if let Some((key, value)) = signal.trim().split_once('=') {
                            if key.trim().eq_ignore_ascii_case("use")
                                && !value.trim().eq_ignore_ascii_case("reference")
                            {
                                return Err("EFHub public reference-use policy changed; use manually supplied facts instead".into());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if !matched || !allow {
        return Err(
            "Public robots policy does not clearly allow this bounded reference reader".into(),
        );
    }
    Ok(RobotsPolicy { delay, denied })
}
// Shared local reservation for a hypothetical *separately approved* exact
// EFHub reference action. This is pacing only, not authorization or URL
// validation. Current factual adapter always validates its fixed path first.
pub(crate) async fn reserve_reference_slot(delay: Duration) -> Result<(), String> {
    let delay = delay.max(MIN_DELAY);
    {
        let cooldown = RATE_LIMIT_UNTIL.lock().await;
        if cooldown.is_some_and(|until| Instant::now() < until) {
            return Err(
                "EFHub requested a rate-limit cooldown; no request or retry was made".into(),
            );
        }
    }
    {
        let mut last = LAST_REQUEST.lock().await;
        if let Some((t, previous_delay)) = *last {
            if let Some(wait) = delay.max(previous_delay).checked_sub(t.elapsed()) {
                sleep(wait).await
            }
        }
        *last = Some((Instant::now(), delay));
    }
    Ok(())
}
/// Separate, explicitly invoked contextual viewport capture shares the same
/// local reference lock, robots checks and cooldown. This is not a licence or
/// authorization to republish artwork, nor a general browser fetcher.
pub(crate) struct CapturePermit {
    _permit: tokio::sync::SemaphorePermit<'static>,
    pub delay: Duration,
}
pub(crate) async fn capture_permit(ids: &[String]) -> Result<CapturePermit, String> {
    if ids.is_empty() || ids.len() > MAX_CARDS || ids.iter().any(|id| !valid_id(id)) {
        return Err("Choose one to seven exact EFHub player IDs".into());
    }
    let permit = RUN
        .try_acquire()
        .map_err(|_| "Another EFHub reference action is running")?;
    // Capture is an explicitly chosen local browser operation, not a
    // fallback from a denied or failed native reference request. Read the
    // fixed robots page with that same selected transport and honor the same
    // policy, shared permit and cooldown before any card navigation.
    if std::env::var("EG_ENABLE_EFHUB_CAPTURE").as_deref() != Ok("1") {
        return Err("Enable optional local contextual capture first".into());
    }
    let helper = browser_helper_path()?;
    let robots = browser_fetch(&helper, "/robots.txt", false, MAX_ROBOTS, MIN_DELAY).await?;
    let policy = parse_robots(&robots.page)?;
    if ids
        .iter()
        .any(|id| !policy.allows(&format!("{PLAYER_PREFIX}{id}")))
    {
        return Err("Public robots policy denies a selected player page".into());
    }
    Ok(CapturePermit {
        _permit: permit,
        delay: policy.delay,
    })
}
/// Conservatively reserve from the completion of a browser activity, since
/// browser navigation and ordinary page resource loading are not our SSR GET.
pub(crate) async fn finish_capture_slot(delay: Duration, retry_after: Option<u64>) {
    let mut last = LAST_REQUEST.lock().await;
    let previous = last.map(|(_, d)| d).unwrap_or(MIN_DELAY);
    *last = Some((Instant::now(), delay.max(MIN_DELAY).max(previous)));
    drop(last);
    if let Some(wait) = retry_after {
        *RATE_LIMIT_UNTIL.lock().await = Instant::now()
            .checked_add(Duration::from_secs(wait.max(60)))
            .or_else(|| Instant::now().checked_add(Duration::from_secs(86400)));
    }
}
async fn fetch(
    client: &Client,
    path: &str,
    media: &str,
    limit: usize,
    delay: Duration,
) -> Result<String, String> {
    if !(path == "/robots.txt"
        || path.strip_prefix(PLAYER_PREFIX).is_some_and(valid_id)
        || path.strip_prefix(TIER_PREFIX).is_some_and(valid_tier_id))
    {
        return Err("Invalid fixed EFHub reference path".into());
    }
    reserve_reference_slot(delay).await?;
    let mut r = client
        .get(canonical_url(path))
        .header(reqwest::header::ACCEPT, media)
        .send()
        .await
        .map_err(|_| "EFHub public reference unavailable; no automatic retry")?;
    if r.status() == reqwest::StatusCode::TOO_MANY_REQUESTS
        || r.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE
    {
        // Never retry automatically. Enforce server-provided seconds or a
        // conservative 60s fallback even across explicit subsequent actions.
        let wait = r
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|x| x.to_str().ok())
            .and_then(|x| x.parse::<u64>().ok())
            .unwrap_or(60)
            .max(60);
        let mut cooldown = RATE_LIMIT_UNTIL.lock().await;
        *cooldown = Instant::now()
            .checked_add(Duration::from_secs(wait))
            .or_else(|| Instant::now().checked_add(Duration::from_secs(86400)));
    }
    if r.status() != reqwest::StatusCode::OK {
        return Err(format!(
            "EFHub returned HTTP {}; no retry or bypass. Use manually supplied verified JSON if needed.",
            r.status().as_u16()
        ));
    }
    let ty = r
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .unwrap_or("")
        .trim();
    if ty != media {
        return Err("EFHub returned unsupported or non-reference content".into());
    }
    if r.content_length().is_some_and(|n| n > limit as u64) {
        return Err("Public reference page exceeds size limit".into());
    }
    let mut data = Vec::new();
    while let Some(chunk) = r
        .chunk()
        .await
        .map_err(|_| "Public reference download interrupted")?
    {
        if chunk.len() > limit.saturating_sub(data.len()) {
            return Err("Public reference page exceeds size limit".into());
        }
        data.extend_from_slice(&chunk);
    }
    String::from_utf8(data).map_err(|_| "Public reference text is not valid UTF-8".into())
}
// Gregorian UTC date from Unix days (no date/network dependency). Date records
// the actual local reference check, not a claimed campaign release date.
fn date_from_days(days: i64) -> String {
    let z = days + 719468;
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if month <= 2 { 1 } else { 0 };
    format!("{year:04}-{month:02}-{day:02}")
}
fn checked_date() -> Result<String, String> {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "Local system time unavailable")?
        .as_secs();
    Ok(date_from_days((secs / 86400) as i64))
}
pub(crate) fn browser_research_available() -> bool {
    browser_helper_path().is_ok()
}
fn browser_helper_path() -> Result<PathBuf, String> {
    if std::env::var("EG_ENABLE_EFHUB_BROWSER_RESEARCH").as_deref() != Ok("1") {
        return Err(
            "Enable optional local browser research; no dependencies installed automatically"
                .into(),
        );
    }
    let path = std::env::var_os("EG_EFHUB_BROWSER_RESEARCH_HELPER")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_exe()
                .ok()?
                .parent()
                .map(|p| p.join("scripts/efhub-browser-research.py"))
        })
        .ok_or("Optional local browser research helper unavailable")?;
    if !path.is_absolute()
        || !std::fs::symlink_metadata(&path)
            .is_ok_and(|m| m.file_type().is_file() && m.len() > 0 && m.len() <= 128 * 1024)
    {
        return Err("Optional browser research helper is not a regular installed file".into());
    }
    Ok(path)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserPage {
    page: String,
    snapshot: Option<Value>,
}
async fn browser_fetch(
    helper: &PathBuf,
    path: &str,
    smart: bool,
    limit: usize,
    delay: Duration,
) -> Result<BrowserPage, String> {
    if !(path == "/robots.txt"
        || path.strip_prefix(PLAYER_PREFIX).is_some_and(valid_id)
        || path.strip_prefix(TIER_PREFIX).is_some_and(valid_tier_id))
    {
        return Err("Invalid fixed browser reference path".into());
    }
    reserve_reference_slot(delay).await?;
    let mut cmd = Command::new("python3");
    cmd.arg(helper)
        .arg("--path")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if smart {
        cmd.arg("--smart");
    }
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
            .map_err(|_| "Could not start optional browser reference helper")?;
        let mut bytes = Vec::new();
        let stdout = child
            .stdout
            .take()
            .ok_or("Browser reference result unavailable")?;
        // JSON escaping may grow the bounded original page; limit pipe too.
        let cap = 6 * limit + 32768;
        stdout
            .take((cap + 1) as u64)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| "Browser reference result unavailable")?;
        if bytes.len() > cap {
            let _ = child.kill().await;
            return Err("Browser reference response exceeds bound");
        }
        let status = child
            .wait()
            .await
            .map_err(|_| "Browser reference helper unavailable")?;
        Ok((status, bytes))
    };
    let result = timeout(Duration::from_secs(45), run).await;
    let (status, bytes) = match result {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            finish_capture_slot(delay, None).await;
            return Err(e.into());
        }
        Err(_) => {
            finish_capture_slot(delay, None).await;
            return Err("Bounded public browser reference timed out; no retry".into());
        }
    };
    if !status.success() {
        let j: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let cooldown = matches!(j["http_status"].as_u64(), Some(429 | 503))
            .then(|| j["retry_after"].as_u64().unwrap_or(60).max(60));
        finish_capture_slot(delay, cooldown).await;
        return Err(j["error"]
            .as_str()
            .filter(|s| s.len() <= 200 && !s.chars().any(char::is_control))
            .unwrap_or("Optional browser reference unavailable; no retry")
            .into());
    }
    finish_capture_slot(delay, None).await;
    let page: BrowserPage =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid bounded public browser response")?;
    if page.page.len() > limit || smart != page.snapshot.is_some() {
        return Err("Unexpected public browser response bounds or Smart evidence".into());
    }
    Ok(page)
}
async fn browser_research(query: Query, smart: bool) -> Result<SportsDataset, String> {
    let helper = browser_helper_path()?;
    let robots = browser_fetch(&helper, "/robots.txt", false, MAX_ROBOTS, MIN_DELAY).await?;
    let policy = parse_robots(&robots.page)?;
    let (tier, ids, pack_url, community_submissions_observed) = match query {
        Query::Tier(id) => {
            let path = format!("{TIER_PREFIX}{id}");
            if !policy.allows(&path) {
                return Err("Public robots policy denies this campaign path".into());
            }
            let page = browser_fetch(&helper, &path, false, MAX_HTML, policy.delay).await?;
            let tier = parse_tier(&page.page, &id)?;
            let ids = tier.items.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
            let count = tier.submissions;
            (Some(tier), ids, Some(canonical_url(&path)), Some(count))
        }
        Query::Players(ids) => (None, ids, None, None),
    };
    let mut cards = Vec::with_capacity(ids.len());
    let mut trained_builds = BTreeMap::new();
    for id in ids {
        let path = format!("{PLAYER_PREFIX}{id}");
        if !policy.allows(&path) {
            return Err("Public robots policy denies exact requested player path".into());
        }
        let page = browser_fetch(&helper, &path, smart, MAX_HTML, policy.delay).await?;
        let item = tier
            .as_ref()
            .and_then(|t| t.items.iter().find(|x| x.id == id));
        let card = parse_player(&page.page, &id, item)
            .map_err(|e| format!("Exact player {id}: {e}. Use reviewed JSON if markup changed."))?;
        if let Some(mut value) = page.snapshot {
            let obj = value.as_object_mut().ok_or("Invalid Smart evidence")?;
            let heading = obj
                .remove("heading")
                .and_then(|v| v.as_str().map(str::to_owned))
                .ok_or("Missing Smart player heading")?;
            let role = obj
                .remove("display_role")
                .and_then(|v| v.as_str().map(str::to_owned))
                .ok_or("Missing Smart player role")?;
            if normalized(&heading).to_lowercase() != normalized(&card.name).to_lowercase()
                || role != card.role
            {
                return Err("Smart player identity differs from verified base card".into());
            }
            let snapshot: crate::sports_build::TrainedSnapshot =
                serde_json::from_value(value).map_err(|_| "Invalid typed observed Smart build")?;
            trained_builds.insert(id.clone(), snapshot);
        }
        cards.push(card);
    }
    let dataset=SportsDataset{
        checked_date:checked_date()?,
        condition_note:"Zero progression points, both boosters off, default manager display 70 / no manager selected, Skill FX off for base facts. Optional Smart builds reflect independently observed display after actual site Smart control; no claim of mathematically optimal training. Community tier/submissions are observed and may change.".into(),
        pack_url,community_submissions_observed,cards,trained_builds,
    };
    dataset.validate()?;
    Ok(dataset)
}

async fn research(query: Query) -> Result<SportsDataset, String> {
    let client = crate::sources::system_trust(Client::builder())
        .user_agent(UA)
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| "Could not initialize fixed EFHub reference client")?;
    let robots = fetch(&client, "/robots.txt", "text/plain", MAX_ROBOTS, MIN_DELAY).await?;
    let policy = parse_robots(&robots)?;
    let (tier, ids, pack_url, community_submissions_observed) = match query {
        Query::Tier(id) => {
            let path = format!("{TIER_PREFIX}{id}");
            if !policy.allows(&path) {
                return Err("Public robots policy denies this campaign path".into());
            }
            let page = fetch(&client, &path, "text/html", MAX_HTML, policy.delay).await?;
            let tier = parse_tier(&page, &id)?;
            let ids = tier.items.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
            let count = tier.submissions;
            (Some(tier), ids, Some(canonical_url(&path)), Some(count))
        }
        Query::Players(ids) => (None, ids, None, None),
    };
    let mut cards = Vec::with_capacity(ids.len());
    // Strict whole-dataset success: if any page is unavailable or ambiguous,
    // return a useful error, never a partial/mixed or fabricated campaign.
    for id in ids {
        let path = format!("{PLAYER_PREFIX}{id}");
        if !policy.allows(&path) {
            return Err("Public robots policy denies an exact requested player path".into());
        }
        let page = fetch(&client, &path, "text/html", MAX_HTML, policy.delay).await?;
        let item = tier
            .as_ref()
            .and_then(|t| t.items.iter().find(|x| x.id == id));
        let card = parse_player(&page, &id, item).map_err(|e| {
            format!("Exact player {id}: {e}. Use manually verified JSON if page structure changed.")
        })?;
        cards.push(card);
    }
    let dataset=SportsDataset {
        checked_date:checked_date()?,
        condition_note:"Zero progression points, both boosters off, default manager display 70 / no manager selected, Skill FX off, direct page base OVR. Listed skills and live condition are public page labels at reference check; not a max-level build or gameplay verification. Community ranking/submissions, when present, are observed public tier-list snapshot and may change.".into(),
        pack_url,
        community_submissions_observed,
        cards,
        trained_builds:Default::default(),
    };
    dataset.validate()?;
    Ok(dataset)
}
pub async fn research_endpoint(
    State(a): State<App>,
    headers: HeaderMap,
    Json(req): Json<Request>,
) -> Api<Value> {
    let query = parse_query(&req.query).map_err(err)?;
    if !valid_request_id(&req.request_id) {
        return Err(err("Invalid reference request ID"));
    }
    let _permit = RUN
        .try_acquire()
        .map_err(|_| conflict("Another EFHub reference review is running"))?;
    {
        let i = a.inner.lock().await;
        require_context(&i, &headers)?;
        if i.active_id != req.project_id || i.p.revision != req.revision {
            return Err(conflict("Project changed; open research again"));
        }
        if busy(&i)
            || a.uploads.load(Ordering::SeqCst) != 0
            || a.proxies.is_busy()
            || a.visual_inspector.is_busy()
        {
            return Err(conflict("Finish active editing, imports or exports first"));
        }
    }
    // Nothing but exact public EFHub paths is sent. Project data, timeline,
    // credentials and model settings never enter this transport.
    let (cancel, mut rx) = watch::channel(false);
    *ACTIVE.lock().await = Some(ActiveResearch {
        request_id: req.request_id.clone(),
        project_id: req.project_id.clone(),
        revision: req.revision,
        cancel,
    });
    let mode = req.mode;
    let budget = if mode.browser() {
        Duration::from_secs(420)
    } else {
        TOTAL_TIMEOUT
    };
    let work = async {
        if mode.browser() {
            browser_research(query, mode == ResearchMode::BrowserSmart).await
        } else {
            research(query).await
        }
    };
    let outcome = tokio::select! {
        _=rx.wait_for(|v|*v)=>Err(conflict("EFHub reference research cancelled")),
        result=timeout(budget,work)=>match result{
            Ok(r)=>r.map_err(err),
            Err(_)=>Err(err("Bounded EFHub reference review timed out; no automatic retry")),
        }
    };
    let mut active = ACTIVE.lock().await;
    if active
        .as_ref()
        .is_some_and(|r| r.request_id == req.request_id)
    {
        *active = None
    }
    drop(active);
    if mode.browser() && outcome.is_err() {
        finish_capture_slot(MIN_DELAY, None).await;
    }
    let dataset = outcome?;
    let i = a.inner.lock().await;
    require_context(&i, &headers)?;
    if i.active_id != req.project_id || i.p.revision != req.revision {
        return Err(conflict(
            "Project changed during reference research; review again",
        ));
    }
    Ok(Json(
        json!({"project_id":i.active_id,"revision":i.p.revision,"dataset":dataset,"source":if mode.browser(){"efhub_public_browser_reference"}else{"efhub_public_reference"},"note":"Review dated base facts and any actual Smart build before applying. No image/media download or model input."}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CancelRequest {
    request_id: String,
    project_id: String,
    revision: u64,
}
pub async fn cancel_endpoint(
    State(a): State<App>,
    headers: HeaderMap,
    Json(req): Json<CancelRequest>,
) -> Api<Value> {
    if !valid_request_id(&req.request_id) {
        return Err(err("Invalid reference request ID"));
    }
    // Authenticated owner may stop their exact previous request even if they
    // switched projects; this cancellation cannot mutate either timeline.
    {
        let i = a.inner.lock().await;
        require_context(&i, &headers)?;
    }
    let active = ACTIVE.lock().await;
    let cancelled = active
        .as_ref()
        .filter(|r| {
            r.request_id == req.request_id
                && r.project_id == req.project_id
                && r.revision == req.revision
        })
        .is_some_and(|r| {
            r.cancel.send_replace(true);
            true
        });
    Ok(Json(json!({"cancelled":cancelled})))
}
pub async fn module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/sports-research.mjs"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    const T: &str = "t39p4N8Qt9SCQb9zCJnI";
    const P: &str = "88044145247083";
    #[test]
    fn exact_input_allowlist() {
        assert_eq!(
            parse_query(&format!("https://{HOST}{TIER_PREFIX}{T}")).unwrap(),
            Query::Tier(T.into())
        );
        assert_eq!(
            parse_query(&format!("{P}, https://{HOST}/players/123")).unwrap(),
            Query::Players(vec![P.into(), "123".into()])
        );
        assert!(valid_request_id("0123456789abcdef0123456789abcdef"));
        assert!(!valid_request_id("guess"));
        for raw in [
            "https://evil.test/players/123",
            "https://efhub.com.evil.test/players/123",
            "https://efhub.com@evil.test/players/123",
            "http://efhub.com/players/123",
            "https://efhub.com/players/123?token=x",
            "https://efhub.com/players/123#x",
            "https://efhub.com:443/players/123",
            "https://efhub.com/a/../players/123",
            "https://efhub.com/players/%31%32%33",
            "https://efhub.com/api/players/123",
            "00123",
            "1,1",
            "1,2,3,4,5,6,7,8",
            "player name",
        ] {
            assert!(parse_query(raw).is_err(), "{raw}");
        }
    }
    #[test]
    fn robots_reference_delay_and_denies() {
        let p=parse_robots("User-agent: *\nContent-Signal: search=yes,ai-train=no,use=reference\nAllow: /\nCrawl-delay: 5\nUser-agent: GPTBot\nDisallow: /\n").unwrap();
        assert_eq!(p.delay, Duration::from_secs(5));
        assert!(p.allows("/players/123"));
        let p = parse_robots("User-agent: *\nAllow: /\nDisallow: /players/123\nCrawl-delay: 8\n")
            .unwrap();
        assert!(!p.allows("/players/123"));
        assert!(p.allows("/players/456"));
        assert!(parse_robots("User-agent: *\nAllow: /\nContent-Signal: use=none\n").is_err());
        assert!(parse_robots("User-agent: *\nAllow: /\nCrawl-delay: 30\n").is_err());
        assert_eq!(date_from_days(0), "1970-01-01");
        assert_eq!(date_from_days(20453), "2025-12-31");
    }
    fn embedded(data: Value) -> String {
        format!(
            "<script>self.__next_f.push({})</script>",
            json!([1, serde_json::to_string(&data).unwrap()])
        )
    }
    fn tier_fixture() -> String {
        let data =
            json!({"list":{"id":T,"title":"Fixture List","playerIDs":[P],"submissionCount":99}});
        format!(
            "<html><head><title>Fixture List | eFHUB</title><link rel=\"canonical\" href=\"https://efhub.com/tier-list/community/{T}\"></head><body><span>1 players</span><span>99 submissions</span><div><div data-tier=\"S\"><span>S</span></div><div><div><img src=\"https://efimg.com/efootballhub22/images/player_cards/{P}_l.png\" alt=\"Reference Player\"><div><span>85</span><span>CB</span></div><div><p>Reference Player</p></div></div></div></div>{}</body></html>",
            embedded(data)
        )
    }
    fn player_fixture() -> String {
        let mut stats = serde_json::Map::new();
        let mut visible = String::new();
        for (_, key, label) in STATS {
            stats.insert(key.into(), json!(70));
            visible.push_str(&format!(
                "<div><span>{label}</span><div><span>70</span></div></div>"
            ));
        }
        let data = json!({"player":{"id":P,"playerId":P,"name":"Reference Player","position":"CB","overallRating":85,"height":190,"weight":94,"age":31,"preferredFoot":"Right"},"baseStats":stats,"playerSkills":["heading","interception"]});
        format!(
            r#"<html><head><title>Reference Player — 85 OVR | eFHUB</title><link rel="canonical" href="https://efhub.com/players/{P}"></head><body><main id="player-screenshot-root"><div><h1>Reference Player</h1><p><span>The Destroyer</span></p></div><div class="font-efootball-stencil"><span>85</span><span>CB</span></div><div><p>Height</p><p>190cm</p></div><div><p>Weight</p><p>94kg</p></div><div><p>Age</p><p>31</p></div><div><p>Foot</p><p>Right</p></div><div><p>Condition</p><p>B</p></div><span>Points<span>0</span><span>/ 64</span></span><button aria-pressed="false"><img alt="Booster off"></button><button aria-pressed="false"><img alt="Booster off"></button><div><div>70</div><div><p>Select a Manager</p></div></div>{visible}<div><div><h3>Skills</h3><button aria-pressed="false">Skill FX</button></div><div><div><button><span>Heading</span></button></div><div><button><span>Interception</span></button></div></div></div></main>{}</body></html>"#,
            embedded(data)
        )
    }
    #[test]
    fn exact_public_fixture_cross_checks_and_never_outputs_art_or_account() {
        let tier = parse_tier(&tier_fixture(), T).unwrap();
        assert_eq!(tier.submissions, 99);
        assert_eq!(tier.items.len(), 1);
        let card = parse_player(&player_fixture(), P, Some(&tier.items[0])).unwrap();
        let v = serde_json::to_value(card).unwrap();
        assert_eq!(v["base_ovr"], 85);
        assert_eq!(v["listed_skills"], "Heading; Interception");
        assert_eq!(v["tackling"], 70);
        assert_eq!(v["community_tier"], "S");
        assert!(!v.to_string().contains("efimg.com"));
        let card = parse_player(&player_fixture(), P, None).unwrap();
        let v = serde_json::to_value(card).unwrap();
        assert!(v.get("community_tier").is_none() || v["community_tier"].is_null());
        let s = player_fixture().replace("Points<span>0", "Points<span>1");
        assert!(parse_player(&s, P, None).is_err());
        let s = player_fixture().replace(
            "<span>Attacking Awareness</span><div><span>70",
            "<span>Attacking Awareness</span><div><span>71",
        );
        assert!(parse_player(&s, P, None).is_err());
        let s = player_fixture().replace("alt=\"Booster off\"", "alt=\"Booster on\"");
        assert!(parse_player(&s, P, None).is_err());
        assert!(parse_player(&player_fixture(), "123", None).is_err());
    }
    #[test]
    fn optional_operator_supplied_live_reference_fixture() {
        // Explicit local HTML files from the one approved public reference
        // check; no network, raw pages, account props or image URLs in tests.
        let (Ok(t), Ok(p)) = (
            std::env::var("EG_TEST_EFHUB_TIER_HTML"),
            std::env::var("EG_TEST_EFHUB_PLAYER_HTML"),
        ) else {
            return;
        };
        let tier = parse_tier(&std::fs::read_to_string(t).unwrap(), T).unwrap();
        assert_eq!(tier.items.len(), 7);
        let item = tier.items.iter().find(|i| i.id == P).unwrap();
        let card = parse_player(&std::fs::read_to_string(p).unwrap(), P, Some(item)).unwrap();
        let v = serde_json::to_value(card).unwrap();
        assert_eq!(v["name"], "Medhi Benatia");
        assert_eq!(v["base_ovr"], 85);
        assert_eq!(v["defensive_awareness"], 78);
        assert_eq!(v["physical_contact"], 79);
        assert!(
            v["listed_skills"]
                .as_str()
                .unwrap()
                .contains("Interception")
        );
        assert!(!v.to_string().contains("efimg.com"));
        eprintln!(
            "Verified public tier list {} exact card IDs, exact player base facts",
            tier.items.len()
        );
        if let Ok(dir) = std::env::var("EG_TEST_EFHUB_CAMPAIGN_DIR") {
            let mut cards = Vec::new();
            for item in &tier.items {
                let path = std::path::Path::new(&dir).join(format!("card-{}.html", item.id));
                let path = if item.id == P {
                    std::path::Path::new(&dir).join("player.html")
                } else {
                    path
                };
                let card = parse_player(
                    &std::fs::read_to_string(path).unwrap(),
                    &item.id,
                    Some(item),
                )
                .unwrap_or_else(|e| panic!("Exact fixture card {}: {e}", item.id));
                cards.push(card);
            }
            let dataset=SportsDataset{checked_date:"2026-12-26".into(),condition_note:"Zero progression points, both boosters off; default manager display 70, Skill FX off, exact base OVR.".into(),pack_url:Some(canonical_url(&format!("{TIER_PREFIX}{T}"))),community_submissions_observed:Some(tier.submissions),cards,trained_builds:Default::default()};
            dataset.validate().unwrap();
            assert_eq!(dataset.cards.len(), 7);
            let serialized = serde_json::to_string(&dataset).unwrap();
            assert!(!serialized.contains("efimg.com") && !serialized.contains("googleSub"));
            eprintln!("Verified all 7 exact public card base facts and skills");
        }
    }
}
