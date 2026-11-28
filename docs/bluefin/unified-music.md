# Unified music, local search, and account transfers

## Product behavior

Your Music is a local projection of the libraries a person has connected. The projection keeps the original source references and playback objects. A merged row can offer more than one source; choosing one goes through that source's existing account, availability, and playback checks.

Music Services is the entry point for connecting accounts and reviewing transfers. Spotify playlists and liked songs can be reviewed for copying into Apple Music. File imports use bounded CSV or JSON metadata. Unsupported services expose their real connection or import availability instead of a simulated Connect action.

A library projection and a provider transfer are separate operations. Refreshing, searching, liking, or merging the local view never edits a provider library. The transfer workflow creates a chosen Apple Music destination and appends reviewed additions. It does not delete or reorder existing songs.

## Rust ownership

The shared implementation is in crates/bluefin-contract/src/unified_music. Native clients call the same implementation through their Rust bridge; the browser uses its WebAssembly exports. The module performs no network requests and has no credential, telemetry, account mutation, or model interface.

The process owns one bounded active index. A successful replacement publishes a complete validated snapshot atomically. Failed replacements leave the previous snapshot intact. Reads require the current context and exact revision. Old-context clears cannot erase a newer account's index.

Platform adapters own provider authorization, pagination, local preferences, UI, and real playback objects. They retire asynchronous work when an account or provider changes. Native adapters serialize cache ownership so a late older replacement cannot overwrite the next account. Android local reads use a separate bounded path from network requests, keeping cached search available during provider pagination.

Apple's Foundation Models SDK is called through a small Swift adapter. Rust owns the query input limits, output schema, request identity, expiry, cancellation result handling, and accepted search filters. The existing local-assistance runner and physical inference permit remain the single model owner.

## Identity and conservative merging

An observation consists of entity kind, exact provider/account/source identity, typed external identifiers, and bounded metadata. Artists, albums, recordings, and playlists are distinct entity types.

The automatic identity evidence is:

| Evidence | Treatment |
| --- | --- |
| Same complete source identity and identical observation | Idempotent duplicate |
| Same complete source identity with contradictory data | Reject the replacement; refresh the source |
| Compatible typed MusicBrainz or Apple catalog identity | Candidate connection within the same entity kind |
| Same ISRC with compatible title, artist set, version, explicit rating, and duration | Candidate recording connection |
| Artist, album, or song names alone | Review evidence; preserve separate sources |
| MusicBrainz release group | Album-family review evidence; preserve individual releases |
| Playlist names or identical contents | Preserve independent playlists |
| MusicBrainz release-track identifier | Never reinterpret as a recording identifier |

The engine builds connected components from accepted identity evidence, then validates each entire component. A contradiction anywhere in a component prevents that component from being merged. This avoids a transitive chain where A resembles B and B resembles C but A contradicts C.

Known identifiers within a namespace must agree. Known explicit ratings, recording identifiers, artist identities, version metadata, and durations must not conflict. Duration endpoints may differ by at most two seconds. Album release years must agree when supplied. Live, remastered, clean, deluxe, and other edition information is retained.

Identity comparison uses case and whitespace normalization. It does not remove accents, punctuation, or edition words. Adapters validate original metadata without shortening identity-bearing text. Unusable records remain available in their source library, with a visible skipped count.

Observations and identities are sorted canonically. SHA-256 identifies revisions and projected entities. The same valid input set produces the same projection regardless of input order, and repeating an identical observation does not change it. Entity IDs can change when new identity evidence changes a component; they are identifiers for the current projection, not a promise of permanent external catalog identity.

Every projected entity retains its full source list. A conflict never removes the original records. Review blocks group matching names or album families instead of generating every pair, which avoids quadratic review output.

## Search

The index builds normalized searchable documents, trigram postings, and one- and two-character word-prefix postings once per snapshot. Search reuses those structures. It intersects the rarest postings first and verifies the resulting candidates before ranking them. Repeated query trigrams are deduplicated.

Search normalization uses the pinned Unicode fold and trigram implementation from T3 Code LS. The imported module retains its SQLite public-domain table provenance and T3 MIT attribution. This more permissive normalization is used for finding music, while identity matching retains its stricter rules.

Deterministic filters include artist, album, genre, release year or year range, before/after a year, explicit rating, and excluding live recordings. Quoted field values are supported.

Examples:

    artist:"Miles Davis" year:1950..1969 -live
    album:"Kind of Blue"
    genre:jazz explicit:false
    before:2000 without live versions

Title equality, title prefixes, and title/artist/album/genre matches have fixed integer weights. Stable entity IDs break ties. Results are paged in groups of at most 100.

If the ordinary search finds no results for a longer natural-language query, the Apple client can request an on-device interpretation when the user has enabled it and the actual system model is available. Existing deterministic results remain visible while interpretation runs.

The model receives the user's query text only. It can propose terms, artist, album, genre, inclusive year bounds, excluding live recordings, and explicit rating. It receives no library records, provider metadata, account data, or selection history. Unknown fields, oversized text, invalid years, unsupported output, expired requests, and stale completions are rejected.

Explicit deterministic filters remain in force. Model-proposed restrictions are intersected with them. A contradictory interpretation yields no results instead of weakening an explicit restriction. The UI shows the proposed interpretation and provides the literal-search route.

There is no remote inference fallback. Browser and Android clients retain deterministic local search without claiming an unavailable local model.

## Local recommendations

Recommendation activity is off by default. Where enabled, the UI records explicit selections and likes on that device. A selection is not reported as a completed play or listening duration. Disabling the feature deletes its local activity; clearing history is also available.

For an observed entity, the affinity contribution is:

    weight = min(selection_count, 64) + (64 when liked, otherwise 0)

Artist, album, and genre affinity sums use that bounded weight. Artist and album selections contribute their own names to the corresponding affinity. For an available track:

    base = 6 * artist_affinity + 3 * album_affinity + genre_affinity

A direct like contributes an additional 48. The algorithm discounts repeated selections and recent selections, then applies an integer variety penalty as results are chosen:

    adjusted = score / (1 + 2 * chosen_artist_count + 2 * chosen_album_count)

This is a transparent deterministic heuristic, not a trained preference model. Reasons describe the evidence actually used, including a direct like when no artist or genre metadata exists. Stable IDs break equal-score ties.

Signals for entities absent from the current projection are ignored for ranking. The response identifies those signals so adapters can retire them after a fully completed refresh. During partial loading they must be retained because the relevant source page may simply not have arrived yet. Activity remains bounded even when a source cannot complete.

## Transfer correctness

The transfer matcher has stricter automatic acceptance than ordinary search. A unique compatible ISRC match can be selected automatically. Name-only or ambiguous candidates require review. Unavailable or removed source songs remain unavailable without stopping the rest of the playlist.

A destination write is recorded locally before it is sent. If its outcome is unknown, automatic retry is paused. Reconciliation checks the actual destination before allowing further writes. This prevents a lost response from creating a second playlist or appending a batch twice.

Addition tracking retains high-water occurrence counts after confirmed writes. It preserves intentional repeated songs while avoiding reappending a removed-and-returned occurrence. A transfer record belongs to its source account and Bluefin identity. Disconnecting Spotify clears retained Spotify state and its transfer records; previously created Apple Music playlists remain in Apple Music.

Automatic checks run only while the relevant client is open and active. They prepare additions for review. They do not promise background synchronization after the client closes or silently apply a write.

## Provider scope and privacy

The Rust projection currently admits Apple Music, personal-library, and file-import observations. It reports other providers as excluded; caller JSON cannot override that policy.

Spotify remains a user-directed playlist/personal-data transfer source. Spotify's published policy restricts cross-service content integration, analysis of Spotify content, and ingestion of Spotify content into AI models. Spotify-derived metadata therefore does not enter this shared catalog or a model.

All new unified search, matching, and recommendation computation runs on the device. Provider reads still go to the connected service to obtain its library, and an explicitly reviewed transfer writes to the selected destination. The feature adds no Bluefin-hosted listening-history or recommendation database.

The web client requires the local WebAssembly implementation for unified search. If it is unavailable, source browsing remains available and the UI explains the limitation. It does not upload the library to a server-side substitute.

## Platform behavior

| Client | Local unified library | Account-transfer interface | Local query interpretation |
| --- | --- | --- | --- |
| Apple SwiftUI client | Apple Music, personal library, and supported device sources | Native Music Services and reviewed transfers | Optional SystemLanguageModel when genuinely available |
| Shared browser client | Apple Music, personal library, and selected device files | Music Services with Spotify PKCE and MusicKit | Deterministic search; no model is claimed |
| Android Compose client | Authorized personal-library records and exact source choices | System-browser handoff to the instance's Bluefin Music Services | Deterministic search; no model is claimed |

The Android browser session is separate from the native app session. Opening Music Services does not claim that the native Android client can play a connected browser provider. Dedicated clients that do not consume these adapters need their own integration before exposing these capabilities.

Native views use existing system navigation, list/search controls, accessibility behavior, and Bluefin styling. Source browsing remains reachable. Service options stay behind one Music Services entry point.

## Bounds, loading, and verification

The current in-memory index accepts at most 10,000 source observations and an 8 MiB replacement request. Provider adapters use real paginated reads, show initial results before the entire library completes, and make incomplete, skipped, failed, or limited loading visible. Search covers the loaded index. These bounds are explicit; no client should claim a complete larger library.

A new process or retired account rebuilds its in-memory index. Warm searches have no provider request or model-generation dependency. Cold loading and optional model interpretation have separate latency. The benchmark measures the Rust core, not end-to-end UI frame timing or network loading.

The synthetic benchmark contains 10,000 observations, Unicode names, short prefixes, explicit filters, and an adversarial repeated-character query. It reports build time and warmed search percentiles. Performance claims require an executed qualification result on the tested source and hardware.

Tests cover permutation invariance, idempotence, contradictory components, edition preservation, namespace types, provider exclusion, request bounds, stale contexts/revisions, filter intersection, local activity, provider-page retirement, transfer ambiguity, and unknown writes. Platform builds and actual model/provider availability are separate checks.

## Primary references

- Spotify Developer Policy: https://developer.spotify.com/policy
- Spotify PKCE authorization: https://developer.spotify.com/documentation/web-api/tutorials/code-pkce-flow
- Spotify redirect requirements: https://developer.spotify.com/documentation/web-api/concepts/redirect_uri
- Apple MusicKit: https://developer.apple.com/musickit/
- Apple Music user authentication: https://developer.apple.com/documentation/applemusicapi/user-authentication-for-musickit
- Apple on-device system model: https://developer.apple.com/documentation/foundationmodels/systemlanguagemodel
- Apple typed guided generation: https://developer.apple.com/documentation/foundationmodels/generating-swift-data-structures-with-guided-generation
- Pinned source and original licenses: crates/bluefin-contract/third-party/README.md
