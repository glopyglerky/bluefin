//! Bounded, anonymous reads from the broadcaster's public grid and the XMLTV
//! publisher listed by IPTV.org. No provider URLs or credentials come from clients.
use crate::{
    external_sources_http,
    free_libraries::Result,
    public_live_directory as directory, public_live_directory_http,
    public_live_guide::{self as guide, Programme, Schedule},
};
use alloc::{borrow::ToOwned, format, string::ToString, vec::Vec};
use chrono::{Duration as ChronoDuration, Utc};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

const GRID: &str =
    "https://8hwk2cyeyb.execute-api.eu-west-1.amazonaws.com/parrotfish-prod/ebs/grid";
const XMLTV: &str = "https://epg.kanya.io/us/guide.xml.gz";

enum Feed {
    Ebs,
    EbsPlus,
    Directory,
}
#[derive(Default)]
struct Cache {
    listing: Option<Arc<Schedule>>,
    fresh: Option<Instant>,
    retry: Option<Instant>,
}
static EBS: OnceLock<Mutex<Cache>> = OnceLock::new();
static PLUS: OnceLock<Mutex<Cache>> = OnceLock::new();
static US: OnceLock<Mutex<Cache>> = OnceLock::new();

async fn bytes(url: url::Url, max: usize, ttl: Duration) -> Result<(Vec<u8>, Duration)> {
    let host = url.host_str().ok_or("Invalid guide source")?;
    let addresses = external_sources_http::resolve_public(&url).await?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("BluefinCatalog/0.1 (https://github.com/glopyglerky/bluefin)")
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(16))
        .resolve_to_addrs(host, &addresses)
        .build()
        .map_err(|_| "Public guide transport is unavailable")?;
    let mut r = client
        .get(url)
        .send()
        .await
        .map_err(|_| "Public guide publisher is unavailable")?;
    if !r.status().is_success() {
        return Err("Public guide publisher is unavailable");
    }
    if r.content_length().is_some_and(|n| n > max as u64) {
        return Err("Public guide download is too large");
    }
    let lifetime = external_sources_http::cache_lifetime(r.headers(), ttl);
    let mut out = Vec::new();
    while let Some(chunk) = r
        .chunk()
        .await
        .map_err(|_| "Public guide download was interrupted")?
    {
        if out.len().saturating_add(chunk.len()) > max {
            return Err("Public guide download is too large");
        }
        out.extend_from_slice(&chunk);
    }
    Ok((out, lifetime))
}

impl Feed {
    async fn load(&self) -> Result<(Schedule, Duration)> {
        let now = Utc::now();
        if matches!(self, Self::Directory) {
            let url = url::Url::parse(XMLTV).map_err(|_| "Invalid XMLTV source")?;
            let (data, ttl) = bytes(url, 16 * 1024 * 1024, Duration::from_secs(3600)).await?;
            let rows = tokio::task::spawn_blocking(move || guide::xmltv(&data, now))
                .await
                .map_err(|_| "Public guide could not be read")??;
            return Ok((rows, ttl));
        }
        let (channel, name) = if matches!(self, Self::Ebs) {
            ("EBS", "EBS")
        } else {
            ("EBSPLUS", "EBS+")
        };
        let mut url = url::Url::parse(GRID).map_err(|_| "Invalid broadcaster guide")?;
        let from = (now - ChronoDuration::hours(12))
            .format("%Y%m%d")
            .to_string();
        let to = (now + ChronoDuration::hours(24))
            .format("%Y%m%d")
            .to_string();
        url.query_pairs_mut()
            .append_pair("channelName", channel)
            .append_pair("dateFrom", &from)
            .append_pair("dateTo", &to);
        let (data, ttl) = bytes(url, 8 * 1024 * 1024, Duration::from_secs(300)).await?;
        let rows: Value =
            serde_json::from_slice(&data).map_err(|_| "Invalid broadcaster response")?;
        Ok((
            BTreeMap::from([(name.to_owned(), guide::broadcaster(&rows, name, now)?)]),
            ttl,
        ))
    }
    async fn get(self, needed: bool) -> Result<Option<Arc<Schedule>>> {
        if !needed {
            return Ok(None);
        }
        let cell = match self {
            Self::Ebs => &EBS,
            Self::EbsPlus => &PLUS,
            Self::Directory => &US,
        };
        let mut cache = cell
            .get_or_init(|| Mutex::new(Cache::default()))
            .lock()
            .await;
        if cache.fresh.is_some_and(|t| t > Instant::now()) {
            return Ok(cache.listing.clone());
        }
        if cache.retry.is_some_and(|t| t > Instant::now()) {
            return Err("Public guide is temporarily unavailable");
        }
        match self.load().await {
            Ok((listing, ttl)) => {
                let listing = Arc::new(listing);
                cache.listing = (!ttl.is_zero()).then(|| Arc::clone(&listing));
                cache.fresh = Some(Instant::now() + ttl);
                cache.retry = None;
                Ok(Some(listing))
            }
            Err(e) => {
                cache.retry = Some(Instant::now() + Duration::from_secs(45));
                Err(e)
            }
        }
    }
}

fn lookup<'a>(rows: &'a Schedule, key: &str) -> Option<&'a [Programme]> {
    if let Some(found) = rows.get(key) {
        return Some(found);
    }
    // A feedless directory record can use the only published regional feed.
    // Multiple variants have different schedules and must stay distinct.
    if key.contains('@') {
        return None;
    }
    let prefix = format!("{key}@");
    let mut variants = rows
        .range(prefix.clone()..)
        .take_while(|(k, _)| k.starts_with(&prefix));
    let (_, one) = variants.next()?;
    variants.next().is_none().then_some(one.as_slice())
}

/// One guide request for the visible channel page. Outages in one provider
/// leave the other provider usable; empty intervals never turn into programmes.
pub async fn dispatch(input: &Value) -> Result<Value> {
    let ids = guide::validate(input)?;
    let catalog = if ids.iter().any(|id| directory::valid_id(id)) {
        tokio::time::timeout(
            Duration::from_secs(24),
            public_live_directory_http::acquire(),
        )
        .await
        .ok()
        .and_then(|v| v.ok())
    } else {
        None
    };
    let mut keys = Vec::new();
    let mut unavailable = Vec::new();
    for id in ids {
        let key = match id.as_str() {
            "public-live-ebs" => "EBS".to_owned(),
            "public-live-ebsplus" => "EBS+".to_owned(),
            _ => {
                let Some(catalog) = catalog.as_ref() else {
                    unavailable.push(id);
                    continue;
                };
                let Some(k) = catalog.guide_key(&id) else {
                    continue;
                };
                match k.split('@').next() {
                    Some("EbS.be") => "EBS".into(),
                    Some("EbSPlus.be") => "EBS+".into(),
                    _ => k.to_owned(),
                }
            }
        };
        keys.push((id, key));
    }
    let (one, two, other) = tokio::join!(
        Feed::Ebs.get(keys.iter().any(|(_, k)| k == "EBS")),
        Feed::EbsPlus.get(keys.iter().any(|(_, k)| k == "EBS+")),
        Feed::Directory.get(keys.iter().any(|(_, k)| k != "EBS" && k != "EBS+"))
    );
    let mut programs = Vec::new();
    let cutoff = (Utc::now() - ChronoDuration::minutes(30))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    for (id, key) in keys {
        let result = match key.as_str() {
            "EBS" => &one,
            "EBS+" => &two,
            _ => &other,
        };
        match result {
            Ok(Some(rows)) => {
                if let Some(found) = lookup(rows, &key) {
                    for p in found
                        .iter()
                        .filter(|p| p.end.as_str() > cutoff.as_str())
                        .take(32)
                    {
                        programs.push(json!({"channelId":id,"title":p.title,"start":p.start,"end":p.end,"description":p.description}));
                    }
                }
            }
            Err(_) => unavailable.push(id),
            _ => (),
        }
    }
    Ok(json!({"programs":programs,"unavailableChannelIds":unavailable}))
}
