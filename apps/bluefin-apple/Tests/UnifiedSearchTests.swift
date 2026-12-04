import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class UnifiedSearchTests: XCTestCase {
    func testCombinedSearchRanksExactTitlesAndKeepsAlternateSources() throws {
        let library = CatalogHit.library(.init(Id: "ours", Name: "Stella", Type: "Series", ProductionYear: 2005,
                                               ProviderIds: ["Tmdb": "101"]))
        let discovered = CatalogHit.discovery(.init(id: "catalog", title: "Stella", overview: "", year: "2005",
            kind: "series", availability: "available", tmdbId: 101, actions: [.init(id: "request", label: "Request")]))
        let other = CatalogHit.library(.init(Id: "partial", Name: "Stella and Sam", Type: "Series", ProductionYear: 2011))
        let movie = CatalogHit.library(.init(Id: "film", Name: "Stella", Type: "Movie", ProductionYear: 2005))
        let later = CatalogHit.library(.init(Id: "different-year", Name: "Stella", Type: "Series", ProductionYear: 2012))
        let hits = [other, discovered, movie, later, library, library]
        let rows = CatalogWork.grouped(hits, query: "stella", sort: .relevance)
        XCTAssertEqual(rows.count, 4)
        XCTAssertEqual(rows.last?.first.title, "Stella and Sam")
        let series = try XCTUnwrap(rows.first { $0.first.id == library.id })
        XCTAssertEqual(series.hits.map(\.id), [library.id, discovered.id])
        XCTAssertEqual(rows.map(\.id), CatalogWork.grouped(Array(hits.reversed()), query: "stella", sort: .relevance).map(\.id))
        XCTAssertEqual(CatalogWork.grouped(hits, query: "", sort: .newestReleased).first?.id, later.id)
    }

    func testCombinedSearchKeepsConflictingIDsApartAndJoinsTranslatedNames() {
        func series(_ id: String, _ name: String, _ providers: [String: String]) -> CatalogHit {
            .library(.init(Id: id, Name: name, Type: "Series", ProductionYear: 2002, ProviderIds: providers))
        }
        let a = series("a", "Look Around You", ["Imdb": "tt1234567"])
        let b = series("b", "Translated title", ["Tmdb": "901"])
        let bridge = series("c", "Another title", ["Imdb": "tt1234567", "Tmdb": "901"])
        let duplicate = series("d", "Look Around You", ["Imdb": "tt7654321"])
        let uncertain = series("e", "Look Around You", [:])
        let rows = CatalogWork.grouped([uncertain, duplicate, bridge, b, a], query: "look around you", sort: .relevance)
        XCTAssertEqual(rows.count, 3)
        XCTAssertTrue(rows.contains { Set($0.hits.map(\.id)) == Set([a.id, b.id, bridge.id]) })
    }

    func testEquallyExactTitlesUseIndependentSourcesAndRecoverMissingYear() throws {
        let library = CatalogHit.library(.init(Id: "ours", Name: "Look Around You", Type: "Series",
                                               ProviderIds: ["Tmdb": "2494"]))
        let alternate = CatalogHit.discovery(.init(id: "different", title: "Look around you", overview: "", year: "2003",
            kind: "series", availability: "unknown", tmdbId: 77, actions: []))
        let original = CatalogHit.discovery(.init(id: "bbc", title: "Look Around You", overview: "", year: "2002",
            kind: "series", availability: "unknown", tmdbId: 2494, actions: []))
        let publicShow = try JSONDecoder().decode(PublicTitleSearch.Title.self, from: Data(
            #"{"title":"Look Around You","year":"2002","sourceUrl":"https://www.tvmaze.com/shows/2494"}"#.utf8))
        let hits: [CatalogHit] = [alternate, original, .publicTitle(.television, publicShow)]
        XCTAssertEqual(CatalogWork.grouped(hits, query: "look around you", sort: .relevance,
                          sourceRanks: [alternate.id: 0, original.id: 4]).first?.year, 2002)
        let all = CatalogWork.grouped(hits + [library], query: "look around you", sort: .relevance)
        XCTAssertEqual(all.first?.first.id, library.id)
        XCTAssertEqual(all.first?.year, 2002)
        XCTAssertTrue(all.first?.subtitle.contains("2002") == true)
    }

    func testCatalogQueriesRecognizeReleaseYearsAndPreserveNumericTitles() {
        for input in ["Stella 2005", "Stella (2005)"] {
            let term = CatalogSearchTerm(input, currentYear: 2026)
            XCTAssertEqual(term.title, "Stella")
            XCTAssertEqual(term.year, 2005)
        }
        for title in ["1984", "2012", "Blade Runner 2049", "2001: A Space Odyssey"] {
            XCTAssertEqual(CatalogSearchTerm(title, currentYear: 2026).title, title)
        }
        let film = CatalogHit.library(.init(Id: "a", Name: "Wonder Woman 1984", Type: "Movie", ProductionYear: 2020))
        let work = CatalogWork(hits: [film], ids: [:])
        XCTAssertTrue(CatalogSearchTerm("Wonder Woman 1984", currentYear: 2026).includes(work))
    }

    func testGuestSearchSkipsAccountOnlyLanesAndFacets() async {
        let store = LibraryStore()
        store.session = nil
        let model = UnifiedSearchModel { _, _, _, _, _, _ in
            XCTFail("Guest search must not start an authenticated library request")
            return .init(Items: [], TotalRecordCount: 0)
        }
        await model.load(query: "Carefree", store: store, filters: .init(scope: .music))
        await model.loadFacets(store: store)
        XCTAssertTrue(model.laneModels.isEmpty)
        XCTAssertNil(model.facetsProblem)
        XCTAssertFalse(model.loading)
    }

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

    func testMusicSearchPromotesTheMatchingMediaType() async {
        let store = LibraryStore()
        store.explore()
        let findings: [UnifiedSearchLane: MediaItem] = [
            .artists: .init(Id: "artist", Name: "Beyoncé", Type: "MusicArtist"),
            .albums: .init(Id: "album", Name: "Lemonade", Type: "MusicAlbum"),
            .songs: .init(Id: "song", Name: "Formation", Type: "Audio", Artists: ["Beyoncé"])
        ]
        let model = UnifiedSearchModel { request, lane, start, limit, _, _ in
            let call = request.call(for: lane, start: start, limit: limit)
            if lane != .artists {
                XCTAssertEqual(call.fields["includeItemTypes"] as? String, lane.itemTypes)
                XCTAssertNil(call.fields["searchScope"])
            }
            let page = findings[lane].map { [$0] } ?? []
            return .init(Items: page, TotalRecordCount: page.count)
        }
        for (query, expected) in [("beyonce", UnifiedSearchLane.artists), ("Lemonade", .albums), ("formation", .songs)] {
            await model.load(query: query, store: store, filters: .init(scope: .music))
            XCTAssertEqual(model.orderedLanes.first, expected)
        }
        XCTAssertEqual(MusicSearchRelevance("Sigur Ros").score("Sigur Rós"), 3)
        XCTAssertLessThan(MusicSearchRelevance("Sigur Ros").score("Sigur Rós Live"), 3)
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
        XCTAssertEqual(PublicCatalogRegion.initial, "unselected")
        XCTAssertEqual(PublicCatalogCountryScan.regions(["", "us", "US", "GB", "ZZZ", " U", "ß"]),
                       ["US", "GB"])
    }

    func testFirstVideoDetailWaitsForViewerMarketChoice() async throws {
        let first = try await PublicCatalogAcquisition.first(country: PublicCatalogRegion.initial, music: false,
            offers: { _ in
                XCTFail("A country has not been selected.")
                throw CancellationError()
            }, countries: {
                XCTFail("All reported regions has not been selected.")
                throw CancellationError()
            })
        guard case .selectCountry = first else { return XCTFail("Expected a country choice.") }
        XCTAssertEqual(PublicCatalogRegion.suggestion(locale: Locale(identifier: "en_GB")), "GB")
    }

    func testSelectedCountryOffersDoNotWaitForOrDependOnCountryRegistry() async throws {
        let identity = PublicCatalogIdentity(kind: "movie", ids: [.init(source: "tmdb", id: "603")])
        var calls: [String] = []
        let first = try await PublicCatalogAcquisition.first(country: "US", music: false,
            offers: { country in
                calls.append("offers:" + (country ?? "none"))
                return .init(schemaVersion: 1, identity: identity, country: country, offers: [], sources: [])
            }, countries: {
                calls.append("countries")
                throw BluefinError.message("Country registry unavailable")
            })
        guard case .offers(let country, let response) = first else { return XCTFail("Expected selected-country offers.") }
        XCTAssertEqual(country, "US")
        XCTAssertEqual(response.country, "US")
        XCTAssertEqual(calls, ["offers:US"])
    }

    func testSelectedCountryFailureDoesNotFallBackToOtherMarkets() async {
        var calls: [String] = []
        do {
            _ = try await PublicCatalogAcquisition.first(country: "US", music: false,
                offers: { country in
                    calls.append("offers:" + (country ?? "none"))
                    throw BluefinError.message("Selected country unavailable")
                }, countries: {
                    calls.append("countries")
                    return .init(countries: [.init(code: "GB", name: "United Kingdom")], sources: [])
                })
            XCTFail("The selected-country error must propagate.")
        } catch {}
        XCTAssertEqual(calls, ["offers:US"])
    }

    func testAllReportedVideoRegionsBeginWithOnlyTheRegistry() async throws {
        var calls: [String] = []
        let first = try await PublicCatalogAcquisition.first(country: PublicCatalogRegion.all, music: false,
            offers: { _ in
                calls.append("offers")
                throw BluefinError.message("No unselected-country request is allowed")
            }, countries: {
                calls.append("countries")
                return .init(countries: [.init(code: "us", name: "United States"),
                                         .init(code: "GB", name: "United Kingdom")], sources: [])
            })
        guard case .countries(let registry) = first else { return XCTFail("Expected a source country registry.") }
        XCTAssertEqual(calls, ["countries"])
        XCTAssertEqual(PublicCatalogCountryScan.regions(registry.countries.map(\.code)), ["US", "GB"])
    }

    func testUnselectedMusicKeepsRegionUnverifiedWithoutCountryRegistry() async throws {
        let identity = PublicCatalogIdentity(kind: "recording", ids: [
            .init(source: "musicbrainz", id: "a74b1b7f-71a5-4011-9441-d0b5e4122711")])
        var calls: [String] = []
        let first = try await PublicCatalogAcquisition.first(country: PublicCatalogRegion.initial, music: true,
            offers: { country in
                calls.append("offers")
                XCTAssertNil(country)
                return .init(schemaVersion: 1, identity: identity, country: nil, offers: [], sources: [])
            }, countries: {
                calls.append("countries")
                throw BluefinError.message("Music does not need this registry")
            })
        guard case .offers(let country, let response) = first else { return XCTFail("Expected region-unverified music links.") }
        XCTAssertNil(country)
        XCTAssertNil(response.country)
        XCTAssertEqual(calls, ["offers"])
    }

    func testRegistryFailureLeavesManualCountryChoicesAndSelectedCountryRetry() async throws {
        let identity = PublicCatalogIdentity(kind: "movie", ids: [.init(source: "tmdb", id: "603")])
        var calls: [String] = []
        do {
            _ = try await PublicCatalogAcquisition.first(country: "", music: false,
                offers: { _ in
                    calls.append("offers")
                    throw BluefinError.message("No region was selected")
                }, countries: {
                    calls.append("countries")
                    throw BluefinError.message("Registry unavailable")
                })
            XCTFail("The unavailable registry must not establish no offers.")
        } catch {}
        let choices = PublicCatalogRegion.choices(reported: [], selected: "")
        XCTAssertTrue(choices.contains("US"))
        XCTAssertTrue(choices.contains("GB"))
        XCTAssertFalse(choices.contains(""))
        XCTAssertEqual(PublicCatalogRegion.initial, "unselected")
        let first = try await PublicCatalogAcquisition.first(country: "US", music: false,
            offers: { country in
                calls.append("offers:" + (country ?? "none"))
                return .init(schemaVersion: 1, identity: identity, country: country, offers: [], sources: [])
            }, countries: {
                calls.append("countries")
                throw BluefinError.message("Registry remains unavailable")
            })
        guard case .offers(let country, _) = first else { return XCTFail("Expected the explicit-country retry.") }
        XCTAssertEqual(country, "US")
        XCTAssertEqual(calls, ["countries", "offers:US"])
    }

    func testCancelledSelectedCountryAcquisitionDoesNotStartRegistry() async {
        var registryCalls = 0
        do {
            _ = try await PublicCatalogAcquisition.first(country: "US", music: false,
                offers: { _ in throw CancellationError() }, countries: {
                    registryCalls += 1
                    return .init(countries: [], sources: [])
                })
            XCTFail("Cancelled acquisition must not publish a result.")
        } catch is CancellationError {} catch { XCTFail("Expected cancellation, received \(error).") }
        XCTAssertEqual(registryCalls, 0)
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

    func testEveryOfferMustMatchTheRequestedTitleAndCountry() throws {
        let requested = PublicCatalogIdentity(kind: "movie", ids: [.init(source: "tmdb", id: "550")])
        let equivalent = PublicCatalogIdentity(kind: "movie", ids: [
            .init(source: "tmdb", id: "movie/550"), .init(source: "TMDB", id: "550")])
        let conflicting = PublicCatalogIdentity(kind: "movie", ids: [
            .init(source: "tmdb", id: "550"), .init(source: "tmdb", id: "278")])
        let rows = [
            catalogOffer(id: "exact", identity: requested),
            catalogOffer(id: "equivalent", identity: equivalent),
            catalogOffer(id: "unknown-region", identity: requested, country: nil, regionVerified: false),
            catalogOffer(id: "other-title", identity: .init(kind: "movie", ids: [.init(source: "tmdb", id: "278")])),
            catalogOffer(id: "other-kind", identity: .init(kind: "series", ids: [.init(source: "tmdb", id: "550")])),
            catalogOffer(id: "ambiguous", identity: conflicting),
            catalogOffer(id: "other-country", identity: requested, country: "GB"),
            catalogOffer(id: "unverified-country", identity: requested, regionVerified: false),
            catalogOffer(id: "verified-without-country", identity: requested, country: nil),
        ]
        let response = PublicCatalogOffers(schemaVersion: 1, identity: requested, country: "US",
                                           offers: rows, sources: [])
        let validated = try response.validated(for: requested, country: "US", observedAt: 123)
        XCTAssertEqual(validated.offers.map(\.id), ["exact", "equivalent", "unknown-region"])
        XCTAssertNil(validated.offers.last?.country)
        XCTAssertEqual(validated.offers.last?.evidence.regionVerified, false)
        XCTAssertEqual(validated.sources.count, 1)
        XCTAssertEqual(validated.sources[0].source, "client-validation")
        XCTAssertEqual(validated.sources[0].status, "invalidResponse")
        XCTAssertEqual(validated.sources[0].coverage, "partial")
        XCTAssertEqual(validated.sources[0].observedAt, 123)
        XCTAssertFalse(PublicCatalogSource.confirmsNoOffers(in: validated.sources))
        XCTAssertThrowsError(try response.validated(for: requested, country: "GB"))
        let allRegions = PublicCatalogOffers(schemaVersion: 1, identity: requested, country: nil,
            offers: [catalogOffer(id: "GB", identity: requested, country: "GB")], sources: [])
        XCTAssertEqual(try allRegions.validated(for: requested, country: nil).offers.first?.country, "GB")
    }

    func testSelectedMusicCountryKeepsUnknownLinksAndOnlyVerifiedReleaseParents() throws {
        let groupID = "11111111-1111-4111-8111-111111111111"
        let releaseID = "22222222-2222-4222-8222-222222222222"
        let requested = PublicCatalogIdentity(kind: "releaseGroup", ids: [.init(source: "musicbrainz", id: groupID)])
        let edition = PublicCatalogIdentity(kind: "release", ids: [
            .init(source: "musicbrainz", id: releaseID),
            .init(source: "musicbrainz-release-group", id: groupID)])
        let otherGroup = PublicCatalogIdentity(kind: "release", ids: [
            .init(source: "musicbrainz", id: releaseID),
            .init(source: "musicbrainz-release-group", id: "33333333-3333-4333-8333-333333333333")])
        let missingParent = PublicCatalogIdentity(kind: "release", ids: [.init(source: "musicbrainz", id: releaseID)])
        let missingRelease = PublicCatalogIdentity(kind: "release", ids: [
            .init(source: "musicbrainz", id: "00000000-0000-0000-0000-000000000000"),
            .init(source: "musicbrainz-release-group", id: groupID)])
        let conflictingParent = PublicCatalogIdentity(kind: "release", ids: edition.ids + [
            .init(source: "musicbrainz-release-group", id: "33333333-3333-4333-8333-333333333333")])
        let rows = [
            catalogOffer(id: "group-link", identity: requested, country: nil, regionVerified: false),
            catalogOffer(id: "edition-link", identity: edition, country: nil, regionVerified: false),
            catalogOffer(id: "regional-edition", identity: edition, country: "GB"),
            catalogOffer(id: "foreign-edition", identity: edition, country: "US"),
            catalogOffer(id: "other-parent", identity: otherGroup, country: nil, regionVerified: false),
            catalogOffer(id: "missing-parent", identity: missingParent, country: nil, regionVerified: false),
            catalogOffer(id: "missing-release", identity: missingRelease, country: nil, regionVerified: false),
            catalogOffer(id: "conflicting-parent", identity: conflictingParent, country: nil, regionVerified: false),
        ]
        let response = PublicCatalogOffers(schemaVersion: 1, identity: requested, country: "GB",
                                           offers: rows, sources: [])
        let validated = try response.validated(for: requested, country: "GB")
        XCTAssertEqual(validated.offers.map(\.id), ["group-link", "edition-link", "regional-edition"])
        XCTAssertEqual(validated.offers[1].identity.kind, "release")
        XCTAssertEqual(validated.offers[1].identity.uniqueID(source: "musicbrainz"), releaseID)
        XCTAssertNil(validated.offers[1].country)
        XCTAssertFalse(validated.offers[1].evidence.regionVerified)
        XCTAssertEqual(validated.sources.last?.status, "invalidResponse")
    }

    func testRequestGenerationRejectsLateStartsAndOlderCompletion() throws {
        var gate = PublicCatalogRequestGate<String>()
        let old = try XCTUnwrap(gate.begin("old", current: "old", cancelled: false))
        XCTAssertNil(gate.begin("old", current: "new", cancelled: false))
        XCTAssertEqual(gate.current, old)
        let current = try XCTUnwrap(gate.begin("new", current: "new", cancelled: false))
        XCTAssertNil(gate.begin("new", current: "new", cancelled: true))
        XCTAssertEqual(gate.current, current)
        XCTAssertFalse(gate.allows(old, current: "new", cancelled: false))
        XCTAssertFalse(gate.finish(old))
        XCTAssertTrue(gate.allows(current, current: "new", cancelled: false))
        let sameKeyNewGeneration = try XCTUnwrap(gate.begin("new", current: "new", cancelled: false))
        XCTAssertNotEqual(current, sameKeyNewGeneration)
        XCTAssertFalse(gate.finish(current))
        XCTAssertFalse(gate.allows(sameKeyNewGeneration, current: "new", cancelled: true))
        XCTAssertTrue(gate.finish(sameKeyNewGeneration))
        XCTAssertNil(gate.current)
    }

    func testMissingOrRegistryOnlyEvidenceNeverClaimsNoOffers() {
        func source(_ scope: String, _ status: String) -> PublicCatalogSource {
            .init(source: "fixture", status: status, observedAt: 123, scope: scope,
                  coverage: "partial", catalogUrl: nil, attributions: [])
        }
        XCTAssertFalse(PublicCatalogSource.confirmsNoOffers(in: []))
        XCTAssertFalse(PublicCatalogSource.confirmsNoOffers(in: [source("providerRegistry", "complete")]))
        XCTAssertFalse(PublicCatalogSource.confirmsNoOffers(in: [source("regionalAvailability", "unavailable")]))
        XCTAssertFalse(PublicCatalogSource.confirmsNoOffers(in: [
            source("regionalAvailability", "noOffers"), source("regionalAvailability", "invalidResponse")]))
        XCTAssertTrue(PublicCatalogSource.confirmsNoOffers(in: [source("regionalAvailability", "noOffers")]))
        XCTAssertTrue(PublicCatalogSource.confirmsNoOffers(in: [source("linkedAccess", "notFound")]))
    }

    private func catalogOffer(id: String = "apple-title",
                              identity: PublicCatalogIdentity = .init(kind: "movie", ids: [.init(source: "tmdb", id: "movie/550")]),
                              country: String? = "US", regionVerified: Bool = true,
                              price: PublicCatalogOffer.Price? = nil, availableSince: UInt64? = nil,
                              expiresAt: UInt64? = nil) -> PublicCatalogOffer {
        PublicCatalogOffer(id: id, identity: identity,
            country: country, service: .init(source: "tmdb-watch-page", id: "2", name: "Apple TV Store"),
            accessType: "buy", rawAccessType: nil, addon: nil,
            destinations: [.init(kind: "title", url: URL(string: "https://tv.apple.com/us/movie/fixture/umc.cmc.fixture")!)],
            price: price, quality: nil,
            evidence: .init(source: "tmdb-watch-page", observedAt: 90, availableSince: availableSince,
                            expiresAt: expiresAt, expiresSoon: false, regionVerified: regionVerified))
    }

    private func waitUntil(_ condition: @MainActor () -> Bool,
                           file: StaticString = #filePath, line: UInt = #line) async throws {
        let deadline = Date().addingTimeInterval(2)
        while !condition() && Date() < deadline { await Task.yield() }
        if !condition() {
            XCTFail("Expected asynchronous search state", file: file, line: line)
            throw CancellationError()
        }
    }

    func testCanceledSearchEntryPreservesTheCurrentQueryAndLanes() async {
        let store = LibraryStore(); store.explore()
        let filters = UnifiedSearchFilters(source: .library)
        var calls = 0
        let model = UnifiedSearchModel(fetchPage: { _, _, _, _, _, _ in
            calls += 1
            return .init(Items: [MediaItem(Id: "current")], TotalRecordCount: 1)
        })
        await model.load(query: "current", store: store, filters: filters)
        let lane = model.laneModels[.library]
        let canceled = Task { @MainActor in
            await model.load(query: "stale", store: store, filters: filters)
        }
        canceled.cancel()
        await canceled.value
        XCTAssertEqual(calls, 1)
        XCTAssertEqual(model.loadedQuery, "current")
        XCTAssertEqual(model.loadedContext, store.accountContext)
        XCTAssertTrue(model.laneModels[.library] === lane)
        XCTAssertEqual(model.items.map(\.Id), ["current"])
        XCTAssertFalse(model.loading)
    }

    func testReturningAfterCanceledFirstPageResumesWithoutAcceptingItsLateResult() async throws {
        let store = LibraryStore(); store.explore()
        let filters = UnifiedSearchFilters(source: .library)
        var calls = 0
        var held: CheckedContinuation<ItemPage, Error>?
        let model = UnifiedSearchModel(fetchPage: { _, _, _, _, _, _ in
            calls += 1
            if calls == 1 {
                return try await withCheckedThrowingContinuation { held = $0 }
            }
            return .init(Items: [MediaItem(Id: "current")], TotalRecordCount: 1)
        })
        let first = Task { await model.load(query: "ocean", store: store, filters: filters) }
        try await waitUntil { held != nil }
        model.cancel()
        await model.load(query: "ocean", store: store, filters: filters)
        XCTAssertEqual(calls, 2)
        XCTAssertEqual(model.items.map(\.Id), ["current"])
        held?.resume(returning: .init(Items: [MediaItem(Id: "late-canceled")], TotalRecordCount: 1))
        await first.value
        XCTAssertEqual(model.items.map(\.Id), ["current"])
        XCTAssertFalse(model.loading)
    }

    func testReturningPreservesCompletedResultsAndCompletedEmptyLanes() async {
        let store = LibraryStore(); store.explore()
        var calls: [UnifiedSearchLane: Int] = [:]
        let model = UnifiedSearchModel(fetchPage: { _, lane, _, _, _, _ in
            calls[lane, default: 0] += 1
            return lane == .library
                ? .init(Items: [MediaItem(Id: "kept")], TotalRecordCount: 1)
                : .init(Items: [], TotalRecordCount: 0)
        })
        await model.load(query: "ocean", store: store)
        let library = model.laneModels[.library]
        model.cancel()
        await model.load(query: "ocean", store: store)
        XCTAssertTrue(model.laneModels[.library] === library)
        XCTAssertEqual(model.items.map(\.Id), ["kept"])
        XCTAssertEqual(Set(calls.keys), Set([.library, .artists, .people, .programmes, .channels]))
        XCTAssertTrue(calls.values.allSatisfy { $0 == 1 })
        XCTAssertFalse(model.loading)
    }

    func testReturningAfterCanceledInitialRetryResumesThatLane() async throws {
        let store = LibraryStore(); store.explore()
        let filters = UnifiedSearchFilters(source: .library)
        var calls = 0
        var held: CheckedContinuation<ItemPage, Error>?
        let model = UnifiedSearchModel(fetchPage: { _, _, _, _, _, _ in
            calls += 1
            if calls == 1 { throw BluefinError.message("Temporary search failure") }
            if calls == 2 { return try await withCheckedThrowingContinuation { held = $0 } }
            return .init(Items: [MediaItem(Id: "retried")], TotalRecordCount: 1)
        })
        await model.load(query: "ocean", store: store, filters: filters)
        XCTAssertNotNil(model.laneModels[.library]?.failures[0])
        model.laneModels[.library]?.retry(0)
        try await waitUntil { held != nil }
        model.cancel()
        await model.load(query: "ocean", store: store, filters: filters)
        XCTAssertEqual(calls, 3)
        XCTAssertEqual(model.items.map(\.Id), ["retried"])
        held?.resume(throwing: CancellationError())
        model.cancel()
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
