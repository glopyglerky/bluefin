import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class YouTubeCatalogTests: XCTestCase {
    private func cursor(_ index: Int) -> String { String(format: "%032x", index) }
    private func page(_ index: Int, count: Int = 20, next: String?) -> YouTubePublicCatalogPage {
        let items = (0..<count).map { offset in
            let id = String(format: "%011d", index * 20 + offset)
            return YouTubePublicCatalogPage.Item(title: "Video \(index)-\(offset)",
                selection: .init(schemaVersion: 1, kind: "video", id: id,
                                 watchUrl: URL(string: "https://www.youtube.com/watch?v=\(id)")!, startSeconds: 0),
                eligibility: .init(availability: "ready", videos: [.init(videoId: id, madeForKids: false)],
                                   expiresAt: UInt64.max))
        }
        return .init(availability: "ready", items: items, nextCursor: next)
    }

    func testUnevenPagesEvictRecordsAndRehydrateTheOriginalFirstCursorWithoutLosingTheEnd() throws {
        var window = YouTubeCatalogWindow()
        let counts = [20, 17, 20, 2, 20, 1]
        for (index, count) in counts.enumerated() {
            let at = window.end
            try window.install(page(index, count: count, next: index == counts.count - 1 ? nil : cursor(index + 1)),
                               at: at, cursor: index == 0 ? nil : cursor(index))
            window.trim(around: window.end - 1, visible: [window.end - 1])
            XCTAssertLessThanOrEqual(window.cachedCount, 80)
        }
        XCTAssertEqual(window.rows, 0..<80)
        XCTAssertNil(window.item(at: 0))
        XCTAssertNil(window.cursor(at: 0), "The first-page cursor is nil, even when later cursors exist.")
        XCTAssertEqual(window.cursor(at: 37), cursor(2))
        try window.install(page(0, next: cursor(1)), at: 0, cursor: nil)
        window.trim(around: 0, visible: [0])
        XCTAssertEqual(window.item(at: 0)?.title, "Video 0-0")
        XCTAssertEqual(window.end, 80)
        XCTAssertFalse(window.hasMore, "Reloading an earlier page must retain the discovered terminal range.")
        XCTAssertLessThanOrEqual(window.cachedCount, 80)
    }

    func testPlaylistOccurrencesRemainSeparateAndChangedReloadGeometryIsRejected() throws {
        var window = YouTubeCatalogWindow()
        let item = page(0, count: 1, next: nil).items[0]
        try window.install(.init(availability: "ready", items: [item, item], nextCursor: nil), at: 0, cursor: nil)
        XCTAssertEqual(window.rows.count, 2)
        XCTAssertEqual(window.item(at: 0)?.selection.id, window.item(at: 1)?.selection.id)
        XCTAssertThrowsError(try window.install(page(0, count: 1, next: nil), at: 0, cursor: nil))
        XCTAssertEqual(window.rows.count, 2)
    }

    func testNearViewportAutomaticallyRequestsOnlyTheNextActualCursor() async {
        let model = YouTubeCatalogModel()
        let nextPage = expectation(description: "near viewport requested next page")
        var calls: [String?] = []
        await model.start(scope: "first") { at in
            calls.append(at)
            if at == nil { return self.page(0, next: self.cursor(1)) }
            XCTAssertEqual(at, self.cursor(1))
            nextPage.fulfill()
            return self.page(1, count: 2, next: nil)
        }
        XCTAssertEqual(calls.count, 1, "Opening the source must not download the whole channel.")
        model.appear(19)
        await fulfillment(of: [nextPage], timeout: 5)
        await Task.yield()
        XCTAssertEqual(model.window.end, 22)
        XCTAssertEqual(calls.count, 2)
        model.cancel()
    }

    func testRetiredSourceCannotPublishItsLateReplyIntoAnotherAccount() async {
        let model = YouTubeCatalogModel()
        let entered = expectation(description: "old transport entered")
        var suspended: CheckedContinuation<YouTubePublicCatalogPage, Never>?
        let old = Task {
            await model.start(scope: "old-account") { _ in
                await withCheckedContinuation { continuation in
                    suspended = continuation
                    entered.fulfill()
                }
            }
        }
        await fulfillment(of: [entered], timeout: 5)
        model.clear()
        await model.start(scope: "new-account") { _ in self.page(8, count: 1, next: nil) }
        suspended?.resume(returning: page(0, next: cursor(1)))
        await old.value
        XCTAssertEqual(model.window.end, 1)
        XCTAssertEqual(model.window.item(at: 0)?.title, "Video 8-0")
        XCTAssertFalse(model.loading)
        XCTAssertNil(model.problem)
        model.clear()
        XCTAssertTrue(model.window.rows.isEmpty)
    }

    func testEmptyContinuationBudgetDoesNotInventATerminalPage() async {
        let model = YouTubeCatalogModel()
        var calls = 0
        await model.start(scope: "empty-provider") { _ in
            calls += 1
            return self.page(calls, count: 0, next: self.cursor(calls))
        }
        XCTAssertEqual(calls, 5)
        XCTAssertTrue(model.window.hasMore)
        XCTAssertFalse(model.window.started)
        XCTAssertNotNil(model.problem)
        model.cancel()
    }

    func testExpiredCursorRetainsVisibleRecordsAndRequiresAnExplicitRefresh() async {
        let model = YouTubeCatalogModel()
        let expired = expectation(description: "provider cursor expired")
        await model.start(scope: "expiring") { at in
            if at == nil { return self.page(0, count: 1, next: self.cursor(1)) }
            expired.fulfill()
            return .init(availability: "cursorExpired", items: [], nextCursor: nil)
        }
        model.appear(0)
        await fulfillment(of: [expired], timeout: 5)
        await Task.yield()
        XCTAssertTrue(model.needsRefresh)
        XCTAssertEqual(model.window.item(at: 0)?.title, "Video 0-0")
        XCTAssertEqual(model.window.end, 1)
        XCTAssertNotNil(model.problem)
        model.cancel()
    }

    func testActualCoreParsesChannelAndHandleWithoutAccountAuthority() async throws {
        let channel = try await YouTubePublicSource.parse("UCabcdefghijklmnopqrstuv")
        XCTAssertEqual(channel.kind, "channel")
        XCTAssertEqual(channel.watchUrl.absoluteString, "https://www.youtube.com/channel/UCabcdefghijklmnopqrstuv")
        let handle = try await YouTubePublicSource.parse("https://www.youtube.com/@example/videos")
        XCTAssertEqual(handle.kind, "handle")
        XCTAssertEqual(handle.watchUrl.absoluteString, "https://www.youtube.com/@example")
    }
}
