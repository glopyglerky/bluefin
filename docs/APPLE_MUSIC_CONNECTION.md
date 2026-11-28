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
