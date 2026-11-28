# Apple Music in Bluefin

## Native feature

The Apple clients use Apple's MusicKit framework directly. From Music or Settings → Music services → Apple Music, the user explicitly grants system Media & Apple Music access. Bluefin then checks MusicSubscription, searches catalog songs, pages through the user's songs, and plays selected content with ApplicationMusicPlayer. Standard pause, resume, previous, next, seek and queue controls operate on that player. Exact Apple Music song, album and playlist offers can enter the same player after official catalog lookup. Provider metadata is not treated as proof of subscription access.

MusicKit uses the Apple Media account already signed in on the device. Bluefin does not collect an Apple password or create a separate arbitrary-Apple-account sign-in. Local connection intent is scoped to the signed-in Bluefin server/user identity. Results and the provider queue remain in memory. Bluefin sign-out or local Apple Music disconnect clears the results, stops the player, cancels pending work, and prevents late authorization/search/playback results from being adopted. System permission revocation remains in the device's Settings.

The native app uses automatic MusicKit developer-token management. It does not call the browser token endpoint and does not require a private Apple key in the app bundle.

## Release setup

1. In the Apple Developer account, enable the **MusicKit App Service** for each explicit App ID used by the iOS, tvOS, Mac Catalyst and visionOS targets. The current Apple integration guide says no additional Xcode entitlement configuration is needed for this App Service. Do not invent a MusicKit entitlement.
2. Use the associated developer team and matching signing profile. This source change does not alter an Apple Developer account or provisioning profile.
3. The four target Info property lists and XcodeGen source include NSAppleMusicUsageDescription. Build project generation must run in the admitted Forge lane.
4. Validate consent, denial, system permission revocation, subscriber/non-subscriber behavior, storefront availability, account change, background audio, queue changes, and AirPlay on signed physical devices with an authorized Apple Music subscription.
5. Native framework playback is available on the current iOS/tvOS 15 deployment baseline; library-song requests require iOS/tvOS 16 or later. The current Catalyst and visionOS targets meet their library API baseline. The UI keeps catalog search available when library requests are unavailable.

## Media ownership

LibraryStore admits one native playback owner. Starting Apple Music drains the existing Bluefin and device-file players. Starting another source stops Apple Music and awaits any in-flight MusicKit command before starting that source. The bluefin.externalPlaybackWillStart notification coordinates Apple Music, visible YouTube and the ordinary player; userInfo["provider"] identifies the new owner.

MusicKit alone handles protected delivery, decoding and provider authorization. Apple Music items never become Bluefin playback plans or downloadable files, and they do not enter karaoke/stem processing, equalizer/DSP graphs, server relay, room synchronization, or offline media storage. Apple Music's standard player can use routes and controls supported by Apple.

Exact-link parsing only accepts HTTPS music.apple.com song/album/playlist identifiers. A song selection in an album's i query is resolved as that song; duplicate or malformed identifiers, other hosts, purchase-store URLs and unsupported types are rejected. The current MusicKit storefront supplies the actual resource and the SDK enforces its availability. Provider-offer expiry is checked on entry and again before playback.

## Verification boundaries

AppleMusicConnectionTests covers cancelled consent, Bluefin account replacement, signed-out/reconnected lifetimes and strict catalog-link selection. These tests do not exercise Apple's subscription service or prove that a device streamed audio.

Source integration is distinct from:
- successful target compilation and XCTest in Forge;
- a signed build with the correct App Service;
- real user authorization, subscription playback and provider policy review.

No provider credentials, developer signing keys, tokens, or signed-in account metadata belong in source, logs, fixtures, or qualification reports.

## Official references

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

The browser loads Apple's hosted MusicKit v3 SDK only when the user opens Apple Music. Apple sign-in starts only from the explicit Connect button after setup completes. Music and account settings expose the same connection screen; exact Apple Music offers expose Play in Bluefin. Catalog/library results, standard transport controls and a separate mini-player use official MusicKit APIs. User tokens stay with the SDK and are not sent to the Bluefin server.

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

### Browser qualification

The Apple Music Node tests use an injected SDK double. They verify explicit consent, late authorization, discarded private results, expiry during exact-title resolution, late-play retirement and exact URL/pagination boundaries. They do not prove provider authentication or actual protected audio playback. Server unit tests verify ES256 signatures, bounded claims, authenticated user requirements, exact origins, rate limits and missing configuration.

The asset packager includes a content-hashed apple-music.js reference. The official remote SDK is loaded from https://js-cdn.music.apple.com/musickit/v3/musickit.js; do not bundle a copied SDK or guessed stream decoder. If the host adds a Content Security Policy, qualify the official SDK, sign-in, image and protected-media requirements on actual browsers instead of bypassing failed browser restrictions.

Additional official references:

- [MusicKit on the Web setup](https://js-cdn.music.apple.com/musickit/v3/docs/iframe.html?id=get-started--page)
- [MusicKit web authorization and unauthorization](https://js-cdn.music.apple.com/musickit/v3/docs/iframe.html?id=user-authorization--page)
- [Apple Music developer tokens and origin claims](https://developer.apple.com/documentation/applemusicapi/generating-developer-tokens)
- [User-token management](https://developer.apple.com/documentation/applemusicapi/user-authentication-for-musickit)
- [MusicKit v3 reference](https://js-cdn.music.apple.com/musickit/v3/docs/index.html)

The browser retirement barrier waits for immediate stop/unauthorize calls and any in-flight provider command, then uses the official clearQueue API. Queue clearing and account unauthorization are each attempted even if another cleanup step fails; a cleanup failure prevents admission of the next player.
