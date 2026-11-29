# Bluefin Android

Native phone, tablet and TV client candidate. See [Android implementation and remaining gates](../../docs/bluefin/android.md).

The Gradle application can run the original synthetic demo without JNI. Live operations require the packaged JNI library and Android support from the existing shared Rust core. Retained build and device results apply only to their frozen source snapshots. The mesh invitation adapter described below requires fresh JNI/APK and device qualification.

Generated output belongs in bounded build storage. Pass `-PbluefinBuildDir` and `-PbluefinJniDir`, and keep Gradle user/project caches outside the checkout. Do not put credentials or deployment settings into this tree.

## Mesh invitation connection

Connect accepts an MC1 code or Bluefin invitation link, a photo, or an imported image/screenshot. Camera and image-picker actions depend on installed platform handlers; manual entry remains available on TV. The shared Rust decoder validates exactly one invitation before any connection starts. Captured photos use a private temporary provider and are removed after import or cancellation. Codes, browser URLs and image bytes are excluded from saved-instance state.

The Rust native adapter returns after each journal transition. Android commits that transition with an encrypted, revision-checked Keystore journal before requesting the next step. Identity and request IDs are saved before Begin; the exact prepared Finish is saved before transmission and replayed after a lost response. Expiry can retire an attempt only before a Finish has been prepared. Cancellation reconciles an uncertain result and retains the device key until an issued session is revoked or a signup is denied. A validated browser callback resumes the same attempt; it does not authorize an account. TV can display the same validated passkey continuation as a QR for a phone while Finish remains bound to the TV's device identity.

After Finish, the adapter verifies an ordinary authenticated library request before activating the tokenless mesh account. Native requests, artwork and playback retain the protected session, device key, server pin and application-approved relay policy. Sign-out keeps inactive cleanup authority until local resource release and server revocation are acknowledged. The existing HTTPS/passkey QR and QuickConnect choices remain separate account paths; a pending mesh attempt must be resumed or disconnected first.

Regression sources cover Rust transition policy, exact Finish replay, CAS conflicts, encrypted custody, account activation, playback owner separation and actual Android storage/JNI limits. These sources are not execution evidence. Qualification still requires all three JNI ABIs, the final APK, camera/import/manual and browser return, process death, approval, expiry, sign-out, authenticated media and real relay recovery on the supported device route. Existing optical and platform acceptance failures remain open.

## Passkey QR appearance candidate

The passkey image follows the same system light/dark setting as `bluefinColorScheme`. A theme change fetches only a new appearance of the already validated canonical QR route; it does not initiate another sign-in request. The current attempt keeps at most two decoded images in memory, clears them when the attempt ends, and retains the 64 KiB encoded PNG limit and redirect refusal. PNG dimensions are checked before allocating the decoded bitmap. The preview uses at least 320 physical pixels where its viewport permits, and a native full-window image view provides more room without cropping the artwork.

`MainActivity` handles night-mode `uiMode` changes in place only while the passkey screen owns a pending attempt, so its existing coroutine is not recreated. Compose recomposes from the configuration; the activity reapplies the existing theme resources and window/system-bar appearance. The passkey screen releases this exception on disposal. Outside that screen, or when the device UI-mode type changes, the activity explicitly keeps its previous recreation behavior; other configuration and process recreation behavior is unchanged. Proofs and images are not added to saved-instance state or disk storage.

This caller change has no new APK or device acceptance. Qualification must verify a pending attempt across light/dark changes, including while its larger image is open; confirm one initiation and normal cancellation/expiry; check the retained PNG size cap; and exercise phone layout, TalkBack, TV D-pad focus and Back with the final scanner-qualified image. Existing Android acceptance limitations still apply.

The lifecycle handling follows Android’s documented [dark-theme configuration change](https://developer.android.com/develop/ui/views/theming/darktheme#configuration-changes) and [Compose configuration behavior](https://developer.android.com/guide/topics/resources/runtime-changes#react).
