//! Cancel-safe anonymous document/image transport following an exact freshly resolved catalog plan.
use crate::{
    free_libraries::Result,
    public_resources::{Request, Selection},
};
use alloc::{borrow::ToOwned, string::String, vec::Vec};
use reqwest::{
    Client, StatusCode,
    header::{CONTENT_ENCODING, CONTENT_TYPE, HeaderMap},
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

#[derive(Clone, Default)]
pub struct PublicResourceClient;
fn active() -> &'static Semaphore {
    static ACTIVE: OnceLock<Semaphore> = OnceLock::new();
    ACTIVE.get_or_init(|| Semaphore::new(2))
}
fn blocked() -> &'static Mutex<BTreeMap<String, Instant>> {
    static BLOCKED: OnceLock<Mutex<BTreeMap<String, Instant>>> = OnceLock::new();
    BLOCKED.get_or_init(|| Mutex::new(BTreeMap::new()))
}
fn check_retry(host: &str) -> Result<()> {
    let mut blocked = blocked()
        .lock()
        .map_err(|_| "Public resource retry state is unavailable")?;
    blocked.retain(|_, until| *until > Instant::now());
    if blocked.contains_key(host) {
        Err("The resource publisher is busy; wait before retrying")
    } else {
        Ok(())
    }
}
fn retry_later(host: &str, delay: Duration) -> Result<()> {
    let mut blocked = blocked()
        .lock()
        .map_err(|_| "Public resource retry state is unavailable")?;
    blocked.retain(|_, until| *until > Instant::now());
    if blocked.len() < 64 || blocked.contains_key(host) {
        blocked.insert(host.into(), Instant::now() + delay);
    }
    Ok(())
}
impl PublicResourceClient {
    pub fn new() -> Self {
        Self
    }
    /// No task or detached transfer survives cancellation. No asset body is cached or persisted.
    pub async fn read(&self, input: &Value) -> Result<Value> {
        let request = Request::parse(input)?;
        let _permit = active()
            .try_acquire()
            .map_err(|_| "Public resource readers are busy; try again shortly")?;
        tokio::time::timeout(Duration::from_secs(45), acquire(request))
            .await
            .map_err(|_| "The complete resource did not arrive in time")?
    }
}
fn checked_mime(headers: &HeaderMap, expected: &str) -> Result<()> {
    if headers.get_all(CONTENT_TYPE).iter().count() != 1
        || headers.get_all(CONTENT_ENCODING).iter().count() > 1
        || headers.contains_key(reqwest::header::CONTENT_RANGE)
        || headers.get(CONTENT_ENCODING).is_some_and(|v| {
            v.to_str()
                .ok()
                .is_none_or(|s| !s.eq_ignore_ascii_case("identity"))
        })
    {
        return Err("The publisher returned an unsupported resource representation");
    }
    let supplied = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .ok_or("The resource media type is missing")?;
    let mut parts = supplied.split(';');
    if !parts
        .next()
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case(expected))
    {
        return Err("The resource media type changed");
    }
    let mut charset = false;
    for part in parts {
        let Some((key, value)) = part.trim().split_once('=') else {
            return Err("The resource media type is invalid");
        };
        if key.trim().eq_ignore_ascii_case("charset") {
            let value = value.trim().trim_matches('"');
            if charset
                || expected != "text/plain"
                || !(value.eq_ignore_ascii_case("utf-8") || value.eq_ignore_ascii_case("us-ascii"))
            {
                return Err("This text edition uses an unsupported encoding");
            }
            charset = true;
        } else {
            return Err("The resource media type has unsupported parameters");
        }
    }
    Ok(())
}
async fn acquire(request: Request) -> Result<Value> {
    let plan = if request.external() {
        crate::external_sources_http::ExternalSourceClient::new()
            .dispatch(request.plan_input())
            .await?
    } else {
        crate::free_libraries_http::FreeLibraryClient::new()
            .map_err(|_| "The catalog transport is unavailable")?
            .dispatch(request.plan_input())
            .await?
    };
    let selected = Selection::from_plan(request, &plan)?;
    let url = crate::external_sources::public_url(selected.url())?;
    let host = url
        .host_str()
        .ok_or("The public resource needs a hostname")?
        .to_owned();
    check_retry(&host)?;
    let addresses = crate::external_sources_http::resolve_public(&url).await?;
    let client = Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("BluefinCatalog/0.1 (https://github.com/glopyglerky/bluefin)")
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(18))
        .resolve_to_addrs(
            url.host_str()
                .ok_or("The public resource needs a hostname")?,
            &addresses,
        )
        .pool_max_idle_per_host(0)
        .build()
        .map_err(|_| "The public resource transport is unavailable")?;
    let mut response = client
        .get(url)
        .header("Accept", selected.mime())
        .header("Accept-Encoding", "identity")
        .send()
        .await
        .map_err(|_| "The complete resource could not be reached")?;
    if matches!(
        response.status(),
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    ) {
        retry_later(
            &host,
            crate::external_sources_http::retry_delay(response.headers()),
        )?;
        return Err("The resource publisher is busy; wait before retrying");
    }
    if response.status() != StatusCode::OK {
        return Err(
            "The publisher did not return the complete resource; use its original source page",
        );
    }
    checked_mime(response.headers(), selected.mime())?;
    let expected = response.content_length();
    if expected.is_some_and(|size| size == 0 || size > selected.max_bytes() as u64) {
        return Err("The complete resource exceeds the reader limit");
    }
    let mut bytes =
        Vec::with_capacity(expected.unwrap_or(65536).min(selected.max_bytes() as u64) as usize);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "The resource transfer was interrupted")?
    {
        if bytes.len().saturating_add(chunk.len()) > selected.max_bytes() {
            return Err("The complete resource exceeds the reader limit");
        }
        bytes.extend_from_slice(&chunk);
    }
    if expected.is_some_and(|size| size != bytes.len() as u64) {
        return Err("The complete resource transfer was truncated");
    }
    selected.complete(&bytes, selected.mime())
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::{CONTENT_RANGE, HeaderValue};
    use serde_json::json;
    #[test]
    fn resource_transport_requires_exact_unencoded_complete_representation() {
        let mut headers = HeaderMap::new();
        assert!(checked_mime(&headers, "text/plain").is_err());
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        );
        assert!(checked_mime(&headers, "text/plain").is_ok());
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/html"));
        assert!(checked_mime(&headers, "text/plain").is_err());
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/pdf"));
        assert!(checked_mime(&headers, "application/pdf").is_ok());
        headers.insert(CONTENT_RANGE, HeaderValue::from_static("bytes 0-9/20"));
        assert!(checked_mime(&headers, "application/pdf").is_err());
        headers.remove(CONTENT_RANGE);
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        assert!(checked_mime(&headers, "application/pdf").is_err());
        headers.remove(CONTENT_ENCODING);
        headers.append(CONTENT_TYPE, HeaderValue::from_static("application/pdf"));
        assert!(checked_mime(&headers, "application/pdf").is_err());
    }
    #[tokio::test]
    async fn disabled_resource_and_caller_url_fail_before_network_or_admission() {
        let input = json!({"operation":"freeLibraryResource","sourceId":"gutenberg","itemId":"ebook-11",
            "country":"US","enabled":false,"freeLibrariesEnabled":true,"action":"read"});
        assert!(PublicResourceClient::new().read(&input).await.is_err());
        let mut input = input;
        input["enabled"] = true.into();
        input["url"] = "https://example.org/private".into();
        assert!(PublicResourceClient::new().read(&input).await.is_err());
    }
}
