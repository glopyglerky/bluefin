# Sports event evidence and game state

The portable sports adapter exposes the seven implemented ESPN competition keys: NHL, NFL, NBA, MLB, WNBA, EPL and MLS. The competition_capabilities() registry records the available scoreboard, details and standings adapters; play-by-play is available only when the provider supplies it. Unknown competitions have no capability record. These records describe implementation, not a data redistribution license.

## Exact event and broadcaster evidence

An event detail can include capability, coverage and progression.state. Older payloads can omit them. The coverage.event identity repeats the exact provider, competition, game, home-team and away-team identities. The parser checks them against the requested event and the provider header before emitting any new evidence.

The coverage.sourceUrl is the fixed provider summary endpoint for that event. The observedAt value is the adapter's retrieval time. At most 32 broadcaster offers come from that event header. Each offer preserves the provider's station, medium, reported market, reported country and language when present. Its source link is the canonical ESPN event page; it is never an extracted media URL.

Every provider listing has these values:

| Field | Value | Meaning |
| --- | --- | --- |
| territory | unverified | A provider's reported region does not prove a territorial license. |
| carriage | providerListing | The provider listed this station for the event. |
| entitlement | unknown | Account access has not been checked. |
| playback | sourceOnly | Open the event's source page; this record does not authorize playback. |

The capability's dataAuthorization value, operatorEvidenceRequired, and terms link preserve the separate need to establish permitted provider-data use. A successful public request is not permission to redistribute data or play a broadcast. The provider's current terms are published at <https://disneytermsofuse.com/english/>.

Connected guide results remain ahead of external listings in the existing account flow. Their new coverage records identify the current visible guide item and channel, but retain eventMatch: unverified, territory: unverified, and entitlement: requiresPlaybackCheck. Name/time matching is not an exact event match.

ConnectedCoverageEvidence and assess_connected_coverage specify the additional facts needed to suggest the ordinary connected playback flow: exact event and account generation, matching explicit country, a recognized medium, a current channel, evidence observed within five minutes, unexpired entitlement, and a supported playback capability. The assessment contains no URL, token or grant. Even a positive result requires a fresh plan from the connected source. The existing guide does not manufacture these missing facts.

## Provider-derived state

The progression.state record contains the actual sport and phase, optional exact possession-team identity, the last normalized provider play, up to six selected paired statistics, and optional baseball state. No puck, ball or player coordinates are inferred.

- Possession is emitted only during a live event when exactly one selected team is marked by the provider.
- Plays use the exact event's bounded history. Soccer key events and ordinary plays are supported; an absent optional key-event array does not erase ordinary plays.
- Latest-play text is bounded to 2,048 UTF-8 bytes and rejects control characters.
- MLB grouped statistics keep their provider group identity. Baseball inning, half, count, outs and runner state refer to the exact last emitted play.
- Missing, null or invalid base occupancy stays absent. An explicit false remains false.
- Existing NFL position and drive normalization remains in place. A marker is not shown for sports without real positional data.

The optional APNs gameState projection uses the same normalized state. It requires a non-stale exact event whose retrieval time is no more than 120 seconds old, never in the future. It carries the sport, optional period/clock, selected-team abbreviation, at most 140 Unicode scalars of latest-play text, and bounded baseball state. It includes no account identifier, stream, entitlement or synthesized position. Existing registration, update, cancellation and push-to-start authority is unchanged.

## Evidence and qualification

The small primary-provider fixtures in crates/bluefin-catalog/src/sports/fixtures preserve observed NHL, NBA, MLB and EPL fields. The adjacent README records full-response and projection hashes. The recorded games are completed games; tests that alter status or possession are explicitly synthetic negative/normalization cases.

Focused source tests cover exact event/team identity, radio versus television listings, unknown region/rights, bounded offers, real soccer plays, MLB grouped metrics/counts, unknown runners, possession ambiguity, connected-evidence expiry/account checks, authenticated adapter reuse, and exact APNs payload bounds. These tests require execution through the normal qualification lane. Source review and formatting are not test results.

Live provider freshness, licensed regional carriage, legitimate radio playback, background push delivery and actual device animation remain acceptance checks against configured sources and current packages. Unsupported competitions or missing licensed streams must stay explicit rather than being advertised as covered.
