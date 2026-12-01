# Reading reviewed books on TV

Project Gutenberg remains an optional source. With Free libraries enabled, Gutenberg enabled, and the content country explicitly set to US, the reviewed Alice’s Adventures in Wonderland and Pride and Prejudice records offer **Read in Bluefin**. The whole original UTF-8 text is retained, including publisher markers, front matter and every supplied chapter.

The common TV web client, native Vega client and native Roku client display bounded sections with previous/next controls. Each section scrolls, so a screen size cannot silently truncate the book. The view retains only the selected book; leaving it, changing source settings or switching account context retires its pending read and clears its visible text. Roku uses the native ScrollableText node, Up/Down for scrolling, Left/Right for sections, Back to close and Options for source settings. Vega and common TV also expose explicit scroll controls.

## Shared authority and anonymous transport

Every read uses the existing anonymous POST /Bluefin/Public/v1/read service with exactly:

    {"operation":"freeLibraryReadText","sourceId":"gutenberg","itemId":"book-11","country":"US","enabled":true,"freeLibrariesEnabled":true}

The other reviewed identity is book-1342. Clients never send an account, token, server URL, arbitrary text URL or transport headers supplied by a catalog item. The shared Rust operation rechecks the current choices, resolves its fixed reviewed record and verifies the exact complete text bytes, SHA256 and start/end book markers. The native envelope contains schema, sourceId, itemId, mimeType, byteCount, contentSha256, canonical item and text.

Common TV runs the same prepare/complete check again through bluefin-tv-playback WASM. Roku also verifies the received UTF-8 byte count and SHA256 using its native digest API. Vega validates the bounded envelope and exact selected identity, relying on the verified shared Rust service for the edition hash and canonical metadata. Text is rendered as text, never HTML.

The response is bounded to 2 MiB and the text to 1 MiB. Book reads have an 18 second deadline. Source/master/country/account changes invalidate pending results; unsupported, incomplete, changed or unavailable books remain errors with a source-page alternative.

## Deployment

Checked-in public-service.json files contain no deployment address. Private packaging may inject only an approved HTTPS service origin, with no credentials, query or fragment. Hosted common-TV pages may use their own HTTPS origin; packaged TV clients require the explicit service configuration. No connection to a private library is required.

Roku and Vega reviewed-catalog.json must be freshly exported from the final shared Rust catalog during qualification/packaging. An old directory-only Gutenberg seed does not include the new reviewed books. Do not hand-copy provider policy into the adapters.

Other publisher books retain their permitted download/source or external-reader actions. This reader does not claim EPUB rendering or a complete Gutenberg catalog.

## Validation

The common TV suite exercises anonymous transport, shared-policy completion, cancellation and source-off clearing, full section preservation and response limits. Vega tests exercise the native transport contract, settings/account cancellation, envelope bounds and Unicode section boundaries. The Rust TV bridge tests fixed identity/current rights and rejection of partial text. Real Roku/Vega acceptance must additionally open both actual books, scroll multiple sections including the final book marker, change sources/country, and verify Back/remote focus and palette. Compiler success alone does not prove those device workflows.

Primary platform APIs:

- https://developer.roku.com/dev/docs/scrollabletext
- https://developer.roku.com/dev/docs/ifevpdigest
- https://developer.roku.com/dev/docs/ifbytearray
- https://developer.roku.com/dev/docs/ifstringops

## Reviewed HLS playback on TV

The Vega library player chooses its direct-file or adaptive path from the freshly admitted plan. Big Buck Bunny uses the existing clear HLS adapter. Every manifest and segment stays inside the admitted HTTPS origin and directory, with anonymous requests, redirect rejection, current source/account checks and cancellation. Encrypted playlists, traversal, alternate origins and query-bearing adaptive URLs remain unsupported. An audiobook parent must expand to chapter records before playback.

Common TV native players also accept the exact reviewed Big Buck Bunny HLS identity, while other manifest-based publisher sources retain their external-player fallback. They retain direct file support for films, episodes, music videos and audio. Qualification must exercise actual HLS startup, advancing playback, source-off cancellation and chapter transitions on each available device.
