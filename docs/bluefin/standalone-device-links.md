# Standalone browser device links

Connect opens the installation's own fin and one-use device code. It does not require a media-server account. The browser uses the shared `bluefin/device-link/2` state machine, strict mutually authenticated PQ TLS, and the trusted application's approved relay policy. Browsers require a registered relay because they have no direct UDP route. Native devices retain their direct-route option when a relay is unavailable.

The standalone identity and claim journal have a separate storage namespace from library accounts. Remembered devices use a non-extractable AES-GCM key in IndexedDB and an exclusive Web Lock for the lifetime of the stable endpoint. A second tab cannot take over that identity. The user can choose a temporary installation instead. Opening ordinary public catalog pages does not open this journal.

Claim phases retain the exact request and peer identity. A confirmed peer is saved before the final acknowledgement. Interrupted requests remain resumable; an expired request can be explicitly cleared. Issuer codes are retired on page shutdown and are never restored as live codes after reload. Linked identities appear in the device list; each resource still requires its own explicit owner grant, and no library-account or onward-sharing authority is inferred.

The DOM shell delegates invitation parsing, image decoding, QR rendering, key generation and transport to Rust. Camera/photo, image import and manual code entry all enter the same claim path. The separate library-account connection remains available in Connect.

The platform's exclusive-owner mechanism follows the [Web Locks specification](https://w3c.github.io/web-locks/). It uses conditional acquisition and never steals a live lock or substitutes an expiring timer lease for endpoint ownership.

## Native desktop owner

The desktop fin and Connect button open the same standalone link flow. The large
fin creates a single-use code; the shared renderer draws its approved light or
dark QR. Manual codes, imported QR images, native file dialogs, clipboard copy,
and explicit PNG saving all use the same invitation. The fin returns after the
peer is durably saved and its final receipt is delivered. A pending claim has an
explicit resume action and retains its request ID across restart.

The desktop installation journal lives under the current user's Bluefin settings
in a separate `DeviceLinks` directory. On Unix the directory is mode 0700 and its
files mode 0600; Windows uses the current user's profile ACL. This is private file
storage, not a claim of hardware-backed encryption. A cross-process file lease
stays held until endpoint cleanup finishes. Each save creates a bounded, synced,
new revision atomically before the previous record is retired. A corrupt record,
changed revision, symlink, or simultaneous owner is refused without replacing the
identity. Only the current and previous committed records are retained.

Native package builders may supply `BLUEFIN_MESH_POLICY_JSON`, using the same
`{version:1, enabled:true, relays:[...]}` trusted policy as the browser. The public
default contains no relay and supports direct LAN links. Imported invitations
cannot add a relay to the policy. Cross-network/browser qualification must bind
its reviewed private relay policy to the package inputs.

Desktop linking does not grant account access or automatically share a library.
Resource sharing requires a separate explicit grant to the exact linked peer.

Validation required before release: compile native/default and wasm source,
execute the journal/QR regressions, and exercise two independent installations
through prepare, host save, confirmation, acknowledgement, app restart, expiry,
and duplicate-spend rejection. Real desktop file-dialog and keyboard/focus tests
must accompany the transport checks; source inspection is not runtime evidence.


## Explicit peer songs in the browser

In Standalone Connect, select a linked recipient and a local audio file, then
choose Share selected song. The browser verifies audio decoding, hashes every
byte in bounded slices, and issues the existing `bluefin/peer-media/1` grant for
only that file and recipient. The foreground grant lasts ten minutes and can be
revoked. Its BFM1 code interoperates with native clients. Possessing that code
without the selected device identity grants no read access.

A receiver previews the song and saved sender, then chooses Play. The shared Rust
transport delivers bounded range requests to the browser's normal audio player
through a window-bound service worker. No account, provider URL, bearer, server
media lease, or copied peer file enters this path. Stop, link removal and page
exit retire the owned transport. Uncertain cleanup blocks a successor.

The browser can retain multiple explicit outgoing song grants for different
linked recipients while playing one incoming song. Pairing, file sharing,
notifications and song transfers share the installation endpoint; opening a new
device link does not retire unrelated grants. Browsers require the installation's
approved HTTPS relay policy and service-worker support; a grant is never forwarded
over an HTTP proxy. Imported
bytes remain only in the selected local File; the receiver does not acquire an
independent ownership record or permission to share onward.

The native transport regressions, browser ownership fixtures, real Wasm build,
and actual two-device relay playback qualify different parts of this path.
Source presence alone does not establish playback on a particular device.

## Native desktop audio sharing

The desktop Connect panel has an explicit local-file picker and linked-recipient selector. It copies only that selected regular audio file into private, bounded custody, fingerprints all bytes, and performs a silent native decode check before creating a ten-minute grant. Embedded cover art does not disqualify an audio file. A recipient previews the exact saved sender and title before choosing Play. No account login or public catalog endpoint participates in this grant.

The native decoder reads an opaque loopback route. Each seek uses a separate framed peer connection on the same recipient endpoint; closing an abandoned range leaves sibling ranges intact. The route rejects credentials, foreign origins, extra URL inputs and multiple ranges. Stop, account transition, unlink, source replacement and process teardown close the affected grant or receiver route, and a successor decoder waits for retirement acknowledgement. Multiple outgoing grants can coexist with one foreground playback; received streams never become files eligible for onward sharing.

Private imported copies are removed after grant retirement. A later owner with the installation's exclusive file lease can recover bounded, exactly named copies left by an interrupted process while preserving substituted files and links. Neither source paths nor device secrets appear in sharing codes. Real native decoder, cross-device and UI qualification remain required for a release.

## Connected library device administration

After connecting a library account through Bluefin Connect, open **Connected
library device** from Connect or Connections to manage the library server's own
installation. The ordinary Connect panel continues to own the browser's separate
identity. Administrator access is required for the server panel.

Apple and Android expose the same server owner from their Connect screens. Their
`connectedLibraryDevice` operation accepts only the bounded device-management
command and uses the captured protected account. It has no caller-selected HTTP
method or path and refuses bearer-only or malformed mesh sessions before making
a request. Native response envelopes allow 16 MiB for this operation so a verified
4 MiB file and the bounded grant list fit together; other operations retain their
existing limits. The server applies its administrator and per-resource checks.

The server panel sends exact commands to `/Bluefin/Connect/Devices` through the
current authenticated PQ account connection. It captures that connection's
handle and account generation. Closing the panel, replacing the account, signing
out or retiring the page prevents delayed reads and selected-file preparation
from entering another account. There is no server-address input or alternate
HTTP transport for these controls.

The panel supports server-issued device codes, claims, resumed requests and
explicit link removal. An unconfirmed preparation can be canceled only when
the server reports that it is safe. A confirmed request awaiting its final
receipt remains resumable. Protocol controls use the same group, peer-status,
file-grant and revocation commands as the local application. Creating or editing
a notification group requires an explicit roster; pairing grants no resource
access and does not populate that roster automatically.

Importing a selected file sends at most 32 KiB of that file to the library
device's temporary owned store. Receiving a grant is limited to 4 MiB. Saving
the verified received result downloads those bytes to the controlling browser;
the action does not turn them into a server-owned source eligible for onward
sharing. Revoking a grant fences future reads; it cannot recall bytes already
received.

Closing this panel stops its presentation and polling, while the server's own
mesh services and approved groups keep running. Automatic status reads occur
only while the panel is visible, stop while an input is being edited, and pause
while a verified received file is held. **Refresh connected device** remains
available. This avoids repeatedly transferring a held file during ordinary
status updates.

The production controller and account-route tests cover explicit commands,
strict peer and protocol snapshots, permission denial, account replacement,
late file reads, panel closure and page retirement. Live NAS administration and
physical device exchanges require the separately qualified server transport
and installed application; the UI tests do not establish deployment.
