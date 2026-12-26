use crate::model::{Plan, rule_plan};
use serde_json::{Value, json};
use std::{env, time::Duration};
use tokio::{process::Command, time::timeout};

pub async fn plan(brief: &str, provider: &str) -> Result<(Plan, String), String> {
    let prompt = format!(
        "Create an original short-form video edit plan from the user's brief. Return ONLY JSON with keys title (max 50 chars) and scenes (3-8 objects, each headline max 60 chars and detail max 150 chars). Use concise visual beats. Never output executable code. User brief: {brief}"
    );
    let raw = match provider {
        "local" => return Ok((rule_plan(brief), "Local rule planner (no model)".into())),
        "freellm" => {
            let base = env::var("EG_LLM_URL").unwrap_or("http://127.0.0.1:3001/v1".into());
            let url = reqwest::Url::parse(&base).map_err(|_| "Invalid LLM URL")?;
            if !matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) {
                return Err("FreeLLMAPI adapter restricts the gateway to loopback".into());
            }
            let key = env::var("EG_LLM_KEY")
                .map_err(|_| "Set EG_LLM_KEY to your existing gateway key")?;
            let model = env::var("EG_LLM_MODEL")
                .map_err(|_| "Set EG_LLM_MODEL to a verified free model")?;
            let r=reqwest::Client::builder().timeout(Duration::from_secs(80)).redirect(reqwest::redirect::Policy::none()).build().map_err(|e|e.to_string())?.post(format!("{}/chat/completions",base.trim_end_matches('/'))).bearer_auth(key).json(&json!({"model":model,"messages":[{"role":"user","content":prompt}],"temperature":0.4,"max_tokens":1200})).send().await.map_err(|e|format!("Gateway connection failed: {e}"))?;
            if !r.status().is_success() {
                return Err(format!("Gateway returned {}; no paid fallback", r.status()));
            }
            let j: Value = r.json().await.map_err(|e| e.to_string())?;
            j["choices"][0]["message"]["content"]
                .as_str()
                .ok_or("Missing model response")?
                .to_owned()
        }
        "antigravity" => {
            if env::var("EG_ALLOW_AGY").as_deref() != Ok("1") {
                return Err("Set EG_ALLOW_AGY=1 after verifying your signed-in CLI quota and disabling paid overages".into());
            }
            let dir = env::temp_dir().join(format!("edit-genjutsu-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let mut cmd = Command::new("agy");
            cmd.arg("-p")
                .arg(prompt)
                .args([
                    "--output-format",
                    "json",
                    "--mode",
                    "plan",
                    "--disable-slash-commands",
                ])
                .current_dir(&dir)
                .env_remove("GEMINI_API_KEY")
                .env_remove("GOOGLE_GEMINI_BASE_URL")
                .kill_on_drop(true);
            let result = timeout(Duration::from_secs(120), cmd.output()).await;
            let _ = std::fs::remove_dir_all(dir);
            let o = result
                .map_err(|_| "Antigravity timed out")?
                .map_err(|e| format!("Antigravity CLI unavailable: {e}"))?;
            if !o.status.success() {
                return Err(
                    "Antigravity failed; confirm agy login and quota in the terminal".into(),
                );
            }
            let j: Value = serde_json::from_slice(&o.stdout).map_err(|_| "Invalid CLI JSON")?;
            j["response"]
                .as_str()
                .ok_or("Missing CLI response")?
                .to_owned()
        }
        _ => return Err("Unknown provider".into()),
    };
    let p = parse_plan(&raw)?;
    Ok((p, provider.into()))
}
pub fn parse_plan(raw: &str) -> Result<Plan, String> {
    let raw = raw.trim();
    let v = raw
        .strip_prefix("```json")
        .or_else(|| raw.strip_prefix("```"))
        .unwrap_or(raw)
        .trim();
    let v = v.strip_suffix("```").unwrap_or(v).trim();
    let p: Plan =
        serde_json::from_str(v).map_err(|_| "Model did not return a valid structured edit plan")?;
    if p.scenes.len() < 3
        || p.scenes.len() > 8
        || p.title.is_empty()
        || p.title.chars().count() > 100
        || p.scenes.iter().any(|s| {
            s.headline.trim().is_empty()
                || s.headline.chars().count() > 85
                || s.detail.chars().count() > 250
        })
    {
        return Err("Plan outside scene limits".into());
    }
    Ok(p)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_plan_rejected() {
        assert!(parse_plan("rm -rf /").is_err());
        assert!(parse_plan(r#"{"title":"x","scenes":[]}"#).is_err())
    }
}
