import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class UnifiedSearchTests: XCTestCase {
    func testGlobalPreviewSearchIncludesMusicOutsideMovieLibrary() async throws {
        let store = LibraryStore(); store.explore()
        let model = UnifiedSearchModel()
        await model.load(query: "Original audio", store: store)
        XCTAssertEqual(model.items.map(\.Id), [MediaItem.previewAudio.Id])
        XCTAssertFalse(model.loading)
        await model.load(query: "Bluefin", store: store)
        XCTAssertTrue(model.items.contains { $0.Id == MediaItem.previewAlbum.Id })
        XCTAssertTrue(model.artists.contains { $0.Id == MediaItem.previewArtist.Id })
        await model.load(query: "Ocean", store: store)
        XCTAssertEqual(model.items.map(\.Id), MediaItem.preview.map(\.Id))
        XCTAssertTrue(model.artists.isEmpty)
    }
    func testSearchScopesKeepMusicAndLiveSeparateFromMovies() async throws {
        let store = LibraryStore(); store.explore()
        let model = UnifiedSearchModel()
        await model.load(query: "Bluefin", store: store, filters: .init(scope: .movies))
        XCTAssertTrue(model.items.isEmpty)
        XCTAssertTrue(model.artists.isEmpty)
        await model.load(query: "Ocean", store: store, filters: .init(scope: .tvShows))
        XCTAssertTrue(model.items.isEmpty)
        await model.load(query: "Original audio", store: store, filters: .init(scope: .music))
        XCTAssertEqual(model.items.map(\.Id), [MediaItem.previewAudio.Id])
        XCTAssertTrue(model.channels.isEmpty)
    }

    func testMetadataRefinementsRemainOnEveryServerPage() {
        let filters = UnifiedSearchFilters(scope: .tvShows, studioID: "studio-id",
            tag: "Service: Acme+", collectionID: "collection-id")
        let request = UnifiedSearchRequest(query: "ocean", filters: filters)
        XCTAssertEqual(request.lanes, [.library])
        let page = request.call(for: .library, start: 60)
        XCTAssertEqual(page.operation, "items")
        XCTAssertEqual(page.fields["searchScope"] as? String, "tvShows")
        XCTAssertEqual(page.fields["searchTerm"] as? String, "ocean")
        XCTAssertEqual(page.fields["startIndex"] as? Int, 60)
        XCTAssertEqual(page.fields["studioIds"] as? [String], ["studio-id"])
        XCTAssertEqual(page.fields["tags"] as? [String], ["Service: Acme+"])
        XCTAssertEqual(page.fields["parentId"] as? String, "collection-id")
        XCTAssertEqual(UnifiedSearchRequest(query: "live", filters: .init(scope: .liveTv)).lanes, [.programmes, .channels])
        XCTAssertEqual(UnifiedSearchRequest(query: "live", filters: .init(scope: .liveTv, tag: "Sport")).lanes, [.library])
    }

    func testPaginationCountsServerRowsAndStopsAtAnEmptyPage() {
        var results = UnifiedSearchPage()
        let first = MediaItem(Id: "first"), second = MediaItem(Id: "second")
        results.append(.init(Items: [first, second], TotalRecordCount: 6))
        results.append(.init(Items: [second, MediaItem(Id: "third")], TotalRecordCount: 6))
        XCTAssertEqual(results.items.map(\.Id), ["first", "second", "third"])
        XCTAssertEqual(results.nextIndex, 4)
        XCTAssertTrue(results.hasMore)
        results.append(.init(Items: [], TotalRecordCount: 6))
        XCTAssertFalse(results.hasMore)
    }

    func testSearchIdentityIncludesAccountGenerationAndEveryRefinement() {
        let account = UUID()
        let initial = UnifiedSearchIdentity(query: "ocean", filters: .init(), account: account)
        XCTAssertNotEqual(initial, .init(query: "ocean", filters: .init(tag: "Documentary"), account: account))
        XCTAssertNotEqual(initial, .init(query: "ocean", filters: .init(), account: UUID()))
    }

    func testPublicOffersPreserveUnknownRegionsFutureServicesAndExactQueryLinks() throws {
        let data = Data(#"""
        {"schemaVersion":1,"identity":{"kind":"recording","ids":[{"source":"musicbrainz","id":"a74b1b7f-71a5-4011-9441-d0b5e4122711"}]},"country":null,
         "offers":[{"id":"offer","identity":{"kind":"recording","ids":[{"source":"musicbrainz","id":"a74b1b7f-71a5-4011-9441-d0b5e4122711"}]},"country":null,
          "service":{"source":"domain","id":"future.example.org","name":"Future Music"},"accessType":"other","rawAccessType":"streaming","addon":null,
          "destinations":[{"kind":"title","url":"https://future.example.org/album/100?i=200"}],"price":null,"quality":null,
          "evidence":{"source":"musicbrainz","observedAt":42,"availableSince":null,"expiresAt":null,"expiresSoon":false,"regionVerified":false}}],
         "sources":[{"source":"musicbrainz","status":"partial","observedAt":42,"scope":"linkedAccess","coverage":"partial","catalogUrl":"https://musicbrainz.org/","attributions":[{"name":"MusicBrainz","url":"https://musicbrainz.org/"}]}]}
        """#.utf8)
        let value = try JSONDecoder().decode(PublicCatalogOffers.self, from: data)
        XCTAssertNil(value.country)
        XCTAssertNil(value.offers[0].country)
        XCTAssertFalse(value.offers[0].evidence.regionVerified)
        XCTAssertEqual(value.offers[0].service.name, "Future Music")
        XCTAssertEqual(value.offers[0].destinations[0].url.query, "i=200")
        XCTAssertEqual(value.offers[0].accessLabel, "streaming")
        XCTAssertEqual(value.sources[0].status, "partial")
    }

    func testPublicMusicFailuresRetainSourceStateWithoutInventingDetails() throws {
        let data = Data(#"""
        {"item":null,"description":null,"facts":[],"related":[],"sources":[
          {"source":"musicbrainz","status":"unavailable","observedAt":42,"scope":"linkedAccess","coverage":"partial","catalogUrl":null,"attributions":[]}]}
        """#.utf8)
        let value = try JSONDecoder().decode(PublicMusicDetail.self, from: data)
        XCTAssertNil(value.item)
        XCTAssertTrue(value.sources[0].interrupted)
        XCTAssertEqual(value.sources[0].observedAt, 42)
    }

    func testPublicOfferLinksRespectExactAvailabilityBoundaries() {
        let offer = catalogOffer(availableSince: 100, expiresAt: 200)
        XCTAssertNotNil(offer.unavailableReason(at: Date(timeIntervalSince1970: 99)))
        XCTAssertNil(offer.unavailableReason(at: Date(timeIntervalSince1970: 100)))
        XCTAssertNil(offer.unavailableReason(at: Date(timeIntervalSince1970: 199)))
        XCTAssertNotNil(offer.unavailableReason(at: Date(timeIntervalSince1970: 200)))
        XCTAssertNotNil(offer.unavailableReason(at: Date(timeIntervalSince1970: 201)))
        XCTAssertNil(offer.preferredDestination(at: Date(timeIntervalSince1970: 99)))
        XCTAssertNotNil(offer.preferredDestination(at: Date(timeIntervalSince1970: 100)))
        XCTAssertNil(offer.preferredDestination(at: Date(timeIntervalSince1970: 200)))
        XCTAssertNil(catalogOffer().unavailableReason(at: Date(timeIntervalSince1970: 200)))
    }

    func testPublicOfferUnknownPriceDoesNotBecomeZeroOrCurrencyOnly() {
        XCTAssertNil(catalogOffer(price: .init(amount: nil, currency: "USD", formatted: nil)).priceLabel)
        XCTAssertNil(catalogOffer(price: .init(amount: "", currency: "USD", formatted: nil)).priceLabel)
        XCTAssertNil(catalogOffer(price: .init(amount: "unknown", currency: "USD", formatted: nil)).priceLabel)
        XCTAssertEqual(catalogOffer(price: .init(amount: "0", currency: "USD", formatted: nil)).priceLabel, "0 USD")
        XCTAssertEqual(catalogOffer(price: .init(amount: "4.99", currency: "USD", formatted: nil)).priceLabel, "4.99 USD")
    }

    func testCanonicalOfferReferenceRejectsAmbiguousCrossReferences() {
        let verified = PublicCatalogIdentity(kind: "movie", ids: [
            .init(source: "tmdb", id: "278"), .init(source: "imdb", id: "tt0111161"),
            .init(source: "wikidata", id: "Q1")])
        let reference = CatalogOfferReference(identity: verified)
        XCTAssertEqual(reference?.source, "tmdb")
        XCTAssertEqual(reference?.id, "278")
        XCTAssertEqual(reference?.identity, .init(kind: "movie", ids: [.init(source: "tmdb", id: "278")]))
        XCTAssertNil(CatalogOfferReference(identity: .init(kind: "movie", ids: [
            .init(source: "tmdb", id: "278"), .init(source: "TMDB", id: "603"),
            .init(source: "imdb", id: "tt0111161")])))
        XCTAssertNil(CatalogOfferReference(identity: .init(kind: "movie", ids: [
            .init(source: "imdb", id: "tt0111161"), .init(source: "imdb", id: "tt0133093")])))
        XCTAssertNil(CatalogOfferReference(identity: .init(kind: "movie", ids: [
            .init(source: "tmdb", id: "tv/1396")])))
        XCTAssertEqual(CatalogOfferReference(identity: .init(kind: "series", ids: [
            .init(source: "tmdb", id: "tv/1396"), .init(source: "TMDB", id: "1396")]))?.id, "1396")
        XCTAssertEqual(CatalogOfferReference(identity: .init(kind: "movie", ids: [
            .init(source: "imdb", id: "tt0111161")]))?.source, "imdb")
    }

    func testRegionSelectionStartsUnknownAndUsesOnlySuppliedCountryCodes() {
        XCTAssertEqual(PublicCatalogRegion.initial, "")
        XCTAssertEqual(PublicCatalogCountryScan.regions(["", "us", "US", "GB", "ZZZ", " U", "ß"]),
                       ["US", "GB"])
    }

    func testAllRegionsChecksEachSourceCountryWithAtMostThreeRequests() async throws {
        let probe = CatalogScanProbe()
        var received: [String] = []
        var progress: [Int] = []
        let finished = try await PublicCatalogCountryScan.run(
            regions: ["US", "GB", "US", "ca", "AU", "DE", "FR", "", "invalid"],
            fetch: { country in try await probe.fetch(country, delay: 20_000_000) },
            interrupted: { _ in false },
            receive: { country, result, completed, total in
                XCTAssertEqual(country, result)
                XCTAssertEqual(total, 6)
                received.append(country)
                progress.append(completed)
            })
        let snapshot = await probe.snapshot()
        XCTAssertTrue(finished)
        XCTAssertEqual(Set(received), Set(["US", "GB", "CA", "AU", "DE", "FR"]))
        XCTAssertEqual(progress, [1, 2, 3, 4, 5, 6])
        XCTAssertEqual(snapshot.started.count, 6)
        XCTAssertLessThanOrEqual(snapshot.maximum, 3)
        XCTAssertEqual(snapshot.active, 0)
    }

    func testSourcePauseRetainsItsObservationAndStopsTheCountryQueue() async throws {
        let probe = CatalogScanProbe()
        var observed: [String] = []
        let finished = try await PublicCatalogCountryScan.run(
            regions: ["US", "GB", "CA", "AU", "DE", "FR"],
            fetch: { country in
                try await probe.fetch(country, delay: country == "US" ? 0 : 1_000_000_000)
            },
            interrupted: { $0 == "US" },
            receive: { country, _, _, _ in observed.append(country) })
        let snapshot = await probe.snapshot()
        XCTAssertFalse(finished)
        XCTAssertEqual(observed, ["US"])
        XCTAssertTrue(Set(snapshot.started).isSubset(of: Set(["US", "GB", "CA"])))
        XCTAssertLessThanOrEqual(snapshot.maximum, 3)
        XCTAssertEqual(snapshot.active, 0)
    }

    func testCancellingRegionAcquisitionDoesNotStartQueuedCountries() async throws {
        let probe = CatalogScanProbe()
        let task = Task { @MainActor in
            try await PublicCatalogCountryScan.run(
                regions: ["US", "GB", "CA", "AU", "DE", "FR"],
                fetch: { country in try await probe.fetch(country, delay: 1_000_000_000) },
                interrupted: { _ in false },
                receive: { _, _, _, _ in XCTFail("Cancelled lookup must not publish a country result.") })
        }
        try await Task.sleep(nanoseconds: 20_000_000)
        task.cancel()
        do {
            _ = try await task.value
            XCTFail("Cancelled lookup unexpectedly completed.")
        } catch is CancellationError {}
        let snapshot = await probe.snapshot()
        XCTAssertTrue(Set(snapshot.started).isSubset(of: Set(["US", "GB", "CA"])))
        XCTAssertLessThanOrEqual(snapshot.maximum, 3)
        XCTAssertEqual(snapshot.active, 0)
    }

    private func catalogOffer(price: PublicCatalogOffer.Price? = nil, availableSince: UInt64? = nil,
                              expiresAt: UInt64? = nil) -> PublicCatalogOffer {
        PublicCatalogOffer(id: "apple-title", identity: .init(kind: "movie", ids: [.init(source: "tmdb", id: "movie/550")]),
            country: "US", service: .init(source: "tmdb-watch-page", id: "2", name: "Apple TV Store"),
            accessType: "buy", rawAccessType: nil, addon: nil,
            destinations: [.init(kind: "title", url: URL(string: "https://tv.apple.com/us/movie/fixture/umc.cmc.fixture")!)],
            price: price, quality: nil,
            evidence: .init(source: "tmdb-watch-page", observedAt: 90, availableSince: availableSince,
                            expiresAt: expiresAt, expiresSoon: false, regionVerified: true))
    }

}

private actor CatalogScanProbe {
    private var started: [String] = []
    private var active = 0
    private var maximum = 0

    func fetch(_ country: String, delay: UInt64) async throws -> String {
        try Task.checkCancellation()
        started.append(country)
        active += 1
        maximum = max(maximum, active)
        defer { active -= 1 }
        if delay > 0 { try await Task.sleep(nanoseconds: delay) }
        try Task.checkCancellation()
        return country
    }

    func snapshot() -> (started: [String], maximum: Int, active: Int) {
        (started, maximum, active)
    }
}
