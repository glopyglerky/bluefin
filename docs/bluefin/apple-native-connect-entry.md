# Apple native Connect entry

> The [built-in-key identity contract](../BLUEFIN_IDENTITY_CONNECT.md) supersedes
> this capture's primary-passkey wording. Normal Connect retains an app-created
> key and uses no credential-provider prompt or associated-domain prerequisite.
> Legacy prepared requests retain their exact recovery rules. The presentation,
> captured-account and cleanup boundaries below remain relevant; dated source
> and unexecuted-test statements do not establish current installed acceptance.

This source change removes the shipped Apple URL, password-login and Quick Connect entry screens. Bluefin Connect accepts a code, camera scan, photo or QR image and continues into the existing durable native passkey flow. Account verification, when required by the server, stays in that same sheet. Signup asks for the new account name there.

This document began as the entry-cutover source capture. Its references to unexecuted tests and blocked qualification describe that capture, not the current release evidence. Build, test, installation and device-acceptance receipts must identify their exact source separately.

## Current iPhone and Apple TV presentation

Bluefin Connect has one landing page with Show my code and Scan or enter code. Devices & sharing opens management separately. Pairing, manual code entry and management stay within the same presentation: Back returns to Connect, and one Done closes the complete workflow. Native camera, photo and file pickers still finish their own dismissal before their input is consumed.

iPhone uses the native sheet presentation. Apple TV uses a full-screen presentation with explicit Back and Done controls and the remote Exit action. The invitation tasks belong to a stable outer container, so moving between steps does not retire and recreate a live invitation.

A fresh scan preserves existing and quarantined account custody and does not automatically create an approval listener. Saved enrollment and reconnect work keep their existing restoration path. The layout changes do not relax account admission or authorize replacing an account.

See [the platform walkthrough](apple-support.md) for the required UI and device checks. These presentation changes do not establish that every platform or ceremony has passed acceptance.

## Presentation ownership

`MeshPairingModel` owns one presentation and one account context. A deliberate NAS input enters Begin, options and native authentication without a second Connect step. Invalid input, an input received after account retirement and an overlapping input cannot reserve another claim. Existing pending Begin and exact prepared Finish recovery keep their original identity.

`MeshInputHandoff` queues a selected image or scanned code while its native picker is visible. The owning sheet consumes it once, after dismissal. Each dismissal closure captures its own ticket. The view blocks another selection until the current ticket is consumed. A dismissed Connect sheet or changed account retires the ticket before any native credential prompt.

The native provider uses the window captured from the owning Connect sheet. It does not select another scene's first key window. Camera, photo and document controllers finish dismissal before the native passkey request starts. No delay timer chooses when presentation is ready.

## Active account admission and local retirement

`LibraryStore` restores an active NAS account only when its empty-bearer descriptor matches the protected native mesh connection, pinned server identity and saved device. `SessionVault.load` applies the same admission for native intents and other ordinary readers. Raw `loadChecked` remains available for retirement custody.

An old bearer session remains inactive in protected storage. The Connect sheet offers an explicit local retirement step before a new QR connection. The existing sign-out owner stops playback and background work, advances the account context and prepares the retirement journal before clearing the active vault. A deep link keeps only its existing presentation ID and code through this step. Dismissal or replacement of that presentation cannot continue the old request.

This step does not verify that a new code names the same account, and it does not claim that the old NAS session was remotely revoked. The legacy credential and account generation remain in the retirement journal. The live legacy cleanup route refuses before HTTP dispatch, so retry leaves the debt unconfirmed. Completing that debt requires a trusted mesh migration protocol that is not implemented by this source change.

The existing issuer-bound same-account replacement path retains its invitation, code-hash and account checks. A saved native Finish is not discarded to make room for a new account. The explicit user action for forgetting a local cleanup record keeps its existing warning that remote access may remain.

## Watch boundary

Standalone watchOS native Connect is unfinished. This change closes its old URL/password entry and blocks NAS requests at `WatchAPI.request`. The watch reads its old Keychain slots only to explain retained custody. It neither restores them as active accounts nor clears them as if remote cleanup succeeded. System Now Playing remains available.

The phone companion retains each old pairing ledger row with its original generation and proof. Native account change reads that ledger and refuses unreadable custody. It does not drain the old rows through HTTPS, publish a new bearer account or authorize delayed watch requests. WatchConnectivity startup and every legacy reply reject authorization. The same shipped admission rule applies after restart. The Connect and welcome views show unresolved watch cleanup.

A future watch implementation must supply its native mesh authorization and trusted cleanup protocol before those entry points can reopen. This capture does not claim that Apple Watch can complete a native passkey ceremony.

## Production caller boundary

The source inventory after this cutover is:

| Caller or API | Admission |
| --- | --- |
| Main app restore | `LibraryStore.init` uses `MeshAccountAdmission`; legacy custody remains inactive. |
| Native account adoption | `acceptMeshSession` checks the current owner and raw vault before adopting a fresh account; existing bound replacement keeps its original checks. |
| Old direct login/adoption methods | `signIn` and `acceptLogin` refuse before network or storage effects. |
| Native intents | `SessionVault.load` validates the protected mesh record; scope includes NAS identity and mesh session reference. |
| Nearby refresh | Its existing exact mesh-reference and account-context checks retain authority. |
| Legacy retirement | `MeshRevocationAPI.live.retireServer` refuses, retaining unconfirmed custody. |
| Standalone watch and companion | The production network and authorization entries refuse before NAS effects. |

No shipped source caller constructs `AccountHTTP` after the entry removal. The only shipped main-app `AccountSession` construction is the native candidate in `acceptMeshSession`. Raw session reads remain in the retirement owner, the authoritative fresh-entry guard and the existing nearby identity check.

The generic typed `RustBridge.call` compatibility path remains for explicit protocol fixtures. Its existence does not authorize a shipped bearer owner. Meaningful HTTP, playback and retirement compatibility fixtures remain in the test suite.

## Native transport ownership

The shared core admits a process-local account owner only during checked restoration or adoption. The Swift bridge captures its opaque stamp before its first admission wait or detached FFI call. Rust retains the same account connection through API subrequests, conditional requests, images, health checks and media setup. A delayed request cannot obtain a newer connection generation after sign-out. Network changes and idle suspension retain the current account owner.

Saved revocation and playback cleanup use separate authority restricted to the original receipt. Cleanup cannot open new account or media work. The stamp is not stored in the protected credential or pending Finish.

On restart, an existing sign-out intent is reconciled before loading or admitting the raw active account's key. A matching, already-acknowledged session completion is retired before clearing that descriptor. Unknown Finish requests and completions for other sessions remain intact. Failure to clear the active descriptor retains that descriptor and the revocation authority for a later retry.

The transport ownership and startup recovery corrections have independent source review. Their regression sources exercise delayed production API/FFI work, resource retirement and the real LibraryStore startup path. They have not been compiled or executed; release still requires the approved Forge and platform qualification.

## Native platform limits

The passkey relying-party identifier comes from signed app configuration. It is never a NAS address entered by the user. Apple's [Supporting passkeys](https://developer.apple.com/documentation/authenticationservices/supporting-passkeys/) documentation requires the corresponding associated webcredentials domain for registration and assertion.

Read-only inspection of the installed AppleTVOS 27.2 AuthenticationServices headers found the platform provider, registration request and registration result available from tvOS 16 and unavailable on watchOS. The existing code avoids the registration overload that is unavailable on tvOS, guards the unsupported attestation preference and checks the cancellation API's availability. Header inspection is not compilation or a tvOS cross-device passkey result. Associated-domain deployment, signed profiles and physical-device behavior still need qualification.

## Regression source

The updated deliberate-input regression now expects one prompt directly from camera, photo, file and pasted/submitted code entry. It retains its one-claim, one-identity, quiet restoration and explicit recovery checks.

New regression source covers:

- Picker results waiting for their own dismissal, exactly-once consumption and rejection of stale presentation or account tickets.
- Invalid images, presentation retirement during decode and account rotation before an invitation is spent.
- Production owner refusal to restore or adopt an old bearer account, plus protected-record matching for native restoration.
- Explicit legacy retirement preserving the incoming deep link, exact signed Finish, original credential and unconfirmed cleanup after restart.
- Native intent scope rejection after mesh session rotation.
- The production companion transition retaining an old ledger, refusing late requests and refusing again after restart.
- The watch request boundary refusing before dispatch.

These are unexecuted test sources. Existing native adoption, lost-Finish, reconnect-target and protocol fixture tests remain present. Qualification must run the admitted Apple suites and test QR dismissal, cancellation, account switching, restart and device passkey behavior on supported platforms.
