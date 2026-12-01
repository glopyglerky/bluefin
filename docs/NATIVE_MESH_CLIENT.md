# Native mesh client continuation

This change connects the preserved Rust mesh client to the Apple application.
The Rust/browser protocol checks require exact-source Forge results. The Apple
UI, SDK build, signing, camera, Bonjour permission, passkey prompt, and physical
pairing journey remain separate acceptance gates.

## Ownership

The existing account owner issues and redeems the invitation. Native
presentation does not grant a role or create another account ledger. A login
invitation connects another device to the same account and still requires that
account's passkey. It is not a library-sharing invitation for another person.

The QR signup flow asks the recipient to create a passkey. The server assigns an
internal account identifier when neither client supplies an account name. That
identifier is not a sign-in field. The installation that issues the invitation
still owns the account database and applies its signup approval policy.

The shared Rust core validates capsule syntax, expiry, service, certificate
pin, browser origin/path/challenge, callback identity and protocol responses.
Swift adapts Keychain, AuthenticationServices, camera/photo/files, Bonjour and
the application lifecycle. This is not a claim that the complete app or its
dependencies are written in safe Rust.

## Retained pairing

Before Begin, the device-only pending vault stores a fresh device identity and
the Begin/Finish operation identifiers. Begin is retried with the same identity
and request identifier after a lost response. A successful Begin replaces the
invitation secret with the pending ceremony and public server descriptor.

The browser page must be HTTPS at the exact origin supplied through the pinned
connection. Its path is `/Bluefin/Accounts/Mesh/Passkey` and the fragment binds
the exact challenge and a separate browser capability. No native entitlement
claims every arbitrary relying party.

On iPhone, Catalyst and visionOS, AuthenticationServices opens the page and
checks the returned custom-scheme callback. Apple TV displays that same
device-bound browser continuation as a QR. A user completes the passkey on a
phone and chooses the finish action on the TV. The server checks the passkey
proof and original device identity; an early or forged callback cannot grant
access.

The exact randomized Finish signature is saved before transmission. Retry
reuses the prepared request. A received session descriptor is retained before
the first ordinary library read, so a lost/failed library request does not
leave an untracked device key. Signup approval resumes using the distinct
device-bound handle.

The committed Finish receipt remains unchanged if automatic signup provisioning
is interrupted. The original device can replay that exact Finish or poll its
signup status to retry provisioning. Each retry reads the current account
settings while holding the settings-write gate; it requires both enabled
signups and automatic approval. Manual, disabled and denied requests stay
unapproved, and provisioning failures leave the durable request available for
later retry or administrator review.

## Saved session and media

`AccountSession` contains a public vault reference, not the mesh device seed.
A separate ThisDeviceOnly Keychain record stores the protected device identity.
RustBridge checks reference, origin, user and device before attaching the
connection to a request. A missing protected record fails closed. It never
falls back to the HTTPS bearer path.

Artwork calls the authenticated mesh media receiver. Playback continues to use
the captured Rust loopback adapter. The Watch companion path refuses to export
a mesh account; the Watch needs its own separately admitted device connection.

## Discovery

The native browser uses ordinary Bonjour with
`_bluefin-mesh._udp.local.` and no peer-to-peer discovery override or subnet
scan. Unknown sightings can appear as nearby names but cannot establish trust.
Rust validates bounded TXT/address observations and matches the saved endpoint,
service and certificate pin before refreshing a saved route. The next
connection must still authenticate the pinned peer.

Bonjour starts while the app is foregrounded and stops in the background.
Background audio retains its media route. Idle mesh media routes close when the
app backgrounds. No always-running iOS storage/server claim follows.

The bundle's `BluefinMeshRelayAllowlist` is the trusted relay configuration.
The current iOS and tvOS bundles allow `https://use1-1.relay.n0.iroh.link./`
and `https://usw1-1.relay.n0.iroh.link./`. Invitation-provided relay hints
cannot expand that list. An explicitly empty list permits no public relay.

## Sign-out

Sign-out retains a separate protected revocation intent before clearing the
active account. Ordinary requests refuse a connection with that pending intent.
Local playback cleanup and the existing offline-download join run before the
active device-vault record is retired.

The request uses `revoke_session`, the same durable request ID on every retry,
and a fresh exporter binding for every transport connection. Acknowledgement
must name the same session and request ID. An unavailable server leaves
revocation pending and the UI reports it as unconfirmed.

Only the cleanup queue can read the retained revocation identity. Foreground
activation retries it. Explicitly erasing pending keys abandons remote
reconciliation and does not claim the remote session was revoked. A restart
with a retained sign-out intent fences the previously active session.

## Input and invitation controls

PNG/JPEG/screenshot imports share the Rust binary image decoder with an 8 MiB
outer cap. Camera scanning submits one bounded QR value to the same parser and
refuses multiple codes. No image or code opens an arbitrary HTTP request.

Connections settings can create and display a one-use invitation for another
owned device, copy its link locally with clipboard expiry, and share the
themed PNG through the system share sheet. Status polling hides claimed,
expired or unconfirmable invitations. Every exported representation retains
the same authority-issued capability.

## Remaining acceptance

Required physical journey:

1. Build and sign the exact source through an admitted Apple executor.
2. Open/paste an invitation on the iPhone and complete a real passkey prompt.
3. Observe a successful ordinary library request through the PQ connection.
4. Play media and fetch artwork through the mesh receiver.
5. Relaunch, deny/re-enable LAN permission, change route, and reconnect.
6. Exercise the TV continuation, with the TV's key performing Finish.
7. Lose Begin, browser Verify, Finish and revoke responses and recover using
   retained exact requests.
8. Sign out during media/download activity, observe local stop, then confirm
   idempotent remote revocation after an outage.

A phone-owned imported music library, phone-to-TV resource serving,
non-transitive grants to other principals, serverless browser execution,
native platform passkey entitlements and a complete Music Assistant/Home
Assistant implementation are additional product work. This client change does
not qualify them.

Primary platform guidance:
- https://developer.apple.com/documentation/authenticationservices/aswebauthenticationsession
- https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy

## Follow-up lifecycle review

A cancelled Begin, Finish, or signup-status response is persisted before cancellation is honored. Discard after a possibly sent Finish keeps the exact request and device key, replays only that request, and queues confirmed sessions for revocation. A pending signup cannot be forgotten as if the server denied it: the cleanup intent remains until an authenticated denial or a session eligible for revocation is observed. Browser callbacks carry their own generation, and account acceptance rechecks its generation after the Watch account-change await. Sign-out stops local playback, joins local downloads, and closes proxies before Keychain or remote cleanup can fail. A failed durable sign-out transfer retains credentials for retry and explicitly reports that sign-out was not saved. These follow-ups remain source-level changes pending the admitted Apple build/device lane.

## Standalone private track sharing

The Rust peer-media adapter serves one track selected from the owner's local
import library. The local catalog supplies the resource identity and a
verified, pinned file descriptor. The receiver provides its public endpoint
ID and PQ certificate fingerprint for the owner to approve out of band. The
standalone principal is device-local. NAS credentials and account login
invitations do not confer access to this resource.

The native bridge operations are `peerMediaRecipient`, `peerMediaShare`,
`peerMediaOpen`, `peerMediaRead`, `peerMediaRevoke`, and `peerMediaClose`.
The receiver connects to the exact pinned host on `bluefin/peer-media/1`.
Every bounded byte-range read tests the current grant against both the outer
endpoint and the authenticated inner PQ identity. A copied share descriptor
does not give another key access. The protocol offers no catalog lookup,
upload or delegation command.

The host serves one foreground grant, for up to 30 minutes, with at most
four concurrent incoming connections. Expiry is monotonic. Owner revocation
fences new byte emission and closes existing connections. Removing the
import revokes its share before the removal commits. Media already received
cannot be recalled. Exit drops active grants. The app opens an ephemeral Iroh
UDP socket with port mapping disabled. Administrative relay policy is
supplied by the native adapter and cannot grow from a received share. The host
allows direct sharing when an approved relay is unavailable and advertises
only a relay with a live registration when it creates the share.

Application integration still needs a standalone Keychain identity,
owner approval and recipient QR presentation, view and scene lifetime
handling, and an AVFoundation range adapter. Physical iPhone and Apple TV
verification needs a real decoder, network handoff and permitted relay route.
The Rust bridge requires no NAS account.

References for this slice:

- Iroh 1.4.1 endpoint and connection lifecycle: https://docs.rs/iroh/1.4.1/iroh/endpoint/struct.Endpoint.html
- Iroh per-operation authorization failure and fix: https://www.iroh.computer/blog/iroh-blobs-push-fix
- Apple local network permission and foreground behavior: https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy
