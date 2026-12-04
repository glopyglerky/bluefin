//! Browsing and exact identity resolution for a public upstream channel directory.
//! The directory's open data license is not a license to redistribute broadcasts.
use crate::{
    external_sources::{clean, digest, public_url},
    free_libraries::Result,
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec::Vec,
};
use serde::Serialize;
use serde_json::{Value, json};

/// The upstream directory whose public API this adapter understands.
pub const PROVIDER_ID: &str = "iptv-org";
/// Public documentation and channel discovery.
pub const SOURCE_URL: &str = "https://iptv-org.github.io/";
/// Upstream removal policy and broadcast-rights notice.
pub const RIGHTS_URL: &str = "https://github.com/iptv-org/iptv#legal";
/// Maximum number of channel records returned in one native/network response.
pub const PAGE_SIZE: usize = 40;
const MAX_ROWS: usize = 50_000;
const PREFIX: &str = "public-live-iptv-";
const NOTICE: &str = "Public stream links supplied by IPTV.org. Broadcast rights remain with each broadcaster. Regional restrictions, schedules and availability apply; this is not a public-domain media license.";

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// A public channel/feed selected from the current upstream metadata and blocklist.
pub struct DirectoryChannel {
    /// Stable opaque identifier; callers cannot submit their own playback URL.
    pub id: String,
    /// Broadcaster or feed name.
    pub name: String,
    /// Upstream country, categories and availability notes.
    pub description: String,
    #[serde(skip)]
    guide_key: String,
    /// Station logo published by the directory, when available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artwork_url: Option<String>,
    /// Public HTTPS HLS address currently published by the directory.
    pub stream_url: String,
    /// Broadcaster's public website, or the directory if none is supplied.
    pub source_url: String,
    /// Rights/removal information, not a blanket license for the broadcast.
    pub license_url: String,
    /// Visible source and rights attribution.
    pub credit: String,
    /// Country of the broadcaster, not an assertion of viewing permission there.
    pub country: String,
    /// Upstream category identifiers.
    pub categories: Vec<String>,
}

/// Validated explicit public request, independent of a media-server account.
pub struct Request {
    pub(crate) channel_id: Option<String>,
    country: Option<String>,
    query: String,
    offset: usize,
    cursor_scope: Option<String>,
}

fn optional_text(input: &Value, key: &str, limit: usize) -> Result<Option<String>> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value))
            if value.len() <= limit && !value.chars().any(char::is_control) =>
        {
            Ok(Some(value.trim().to_string()))
        }
        _ => Err("Invalid public channel directory request"),
    }
}

/// Whether a channel ID belongs to this directory, with exact bounded syntax.
pub fn valid_id(id: &str) -> bool {
    id.strip_prefix(PREFIX).is_some_and(|suffix| {
        suffix.len() == 24
            && suffix
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

impl Request {
    /// Validate switches and the operation before accessing either cache or network.
    pub fn parse(input: &Value) -> Result<Self> {
        let fields = input
            .as_object()
            .ok_or("Invalid public channel directory request")?;
        if fields.keys().any(|key| {
            !matches!(
                key.as_str(),
                "operation"
                    | "providerId"
                    | "enabled"
                    | "freeTVEnabled"
                    | "country"
                    | "query"
                    | "cursor"
                    | "channelId"
                    | "clientPlatform"
                    | "relayAllowlist"
            )
        }) {
            return Err(
                "Public channels do not accept accounts, credentials or caller stream URLs",
            );
        }
        if fields
            .get("relayAllowlist")
            .is_some_and(|value| value.as_array().is_none_or(|list| !list.is_empty()))
        {
            return Err("Public channels do not accept relay configuration");
        }
        let operation = input["operation"]
            .as_str()
            .ok_or("Choose a public channel operation")?;
        if !matches!(
            operation,
            "publicLiveDirectoryBrowse" | "publicLiveDirectoryPlan"
        ) || input["providerId"] != PROVIDER_ID
        {
            return Err("Choose a supported public channel directory");
        }
        if input["enabled"] != true || input["freeTVEnabled"] != true {
            return Err("This public channel directory is turned off");
        }
        let country = match optional_text(input, "country", 16)?.as_deref() {
            None | Some("" | "unselected") => None,
            Some(value) => Some(
                crate::CountryCode::parse(value)
                    .map_err(|_| "Choose a valid broadcaster country")?
                    .as_str()
                    .to_string(),
            ),
        };
        let query = optional_text(input, "query", 256)?
            .unwrap_or_default()
            .to_lowercase();
        let cursor = optional_text(input, "cursor", 96)?.filter(|s| !s.is_empty());
        let channel_id = optional_text(input, "channelId", 64)?;
        if operation == "publicLiveDirectoryPlan" {
            if !channel_id.as_deref().is_some_and(valid_id)
                || fields.contains_key("query")
                || fields.contains_key("cursor")
            {
                return Err("Choose an exact public channel identity");
            }
        } else if channel_id.is_some() {
            return Err("Channel browsing does not accept a playback identity");
        }
        let (offset, cursor_scope) = match cursor {
            None => (0, None),
            Some(cursor) => {
                let mut parts = cursor.split(':');
                if parts.next() != Some("iptv") {
                    return Err("Invalid public channel page");
                }
                let offset = parts
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|n| *n > 0 && *n <= MAX_ROWS && *n % PAGE_SIZE == 0)
                    .ok_or("Invalid public channel page")?;
                let scope = parts
                    .next()
                    .filter(|s| {
                        s.len() == 16
                            && s.bytes()
                                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    })
                    .ok_or("Invalid public channel page")?;
                if parts.next().is_some() {
                    return Err("Invalid public channel page");
                }
                (offset, Some(scope.to_string()))
            }
        };
        Ok(Self {
            channel_id,
            country,
            query,
            offset,
            cursor_scope,
        })
    }
}

/// Normalized, bounded upstream snapshot shared by browse and plan.
pub struct Catalog {
    channels: Vec<DirectoryChannel>,
    revision: String,
}

fn rows(value: &Value) -> Result<&[Value]> {
    value
        .as_array()
        .filter(|rows| rows.len() <= MAX_ROWS)
        .map(Vec::as_slice)
        .ok_or("The public channel directory returned an invalid catalog")
}
fn text<'a>(value: &'a Value, key: &str, limit: usize) -> Option<&'a str> {
    value
        .get(key)?
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= limit && !s.chars().any(char::is_control))
}
fn credential_query(url: &url::Url) -> bool {
    url.query_pairs().any(|(key, _)| {
        matches!(
            key.to_ascii_lowercase().as_str(),
            "token"
                | "access_token"
                | "auth"
                | "authorization"
                | "api_key"
                | "apikey"
                | "password"
                | "passwd"
                | "secret"
                | "key"
                | "hdnea"
                | "hdnts"
                | "signature"
                | "sig"
        )
    })
}
fn public_stream(raw: &str) -> Option<String> {
    let url = public_url(raw).ok()?;
    // This adapter does not manufacture signed URLs, headers, user identities or
    // player contexts. Preserve the upstream HLS URL including ordinary parameters.
    if credential_query(&url) || !url.path().to_ascii_lowercase().ends_with(".m3u8") {
        return None;
    }
    Some(url.to_string())
}
fn requires_header(value: &Value, field: &str) -> bool {
    !matches!(value.get(field), None | Some(Value::Null))
        && value[field].as_str().is_none_or(|s| !s.trim().is_empty())
}
fn quality(value: &Value) -> u32 {
    value["quality"]
        .as_str()
        .unwrap_or("")
        .trim_end_matches(['p', 'i'])
        .parse()
        .unwrap_or(0)
}
fn strings(value: &Value, key: &str, limit: usize) -> Vec<String> {
    value[key]
        .as_array()
        .map(|values| {
            values
                .iter()
                .take(16)
                .filter_map(Value::as_str)
                .map(|s| clean(s, limit))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Join the provider's channel metadata, stream list and mandatory removal list.
/// Entries requiring credentials or a forged player context are never playable.
pub fn from_upstream(channels: &Value, streams: &Value, blocklist: &Value) -> Result<Catalog> {
    from_upstream_with_metadata(channels, streams, blocklist, &Value::Null, &Value::Null)
}

/// Join optional directory artwork by channel and feed. Missing artwork does not hide the station.
pub fn from_upstream_with_metadata(
    channels: &Value,
    streams: &Value,
    blocklist: &Value,
    logos: &Value,
    countries: &Value,
) -> Result<Catalog> {
    let country_names: BTreeMap<_, _> = rows(countries)
        .unwrap_or(&[])
        .iter()
        .filter_map(|row| Some((text(row, "code", 2)?, text(row, "name", 128)?)))
        .collect();
    let mut artwork = BTreeMap::new();
    if let Ok(entries) = rows(logos) {
        for row in entries {
            if row["in_use"] != true
                || !matches!(
                    row["format"].as_str(),
                    Some("PNG" | "JPEG" | "JPG" | "WebP")
                )
            {
                continue;
            }
            let Some(id) = text(row, "channel", 256) else {
                continue;
            };
            let feed = text(row, "feed", 256).unwrap_or("");
            let Some(url) = text(row, "url", 3072)
                .and_then(|s| public_url(s).ok())
                .filter(|u| !credential_query(u))
            else {
                continue;
            };
            artwork.entry((id, feed)).or_insert_with(|| url.to_string());
        }
    }
    let mut blocked = BTreeSet::new();
    for row in rows(blocklist)? {
        blocked
            .insert(text(row, "channel", 256).ok_or("The upstream channel blocklist is invalid")?);
    }
    let mut metadata = BTreeMap::new();
    for row in rows(channels)? {
        let Some(id) = text(row, "id", 256) else {
            continue;
        };
        if blocked.contains(id)
            || row["is_nsfw"] != false
            || row.get("closed").is_some_and(|v| !v.is_null())
            || row.get("replaced_by").is_some_and(|v| !v.is_null())
        {
            continue;
        }
        if text(row, "name", 512).is_some()
            && text(row, "country", 2)
                .is_some_and(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase()))
        {
            metadata.insert(id, row);
        }
    }
    let mut selected: BTreeMap<String, (u32, DirectoryChannel)> = BTreeMap::new();
    for stream in rows(streams)? {
        if requires_header(stream, "referrer") || requires_header(stream, "user_agent") {
            continue;
        }
        let Some(channel_id) = text(stream, "channel", 256) else {
            continue;
        };
        let Some(row) = metadata.get(channel_id) else {
            continue;
        };
        let Some(stream_url) = text(stream, "url", 3072).and_then(public_stream) else {
            continue;
        };
        let feed = match stream.get("feed") {
            None | Some(Value::Null) => "",
            Some(Value::String(s)) if s.len() <= 256 && !s.chars().any(char::is_control) => s,
            _ => continue,
        };
        let id = digest(PREFIX, &format!("{channel_id}\n{feed}"), 12);
        let rank = quality(stream);
        if selected
            .get(&id)
            .is_some_and(|(previous, _)| *previous >= rank)
        {
            continue;
        }
        let name = clean(
            text(stream, "title", 512)
                .unwrap_or_else(|| row["name"].as_str().unwrap_or("Public channel")),
            200,
        );
        let country = row["country"].as_str().unwrap_or("").to_string();
        let categories = strings(row, "categories", 64);
        let labels = strings(stream, "labels", 80);
        let country_name = country_names
            .get(country.as_str())
            .copied()
            .unwrap_or(&country);
        let station_name = clean(row["name"].as_str().unwrap_or(&name), 160);
        let mut description = if categories.is_empty() {
            format!("{station_name} broadcasts from {country_name}.")
        } else {
            format!(
                "{station_name} carries {} programming from {country_name}.",
                categories.join(", ")
            )
        };
        if let Some(network) = text(row, "network", 256)
            .map(|s| clean(s, 128))
            .filter(|s| !s.is_empty() && s != &station_name)
        {
            description.push_str(&format!(" Network: {network}."));
        }
        if !labels.is_empty() {
            description.push_str(&format!(" {}.", labels.join(", ")));
        }
        let artwork_url = artwork
            .get(&(channel_id, feed))
            .or_else(|| artwork.get(&(channel_id, "")))
            .cloned();
        let source_url = text(row, "website", 3072)
            .and_then(|s| public_url(s).ok())
            .filter(|u| !credential_query(u))
            .map(|u| u.to_string())
            .unwrap_or_else(|| SOURCE_URL.into());
        selected.insert(id.clone(), (rank, DirectoryChannel {
            id, name, description, artwork_url, guide_key: if feed.is_empty() {channel_id.to_string()} else {format!("{channel_id}@{feed}")}, stream_url, source_url, license_url: RIGHTS_URL.into(),
            credit: "Directory: IPTV.org. Broadcast rights remain with the broadcaster; public availability is not a public-domain license.".into(),
            country, categories,
        }));
    }
    let mut channels: Vec<_> = selected.into_values().map(|(_, channel)| channel).collect();
    channels.sort_by_cached_key(|channel| (channel.name.to_lowercase(), channel.id.clone()));
    let mut scope = String::new();
    for channel in &channels {
        scope.push_str(&channel.id);
        scope.push('\n');
        scope.push_str(&channel.stream_url);
        scope.push('\n');
        scope.push_str(&channel.name);
        scope.push('\n');
        scope.push_str(&channel.country);
        scope.push('\n');
        scope.push_str(
            &serde_json::to_string(&channel.categories)
                .map_err(|_| "The public channel categories could not be encoded")?,
        );
        scope.push('\n');
    }
    let revision = digest("", &scope, 12);
    Ok(Catalog { channels, revision })
}

impl Catalog {
    #[cfg(feature = "http")]
    pub(crate) fn guide_key(&self, id: &str) -> Option<&str> {
        self.channels
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.guide_key.as_str())
    }

    /// Return one page or resolve an exact current-upstream playback identity.
    pub fn respond(&self, request: &Request) -> Result<Value> {
        if let Some(id) = request.channel_id.as_deref() {
            let channel = self
                .channels
                .iter()
                .find(|channel| {
                    channel.id == id
                        && request
                            .country
                            .as_ref()
                            .is_none_or(|country| country == &channel.country)
                })
                .ok_or("This channel is no longer available in the public directory")?;
            return serde_json::to_value(channel)
                .map_err(|_| "The public channel could not be encoded");
        }
        let scope = digest(
            "",
            &format!(
                "{}\n{}\n{}",
                self.revision,
                request.country.as_deref().unwrap_or(""),
                request.query
            ),
            8,
        );
        if request
            .cursor_scope
            .as_ref()
            .is_some_and(|cursor| cursor != &scope)
        {
            return Err("The channel directory or filter changed; start browsing again");
        }
        let filtered: Vec<_> = self
            .channels
            .iter()
            .filter(|channel| {
                request
                    .country
                    .as_ref()
                    .is_none_or(|country| country == &channel.country)
                    && (request.query.is_empty()
                        || channel.name.to_lowercase().contains(&request.query)
                        || channel
                            .categories
                            .iter()
                            .any(|category| category.to_lowercase().contains(&request.query)))
            })
            .collect();
        let total = filtered.len();
        if request.offset > total {
            return Err("The public channel page is no longer available");
        }
        let end = request.offset.saturating_add(PAGE_SIZE).min(total);
        let next = (end < total).then(|| format!("iptv:{end}:{scope}"));
        Ok(
            json!({"schema":1,"providerId":PROVIDER_ID,"items":filtered[request.offset..end],
            "nextCursor":next,"total":total,"sourceUrl":SOURCE_URL,"notice":NOTICE}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_feed_art_and_station_metadata_survive_browse() {
        let mut station = metadata("PublicNews.us");
        station["network"] = json!("Public News Network");
        let mut feed = stream("PublicNews.us");
        feed["feed"] = json!("East");
        let catalog=from_upstream_with_metadata(&json!([station]), &json!([feed]), &json!([]),
            &json!([
                {"channel":"PublicNews.us","feed":null,"format":"PNG","in_use":true,"url":"https://art.example.org/channel.png"},
                {"channel":"PublicNews.us","feed":"East","format":"PNG","in_use":true,"url":"https://art.example.org/east.png"}
            ]), &json!([{"code":"US","name":"United States"}])).unwrap();
        let values = catalog
            .respond(&Request::parse(&request()).unwrap())
            .unwrap();
        let row = &values["items"][0];
        assert_eq!(row["artworkUrl"], "https://art.example.org/east.png");
        assert!(
            row["description"]
                .as_str()
                .unwrap()
                .contains("United States")
        );
        assert!(
            row["description"]
                .as_str()
                .unwrap()
                .contains("Public News Network")
        );
    }
    fn request() -> Value {
        json!({"operation":"publicLiveDirectoryBrowse","providerId":"iptv-org","enabled":true,"freeTVEnabled":true})
    }
    fn metadata(id: &str) -> Value {
        json!({"id":id,"name":id,"country":"US","categories":["news"],"is_nsfw":false,
            "website":"https://broadcaster.example.org/","closed":null,"replaced_by":null})
    }
    fn stream(id: &str) -> Value {
        json!({"channel":id,"feed":null,"title":id,"url":format!("https://media.example.org/{id}/master.m3u8"),
            "quality":"720p","referrer":null,"user_agent":null,"labels":[]})
    }
    #[test]
    fn switches_and_account_rejection_precede_all_upstream_work() {
        for field in ["enabled", "freeTVEnabled"] {
            let mut input = request();
            input[field] = json!(false);
            assert!(Request::parse(&input).is_err());
        }
        for field in ["token", "server", "streamUrl", "headers", "source"] {
            let mut input = request();
            input[field] = json!("private");
            assert!(Request::parse(&input).is_err());
        }
        let mut input = request();
        input["relayAllowlist"] = json!(["private"]);
        assert!(Request::parse(&input).is_err());
        input["relayAllowlist"] = json!([]);
        input["clientPlatform"] = json!("android");
        assert!(Request::parse(&input).is_ok());
    }
    #[test]
    fn blocked_private_header_gated_and_adult_streams_never_become_channels() {
        let names = [
            "good", "blocked", "adult", "private", "header", "token", "closed", "http",
        ];
        let channels: Vec<_> = names
            .iter()
            .map(|id| {
                let mut row = metadata(id);
                if *id == "adult" {
                    row["is_nsfw"] = json!(true);
                }
                if *id == "closed" {
                    row["closed"] = json!("2026-01-01");
                }
                row
            })
            .collect();
        let streams: Vec<_> = names
            .iter()
            .map(|id| {
                let mut row = stream(id);
                match *id {
                    "private" => row["url"] = json!("https://192.168.1.1/live.m3u8"),
                    "header" => row["referrer"] = json!("https://required.example.org/"),
                    "token" => {
                        row["url"] = json!("https://media.example.org/live.m3u8?token=private")
                    }
                    "http" => row["url"] = json!("http://media.example.org/live.m3u8"),
                    _ => {}
                }
                row
            })
            .collect();
        let catalog = from_upstream(
            &json!(channels),
            &json!(streams),
            &json!([{"channel":"blocked"}]),
        )
        .unwrap();
        let response = catalog
            .respond(&Request::parse(&request()).unwrap())
            .unwrap();
        assert_eq!(response["total"], 1);
        assert_eq!(response["items"][0]["name"], "good");
        assert!(
            from_upstream(
                &json!(channels),
                &json!(streams),
                &json!([{"wrong":"blocked"}])
            )
            .is_err()
        );
    }
    #[test]
    fn exact_current_identity_survives_stream_updates_but_not_removal() {
        let mut source = stream("news");
        let catalog =
            from_upstream(&json!([metadata("news")]), &json!([source]), &json!([])).unwrap();
        let page = catalog
            .respond(&Request::parse(&request()).unwrap())
            .unwrap();
        let id = page["items"][0]["id"].as_str().unwrap();
        assert!(valid_id(id));
        let plan = json!({"operation":"publicLiveDirectoryPlan","providerId":"iptv-org",
            "enabled":true,"freeTVEnabled":true,"channelId":id});
        source["url"] = json!("https://newmedia.example.org/news/live.m3u8");
        let refreshed =
            from_upstream(&json!([metadata("news")]), &json!([source]), &json!([])).unwrap();
        assert_eq!(
            refreshed.respond(&Request::parse(&plan).unwrap()).unwrap()["streamUrl"],
            "https://newmedia.example.org/news/live.m3u8"
        );
        let blocked = from_upstream(
            &json!([metadata("news")]),
            &json!([source]),
            &json!([{"channel":"news"}]),
        )
        .unwrap();
        assert!(blocked.respond(&Request::parse(&plan).unwrap()).is_err());
        for invalid in [
            "public-live-iptv-../x",
            "public-live-iptv-123",
            "https://media.example.org/live.m3u8",
        ] {
            let mut forged = plan.clone();
            forged["channelId"] = json!(invalid);
            assert!(Request::parse(&forged).is_err());
        }
    }
    #[test]
    fn pages_cover_whole_catalog_and_bind_filters_and_upstream_revision() {
        let channels: Vec<_> = (0..85).map(|i| metadata(&format!("News {i:03}"))).collect();
        let streams: Vec<_> = (0..85).map(|i| stream(&format!("News {i:03}"))).collect();
        let catalog = from_upstream(&json!(channels), &json!(streams), &json!([])).unwrap();
        let mut input = request();
        let first = catalog.respond(&Request::parse(&input).unwrap()).unwrap();
        assert_eq!(first["total"], 85);
        assert_eq!(first["items"].as_array().unwrap().len(), 40);
        input["cursor"] = first["nextCursor"].clone();
        let mut changed_streams = streams.clone();
        changed_streams[0]["url"] = json!("https://media.example.org/replaced.m3u8");
        let changed = from_upstream(&json!(channels), &json!(changed_streams), &json!([])).unwrap();
        assert!(changed.respond(&Request::parse(&input).unwrap()).is_err());
        let second = catalog.respond(&Request::parse(&input).unwrap()).unwrap();
        assert_ne!(first["items"][0]["id"], second["items"][0]["id"]);
        input["cursor"] = second["nextCursor"].clone();
        let third = catalog.respond(&Request::parse(&input).unwrap()).unwrap();
        assert_eq!(third["items"].as_array().unwrap().len(), 5);
        assert!(third["nextCursor"].is_null());
        input["country"] = json!("GB");
        assert!(catalog.respond(&Request::parse(&input).unwrap()).is_err());
        input.as_object_mut().unwrap().remove("cursor");
        assert_eq!(
            catalog.respond(&Request::parse(&input).unwrap()).unwrap()["total"],
            0
        );
        input["country"] = json!("US");
        input["query"] = json!("News 084");
        assert_eq!(
            catalog.respond(&Request::parse(&input).unwrap()).unwrap()["total"],
            1
        );
    }
    #[test]
    fn category_edits_invalidate_search_page_cursors() {
        let rows: Vec<_> = (0..45)
            .map(|i| metadata(&format!("Channel {i:03}")))
            .collect();
        let streams: Vec<_> = (0..45)
            .map(|i| stream(&format!("Channel {i:03}")))
            .collect();
        let catalog = from_upstream(&json!(rows), &json!(streams), &json!([])).unwrap();
        let mut input = request();
        input["query"] = json!("news");
        let first = catalog.respond(&Request::parse(&input).unwrap()).unwrap();
        input["cursor"] = first["nextCursor"].clone();
        let mut changed = rows.clone();
        changed[0]["categories"] = json!(["music"]);
        let refreshed = from_upstream(&json!(changed), &json!(streams), &json!([])).unwrap();
        assert!(refreshed.respond(&Request::parse(&input).unwrap()).is_err());
    }
    #[test]
    fn feed_identity_deduplicates_qualities_and_retains_distinct_feeds() {
        let mut hd = stream("news");
        hd["quality"] = json!("1080p");
        hd["url"] = json!("https://media.example.org/hd.m3u8");
        let mut other = stream("news");
        other["feed"] = json!("Spanish");
        other["title"] = json!("News Spanish");
        let catalog = from_upstream(
            &json!([metadata("news")]),
            &json!([stream("news"), hd, other]),
            &json!([]),
        )
        .unwrap();
        let response = catalog
            .respond(&Request::parse(&request()).unwrap())
            .unwrap();
        assert_eq!(response["total"], 2);
        assert!(
            response["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["streamUrl"] == "https://media.example.org/hd.m3u8")
        );
        assert_eq!(response["items"][0]["licenseUrl"], RIGHTS_URL);
        assert!(!response.to_string().contains("CC BY"));
    }
    #[test]
    fn exact_channel_plan_keeps_the_requested_broadcaster_country_filter() {
        let catalog = from_upstream(
            &json!([metadata("Fixture.us")]),
            &json!([stream("Fixture.us")]),
            &json!([]),
        )
        .unwrap();
        let page = catalog
            .respond(&Request::parse(&request()).unwrap())
            .unwrap();
        let id = page["items"][0]["id"].clone();
        let mut plan = json!({"operation":"publicLiveDirectoryPlan","providerId":"iptv-org",
            "enabled":true,"freeTVEnabled":true,"country":"US","channelId":id});
        assert_eq!(
            catalog.respond(&Request::parse(&plan).unwrap()).unwrap()["country"],
            "US"
        );
        plan["country"] = json!("CA");
        assert!(catalog.respond(&Request::parse(&plan).unwrap()).is_err());
        plan["country"] = json!("unselected");
        assert_eq!(
            catalog.respond(&Request::parse(&plan).unwrap()).unwrap()["id"],
            id
        );
    }
}
