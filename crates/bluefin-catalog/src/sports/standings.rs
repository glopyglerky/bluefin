//! Public standings retain provider ranks and statistics without guessing them.
use super::*;
use super::{Standing, Standings, StandingsGroup};
use alloc::collections::BTreeMap;

#[derive(Deserialize)]
struct Node {
    uid: Option<String>,
    id: String,
    name: String,
    standings: Option<Rankings>,
    children: Option<Vec<Node>>,
}
#[derive(Deserialize)]
struct Rankings {
    entries: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    team: ProviderTeam,
    stats: Vec<Stat>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stat {
    name: String,
    display_value: Option<String>,
    value: Option<f64>,
}

fn league_identity(league: &str) -> Option<&'static str> {
    // Provider league identifiers observed on each fixed standings endpoint.
    match league {
        "nhl" => Some("s:70~l:90"),
        "nfl" => Some("s:20~l:28"),
        "nba" => Some("s:40~l:46"),
        "mlb" => Some("s:1~l:10"),
        "wnba" => Some("s:40~l:59"),
        "epl" => Some("s:600~l:700"),
        "mls" => Some("s:600~l:770"),
        _ => None,
    }
}
fn matches_identity(uid: &str, expected: &str) -> bool {
    uid == expected
        || uid
            .strip_prefix(expected)
            .and_then(|tail| tail.strip_prefix("~g:"))
            .is_some_and(valid_id)
}
fn exact_rank(value: f64) -> Option<i32> {
    (value.is_finite() && value >= i32::MIN as f64 && value <= i32::MAX as f64)
        .then_some(value as i32)
        .filter(|rank| f64::from(*rank) == value)
}

pub(super) fn parse(bytes: &[u8], league: &str, now: u64) -> Result<Feed<Standings>> {
    if bytes.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(err("Public sports response is too large"));
    }
    let expected = league_identity(league).ok_or_else(|| err("Unsupported sports league"))?;
    let root: Node =
        serde_json::from_slice(bytes).map_err(|_| err("Invalid public sports response"))?;
    if !root
        .uid
        .as_deref()
        .is_some_and(|uid| matches_identity(uid, expected))
    {
        return Err(err("Public sports response identifies a different league"));
    }
    let mut groups = Vec::new();
    let mut seen = BTreeSet::new();
    collect(root, expected, 0, &mut groups, &mut seen)?;
    Ok(Feed {
        schema: 1,
        provider: "ESPN".into(),
        fetched_at: utc_timestamp(now)?,
        stale: false,
        league: league.into(),
        data: Standings { groups },
    })
}

fn collect(
    node: Node,
    expected: &str,
    depth: usize,
    groups: &mut Vec<StandingsGroup>,
    seen_groups: &mut BTreeSet<String>,
) -> Result<()> {
    if depth > 8
        || node
            .uid
            .as_deref()
            .is_some_and(|uid| !matches_identity(uid, expected))
    {
        return Err(err("Invalid public sports standings hierarchy"));
    }
    if let Some(rankings) = node.standings {
        let mut seen_teams = BTreeSet::new();
        let entries = rankings
            .entries
            .into_iter()
            .take(100)
            .filter_map(|entry| {
                let team = entry.team;
                if !valid_id(&team.id)
                    || team.display_name.is_empty()
                    || !seen_teams.insert(team.id.clone())
                {
                    return None;
                }
                let rank = entry
                    .stats
                    .iter()
                    .find(|stat| matches!(stat.name.as_str(), "rank" | "playoffSeed"))
                    .and_then(|stat| stat.value)
                    .and_then(exact_rank);
                let mut stats = BTreeMap::new();
                for stat in entry.stats.into_iter().take(60) {
                    if let Some(value) = stat.display_value {
                        stats.entry(stat.name).or_insert(value);
                    }
                }
                let logo = team.public_logo();
                Some(Standing {
                    team: Team {
                        id: team.id,
                        name: team.display_name,
                        short_name: team.short_display_name,
                        abbreviation: team.abbreviation,
                        logo,
                        color: None,
                    },
                    rank,
                    stats,
                })
            })
            .collect::<Vec<_>>();
        if !entries.is_empty() && seen_groups.insert(node.id.clone()) {
            if groups.len() >= 20 {
                return Err(err("Public sports standings have too many groups"));
            }
            groups.push(StandingsGroup {
                id: node.id,
                name: node.name,
                entries,
            });
        }
    } else {
        for child in node.children.unwrap_or_default().into_iter().take(20) {
            collect(child, expected, depth + 1, groups, seen_groups)?;
        }
    }
    Ok(())
}
