//! Bounded, local music projection. No I/O, account authority, provider credentials,
//! model calls, or changes to any source library. Provider policy is fixed here.
mod identity;
mod recommend;
mod search;
mod search_unicode;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use sha2_010::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_REQUEST_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_OBSERVATIONS: usize = 10_000;
pub const MAX_PAGE: usize = 100;
pub type Result<T> = std::result::Result<T, &'static str>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Artist,
    Album,
    Track,
    Playlist,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Source {
    pub provider: String,
    pub account: String,
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Namespace {
    MusicbrainzArtist,
    MusicbrainzRecording,
    MusicbrainzRelease,
    MusicbrainzReleaseGroup,
    AppleMusicCatalog,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Identity {
    pub namespace: Namespace,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Observation {
    pub kind: Kind,
    pub source: Source,
    pub title: String,
    #[serde(default)]
    pub artists: Vec<String>,
    pub album: Option<String>,
    #[serde(default)]
    pub identities: Vec<Identity>,
    pub isrc: Option<String>,
    pub duration_ms: Option<u64>,
    pub explicit: Option<bool>,
    pub version: Option<String>,
    pub year: Option<u16>,
    #[serde(default)]
    pub genres: Vec<String>,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entity {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub artists: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    pub genres: Vec<String>,
    pub sources: Vec<Source>,
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    pub reason: String,
    pub sources: Vec<Source>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub artists: usize,
    pub albums: usize,
    pub tracks: usize,
    pub playlists: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceResponse {
    pub revision: String,
    pub total: usize,
    pub counts: Counts,
    pub conflicts: Vec<Conflict>,
    pub excluded_providers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReplaceRequest {
    pub context: String,
    pub observations: Vec<Observation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PageRequest {
    pub context: String,
    pub revision: String,
    pub kind: Option<Kind>,
    #[serde(default)]
    pub offset: usize,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageResponse {
    pub items: Vec<Entity>,
    pub total: usize,
    pub has_more: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Intent {
    pub terms: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub year_min: Option<u16>,
    pub year_max: Option<u16>,
    pub exclude_live: Option<bool>,
    pub explicit: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchRequest {
    pub context: String,
    pub revision: String,
    pub query: String,
    #[serde(default)]
    pub offset: usize,
    pub limit: usize,
    pub intent: Option<Intent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub items: Vec<Entity>,
    pub total: usize,
    pub has_more: bool,
    pub needs_interpretation: bool,
    pub interpreted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Signal {
    pub id: String,
    pub selected_count: u32,
    pub liked: bool,
    pub last_selected_day: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecommendRequest {
    pub context: String,
    pub revision: String,
    pub signals: Vec<Signal>,
    pub now_day: u32,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecommendationReason {
    pub id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecommendResponse {
    pub items: Vec<Entity>,
    pub reasons: Vec<RecommendationReason>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignored_signal_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClearRequest {
    pub context: String,
}

/// Search documents and postings are built only when a snapshot is replaced.
pub struct LibraryIndex {
    pub(crate) revision: String,
    pub(crate) entities: Vec<Entity>,
    pub(crate) explicit: Vec<Option<bool>>,
    search: search::SearchIndex,
    summary: ReplaceResponse,
}

impl LibraryIndex {
    pub fn build(observations: Vec<Observation>) -> Result<Self> {
        if observations.len() > MAX_OBSERVATIONS
            || serde_json::to_vec(&observations)
                .map_err(|_| "Invalid library snapshot.")?
                .len()
                > MAX_REQUEST_BYTES
        {
            return Err(
                "Library limit exceeded. Select fewer sources; no observations were dropped.",
            );
        }
        let mut unique = BTreeMap::new();
        let mut excluded = BTreeSet::new();
        for mut observation in observations {
            validate_observation(&mut observation)?;
            if !matches!(
                observation.source.provider.as_str(),
                "appleMusic" | "personalLibrary" | "fileImport"
            ) {
                excluded.insert(observation.source.provider);
                continue;
            }
            let key = (observation.kind, observation.source.clone());
            if let Some(previous) = unique.get(&key) {
                if previous != &observation {
                    return Err(
                        "The same source has contradictory observations. Refresh that source before indexing.",
                    );
                }
            } else {
                unique.insert(key, observation);
            }
        }
        let observations: Vec<_> = unique.into_values().collect();
        let excluded: Vec<_> = excluded.into_iter().collect();
        let revision = digest(
            &serde_json::to_vec(&("bluefin-local-music-v1", &observations, &excluded))
                .map_err(|_| "Could not identify library snapshot.")?,
        );
        let (entities, explicit, conflicts) = identity::project(&observations)?;
        let mut counts = Counts::default();
        for entity in &entities {
            match entity.kind {
                Kind::Artist => counts.artists += 1,
                Kind::Album => counts.albums += 1,
                Kind::Track => counts.tracks += 1,
                Kind::Playlist => counts.playlists += 1,
            }
        }
        let summary = ReplaceResponse {
            revision: revision.clone(),
            total: entities.len(),
            counts,
            conflicts,
            excluded_providers: excluded,
        };
        if serde_json::to_vec(&summary)
            .map_err(|_| "Could not encode library snapshot.")?
            .len()
            > MAX_REQUEST_BYTES
        {
            return Err(
                "Library review exceeds the response limit. Select fewer sources; no observations were dropped.",
            );
        }
        let search = search::SearchIndex::build(&entities);
        Ok(Self {
            revision,
            entities,
            explicit,
            search,
            summary,
        })
    }
    pub fn summary(&self) -> ReplaceResponse {
        self.summary.clone()
    }
    pub fn page(&self, request: &PageRequest) -> Result<PageResponse> {
        check_page(request.limit, request.offset)?;
        let selected: Vec<_> = self
            .entities
            .iter()
            .filter(|e| request.kind.is_none_or(|kind| kind == e.kind))
            .collect();
        let total = selected.len();
        Ok(PageResponse {
            items: selected
                .into_iter()
                .skip(request.offset)
                .take(request.limit)
                .cloned()
                .collect(),
            total,
            has_more: request.offset.saturating_add(request.limit) < total,
        })
    }
    pub fn search(&self, request: &SearchRequest) -> Result<SearchResponse> {
        search::run(self, request)
    }
    pub fn recommend(&self, request: &RecommendRequest) -> Result<RecommendResponse> {
        recommend::run(self, request)
    }
}

/// One active account/installation namespace. Failed replacement is atomic.
/// Callers retire their context when signing out or changing account. A stale
/// clear/query cannot affect the new context, even after a replacement.
#[derive(Default)]
pub struct LibraryCache {
    active: Option<(String, LibraryIndex)>,
}
impl LibraryCache {
    pub fn clear_all(&mut self) {
        self.active = None;
    }
    pub fn execute(&mut self, operation: &str, input: &str) -> Result<String> {
        if input.len() > MAX_REQUEST_BYTES {
            return Err("Library request exceeds 8 MiB.");
        }
        match operation {
            "musicLibraryReplace" => {
                let request: ReplaceRequest = decode(input)?;
                validate_context(&request.context)?;
                let index = LibraryIndex::build(request.observations)?;
                let response = encode(&index.summary())?;
                self.active = Some((request.context, index));
                Ok(response)
            }
            "musicLibraryPage" => {
                let request: PageRequest = decode(input)?;
                encode(
                    &self
                        .get(&request.context, &request.revision)?
                        .page(&request)?,
                )
            }
            "musicLibrarySearch" => {
                let request: SearchRequest = decode(input)?;
                encode(
                    &self
                        .get(&request.context, &request.revision)?
                        .search(&request)?,
                )
            }
            "musicLibraryRecommend" => {
                let request: RecommendRequest = decode(input)?;
                encode(
                    &self
                        .get(&request.context, &request.revision)?
                        .recommend(&request)?,
                )
            }
            "musicLibraryClear" => {
                let request: ClearRequest = decode(input)?;
                validate_context(&request.context)?;
                if self
                    .active
                    .as_ref()
                    .is_some_and(|(context, _)| context != &request.context)
                {
                    return Err("Library context is stale.");
                }
                self.active = None;
                Ok("{\"cleared\":true}".into())
            }
            _ => Err("Unknown local library operation."),
        }
    }
    fn get(&self, context: &str, revision: &str) -> Result<&LibraryIndex> {
        validate_context(context)?;
        if revision.len() != 64 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid library revision.");
        }
        let (active, index) = self
            .active
            .as_ref()
            .ok_or("Refresh this library before searching.")?;
        if active != context {
            return Err("Library context is stale.");
        }
        if index.revision != revision {
            return Err("Library revision is stale. Refresh the result.");
        }
        Ok(index)
    }
}
fn decode<T: serde::de::DeserializeOwned>(input: &str) -> Result<T> {
    serde_json::from_str(input).map_err(|_| "Invalid local library request.")
}
fn encode<T: Serialize>(value: &T) -> Result<String> {
    let result =
        serde_json::to_string(value).map_err(|_| "Could not encode local library result.")?;
    if result.len() > MAX_REQUEST_BYTES {
        return Err("Library response exceeds 8 MiB.");
    }
    Ok(result)
}
pub(crate) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub(crate) fn label(value: &str, max: usize, empty: bool) -> bool {
    (empty || !value.trim().is_empty())
        && value.len() <= max
        && !value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
}
fn opaque(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && !value.chars().any(char::is_control)
        && value.trim() == value
}
fn validate_context(value: &str) -> Result<()> {
    if !opaque(value, 512) {
        return Err("Invalid library context.");
    }
    Ok(())
}
pub(crate) fn check_page(limit: usize, offset: usize) -> Result<()> {
    if limit == 0 || limit > MAX_PAGE || offset > MAX_OBSERVATIONS {
        return Err("Library page limit or offset is invalid.");
    }
    Ok(())
}
/// Conservative identity normalization. Deliberately distinct from search folding.
pub(crate) fn identity_text(value: &str) -> String {
    value
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}
pub(crate) fn artist_keys(artists: &[String]) -> Vec<String> {
    let mut keys: Vec<_> = artists.iter().map(|x| identity_text(x)).collect();
    keys.sort();
    keys.dedup();
    keys
}
fn validate_observation(value: &mut Observation) -> Result<()> {
    if !opaque(&value.source.provider, 64)
        || !value
            .source
            .provider
            .bytes()
            .all(|b| b.is_ascii_alphanumeric())
        || !opaque(&value.source.account, 512)
        || !opaque(&value.source.id, 256)
    {
        return Err("Invalid provider, account or source identity.");
    }
    if !label(&value.title, 1024, false)
        || value.artists.len() > 16
        || value.artists.iter().any(|s| !label(s, 512, false))
        || value.album.as_ref().is_some_and(|s| !label(s, 1024, false))
        || value
            .version
            .as_ref()
            .is_some_and(|s| !label(s, 1024, false))
        || value.genres.len() > 32
        || value.genres.iter().any(|s| !label(s, 128, false))
    {
        return Err("Library metadata is empty, invalid or exceeds its field limit.");
    }
    if value.duration_ms.is_some_and(|n| n == 0 || n > 86_400_000)
        || value.year.is_some_and(|n| !(1000..=3000).contains(&n))
    {
        return Err("Library duration or year is invalid.");
    }
    if value.identities.len() > 16 {
        return Err("Too many typed library identities.");
    }
    let mut namespaces = BTreeSet::new();
    for item in &mut value.identities {
        if !namespaces.insert(item.namespace) {
            return Err("Duplicate library identity namespace.");
        }
        let compatible = matches!(
            (value.kind, item.namespace),
            (Kind::Artist, Namespace::MusicbrainzArtist)
                | (Kind::Track, Namespace::MusicbrainzRecording)
                | (
                    Kind::Album,
                    Namespace::MusicbrainzRelease | Namespace::MusicbrainzReleaseGroup
                )
                | (
                    Kind::Artist | Kind::Album | Kind::Track,
                    Namespace::AppleMusicCatalog
                )
        );
        if !compatible {
            return Err("Library identity namespace does not describe this entity kind.");
        }
        if item.namespace == Namespace::AppleMusicCatalog {
            if !opaque(&item.id, 128)
                || !item
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                return Err("Invalid Apple Music catalog identity.");
            }
        } else {
            let id =
                uuid::Uuid::parse_str(&item.id).map_err(|_| "Invalid MusicBrainz identity.")?;
            if id.is_nil() {
                return Err("Empty MusicBrainz identity.");
            }
            item.id = id.to_string();
        }
    }
    value.identities.sort();
    if let Some(isrc) = &mut value.isrc {
        if value.kind != Kind::Track {
            return Err("An ISRC can describe only a recording.");
        }
        *isrc = isrc.replace('-', "").to_ascii_uppercase();
        let bytes = isrc.as_bytes();
        if bytes.len() != 12
            || !bytes[..2].iter().all(u8::is_ascii_alphabetic)
            || !bytes[2..5].iter().all(u8::is_ascii_alphanumeric)
            || !bytes[5..].iter().all(u8::is_ascii_digit)
        {
            return Err("Invalid ISRC.");
        }
    }
    value.genres.sort();
    value.genres.dedup();
    Ok(())
}
