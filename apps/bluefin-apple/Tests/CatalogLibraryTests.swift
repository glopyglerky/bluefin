import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class CatalogLibraryTests: XCTestCase {
    private let movie = PublicCatalogIdentity(kind: "movie", ids: [.init(source: "tmdb", id: "movie/603")])

    private func initialTitle(_ value: String) throws -> CatalogLibraryTitleEvidence.Initial {
        try JSONDecoder().decode(CatalogLibraryTitleEvidence.Initial.self, from: Data(value.utf8))
    }

    private func titleEvidence(_ value: String) throws -> CatalogLibraryTitleEvidence {
        try JSONDecoder().decode(CatalogLibraryTitleEvidence.self, from: Data(value.utf8))
    }

    func testInitialFilmDecoderKeepsTMDBOnlyIdentityForLibraryAndAvailability() throws {
        let initial = try initialTitle(#"{"title":"The Matrix","imdbId":null,"catalogIdentity":{"kind":"movie","ids":[{"source":"tmdb","id":"movie/603"},{"source":"wikidata","id":"Q83495"}]}}"#)
        let identity = try XCTUnwrap(initial.libraryIdentity(kind: "movie"))
        XCTAssertTrue(initial.identityWasSupplied)
        XCTAssertEqual(identity, .init(kind: "movie", ids: [.init(source: "tmdb", id: "603")]))
        XCTAssertEqual(CatalogOfferReference(identity: identity)?.id, "603")
        let unavailable = try titleEvidence(#"{"imdbIds":[]}"#)
        XCTAssertEqual(unavailable.libraryIdentity(kind: "movie", initial: initial), identity)
    }

    func testUnavailableEnrichmentPreservesInitialIMDbButExplicitNullDoesNot() throws {
        let missing = try titleEvidence(#"{"imdbIds":[]}"#)
        let ambiguous = try titleEvidence(#"{"imdbIds":[],"catalogIdentity":null}"#)
        let initial = try initialTitle(#"{"imdbId":"tt0903747"}"#)
        XCTAssertFalse(initial.identityWasSupplied)
        XCTAssertFalse(missing.identityWasSupplied)
        XCTAssertEqual(missing.libraryIdentity(kind: "series", initial: initial),
            .init(kind: "series", ids: [.init(source: "imdb", id: "tt0903747")]))
        XCTAssertTrue(ambiguous.identityWasSupplied)
        XCTAssertNil(ambiguous.libraryIdentity(kind: "series", initial: initial))
        XCTAssertNil(missing.libraryIdentity(kind: "series", initial: try initialTitle(#"{"imdbId":"not-an-imdb-id"}"#)))
        let evidenceWithoutIdentity = try titleEvidence(#"{"imdbIds":["tt7654321"]}"#)
        XCTAssertNil(evidenceWithoutIdentity.libraryIdentity(kind: "series", initial: initial))
    }

    func testTitleEnrichmentKeepsInitialConstraintAndRejectsContradiction() throws {
        let initial = try initialTitle(#"{"imdbId":"tt0133093"}"#)
        let enriched = try titleEvidence(#"{"imdbIds":[],"catalogIdentity":{"kind":"movie","ids":[{"source":"tmdb","id":"movie/603"}]}}"#)
        XCTAssertEqual(enriched.libraryIdentity(kind: "movie", initial: initial),
            .init(kind: "movie", ids: [.init(source: "tmdb", id: "603"), .init(source: "imdb", id: "tt0133093")]))
        let equivalent = try titleEvidence(#"{"imdbIds":["tt0133093"],"catalogIdentity":{"kind":"movie","ids":[{"source":"imdb","id":"tt0133093"},{"source":"IMDb","id":"tt0133093"}]}}"#)
        XCTAssertEqual(equivalent.libraryIdentity(kind: "movie", initial: initial)?.ids.count, 1)
        for value in [
            #"{"imdbIds":[],"catalogIdentity":{"kind":"movie","ids":[{"source":"tmdb","id":"603"},{"source":"imdb","id":"tt7654321"}]}}"#,
            #"{"imdbIds":[],"catalogIdentity":{"kind":"series","ids":[{"source":"tmdb","id":"tv/603"}]}}"#,
            #"{"imdbIds":[],"catalogIdentity":{"kind":"movie","ids":[{"source":"wikidata","id":"Q603"}]}}"#,
            #"{"imdbIds":[],"catalogIdentity":{"kind":"movie","ids":[{"source":"tmdb","id":"tv/603"}]}}"#,
            #"{"imdbIds":[],"catalogIdentity":{"kind":"movie","ids":[{"source":"tmdb","id":"603"},{"source":"imdb","id":"invalid"}]}}"#
        ] {
            XCTAssertNil(try titleEvidence(value).libraryIdentity(kind: "movie", initial: initial))
        }
    }

    func testTitleEnrichmentCannotDropOrReplaceInitialTMDBConstraint() throws {
        let initial = try initialTitle(#"{"imdbId":"tt0133093","catalogIdentity":{"kind":"movie","ids":[{"source":"tmdb","id":"movie/603"},{"source":"TMDB","id":"603"}]}}"#)
        let imdbOnly = try titleEvidence(#"{"imdbIds":["tt0133093"],"catalogIdentity":{"kind":"movie","ids":[{"source":"imdb","id":"tt0133093"}]}}"#)
        let expected = PublicCatalogIdentity(kind: "movie", ids: [
            .init(source: "tmdb", id: "603"), .init(source: "imdb", id: "tt0133093")])
        XCTAssertEqual(initial.libraryIdentity(kind: "movie"), expected)
        XCTAssertEqual(imdbOnly.libraryIdentity(kind: "movie", initial: initial), expected)
        for value in [
            #"{"imdbIds":[],"catalogIdentity":null}"#,
            #"{"imdbIds":[],"catalogIdentity":{"kind":"movie","ids":[{"source":"tmdb","id":"604"}]}}"#,
            #"{"imdbIds":["tt7654321"],"catalogIdentity":{"kind":"movie","ids":[{"source":"tmdb","id":"603"}]}}"#
        ] {
            XCTAssertNil(try titleEvidence(value).libraryIdentity(kind: "movie", initial: initial))
        }
    }

    func testInitialNullInvalidOrConflictingIdentityCannotBeReplacedByEnrichment() throws {
        let enriched = try titleEvidence(#"{"imdbIds":[],"catalogIdentity":{"kind":"movie","ids":[{"source":"tmdb","id":"603"}]}}"#)
        for value in [
            #"{"imdbId":"tt0133093","catalogIdentity":null}"#,
            #"{"imdbId":"tt0133093","catalogIdentity":{"kind":"series","ids":[{"source":"tmdb","id":"tv/603"}]}}"#,
            #"{"catalogIdentity":{"kind":"movie","ids":[{"source":"tmdb","id":"tv/603"}]}}"#,
            #"{"catalogIdentity":{"kind":"movie","ids":[{"source":"tmdb","id":"603"},{"source":"TMDB","id":"604"}]}}"#,
            #"{"imdbId":"tt7654321","catalogIdentity":{"kind":"movie","ids":[{"source":"imdb","id":"tt0133093"}]}}"#
        ] {
            let initial = try initialTitle(value)
            XCTAssertNil(initial.libraryIdentity(kind: "movie"))
            XCTAssertNil(enriched.libraryIdentity(kind: "movie", initial: initial))
        }
        let absent = try initialTitle(#"{"imdbId":null}"#)
        XCTAssertFalse(absent.identityWasSupplied)
        XCTAssertEqual(enriched.libraryIdentity(kind: "movie", initial: absent)?.uniqueID(source: "tmdb"), "603")
    }

    func testIndependentLookupUsesServerCursorAfterAnEntireRejectedPage() async {
        let request = CatalogLibraryRequest(identity: movie, account: UUID())
        let match = MediaItem(Id: "copy", Name: "The Matrix", Type: "Movie", ProviderIds: ["Tmdb": "603"])
        var offsets: [Int] = []
        let model = CatalogLibraryModel()
        await model.load(request: request) { identity, start, limit in
            XCTAssertEqual(identity, self.movie)
            XCTAssertEqual(limit, 60)
            offsets.append(start)
            return start == 0
                ? .init(Items: [], NextStartIndex: 60)
                : .init(Items: [match], NextStartIndex: nil)
        }
        XCTAssertTrue(model.items.isEmpty)
        XCTAssertEqual(model.nextStart, 60)
        await model.loadMore()
        XCTAssertEqual(offsets, [0, 60])
        XCTAssertEqual(model.items, [match])
        XCTAssertTrue(model.canActivate(match, for: request))
        XCTAssertNil(model.nextStart)
    }

    func testPageFailureRetriesTheSameOffsetWithoutLosingConfirmedCopies() async {
        let request = CatalogLibraryRequest(identity: movie, account: UUID())
        let first = MediaItem(Id: "first"), second = MediaItem(Id: "second")
        var offsets: [Int] = []
        let model = CatalogLibraryModel()
        await model.load(request: request) { _, start, _ in
            offsets.append(start)
            if offsets.count == 2 { throw BluefinError.message("Try again") }
            return start == 0
                ? .init(Items: [first], NextStartIndex: 60)
                : .init(Items: [first, second], NextStartIndex: nil)
        }
        await model.loadMore()
        XCTAssertNotNil(model.problem)
        XCTAssertEqual(model.items, [first])
        XCTAssertEqual(model.nextStart, 60)
        await model.loadMore()
        XCTAssertEqual(offsets, [0, 60, 60])
        XCTAssertEqual(model.items, [first, second])
        XCTAssertNil(model.problem)
    }

    func testAccountChangeDiscardsLateResultsAndOldActions() async throws {
        let oldRequest = CatalogLibraryRequest(identity: movie, account: UUID())
        let currentRequest = CatalogLibraryRequest(identity: movie, account: UUID())
        let oldCopy = MediaItem(Id: "old-account-copy"), currentCopy = MediaItem(Id: "current-account-copy")
        var continuation: CheckedContinuation<CatalogLibraryPage, Error>?
        let model = CatalogLibraryModel()
        let old = Task { @MainActor in
            await model.load(request: oldRequest) { _, _, _ in
                try await withCheckedThrowingContinuation { continuation = $0 }
            }
        }
        try await waitUntil { continuation != nil }
        model.cancel()
        await model.load(request: currentRequest) { _, _, _ in .init(Items: [currentCopy], NextStartIndex: nil) }
        continuation?.resume(returning: .init(Items: [oldCopy], NextStartIndex: nil))
        await old.value
        XCTAssertEqual(model.request, currentRequest)
        XCTAssertEqual(model.items, [currentCopy])
        XCTAssertFalse(model.canActivate(oldCopy, for: oldRequest))
        XCTAssertFalse(model.canActivate(currentCopy, for: oldRequest))
        XCTAssertTrue(model.canActivate(currentCopy, for: currentRequest))
    }

    func testDetailEnrichmentInvalidatesActionsBeforeStartingTheNewIdentity() async {
        let initial = CatalogLibraryRequest(identity: movie, account: UUID())
        let enriched = CatalogLibraryRequest(identity: .init(kind: "movie", ids: [
            .init(source: "tmdb", id: "movie/603"), .init(source: "imdb", id: "tt7654321")
        ]), account: initial.account)
        let copy = MediaItem(Id: "copy", Type: "Movie", ProviderIds: ["Tmdb": "603", "Imdb": "tt0133093"])
        let model = CatalogLibraryModel()
        await model.load(request: initial) { _, _, _ in .init(Items: [copy], NextStartIndex: nil) }
        XCTAssertTrue(model.canActivate(copy, for: initial))
        model.cancel()
        XCTAssertFalse(model.canActivate(copy, for: initial))
        XCTAssertFalse(model.canActivate(copy, for: enriched))
        await model.load(request: enriched) { _, _, _ in .init(Items: [], NextStartIndex: nil) }
        XCTAssertFalse(model.canActivate(copy, for: enriched))
        XCTAssertTrue(model.items.isEmpty)
    }

    func testCanceledEntryAndNonadvancingCursorCannotReplaceValidState() async {
        let request = CatalogLibraryRequest(identity: movie, account: UUID())
        let copy = MediaItem(Id: "copy")
        let model = CatalogLibraryModel()
        await model.load(request: request) { _, _, _ in .init(Items: [copy], NextStartIndex: nil) }
        let canceled = Task { @MainActor in
            await model.load(request: .init(identity: self.movie, account: UUID())) { _, _, _ in
                XCTFail("Canceled lookup must not make a request")
                return .init(Items: [], NextStartIndex: nil)
            }
        }
        canceled.cancel()
        await canceled.value
        XCTAssertEqual(model.request, request)
        XCTAssertTrue(model.canActivate(copy, for: request))
        await model.load(request: request) { _, _, _ in .init(Items: [copy], NextStartIndex: 0) }
        XCTAssertNotNil(model.problem)
        XCTAssertTrue(model.items.isEmpty)
    }

    private func waitUntil(_ condition: @MainActor () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(2)
        while !condition() && Date() < deadline { await Task.yield() }
        if !condition() { XCTFail("Expected pending catalog lookup"); throw CancellationError() }
    }
}
