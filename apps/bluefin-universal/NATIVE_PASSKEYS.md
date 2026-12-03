# Built-in Bluefin identity in universal clients

Connect imports a code or QR, selects its pinned PQ iroh destination, and
enrolls the app's persisted installation key with explicit device_connect or
device_approval authority. Browser and desktop clients do not open an OS
passkey ceremony or ask for a NAS URL.

The installation identity is separate from connection journals. Every attempt
gets fresh operation IDs. Commit the exact enrollment before sending it,
retain uncertain outcomes, and activate only a validated key-bound session.
Cancellation does not silently replace the key.

BR2 lets a connected owner approve this installation and return its approval
over the mesh. Save the exact enrollment before acknowledging that return.
The shared native journal exposes meshNativeRequestAccess and
meshNativeApprovalStatus. Browser orchestration uses the same return service
with its protected revision store.

Fresh legacy Login/Signup inputs are not device grants. Prepared legacy Finish
records remain recoverable. A credential-less legacy journal remains until
explicit cancellation, with guidance to obtain a current Connect code.

See [Bluefin identity and Connect](../../docs/BLUEFIN_IDENTITY_CONNECT.md) for
custody, trust boundaries, exact delivery binding, cancellation and release
checks. Legacy WebAuthn provider modules do not gate the primary workflow.

## Platform qualification

Windows retains per-user DPAPI storage. Linux retains exclusive private-file
custody, which is not an encrypted keyring. Both store installation identity
separately from account revisions. Desktop packages still need their
independently approved relay policy. macOS uses the dedicated Apple app.

Target builds and runtime checks must qualify each platform. Browser tests do
not qualify Windows ABIs, Android packages, Apple devices or vendor TVs.
Samsung/LG/Vizio web packages, Roku and Vega still have separate transport,
account-integration and device-qualification work items. Standalone peer
linking alone does not establish a NAS account or protected media route.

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
