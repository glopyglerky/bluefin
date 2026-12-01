//! Server-owned YouTube metadata lookup. This service never fetches audiovisual media.
use bluefin_contract::youtube::{
    Availability, MAX_AGE_SECONDS, MAX_PUBLIC_PLAYLIST_ITEMS, Preparation, PublicAvailability,
    PublicEligibility, PublicKind, PublicVideo, valid_video_id,
};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{Mutex, Semaphore};
use uuid::Uuid;

#[path = "youtube_catalog.rs"]
mod catalog;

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
    public_requests: Semaphore,
    catalog_cursors: Mutex<catalog::CatalogCursors>,
    #[cfg(test)]
    test_endpoint: Option<String>,
    #[cfg(test)]
    test_catalog_origin: Option<String>,
}

#[derive(Default)]
struct Budget {
    viewers: HashMap<Uuid, (Instant, u32)>,
    global: Option<(Instant, u32)>,
    public_minute: Option<(Instant, u32)>,
    public_day: Option<(Instant, u32)>,
}

impl Service {
    /// Use a server-restricted YouTube Data API v3 credential. Error strings are
    /// deliberately constant so neither diagnostics nor HTTP can expose it.
    ///
    /// # Errors
    /// Returns a constant error if the credential is invalid or the HTTP client
    /// cannot be initialized.
    pub fn new(key: String) -> Result<Arc<Self>, &'static str> {
        if !(16..=256).contains(&key.len())
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err("Invalid YouTube API credential");
        }
        let mut header = reqwest::header::HeaderValue::try_from(key)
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
            public_requests: Semaphore::new(1),
            catalog_cursors: Mutex::new(catalog::CatalogCursors::default()),
            #[cfg(test)]
            test_endpoint: None,
            #[cfg(test)]
            test_catalog_origin: None,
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
            if cache.len() >= MAX_CACHE
                && let Some(oldest) = cache
                    .iter()
                    .min_by_key(|(_, (expires, _))| *expires)
                    .map(|(id, _)| id.clone())
            {
                cache.remove(&oldest);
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
        let body = self
            .metadata(
                target,
                &[
                    ("part", "id,status"),
                    ("id", id),
                    ("fields", "items(id,status(embeddable,madeForKids))"),
                ],
            )
            .await?;
        parse_response(id, &body, epoch()?)
    }

    pub(crate) async fn prepare_public(&self, kind: PublicKind, id: &str) -> PublicEligibility {
        let fallback = |status| PublicEligibility::unavailable(kind, id, status);
        let Ok(_permit) = self.public_requests.try_acquire() else {
            return fallback(PublicAvailability::Unavailable);
        };
        let cost = if kind == PublicKind::Playlist { 2 } else { 1 };
        if !self.admit_public(cost, Instant::now()).await {
            return fallback(PublicAvailability::Unavailable);
        }
        match self.lookup_public(kind, id).await {
            Ok(videos) => {
                let Some(now) = epoch() else {
                    return fallback(PublicAvailability::Unavailable);
                };
                PublicEligibility {
                    schema_version: 1,
                    kind,
                    id: id.to_owned(),
                    availability: PublicAvailability::Ready,
                    videos,
                    checked_at: Some(now),
                    expires_at: now.checked_add(MAX_AGE_SECONDS),
                }
            }
            Err(status) => fallback(status),
        }
    }

    async fn admit_public(&self, cost: u32, now: Instant) -> bool {
        // Separate small windows bound anonymous upstream use without trusting
        // an account ID, IP header or persistent identity from public callers.
        let mut budget = self.budget.lock().await;
        let Budget {
            public_minute,
            public_day,
            ..
        } = &mut *budget;
        let minute = quota_counter(public_minute, now, 60);
        let day = quota_counter(public_day, now, 86_400);
        if *minute + cost > 8 || *day + cost > 300 {
            return false;
        }
        *minute += cost;
        *day += cost;
        true
    }

    async fn lookup_public(
        &self,
        kind: PublicKind,
        id: &str,
    ) -> Result<Vec<PublicVideo>, PublicAvailability> {
        if !kind.valid_id(id) {
            return Err(PublicAvailability::Unavailable);
        }
        let ids = if kind == PublicKind::Playlist {
            let body = self
                .metadata(
                    "https://www.googleapis.com/youtube/v3/playlistItems",
                    &[
                        ("part", "contentDetails"),
                        ("playlistId", id),
                        ("maxResults", "50"),
                        ("fields", "nextPageToken,items(contentDetails(videoId))"),
                    ],
                )
                .await
                .ok_or(PublicAvailability::Unavailable)?;
            playlist_members(&body)?
        } else {
            vec![id.to_owned()]
        };
        let selected: std::collections::BTreeSet<_> = ids.iter().map(String::as_str).collect();
        let body = self
            .public_video_metadata(&selected.iter().copied().collect::<Vec<_>>().join(","))
            .await
            .ok_or(PublicAvailability::Unavailable)?;
        checked_members(&ids, &selected, &body)
    }

    async fn public_video_metadata(&self, query_ids: &str) -> Option<Vec<u8>> {
        let target = "https://www.googleapis.com/youtube/v3/videos";
        #[cfg(test)]
        let target = self.test_endpoint.as_deref().unwrap_or(target);
        self.metadata(
            target,
            &[
                ("part", "id,status"),
                ("id", query_ids),
                ("fields", "items(id,status(embeddable,madeForKids))"),
            ],
        )
        .await
    }

    async fn metadata(&self, target: &str, query: &[(&str, &str)]) -> Option<Vec<u8>> {
        let mut response = self
            .client
            .get(target)
            .header("X-Goog-Api-Key", self.key.clone())
            .query(query)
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
        Some(body)
    }
}

fn quota_counter(window: &mut Option<(Instant, u32)>, now: Instant, seconds: u64) -> &mut u32 {
    let bucket = window.get_or_insert((now, 0));
    if now.duration_since(bucket.0) >= Duration::from_secs(seconds) {
        *bucket = (now, 0);
    }
    &mut bucket.1
}

fn epoch() -> Option<u64> {
    Some(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
}

fn playlist_members(body: &[u8]) -> Result<Vec<String>, PublicAvailability> {
    let raw: serde_json::Value =
        serde_json::from_slice(body).map_err(|_| PublicAvailability::Unavailable)?;
    let items = raw["items"]
        .as_array()
        .ok_or(PublicAvailability::Unavailable)?;
    if !raw["nextPageToken"].is_null() || items.len() > MAX_PUBLIC_PLAYLIST_ITEMS {
        return Err(PublicAvailability::PlaylistTooLarge);
    }
    if items.is_empty() {
        return Err(PublicAvailability::NotFound);
    }
    items
        .iter()
        .map(|item| {
            item["contentDetails"]["videoId"]
                .as_str()
                .filter(|id| valid_video_id(id))
                .map(str::to_owned)
                .ok_or(PublicAvailability::Unavailable)
        })
        .collect()
}

fn checked_members(
    ids: &[String],
    selected: &std::collections::BTreeSet<&str>,
    body: &[u8],
) -> Result<Vec<PublicVideo>, PublicAvailability> {
    let raw: serde_json::Value =
        serde_json::from_slice(body).map_err(|_| PublicAvailability::Unavailable)?;
    let items = raw["items"]
        .as_array()
        .ok_or(PublicAvailability::Unavailable)?;
    let mut checked = HashMap::new();
    for item in items {
        let id = item["id"].as_str().ok_or(PublicAvailability::Unavailable)?;
        let status = &item["status"];
        let embeddable = status["embeddable"]
            .as_bool()
            .ok_or(PublicAvailability::Unavailable)?;
        let kids = status["madeForKids"]
            .as_bool()
            .ok_or(PublicAvailability::Unavailable)?;
        if !selected.contains(id) || checked.insert(id, kids).is_some() {
            return Err(PublicAvailability::Unavailable);
        }
        if !embeddable {
            return Err(PublicAvailability::NotEmbeddable);
        }
    }
    ids.iter()
        .map(|id| {
            let made_for_kids = *checked
                .get(id.as_str())
                .ok_or(PublicAvailability::NotFound)?;
            Ok(PublicVideo {
                video_id: id.clone(),
                made_for_kids,
            })
        })
        .collect()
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
    fn public_playlist_checks_each_member_and_preserves_order() {
        let ids = playlist_members(
            br#"{"items":[
            {"contentDetails":{"videoId":"dQw4w9WgXcQ"}},
            {"contentDetails":{"videoId":"aaaaaaaaaaa"}},
            {"contentDetails":{"videoId":"dQw4w9WgXcQ"}}]}"#,
        )
        .unwrap();
        let complete = br#"{"items":[
            {"id":"aaaaaaaaaaa","status":{"embeddable":true,"madeForKids":false}},
            {"id":"dQw4w9WgXcQ","status":{"embeddable":true,"madeForKids":true}}]}"#;
        let ordered =
            checked_members(&ids, &ids.iter().map(String::as_str).collect(), complete).unwrap();
        assert_eq!(
            ordered
                .iter()
                .map(|item| item.video_id.clone())
                .collect::<Vec<_>>(),
            ids
        );
        assert!(ordered[0].made_for_kids && !ordered[1].made_for_kids && ordered[2].made_for_kids);
        for (body, expected) in [
            (br#"{"items":[{"id":"dQw4w9WgXcQ","status":{"embeddable":true,"madeForKids":true}}]}"#.as_slice(), PublicAvailability::NotFound),
            (br#"{"items":[{"id":"dQw4w9WgXcQ","status":{"embeddable":false,"madeForKids":false}}]}"#, PublicAvailability::NotEmbeddable),
            (br#"{"items":[{"id":"dQw4w9WgXcQ","status":{"embeddable":true}}]}"#, PublicAvailability::Unavailable),
        ] {
            assert_eq!(checked_members(&ids, &ids.iter().map(String::as_str).collect(), body), Err(expected));
        }
        assert_eq!(
            playlist_members(br#"{"nextPageToken":"next","items":[]}"#),
            Err(PublicAvailability::PlaylistTooLarge)
        );
    }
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
        use crate::extract::Query;
        use axum::{
            Json, Router,
            extract::State,
            http::{HeaderMap, StatusCode},
            response::IntoResponse,
            routing::get,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};
        async fn upstream(
            State(calls): State<Arc<AtomicUsize>>,
            Query(query): Query<Vec<(String, String)>>,
            headers: HeaderMap,
        ) -> axum::response::Response {
            let query: HashMap<_, _> = query.into_iter().collect();
            assert_eq!(
                headers["x-goog-api-key"],
                "fixture_private_credential_12345"
            );
            assert!(headers.get("authorization").is_none());
            assert!(!query.contains_key("key"));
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
        let calls = Arc::new(AtomicUsize::new(0));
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
            Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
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

    #[tokio::test]
    async fn youtube_catalog_follows_channel_uploads_and_checks_every_page() {
        use crate::extract::Query;
        use axum::{Json, Router, http::HeaderMap, routing::get};
        use bluefin_contract::youtube::{PublicBrowseAvailability, parse_public_source};
        use serde_json::{Value, json};
        const CHANNEL: &str = "UCabcdefghijklmnopqrstuv";
        const UPLOADS: &str = "UUabcdefghijklmnopqrstuv";
        const FIRST: &str = "aaaaaaaaaaa";
        const SECOND: &str = "bbbbbbbbbbb";
        let query_only = |headers: &HeaderMap| {
            assert_eq!(
                headers["x-goog-api-key"],
                "fixture_private_credential_12345"
            );
            assert!(headers.get("authorization").is_none());
        };
        let provider = Router::new()
            .route("/channels", get(move |Query(query): Query<Vec<(String, String)>>, headers: HeaderMap| async move {
                let query: HashMap<_, _> = query.into_iter().collect();
                query_only(&headers);
                assert_eq!(query["forHandle"], "example");
                assert!(!query.contains_key("key"));
                Json(json!({"items":[{"id":CHANNEL,"contentDetails":{"relatedPlaylists":{"uploads":UPLOADS}}}]}))
            }))
            .route("/playlistItems", get(move |Query(query): Query<Vec<(String, String)>>, headers: HeaderMap| async move {
                let query: HashMap<_, _> = query.into_iter().collect();
                query_only(&headers);
                assert_eq!(query["playlistId"], UPLOADS);
                assert_eq!(query["maxResults"], "20");
                let mut page: Value = json!({"items":[{"contentDetails":{"videoId":FIRST},"snippet":{"title":"First"}}],
                    "nextPageToken":"fixture-next"});
                if let Some(token) = query.get("pageToken") {
                    assert_eq!(token, "fixture-next");
                    page = json!({"items":[{"contentDetails":{"videoId":SECOND},"snippet":{"title":"Second"}}]});
                }
                Json(page)
            }))
            .route("/videos", get(move |Query(query): Query<Vec<(String, String)>>, headers: HeaderMap| async move {
                let query: HashMap<_, _> = query.into_iter().collect();
                query_only(&headers);
                let id = &query["id"];
                let status = match id.as_str() {
                    FIRST => json!({"embeddable":true,"madeForKids":false}),
                    SECOND => json!({"embeddable":true}),
                    _ => panic!("unexpected video identity"),
                };
                Json(json!({"items":[{"id":id,"status":status}]}))
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, provider).await.unwrap() });
        let mut service =
            Arc::try_unwrap(Service::new("fixture_private_credential_12345".into()).unwrap())
                .ok()
                .unwrap();
        service.test_catalog_origin = Some(origin.clone());
        service.test_endpoint = Some(format!("{origin}/videos"));
        let source = parse_public_source("@example").unwrap();
        let first = service.browse_public(source.clone(), None).await;
        assert_eq!(first.availability, PublicBrowseAvailability::Ready);
        assert!(first.matches(&source, epoch().unwrap()));
        assert_eq!(first.items[0].selection.id, FIRST);
        assert!(!first.items[0].eligibility.videos[0].made_for_kids);
        let cursor = first.next_cursor.as_deref().unwrap();
        assert_ne!(cursor, "fixture-next");
        let other = parse_public_source(CHANNEL).unwrap();
        assert_eq!(
            service
                .browse_public(other, Some(cursor))
                .await
                .availability,
            PublicBrowseAvailability::CursorExpired
        );
        let second = service.browse_public(source.clone(), Some(cursor)).await;
        assert!(second.matches(&source, epoch().unwrap()));
        assert_eq!(second.items[0].selection.id, SECOND);
        assert_eq!(
            second.items[0].eligibility.availability,
            PublicAvailability::Unavailable
        );
        assert_eq!(second.items[0].eligibility.videos.as_slice(), []);
        assert!(second.next_cursor.is_none());
        task.abort();
    }
}
