# Local unified music contract

This module projects explicitly supplied local observations into one deterministic
view. It does not change source libraries, fetch provider data, authorize accounts,
call models, or provide a server index. Only appleMusic, personalLibrary and
fileImport observations enter the index. Other providers are reported in
excludedProviders. The policy cannot be overridden by caller JSON.

Every entity preserves its complete provider/account/source ID references. Strong
identities are typed by entity kind. MusicBrainz release groups describe a family;
they never collapse distinct album releases. ISRC edges require compatible title,
artist, version, explicit and duration metadata. A contradiction anywhere in a
connected component leaves all its observations separate. Matching names and
release-group families form grouped review blocks, not automatic identity links.
Input order and exact duplicate observations do not affect the projection.

The active cache contains one context and revision. Replace builds an entire
validated snapshot before committing it; errors preserve the old snapshot.
Page, Search and Recommend require its exact context and revision. Clear accepts
the active context; a stale clear cannot erase a replacement. Callers must clear
their context on logout, disconnection, or account retirement. They must also fence
asynchronous adapter completions against account changes.

Search builds Unicode-folded documents, trigram postings and one/two-character
word-prefix postings once per replacement. Querying intersects the rarest postings
then verifies candidates. Identity comparisons deliberately do not use this fold.
Explicit filters are artist:, album:, genre:, year:YYYY or year:YYYY..YYYY,
after:YYYY, before:YYYY, explicit:true/false, and -live. Quoted values are supported.
The phrases without/exclude/excluding/not live optionally followed by
versions/recordings/tracks also constrain search. Optional interpreted intent can
add constraints but cannot weaken these explicit filters. Contradictory constraints
return no results. Text sent to an optional local model is the query alone; this
module has no model path.

Recommendations accept only caller-provided local selection counts and likes.
Selection is not represented as playback. They use bounded integer artist/album/
genre affinity with artist/album variety and stable ID tie-breaking. UI adapters
must require an explicit opt-in and retain/delete their signals locally.

## Limits

- Request and serialized response: 8 MiB. Snapshot: 10,000 observations.
- Context/account: 512 UTF-8 bytes; source ID: 256; provider: 64 ASCII alphanumeric.
  Identity strings are nonempty, trimmed and contain no controls.
- Title/album/version: 1,024 UTF-8 bytes. Optional album/version must be nonempty
  when present. Artists: up to 16, each 512 bytes; empty artist arrays are valid.
  Genres: up to 32, each 128 bytes. Metadata whitespace is preserved.
- Typed identities: up to 16, at most one per namespace. MusicBrainz IDs are
  canonical non-nil UUIDs. Apple Music catalog IDs are raw IDs up to 128 ASCII
  alphanumeric, dot, underscore or hyphen bytes.
- Track ISRCs canonicalize hyphens and case, then require a standard 12-character
  ISRC. Durations are 1..86,400,000 milliseconds. Years are 1000..3000.
- Page/Search limit: 1..100, offset 0..10,000. Search query: 1,024 UTF-8 bytes,
  up to 32 distinct normalized terms. Intent terms/artist/album/genre:
  512/256/256/128 bytes.
- Recommend limit: 1..50. Signals: up to 10,000 unique current entity IDs;
  selectedCount 0..1,000,000; lastSelectedDay cannot be in the future.
- Native C-ABI envelope: Replace 8 MiB; Recommend and transfer metadata operations
  2 MiB; other operations retain 64 KiB. Platform adapters may set tighter bounds.

No invalid observations or oversized result sets are silently truncated. An adapter
can omit unusable provider rows only while reporting the skipped count to the user.

## Bindings

Native uses flattened operation plus request fields. WASM exports accept a JSON
string containing the request fields. Both return the same JSON response.

| Native operation | WASM export | Request |
| --- | --- | --- |
| musicLibraryReplace | webMusicLibraryReplace | context, observations |
| musicLibraryPage | webMusicLibraryPage | context, revision, kind?, offset=0, limit |
| musicLibrarySearch | webMusicLibrarySearch | context, revision, query, offset=0, limit, intent? |
| musicLibraryRecommend | webMusicLibraryRecommend | context, revision, signals, nowDay, limit |
| musicLibraryClear | webMusicLibraryClear | context |

Replace returns revision (SHA-256 string), total, counts (artists/albums/tracks/
playlists), conflicts (reason and sources), and excludedProviders. Page returns
items, total and hasMore. Search additionally returns needsInterpretation and
interpreted booleans. Recommend returns items and reasons (id/reason), plus optional ignoredSignalIds for removed historical entity IDs. Clear
returns cleared:true.

The synthetic example unified_music_benchmark constructs 10,000 observations,
warms 100 searches, and measures 1,000 mixed Unicode/prefix/filtered searches.
Its build and p50/p95 timings are evidence only after execution in the admitted
Forge plan; source authorship alone claims no performance result.
