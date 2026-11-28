import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class CatalogLibraryTests: XCTestCase {
    private let movie = PublicCatalogIdentity(kind: "movie", ids: [.init(source: "tmdb", id: "movie/603")])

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
