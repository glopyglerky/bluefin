use super::*;
use bluefin_contract::library_identity::{
    canonical_provider_name, normalize_provider_id, LibraryIdentity, LibraryIdentityMatch,
};

/// Add an exact, typed provider lookup to the existing authenticated Items call.
pub(super) fn query(
    v: &Value,
    query: &mut Vec<(&'static str, String)>,
) -> Result<Option<LibraryIdentity>> {
    let Some(value) = v.get("catalogIdentity").filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let identity: bluefin_catalog::CatalogIdentity = serde_json::from_value(value.clone())
        .map_err(|_| err("Invalid catalog identity for library lookup"))?;
    let identity = LibraryIdentity::from_catalog(&identity).map_err(err)?;
    for key in ["parentId", "searchTerm", "searchScope"] {
        if v.get(key).is_some_and(|value| !value.is_null()) {
            return Err(err(
                "Exact catalog lookup cannot be restricted to loaded search results",
            ));
        }
    }
    if v.get("includeItemTypes")
        .is_some_and(|value| value.as_str() != Some(identity.item_type()))
    {
        return Err(err("Catalog and library item types differ"));
    }
    query.retain(|(key, _)| !matches!(*key, "Fields" | "IncludeItemTypes"));
    query.push((
        "Fields",
        "PrimaryImageAspectRatio,Overview,Genres,DateCreated,ProviderIds".into(),
    ));
    query.push(("IncludeItemTypes", identity.item_type().into()));
    query.push(("CollapseBoxSetItems", "false".into()));
    query.push(("AnyProviderIdEquals", identity.query_filter()));
    Ok(Some(identity))
}

/// Never trust a broad response from a server that ignored the optional filter.
/// Cursor positions count server rows, including conflicting candidates omitted
/// from the UI, so a rejected first page cannot hide a later exact copy.
pub(super) fn page(
    identity: &LibraryIdentity,
    rows: &[Value],
    total: u64,
    start: u64,
    limit: u64,
) -> Result<Value> {
    if rows.len() as u64 > limit {
        return Err(err("The server returned an invalid library lookup page"));
    }
    let mut items = Vec::new();
    for row in rows {
        let item_type = row["Type"].as_str().unwrap_or_default();
        let ids = row["ProviderIds"]
            .as_object()
            .ok_or_else(|| err("The server did not return identities for library lookup"))?;
        // A malformed ID is a conflict, not an absent constraint.
        let pairs = ids
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str().unwrap_or_default()));
        match identity.classify(item_type, pairs) {
            LibraryIdentityMatch::Exact => items.push(premium::project(row)),
            LibraryIdentityMatch::Conflict => {}
            LibraryIdentityMatch::Unrelated => {
                return Err(err("The server did not apply the exact library lookup"))
            }
        }
    }
    let end = start.saturating_add(rows.len() as u64);
    if end < total && end > 1_000_000 {
        return Err(err("The server returned too many library lookup results"));
    }
    let next = (!rows.is_empty() && end < total).then_some(end);
    Ok(json!({"Items":items,"TotalRecordCount":total,"NextStartIndex":next}))
}

/// Keep bounded public identities through the safe metadata projection. Invalid
/// or contradictory aliases remove the whole namespace rather than winning by
/// iteration order.
pub(super) fn provider_ids(value: &Value) -> Value {
    let mut normalized = std::collections::BTreeMap::<&'static str, Option<String>>::new();
    let Some(ids) = value.as_object().filter(|ids| ids.len() <= 64) else {
        return json!({});
    };
    for (key, raw) in ids {
        let Some(provider) = canonical_provider_name(key) else {
            continue;
        };
        let Some((_, id)) = raw.as_str().and_then(|raw| normalize_provider_id(key, raw)) else {
            normalized.insert(provider, None);
            continue;
        };
        match normalized.get(provider) {
            Some(Some(prior)) if prior == &id => {}
            Some(_) => {
                normalized.insert(provider, None);
            }
            None => {
                normalized.insert(provider, Some(id));
            }
        }
    }
    let ids: serde_json::Map<String, Value> = normalized
        .into_iter()
        .filter_map(|(key, value)| value.map(|value| (key.to_owned(), Value::String(value))))
        .collect();
    Value::Object(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn movie() -> LibraryIdentity {
        LibraryIdentity::from_catalog(&serde_json::from_value(json!({
            "kind":"movie", "ids":[{"source":"tmdb","id":"603"},{"source":"imdb","id":"tt0133093"}]
        })).unwrap()).unwrap()
    }

    #[test]
    fn catalog_library_page_keeps_the_server_cursor_after_rejecting_conflicts() {
        let rows = vec![
            json!({"Id":"wrong","Type":"Movie","ProviderIds":{"Tmdb":"604","Imdb":"tt0133093"}}),
            json!({"Id":"right","Type":"Movie","ProviderIds":{"Tmdb":"603"}}),
        ];
        let result = page(&movie(), &rows, 4, 0, 60).unwrap();
        assert_eq!(result["Items"][0]["Id"], "right");
        assert_eq!(result["Items"].as_array().unwrap().len(), 1);
        assert_eq!(result["NextStartIndex"], 2);
        let second = page(&movie(), &rows[1..], 3, 2, 60).unwrap();
        assert!(second["NextStartIndex"].is_null());
        assert!(page(&movie(), &[], 20, 0, 60).unwrap()["NextStartIndex"].is_null());
    }

    #[test]
    fn catalog_library_page_rejects_wrong_type_title_only_and_ignored_filters() {
        for row in [
            json!({"Id":"series","Type":"Series","ProviderIds":{"Tmdb":"603"}}),
            json!({"Id":"same-title","Name":"The Matrix","Type":"Movie","ProviderIds":{}}),
            json!({"Id":"other","Type":"Movie","ProviderIds":{"Tmdb":"604"}}),
            json!({"Id":"missing","Type":"Movie"}),
        ] {
            assert!(page(&movie(), &[row], 1, 0, 60).is_err());
        }
    }

    #[test]
    fn catalog_library_projection_discards_conflicting_or_invalid_provider_aliases() {
        assert_eq!(
            provider_ids(&json!({
                "Tmdb":"603", "tmdb":"604", "Imdb":"tt0133093",
                "MusicBrainzTrack":"9235e22e-afbd-48f7-b329-21dae6da2810",
                "MusicBrainzRecording":"invalid", "PrivateSource":"secret"
            })),
            json!({"Imdb":"tt0133093","MusicBrainzTrack":"9235e22e-afbd-48f7-b329-21dae6da2810"})
        );
        assert_eq!(
            provider_ids(&json!({"Tmdb":"603","tmdb":"invalid"})),
            json!({})
        );
    }

    #[test]
    fn catalog_library_query_rejects_conflicting_catalog_ids_before_http() {
        for identity in [
            json!({"kind":"movie","ids":[{"source":"tmdb","id":"603"},{"source":"TMDB","id":"604"}]}),
            json!({"kind":"movie","ids":[{"source":"tmdb","id":"tv/603"}]}),
            json!({"kind":"recording","ids":[{"source":"musicbrainz","id":"not-an-id"}]}),
        ] {
            assert!(query(&json!({"catalogIdentity":identity}), &mut vec![]).is_err());
        }
    }
}
