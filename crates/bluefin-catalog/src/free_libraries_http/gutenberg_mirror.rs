//! Prefer a publisher mirror only after observing the selected book's published UTF-8 file.
//! The metadata planner remains authoritative for item identity, rights, action and country.
use crate::free_libraries::{Operation, Request};
use alloc::{format, string::String, string::ToString, vec::Vec};
use reqwest::{Client, StatusCode, Url, header};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::OnceLock,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

const HOST: &str = "mirrors.xmission.com";
const MAX_INDEX_BYTES: usize = 64 * 1024;
const LOOKUP_DEADLINE: Duration = Duration::from_secs(3);
const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const MAX_CACHE_ENTRIES: usize = 64;

#[derive(Clone, Debug)]
struct Selection {
    number: String,
    directory: Url,
}
struct Cached {
    file: Url,
    expires: Instant,
}
fn cache() -> &'static Mutex<BTreeMap<String, Cached>> {
    static CACHE: OnceLock<Mutex<BTreeMap<String, Cached>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// This only selects already admitted generic text plans. Fixed-edition plans keep their pins.
pub(super) fn applies(request: &Request) -> bool {
    request.operation == Operation::Plan
        && request.source_id.as_deref() == Some("gutenberg")
        && request.country.as_deref() == Some("US")
        && matches!(request.action.as_str(), "read" | "download")
        && request
            .item_id
            .as_deref()
            .is_some_and(|id| id.starts_with("ebook-"))
}
fn selection(request: &Request, response: &Value) -> Option<Selection> {
    if !applies(request) {
        return None;
    }
    let identity = request.item_id.as_deref()?;
    let number = identity.strip_prefix("ebook-")?;
    if number.is_empty()
        || number.len() > 10
        || number.starts_with('0')
        || !number.bytes().all(|b| b.is_ascii_digit())
        || response["sourceId"] != "gutenberg"
        || response["itemId"] != identity
        || response["item"]["sourceId"] != "gutenberg"
        || response["item"]["id"] != identity
        || response["item"]["kind"] != "book"
        || response["mimeType"] != "text/plain"
        || response["item"]["sourceUrl"] != format!("https://www.gutenberg.org/ebooks/{number}")
        || !response["item"]["permittedActions"]
            .as_array()?
            .iter()
            .any(|action| action == &request.action)
        || response["item"]["allowedCountries"].as_array()?.as_slice()
            != [Value::String("US".into())]
    {
        return None;
    }
    let original = Url::parse(response["streamUrl"].as_str()?).ok()?;
    if original.scheme() != "https"
        || original.host_str() != Some("gutenberg.pglaf.org")
        || !original.username().is_empty()
        || original.password().is_some()
        || original.port().is_some()
        || original.query().is_some()
        || original.fragment().is_some()
    {
        return None;
    }
    // The main collection's documented layout is separate from generated cache/epub files.
    let prefix = if number.len() == 1 {
        "0".into()
    } else {
        number[..number.len() - 1]
            .chars()
            .map(|digit| digit.to_string())
            .collect::<Vec<_>>()
            .join("/")
    };
    if original.path() != format!("/cache/epub/{number}/pg{number}.txt")
        && !original.path().starts_with(&format!("/{prefix}/{number}/"))
    {
        return None;
    }
    let directory = Url::parse(&format!("https://{HOST}/gutenberg/{prefix}/{number}/")).ok()?;
    Some(Selection {
        number: number.into(),
        directory,
    })
}
fn published_file(selected: &Selection, index: &str) -> Option<Url> {
    if index.len() > MAX_INDEX_BYTES {
        return None;
    }
    // Only the observed UTF-8 edition of this exact ID is eligible. Never follow arbitrary links.
    let filename = format!("{}-0.txt", selected.number);
    let attribute = format!("href=\"{filename}\"");
    let published = index.split("<a ").any(|anchor| {
        anchor.split_once('>').is_some_and(|(attributes, _)| {
            attributes
                .split_ascii_whitespace()
                .any(|value| value == attribute)
        })
    });
    published
        .then(|| selected.directory.join(&filename).ok())
        .flatten()
}
fn declared_text(status: StatusCode, headers: &header::HeaderMap) -> bool {
    status == StatusCode::OK
        && headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("text/plain"))
        && headers
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .is_some_and(|bytes| bytes > 0)
        && headers
            .get(header::CONTENT_ENCODING)
            .and_then(|v| v.to_str().ok())
            .is_none_or(|encoding| encoding.eq_ignore_ascii_case("identity"))
}
fn retry_delay(response: &reqwest::Response) -> Option<Duration> {
    matches!(
        response.status(),
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    )
    .then(|| crate::external_sources_http::retry_delay(response.headers()))
}
async fn lookup(selected: &Selection) -> Option<(Url, Duration)> {
    {
        let state = super::state().lock().await;
        if state
            .blocked
            .get(HOST)
            .is_some_and(|until| Instant::now() < *until)
        {
            return None;
        }
    }
    let addresses = crate::external_sources_http::resolve_public(&selected.directory)
        .await
        .ok()?;
    let client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("BluefinCatalog/0.1 (https://github.com/glopyglerky/bluefin)")
        .connect_timeout(Duration::from_secs(2))
        .timeout(LOOKUP_DEADLINE)
        .resolve_to_addrs(HOST, &addresses)
        .pool_max_idle_per_host(0)
        .build()
        .ok()?;
    let mut response = client
        .get(selected.directory.clone())
        .header(header::ACCEPT, "text/html")
        .send()
        .await
        .ok()?;
    if let Some(delay) = retry_delay(&response) {
        drop(response);
        super::state()
            .lock()
            .await
            .blocked
            .insert(HOST.into(), Instant::now() + delay);
        return None;
    }
    if response.status() != StatusCode::OK
        || response
            .content_length()
            .is_some_and(|length| length > MAX_INDEX_BYTES as u64)
        || !response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("text/html"))
    {
        return None;
    }
    let cache_for =
        crate::external_sources_http::cache_lifetime(response.headers(), CACHE_TTL).min(CACHE_TTL);
    let mut index = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if index.len().saturating_add(chunk.len()) > MAX_INDEX_BYTES {
            return None;
        }
        index.extend_from_slice(&chunk);
    }
    let file = published_file(selected, core::str::from_utf8(&index).ok()?)?;
    // Confirm that the listed exact file still exists and declares plain text; do not download it.
    let response = client
        .head(file.clone())
        .header(header::ACCEPT, "text/plain")
        .send()
        .await
        .ok()?;
    if let Some(delay) = retry_delay(&response) {
        drop(response);
        super::state()
            .lock()
            .await
            .blocked
            .insert(HOST.into(), Instant::now() + delay);
        return None;
    }
    if !declared_text(response.status(), response.headers()) {
        return None;
    }
    Some((
        file,
        cache_for.min(crate::external_sources_http::cache_lifetime(
            response.headers(),
            CACHE_TTL,
        )),
    ))
}

/// A missing, changed or busy mirror leaves the original admitted publisher plan intact.
pub(super) async fn prefer(request: &Request, mut response: Value) -> Value {
    let Some(selected) = selection(request, &response) else {
        return response;
    };
    {
        let cache = cache().lock().await;
        if let Some(cached) = cache
            .get(&selected.number)
            .filter(|value| Instant::now() < value.expires)
        {
            response["streamUrl"] = Value::String(cached.file.to_string());
            return response;
        }
    }
    let Some((file, lifetime)) = tokio::time::timeout(LOOKUP_DEADLINE, lookup(&selected))
        .await
        .ok()
        .flatten()
    else {
        return response;
    };
    response["streamUrl"] = Value::String(file.to_string());
    if !lifetime.is_zero() {
        let mut cache = cache().lock().await;
        cache.retain(|_, value| Instant::now() < value.expires);
        if cache.len() >= MAX_CACHE_ENTRIES
            && let Some(oldest) = cache
                .iter()
                .min_by_key(|(_, value)| value.expires)
                .map(|(id, _)| id.clone())
        {
            cache.remove(&oldest);
        }
        cache.insert(
            selected.number,
            Cached {
                file,
                expires: Instant::now() + lifetime.min(CACHE_TTL),
            },
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn admitted(id: &str) -> (Request, Value) {
        let request = Request::parse(
            &json!({"operation":"freeLibraryPlan","sourceId":"gutenberg",
            "country":"US","enabled":true,"freeLibrariesEnabled":true,"itemId":id,"action":"read"}),
        )
        .unwrap();
        let response = crate::free_libraries::local_response(&request)
            .unwrap()
            .unwrap();
        (request, response)
    }
    #[test]
    fn selected_books_use_observed_exact_utf8_files_in_the_documented_main_tree() {
        for (id, directory, filename) in [
            ("ebook-1342", "1/3/4/1342/", "1342-0.txt"),
            ("ebook-84", "8/84/", "84-0.txt"),
        ] {
            let (request, response) = admitted(id);
            let selected = selection(&request, &response).unwrap();
            assert_eq!(
                selected.directory.as_str(),
                format!("https://{HOST}/gutenberg/{directory}")
            );
            let index = format!("<a href=\"../\">../</a>\n<a href=\"{filename}\">{filename}</a>");
            assert_eq!(
                published_file(&selected, &index).unwrap().as_str(),
                format!("https://{HOST}/gutenberg/{directory}{filename}")
            );
            for wrong in [
                "../1342-0.txt",
                "https://example.org/84-0.txt",
                "184-0.txt",
                "84-8.txt",
                "LICENSE.txt",
            ] {
                assert!(
                    published_file(&selected, &format!("<a href=\"{wrong}\">text</a>")).is_none()
                );
            }
            assert!(published_file(&selected, "<h1>Not found</h1>").is_none());
        }
    }
    #[test]
    fn mirror_preference_cannot_change_book_identity_authority_action_or_country() {
        let (request, original) = admitted("ebook-84");
        for (field, value) in [
            ("itemId", json!("ebook-1342")),
            ("sourceId", json!("other")),
            ("streamUrl", json!("https://example.org/84.txt")),
            (
                "streamUrl",
                json!("https://gutenberg.pglaf.org/cache/epub/1342/pg1342.txt"),
            ),
            ("mimeType", json!("text/html")),
        ] {
            let mut response = original.clone();
            response[field] = value;
            assert!(selection(&request, &response).is_none());
        }
        let mut response = original.clone();
        response["item"]["id"] = json!("ebook-1342");
        assert!(selection(&request, &response).is_none());
        let mut response = original.clone();
        response["item"]["permittedActions"] = json!(["openSource"]);
        assert!(selection(&request, &response).is_none());
        let mut response = original.clone();
        response["item"]["allowedCountries"] = json!([]);
        assert!(selection(&request, &response).is_none());
        let mut other = request.clone();
        other.country = None;
        assert!(selection(&other, &original).is_none());
        other = request.clone();
        other.action = "play".into();
        assert!(selection(&other, &original).is_none());
        for id in [
            "ebook-0",
            "ebook-084",
            "ebook-84/../../1342",
            "ebook-84?token=x",
        ] {
            other = request.clone();
            other.item_id = Some(id.into());
            assert!(selection(&other, &original).is_none());
        }
    }
    #[test]
    fn a_listed_file_still_requires_a_successful_plain_text_file_response() {
        let mut headers = header::HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static("text/plain; charset=utf-8"),
        );
        headers.insert(
            header::CONTENT_LENGTH,
            header::HeaderValue::from_static("421633"),
        );
        assert!(declared_text(StatusCode::OK, &headers));
        for status in [
            StatusCode::NOT_FOUND,
            StatusCode::FOUND,
            StatusCode::SERVICE_UNAVAILABLE,
        ] {
            assert!(!declared_text(status, &headers));
        }
        headers.insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static("text/html"),
        );
        assert!(!declared_text(StatusCode::OK, &headers));
        headers.insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static("text/plain"),
        );
        headers.remove(header::CONTENT_LENGTH);
        assert!(!declared_text(StatusCode::OK, &headers));
    }
}
