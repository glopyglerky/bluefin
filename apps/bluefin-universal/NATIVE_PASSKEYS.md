# Native passkeys in the Bluefin web app

Bluefin Connect keeps account confirmation and WebAuthn in the running app. A code or QR supplies the pinned mesh destination. The user does not enter a NAS URL, open a second authentication page, or manually copy a callback.

The web distribution must be served at the exact HTTPS origin of the server's configured native passkey profile. This is the application's credential identity, not its NAS route. WebAuthn cannot use another origin's passkeys merely because an invitation names that origin. A mismatched distribution stays in the app and reports the configuration problem; it never opens a browser fallback.

## Connection sequence

1. Validate the invitation and check native WebAuthn support before claiming it.
2. Save the device key and Begin/Finish operation identifiers in the existing protected journal.
3. Send Begin through the pinned post-quantum mesh channel.
4. Request the native passkey options through that same authenticated channel.
5. If the account needs its first native passkey, show its bound account name and password field in Connect. Send that password only with the Options invocation; never journal it.
6. Invoke the browser's native passkey creation or assertion sheet in this app.
7. Save the exact signed Finish before transmitting it. Accept the resulting session only for the original endpoint, certificate pin, service and account API identity.

The semantic DOM, progressive view and optional canvas presentation use the same Rust ceremony. The old separate HTTPS passkey action is no longer offered by the universal client.

## Cancellation and recovery

Closing Connect, signing out or retiring the page cancels the platform prompt. A generation check rejects a late credential before it can prepare or send Finish. A successful Finish reply received after the view closes is still retained for recovery and is not installed into the closed view.

Resume reads the existing journal first. A saved Finish is replayed exactly, even if its earlier response was lost; it does not request another password, retrieve new options, create a passkey again or claim another invitation. A cancelled prompt preserves its claim and waits for an explicit Resume action.

Transport failures classified as network, timeout or closed receive at most one fresh-channel retry for the exact Begin, Finish or signup-status message. Password Options, pin failures, relay-policy failures and malformed responses are never automatically retried. The app does not widen relay policy or downgrade the PQ channel.

A prepared Finish may be replaced only after the authenticated server returns a durable no-grant rejection for its exact request ID, fingerprint and challenge. Generic denial, expiry, a malformed response or network loss leaves the original Finish intact: an earlier successful session may already exist. The browser validates the rejection against the saved request, commits its journal transition with compare-and-swap, and only then requests current native options with a new Finish ID. An account change returns to inline account verification; concurrent credential enrollment requests the existing passkey. One user action can automatically obtain one replacement credential; repeated changes wait for another explicit Resume. A confirmed terminal account refusal or an expired rejected claim retires the attempt without creating a session. If an outage outlasts the claim before the saved Finish reaches the NAS, only an exact authenticated `claim_expired` no-grant receipt may free the attempt for a fresh invitation. Generic Used or Expired replies still preserve it. Closing Connect prevents fresh options and credential prompts after the rejection is saved.

A password is held only for the current account-confirmation attempt. It is cleared from the form before the request starts, excluded from module-download retry closures and protected journal state, and zeroized in the Rust request owner.

## Execution checks

The progressive-view suite contains actual Connect and Resume orchestration cases for registration, assertion, first-key account confirmation, wrong passwords, cancellation, late platform results, origin mismatch and lost Finish replies. Rust boundary tests verify exact distribution/RP matching. These authored tests require the admitted browser and native/WASM qualification jobs for the candidate being shipped; source inspection alone does not establish physical passkey support.

## Native desktop source and qualification

The universal Windows/Linux executable now has a native account adapter in
`src/desktop_account.rs`. It uses the shared
[`mesh-connect/native-account` journal](../../crates/mesh-connect/NATIVE_ACCOUNT.md),
commits account transitions before their effects, and routes library requests,
artwork and media through the captured pinned mesh session. The existing
standalone device-link and peer-audio owners remain separate.

Windows uses the native WebAuthn API and per-user DPAPI journal protection.
Linux uses the experimental Credential portal when its required version and
capabilities are present, with process-exclusive private-file journal custody.
A missing credential provider or packaged RP/relay policy leaves a visible
configuration error and preserves the saved attempt. There is no browser or
HTTP account fallback.

These adapters are integrated source, not runtime qualification. They still
require the matching canonical dependency closure, native target builds,
installed credential dialogs, cancellation/restart/network-switch checks and
media execution. The dedicated Apple application remains the macOS client.
See [Desktop native Connect](../../docs/bluefin/desktop-native-connect.md) for
the exact provider, packaging, storage and qualification requirements.

Primary references:

- [WebAuthn Level 3](https://www.w3.org/TR/webauthn-3/)
- [Windows native WebAuthn API](https://learn.microsoft.com/en-us/windows/win32/webauthn/-webauthn-portal)

## NAS account binding

A distribution RP can serve multiple independent NAS devices. The client derives a 16-byte WebAuthn user handle with the shared Rust helper from the invitation’s pinned endpoint, certificate fingerprint, service, and the stable account binding returned over that pinned connection. Registration options must contain that exact handle before the native sheet opens. Assertions must return the same handle before a Finish is prepared or sent. A response from another NAS sharing the RP is rejected locally. Neither a server-supplied identity digest nor the RP alone establishes this binding.

The Rust policy tests vary each pin component and the account binding. The shipped Connect tests reject another NAS’s registration before WebAuthn and another NAS’s assertion before Finish, including missing handles and the fallback credential serializer.

## Desktop and television account audit

The universal web implementation does not establish another platform's
runtime qualification. Standalone app-to-app device links also do not supply
a NAS account credential provider or an authenticated account session.

| Client | Integrated source | Remaining account or qualification work |
| --- | --- | --- |
| Universal Windows desktop | Shared durable account journal, native WebAuthn provider, DPAPI revision storage, pinned library/media routing and foreground recovery. | Canonical dependency closure, Windows target/ABI builds, packaged identity and relay policy, installed credential/cancellation/restart/network/media acceptance. |
| Universal Linux desktop | The same shared account owner with the experimental Credential portal and exclusive private-file revisions. | Matching portal/backend and sandbox entitlement, target build, installed dialog/cancellation/restart/network/media acceptance. Private-file custody is not an encrypted keyring; Wayland dialog parenting remains a runtime check. |
| Apple desktop | The dedicated Apple source target uses AuthenticationServices and the shared account journal. | Its own linked build, associated-domain entitlement and installed credential/provider checks. A universal web or Linux build does not qualify it. |
| Samsung / LG TV web package | The TV host has standalone device-link source. Its manual account path still uses the separate HTTPS account compatibility client. | A qualified account credential provider, trusted distribution identity, protected account journal and captured mesh account/media route. The actual package and model/firmware must be qualified; standalone pairing is not account authentication. |
| Roku | The SceneGraph account path still uses the HTTP passkey flow and `ApiTask.brs`. | A platform-supported PQ runtime and credential solution. No shipped device-link/account Rust bridge exists in this client. Approving an HTTP session on a phone does not supply that missing transport. |
| Amazon Vega | Native standalone device-link and peer source is separate from the account path in `vega/session.mjs`. | A credential provider or authenticated native companion account ceremony, shared account journal integration, pinned account/media routing and actual SDK/device qualification. The standalone module does not establish NAS account support. |
| Vizio | The common TV source is staged as a hosted candidate, with standalone device-link assets. | Vendor packaging/runtime qualification and the same account/provider integration required by the TV web client. Hosted source is not a vendor-qualified application. |

The shipped universal account entry opens Bluefin Connect. It no longer offers
the server-address, password-only or separate browser-passkey routes. The
synthetic legacy account owner in `tests/fixtures/legacy-account-view.js` is
used only by retained protocol/lease fixtures and is not a production fallback.
The TV account compatibility paths above remain separate, explicit gaps.

A native Bluefin companion account approval protocol is not implemented. Such
a protocol would have to bind the approving account, requesting device key,
pinned NAS identity, exact invitation/challenge, expiry and user-visible approval
while keeping the resulting account session on authenticated PQ mesh channels.
Forwarding a browser QR or bearer session does not meet those conditions.

### Platform references

- [Windows WebAuthn API](https://learn.microsoft.com/en-us/windows/win32/webauthn/-webauthn-portal)
- [Samsung TV WebAssembly support](https://developer.samsung.com/smarttv/develop/extension-libraries/webassembly/overview.html)
- [LG web API and web engine guidance](https://webostv.developer.lge.com/develop/specifications/web-api-and-web-engine)
- [Roku application platform](https://developer.roku.com/develop/platform-features/roku)
- [Roku RSG 2.0 SDK overview](https://developer.roku.com/dev/docs/rsg-sdk-standing-docs-getting-started-overview)
- [Roku URL transfer](https://developer.roku.com/dev/docs/rourltransfer)

## Browser session recovery

The current browser session owns its endpoint and at most two completed PQ
channels. Only a complete, validated response returns a channel to the idle
pool. A canceled request, incomplete body, invalid frame or failed credential
check discards that channel. Completed streaming responses release their old
cancellation handle before pooling, so disposing the previous media stream
cannot close a channel now serving another request.

A document-owned recovery scheduler checks the authenticated session with
`GET /System/Ping`. Healthy foreground sessions check every 20 seconds. Only
typed Network, Timeout and Closed transport errors receive automatic backoff,
at 1, 2, 4, 8, 15 and then at most 30 seconds between attempts. Offline or hidden
documents pause these health probes. Online, foreground and supported Network
Information change events promptly notify the existing iroh endpoint; a
pending probe does not delay that network-change signal. Recovery never changes
the NAS pin, relay allowlist, account identity or device key.

The scheduler and Rust session both check the local owner generation. Rust
also verifies the current protected journal before recovery and before
replaying a read. Replacement, logout, expiry and page retirement fence late
completions, close old resources and prevent a prior owner from removing the
new one. Terminal authentication, pin, crypto or malformed-protocol errors stop
automatic recovery and leave a visible instruction to resume the saved
connection for verification.

A fully buffered read, or the unopened body of a media read, may retry once
after a transient transport error. Eligibility requires an explicit known
read route as well as GET/HEAD. The allowlist covers health, shipped library,
artwork, Sports and concrete media resource reads. Unknown GET routes and
legacy session/challenge endpoints are excluded. POST, PUT, PATCH and DELETE
are never automatically replayed; an interrupted action reports its outcome
as unconfirmed. Already delivered media bytes are never replayed, and
reconnection does not restart playback or reopen a passkey prompt. Ordinary application permission refusals remain local to the denied action: a playback 403 does not stop permitted browsing or retire the authenticated session. Malformed response frames and actual channel authentication failures still stop recovery.

The authored browser cases execute the shipped scheduler and current account
view with controlled network events and pending callbacks. They cover capped
backoff, offline/hidden pause, immediate network wake during a stalled probe,
terminal failure, a late success after blocking, owner replacement, stale stop,
page retirement and current-account status. Rust retry-policy cases cover
known reads, unknown/mutating GET routes, writes and security errors.

This is browser reconnection while the page can execute. Browsers and operating
systems can suspend background pages; a source change cannot guarantee that a
closed or suspended application remains continuously connected. Installed
network-switch and resumed-playback acceptance still require the source-matched
browser/device qualification stage.
