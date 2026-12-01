//! Normalized Apple Music public chart metadata. Chart rows carry no playback entitlement.
use crate::CountryCode;
use alloc::{collections::BTreeSet, string::String, vec::Vec};
use serde::{Deserialize, Serialize};
use url::Url;

const MAX_FEED_BYTES: usize = 256 * 1024;
const MAX_ROWS: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChartKind {
    Albums,
    Songs,
}

impl ChartKind {
    pub const fn path(self) -> &'static str {
        match self {
            Self::Albums => "albums",
            Self::Songs => "songs",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartItem {
    pub id: String,
    pub name: String,
    pub artist_name: String,
    pub url: String,
    #[serde(rename = "artworkUrl100")]
    pub artwork: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartError {
    Malformed,
    WrongMarket,
}

#[derive(Deserialize)]
struct Envelope {
    feed: Feed,
}

#[derive(Deserialize)]
struct Feed {
    country: CountryCode,
    results: Vec<FeedRow>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FeedRow {
    kind: String,
    #[serde(flatten)]
    item: ChartItem,
}

fn https(value: &str) -> Option<Url> {
    if value.len() > 4096 {
        return None;
    }
    let url = Url::parse(value).ok()?;
    (url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

fn numeric_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 20
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && value.bytes().any(|byte| byte != b'0')
}

fn exact_destination(value: &str, id: &str, kind: ChartKind, market: &CountryCode) -> bool {
    let Some(url) = https(value) else {
        return false;
    };
    if url.host_str() != Some("music.apple.com") {
        return false;
    }
    let parts: Vec<_> = url.path_segments().into_iter().flatten().collect();
    if !(3..=4).contains(&parts.len())
        || parts.iter().any(|part| part.is_empty())
        || !parts[0].eq_ignore_ascii_case(market.as_str())
    {
        return false;
    }
    let last = parts[parts.len() - 1];
    if !numeric_id(last) || !numeric_id(id) {
        return false;
    }
    let mut song = url.query_pairs().filter(|(key, _)| key == "i");
    let first = song.next();
    if song.next().is_some() {
        return false;
    }
    match (kind, parts[1], first) {
        (ChartKind::Albums, "album", None) | (ChartKind::Songs, "song", None) => last == id,
        (ChartKind::Songs, "album", Some((_, song_id))) => song_id == id,
        _ => false,
    }
}

pub fn parse_chart(
    json: &[u8],
    kind: ChartKind,
    market: &CountryCode,
) -> Result<Vec<ChartItem>, ChartError> {
    parse_chart_with_limit(json, kind, market, MAX_ROWS)
}

/// The provider's alternate 50-row endpoint is a bounded recovery source.
/// Presentation still returns at most 25 validated, unique catalog identities.
pub fn parse_chart_with_limit(
    json: &[u8],
    kind: ChartKind,
    market: &CountryCode,
    response_limit: usize,
) -> Result<Vec<ChartItem>, ChartError> {
    if json.len() > MAX_FEED_BYTES || ![MAX_ROWS, 50].contains(&response_limit) {
        return Err(ChartError::Malformed);
    }
    let feed = serde_json::from_slice::<Envelope>(json)
        .map_err(|_| ChartError::Malformed)?
        .feed;
    if &feed.country != market {
        return Err(ChartError::WrongMarket);
    }
    if feed.results.len() > response_limit {
        return Err(ChartError::Malformed);
    }
    let mut seen = BTreeSet::new();
    Ok(feed
        .results
        .into_iter()
        .filter_map(
            |FeedRow {
                 kind: actual,
                 mut item,
             }| {
                if actual != kind.path()
                    || item.name.is_empty()
                    || item.name.len() > 512
                    || item.artist_name.len() > 512
                    || !exact_destination(&item.url, &item.id, kind, market)
                    || !seen.insert(item.id.clone())
                {
                    return None;
                }
                item.artwork = item.artwork.filter(|artwork| {
                    https(artwork).is_some_and(|url| {
                        url.host_str()
                            .is_some_and(|host| host.ends_with(".mzstatic.com"))
                    })
                });
                Some(item)
            },
        )
        .take(MAX_ROWS)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    #[test]
    fn recovery_feed_is_bounded_and_preserves_the_twenty_five_row_contract() {
        let country = CountryCode::parse("US").unwrap();
        let rows: Vec<_> = (1_u32..=50)
            .map(|id| {
                serde_json::json!({
                    "id": id.to_string(), "kind": "albums", "name": "Fixture album",
                    "artistName": "Fixture artist",
                    "url": alloc::format!("https://music.apple.com/us/album/fixture/{id}")
                })
            })
            .collect();
        let bytes = serde_json::to_vec(&serde_json::json!({
            "feed": {"country": "us", "results": rows}
        }))
        .unwrap();
        assert_eq!(
            parse_chart(&bytes, ChartKind::Albums, &country).unwrap_err(),
            ChartError::Malformed
        );
        let items = parse_chart_with_limit(&bytes, ChartKind::Albums, &country, 50).unwrap();
        assert_eq!(items.len(), 25);
        assert_eq!(items.first().unwrap().id, "1");
        assert_eq!(items.last().unwrap().id, "25");
        assert_eq!(
            parse_chart_with_limit(&bytes, ChartKind::Albums, &country, 51).unwrap_err(),
            ChartError::Malformed
        );
    }

    #[test]
    fn album_charts_keep_artwork_and_exact_catalog_identity_for_their_market() {
        let fixture = br#"{"feed":{"country":"gb","results":[
            {"id":"41","kind":"albums","name":"Fixture Album","artistName":"Fixture Artist",
             "url":"https://music.apple.com/gb/album/fixture/41",
             "artworkUrl100":"https://is1-ssl.mzstatic.com/image/thumb/fixture/100x100bb.jpg"},
            {"id":"42","kind":"albums","name":"Wrong Record","artistName":"Fixture Artist",
             "url":"https://music.apple.com/gb/album/fixture/43"},
            {"id":"44","kind":"albums","name":"Wrong Region","artistName":"Fixture Artist",
             "url":"https://music.apple.com/us/album/fixture/44"},
            {"id":"45","kind":"songs","name":"Wrong Kind","artistName":"Fixture Artist",
             "url":"https://music.apple.com/gb/song/fixture/45"}
        ]}}"#;
        let gb = CountryCode::parse("GB").unwrap();
        let rows = parse_chart(fixture, ChartKind::Albums, &gb).unwrap();
        assert_eq!(
            rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            ["41"]
        );
        assert_eq!(
            rows[0].artwork.as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/fixture/100x100bb.jpg")
        );
        let us = CountryCode::parse("US").unwrap();
        assert_eq!(
            parse_chart(fixture, ChartKind::Albums, &us).unwrap_err(),
            ChartError::WrongMarket
        );
    }

    #[test]
    fn charts_preserve_exact_music_identity_and_country() {
        let fixture = br#"{"feed":{"country":"gb","results":[
            {"id":"41","kind":"songs","name":"Track","artistName":"Artist",
             "url":"https://music.apple.com/gb/album/catalog/51?i=41",
             "artworkUrl100":"https://is1-ssl.mzstatic.com/image/thumb/100x100bb.jpg"},
            {"id":"42","kind":"songs","name":"Wrong ID","artistName":"Artist",
             "url":"https://music.apple.com/gb/album/catalog/51?i=43"},
            {"id":"43","kind":"songs","name":"Ambiguous","artistName":"Artist",
             "url":"https://music.apple.com/gb/album/catalog/51?i=43&i=44"},
            {"id":"44","kind":"songs","name":"Wrong region","artistName":"Artist",
             "url":"https://music.apple.com/us/song/catalog/44"}
        ]}}"#;
        let gb = CountryCode::parse("GB").unwrap();
        let rows = parse_chart(fixture, ChartKind::Songs, &gb).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "41");
        assert!(rows[0].artwork.is_some());
        let us = CountryCode::parse("US").unwrap();
        assert_eq!(
            parse_chart(fixture, ChartKind::Songs, &us).unwrap_err(),
            ChartError::WrongMarket
        );
    }
}
