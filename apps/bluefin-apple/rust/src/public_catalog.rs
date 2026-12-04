//! Read-only public metadata fetched by this Bluefin instance.
use std::collections::{HashMap, HashSet};

use super::{err, json, text, Client, Duration, OnceLock, Read, Result, Url, Value};

const CATALOG_LIMIT: u64 = 1024 * 1024;

fn query(input: &Value) -> Result<&str> {
    let term = text(input, "query")?.trim();
    if term.chars().count() < 2 || term.chars().count() > 160 || term.chars().any(char::is_control)
    {
        return Err(err("Invalid public catalog query"));
    }
    Ok(term)
}

fn read_catalog(url: &str, params: &[(&str, &str)]) -> Result<Value> {
    read_catalog_response(url, params, CATALOG_LIMIT, 6)
}

pub(super) fn read_catalog_response(
    url: &str,
    params: &[(&str, &str)],
    limit: u64,
    seconds: u64,
) -> Result<Value> {
    static CLIENT: OnceLock<Result<Client>> = OnceLock::new();
    let client = CLIENT
        .get_or_init(|| {
            Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .user_agent("Bluefin catalog (https://github.com/glopyglerky/bluefin)")
                .timeout(Duration::from_secs(6))
                .pool_max_idle_per_host(1)
                .build()
                .map_err(|_| err("Public catalog is unavailable"))
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let response = client
        .get(url)
        .query(params)
        .timeout(Duration::from_secs(seconds))
        .send()
        .map_err(|_| err("Public catalog is unavailable"))?;
    if !response.status().is_success() {
        return Err(err("Public catalog is unavailable"));
    }
    let mut bytes = Vec::new();
    response
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| err("Public catalog response could not be read"))?;
    if bytes.len() as u64 > limit {
        return Err(err("Public catalog response is too large"));
    }
    serde_json::from_slice(&bytes).map_err(|_| err("Invalid public catalog response"))
}

#[path = "public_catalog/apple_music.rs"]
mod apple_music;

pub(super) fn apple_music_chart(input: &Value) -> Result<Value> {
    apple_music::call(input)
}

fn hosted_get(input: &Value, resource: &str, params: &[(&str, &str)]) -> Result<Value> {
    if input
        .get("mesh")
        .is_some_and(|mesh| !mesh.is_null() && !mesh.is_object())
    {
        return Err(err("Invalid mesh account transport"));
    }
    if input["mesh"].is_object() || input.get("token").is_some() {
        // A malformed or retired session fails through the existing account
        // transport. It must never fall back to an anonymous HTTP request.
        super::Api::new(input)?.get(
            &["Bluefin", "Catalog", resource],
            params
                .iter()
                .map(|(key, value)| (*key, (*value).to_owned()))
                .collect(),
        )
    } else {
        let origin = super::server(input)?;
        let url = origin
            .join(&format!("Bluefin/Catalog/{resource}"))
            .map_err(|_| err("Invalid public catalog URL"))?;
        read_catalog_response(url.as_str(), params, super::RESPONSE_MAX as u64 - 8192, 24)
    }
}

/// Searches the configured instance's typed metadata, including over an authorized paired link.
pub(super) fn hosted_search(input: &Value) -> Result<Value> {
    use bluefin_contract::public_catalog::{CatalogId, CatalogPage};

    let kind = text(input, "kind")?;
    let page = super::count(input, "page", 1, 100)?;
    if !matches!(kind, "movie" | "series") || page == 0 {
        return Err(err("Invalid hosted title search"));
    }
    let response = hosted_get(
        input,
        "Search",
        &[
            ("kind", kind),
            ("query", query(input)?),
            ("page", &page.to_string()),
        ],
    )?;
    let result: CatalogPage =
        serde_json::from_value(response).map_err(|_| err("Invalid hosted catalog page"))?;
    if result.results.len() > 100
        || result
            .next_page
            .is_some_and(|next| u64::from(next) != page + 1 || next > 100)
        || result.results.iter().any(|record| {
            !matches!(
                (kind, record.id),
                ("movie", CatalogId::TmdbMovie(1..)) | ("series", CatalogId::TmdbSeries(1..))
            ) || record.title.is_empty()
                || record.title.chars().count() > 256
        })
    {
        return Err(err("Unexpected hosted catalog page"));
    }
    serde_json::to_value(result).map_err(|_| err("Invalid hosted catalog page"))
}

/// Paired accounts use their instance's authenticated transport, including mesh.
/// Unpaired browsing may use an independently configured public HTTP origin.
pub(super) fn regional_access(input: &Value, offers: bool) -> Result<Value> {
    let mut params = Vec::new();
    let region = match input.get("country") {
        None | Some(Value::Null) => None,
        Some(Value::String(country))
            if country.len() == 2 && country.bytes().all(|c| c.is_ascii_alphabetic()) =>
        {
            Some(country.to_ascii_uppercase())
        }
        _ => return Err(err("Invalid catalog country")),
    };
    if let Some(country) = region.as_deref() {
        params.push(("country", country));
    }
    // Registry lookup also needs the title when its upstream countries are
    // reported on that title's public watch page.
    let identity = if offers
        || ["kind", "source", "id"]
            .iter()
            .any(|key| input.get(*key).is_some())
    {
        let kind = text(input, "kind")?;
        let source = text(input, "source")?;
        let id = text(input, "id")?;
        let valid = match (kind, source) {
            ("movie" | "series", "tmdb") => decimal(id, 1, 12) && !id.starts_with('0'),
            ("movie" | "series", "imdb") => imdb_id(id),
            (
                "artist" | "release" | "releaseGroup" | "recording" | "work" | "musicVideo",
                "musicbrainz",
            ) => uuid_id(id),
            _ => false,
        };
        if !valid {
            return Err(err("Invalid regional catalog identity"));
        }
        params.extend([("kind", kind), ("source", source), ("id", id)]);
        Some((kind, source, id))
    } else {
        None
    };
    let resource = if offers { "Offers" } else { "Providers" };
    let mut response = hosted_get(input, resource, &params)?;
    if response["schemaVersion"].as_u64() != Some(1) {
        return Err(err("Unsupported regional catalog response"));
    }
    if offers {
        let (kind, source, id) =
            identity.ok_or_else(|| err("Invalid regional catalog identity"))?;
        let response_ids = response["identity"]["ids"].as_array();
        let country_matches = match response.get("country") {
            None | Some(Value::Null) => region.is_none(),
            Some(Value::String(country)) => Some(country.as_str()) == region.as_deref(),
            _ => false,
        };
        if response["identity"]["kind"] != kind
            || response_ids.is_none_or(|ids| {
                ids.len() != 1 || ids[0]["source"] != source || ids[0]["id"] != id
            })
            || !country_matches
            || !response["offers"].is_array()
        {
            return Err(err("Unexpected regional catalog identity"));
        }
        let removed = {
            let rows = response["offers"]
                .as_array_mut()
                .ok_or_else(|| err("Invalid regional offers"))?;
            let previous = rows.len();
            rows.retain(|row| regional_offer_matches(row, kind, source, id, region.as_deref()));
            previous - rows.len()
        };
        if removed > 0 {
            // A valid envelope cannot attest to a different title or market in
            // one of its rows. Preserve valid rows and report rejected evidence.
            let observation = json!({
                "source":"client-validation","status":"invalidResponse",
                "observedAt":std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH).map_or(0, |value| value.as_secs()),
                "scope":if matches!(kind, "movie" | "series") {"regionalAvailability"} else {"linkedAccess"},
                "coverage":"partial","catalogUrl":null,"attributions":[]
            });
            if !response["sources"].is_array() {
                response["sources"] = json!([]);
            }
            if let Some(sources) = response["sources"].as_array_mut() {
                sources.push(observation);
            }
        }
    } else if !response["countries"].is_array() {
        return Err(err("Invalid regional catalog registry"));
    }
    Ok(response)
}

fn normalized_offer_id(kind: &str, source: &str, id: &str) -> Option<String> {
    if source.eq_ignore_ascii_case("tmdb") && matches!(kind, "movie" | "series") {
        let prefix = if kind == "movie" { "movie/" } else { "tv/" };
        let id = id.strip_prefix(prefix).unwrap_or(id);
        return (decimal(id, 1, 12) && !id.starts_with('0')).then(|| id.to_owned());
    }
    if source.eq_ignore_ascii_case("imdb") && matches!(kind, "movie" | "series") {
        return imdb_id(id).then(|| id.to_owned());
    }
    if (source.eq_ignore_ascii_case("musicbrainz")
        || source.eq_ignore_ascii_case("musicbrainz-release-group"))
        && matches!(
            kind,
            "artist" | "release" | "releaseGroup" | "recording" | "musicVideo" | "work"
        )
    {
        return (uuid_id(id) && id != "00000000-0000-0000-0000-000000000000")
            .then(|| id.to_ascii_lowercase());
    }
    None
}

fn unique_offer_id(identity: &Value, source: &str) -> Option<String> {
    let kind = identity["kind"].as_str()?;
    let ids = identity["ids"].as_array()?;
    if ids.is_empty() || ids.len() > 12 {
        return None;
    }
    let mut unique = None;
    for row in ids {
        if !row["source"].as_str()?.eq_ignore_ascii_case(source) {
            continue;
        }
        let id = normalized_offer_id(kind, source, row["id"].as_str()?)?;
        if unique.as_ref().is_some_and(|previous| previous != &id) {
            return None;
        }
        unique = Some(id);
    }
    unique
}

fn regional_offer_matches(
    row: &Value,
    kind: &str,
    source: &str,
    id: &str,
    country: Option<&str>,
) -> bool {
    let Some(expected) = normalized_offer_id(kind, source, id) else {
        return false;
    };
    let offered = &row["identity"];
    let identity_matches = if offered["kind"] == kind {
        unique_offer_id(offered, source).as_deref() == Some(expected.as_str())
    } else {
        kind == "releaseGroup"
            && source.eq_ignore_ascii_case("musicbrainz")
            && offered["kind"] == "release"
            && unique_offer_id(offered, "musicbrainz").is_some()
            && unique_offer_id(offered, "musicbrainz-release-group").as_deref()
                == Some(expected.as_str())
    };
    if !identity_matches {
        return false;
    }
    match (
        row.get("country"),
        row["evidence"]["regionVerified"].as_bool(),
    ) {
        (None | Some(Value::Null), Some(false)) => true,
        (Some(Value::String(region)), Some(true)) => {
            region.len() == 2
                && region.bytes().all(|byte| byte.is_ascii_uppercase())
                && country.is_none_or(|country| country == region)
        }
        _ => false,
    }
}

/// Public lookup runs on this instance, without a peer origin or account token.
pub(super) fn public_tv_search(input: &Value) -> Result<Value> {
    let term = query(input)?;
    let value = read_catalog("https://api.tvmaze.com/search/shows", &[("q", term)])?;
    let rows = value
        .as_array()
        .ok_or_else(|| err("Invalid public TV catalog response"))?;
    let mut seen = HashSet::new();
    let mut results: Vec<_> = rows
        .iter()
        .filter_map(public_tv_title)
        .filter(|title| title["id"].as_u64().is_some_and(|id| seen.insert(id)))
        .take(20)
        .collect();
    rank_public_titles(&mut results, term);
    Ok(json!({"results": results}))
}

fn wikidata(params: &[(&str, &str)]) -> Result<Value> {
    let mut query = vec![("format", "json"), ("formatversion", "2")];
    query.extend_from_slice(params);
    let value = read_catalog("https://www.wikidata.org/w/api.php", &query)?;
    if value.get("error").is_some() {
        return Err(err("Public film catalog is unavailable"));
    }
    Ok(value)
}

fn wikidata_id(value: &str) -> bool {
    value.len() <= 16
        && value.strip_prefix('Q').is_some_and(|digits| {
            !digits.is_empty()
                && !digits.starts_with('0')
                && digits.bytes().all(|digit| digit.is_ascii_digit())
        })
}

pub(super) fn public_film_search(input: &Value) -> Result<Value> {
    let term: String = query(input)?
        .chars()
        .map(|ch| if ch.is_alphanumeric() { ch } else { ' ' })
        .collect();
    let term = term.trim();
    if term.is_empty() {
        return Ok(json!({"results": []}));
    }
    let search = format!("{term} haswbstatement:P31=Q11424");
    let response = wikidata(&[
        ("action", "query"),
        ("list", "search"),
        ("srnamespace", "0"),
        ("srlimit", "12"),
        ("srprop", ""),
        ("srsearch", &search),
    ])?;
    let rows = response["query"]["search"]
        .as_array()
        .ok_or_else(|| err("Invalid public film search response"))?;
    let mut seen = HashSet::new();
    let ids: Vec<_> = rows
        .iter()
        .filter_map(|row| row["title"].as_str())
        .filter(|id| wikidata_id(id) && seen.insert(*id))
        .take(12)
        .collect();
    if ids.is_empty() {
        return Ok(json!({"results": []}));
    }
    let language = input["language"].as_str().unwrap_or("en");
    let language = language.split('-').next().unwrap_or("en");
    let language = if (2..=3).contains(&language.len())
        && language.bytes().all(|ch| ch.is_ascii_lowercase())
    {
        language
    } else {
        "en"
    };
    let languages = if language == "en" {
        "en".into()
    } else {
        format!("{language}|en")
    };
    let detail = wikidata(&[
        ("action", "wbgetentities"),
        ("ids", &ids.join("|")),
        ("props", "labels|descriptions|claims"),
        ("languages", &languages),
    ])?;
    let entities = detail["entities"]
        .as_object()
        .ok_or_else(|| err("Invalid public film catalog response"))?;
    let mut results: Vec<_> = ids
        .into_iter()
        .filter_map(|id| public_film_title(id, entities.get(id)?, language))
        .collect();
    rank_public_titles(&mut results, term);
    add_commons_artwork(&mut results);
    Ok(json!({"results": results}))
}

fn rank_public_titles(titles: &mut [Value], term: &str) {
    let query = bluefin_catalog::search::TitleQuery::new(term);
    titles.sort_by_cached_key(|row| {
        core::cmp::Reverse(query.score(row["title"].as_str().unwrap_or("")))
    });
}

fn film_release_year(claims: &Value) -> Option<&str> {
    claims["P577"]
        .as_array()?
        .iter()
        .filter(|row| row["rank"] != "deprecated" && row["mainsnak"]["snaktype"] == "value")
        .filter_map(|row| {
            let value = &row["mainsnak"]["datavalue"]["value"];
            if value["precision"].as_u64()? < 9 {
                return None;
            }
            let (year, _) = value["time"].as_str()?.strip_prefix('+')?.split_once('-')?;
            (decimal(year, 4, 4) && year != "0000").then_some(year)
        })
        .min()
}

fn public_film_title(id: &str, entity: &Value, language: &str) -> Option<Value> {
    if !wikidata_id(id) {
        return None;
    }
    let localized = |field: &str| {
        entity[field][language]["value"]
            .as_str()
            .or_else(|| entity[field]["en"]["value"].as_str())
    };
    let title = localized("labels")?.trim();
    if title.is_empty() || title.chars().count() > 256 || title.chars().any(char::is_control) {
        return None;
    }
    let description = localized("descriptions").map(|text| {
        text.chars()
            .filter(|ch| !ch.is_control())
            .take(180)
            .collect::<String>()
    });
    let claims = &entity["claims"];
    let artwork_file = ["P3383", "P18"].into_iter().find_map(|property| {
        claim_values(claims, property, commons_filename)
            .into_iter()
            .next()
    });
    Some(json!({
        "id": id,
        "title": title,
        "description": description,
        "year": film_release_year(claims),
        "artworkFile": artwork_file,
        "links": direct_provider_links(claims, true),
        "catalogIdentity": catalog_identity(claims,true,id),
        "imdbId": unique_claim(claims, "P345", imdb_id),
        "sourceUrl": format!("https://www.wikidata.org/wiki/{id}")
    }))
}

fn commons_filename(name: &str) -> bool {
    name.len() <= 224
        && !name
            .chars()
            .any(|ch| ch.is_control() || "|:/\\#<>[]{}".contains(ch))
        && name.rsplit_once('.').is_some_and(|(_, extension)| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "webp"
            )
        })
}

fn add_commons_artwork(titles: &mut [Value]) {
    let files = titles
        .iter()
        .filter_map(|title| title["artworkFile"].as_str())
        .map(|name| format!("File:{name}"))
        .collect::<Vec<_>>()
        .join("|");
    if files.is_empty() {
        return;
    }
    let Ok(response) = read_catalog(
        "https://commons.wikimedia.org/w/api.php",
        &[
            ("action", "query"),
            ("format", "json"),
            ("formatversion", "2"),
            ("prop", "imageinfo"),
            ("iiprop", "url|extmetadata"),
            ("iiurlwidth", "240"),
            (
                "iiextmetadatafilter",
                "Artist|LicenseShortName|LicenseUrl|Attribution",
            ),
            ("titles", &files),
        ],
    ) else {
        return;
    };
    let key = |name: &str| name.replace('_', " ").to_lowercase();
    let pages = response["query"]["pages"].as_array().into_iter().flatten();
    let artwork: HashMap<_, _> = pages.filter_map(|page| {
        let name = key(page["title"].as_str()?.strip_prefix("File:")?);
        let info = page["imageinfo"].as_array()?.first()?;
        let mut image = Url::parse(info["thumburl"].as_str()?).ok()?;
        if image.scheme() != "https" || !matches!(image.host_str(), Some("upload.wikimedia.org" | "thumb.wikimedia.org"))
            || image.port().is_some() || !image.username().is_empty() || image.password().is_some()
            || !image.path().starts_with("/wikipedia/commons/") { return None; }
        image.set_query(None);
        image.set_fragment(None);
        let source = info["descriptionurl"].as_str()?.strip_prefix("https://commons.wikimedia.org/wiki/File:")?;
        let metadata = &info["extmetadata"];
        let author = metadata["Attribution"]["value"].as_str().or_else(|| metadata["Artist"]["value"].as_str());
        let license = metadata["LicenseShortName"]["value"].as_str()?;
        let license_url = metadata["LicenseUrl"]["value"].as_str().filter(|url| {
            url.strip_prefix("https://creativecommons.org/licenses/").is_some_and(|path|
                ["1.0/", "2.0/", "3.0/", "4.0/"].iter().any(|version|
                    path == format!("by/{version}") || path == format!("by-sa/{version}")))
        });
        let credit = author.map(strip_markup).filter(|credit| !credit.is_empty());
        if !matches!(license, "Public domain" | "CC0") && (credit.is_none() || license_url.is_none()) { return None; }
        Some((name, json!({"image": image.as_str(),
            "url": format!("https://commons.wikimedia.org/wiki/File:{source}"),
            "author": credit.unwrap_or_else(|| license.to_owned()), "license": license, "licenseUrl": license_url})))
    }).collect();
    for title in titles {
        let Some(asset) = title["artworkFile"]
            .as_str()
            .and_then(|name| artwork.get(&key(name)))
        else {
            continue;
        };
        title["artwork"] = asset["image"].clone();
        title["artworkCredit"] = asset.clone();
    }
}

fn strip_markup(value: &str) -> String {
    let mut tag = false;
    value
        .chars()
        .filter(|ch| {
            match ch {
                '<' => tag = true,
                '>' => {
                    tag = false;
                    return false;
                }
                _ => {}
            }
            !tag && !ch.is_control()
        })
        .take(1800)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub(super) fn public_title_sources(input: &Value) -> Result<Value> {
    let id = text(input, "id")?;
    let kind = text(input, "kind")?;
    let mut links = Vec::new();
    let mut description = None;
    let mut credits = Vec::new();
    let mut series_imdb = None;
    let entity = match kind {
        "movie" if wikidata_id(id) => Some(id.to_owned()),
        "series" if decimal(id, 1, 12) => {
            if let Some(tv) = read_catalog(
                &format!("https://api.tvmaze.com/shows/{id}"),
                &[("embed", "cast")],
            )
            .ok()
            .filter(|tv| {
                tv["id"]
                    .as_u64()
                    .is_some_and(|value| value.to_string() == id)
            }) {
                links.extend(tv["officialSite"].as_str().and_then(official_provider_site));
                series_imdb = tv["externals"]["imdb"]
                    .as_str()
                    .filter(|id| imdb_id(id))
                    .map(str::to_owned);
                description = tv["summary"].as_str().map(strip_markup);
                credits.extend(tv["_embedded"]["cast"].as_array().into_iter().flatten().take(20).filter_map(|credit| {
                    Some(json!({"name": credit["person"]["name"].as_str()?, "role": credit["character"]["name"].as_str().unwrap_or("Cast")}))
                }));
            }
            find_wikidata_id("P8600", id).ok().flatten().or_else(|| {
                let imdb = series_imdb.as_deref()?;
                find_wikidata_id("P345", imdb).ok().flatten()
            })
        }
        _ => return Err(err("Invalid public title identity")),
    };
    let Some(entity) = entity else {
        return Ok(
            json!({"links": links, "imdbIds": [], "description": description, "credits": credits}),
        );
    };
    let response = match wikidata(&[
        ("action", "wbgetentities"),
        ("ids", &entity),
        ("props", "claims|descriptions"),
        ("languages", "en"),
    ]) {
        Ok(value) => value,
        Err(_) if kind == "series" => {
            return Ok(
                json!({"links": links, "imdbIds": [], "description": description, "credits": credits}),
            )
        }
        Err(error) => return Err(error),
    };
    let claims = &response["entities"][&entity]["claims"];
    if !claims.is_object() {
        return Err(err("Provider identities unavailable"));
    }
    if kind == "series"
        && !claim_values(claims, "P8600", |id| decimal(id, 1, 12)).contains(&id)
        && !series_imdb
            .as_deref()
            .is_some_and(|imdb| claim_values(claims, "P345", imdb_id).contains(&imdb))
    {
        return Err(err("Catalog identity did not match the requested series"));
    }
    links.extend(direct_provider_links(claims, kind == "movie"));
    let mut seen = HashSet::new();
    links.retain(|link| seen.insert(link["url"].as_str().unwrap_or_default().to_owned()));
    description = description.or_else(|| {
        response["entities"][&entity]["descriptions"]["en"]["value"]
            .as_str()
            .map(strip_markup)
    });
    let tmdb = unique_claim(
        claims,
        if kind == "movie" { "P4947" } else { "P4983" },
        |id| decimal(id, 1, 12) && !id.starts_with('0'),
    );
    let imdb = unique_claim(claims, "P345", imdb_id)
        .into_iter()
        .collect::<Vec<_>>();
    Ok(
        json!({"links": links, "imdbIds": imdb, "tmdbId": tmdb, "description": description, "credits": credits, "catalogIdentity": catalog_identity(claims,kind == "movie",&entity)}),
    )
}

fn catalog_identity(claims: &Value, movie: bool, wikidata: &str) -> Option<Value> {
    let property = if movie { "P4947" } else { "P4983" };
    let mut ids = Vec::new();
    if let Some(id) = unique_claim(claims, property, |id| {
        !id.starts_with('0') && decimal(id, 1, 12)
    }) {
        ids.push(json!({"source":"tmdb","id":id}));
    }
    if let Some(id) = unique_claim(claims, "P345", imdb_id) {
        ids.push(json!({"source":"imdb","id":id}));
    }
    if ids.is_empty() {
        return None;
    }
    ids.push(json!({"source":"wikidata","id":wikidata}));
    Some(json!({"kind":if movie {"movie"} else {"series"},"ids":ids}))
}

fn unique_claim<'a>(
    claims: &'a Value,
    property: &str,
    valid: impl Fn(&str) -> bool,
) -> Option<&'a str> {
    let values = claim_values(claims, property, valid);
    match values.as_slice() {
        [value] => Some(*value),
        _ => None,
    }
}

/// Artist photography is admitted only with a matching MusicBrainz identity and Commons credit.
pub(super) fn artist_artwork(mbid: &str, artist: &Value) -> Option<Value> {
    if !uuid_id(mbid) {
        return None;
    }
    let linked = artist["relations"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|relation| {
            if relation["type"] != "wikidata"
                || relation["direction"] != "forward"
                || relation["ended"].as_bool() == Some(true)
            {
                return None;
            }
            let value = relation["url"]["resource"].as_str()?;
            let id = value.strip_prefix("https://www.wikidata.org/wiki/")?;
            wikidata_id(id).then(|| id.to_owned())
        });
    let id = linked.or_else(|| find_wikidata_id("P434", mbid).ok().flatten())?;
    let response = wikidata(&[
        ("action", "wbgetentities"),
        ("ids", &id),
        ("props", "claims|descriptions"),
        ("languages", "en"),
    ])
    .ok()?;
    let entity = &response["entities"][&id];
    if !claim_values(&entity["claims"], "P434", uuid_id)
        .iter()
        .any(|value| value.eq_ignore_ascii_case(mbid))
    {
        return None;
    }
    let file = claim_values(&entity["claims"], "P18", commons_filename)
        .into_iter()
        .next();
    let mut value = json!({"artworkFile":file,"description":entity["descriptions"]["en"]["value"]});
    add_commons_artwork(std::slice::from_mut(&mut value));
    Some(value)
}

fn find_wikidata_id(property: &str, value: &str) -> Result<Option<String>> {
    let search = format!("haswbstatement:{property}={value}");
    let response = wikidata(&[
        ("action", "query"),
        ("list", "search"),
        ("srnamespace", "0"),
        ("srlimit", "3"),
        ("srprop", ""),
        ("srsearch", &search),
    ])?;
    let rows = response["query"]["search"]
        .as_array()
        .ok_or_else(|| err("Catalog identity unavailable"))?;
    let ids: HashSet<_> = rows
        .iter()
        .filter_map(|row| row["title"].as_str())
        .filter(|id| wikidata_id(id))
        .collect();
    Ok(if ids.len() == 1 {
        ids.into_iter().next().map(str::to_owned)
    } else {
        None
    })
}

fn claim_values<'a>(
    claims: &'a Value,
    property: &str,
    valid: impl Fn(&str) -> bool,
) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    claims[property]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["rank"] != "deprecated" && row["mainsnak"]["snaktype"] == "value")
        .filter_map(|row| row["mainsnak"]["datavalue"]["value"].as_str())
        .filter(|value| valid(value) && seen.insert(*value))
        .take(6)
        .collect()
}

fn decimal(value: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&value.len()) && value.bytes().all(|ch| ch.is_ascii_digit())
}
fn imdb_id(value: &str) -> bool {
    value
        .strip_prefix("tt")
        .is_some_and(|id| decimal(id, 7, 12))
}
fn uuid_id(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

fn official_provider_site(value: &str) -> Option<Value> {
    if value.len() > 512
        || !value.starts_with("https://")
        || value.contains("..")
        || !value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"./:_-".contains(&c))
    {
        return None;
    }
    let url = Url::parse(value).ok()?;
    if url.port().is_some() || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let path = url.path().trim_matches('/').split('/').collect::<Vec<_>>();
    let slug = |value: &str| {
        !value.is_empty()
            && value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
    };
    let (provider, player) = match (url.host_str()?, path.as_slice()) {
        ("www.netflix.com", [path @ ("title" | "watch"), id]) if decimal(id, 6, 8) => {
            ("Netflix", *path == "watch")
        }
        ("www.disneyplus.com", ["browse", entity])
            if entity
                .strip_prefix("entity-")
                .or_else(|| entity.strip_prefix("page-"))
                .is_some_and(uuid_id) =>
        {
            ("Disney+", false)
        }
        ("www.hulu.com", [path @ ("movie" | "series" | "watch"), entity])
            if entity
                .get(entity.len().saturating_sub(36)..)
                .is_some_and(uuid_id) =>
        {
            ("Hulu", *path == "watch")
        }
        ("www.paramountplus.com", ["shows" | "movies", name]) if slug(name) => {
            ("Paramount+", false)
        }
        ("www.peacocktv.com", ["stream-movies" | "stream-tv", name]) if slug(name) => {
            ("Peacock", false)
        }
        ("www.amazon.com", ["gp", "video", "detail", id])
            if id.starts_with('B') && id.len() == 10 && slug(id) =>
        {
            ("Prime Video", false)
        }
        ("www.hbomax.com", ["movie" | "show", id]) if uuid_id(id) => ("HBO Max", false),
        ("tubitv.com", ["movies" | "series", id, ..]) if decimal(id, 1, 12) && path.len() <= 3 => {
            ("Tubi", false)
        }
        ("www.espn.com", ["watch", "player", "_", "id", id]) if uuid_id(id) => ("ESPN", true),
        ("www.crunchyroll.com", [path @ ("series" | "watch"), id, ..])
            if id.len() == 9 && slug(id) && path.len() <= 3 =>
        {
            ("Crunchyroll", *path == "watch")
        }
        _ => return None,
    };
    Some(
        json!({"provider": provider, "url": url.as_str(), "kind": if player {"player"} else {"title"}}),
    )
}

fn direct_provider_links(claims: &Value, movie: bool) -> Vec<Value> {
    type Rule<'a> = (&'a str, &'a str, fn(&str) -> bool, &'a str, &'a str, bool);
    let rules: [Rule<'_>; 9] = [
        (
            "Netflix",
            "P1874",
            |id| decimal(id, 6, 8),
            if movie {
                "https://www.netflix.com/watch/"
            } else {
                "https://www.netflix.com/title/"
            },
            "",
            movie,
        ),
        (
            "Disney+",
            "P13902",
            |id| {
                id.strip_prefix("entity-")
                    .or_else(|| id.strip_prefix("page-"))
                    .is_some_and(uuid_id)
            },
            "https://www.disneyplus.com/browse/",
            "",
            false,
        ),
        (
            "Disney+",
            if movie { "P7595" } else { "P7596" },
            |id| id.len() == 12 && id.bytes().all(|c| c.is_ascii_alphanumeric()),
            if movie {
                "https://www.disneyplus.com/movies/wd/"
            } else {
                "https://www.disneyplus.com/series/wp/"
            },
            "",
            false,
        ),
        (
            "Hulu",
            if movie { "P6466" } else { "P6467" },
            uuid_id,
            if movie {
                "https://www.hulu.com/movie/"
            } else {
                "https://www.hulu.com/series/"
            },
            "",
            false,
        ),
        (
            "Paramount+",
            "P13147",
            |id| {
                (8..=80).contains(&id.len())
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            },
            "https://www.paramountplus.com/shows/video/",
            "/",
            true,
        ),
        (
            "Peacock",
            "P11815",
            |id| {
                id.split_once('/').is_some_and(|(kind, slug)| {
                    matches!(kind, "movies" | "tv")
                        && slug.split('-').all(|s| {
                            !s.is_empty()
                                && s.bytes()
                                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                        })
                        && slug.len() <= 200
                })
            },
            "https://www.peacocktv.com/stream-",
            "",
            false,
        ),
        (
            "Prime Video",
            "P8055",
            |id| {
                id.len() == 10
                    && id.starts_with('B')
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            },
            "https://www.amazon.com/gp/video/detail/",
            "",
            false,
        ),
        (
            "HBO Max",
            "P8298",
            |id| {
                id.split_once('/')
                    .is_some_and(|(kind, id)| matches!(kind, "movie" | "show") && uuid_id(id))
            },
            "https://www.hbomax.com/",
            "",
            false,
        ),
        (
            "Tubi",
            if movie { "P7760" } else { "P7761" },
            |id| !id.starts_with('0') && decimal(id, 1, 12),
            if movie {
                "https://tubitv.com/movies/"
            } else {
                "https://tubitv.com/series/"
            },
            "",
            false,
        ),
    ];
    let mut links: Vec<_> = rules
        .into_iter()
        .flat_map(|(provider, property, valid, prefix, suffix, player)| {
            claim_values(claims, property, valid)
                .into_iter()
                .filter(move |id| match property {
                    "P11815" => id.starts_with(if movie { "movies/" } else { "tv/" }),
                    "P8298" => id.starts_with(if movie { "movie/" } else { "show/" }),
                    _ => true,
                })
                .map(move |id| {
                    json!({"provider": provider,
            "url": format!("{prefix}{id}{suffix}"), "kind": if player {"player"} else {"title"}})
                })
        })
        .collect();
    links.extend(
        claim_values(claims, "P856", |_| true)
            .into_iter()
            .filter_map(official_provider_site),
    );
    let mut seen = HashSet::new();
    links.retain(|link| seen.insert(link["url"].as_str().unwrap_or_default().to_owned()));
    links
}

fn public_tv_title(row: &Value) -> Option<Value> {
    let show = row.get("show")?;
    let id = show["id"].as_u64().filter(|id| *id > 0)?;
    let title = show["name"].as_str()?.trim();
    if title.is_empty() || title.chars().count() > 256 || title.chars().any(char::is_control) {
        return None;
    }
    let year = show["premiered"]
        .as_str()
        .and_then(|date| date.get(..4))
        .filter(|year| year.bytes().all(|byte| byte.is_ascii_digit()));
    let artwork = show["image"]["medium"]
        .as_str()
        .filter(|value| value.len() <= 1024)
        .and_then(|value| Url::parse(value).ok())
        .filter(|url| {
            url.scheme() == "https"
                && url.host_str() == Some("static.tvmaze.com")
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none()
                && url.path().starts_with("/uploads/images/medium_portrait/")
                && url.query().is_none()
                && url.fragment().is_none()
        })
        .map(|url| url.to_string());
    Some(json!({
        "id": id,
        "title": title,
        "year": year,
        "imdbId": show["externals"]["imdb"].as_str().filter(|id| imdb_id(id)),
        "artwork": artwork,
        "description": show["summary"].as_str().map(strip_markup),
        "links": show["officialSite"].as_str().and_then(official_provider_site).into_iter().collect::<Vec<_>>(),
        "sourceUrl": format!("https://www.tvmaze.com/shows/{id}")
    }))
}

#[cfg(test)]
mod public_catalog_tests {
    use super::*;

    #[test]
    fn typed_tmdb_identity_uses_one_exact_claim_and_never_guesses_between_candidates() {
        let row = |value: &str| json!({"rank":"normal","mainsnak":{"snaktype":"value","datavalue":{"value":value}}});
        let claims = json!({"P4947":[row("278")],"P4983":[row("1396")]});
        assert_eq!(
            catalog_identity(&claims, true, "Q1").unwrap()["ids"][0]["id"],
            "278"
        );
        assert_eq!(
            catalog_identity(&claims, false, "Q1").unwrap()["kind"],
            "series"
        );
        let ambiguous = json!({"P4947":[row("278"),row("603")]});
        assert!(catalog_identity(&ambiguous, true, "Q1").is_none());
    }

    #[test]
    fn catalog_cross_references_never_choose_the_first_ambiguous_claim() {
        let row = |value: &str| {
            json!({"rank":"normal","mainsnak":{
            "snaktype":"value","datavalue":{"value":value}}})
        };
        let ambiguous = json!({"P4947":[row("278"),row("603")],
            "P345":[row("tt0111161"),row("tt0133093")]});
        assert!(unique_claim(&ambiguous, "P4947", |id| decimal(id, 1, 12)).is_none());
        assert!(unique_claim(&ambiguous, "P345", imdb_id).is_none());
        assert!(catalog_identity(&ambiguous, true, "Q1").is_none());
        let title = public_film_title(
            "Q1",
            &json!({
            "labels":{"en":{"value":"Fixture"}},"claims":ambiguous}),
            "en",
        )
        .unwrap();
        assert!(title["imdbId"].is_null());
        assert!(title["catalogIdentity"].is_null());

        let distinct = json!({"P4947":[row("278"),row("278")],"P345":[row("tt0111161")]});
        let identity = catalog_identity(&distinct, true, "Q1").unwrap();
        assert_eq!(
            identity["ids"],
            json!([
            {"source":"tmdb","id":"278"},{"source":"imdb","id":"tt0111161"},
            {"source":"wikidata","id":"Q1"}])
        );

        let imdb_only = json!({"P4947":[row("278"),row("603")],"P345":[row("tt0111161")]});
        let identity = catalog_identity(&imdb_only, true, "Q1").unwrap();
        assert_eq!(
            identity["ids"][0],
            json!({"source":"imdb","id":"tt0111161"})
        );
        assert!(!identity["ids"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id["source"] == "tmdb"));
    }

    #[test]
    fn public_title_uses_the_provider_identity_and_rejects_unknown_artwork_origins() {
        let result = public_tv_title(&json!({"show": {"id": 47, "name": "A Stage",
            "url": "https://example.test/title", "premiered": "2025-04-01",
            "image": {"medium": "https://example.test/poster.jpg"}}}))
        .unwrap();
        assert_eq!(result["sourceUrl"], "https://www.tvmaze.com/shows/47");
        assert_eq!(result["year"], "2025");
        assert_eq!(result["artwork"], Value::Null);
        assert!(public_tv_title(&json!({"show": {"id": 0, "name": "Invalid"}})).is_none());
    }

    #[test]
    fn public_film_title_uses_a_typed_identity_and_localizes_metadata() {
        let entity = json!({
            "labels": {"en": {"value": "Example"}, "fr": {"value": "Exemple"}},
            "descriptions": {"en": {"value": "1982 film"}},
            "claims": {"P577": [
                {"rank":"deprecated","mainsnak":{"snaktype":"value","datavalue":{"value":{"time":"+1950-01-01T00:00:00Z","precision":11}}}},
                {"rank":"normal","mainsnak":{"snaktype":"value","datavalue":{"value":{"time":"+1982-01-01T00:00:00Z","precision":11}}}}
            ]},
            "sourceUrl": "https://unrelated.test/title"
        });
        let title = public_film_title("Q184843", &entity, "fr").unwrap();
        assert_eq!(title["title"], "Exemple");
        assert_eq!(title["description"], "1982 film");
        assert_eq!(title["year"], "1982");
        assert_eq!(title["sourceUrl"], "https://www.wikidata.org/wiki/Q184843");
        assert!(public_film_title("Q184843/extra", &entity, "fr").is_none());
    }

    #[test]
    fn tvmaze_supplies_the_exact_official_provider_with_the_result() {
        let result = public_tv_title(&json!({"show": {"id": 47, "name": "Series", "summary": "<p>The premise.</p>",
            "officialSite": "https://www.netflix.com/title/80057281",
            "image": {"medium": "https://static.tvmaze.com/uploads/images/medium_portrait/2/47.png"}}})).unwrap();
        assert_eq!(result["description"], "The premise.");
        assert_eq!(
            result["links"][0]["url"],
            "https://www.netflix.com/title/80057281"
        );
        assert!(result["artwork"].as_str().unwrap().ends_with("/47.png"));
        assert!(
            official_provider_site("https://www.netflix.com/title/80057281/redirect").is_none()
        );
    }

    #[test]
    fn title_links_use_first_party_targets_for_exact_typed_ids() {
        let claims = json!({
            "P1874":[{"rank":"normal","mainsnak":{"snaktype":"value","datavalue":{"value":"80234304"}}}],
            "P6466":[{"rank":"normal","mainsnak":{"snaktype":"value","datavalue":{"value":"e47078f3-1c0e-49a8-9da9-c571a7a20fec"}}}],
            "P11815":[{"rank":"normal","mainsnak":{"snaktype":"value","datavalue":{"value":"movies/psych-3-this-is-gus"}}}],
            "P13147":[{"rank":"deprecated","mainsnak":{"snaktype":"value","datavalue":{"value":"WwH_xKtpmHlHq2_4qrlBjfFDKIsgeI0e"}}}],
            "P8298":[{"rank":"normal","mainsnak":{"snaktype":"value","datavalue":{"value":"movie/../../unrelated.test"}}}],
            "P9586":[{"rank":"normal","mainsnak":{"snaktype":"value","datavalue":{"value":"unused"}}}]
        });
        let movies = direct_provider_links(&claims, true);
        assert_eq!(movies.len(), 3);
        assert_eq!(movies[0]["url"], "https://www.netflix.com/watch/80234304");
        assert_eq!(movies[0]["kind"], "player");
        assert_eq!(
            movies[1]["url"],
            "https://www.hulu.com/movie/e47078f3-1c0e-49a8-9da9-c571a7a20fec"
        );
        assert_eq!(
            movies[2]["url"],
            "https://www.peacocktv.com/stream-movies/psych-3-this-is-gus"
        );
        let shows = direct_provider_links(&claims, false);
        assert_eq!(shows.len(), 1);
        assert_eq!(shows[0]["url"], "https://www.netflix.com/title/80234304");
        assert_eq!(shows[0]["kind"], "title");
    }

    fn catalog_http_fixture(response: Value) -> (String, std::thread::JoinHandle<String>) {
        use std::io::Write;
        use std::net::TcpListener;
        use std::time::Instant;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let worker = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "Catalog request did not arrive");
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("Catalog fixture could not accept: {error}"),
                }
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 2048];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let count = stream.read(&mut chunk).unwrap();
                assert!(count > 0 && request.len() + count <= 16_384);
                request.extend_from_slice(&chunk[..count]);
            }
            let body = serde_json::to_vec(&response).unwrap();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            stream.write_all(&body).unwrap();
            String::from_utf8(request).unwrap()
        });
        (origin, worker)
    }

    #[test]
    fn paired_regional_offers_use_the_account_transport_and_validate_the_identity() {
        let expected = json!({"schemaVersion":1,
            "identity":{"kind":"movie","ids":[{"source":"imdb","id":"tt1234567"}]},
            "country":"US","offers":[]});
        let (server, request) = catalog_http_fixture(expected.clone());
        let actual = regional_access(
            &json!({
                "server":server,"allowLocalHttp":true,"token":"catalog-fixture-token",
                "deviceId":"catalog-fixture","kind":"movie","source":"imdb",
                "id":"tt1234567","country":"us"
            }),
            true,
        )
        .unwrap();
        assert_eq!(actual, expected);
        let request = request.join().unwrap();
        let first_line = request.lines().next().unwrap();
        assert!(first_line.starts_with("GET /Bluefin/Catalog/Offers?"));
        for part in ["country=US", "kind=movie", "source=imdb", "id=tt1234567"] {
            assert!(first_line.contains(part), "{first_line}");
        }
        let headers = request.to_ascii_lowercase();
        assert!(headers.contains("authorization: mediabrowser "));
        assert!(headers.contains("token=\"catalog-fixture-token\""));
        assert!(headers.contains("deviceid=\"catalog-fixture\""));
    }

    #[test]
    fn hosted_title_search_uses_account_transport_and_validates_result_kind() {
        for returned_kind in ["tmdbSeries", "tmdbMovie"] {
            let response = json!({"results":[{"id":{"kind":returned_kind,"value":72},"title":"Look Around You","year":2002,"credits":[]}],"nextPage":null});
            let (server, request) = catalog_http_fixture(response);
            let result = hosted_search(&json!({
                "server":server,"allowLocalHttp":true,"token":"catalog-fixture-token",
                "kind":"series","query":"Look Around You","page":1
            }));
            let request = request.join().unwrap();
            assert!(request.starts_with("GET /Bluefin/Catalog/Search?"));
            assert!(request
                .to_ascii_lowercase()
                .contains("authorization: mediabrowser "));
            if returned_kind == "tmdbSeries" {
                assert_eq!(result.unwrap()["results"][0]["year"], 2002);
            } else {
                assert_eq!(result.unwrap_err(), "Unexpected hosted catalog page");
            }
        }
    }

    #[test]
    fn anonymous_provider_registry_does_not_attach_an_account_header() {
        let (server, request) = catalog_http_fixture(json!({"schemaVersion":1,"countries":[]}));
        let result = regional_access(
            &json!({"server":server,"allowLocalHttp":true,"mesh":null}),
            false,
        )
        .unwrap();
        assert_eq!(result["countries"], json!([]));
        let request = request.join().unwrap();
        assert!(request.starts_with("GET /Bluefin/Catalog/Providers HTTP/1.1"));
        assert!(!request.to_ascii_lowercase().contains("\r\nauthorization:"));
    }

    #[test]
    fn paired_regional_offers_reject_a_different_returned_identity() {
        let (server, request) = catalog_http_fixture(json!({"schemaVersion":1,
            "identity":{"kind":"movie","ids":[{"source":"imdb","id":"tt7654321"}]},
            "country":"US","offers":[]}));
        let result = regional_access(
            &json!({
                "server":server,"allowLocalHttp":true,"token":"catalog-fixture-token",
                "kind":"movie","source":"imdb","id":"tt1234567","country":"US"
            }),
            true,
        );
        assert_eq!(result.unwrap_err(), "Unexpected regional catalog identity");
        request.join().unwrap();
    }

    #[test]
    fn paired_all_regions_preserves_an_unspecified_country() {
        for country in [None, Some(Value::Null)] {
            let expected = json!({"schemaVersion":1,
                "identity":{"kind":"movie","ids":[{"source":"tmdb","id":"278"}]},
                "country":null,"offers":[]});
            let (server, request) = catalog_http_fixture(expected.clone());
            let mut input = json!({"server":server,"allowLocalHttp":true,
                "token":"catalog-fixture-token","kind":"movie","source":"tmdb","id":"278"});
            if let Some(country) = country {
                input["country"] = country;
            }
            assert_eq!(regional_access(&input, true).unwrap(), expected);
            let request = request.join().unwrap();
            assert!(!request.lines().next().unwrap().contains("country="));
            assert!(request
                .to_ascii_lowercase()
                .contains("authorization: mediabrowser "));
        }
    }

    #[test]
    fn malformed_country_never_becomes_an_all_regions_request() {
        for country in [
            json!(""),
            json!("US/GB"),
            json!(5),
            json!(false),
            json!({}),
            json!(["US"]),
        ] {
            let result = regional_access(
                &json!({"server":"invalid origin",
                "country":country,"kind":"movie","source":"tmdb","id":"278"}),
                true,
            );
            assert_eq!(result.unwrap_err(), "Invalid catalog country");
        }
        let (server, request) = catalog_http_fixture(json!({"schemaVersion":1,
            "identity":{"kind":"movie","ids":[{"source":"tmdb","id":"278"}]},
            "country":5,"offers":[]}));
        let result = regional_access(
            &json!({"server":server,"allowLocalHttp":true,
            "token":"catalog-fixture-token","kind":"movie","source":"tmdb","id":"278"}),
            true,
        );
        assert_eq!(result.unwrap_err(), "Unexpected regional catalog identity");
        request.join().unwrap();
    }

    #[test]
    fn paired_country_registry_retains_the_exact_title_context() {
        let (server, request) = catalog_http_fixture(json!({"schemaVersion":1,"countries":[]}));
        regional_access(
            &json!({"server":server,"allowLocalHttp":true,
            "token":"catalog-fixture-token","kind":"movie","source":"tmdb","id":"278"}),
            false,
        )
        .unwrap();
        let request = request.join().unwrap();
        let path = request.lines().next().unwrap();
        assert!(path.starts_with("GET /Bluefin/Catalog/Providers?"));
        for part in ["kind=movie", "source=tmdb", "id=278"] {
            assert!(path.contains(part), "{path}");
        }
        assert!(!path.contains("country="));
        assert!(request
            .to_ascii_lowercase()
            .contains("authorization: mediabrowser "));
    }

    #[test]
    fn hosted_offer_rows_must_match_the_title_and_country_independently() {
        let row = |label: &str, kind: &str, id: &str, country: Value, verified: bool| {
            json!({
                "id":label,"identity":{"kind":kind,"ids":[{"source":"tmdb","id":id}]},
                "country":country,"evidence":{"regionVerified":verified}
            })
        };
        let valid = row("valid", "movie", "movie/278", json!("US"), true);
        let unknown = row("unknown", "movie", "278", Value::Null, false);
        let (server, request) = catalog_http_fixture(json!({"schemaVersion":1,
            "identity":{"kind":"movie","ids":[{"source":"tmdb","id":"278"}]},
            "country":"US","sources":[],"offers":[valid.clone(),unknown.clone(),
                row("other-title","movie","603",json!("US"),true),
                row("other-kind","series","278",json!("US"),true),
                row("other-country","movie","278",json!("GB"),true),
                row("false-proof","movie","278",Value::Null,true),
                row("unverified-country","movie","278",json!("US"),false)]}));
        let result = regional_access(&json!({"server":server,"allowLocalHttp":true,
            "token":"catalog-fixture-token","kind":"movie","source":"tmdb","id":"278","country":"US"}), true).unwrap();
        request.join().unwrap();
        assert_eq!(result["offers"], json!([valid, unknown]));
        assert_eq!(result["sources"][0]["status"], "invalidResponse");
        assert_eq!(result["sources"][0]["coverage"], "partial");

        let foreign = row("gb", "movie", "278", json!("GB"), true);
        assert!(regional_offer_matches(
            &foreign, "movie", "tmdb", "278", None
        ));
        assert!(!regional_offer_matches(
            &foreign,
            "movie",
            "tmdb",
            "278",
            Some("US")
        ));
        let mut conflicting = row("conflicting", "movie", "278", json!("US"), true);
        conflicting["identity"]["ids"]
            .as_array_mut()
            .unwrap()
            .push(json!({"source":"TMDB","id":"603"}));
        assert!(!regional_offer_matches(
            &conflicting,
            "movie",
            "tmdb",
            "278",
            Some("US")
        ));
    }

    #[test]
    fn selected_music_region_retains_unknown_links_and_proven_release_editions() {
        let group = "11111111-1111-4111-8111-111111111111";
        let release = "22222222-2222-4222-8222-222222222222";
        let edition = json!({"id":"edition","identity":{"kind":"release","ids":[
            {"source":"musicbrainz","id":release},{"source":"musicbrainz-release-group","id":group}]},
            "country":null,"evidence":{"regionVerified":false}});
        assert!(regional_offer_matches(
            &edition,
            "releaseGroup",
            "musicbrainz",
            group,
            Some("GB")
        ));
        let mut other = edition.clone();
        other["identity"]["ids"][1]["id"] = json!("33333333-3333-4333-8333-333333333333");
        assert!(!regional_offer_matches(
            &other,
            "releaseGroup",
            "musicbrainz",
            group,
            Some("GB")
        ));
        other = edition.clone();
        other["identity"]["ids"].as_array_mut().unwrap().pop();
        assert!(!regional_offer_matches(
            &other,
            "releaseGroup",
            "musicbrainz",
            group,
            Some("GB")
        ));
        other = edition.clone();
        other["identity"]["ids"][0]["id"] = json!("00000000-0000-0000-0000-000000000000");
        assert!(!regional_offer_matches(
            &other,
            "releaseGroup",
            "musicbrainz",
            group,
            Some("GB")
        ));
        other = edition.clone();
        other["country"] = json!("US");
        other["evidence"]["regionVerified"] = json!(true);
        assert!(!regional_offer_matches(
            &other,
            "releaseGroup",
            "musicbrainz",
            group,
            Some("GB")
        ));
        assert_eq!(edition["identity"]["kind"], "release");
        assert!(edition["country"].is_null());
    }

    #[test]
    fn malformed_mesh_is_rejected_before_selecting_an_http_route() {
        for mesh in [json!("invalid"), json!([]), json!(0), json!(true)] {
            // The deliberately invalid origin also proves transport selection
            // cannot run first, even when an otherwise valid token is present.
            let result = regional_access(
                &json!({
                    "server":"not an HTTP origin", "token":"catalog-fixture-token", "mesh":mesh
                }),
                false,
            );
            assert_eq!(result.unwrap_err(), "Invalid mesh account transport");
        }
    }
}
