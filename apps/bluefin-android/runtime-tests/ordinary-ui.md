# Ordinary UI acceptance

## Native connection and ordinary app journey

Run `NativeConnectEntryTest#primaryConnectOpensNativeInvitationEntryAndReturnsToPublicBrowsing`
on an owned disposable installation, with `bluefinDisposableDevice=true`, to check
the actual MainActivity navigation and QR/code form. This case does not claim a
successful credential ceremony.

Run `OrdinaryUiRuntimeTest#ordinaryUiJourney` against an owned Bluefin library that
offers the production PQ iroh account protocol and native passkeys. Use the exact
candidate APK and JNI from the approved Forge qualification route; package only
the matching instrumentation when the production artifacts are already qualified.
Record their source and artifact hashes. The legacy HTTP fixture cannot stand in
for this native credential journey.

The host drives ordinary MainActivity through the device panel:

1. Browse public Home, public libraries, and music on the device before connecting.
2. Open **Connect**, then submit the owned library's current Bluefin code or import
   its QR image. The library-account form is also available from **Connect a
   library account**. Enter an account name only when a signup invitation requires
   it; there is no server-address or URL/password form. If configuration recreation
   interrupts primary Connect decoding, the app keeps the decoded code and explicitly
   asks you to tap **Connect device** again; a retired screen never opens a prompt.
3. Confirm the native system passkey prompt. If the existing account requires
   verification, enter its password in the inline account-verification step, then
   complete native passkey registration. Neither step opens a browser.
4. Record the exact owned library/account identity and synthetic library admission.
   Exercise the ordinary library, audio/video playback, seek, queue and background
   controls. Record visible UI and actual player-time/decoder telemetry.
5. Sign out through the ordinary app UI, confirm cleanup finishes, and check public
   browsing remains available. For account separation, connect the second owned
   account through its own invitation and native prompt, repeat the applicable
   media checks, then sign out and finish its cleanup.

The observer leaves the legacy debug exception disabled and emits
`ORDINARY_UI_READY transport=production-pq-iroh authentication=native-passkey`.
It requires any observed account to be a protected mesh account without a bearer.
It observes account/cleanup state and existing screen/service players on Main;
it never creates a player, controller, account or replacement UI.

The host writes `PASS` to the app-private `ordinary-ui-finish` event only after
the accepted native journey, media/account-separation evidence and final UI
sign-out. The observer retains the host-verdict and cleanup checks, additionally
requires an actual mesh-account observation, and remains bounded to twenty minutes.
Record partial or failed journeys explicitly; observer success alone is not
acceptance. Restore only owned routes/settings and dispose fixture credentials
after evidence.

Native credential, image-picker recreation, device and network qualification are
pending until this exact candidate can run through the approved build and device
environment. A source review or the entry-only instrumentation case cannot satisfy
those gates.

## Explicit legacy protocol and media compatibility

`AuthenticatedRuntimeTest` remains the separate exact-loopback protocol/media
fixture. Its test setup signs in programmatically using the existing debug-only
exception for `http://127.0.0.1:18765`; it does not use a removed URL-entry form.
Keep its actual JNI/CoreClient/MusicService assertions for decoded audio and video,
seek/queue behavior, preparation cancellation, background ownership, offline
downloads, account separation, independent cleanup outcomes and sign-out.

Run those cases against the owned server from `runtime-tests/fixture.rs`, honoring
their existing host-driven offline and background/notification signals. Keep all
fixture cleanup assertions and dispose the synthetic credentials afterward.
This lane measures the historical protocol and media behavior only. It supplies
no production PQ transport, native passkey or ordinary account-entry evidence.

## Full-catalog successor acceptance

Use the current source-matched JNI/APK on the already admitted disposable device. Preserve the existing ownership, three-ABI and package receipt checks. The source-only unit additions are `FullCatalogTest` and `PublicLiveDirectoryTest`; they do not prove upstream availability.

Run the existing `NativePublicBooksTest#reviewedWholeBooksRenderFromRealTextAndCloseWhenTheirSourceTurnsOff` with `bluefinDisposableDevice=true`, `bluefinReviewedBooksFixture=true`, and the exact `bluefinSourceCommit` / `bluefinNativeCoreSha256` bindings. It now requires the enabled-by-default Gutenberg source with an initially unselected country, temporarily selects US, checks both retained reviewed editions plus a full-catalog edition through the real shared resource operation, opens the production reader, records actual nodes/screenshots and scroll/first-render latency, and verifies source-off dismissal and preference restoration. Evidence stays in the app's `book-reader-acceptance` directory. Provider failures are retained as failures.

The final visual workflow must also browse beyond four Gutenberg pages and scroll back, open an Archive work and its files (audio collections must retain the whole ordered queue), view a permitted Commons image, add an explicit public M3U source, and browse/search the real IPTV.org directory. Select a legitimate available channel, observe advancing native playback, then turn its directory or Free TV switch off and confirm retirement. Record actual source/rights text and failure evidence; a provider-error card or publisher link is not positive in-app playback. Confirm Bluefin Connect is the first More action and connected library channels remain above free rows. Do not touch physical pairing, existing user accounts or an unowned emulator.
