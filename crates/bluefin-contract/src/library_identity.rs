//! Exact public-catalog identity joins against the existing authorized library.
//! This module supplies query values and comparisons, never playback authority.
use bluefin_catalog::{CatalogIdentity, MediaKind};
use uuid::Uuid;

/// Parse the established comma-separated provider.id query syntax.
/// Values retain dots and provider names remain extensible. A present invalid
/// filter is rejected rather than accidentally broadening the item query.
pub fn parse_provider_id_equals(raw: &str) -> Result<Vec<(String, String)>, &'static str> {
    if raw.is_empty() || raw.len() > 8192 {
        return Err("AnyProviderIdEquals must contain 1 to 32 bounded provider.id pairs");
    }
    let mut result = Vec::new();
    for pair in raw.split(',') {
        if result.len() == 32 {
            return Err("AnyProviderIdEquals has too many provider.id pairs");
        }
        let (provider, value) = pair
            .split_once('.')
            .ok_or("AnyProviderIdEquals requires provider.id pairs")?;
        if provider.is_empty()
            || provider.len() > 64
            || !provider
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
            || value.trim().is_empty()
            || value.len() > 256
            || value.chars().any(char::is_control)
        {
            return Err("AnyProviderIdEquals contains an invalid provider.id pair");
        }
        result.push((provider.to_owned(), value.to_owned()));
    }
    Ok(result)
}

/// Canonical names for the public identity namespaces understood by clients.
pub fn canonical_provider_name(provider: &str) -> Option<&'static str> {
    Some(match provider.to_ascii_lowercase().as_str() {
        "tmdb" => "Tmdb",
        "tvdb" => "Tvdb",
        "imdb" => "Imdb",
        "musicbrainzartist" => "MusicBrainzArtist",
        "musicbrainzalbumartist" => "MusicBrainzAlbumArtist",
        "musicbrainzalbum" => "MusicBrainzAlbum",
        "musicbrainzreleasegroup" => "MusicBrainzReleaseGroup",
        "musicbrainzrecording" => "MusicBrainzRecording",
        "musicbrainztrack" => "MusicBrainzTrack",
        _ => return None,
    })
}

/// Normalize only public provider identities whose namespace is understood.
/// MusicBrainzTrack is a release-track ID, distinct from MusicBrainzRecording.
pub fn normalize_provider_id(provider: &str, value: &str) -> Option<(&'static str, String)> {
    let provider = canonical_provider_name(provider)?;
    if value.len() > 256 {
        return None;
    }
    let normalized = match provider {
        "Tmdb" | "Tvdb" => {
            if value.is_empty()
                || value.len() > 15
                || value.starts_with('0')
                || !value.bytes().all(|byte| byte.is_ascii_digit())
            {
                return None;
            }
            value.to_owned()
        }
        "Imdb" => {
            let value = value.to_ascii_lowercase();
            let digits = value.strip_prefix("tt")?;
            if !(7..=12).contains(&digits.len())
                || !digits.bytes().all(|byte| byte.is_ascii_digit())
            {
                return None;
            }
            value
        }
        _ => {
            let id = Uuid::parse_str(value).ok()?;
            if id.is_nil() {
                return None;
            }
            id.hyphenated().to_string()
        }
    };
    Some((provider, normalized))
}

/// An exact match, a candidate with conflicting IDs, or an unrelated server row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryIdentityMatch {
    Exact,
    Conflict,
    Unrelated,
}

/// A typed catalog identity translated to library-provider namespaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryIdentity {
    item_type: &'static str,
    anchors: Vec<(&'static str, String)>,
    constraints: Vec<(&'static str, String)>,
}

impl LibraryIdentity {
    /// Reject invalid or contradictory IDs. A release group can locate its
    /// editions; a particular release must match its release ID, not only its group.
    pub fn from_catalog(identity: &CatalogIdentity) -> Result<Self, &'static str> {
        if identity.ids.is_empty()
            || identity.ids.len() > 12
            || identity.ids.iter().any(|entry| {
                entry.source.is_empty()
                    || entry.source.len() > 64
                    || entry.id.is_empty()
                    || entry.id.len() > 256
                    || entry.source.chars().any(char::is_control)
                    || entry.id.chars().any(char::is_control)
            })
        {
            return Err("Invalid catalog identity for library lookup");
        }
        let (item_type, primary) = match identity.kind {
            MediaKind::Movie => ("Movie", None),
            MediaKind::Series => ("Series", None),
            MediaKind::Artist => ("MusicArtist", Some("MusicBrainzArtist")),
            MediaKind::Release => ("MusicAlbum", Some("MusicBrainzAlbum")),
            MediaKind::ReleaseGroup => ("MusicAlbum", Some("MusicBrainzReleaseGroup")),
            MediaKind::Recording => ("Audio", Some("MusicBrainzRecording")),
            _ => return Err("This catalog type has no exact library lookup"),
        };
        let mut anchors = Vec::new();
        if let Some(provider) = primary {
            if let Some(value) = unique_catalog_id(identity, "musicbrainz", provider)? {
                anchors.push((provider, value));
            }
        } else {
            for (source, provider) in [("tmdb", "Tmdb"), ("imdb", "Imdb")] {
                if let Some(value) = unique_catalog_id(identity, source, provider)? {
                    anchors.push((provider, value));
                }
            }
        }
        if anchors.is_empty() {
            return Err("The catalog has no exact library identity");
        }
        let mut constraints = anchors.clone();
        if identity.kind == MediaKind::Release {
            if let Some(value) = unique_catalog_id(
                identity,
                "musicbrainz-release-group",
                "MusicBrainzReleaseGroup",
            )? {
                constraints.push(("MusicBrainzReleaseGroup", value));
            }
        }
        Ok(Self {
            item_type,
            anchors,
            constraints,
        })
    }

    /// The exact library item kind. Identical numeric IDs in different media
    /// namespaces must never join a movie to a series or an album to a track.
    pub fn item_type(&self) -> &'static str {
        self.item_type
    }

    /// Existing Items endpoint OR filter; authentication and permissions remain
    /// with the account's existing Items request.
    pub fn query_filter(&self) -> String {
        self.anchors
            .iter()
            .map(|(provider, id)| format!("{provider}.{id}"))
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Require at least one exact anchor and reject disagreement in any shared
    /// known namespace, including differently cased duplicate provider keys.
    pub fn classify<'a>(
        &self,
        item_type: &str,
        provider_ids: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> LibraryIdentityMatch {
        if item_type != self.item_type {
            return LibraryIdentityMatch::Unrelated;
        }
        let ids: Vec<_> = provider_ids.into_iter().take(65).collect();
        if ids.len() > 64 {
            return LibraryIdentityMatch::Unrelated;
        }
        let mut matched = false;
        let mut conflict = false;
        for (provider, expected) in &self.constraints {
            for (key, raw) in &ids {
                if !key.eq_ignore_ascii_case(provider) {
                    continue;
                }
                if let Some((_, value)) = normalize_provider_id(key, raw) {
                    if value == *expected {
                        if self.anchors.iter().any(|(key, _)| key == provider) {
                            matched = true;
                        }
                    } else {
                        conflict = true;
                    }
                } else {
                    conflict = true;
                }
            }
        }
        if !matched {
            LibraryIdentityMatch::Unrelated
        } else if conflict {
            LibraryIdentityMatch::Conflict
        } else {
            LibraryIdentityMatch::Exact
        }
    }
}

fn unique_catalog_id(
    identity: &CatalogIdentity,
    source: &str,
    provider: &str,
) -> Result<Option<String>, &'static str> {
    let mut normalized = None;
    for entry in identity
        .ids
        .iter()
        .filter(|entry| entry.source.eq_ignore_ascii_case(source))
    {
        let raw = if provider == "Tmdb" {
            let prefix = if identity.kind == MediaKind::Movie {
                "movie/"
            } else {
                "tv/"
            };
            entry.id.strip_prefix(prefix).unwrap_or(&entry.id)
        } else {
            &entry.id
        };
        let (_, value) =
            normalize_provider_id(provider, raw).ok_or("Invalid catalog provider identity")?;
        if normalized.as_ref().is_some_and(|prior| *prior != value) {
            return Err("Conflicting catalog provider identities");
        }
        normalized = Some(value);
    }
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bluefin_catalog::CatalogId;
    fn identity(kind: MediaKind, ids: &[(&str, &str)]) -> CatalogIdentity {
        CatalogIdentity {
            kind,
            ids: ids
                .iter()
                .map(|(source, id)| CatalogId {
                    source: (*source).into(),
                    id: (*id).into(),
                })
                .collect(),
        }
    }

    #[test]
    fn catalog_library_identity_uses_exact_type_and_rejects_shared_conflicts() {
        let movie = LibraryIdentity::from_catalog(&identity(
            MediaKind::Movie,
            &[("tmdb", "movie/603"), ("imdb", "tt0133093")],
        ))
        .unwrap();
        assert_eq!(movie.query_filter(), "Tmdb.603,Imdb.tt0133093");
        assert_eq!(
            movie.classify("Movie", [("tmdb", "603")]),
            LibraryIdentityMatch::Exact
        );
        assert_eq!(
            movie.classify("Series", [("Tmdb", "603")]),
            LibraryIdentityMatch::Unrelated
        );
        assert_eq!(
            movie.classify("Movie", [("Tmdb", "604"), ("Imdb", "tt0133093")]),
            LibraryIdentityMatch::Conflict
        );
        assert_eq!(
            movie.classify("Movie", [("Tmdb", "603"), ("tmdb", "604")]),
            LibraryIdentityMatch::Conflict
        );
        assert_eq!(
            movie.classify("Movie", [("Tmdb", "603"), ("Imdb", "invalid")]),
            LibraryIdentityMatch::Conflict
        );
        assert_eq!(
            movie.classify("Movie", [("Imdb", "tt7654321")]),
            LibraryIdentityMatch::Unrelated
        );
        assert_eq!(movie.classify("Movie", []), LibraryIdentityMatch::Unrelated);
        for ids in [
            vec![("tmdb", "tv/603")],
            vec![("tmdb", "603"), ("TMDB", "604")],
            vec![("imdb", "tt1")],
            vec![("tmdb", "0")],
        ] {
            assert!(LibraryIdentity::from_catalog(&identity(MediaKind::Movie, &ids)).is_err());
        }
    }

    #[test]
    fn catalog_library_music_does_not_confuse_recordings_release_tracks_or_editions() {
        let id = "9235e22e-afbd-48f7-b329-21dae6da2810";
        let other = "a74b1b7f-71a5-4011-9441-d0b5e4122711";
        let recording =
            LibraryIdentity::from_catalog(&identity(MediaKind::Recording, &[("musicbrainz", id)]))
                .unwrap();
        assert_eq!(
            recording.classify("Audio", [("MusicBrainzRecording", id)]),
            LibraryIdentityMatch::Exact
        );
        assert_eq!(
            recording.classify("Audio", [("MusicBrainzTrack", id)]),
            LibraryIdentityMatch::Unrelated
        );
        assert_eq!(
            recording.classify("MusicAlbum", [("MusicBrainzRecording", id)]),
            LibraryIdentityMatch::Unrelated
        );
        let release = LibraryIdentity::from_catalog(&identity(
            MediaKind::Release,
            &[("musicbrainz", id), ("musicbrainz-release-group", other)],
        ))
        .unwrap();
        assert_eq!(release.query_filter(), format!("MusicBrainzAlbum.{id}"));
        assert_eq!(
            release.classify("MusicAlbum", [("MusicBrainzReleaseGroup", other)]),
            LibraryIdentityMatch::Unrelated
        );
        assert_eq!(
            release.classify(
                "MusicAlbum",
                [("MusicBrainzAlbum", id), ("MusicBrainzReleaseGroup", id)]
            ),
            LibraryIdentityMatch::Conflict
        );
        let group = LibraryIdentity::from_catalog(&identity(
            MediaKind::ReleaseGroup,
            &[("musicbrainz", other)],
        ))
        .unwrap();
        assert_eq!(
            group.classify(
                "MusicAlbum",
                [("MusicBrainzAlbum", id), ("MusicBrainzReleaseGroup", other)]
            ),
            LibraryIdentityMatch::Exact
        );
        assert!(
            LibraryIdentity::from_catalog(&identity(
                MediaKind::Recording,
                &[("musicbrainz", "00000000-0000-0000-0000-000000000000")]
            ))
            .is_err()
        );
    }

    #[test]
    fn catalog_library_generic_query_preserves_provider_syntax_and_bounds() {
        assert_eq!(
            parse_provider_id_equals("Future_Provider.record.v2,Tmdb.603,Tmdb.604").unwrap(),
            [
                ("Future_Provider".into(), "record.v2".into()),
                ("Tmdb".into(), "603".into()),
                ("Tmdb".into(), "604".into())
            ]
        );
        for raw in [
            "",
            "Tmdb",
            "Tmdb:603",
            "Tmdb.",
            ".603",
            "Tmdb.603,",
            "Tmdb.6\n03",
        ] {
            assert!(parse_provider_id_equals(raw).is_err(), "{raw}");
        }
        assert!(parse_provider_id_equals(&["Tmdb.603"; 32].join(",")).is_ok());
        assert!(parse_provider_id_equals(&["Tmdb.603"; 33].join(",")).is_err());
    }
}
