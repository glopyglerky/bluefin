use super::*;

type IsrcIdentityKey = (String, String, Vec<String>, String, Option<bool>);
type IdentityProjection = (Vec<Entity>, Vec<Option<bool>>, Vec<Conflict>);

struct Components {
    parent: Vec<usize>,
}
impl Components {
    fn root(&mut self, n: usize) -> usize {
        let mut root = n;
        while self.parent[root] != root {
            root = self.parent[root];
        }
        let mut cursor = n;
        while self.parent[cursor] != cursor {
            let next = self.parent[cursor];
            self.parent[cursor] = root;
            cursor = next;
        }
        root
    }
    fn join(&mut self, a: usize, b: usize) {
        let a = self.root(a);
        let b = self.root(b);
        if a != b {
            self.parent[b.max(a)] = a.min(b);
        }
    }
}

fn automatic(namespace: Namespace) -> bool {
    namespace != Namespace::MusicbrainzReleaseGroup
}
fn versions(value: &Observation) -> String {
    // Explicit edition metadata and title are both checked; no stripping of
    // "(live)", remaster years, deluxe labels or punctuation is permitted.
    value
        .version
        .as_ref()
        .map(|s| identity_text(s))
        .unwrap_or_default()
}
fn isrc_key(value: &Observation) -> Option<IsrcIdentityKey> {
    if value.kind != Kind::Track || value.artists.is_empty() {
        return None;
    }
    Some((
        value.isrc.clone()?,
        identity_text(&value.title),
        artist_keys(&value.artists),
        versions(value),
        value.explicit,
    ))
}

fn component_conflict(values: &[&Observation]) -> Option<&'static str> {
    let mut namespaces: BTreeMap<Namespace, BTreeSet<&str>> = BTreeMap::new();
    for value in values {
        for id in &value.identities {
            namespaces.entry(id.namespace).or_default().insert(&id.id);
        }
    }
    if namespaces.values().any(|ids| ids.len() > 1) {
        return Some(
            "Strong identities disagree across this connected component. Sources remain separate.",
        );
    }
    if values.len() < 2 {
        return None;
    }
    let kind = values[0].kind;
    // Missing fields never erase a contradiction elsewhere in the component.
    let titles: BTreeSet<_> = values.iter().map(|v| identity_text(&v.title)).collect();
    let artists: BTreeSet<_> = values
        .iter()
        .filter(|v| !v.artists.is_empty())
        .map(|v| artist_keys(&v.artists))
        .collect();
    let versions: BTreeSet<_> = values.iter().map(|v| versions(v)).collect();
    let explicit: BTreeSet<_> = values.iter().filter_map(|v| v.explicit).collect();
    let isrcs: BTreeSet<_> = values.iter().filter_map(|v| v.isrc.as_deref()).collect();
    let durations: Vec<_> = values.iter().filter_map(|v| v.duration_ms).collect();
    if titles.len() > 1
        || artists.len() > 1
        || versions.len() > 1
        || explicit.len() > 1
        || isrcs.len() > 1
        || (!durations.is_empty()
            && durations.iter().max().unwrap() - durations.iter().min().unwrap() > 2000)
    {
        return Some(
            "Recording or edition metadata conflicts. Live, remastered, clean and other variants remain separate.",
        );
    }
    if kind == Kind::Album {
        let years: BTreeSet<_> = values.iter().filter_map(|v| v.year).collect();
        if years.len() > 1 {
            return Some("Album editions have different release years and remain separate.");
        }
    }
    None
}

pub(super) fn project(observations: &[Observation]) -> Result<IdentityProjection> {
    let mut components = Components {
        parent: (0..observations.len()).collect(),
    };
    let mut anchors: BTreeMap<(Kind, Namespace, &str), usize> = BTreeMap::new();
    for (i, value) in observations.iter().enumerate() {
        if value.kind == Kind::Playlist {
            continue;
        }
        for identity in &value.identities {
            if automatic(identity.namespace) {
                let key = (value.kind, identity.namespace, identity.id.as_str());
                if let Some(previous) = anchors.insert(key, i) {
                    components.join(previous, i);
                }
            }
        }
    }
    // ISRC edges use compatible metadata and nearby durations. Whole-component
    // validation below rejects chains whose endpoints contradict one another.
    let mut isrcs: BTreeMap<_, Vec<usize>> = BTreeMap::new();
    for (i, value) in observations.iter().enumerate() {
        if let Some(key) = isrc_key(value) {
            isrcs.entry(key).or_default().push(i);
        }
    }
    for indices in isrcs.values_mut() {
        indices.sort_by_key(|&i| (observations[i].duration_ms, i));
        for pair in indices.windows(2) {
            let left = observations[pair[0]].duration_ms;
            let right = observations[pair[1]].duration_ms;
            if matches!((left, right), (None, None))
                || matches!((left,right), (Some(a), Some(b)) if a.abs_diff(b) <= 2000)
            {
                components.join(pair[0], pair[1]);
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..observations.len() {
        groups.entry(components.root(i)).or_default().push(i);
    }
    let mut conflicts = Vec::new();
    let mut projected = Vec::new();
    for indices in groups.values() {
        let values: Vec<_> = indices.iter().map(|&i| &observations[i]).collect();
        if let Some(reason) = component_conflict(&values) {
            conflicts.push(Conflict {
                reason: reason.into(),
                sources: values.iter().map(|v| v.source.clone()).collect(),
            });
            for value in values {
                projected.push(entity(&[value], true)?);
            }
        } else {
            projected.push(entity(&values, false)?);
        }
    }
    projected.sort_by(|a, b| a.0.id.cmp(&b.0.id));
    if projected
        .windows(2)
        .any(|pair| pair[0].0.id == pair[1].0.id)
    {
        return Err("Library identity collision; no source observations were changed.");
    }
    // Names and release groups are review evidence only. No fuzzy union is made.
    let mut names: BTreeMap<_, Vec<Source>> = BTreeMap::new();
    let mut families: BTreeMap<&str, Vec<Source>> = BTreeMap::new();
    for value in observations {
        if value.kind != Kind::Playlist {
            names
                .entry((
                    value.kind,
                    identity_text(&value.title),
                    artist_keys(&value.artists),
                ))
                .or_default()
                .push(value.source.clone());
        }
        for identity in &value.identities {
            if identity.namespace == Namespace::MusicbrainzReleaseGroup {
                families
                    .entry(&identity.id)
                    .or_default()
                    .push(value.source.clone());
            }
        }
    }
    let owner: BTreeMap<_, _> = projected
        .iter()
        .flat_map(|(entity, _)| {
            entity
                .sources
                .iter()
                .map(move |source| ((entity.kind, source.clone()), entity.id.as_str()))
        })
        .collect();
    for ((kind, _, _), mut sources) in names {
        let owners: BTreeSet<_> = sources
            .iter()
            .filter_map(|source| owner.get(&(kind, source.clone())))
            .collect();
        if sources.len() > 1 && owners.len() > 1 {
            sources.sort();
            sources.dedup();
            conflicts.push(Conflict { reason: "Matching names need review; names alone do not establish recording or edition identity.".into(), sources });
        }
    }
    for (_, mut sources) in families {
        let owners: BTreeSet<_> = sources
            .iter()
            .filter_map(|source| owner.get(&(Kind::Album, source.clone())))
            .collect();
        if sources.len() > 1 && owners.len() > 1 {
            sources.sort();
            sources.dedup();
            conflicts.push(Conflict { reason: "These releases share an album family. Separate releases and editions are preserved.".into(), sources });
        }
    }
    for conflict in &mut conflicts {
        conflict.sources.sort();
        conflict.sources.dedup();
    }
    conflicts.sort_by(|a, b| (&a.sources, &a.reason).cmp(&(&b.sources, &b.reason)));
    conflicts.dedup();
    Ok((
        projected.iter().map(|(e, _)| e.clone()).collect(),
        projected.into_iter().map(|(_, v)| v).collect(),
        conflicts,
    ))
}

fn entity(values: &[&Observation], conflict: bool) -> Result<(Entity, Option<bool>)> {
    let first = values[0]; // Observations have already been sorted by full source identity.
    let anchors: BTreeSet<_> = values
        .iter()
        .flat_map(|v| v.identities.iter())
        .filter(|i| automatic(i.namespace))
        .map(|i| (i.namespace, i.id.as_str()))
        .collect();
    let anchor = if !conflict && !anchors.is_empty() {
        serde_json::to_vec(&(first.kind, anchors)).map_err(|_| "Invalid library anchors.")?
    } else {
        serde_json::to_vec(&(first.kind, &first.source)).map_err(|_| "Invalid source identity.")?
    };
    let id = format!("music-{}", digest(&anchor));
    let mut sources: Vec<_> = values.iter().map(|v| v.source.clone()).collect();
    sources.sort();
    sources.dedup();
    let genres = values
        .iter()
        .flat_map(|v| v.genres.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let artists = values
        .iter()
        .find(|v| !v.artists.is_empty())
        .map(|v| v.artists.clone())
        .unwrap_or_default();
    let album = values.iter().find_map(|v| v.album.clone());
    let year = values.iter().find_map(|v| v.year);
    let explicit = values.iter().find_map(|v| v.explicit);
    let variant = first.version.clone();
    Ok((
        Entity {
            id,
            kind: first.kind,
            title: first.title.clone(),
            artists,
            album,
            year,
            genres,
            sources,
            available: values.iter().any(|v| v.available),
            variant,
        },
        explicit,
    ))
}

#[cfg(test)]
mod tests {
    use super::Components;
    #[test]
    fn adversarial_component_chain_is_iterative_and_compressed() {
        let mut components = Components {
            parent: (0usize..10_000).map(|n| n.saturating_sub(1)).collect(),
        };
        assert_eq!(components.root(9_999), 0);
        assert!(components.parent.iter().all(|n| *n == 0));
    }
}
