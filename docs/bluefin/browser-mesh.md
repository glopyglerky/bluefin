> Current progressive presentation and temporary-by-default sessions are documented in [progressive-web.md](progressive-web.md). The transport and protocol details below remain applicable; remembered storage is now explicit opt-in.

# Browser mesh connections

## What this source adds

The Rust/Wasm Bluefin application accepts the same invitation capsule as the
native clients. A launch link places that capsule in an HTTPS URL fragment.
The page removes the fragment before loading the Wasm application or media
scripts. A native client importing this link extracts the capsule locally
without visiting the web origin.

The browser implementation uses iroh 1.4.1 with its default discovery and
relay choices disabled. It connects only through a relay selected by the
application's separately supplied allowlist. Browser iroh is relay-only.
The browser sandbox does not expose the UDP sockets used by native iroh
for direct connections.

The inner connection shares the native device identity and TLS verifier
source. It requires the pinned certificate, TLS 1.3, X25519MLKEM768,
TLS13_AES_256_GCM_SHA384 and ML-DSA-65 device authentication. Early data,
resumption and classical fallback remain disabled. The browser supplies a
web clock to rustls and browser-compatible timers to iroh operations.

These are authored integrations. Read the exact-source Forge receipt before
claiming an accepted build or browser journey. A successful Wasm compile
does not establish browser passkeys, relay interoperability or playback.

## Browser trust and launch

The HTTPS certificate authenticates the page that loads the application.
The invitation authenticates a different object, the application peer.
Both checks matter. A QR code does not make a self-signed website trusted,
and an iroh certificate pin does not replace browser certificate validation.

Deploy the static shell under an existing publicly trusted HTTPS origin.
The owner can use normal ACME certificate issuance, including DNS-01 when
the web server is not publicly reachable for HTTP validation. Certificate
issuance does not itself make the browser able to reach a private address.

An example launch is:

`https://app.example/web/bluefin/#bluefin-connect=MC1-...`

The request to the static host contains the path but no invitation fragment.
The page and its code still handle the capsule, so the application origin
and its delivered code remain part of the trust boundary. No third-party
QR decoder or upload service is used.

No certificate-warning bypass, mixed-content fallback or automatic custom
CA installation is implemented.

## Admission and local state

The application loads `mesh-policy.json` from its own HTTPS origin with
redirects and ambient credentials disabled. The shipped policy enables only
these two application-approved relays:

```json
{"version":1,"enabled":true,"relays":["https://use1-1.relay.n0.iroh.link./","https://usw1-1.relay.n0.iroh.link./"]}
```

The packaged content security policy permits the matching relay origins.
An invitation cannot expand that allowlist. A direct-only invitation or
one with no admitted relay fails before Begin can claim it. An operator may
replace this policy with another reviewed allowlist or disable browser pairing.

The browser stores one protected connection journal in IndexedDB. An
origin-bound, nonextractable WebCrypto AES-GCM key encrypts its contents.
The journal uses compare-and-swap revisions so tabs cannot silently
overwrite a different device identity or signed request.

The journal retains the device identity and Begin/Finish operation IDs
before sending Begin. It retains the exact signed Finish before sending
Finish. An unknown Finish outcome retransmits those same bytes. Once
accepted, the journal replaces the invitation with the device-bound
session descriptor and removes its secret.

This protects stored bytes against accidental plaintext disclosure. It
does not make a compromised application origin harmless. The origin's
running code can use the key and receives decrypted state while the app
runs. Browser storage availability and eviction remain platform behavior;
a browser installation is not a promised durable storage server.

## Pairing and reconnection

The primary browser journey is:

1. Open the trusted HTTPS launch, paste a code, or import a PNG/JPEG QR.
2. Check the service, expiry and admitted browser route.
3. Save identity and operation IDs, then claim at the existing account owner.
4. Verify a passkey at the exact origin supplied by the pinned peer. If the
   existing account has no passkey, the same connection page first verifies its
   password and creates a passkey. The account is preserved; no settings visit or
   new account is required.
5. Save the exact Finish and send it through fresh mutual TLS.
6. Save the public device descriptor and load the authenticated library.

Connect opens the existing HTTPS passkey continuation when the app and RP
origins differ or the existing account needs its first passkey. The click
reserves an inert window before asynchronous work and clears its opener before
navigating to the validated account page. Ordinary same-origin assertions and
registrations prompt directly in Bluefin. Both routes finish the connection
automatically after authentication.

The bridge stores proof for the original device's pending challenge. Its
fragment includes the exact parent origin and a fresh random return nonce,
which the bridge removes from the address before requesting options. A
postMessage handshake binds the parent and child WindowProxy, origins, challenge
and nonce. Only successful verification sends the matching completion notice;
no credential, password or bearer returns to the app. The notice allows the
original device to send its signed Finish; the server remains authoritative.
The bridge can confirm an already verified, still-live request after a lost
reply without registering another passkey.

A blocked or closed sign-in window leaves Resume connection in the original
page. Waiting is bounded to ten minutes, and dismissal, account retirement or
page exit removes the message listener and closes the window. Bluefin never
reopens it without another explicit action. Resume refreshes the protected
journal first, so an uncertain Finish replays its exact saved bytes before
considering another platform prompt.

Signup requests keep a separate protected handle while administrator
approval is pending. They do not repeatedly redeem the invitation.

Resume reloads protected state and reauthenticates the peer. A sign-out
request closes local media and endpoints before any fallible storage or
remote step, retains a revocation request ID, and waits for the peer's
device-bound revocation acknowledgement before clearing the journal.
Failure preserves the difference between local shutdown and confirmed
remote revocation.

New controls and media streams refresh the protected journal. Cross-tab
journal notifications, explicit retirement notifications and foreground
checks stop a replaced or retiring connection. The live server remains
the authority for account access and revocation.

A first-passkey account_verification response always uses the bound HTTPS
continuation, even when the application and account page share an origin. Its
origin, path, challenge and capability are validated before display. It cannot
reach direct WebAuthn or be treated as account proof. Ordinary same-origin
assertion and registration keep their direct WebAuthn route. After the account
page succeeds, Finish still requires the original saved device key.

## Library, playback and invitations

The existing Rust controller dispatches a mesh session through the device
connection. It cannot serialize its local mesh reference into an HTTP
Authorization header. Ordinary HTTPS account sessions keep their existing
transport.

For mesh playback, the existing media worker sends a scoped request to
the owning browser document. Rust opens the pinned media request and
returns one bounded 8 KiB chunk for each stream pull. The worker receives
no device seed or account bearer. It retains the existing item scope,
Range forwarding, HLS URL rewriting, idle deadlines and stream limits.
Cancel, account retirement and sign-out close the corresponding Rust
connection.

The Account section can create a one-use code for another device of the
current account, display a Bluefin QR, save its PNG, or copy its code or
browser launch link. The UI checks the authority's status and hides a
claimed or expired code.

This account-login capability must not be relabeled as permission for a
different person to access the sender's account. The broader user request
for pairwise resource sharing needs a distinct principal and scoped grant.
A-to-B plus B-to-C must not grant C access to A. This source does not
establish that new resource-sharing authority or a browser storage owner.

## Required qualification

Use the current admitted Forge lane and exact committed lockfiles.

- Native shared codec and transport regressions, including launch-link and
  web-QR round trips.
- `mesh-connect` browser/images Wasm compile.
- `bluefin-universal` Wasm compile and matching wasm-bindgen generation.
- JavaScript syntax checks for the platform bindings, player, media worker
  and passkey continuation.
- Real trusted-HTTPS browser plus admitted relay: Begin, user-verified
  passkey, Finish, library request, audio playback and media seek.
- Wrong pin, wrong device, unadmitted relay, unavailable relay, direct-only
  invitation, expired code and simultaneous redemption refusal.
- Forged completion messages, blocked or closed popups, passkey cancellation,
  timeout, repeated completion, and same-origin direct authentication.
- Lost Begin, browser verification and Finish replies, reload during each pending operation,
  concurrent tabs, database unavailability, sign-out during media, and
  restored pending revocation.
- Browser navigation/back/refresh without invitation secrets in requests,
  page URLs after startup, logs, service-worker messages or media URLs.

The static shell does not currently provide an offline application cache.
It also does not embed a durable per-installation library/storage authority.
Phone-only import, background peer service, friend resource grants and
Music Assistant/Home Assistant integration belong to the wider work.

## Primary sources and pinned mechanisms

- [iroh browser documentation](https://docs.iroh.computer/languages/wasm-browser):
  relay-only browser connectivity, default-feature requirements and E2E
  encryption through relays.
- iroh 1.4.1, `src/endpoint.rs`, read from the retained checksum-verified
  crate archive: explicit relay mode adds a relay transport after clearing
  defaults; browser builds omit native IP transports.
- rustls 0.23.46, `src/client/client_conn.rs` and
  `src/time_provider.rs`, read from the retained crate archive:
  configurable time provider with the existing strict verifier.
- n0-future 0.3.2 and web-time 1.1.0, read from retained crate archives:
  browser timers and wall time.
- [WebAuthn Level 3](https://www.w3.org/TR/2026/REC-webauthn-3-20260825/):
  secure contexts and exact RP/origin validation.
- [Let's Encrypt challenge types](https://letsencrypt.org/docs/challenge-types/):
  DNS-01 domain control for servers without public HTTP validation.

The existing provider provenance and licenses remain in
`vendor/rustls-provider-rustcrypto-pq/PROVENANCE.json`.
The application remains GPL-3.0-only. The browser platform APIs and
cryptographic dependencies remain part of the implementation boundary;
this source makes no whole-stack memory-safety or distribution-clearance
claim.

## Installation and invitation recovery

The standalone web manifest launches at the application root without an
invitation, credential, device seed or retained request. Installing the web app
does not move the browser journal to another app. Open the new installation and
rescan the original QR before beginning its own device connection.

The install page opens separately from an unclaimed invitation. It keeps the
original tab and never puts the invitation into a store URL. Native links are
offered only for configured, platform-allowlisted destinations. An empty
configuration means that this page has no public native download. It does not
invent a TestFlight join URL or claim that a beta is available. The page also
explains how an already invited tester can use their private TestFlight email on
iPhone or Apple TV. A Bluefin connection invitation does not add an Apple tester.

The Rust capsule check validates expiry and application purpose without creating
a device, selecting storage, claiming Begin or making a network request. Once
Begin may have started, the view suppresses installation and native-app handoff
and retains Resume and Restore. A lost response must use the existing journal.
Only a confirmed empty journal reopens the fresh invitation controls.

Resume connection retires a saved pairing whose invitation or passkey
deadline has elapsed only when no Finish was durably prepared. A fresh valid
invitation can also retire that expired pre-Finish attempt in the same selected
storage. Retirement saves an empty journal at the exact loaded revision; a
concurrent tab's newer request makes that save fail and keeps recovery locked.
The storage choice is preserved, and the sender must issue a fresh invitation.

A prepared Finish is saved before transmission and remains recoverable after
expiry. Continuing replays its exact bytes; it does not clear the journal or create a
different device. Pending administrator approval and connected sessions also
retain their existing recovery and sign-out paths.

Issued invitations show their returned expiry. A separate presentation timer and
a foreground check remove an expired QR even if the status request is stalled.
The server remains the authority. Expiry does not issue another invitation or
extend the old one; the sender explicitly creates a fresh one when the receiving
device is ready.

Qualification must exercise the packaged HTML with its matching Rust Wasm
artifact, private or public TestFlight installation and return, an invitation
that expires during installation, an uncertain Begin, and a suspended issuer
page. The progressive-view tests cover these presentation boundaries, not actual
Apple distribution, passkey hardware or network delivery.

Apple's current tester steps:
https://testflight.apple.com/
