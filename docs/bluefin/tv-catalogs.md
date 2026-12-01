# TV catalog, resource and channel adapters

The common TV web client, Roku SceneGraph client and Vega native client consume
the same public Rust source and playback contracts. Catalog entries retain
creator, source, license, attribution, country restrictions and permitted
actions. A directory listing does not grant media redistribution rights.

## Sources and browsing

The adapters accept the complete built-in catalog records, including images,
individual audiobook chapters, generic archive containers and public TV
channels. Container records expose Browse; only an actual audiobook container
offers a complete audiobook queue. Every chapter is resolved again before its
own playback occurrence. Source and master switches retain stored false values.
Changing account, source settings, content country or the current view retires
pending public work.

Provider page sizes remain controlled by the shared core: Gutenberg has up to
32 records, Commons 5, other regular built-ins 20, children 50, and the public
channel directory 40. Native views retain at most four contiguous pages and
2,048 opaque page markers, with a 100,000-row position ceiling. Returning to an
evicted page preserves its recorded position and the known terminal range.
Changed row counts require a refresh. A chain of empty regular catalog pages
is capped at five reads per action. An earlier failed page retries its exact
cursor.

Manual RSS, OPDS, PeerTube, publisher catalog, website, YouTube and M3U
descriptors remain device-local. Fresh exact selection IDs and opaque catalog
cursors cross the shared boundary; the UI never supplies a playback URL to a
Plan operation. A public M3U response has the shared 8 MiB upstream limit, while
other external source bodies retain 2 MiB. The WASM bridge allows the bounded
JSON-escaped M3U body only for that operation. This does not enlarge ordinary
account, queue or playback commands.

## Complete documents and images

Readable book items call freeLibraryResource or externalSourceResource through
the configured anonymous public service. The shared implementation resolves
the current canonical Plan, validates allowed country and action, and reads
the admitted asset. No arbitrary file URL enters this operation.

The response contains one complete payload: UTF-8 text up to 4 MiB, or PDF,
PNG or JPEG bytes up to 8 MiB, in a response up to 12 MiB. Its current item
identity, byte count, media type and SHA-256 are checked before rendering.
The common TV client completes this validation through WASM; Vega and Roku
also verify complete byte integrity in their native adapters.

All three clients render complete plain text in bounded sections with remote
scroll and section controls. Images use only the verified complete response:
an inline data URI on common TV/Vega and an app-owned temporary file on Roku.
Roku removes that temporary file when the reader closes or its source changes.
These TV adapters do not claim a native PDF renderer. A verified PDF shows an
explicit publisher-reader handoff, and EPUB remains a download/source handoff.
The older two-edition fixed text operation remains supported for compatibility;
the catalog reader uses the complete resource operation for dynamic editions.

## Public channel directory

Live TV keeps the connected library guide prominent, retains the reviewed EBS
channels, and offers the optional IPTV.org directory. Free TV and the directory
each have their own device-local switch. Broadcaster country has a separate
persisted selector, initially All countries (unselected). It filters directory
records independently of content-rights country. Neither selector proves
territorial viewing rights.

Browse sends only the fixed provider identity, current switches, country,
query and opaque page cursor. Watch sends the exact opaque channel ID and
captured country to publicLiveDirectoryPlan. The shared core applies its
current directory, blocklist, URL and country rules. The adapters reject a
changed ID, differently filtered country, unexpected rights URL or
credential-bearing media address.

A previous account player must retire before the new anonymous channel plan
is used. Public playback never reuses a private lease, account headers,
watch-history reporting or a private audiobook queue. Turning the source off,
changing broadcaster country, changing account or selecting Stop retires the
current occurrence. Channel grids reserve space for evicted pages, retain the
same channel focus and rehydrate earlier rows when scrolling back. Native playback support still depends on the device's actual
codecs and HLS behavior. Vega accepts clear HLS children only on the admitted
HTTPS origin; encrypted or cross-origin child resources fail explicitly.

## Package and verification

The checked-in public-service configuration has no deployment origin. Private
package staging provides one HTTPS origin without credentials, path, query or
fragment. Missing configuration leaves reviewed offline catalog entries useful
and reports unavailable online features.

Vega uses the unchanged approved 512px app icon at assets/image/bluefin.png,
referenced by package.icon = "@image/bluefin.png". Its SHA-256 is
1940a25f972ca71bf7a16165811f91786cad17e66ab2f86addf5097032f4a677.
The original source is apps/bluefin-smarttv/web/icon.png.

Source regressions cover page geometry, complete text integrity above the old
one MiB limit, PNG/PDF/JPEG validation, anonymous exact resource requests,
source/account/country cancellation, directory identity and country fences,
and HLS origin separation. Authored cases do not establish runtime acceptance.
Final qualification must run the current Rust/WASM and JavaScript tests, Roku
compiler/package, Vega SDK/typecheck/package validation and actual supported
device workflows. The final catalog gate regenerates reviewed_seed_catalog
and compares its exact bytes with both tracked native TV catalog assets.

Primary platform references:

- [Vega 2.0 package manifest and icon assets](https://www.developer.amazon.com/docs/vega/2.0/manifest-package)
- [Vega Image data URI sources](https://www.developer.amazon.com/docs/react-native-vega/0.83/image)
- [Roku byte arrays and app-owned files](https://developer.roku.com/dev/docs/ifbytearray)
- [Roku string operations](https://developer.roku.com/dev/docs/ifstringops)
