# Reviewed provider starter records

These files retain only fields consumed by the free-library normalizers. They contain public provider metadata and exact source-owned identities, not account state.

- ccmixter.json: three rows observed at https://ccmixter.org/api/query?f=json&limit=3&lic=by&tags=remix on 2026-11-29. Original source response SHA-256 d968793e5e32e55c3058d640f1c06d0b2b3e1535b42366b3a782a0770425cbec. Unused file-system paths, non-MP3 files, site HTML, scoring, and avatar fields were removed. Per-record CC BY license and original artist page remain. Direct media currently returns 403 without the source's own page context, so capabilities are openSource only.
- librivox.json: complete official extended response for two Pride and Prejudice editions, from https://librivox.org/api/feed/audiobooks/?title=%5EPride%20and%20Prejudice&format=json&extended=1&coverart=1&limit=2 . Original response SHA-256 05e99fe1aab7d1ef9a72407c74c74ee3292eb0a8dc57ec585db41f76002e329b. Unused descriptions, genres, dates and archive ZIP links were removed. All 37 and 35 sections remain in their provider order, with exact stable IDs, read times, readers, and stream paths. LibriVox's recording and cover-art public-domain assurance applies to the United States.

The synthetic long-book and mutation tests explicitly modify these observed records. They are parser regressions, not fabricated production catalog entries.

## Gutenberg catalog metadata

The gutenberg.json fixture is the 32-book first page observed from https://gutendex.com/books/?copyright=false&mime_type=text%2Fplain on 2026-11-29. It retains only fields consumed by the adapter. Project Gutenberg dedicates catalog metadata to the public domain; Gutendex documents copyright=false as public domain in the United States. Full text is not bundled. Public endpoint searches and paging continue beyond this bootstrap. Read/download resolve the exact book on the publisher-sanctioned mirror and retain the text license and credits.

The blender.json, incompetech.json and loc.json files retain minimal consumed metadata from their official public first pages observed on 2026-11-29. They provide immediate native shelves; remote cursors continue into the full provider. Blender listing rows carry no media URL and require exact live detail resolution before playback. Broader LoC rows offer source handoff only.

## Fixed complete-text editions

The gutenberg-reviewed.json file preserves provenance for the complete Alice's Adventures in Wonderland and Pride and Prejudice text editions, including exact bytes, SHA-256, publisher markers and source credits. Their book-11 and book-1342 identities retain the separately verified XMission text plans used by the bounded complete-text service. The full catalog's ebook-11 and ebook-1342 plans remain valid, while browse/search presents one tile per publisher work. These fixed editions do not limit remote catalog discovery.
