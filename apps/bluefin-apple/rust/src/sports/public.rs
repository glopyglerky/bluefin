//! Native anonymous transport for the portable sports normalization contract.
use crate::{err, Client, Duration, Read, Result, Url, Value};
use std::{
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};
const MAX_RESPONSE_BYTES: u64 = bluefin_catalog::sports::MAX_RESPONSE_BYTES;
const REQUEST_SECONDS: u64 = 6;
mod followed;

pub(super) fn read(input: &Value) -> Result<Value> {
    let (bytes, now) = provider_bytes(input)?;
    bluefin_catalog::sports::complete(input, &bytes, now)
}

pub(super) fn followed_read(input: &Value) -> Result<Value> {
    followed::read(input)
}

fn provider_bytes(input: &Value) -> Result<(Vec<u8>, u64)> {
    let prepared = bluefin_catalog::sports::prepare(input)?;
    let url = Url::parse(
        prepared["url"]
            .as_str()
            .ok_or_else(|| err("Invalid public sports request"))?,
    )
    .map_err(|_| err("Invalid public sports request"))?;
    static CLIENT: OnceLock<Result<Client>> = OnceLock::new();
    let client = CLIENT.get_or_init(client).as_ref().map_err(Clone::clone)?;
    let bytes = fetch_bytes(client, &url)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| err("Public sports response time is unavailable"))?
        .as_secs();
    Ok((bytes, now))
}
fn client() -> Result<Client> {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("Bluefin sports (https://github.com/glopyglerky/bluefin)")
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(REQUEST_SECONDS))
        .pool_max_idle_per_host(1)
        .build()
        .map_err(|_| err("Public sports feed is unavailable"))
}

fn fetch_bytes(client: &Client, url: &Url) -> Result<Vec<u8>> {
    let response = client
        .get(url.clone())
        .send()
        .map_err(|_| err("Public sports feed is unavailable"))?;
    read_response(response, url)
}

fn read_response(response: reqwest::blocking::Response, expected: &Url) -> Result<Vec<u8>> {
    if response.status() != reqwest::StatusCode::OK || response.url() != expected {
        return Err(err("Public sports feed is unavailable"));
    }
    if response
        .content_length()
        .is_some_and(|size| size > MAX_RESPONSE_BYTES)
    {
        return Err(err("Public sports response is too large"));
    }
    let mut bytes = Vec::new();
    response
        .take(MAX_RESPONSE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| err("Public sports response could not be read"))?;
    if bytes.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(err("Public sports response is too large"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests;
