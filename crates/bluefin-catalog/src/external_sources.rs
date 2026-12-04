//! Explicitly added public feeds. No private account or media URL is accepted by a plan.
//! Source descriptors remain device preferences; this module does not persist or contact them.
use crate::free_libraries::{
    Artwork, Eligibility, Item, License, MAX_BODY_BYTES, PAGE_SIZE, Record, Result, Source,
};
use alloc::{
    collections::BTreeSet,
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use base64_022::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2_010::{Digest, Sha256};
use url::Url;

#[cfg(feature = "feeds")]
mod feeds;
mod playlists;
mod providers;
pub(crate) const MAX_PLAYLIST_BYTES: usize = 8 * 1024 * 1024;
fn body_limit(kind: &str) -> usize {
    if kind == "m3u" {
        MAX_PLAYLIST_BYTES
    } else {
        MAX_BODY_BYTES
    }
}
#[cfg(test)]
mod tests;

/// The only user-controlled source declaration. It cannot carry account credentials.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Descriptor {
    pub kind: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    u: String,
    o: usize,
}
pub(crate) struct Request {
    pub operation: String,
    pub descriptor: Descriptor,
    pub source: Source,
    pub page_url: Url,
    pub offset: usize,
    pub query: String,
    pub item_id: Option<String>,
    pub action: String,
    pub country: Option<String>,
}
pub(crate) struct Document {
    pub records: Vec<Record>,
    pub next_url: Option<String>,
    pub raw_count: usize,
    pub total: Option<usize>,
}
pub(crate) fn digest(prefix: &str, raw: &str, bytes: usize) -> String {
    let hash = Sha256::digest(raw.as_bytes());
    format!(
        "{prefix}{}",
        hash[..bytes]
            .iter()
            .map(|v| format!("{v:02x}"))
            .collect::<String>()
    )
}
/// Public HTTPS only. Native transport additionally pins an entirely public DNS answer set.
pub fn public_url(raw: &str) -> Result<Url> {
    if raw.len() > 3072 || raw.contains('\\') || raw.chars().any(char::is_control) {
        return Err("Use a complete public HTTPS URL");
    }
    let url = Url::parse(raw).map_err(|_| "Use a complete public HTTPS URL")?;
    let host = url.host_str().ok_or("The source needs a hostname")?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.port().is_some_and(|p| p != 443)
        || !host.contains('.')
        || host.ends_with('.')
        || host.starts_with('[')
        || host.parse::<core::net::IpAddr>().is_ok()
        || [
            "localhost",
            ".localhost",
            ".local",
            ".internal",
            ".lan",
            ".home",
            ".test",
            ".invalid",
        ]
        .iter()
        .any(|suffix| host == *suffix || host.ends_with(suffix))
    {
        return Err("Use a public HTTPS source without credentials");
    }
    Ok(url)
}
pub(crate) fn resolved(base: &Url, raw: &str) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let url = base.join(raw).ok()?;
    public_url(url.as_str()).ok().map(|v| v.to_string())
}
pub(crate) fn clean(raw: &str, limit: usize) -> String {
    let mut in_tag = false;
    raw.chars()
        .filter(|c| {
            if *c == '<' {
                in_tag = true;
                false
            } else if *c == '>' {
                in_tag = false;
                false
            } else {
                !in_tag && (!c.is_control() || *c == '\n')
            }
        })
        .take(limit)
        .collect::<String>()
        .trim()
        .to_string()
}
fn optional(input: &Value, key: &str, limit: usize) -> Result<Option<String>> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.len() <= limit && !s.chars().any(char::is_control) => {
            Ok(Some(s.trim().to_string()))
        }
        _ => Err("Invalid public source request"),
    }
}
fn descriptor(input: &Value) -> Result<Descriptor> {
    let mut d: Descriptor = serde_json::from_value(input["source"].clone())
        .map_err(|_| "Add a source type and public URL")?;
    if !matches!(
        d.kind.as_str(),
        "rss" | "opds" | "peertube" | "catalog" | "website" | "youtube" | "m3u"
    ) {
        return Err("Choose RSS, OPDS, PeerTube, M3U, a public catalog, a website or YouTube");
    }
    let mut url = public_url(&d.url)?;
    if url.query_pairs().any(|(key, _)| {
        matches!(
            key.to_ascii_lowercase().as_str(),
            "token"
                | "access_token"
                | "auth"
                | "authorization"
                | "api_key"
                | "apikey"
                | "password"
                | "secret"
        )
    }) {
        return Err("Add a public feed URL without an account credential");
    }

    if let Some(title) = &d.title {
        if title.trim().is_empty() || title.len() > 200 || title.chars().any(char::is_control) {
            return Err("Use a source name of 1 to 200 characters");
        }
        d.title = Some(title.trim().to_string());
    }
    if d.kind == "youtube"
        && !matches!(
            url.host_str(),
            Some("youtube.com" | "www.youtube.com" | "m.youtube.com" | "youtu.be")
        )
    {
        return Err("Use the original YouTube page URL");
    }
    if d.kind == "peertube" {
        if url.query().is_some() {
            return Err("Use a PeerTube instance, channel or playlist URL");
        }
        let path = url.path().trim_end_matches('/').to_string();
        if path.is_empty() {
            url.set_path("/api/v1/videos");
        } else if let Some(id) = path.strip_prefix("/video-channels/") {
            if id.is_empty() || id.contains('/') {
                return Err("Use a PeerTube channel URL");
            }
            url.set_path(&format!("/api/v1/video-channels/{id}/videos"));
        } else if let Some(id) = path.strip_prefix("/video-playlists/") {
            if id.is_empty() || id.contains('/') {
                return Err("Use a PeerTube playlist URL");
            }
            url.set_path(&format!("/api/v1/video-playlists/{id}/videos"));
        } else if path != "/api/v1/videos"
            && !(path.starts_with("/api/v1/video-channels/")
                && path.ends_with("/videos")
                && path.split('/').count() == 6)
            && !(path.starts_with("/api/v1/video-playlists/")
                && path.ends_with("/videos")
                && path.split('/').count() == 6)
        {
            return Err("Use a PeerTube instance, channel or playlist URL");
        }
    }
    d.url = url.to_string();
    Ok(d)
}
fn source(d: &Descriptor, country: Option<&str>) -> Source {
    let title = d.title.clone().unwrap_or_else(|| {
        Url::parse(&d.url)
            .ok()
            .and_then(|u| u.host_str().map(ToString::to_string))
            .unwrap_or_else(|| "Public source".into())
    });
    let us_only = Url::parse(&d.url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|s| s == "gutenberg.org" || s.ends_with(".gutenberg.org"))
        })
        .unwrap_or(false);
    Source {id:digest("custom-",&format!("{}\n{}",d.kind,d.url),12),title,
        description:match d.kind.as_str() {
            "website"=>"Opens the original publisher. Viewing and account access follow its terms.",
            "youtube"=>"Browse a saved YouTube channel or playlist. Eligible videos play through YouTube’s official player.",
            "opds"=>"Books from the catalog you added. Open-access files can be read; borrowing and purchases open the publisher.",
            "m3u"=>"Live channels from your public playlist. Broadcast rights and availability follow each broadcaster.",
            "peertube"=>"Public videos from the instance you added. Playback and downloads follow the publisher's controls.",
            _=>"Public media supplied by the feed you added. Each work retains its publisher and permission."
        }.into(),
        media_types: match d.kind.as_str() {"m3u"=>vec!["tvChannel".into()],"opds"=>vec!["book".into()],"catalog"=>vec!["movie".into(),"series".into(),"episode".into(),"musicVideo".into(),"audio".into(),"audiobook".into(),"book".into()],"peertube"|"youtube"=>vec!["episode".into()],_=>vec!["audio".into(),"episode".into(),"book".into()]},
        default_enabled:true,requires_account:false,
        eligibility:Eligibility {kind:if us_only{"countries"}else{"publisher"}.into(),allowed_countries:if us_only{vec!["US".into()]}else{vec![]},
            eligible:!us_only||country==Some("US"),reason:if us_only&&country!=Some("US"){Some("Choose United States to browse this public-domain catalog".into())}else{None}},
        permitted_actions:vec!["browse".into(),"openSource".into()],
        supports_search:!matches!(d.kind.as_str(),"website"|"youtube"),
    }
}
fn allowed_fields(input: &Value) -> Result<()> {
    let map = input.as_object().ok_or("Invalid public source request")?;
    if map.keys().any(|k| {
        !matches!(
            k.as_str(),
            "operation"
                | "source"
                | "sourceId"
                | "country"
                | "enabled"
                | "freeLibrariesEnabled"
                | "cursor"
                | "query"
                | "itemId"
                | "action"
                | "parentItemId"
                | "relayAllowlist"
                | "clientPlatform"
        )
    }) {
        return Err("Public feeds do not accept private accounts, credentials or media URLs");
    }
    Ok(())
}
fn country(input: &Value) -> Result<Option<String>> {
    match input.get("country") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(v)) if v == "unselected" => Ok(None),
        Some(Value::String(v)) => Ok(Some(
            crate::CountryCode::parse(v)
                .map_err(|_| "Choose a valid content country")?
                .as_str()
                .to_string(),
        )),
        _ => Err("Choose a valid content country"),
    }
}
/// Validate a manual descriptor without claiming a successful network connection.
pub fn inspect(input: &Value) -> Result<Value> {
    allowed_fields(input)?;
    let d = descriptor(input)?;
    let c = country(input)?;
    Ok(json!({"schema":1,"descriptor":d,"source":source(&d,c.as_deref())}))
}
fn encode_cursor(url: &Url, offset: usize) -> Result<String> {
    let raw = serde_json::to_vec(&Cursor {
        u: url.to_string(),
        o: offset,
    })
    .map_err(|_| "Invalid source page")?;
    let value = format!("external:{}", URL_SAFE_NO_PAD.encode(raw));
    if value.len() > 4096 {
        return Err("The source page URL is too long");
    }
    Ok(value)
}
impl Request {
    pub(crate) fn parse(input: &Value) -> Result<Self> {
        allowed_fields(input)?;
        let operation = input["operation"]
            .as_str()
            .ok_or("Missing source operation")?
            .to_string();
        if !matches!(
            operation.as_str(),
            "externalSourceBrowse" | "externalSourcePlan"
        ) {
            return Err("Unknown public source operation");
        }
        let descriptor = descriptor(input)?;
        let c = country(input)?;
        let source = source(&descriptor, c.as_deref());
        if input["sourceId"].as_str() != Some(source.id.as_str()) {
            return Err("The selected source identity changed");
        }
        if input["enabled"] != true || input["freeLibrariesEnabled"] != true {
            return Err("This public source is turned off");
        }
        if !source.eligibility.eligible {
            return Err("Choose an eligible content country for this source");
        }
        let initial = public_url(&descriptor.url)?;
        let (page_url, offset) = match optional(input, "cursor", 4096)? {
            None => (initial.clone(), 0),
            Some(s) if s.is_empty() => (initial.clone(), 0),
            Some(s) => {
                let raw = URL_SAFE_NO_PAD
                    .decode(s.strip_prefix("external:").ok_or("Invalid source page")?)
                    .map_err(|_| "Invalid source page")?;
                if raw.len() > 3072 {
                    return Err("Invalid source page");
                }
                let cursor: Cursor =
                    serde_json::from_slice(&raw).map_err(|_| "Invalid source page")?;
                let url = public_url(&cursor.u)?;
                if url.origin() != initial.origin() || cursor.o > 100_000 {
                    return Err("The source page does not belong to this source");
                }
                (url, cursor.o)
            }
        };
        if descriptor.kind == "m3u" && page_url != initial {
            return Err("The channel page changed its selected playlist");
        }
        if descriptor.kind == "peertube" && page_url.path() != initial.path() {
            return Err("The video page changed its selected collection");
        }
        let query = optional(input, "query", 160)?.unwrap_or_default();
        let item_id = optional(input, "itemId", 80)?;
        let action = optional(input, "action", 16)?.unwrap_or_else(|| "play".into());
        if !matches!(action.as_str(), "play" | "download" | "read") {
            return Err("Unsupported source action");
        }
        if operation == "externalSourcePlan" && item_id.as_ref().is_none_or(|id| !valid_item_id(id))
        {
            return Err("Choose an exact source item");
        }
        if operation == "externalSourceBrowse" && item_id.is_some() {
            return Err("Browsing does not select a media item");
        }
        if input.get("parentItemId").is_some_and(|v| !v.is_null()) {
            return Err("Open the selected catalog page to browse its entries");
        }
        Ok(Self {
            operation,
            descriptor,
            source,
            page_url,
            offset,
            query,
            item_id,
            action,
            country: c,
        })
    }
    pub(crate) fn fetch_url(&self) -> Result<Url> {
        let mut url = self.page_url.clone();
        if self.descriptor.kind == "peertube" {
            if self.operation == "externalSourcePlan" {
                let uuid = self
                    .item_id
                    .as_deref()
                    .and_then(|s| s.strip_prefix("video-"))
                    .filter(|s| valid_uuid(s))
                    .ok_or("Choose a public video")?;
                url.set_path(&format!("/api/v1/videos/{uuid}"));
                url.set_query(None);
            } else {
                url.query_pairs_mut()
                    .append_pair("count", "20")
                    .append_pair("start", &self.offset.to_string())
                    .append_pair("nsfw", "false");
            }
        }
        Ok(url)
    }
}
fn valid_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit() && !b.is_ascii_uppercase()
            }
        })
}
fn valid_item_id(id: &str) -> bool {
    id.strip_prefix("video-").is_some_and(valid_uuid)
        || ["entry-", "nav-"].iter().any(|p| {
            id.strip_prefix(p).is_some_and(|s| {
                s.len() == 32
                    && s.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
        })
}
fn handoff(request: &Request) -> Value {
    let mut item = base_record(
        request,
        &request.descriptor.url,
        &request.source.title,
        &request.descriptor.url,
        "episode",
    )
    .item;
    item.description = request.source.description.clone();
    json!({"schema":1,"sourceId":request.source.id,"items":[item],"nextCursor":null})
}
/// Portable preparation for browser/WASM hosts. No side effect occurs here.
pub fn prepare(input: &Value) -> Result<Value> {
    if input["operation"] == "externalSourceInspect" {
        return Ok(json!({"response":inspect(input)?}));
    }
    let request = Request::parse(input)?;
    if matches!(request.descriptor.kind.as_str(), "website" | "youtube") {
        if request.operation == "externalSourcePlan" {
            return Err("Open this work at its original publisher");
        }
        return Ok(json!({"response":handoff(&request)}));
    }
    Ok(
        json!({"url":request.fetch_url()?.as_str(),"maxBytes":body_limit(&request.descriptor.kind),"sourceId":request.source.id}),
    )
}
pub(crate) fn base_record(
    request: &Request,
    identity: &str,
    title: &str,
    page: &str,
    kind: &str,
) -> Record {
    Record {
        item: Item {
            source_id: request.source.id.clone(),
            id: digest("entry-", &format!("{}\n{identity}", request.source.id), 16),
            title: clean(title, 1024),
            kind: kind.into(),
            creator: request.source.title.clone(),
            description: String::new(),
            duration_seconds: None,
            artwork: None,
            source_url: page.into(),
            license: License {
                name: "Publisher terms".into(),
                url: page.into(),
                label: "Made available by the publisher; its terms apply".into(),
            },
            attribution: format!("{} · Publisher-provided source", request.source.title),
            allowed_countries: request.source.eligibility.allowed_countries.clone(),
            permitted_actions: vec!["openSource".into()],
            has_children: false,
        },
        stream_url: None,
        mime_type: None,
        parent_id: None,
    }
}
pub(crate) fn mime_kind(mime: &str) -> Option<&'static str> {
    let mime = mime.split(';').next()?.trim();
    if mime.starts_with("audio/") {
        Some("audio")
    } else if mime.starts_with("video/")
        || matches!(
            mime,
            "application/vnd.apple.mpegurl" | "application/x-mpegURL"
        )
    {
        Some("episode")
    } else if matches!(
        mime,
        "application/pdf" | "application/epub+zip" | "text/plain"
    ) {
        Some("book")
    } else {
        None
    }
}
pub(crate) fn asset(record: &mut Record, url: String, mime: &str, download: bool) {
    if let Some(kind) = mime_kind(mime) {
        record.item.kind = kind.into();
        record.stream_url = Some(url);
        record.mime_type = Some(mime.split(';').next().unwrap_or(mime).trim().into());
        if kind != "book" {
            record.item.permitted_actions.push("play".into());
        } else if matches!(
            record.mime_type.as_deref(),
            Some("text/plain" | "application/pdf")
        ) {
            record.item.permitted_actions.push("read".into());
        }
        if download {
            record.item.permitted_actions.push("download".into());
        }
    }
}
fn item_value(record: &Record, cursor: &str) -> Result<Value> {
    let mut value = serde_json::to_value(&record.item).map_err(|_| "Invalid source item")?;
    value["catalogCursor"] = json!(cursor);
    Ok(value)
}
/// Re-parse the same validated request and exact provider response before emitting an item or plan.
pub fn complete(input: &Value, body: &str) -> Result<Value> {
    let request = Request::parse(input)?;
    if body.len() > body_limit(&request.descriptor.kind) {
        return Err("The public feed is too large");
    }
    let document = match request.descriptor.kind.as_str() {
        "rss" | "opds" => {
            #[cfg(feature = "feeds")]
            {
                feeds::parse(&request, body)?
            }
            #[cfg(not(feature = "feeds"))]
            {
                return Err("This build does not include XML feed support");
            }
        }
        "peertube" => providers::peertube(&request, body)?,
        "catalog" => providers::catalog(&request, body)?,
        "m3u" => playlists::parse(&request, body)?,
        _ => return Err("This source opens at its publisher"),
    };
    if document.records.len()
        > if request.descriptor.kind == "m3u" {
            25_000
        } else {
            500
        }
    {
        return Err("Use a feed with at most 500 entries per page");
    }
    let current_cursor = encode_cursor(&request.page_url, request.offset)?;
    let mut seen = BTreeSet::new();
    let records: Vec<_> = document
        .records
        .into_iter()
        .filter(|r| {
            !r.item.title.is_empty()
                && seen.insert(r.item.id.clone())
                && (r.item.allowed_countries.is_empty()
                    || request
                        .country
                        .as_ref()
                        .is_some_and(|c| r.item.allowed_countries.contains(c)))
        })
        .collect();
    if request.operation == "externalSourcePlan" {
        let record = records
            .iter()
            .find(|r| Some(r.item.id.as_str()) == request.item_id.as_deref())
            .ok_or("This work is no longer in the selected source page")?;
        if !record
            .item
            .permitted_actions
            .iter()
            .any(|a| a == &request.action)
        {
            return Err("This action is not offered by the publisher");
        }
        let stream = record
            .stream_url
            .as_deref()
            .ok_or("Open this work at its original publisher")?;
        public_url(stream)?;
        return Ok(
            json!({"schema":1,"sourceId":request.source.id,"itemId":record.item.id,"streamUrl":stream,"mimeType":record.mime_type,"item":item_value(record,&current_cursor)?}),
        );
    }
    let mut filtered = records;
    if !request.query.is_empty() {
        let title_query = crate::search::TitleQuery::new(&request.query);
        let phrase = request.query.to_lowercase();
        let mut ranked: Vec<_> = filtered
            .into_iter()
            .filter_map(|record| {
                let score = title_query.score(&record.item.title);
                (score > 0
                    || [
                        &record.item.title,
                        &record.item.creator,
                        &record.item.description,
                    ]
                    .iter()
                    .any(|field| field.to_lowercase().contains(&phrase)))
                .then_some((score, record))
            })
            .collect();
        ranked.sort_by_key(|(score, _)| core::cmp::Reverse(*score));
        filtered = ranked.into_iter().map(|(_, record)| record).collect();
    }
    let local_offset = if request.descriptor.kind == "peertube" {
        0
    } else {
        request.offset
    };
    if local_offset > filtered.len() {
        return Err("This source page changed; return to its first page");
    }
    let selected = &filtered[local_offset..filtered.len().min(local_offset + PAGE_SIZE)];
    let mut items = Vec::new();
    for record in selected {
        let cursor = if record.item.has_children {
            encode_cursor(&public_url(&record.item.source_url)?, 0)?
        } else {
            current_cursor.clone()
        };
        items.push(item_value(record, &cursor)?);
    }
    let next_cursor = if request.descriptor.kind == "peertube" {
        if document.raw_count >= PAGE_SIZE
            && request.offset + document.raw_count < 100_000
            && document
                .total
                .is_none_or(|n| request.offset + document.raw_count < n)
        {
            Some(encode_cursor(
                &request.page_url,
                request.offset + document.raw_count,
            )?)
        } else {
            None
        }
    } else if local_offset + PAGE_SIZE < filtered.len() {
        Some(encode_cursor(&request.page_url, local_offset + PAGE_SIZE)?)
    } else if let Some(next) = document.next_url {
        let next = public_url(&next)?;
        if next.origin() == request.page_url.origin() && next != request.page_url {
            Some(encode_cursor(&next, 0)?)
        } else {
            None
        }
    } else {
        None
    };
    Ok(json!({"schema":1,"sourceId":request.source.id,"items":items,"nextCursor":next_cursor}))
}
