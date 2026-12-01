# Native Bluefin passkey distribution

Bluefin Connect resolves a QR or connection code into a pinned iroh endpoint.
The NAS does not need a public website, and the person connecting does not
enter a server URL. Account verification, passkey options, and the signed
connection result travel through the existing authenticated post-quantum
mesh channel.

The operating system still requires a relying-party identity for a passkey.
This identity belongs to the Bluefin app distribution. It is not the NAS's
network address. The apps and NAS configuration must agree on it before a
release is shipped. A code cannot change the app's trusted identity.

## Prepare the distribution identity

Use a domain controlled by the distributor. Keep its configuration and signing
identities outside the source checkout. The preparation tool accepts an exact
Apple application identifier and the actual Android signing certificate
fingerprints:

```json
{
  "rp_id": "accounts.example",
  "apple_app_ids": [
    "ABCDE12345.org.example.bluefin",
    "ABCDE12345.org.example.bluefin.mac",
    "ABCDE12345.org.example.bluefin.vision"
  ],
  "android_apps": [
    {
      "package_name": "org.example.bluefin",
      "sha256_cert_fingerprints": [
        "01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF"
      ]
    }
  ]
}
```

These are examples, not registered application identities. Apple application
identifiers must come from the actual signed app and provisioning profile.
Android fingerprints must come from the certificate that signs the distributed
app, including the Play app-signing certificate when Play signs the release.
Never grant a wildcard app identity or include an unrelated signing certificate.

Within the admitted packaging workflow, run:

```sh
python3 tools/prepare-native-passkeys.py /absolute/distribution.json /absolute/fresh-output
```

The output binds one identity to every consumer:

| File | Consumer |
| --- | --- |
| `apple-app-site-association` | `https://<rp_id>/.well-known/apple-app-site-association` |
| `assetlinks.json` | `https://<rp_id>/.well-known/assetlinks.json` |
| `native-passkeys.json` | The `native_passkeys` section of the NAS mesh configuration |
| `BluefinPasskeys.xcconfig` | Apple build setting `BLUEFIN_PASSKEY_RP_ID` |
| `android-passkeys.properties` | Gradle property `bluefinPasskeyRelyingPartyId` |

Publish both association files over valid HTTPS with status 200, JSON content
type, and no redirect or sign-in requirement. Publishing an association file
does not expose a NAS, grant an account session, or put authentication on an
HTTP path. The operating system uses it to confirm that the signed app may use
the distribution's passkeys.

The app sends the credential's original client data to the NAS unchanged.
Android supplies its own signing-certificate origin. Neither the app nor a QR
may replace that origin or select an extra allowed origin.

## Apple packaging

The provisioned iPhone/iPad, Apple TV, Mac Catalyst and visionOS targets contain
the `webcredentials:$(BLUEFIN_PASSKEY_RP_ID)` entitlement and the matching
`BluefinPasskeyRelyingPartyID` bundle value. Supply the verified RP setting to
the admitted Xcode command. Enable Associated Domains on the actual app IDs
and use provisioning profiles that authorize that entitlement.

The app uses AuthenticationServices for registration and assertion. The system
owns credential storage and user verification; Bluefin receives only the
credential response. The NAS binds it to the same pending connection and
original device identity.

The source keeps Personal Team packaging separate. An unentitled Personal Team
build cannot activate native passkeys by adding an Info.plist value. A release
must use the provisioned target with its real entitlement. TestFlight packaging
fails if the RP setting is absent or malformed. Unsigned qualification may leave
the setting empty; that candidate must not be reported as a working passkey
distribution.

Before release, inspect the final signed app, not only project settings:

1. The bundle RP value equals the reviewed distribution RP.
2. The signed entitlement contains the exact matching `webcredentials` entry.
3. The provisioning profile authorizes that app and entitlement.
4. The published association includes the actual application identifier.
5. A physical device performs registration and assertion without a web page.

These are distribution checks, not steps presented to the person connecting.

## Android packaging

Supply `-PbluefinPasskeyRelyingPartyId=<rp_id>` in the admitted Gradle job.
The app reads the generated `bluefin_passkey_relying_party_id` string and
compares it with the options received over the pinned mesh channel before
opening Credential Manager.

The preparation tool derives the server's
`android:apk-key-hash:<base64url SHA-256>` origins from exactly the same
certificate fingerprints used in Digital Asset Links. Certificate rotation
must update both the reviewed server profile and association file before the
newly signed app is distributed. Do not set Credential Manager's origin on
behalf of another party.

## Server and existing credentials

Merge the generated `native_passkeys` object into
`BLUEFIN_MESH_CONNECT_CONFIG`. The native profile has an exact RP ID, HTTPS
origin, and bounded list of approved Android signing origins. It does not
change the pinned endpoint in a QR or permit another server identity.

Existing browser credentials remain in their original RP scope. Native
credentials use the configured native scope and a stable, NAS-bound user
handle, so connecting to a second NAS does not overwrite the first NAS's
credential in the platform provider. Switching a pending claim to the native
profile does not relax account password, lockout, remote access, invitation,
device-proof, expiry, or single-use checks.

A server without the native profile must report that native passkey setup is
unavailable. An app must retain its connection for retry or let the person
choose another code. It must not redirect to a browser, reinterpret the code
as a URL, or downgrade to an HTTP bearer session.

## Platform references

- [Apple: Supporting passkeys](https://developer.apple.com/documentation/authenticationservices/supporting-passkeys)
- [Apple: Supporting associated domains](https://developer.apple.com/documentation/xcode/supporting-associated-domains)
- [Apple: Food Truck sample and signing capabilities](https://developer.apple.com/documentation/swiftui/food-truck-building-a-swiftui-multiplatform-app)
- [Android: Credential Manager prerequisites](https://developer.android.com/identity/credential-manager/prerequisites)
- [Android: Create passkeys](https://developer.android.com/identity/passkeys/create-passkeys)
- [Android: Sign in with passkeys](https://developer.android.com/identity/passkeys/sign-in-with-passkeys)
