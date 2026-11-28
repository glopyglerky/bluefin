//! Server-owned YouTube metadata lookup. This service never fetches audiovisual media.
use bluefin_contract::youtube::{Availability, MAX_AGE_SECONDS, Preparation};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{Mutex, Semaphore};
use uuid::Uuid;

const MAX_BODY: usize = 32_768;
const MAX_CACHE: usize = 512;
const MAX_VIEWERS: usize = 1024;

/// A private API credential and bounded, short-lived eligibility cache.
/// Constructed by the server owner, never from an API request.
pub struct Service {
    client: reqwest::Client,
    key: reqwest::header::HeaderValue,
    cache: Mutex<HashMap<String, (Instant, Preparation)>>,
    budget: Mutex<Budget>,
    requests: Semaphore,
    #[cfg(test)]
    test_endpoint: Option<String>,
}

#[derive(Default)]
struct Budget {
    viewers: HashMap<Uuid, (Instant, u32)>,
    global: Option<(Instant, u32)>,
}

impl Service {
    /// Use a server-restricted YouTube Data API v3 credential. Error strings are
    /// deliberately constant so neither diagnostics nor HTTP can expose it.
    pub fn new(key: String) -> Result<Arc<Self>, &'static str> {
        if !(16..=256).contains(&key.len())
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err("Invalid YouTube API credential");
        }
        let mut header = reqwest::header::HeaderValue::from_str(&key)
            .map_err(|_| "Invalid YouTube API credential")?;
        header.set_sensitive(true);
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .connect_timeout(Duration::from_secs(4))
            .no_proxy()
            .build()
            .map_err(|_| "YouTube metadata client unavailable")?;
        Ok(Arc::new(Self {
            client,
            key: header,
            cache: Mutex::new(HashMap::new()),
            budget: Mutex::new(Budget::default()),
            requests: Semaphore::new(4),
            #[cfg(test)]
            test_endpoint: None,
        }))
    }

    pub(crate) async fn prepare(&self, viewer: Uuid, id: &str) -> Preparation {
        let fallback = || Preparation::unavailable(id, Availability::Unavailable);
        let now = Instant::now();
        {
            let mut cache = self.cache.lock().await;
            cache.retain(|_, (expires, _)| *expires > now);
            if let Some((_, value)) = cache.get(id) {
                return value.clone();
            }
        }
        let Ok(_permit) = self.requests.try_acquire() else {
            return fallback();
        };
        if !self.admit(viewer, now).await {
            return fallback();
        }
        let Some(value) = self.lookup(id).await else {
            return fallback();
        };
        if value.availability != Availability::Unavailable {
            let mut cache = self.cache.lock().await;
            cache.retain(|_, (expires, _)| *expires > Instant::now());
            if cache.len() >= MAX_CACHE {
                if let Some(oldest) = cache
                    .iter()
                    .min_by_key(|(_, (expires, _))| *expires)
                    .map(|(id, _)| id.clone())
                {
                    cache.remove(&oldest);
                }
            }
            cache.insert(
                id.to_owned(),
                (
                    Instant::now() + Duration::from_secs(MAX_AGE_SECONDS),
                    value.clone(),
                ),
            );
        }
        value
    }

    async fn admit(&self, viewer: Uuid, now: Instant) -> bool {
        let mut budget = self.budget.lock().await;
        budget
            .viewers
            .retain(|_, (start, _)| now.duration_since(*start) < Duration::from_secs(60));
        if budget
            .global
            .is_none_or(|(start, _)| now.duration_since(start) >= Duration::from_secs(60))
        {
            budget.global = Some((now, 0));
        }
        if budget.global.is_some_and(|(_, used)| used >= 100)
            || (budget.viewers.len() >= MAX_VIEWERS && !budget.viewers.contains_key(&viewer))
        {
            return false;
        }
        let entry = budget.viewers.entry(viewer).or_insert((now, 0));
        if entry.1 >= 20 {
            return false;
        }
        entry.1 += 1;
        if let Some((_, used)) = &mut budget.global {
            *used += 1;
        }
        true
    }

    async fn lookup(&self, id: &str) -> Option<Preparation> {
        let target = "https://www.googleapis.com/youtube/v3/videos";
        #[cfg(test)]
        let target = self.test_endpoint.as_deref().unwrap_or(target);
        let mut response = self
            .client
            .get(target)
            .header("X-Goog-Api-Key", self.key.clone())
            .query(&[
                ("part", "id,status"),
                ("id", id),
                ("fields", "items(id,status(embeddable,madeForKids))"),
            ])
            .send()
            .await
            .ok()?;
        if !response.status().is_success()
            || response
                .content_length()
                .is_some_and(|n| n > MAX_BODY as u64)
        {
            return None;
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if body.len().saturating_add(chunk.len()) > MAX_BODY {
                return None;
            }
            body.extend_from_slice(&chunk);
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        parse_response(id, &body, now)
    }
}

fn parse_response(id: &str, body: &[u8], checked: u64) -> Option<Preparation> {
    let raw: serde_json::Value = serde_json::from_slice(body).ok()?;
    let items = raw.get("items")?.as_array()?;
    if items.is_empty() {
        return Some(Preparation::unavailable(id, Availability::NotFound));
    }
    if items.len() != 1 || items[0].get("id")?.as_str()? != id {
        return None;
    }
    let status = items[0].get("status")?;
    let embeddable = status.get("embeddable")?.as_bool()?;
    // A missing flag is unknown. Never interpret a provider omission as false.
    let made_for_kids = status.get("madeForKids")?.as_bool()?;
    Some(Preparation {
        schema_version: 1,
        video_id: id.to_owned(),
        availability: if embeddable {
            Availability::Ready
        } else {
            Availability::NotEmbeddable
        },
        embeddable: Some(embeddable),
        made_for_kids: Some(made_for_kids),
        checked_at: Some(checked),
        expires_at: Some(checked.checked_add(MAX_AGE_SECONDS)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metadata_response_is_identity_checked_and_preserves_kids_status() {
        let id = "dQw4w9WgXcQ";
        let value = parse_response(
            id,
            br#"{"items":[{"id":"dQw4w9WgXcQ","status":{"embeddable":true,"madeForKids":true}}]}"#,
            1000,
        )
        .unwrap();
        assert_eq!(value.made_for_kids, Some(true));
        assert!(value.allows_player(id, 1001));
        for bytes in [
            br#"{"items":[{"id":"aaaaaaaaaaa","status":{"embeddable":true,"madeForKids":false}}]}"#.as_slice(),
            br#"{"items":[{"id":"dQw4w9WgXcQ","status":{"embeddable":true}}]}"#,
            br#"{"items":[{"id":"dQw4w9WgXcQ","status":{"embeddable":"true","madeForKids":false}}]}"#,
            br#"{"items":null}"#,
            br#"{"items":[{"id":"dQw4w9WgXcQ"},{"id":"dQw4w9WgXcQ"}]}"#,
        ] { assert!(parse_response(id, bytes, 1000).is_none()); }
        let denied = parse_response(id, br#"{"items":[{"id":"dQw4w9WgXcQ","status":{"embeddable":false,"madeForKids":false}}]}"#, 1000).unwrap();
        assert_eq!(denied.availability, Availability::NotEmbeddable);
        assert!(!denied.allows_player(id, 1001));
        assert_eq!(
            parse_response(id, br#"{"items":[]}"#, 1000)
                .unwrap()
                .availability,
            Availability::NotFound
        );
    }
    #[tokio::test]
    async fn quota_budget_is_bounded_per_viewer_and_recovers_after_one_minute() {
        let service = Service::new("fixture_private_credential_12345".into()).unwrap();
        let viewer = Uuid::from_u128(1);
        let now = Instant::now();
        for _ in 0..20 {
            assert!(service.admit(viewer, now).await);
        }
        assert!(!service.admit(viewer, now).await);
        assert!(service.admit(viewer, now + Duration::from_secs(60)).await);
    }
    #[tokio::test]
    async fn metadata_http_bounds_cache_refresh_and_sanitizes_provider_failures() {
        use axum::{
            Json, Router,
            extract::{Query, State},
            http::{HeaderMap, StatusCode},
            response::IntoResponse,
            routing::get,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = Arc::new(AtomicUsize::new(0));
        async fn upstream(
            State(calls): State<Arc<AtomicUsize>>,
            Query(query): Query<HashMap<String, String>>,
            headers: HeaderMap,
        ) -> axum::response::Response {
            assert_eq!(
                headers["x-goog-api-key"],
                "fixture_private_credential_12345"
            );
            assert!(headers.get("authorization").is_none());
            assert!(query.get("key").is_none());
            assert_eq!(query["part"], "id,status");
            let step = calls.fetch_add(1, Ordering::SeqCst);
            if query["id"] == "aaaaaaaaaaa" {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "fixture_private_credential_12345 synthetic-user-token",
                )
                    .into_response();
            }
            if query["id"] == "bbbbbbbbbbb" {
                return (
                    StatusCode::FOUND,
                    [(axum::http::header::LOCATION, "/must-not-follow")],
                )
                    .into_response();
            }
            Json(serde_json::json!({"items":[{"id":"dQw4w9WgXcQ",
                "status":{"embeddable":step == 0,"madeForKids":true}}]}))
            .into_response()
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = Router::new()
            .route("/videos", get(upstream))
            .with_state(Arc::clone(&calls));
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let mut service =
            Arc::try_unwrap(Service::new("fixture_private_credential_12345".into()).unwrap())
                .ok()
                .unwrap();
        service.test_endpoint = Some(format!("http://{address}/videos"));
        let user = Uuid::from_u128(1);
        let first = service.prepare(user, "dQw4w9WgXcQ").await;
        assert_eq!(first.availability, Availability::Ready);
        assert_eq!(first.made_for_kids, Some(true));
        assert_eq!(first.expires_at.unwrap() - first.checked_at.unwrap(), 300);
        assert_eq!(
            service.prepare(user, "dQw4w9WgXcQ").await.availability,
            Availability::Ready
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        service.cache.lock().await.get_mut("dQw4w9WgXcQ").unwrap().0 =
            Instant::now() - Duration::from_secs(1);
        assert_eq!(
            service.prepare(user, "dQw4w9WgXcQ").await.availability,
            Availability::NotEmbeddable
        );
        for id in ["aaaaaaaaaaa", "bbbbbbbbbbb"] {
            let value = service.prepare(user, id).await;
            assert_eq!(value.availability, Availability::Unavailable);
            let serialized = serde_json::to_string(&value).unwrap();
            assert!(!serialized.contains("fixture_private_credential"));
            assert!(!serialized.contains("synthetic-user-token"));
            assert!(value.made_for_kids.is_none() && value.expires_at.is_none());
        }
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        task.abort();
    }
}
