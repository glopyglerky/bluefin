//! Bounded public Apple charts. Native caches retain dated observations only;
//! each new request revalidates with the provider through this shared boundary.
use super::super::{err, json, text, Result, Value};
use bluefin_catalog::{
    apple_music_charts::{parse_chart_with_limit, ChartItem, ChartKind},
    CountryCode,
};
use reqwest::header::{HeaderMap, CACHE_CONTROL};
use std::{sync::OnceLock, time::Duration};

const MAX_BYTES: usize = 256 * 1024;

struct Reply {
    items: Vec<ChartItem>,
    reusable_payload: Option<String>,
}

fn may_retain(headers: &HeaderMap) -> bool {
    for value in headers.get_all(CACHE_CONTROL) {
        let Ok(value) = value.to_str() else {
            return false;
        };
        for directive in value.split(',') {
            let name = directive.trim().split('=').next().unwrap_or("").trim();
            if name.eq_ignore_ascii_case("no-store") || name.eq_ignore_ascii_case("no-cache") {
                return false;
            }
        }
    }
    // A private, must-revalidate observation may be retained as dated history.
    // Neither memory nor disk history is accepted as a fresh network response.
    true
}

fn decode(
    payload: &str,
    kind: ChartKind,
    market: &CountryCode,
    limit: usize,
) -> Result<Vec<ChartItem>> {
    if payload.len() > MAX_BYTES {
        return Err(err("Apple Music chart is too large"));
    }
    let items = parse_chart_with_limit(payload.as_bytes(), kind, market, limit)
        .map_err(|_| err("Invalid Apple Music chart"))?;
    if items.is_empty() {
        return Err(err("Apple Music chart is empty"));
    }
    Ok(items)
}

async fn request(kind: ChartKind, market: &CountryCode, limit: usize) -> Result<Reply> {
    static CLIENT: OnceLock<Result<reqwest::Client>> = OnceLock::new();
    let client = CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .user_agent("Bluefin catalog (https://github.com/glopyglerky/bluefin)")
                .timeout(Duration::from_secs(5))
                .pool_max_idle_per_host(1)
                .build()
                .map_err(|_| err("Public catalog is unavailable"))
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let address = format!(
        "https://rss.marketingtools.apple.com/api/v2/{}/music/most-played/{}/{}.json",
        market.as_str().to_ascii_lowercase(),
        limit,
        kind.path()
    );
    let mut response = client
        .get(&address)
        .header(CACHE_CONTROL, "no-cache")
        .send()
        .await
        .map_err(|_| err("Public catalog is unavailable"))?;
    if response.status() != reqwest::StatusCode::OK || response.url().as_str() != address {
        return Err(err("Public catalog is unavailable"));
    }
    let reusable = may_retain(response.headers());
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| err("Public catalog response could not be read"))?
    {
        if chunk.len() > MAX_BYTES.saturating_sub(bytes.len()) {
            return Err(err("Apple Music chart is too large"));
        }
        bytes.extend_from_slice(&chunk);
    }
    let payload = String::from_utf8(bytes).map_err(|_| err("Invalid Apple Music chart"))?;
    let items = decode(&payload, kind, market, limit)?;
    Ok(Reply {
        items,
        reusable_payload: reusable.then_some(payload),
    })
}

pub(super) fn call(input: &Value) -> Result<Value> {
    let country =
        CountryCode::parse(text(input, "country")?).map_err(|_| err("Invalid chart country"))?;
    let kind: ChartKind = serde_json::from_value(input["kind"].clone())
        .map_err(|_| err("Invalid Apple Music chart"))?;
    let snapshot = match input.get("snapshot") {
        None => false,
        Some(Value::Bool(value)) => *value,
        _ => return Err(err("Invalid chart response format")),
    };
    let reply = if let Some(cached) = input.get("cachedResponse") {
        let payload = cached.as_str().ok_or_else(|| err("Invalid cached chart"))?;
        let limit = match input.get("responseLimit") {
            None => 25,
            Some(value) => value
                .as_u64()
                .filter(|value| [25, 50].contains(value))
                .ok_or_else(|| err("Invalid chart response limit"))?
                as usize,
        };
        Reply {
            items: decode(payload, kind, &country, limit)?,
            reusable_payload: None,
        }
    } else {
        super::super::mesh_connection::runtime()?.block_on(async {
            let primary = request(kind, &country, 25);
            let recovery = async {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                request(kind, &country, 50).await
            };
            tokio::pin!(primary, recovery);
            // Dropping the other future cancels its HTTP request; no detached
            // provider worker or native account credentials outlive this call.
            tokio::select! {
                result = &mut primary => match result {
                    Ok(reply) => Ok(reply),
                    Err(_) => recovery.await,
                },
                result = &mut recovery => match result {
                    Ok(reply) => Ok(reply),
                    Err(_) => primary.await,
                },
            }
        })?
    };
    if snapshot {
        Ok(json!({"items": reply.items, "reusablePayload": reply.reusable_payload}))
    } else {
        serde_json::to_value(reply.items).map_err(|_| err("Invalid Apple Music chart"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistence_never_overrides_provider_no_store_or_no_cache() {
        for value in [
            "no-store",
            "max-age=300, No-Store",
            "private, no-cache=\"field\"",
        ] {
            let mut headers = HeaderMap::new();
            headers.append(CACHE_CONTROL, value.parse().unwrap());
            assert!(!may_retain(&headers));
        }
        let mut headers = HeaderMap::new();
        headers.append(
            CACHE_CONTROL,
            "max-age=0, private, must-revalidate".parse().unwrap(),
        );
        assert!(may_retain(&headers));
        headers.append(CACHE_CONTROL, "no-store".parse().unwrap());
        assert!(!may_retain(&headers));
    }

    #[test]
    fn cached_payloads_use_the_same_exact_market_and_catalog_validator() {
        let payload = r#"{"feed":{"country":"gb","results":[
            {"id":"41","kind":"albums","name":"Fixture Album","artistName":"Fixture Artist",
             "url":"https://music.apple.com/gb/album/fixture/41"},
            {"id":"42","kind":"albums","name":"Wrong Record","artistName":"Fixture Artist",
             "url":"https://music.apple.com/gb/album/fixture/43"}
        ]}}"#;
        let mut input =
            json!({"country":"GB","kind":"albums","cachedResponse":payload,"snapshot":true});
        let value = call(&input).unwrap();
        assert_eq!(value["items"].as_array().unwrap().len(), 1);
        assert_eq!(value["items"][0]["id"], "41");
        assert!(value["reusablePayload"].is_null());
        input["country"] = json!("US");
        assert!(call(&input).is_err());
        input["country"] = json!("GB");
        input["cachedResponse"] = json!(" ".repeat(MAX_BYTES + 1));
        assert!(call(&input).is_err());
    }
}
