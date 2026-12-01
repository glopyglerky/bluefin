# Apple Music in Bluefin

## Native feature

The Apple clients use Apple's MusicKit framework directly. From Music or Settings → Music services → Apple Music, the user explicitly grants system Media & Apple Music access. Bluefin checks MusicSubscription separately from authorization and immediately loads the real library without requiring a search or a Bluefin server connection. Playlists, artists, albums and songs have independent loading, empty, error and retry states. Library pages, artist albums, album tracks and playlist entries can continue beyond the first response. Catalog search and charts remain available when the personal library is empty or unavailable. ApplicationMusicPlayer owns playback, with a global mini-player and a full player for pause, resume, previous, next, seek, shuffle, repeat and queue selection. Navigating between tabs preserves that player. Exact Apple Music song, album and playlist offers can enter the same player after official catalog lookup. Provider metadata is not treated as proof of subscription access.

MusicKit uses the Apple Media account already signed in on the device. Bluefin does not collect an Apple password or create a separate arbitrary-Apple-account sign-in. Local connection intent is scoped to device mode or the current Bluefin server/user identity. An approved connection restores without repeating the system permission prompt; this still rechecks current authorization and subscription capability. Results and the provider queue remain in memory. A Bluefin account transition or local Apple Music disconnect clears the results, stops the player, cancels pending work, and prevents late authorization/search/playback results from being adopted. Library browsing and playback remain available when a catalog subscription check fails. Catalog streaming remains disabled until its capability is verified; the official player decides whether each library item is playable. System permission revocation remains in the device's Settings.

## Downloaded music on the device

On iPhone, iPad, Mac and Apple Vision Pro, Your Library includes a **Downloaded on this device** destination. It uses MusicLibraryRequest<Song>.includeOnlyDownloadedContent and retains the returned library songs and their page continuations. Starting a downloaded queue uses only those songs; it does not substitute catalog IDs or enqueue a cloud album or playlist that may contain undownloaded tracks. On iOS, Apple documents library requests as reading the on-device library, including offline content. The Apple TV interface keeps its synced library and catalog choices; it does not instruct users to manage downloads in the TV Music app.

Library selections, including downloads, go directly to ApplicationMusicPlayer after checking current system permission and the current Bluefin account. They do not wait for MusicSubscription.current, which can fail or remain pending without network access. Catalog selections still require a fresh catalog subscription check. The queue retains its original library/catalog source across tab changes, pause, resume, seeking, skipping and pagination; adding catalog content retains the catalog requirement. A failed online catalog check does not stop a local-library queue. Disconnect, permission revocation and account retirement still stop and clear provider playback.

The MusicKit player owns download access and protected playback. A download must be available on the device running the player; a subscription download on another device or NAS is not a transferable media file. The browser and other Bluefin clients cannot read Apple Music downloads from an Apple device. Bluefin does not download, decrypt, export or relay these files, and no protected file enters Bluefin's offline store or mesh. MusicKit may still require an eligible license or refreshed authorization for a protected download; the app reports a player failure without presenting it as a NAS connection failure.

The native app uses automatic MusicKit developer-token management. It does not call the browser token endpoint and does not require a private Apple key in the app bundle.

## Release setup

1. In the Apple Developer account, enable the **MusicKit App Service** for each explicit App ID used by the iOS, tvOS, Mac Catalyst and visionOS targets. The current Apple integration guide says no additional Xcode entitlement configuration is needed for this App Service. Do not invent a MusicKit entitlement.
2. Use the associated developer team and matching signing profile. This source change does not alter an Apple Developer account or provisioning profile.
3. The four target Info property lists and XcodeGen source include NSAppleMusicUsageDescription. Generate project membership through the reviewed XcodeGen source workflow. Compilation and tests use admitted Forge jobs and the receipt-bound Apple stage.
4. Validate consent, denial, system permission revocation, subscriber/non-subscriber behavior, storefront availability, account change, background audio, queue changes, and AirPlay on signed physical devices with an authorized Apple Music subscription.
5. Native framework playback is available on the current iOS/tvOS 15 deployment baseline; library requests require iOS/tvOS 16 or later. The current Catalyst and visionOS targets meet their library API baseline. The UI keeps catalog search available when library requests are unavailable.

## Media ownership

LibraryStore admits one native playback owner. Starting Apple Music drains the existing Bluefin and device-file players. Starting another source stops Apple Music and awaits any in-flight MusicKit command before starting that source. The bluefin.externalPlaybackWillStart notification coordinates Apple Music, visible YouTube and the ordinary player; userInfo["provider"] identifies the new owner.

MusicKit alone handles protected delivery, decoding and provider authorization. Apple Music items never become Bluefin playback plans or downloadable files, and they do not enter karaoke/stem processing, equalizer/DSP graphs, server relay, room synchronization, or offline media storage. Apple Music's standard player can use routes and controls supported by Apple.

Exact-link parsing only accepts HTTPS music.apple.com song/album/playlist identifiers. A song selection in an album's i query is resolved as that song; duplicate or malformed identifiers, other hosts, purchase-store URLs and unsupported types are rejected. The current MusicKit storefront supplies the actual resource and the SDK enforces its availability. Provider-offer expiry is checked on entry and again before playback.

## Verification boundaries

AppleMusicConnectionTests includes injected request tests for successful approval loading a library without a query or server session, restored consent, empty libraries, unknown playback capability, independent category failure/retry, paging and refresh retention, and late data after account retirement. It also covers cancelled consent, account replacement and strict catalog-link selection. Downloaded-library regressions cover a failed or stalled catalog subscription check, device-only paging, retained library results, current permission, retired accounts, and late downloaded responses after the user changes source. These tests do not exercise Apple's subscription service or prove that a device played protected downloads. Signed-device qualification must also start a downloaded song in airplane mode, pause/resume/seek/skip, navigate away and back, revoke permission, switch Bluefin accounts, and try an item downloaded only on another device.

Source integration is distinct from:

- successful target compilation and XCTest in Forge;
- a signed build with the correct App Service;
- real user authorization, subscription playback and provider policy review.

No provider credentials, developer signing keys, tokens, or signed-in account metadata belong in source, logs, fixtures, or qualification reports.

## Official references

- [MusicKit library requests and offline content](https://developer.apple.com/videos/play/wwdc2022/110347/)
- [Downloaded-content filter](https://developer.apple.com/documentation/musickit/musiclibraryrequest/includeonlydownloadedcontent)
- [Catalog subscription capabilities](https://developer.apple.com/documentation/musickit/musicsubscription)
- [Application music player](https://developer.apple.com/documentation/musickit/applicationmusicplayer)
- [MusicKit overview](https://developer.apple.com/musickit/)
- [Integrating MusicKit into your app](https://developer.apple.com/documentation/musickit/integrating-musickit-into-your-app)
- [MusicKit App Service](https://developer.apple.com/help/account/services/musickit/)
- [Automatic developer-token generation](https://developer.apple.com/documentation/musickit/using-automatic-token-generation-for-apple-music-api)
- [Requesting authorization](https://developer.apple.com/documentation/musickit/musicauthorization/request())
- [MusicSubscription](https://developer.apple.com/documentation/musickit/musicsubscription)
- [ApplicationMusicPlayer](https://developer.apple.com/documentation/musickit/applicationmusicplayer)
- [Catalog-resource requests](https://developer.apple.com/documentation/musickit/musiccatalogresourcerequest)
- [Music-library requests](https://developer.apple.com/documentation/musickit/musiclibraryrequest)
- [Apple Developer Program License Agreement](https://developer.apple.com/support/terms/apple-developer-program-license-agreement/)

This implementation uses the official playback path. Distribution remains subject to the applicable Apple agreements and review; technical integration does not grant a separate content-redistribution license.

## Web and browser clients

The browser loads Apple's hosted MusicKit v3 SDK only when the user opens Apple Music. Apple sign-in starts only from the explicit Connect button after setup completes. The Music destination opens a full page for the provider; exact Apple Music offers retain Play in Bluefin in a title sheet. Once approved, the browser loads playlists, artists, albums and songs without a query. Categories page independently, and a failed category does not erase completed results or stop the current queue. Artist, album and playlist details retain their source identity and offer progressive relationship paging. Standard transport, shuffle, repeat, queue selection, Play Next and Add to Queue use official MusicKit APIs. A persistent mini-player opens the full player; ordinary route changes preserve playback. User tokens stay with the SDK and are not sent to the Bluefin server.

The browser adapter currently requires an authenticated HTTPS session on the server's own Bluefin origin. A separately hosted page or mesh-only browser connection does not reuse or export credentials to obtain a web token. Native Apple clients keep their independent on-device MusicKit route.

Apple's JavaScript SDK decides full-play versus preview eligibility. Bluefin reports authorization, not a fabricated subscription status, explains that full songs require an eligible subscription, and stops on SDK DRM/playback errors. Supported browser/CDM behavior and real subscriber playback still need physical-client qualification.

### Server configuration

Configure the service process with:

| Variable | Value |
| --- | --- |
| BLUEFIN_APPLE_MUSIC_TEAM_ID | The Apple Developer team's 10-character identifier |
| BLUEFIN_APPLE_MUSIC_KEY_ID | The MusicKit key's 10-character identifier |
| BLUEFIN_APPLE_MUSIC_PRIVATE_KEY_FILE | Absolute path to the private Apple .p8 PKCS#8 key, readable only by the service |
| BLUEFIN_APPLE_MUSIC_ORIGINS | Up to eight comma-separated exact HTTPS origins, such as https://bluefin.example; no paths or trailing slash |

The private key stays outside the repository, app bundle, web root and logs. Mount it through the existing service-secret mechanism and restart the service after key/configuration rotation. No key has been created, read or deployed by this change.

POST /Bluefin/AppleMusic/Token requires the current authenticated user session, current media-playback permission and an exact configured browser Origin. API keys and anonymous requests cannot mint tokens. Sec-Fetch-Site, when present, must be same-origin. The response contains a developer JWT with ES256, a 24-hour lifetime and a single exact origin claim, with Cache-Control: private, no-store. Issuance is limited to eight requests per user per minute, with a bounded 2,048-user rate table. The endpoint returns an explicit unavailable configuration state when setup is missing or invalid; it never returns key paths or cryptographic error details.

The signer uses ring 0.17.14, already present in the workspace lockfile, and the existing Base64 crate. No external signing process or additional crypto package is introduced. This is a developer token broker, not an Apple account token store or media relay.

The client renews the bounded developer token through the same authenticated endpoint only when its Apple Music queue is stopped. MusicKit.configure creates a new instance, so it is never used to refresh an active queue. A session that expires during playback keeps Pause and Stop available and asks for an explicit renewal before further playback actions. The token is app-level developer authorization; MusicKit separately owns the user authorization and subscription decision. Account changes, disconnect and page exit cancel private work and immediately stop provider output; any late authorization/play completion is drained and cleared before another account/player is admitted. The browser bluefin-external-playback event accepts waitUntil(promise) so Bluefin, MusicKit and visible YouTube await asynchronous retirement.

### Browser library and queue behavior

Library and catalog searches request at most 25 results per type, matching the documented library-search maximum. Collection and relationship pages request 50 items and follow the provider's bounded relative next paths. Results have no fixed 500-song ceiling. Rendering does not trigger requests or authorization.

Library albums and playlists remain actual library-albums and library-playlists resources with their original IDs and play parameters. Fetched ordered tracks hydrate the provider resource's relationships.tracks.data for MusicKit's public setQueue and playLater calls. This preserves repeated playlist occurrences; passing all repeated tracks as separate top-level descriptors would allow the SDK to collapse duplicate IDs. A selected occurrence uses the public changeToMediaAtIndex operation after queue creation. Further pages are appended near the end of the queue or through an explicit load action. An append failure leaves the current queue playing and offers retry. Video entries are displayed with a provider link where one is available and are not put into the audio queue.

Reopening the current prepared browser session preserves its library and queue. Initial page setup deliberately does not adopt authorization left by another Bluefin user: setup and the explicit Apple sign-in remain separate. An expired or failed developer-token renewal cannot silently recreate an active player.

### Browser qualification

The Apple Music Node tests use an injected SDK double. They verify immediate four-category browsing, documented search limits, more than 500 songs, independent errors, library container identity and repeated playlist occurrences, nested details, same-session restoration, direct-gesture consent, late authorization and account data, failed replacement and queue-append retirement, expiry, and strict URL/pagination boundaries. They do not prove provider authentication or actual protected audio playback. Server unit tests verify ES256 signatures, bounded claims, authenticated user requirements, exact origins, rate limits and missing configuration.

The asset packager includes a content-hashed apple-music.js reference. The official remote SDK is loaded from https://js-cdn.music.apple.com/musickit/v3/musickit.js; do not bundle a copied SDK or guessed stream decoder. If the host adds a Content Security Policy, qualify the official SDK, sign-in, image and protected-media requirements on actual browsers instead of bypassing failed browser restrictions.

Additional official references:

- [MusicKit on the Web setup](https://js-cdn.music.apple.com/musickit/v3/docs/iframe.html?id=get-started--page)
- [MusicKit web authorization and unauthorization](https://js-cdn.music.apple.com/musickit/v3/docs/iframe.html?id=user-authorization--page)
- [Apple Music developer tokens and origin claims](https://developer.apple.com/documentation/applemusicapi/generating-developer-tokens)
- [User-token management](https://developer.apple.com/documentation/applemusicapi/user-authentication-for-musickit)
- [MusicKit v3 reference](https://js-cdn.music.apple.com/musickit/v3/docs/index.html)
- [Search for library resources](https://developer.apple.com/documentation/applemusicapi/search-for-library-resources)
- [Fetching resources by page](https://developer.apple.com/documentation/applemusicapi/fetching-resources-by-page)
- [Library albums](https://developer.apple.com/documentation/applemusicapi/get-all-library-albums)
- [Library playlists](https://developer.apple.com/documentation/applemusicapi/get-all-library-playlists)
- [Catalog charts](https://developer.apple.com/documentation/applemusicapi/charts)

The browser retirement barrier waits for immediate stop/unauthorize calls and any in-flight provider command, then uses the official clearQueue API. Queue clearing and account unauthorization are each attempted even if another cleanup step fails; a cleanup failure prevents admission of the next player.
