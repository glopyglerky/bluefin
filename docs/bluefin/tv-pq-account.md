# TV library accounts over the mesh

Common web TV and Vega reuse the existing universal account owner for library
access. They accept a Bluefin device invitation or display an approval request
that another signed-in installation confirms. Resume preserves the saved
request identity and its uncertain outcome. A connection code cannot select an
arbitrary URL, supply a private key or introduce a bearer header.

The account owner retains the pinned endpoint, post-quantum certificate, device
identity and session grant. JavaScript receives an opaque `bluefin-mesh-v1:`
handle and the authenticated viewer identifier. Library pages, search, queues,
artwork and `/Bluefin/Connect/Devices` use the same captured PQ session. There
is no private-library HTTP fallback. A missing TV playback capability leaves
catalogue and connected-device controls available.

## Two existing authorities

The library account and standalone device-link owner retain separate
installation records. This preserves the existing universal architecture and
does not replace, export or migrate an existing key. Signing out closes
library access. Directly paired devices, explicit notification groups and
per-recipient resource grants remain managed in Connect. A received notice or
a successful account connection creates no standalone sharing permission.

On Vega, `/data/bluefin-native-account` is the fixed account vault. It uses
private Unix directory/file permissions, an exclusive process lock, synced
revisions and the existing journal comparison checks. `/data` is the documented
app-private persistent location; these checks do not establish a hardware
keystore or encrypted filesystem. Desktop HOME/XDG fallbacks are not used by
the Vega feature.

Common web TV checks the actual installed Tizen/webOS caller, or a secure HTTPS
application context. Its account journal has a separate IndexedDB database and
exclusive page lease from the standalone peer journal. A nonextractable
WebCrypto AES-GCM storage key encrypts bounded records with record-specific
authenticated data. The device identity itself is encrypted data, not a
hardware-backed nonexportable signing key. The installation record survives
ordinary sign-out. A runtime without WebCrypto, IndexedDB and exclusive locks
fails visibly; it does not downgrade to an unprotected or temporary identity.

## Retirement and bounded work

Vega's existing C++ worker submits and polls short account jobs. Rust owns the
asynchronous networking. Four ordinary jobs share a bounded admission budget;
cleanup has reserved admission and coalesces repeated requests. Stop fences
an in-progress decoder before it waits for that decoder's drain. New playback
waits for the preceding decoder to finish. Catalogue and artwork share the
same presentation-side read budget, so a grid does not overwhelm the native
owner. Queued reads are cancelled when their account changes. Account and peer
commands share the SDK's short-call queue; cleanup can overtake ordinary queued
reads without occupying that native worker with network I/O.

Sign-out and saved-request cancellation remain callable while another action
is waiting. Account retirement starts before waiting for visual decoder
destruction. The durable retirement intent survives app suspension. The page
owner also retains a transition slot until a stale connection result has
closed its endpoint, preventing an old Resume from closing a newer owner.
The shared browser installer checks its cancellation generation before and
after endpoint creation. Requests and stream creation recheck the current
account after awaiting their response.

Native suspension registers a close in the shared account operation queue
before returning to the caller. New account transitions stay fenced until the
previous operation and resource close finish. Vega waits for that receipt before
publishing completion. Browser startup and lazy engine loading check the current
page lifecycle before entering Rust, so a delayed startup cannot reopen an
account after the page is hidden.

## Private media path

The existing production NAS source-pin composition creates TV leases through
`POST /Bluefin/TV/v1/leases`. The media router accepts only the exact
`/Bluefin/TV/v1/media/<lowercase-64-hex-grant>/<canonical-u32-resource>` route
for PQ media GET/HEAD. Queries, extra separators, encoded traversal and resource
aliases are rejected. Source pinning and current playback policy remain in
the existing server backend.

Each lease retains the authenticated transport endpoint. Every PQ media request
must present the actual current caller matching the lease's token, device,
viewer and endpoint. The private transport origin is preserved into scoped
source dispatch. A shared unspecified-IP placeholder is never used as peer
identity. Server revocation and ordinary current user/library permissions
continue to apply throughout playback.

Vega gives its native decoder a fresh literal-loopback capability for one
TV grant. All remote bytes still use the captured PQ account. Video replies
have a cumulative 16 MiB writer limit, independent of absent or dishonest
Content-Length. The local chunked response terminates successfully only when
the pinned remote response ends completely. Other TV grants and ordinary API
paths cannot use that capability. Audio uses the native streaming reader.

Common web TV pulls at most 8,192 bytes per Rust stream read. Its clear-HLS
loader bounds manifests to 1 MiB, binary resources to 16 MiB and concurrent
reads to two. Explicit abort stays silent; a live stalled segment gets one
timeout callback even after manifest preparation. Encrypted/key-bearing
playlists are rejected. Supported MP3/ADTS-AAC audio uses bounded MediaSource
append windows. Codec, seek, focus and lifecycle behavior require the actual
claimed firmware/runtime. There is no remote HTTP or entitlement fallback.

## Artifact and platform evidence

The `tv-web-host` engine is compiled from the shared Rust source. The pinned
wasm-bindgen 0.2.126, Metro 0.83.8 and Babel 7.29.13 lane bundles the already
locked hls.js 1.7.4 implementation as a classic script. The manifest binds its
original license, package integrity, actual entry bytes, WASM and generated
script. Staging refuses an old engine without the account exports. Every
served worker uses a filename derived from its actual SHA-256, and every
consumer is rewritten to that same immutable name. A worker upgrade does
not copy an old page's in-memory authority.

The engine uses the shipped Rust 1.99.1 target features and matching bindgen ABI.
Its actual linked feature requirements must be recorded with the artifact. It
does not claim compatibility with older or MVP-only WebAssembly runtimes.

Focused tests cover strict command decoding; delayed Resume/suspend disposal;
cleanup under ordinary-job and retained-reply pressure; captured PQ media
reads, size bounds and retirement; server live-caller/endpoint authorization;
exclusive encrypted custody; stale catalogue/NAS responses; and decoder
timeouts. TypeScript validation uses the pinned React/Kepler definitions.
Those results do not establish a Vega C++/sysroot link, `.vpkg` installation,
TV firmware WebCrypto/lock availability, native decoder behavior or a physical
two-device account/playback journey. Record those gates for the exact final
source and package before claiming installed platform acceptance.

Roku's current account transport is outside this adapter followup and still
uses its existing HTTPS implementation. This work does not establish complete
Iroh account parity on a runtime that cannot load the native/WASM engine.
