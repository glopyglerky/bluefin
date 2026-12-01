# Security dependency decisions

## Fixed release dependencies

The release locks select url 2.5.9 and rsa 0.10.0. The URL update also requires
form_urlencoded 1.2.3. These updates address
[RUSTSEC-2026-0592](https://rustsec.org/advisories/RUSTSEC-2026-0592.html) and
[RUSTSEC-2023-0071](https://rustsec.org/advisories/RUSTSEC-2023-0071.html).

URL 2.5.9 removes recursive origin resolution for nested blob URLs. Blob URLs
whose inner scheme is neither HTTP, HTTPS, nor file now have an opaque origin.
This is the security correction described by the upstream advisory.

The RustCrypto provider pins RSA 0.10.0. SHA-2 is unconditional in that release,
so the former optional sha2 feature is removed. Explicit std and encoding
features preserve the previous choices without enabling the new getrandom
default. The provider continues to supply its RNG explicitly. The fixed RSA
release adds crypto-common and HMAC dependencies and requests zeroization in
its digest dependencies. Its compatibility aliases preserve the existing key
type names and signing/verifying calls.

The provider's TLS algorithm selection, ML-KEM and ML-DSA code, and the strict
inner connection policy are unchanged. The release still requires the existing
provider and native/browser connection qualification against the updated locks.

## Chrono maintenance exception

[RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543.html)
reports Chrono as unmaintained and lists no patched version. Chrono 0.4.45
remains in the release lock. The advisory recommends maintained alternatives
such as time and jiff.

The exception in deny.toml names only this advisory. It accepts the maintenance
risk while preserving the existing SQLx integration, database timestamp
serialization, shared DateTime fields, and HTTP timestamp contracts. Removing
the SQLx chrono feature alone would leave those types and conversions in use.
Replacing them requires compatibility work across the database, model, traits,
core, and API crates. The exception does not represent a patched Chrono release.
Other vulnerability, unsoundness, maintenance, license, and source rules remain
in force.

### Removal path

1. Choose a maintained date/time representation and isolate conversion at the
   database and HTTP boundaries. Compare time and jiff against the existing UTC
   and local-time behavior before selecting an adapter.
2. Preserve stored timestamp text, precision, nullable values, JSON forms,
   ordering, expiry comparisons, and local-time scheduling. Use the existing
   database conversion and copied-database tests plus the affected Jellyfin
   parity cases as the compatibility record.
3. Migrate shared timestamp types and SQLx conversions together, then remove
   direct Chrono dependencies and the SQLx chrono feature. Check all required
   resolved graphs, including optional features, for remaining transitive use.
4. Remove this advisory exception once Chrono is absent from those graphs, or
   reassess it if upstream maintenance and advisory status change.

Review this exception at each dependency refresh. If a new vulnerability is
reported for Chrono, assess that advisory separately; this entry covers only
the existing unmaintained notice.

## Universal font-parser maintenance exception

Reviewed 2026-11-30. [RUSTSEC-2026-0192](https://rustsec.org/advisories/RUSTSEC-2026-0192)
classifies `ttf-parser` as unmaintained and lists no patched version. Universal's
locked dependency path is `eframe 0.33.3 -> epaint 0.33.3 -> ab_glyph 0.2.32 ->
owned_ttf_parser 0.25.1 -> ttf-parser 0.25.1`. The advisory recommends `skrifa`.

The exception names only this maintenance advisory. It does not repair the
parser or accept future vulnerability or unsoundness advisories. The inspected
Universal source has no custom font loader or calls to `FontData`,
`FontDefinitions`, or `Context::set_fonts`. In the locked epaint source,
`FontDefinitions::default` loads the four static byte arrays embedded by
`epaint_default_fonts 0.33.3`. Those font bytes are unchanged. User-controlled
media titles and book text do not install font files through this path. This is
a source reachability assessment, not a claim that the parser has no defects.
The original font copyrights, licenses and byte provenance are retained in
[the font notice record](../legal/bluefin-universal-fonts.md).

The [upstream 0.34.0 release notes](https://github.com/emilk/egui/releases)
describe replacing `ab_glyph` with `skrifa` and `vello_cpu`. That release also
changes the application update and panel APIs; it is not a compatible 0.33
lockfile update. Upstream's current
[dependency policy](https://github.com/emilk/egui/blob/main/deny.toml) still names
this advisory for its separate Wayland window-decoration dependency. A GUI
upgrade must therefore verify the complete selected graph, rather than assume
the parser disappeared.

### Removal path

1. Migrate the pinned eframe/egui stack to a maintained font backend, preserving
   the native and browser UI contracts. Verify keyboard and remote focus, text
   layout, non-Latin labels, display scaling, and the supported GPU backends.
2. Check the all-feature Universal graph and relevant platform graphs for every
   remaining `ttf-parser` route, including window decorations. Remove this
   exception once the affected parser is absent or RustSec withdraws the notice.
3. Reassess this decision at each dependency refresh and before adding any
   custom font, system-font, downloaded-font or embedded-book-font loader. A new
   parser vulnerability receives its own review; this exception covers only
   RUSTSEC-2026-0192.

GitHub and GitLab run the Universal manifest through the same root cargo-deny
policy as the server and guest. All other advisory, yanked-version, license,
ban and source checks remain enabled.
