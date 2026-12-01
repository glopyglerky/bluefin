# Public ESPN normalization fixtures

These are minimal projections of successful public responses observed on 2026-11-29. Retained field values are unchanged. They exercise identity, timestamps, empty/error distinction, response limits, and rejection of unapproved provider artwork URLs. They do not assert that a later live feed remains reachable.

| Fixture | Public source | Original response SHA-256 |
| --- | --- | --- |
| `espn-nhl-scoreboard.json` | <https://site.api.espn.com/apis/site/v2/sports/hockey/nhl/scoreboard?dates=20261129> | `cb7ba1657874169c7338b50163f92a695c66e6de9da4a0669b4330f7f0392285` |
| `espn-nhl-teams.json` | <https://site.api.espn.com/apis/site/v2/sports/hockey/nhl/teams?limit=100> | `f380823451ea0cdf0fd46b37735196220e3a92c70e49700f55f1c874f5dcf807` |

Tests make no live provider requests. Transport tests use a loopback server with the same Rust HTTP client and byte limits; production origin and paths remain fixed.

## Game details and standings

These additional projections retain the exact reported completed game (14 paired stats, 320 plays), scheduled game (11 comparisons, no plays), and two NHL conference tables. Their original public responses were captured on 2026-11-29. Unrelated article, video, betting and player-profile fields are excluded.

| Fixture | Public source | Original response SHA-256 |
| --- | --- | --- |
| espn-nhl-completed-summary.json | <https://site.api.espn.com/apis/site/v2/sports/hockey/nhl/summary?event=401892810> | 04e5ede3935c9d86705356cfa61541db587f98fc1e0ecf9c4bc0961b2ef51cd3 |
| espn-nhl-scheduled-summary.json | <https://site.api.espn.com/apis/site/v2/sports/hockey/nhl/summary?event=401892824> | 7a75797468321d617e4705cc381a853faf24c863ab6c44d14b39bbd21f0b6f9f |
| espn-nhl-standings.json | <https://site.api.espn.com/apis/v2/sports/hockey/nhl/standings> | becf6a76d0fed300964d3a6b343e97b8d8f5bc0d5b1b728b72ea0cad73b0014a |

Standings have no league slug. The fixed endpoints were checked on 2026-11-29 and expose these league UID prefixes: NHL s:70~l:90, NFL s:20~l:28, NBA s:40~l:46, MLB s:1~l:10, WNBA s:40~l:59, EPL s:600~l:700 and MLS s:600~l:770. Group suffixes do not change league identity.

## Exact broadcast and game-state projections

The following bounded projections were observed on 2026-11-29. Provider values
are unchanged; unrelated artwork, betting, articles and video were omitted.
They retain declared broadcast medium/region, exact play IDs, grouped baseball
statistics and explicitly supplied runner objects. Reported broadcast region
is not proof of territorial rights. A radio listing provides no stream grant.
Synthetic rejection cases modify copies of these fixtures and do not claim
live provider execution.

| Fixture | Primary source | Original SHA-256 |
| --- | --- | --- |
| espn-nhl-state-summary.json | <https://site.api.espn.com/apis/site/v2/sports/hockey/nhl/summary?event=401892810> | 8afecb2821af3cdc7ffa49e1da2a4a0243983770367ac6e53103c65289867b70 |
| espn-nba-state-summary.json | <https://site.api.espn.com/apis/site/v2/sports/basketball/nba/summary?event=401910046> | 5a3cf51631dbdd44b609ab66f174495765a0e8d0321924afb8521452d2e9cd45 |
| espn-mlb-state-summary.json | <https://site.api.espn.com/apis/site/v2/sports/baseball/mlb/summary?event=401907965> | c352955599aea59fefeca6e99753fe4f99f37cc7d10ab66a110323c510d6fa02 |
| espn-epl-state-summary.json | <https://site.api.espn.com/apis/site/v2/sports/soccer/eng.1/summary?event=401879227> | 4f3221faf579795cfee49eec9b6fd35f519b643550224a8078fe86781f731111 |
