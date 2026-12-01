# Music services and playlist transfer

## User flow

Music Services is available from Music and account settings. Connected services appear first. Add Service opens a compact provider picker, and each provider states which actions are available. Platform controls use Bluefin's existing colors and accessibility preferences. Provider branding remains the provider's own.

Spotify is a user-directed playlist-metadata source. Users connect their own account, choose an owned or collaborative playlist or their saved songs, connect Apple Music, review destination matches, then explicitly create a destination playlist. Connecting, reading, matching, and reviewing do not write to a music library.

Playlist-file import uses the same review flow. It reads only the selected metadata file and never follows file paths or downloads audio. Accepted files are UTF-8 JSON or CSV, bounded to 1 MiB and 5,000 rows. CSV has `Title` or `Track name` and `Artist` or `Artist name` columns, with optional `Album`, `ISRC`, and `DurationMs`. JSON has an optional `name` and a `tracks` array. A track contains `title`, `artists`, and optional `id`, `isrc`, `durationMs`, and `explicit`. The parser preserves row order and repeated songs.

Apple Music is the initial destination. Copies create a new playlist. Subsequent additions go to that destination after a fresh review. Removals and reordering are not mirrored, existing destination changes are not deleted, and two-way sync is not advertised. Current source snapshots, per-occurrence history and destination identity are tied to the current device or browser installation and Bluefin account. This is foreground application work, not an unattended server job.

## Provider capabilities

| Service | Available integration boundary |
| --- | --- |
| Spotify | PKCE authorization, current-user identity verification, readable playlists and saved songs, user-directed metadata transfer. No Spotify stream enters Bluefin's player, offline storage, audio processing, AI features, or mesh. |
| Apple Music | Existing MusicKit playback and library UI, official catalog lookup, reviewed creation and append of library playlists. Native MusicKit manages authorization; the browser uses the existing MusicKit JS connection. |
| YouTube | Existing official provider opening/playback remains separate. Full YouTube Music library access is not implied by YouTube playlist support. |
| YouTube Music | Open the official service or import a supported user-selected playlist export. A live Google Data Portability adapter is not claimed. |
| TIDAL | Open the official service. Cross-provider transfer needs express provider approval; the presence of playlist endpoints does not grant it. |
| Amazon Music | Open the official service. Direct library integration requires approved developer access. |
| Deezer | Open the official service or import a supported user-selected playlist export. A new-app connection is not claimed without issued API access. |
| Qobuz | Open the official service. Direct integration requires provider-issued application credentials and qualification. |
| Personal music | Continue using Bluefin's existing device and authorized server libraries. Playlist-file import adds metadata transfer without a new media mount or server library owner. |

## Matching and repeated tracks

The shared Rust contract owns import parsing, candidate decisions and occurrence counting. It does not store credentials or perform provider requests. Native and browser presentation call that contract; an authenticated server route also supplies the same pure operations when a browser cannot use WebAssembly.

A unique ISRC with compatible track information and verified destination availability can be selected automatically for review. Conflicting versions, ambiguous identifiers, unknown availability and metadata-only matches require a user choice. No AI service receives provider metadata. An unavailable or inaccessible item must remain visible as unresolved; it is not an empty playlist or a successful transfer.

Repeated songs remain repeated. Addition checks compare occurrence counts against the retained high-water history rather than deduplicating by song ID or treating a temporary removal as a new addition. A request that exceeds the bounded history fails explicitly rather than discarding earlier progress.

## Interruption and account boundaries

Before a provider write, the client must durably retain the destination operation and an in-flight record. Native clients use device-bound Keychain custody. Browser clients retain metadata and write fences in the current installation's account-scoped storage, serialize writes with Web Locks, and keep OAuth tokens out of localStorage. If protected storage or write serialization is unavailable, preview may remain available but mutation is refused.

A timed-out create or append is an unknown outcome. It is not retried as a fresh write. An append can be reconciled only against complete destination contents matching the retained expected sequence; otherwise the operation stays paused. Account changes invalidate asynchronous results and cancel further effects. Disconnect removes Spotify credentials, pending authorization and retained Spotify source/sync metadata. Already-created Apple Music playlists remain under the user's control.

## Spotify application setup

A registered Spotify app and its exact registered HTTPS callback are required. Client IDs are public application identifiers; client secrets must never be placed in browser assets or native app bundles. The client uses authorization code with PKCE and requests only `playlist-read-private`, `playlist-read-collaborative`, and `user-library-read`. This transfer flow does not request Spotify playback, email, or playlist-write access.

An instance can expose its validated public registration through `GET /Bluefin/MusicServices/Configuration`. The configuration uses `BLUEFIN_SPOTIFY_CLIENT_ID`, `BLUEFIN_SPOTIFY_REDIRECT_URI`, and optional `BLUEFIN_SPOTIFY_NATIVE_REDIRECT_URI`. Missing or invalid registration produces a configuration-needed state. The browser callback must be served at its registered, stable HTTPS address. Native automatic return additionally requires an actually configured associated domain; unsupported native return paths use an explicit, state-checked return-address flow.

Spotify development access is restricted. Successful OAuth alone does not prove that the app can read the user's data, so Bluefin verifies a real current-user API read before showing Connected. A denied scope, account allowlist failure, expired grant, or rate limit must remain distinguishable from an empty library. Refresh-token rotation preserves the old refresh token when Spotify omits a replacement.

Apple Music on the web additionally needs the existing server MusicKit developer-token configuration and the user's Apple authorization. Native MusicKit uses Apple's system permission and the current Apple account. Configuration presence and authored tests do not prove a real subscriber account can connect.

## API and branding references

Reviewed against the providers' official documentation on 2026-11-28:

- [Spotify PKCE authorization](https://developer.spotify.com/documentation/web-api/tutorials/code-pkce-flow)
- [Spotify redirect requirements](https://developer.spotify.com/documentation/web-api/concepts/redirect_uri)
- [Spotify API scopes](https://developer.spotify.com/documentation/web-api/concepts/scopes)
- [Spotify quota modes](https://developer.spotify.com/documentation/web-api/concepts/quota-modes)
- [Spotify 2026 API migration](https://developer.spotify.com/documentation/web-api/tutorials/february-2026-migration-guide)
- [Spotify developer policy](https://developer.spotify.com/policy)
- [Spotify design and attribution](https://developer.spotify.com/documentation/design)
- [Official Spotify logo assets](https://newsroom.spotify.com/media-kit/logo-and-brand-assets/)
- [Apple Music library playlist creation](https://developer.apple.com/documentation/applemusicapi/create-a-new-library-playlist)
- [Apple Music library playlist append](https://developer.apple.com/documentation/applemusicapi/add-tracks-to-a-library-playlist)
- [Apple catalog lookup by ISRC](https://developer.apple.com/documentation/applemusicapi/get-multiple-catalog-songs-by-isrc)
- [Apple native app-created playlist editing](https://developer.apple.com/documentation/musickit/musiclibrary/edit(_:name:description:authordisplayname:items:))
- [YouTube playlist API](https://developers.google.com/youtube/data/reference/rest/v3/playlists)
- [Google YouTube Music portability schema](https://developers.google.com/data-portability/schema-reference/youtube)
- [TIDAL developer guidelines](https://developer.tidal.com/documentation/guidelines/guidelines-developer-guidelines-2_0)
- [Amazon Music API access](https://www.developer.amazon.com/docs/music/API_web_overview_v2.html)
- [Qobuz API terms](https://static.qobuz.com/apps/api/QobuzAPI-TermsofUse.pdf)

Release evidence must identify the exact source, actual compilation and test results, installed builds, and provider-account acceptance separately. No test fixture establishes real Spotify approval, a real Apple library change, or universal platform acceptance.
