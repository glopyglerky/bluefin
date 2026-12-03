# Free libraries

Bluefin supplies ten upstream library options before sign-in. Each source and the master switch can be turned off, and explicit choices survive updates. Public-domain sources retain their required content-country selection. Settings also contains manual RSS/OPDS/PeerTube/public-catalog sources and the existing media-server connections.

## Browsing on iPhone and Apple TV

The Free libraries section has a Source selector when more than one enabled
source matches the current category. Choose a source to narrow that section, or
choose Browse sources to open the complete directory. The directory supports
text search, media-type filtering and an Enabled sources only switch. These
filters change the current view without changing source preferences.

Each directory row shows its source name and media types. About this source
retains the provider's description and supported actions. Manage sources opens
the persistent master and individual switches, country selection and custom
sources. The directory also provides Add a source and Live TV and guide links.

Sources without artwork use compact text previews instead of empty posters.
See all still opens the complete searchable, paginated source. Successfully
loaded shelves remain in place when switching retained categories; unfinished
requests are cancelled while hidden and can resume on return.

## Source coverage

| Source | Discovery | Media actions |
| --- | --- | --- |
| Blender | Complete official Open Movies channel, with search and pagination; 23 videos observed | Exact public/published video plans from the official instance; publisher-enabled downloads; original credits |
| Incompetech | Complete publisher JSON catalog, paginated and searchable; 1,443 tracks observed | Native MP3 play/download with Kevin MacLeod's catalog-wide CC BY 4.0 attribution |
| DVIDS | Actual public recent-video RSS feed and a handoff to full publisher search | The two reviewed legacy items retain native plans; recent feed entries retain source access and notices. Full API search requires an issued API key |
| ccMixter | Bundled records plus public API browse/search | Source-page listening/download; direct MP3 delivery remains unavailable after the reviewed 403 response |
| LibriVox | Full API browse/search and every supplied section of each work | Whole-audiobook queue, individual chapter playback/download, original source; United States selection |
| Library of Congress | Full public digitized film/video API with search and pagination | Reviewed films retain native plans. Broader records open their item-specific Rights & Access page |
| Wikimedia Commons | File-namespace search and pagination across video, audio, images and documents | Per-item recognized CC/public-domain rights control download and compatible native media plans; unknown rights retain source handoff |
| Internet Archive | Advanced search over openly licensed movie, audio and text works; complete metadata/file discovery per work | Exact child-file plans, complete audio works, TXT/PDF reading and permitted downloads. Restricted or unknown-rights items receive no invented playback permission |
| Project Gutenberg | Full Gutendex title/author search and 32-item pages; 78,735 text books observed | Native text reading/download through the publisher-sanctioned mirror; United States selection |
| Radio Browser | Live station directory search, paging and exact UUID resolution | Public HTTPS broadcaster streams; advertising and broadcaster conditions retained. No recording/download or audio reuse license is inferred from directory metadata |

## Shared contract and delivery

The released `freeLibrarySources`, `freeLibraryBrowse` and `freeLibraryPlan` contracts remain authoritative. Requests contain exact source/item identities, current master/source switches and content country, never caller-supplied media URLs or account credentials. Plans now include the `read` action for supported books. Native clients consume returned metadata, credits and permitted actions rather than inventing URL or license mappings.

Reviewed first pages give immediate shelves. Their `remote:` cursors continue into upstream catalogs; a search goes to the real provider rather than filtering only bundled records. Incompetech publishes one bounded metadata document, so its search/pagination occur over that complete document. Archive and radio first pages are acquired on demand. Remote errors remain errors, with no pretend success or silent sample-only replacement. Provider result limits and deep-pagination limits still apply; a narrower query locates work beyond a provider's broad-query window.

LibriVox work identities and section identities remain distinct. Archive work containers similarly expose all supported files through `parentItemId`, with exact file identities derived from the publisher filename. Alternative encodings of the same original and MIME type are deduplicated; a complete work is never silently replaced by its first file. Text/PDF reader size and format limits remain visible to the native client. Commons image records retain kind `image`; they are never routed through a movie player merely to appear in a library.

The bounded anonymous HTTP transport uses fixed provider API origins, public DNS validation, no credentials/cookies/proxy forwarding, no redirects, 2 MiB response bounds, at most16 cache entries/8 MiB and a30-minute cache ceiling subject to publisher headers. Most catalog reads have an8-second transport/10-second operation budget; Gutendex has25/30 seconds. Retry-After and transient publisher blocking are retained. LibriVox has its process-wide3-second spacing. Source/country switches are rechecked before cached reads and plans. Native cancellation invalidates presentation work and cancels the active catalog operation. Radio plans additionally resolve the returned stream host to public addresses before release.

## Complete text readers

The full Gutenberg catalog remains browsable and searchable. Alice's Adventures in Wonderland and Pride and Prejudice also retain separately verified complete-text editions under book-11 and book-1342. Their XMission responses are pinned by exact length, SHA-256 and publisher start/end markers for the bounded freeLibraryReadText service. Discovery presents one tile per publisher work; existing ebook-11 and ebook-1342 identities still resolve their original full-catalog plans.

Native clients can read other eligible TXT/PDF plans through their bounded readers. Clients with only the fixed complete-text service offer the verified editions inline and retain download/source actions for other books. No publisher text is truncated into a sample or assigned invented artwork rights. The two pinned editions retain their original preface, chapter text, illustration placeholders and contributor credits; their text renditions do not include illustration image files.

## Provider evidence and rights

- **Gutenberg/Gutendex:** [API documentation](https://gutendex.com/), [publisher robot policy](https://www.gutenberg.org/policy/robot_access.html), [mirror layout](https://www.gutenberg.org/help/mirroring.html), [terms](https://www.gutenberg.org/policy/terms_of_use.html). Only explicit `copyright=false` text records qualify; null/unknown is excluded. UTF-8/ASCII book formats are mapped to the same identity at `gutenberg.pglaf.org`. Complete text retains its credits/license. App delivery does not scrape the human-facing site or hotlink its cover images. The observed first catalog page and Pride and Prejudice mirror text returned200; the main site returned503. Gutendex recommends operating one's own service for sustained high-volume use.
- **Blender:** [official channel](https://video.blender.org/video-channels/blender_open_movies) and [PeerTube API](https://docs.joinpeertube.org/api-rest-reference/api.html). The full channel returned23 records; `search=Spring` returned two matching records. Exact detail resolution checks channel, UUID, public/published state and official asset origin. Unknown license labels remain publisher terms instead of invented CC versions.
- **Incompetech:** [publisher agent documentation](https://incompetech.com/agent-section/) explicitly publishes the [complete JSON catalog](https://incompetech.com/music/royalty-free/pieces.json), MP3 directory and CC BY4.0 terms. The observed1443-record response was881,512 bytes. ISRC identities, composer credit and original filenames remain intact; malformed filenames and unbounded durations are rejected.
- **LoC:** [API documentation](https://www.loc.gov/apis/json-and-yaml/) and [parameters](https://www.loc.gov/apis/json-and-yaml/requests/parameters/). The observed broader film/video response reported81,719 records. Public availability is not treated as a reproduction license. Existing reviewed National Film Registry public-domain plans remain distinct; The Great Train Robbery retains source-only access after its media host's reviewed403.
- **Commons:** [file information API](https://www.mediawiki.org/wiki/API:Imageinfo), [TimedMediaHandler](https://www.mediawiki.org/wiki/Extension:TimedMediaHandler), and [file search](https://commons.wikimedia.org/wiki/Help:Search). Five files are requested per page because extended rights metadata is expensive. Recognized CC BY/CC BY-SA/CC0 or explicit public-domain statements govern media actions; public-domain statements are conservatively United States scoped. Separate preview credits retain the file's license. Unsupported formats and unclear restrictions retain source access. Movie/audio derivatives come from the publisher; compatible MP4/MOV/MP3 renditions can play natively.
- **Archive:** [metadata read API](https://archive.org/developers/md-read.html). Search metadata and exact item metadata are independently normalized. Recognized per-item license URLs are required for native files; restricted/private files are excluded. Provider-returned archive.org file servers and exact directories avoid a redirect-dependent reader path. The ElephantsDream metadata endpoint returned200 with server, directory, original-file lineage and a CC BY license.
- **Radio Browser:** [service documentation](https://api.radio-browser.info/) and [station schema](https://de1.api.radio-browser.info/). The `all.api.radio-browser.info` DNS pool and station endpoints returned200. Station metadata uses stable UUIDs. Broken entries, private/local hosts, credentials and unsupported transports cannot produce playable plans; stream rights remain broadcaster controlled, and no audio download action is exposed.
- **DVIDS:** [public RSS information](https://www.dvidshub.net/about/faq), [search API](https://api.dvidshub.net/docs/search_api), [copyright information](https://www.dvidshub.net/about/copyright). The public video RSS feed returned200. Its full API requires an issued key, so native keyword search includes a clearly labelled handoff to the original service's full results. The client does not invent an anonymous API key or describe the recent feed as the whole archive.

All upstream observations above are from29 November2026. They establish observed provider responses, not installed phone/TV playback acceptance. Packaging, compiled core identity, native reading/playback and persistence of switches must be qualified on the exact release artifacts.


### Complete documents and images

The additive freeLibraryResource and externalSourceResource operations resolve
a new canonical plan from the exact source, item, country, switches and explicit
read or download action. External selections also retain their saved descriptor
and catalog cursor. Requests never contain a media URL, account credential,
cookie or relay. The fixed reviewed two-book freeLibraryReadText contract
remains available unchanged.

The shared host transport accepts complete UTF-8 plain text up to 4 MiB and PDF,
PNG or JPEG files up to 8 MiB. It checks the planned and actual media type,
complete byte count, format signature, bounded image dimensions and SHA-256.
Responses carry the canonical item, source/item identity, MIME type, byte count
and digest, followed by either text or base64. Clients recheck those values and
the current source/account generation before presenting them. Unsupported
formats retain their original-source or system-reader action.

Native and service transports pin an entirely public DNS answer set, disable
proxies and redirects, use no credentials, admit at most two concurrent resource
reads, respect publisher retry delays and cancel without detached transfers.
Resource bodies are neither cached nor persisted by this adapter. The anonymous
service permits a bounded 12 MiB JSON representation only for these exact
resource operations; ordinary catalog response limits remain unchanged.

### Verified Gutenberg text mirror

Generic Gutenberg Read and Download plans retain their exact ebook identity, canonical Project Gutenberg landing page, metadata rights and explicit United States eligibility. After the shared planner admits a selection, the HTTP adapter checks the publisher-listed XMission mirror for that exact numeric book directory and an actually listed UTF-8 `ID-0.txt` file. It then verifies the exact file with a bounded HEAD request before returning the faster mirror URL. Directory links cannot choose a different ID, host, file type or credentials.

The lookup has a three-second total deadline, a 64 KiB directory bound, public-address DNS pinning and no redirects, cookies or account credentials. Only successful observations are cached, for at most ten minutes and 64 book entries; source/country checks still run on every plan. Missing files, unsupported responses, retry delays and mirror outages retain the original validated publisher plan. Neither catalog browsing nor this lookup downloads book media. Cancellation drops the current lookup.

Project Gutenberg documents the separate main and generated collections and the numeric directory layout at https://www.gutenberg.org/help/mirroring.html. XMission explains its public mirror service at https://wiki.xmission.com/Mirrors. This selection follows live directory and file evidence rather than replacing the host of a generated cache URL.
