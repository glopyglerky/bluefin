//! Bounded, anonymous on-demand reads for the portable free-library registry.
//! No credentials, cookies, caller-selected host, redirects, background refresh or media downloads.
use crate::free_libraries::{self as catalog, MAX_BODY_BYTES, Request, Result};
use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use reqwest::{Client, Url};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::OnceLock,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

mod gutenberg_mirror;

const CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const MAX_CACHE_ENTRIES: usize = 16;
const MAX_CACHE_BYTES: usize = 8 * 1024 * 1024;
const REQUEST_DEADLINE: Duration = Duration::from_secs(10);
const LIBRIVOX_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Clone)]
pub struct FreeLibraryClient;
impl FreeLibraryClient {
    pub fn new() -> core::result::Result<Self, reqwest::Error> {
        Ok(Self)
    }
    /// Native fast paths must let admitted generic book plans verify their publisher mirror.
    pub fn needs_publisher_lookup(request: &Request) -> bool {
        gutenberg_mirror::applies(request)
    }
    /// Every call validates the current source and master switch before reading
    /// either cache or network. Hosts additionally fence returned work to their
    /// current source/country generation and cancel this future when switched off.
    pub async fn dispatch(&self, input: &Value) -> Result<Value> {
        let request = Request::parse(input)?;
        let local = catalog::local_response(&request)?;
        if let Some(response) = &local
            && !Self::needs_publisher_lookup(&request)
        {
            return Ok(response.clone());
        }
        let deadline = if request.source()? == "gutenberg" {
            Duration::from_secs(30)
        } else {
            REQUEST_DEADLINE
        };
        tokio::time::timeout(deadline, async {
            let response = match local {
                Some(response) => response,
                None => self.remote(&request).await?,
            };
            Ok(gutenberg_mirror::prefer(&request, response).await)
        })
        .await
        .map_err(|_| "The free library did not respond in time")?
    }
    async fn remote(&self, request: &Request) -> Result<Value> {
        let url = provider_url(request)?;
        let body = acquire(&url).await?;
        let response = catalog::remote_response(request, &body)?;
        if request.source()? == "radio-browser" && request.operation == catalog::Operation::Plan {
            let stream = response["streamUrl"]
                .as_str()
                .and_then(|s| Url::parse(s).ok())
                .ok_or("The station has no public stream")?;
            crate::external_sources_http::resolve_public(&stream).await?;
        }
        Ok(response)
    }
}
pub use catalog::provider_url;
#[cfg(test)]
use catalog::remote::selected_record;
struct Cached {
    body: Value,
    acquired: Instant,
    expires: Instant,
    bytes: usize,
}
#[derive(Default)]
struct State {
    cache: BTreeMap<String, Cached>,
    last_librivox: Option<Instant>,
    blocked: BTreeMap<String, Instant>,
}
fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}
async fn acquire(url: &Url) -> Result<Value> {
    let key = url.to_string();
    {
        let mut state = state().lock().await;
        if let Some(cached) = state
            .cache
            .get(&key)
            .filter(|entry| Instant::now() < entry.expires)
        {
            return Ok(cached.body.clone());
        }
        if state
            .blocked
            .get(url.host_str().unwrap_or(""))
            .is_some_and(|until| Instant::now() < *until)
        {
            return Err("The publisher is busy; try again after its retry delay");
        }
        // The provider requests spacing of several seconds. This gate is
        // process-wide across all client instances, including concurrent searches.
        if url.host_str() == Some("librivox.org") {
            if let Some(last) = state.last_librivox {
                let remaining = LIBRIVOX_INTERVAL.saturating_sub(last.elapsed());
                if !remaining.is_zero() {
                    tokio::time::sleep(remaining).await;
                }
            }
            state.last_librivox = Some(Instant::now());
        }
    }
    // Even fixed providers must resolve entirely to public addresses. Pin this
    // exact answer set for the request so a DNS change cannot reach a LAN host.
    let addresses = crate::external_sources_http::resolve_public(url).await?;
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("BluefinCatalog/0.1 (https://github.com/glopyglerky/bluefin)")
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(
            if url.host_str() == Some("gutendex.com") {
                25
            } else {
                8
            },
        ))
        .resolve_to_addrs(
            url.host_str().ok_or("The public source needs a hostname")?,
            &addresses,
        )
        .pool_max_idle_per_host(0)
        .build()
        .map_err(|_| "The public source transport is unavailable")?;
    let mut response = client
        .get(url.clone())
        .header(
            "Accept",
            if url.host_str() == Some("www.dvidshub.net") {
                "application/rss+xml"
            } else {
                "application/json"
            },
        )
        .send()
        .await
        .map_err(|_| "The free library could not be reached")?;
    if matches!(
        response.status(),
        reqwest::StatusCode::TOO_MANY_REQUESTS | reqwest::StatusCode::SERVICE_UNAVAILABLE
    ) {
        state().lock().await.blocked.insert(
            url.host_str().unwrap_or("").into(),
            Instant::now() + crate::external_sources_http::retry_delay(response.headers()),
        );
        return Err("The publisher is busy; try again later");
    }
    let cache_for = crate::external_sources_http::cache_lifetime(response.headers(), CACHE_TTL);
    if !response.status().is_success() {
        return Err("The free library declined this request; try its original source page");
    }
    if response
        .content_length()
        .is_some_and(|bytes| bytes > MAX_BODY_BYTES as u64)
    {
        return Err("The free library response is too large");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "The free library response was interrupted")?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_BODY_BYTES {
            return Err("The free library response is too large");
        }
        bytes.extend_from_slice(&chunk);
    }
    let body: Value = if url.host_str() == Some("www.dvidshub.net") {
        Value::String(String::from_utf8(bytes.clone()).map_err(|_| "The public feed is not UTF-8")?)
    } else {
        serde_json::from_slice(&bytes)
            .map_err(|_| "The free library returned an invalid response")?
    };
    if cache_for.is_zero() {
        return Ok(body);
    }
    let mut state = state().lock().await;
    state
        .cache
        .retain(|_, entry| Instant::now() < entry.expires);
    while state.cache.len() >= MAX_CACHE_ENTRIES
        || state.cache.values().map(|entry| entry.bytes).sum::<usize>() + bytes.len()
            > MAX_CACHE_BYTES
    {
        let Some(oldest) = state
            .cache
            .iter()
            .min_by_key(|(_, entry)| entry.acquired)
            .map(|(key, _)| key.clone())
        else {
            break;
        };
        state.cache.remove(&oldest);
    }
    state.cache.insert(
        key,
        Cached {
            body: body.clone(),
            acquired: Instant::now(),
            expires: Instant::now() + cache_for,
            bytes: bytes.len(),
        },
    );
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn browse(source: &str) -> Value {
        json!({"operation":"freeLibraryBrowse","sourceId":source,"country":"US",
            "enabled":true,"freeLibrariesEnabled":true,"cursor":"remote:0"})
    }
    #[test]
    fn provider_requests_use_only_fixed_anonymous_origins_and_bounded_pages() {
        for source in ["ccmixter", "librivox"] {
            let request = Request::parse(&browse(source)).unwrap();
            let url = provider_url(&request).unwrap();
            assert_eq!(url.scheme(), "https");
            assert!(matches!(
                url.host_str(),
                Some("ccmixter.org" | "librivox.org")
            ));
            assert!(url.query_pairs().any(|(k, v)| k == "limit" && v == "20"));
            assert!(!url.as_str().contains("token"));
        }
    }
    #[test]
    fn chapter_lookup_uses_exact_book_and_never_caller_media_path() {
        let request = Request::parse(&json!({"operation":"freeLibraryPlan","sourceId":"librivox",
            "country":"US","enabled":true,"freeLibrariesEnabled":true,
            "itemId":"book-253-section-124135"}))
        .unwrap();
        let url = provider_url(&request).unwrap();
        assert!(url.query_pairs().any(|(k, v)| k == "id" && v == "253"));
        assert!(url.query_pairs().any(|(k, v)| k == "extended" && v == "1"));
        assert!(!url.as_str().contains("124135"));
    }
    #[test]
    fn search_is_encoded_and_librivox_regex_is_literal() {
        let mut input = browse("librivox");
        input["query"] = json!("Pride.* & token=x");
        let request = Request::parse(&input).unwrap();
        let url = provider_url(&request).unwrap();
        assert_eq!(
            url.query_pairs().find(|(k, _)| k == "title").unwrap().1,
            "Pride\\.\\* & token=x"
        );
        assert!(!url.query_pairs().any(|(k, _)| k == "token"));
    }
    #[test]
    fn provider_selection_cannot_substitute_a_different_item() {
        let records = catalog::reviewed_records("librivox").unwrap();
        assert!(selected_record(&records, "librivox", "book-999-section-124135").is_err());
        assert!(selected_record(&records, "ccmixter", "book-253-section-124135").is_err());
    }
}
