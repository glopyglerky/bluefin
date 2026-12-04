//! Anonymous on-demand transport for the fixed public channel directory API.
//! One bounded shared snapshot prevents per-page or per-keystroke full downloads.
use crate::{
    free_libraries::Result,
    public_live_directory::{self as directory, Catalog, Request},
};
use alloc::vec::Vec;
use serde_json::Value;
use std::{
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, Semaphore};

const BASE: &str = "https://iptv-org.github.io/api/";
const MAX_BODY: usize = 12 * 1024 * 1024;
const MAX_BLOCKLIST: usize = 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(30);
const TTL: Duration = Duration::from_secs(5 * 60);

struct Snapshot {
    catalog: Arc<Catalog>,
    expires: Instant,
}
#[derive(Default)]
struct State {
    snapshot: Option<Snapshot>,
    retry_at: Option<Instant>,
}
static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static FETCH: OnceLock<Semaphore> = OnceLock::new();

/// Fetch or reuse the current directory only after validating explicit source switches.
pub async fn dispatch(input: &Value) -> Result<Value> {
    let request = Request::parse(input)?;
    tokio::time::timeout(DEADLINE, async {
        let catalog = acquire().await?;
        let response = catalog.respond(&request)?;
        if request.channel_id.is_some() {
            let url = crate::external_sources::public_url(
                response["streamUrl"]
                    .as_str()
                    .ok_or("The public channel has no stream")?,
            )?;
            crate::external_sources_http::resolve_public(&url).await?;
        }
        Ok(response)
    })
    .await
    .map_err(|_| "The public channel directory did not respond in time")?
}
async fn cached() -> Result<Option<Arc<Catalog>>> {
    let state = STATE
        .get_or_init(|| Mutex::new(State::default()))
        .lock()
        .await;
    if state.retry_at.is_some_and(|until| Instant::now() < until) {
        return Err("The public channel directory is busy; try again after its retry delay");
    }
    Ok(state
        .snapshot
        .as_ref()
        .filter(|snapshot| Instant::now() < snapshot.expires)
        .map(|snapshot| Arc::clone(&snapshot.catalog)))
}
pub(crate) async fn acquire() -> Result<Arc<Catalog>> {
    if let Some(catalog) = cached().await? {
        return Ok(catalog);
    }
    let _permit = FETCH
        .get_or_init(|| Semaphore::new(1))
        .acquire()
        .await
        .map_err(|_| "The public channel directory is unavailable")?;
    if let Some(catalog) = cached().await? {
        return Ok(catalog);
    }
    let url = url::Url::parse(BASE).map_err(|_| "Invalid public channel directory")?;
    let addresses = crate::external_sources_http::resolve_public(&url).await?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("BluefinCatalog/0.1 (https://github.com/glopyglerky/bluefin)")
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(20))
        .resolve_to_addrs("iptv-org.github.io", &addresses)
        .pool_max_idle_per_host(0)
        .build()
        .map_err(|_| "Public channel transport is unavailable")?;
    // Require the current removal list before any stream becomes visible.
    let (blocklist, block_ttl) = fetch(&client, "blocklist.json", MAX_BLOCKLIST).await?;
    let (channels, streams, logos, countries) = tokio::join!(
        fetch(&client, "channels.json", MAX_BODY),
        fetch(&client, "streams.json", MAX_BODY),
        fetch(&client, "logos.json", MAX_BODY),
        fetch(&client, "countries.json", MAX_BLOCKLIST)
    );
    let (channels, channel_ttl) = channels?;
    let (streams, stream_ttl) = streams?;
    let (logos, logo_ttl) = logos.unwrap_or((Value::Null, TTL));
    let (countries, country_ttl) = countries.unwrap_or((Value::Null, TTL));
    let catalog = Arc::new(directory::from_upstream_with_metadata(
        &channels, &streams, &blocklist, &logos, &countries,
    )?);
    let lifetime = block_ttl
        .min(channel_ttl)
        .min(stream_ttl)
        .min(logo_ttl)
        .min(country_ttl);
    let mut state = STATE
        .get_or_init(|| Mutex::new(State::default()))
        .lock()
        .await;
    state.retry_at = None;
    state.snapshot = if lifetime.is_zero() {
        None
    } else {
        Some(Snapshot {
            catalog: Arc::clone(&catalog),
            expires: Instant::now() + lifetime,
        })
    };
    Ok(catalog)
}
async fn fetch(
    client: &reqwest::Client,
    filename: &str,
    max_bytes: usize,
) -> Result<(Value, Duration)> {
    let mut response = client
        .get(alloc::format!("{BASE}{filename}"))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|_| "The public channel directory could not be reached")?;
    if matches!(
        response.status(),
        reqwest::StatusCode::TOO_MANY_REQUESTS | reqwest::StatusCode::SERVICE_UNAVAILABLE
    ) {
        let retry = crate::external_sources_http::retry_delay(response.headers());
        STATE
            .get_or_init(|| Mutex::new(State::default()))
            .lock()
            .await
            .retry_at = Some(Instant::now() + retry);
        return Err("The public channel directory is busy; try again later");
    }
    if !response.status().is_success() {
        return Err("The public channel directory is unavailable");
    }
    let lifetime = crate::external_sources_http::cache_lifetime(response.headers(), TTL);
    if response
        .content_length()
        .is_some_and(|length| length > max_bytes as u64)
    {
        return Err("The public channel directory is too large");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "The public channel directory was interrupted")?
    {
        if bytes.len().saturating_add(chunk.len()) > max_bytes {
            return Err("The public channel directory is too large");
        }
        bytes.extend_from_slice(&chunk);
    }
    let json = serde_json::from_slice(&bytes)
        .map_err(|_| "The public channel directory returned invalid JSON")?;
    Ok((json, lifetime))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[tokio::test]
    async fn disabled_and_forged_requests_fail_without_network() {
        let mut input = json!({"operation":"publicLiveDirectoryBrowse","providerId":"iptv-org",
            "enabled":false,"freeTVEnabled":true});
        assert_eq!(
            dispatch(&input).await.unwrap_err(),
            "This public channel directory is turned off"
        );
        input["enabled"] = json!(true);
        input["streamUrl"] = json!("https://private.example.org/live.m3u8");
        assert!(
            dispatch(&input)
                .await
                .unwrap_err()
                .contains("caller stream URLs")
        );
    }
}
