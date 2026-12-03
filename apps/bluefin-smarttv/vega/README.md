# Bluefin Vega native candidate

Official Vega 2.0 template configuration, native VideoPlayer/surface lifecycle and an upstream Apache-2.0 hls.js adapter. See `docs/bluefin/vega-build.md` at the repository root for exact tooling, build steps, observed package qualification and runtime limits.

No installed playback, HLS/live parity or public release acceptance is claimed. SDK and native runtime dependencies remain separately licensed and outside source. No confidential adaptive-player wrapper is included.

## Public browsing and playback

The signed-out starting page now presents reviewed free movies, shows, music and
audiobooks, native public Sports, Live TV, dedicated Search/Explore, and Libraries
& sources. Landscape uses a television navigation rail; portrait uses a phone
navigation bar. Authored controls use only navy, silver and periwinkle, with
navy/silver inversion following the system appearance.

The packaged reviewed catalog is a deterministic Rust export. Its exact bytes
are compared with the current exporter during final catalog qualification. Its
source and item rights are retained. LibriVox's complete reviewed books contain
37 and 35 chapters. Master/source switches, explicit content country, custom
descriptors, removals and local team follows persist through the documented
Kepler AsyncStorage interface. Invalid stored settings disable public sources
until the user reviews them; unavailable storage is reported honestly.

Dynamic browsing uses POST /Bluefin/Public/v1/read with no account credentials,
cookies, redirect following or private playback reports. The service executes
the existing shared Rust parsers and public DNS policy. Built-in reviewed
offline pages and plans continue to work if the online service is absent.
Source windows retain four contiguous pages and actual cursors, with native
FlatList virtualization and automatic forward/back loading. A source can
explicitly add RSS, OPDS, PeerTube, a publisher catalog, M3U, website or YouTube
descriptor. Website/YouTube playback and unsupported document or adaptive
formats retain explicit original-source handoffs.

An explicitly selected public audio/video file uses the existing native
VideoPlayer. A complete audiobook queue retains metadata and resolves the
selected chapter's exact plan for every Next/Previous/end transition. Account,
source, parent-book and Stop changes fence late work. Full-screen Now Playing
retains controls while Playing Next is open. Failure to retire a predecessor
blocks another decoder until the app is reopened. The EBS channels retain their separate fixed-origin player. Fresh canonical
library and directory plans can use clear HLS on the exact admitted HTTPS
origin. Encrypted manifests, credential-bearing addresses and cross-origin
HLS children are rejected.

## Library account over PQ

Connect a library with a device code from a signed-in Bluefin app, or display
an approval QR and approve this TV from the other app. Resume uses the same
saved request and installation identity. The native Rust owner sends library,
queue, artwork, playback and connected-NAS commands over its pinned PQ account.
The UI receives an opaque session handle, never a bearer or selectable server.
Library access remains available when a deployment cannot offer TV playback.

The account's `/data/bluefin-native-account` vault and the standalone device
vault are distinct authorities. Signing out closes library access. Removing
a directly linked device or revoking its resources happens in Connect. These
app-private files use private permissions and an exclusive revision journal;
this is not a hardware-keystore claim. See the exact [TV account boundary](../../../docs/bluefin/tv-pq-account.md).

## Private package configuration

The public source ships public-service.json as schema1 with base null.
A deployment may replace that file during private package staging with a
single HTTPS origin: no credentials, query, fragment or path. The companion
private JSON and resulting package inputs must be hashed in build custody;
the deployment hostname must never be committed. Missing configuration is a
visible online-source limitation, not a request to sign in to a personal server.

The source-authored cases in public-client.test.mjs cover country/source
admission, complete chapters, removals, stale owner replies, serialized
preferences, exact custom cursors, four-page restoration, retry/body bounds
and direct native media plans. Actual SDK compilation, package execution,
provider reads, installed playback and visual acceptance are separate gates.

Reviewed whole-text books use the native reader described in [TV books](../../../docs/bluefin/tv-books.md). The source and explicit country settings remain in force throughout reading.

## Public YouTube catalog

Channels, handles and playlists now use checked, bounded metadata pages and device-local source settings. Videos retain the official publisher/app handoff described in [TV YouTube](../../../docs/bluefin/tv-youtube.md). No embedded TV playback is implied. Actual source-matched SDK and device qualification remain separate from source review.

## Full catalog and resource adapters

The complete provider catalogs, original text and image readers, four-page
windows, M3U sources and public channel directory are documented in
[TV catalogs](../../../docs/bluefin/tv-catalogs.md). The native source includes
these adapters; current SDK, package and device acceptance must still be
established for the exact final tree. The launcher icon is the unchanged
approved 512px web app icon, declared through the documented Vega image asset
reference.

## Standalone Connect

Connect from the catalog or app header, then select the Bluefin fin for a
one-use device code. Scan it on another Bluefin installation or enter a
code manually. Vega uses the shared Rust fin-and-wave QR renderer and the
existing mutually authenticated device-link protocol. A confirmed device is
saved before acknowledging the other installation. Expiration and leaving Connect
hide the code and attempt to retire its pairing listener. Interrupted
claims retain their request ID and can resume. Remove a saved device in the
linked-device list. A media-server account has its own separate entry point.

Vega reuses the headless desktop Connect controller, private vault and claim
journal. The native host fixes the vault location under Vega's
[app-private persistent file system](https://developer.amazon.com/docs/vega-api/2.0/README.amazon-devices_kepler-file-system).
The vault requires private Unix permissions and an exclusive process lock.
It commits bounded, synced revisions and refuses a substituted file or a changed
journal. The journal is protected by Vega's sandbox and file permissions.
Vega's JavaScript receives the code, expiry and public device fingerprints.
Identity seeds, private journal records and the relay policy stay in Rust.
The public build uses a direct route with an empty relay allowlist.

The package needs the matching PIC `libbluefin_universal.a` built with native
UI features disabled. See [Vega native build](../../../docs/bluefin/vega-build.md)
for the expected input and remaining checks. The active app owns one native
controller. Hiding Connect retires its displayed pairing code and current
playback while keeping outgoing shares and mesh protocols available. App
suspension shuts the owner down; resuming restores saved peers, routes and
explicit group choices. It does not restore expired or retired resource grants.

## Mesh groups and blobs

The Connect panel shows actual peer connection phases and route errors, plus
network retry and pause/resume controls. Notification groups require an explicit
linked-member roster. Create a group or enter its `BFG1-` code, choose members,
and approve it locally. Editing the roster, leaving a group or forgetting a peer
removes that permission. A received change notice grants no resource access.

Import text or a regular, independently owned `bluefin-import-*` file already
provisioned in the app's private storage. Imports are bounded to 32 KiB; symlinks,
non-files and parent paths are rejected. Select a directly linked recipient to
create a ten-minute `BFB1-` blob grant. Each grant can be shown or revoked
independently. Receives verify Bao content through the shared PQ channel and
accept up to 4 MiB, including valid empty blobs. An explicit Save writes the
verified result to a new private `bluefin-received-<hash>.bin` file without
overwriting existing files. Vega has no integrated external file picker.

Temporary source imports and grants retire when the mesh is paused or the app
suspends. Revocation prevents future reads; it cannot erase copies already
received. Large audio uses the separate shared-music controls, with explicit
per-recipient grants and independent playback cleanup. The same common Rust
manager supplies the native desktop, browser and Vega protocol decisions.

## All sports and leagues

Sports opens the provider directory. The remote can move through sport,
competition, date, event, contest, and participant pages. The existing league
scores and standings are available from the Sports mode switch. Signed-in
users can go directly to the connected Sports guide. Provider coverage opens
the verified event page, with broadcaster, market and rights status shown as
reported. An athlete or roster follow stays on this TV, alongside legacy team
follows.

Vega imports the same `apps/bluefin-universal/sports-discovery.js` module as
the browser. Metro watches the sibling `bluefin-universal` directory. When
staging a detached package source, preserve that sibling path and include the
exact shared model from the same integrated source commit. The source fixtures
also consume its existing synthetic test helper. The anonymous Sports routes
use the package's configured public service origin.
