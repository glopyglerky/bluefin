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

    func testPopulatedGuideNowRestoresTimeWithoutLosingChannelPosition() async throws {
        let api = try NativePlaybackHTTP(files: files); server = api
        let populated = expectation(description: "The initial programme page arrived")
        let refreshing = expectation(description: "Now requested a fresh programme page")
        let fixture = PopulatedGuideResponses(populated: populated, refreshing: refreshing)
        api.intercept = { request, respond in fixture.respond(request, complete: respond) }
        try await api.start()
        let store = LibraryStore(loadSession: { nil })
        store.session = session(api)
        try mount(store, activity: LiveTVTestActivity(active: true), guide: true)
        let window = try XCTUnwrap(self.window)
        await fulfillment(of: [populated], timeout: 5)
        try await waitForGuideLayout {
            self.guideScrollViews(in: window) != nil &&
                self.guideAccessibilityObjects(in: window).contains {
                    $0.accessibilityLabel?.contains("Fixture programme") == true
                }
        }
        attachGuide(window, phase: "populated")

        let original = try XCTUnwrap(guideScrollViews(in: window))
        original.horizontal.setContentOffset(CGPoint(x: 180, y: original.horizontal.contentOffset.y), animated: false)
        original.vertical.setContentOffset(CGPoint(x: original.vertical.contentOffset.x, y: 336), animated: false)
        try await waitForGuideLayout {
            guard let scrolls = self.guideScrollViews(in: window) else { return false }
            return scrolls.horizontal.contentOffset.x > 100 && scrolls.vertical.contentOffset.y > 250 &&
                self.visibleGuideChannel(in: window, viewport: scrolls.vertical) != nil
        }
        let scrolled = try XCTUnwrap(guideScrollViews(in: window))
        let channelBefore = try XCTUnwrap(visibleGuideChannel(in: window, viewport: scrolled.vertical))
        let verticalBefore = scrolled.vertical.contentOffset.y
        XCTAssertNotEqual(channelBefore, "1 Channel 0", "The test must leave the first channel before pressing Now")
        attachGuide(window, phase: "scrolled")

        let now = try XCTUnwrap(guideAccessibilityObjects(in: window).first {
            ($0 as? UIAccessibilityIdentification)?.accessibilityIdentifier == "guideNow"
        }, "The production Now button must be present in the accessibility tree")
        XCTAssertTrue(now.accessibilityTraits.contains(.button))
        guard now.accessibilityActivate() else {
            XCTFail("The rendered Now accessibility action did not activate")
            throw NativePlaybackFixtures.Failure.invalid("Cannot activate the production Now button")
        }
        await fulfillment(of: [refreshing], timeout: 5)
        try await waitForGuideLayout {
            guard let scrolls = self.guideScrollViews(in: window) else { return false }
            return abs(scrolls.horizontal.contentOffset.x + scrolls.horizontal.adjustedContentInset.left) < 1 &&
                self.guideAccessibilityObjects(in: window).contains {
                    $0.accessibilityLabel?.contains("Loading schedule") == true
                }
        }
        let pending = try XCTUnwrap(guideScrollViews(in: window))
        XCTAssertEqual(pending.vertical.contentOffset.y, verticalBefore, accuracy: 2,
                       "Now must keep the channel position while the programme response is pending")
        XCTAssertEqual(visibleGuideChannel(in: window, viewport: pending.vertical), channelBefore)
        attachGuide(window, phase: "refresh-pending")

        await withCheckedContinuation { continuation in
            api.queue.async {
                fixture.releaseRefresh()
                continuation.resume()
            }
        }
        try await waitForGuideLayout {
            self.guideAccessibilityObjects(in: window).contains {
                $0.accessibilityLabel?.contains("Fixture programme") == true
            }
        }
        let refreshed = try XCTUnwrap(guideScrollViews(in: window))
        XCTAssertEqual(refreshed.horizontal.contentOffset.x + refreshed.horizontal.adjustedContentInset.left,
                       0, accuracy: 1, "Now must show the leading edge of the current time window")
        XCTAssertEqual(refreshed.vertical.contentOffset.y, verticalBefore, accuracy: 2)
        XCTAssertEqual(visibleGuideChannel(in: window, viewport: refreshed.vertical), channelBefore)
        attachGuide(window, phase: "after-now")
        let requests = await api.requests()
        XCTAssertEqual(requests.filter(Self.isChannelRequest).count, 2)
        XCTAssertEqual(requests.filter { $0.path.lowercased().hasPrefix("/livetv/programs") }.count, 2)
    }

    private func waitForGuideLayout(_ ready: () -> Bool) async throws {
        for _ in 0..<120 {
            window?.layoutIfNeeded()
            if ready() { return }
            try await Task.sleep(nanoseconds: 25_000_000)
        }
        XCTFail("The populated guide did not reach its expected rendered state")
        throw NativePlaybackFixtures.Failure.invalid("Guide layout deadline")
    }

    private func guideScrollViews(in window: UIWindow) -> (horizontal: UIScrollView, vertical: UIScrollView)? {
        func allScrollViews(_ view: UIView) -> [UIScrollView] {
            let own = (view as? UIScrollView).map { [$0] } ?? []
            return own + view.subviews.flatMap(allScrollViews)
        }
        guard let horizontal = allScrollViews(window).first(where: {
            $0.bounds.height > 200 && $0.contentSize.width > $0.bounds.width + 100
        }), let vertical = allScrollViews(horizontal).first(where: {
            $0 !== horizontal && $0.bounds.height > 200 && $0.contentSize.height > $0.bounds.height + 400
        }) else { return nil }
        return (horizontal, vertical)
    }

    private func guideAccessibilityObjects(in root: UIView) -> [NSObject] {
        var result: [NSObject] = []
        var seen = Set<ObjectIdentifier>()
        func visit(_ object: NSObject) {
            guard result.count < 2_000, seen.insert(ObjectIdentifier(object)).inserted else { return }
            result.append(object)
            if let view = object as? UIView {
                for child in view.subviews where !child.isHidden { visit(child) }
            }
            if let elements = object.accessibilityElements {
                for element in elements { if let object = element as? NSObject { visit(object) } }
            } else {
                let count = object.accessibilityElementCount()
                if count > 0 && count < 512 {
                    for index in 0..<count {
                        if let element = object.accessibilityElement(at: index) as? NSObject { visit(element) }
                    }
                }
            }
        }
        visit(root)
        return result
    }

    private func visibleGuideChannel(in window: UIWindow, viewport: UIScrollView) -> String? {
        let visible = viewport.convert(viewport.bounds, to: window)
        return guideAccessibilityObjects(in: window).compactMap { element -> (String, CGRect)? in
            guard let label = element.accessibilityLabel,
                  label.range(of: #"^\d+ Channel \d+$"#, options: .regularExpression) != nil else { return nil }
            let frame = window.convert(element.accessibilityFrame, from: nil)
            let intersection = frame.intersection(visible)
            guard frame.height > 0, !intersection.isNull,
                  intersection.height > min(20, frame.height / 2) else { return nil }
            return (label, frame)
        }.sorted { $0.1.minY < $1.1.minY }.first?.0
    }

    private func attachGuide(_ window: UIWindow, phase: String) {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let image = UIGraphicsImageRenderer(size: window.bounds.size, format: format).image {
            window.layer.render(in: $0.cgContext)
        }
        let screenshot = XCTAttachment(image: image)
        screenshot.name = "Populated guide " + phase
        screenshot.lifetime = .keepAlways
        add(screenshot)
        if let scrolls = guideScrollViews(in: window) {
            let geometry = XCTAttachment(string:
                "horizontal=\(scrolls.horizontal.contentOffset) vertical=\(scrolls.vertical.contentOffset) visibleChannel=\(visibleGuideChannel(in: window, viewport: scrolls.vertical) ?? "none")")
            geometry.name = "Guide geometry " + phase
            geometry.lifetime = .keepAlways
            add(geometry)
        }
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
private final class PopulatedGuideResponses: @unchecked Sendable {
    private let populated: XCTestExpectation
    private let refreshing: XCTestExpectation
    private var programmeRequests = 0
    private var pendingRefresh: (() -> Void)?

    init(populated: XCTestExpectation, refreshing: XCTestExpectation) {
        self.populated = populated
        self.refreshing = refreshing
    }

    func releaseRefresh() {
        let complete = pendingRefresh
        pendingRefresh = nil
        complete?()
    }

    func respond(_ request: NativePlaybackHTTP.Request, complete: @escaping (NativePlaybackHTTP.Response) -> Void) -> Bool {
        if LiveTVLifecycleTests.isChannelRequest(request) {
            let offset = LiveTVLifecycleTests.offset(request)
            complete(LiveTVLifecycleTests.channels(start: offset, count: max(0, 24 - offset), total: 24))
            return true
        }
        guard request.path.lowercased().hasPrefix("/livetv/programs") else { return false }
        let query = URLComponents(string: "http://fixture" + request.path)?.queryItems ?? []
        func value(_ name: String) -> String? {
            query.first { $0.name.lowercased() == name }?.value
        }
        guard let requestedStart = value("minenddate"),
              let start = try? Date.ISO8601FormatStyle().parse(requestedStart),
              let channels = value("channelids")?.split(separator: ","),
              !channels.isEmpty else {
            complete(.init(bytes: Data(), status: "400 Invalid guide fixture request"))
            return true
        }
        let programmes: [[String: Any]] = channels.flatMap { channel in
            (0..<4).map { slot in
                ["Id": "\(channel)-programme-\(slot)", "ChannelId": String(channel),
                 "Name": "Fixture programme \(slot) for \(channel)",
                 "StartDate": start.addingTimeInterval(Double(slot) * 1800).ISO8601Format(),
                 "EndDate": start.addingTimeInterval(Double(slot + 1) * 1800).ISO8601Format()]
            }
        }
        let response = NativePlaybackHTTP.Response(bytes: try! JSONSerialization.data(
            withJSONObject: ["Items": programmes, "TotalRecordCount": programmes.count]))
        programmeRequests += 1
        if programmeRequests == 1 {
            complete(response)
            populated.fulfill()
        } else if programmeRequests == 2 {
            pendingRefresh = { complete(response) }
            refreshing.fulfill()
        } else {
            complete(response)
        }
        return true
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

final class ConnectedGuideProgramTests: XCTestCase {
    func testMergesValidInlineAiringWithUpcomingRegionalListings() {
        let compact = "aaaaaaaaaaaa4aaa8aaaaaaaaaaaaaaa"
        let formatted = "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA"
        let current = LiveProgram(Id: "now", Name: "Current", ChannelId: formatted,
                                  StartDate: "2026-12-04T10:00:00.0000000Z", EndDate: "2026-12-04T10:30:00Z")
        let next = LiveProgram(Id: "next", Name: "Next", ChannelId: compact,
                               StartDate: "2026-12-04T11:00:00Z", EndDate: "2026-12-04T12:00:00Z")
        var channel = MediaItem(Id: compact, CurrentProgram: current)
        XCTAssertEqual(MediaItem.identityKey(compact), MediaItem.identityKey(formatted))
        XCTAssertEqual(LiveProgram.schedule(for: channel, listings: []), [current])
        XCTAssertEqual(LiveProgram.schedule(for: channel, listings: [next]), [current, next])
        XCTAssertEqual(LiveProgram.schedule(for: channel, listings: [current, next]), [current, next])
        var corrected = current
        corrected.Id = "new-id"
        corrected.EndDate = "2026-12-04T10:20:00Z"
        XCTAssertEqual(LiveProgram.schedule(for: channel, listings: [corrected]), [corrected])
        channel.CurrentProgram?.ChannelId = "wrong-channel"
        XCTAssertEqual(LiveProgram.schedule(for: channel, listings: [next]), [next])
        channel.CurrentProgram?.ChannelId = nil
        channel.CurrentProgram?.StartDate = "missing"
        XCTAssertTrue(LiveProgram.schedule(for: channel, listings: []).isEmpty)
    }
}
