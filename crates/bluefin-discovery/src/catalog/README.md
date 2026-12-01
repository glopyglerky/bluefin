# Public catalog metadata composition

The existing discovery-owned `CatalogService` serves anonymous public metadata at
`GET /Bluefin/Catalog/Search?kind=movie&query=The%20Matrix&page=1` and
`GET /Bluefin/Catalog/Details/movie/603`. Its regional access endpoints continue
to use the single `bluefin-catalog::OfferResponse` contract. A library account,
paired server library and playback entitlement are not prerequisites for public
metadata.

## Sources and identities

Movies, series and people use explicit catalog TMDB credentials when configured.
Otherwise the server's existing TMDB client supplies its configured credentials
and shares its quota with library enrichment. An optional user-configured read-only
source can supply fallback metadata. Credentials remain in the server process;
this integration adds no service preset or credential to native clients.

Movie, TV and person identities remain distinct. Explicit projection keeps
private fields, requests, watchlists, users and service addresses out of the
public wire record. After filtering a mixed source page by requested type,
pagination follows the original page and its total remains unknown.
Filtered row counts are never claimed as catalog-wide totals.

Server music metadata uses the existing MusicBrainz client's configured origin,
contact identity, pacing and retry state. The catalog keeps its bounded metadata
cache. Standalone clients and access relations retain the shared public
`MusicBrainzClient`, including its retry state, bounded cache and freshness.
Artists, release groups, releases, recordings and works retain typed MusicBrainz
UUIDs. Related albums, actual editions, performers and track recordings are
clickable `credits` with their own identities. Source-supplied truncation and
the bounded response cap remain explicit. Artwork is emitted only from actual
TMDB paths or a release's positive Cover Art Archive front-cover flag.

## Source state

Metadata responses carry source observations, acquisition time and attribution.
Missing credentials, denial, rate limits, unavailable services, malformed data
and true identity mismatches are distinct from a successful empty search.
A person record can remain usable when its separate credits request fails, with
both partial metadata coverage and the credits failure retained. Stale music
metadata keeps its older observation time and failure status; it is not
relabeled fresh.

Source documents and schemas:
- [TMDB API](https://developer.themoviedb.org/reference/intro/getting-started)
- [MusicBrainz API](https://musicbrainz.org/doc/MusicBrainz_API)

The metadata wire design follows the existing specialist catalog work, composed
into the shared discovery service rather than introducing a second public
runtime or a parallel offers model.

## Qualification

The source change includes pure projection tests and an HTTP integration test
covering anonymous search/details, configured fallback, source pagination,
artwork, credits, private-field removal and explicit failure semantics.
Run only through the repository's current admitted Forge build owner:

```sh
cargo test -p bluefin-discovery catalog
cargo test -p ferrofin-api --test bluefin_catalog
cargo test -p bluefin-catalog --features http
cargo check -p bluefin-catalog --no-default-features
```

These commands are qualification requirements, not evidence of a completed run.
