# Progressive Bluefin web application

The ordinary web page now renders HTML before the optional Rust WebAssembly
module loads. Its Home, Library, Music, Search, Live TV, account, invitation and
player views use one DOM renderer across HTTPS and encrypted mesh connections.
It does not select a different visual interface when WebAssembly is unavailable.

## Native reference

The responsive styles use the application-owned native sources:

- Sources/BluefinStyle.swift: semantic system backgrounds, adaptive cyan
  accent, 12-point artwork corners, 1,200-point content width.
- Sources/AdaptiveNavigation.swift: welcome wordmark, 520-point account
  column, sign-in choices and connection labels.
- Sources/BluefinApp.swift: five main destinations, Home shelves, collection
  list, account entry and poster sizes.
- Sources/MusicDesign.swift and Sources/MusicPlayer.swift: music category
  buttons, 52-point song artwork, compact player, expanded artwork, transport,
  progress and queue controls.
- Sources/MeshPairing.swift and Sources/MeshConnectionsView.swift:
  invitation presentation and same-account device pairing wording.

The page uses system fonts and application-authored SVG paths. No Apple font or
SF Symbols asset is bundled. Width and input capabilities determine layout;
resizing retains navigation, queue, playback and the native media element.
Native Safari video/HLS presentation remains available. The page does not
invent immersive metadata or convert a flat video into spatial content.

This is source-level alignment, not a claim of verified pixel identity. Device
screenshots, touch/keyboard accessibility, iPhone dual-display transitions,
iPad/desktop layouts and Vision Pro presentation still require actual browser
qualification. Native Downloads, all Settings, integrations, lyrics and every
specialized native screen are not implemented by this web change.

## Capability boundary

index.html supplies a visible welcome screen, system-font styling and a
bounded startup message even if JavaScript assets fail. bootstrap.js lazily
tests a minimal Wasm module when the user chooses encrypted pairing. The probe,
module download and initialization each have a deadline. Full cryptography is
never rewritten into JavaScript, weakened, or substituted with an HTTP token.

The common view can connect to its own trusted HTTPS server, authenticate with
password, use its published passkey or Quick Connect flow, browse collections,
search, browse music and view permitted Live TV without Wasm, WebGL, IndexedDB,
a service worker or a system VPN. These are explicit HTTPS account sessions.
The server continues to make permission and content-access decisions in Rust.

A QR-launched device connection requires the existing Rust PQ adapter and an
independently configured approved relay. Opening the link shows the invitation
without sending its code. The user chooses Connect securely before the client
can start the existing device claim. If the optional browser engine cannot
start, a system-styled HTML dialog offers retry, Open in Bluefin for a
valid-looking code, and the existing separate HTTPS sign-in. The invitation is
never redeemed over HTTPS and a paired device never changes transport. A QR
code does not replace browser-trusted TLS.

The dialog reacts to the capability failure, not a user-agent guess or a claim
that Lockdown Mode was detected. It offers optional site-only Safari guidance:
Page Menu → Website Settings on iPhone/iPad, or Safari → Settings for this
website on Mac. Only the user can change that setting. The guide identifies
the current website, explains the reduced protection for an excluded site,
and links to [Apple's published instructions](https://support.apple.com/en-us/105120)
(checked 2026-11-26). It does not link to a fabricated system-settings URL,
suggest disabling Lockdown Mode globally, or change browser settings.

Safari may reload when a site exception changes. Before Begin, the dialog
tells the user to keep and reopen the original invitation. The launch fragment
was already removed from the URL and the default tab keeps no persistent copy.
For an already-started request or a connected temporary device, the dialog
instead explains that losing the tab's key cannot be repaired by reopening
the original one-use QR. A new invitation is required unless the device was
explicitly remembered. Worker/media failure shows that latter explanation and
keeps the paired session and its transport intact.

The dialog has an accessible name and description, uses the native dialog
focus boundary when available, supports Escape/cancel, and makes the rest of
the view inert while open. Its fallback traps keyboard focus. All text and
icons are application-authored; no Apple artwork or system modal is imitated.
The connection code runs in the browser; account services and media still
come from the Bluefin peers or servers the account is allowed to use.

## Native media without a worker

The HTTPS view discovers /Bluefin/Web/v1 and requires version 1 with
cookieMediaLease: true. Its ordinary authenticated request creates a selected
item lease using /Bluefin/Web/v1/leases. The response contains public,
same-origin scoped routes. The separate random media secret exists only in the
server's HttpOnly; Secure; SameSite=Strict cookie; it is never in JavaScript,
the DOM, query strings or browser storage.

The native media element receives the scoped route. Native HLS is preferred.
When required, the already-vendored same-origin HLS decoder can use MediaSource
without a worker. Unavailable decoding is reported without changing transport.
The server owns source selection, path validation, HLS resource rewriting,
authorization, cancellation and ongoing parent-session checks. The view renews
the lease while active and releases it on stop/sign-out. A page exit sends
best-effort cleanup, which cannot promise that the server received it.

For the verified previous server build, an authenticated 404, 405 or 501 from
the cookie capability endpoint permits a separate discovery of /Bluefin/TV/v1.
Only its complete version-1, 7,200-second absolute / 90-second idle lease
advertisement enables that adapter. A 401/403, malformed advertisement, timeout,
or failed cookie lease creation never selects it.

The older TV media route contains a secret capability for one selected item;
it contains no account bearer. It remains only in player memory and the native
media element, with no persistence, logging, copy/share UI or referrer. Its
route parser and lifetime are distinct from the public cookie route. DELETE
releases it; there is no POST renewal. A bounded HEAD while playing can keep
the idle lease alive but cannot extend its absolute limit. Resuming after a
long pause requests fresh authorization at the current playback position.
Servers with neither supported advertisement retain sign-in/library browsing
and report unavailable playback without guessing a stream URL.

Strict mesh media continues through the Rust per-request PQ protocol and the
existing client-bound service-worker bridge. It never calls the HTTPS cookie
gateway. If that browser cannot provide the worker/media capability, the paired
session remains paired and playback fails explicitly.

## Install from an invitation

The HTTPS invitation page opens `install.html` in a separate tab. This link
carries no invitation code, query or fragment. Installation and pairing are
separate user actions. A user who installs the app can scan the original QR
again while the one-use invitation is still valid. A user who already started
pairing should finish on the device that started it.

`apps/bluefin-universal/install-channels.json` contains the release owner's
verified public Apple App Store, TestFlight, Google Play and Roku URLs. The
supported keys are `appleStore`, `testFlight`, `googlePlay` and `roku`.
Use the canonical store URL, without tracking or invitation data. Publish a
channel only after its exact signed build and platform installation are
verified. The checked-in configuration is empty. Every packaged install page
offers browser access, including Safari's Add to Home Screen option.

TestFlight and the App Store require Apple Developer Program distribution
access. Direct Apple web distribution has separate eligibility and device
support. Google Play TV and Roku beta deployments also require their
respective published or tester artifacts. [Apple account
comparison](https://developer.apple.com/help/account/basics/about-your-developer-account),
[Apple web distribution](https://developer.apple.com/documentation/marketplacekit/distributing-your-app-from-your-website),
[Google TV distribution](https://developer.android.com/training/tv/publishing/distribute),
[Roku beta distribution](https://developer.roku.com/dev/docs/channel-publishing-guide)

The web app has a standalone web manifest with its start URL at the application
root. Its default application ID is that resolved start URL. The package pins
that manifest and the existing Bluefin 512-pixel app icon by content hash. Both the application and
installation page link to the same manifest. Installation carries no invitation,
account, device identity or session into the manifest or its launch URL.

Safari's Add to Home Screen and each browser's install menu remain user actions.
Open the installed app and scan the original invitation before starting pairing.
Installation cannot transfer an in-progress temporary device key to a new
browser context. A previously remembered device remains tied to the browser
storage that created it. No offline cache or authenticated-response caching is
added, and real installation remains a device qualification step. The
[manifest ID processing rule](https://www.w3.org/TR/appmanifest/#id-member)
keeps identity stable when the hashed manifest filename changes. The
[web manifest guidance](https://web.dev/learn/pwa/web-app-manifest)
recommends a 512-pixel icon when shipping one size.

## Temporary devices

Mesh pairing uses an in-memory revisioned journal by default. Opening the page
does not open IndexedDB. The exact Begin identifiers and signed Finish request
are retained within that tab for idempotent retry. The key and invitation do not
enter localStorage, sessionStorage, cookies or URLs.

“Remember this device in protected browser storage” is a separate, unchecked
choice before pairing. It uses the existing AES-GCM encrypted IndexedDB journal
and nonextractable origin key. Restoring an older remembered device is explicit.
A missing or blocked storage API prevents that choice with an actionable
message to leave Remember off for a temporary device. Failed database-open
attempts can be retried after access changes. Neither failure silently changes
the selected security or durability semantics.

Page retirement fences local operations, including a still-loading optional
engine, closes media and starts best-effort remote revocation for temporary
connected devices. Late capability or pairing replies cannot restore the
cleared view. Once Begin starts, the guidance treats a reload as potentially
losing the temporary key, even if the engine has yet to return a reply.
JavaScript engines may stop before a network acknowledgement arrives.
The UI therefore tells users to use
Sign out for an acknowledged remote revoke, and does not describe tab closure as
a globally confirmed revoke. Temporary private keys disappear with the page;
server records still follow the server's actual expiry policy.

Remembered devices retain their protected retry material. Cross-tab journal
notifications apply only to that explicitly selected storage mode. Separate
tabs use separate outer iroh relay identities; the inner ML-DSA authenticated
device identity remains bound to its original saved key.

## Account and content boundaries

A “Connect another device to your account” QR is still the existing globally
one-use login invitation and requires the account's passkey. The web action explicitly issues the Login intent for the
current account. It is not a
different-person library grant, storage donation, or permission to reshare
content. Shared storage, content access and account membership need separate
authority. Neither physical deduplication nor possession of storage bytes may
grant playback, private search visibility or onward sharing.

No proprietary Omnidia implementation was copied into this application. The
adapter uses the existing public Bluefin Rust crate and server interfaces.

## Qualification

All product builds and tests run through the admitted Forge owner. The new
tests/progressive-web.test.cjs runs the actual renderer with Wasm, storage and
workers absent, verifies ordinary HTTPS browsing, rejects cross-origin/lease
escapes, checks no QR-to-HTTPS downgrade and checks temporary journal CAS.
It also exercises capability failure before Begin, explicit retry, optional
site guidance, cancellation, separate HTTPS sign-in, unchanged mesh sessions
when media workers fail, the Login invitation request body, and absent or
blocked protected storage with a successful retry.
These are controlled boundary tests. They do not certify Safari Lockdown,
physical playback, passkey enrollment, a live approved relay, or visual parity.

The web bundle now builds the optional Rust protocol adapter without the
eframe UI feature for the ordinary page. The old native/canvas implementation
remains source-compatible and is a separate regression compile target.

## Release consistency

The build-only package helper takes the admitted bindgen directory, a new output
path and the reviewed source root. It hashes the complete Rust engine (Wasm,
JavaScript glue and platform snippets) into one engine directory. Styles, shell
scripts and the vendored HLS decoder use content-addressed file names. Every
service-worker consumer uses the same content-addressed worker file name.
The document base and worker scope remain at the original app path.

A new media worker waits for the pages controlled by the previous worker to
close. It never calls `skipWaiting`, because existing media grants live only
in the previous worker's memory. A matching older page keeps its controller;
a newer page asks the user to close all Bluefin tabs and windows and reopen
Bluefin before playing. The first worker installation can still claim its
registering page. This follows the [Service Workers activation lifecycle](https://www.w3.org/TR/service-workers/#activation-algorithm).

This prevents replacement during a deployment from discarding live media
authority. It does not make worker memory durable across browser termination
or suspension. Lost authority remains unavailable until playback explicitly
registers a fresh scoped grant; credentials and grants are never copied to a
replacement worker. Packaging and lifecycle boundary tests cover the source
contract. An installed browser update and playback across device suspension
still require platform qualification.

Deployment must retain older content-addressed assets while open pages may
still request them. The packager emits one release; it does not implement the
deployment's retention or rollout policy.

The package emits asset-manifest.json with each file's SHA-256 and byte length,
and fails when any asset exceeds 25 MiB. Deployment adds the exact corresponding
source archive and source revision from the admission receipt, updates SOURCE.txt,
and recalculates the final inventory. The account and welcome views link to that
source notice and the license. API routes on an assets-only host must return real
404 responses; they must never be rewritten to the application document.

## Temporary local music in the shared view

The welcome screen opens a local music library before account sign-in. It uses
the same song rows, mini player, expanded player, queue and adaptive navigation.
Connected accounts can open it from Music. Local search stays inside the File
adapter, and opaque local IDs never enter artwork, playback-report, invitation,
favorite or server-search requests. Remote playback stops and releases its lease
before the shared media element opens a local object URL. Removal, protected or
unsupported media errors, sign-out and page retirement release that source.

Only files selected with the browser picker are admitted. The temporary adapter
holds the original File objects and reads a bounded container prefix; it does
not upload, hash, deduplicate or persist the audio. This compatibility adapter
uses browser APIs because the interface must remain usable without WebAssembly.
Server and mesh authority, PQ cryptography and protocol handling remain in Rust.
Full browser codec support and physical Lockdown Mode behavior still require
actual device validation; passing the JavaScript boundary tests does not claim it.

The visible audio timeline, HTTP progress reports and seek controls use the same
transcode offset convention as the Rust playback service. Restoring a 30-minute
bookmark therefore does not report zero when the new media stream starts.

Playback domain changes await a command-specific Rust stop receipt. A previously
true cleanup flag cannot satisfy that barrier. If retirement is unconfirmed,
a second Play cannot bypass it. The browser adapter attaches an opaque owner
token to each media source; delayed cleanup, controls, metadata callbacks and
samples from a retired mesh owner cannot touch a local or HTTPS successor.
The Rust service remains owned through sign-out timeout until its lifecycle
actually finishes. Local search remains explicit inside Music even while an
account is connected, and a new explicit selection resets prior queue ordering.

The server-owned HTTPS lease profile transcodes audio to MP3 over HTTP and video
to H.264/AAC HLS. Audio therefore uses native audio/mpeg support without loading
an HLS decoder; only video uses the native-HLS or pinned MSE decoder path.

HLS playlists enumerate the full original timeline: their initial encoder seek
does not turn the playlist into a cropped stream. Video and mesh HLS therefore
use zero timeline offset and seek to the bookmark after metadata is available.
HTTP progress reporting waits for that initial seek instead of overwriting a
saved bookmark with zero. Progressive MP3 is a separate cropped stream whose
browser clock starts at zero, so only that profile adds its requested offset.

The current ordinary HTTPS lease adapter accepts local library files and rejects
live/infinite sources. Its Live TV view therefore explicitly offers browsing
only; attempting live playback cannot stop an existing library player or create
a doomed lease. A stale video bookmark beyond the returned finite duration starts
at zero with a visible notice and restores progress reporting deterministically.

## YouTube catalog destinations

An exact YouTube video returned by the catalog can open in Bluefin through
YouTube's official IFrame Player API. This is a provider player with YouTube's
controls, branding, playback restrictions and account requirements. It does not
feed a provider page into the library decoder or acquire a media download.

Libraries & sources accepts explicit channel, handle and playlist identities through the shared Rust parser. Catalog browsing begins after the user chooses **Agree and browse YouTube**. Its anonymous same-origin metadata request contains no cookies or account headers, rejects redirects, and is limited to 64 KiB and 30 seconds. Four pages of at most 20 rows remain resident; lightweight exact-cursor positions allow automatic forward and backward loading. Repeated playlist videos keep separate occurrence IDs. Expired cursors, missing provider configuration and unavailable sources remain explicit states with Refresh and the original provider link.

Each row's source identity and current per-video eligibility are validated by Rust. Choosing **Open video** uses the existing fresh single-video admission before the player opens. Source opt-out, navigation, account changes and page exit cancel the active catalog request. Adding a source only parses and stores its public identity; it does not open the player or authorize media access.

The browser loads the API only after the user selects **Play in Bluefin**.
The original exact link remains available, including when embedding is denied,
the video is unavailable, the API fails, or the page has a file or opaque origin.
The iframe and API script explicitly send only the embedding HTTPS origin as a
referrer. The rest of the page retains its no-referrer policy. The player is
destroyed on close, navigation, account change and page exit; background tabs
pause it. Catalog refreshes do not recreate a running iframe.

The main static route in `apps/ferrofin-server/src/lib.rs` uses `ServeDir`
with transformation, cache and compression layers, without a Content-Security-Policy
header. Separate account, passkey, mesh-link and plugin policies are unchanged.
A deployment that adds a stricter proxy policy must permit the official YouTube
frame and API before embedding can work; an API timeout still exposes the exact
external link.

This is an authored integration with regression coverage, not live playback
qualification. Forge must execute the browser regression suite, followed by
actual browser checks for a permitted video, an embed-denied video, keyboard
focus, small-screen layout and teardown under the deployed response headers.

Official contracts checked 2026-11-27:

- [IFrame Player API](https://developers.google.com/youtube/iframe_api_reference)
- [Embedded player parameters](https://developers.google.com/youtube/player_parameters)
- [Embedded player requirements](https://developers.google.com/youtube/terms/required-minimum-functionality)
