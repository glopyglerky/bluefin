# Unified native music library

Music opens Your Music by default. Artists, albums, songs and playlists share one local index across the currently authorized Apple Music library, the connected personal library and audio already imported on this device. Apple Music catalog browsing and the original library screens remain available in the source selector.

## Identity and playback

Native adapters pass observed metadata and typed identifiers to the shared Rust index. Matching names alone never establish identity. Compatible recording codes and typed catalog or MusicBrainz identifiers may combine sources. Conflicting editions stay separate. Missing artist information stays missing, including local files that only have a title.

Each combined result retains its original source choices. Playback and collection browsing use the retained MusicKit Song, Album, Artist or Playlist, the existing personal-library MediaItem, or the existing device-music track. The client does not guess a playback URL from an index identifier.

The unified screen reuses the existing Apple Music collection views and player owner. Spotify and TIDAL metadata cannot enter this adapter or its index. Their separately approved workflows remain separate from the unified catalog.

## Loading and search

The first search uses the current local Rust index. Refresh reads actual provider pages without blocking existing indexed searches. Apple Music consent restoration binds through the existing AppleMusicConnection, so a returning authorized user can load the unified library without first visiting a separate provider screen.

Library and search results load in bounded pages as rows appear. Refresh retains previous authorized observations when a provider page fails and shows that failure. Successful category refreshes remove observations that disappeared. The local index currently admits up to 10,000 observations and an 8 MB serialized snapshot. A reached limit is visible, and original provider/library browsing remains available.

Account changes, Apple permission changes and provider disconnection clear the visible index. Old refresh work drains before the old Rust cache is cleared and a new context is published. Real source objects are checked against the current account and provider epoch before playback.

## Private local suggestions

Suggestions from my selections starts off. When enabled, Bluefin retains bounded local selection counters and observed personal-library favorites in device-only Keychain storage. They are not play counts, cloud history or a shared listening profile. Turning the option off clears its retained history.

The shared Rust ranking operation uses these signals with the currently indexed library. It does not send the library or selection history to a model.

## Descriptive searches

Understand music requests on this device is a separate option that starts off. Ordinary local search runs first. If the shared search operation identifies a descriptive query, a supported Apple device can use the existing LocalAssistanceRunner and its single execution permit to interpret only the user's words.

The Foundation Models response has typed, bounded fields for literal terms, artist, album, genre, year range, live-recording exclusion and explicit-version preference. The existing Rust local-assistance owner validates that response before the search index receives it. The interpreted filters are visible, and Search literal words restores the original query.

No catalog rows, provider metadata, credentials or selection history are model input. There is no remote model or paid fallback. Unavailable model support leaves ordinary search and deterministic local ranking available.

## Qualification boundary

The native tests cover provider exclusions, metadata bounds, unknown artist preservation, exact Apple catalog identity extraction, query-only model input, and backward-compatible assistance response decoding. Source inspection and authored tests do not establish compilation, hardware model availability, physical playback, provider login or installed-device acceptance. Those require exact-source Forge runs and the relevant authorized provider/device journey.
