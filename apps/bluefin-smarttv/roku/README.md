# Bluefin for Roku

The SceneGraph client opens public Home, TV Shows, Movies, Music, Sports, Live TV,
Search and Libraries & sources without an account. A connected library remains
available through the existing account and leased-playback adapter.

The reviewed catalog is the deterministic export of the portable Rust catalog.
The client checks current source switches, the explicitly selected content
country and removed titles before browsing or playback. The bundled LibriVox
books retain all 37 and 35 chapters. Additional pages, added RSS/OPDS/PeerTube
sources and current ESPN data use the anonymous public-read service. Packages
receive its HTTPS origin from deployment configuration; the checked-in
source/public-service.json deliberately contains no deployment address.

PublicTask never receives an account token. It enforces request and response
bounds, certificate verification, deadlines, cancellation and a service retry
delay. The service runs the shared source parsers and public DNS policy.
Reviewed pages remain available when no online service is configured. Live
provider failures are displayed as failures, not empty schedules or playable
titles.

The native Audio and Video nodes consume fresh plans. Complete audiobook
collection is bounded to 128 pages and 500 unique chapters. Every chapter
selection, Next, Previous and repeat resolves a fresh plan under current source
settings. Stop invalidates the pending generation before stopping the player.
Source/country changes, removed books and account transitions retire playback.
The saved queue contains bounded catalog metadata, never resolved streams,
headers, tokens or leases; restoring it requires an explicit action. Catalog
navigation and audio requests have separate lifetimes.

Roku supports native file playback and reviewed streaming manifests. Added
sources using HLS/DASH manifests, books requiring a browser/PDF/EPUB reader, and
provider-hosted pages offer their original source URL. This adapter does not
claim a native browser, Rust/WASM device-link listener or PQ peer-media host.
Those capabilities require a supported platform transport and cannot be replaced
by account QR codes or by the anonymous public-read service.

The landscape interface uses the approved fin in both appearances, a category
rail, native remote focus, licensed artwork, bounded screen history and the
navy/silver/periwinkle palette. Guide time uses a four-pixel periwinkle bar.
Sports supports seven leagues, dates, scores, standings, teams, local following,
game summaries, statistics and plays.

## Qualification

bsconfig.json builds an unsigned package without deploying it. Compiler and
package success do not demonstrate playback on hardware. The runtime walkthrough
must cover both appearances, all categories, D-pad navigation and Back, full
book playback/Next/Previous/repeat/Stop, a source switch during resolution,
source and item removal, restart restoration without autoplay, added feeds,
current Sports, Free TV, and connected-library handoff. Public source HTTP
requests must carry no account credentials. Pairing and camera acceptance on
other platforms are separate from this Roku package.

Reviewed whole-text books use the native reader described in [TV books](../../../docs/bluefin/tv-books.md). The source and explicit country settings remain in force throughout reading.

## Public YouTube catalog

Channels, handles and playlists now use checked, bounded metadata pages and device-local source settings. Videos retain the official publisher/app handoff described in [TV YouTube](../../../docs/bluefin/tv-youtube.md). No embedded TV playback is implied. Actual source-matched SDK and device qualification remain separate from source review.

## Explore sports

Explore sports retains the seven league shortcuts and uses the existing anonymous Rust service for the provider sport/competition/event/contest hierarchy. Team pairs, athlete and roster matches, tournament sessions and paged leaderboards keep their exact identities. Four 20-row pages are resident; renewed cursors retire dependent tokens, failures retain exact retry points, and five empty pages require explicit Continue. Only focused competition names are hydrated, with a 128-entry bounded cache.

Supported team summaries load separately and preserve the base result on failure. Paired stats, retained plays, actual drive grouping and provider-reported field/base state never imply a broadcast grant. Coverage links display the exact parent-event URL for another device; there is no unsupported Roku browser or extracted stream claim. Follow stores canonical competition/kind/participant identities on this TV, shares legacy seven-league team state, and caps the combined set at 256. It does not enroll APNs or sync an account.

The authored tests/public-sports-discovery-cases.brs cases exercise normalized identity, phase/play/field/coverage binding, cursor renewal/backfill/empty continuation and legacy typed-follow migration. Load them with the two public policy sources. Actual BrightScript compilation and device navigation remain release gates.
