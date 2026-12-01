import XCTest
import Foundation
#if os(iOS)
import SwiftUI
import UIKit
#endif
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

#if os(iOS)
@MainActor final class LiveTVLifecycleTests: XCTestCase {
    private var directory: URL!
    private var files: NativePlaybackFixtures.Files!
    private var server: NativePlaybackHTTP?
    private var window: UIWindow?
    private weak var previousWindow: UIWindow?

    override func setUp() async throws {
        directory = FileManager.default.temporaryDirectory.appendingPathComponent(
            "BluefinLiveTVTests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let placeholder = directory.appendingPathComponent("unused-media")
        try Data([0]).write(to: placeholder)
        files = .init(video: placeholder, audio: placeholder)
    }

    override func tearDown() async throws {
        window?.isHidden = true
        window?.rootViewController = nil
        window = nil
        previousWindow?.makeKey()
        await server?.stop()
        server = nil
        if let directory { try FileManager.default.removeItem(at: directory) }
    }

    func testVisibleChannelsLoadNextPageWithoutTapAndSurviveTabReturn() async throws {
        let api = try NativePlaybackHTTP(files: files); server = api
        let nextPage = expectation(description: "Visible channel rows load the next page")
        api.intercept = { request, respond in
            guard Self.isChannelRequest(request) else { return false }
            let offset = Self.offset(request)
            respond(Self.channels(start: offset, count: 4, total: 8))
            if offset == 4 { nextPage.fulfill() }
            return true
        }
        try await api.start()
        let store = LibraryStore(); store.session = session(api)
        let activity = LiveTVTestActivity(active: true)
        try mount(store, activity: activity)

        await fulfillment(of: [nextPage], timeout: 5)
        activity.active = false
        try await Task.sleep(nanoseconds: 200_000_000)
        activity.active = true
        try await Task.sleep(nanoseconds: 350_000_000)

        let requests = await api.requests().filter(Self.isChannelRequest)
        XCTAssertEqual(requests.map(Self.offset), [0, 4],
                       "Returning to the tab must retain loaded pages and avoid duplicate requests")
    }

    func testChannelRequestRestartsForChangedSessionAndRejectsOldResponse() async throws {
        let api = try NativePlaybackHTTP(files: files); server = api
        let oldRequest = expectation(description: "Old session request started")
        let newRequest = expectation(description: "New session starts its own channel request")
        let fixture = HeldLiveChannels(first: oldRequest, next: newRequest, nextCount: 2)
        api.intercept = { request, respond in fixture.respond(request, complete: respond) }
        try await api.start()
        let store = LibraryStore(); store.session = session(api)
        try mount(store, activity: LiveTVTestActivity(active: true))
        await fulfillment(of: [oldRequest], timeout: 5)

        store.session = session(api, userId: "current-live-fixture")
        await fulfillment(of: [newRequest], timeout: 5)
        await withCheckedContinuation { continuation in
            api.queue.async {
                fixture.releaseFirst(Self.channels(start: 0, count: 4, total: 8))
                continuation.resume()
            }
        }
        try await Task.sleep(nanoseconds: 250_000_000)
        let requests = await api.requests().filter(Self.isChannelRequest)
        XCTAssertEqual(requests.map(Self.offset), [0, 0],
                       "The delayed old page must not resume paging in the new session")
    }

    func testInactiveGuideWaitsForActivation() async throws {
        let api = try NativePlaybackHTTP(files: files); server = api
        let started = expectation(description: "Active guide requests channels")
        api.intercept = { request, respond in
            guard Self.isChannelRequest(request) else { return false }
            started.fulfill()
            respond(Self.channels(start: 0, count: 0, total: 0))
            return true
        }
        try await api.start()
        let store = LibraryStore(); store.session = session(api)
        let activity = LiveTVTestActivity(active: false)
        try mount(store, activity: activity, guide: true)
        try await Task.sleep(nanoseconds: 350_000_000)
        let hiddenRequests = await api.requests().filter(Self.isChannelRequest)
        XCTAssertTrue(hiddenRequests.isEmpty, "A retained hidden guide must not fetch a channel window")

        activity.active = true
        await fulfillment(of: [started], timeout: 5)
        let requests = await api.requests().filter(Self.isChannelRequest)
        XCTAssertEqual(requests.count, 1)
    }

    func testGuideCancelsHiddenPageAndRestartsItOnReturn() async throws {
        let api = try NativePlaybackHTTP(files: files); server = api
        let first = expectation(description: "Guide page is pending")
        let restarted = expectation(description: "Returning to the guide restarts canceled page")
        let fixture = HeldLiveChannels(first: first, next: restarted, nextCount: 0)
        api.intercept = { request, respond in fixture.respond(request, complete: respond) }
        try await api.start()
        let store = LibraryStore(); store.session = session(api)
        let activity = LiveTVTestActivity(active: true)
        try mount(store, activity: activity, guide: true)
        await fulfillment(of: [first], timeout: 5)

        activity.active = false
        try await Task.sleep(nanoseconds: 200_000_000)
        await withCheckedContinuation { continuation in
            api.queue.async {
                fixture.releaseFirst(Self.channels(start: 0, count: 4, total: 4))
                continuation.resume()
            }
        }
        try await Task.sleep(nanoseconds: 200_000_000)
        let hiddenRequests = await api.requests()
        XCTAssertFalse(hiddenRequests.contains {
            $0.path.lowercased().hasPrefix("/livetv/programs")
        }, "A page completed after hiding must not start programme requests")

        activity.active = true
        await fulfillment(of: [restarted], timeout: 5)
        let requests = await api.requests().filter(Self.isChannelRequest)
        XCTAssertEqual(requests.map(Self.offset), [0, 0])
    }

    private func session(_ server: NativePlaybackHTTP, userId: String = "live-fixture") -> AccountSession {
        .init(server: server.origin, token: server.token, userId: userId,
              username: "Synthetic Live TV", deviceId: "live-xctest", allowHttp: true)
    }

    private func mount(_ store: LibraryStore, activity: LiveTVTestActivity, guide: Bool = false) throws {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        previousWindow = scene.windows.first(where: \.isKeyWindow)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        let host = UIHostingController(rootView: LiveTVTestHost(activity: activity, guide: guide)
            .environmentObject(store))
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.frame = window.bounds
        host.view.layoutIfNeeded()
        self.window = window
    }

    nonisolated fileprivate static func isChannelRequest(_ request: NativePlaybackHTTP.Request) -> Bool {
        request.path.components(separatedBy: "?")[0].lowercased() == "/livetv/channels"
    }
    nonisolated fileprivate static func offset(_ request: NativePlaybackHTTP.Request) -> Int {
        let query = URLComponents(string: "http://fixture" + request.path)?.queryItems ?? []
        return query.first { $0.name.lowercased() == "startindex" }.flatMap { Int($0.value ?? "") } ?? 0
    }
    nonisolated fileprivate static func channels(start: Int, count: Int, total: Int) -> NativePlaybackHTTP.Response {
        let items: [[String: Any]] = (start..<(start + count)).map {
            ["Id": "channel-\($0)", "Name": "Channel \($0)", "Type": "TvChannel", "Number": String($0 + 1)]
        }
        return .init(bytes: try! JSONSerialization.data(withJSONObject: ["Items": items, "TotalRecordCount": total]))
    }
}

@MainActor private final class LiveTVTestActivity: ObservableObject {
    @Published var active: Bool
    init(active: Bool) { self.active = active }
}

@MainActor private struct LiveTVTestHost: View {
    @ObservedObject var activity: LiveTVTestActivity
    let guide: Bool
    var body: some View {
        BluefinNavigation {
            if guide { LiveGuideView() } else { LiveTVView() }
        }
        .environment(\.bluefinCategoryIsActive, activity.active)
    }
}

/// Accessed only on NativePlaybackHTTP.queue.
private final class HeldLiveChannels: @unchecked Sendable {
    private let first: XCTestExpectation
    private let next: XCTestExpectation
    private let nextCount: Int
    private var count = 0
    private var pending: ((NativePlaybackHTTP.Response) -> Void)?
    init(first: XCTestExpectation, next: XCTestExpectation, nextCount: Int) {
        self.first = first; self.next = next; self.nextCount = nextCount
    }
    func releaseFirst(_ response: NativePlaybackHTTP.Response) {
        let complete = pending; pending = nil; complete?(response)
    }
    func respond(_ request: NativePlaybackHTTP.Request, complete: @escaping (NativePlaybackHTTP.Response) -> Void) -> Bool {
        if LiveTVLifecycleTests.isChannelRequest(request) {
            count += 1
            if count == 1 {
                pending = complete
                first.fulfill()
            } else {
                complete(LiveTVLifecycleTests.channels(start: 0, count: nextCount, total: nextCount))
                next.fulfill()
            }
            return true
        }
        if request.path.lowercased().hasPrefix("/livetv/programs") {
            complete(.init(bytes: Data(#"{"Items":[],"TotalRecordCount":0}"#.utf8)))
            return true
        }
        return false
    }
}
#endif
