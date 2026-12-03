# Vega native build

The development toolchain uses official Vega CLI 1.4.9 and SDK/VVD 2.0.13986.
The SDK-generated React Native 0.83 template supplies the configuration,
with `react-native-kepler` 4.0 and `react-native-w3cmedia` 2.3.5. The lockfile
pins the dependency tree. Install the SDK through Amazon's official process
and review its applicable license. SDK implementation, system bundles,
proprietary assets, signing profiles and generated packages stay outside Git.

From `apps/bluefin-smarttv/vega`, with the licensed CLI on PATH, an external
build directory selected, and `BLUEFIN_VEGA_CONNECT_ARCHIVE` bound to the absolute
path of the qualified Vega-target PIC `libbluefin_universal.a`:

```text
npm ci --ignore-scripts --cache <generated-output>/npm-cache
vega project doctor
npx tsc --noEmit
node --test session.test.mjs media-policy.test.mjs device-connect.test.mjs
CMAKE_BUILD_PARALLEL_LEVEL=2 npx react-native build-vega --build-type Release --target aarch64 --max-workers 2 --additional-native-options="--no-profile"
vega exec vpt validate build/aarch64-release/bluefinvega_aarch64.vpkg
```

The React Native release build bundles JavaScript and Hermes into the vpkg.
`vega build` alone is not sufficient to establish that the app is bundled.
`--no-profile` creates a development package; it does not establish signing,
installation eligibility, certification or store readiness.

`HlsPlayer.ts` adapts Apache-2.0 hls.js 1.7.4 to public Vega MediaSource,
SourceBuffer and native-surface APIs. Keep the dependency's license. Workers
and progressive fetching are disabled. Requests are restricted to the exact
opaque media grant. Foreign grants, queries, fragments, reported redirects
and encrypted playlists are rejected. Private library HLS uses an exact TV-grant
loopback bridge whose remote bytes always travel over the captured pinned PQ
account. That writer caps each video response at 16 MiB independently of
Content-Length. It emits the final chunked-HTTP terminator only for a complete
response. This bounds allocation before Kepler's whole-body Fetch reader.
The separate public HTTPS loader retains its existing post-read size check;
that public path does not acquire a private account capability. Fetch redirect
behavior, MSE adaptation, captions and real playback require native testing.

The shell uses the existing Rust account state machine through a bounded native
submit/poll port. Connect accepts a device invitation or approval code. Account
identity, session grants and server routing remain inside Rust; JavaScript holds
an opaque owner handle. Library requests and the connected NAS controls use
that captured PQ account. Queue load/save uses account-scoped revisions. Source audio and
subtitle choices require a new lease with the selected indices and position.
The guide can display programme data, but does not admit live sources.
Automatic queue advance, shuffle/repeat and caption rendering remain unqualified.

The candidate targets Vega OS 2.0. Earlier development SDKs do not establish
previous-GA runtime support. Validate actual native output, media focus,
remote navigation, Back, suspend/resume, account changes and cleanup on each
claimed platform. A successful build or package validation is not a runtime
result. Retain machine-specific logs, package hashes and execution evidence
privately outside the source tree.


The in-app Connect module uses the retained SDK 2.0.13986's
`VegaUIReact-TurboModuleAPI` package, CMake's
`kepler_add_turbo_module_library`, and its exported
`autoLinkKeplerTurboModulesV1` hook. The own TypeScript specification and native
module are linked by the app's Kepler metadata. The pinned SDK helper selects
the export symbol. SDK headers and libraries are separate licensed build inputs.
See the [Vega Turbo Module guide](https://developer.amazon.com/docs/vega/2.0/create-turbo-module).

For arm64, qualify the Connect archive with the SDK's
`aarch64-linux-gnueabihf` C/C++ toolchain and its glibc sysroot. The Rust target
name is `aarch64-unknown-linux-gnu`. The existing qualified Rust lane should
produce the archive with `cargo rustc --locked --offline --release --lib
--no-default-features --features vega-device-links --target
aarch64-unknown-linux-gnu --crate-type staticlib`, using the Vega linker/sysroot
and PIC relocation model. The app calls
`bluefin_vega_connect_call` and `bluefin_vega_connect_free`. Validate the actual ELF machine, libc
symbol versions, native-static-libs link inputs, and position independence.
The app CMake build consumes that already built archive through its explicit
path and does not run Cargo. Bind the archive hash and exact source commit
alongside the SDK, CMake/link arguments, and package receipts. Verify that the
result exports the SDK autolink entry point and packages
`libBluefinVegaConnect.so`. An archive from the Apple-target or UI build is incompatible.

The Node Connect fixtures check Vega command and snapshot handling with scripted
native responses. The feature-gated Rust tests check snapshot redaction, native
input admission and the explicit vault lifecycle. Run the shared desktop
Connect, vault and peer-resource regressions with the same headless feature set. Product verification requires the real native module through
the approved build lane, package inspection, and two independent devices
through QR decode, prepare, peer save, confirmation, acknowledgement, restart,
expiry, and a previously used code. Also check the remote's focus and Back,
background retirement, Vega's private file permissions and directory fsync,
and sandbox access to the direct UDP route. Peer-audio decoding and media
permissions require their own platform qualification.

### Peer music on Vega

Press the Bluefin fin to open Connect. A linked device can send a shared-song code. Enter it, preview the title and press Play. The Vega W3C player uses the existing native peer reader's bounded loopback route. Stop and hiding Connect retire the current playback; outgoing shares retain the active app owner. Explicit revocation, unlinking and app suspension retire the corresponding grants. Received audio never becomes an outgoing source.

Outgoing sharing accepts independently owned audio provisioned into the app's private `/data` directory. The file must be named `bluefin-import-<name>.wav` and contain a canonical 16-bit mono or stereo PCM WAV at 44.1 or 48 kHz, up to 64 MiB. Select the exact file and one linked recipient. Vega has no integrated file picker or transfer surface for provisioning this file. A shared-song code is valid for that recipient until revocation or expiry.

### Installation-owned mesh controls

The React app root retains the native controller while the installation is
active. The Connect view opens and hides its presentation independently;
only app suspension/unmount shuts the controller down. The native adapter
exposes the same strict group/blob commands and status as the common manager.
The C++ request bound is 64 KiB so a 32 KiB base64 import fits, while native
pairing and audio inputs retain their smaller bounds. A response is limited
to 16 MiB so the full bounded grant list can coexist with the verified result
of a receive up to 4 MiB.

The native fixtures exercise app-owner retention across hide/reopen, bounded
private imports, rejection of symlink inputs, non-overwriting private exports,
and strict command decoration. Controller fixtures cover explicit groups and
grants, UTF-8 import limits and suppression of late presentation results.
The React/Kepler typecheck, native SDK link/package and physical Vega device
exchange remain distinct qualification steps for the exact final commit.


### PQ account ownership and retirement

See [TV PQ account](tv-pq-account.md) for custody, exact routes and capability
limits. The native account vault is fixed under `/data/bluefin-native-account`;
it does not inherit a desktop HOME directory. Vega's app sandbox, private Unix
permissions and the existing exclusive/CAS journal provide custody. No hardware
keystore or encrypted-at-rest filesystem property is inferred from `/data`.
The account installation key remains separate from the standalone device-link
installation key. No existing key is replaced or silently migrated.

The C++ port submits short jobs to the Rust owner and polls results. Network
work does not occupy its sole native invocation worker. Four ordinary reads
share a bounded admission budget; Stop, Discard and Logout have reserved
cleanup admission. Repeated stops fence preparation before coalescing their
drain. Sign-out starts account retirement concurrently with visual decoder
cleanup. App background keeps explicit durable retirement runnable, while
fencing normal reads and late connection results.
