# Standalone device links in the common TV application

The common TV client uses the existing Bluefin device-link/2 protocol and peer-media runtime. The main Bluefin fin creates one invitation for this installation. A used or retired invitation returns to the fin; another explicit selection creates the next invitation. Manual library account setup remains a separate action.

A device link identifies two Bluefin installations. It does not copy a library account or authorize access through a third device. Sharing a song requires an explicit file selection, an already linked recipient, a separate expiring grant, and recipient review before playback.

## Runtime requirements

| Host | Identity and ownership | Peer audio path |
| --- | --- | --- |
| HTTPS application | Secure context, WebCrypto, IndexedDB and an exclusive Web Lock | The existing acknowledged range service worker and native media decoder |
| Installed Samsung application | Native application ID BluefinTV1.app, package BluefinTV1, fixed local resource root, WebCrypto, IndexedDB and Web Locks | Native MediaSource for supported MPEG audio or ADTS AAC |
| Installed LG application | Native caller ID org.bluefin.tv, Palm service bridge, fixed local resource root, WebCrypto, IndexedDB and Web Locks | Native MediaSource for supported MPEG audio or ADTS AAC |
| Hosted Vizio candidate | The HTTPS requirements above, subject to the actual partner runtime | The HTTPS range path; partner packaging and firmware acceptance are separate |

An arbitrary file URL, HTTP page, changed resource root or missing storage/ownership capability is refused. The application does not substitute a temporary identity or a server-account QR. Support depends on the actual firmware capabilities, not only on a platform name or user agent.

The installed-app exception checks the native caller information exposed by each platform. It does not claim a hardware attestation API. The saved journal is encrypted with a nonextractable WebCrypto key and updated with a revision check in an IndexedDB transaction. The exclusive Web Lock remains held until the Rust owner has retired its listeners and media endpoints.

## Connection and retirement

The TV supports manual code entry and native file/camera input where the runtime provides them. Images are passed to the existing bounded Rust QR decoder. QR appearance changes use the same shared fin renderer and invitation.

An interrupted claim retains its original request and phase. An uncertain transport outcome exposes Resume; it does not create another claim or delete the journal. Backgrounding retires the displayed invitation, shared file output and received playback. Foregrounding reads the saved status without automatically issuing another invitation or resubmitting a claim. Page retirement invokes the existing Rust endpoint cleanup.

The TV remote can focus the fin, code fields, linked peers, grant controls and manual-code disclosure. Updating an invitation preserves the focused control and page position.

## Explicit peer audio

The sender validates a user-selected, playable, unprotected local audio file through the shared import and fingerprint path. Provider URLs, account credentials and another peer's cached media are not import inputs.

The recipient uses an opaque handle bound to the linked sender, resource and expiring grant. Each read is at most 8192 bytes and passes through the existing authorization and expiry checks. Idle playback probes one actual byte so sender revocation is detected even while native audio is buffered.

The HTTPS player uses the existing range worker, including generation acknowledgement, renewal and retirement. Installed file-origin applications cannot assume a service worker. Their adapter therefore supports only a format the native MediaSource implementation explicitly admits:

- MPEG audio (audio/mpeg).
- ADTS AAC (audio/aac).

Other formats produce an explicit capability error and close the grant. The adapter does not buffer a complete recording or invent a byte-to-time conversion. It retains a bounded native window and tracks appended byte batches. A seek inside that window uses the native clock. A seek outside it reopens the exact range from byte zero and lets the native parser discard earlier frames, with a 60-second preparation limit and a bound on bytes without observable parser progress. A distant seek may therefore fail on a slow source; the current UI reports that failure.

Stop cancels decoder preparation, waits for the exact peer close and worker cleanup, and blocks replacement playback if retirement is unconfirmed. Account promotion waits for old playback retirement before publishing the new account identity. Peer playback never sends library playback reports.

## Build and package boundary

Build the narrow engine from the existing universal crate with --no-default-features --features tv-web-host --lib --target wasm32-unknown-unknown, using the normal locked build environment. The ordinary browser export module is excluded only for this feature; the protocol, journal and grant implementations are shared.

Use Rust 1.99.1's shipped target features consistently. Disabling `reference-types`, `bulk-memory` or `multivalue` only in application flags does not remove those features from the shipped standard library and C objects, and can break the matching wasm-bindgen runtime. Record the actual linked module's feature requirements. This is not an MVP-only or old-firmware compatibility claim; the installed runtime must compile the qualified module. Unsupported runtimes fail with update/reinstallation guidance and have no alternative account transport.

Run the pinned wasm-bindgen 0.2.126 tool with --target web. Then use:

~~~text
node apps/bluefin-smarttv/tools/bundle-device-engine.cjs \
  <qualified-bindings> <verified-vega-node-root> <new-work-dir> <new-engine-output>

node apps/bluefin-smarttv/tools/stage-common.cjs \
  <repository> <qualified-policy-wasm> <qualified-device-engine> \
  <tizen|webos|vizio|browser> <new-output>
~~~

The bundler uses the retained Metro 0.83.8, Babel 7.29.13 and hls.js 1.7.4 dependencies. It does not install packages or fetch code. It checks every generated import against the local input inventory, replaces the generated default WASM locator with an unusable sentinel, and produces a classic script. The application always supplies the exact local WASM bytes. This avoids relying on ESM imports from packaged file origins.

The assembler includes the complete engine, existing portable TV policy WASM, exact light/dark fin PNGs, immutable media worker named from its served SHA-256, all catalog/Sports modules and the unchanged approved public relay policy. It refuses an existing output directory, missing source, changed engine bytes and symlinked inputs. Any private relay configuration remains a separately bound deployment input.

The older Vizio staging entry point now also requires the qualified device-engine directory. Its output remains a hosted candidate; it is not a claim of Vizio partner signing or acceptance.

## Acceptance

Source checks and mock fixtures cannot establish TV firmware support. Qualification must compile the actual tv-web-host WASM, run wasm-bindgen and the retained bundler, verify the full package inventory, and exercise the actual runtime.

The focused fixtures cover native caller/root rejection, encrypted journal persistence and exclusive ownership, uncertain claim recovery, the main fin and separate manual account route, background retirement, late open/worker replies, blocked cleanup, decoder-start cancellation, byte backpressure, revocation and exact package membership. A real two-instance test must additionally verify the branded QR, confirmed claim/acknowledgement, restart recovery and explicitly granted audio playback without personal pairing data.

## Platform and build references

- [Samsung Tizen Application API](https://developer.samsung.com/smarttv/develop/api-references/tizen-web-device-api-references/application-api.html): current native application and application-info identity.
- [LG webOS TV API](https://webostv.developer.lge.com/develop/references/webostvjs-webos): native caller ID and application root. The official webOSTV.js implementation reads PalmSystem.identifier for the caller ID.
- [wasm-bindgen JavaScript snippets](https://wasm-bindgen.github.io/wasm-bindgen/reference/js-snippets.html): generated local snippet imports.
- [Metro bundling API](https://metrobundler.dev/docs/api/): the existing one-shot runBuild interface.
- [Babel 7 core API](https://v7.babeljs.io/docs/babel-core): source parsing and the bounded generated-locator AST transform.


## Library account authority

The same narrow engine now exports the library account Connect state machine
and its captured PQ stream reader. [TV PQ account](tv-pq-account.md) describes
the separate account installation journal, live caller authorization and media
bounds. Direct device links and library sign-out are separate controls. The
assembler rejects an older engine without the account exports or the original
HLS license. Its receipt records the actual served worker, engine and dependency
hashes; worker updates never transfer in-memory authority to an old page.
