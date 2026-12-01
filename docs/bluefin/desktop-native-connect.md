# Desktop native Connect

This source adds native Bluefin Connect to the universal Windows client and to
Linux desktops with the experimental Credential portal. The isolated source
changes have not yet passed Forge, Windows ABI execution or Linux portal
integration. They must not be described as installed or release-qualified.

## Account and transport ownership

The desktop adapter in
[desktop_account.rs](../../apps/bluefin-universal/src/desktop_account.rs) uses the
shared [mesh-connect native account module](../../crates/mesh-connect/NATIVE_ACCOUNT.md).
Apple/Android forwarding modules use the same journal and transport code. The
universal app does not depend on the Apple media implementation.

One process owns the durable journal. Every returned transition is committed
before the next network or credential effect. An already prepared Finish is
replayed exactly before options or a new credential prompt. A bound no-grant
rejection is committed with a new request identity before a new ceremony.
Passwords are consumed by one options call and zeroized; they never enter the
saved journal or retry receipts.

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

## Credential providers

### Windows

The adapter loads `webauthn.dll` only from System32 and resolves the documented
Windows WebAuthn functions. The captured HWND must still exist and belong to the
Bluefin process. WebAuthn API version 1 supports the selected MakeCredential
options version 3 and GetAssertion options version 4, including cancellation.
Absence of Windows Hello does not exclude an external native FIDO2 authenticator.

The provider enforces the packaged RP/origin, required user verification and
resident credentials. It validates returned client data, challenge, type,
credential identity and the NAS/account-bound assertion user handle before
preparing Finish. Cancellation targets the original operation and closes the
race where Cancel arrives before Windows registers the operation.

Journal records use per-user DPAPI with application-specific entropy and
UI-forbidden flags. A flushed temporary record is committed as a new immutable
revision with `MoveFileExW(MOVEFILE_WRITE_THROUGH)`. The move does not replace
another revision or schedule work for reboot. The previous committed revision
remains until a later successful commit.

Primary specifications:

- [Windows WebAuthn](https://learn.microsoft.com/en-us/windows/win32/webauthn/-webauthn-portal)
- [Microsoft's WebAuthn header](https://github.com/microsoft/webauthn/blob/master/webauthn.h)
- [DPAPI CryptProtectData](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)
- [MoveFileExW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw)

### Linux

The adapter connects to the local session bus and checks the experimental
Credential interface version and both platform-passkey and user-verification
capabilities before consuming an invitation. The provider owns the credential
dialog. It subscribes to the random request handle before starting the operation;
cancellation, timeout and start failure close that request.

This implementation follows the current primary interface XML inspected on
2026-11-30. Both CreateCredential and GetCredential use `public_key` as a JSON
string. The inspected XML SHA-256 is
`0d5569511eb7aee7645e7103968d8b8daaa28c3bf21f260718e0586e15ecc8b2`.
Older experimental snapshots used a nested dictionary for GetCredential. The
adapter does not retry a credential effect using another wire shape. Qualify the
actual portal/backend version together.

X11 windows provide an `x11:` parent. The current eframe integration has no
exported Wayland foreign-window handle, so it uses the portal's permitted empty
parent on Wayland. Dialog parenting needs compositor testing. A missing or
incompatible backend leaves Connect unavailable; it never starts a browser or
uses HTTP authentication.

Linux custody uses a private directory and regular files, mode 0700/0600, an
exclusive process lock, immutable revisions, file and directory sync, and
observed-revision checks. This is OS-user file custody, not an encrypted keyring.

Primary specifications:

- [Credential portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.experimental.Credential.html)
- [Credential interface XML](https://github.com/flatpak/xdg-desktop-portal/blob/main/data/org.freedesktop.portal.experimental.Credential.xml)
- [Portal entitlements](https://flatpak.github.io/xdg-desktop-portal/docs/entitlements.html)
- [Window identifiers](https://flatpak.github.io/xdg-desktop-portal/docs/window-identifiers.html)
- [zbus 6.3.0](https://docs.rs/crate/zbus/6.3.0)

## Packaging

The distribution administrator generates one profile with
`tools/prepare-native-passkeys.py`. Enable desktop explicitly with
`"desktop_enabled": true` and one or two reviewed canonical HTTPS origins in
`mesh_relays`. Only that configuration emits `desktop-passkeys.env` and
`desktop-mesh-policy.json` alongside the NAS, Apple and Android outputs. Missing,
empty, duplicate or malformed relay policy is a packaging error. A distribution
without desktop enablement receives no partial desktop environment file.

The generated environment supplies both `BLUEFIN_PASSKEY_RP_ID` and
`BLUEFIN_MESH_POLICY_JSON`. The same reviewed relay policy must be included in
the admitted release build and its qualification record. The generator's domain
and relay validation prevents shell/build-setting injection.

The admitted packaging job reads that generated environment file and supplies
`BLUEFIN_PASSKEY_RP_ID` to the Rust compile. The app reads it with `option_env!`;
a runtime variable or invitation cannot override it. Missing or malformed
identity refuses a new credential ceremony. A missing, disabled or empty relay
policy also refuses native NAS Connect with a packaging error and preserves the
saved journal. An app configured for direct-only device-link fixtures is not an
internet-capable NAS release. With an approved relay policy present, a prepared
Finish and revocation recovery remain available without a new passkey prompt.

`apps/bluefin-universal/packaging/org.bluefin.Bluefin.desktop` registers the
`bluefin:` launch scheme for an installed Linux package. The Flatpak policy
fragment documents the experimental Credential entitlement. These are inputs to
packaging, not a complete signed Windows or Flatpak installer.

| Dependency | Purpose |
| --- | --- |
| `mesh-connect/native-account` | Shared durable account, PQ pool and bounded local media proxy |
| `raw-window-handle = 0.6.2` | Capture the actual app window on the UI thread |
| `windows-sys = 0.61.2` | WebAuthn ABI, HWND/process checks, DPAPI and write-through journal move |
| `zbus = 6.3.0`, `tokio` and `proxy` features | Linux session-bus Credential portal |

All existing Cargo lockfiles remain unchanged in this source capture. Forge
must resolve the reviewed new closure offline against the separately sealed
vendor inputs, inspect the exact lock deltas, then qualify that immutable result.
No host compiler, test runner or ad hoc Cargo resolver was used. Source formatting
also requires the approved formatter stage.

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

- `mesh::tests`: shipped drive orchestration, saved options and credential
  ordering, commit failure, uncertain Finish replay, canceled sheet, ephemeral
  password, profile mismatch, bound rejection, cancel intent, concurrent
  verification/sign-out ownership, failed resource retirement and refusal to
  fall back to HTTP from a retired mesh handle.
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
then native registration, assertion, cancellation, process restart, network
recovery and decoder runtime checks. A Linux build with Windows code excluded
does not satisfy that requirement. Linux needs current-portal D-Bus integration,
sandbox entitlement, X11/Wayland dialog behavior and restart/network/media checks.
macOS users retain the dedicated Apple app. Unsupported TV clients are not
completed by this desktop work.
