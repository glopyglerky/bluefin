# TestFlight release

The default Apple release route is an external TestFlight group. An email-only
group can remain private. Family testers do not need App Store Connect team
roles. Internal-only archives cannot be assigned to an external group.

The source provides archive/export commands. An available, admitted native Mac
executor, distribution signing access, an App Store Connect app record, actual
uploads and device acceptance are separate requirements. These commands alone
do not establish a qualified release.

## Archive and export

Use the exact source and matching device Rust libraries selected by the release
owner. Generate the provisioned project from `project.yml`; do not reuse a
project generated for an optional Personal Team profile. Run the helper only in
the admitted Apple build job. It does not grant execution or network authority.

The existing `BuildApps` helper accepts two additional explicit targets:

- `testflight-ios` archives the Bluefin scheme for a generic iOS device.
- `testflight-tvos` archives the BluefinTV scheme for a generic tvOS device.

Both retain the archive and run Xcode's App Store Connect export. Existing
`ios`, `tvos`, simulator targets and the no-argument invocation still produce
unsigned development candidates.

The release owner supplies these values outside source:

| Variable | Meaning |
| --- | --- |
| `BLUEFIN_CORE_OUT` | Directory with the source-bound device Rust libraries, as for unsigned builds. |
| `BLUEFIN_XCODE_DERIVED` | External build directory. The selected `testflight-ios` or `testflight-tvos` child must not already exist. |
| `BLUEFIN_APP_OUT` | External artifact directory. The selected TestFlight child must not already exist. |
| `BLUEFIN_APPLE_TEAM_ID` | The active paid team's ten-character identifier. |
| `BLUEFIN_BUILD_NUMBER` | A unique App Store Connect build number with one to three numeric components. This helper accepts at most 64 bytes. |
| `BLUEFIN_XCODE_JOBS` | The positive parallel job count allowed by the build owner; default 1. This setting is not resource admission. |
| `BLUEFIN_ALLOW_PROVISIONING_UPDATES` | `1` only when the job is allowed to contact Apple for signing/provisioning. Default `0` uses existing access. |
| `BLUEFIN_APP_PROFILE` | If set, it must be `provisioned`. |

The build number is passed as `CURRENT_PROJECT_VERSION` to the entire archive
operation so embedded app and extension targets receive the same value.
`manageAppVersionAndBuildNumber` stays false, preserving the selected number.
The helper validates the export profile before building and supplies the
selected team in a private copy of the export options.

The retained paths are:

- `testflight-ios/Bluefin.xcarchive` and `testflight-ios/export/`.
- `testflight-tvos/BluefinTV.xcarchive` and `testflight-tvos/export/`.

Do not delete a failed archive/export attempt to make a retry appear successful.
Retain its diagnostics. A new build attempt uses fresh derived and artifact
directories. The release owner binds the source, generated project, Rust
libraries, compiler/SDK, signing profile and actual artifact digests to its
qualification result.

## Provisioning and upload

Provision the app identifiers and the embedded watch, widget and Top Shelf
identifiers needed by the selected target. The default provisioned project
enables SharePlay, and tvOS also uses the Top Shelf application group. The
corresponding capabilities must be present in the actual profiles.

Validate the exported artifact and upload that exact artifact through Apple's
supported tooling. This helper stops after export; it does not upload, create
tester groups, send invitations or claim that Apple has processed a build.
Select the correct platform under the App Store Connect record. Resolve
processing failures, complete beta metadata and submit the external build for
review. Only an available external build belongs in an installation link.

Before replacing a previously developer-installed app, verify the signing team,
application identifier prefix, Keychain access groups and stored device identity
migration on a real device. Bundle identifier equality alone does not establish
an identity-preserving upgrade.

## Encryption declaration

The release metadata does not predeclare `ITSAppUsesNonExemptEncryption` or an
`ITSEncryptionExportComplianceCode`. The mesh build includes cryptography in its
Rust dependency closure beyond a simple call to OS-provided HTTPS. Inspect the
actual selected artifact and answer Apple's encryption questionnaire for that
release. Record the supported classification and any required documentation
before adding an exemption or compliance code. Do not set an exemption merely
to suppress the questionnaire.

## Installation and connection acceptance

Test iOS and tvOS separately through TestFlight on physical devices. Include an
existing installation upgrade and a first-time tester with Bluefin absent.
Confirm that app installation and Bluefin connection authorization are distinct.

For the connection flow, test returning to the original QR after installation,
an expired invitation requiring a freshly authorized replacement, own-account
device enrollment, signup approval and revocation. Invitations and device
secrets must not enter TestFlight links, telemetry or the app manifest.

Apple TV has initial manual invitation entry and branded passkey QR rendering
through the shared renderer. The complete remote/phone journey still needs
physical acceptance, including scan compatibility, expiry and returning from the
phone to the same pending attempt. Keep exact device-bound Finish retries and
protected pending state when extending the initial handoff. A successful archive
or export does not establish any of these runtime results.

The build-number helper tests can run in an admitted host Rust job. They check
input validation only. Actual Xcode archives, signing, App Store Connect
validation/processing, TestFlight updates and device journeys require the
admitted Apple executor and cannot be qualified by those host tests.

## Apple references

- [External TestFlight testers](https://developer.apple.com/help/app-store-connect/test-a-beta-version/invite-external-testers/)
- [Archive/export workflow](https://developer.apple.com/library/archive/technotes/tn2339/)
- [Upload builds](https://developer.apple.com/help/app-store-connect/manage-builds/upload-builds/)
- [CFBundleVersion](https://developer.apple.com/documentation/bundleresources/information-property-list/cfbundleversion)
- [Encryption export compliance](https://developer.apple.com/help/app-store-connect/manage-app-information/overview-of-export-compliance/)
- [TestFlight installation and updates](https://testflight.apple.com/)
