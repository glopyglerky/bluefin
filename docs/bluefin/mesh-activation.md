# Mesh listener activation

The listener is opt-in through `BLUEFIN_MESH_CONNECT_CONFIG`, a bounded JSON
configuration file read by the server. An example shape is:

```json
{
  "secret_seed_file": "/private-bluefin-state/mesh/identity.seed",
  "bind_address": "192.0.2.10:4433",
  "relay_urls": [],
  "web_launch_url": "https://passkeys.example/web/bluefin/",
  "native_passkeys": {
    "rp_id": "passkeys.example",
    "origin": "https://passkeys.example",
    "android_origins": []
  },
  "allow_experimental_pqc": true
}
```

The example address and path are placeholders. The deployment owner must select
the actual service-owned state directory and an admitted bind address. The
existing identity store requires a private directory, refuses symlinks, maintains
a private seed file and holds an exclusive process lease for the listener's
lifetime. No system VPN is required.

The PQ provider is still explicitly experimental. Enabling the listener does not
approve any relay. Relay URLs must be chosen and admitted by the operator; the
server supports at most two, and the browser separately requires an enabled,
matching relay policy. An empty relay policy does not provide browser transport
reachability.

The packaged Apple apps and web client admit these two Iroh North American
relays from application configuration:

- `https://use1-1.relay.n0.iroh.link./`
- `https://usw1-1.relay.n0.iroh.link./`

A server owner can select one or both in `relay_urls`. This does not enable a
server listener by itself. A relay is a transport route, never an account grant:
the imported endpoint identity, pinned certificate, strict inner PQ handshake
and live account authorization still have to match. Invitation-provided relay
URLs outside the application policy remain refused. A custom deployment must
configure its own matching policies when using another relay.


For an already saved Apple app session with an empty relay list, request
composition can try the two approved application relays as temporary hints.
The endpoint ID, certificate pin, service, device key and account session remain
unchanged. This does not write the saved connection or alter a new invitation.
Nonempty unapproved hints remain subject to the ordinary refusal path.

The public relays have capacity limits. Operators who need predictable media
throughput should qualify a relay they operate or provision for that load.
A completed relay handshake establishes reachability, not a throughput or
availability guarantee.

`web_launch_url` optionally names a separately hosted HTTPS application page.
It accepts no credentials, query or fragment. If omitted, invitations use
`/web/bluefin/` at the configured published account origin. All rendered forms
retain one invitation capsule and one authority ledger; the capability travels
only in the URL fragment. Invalid launch configuration is rejected before
replacing the live issuer epoch.

The native passkey profile identifies the signed app distribution, independently
of the NAS address and its routes. The operating system requires a real associated
HTTPS domain even though ceremony requests use iroh. That domain is installed by
the release configuration; a user never types it. `rp_id` is a canonical lowercase
DNS name, `origin` is exactly `https://` followed by that name, and Android origins
are explicit nonzero SHA-256 signing-certificate hashes in
`android:apk-key-hash:BASE64URL_NO_PADDING` format. A QR, request, or relay cannot
change this trust configuration. The example domain must be replaced with the
distribution's verified associated domain and signing origins before deployment.

When a native profile is present, a NAS without `published_url` can use the profile
origin as internal compatibility metadata. No native ceremony needs an HTTP
connection to the NAS or that URL. Existing configured web RP metadata and old
passkeys remain in their original scope. Browser/PWA clients invoke WebAuthn in
the current application document only when its secure origin matches the
configured distribution origin. Hosting static files at an unrelated origin
does not grant permission to use that RP. Unsupported app associations or origin
configurations fail with an in-app explanation.

## Passkeys inside Bluefin Connect

### Approving another device in the app

An already signed-in account can approve another Bluefin installation without
an operating-system passkey ceremony. The receiving app creates a Bluefin
device request from its protected installation key and device name. The
default window is 30 minutes and the maximum is two hours.
Its request QR/code contains no NAS address, relay, account token or invitation
secret. Importing it only previews the requesting device. The signed-in owner
must explicitly approve access before Bluefin issues a one-use invitation bound
to that installation's public-key fingerprint.

The NAS account settings page and the universal app's Connections sheet accept
the same request code or PNG/JPEG image. The shared Rust parser bounds the input,
validates its checksum and deadline, and rejects screenshots containing different
codes. A request may be issued up to 30 seconds ahead of the importing device's
clock. The NAS grant is timed by the NAS, limited to two hours for device
approval, and expires no later than the request.
Neither interface asks a user to copy an internal fingerprint or enter a
server URL. The request's display name is untrusted; approve a request only for
a device you recognize. A first connection still requires an existing account
owner to authorize access. A signed-out device cannot grant itself a NAS account.

The receiver redeems the resulting `device_approval` invitation with a
`device_enroll` request over the existing pinned iroh/PQ channel. The NAS compares
the authenticated ML-DSA peer key with the fingerprint selected by the account
owner. It rechecks the current issuer epoch, invitation deadline and account
permissions in the transaction that consumes the invitation and writes the
session and exact-request receipt. Another key, a changed request, or a concurrent
attempt cannot obtain a second session. Exact retries recover the same active
session; revocation and disabled account access still take effect.

This path creates a Bluefin device session. It does not create an Apple,
Android or WebAuthn passkey, and it does not relax their distribution-domain
requirements. Login/signup invitations continue through the native passkey
flow below. Existing clients that supply their installation fingerprint
internally remain supported; the new interfaces use the shared request codec.

Migration 0058 adds a nullable device binding to the existing invitation table.
Old invitation rows keep a null binding and all prior migration checksums stay
unchanged. A candidate with this migration needs fresh migration and actual
server acceptance. After applying it, an older binary whose migration list ends
before 0058 refuses that database; rollback must preserve the new database and
use a separately retained compatible pre-upgrade database if the old binary is
restored.

### Native account passkeys

An authorized login invitation can target an existing account before it has a
native passkey. Codes, camera scans, and imported QR images enter the same
connection journal. Begin pins the NAS endpoint, certificate, and exact service,
proves the device through the mandatory PQ channel, and claims the original
one-use invitation. The app then requests native passkey options on that same
authenticated transport. There is no browser launch, NAS address field, separate
passkey settings prerequisite, or HTTPS fallback.

The native `passkey_options` envelope contains a fresh correlation `request_id`,
the original `challenge_id`, and an optional bounded account password. It is
parsed separately from receipted Begin/Finish requests, so a password never
enters a completion request digest or durable receipt. The response is
`passkey_options_result`, with the same correlation IDs and `passkey_options`:

| Field | Meaning |
| --- | --- |
| `kind` | `account_verification`, `registration`, or `assertion` |
| `rpId`, `origin` | Explicit server distribution profile; the app checks its bundled profile before invoking the platform |
| `accountBindingId` | Canonical nonzero 16-byte account binding encoded as 32 lowercase hexadecimal characters |
| `publicKey` | Standard WebAuthn public options; null during account verification |
| `username` | Existing account label when account verification is required |

An existing native passkey receives an assertion prompt. Otherwise the account's
existing password is verified through the normal account owner over PQ, and the
app immediately presents the platform's discoverable passkey creation sheet.
The password is never retained in the connection journal, pending ceremony,
response, or logs. Empty passwords are refused. An old passkey from another RP
cannot substitute for account verification; the flow explains supported account
recovery or administrator password reset, preserving the existing key. A code
alone never authorizes enrollment. Signup still follows the existing account
approval policy.

### Isolating independent NAS accounts under one RP

A common RP must not let an untrusted NAS request another NAS's credential.
The client derives a server identity from its protected endpoint ID, certificate
pin, and service. It then derives a 16-byte WebAuthn user handle from that identity
and `accountBindingId`. Both derivations are defined by
`ServerAddress::identity` and `ServerAddress::native_passkey_user_handle`. Route
hints, RP URLs, server-claimed database authority IDs, and account labels are not
identity evidence.

Before showing registration, each adapter requires `publicKey.user.id` to match
the locally derived handle. Before forwarding an assertion, it requires the
platform's `response.userHandle` to be present and match the same handle. An
assertion's user handle is not itself signed by WebAuthn; this check must run
directly on the trusted platform/browser result before it leaves the app. The
server separately scopes credential lookup and update to the configured RP,
pinned NAS identity, and stored account binding. The application cannot rely on
a handle supplied by the remote server without recomputing it.

Existing accounts use their account UUID as the initial native binding. Signup
allocates a binding before registration, persists it with the queued credential,
and retains it when the account owner approves the request. Native credentials
and old web credentials occupy explicit separate namespaces. A changed endpoint
or certificate cannot offer a credential registered for the old pin; those keys
remain intact for supported recovery. Offline and source identity also use the
pinned NAS digest plus account ID, so two servers sharing an RP and account label
cannot merge their protected caches.

### Completion and recovery

The native credential enters the existing device-signed Finish request. The app
saves that exact request before sending it. First-key registration, session
issuance, invitation consumption, and the completion receipt commit atomically.
Changed account credentials, remote-access policy, expired or revoked invites,
and stale issuer epochs still refuse a grant. Native selection disables the old
browser capability for that claim. Legacy browser endpoints remain available for
older clients and their original web RP; new native clients do not call them.

An uncertain Finish always resumes the original saved request before another
Options request or platform prompt. A definitive account/password change or
concurrent first-key enrollment receives a `finish_rejected` receipt only after
the server commits proof, under the same writer transaction, that this exact
request issued no grant. Its request ID, typed request hash, challenge, and
authenticated device must match; the unique receipt key cannot later become a
success. Lost negative replies replay deterministically, including after issuer
restart. The receipt also repairs a matching interrupted in-memory transition
without resetting a newer request.

Only that bound outcome permits a client to replace its prepared Finish. It
persists a fresh Finish ID and cleared native options before obtaining current
options or showing another platform prompt. Cancellation and expiry may retire
the proven unissued attempt; `account_unavailable` is terminal. A generic
`used`, `denied`, `invalid`, transport failure, or malformed/mismatched receipt
retains the exact saved request. In particular, a successful receipt whose
session is later revoked, expired, or forbidden remains a historical success
receipt and must never be reclassified as a no-grant outcome.

Begin, Finish, and signup status may make one
bounded automatic retry on transport loss with a fresh PQ channel and the same
request bytes. Password Options requests, authentication denials, pin/PQ failures,
and malformed protocol responses are not automatically replayed. Cancellation
keeps the recoverable journal without repeatedly reopening the platform sheet.

The shared native endpoint owner handles ordinary session/media reuse, network
change notification, and foreground restoration using the saved device/session.
Transient network failure does not erase that identity or enable a weaker route.
Recovery operates while the OS permits application execution and a viable path
to the peer exists; app suspension, an offline NAS, or an unavailable relay cannot
provide a permanent connected-state guarantee.

Source regressions cover real loopback PQ onboarding and exact replay, signed
WebAuthn registration/assertion, approved and unapproved Android client origins,
wrong password/device/account/handle, cross-NAS same-RP substitution, signup
binding retention, RP migration isolation, transaction rollback, and refusal to
retry passwords or failed pins. Legacy browser regression coverage remains.
These fixtures require an admitted Forge execution and do not replace a
qualified physical-device journey with the signed app's actual associated-domain
and credential-provider configuration.

## Restoring account data

A scheduled Bluefin backup restore that includes the database invalidates mesh
authority on its staged SQLite file before the backup owner replaces any live file. This removes
mesh device bearers, sessions, signup requests, invitation state and completion
receipts. The next activation creates a fresh issuer, and devices must pair
again through a new owner-approved invitation. Ordinary restarts retain their
existing session behavior.

Unrelated Jellyfin device rows, accounts, passkeys and media data retain the
existing backup contract. An attempted SQLite invalidation that fails replaces
no live file. Short or non-SQLite files retain the existing database-open
validation behavior. This is a Bluefin extension to restore behavior;
it does not change the Jellyfin HTTP contract or claim upstream parity for mesh.

This hook covers the server's scheduled backup restore only. Direct database
replacement, host snapshots and filesystem rollback can bypass it. Those paths
still require a surviving current recovery authority or explicit re-enrollment
before exposing mesh access. They are not qualified by this hook.

Qualification must restore a backup taken before revocation, then exercise both
mesh session authorization and the ordinary HTTP handler with the old mesh
bearer. Both must refuse, while an unrelated device and the account data remain
usable. Include failure before the staged-file swap and a database without mesh
tables. Source-authored regressions do not replace the admitted Forge run and
actual server acceptance.

### Actual binary restore acceptance

The isolated subprocess journey lives in
`crates/ferrofin-api/tests/mesh_restore_process.rs`. It starts the supplied
candidate executable with a disposable database, loopback HTTP/PQ endpoints and
no public relays. The expected executable SHA-256 is mandatory and is checked
before launch. All users, passkeys, grants and bearer rows come from the server's
real APIs; the driver's database connections only read evidence.

Run the named ignored test inside an admitted Forge job after the candidate
artifact has been built and its digest retained:

```sh
BLUEFIN_TEST_SERVER_BINARY=/path/to/qualified/ferrofin-server \
BLUEFIN_TEST_SERVER_SHA256=the_retained_lowercase_sha256 \
cargo test --locked -p ferrofin-api --test mesh_restore_process \
  actual_binary_restore_retires_old_mesh_authority \
  -- --ignored --exact --nocapture
```

The job receipt must record one executed, passed test and zero ignored tests.
An ordinary suite invocation that reports this test as ignored is not acceptance.
The existing `BLUEFIN_TEST_FFMPEG` and `BLUEFIN_TEST_FFPROBE` overrides may select
the job's admitted media tools.

The journey issues a new-account invitation, uses a software WebAuthn
authenticator through the real browser-proof HTTP adapter and strict PQ
connection, and obtains explicit administrator approval. It proves a live mesh
request before HTTP `Backup/Create`, revokes that device over PQ, then calls
HTTP `Backup/Restore` and waits for the next actual server lifetime. A
post-backup user must disappear, while the original administrator's unrelated
HTTP token remains valid. The restored old session, exact Finish retry, unused
invitation and internal bearer must fail; a new passkey login must succeed and
remain valid after an ordinary restart. An explicit application-level denial
response is required; a socket error alone is not authorization evidence.

This is actual-binary acceptance with both peers on one host and a software
authenticator. It does not establish browser secure-context behavior, physical
iPhone/Apple TV behavior, relay traversal, independent-instance federation, or
arbitrary filesystem rollback protection. The test is authored source until an
admitted job retains its execution result.
