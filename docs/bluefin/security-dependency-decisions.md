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
