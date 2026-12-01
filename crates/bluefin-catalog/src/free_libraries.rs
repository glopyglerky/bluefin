//! Reviewed, account-free media sources and portable provider normalization.
//!
//! A released source plus an exact provider identity authorizes a plan. Caller URLs,
//! account credentials and unconfirmed public-domain territories never do.
use alloc::{
    collections::BTreeSet,
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

mod archive;
mod blender;
mod catalog_media;
mod commons;
mod dvids;
mod gutenberg;
mod incompetech;
mod loc;
mod named_sources;
mod providers;
mod radio;
pub(crate) mod remote;
mod seeds;
mod starter_media;
#[cfg(test)]
mod tests;
pub use providers::{ccmixter_records, librivox_records};
pub use remote::{provider_url, remote_response};

pub type Result<T> = core::result::Result<T, &'static str>;
pub const PAGE_SIZE: usize = 20;
pub const CHAPTER_PAGE_SIZE: usize = 50;
pub const MAX_SECTIONS: usize = 1_000;
pub const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
pub const REVIEWED_AT: &str = "2026-11-29";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Eligibility {
    pub kind: String,
    pub allowed_countries: Vec<String>,
    pub eligible: bool,
    pub reason: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub id: String,
    pub title: String,
    pub description: String,
    pub media_types: Vec<String>,
    pub default_enabled: bool,
    pub requires_account: bool,
    pub eligibility: Eligibility,
    pub permitted_actions: Vec<String>,
    pub supports_search: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct License {
    pub name: String,
    pub url: String,
    pub label: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artwork {
    pub url: String,
    pub creator: String,
    pub license_name: String,
    pub license_url: String,
    pub attribution: String,
    pub source_url: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub source_id: String,
    pub id: String,
    pub title: String,
    pub kind: String,
    pub creator: String,
    pub description: String,
    pub duration_seconds: Option<f64>,
    pub artwork: Option<Artwork>,
    pub source_url: String,
    pub license: License,
    pub attribution: String,
    pub allowed_countries: Vec<String>,
    pub permitted_actions: Vec<String>,
    pub has_children: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub item: Item,
    pub stream_url: Option<String>,
    pub mime_type: Option<String>,
    /// Only provider-normalized chapter rows carry this identity.
    pub parent_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowsePage {
    pub schema: u32,
    pub source_id: String,
    pub items: Vec<Item>,
    pub next_cursor: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub schema: u32,
    pub source_id: String,
    pub item_id: String,
    pub stream_url: String,
    pub mime_type: Option<String>,
    pub item: Item,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Sources,
    Browse,
    Plan,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub operation: Operation,
    pub source_id: Option<String>,
    pub country: Option<String>,
    pub cursor: Option<String>,
    pub query: Option<String>,
    pub parent_item_id: Option<String>,
    pub item_id: Option<String>,
    pub action: String,
}
impl Request {
    /// Validate the complete boundary before any public request is constructed.
    pub fn parse(input: &Value) -> Result<Self> {
        let fields = input.as_object().ok_or("Invalid free library request")?;
        if fields.keys().any(|key| {
            !matches!(
                key.as_str(),
                "operation"
                    | "sourceId"
                    | "country"
                    | "enabled"
                    | "freeLibrariesEnabled"
                    | "cursor"
                    | "query"
                    | "parentItemId"
                    | "itemId"
                    | "action"
                    | "relayAllowlist"
                    | "clientPlatform"
            )
        }) {
            return Err("Free libraries do not accept account credentials or caller URLs");
        }
        let operation = match input["operation"].as_str() {
            Some("freeLibrarySources") => Operation::Sources,
            Some("freeLibraryBrowse") => Operation::Browse,
            Some("freeLibraryPlan") => Operation::Plan,
            _ => return Err("Invalid free library operation"),
        };
        let country = match input.get("country") {
            None | Some(Value::Null) => None,
            Some(Value::String(value)) if value == "unselected" => None,
            Some(Value::String(value)) => Some(
                crate::CountryCode::parse(value)
                    .map_err(|_| "Choose a valid content country")?
                    .as_str()
                    .to_string(),
            ),
            _ => return Err("Choose a valid content country"),
        };
        let source_id = optional_string(input, "sourceId", 40)?;
        if operation == Operation::Sources {
            if [
                "sourceId",
                "cursor",
                "query",
                "parentItemId",
                "itemId",
                "action",
            ]
            .iter()
            .any(|field| input.get(*field).is_some_and(|value| !value.is_null()))
            {
                return Err("Source discovery does not select media");
            }
            return Ok(Self {
                operation,
                source_id: None,
                country,
                cursor: None,
                query: None,
                parent_item_id: None,
                item_id: None,
                action: "play".into(),
            });
        }
        if input["enabled"].as_bool() != Some(true)
            || input["freeLibrariesEnabled"].as_bool() != Some(true)
        {
            return Err("This free library is turned off");
        }
        let source = source_id.as_deref().ok_or("Choose a free library")?;
        let listed = source_definition(source, country.as_deref())
            .ok_or("This free library is unavailable")?;
        if !listed.eligibility.eligible {
            return Err(
                "This collection requires an explicitly selected United States content country",
            );
        }
        let query = optional_string(input, "query", 120)?
            .filter(|value| !value.trim().is_empty())
            .map(|value| value.trim().to_string());
        let cursor = optional_string(input, "cursor", 40)?;
        let parent_item_id = optional_string(input, "parentItemId", 128)?;
        let item_id = optional_string(input, "itemId", 256)?;
        let action = optional_string(input, "action", 20)?.unwrap_or_else(|| "play".into());
        if !matches!(action.as_str(), "play" | "download" | "read") {
            return Err("This media action is unavailable");
        }
        if let Some(parent) = &parent_item_id {
            let valid = (source == "librivox" && book_number(parent).is_some())
                || (source == "internet-archive"
                    && archive::identity(parent).is_some_and(|(_, file)| file.is_none()));
            if !valid || query.is_some() {
                return Err("Choose an exact work for its media files");
            }
        }
        if let Some(cursor) = &cursor {
            let prefix = if parent_item_id.is_some() {
                "chapters:"
            } else {
                "remote:"
            };
            let step = if parent_item_id.is_some() {
                CHAPTER_PAGE_SIZE
            } else {
                provider_page_size(source)
            };
            let offset = parse_cursor(cursor, prefix)?;
            if offset % step != 0 || !has_remote_catalog(source) {
                return Err("Invalid free library page");
            }
        }
        match operation {
            Operation::Browse if item_id.is_some() || input.get("action").is_some() => {
                return Err("Browsing does not select a playback action");
            }
            Operation::Plan => {
                if query.is_some() || cursor.is_some() || parent_item_id.is_some() {
                    return Err("Playback requires one exact item");
                }
                if !valid_item_id(
                    source,
                    item_id.as_deref().ok_or("Choose a free library item")?,
                ) {
                    return Err("Invalid free library item identity");
                }
            }
            _ => {}
        }
        Ok(Self {
            operation,
            source_id,
            country,
            cursor,
            query,
            parent_item_id,
            item_id,
            action,
        })
    }
    pub fn source(&self) -> Result<&str> {
        self.source_id.as_deref().ok_or("Choose a free library")
    }
    pub fn offset(&self) -> Result<usize> {
        match &self.cursor {
            None => Ok(0),
            Some(value) => parse_cursor(
                value,
                if self.parent_item_id.is_some() {
                    "chapters:"
                } else {
                    "remote:"
                },
            ),
        }
    }
}

fn optional_string(input: &Value, field: &str, bound: usize) -> Result<Option<String>> {
    match input.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value))
            if value.len() <= bound && !value.chars().any(char::is_control) =>
        {
            Ok(Some(value.clone()))
        }
        _ => Err("Invalid free library selection"),
    }
}
fn parse_cursor(value: &str, prefix: &str) -> Result<usize> {
    let digits = value
        .strip_prefix(prefix)
        .ok_or("Invalid free library page")?;
    if digits.is_empty()
        || digits.len() > 6
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
    {
        return Err("Invalid free library page");
    }
    let offset = digits
        .parse::<usize>()
        .map_err(|_| "Invalid free library page")?;
    if offset > 100_000 {
        return Err("This catalog page is outside the supported range");
    }
    Ok(offset)
}
pub fn sources(country: Option<&str>) -> Vec<Source> {
    [
        "blender",
        "incompetech",
        "dvids",
        "ccmixter",
        "librivox",
        "loc",
        "commons",
        "internet-archive",
        "gutenberg",
        "radio-browser",
    ]
    .into_iter()
    .filter_map(|id| source_definition(id, country))
    .collect()
}
fn source_definition(id: &str, country: Option<&str>) -> Option<Source> {
    let (title, description, kinds, us_only) = match id {
        "blender" => (
            "Blender open movies",
            "Browse and search the official Blender Open Movies channel. Native playback resolves the published video; original credits and each publisher license are retained.",
            vec!["movie"],
            false,
        ),
        "incompetech" => (
            "Incompetech",
            "Kevin MacLeod's complete published music catalog, searchable and playable with Creative Commons Attribution composer credits.",
            vec!["audio"],
            false,
        ),
        "dvids" => (
            "DVIDS public-service media",
            "Reviewed documentary episodes and music videos identified as public domain in the United States. Creator credits and the publisher's non-endorsement notice accompany each item.",
            vec!["episode", "musicVideo"],
            true,
        ),
        "ccmixter" => (
            "ccMixter",
            "Artist-published music with a verified Creative Commons Attribution license. Listen and download on the original ccMixter page; its media host currently blocks direct app playback.",
            vec!["audio"],
            false,
        ),
        "librivox" => (
            "LibriVox",
            "Volunteer-read public-domain audiobooks with every supplied chapter. LibriVox clears its recordings and covers for the United States.",
            vec!["audiobook"],
            true,
        ),
        "loc" => (
            "Library of Congress films",
            "Browse and search the Library of Congress film and video catalog. Reviewed public-domain works play in Bluefin; other items open their original rights and access pages. United States eligibility is required.",
            vec!["movie"],
            true,
        ),
        "commons" => (
            "Wikimedia Commons",
            "Browse and search Wikimedia Commons video, audio, images and documents. Each item retains its creator, rights statement and available actions.",
            vec!["movie", "audio", "book", "image"],
            false,
        ),
        "internet-archive" => (
            "Internet Archive collections",
            "Browse and search openly licensed Archive works. Open each work to see all playable or readable files; borrowing, restricted items and unknown rights do not gain media permission.",
            vec!["movie", "audio", "audiobook", "book"],
            false,
        ),
        "gutenberg" => (
            "Project Gutenberg",
            "Read public-domain books in Bluefin. Browse and search Project Gutenberg through Gutendex; complete texts retain their license and credits. Select United States for availability.",
            vec!["book"],
            true,
        ),
        "radio-browser" => (
            "Radio Browser",
            "Browse and search live radio stations. Streams come from their broadcasters and retain advertising and access conditions; directory metadata does not grant audio reuse or downloads.",
            vec!["audio"],
            false,
        ),
        _ => return None,
    };
    let eligible = !us_only || country == Some("US");
    Some(Source {
        id: id.into(), title: title.into(), description: description.into(),
        media_types: kinds.into_iter().map(String::from).collect(),
        default_enabled: true, requires_account: false,
        eligibility: Eligibility {
            kind: if us_only { "countries" } else { "worldwide" }.into(),
            allowed_countries: if us_only { vec!["US".into()] } else { vec![] },
            eligible,
            reason: (!eligible).then(|| "Choose United States as your content country to use this public-domain collection.".into()),
        },
        permitted_actions: if id == "gutenberg" { vec!["read".into(), "download".into(), "openSource".into()] } else if id == "ccmixter" { vec!["openSource".into()] } else { actions(!matches!(id, "dvids" | "radio-browser")) },
        supports_search: true,
    })
}
pub(crate) fn has_remote_catalog(source: &str) -> bool {
    matches!(
        source,
        "ccmixter"
            | "librivox"
            | "gutenberg"
            | "blender"
            | "incompetech"
            | "loc"
            | "commons"
            | "internet-archive"
            | "radio-browser"
            | "dvids"
    )
}
pub(crate) fn provider_page_size(source: &str) -> usize {
    if source == "gutenberg" {
        gutenberg::PAGE_SIZE
    } else if source == "commons" {
        commons::PAGE_SIZE
    } else {
        PAGE_SIZE
    }
}
pub fn reviewed_records(source: &str) -> Result<Vec<Record>> {
    seeds::records(source)
}

/// A source switch is checked by Request::parse before this function is reached.
/// Hosts must discard a result if their persisted switch generation changes.
pub fn local_page(request: &Request, records: &[Record]) -> Result<BrowsePage> {
    let source = request.source()?;
    let query = request.query.as_ref().map(|q| q.to_lowercase());
    let mut displayed_books = BTreeSet::new();
    let all: Vec<_> = records
        .iter()
        .filter(|record| {
            record.item.source_id == source
                && catalog_media::eligible(record, request)
                && record.parent_id == request.parent_item_id
                && query.as_ref().is_none_or(|q| {
                    format!(
                        "{} {} {}",
                        record.item.title, record.item.creator, record.item.description
                    )
                    .to_lowercase()
                    .contains(q)
                })
        })
        // The fixed complete-text editions and the full-catalog aliases share a
        // canonical publisher work. Keep one tile while retaining both plan IDs.
        .filter(|record| {
            source != "gutenberg" || displayed_books.insert(record.item.source_url.clone())
        })
        .collect();
    let offset = if request.parent_item_id.is_some() {
        request.offset()?
    } else {
        0
    };
    let limit = if request.parent_item_id.is_some() {
        CHAPTER_PAGE_SIZE
    } else {
        provider_page_size(source)
    };
    let items = all
        .iter()
        .skip(offset)
        .take(limit)
        .map(|record| record.item.clone())
        .collect();
    let next_cursor = if offset + limit < all.len() {
        Some(format!("chapters:{}", offset + limit))
    } else if request.parent_item_id.is_none()
        && request.query.is_none()
        && has_remote_catalog(source)
    {
        Some("remote:0".into())
    } else {
        None
    };
    Ok(BrowsePage {
        schema: 1,
        source_id: source.into(),
        items,
        next_cursor,
    })
}
pub fn remote_page(request: &Request, records: &[Record], raw_count: usize) -> Result<BrowsePage> {
    let limit = provider_page_size(request.source()?);
    if raw_count > limit {
        return Err("The provider returned an oversized catalog page");
    }
    let source = request.source()?;
    let reviewed_ids: BTreeSet<String> = if request.query.is_none() {
        reviewed_records(source)?
            .into_iter()
            .filter(|row| row.parent_id.is_none())
            .map(|row| row.item.id)
            .collect()
    } else {
        BTreeSet::new()
    };
    let items = records
        .iter()
        .filter(|row| {
            row.parent_id.is_none()
                && !reviewed_ids.contains(&row.item.id)
                && catalog_media::eligible(row, request)
        })
        .map(|row| {
            if source == "gutenberg" {
                named_sources::gutenberg_display_item(&row.item)
            } else {
                row.item.clone()
            }
        })
        .collect();
    let offset = request.offset()?;
    let next_cursor = (raw_count == limit && offset + limit <= 100_000)
        .then(|| format!("remote:{}", offset + limit));
    Ok(BrowsePage {
        schema: 1,
        source_id: source.into(),
        items,
        next_cursor,
    })
}
pub fn playback_plan(request: &Request, record: &Record) -> Result<Plan> {
    if request.operation != Operation::Plan
        || request.source()? != record.item.source_id
        || request.item_id.as_deref() != Some(record.item.id.as_str())
    {
        return Err("The selected free library item changed");
    }
    if !record.item.allowed_countries.is_empty()
        && !request
            .country
            .as_ref()
            .is_some_and(|country| record.item.allowed_countries.contains(country))
    {
        return Err("This item is not available in the selected content country");
    }
    if record.item.has_children {
        return Err("Choose an audiobook chapter to play");
    }
    if !record.item.permitted_actions.contains(&request.action) {
        return Err("The source does not permit this action");
    }
    let stream_url = record
        .stream_url
        .clone()
        .ok_or("This item has no playable media")?;
    Ok(Plan {
        schema: 1,
        source_id: record.item.source_id.clone(),
        item_id: record.item.id.clone(),
        stream_url,
        mime_type: record.mime_type.clone(),
        item: record.item.clone(),
    })
}
pub fn valid_item_id(source: &str, id: &str) -> bool {
    match source {
        "blender" => {
            matches!(id, "sample-bunny" | "sintel")
                || id.strip_prefix("video-").is_some_and(blender::uuid)
        }
        "incompetech" => {
            id == "sample-carefree" || id.strip_prefix("isrc-").is_some_and(incompetech::identity)
        }
        "commons" => {
            id == "commons-spring" || id.strip_prefix("commons-").and_then(number).is_some()
        }
        "gutenberg" => {
            matches!(id, "book-11" | "book-1342")
                || id.strip_prefix("ebook-").and_then(number).is_some()
        }
        "internet-archive" => archive::identity(id).is_some(),
        "radio-browser" => id.strip_prefix("station-").is_some_and(blender::uuid),
        "dvids" => {
            matches!(id, "sample-citizen-soldiers" | "sample-m-pact")
                || id.strip_prefix("dvids-").and_then(number).is_some()
        }
        "loc" => {
            matches!(id, "film-2023602025" | "film-00694220")
                || id.strip_prefix("loc-").is_some_and(loc::slug)
        }
        "ccmixter" => id.strip_prefix("track-").and_then(number).is_some(),
        "librivox" => book_number(id).is_some() || chapter_identity(id).is_some(),
        _ => false,
    }
}
pub fn book_number(id: &str) -> Option<u64> {
    number(id.strip_prefix("book-")?)
}
pub fn chapter_identity(id: &str) -> Option<(u64, u64)> {
    let (book, section) = id.strip_prefix("book-")?.split_once("-section-")?;
    Some((number(book)?, number(section)?))
}
pub fn number(value: &str) -> Option<u64> {
    if value.is_empty()
        || value.len() > 12
        || !value.bytes().all(|b| b.is_ascii_digit())
        || value.starts_with('0')
    {
        return None;
    }
    value.parse::<u64>().ok().filter(|id| *id > 0)
}
pub(crate) fn scalar_id(value: &Value) -> Option<String> {
    if let Some(id) = value.as_str() {
        number(id).map(|_| id.into())
    } else {
        value
            .as_u64()
            .filter(|id| *id > 0 && *id < 1_000_000_000_000)
            .map(|id| id.to_string())
    }
}
pub(crate) fn clean(value: &str, limit: usize) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control() || *ch == '\n' || *ch == '\t')
        .take(limit)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
pub(crate) fn required_text(value: &Value, limit: usize) -> Option<String> {
    value
        .as_str()
        .map(|v| clean(v, limit))
        .filter(|v| !v.is_empty())
}
pub(crate) fn actions(download: bool) -> Vec<String> {
    let mut result = vec!["play".into(), "openSource".into()];
    if download {
        result.push("download".into());
    }
    result
}
pub(crate) fn https_url(value: &str, hosts: &[&str], prefix: &str) -> Option<String> {
    if value.len() > 2_048
        || value.chars().any(|c| c.is_control() || c.is_whitespace())
        || value.contains('\\')
        || value.contains('%')
        || value.contains("/../")
        || value.contains("/./")
    {
        return None;
    }
    let parsed = Url::parse(value).ok()?;
    if parsed.scheme() != "https"
        || !hosts.contains(&parsed.host_str()?)
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !parsed.path().starts_with(prefix)
    {
        return None;
    }
    Some(parsed.to_string())
}

/// Resolve bundled, reviewed records without network access. None means an
/// on-demand provider read is needed; never turn an upstream failure into success.
pub fn local_response(request: &Request) -> Result<Option<Value>> {
    if request.operation == Operation::Sources {
        return serde_json::to_value(
            serde_json::json!({"schema":1,"sources":sources(request.country.as_deref())}),
        )
        .map(Some)
        .map_err(|_| "Free library sources could not be encoded");
    }
    let source = request.source()?;
    let records = reviewed_records(source)?;
    let response = match request.operation {
        Operation::Browse if request.parent_item_id.is_some() => {
            let parent = request.parent_item_id.as_deref().unwrap_or("");
            if !records
                .iter()
                .any(|row| row.item.id == parent && row.item.has_children)
            {
                return Ok(None);
            }
            serde_json::to_value(local_page(request, &records)?)
        }
        Operation::Browse
            if !has_remote_catalog(source)
                || (request.cursor.is_none() && request.query.is_none() && !records.is_empty()) =>
        {
            serde_json::to_value(local_page(request, &records)?)
        }
        Operation::Plan => {
            if source == "ccmixter" {
                return Err("Listen or download on the original ccMixter page");
            }
            let Some(record) = records
                .iter()
                .find(|row| Some(row.item.id.as_str()) == request.item_id.as_deref())
            else {
                return Ok(None);
            };
            if record.stream_url.is_none()
                && !record.item.has_children
                && record.item.permitted_actions.contains(&request.action)
            {
                return Ok(None);
            }
            serde_json::to_value(playback_plan(request, record)?)
        }
        _ => return Ok(None),
    };
    response
        .map(Some)
        .map_err(|_| "Free library media could not be encoded")
}
