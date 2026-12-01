use super::{Service, epoch};
use bluefin_contract::youtube::{
    MAX_AGE_SECONDS, PUBLIC_SOURCE_PAGE_SIZE, PublicAvailability, PublicBrowseAvailability,
    PublicEligibility, PublicKind, PublicSelection, PublicSource, PublicSourceItem,
    PublicSourceKind, PublicSourcePage, PublicVideo, parse_public_selection,
};
use serde::Deserialize;
use std::{
    collections::{BTreeSet, HashMap},
    time::{Duration, Instant},
};
use uuid::Uuid;

const CURSOR_LIMIT: usize = 512;
const CURSOR_AGE: Duration = Duration::from_secs(300);

#[derive(Clone)]
struct Cursor {
    source: PublicSource,
    playlist: String,
    provider_token: String,
    expires: Instant,
}

#[derive(Default)]
pub(super) struct CatalogCursors(HashMap<String, Cursor>);

impl CatalogCursors {
    fn lookup(&mut self, key: &str, source: &PublicSource, now: Instant) -> Option<Cursor> {
        self.0.retain(|_, cursor| cursor.expires > now);
        self.0
            .get(key)
            .filter(|cursor| &cursor.source == source)
            .cloned()
    }

    fn issue(&mut self, cursor: Cursor, now: Instant) -> Option<String> {
        self.0.retain(|_, cursor| cursor.expires > now);
        if self.0.len() >= CURSOR_LIMIT {
            return None;
        }
        let id = Uuid::new_v4().simple().to_string();
        self.0.insert(id.clone(), cursor);
        Some(id)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistPage {
    items: Vec<PlaylistRow>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistRow {
    snippet: Snippet,
    content_details: VideoId,
}

#[derive(Deserialize)]
struct Snippet {
    title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VideoId {
    video_id: String,
}

#[derive(Deserialize)]
struct VideoStatuses {
    items: Vec<VideoStatus>,
}

#[derive(Deserialize)]
struct VideoStatus {
    id: String,
    status: Option<Status>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    embeddable: Option<bool>,
    made_for_kids: Option<bool>,
}

impl Service {
    pub(crate) async fn browse_public(
        &self,
        source: PublicSource,
        cursor: Option<&str>,
    ) -> PublicSourcePage {
        match self.checked_catalog_page(&source, cursor).await {
            Ok(page) => page,
            Err(status) => PublicSourcePage::unavailable(source, status),
        }
    }

    async fn checked_catalog_page(
        &self,
        source: &PublicSource,
        cursor: Option<&str>,
    ) -> Result<PublicSourcePage, PublicBrowseAvailability> {
        use PublicBrowseAvailability::{CursorExpired, Unavailable};
        let started = Instant::now();
        let continuation = match cursor {
            Some(key) => Some(
                self.catalog_cursors
                    .lock()
                    .await
                    .lookup(key, source, started)
                    .ok_or(CursorExpired)?,
            ),
            None => None,
        };
        let _permit = self
            .public_requests
            .try_acquire()
            .map_err(|_| Unavailable)?;
        let cost = if continuation.is_some() || source.kind == PublicSourceKind::Playlist {
            2
        } else {
            3
        };
        if !self.admit_public(cost, started).await {
            return Err(Unavailable);
        }
        let playlist = match &continuation {
            Some(cursor) => cursor.playlist.clone(),
            None if source.kind == PublicSourceKind::Playlist => source.id.clone(),
            None => self.uploads_playlist(source).await?,
        };
        let page_size = PUBLIC_SOURCE_PAGE_SIZE.to_string();
        let mut query = vec![
            ("part", "contentDetails,snippet"),
            ("playlistId", playlist.as_str()),
            ("maxResults", page_size.as_str()),
            (
                "fields",
                "nextPageToken,items(contentDetails(videoId),snippet(title))",
            ),
        ];
        if let Some(cursor) = &continuation {
            query.push(("pageToken", &cursor.provider_token));
        }
        let body = self
            .catalog_metadata("playlistItems", &query)
            .await
            .ok_or(Unavailable)?;
        let page: PlaylistPage = serde_json::from_slice(&body).map_err(|_| Unavailable)?;
        if page.items.len() > PUBLIC_SOURCE_PAGE_SIZE {
            return Err(Unavailable);
        }
        let items = self.checked_catalog_items(page.items).await?;
        let next_cursor = match page.next_page_token {
            None => None,
            Some(token) => {
                if token.is_empty()
                    || token.len() > 512
                    || !token.bytes().all(|b| b.is_ascii_graphic())
                    || continuation
                        .as_ref()
                        .is_some_and(|old| token == old.provider_token)
                {
                    return Err(Unavailable);
                }
                let now = Instant::now();
                Some(
                    self.catalog_cursors
                        .lock()
                        .await
                        .issue(
                            Cursor {
                                source: source.clone(),
                                playlist,
                                provider_token: token,
                                expires: now + CURSOR_AGE,
                            },
                            now,
                        )
                        .ok_or(Unavailable)?,
                )
            }
        };
        Ok(PublicSourcePage {
            schema_version: 1,
            source: source.clone(),
            availability: PublicBrowseAvailability::Ready,
            items,
            next_cursor,
        })
    }

    async fn checked_catalog_items(
        &self,
        rows: Vec<PlaylistRow>,
    ) -> Result<Vec<PublicSourceItem>, PublicBrowseAvailability> {
        use PublicBrowseAvailability::Unavailable;
        let ids: BTreeSet<&str> = rows
            .iter()
            .map(|item| item.content_details.video_id.as_str())
            .collect();
        if !ids.iter().all(|id| PublicKind::Video.valid_id(id)) {
            return Err(Unavailable);
        }
        let mut statuses = HashMap::new();
        if !ids.is_empty() {
            let body = self
                .public_video_metadata(&ids.iter().copied().collect::<Vec<_>>().join(","))
                .await
                .ok_or(Unavailable)?;
            let metadata: VideoStatuses = serde_json::from_slice(&body).map_err(|_| Unavailable)?;
            for row in metadata.items {
                if !ids.contains(row.id.as_str()) || statuses.insert(row.id, row.status).is_some() {
                    return Err(Unavailable);
                }
            }
        }
        let now = epoch().ok_or(Unavailable)?;
        let items = rows
            .into_iter()
            .map(|item| {
                let id = item.content_details.video_id;
                let selection = parse_public_selection(&id).ok_or(Unavailable)?;
                let eligibility = eligibility_for_row(&selection, statuses.get(&id), now);
                let title: String = item
                    .snippet
                    .title
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(160)
                    .collect();
                Ok(PublicSourceItem {
                    title: if title.trim().is_empty() {
                        "YouTube video".into()
                    } else {
                        title.trim().to_owned()
                    },
                    selection,
                    eligibility,
                })
            })
            .collect::<Result<Vec<_>, PublicBrowseAvailability>>()?;
        Ok(items)
    }

    async fn uploads_playlist(
        &self,
        source: &PublicSource,
    ) -> Result<String, PublicBrowseAvailability> {
        use PublicBrowseAvailability::{NotFound, Unavailable};
        let key = if source.kind == PublicSourceKind::Handle {
            "forHandle"
        } else {
            "id"
        };
        let body = self
            .catalog_metadata(
                "channels",
                &[
                    ("part", "id,contentDetails"),
                    (key, &source.id),
                    (
                        "fields",
                        "items(id,contentDetails(relatedPlaylists(uploads)))",
                    ),
                ],
            )
            .await
            .ok_or(Unavailable)?;
        let value: serde_json::Value = serde_json::from_slice(&body).map_err(|_| Unavailable)?;
        let rows = value["items"].as_array().ok_or(Unavailable)?;
        let row = match rows.as_slice() {
            [] => return Err(NotFound),
            [row] => row,
            _ => return Err(Unavailable),
        };
        let id = row["id"].as_str().ok_or(Unavailable)?;
        if PublicSource::from_identity(PublicSourceKind::Channel, id).is_none()
            || (source.kind == PublicSourceKind::Channel && id != source.id)
        {
            return Err(Unavailable);
        }
        let playlist = row["contentDetails"]["relatedPlaylists"]["uploads"]
            .as_str()
            .filter(|id| PublicKind::Playlist.valid_id(id))
            .ok_or(Unavailable)?;
        Ok(playlist.to_owned())
    }

    async fn catalog_metadata(&self, resource: &str, query: &[(&str, &str)]) -> Option<Vec<u8>> {
        let origin = "https://www.googleapis.com/youtube/v3";
        #[cfg(test)]
        let origin = self.test_catalog_origin.as_deref().unwrap_or(origin);
        self.metadata(&format!("{origin}/{resource}"), query).await
    }
}

fn eligibility_for_row(
    selection: &PublicSelection,
    status: Option<&Option<Status>>,
    now: u64,
) -> PublicEligibility {
    let fallback =
        |status| PublicEligibility::unavailable(PublicKind::Video, &selection.id, status);
    let status = match status {
        None => return fallback(PublicAvailability::NotFound),
        Some(None) => return fallback(PublicAvailability::Unavailable),
        Some(Some(status)) => status,
    };
    match (status.embeddable, status.made_for_kids) {
        (Some(true), Some(made_for_kids)) => PublicEligibility {
            schema_version: 1,
            kind: PublicKind::Video,
            id: selection.id.clone(),
            availability: PublicAvailability::Ready,
            videos: vec![PublicVideo {
                video_id: selection.id.clone(),
                made_for_kids,
            }],
            checked_at: Some(now),
            expires_at: now.checked_add(MAX_AGE_SECONDS),
        },
        (Some(false), _) => fallback(PublicAvailability::NotEmbeddable),
        _ => fallback(PublicAvailability::Unavailable),
    }
}
