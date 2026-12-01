# Official YouTube video playback

Bluefin can display eligible public YouTube videos with the official IFrame Player in the browser and in an OS-provided WKWebView on iOS. tvOS opens YouTube externally. YouTube Music and YouTube TV remain external services. This adapter does not authenticate a YouTube subscription, import private libraries, unlock paid content, or provide Apple TV+ playback.

## Server configuration

The server owner can supply `BLUEFIN_YOUTUBE_API_KEY` through the existing private server environment. Enable YouTube Data API v3 for that Google project and restrict the key to that API and the server's public egress IP addresses. Do not put the key in a client bundle, web page, repository, browser storage, or public settings response. The process reads it at startup. A missing or invalid key leaves all other Bluefin features available and offers an external YouTube link.

The authenticated `POST /Bluefin/YouTube/Prepare` endpoint accepts only `{"videoId":"…"}`. It requires a current user session with playback permission, including over the paired transport. API keys cannot impersonate a viewer. It calls the fixed official `videos.list` endpoint with `part=id,status`; the private key travels in a sensitive `X-Goog-Api-Key` header, never a query parameter. No client token is forwarded to Google.

Only the exact video ID, embedding permission, Made for Kids flag and freshness timestamps are returned. Missing, mismatched, malformed, stale or refused metadata cannot initialize a player. The response is `Cache-Control: no-store`. Provider metadata has an in-memory five-minute lifetime, a 512-entry bound, no persisted history, and no viewer identity in cache entries. Requests also have bounded body size, connection/response deadlines, concurrency and per-viewer/global request budgets. Provider error bodies and credentials never become client errors.

## Player and privacy behavior

Before contacting YouTube, each player asks the viewer to accept YouTube's terms and the included Bluefin YouTube privacy notice. The notice links Google's privacy policy. The official player loads only after consent and current eligibility. No Bluefin watch-history, recommendation, playback-progress or analytics events are recorded for these videos, including videos marked Made for Kids.

The browser identifies the actual page origin with an origin-only referrer policy. The native player identifies the installed app using its actual bundle identifier, following YouTube's WebView guidance. Both keep the official controls, branding, ads and links, require the viewer to press Play, use at least a 200 by 200 viewport, and retain a direct external link. Native website data is ephemeral. The player never supplies a raw media URL to Bluefin's AVPlayer, media leases, download, transcoding, offline or sharing pipeline.

Closing the player, changing accounts or starting another provider disposes its output. Backgrounding pauses playback; returning does not automatically resume it. Late preparation and API callbacks cannot attach output after cancellation. YouTube continues to decide regional, age, account and owner restrictions at playback time.

The native boundary is in `YouTubeVideo.swift`; strict URL parsing and server admission are in the shared Rust contract and native Rust bridge. Apple TV+ remains an external provider link because Apple does not document a public third-party subscriber playback SDK for this use.

## Qualification

Run the existing browser suite plus the YouTube contract, native Rust, API HTTP, native XCTest and server binary entry tests inside the admitted Forge workload. `bluefin_youtube_http` starts the built server binary with an empty inherited environment, creates a synthetic account, verifies authentication and missing-key fallback, and verifies token revocation. It cannot use a real Google credential.

The fixtures cover exact URL identity, unknown and Made for Kids status, expiry, provider errors, cache refresh, denied embedding, unsupported client origins, delayed responses, player teardown and authenticated transport. They do not establish real-device provider availability. Qualification of the enabled path also requires the owner's restricted key and a permitted video on the supported devices.

## Provider documentation

Checked against the provider documentation on 2026-11-28:

- [YouTube required minimum functionality](https://developers.google.com/youtube/terms/required-minimum-functionality): app/referrer identity, OS WebViews, viewport, controls and overlays.
- [YouTube IFrame Player API](https://developers.google.com/youtube/iframe_api_reference): official player, state and error callbacks.
- [YouTube Made for Kids status](https://developers.google.com/youtube/data/guides/made_for_kids_status): current `status.madeForKids` lookup and tracking requirements.
- [YouTube developer policies](https://developers.google.com/youtube/terms/developer-policies/): privacy, player, data and storage obligations.
- [Google API-key use](https://docs.cloud.google.com/docs/authentication/api-keys-use): header-based key transmission.
- [Google API-key restrictions](https://docs.cloud.google.com/api-keys/docs/add-restrictions-api-keys): API and server-IP restrictions.
- [Apple TV Feed](https://developer.apple.com/documentation/appletvfeed/): metadata delivery, not a subscriber playback API.
