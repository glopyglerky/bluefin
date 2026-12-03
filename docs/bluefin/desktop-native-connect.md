# Desktop native Connect

Windows/Linux Connect uses Bluefin’s own persisted installation identity.
No WebAuthn or Credential portal prompt is required. See
[Bluefin identity and Connect](../BLUEFIN_IDENTITY_CONNECT.md). Actual target
builds and device checks are required before claiming runtime qualification.

## Account and transport ownership

The desktop adapter in
[desktop_account.rs](../../apps/bluefin-universal/src/desktop_account.rs) uses the
shared [mesh-connect native account module](../../crates/mesh-connect/NATIVE_ACCOUNT.md).
Apple/Android forwarding modules use the same journal and transport code. The
universal app does not depend on the Apple media implementation.

One process owns the durable journal. The app saves its installation key before
starting Connect, then commits each returned transition before the next network
effect. Interrupted enrollment resumes the exact saved request. A bound no-grant
rejection is committed before cleanup; an unknown result keeps the journal.

Legacy recovery can replay an already prepared Finish. A legacy attempt that
would need a new credential ceremony stays saved until the user discards it and
requests a fresh Connect code. Compatibility password inputs are consumed by one
options call and zeroized; they never enter the saved journal or retry receipts.

The active account owns a validated `SessionConnection` with the original
transport generation and administrator-approved relay policy. Each journal
operation receives that same packaged allowlist; invitation hints cannot add
relay authority. API, image, health and decoder work queued before
retirement cannot capture a later generation and recreate that old owner.
Authentication, pin, framing and policy failures stop automatic recovery.
Only documented read routes and saved exact onboarding requests may retry.
Unknown GET endpoints and mutations are not automatically replayed.

The foreground health worker checks the pinned `System/Ping` route, uses bounded
1 through 30 second backoff for transient failures, and wakes when the window
returns to the foreground. The shared iroh endpoint receives network-change
notifications and retains its own network monitoring. No transport can promise
a connected path while the OS suspends it, the NAS is unavailable, or a network
blocks every permitted route.

Sign-out waits for the active credential/account operation, persists discard
intent, then fences requests and closes media/PQ resources. Late verification
cannot revoke a session already adopted by the current UI. Closing the process
keeps the saved account for a later launch.

## Storage and compatibility providers

Installation identity is separate from account revisions. Windows retains
per-user DPAPI. Linux retains private 0700/0600 files, an exclusive process
lock, immutable revisions and file/directory synchronization; this is not an
encrypted keyring.

The Windows WebAuthn and experimental Linux Credential portal modules remain
compatibility code. A missing platform provider or RP does not gate normal
device-key Connect or redirect it to a browser.

## Packaging

Native NAS Connect still needs the compiled, independently approved relay
policy. An invitation cannot add relay permission. A direct-only device-link
fixture is not an internet-capable NAS release.

BLUEFIN_PASSKEY_RP_ID belongs to optional legacy packaging. Primary Connect
does not require it. Retain the actual signing identity, key custody and
bluefin app-link registration.

## Media boundary

The decoder receives a random app-owned local URL. The outer media bridge checks
the item and rewrites every admitted HLS reference, including keys, nested
playlists and subtitles. Its upstream is the inner local capability whose bytes
come only from the captured PQ session. It sends no bearer header to that route.

A foreign origin, another item's path, an unquoted URI attribute, an absent
owned PQ route or a retired capability fails closed. Media readers have bounded
concurrency, request/frame sizes, idle time and lifetime. Sign-out and account
replacement retire both local bridges. Public catalog playback remains separate.

## Required qualification and source tests

Forge must retain and run the existing shared journal, exact rejection,
cancellation, request-pool and media lifecycle tests after their move into
`mesh-connect`. The moved test groups are listed in
[the shared adapter document](../../crates/mesh-connect/NATIVE_ACCOUNT.md).

Additional universal selectors:

- `mesh::tests`: built-in-key enrollment and recovery, commit failure, bound
  rejection, cancel intent, account/sign-out ownership, failed resource retirement
  and refusal to fall back to HTTP from a retired mesh handle. Legacy cases retain
  saved options, exact uncertain Finish replay and ephemeral password coverage.
- `desktop_account_vault::tests`: reopen exact Finish, exclusive owner, external
  revision conflict, abandoned temporary file and Windows no-replace durable move.
- `desktop_passkey::tests`: distribution mismatch, NAS user handle/challenge/
  origin binding, sticky cancellation.
- `desktop_passkey::linux::tests`: current request variant shape and strict
  response kind/type.
- `desktop_passkey::windows::tests`: system API symbol/cancellation-ID calls
  without a credential dialog and canceled-versus-failed HRESULT.
- `bridge::mesh_media_tests`: actual media handler fetching from a local inner
  proxy fixture, nested playlist/key/subtitle rewriting, foreign-reference
  refusal and retired capability. Shared-core tests separately exercise real PQ
  channels. These local-handler tests do not claim end-to-end device playback.
- `ui::layout_tests`: shipped code/recovery entry, absent legacy controls,
  refused bearer session adoption and existing viewport/navigation cases.
- `tests/progressive-web.test.cjs`: unchanged shipped strict entry and acceptance
  tests plus explicitly isolated legacy protocol fixtures.
- `tools/tests/test_native_passkeys.py`: one identity across generated outputs,
  desktop-only enablement, required approved relay policy and malformed-profile
  refusal. `desktop_device_links::tests::native_nas_policy_requires_explicit_enabled_nonempty_approved_relays`
  checks the actual native policy parser.

Windows x86_64 and arm64 need real target ABI/type builds with their SDK/linker,
then built-in-key enrollment, cancellation, process restart, network
recovery and decoder runtime checks. A Linux build with Windows code excluded
does not satisfy that requirement. Linux needs actual key-custody and restart/network/media checks.
macOS users retain the dedicated Apple app. Unsupported TV clients are not
completed by this desktop work.
