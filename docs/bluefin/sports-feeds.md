# Sports feeds and artwork

Bluefin exposes authenticated scoreboards, event details, team statistics, play-by-play and standings from ESPN's public primary feeds. Account favorites remain in the existing Sports preferences record; the existing compare-and-swap version and If-Match rules still apply. A follow selector such as espn:nhl:129 distinguishes league-specific team IDs. It grants no playback, recording or subscription rights.

## Routes and data

All routes require an ordinary authenticated account. API keys are refused. Reading public sports information does not require Live TV permission; the existing local broadcast route still does.

| Route | Result |
| --- | --- |
| GET /sports/api/v1/scoreboard?league=nhl&date=YYYY-MM-DD | events array for the requested calendar day |
| GET /sports/api/v1/events/{league}/{id} | one event with statistics and plays when supplied |
| GET /sports/api/v1/standings/{league} | provider groups and standings |
| GET /sports/api/v1/logos/{id} | authenticated same-origin PNG team artwork |

Feed envelopes contain schema: 1, provider: "ESPN", fetchedAt (ISO8601), stale, league and events, event or groups. Event scores and play scores are strings. Missing optional values are null; missing standings stat keys stay absent. Rank comes from an explicit provider rank/seed, never the array index. Ordinary provider group names are retained instead of inventing divisions. Event dates are normalized to ISO8601 UTC with seconds.

The seven league keys are nhl, nfl, nba, mlb, wnba, epl and mls. Their fixed primary paths are hockey/nhl, football/nfl, basketball/nba, baseball/mlb, basketball/wnba, soccer/eng.1 and soccer/usa.1. Client-supplied URLs are never accepted. Calendar dates must be real YYYY-MM-DD dates in 1900–2199; event IDs are at most twenty ASCII digits.

NHL plays use the provider's plays array. NFL plays combine previous/current drives and scoring plays by actual play ID, so scoring summaries mark existing plays instead of duplicating them. Team statistics match the provider's exact team IDs; an absent opposing value remains null rather than zero. No predictions, fabricated examples or external private-reference URLs are added to production responses.

## Bounds, freshness and artwork

The provider client uses HTTPS, fixed ESPN origins, no redirects, a two-second connection timeout and a six-second request deadline. JSON bodies are limited to 4 MiB before parsing. Scoreboard/event caches refresh after thirty seconds; standings after five minutes. A provider failure may serve the preceding public snapshot for at most thirty minutes with stale: true and its original fetchedAt. Without a usable snapshot the route reports unavailability.

The public feed cache is bounded to 48 entries and 16 MiB. Per-key fetch gates coalesce simultaneous refreshes; there are at most four active JSON requests. No account identity, favorites, library data or media hashes are stored in this cache. Feed HTTP responses are no-store.

Only HTTPS PNG URLs under a.espncdn.com/i/teamlogos/ supplied by a normalized primary feed enter the artwork registry. The client receives an opaque same-origin logo path, not the upstream URL. The registry is bounded to 1,024 entries and 1 MiB; the artwork byte cache to 256 entries and 16 MiB. Six queued artwork fetches may run at once independently of scoreboard requests. Each image is capped at 1 MiB, must declare PNG, and must have a PNG header with dimensions no larger than 2,048×2,048. Cached artwork still passes normal account authentication before serving. Unknown, unregistered IDs never trigger a network request.

## Qualification and compatibility

This is a Bluefin-only extension. Jellyfin routes, the local broadcast authority boundary and Sports preference CAS behavior are unchanged.

Focused tests cover fixed-origin/date/event input validation, same-origin logo admission, bounded caches, missing values, exact team matching, NFL play deduplication, genuine standings groups/ranks, API-key rejection and ordinary-account access without Live TV entitlement. An opt-in qualification starts the real authenticated Axum router on a loopback HTTP listener and requests all seven leagues, NHL/NFL event details and a real proxied team logo from the fixed primary provider. It uses disposable local accounts and no production media.

Primary sources used for feed schema qualification:

- https://site.api.espn.com/apis/site/v2/sports/hockey/nhl/scoreboard?dates=20261125
- https://site.api.espn.com/apis/site/v2/sports/hockey/nhl/summary?event=401892781
- https://site.api.espn.com/apis/site/v2/sports/football/nfl/summary?event=401873081
- https://site.api.espn.com/apis/v2/sports/hockey/nhl/standings

## Public scores and iPhone Live Activities

The standalone catalog normalizes the same seven competitions. A public request identifies the selection by league, game ID and home and away team IDs. The public detail response ignores broadcaster names supplied by the caller. Viewing, radio and commentary availability require event-specific territory, entitlement and playback evidence. A guide hit alone is a listing, and Bluefin labels it accordingly.

On iPhone, users can track a live game while using Bluefin. In Sports Following, an optional switch lets Bluefin find live games for followed teams while the app is foregrounded. The app uses one tracked game at a time. Scores, game state and the available football position come from the selected feed. A stale result is labeled as the last available score. iOS chooses how to present multiple activities alongside music. On iOS 18 or later, users can separately opt in to starting followed games while Bluefin is suspended.

Background updates for a tracked game are opt-in and independent of music controls. The public service is disabled by default. The operator must have verified written authorization for polling and serving the selected sports data through Live Activities before enabling it. Public access to the source and the operator switch are separate from a license. Review the current [Disney terms covering ESPN](https://disneytermsofuse.com/english/) when using the existing ESPN adapter. Keep additional competitions gated on their own provider rights and data coverage.

| Setting | Required value |
| --- | --- |
| `BLUEFIN_SPORTS_ACTIVITY_ESPN_AUTHORIZED` | `1` only after verified sports data authorization |
| `BLUEFIN_SPORTS_ACTIVITY_APNS_ENV` | `sandbox` or `production`, matching the signed iPhone build |
| `BLUEFIN_SPORTS_ACTIVITY_APNS_TEAM_ID` | Apple Developer Team ID |
| `BLUEFIN_SPORTS_ACTIVITY_APNS_KEY_ID` | APNs key ID authorized for this app |
| `BLUEFIN_SPORTS_ACTIVITY_APNS_KEY_FILE` | Private PKCS#8 .p8 file held by the operator |

The app requires the configured public catalog HTTPS origin, an App ID and provisioning profile with Push Notifications capability, the matching signed `aps-environment` entitlement, and Live Activities enabled on the device. APNs uses the fixed `org.glopyglerky.bluefin.push-type.liveactivity` topic. Run controlled sandbox tests with a signed test product before enabling production. Apple provides the [ActivityKit push flow](https://developer.apple.com/videos/play/wwdc2023/10185/) and [APNs token authentication contract](https://developer.apple.com/documentation/usernotifications/establishing-a-token-based-connection-to-apns).

The existing IP policy and anonymous admission cover `/Bluefin/Public/v1/sports-activity`. GET returns the instance epoch, server time and lease limit. POST accepts a capability scoped to one Activity ID, exact game and expiry, with a bounded token revision. A removal tombstone prevents a delayed registration from reviving the lease. Each lease lasts up to two hours, with at most 48 in memory and four created per resolved client IP during those leases. Instances lose their leases on restart. Route requests and responses must be excluded from body capture, and client tracing must omit outbound APNs device paths. The native Keychain stores the revocation receipt. It sends cancellation when the user stops, the activity ends, or the selected account changes. If delivery cannot continue, the foreground score flow remains accessible.

### Followed game starts

The background start switch uses the ActivityKit push-to-start token and only sends the selected provider’s team keys. The account identity stays on the device. On the server, `/Bluefin/Public/v1/sports-activity/followed` uses the same anonymous admission and combined capacity as score updates. Registration needs a fresh server epoch and time, an installation capability, a strictly increasing revision, and up to 48 exact team keys. Removing or replacing a scope cancels queued work. If a device is offline, server revocation takes effect when it reconnects or its lease expires. A lease expires within seven days and renews while the app can reach the service.

The shared worker checks fresh scoreboards and confirms each exact live matchup through the game detail feed. It claims each game once per installation and server epoch within the live game window, including across token rotations and scope changes. A failed or interrupted APNs attempt does not cause a duplicate send. The push asks iOS for an update token. The app checks the received activity against the current scope and uses the existing score update service for the selected game. The app tracks one game at a time, and iOS controls how scores appear alongside music.

Remote starts use Apple’s [ActivityKit start payload and token contract](https://developer.apple.com/documentation/activitykit/starting-and-updating-live-activities-with-activitykit-push-notifications). They require the signed Push Notifications capability, the fixed app topic and matching authorized APNs environment, and the same verified provider rights and server configuration as score updates. Test the signed product in the sandbox before production activation. Foreground discovery and manual game tracking work without remote starts.

Typed follows use a canonical competition ID, participant kind and provider participant ID. Account Sports preferences retain the optional `followTargets` array alongside legacy preferences. Omitting the field preserves the latest stored typed selection during an otherwise valid revisioned edit. Send an empty array to clear it. Device-only follows persist in the existing local Sports preferences.

Opted-in installations submit those targets on the same followed-activity endpoint. Discovery queries selected competitions and uses the full bounded provider field to match athletes, teams or verified roster members. The Island can show a contest's title, followed entrants, actual reported scores and available game state. Match displays use the provider's two entrants. Leaderboard displays use the followed participants. Every typed update lease binds the original follow capability and exact admitted contest. Replacing or clearing that scope cancels queued updates; activity payloads must fit APNs' 4 KiB limit. The provider authorization, APNs credentials and iOS capability remain operator prerequisites.

On iPhone, typed follows can start a local score Activity while Bluefin is in the foreground. The private native `publicSportsFollowedForeground` bridge polls up to four exact competition/date scopes and 48 targets per pass. It uses the shared full-field matcher and returns compact, attributed live contests without account credentials or playback authority. Bluefin tracks one local contest, binds updates to the same event and ordered contestant identities, and retires the activity when its follow or account changes or the app backgrounds. Configured push updates remain a separate capability.
