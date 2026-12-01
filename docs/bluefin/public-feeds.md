# Public feeds and added sources

Libraries & sources keeps source choices on the device, before sign-in. Adding a source validates its address; it does not imply that the publisher has accepted a request. Sources can be disabled, removed or restored without removing a private account.

## Supported sources

RSS and Atom expose publisher-supplied audio and video enclosures. JSON Feed attachments follow the same rule. OPDS 1 and OPDS 2 expose books and catalog navigation. Only explicit open-access acquisitions offer Read or Download; borrowing, paid and ambiguous acquisitions open the publisher. Text and PDF can use an available native reader. EPUB offers an explicit Download or original-source handoff; it is not advertised as an embedded reader.

PeerTube instance, channel and playlist URLs browse public videos. An exact video detail request confirms public/published state before a provider-returned media URL can be played. Downloads require the publisher's download control. Website sources open the original publisher.

YouTube channels, handles and playlists use a separate shared catalog interface. Apple clients and the browser show checked pages of up to 20 provider entries through the configured public Bluefin metadata service. Browsing uses automatic paging with four resident pages and retained cursors for scrolling back. Each video keeps its original YouTube link. A playable row requires explicit current embeddability and Made for Kids metadata; choosing it runs a fresh eligibility check before opening the visible official player. The finite playlist playback queue remains limited to 50 checked videos; that playback limit does not truncate channel browsing. YouTube serves media directly. The metadata service requires its operator's configured provider credential; an unavailable service preserves the source link and reports its actual state.

Custom JSON catalogs use schema 1 with an items array. Every item needs an identity, title, original source URL and media kind. A stream is offered only with an explicit permittedActions entry (play, read or download) and a supported MIME type. Creator, attribution, exact license URL and separately credited artwork are retained. Country restrictions remain authoritative.

## Portable interface

externalSourceInspect accepts source: {kind, url, title?} and returns schema, a normalized descriptor and a source record. Supported kinds are rss, opds, peertube, catalog, website and youtube. Its stable identity is derived from type and normalized URL.

externalSourceBrowse and externalSourcePlan accept that descriptor, the exact returned sourceId, current enabled and freeLibrariesEnabled switches, content country, and an optional opaque cursor. Browse also accepts a bounded query; Plan needs an exact itemId and an explicit action. No operation accepts private account fields or a caller-supplied media URL. Results use the same schema-1 page and plan shapes as the reviewed built-in libraries.

External items additionally carry an optional catalogCursor. Forward it as cursor when resolving an exact item. An OPDS navigation item has hasChildren: true; opening it browses its cursor. The media source is re-read or taken from a bounded, short-lived anonymous document cache, then the exact identity and action are revalidated.

The browser calls portable Prepare/Complete exports around anonymous fetch. Native clients use the same rules through the shared Rust interface. Both cap a document at 2 MiB and a visible page at 20 items. User interfaces retain a bounded page window, not every response ever visited. XML parsing rejects DTDs and external entities and bounds text, nesting and entry count.

Native transport rejects credentials, private literal addresses, local hostnames, redirects, and DNS answers containing nonpublic addresses. It pins the complete accepted answer set, uses no proxy or account headers, and enforces request deadlines, a four-request concurrency limit, per-host spacing, bounded Retry-After backoff, and an 8 MiB/16-document cache. Cache entries obey no-store, no-cache, max-age, Age and revalidation directives; an unparsed explicit Expires date is fetched again. Disabling a source cancels active native work and fences stale UI results.

Project Gutenberg's public-domain eligibility is restricted to a selected United States catalog region. Its official machine interfaces can be unavailable; an upstream failure is reported without substituting an unapproved mirror. Public libraries may require their own membership and borrowing flow. A feed or directory does not grant rights beyond those represented by its publisher.

## YouTube source interface

`youtubePublicSourcePrepare {input}` performs local identity parsing. It accepts a public channel ID/URL, a handle, or a playlist ID/URL and returns the canonical source identity. It neither fetches provider metadata nor grants playback.

`youtubePublicBrowse {input, publicOrigin, cursor?}` returns a source-bound page with `schemaVersion`, `source`, `availability`, `items` and `nextCursor`. Each item contains its title, exact video selection and eligibility. The browser uses `webPublicYouTubeSourcePrepare` and `webPublicYouTubeSourceComplete` around anonymous `GET /Bluefin/Public/YouTube/Catalog/{kind}/{id}` requests. Only the optional opaque cursor is accepted as a query parameter. Account headers and provider credentials are not accepted from a client.

Cursors are random, bound to the canonical source and expire after five minutes. A `cursorExpired` page requires an explicit refresh; it must not become a fabricated empty terminal page. The service resolves a channel's official uploads playlist, reads one bounded page, then checks every returned video's current status. Native and browser clients use the same Rust page validation before displaying rows. Returning to an evicted page preserves its occurrence positions, including repeated videos in a playlist.

The source and library switches, account context, navigation and cancellation fence late replies. Runtime acceptance still needs the deployed metadata route, configured provider capability and a real official-player check on each supported platform. Apple TV can browse catalog metadata and offers the official source link because its native target has no WebKit player.

## Source specifications

- [RSS Advisory Board](https://www.rssboard.org/rss-specification)
- [OPDS specifications](https://opds-spec.org/)
- [PeerTube API](https://docs.joinpeertube.org/api-rest-reference/api.html)
- [Project Gutenberg terms](https://www.gutenberg.org/policy/terms_of_use.html)
