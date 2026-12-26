//! Explicit, bounded ElevenLabs TTS transport. Only the operator-configured
//! voice/model reach the official host; credentials never cross into projects,
//! browser state, logs, HTTP errors, or process arguments.
use reqwest::{
    Client, Url,
    header::{ACCEPT, CONTENT_TYPE, HeaderValue},
};
use serde_json::json;
use std::time::Duration;
use tokio::{sync::watch, time::timeout};

pub const RATE: u32 = 24_000;
const MAX_PCM: usize = RATE as usize * 2 * 60;
const BASE: &str = "https://api.elevenlabs.io/v1/text-to-speech/";
#[derive(Clone)]
pub(crate) struct Config {
    key: HeaderValue,
    model: String,
    url: Url,
}
pub(crate) fn valid_model(model: &str) -> bool {
    matches!(
        model,
        "eleven_multilingual_v2" | "eleven_flash_v2_5" | "eleven_turbo_v2_5" | "eleven_v3"
    )
}
fn valid_voice(voice: &str) -> bool {
    (1..=64).contains(&voice.len())
        && voice
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
pub(crate) fn configured() -> Result<Config, String> {
    let key = std::env::var("EG_ELEVENLABS_API_KEY")
        .map_err(|_| "Configure EG_ELEVENLABS_API_KEY on the editor host")?;
    let voice = std::env::var("EG_ELEVENLABS_VOICE_ID")
        .map_err(|_| "Configure EG_ELEVENLABS_VOICE_ID on the editor host")?;
    let model =
        std::env::var("EG_ELEVENLABS_MODEL_ID").unwrap_or_else(|_| "eleven_multilingual_v2".into());
    if key.is_empty() || key.len() > 512 || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Invalid ElevenLabs API key configuration".into());
    }
    if !valid_voice(&voice) || !valid_model(&model) {
        return Err("Invalid ElevenLabs voice ID or unsupported model ID".into());
    }
    let mut key =
        HeaderValue::from_str(&key).map_err(|_| "Invalid ElevenLabs API key configuration")?;
    key.set_sensitive(true);
    let mut url =
        Url::parse(&format!("{BASE}{voice}")).map_err(|_| "Invalid ElevenLabs voice ID")?;
    url.query_pairs_mut()
        .append_pair("output_format", "pcm_24000");
    Ok(Config { key, model, url })
}
pub(crate) fn available() -> bool {
    configured().is_ok()
}
// Private transport. Only tests may substitute the URL using a locally
// constructed Config; no endpoint override exists in release configuration.
pub(crate) async fn synthesize(
    cfg: Config,
    text: &str,
    mut cancel: watch::Receiver<bool>,
    limit: Duration,
) -> Result<Vec<u8>, String> {
    if *cancel.borrow() {
        return Err("Voiceover cancelled".into());
    }
    let run = async {
        let client = Client::builder()
            .no_proxy()
            .retry(reqwest::retry::never())
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(12))
            .timeout(limit)
            .build()
            .map_err(|_| "ElevenLabs client unavailable")?;
        let mut response = client
            .post(cfg.url)
            .header("xi-api-key", cfg.key)
            .header(ACCEPT, "audio/pcm, application/octet-stream")
            .json(&json!({"text":text,"model_id":cfg.model}))
            .send()
            .await
            .map_err(
                |_| "ElevenLabs connection failed or timed out; check connectivity and setup",
            )?;
        let status = response.status().as_u16();
        if status != 200 {
            // Never relay the upstream body: it may contain user text, keys,
            // URLs or private account details.
            return Err(match status {
                401 | 403 => {
                    "ElevenLabs authorization failed; check key, voice access and API permissions"
                }
                402 => "ElevenLabs credits or billing unavailable",
                429 => "ElevenLabs rate/credit limit reached; no automatic retry",
                400 | 404 | 422 => "ElevenLabs rejected the voice, model, format or request",
                300..=399 => "ElevenLabs redirect refused",
                _ => "ElevenLabs service returned an error; no automatic retry",
            }
            .into());
        }
        let media = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("");
        if !matches!(
            media,
            "audio/pcm" | "audio/x-pcm" | "audio/raw" | "application/octet-stream"
        ) {
            return Err("Unexpected ElevenLabs audio content type; requested raw PCM".into());
        }
        if response
            .content_length()
            .is_some_and(|n| n > MAX_PCM as u64)
        {
            return Err("ElevenLabs audio exceeds the 60-second PCM limit".into());
        }
        let mut pcm = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "ElevenLabs audio download interrupted")?
        {
            if chunk.len() > MAX_PCM.saturating_sub(pcm.len()) {
                return Err("ElevenLabs audio exceeds the 60-second PCM limit".into());
            }
            pcm.extend_from_slice(&chunk);
        }
        // Raw signed little-endian PCM is the documented pcm_24000 format.
        // Reject known container/error signatures even if mislabelled.
        if pcm.len() < RATE as usize / 10
            || pcm.len() % 2 != 0
            || pcm.starts_with(b"RIFF")
            || pcm.starts_with(b"ID3")
            || pcm.starts_with(b"OggS")
            || pcm.starts_with(b"fLaC")
            || pcm.get(4..8) == Some(b"ftyp")
            || pcm.starts_with(b"{\"")
            || pcm.starts_with(b"<html")
            || !pcm
                .chunks_exact(2)
                .any(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs() > 64)
        {
            return Err("ElevenLabs returned invalid, incomplete or silent PCM audio".into());
        }
        Ok(pcm)
    };
    tokio::select! {
        biased;
        _=cancel.wait_for(|v|*v)=>Err("Voiceover cancelled; provider credits may already have been used".into()),
        result=timeout(limit,run)=>result.unwrap_or_else(|_|Err("ElevenLabs synthesis timed out; no automatic retry".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        body::Body,
        extract::{Request, State},
        response::Response,
        routing::post,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use tokio::net::TcpListener;
    #[derive(Clone)]
    struct Fake {
        status: u16,
        mime: &'static str,
        bytes: Vec<u8>,
        hits: Arc<AtomicUsize>,
        delay: Duration,
    }
    async fn fake(State(f): State<Fake>, req: Request) -> Response {
        assert_eq!(req.uri().path(), "/v1/text-to-speech/voice1");
        assert_eq!(req.uri().query(), Some("output_format=pcm_24000"));
        assert_eq!(req.headers()["xi-api-key"], "not-a-real-key");
        let b = axum::body::to_bytes(req.into_body(), 4096).await.unwrap();
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(
            v,
            json!({"text":"Exact test narration.","model_id":"eleven_multilingual_v2"})
        );
        f.hits.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(f.delay).await;
        Response::builder()
            .status(f.status)
            .header(CONTENT_TYPE, f.mime)
            .header("location", "http://127.0.0.1:1/never-follow")
            .body(Body::from(f.bytes))
            .unwrap()
    }
    async fn fixture(
        status: u16,
        mime: &'static str,
        bytes: Vec<u8>,
        delay: Duration,
    ) -> (Config, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
        let hits = Arc::new(AtomicUsize::new(0));
        let app = Router::new()
            .route("/v1/text-to-speech/voice1", post(fake))
            .with_state(Fake {
                status,
                mime,
                bytes,
                hits: hits.clone(),
                delay,
            });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let mut key = HeaderValue::from_static("not-a-real-key");
        key.set_sensitive(true);
        (
            Config {
                key,
                model: "eleven_multilingual_v2".into(),
                url: Url::parse(&format!(
                    "http://{addr}/v1/text-to-speech/voice1?output_format=pcm_24000"
                ))
                .unwrap(),
            },
            hits,
            server,
        )
    }
    fn audio() -> Vec<u8> {
        (0..24000)
            .flat_map(|i| (((i % 400) as i16 - 200) * 20).to_le_bytes())
            .collect()
    }
    #[tokio::test]
    async fn mock_http_exact_request_and_pcm() {
        let pcm = audio();
        let (cfg, hits, server) = fixture(200, "audio/pcm", pcm.clone(), Duration::ZERO).await;
        let (_tx, rx) = watch::channel(false);
        let result = super::synthesize(cfg, "Exact test narration.", rx, Duration::from_secs(3))
            .await
            .unwrap();
        assert_eq!(result, pcm);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        server.abort();
    }
    #[tokio::test]
    async fn mock_rejects_invalid_overlong_auth_rate_redirect_without_leaks_or_retry() {
        for (status, mime, bytes, needle) in [
            (
                401,
                "application/json",
                b"secret not-a-real-key".to_vec(),
                "authorization",
            ),
            (
                429,
                "application/json",
                b"private account".to_vec(),
                "limit",
            ),
            (307, "text/plain", vec![], "redirect"),
            (200, "application/json", audio(), "content type"),
            (200, "audio/pcm", vec![0; 24000], "invalid"),
            (200, "audio/pcm", vec![1; 24001], "invalid"),
            (200, "audio/pcm", vec![1; MAX_PCM + 2], "60-second"),
        ] {
            let (cfg, hits, server) = fixture(status, mime, bytes, Duration::ZERO).await;
            let (_tx, rx) = watch::channel(false);
            let error = super::synthesize(cfg, "Exact test narration.", rx, Duration::from_secs(3))
                .await
                .unwrap_err();
            assert!(error.contains(needle), "{error}");
            assert!(!error.contains("not-a-real-key") && !error.contains("private account"));
            assert_eq!(hits.load(Ordering::SeqCst), 1);
            server.abort();
        }
    }
    #[tokio::test]
    async fn mock_timeout_and_cancellation() {
        let (cfg, hits, server) = fixture(200, "audio/pcm", audio(), Duration::from_secs(2)).await;
        let (tx, rx) = watch::channel(true);
        assert!(
            super::synthesize(
                cfg.clone(),
                "Exact test narration.",
                rx,
                Duration::from_secs(3)
            )
            .await
            .unwrap_err()
            .contains("cancelled")
        );
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        drop(tx);
        let (_tx, rx) = watch::channel(false);
        assert!(
            super::synthesize(cfg, "Exact test narration.", rx, Duration::from_millis(200))
                .await
                .is_err()
        );
        assert!(hits.load(Ordering::SeqCst) <= 1);
        server.abort();
    }
    #[test]
    fn model_and_voice_allowlist() {
        assert!(valid_voice("JBFqnCBsd6RMkjVDRZzb"));
        assert!(!valid_voice("../x") && !valid_voice("voice?key=x") && !valid_voice(""));
        assert!(valid_model("eleven_multilingual_v2"));
        assert!(!valid_model("unknown"));
    }
}
