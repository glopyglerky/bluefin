import XCTest
import AVFoundation
import SwiftUI
import Combine
import CryptoKit
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

/// Run serially in the app-hosted BluefinTests scheme with the parent's final Rust archive.
/// These are synthetic-server native checks; they do not qualify a production server or audio route.
@MainActor final class NativePlaybackTests: XCTestCase {
    private var root: URL!
    private var files: NativePlaybackFixtures.Files!
    private var api: NativePlaybackHTTP!
    private var session: AccountSession!
    private var plans: [PlaybackPlan] = []
    private var cachedItems: Set<String> = []
    private var availableBefore: Int64 = 0
    private struct Page: Decodable { let Items: [OfflineRecord] }

    override func setUp() async throws {
        try await super.setUp()
        let fm = FileManager.default
        availableBefore = availableBytes()
        root = fm.temporaryDirectory.appendingPathComponent("BluefinNativeAcceptance-\(UUID().uuidString)", isDirectory: true)
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        root = root.resolvingSymlinksInPath()
        #if os(iOS)
        try fm.setAttributes([.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication], ofItemAtPath: root.path)
        #endif
        var values = URLResourceValues(); values.isExcludedFromBackup = true
        try root.setResourceValues(values)
        files = try await NativePlaybackFixtures.generate(in: root)
        for url in [files.video, files.audio] {
            let bytes = try Data(contentsOf: url)
            print("Native fixture \(url.lastPathComponent): \(bytes.count) bytes SHA256 \(SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined())")
        }
        api = try NativePlaybackHTTP(files: files); try await api.start()
        session = AccountSession(server: api.origin, token: api.token, userId: "native-user",
                                 username: "Synthetic XCTest", deviceId: "native-xctest", allowHttp: true)
    }

    override func tearDown() async throws {
        var cleanupFailure: Error?
        if let session {
            for plan in plans {
                do { try await RustBridge.cleanupPlaybackPlan(plan, session: session) }
                catch { cleanupFailure = cleanupFailure ?? error }
            }
            if let root {
                for id in cachedItems {
                    do { try await RustBridge.notify("downloadRemove", session: session,
                        fields: ["cacheRoot": root.path, "itemId": id]) }
                    catch { cleanupFailure = cleanupFailure ?? error }
                }
            }
        }
        if let api { await api.stop() }
        if let root, FileManager.default.fileExists(atPath: root.path) {
            do { try FileManager.default.removeItem(at: root) }
            catch { cleanupFailure = cleanupFailure ?? error }
            XCTAssertFalse(FileManager.default.fileExists(atPath: root.path), "Owned test root survived cleanup")
        }
        print("Native test available bytes before=\(availableBefore) after=\(availableBytes()); volume-wide delta includes concurrent owners")
        plans = []; cachedItems = []; api = nil; session = nil; files = nil; root = nil
        try await super.tearDown()
        if let cleanupFailure { throw cleanupFailure }
    }

    func testListeningAdmissionDrainsPrefetchHoldsEOSAndRestoresTheLocalQueue() async throws {
        let a = MediaItem(Id: UUID().uuidString.lowercased(), Name: "Local first", Type: "Audio")
        let b = MediaItem(Id: UUID().uuidString.lowercased(), Name: "Held local next", Type: "Audio")
        let shared = UUID()
        let server = try NativePlaybackHTTP(files: files)
        let held = expectation(description: "The local prefetch plan is in flight")
        server.holdPlaybackInfoFor = b.Id
        server.onHeldPlaybackInfo = { held.fulfill() }
        try await server.start()
        var account = try XCTUnwrap(session)
        account.server = server.origin
        let queueKey = "bluefin.queue." + SHA256.hash(data: Data((account.server + "\u{0}" + account.userId).utf8))
            .map { String(format: "%02x", $0) }.joined()
        let previousSavedQueue = UserDefaults.standard.data(forKey: queueKey)
        defer {
            if let previousSavedQueue { UserDefaults.standard.set(previousSavedQueue, forKey: queueKey) }
            else { UserDefaults.standard.removeObject(forKey: queueKey) }
        }
        let store = LibraryStore()
        store.session = account
        let fixture = NativeListeningFixture(item: shared)
        let rooms = fixture.rooms(store)
        var following: Task<Void, Never>?
        do {
            await store.playMusic([a, b])
            let local = try XCTUnwrap(store.playback, store.error ?? "No local player")
            await fulfillment(of: [held], timeout: 5)
            local.player.pause()
            let saved = try XCTUnwrap(UserDefaults.standard.data(forKey: queueKey))
            await rooms.join(fixture.group)
            XCTAssertTrue(local.isStopped)
            let started = expectation(description: "Room follow entered its retained teardown wait")
            following = Task { started.fulfill(); await rooms.refreshNow() }
            await fulfillment(of: [started], timeout: 5)
            // The old plan cannot finish until this test releases it. Yield to
            // the real store/host path, then verify no successor was allocated.
            for _ in 0..<10 { await Task.yield() }
            let pendingRequests = await server.requests()
            XCTAssertFalse(pendingRequests.contains { $0.path.hasPrefix("/Items/\(shared.uuidString.lowercased())/PlaybackInfo") })
            XCTAssertNil(store.playback)
            await server.releaseHeldPlaybackInfo()
            await following?.value
            let player = try XCTUnwrap(store.playback, rooms.failure ?? store.error ?? "No listening player")
            XCTAssertTrue(rooms.joined)
            XCTAssertTrue(rooms.listening)
            XCTAssertNotNil(player.roomControlID)
            XCTAssertEqual(NativeRoomID.parse(player.item.Id), shared)
            let queue = try XCTUnwrap(player.player as? AVQueuePlayer)
            XCTAssertEqual(queue.items().count, 1)
            XCTAssertEqual(player.player.actionAtItemEnd, .pause)
            XCTAssertEqual(store.musicQueue.map { NativeRoomID.parse($0.Id) }, [shared])
            XCTAssertEqual(UserDefaults.standard.data(forKey: queueKey), saved,
                           "A joined room must not overwrite the saved local queue")

            player.setNextMusicCandidate(b, session: account)
            let endedItem = try XCTUnwrap(queue.currentItem)
            NotificationCenter.default.post(name: .AVPlayerItemDidPlayToEndTime, object: endedItem)
            for _ in 0..<100 {
                if player.roomObservation.ended { break }
                try await Task.sleep(nanoseconds: 10_000_000)
            }
            XCTAssertTrue(player.roomObservation.ended)
            XCTAssertFalse(player.isStopped, "Only the room may consume this playback turn")
            XCTAssertTrue(store.playback === player)
            XCTAssertEqual(queue.items().count, 1)
            let requests = await server.requests()
            XCTAssertEqual(requests.filter { $0.path.hasPrefix("/Items/\(b.Id)/PlaybackInfo") }.count, 1,
                           "Room playback must not re-prefetch the local successor")
            XCTAssertNil(player.preloadingFailure)
            await rooms.leave()
            try await store.drainRoomPlayback()
            XCTAssertNil(store.playback, "Leaving must not auto-resume the saved queue")
            XCTAssertEqual(store.musicQueue.map(\.Id), [a.Id, b.Id])
            XCTAssertEqual(store.musicIndex, 0)
            XCTAssertEqual(UserDefaults.standard.data(forKey: queueKey), saved)
        } catch {
            await server.releaseHeldPlaybackInfo()
            await following?.value
            await rooms.leave()
            store.dismissPlayback()
            try? await store.drainRoomPlayback()
            await server.stop()
            throw error
        }
        await server.stop()
    }

    func testOrdinaryMusicStillAdvancesDuplicateEntriesThroughItsPreparedNativeQueue() async throws {
        let a = MediaItem(Id: UUID().uuidString.lowercased(), Name: "Repeated local track", Type: "Audio")
        let b = MediaItem(Id: UUID().uuidString.lowercased(), Name: "Local tail", Type: "Audio")
        let account = try XCTUnwrap(session)
        let queueKey = "bluefin.queue." + SHA256.hash(data: Data((account.server + "\u{0}" + account.userId).utf8))
            .map { String(format: "%02x", $0) }.joined()
        let previousSavedQueue = UserDefaults.standard.data(forKey: queueKey)
        defer {
            if let previousSavedQueue { UserDefaults.standard.set(previousSavedQueue, forKey: queueKey) }
            else { UserDefaults.standard.removeObject(forKey: queueKey) }
        }
        let store = LibraryStore()
        store.session = account
        do {
            await store.playMusic([a, a, b])
            let player = try XCTUnwrap(store.playback, store.error ?? "No local music player")
            let queue = try XCTUnwrap(player.player as? AVQueuePlayer)
            for _ in 0..<200 {
                if queue.items().count == 2 && queue.currentItem?.status == .readyToPlay { break }
                if let failure = player.preloadingFailure { throw BluefinError.message(failure) }
                try await Task.sleep(nanoseconds: 10_000_000)
            }
            XCTAssertEqual(queue.items().count, 2)
            queue.pause()
            let first = queue.currentItem
            queue.advanceToNextItem()
            for _ in 0..<200 {
                if store.musicIndex == 1 && queue.items().count == 2 { break }
                if let failure = player.preloadingFailure { throw BluefinError.message(failure) }
                try await Task.sleep(nanoseconds: 10_000_000)
            }
            XCTAssertTrue(store.playback === player)
            XCTAssertNil(player.roomControlID)
            XCTAssertEqual(store.musicIndex, 1, "The second occurrence of the same media must remain distinct")
            XCTAssertEqual(player.item.Id, a.Id)
            XCTAssertFalse(first === queue.currentItem)
            XCTAssertEqual(queue.items().count, 2)
            queue.pause()
            queue.advanceToNextItem()
            for _ in 0..<200 {
                if store.musicIndex == 2 && player.item.Id == b.Id { break }
                try await Task.sleep(nanoseconds: 10_000_000)
            }
            XCTAssertTrue(store.playback === player)
            XCTAssertEqual(store.musicIndex, 2)
            XCTAssertEqual(player.item.Id, b.Id)
            XCTAssertEqual(store.musicQueue.map(\.Id), [a.Id, a.Id, b.Id])
        } catch {
            store.dismissPlayback()
            try? await store.drainRoomPlayback()
            throw error
        }
        store.dismissPlayback()
        try await store.drainRoomPlayback()
    }

    func testNativePresentationStartsAndResumesVideoWithoutTransportInput() async throws {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let originalWindow = scene.windows.first(where: \.isKeyWindow)
        defer { originalWindow?.makeKey() }
        for startTicks: Int64 in [0, 6_000_000] {
            let store = LibraryStore()
            store.session = session
            let item = MediaItem(Id: "video", Name: "Test video", Type: "Movie", RunTimeTicks: 30_000_000,
                                 UserData: UserData(PlaybackPositionTicks: startTicks))
            await store.play(item)
            let playback = try XCTUnwrap(store.playback, store.error ?? "No player")
            let window = UIWindow(windowScene: scene)
            do {
                let start = Double(startTicks) / 10_000_000
                try await waitForPlayback(playback) {
                    playback.player.currentItem?.status == .readyToPlay &&
                        playback.player.currentTime().seconds >= start - 0.01
                }
                XCTAssertEqual(playback.player.rate, 0, "Video should wait for its native presentation")
                #if os(tvOS)
                let host = UIHostingController(rootView: PlaybackScreen(playback: playback).environmentObject(store))
                #else
                let host = UIHostingController(rootView: NativeVideoPresentation(playback: playback) { _ in })
                #endif
                window.rootViewController = host
                window.makeKeyAndVisible()
                try await waitForPlayback(playback) {
                    playback.player.timeControlStatus == .playing && playback.player.currentTime().seconds > start + 0.1
                }
                playback.player.pause() // The native transport acts on AVPlayer directly.
                playback.videoPresentationDidAppear()
                XCTAssertEqual(playback.player.rate, 0, "A second appearance must preserve a user pause")
            } catch {
                window.isHidden = true
                try await playback.stop().value
                throw error
            }
            window.isHidden = true
            try await playback.stop().value
        }
    }

    func testVideoPauseBeforeReadinessCancelsAutoplay() async throws {
        let item = MediaItem(Id: "video", Name: "Paused launch", Type: "Movie", RunTimeTicks: 30_000_000)
        let playback = try PlaybackController(item: item, url: files.video, plan: nil, session: nil,
                                              localStartTicks: 6_000_000)
        // No actor suspension between construction, presentation and cancellation.
        playback.videoPresentationDidAppear()
        playback.pause()
        do {
            try await waitForPlayback(playback) {
                playback.player.currentItem?.status == .readyToPlay && playback.player.currentTime().seconds >= 0.59
            }
            XCTAssertEqual(playback.player.rate, 0)
            playback.resume()
            try await waitForPlayback(playback) {
                playback.player.timeControlStatus == .playing && playback.player.currentTime().seconds > 0.7
            }
        } catch {
            try await playback.stop().value
            throw error
        }
        try await playback.stop().value
    }

    private func waitForPlayback(_ playback: PlaybackController, until condition: () -> Bool) async throws {
        let deadline = ProcessInfo.processInfo.systemUptime + 10
        while !condition() {
            if let failure = playback.failure { throw BluefinError.message(failure) }
            guard ProcessInfo.processInfo.systemUptime < deadline else {
                throw BluefinError.message("Timed out waiting for the native video player (rate \(playback.player.rate), position \(playback.player.currentTime().seconds)).")
            }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
    }

    func testResumeAndTimedSkipUseServerMarkers() async throws {
        let store = LibraryStore()
        store.session = session
        let video = MediaItem(Id: "video", Name: "Original marked video", Type: "Movie",
                              RunTimeTicks: 30_000_000, UserData: UserData(PlaybackPositionTicks: 6_000_000))
        await store.play(video)
        let playback = try XCTUnwrap(store.playback, store.error ?? "No player")
        playback.videoPresentationDidAppear()
        do {
            for _ in 0..<100 {
                if playback.activeSkipSegment?.kind == .intro { break }
                if let failure = playback.failure { throw BluefinError.message(failure) }
                try await Task.sleep(nanoseconds: 15_000_000)
            }
            let skip = try XCTUnwrap(playback.activeSkipSegment)
            XCTAssertEqual(skip.kind, .intro)
            XCTAssertGreaterThanOrEqual(playback.player.currentTime().seconds, 0.59)
            XCTAssertLessThan(playback.player.currentTime().seconds, 1.6)
            playback.skip(skip)
            for _ in 0..<30 {
                if playback.player.currentTime().seconds >= 1.59 { break }
                try await Task.sleep(nanoseconds: 10_000_000)
            }
            XCTAssertGreaterThanOrEqual(playback.player.currentTime().seconds, 1.59)
            let requests = await api.requests()
            let plan = try XCTUnwrap(requests.first { $0.path.hasPrefix("/Items/video/PlaybackInfo") })
            let body = try XCTUnwrap(JSONSerialization.jsonObject(with: plan.body) as? [String: Any])
            XCTAssertEqual(body["StartTimeTicks"] as? Int, 0)
            XCTAssertTrue(requests.contains { $0.path.hasPrefix("/MediaSegments/video?") })
        } catch {
            try await playback.stop().value
            throw error
        }
        try await playback.stop().value
    }

    func testMarkedSegmentsRespectPausedSeeksAndExactEndpoints() async throws {
        let store = LibraryStore()
        store.session = session
        let video = MediaItem(Id: "video", Type: "Movie", RunTimeTicks: 30_000_000)
        await store.play(video)
        let playback = try XCTUnwrap(store.playback, store.error ?? "No player")
        defer { playback.stop() }
        playback.videoPresentationDidAppear()
        for _ in 0..<200 {
            if !playback.skipSegments.isEmpty, playback.player.rate > 0 { break }
            if let failure = playback.failure { throw BluefinError.message(failure) }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        playback.pause()
        XCTAssertEqual(playback.skipSegments.compactMap(\.kind), [.intro, .recap, .commercial, .outro])
        let intro = try XCTUnwrap(playback.skipSegments.first)
        for (marker, next) in zip(playback.skipSegments, playback.skipSegments.dropFirst()) {
            playback.jumpToEnd(of: marker)
            for _ in 0..<100 {
                if playback.activeSkipSegment == next { break }
                try await Task.sleep(nanoseconds: 10_000_000)
            }
            XCTAssertEqual(playback.activeSkipSegment, next)
            XCTAssertEqual(playback.player.currentTime().seconds, Double(marker.end) / 10_000_000, accuracy: 0.04)
            XCTAssertEqual(playback.player.rate, 0)
        }
        let credits = try XCTUnwrap(playback.activeSkipSegment)
        playback.skip(intro)
        XCTAssertEqual(playback.activeSkipSegment, credits, "An expired skip button cannot seek a different segment")
        playback.skip(credits)
        for _ in 0..<100 {
            if playback.player.currentTime().seconds >= 2.49 { break }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertNil(playback.activeSkipSegment)
        XCTAssertEqual(playback.player.currentTime().seconds, 2.5, accuracy: 0.04)
    }

    func testLocalChaptersRequireRecognizedNamesAndRealBoundaries() {
        var item = MediaItem(Id: "local", Type: "Movie", RunTimeTicks: 50_000_000, Chapters: [
            .init(Name: "Movie", StartPositionTicks: 20_000_000),
            .init(Name: "Opening titles", StartPositionTicks: 8_000_000),
            .init(Name: "End credits", StartPositionTicks: 45_000_000),
            .init(Name: "Recap", StartPositionTicks: 0)
        ])
        let markers = MediaSkipSegment.chapterMarkers(for: item)
        XCTAssertEqual(markers.compactMap(\.kind), [.recap, .intro, .outro])
        XCTAssertEqual(markers.map(\.end), [8_000_000, 20_000_000, 50_000_000])
        item.Chapters = [.init(Name: "Opening titles", StartPositionTicks: 0)]
        XCTAssertTrue(MediaSkipSegment.chapterMarkers(for: item).isEmpty)
        item.Chapters = [.init(Name: "Credits scene", StartPositionTicks: 0)]
        XCTAssertTrue(MediaSkipSegment.chapterMarkers(for: item).isEmpty)
    }

    func testCommittedHomeShelvesAppearIndependently() async throws {
        let server = try NativePlaybackHTTP(files: files)
        let item = ["Id": "video", "Name": "Original fixture", "Type": "Movie"]
        let payload = try JSONSerialization.data(withJSONObject: ["Items": [item]])
        let queue = server.queue
        server.intercept = { request, respond in
            let path = request.path.components(separatedBy: "?")[0]
            let delay: Double
            switch path {
            case "/Users/native-user/Items/Resume": delay = 0.06
            case "/Users/native-user/Items/Latest": delay = 0.16
            case "/Shows/NextUp": delay = 0.34
            case "/Users/native-user/Views": delay = 0.42
            default: return false
            }
            queue.asyncAfter(deadline: .now() + delay) { respond(.init(bytes: payload)) }
            return true
        }
        try await server.start()
        var testSession = try XCTUnwrap(session)
        testSession.server = server.origin
        for _ in 0..<3 {
            let legacyStart = ProcessInfo.processInfo.systemUptime
            async let legacyCollections: ItemPage = RustBridge.call("libraries", session: testSession)
            async let legacyHome: HomePage = RustBridge.call("home", session: testSession)
            let (collections, home) = try await (legacyCollections, legacyHome)
            let legacy = ProcessInfo.processInfo.systemUptime - legacyStart
            XCTAssertEqual(home.resume.first?.Id, "video")
            XCTAssertEqual(collections.Items.first?.Id, "video")

            let store = LibraryStore()
            store.session = testSession
            let revisedStart = ProcessInfo.processInfo.systemUptime
            var ready: Double?
            let observer = store.$home.sink { value in
                if !value.resume.isEmpty, ready == nil { ready = ProcessInfo.processInfo.systemUptime - revisedStart }
            }
            await store.refresh()
            observer.cancel()
            XCTAssertNil(store.libraryProblem)
            for shelf in [store.home.resume, store.home.latest, store.home.nextUp, store.libraries] {
                XCTAssertEqual(shelf.first?.Id, "video")
            }
            let first = try XCTUnwrap(ready)
            XCTAssertLessThan(first, legacy)
            print("SHELF_TIMING baseline_ms=\(Int(legacy * 1_000)) first_ms=\(Int(first * 1_000)) complete_ms=\(Int((ProcessInfo.processInfo.systemUptime - revisedStart) * 1_000))")
        }
        await server.stop()
    }

    func testAccountOptionsDistinguishDisabledFromUnavailable() async throws {
        let server = try NativePlaybackHTTP(files: files)
        let prefixes = ["enabled", "blocked", "legacy", "off"]
        server.publicPaths = Set(prefixes.flatMap {
            ["/\($0)/Bluefin/Accounts/Options", "/\($0)/QuickConnect/Enabled"]
        })
        server.intercept = { request, respond in
            switch request.path {
            case "/enabled/Bluefin/Accounts/Options":
                respond(.init(bytes: Data(#"{"allowSignups":true,"passkeys":true,"quickConnect":true}"#.utf8)))
            case "/off/Bluefin/Accounts/Options":
                respond(.init(bytes: Data(#"{"allowSignups":false,"passkeys":true,"quickConnect":false}"#.utf8)))
            case "/blocked/Bluefin/Accounts/Options":
                respond(.init(bytes: Data(), status: "401 Unauthorized"))
            case "/legacy/Bluefin/Accounts/Options":
                respond(.init(bytes: Data(), status: "404 Not Found"))
            case "/legacy/QuickConnect/Enabled", "/blocked/QuickConnect/Enabled":
                respond(.init(bytes: Data("true".utf8)))
            default:
                return false
            }
            return true
        }
        try await server.start()
        var results: [AccountOptionsDiscovery] = []
        for prefix in prefixes {
            let http = AccountHTTP(server: server.origin + "/" + prefix, device: "native-fixture", allowHttp: true)
            results.append(await http.discoverOptions())
        }
        XCTAssertEqual(results.map(\.discoveryFailed), [false, true, false, false])
        XCTAssertEqual(results.map(\.choices.allowSignups), [true, false, false, false])
        XCTAssertEqual(results.map(\.choices.passkeys), [true, false, false, true])
        XCTAssertEqual(results.map(\.choices.quickConnect), [true, true, true, false])
        await server.stop()
    }

    func testInheritedArtworkLoadsOnceForConcurrentConsumers() async throws {
        let server = try NativePlaybackHTTP(files: files)
        let png = try XCTUnwrap(UIGraphicsImageRenderer(size: CGSize(width: 160, height: 90)).image {
            UIColor.blue.setFill()
            $0.fill(CGRect(x: 0, y: 0, width: 160, height: 90))
        }.pngData())
        let queue = server.queue
        server.intercept = { request, respond in
            guard request.path.hasPrefix("/Items/series/Images/Backdrop/0?") else { return false }
            queue.asyncAfter(deadline: .now() + 0.08) { respond(.init(bytes: png, type: "image/png")) }
            return true
        }
        try await server.start()
        var fixtureSession = try XCTUnwrap(session)
        fixtureSession.server = server.origin
        let item = MediaItem(Id: "episode", Type: "Episode", ParentBackdropItemId: "series",
                             ParentBackdropImageTags: ["native-v1"])
        async let hero = Artwork.nativeImage(for: item, session: fixtureSession, backdrop: true)
        async let detail = Artwork.nativeImage(for: item, session: fixtureSession, backdrop: true)
        let (heroImage, detailImage) = await (hero, detail)
        XCTAssertNotNil(heroImage)
        XCTAssertNotNil(detailImage)
        let again = await Artwork.nativeImage(for: item, session: fixtureSession, backdrop: true)
        XCTAssertNotNil(again)
        let requests = await server.requests()
        XCTAssertEqual(requests.count, 1)
        XCTAssertTrue(requests.first?.path.hasPrefix("/Items/series/Images/Backdrop/0?") == true)
        await server.stop()
    }

    func testArtworkRecoversFromTemporaryFailureWithoutSecondCaller() async throws {
        for status in ["408 Request Timeout", "502 Bad Gateway", "503 Unavailable", "504 Gateway Timeout"] {
            let png = try XCTUnwrap(UIGraphicsImageRenderer(size: CGSize(width: 160, height: 90)).image {
                UIColor.blue.setFill()
                $0.fill(CGRect(x: 0, y: 0, width: 160, height: 90))
            }.pngData())
            Artwork.clearCache()
            defer { Artwork.clearCache() }
            let server = try NativePlaybackHTTP(files: files)
            // The interceptor is called only on the fixture's serial queue.
            var attempts = 0
            server.intercept = { request, respond in
                guard request.path.hasPrefix("/Items/retry-album/Images/Primary?") else { return false }
                attempts += 1
                if attempts == 1 { respond(.init(bytes: Data(), status: status)) }
                else { respond(.init(bytes: png, type: "image/png")) }
                return true
            }
            var fixtureSession = try XCTUnwrap(session)
            try await server.start()
            fixtureSession.server = server.origin
            let item = MediaItem(Id: "retry-song", Type: "Audio", AlbumId: "retry-album", AlbumPrimaryImageTag: "retry-v1")
            let image = await Artwork.nativeImage(for: item, session: fixtureSession)
            XCTAssertNotNil(image, "One production call must recover while the card stays visible")
            let requests = await server.requests()
            XCTAssertEqual(requests.count, 2)
            XCTAssertTrue(requests.allSatisfy { $0.path.hasPrefix("/Items/retry-album/Images/Primary?") })
            let cached = await Artwork.nativeImage(for: item, session: fixtureSession)
            XCTAssertNotNil(cached)
            let afterCache = await server.requests()
            XCTAssertEqual(afterCache.count, 2)
            await server.stop()
        }
    }

    func testArtworkFailureRetryIsBounded() async throws {
        Artwork.clearCache()
        defer { Artwork.clearCache() }
        let server = try NativePlaybackHTTP(files: files)
        server.intercept = { request, respond in
            guard request.path.hasPrefix("/Items/unavailable/Images/Primary?") else { return false }
            respond(.init(bytes: Data(), status: "503 Unavailable"))
            return true
        }
        var fixtureSession = try XCTUnwrap(session)
        try await server.start()
        fixtureSession.server = server.origin
        let image = await Artwork.nativeImage(for: MediaItem(Id: "unavailable", Type: "Audio", ImageTags: ["Primary": "v1"]), session: fixtureSession)
        XCTAssertNil(image)
        let requests = await server.requests()
        XCTAssertEqual(requests.count, 2, "A confirmed service failure gets at most one retry")
        await server.stop()
    }

    func testCancelledArtworkWaitDoesNotRetry() async throws {
        Artwork.clearCache()
        defer { Artwork.clearCache() }
        let server = try NativePlaybackHTTP(files: files)
        let failed = expectation(description: "Initial image failure")
        server.intercept = { request, respond in
            guard request.path.hasPrefix("/Items/cancelled-art/Images/Primary?") else { return false }
            respond(.init(bytes: Data(), status: "503 Unavailable"))
            failed.fulfill()
            return true
        }
        var fixtureSession = try XCTUnwrap(session)
        try await server.start()
        fixtureSession.server = server.origin
        let requestSession = fixtureSession
        let pending = Task { await Artwork.nativeImage(for: MediaItem(Id: "cancelled-art", Type: "Audio", ImageTags: ["Primary": "v1"]), session: requestSession) }
        await fulfillment(of: [failed], timeout: 5)
        pending.cancel()
        let image = await pending.value
        XCTAssertNil(image)
        let requests = await server.requests()
        XCTAssertEqual(requests.count, 1)
        await server.stop()
    }

    func testClearedAccountArtworkWaitDoesNotRetry() async throws {
        Artwork.clearCache()
        defer { Artwork.clearCache() }
        let server = try NativePlaybackHTTP(files: files)
        let failed = expectation(description: "Initial image failure")
        server.intercept = { request, respond in
            guard request.path.hasPrefix("/Items/retired-art/Images/Primary?") else { return false }
            respond(.init(bytes: Data(), status: "503 Unavailable"))
            failed.fulfill()
            return true
        }
        var fixtureSession = try XCTUnwrap(session)
        try await server.start()
        fixtureSession.server = server.origin
        let requestSession = fixtureSession
        let pending = Task { await Artwork.nativeImage(for: MediaItem(Id: "retired-art", Type: "Audio", ImageTags: ["Primary": "v1"]), session: requestSession) }
        await fulfillment(of: [failed], timeout: 5)
        Artwork.clearCache()
        let image = await pending.value
        XCTAssertNil(image)
        let requests = await server.requests()
        XCTAssertEqual(requests.count, 1)
        await server.stop()
    }

    func testArtworkTerminalResponsesDoNotRetry() async throws {
        // Include untagged missing art, denial, invalid MIME, decode failure and oversize.
        let cases: [(String, String, Data)] = [
            ("401 Unauthorized", "image/png", Data()),
            ("403 Forbidden", "image/png", Data()),
            ("404 Not Found", "image/png", Data()),
            ("410 Gone", "image/png", Data()),
            ("429 Too Many Requests", "image/png", Data()),
            ("500 Internal Server Error", "image/png", Data()),
            ("501 Not Implemented", "image/png", Data()),
            ("200 OK", "text/html", Data("not an image".utf8)),
            ("200 OK", "image/png", Data("invalid PNG".utf8)),
            ("200 OK", "image/png", Data(repeating: 0, count: 8 * 1024 * 1024 + 1))
        ]
        for (index, entry) in cases.enumerated() {
            Artwork.clearCache()
            let server = try NativePlaybackHTTP(files: files)
            server.intercept = { _, respond in
                respond(.init(bytes: entry.2, status: entry.0, type: entry.1)); return true
            }
            try await server.start()
            var fixtureSession = try XCTUnwrap(session)
            fixtureSession.server = server.origin
            let image = await Artwork.nativeImage(for: MediaItem(Id: "terminal-\(index)", Type: "Audio"), session: fixtureSession)
            XCTAssertNil(image, entry.0)
            let requests = await server.requests()
            XCTAssertEqual(requests.count, 1, entry.0)
            await server.stop()
        }
        Artwork.clearCache()
    }

    func testArtworkMissingUsesDistinctFallbackButDenialStops() async throws {
        let png = try XCTUnwrap(UIGraphicsImageRenderer(size: CGSize(width: 16, height: 16)).image {
            UIColor.blue.setFill(); $0.fill(CGRect(x: 0, y: 0, width: 16, height: 16))
        }.pngData())
        for status in ["404 Not Found", "403 Forbidden"] {
            Artwork.clearCache()
            let server = try NativePlaybackHTTP(files: files)
            server.intercept = { request, respond in
                if request.path.hasPrefix("/Items/song/Images/") {
                    respond(.init(bytes: Data(), status: status))
                } else { respond(.init(bytes: png, type: "image/png")) }
                return true
            }
            try await server.start()
            var fixtureSession = try XCTUnwrap(session)
            fixtureSession.server = server.origin
            let item = MediaItem(Id: "song", Type: "Audio", ImageTags: ["Primary": "v1"],
                                 AlbumId: "album", AlbumPrimaryImageTag: "album-v1")
            let image = await Artwork.nativeImage(for: item, session: fixtureSession)
            let requests = await server.requests()
            if status.hasPrefix("404") {
                XCTAssertNotNil(image)
                XCTAssertEqual(requests.count, 2)
                XCTAssertTrue(requests.last?.path.hasPrefix("/Items/album/Images/") == true)
            } else {
                XCTAssertNil(image)
                XCTAssertEqual(requests.count, 1)
            }
            await server.stop()
        }
        Artwork.clearCache()
    }

    func testArtworkRetryAfterSkipsRetry() async throws {
        for value in ["120", "Wed, 09 Dec 2026 00:00:00 GMT", "invalid", "0"] {
            Artwork.clearCache()
            let server = try NativePlaybackHTTP(files: files)
            server.intercept = { _, respond in
                respond(.init(bytes: Data(), status: "503 Unavailable", extra: "Retry-After: \(value)\r\n")); return true
            }
            try await server.start()
            var fixtureSession = try XCTUnwrap(session)
            fixtureSession.server = server.origin
            let image = await Artwork.nativeImage(for: MediaItem(Id: "backoff", Type: "Audio"), session: fixtureSession)
            XCTAssertNil(image)
            let requests = await server.requests()
            XCTAssertEqual(requests.count, 1, value)
            await server.stop()
        }
        Artwork.clearCache()
    }

    func testArtworkPrefetchDoesNotRetry() async throws {
        Artwork.clearCache()
        defer { Artwork.clearCache() }
        let server = try NativePlaybackHTTP(files: files)
        server.intercept = { _, respond in
            respond(.init(bytes: Data(), status: "503 Unavailable")); return true
        }
        try await server.start()
        var fixtureSession = try XCTUnwrap(session)
        fixtureSession.server = server.origin
        await Artwork.prefetch(items: [MediaItem(Id: "prefetch", Type: "Audio")], session: fixtureSession)
        let requests = await server.requests()
        XCTAssertEqual(requests.count, 1)
        await server.stop()
    }

    func testArtworkConcurrentConsumersShareRetryAndSurviveOneCancellation() async throws {
        for cancelFirst in [false, true] {
            Artwork.clearCache()
            defer { Artwork.clearCache() }
            let png = try XCTUnwrap(UIGraphicsImageRenderer(size: CGSize(width: 16, height: 16)).image {
                UIColor.blue.setFill(); $0.fill(CGRect(x: 0, y: 0, width: 16, height: 16))
            }.pngData())
            let server = try NativePlaybackHTTP(files: files)
            let failed = expectation(description: "Shared initial failure")
            let queue = server.queue
            var attempts = 0
            server.intercept = { _, respond in
                attempts += 1
                if attempts == 1 {
                    // Both callers have time to attach before failure.
                    queue.asyncAfter(deadline: .now() + 0.1) {
                        respond(.init(bytes: Data(), status: "503 Unavailable")); failed.fulfill()
                    }
                } else { respond(.init(bytes: png, type: "image/png")) }
                return true
            }
            try await server.start()
            var fixtureSession = try XCTUnwrap(session)
            fixtureSession.server = server.origin
            let requestSession = fixtureSession
            let item = MediaItem(Id: "shared-retry", Type: "Audio", ImageTags: ["Primary": "v1"])
            let first = Task { await Artwork.nativeImage(for: item, session: requestSession) }
            let second = Task { await Artwork.nativeImage(for: item, session: requestSession) }
            await fulfillment(of: [failed], timeout: 5)
            if cancelFirst { first.cancel() }
            let cancelled = await first.value
            let retained = await second.value
            if cancelFirst { XCTAssertNil(cancelled) } else { XCTAssertNotNil(cancelled) }
            XCTAssertNotNil(retained)
            let requests = await server.requests()
            XCTAssertEqual(requests.count, 2)
            await server.stop()
        }
    }

    func testRustCapabilityVideoDecodesAndReleasesAcrossProxyCapacity() async throws {
        // More sequential sessions than the two-proxy bound proves slots can be reused after stop.
        for _ in 0..<3 {
            let plan: PlaybackPlan = try await RustBridge.call("playback", session: session,
                fields: ["itemId": "video", "mediaType": "Video"])
            plans.append(plan)
            let url = try XCTUnwrap(URL(string: plan.url))
            XCTAssertEqual(url.host, "127.0.0.1")
            XCTAssertNotEqual(url.port, URL(string: session.server)?.port)
            XCTAssertFalse(plan.url.contains(session.token))
            XCTAssertNotNil(plan.proxyId)
            try await checkRangeAndHead(url)
            try await report("started", plan: plan, item: "video", ticks: 0)
            try await play(url, video: true)
            try await report("progress", plan: plan, item: "video", ticks: 4_000_000)
            try await report("stopped", plan: plan, item: "video", ticks: 4_000_000)
            try await RustBridge.cleanupPlaybackPlan(plan, session: session)
            plans.removeLast()
            // Await the actual network error; a timeout does not count as a stopped listener.
            let configuration = URLSessionConfiguration.ephemeral
            configuration.timeoutIntervalForRequest = 2
            let client = URLSession(configuration: configuration)
            defer { client.invalidateAndCancel() }
            do { _ = try await client.data(from: url); XCTFail("Released capability still serves bytes") }
            catch let error as URLError { XCTAssertNotEqual(error.code, .timedOut, "Stop must close the listener") }
        }
        let requests = await api.requests()
        XCTAssertTrue(requests.contains { $0.path.hasPrefix("/Videos/video/stream.mp4") })
        let stopped = try XCTUnwrap(requests.last { $0.path == "/Sessions/Playing/Stopped" })
        let body = try XCTUnwrap(JSONSerialization.jsonObject(with: stopped.body) as? [String: Any])
        XCTAssertEqual(body["ItemId"] as? String, "video")
        XCTAssertEqual(body["PlaySessionId"] as? String, "native-session-video")
        XCTAssertEqual((body["PositionTicks"] as? NSNumber)?.int64Value, 4_000_000)
    }

    func testLosslessDirectAudioAndOfflineDownloadLocalPlaybackRemoval() async throws {
        // Validate the fixture through Apple's decoder, not a guessed container signature.
        let original = try AVAudioFile(forReading: files.audio)
        XCTAssertEqual(original.fileFormat.streamDescription.pointee.mFormatID, kAudioFormatAppleLossless)
        XCTAssertGreaterThan(original.length, 44_100)
        try await play(files.audio, video: false)
        let plan: PlaybackPlan = try await RustBridge.call("playback", session: session,
            fields: ["itemId": "audio", "mediaType": "Audio"])
        plans.append(plan)
        XCTAssertEqual(plan.playMethod, "DirectPlay")
        XCTAssertEqual(plan.source?.Container, "m4a")
        let (proxyBytes, _) = try await URLSession.shared.data(from: XCTUnwrap(URL(string: plan.url)))
        XCTAssertEqual(proxyBytes, try Data(contentsOf: files.audio), "Capability proxy changed encoded audio bytes")
        do { try await play(try XCTUnwrap(URL(string: plan.url)), video: false) }
        catch {
            let requests = await api.requests()
            let ranges = requests.map { $0.method + " " + $0.path + " range=" + ($0.headers["range"] ?? "none") }
            print("Native synthetic request ranges: \(ranges)")
            throw error
        }
        try await report("stopped", plan: plan, item: "audio", ticks: 4_000_000)
        try await RustBridge.cleanupPlaybackPlan(plan, session: session); plans.removeLast()
        cachedItems.insert("audio")
        let _: OfflineRecord = try await RustBridge.call("downloadStart", session: session,
            fields: ["cacheRoot": root.path, "itemId": "audio", "maxBytes": 1_048_576, "quotaBytes": 2_097_152])
        let record = try await completedDownload("audio")
        XCTAssertEqual(record.state, "completed", record.error ?? "No download error supplied")
        let local = try XCTUnwrap(record.localUrl.flatMap(URL.init(string:)))
        XCTAssertTrue(local.isFileURL)
        XCTAssertEqual(local.pathExtension, "m4a", "Offline media must retain its admitted native container")
        XCTAssertTrue(local.resolvingSymlinksInPath().path.hasPrefix(root.path + "/"))
        XCTAssertEqual(try Data(contentsOf: local), try Data(contentsOf: files.audio))
        var other = session!
        other.userId = "another-synthetic-user"
        let isolated: Page = try await RustBridge.call("downloads", session: other, fields: ["cacheRoot": root.path])
        XCTAssertTrue(isolated.Items.isEmpty, "Another account can see the completed download")
        // Stop the fixture server before local playback; this must work without network service.
        await api.stop()
        try await play(local, video: false)
        try await RustBridge.notify("downloadRemove", session: session, fields: ["cacheRoot": root.path, "itemId": "audio"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: local.path))
        let page: Page = try await RustBridge.call("downloads", session: session, fields: ["cacheRoot": root.path])
        XCTAssertFalse(page.Items.contains { $0.itemId == "audio" && $0.state == "completed" })
    }

    func testOfflineCancellationAndSymlinkRootRefusal() async throws {
        let began = expectation(description: "Download response body opened")
        api.onHeldDownload = { began.fulfill() }
        cachedItems.insert("cancel")
        let _: OfflineRecord = try await RustBridge.call("downloadStart", session: session,
            fields: ["cacheRoot": root.path, "itemId": "cancel", "maxBytes": 1_048_576, "quotaBytes": 2_097_152])
        await fulfillment(of: [began], timeout: 8)
        let begin = Date()
        // Core cancellation joins its worker. A stalled read has a documented 30-second ceiling.
        try await RustBridge.notify("downloadCancel", session: session, fields: ["cacheRoot": root.path, "itemId": "cancel"])
        XCTAssertLessThan(Date().timeIntervalSince(begin), 35)
        let page: Page = try await RustBridge.call("downloads", session: session, fields: ["cacheRoot": root.path])
        let record = try XCTUnwrap(page.Items.first { $0.itemId == "cancel" })
        XCTAssertEqual(record.state, "cancelled", record.error ?? "")
        XCTAssertNil(record.localUrl)
        let paths = try FileManager.default.subpathsOfDirectory(atPath: root.path)
        XCTAssertFalse(paths.contains { $0.hasSuffix("download.part") })
        let alias = root.appendingPathComponent("root-alias")
        try FileManager.default.createSymbolicLink(at: alias, withDestinationURL: root)
        do {
            let _: Page = try await RustBridge.call("downloads", session: session, fields: ["cacheRoot": alias.path])
            XCTFail("Unresolved symlink root was admitted")
        } catch { XCTAssertFalse(error.localizedDescription.isEmpty) }
    }

    private func checkRangeAndHead(_ url: URL) async throws {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 5
        let client = URLSession(configuration: configuration)
        defer { client.invalidateAndCancel() }
        var head = URLRequest(url: url); head.httpMethod = "HEAD"
        let (empty, metadata) = try await client.data(for: head)
        XCTAssertTrue(empty.isEmpty)
        XCTAssertEqual((metadata as? HTTPURLResponse)?.statusCode, 200)
        var range = URLRequest(url: url); range.setValue("bytes=0-15", forHTTPHeaderField: "Range")
        let (prefix, response) = try await client.data(for: range)
        XCTAssertEqual((response as? HTTPURLResponse)?.statusCode, 206)
        XCTAssertEqual(prefix, try Data(contentsOf: files.video).prefix(16))
        XCTAssertEqual((response as? HTTPURLResponse)?.value(forHTTPHeaderField: "Content-Range"),
                       "bytes 0-15/\(try Data(contentsOf: files.video).count)")
    }

    private func report(_ operation: String, plan: PlaybackPlan, item: String, ticks: Int64) async throws {
        try await RustBridge.notify(operation, session: session, fields: ["itemId": item,
            "mediaSourceId": plan.mediaSourceId, "playSessionId": plan.playSessionId,
            "playMethod": plan.playMethod ?? "DirectPlay", "positionTicks": ticks])
    }

    private func completedDownload(_ id: String) async throws -> OfflineRecord {
        // Bounded observation of asynchronous disk work. No fixed sleep assumes completion.
        let timer = DispatchSource.makeTimerSource(queue: .global())
        let ticks = AsyncStream<Void>(bufferingPolicy: .bufferingNewest(1)) { continuation in
            timer.setEventHandler { continuation.yield(()) }
            timer.schedule(deadline: .now(), repeating: .milliseconds(50)); timer.resume()
        }
        defer { timer.cancel() }
        let deadline = Date().addingTimeInterval(12)
        for await _ in ticks {
            let page: Page = try await RustBridge.call("downloads", session: session, fields: ["cacheRoot": root.path])
            if let record = page.Items.first(where: { $0.itemId == id }), record.state != "downloading" {
                guard record.state == "completed" else {
                    throw NativePlaybackFixtures.Failure.invalid("Download \(record.state): \(record.error ?? "no reason")")
                }
                return record
            }
            if Date() >= deadline { throw NativePlaybackFixtures.Failure.invalid("Download did not complete before deadline") }
        }
        throw NativePlaybackFixtures.Failure.invalid("Download observation ended")
    }

    private func play(_ url: URL, video: Bool) async throws {
        #if os(iOS) || os(tvOS)
        try AVAudioSession.sharedInstance().setCategory(.playback, mode: video ? .moviePlayback : .default)
        try AVAudioSession.sharedInstance().setActive(true)
        defer {
            do { try AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation) }
            catch { XCTFail("Audio session deactivation failed: \(error)") }
        }
        #endif
        let item = AVPlayerItem(url: url)
        let player = AVPlayer(playerItem: item)
        let output = AVPlayerItemVideoOutput(pixelBufferAttributes: [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA])
        if video { item.add(output) }
        let ready = expectation(description: "AVPlayerItem ready or failed: \(url.lastPathComponent)")
        var observedStatus = false; var observedTime = false; var observedFrame = false
        let observation = item.observe(\.status, options: [.initial, .new]) { item, _ in
            if item.status != .unknown && !observedStatus { observedStatus = true; ready.fulfill() }
        }
        defer {
            player.pause(); observation.invalidate()
            player.replaceCurrentItem(with: nil)
            XCTAssertNil(player.currentItem)
        }
        await fulfillment(of: [ready], timeout: 10)
        if let error = item.error {
            let events = item.errorLog()?.events.map { String($0.errorStatusCode) + ":" + ($0.errorComment ?? "") } ?? []
            print("Native media failure suffix=\(url.pathExtension), file=\(url.isFileURL), events=\(events)")
            throw error
        }
        guard item.status == .readyToPlay else { throw NativePlaybackFixtures.Failure.invalid("AVPlayer not ready: \(item.status.rawValue)") }
        let advanced = expectation(description: "AVPlayer media clock advanced beyond 350ms")
        let decoded = video ? expectation(description: "AVPlayer decoded a 160x90 frame") : nil
        let time = player.addPeriodicTimeObserver(forInterval: CMTime(value: 1, timescale: 30), queue: .main) { time in
            if time.seconds >= 0.35 && !observedTime { observedTime = true; advanced.fulfill() }
            if video && !observedFrame, let frame = output.copyPixelBuffer(forItemTime: time, itemTimeForDisplay: nil) {
                XCTAssertEqual(CVPixelBufferGetWidth(frame), 160); XCTAssertEqual(CVPixelBufferGetHeight(frame), 90)
                observedFrame = true; decoded?.fulfill()
            }
        }
        defer { player.removeTimeObserver(time) }
        player.play()
        await fulfillment(of: [advanced] + (decoded.map { [$0] } ?? []), timeout: 10)
        if let error = item.error { throw error }
        XCTAssertGreaterThan(player.currentTime().seconds, 0.35)
    }
    private func availableBytes() -> Int64 {
        let values = try? FileManager.default.attributesOfFileSystem(forPath: NSTemporaryDirectory())
        return (values?[.systemFreeSize] as? NSNumber)?.int64Value ?? -1
    }
}


// Only room transport is controlled here. NativeRoomStoreHost, LibraryStore,
// the Rust playback planner and AVQueuePlayer are the production implementations.
@MainActor private final class NativeListeningFixture {
    let group = UUID()
    let item: UUID
    private var current: NativeRoomTimeline?
    init(item: UUID) { self.item = item }
    func rooms(_ store: LibraryStore) -> NativeRoomSession {
        let entry = NativeRoomItem(itemID: item, playlistItemID: UUID())
        let timeline = NativeRoomTimeline(groupID: group, state: .waiting, item: entry,
            positionTicks: 0, anchorTime: "2026-11-28T12:00:00Z",
            queue: NativeRoomQueue(version: 1, revision: UUID(), playbackID: UUID(),
                playlist: [entry], playingItemIndex: 0, repeatMode: .off, shuffleMode: .sorted))
        let api = NativeRoomAPI(list: { _ in [] }, enter: { [self] _, _ in
            current = timeline; return timeline
        }, current: { [self] _ in current },
        clock: { _ in NativeRoomClock(received: "2026-11-28T12:00:00Z", sent: "2026-11-28T12:00:00Z") },
        control: { [self] _, request in if case .leave = request { current = nil } },
        project: { NativeRoomTarget(positionTicks: $0.positionTicks, serverNowMs: 1_796_256_000_000,
                                     paused: true, seek: $0.playerTicks != $0.positionTicks) })
        let rooms = NativeRoomSession(api: api, gate: NativeSharingGate(), automaticPolling: false)
        rooms.connect(to: store)
        return rooms
    }
}
