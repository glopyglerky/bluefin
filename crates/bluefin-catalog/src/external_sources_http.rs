//! Anonymous, bounded transport for explicitly selected public feed descriptors.
use crate::{
    external_sources as source,
    free_libraries::{MAX_BODY_BYTES, Result},
};
use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr},
    sync::OnceLock,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{Mutex, Semaphore};
struct Cached {
    body: String,
    inserted: Instant,
    expires: Instant,
}
#[derive(Default)]
struct State {
    cache: BTreeMap<String, Cached>,
    last: BTreeMap<String, Instant>,
}
static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static ACTIVE: OnceLock<Semaphore> = OnceLock::new();
/// True only for routable public addresses accepted by anonymous source transports.
pub fn public_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_documentation()
                || ip.is_multicast()
                || ip.octets()[0] == 0
                || ip.octets()[0] >= 240
                || (ip.octets()[0] == 100 && (64..=127).contains(&ip.octets()[1]))
                || (ip.octets()[0] == 192 && ip.octets()[1] == 0 && ip.octets()[2] == 0)
                || (ip.octets()[0] == 192 && ip.octets()[1] == 88 && ip.octets()[2] == 99)
                || (ip.octets()[0] == 198 && (18..=19).contains(&ip.octets()[1])))
        }
        IpAddr::V6(ip) => {
            !ip.is_loopback()
                && !ip.is_unspecified()
                && !ip.is_unique_local()
                && !ip.is_unicast_link_local()
                && !ip.is_multicast()
                && ip
                    .to_ipv4_mapped()
                    .is_none_or(|v| public_address(IpAddr::V4(v)))
                && (ip.segments()[0] & 0xe000) == 0x2000
                && !(ip.segments()[0] == 0x2001
                    && (ip.segments()[1] <= 0x01ff || ip.segments()[1] == 0xdb8))
                && ip.segments()[0] != 0x2002
        }
    }
}

pub(crate) fn cache_lifetime(headers: &reqwest::header::HeaderMap, fallback: Duration) -> Duration {
    let mut lifetime = None;
    let mut revalidate = false;
    for field in headers.get_all(reqwest::header::CACHE_CONTROL).iter() {
        let Ok(field) = field.to_str() else {
            return Duration::ZERO;
        };
        for directive in field.split(',') {
            let mut parts = directive.trim().splitn(2, '=');
            let name = parts.next().unwrap_or("").trim().to_ascii_lowercase();
            if matches!(name.as_str(), "no-store" | "no-cache") {
                return Duration::ZERO;
            }
            if name == "must-revalidate" {
                revalidate = true;
            }
            if name == "max-age" {
                let Some(seconds) = parts
                    .next()
                    .map(str::trim)
                    .map(|value| value.trim_matches('"'))
                    .and_then(|value| value.parse::<u64>().ok())
                else {
                    return Duration::ZERO;
                };
                if lifetime.is_some() {
                    return Duration::ZERO;
                }
                lifetime = Some(Duration::from_secs(seconds).min(fallback));
            }
        }
    }
    if headers
        .get(reqwest::header::PRAGMA)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .any(|v| v.trim().eq_ignore_ascii_case("no-cache"))
        })
    {
        return Duration::ZERO;
    }
    // Without a parsed validator/freshness date, an explicit Expires value is
    // re-fetched instead of being replaced by a longer heuristic lifetime.
    let explicit_date = headers.contains_key(reqwest::header::EXPIRES);
    let lifetime = lifetime.unwrap_or(if revalidate || explicit_date {
        Duration::ZERO
    } else {
        fallback
    });
    let age = headers
        .get(reqwest::header::AGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    lifetime.saturating_sub(Duration::from_secs(age))
}
pub(crate) fn retry_delay(headers: &reqwest::header::HeaderMap) -> Duration {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let delay = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| crate::music_http::parse_retry_after(v, now.as_secs()))
        .unwrap_or(Duration::from_secs(60))
        .min(Duration::from_secs(900));
    delay + Duration::from_millis(u64::from(now.subsec_nanos() % 251))
}

/// Resolve once and reject the entire answer set if any address is nonpublic.
pub async fn resolve_public(url: &url::Url) -> Result<Vec<SocketAddr>> {
    let host = url.host_str().ok_or("Missing public source host")?;
    let addresses: Vec<SocketAddr> =
        tokio::time::timeout(Duration::from_secs(4), tokio::net::lookup_host((host, 443)))
            .await
            .map_err(|_| "The public source could not be resolved in time")?
            .map_err(|_| "The public source could not be resolved")?
            .take(33)
            .collect();
    if addresses.is_empty()
        || addresses.len() > 32
        || addresses
            .iter()
            .any(|address| !public_address(address.ip()))
    {
        return Err("This source does not resolve to a public address");
    }
    Ok(addresses)
}

#[derive(Clone, Default)]
pub struct ExternalSourceClient;
impl ExternalSourceClient {
    pub fn new() -> Self {
        Self
    }
    pub async fn dispatch(&self, input: &Value) -> Result<Value> {
        let plan = source::prepare(input)?;
        if let Some(response) = plan.get("response") {
            return Ok(response.clone());
        }
        let url = source::public_url(plan["url"].as_str().ok_or("Missing public feed URL")?)?;
        let max_bytes = plan["maxBytes"]
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .filter(|v| *v == MAX_BODY_BYTES || *v == source::MAX_PLAYLIST_BYTES)
            .ok_or("Invalid public feed body limit")?;
        let body = tokio::time::timeout(Duration::from_secs(20), async {
            if max_bytes == MAX_BODY_BYTES {
                acquire(url).await
            } else {
                acquire_limited(url, max_bytes, None).await
            }
        })
        .await
        .map_err(|_| "The public source did not respond in time")??;
        let response = source::complete(input, &body)?;
        if input["operation"] == "externalSourcePlan" {
            let stream = source::public_url(
                response["streamUrl"]
                    .as_str()
                    .ok_or("The public source has no stream")?,
            )?;
            resolve_public(&stream).await?;
        }
        Ok(response)
    }
}
pub(crate) async fn acquire(url: url::Url) -> Result<String> {
    acquire_limited(url, MAX_BODY_BYTES, None).await
}

pub(crate) async fn acquire_live_score(url: url::Url, max_bytes: usize) -> Result<String> {
    acquire_limited(url, max_bytes, Some(Duration::from_secs(15))).await
}

async fn acquire_limited(
    url: url::Url,
    max_bytes: usize,
    freshness: Option<Duration>,
) -> Result<String> {
    let key = url.to_string();
    let state = STATE.get_or_init(|| Mutex::new(State::default()));
    {
        let mut state = state.lock().await;
        state
            .cache
            .retain(|_, entry| Instant::now() < entry.expires);
        if let Some(entry) = state
            .cache
            .get(&key)
            .filter(|entry| freshness.is_none_or(|limit| entry.inserted.elapsed() <= limit))
        {
            if entry.body.len() > max_bytes {
                return Err("The public feed is too large");
            }
            return Ok(entry.body.clone());
        }
    }
    let _permit = ACTIVE
        .get_or_init(|| Semaphore::new(4))
        .try_acquire()
        .map_err(|_| "Public sources are busy; try again shortly")?;
    let host = url
        .host_str()
        .ok_or("Missing public source host")?
        .to_string();
    let wait = {
        let mut state = state.lock().await;
        let now = Instant::now();
        state
            .last
            .retain(|_, at| now.saturating_duration_since(*at) < Duration::from_secs(120));
        if state.last.len() >= 128 && !state.last.contains_key(&host) {
            return Err("Too many active public sources");
        }
        let at = state
            .last
            .get(&host)
            .map(|at| *at + Duration::from_secs(1))
            .unwrap_or(now)
            .max(now);
        if at.saturating_duration_since(now) > Duration::from_secs(10) {
            return Err("This source is busy; try again shortly");
        }
        state.last.insert(host.clone(), at);
        at.saturating_duration_since(now)
    };
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
    let addresses = resolve_public(&url).await?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("Bluefin/1.0 (+https://github.com/glopyglerky/bluefin)")
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(10))
        .resolve_to_addrs(&host, &addresses)
        .build()
        .map_err(|_| "Public sources are unavailable")?;
    let mut response=client.get(url).header("Accept","application/atom+xml, application/rss+xml, application/opds+json, application/feed+json, application/json, application/xml, text/xml, application/vnd.apple.mpegurl, audio/x-mpegurl, text/plain").send().await.map_err(|_|"The public source could not be reached")?;
    if matches!(
        response.status(),
        reqwest::StatusCode::TOO_MANY_REQUESTS | reqwest::StatusCode::SERVICE_UNAVAILABLE
    ) {
        let retry = retry_delay(response.headers());
        state.lock().await.last.insert(host, Instant::now() + retry);
        return Err("The publisher is busy; try again later");
    }
    if freshness.is_some()
        && response
            .headers()
            .get(reqwest::header::AGE)
            .is_some_and(|field| {
                field
                    .to_str()
                    .ok()
                    .and_then(|age| age.parse::<u64>().ok())
                    .is_none_or(|age| age > 30)
            })
    {
        return Err("The sports provider update is stale");
    }
    let cache_for = cache_lifetime(
        response.headers(),
        freshness.unwrap_or(Duration::from_secs(300)),
    );
    if !response.status().is_success() {
        return Err(
            "This public source is unavailable; open its original page or check the feed URL",
        );
    }
    if response
        .content_length()
        .is_some_and(|n| n > max_bytes as u64)
    {
        return Err("The public feed is too large");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "The public feed was interrupted")?
    {
        if bytes.len().saturating_add(chunk.len()) > max_bytes {
            return Err("The public feed is too large");
        }
        bytes.extend_from_slice(&chunk);
    }
    let body = String::from_utf8(bytes).map_err(|_| "The public feed must use UTF-8 text")?;
    if cache_for.is_zero() {
        return Ok(body);
    }
    let mut state = state.lock().await;
    while state.cache.len() >= 16
        || state.cache.values().map(|v| v.body.len()).sum::<usize>() + body.len() > 8 * 1024 * 1024
    {
        let Some(oldest) = state
            .cache
            .iter()
            .min_by_key(|(_, v)| v.inserted)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        state.cache.remove(&oldest);
    }
    state.cache.insert(
        key,
        Cached {
            body: body.clone(),
            inserted: Instant::now(),
            expires: Instant::now() + cache_for,
        },
    );
    Ok(body)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_public_feeds_cannot_resolve_local_or_metadata_addresses() {
        for ip in [
            "127.0.0.1",
            "10.0.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.19.255.1",
            "192.0.0.1",
            "192.88.99.1",
            "2001:20::1",
            "2002:0a00:0001::1",
            "::1",
            "fc00::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(!public_address(ip.parse().unwrap()), "{ip}");
        }
        assert!(public_address("1.1.1.1".parse().unwrap()));
        assert!(public_address("2606:4700:4700::1111".parse().unwrap()));
    }
    #[test]
    fn publisher_cache_directives_never_become_stale_successes() {
        use reqwest::header::{AGE, CACHE_CONTROL, HeaderMap, HeaderValue};
        let mut headers = HeaderMap::new();
        for field in [
            "no-store",
            "private, no-cache",
            "max-age=0, must-revalidate",
            "must-revalidate",
            "max-age=abc",
            "max-age=30, max-age=60",
        ] {
            headers.insert(CACHE_CONTROL, HeaderValue::from_str(field).unwrap());
            assert_eq!(
                cache_lifetime(&headers, Duration::from_secs(300)),
                Duration::ZERO,
                "{field}"
            );
        }
        headers.insert(
            CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=60, must-revalidate"),
        );
        headers.insert(AGE, HeaderValue::from_static("20"));
        assert_eq!(
            cache_lifetime(&headers, Duration::from_secs(300)),
            Duration::from_secs(40)
        );
        headers.insert(AGE, HeaderValue::from_static("90"));
        assert_eq!(
            cache_lifetime(&headers, Duration::from_secs(300)),
            Duration::ZERO
        );
    }
    #[test]
    fn publisher_retry_deadlines_have_a_bounded_delay_and_small_jitter() {
        use reqwest::header::{HeaderMap, HeaderValue, RETRY_AFTER};
        let mut headers = HeaderMap::new();
        headers.insert(RETRY_AFTER, HeaderValue::from_static("120"));
        let delay = retry_delay(&headers);
        assert!((Duration::from_secs(120)..=Duration::from_millis(120250)).contains(&delay));
        headers.insert(RETRY_AFTER, HeaderValue::from_static("86400"));
        assert!(retry_delay(&headers) <= Duration::from_millis(900250));
    }
}
