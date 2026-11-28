# Native music connections and playlist transfers

The Music toolbar and Settings open one Music Services screen. Connected accounts and saved transfers appear there. Add music service reveals the provider picker. The existing Apple Music library and player remain directly available.

## Spotify connection

The native client uses Authorization Code with PKCE, an exact registered HTTPS return address, a ten-minute one-use authorization attempt and the read-only playlist/library scopes. It verifies /v1/me before showing Connected. Development-mode approval failures remain explicit errors.

A shipped client may enable the system HTTPS authentication return only after its associated domain is configured. Otherwise the browser return page provides Copy return address. Bluefin validates the complete callback destination and state before exchanging its code. Apple TV displays the authorization QR and accepts the returned address through its native keyboard. No custom-scheme Spotify redirect is assumed.

Public configuration comes from the current instance's musicServicesConfiguration operation, existing build settings, or the collapsed Advanced setup section. Client secrets are never requested or accepted. Missing registration disables account connection while file imports remain available.

Refresh credentials and pending authorization attempts use device-only Keychain entries scoped to the Bluefin server/account identity. The signed-out device context remains separate. Account changes invalidate asynchronous work. Disconnect stops local use immediately and removes the Spotify credentials and transfer history. A retained opt-out prevents a failed deletion from silently reconnecting.

## Review and copy

Choose a Spotify playlist or Liked Songs, or import a local UTF-8 CSV/JSON playlist file. Source metadata is matched to the current Apple Music storefront through the official MusicKit request API and the shared Rust matching policy.

Only a unique compatible recording match is selected automatically. Ambiguous matches need an explicit choice. Unavailable songs are shown as skipped. Incomplete or interrupted matching cannot execute a copy.

Copy creates a Bluefin-owned Apple Music playlist. Sync additions retains occurrence counts so repeated songs remain repeated, removals and re-additions do not cause blind duplication, and destination edits are preserved. Additions are written in batches of up to 100. Each remote write gets a durable pending record before execution.

A lost or failed write remains uncertain. Bluefin does not retry it automatically. Creation is reconciled only against the transfer's exact random marker. An uncertain append is confirmed only when the destination matches the entire previously observed sequence followed by the intended addition. Other changes keep the transfer paused.

Automatic checks are optional and run only while Music Services is open. They prepare a review; the user must still press Copy or Add songs. There is no background-write or two-way-delete claim.

## Other services and local music

The provider picker gives truthful official-app destinations for YouTube Music, TIDAL, Amazon Music, Deezer and Qobuz. It does not report these services as connected without official account verification. TIDAL cross-service transfer requires approval. Other restricted APIs remain labeled accordingly.

The file importer reads at most 1 MB and never fetches media URLs or filesystem paths supplied inside playlist metadata. It accepts the shared Rust CSV/JSON contract. Imported files are one-time transfers and do not create an automatic provider connection.

Device music and connected-library navigation remain available independently of Spotify. Apple TV uses supported server libraries rather than claiming a local Files importer.

## Bounds and retained state

A source snapshot contains at most 5,000 songs. Transfer history retains at most 10,000 source occurrences and never discards history to continue syncing. At the bound, the user can keep the existing playlist and start a new destination. The device retains at most 32 transfer records.

Spotify metadata stays in the connection/transfer workflow. It is not an AI input, shared catalog, audio cache or mixed-service Spotify player. Source attribution and original Spotify links accompany the metadata.

## Qualification

This change includes native tests for PKCE, callback identity/state, read-only scopes, pagination origin controls, duplicate preservation, uncertain-write reconciliation and provider identifiers. The source commit alone does not establish native compilation, a real provider login, a completed account transfer, or installed-device acceptance. Those need exact-source Forge qualification and configured, user-approved provider accounts.

## Primary references

- https://developer.spotify.com/documentation/web-api/tutorials/code-pkce-flow
- https://developer.spotify.com/documentation/web-api/concepts/redirect_uri
- https://developer.spotify.com/documentation/web-api/references/get-playlists-tracks
- https://developer.spotify.com/policy
- https://developer.apple.com/documentation/applemusicapi/create-a-new-library-playlist
- https://developer.apple.com/documentation/applemusicapi/add-tracks-to-a-library-playlist
- https://developer.apple.com/documentation/musickit/musicdatarequest
