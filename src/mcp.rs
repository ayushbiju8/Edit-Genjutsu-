//! Minimal, scoped stdio MCP bridge for editors that support the 2025 handshake.
//! It forwards only typed commands to the local service. It cannot run shell commands.
use serde_json::{Value, json};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
fn tools() -> Value {
    json!({"tools":[
     {"name":"read_project","description":"Read the current editable project, revision, clips, local asset metadata and worker events.","inputSchema":{"type":"object","properties":{},"additionalProperties":false},"annotations":{"readOnlyHint":true}},
     {"name":"edit_project","description":"Apply one atomic validated project edit. Read project first, then supply its current revision. Supported command op: add (clip), update (clip), remove (id), split (id, at), trim (id, start, end). A clip has id, track, start, duration, text, asset_id, style, color, motion, layout, source_in, volume, fade_in, fade_out, x, y, scale, opacity, rotation, motion_offset, keyframes, effects, transition, optional typography, graphic or diagram. Typography is valid on Scenes, Graphics and Captions only: font sans/serif/mono, size 28..160, weight 400..900 in hundreds, alignment left/center/right, color and plate_color hex, plate/shadow booleans, stroke 0..6, max_lines 1..6, enter none/fade/rise/pop, exit none/fade/rise, enter_frames and exit_frames 0..60, stagger 0..8. A Motion card uses optional graphic on Graphics only (not typography on same clip): kind metric or comparison, items with label and actual nonnegative supplied value (one metric or two to four comparison items), subtitle, unit, theme ink/paper, anchor_x/y normalized, width .48..86, layer -8..8, entry_frames 0..90, entry_ease linear/ease_out/ease_in_out; clip.text is actual title. Never invent numeric facts. A native diagram uses optional diagram on a separate Graphics clip (no asset, graphic card or typography): layer -8..8, 1–24 data-only primitives, each kind rect/ellipse/line/arrow/label, normalized endpoints x/y/x2/y2, fill/stroke hex or none, stroke_width 1–24, text (labels only, max 48 chars), font_size 24–128, opacity 0–1, enter_frame 0–180, enter_frames 0–60. Strict export checks visible label fit at minimum 28 logical px. Model-generated diagrams use exact supplied labels and an editable Conceptual illustration disclosure; do not claim unverified relationships. Media effects: layer (-8..8), fit cover or contain, frame boolean, brightness/contrast/saturation (0..2), blur (0..20 logical pixels). Keyframes are clip-relative integer frames with property (x/y/scale/rotation/opacity), value and outgoing curve [x1,y1,x2,y2] (monotonic 0..1). Scene layout: editorial, hero, poster; scene style: paper or ink; optional Scene presentation legacy (framed), cinema (full-bleed and actual headline), clean (full-bleed footage only; retains explicit graphics/captions). Track: Scenes, Media, Graphics, Captions, Voice, Music, SFX. Use seconds for timeline positions. Only imported asset IDs may be referenced.","inputSchema":{"type":"object","properties":{"revision":{"type":"integer"},"worker":{"type":"string","enum":["Director","Script","Assets","Cut","Captions","Motion","Colour","Sound","QA"]},"command":{"type":"object","properties":{"op":{"type":"string","enum":["add","update","remove","split","trim"]},"clip":{"type":"object"},"id":{"type":"string"},"at":{"type":"number"},"start":{"type":"number"},"end":{"type":"number"}},"required":["op"]}},"required":["revision","worker","command"]}},
     {"name":"generate_edit","description":"Start the editor's nine-worker local pipeline from a creative brief; this replaces the current timeline but preserves assets and undo history. The selected planner may choose pacing, layouts, palette, visuals and motion. A configured model provider may also choose native conceptual diagrams with exact user-supplied title/label phrases; the app adds a visible conceptual illustration disclosure. Local rule planner does not invent diagrams. Optional local_design classic|editorial|cinema|technical|sports (local only); sports requires a separately supplied typed sports_dataset (exact eFHUB base card JSON, never invent players/stat values). cinema creates full-bleed scenes and editable camera moves on stills. Default to local rule planner to avoid paid model calls; visual filenames are never shared by this MCP tool. Optional audio_roles maps imported audio asset IDs to narration, music, sfx or ignore. An empty map generates silence. Use read_project to identify existing assets; never invent or fetch audio. caption_mode optionally requests word timing from local Whisper (falls back to segment timing).","inputSchema":{"type":"object","properties":{"brief":{"type":"string"},"duration":{"type":"number","minimum":5,"maximum":60},"provider":{"type":"string","enum":["local","freellm","antigravity"]},"audio_roles":{"type":"object","additionalProperties":{"type":"string","enum":["narration","music","sfx","ignore"]}},"caption_mode":{"type":"string","enum":["segment","word"]},"local_design":{"type":"string","enum":["classic","editorial","cinema","technical","sports"]},"sports_dataset":{"type":"object","description":"Exact supplied SportsDataset JSON; no model-invented statistics"},"sports_media":{"type":"object","additionalProperties":{"type":"string"},"description":"Optional explicit player ID to authorized full user-imported image/video asset ID; never fetch art or infer a mapping"},"sports_media_confirmed":{"type":"boolean","description":"True only if the user explicitly confirmed the supplied full-screen mappings"}},"required":["brief","duration","provider"]}},
     {"name":"refine_edit","description":"Refine the existing timeline without resetting it. Read project first and supply its active project_id and revision. Optional clip_id scopes the change. Plans are validated atomically with one undo step; no clip deletion or executable output. Use local for deterministic supported adjustments or a user-configured provider.","inputSchema":{"type":"object","properties":{"project_id":{"type":"string"},"revision":{"type":"integer"},"brief":{"type":"string","maxLength":3000},"provider":{"type":"string","enum":["local","freellm","antigravity"]},"clip_id":{"type":"string"}},"required":["project_id","revision","brief","provider"]}},
     {"name":"cancel_edit","description":"Request cancellation of the active editing job without deleting committed work.","inputSchema":{"type":"object","properties":{}}},
     {"name":"request_export","description":"Request full-resolution browser-driven export of the project's current revision. Requires an open editor tab. Read project first and check status afterward.","inputSchema":{"type":"object","properties":{"revision":{"type":"integer"}},"required":["revision"]}}
    ]})
}
async fn invoke(
    c: &reqwest::Client,
    base: &str,
    name: &str,
    mut args: Value,
) -> Result<Value, String> {
    let session: Value = c
        .get(format!("{base}/api/session"))
        .send()
        .await
        .map_err(|_| "Start Edit Genjutsu before using MCP")?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    if session["mcp"] != true {
        return Err("Enable EG_ALLOW_MCP=1 on the editor service first".into());
    }
    let token = session["token"].as_str().ok_or("No local auth token")?;
    if name == "generate_edit" {
        if let Some(obj) = args.as_object_mut() {
            obj.remove("share_asset_labels");
        }
    }
    let path = match name {
        "read_project" => "/api/state",
        "edit_project" => "/api/agent-edit",
        "generate_edit" => "/api/generate",
        "refine_edit" => "/api/revise",
        "cancel_edit" => "/api/cancel",
        "request_export" => "/api/agent-export",
        _ => return Err("Unknown tool".into()),
    };
    let r = if name == "read_project" {
        c.get(format!("{base}{path}")).send().await
    } else {
        c.post(format!("{base}{path}"))
            .header("x-eg-token", token)
            .json(&args)
            .send()
            .await
    }
    .map_err(|e| e.to_string())?;
    let status = r.status();
    let body: Value = r.json().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(body["error"]
            .as_str()
            .unwrap_or("Editor refused command")
            .into());
    }
    Ok(body)
}
pub async fn serve() {
    let port = std::env::var("EG_PORT")
        .unwrap_or("7878".into())
        .parse::<u16>()
        .expect("valid EG_PORT");
    let base = format!("http://127.0.0.1:{port}");
    let c = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("HTTP client");
    let mut input = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    while let Ok(Some(line)) = input.next_line().await {
        if line.len() > 1_000_000 {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = msg.get("id") else { continue };
        let method = msg["method"].as_str().unwrap_or("");
        let result = match method {
            "initialize" => {
                let ver = msg["params"]["protocolVersion"]
                    .as_str()
                    .unwrap_or("2025-06-18");
                let ver = if ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"].contains(&ver)
                {
                    ver
                } else {
                    "2025-11-25"
                };
                json!({"protocolVersion":ver,"capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"edit-genjutsu","version":"0.1.0"},"instructions":"Local editing only. Read project and revision, then apply validated edits. Capture/export requires open browser. Do not send private media to external providers."})
            }
            "ping" => json!({}),
            "tools/list" => tools(),
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or("");
                let args = msg["params"]["arguments"]
                    .as_object()
                    .map(|x| Value::Object(x.clone()))
                    .unwrap_or(json!({}));
                match invoke(&c, &base, name, args).await {
                    Ok(v) => {
                        json!({"content":[{"type":"text","text":v.to_string()}],"structuredContent":v,"isError":false})
                    }
                    Err(e) => json!({"content":[{"type":"text","text":e}],"isError":true}),
                }
            }
            _ => {
                let response=json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}}).to_string()+"\n";
                if out.write_all(response.as_bytes()).await.is_err() {
                    break;
                }
                let _ = out.flush().await;
                continue;
            }
        };
        let response = json!({"jsonrpc":"2.0","id":id,"result":result}).to_string() + "\n";
        if out.write_all(response.as_bytes()).await.is_err() {
            break;
        }
        let _ = out.flush().await;
    }
}
