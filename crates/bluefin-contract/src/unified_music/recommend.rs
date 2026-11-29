use super::search::normalize;
use super::*;

pub(super) fn run(index: &LibraryIndex, request: &RecommendRequest) -> Result<RecommendResponse> {
    if request.limit == 0 || request.limit > 50 || request.signals.len() > MAX_OBSERVATIONS {
        return Err("Recommendation limit or signal count is invalid.");
    }
    let by_id: BTreeMap<_, _> = index
        .entities
        .iter()
        .enumerate()
        .map(|(i, e)| (e.id.as_str(), i))
        .collect();
    let mut seen = BTreeSet::new();
    let mut ignored_signal_ids = BTreeSet::new();
    let mut artist_affinity: BTreeMap<String, u64> = BTreeMap::new();
    let mut album_affinity: BTreeMap<String, u64> = BTreeMap::new();
    let mut genre_affinity: BTreeMap<String, u64> = BTreeMap::new();
    let mut direct: BTreeMap<usize, (bool, u32, Option<u32>)> = BTreeMap::new();
    for signal in &request.signals {
        if signal.id.is_empty()
            || signal.id.len() > 128
            || signal.id.chars().any(char::is_control)
            || !seen.insert(signal.id.as_str())
            || signal.selected_count > 1_000_000
            || signal
                .last_selected_day
                .is_some_and(|day| day > request.now_day)
        {
            return Err("Invalid or duplicate local recommendation signal.");
        }
        let Some(&i) = by_id.get(signal.id.as_str()) else {
            ignored_signal_ids.insert(signal.id.clone());
            continue;
        };
        if signal.selected_count == 0 && !signal.liked {
            continue;
        }
        let entity = &index.entities[i];
        // These are explicit local selections/likes, never an inferred play count.
        let weight = u64::from(signal.selected_count.min(64)) + if signal.liked { 64 } else { 0 };
        if entity.kind == Kind::Artist {
            *artist_affinity.entry(normalize(&entity.title)).or_default() += weight;
        } else {
            for artist in &entity.artists {
                *artist_affinity.entry(normalize(artist)).or_default() += weight;
            }
        }
        if entity.kind == Kind::Album {
            *album_affinity.entry(normalize(&entity.title)).or_default() += weight;
        } else if let Some(album) = &entity.album {
            *album_affinity.entry(normalize(album)).or_default() += weight;
        }
        for genre in &entity.genres {
            *genre_affinity.entry(normalize(genre)).or_default() += weight;
        }
        direct.insert(
            i,
            (
                signal.liked,
                signal.selected_count,
                signal.last_selected_day,
            ),
        );
    }
    let mut candidates = Vec::new();
    for (i, entity) in index.entities.iter().enumerate() {
        if entity.kind != Kind::Track || !entity.available {
            continue;
        }
        let artists: Vec<_> = entity.artists.iter().map(|s| normalize(s)).collect();
        let artist = artists
            .iter()
            .map(|a| artist_affinity.get(a).copied().unwrap_or(0))
            .max()
            .unwrap_or(0);
        let album_key = entity.album.as_deref().map(normalize).unwrap_or_default();
        let album = album_affinity.get(&album_key).copied().unwrap_or(0);
        let genre = entity
            .genres
            .iter()
            .map(|g| genre_affinity.get(&normalize(g)).copied().unwrap_or(0))
            .max()
            .unwrap_or(0);
        let mut score = artist
            .saturating_mul(6)
            .saturating_add(album.saturating_mul(3))
            .saturating_add(genre);
        if let Some((liked, selections, last)) = direct.get(&i) {
            if *liked {
                score = score.saturating_add(48);
            }
            score = score.saturating_sub(u64::from((*selections).min(32)));
            if last.is_some_and(|day| request.now_day.saturating_sub(day) < 7) {
                score = score.saturating_sub(32);
            }
        }
        if score == 0 {
            continue;
        }
        let reason = if artist > 0 {
            "Related to artists you selected or liked"
        } else if album > 0 {
            "Related to albums you selected or liked"
        } else if genre > 0 {
            "Related to genres in your local selections and likes"
        } else if direct.get(&i).is_some_and(|(liked, _, _)| *liked) {
            "You liked this song"
        } else {
            "From your local selections"
        };
        candidates.push((i, score, artists, album_key, reason));
    }
    let mut artists_chosen: BTreeMap<String, u64> = BTreeMap::new();
    let mut albums_chosen: BTreeMap<String, u64> = BTreeMap::new();
    let mut items = Vec::new();
    let mut reasons = Vec::new();
    while items.len() < request.limit && !candidates.is_empty() {
        let best = candidates
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| {
                let adjusted = |candidate: &(usize, u64, Vec<String>, String, &str)| {
                    let artist_penalty = candidate
                        .2
                        .iter()
                        .map(|key| artists_chosen.get(key).copied().unwrap_or(0))
                        .max()
                        .unwrap_or(0);
                    let album_penalty = albums_chosen.get(&candidate.3).copied().unwrap_or(0);
                    // Integer division favors variety without hiding a small library.
                    candidate.1 / (1 + artist_penalty * 2 + album_penalty * 2)
                };
                adjusted(a)
                    .cmp(&adjusted(b))
                    .then_with(|| index.entities[b.0].id.cmp(&index.entities[a.0].id))
            })
            .map(|(i, _)| i)
            .unwrap();
        let (i, _, artists, album, reason) = candidates.swap_remove(best);
        for artist in artists {
            *artists_chosen.entry(artist).or_default() += 1;
        }
        if !album.is_empty() {
            *albums_chosen.entry(album).or_default() += 1;
        }
        let entity = index.entities[i].clone();
        reasons.push(RecommendationReason {
            id: entity.id.clone(),
            reason: reason.into(),
        });
        items.push(entity);
    }
    Ok(RecommendResponse {
        items,
        reasons,
        ignored_signal_ids: ignored_signal_ids.into_iter().collect(),
    })
}
