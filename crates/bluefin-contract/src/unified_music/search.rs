use super::*;

#[derive(Default)]
pub(super) struct SearchIndex {
    documents: Vec<Document>,
    postings: BTreeMap<String, Vec<usize>>,
    prefixes: BTreeMap<String, Vec<usize>>,
}
struct Document {
    title: String,
    artists: String,
    album: String,
    genres: String,
    all: String,
    live: bool,
}
pub(super) fn normalize(text: &str) -> String {
    let folded: String = text
        .chars()
        .filter_map(|c| {
            let code = super::search_unicode::fold(c as u32);
            if code == 0 {
                return None;
            }
            char::from_u32(code).map(|c| if c.is_alphanumeric() { c } else { ' ' })
        })
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}
// Preserve ordinary words in titles. Infer a recording edition only from an
// explicit annotation or a separated edition suffix, before punctuation is folded.
fn live_edition_label(value: &str) -> bool {
    let mut words = value.split_whitespace();
    if !words
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("live"))
    {
        return false;
    }
    let Some(label) = words.next() else {
        return true;
    };
    if ["at", "from", "in", "on"]
        .iter()
        .any(|word| label.eq_ignore_ascii_case(word))
    {
        return words.next().is_some();
    }
    ["version", "recording", "performance", "session"]
        .iter()
        .any(|word| label.eq_ignore_ascii_case(word))
        || (label.len() == 4
            && label.bytes().all(|byte| byte.is_ascii_digit())
            && label
                .parse::<u16>()
                .is_ok_and(|year| (1000..=3000).contains(&year)))
}
fn title_has_live_edition(title: &str) -> bool {
    for (open, close) in [('(', ')'), ('[', ']')] {
        let mut rest = title;
        while let Some((_, suffix)) = rest.split_once(open) {
            let Some((edition, after)) = suffix.split_once(close) else {
                break;
            };
            if live_edition_label(edition) {
                return true;
            }
            rest = after;
        }
    }
    for (offset, character) in title.char_indices() {
        if !matches!(character, '-' | '–' | '—') {
            continue;
        }
        let before = &title[..offset];
        let after = &title[offset + character.len_utf8()..];
        if before.chars().next_back().is_some_and(char::is_whitespace)
            && after.chars().next().is_some_and(char::is_whitespace)
            && live_edition_label(after)
        {
            return true;
        }
    }
    false
}
impl SearchIndex {
    pub(super) fn build(entities: &[Entity]) -> Self {
        let mut index = Self::default();
        for (i, entity) in entities.iter().enumerate() {
            let title = normalize(&entity.title);
            let artists = normalize(&entity.artists.join(" "));
            let album = normalize(entity.album.as_deref().unwrap_or(""));
            let genres = normalize(&entity.genres.join(" "));
            let variant = normalize(entity.variant.as_deref().unwrap_or(""));
            let all = format!("{title} {artists} {album} {genres} {variant}");
            let live = variant.split_whitespace().any(|v| v == "live")
                || title_has_live_edition(&entity.title);
            for gram in super::search_unicode::trigrams(&all)
                .into_iter()
                .collect::<BTreeSet<_>>()
            {
                index.postings.entry(gram).or_default().push(i);
            }
            let mut prefixes = BTreeSet::new();
            for word in all.split_whitespace() {
                for n in 1..=2 {
                    prefixes.insert(word.chars().take(n).collect::<String>());
                }
            }
            for prefix in prefixes {
                index.prefixes.entry(prefix).or_default().push(i);
            }
            index.documents.push(Document {
                title,
                artists,
                album,
                genres,
                all,
                live,
            });
        }
        index
    }
    fn candidates(&self, terms: &[String], count: usize) -> Vec<usize> {
        let mut lists: Vec<&[usize]> = Vec::new();
        for term in terms {
            if term.chars().count() < 3 {
                let Some(list) = self.prefixes.get(term) else {
                    return Vec::new();
                };
                lists.push(list);
            } else {
                for gram in super::search_unicode::trigrams(term)
                    .into_iter()
                    .collect::<BTreeSet<_>>()
                {
                    let Some(list) = self.postings.get(&gram) else {
                        return Vec::new();
                    };
                    lists.push(list);
                }
            }
        }
        if lists.is_empty() {
            return (0..count).collect();
        }
        lists.sort_by_key(|list| list.len());
        let rarest = lists[0];
        rarest
            .iter()
            .copied()
            .filter(|id| lists[1..].iter().all(|list| list.binary_search(id).is_ok()))
            .collect()
    }
}

#[derive(Default)]
struct Constraints {
    artist: Vec<String>,
    album: Vec<String>,
    genre: Vec<String>,
    year_min: Option<u16>,
    year_max: Option<u16>,
    explicit: Option<bool>,
    exclude_live: bool,
    impossible: bool,
}
impl Constraints {
    fn year_min(&mut self, n: u16) {
        self.year_min = Some(self.year_min.map_or(n, |old| old.max(n)));
    }
    fn year_max(&mut self, n: u16) {
        self.year_max = Some(self.year_max.map_or(n, |old| old.min(n)));
    }
    fn explicit(&mut self, n: bool) {
        if self.explicit.is_some_and(|old| old != n) {
            self.impossible = true;
        }
        self.explicit = Some(n);
    }
    fn impossible(&self) -> bool {
        self.impossible || matches!((self.year_min,self.year_max),(Some(a),Some(b)) if a > b)
    }
    fn accepts(&self, entity: &Entity, document: &Document, explicit: Option<bool>) -> bool {
        !self.impossible()
            && self.artist.iter().all(|v| document.artists.contains(v))
            && self.album.iter().all(|v| document.album.contains(v))
            && self.genre.iter().all(|v| document.genres.contains(v))
            && self
                .year_min
                .is_none_or(|min| entity.year.is_some_and(|year| year >= min))
            && self
                .year_max
                .is_none_or(|max| entity.year.is_some_and(|year| year <= max))
            && self.explicit.is_none_or(|wanted| explicit == Some(wanted))
            && !(self.exclude_live && document.live)
    }
}
fn year(value: &str) -> Result<u16> {
    value
        .parse::<u16>()
        .ok()
        .filter(|n| (1000..=3000).contains(n))
        .ok_or("Invalid search year.")
}
fn bool_value(value: &str) -> Result<bool> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err("Invalid explicit search filter."),
    }
}
/// Tokenization supports quoted explicit filters without a regular expression or
/// interpretation engine. Unsupported syntax remains ordinary literal text.
fn tokens(query: &str) -> Result<Vec<String>> {
    let mut result = Vec::new();
    let mut token = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for c in query.chars() {
        if escaped {
            token.push(c);
            escaped = false;
            continue;
        }
        if quoted && c == '\\' {
            escaped = true;
            continue;
        }
        if c == '"' {
            quoted = !quoted;
            continue;
        }
        if c.is_whitespace() && !quoted {
            if !token.is_empty() {
                result.push(std::mem::take(&mut token));
            }
        } else {
            token.push(c);
        }
    }
    if quoted || escaped {
        return Err("Close the quoted search filter.");
    }
    if !token.is_empty() {
        result.push(token);
    }
    if result.len() > 64 {
        return Err("Too many search terms.");
    }
    Ok(result)
}
fn explicit_query(query: &str) -> Result<(Constraints, String)> {
    let mut filters = Constraints::default();
    let tokens = tokens(query)?;
    let mut free = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let token = &tokens[i];
        let lower = token.to_lowercase();
        if lower == "-live" {
            filters.exclude_live = true;
            i += 1;
            continue;
        }
        if matches!(lower.as_str(), "without" | "exclude" | "excluding" | "not")
            && tokens
                .get(i + 1)
                .is_some_and(|v| v.eq_ignore_ascii_case("live"))
        {
            filters.exclude_live = true;
            i += 2;
            if tokens.get(i).is_some_and(|v| {
                matches!(
                    v.to_lowercase().as_str(),
                    "versions" | "recordings" | "tracks"
                )
            }) {
                i += 1;
            }
            continue;
        }
        if let Some((key, value)) = lower.split_once(':') {
            match key {
                "artist" | "album" | "genre" => {
                    let value = normalize(value);
                    if value.is_empty() {
                        return Err("A search filter needs a value.");
                    }
                    match key {
                        "artist" => filters.artist.push(value),
                        "album" => filters.album.push(value),
                        _ => filters.genre.push(value),
                    }
                    i += 1;
                    continue;
                }
                "year" => {
                    if let Some((min, max)) = value.split_once("..") {
                        filters.year_min(year(min)?);
                        filters.year_max(year(max)?);
                    } else {
                        let n = year(value)?;
                        filters.year_min(n);
                        filters.year_max(n);
                    }
                    i += 1;
                    continue;
                }
                "after" => {
                    filters.year_min(year(value)?.saturating_add(1));
                    i += 1;
                    continue;
                }
                "before" => {
                    filters.year_max(year(value)?.saturating_sub(1));
                    i += 1;
                    continue;
                }
                "explicit" => {
                    filters.explicit(bool_value(value)?);
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }
        free.push(token.clone());
        i += 1;
    }
    Ok((filters, free.join(" ")))
}
fn apply_intent(filters: &mut Constraints, intent: &Intent) -> Result<()> {
    for (value, max) in [
        (&intent.terms, 512),
        (&intent.artist, 256),
        (&intent.album, 256),
        (&intent.genre, 128),
    ] {
        if value.as_ref().is_some_and(|s| !label(s, max, true)) {
            return Err("Interpreted search field is invalid or too long.");
        }
    }
    if intent.year_min.is_some_and(|n| !(1000..=3000).contains(&n))
        || intent.year_max.is_some_and(|n| !(1000..=3000).contains(&n))
        || matches!((intent.year_min,intent.year_max),(Some(a),Some(b)) if a > b)
    {
        return Err("Interpreted search year range is invalid.");
    }
    // AI intent can only add constraints; explicit query constraints survive.
    if let Some(min) = intent.year_min {
        filters.year_min(min);
    }
    if let Some(max) = intent.year_max {
        filters.year_max(max);
    }
    if let Some(explicit) = intent.explicit {
        filters.explicit(explicit);
    }
    filters.exclude_live |= intent.exclude_live.unwrap_or(false);
    for (value, destination) in [
        (&intent.artist, &mut filters.artist),
        (&intent.album, &mut filters.album),
        (&intent.genre, &mut filters.genre),
    ] {
        if let Some(value) = value {
            let normalized = normalize(value);
            if !normalized.is_empty() {
                destination.push(normalized);
            }
        }
    }
    Ok(())
}

pub(super) fn run(index: &LibraryIndex, request: &SearchRequest) -> Result<SearchResponse> {
    check_page(request.limit, request.offset)?;
    if !label(&request.query, 1024, true) {
        return Err("Search query exceeds 1024 bytes or contains invalid controls.");
    }
    let (mut filters, free) = explicit_query(&request.query)?;
    let text = if let Some(intent) = &request.intent {
        apply_intent(&mut filters, intent)?;
        intent.terms.as_deref().unwrap_or("")
    } else {
        &free
    };
    let normalized = normalize(text);
    let mut terms: Vec<_> = normalized.split_whitespace().map(str::to_owned).collect();
    terms.sort();
    terms.dedup();
    if terms.len() > 32 {
        return Err("Too many search terms.");
    }
    let mut matches = Vec::new();
    if !filters.impossible() {
        for i in index.search.candidates(&terms, index.entities.len()) {
            let entity = &index.entities[i];
            let document = &index.search.documents[i];
            let verified = terms.iter().all(|term| {
                if term.chars().count() < 3 {
                    document
                        .all
                        .split_whitespace()
                        .any(|word| word.starts_with(term))
                } else {
                    document.all.contains(term)
                }
            });
            if !verified || !filters.accepts(entity, document, index.explicit[i]) {
                continue;
            }
            let mut score: u32 = 0;
            if !normalized.is_empty() {
                if document.title == normalized {
                    score += 1000;
                } else if document.title.starts_with(&normalized) {
                    score += 500;
                } else if document.title.contains(&normalized) {
                    score += 250;
                }
                for term in &terms {
                    if document.title.contains(term) {
                        score += 40;
                    }
                    if document.artists.contains(term) {
                        score += 30;
                    }
                    if document.album.contains(term) {
                        score += 20;
                    }
                    if document.genres.contains(term) {
                        score += 10;
                    }
                }
            }
            matches.push((i, score));
        }
    }
    matches.sort_by(|(a, sa), (b, sb)| {
        sb.cmp(sa)
            .then_with(|| index.entities[*a].id.cmp(&index.entities[*b].id))
    });
    let total = matches.len();
    let natural = request.query.split_whitespace().count() >= 3;
    Ok(SearchResponse {
        items: matches
            .into_iter()
            .skip(request.offset)
            .take(request.limit)
            .map(|(i, _)| index.entities[i].clone())
            .collect(),
        total,
        has_more: request.offset.saturating_add(request.limit) < total,
        needs_interpretation: request.intent.is_none() && total == 0 && natural,
        interpreted: request.intent.is_some(),
    })
}
