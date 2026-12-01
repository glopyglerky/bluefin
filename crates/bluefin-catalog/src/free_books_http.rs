//! Anonymous, bounded transport for fixed reviewed complete text editions.
//! No account state, caller URL, redirect, cookie store or background task.
use crate::{
    free_books::{self, MAX_TEXT_BYTES, Selection},
    free_libraries::Result,
};
use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use reqwest::{Client, StatusCode, Url};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::OnceLock,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, Semaphore};

const DEADLINE: Duration = Duration::from_secs(18);
const CACHE_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_CACHE_ENTRIES: usize = 2;

#[derive(Clone, Default)]
pub struct FreeBookClient;
impl FreeBookClient {
    pub fn new() -> Self {
        Self
    }
    /// Revalidate country and both switches even on cache hits. Hosts retire
    /// this future on selection, account, country or source changes.
    pub async fn read(&self, input: &Value) -> Result<Value> {
        let selection = free_books::prepare(input)?;
        tokio::time::timeout(DEADLINE, acquire(&selection))
            .await
            .map_err(|_| "The complete book did not arrive in time")?
    }
}
struct Cached {
    body: Value,
    expires: Instant,
}
#[derive(Default)]
struct State {
    cache: BTreeMap<String, Cached>,
    blocked_until: Option<Instant>,
}
fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}
fn active() -> &'static Semaphore {
    static ACTIVE: OnceLock<Semaphore> = OnceLock::new();
    ACTIVE.get_or_init(|| Semaphore::new(2))
}
fn checked_mime(headers: &reqwest::header::HeaderMap) -> Result<String> {
    if headers
        .get_all(reqwest::header::CONTENT_TYPE)
        .iter()
        .count()
        != 1
        || headers
            .get_all(reqwest::header::CONTENT_ENCODING)
            .iter()
            .count()
            > 1
        || headers
            .get(reqwest::header::CONTENT_ENCODING)
            .is_some_and(|v| {
                v.to_str()
                    .ok()
                    .is_none_or(|s| !s.eq_ignore_ascii_case("identity"))
            })
    {
        return Err("The publisher returned an unsupported text representation");
    }
    let mime = headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .ok_or("The book media type is missing")?;
    if !mime
        .split(';')
        .next()
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("text/plain"))
    {
        return Err("The publisher did not return plain text");
    }
    Ok(mime.into())
}
async fn acquire(selection: &Selection) -> Result<Value> {
    let key = selection.item_id().to_string();
    {
        let mut state = state().lock().await;
        state
            .cache
            .retain(|_, entry| Instant::now() < entry.expires);
        if let Some(entry) = state.cache.get(&key) {
            return Ok(entry.body.clone());
        }
        if state
            .blocked_until
            .is_some_and(|until| Instant::now() < until)
        {
            return Err("The text publisher is busy; try again after its retry delay");
        }
    }
    let _permit = active()
        .try_acquire()
        .map_err(|_| "Book readers are busy; try again shortly")?;
    let url = Url::parse(selection.url()).map_err(|_| "Invalid reviewed text URL")?;
    if url.scheme() != "https"
        || url.host_str() != Some("mirrors.xmission.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.port().is_some()
    {
        return Err("This edition has no reviewed text transport");
    }
    let addresses = crate::external_sources_http::resolve_public(&url).await?;
    let client = Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("BluefinCatalog/0.1 (https://github.com/glopyglerky/bluefin)")
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(13))
        .resolve_to_addrs("mirrors.xmission.com", &addresses)
        .pool_max_idle_per_host(0)
        .build()
        .map_err(|_| "The public book transport is unavailable")?;
    let mut response = client
        .get(url)
        .header("Accept", "text/plain")
        .header("Accept-Encoding", "identity")
        .send()
        .await
        .map_err(|_| "The reviewed text could not be reached")?;
    if matches!(
        response.status(),
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    ) {
        state().lock().await.blocked_until =
            Some(Instant::now() + crate::external_sources_http::retry_delay(response.headers()));
        return Err("The text publisher is busy; try again later");
    }
    if response.status() != StatusCode::OK {
        return Err("The publisher did not return the complete reviewed book");
    }
    let mime = checked_mime(response.headers())?;
    if response
        .content_length()
        .is_some_and(|n| n != selection.byte_count() as u64 || n > MAX_TEXT_BYTES as u64)
    {
        return Err("The complete text edition changed");
    }
    let lifetime = crate::external_sources_http::cache_lifetime(response.headers(), CACHE_TTL);
    let mut bytes = Vec::with_capacity(selection.byte_count());
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "The complete book transfer was interrupted")?
    {
        if bytes.len().saturating_add(chunk.len()) > selection.byte_count()
            || bytes.len().saturating_add(chunk.len()) > MAX_TEXT_BYTES
        {
            return Err("The book response is larger than its reviewed edition");
        }
        bytes.extend_from_slice(&chunk);
    }
    let body = selection.complete(&bytes, &mime)?;
    if !lifetime.is_zero() {
        let mut state = state().lock().await;
        state
            .cache
            .retain(|_, entry| Instant::now() < entry.expires);
        if state.cache.len() < MAX_CACHE_ENTRIES || state.cache.contains_key(&key) {
            state.cache.insert(
                key,
                Cached {
                    body: body.clone(),
                    expires: Instant::now() + lifetime,
                },
            );
        }
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::{CONTENT_ENCODING, CONTENT_TYPE, HeaderMap, HeaderValue};
    use serde_json::json;
    #[test]
    fn text_transport_rejects_html_encoded_and_ambiguous_representations() {
        let mut headers = HeaderMap::new();
        assert!(checked_mime(&headers).is_err());
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/html"));
        assert!(checked_mime(&headers).is_err());
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        );
        assert!(checked_mime(&headers).is_ok());
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        assert!(checked_mime(&headers).is_err());
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static("identity"));
        assert!(checked_mime(&headers).is_ok());
        headers.append(CONTENT_TYPE, HeaderValue::from_static("text/plain"));
        assert!(checked_mime(&headers).is_err());
    }
    #[tokio::test]
    async fn disabled_unreviewed_and_ineligible_reads_stop_before_transport() {
        let valid = json!({"operation":"freeLibraryReadText","sourceId":"gutenberg",
            "itemId":"book-11","country":"US","enabled":true,"freeLibrariesEnabled":true});
        for (field, value) in [
            ("enabled", json!(false)),
            ("freeLibrariesEnabled", json!(false)),
            ("country", json!("GB")),
            ("itemId", json!("directory")),
            ("url", json!("https://127.0.0.1/")),
        ] {
            let mut input = valid.clone();
            input[field] = value;
            assert!(FreeBookClient::new().read(&input).await.is_err());
        }
    }
}
