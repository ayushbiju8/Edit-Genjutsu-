//! Optional metadata-only search. No YouTube content bytes are retrieved,
//! stored, embedded, downloaded, or supplied to a model or the compositor.
use crate::{Api, App, busy, conflict, err, require_context};
use axum::{Json, extract::State, http::HeaderMap, response::IntoResponse};
use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::atomic::Ordering, time::Duration};
use tokio::sync::Semaphore;

const ENDPOINT: &str = "https://www.googleapis.com/youtube/v3/search";
const LIMIT: usize = 5;
const MAX_BODY: usize = 128 * 1024;
static REQUEST_PERMIT: Semaphore = Semaphore::const_new(1);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchRequest {
    query: String,
    project_id: String,
    revision: u64,
}
#[derive(Debug, Serialize, PartialEq)]
struct Reference {
    video_id: String,
    title: String,
    channel: String,
    url: String,
}
fn public_query(value: &str) -> Result<&str, String> {
    let q = value.trim();
    if q.is_empty() || q.chars().count() > 160 || q.chars().any(char::is_control) {
        return Err("Enter an explicit public topic of 1–160 characters".into());
    }
    Ok(q)
}
fn video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn metadata(value: &Value, max: usize) -> Option<String> {
    let text: String = value
        .as_str()?
        .chars()
        .filter(|ch| {
            !ch.is_control() && !matches!(*ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(max)
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
fn parse_results(raw: &[u8]) -> Result<Vec<Reference>, String> {
    if raw.len() > MAX_BODY {
        return Err("YouTube response exceeded metadata limit".into());
    }
    let v: Value = serde_json::from_slice(raw).map_err(|_| "YouTube returned invalid metadata")?;
    let items = v
        .get("items")
        .and_then(Value::as_array)
        .ok_or("YouTube returned no valid result list")?;
    let mut seen = HashSet::new();
    let mut results = Vec::new();
    for item in items.iter().take(100) {
        if item["id"]["kind"].as_str() != Some("youtube#video") {
            continue;
        }
        let Some(id) = item["id"]["videoId"].as_str().filter(|x| video_id(x)) else {
            continue;
        };
        let Some(title) = metadata(&item["snippet"]["title"], 200) else {
            continue;
        };
        let Some(channel) = metadata(&item["snippet"]["channelTitle"], 100) else {
            continue;
        };
        if !seen.insert(id) {
            continue;
        }
        results.push(Reference {
            video_id: id.into(),
            title,
            channel,
            url: format!("https://www.youtube.com/watch?v={id}"),
        });
        if results.len() == LIMIT {
            break;
        }
    }
    Ok(results)
}
fn request(client: &Client, key: &str, query: &str) -> RequestBuilder {
    client
        .get(ENDPOINT)
        // Keep credentials out of request URLs and error messages.
        .header("x-goog-api-key", key)
        .query(&[
            ("part", "snippet"),
            ("type", "video"),
            ("maxResults", "5"),
            ("safeSearch", "strict"),
            (
                "fields",
                "items(id(kind,videoId),snippet(title,channelTitle))",
            ),
            ("q", query),
        ])
}
async fn collect(builder: RequestBuilder) -> Result<Vec<Reference>, String> {
    let mut response = builder
        .send()
        .await
        .map_err(|_| "YouTube reference request failed or timed out")?;
    let status = response.status().as_u16();
    match status {
        200 => {}
        403 | 429 => return Err(
            "YouTube search unavailable: quota, API-key restrictions or access. No retry was made."
                .into(),
        ),
        400 | 401 => {
            return Err(
                "YouTube rejected the request or API key. Check your API configuration.".into(),
            );
        }
        _ => return Err("YouTube reference search unavailable. No retry was made.".into()),
    }
    if response
        .content_length()
        .is_some_and(|n| n > MAX_BODY as u64)
    {
        return Err("YouTube response exceeded metadata limit".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "YouTube metadata response interrupted")?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_BODY {
            return Err("YouTube response exceeded metadata limit".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    parse_results(&bytes)
}
fn client() -> Result<Client, String> {
    crate::sources::system_trust(Client::builder())
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|_| "Could not initialize YouTube reference search".into())
}
fn context(
    a: &App,
    i: &crate::Inner,
    headers: &HeaderMap,
    req: &SearchRequest,
) -> Result<(), crate::ErrApi> {
    require_context(i, headers)?;
    if i.active_id != req.project_id || i.p.revision != req.revision {
        return Err(conflict("Project changed; search again"));
    }
    if busy(i)
        || a.uploads.load(Ordering::SeqCst) != 0
        || a.proxies.is_busy()
        || a.visual_inspector.is_busy()
    {
        return Err(conflict(
            "Finish active editing and imports before reference search",
        ));
    }
    Ok(())
}
pub async fn search(
    State(a): State<App>,
    headers: HeaderMap,
    Json(req): Json<SearchRequest>,
) -> Api<Value> {
    let q = public_query(&req.query).map_err(err)?;
    let _permit = REQUEST_PERMIT
        .try_acquire()
        .map_err(|_| conflict("Another YouTube reference search is running"))?;
    {
        let i = a.inner.lock().await;
        context(&a, &i, &headers, &req)?;
    }
    let key = std::env::var("EG_YOUTUBE_KEY").unwrap_or_default();
    if key.trim().is_empty() {
        return Ok(Json(json!({"configured":false,"results":[]})));
    }
    let results = collect(request(&client().map_err(err)?, key.trim(), q))
        .await
        .map_err(err)?;
    {
        let i = a.inner.lock().await;
        context(&a, &i, &headers, &req)?;
    }
    Ok(Json(json!({"configured":true,"results":results})))
}
pub async fn module() -> impl IntoResponse {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/youtube.mjs"),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    fn item(id: &str, title: &str) -> Value {
        json!({"id":{"kind":"youtube#video","videoId":id},"snippet":{"title":title,"channelTitle":"Example channel","thumbnails":{"default":{"url":"https://example.invalid/should-never-load"}}}})
    }
    #[test]
    fn fixed_request_parameters_no_credential_in_url() {
        let client = client().unwrap();
        let r = request(&client, "test-only-key", "water & night")
            .build()
            .unwrap();
        let u = r.url();
        assert_eq!(u.scheme(), "https");
        assert_eq!(u.host_str(), Some("www.googleapis.com"));
        assert_eq!(u.path(), "/youtube/v3/search");
        let params: std::collections::HashMap<_, _> = u.query_pairs().collect();
        assert_eq!(params.get("q").unwrap(), "water & night");
        assert_eq!(params.get("maxResults").unwrap(), "5");
        assert_eq!(params.get("safeSearch").unwrap(), "strict");
        assert_eq!(params.get("type").unwrap(), "video");
        assert!(!u.as_str().contains("test-only-key"));
        assert_eq!(r.headers()["x-goog-api-key"], "test-only-key");
        assert!(public_query(" ").is_err());
        assert!(public_query("x\ny").is_err());
        assert!(public_query(&"x".repeat(161)).is_err());
        assert!(
            serde_json::from_value::<SearchRequest>(
                json!({"query":"a","project_id":"b","revision":1,"url":"http://localhost"})
            )
            .is_err()
        );
    }
    #[test]
    fn filters_untrusted_reference_metadata_and_caps_at_five() {
        let mut items = vec![
            item("not-a-url", "ignored"),
            item("abc123_-XYZ", "<b>title</b>"),
            item("abc123_-XYZ", "duplicate"),
        ];
        for i in 0..10 {
            items.push(item(&format!("testID{:05}", i), "Title"))
        }
        let data = serde_json::to_vec(&json!({"items":items})).unwrap();
        let result = parse_results(&data).unwrap();
        assert_eq!(result.len(), 5);
        assert_eq!(result[0].title, "<b>title</b>");
        assert_eq!(result[0].url, "https://www.youtube.com/watch?v=abc123_-XYZ");
        assert!(
            !serde_json::to_string(&result)
                .unwrap()
                .contains("thumbnail")
        );
        assert!(parse_results(&vec![0; MAX_BODY + 1]).is_err());
        assert!(parse_results(b"{}").is_err());
    }
    #[tokio::test]
    async fn mock_http_metadata_and_errors_are_bounded() {
        // Test-only local transport. Production client is HTTPS-only and fixed host.
        use axum::{Router, http::StatusCode, routing::get};
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let app = Router::new()
            .route(
                "/ok",
                get(|| async { Json(json!({"items":[item("abc123_-XYZ","Mock exact title")]})) }),
            )
            .route(
                "/quota",
                get(move || {
                    let count = count.clone();
                    async move {
                        count.fetch_add(1, Ordering::SeqCst);
                        (StatusCode::TOO_MANY_REQUESTS, "private upstream body")
                    }
                }),
            )
            .route("/large", get(|| async { "a".repeat(MAX_BODY + 1) }))
            .route(
                "/redirect",
                get(|| async { (StatusCode::FOUND, [(axum::http::header::LOCATION, "/ok")]) }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        assert_eq!(
            collect(client.get(format!("{base}/ok"))).await.unwrap()[0].title,
            "Mock exact title"
        );
        let quota = collect(client.get(format!("{base}/quota")))
            .await
            .unwrap_err();
        assert!(quota.contains("No retry"));
        assert!(!quota.contains("private upstream body"));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(
            collect(client.get(format!("{base}/large")))
                .await
                .unwrap_err()
                .contains("limit")
        );
        assert!(
            collect(client.get(format!("{base}/redirect")))
                .await
                .is_err()
        );
        server.abort();
    }
}
