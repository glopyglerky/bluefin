import XCTest
import MusicKit
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

final class AppleMusicConnectionTests: XCTestCase {
    func testLateConsentCannotReconnectAfterDisconnect() throws {
        var lifetime = AppleMusicLifetime()
        let account = UUID()
        lifetime.bind(account)
        let consent = try XCTUnwrap(lifetime.begin())
        XCTAssertTrue(lifetime.accepts(consent, account: account))
        lifetime.invalidate()
        XCTAssertFalse(lifetime.accepts(consent, account: account))
        let reconnect = try XCTUnwrap(lifetime.begin())
        XCTAssertFalse(lifetime.accepts(consent, account: account))
        XCTAssertTrue(lifetime.accepts(reconnect, account: account))
    }

    func testAccountReplacementRejectsOldCatalogAndPlaybackCompletions() throws {
        var lifetime = AppleMusicLifetime()
        let oldAccount = UUID(), nextAccount = UUID()
        lifetime.bind(oldAccount)
        let pending = try XCTUnwrap(lifetime.begin())
        lifetime.bind(nextAccount)
        let next = try XCTUnwrap(lifetime.begin())
        XCTAssertFalse(lifetime.accepts(pending, account: oldAccount))
        XCTAssertFalse(lifetime.accepts(pending, account: nextAccount))
        XCTAssertFalse(lifetime.accepts(next, account: oldAccount))
        XCTAssertTrue(lifetime.accepts(next, account: nextAccount))
        XCTAssertFalse(lifetime.accepts(next, account: nil))
    }

    func testSignedOutAndReboundSameAccountDoNotReuseConsentLifetime() throws {
        var lifetime = AppleMusicLifetime()
        XCTAssertNil(lifetime.begin())
        let account = UUID()
        lifetime.bind(account)
        let pending = try XCTUnwrap(lifetime.begin())
        lifetime.bind(nil)
        XCTAssertNil(lifetime.begin())
        lifetime.bind(account)
        let next = try XCTUnwrap(lifetime.begin())
        XCTAssertFalse(lifetime.accepts(pending, account: account))
        XCTAssertTrue(lifetime.accepts(next, account: account))
    }

    func testExactOfficialURLsResolveOnlyCatalogIdentifiers() throws {
        func reference(_ value: String) throws -> AppleMusicCatalogReference? {
            AppleMusicCatalogReference(url: try XCTUnwrap(URL(string: value)))
        }
        XCTAssertEqual(try reference("https://music.apple.com/us/album/example/123?i=456&l=en"), .song("456"))
        XCTAssertEqual(try reference("https://music.apple.com/gb/song/example/456"), .song("456"))
        XCTAssertEqual(try reference("https://music.apple.com/album/123"), .album("123"))
        XCTAssertEqual(try reference("https://music.apple.com/us/playlist/example/pl.abc123"), .playlist("pl.abc123"))
    }

    func testPublicChartsKeepArtworkAndExactCatalogIdentityForTheirMarket() throws {
        let data = Data("""
        {"feed":{"country":"gb","results":[
          {"id":"41","kind":"albums","name":"Fixture Album","artistName":"Fixture Artist",
           "url":"https://music.apple.com/gb/album/fixture/41",
           "artworkUrl100":"https://is1-ssl.mzstatic.com/image/thumb/fixture/100x100bb.jpg"},
          {"id":"42","kind":"albums","name":"Wrong Record","artistName":"Fixture Artist",
           "url":"https://music.apple.com/gb/album/fixture/43"},
          {"id":"44","kind":"albums","name":"Wrong Region","artistName":"Fixture Artist",
           "url":"https://music.apple.com/us/album/fixture/44"},
          {"id":"45","kind":"songs","name":"Wrong Kind","artistName":"Fixture Artist",
           "url":"https://music.apple.com/gb/song/fixture/45"}
        ]}}
        """.utf8)
        let records = try AppleMusicChartItem.decode(data, kind: .albums, market: "GB")
        XCTAssertEqual(records.map(\.id), ["41"])
        XCTAssertEqual(records.first?.artwork?.host, "is1-ssl.mzstatic.com")
        XCTAssertThrowsError(try AppleMusicChartItem.decode(data, kind: .albums, market: "US"))
    }

    func testPurchaseLinksImpersonationAndAmbiguousIDsAreRejected() throws {
        for value in [
            "https://itunes.apple.com/us/album/example/123",
            "https://music.apple.com.evil.example/us/album/example/123",
            "https://music.apple.com@evil.example/us/album/example/123",
            "http://music.apple.com/us/album/example/123",
            "https://user@music.apple.com/us/album/example/123",
            "https://music.apple.com:443/us/album/example/123",
            "https://music.apple.com/us/album/example/123#play",
            "https://music.apple.com/us/artist/example/123",
            "https://music.apple.com/us/album/example/no-id",
            "https://music.apple.com/us/album/example/000",
            "https://music.apple.com/us/album/example/123?i=456&i=789",
            "https://music.apple.com/us/album/example/123?i=",
            "https://music.apple.com/us/playlist/example/123",
            "https://music.apple.com/us/playlist/example/pl.test?i=123"
        ] {
            XCTAssertNil(AppleMusicCatalogReference(url: try XCTUnwrap(URL(string: value))), value)
        }
    }
    @MainActor
    func testCatalogSearchAndItsContinuationsRespectEndpointLimit() async throws {
        let request = AppleMusicConnection.catalogSearchRequest(term: "Fixture search")
        XCTAssertEqual(request.term, "Fixture search")
        XCTAssertEqual(request.limit, 25)
        XCTAssertEqual(request.types.count, 4)

        var limits: [Int] = []
        let final = AppleMusicPage<MusicKit.Song>([])
        let second = AppleMusicPage<MusicKit.Song>([]) { limit in
            limits.append(limit)
            return final
        }
        let original = AppleMusicPage<MusicKit.Song>([]) { limit in
            limits.append(limit)
            return second
        }
        let search = original.limitingBatchSize(to: AppleMusicConnection.catalogSearchPageSize)
        let firstResult = try await search.nextBatch(limit: 50)
        let next = try XCTUnwrap(firstResult)
        _ = try await next.nextBatch(limit: 100)
        XCTAssertEqual(limits, [25, 25], "The search ceiling must survive every page, including a retained playback continuation.")

        limits.removeAll()
        _ = try await original.nextBatch(limit: 50)
        XCTAssertEqual(limits, [50], "Ordinary library and chart pages retain their own requested size.")
    }

    @MainActor
    func testApprovalLoadsLibraryWithoutSearchOrBluefinServer() async throws {
        guard #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) else { throw XCTSkip("Library requests require system version 16.") }
        let fixture = AppleMusicRequestFixture()
        fixture.songPage = AppleMusicPage([try fixture.song("i.first", title: "First Song")])
        let model = fixture.makeModel()
        defer { model.disconnect(); fixture.clearPreferences() }
        let stoppedBeforeApproval = fixture.stops
        model.connect()
        try await waitUntil { model.loaded && !model.loading }
        XCTAssertTrue(model.connected)
        XCTAssertTrue(model.permissionGranted)
        XCTAssertTrue(model.canPlay)
        XCTAssertEqual(model.source, .library)
        XCTAssertTrue(model.query.isEmpty)
        XCTAssertEqual(model.songs.map(\.id.rawValue), ["i.first"])
        XCTAssertEqual(Set(fixture.requests.map(\.kind)), Set(AppleMusicConnection.Kind.allCases))
        XCTAssertTrue(fixture.requests.allSatisfy { $0.term.isEmpty && $0.limit == 50 })
        XCTAssertEqual(fixture.stops, stoppedBeforeApproval, "Loading a library must not retire legitimate playback.")
        // No LibraryStore or server session was created or supplied to this model.
    }

    @MainActor
    func testReadySectionsPublishWhileAnotherMusicKitRequestIsPending() async throws {
        let fixture = AppleMusicRequestFixture()
        fixture.songPage = AppleMusicPage([try fixture.song("i.ready", title: "Ready Song")])
        fixture.blockPlaylists = true
        let model = fixture.makeModel()
        defer { model.disconnect(); fixture.clearPreferences() }

        model.connect()
        try await waitUntil { fixture.blockedPlaylists != nil && !model.loadingKinds.contains(.songs) }
        XCTAssertTrue(model.loadingKinds.contains(.playlists))
        XCTAssertTrue(model.loading)
        XCTAssertFalse(model.loaded)
        XCTAssertEqual(model.songs.map(\.id.rawValue), ["i.ready"])

        fixture.blockedPlaylists?.resume(returning: AppleMusicPage([]))
        fixture.blockedPlaylists = nil
        try await waitUntil { model.loaded && !model.loading }
        XCTAssertTrue(model.loadingKinds.isEmpty)
    }

    @MainActor
    func testEmptyLibraryPublishesCompletedEmptyStateAndVerifiedCloudStatus() async throws {
        guard #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) else { throw XCTSkip("Library requests require system version 16.") }
        let fixture = AppleMusicRequestFixture()
        fixture.access = AppleMusicAccess(canPlayCatalogContent: true, hasCloudLibraryEnabled: false)
        let model = fixture.makeModel()
        defer { model.disconnect(); fixture.clearPreferences() }
        model.connect()
        try await waitUntil { model.loaded && !model.loading }
        XCTAssertTrue(model.isEmpty)
        XCTAssertTrue(model.categoryProblems.isEmpty)
        XCTAssertNil(model.problem)
        XCTAssertTrue(model.subscriptionChecked)
        XCTAssertFalse(model.libraryEnabled)
        XCTAssertTrue(model.canPlay, "Cloud-library status does not revoke a verified catalog subscription.")
    }

    @MainActor
    func testFailedCategoryRetriesIndependentlyAndKeepsCompletedSongsAndPlayer() async throws {
        guard #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) else { throw XCTSkip("Library requests require system version 16.") }
        let fixture = AppleMusicRequestFixture()
        fixture.songPage = AppleMusicPage([try fixture.song("i.kept", title: "Kept Song")])
        fixture.failingKinds = [.albums]
        let model = fixture.makeModel()
        defer { model.disconnect(); fixture.clearPreferences() }
        model.connect()
        try await waitUntil { model.loaded && !model.loading }
        XCTAssertNotNil(model.categoryProblems[.albums])
        XCTAssertNil(model.categoryProblems[.songs])
        XCTAssertEqual(model.songs.map(\.id.rawValue), ["i.kept"])
        let priorSongRequests = fixture.requests.filter { $0.kind == .songs }.count
        let priorStops = fixture.stops
        fixture.failingKinds = []
        model.retryCategory(.albums)
        try await waitUntil { !model.loading }
        XCTAssertNil(model.categoryProblems[.albums])
        XCTAssertEqual(model.songs.map(\.id.rawValue), ["i.kept"])
        XCTAssertEqual(fixture.requests.filter { $0.kind == .songs }.count, priorSongRequests)
        XCTAssertEqual(fixture.stops, priorStops)
    }

    @MainActor
    func testPagingAndFailedRefreshKeepPriorResultsWithoutRetiringPlayback() async throws {
        guard #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) else { throw XCTSkip("Library requests require system version 16.") }
        let fixture = AppleMusicRequestFixture()
        let first = try fixture.song("i.first", title: "First Song")
        let second = try fixture.song("i.second", title: "Second Song")
        fixture.songPage = AppleMusicPage([first]) { limit in
            fixture.pageLimits.append(limit)
            return AppleMusicPage([first, second])
        }
        let model = fixture.makeModel()
        defer { model.disconnect(); fixture.clearPreferences() }
        model.connect()
        try await waitUntil { model.loaded && !model.loading }
        XCTAssertTrue(model.hasMore(.songs))
        let priorStops = fixture.stops
        model.loadMore(.songs)
        try await waitUntil { !model.loading }
        XCTAssertEqual(model.songs.map(\.id.rawValue), ["i.first", "i.second"])
        XCTAssertEqual(fixture.pageLimits, [50])
        XCTAssertFalse(model.hasMore(.songs))
        fixture.failingKinds = [.songs]
        await model.refreshLibrary()
        XCTAssertEqual(model.songs.map(\.id.rawValue), ["i.first", "i.second"])
        XCTAssertNotNil(model.categoryProblems[.songs])
        XCTAssertEqual(fixture.stops, priorStops)
    }

    @MainActor
    func testApprovedLibraryRemainsReadableWhenSubscriptionCannotBeVerified() async throws {
        guard #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) else { throw XCTSkip("Library requests require system version 16.") }
        let fixture = AppleMusicRequestFixture()
        fixture.songPage = AppleMusicPage([try fixture.song("i.readable", title: "Readable Song")])
        fixture.subscriptionFails = true
        let model = fixture.makeModel()
        defer { model.disconnect(); fixture.clearPreferences() }
        model.connect()
        try await waitUntil { model.loaded && !model.loading }
        XCTAssertTrue(model.connected)
        XCTAssertTrue(model.permissionGranted)
        XCTAssertFalse(model.subscriptionChecked)
        XCTAssertFalse(model.canPlay)
        XCTAssertNotNil(model.accessProblem)
        XCTAssertEqual(model.songs.map(\.id.rawValue), ["i.readable"])
    }

    @MainActor
    func testAccountRetirementRejectsLatePersonalLibraryResponse() async throws {
        guard #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) else { throw XCTSkip("Library requests require system version 16.") }
        let fixture = AppleMusicRequestFixture()
        fixture.songPage = AppleMusicPage([try fixture.song("i.old", title: "Old Account Song")])
        let model = fixture.makeModel()
        defer { model.disconnect(); fixture.clearPreferences() }
        model.connect()
        try await waitUntil { model.loaded && !model.loading }
        let oldEpoch = model.contentEpoch
        fixture.blockSongs = true
        let pending = Task { await model.refreshLibrary() }
        try await waitUntil { fixture.blockedSongs != nil }
        fixture.replaceAccount()
        fixture.blockSongs = false
        fixture.songPage = AppleMusicPage([try fixture.song("i.new", title: "New Account Song")])
        model.bind(account: fixture.account, owner: fixture.owner)
        XCTAssertTrue(model.isEmpty)
        XCTAssertFalse(model.contentIsCurrent(oldEpoch))
        model.connect()
        try await waitUntil { model.loaded && !model.loading }
        let late = AppleMusicPage([try fixture.song("i.late", title: "Late Old Account Song")])
        fixture.blockedSongs?.resume(returning: late)
        fixture.blockedSongs = nil
        await pending.value
        XCTAssertEqual(model.songs.map(\.id.rawValue), ["i.new"])
        XCTAssertTrue(model.categoryProblems.isEmpty)
        XCTAssertFalse(model.contentIsCurrent(oldEpoch))
    }

    @MainActor
    func testSavedConnectionRestoresLibraryWithoutAnotherPermissionPrompt() async throws {
        guard #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) else { throw XCTSkip("Library requests require system version 16.") }
        let fixture = AppleMusicRequestFixture()
        fixture.songPage = AppleMusicPage([try fixture.song("i.saved", title: "Saved Song")])
        let model = fixture.makeModel()
        defer { model.disconnect(); fixture.clearPreferences() }
        model.connect()
        try await waitUntil { model.loaded && !model.loading }
        XCTAssertEqual(fixture.permissionRequests, 1)
        model.unbind()
        model.bind(account: fixture.account, owner: fixture.owner)
        try await waitUntil { model.loaded && !model.loading }
        XCTAssertEqual(fixture.permissionRequests, 1)
        XCTAssertEqual(model.songs.map(\.id.rawValue), ["i.saved"])
    }

    @MainActor
    func testDeniedPermissionNeverRequestsPersonalLibrary() async throws {
        let fixture = AppleMusicRequestFixture()
        fixture.grantedStatus = .denied
        let model = fixture.makeModel()
        defer { model.disconnect(); fixture.clearPreferences() }
        model.connect()
        try await waitUntil { !model.checking }
        XCTAssertFalse(model.connected)
        XCTAssertTrue(model.permissionDenied)
        XCTAssertFalse(model.permissionGranted)
        XCTAssertNotNil(model.accessProblem)
        XCTAssertTrue(fixture.requests.isEmpty)
    }

    @MainActor
    private func waitUntil(_ condition: () -> Bool, file: StaticString = #filePath, line: UInt = #line) async throws {
        for _ in 0..<1000 {
            if condition() { return }
            try await Task.sleep(nanoseconds: 1_000_000)
        }
        XCTFail("The injected MusicKit request did not settle.", file: file, line: line)
        throw AppleMusicFixtureError.unavailable
    }

}


private enum AppleMusicFixtureError: Error { case unavailable }

@MainActor private final class AppleMusicRequestFixture {
    struct Request {
        let kind: AppleMusicConnection.Kind
        let term: String
        let limit: Int
    }
    var account = UUID()
    var owner = "apple-music-regression." + UUID().uuidString
    var priorOwners: [String] = []
    var status = MusicAuthorization.Status.notDetermined
    var grantedStatus = MusicAuthorization.Status.authorized
    var access = AppleMusicAccess(canPlayCatalogContent: true, hasCloudLibraryEnabled: true)
    var subscriptionFails = false
    var permissionRequests = 0
    var stops = 0
    var requests: [Request] = []
    var pageLimits: [Int] = []
    var failingKinds = Set<AppleMusicConnection.Kind>()
    var songPage = AppleMusicPage<MusicKit.Song>([])
    var blockSongs = false
    var blockedSongs: CheckedContinuation<AppleMusicPage<MusicKit.Song>, Never>?

    var blockPlaylists = false
    var blockedPlaylists: CheckedContinuation<AppleMusicPage<MusicKit.Playlist>, Never>?

    func makeModel() -> AppleMusicConnection {
        let services = AppleMusicServices(
            authorizationStatus: { self.status },
            requestAuthorization: {
                self.permissionRequests += 1
                self.status = self.grantedStatus
                return self.status
            },
            subscription: {
                if self.subscriptionFails { throw AppleMusicFixtureError.unavailable }
                return self.access
            },
            subscriptionUpdates: { AsyncStream { $0.finish() } },
            songs: { term, limit in
                self.requests.append(Request(kind: .songs, term: term, limit: limit))
                if self.blockSongs {
                    return await withCheckedContinuation { self.blockedSongs = $0 }
                }
                if self.failingKinds.contains(.songs) { throw AppleMusicFixtureError.unavailable }
                return self.songPage
            },
            albums: { term, limit in
                self.requests.append(Request(kind: .albums, term: term, limit: limit))
                if self.failingKinds.contains(.albums) { throw AppleMusicFixtureError.unavailable }
                return AppleMusicPage([])
            },
            artists: { term, limit in
                self.requests.append(Request(kind: .artists, term: term, limit: limit))
                if self.failingKinds.contains(.artists) { throw AppleMusicFixtureError.unavailable }
                return AppleMusicPage([])
            },
            playlists: { term, limit in
                self.requests.append(Request(kind: .playlists, term: term, limit: limit))
                if self.blockPlaylists {
                    return await withCheckedContinuation { self.blockedPlaylists = $0 }
                }
                if self.failingKinds.contains(.playlists) { throw AppleMusicFixtureError.unavailable }
                return AppleMusicPage([])
            },
            stopPlayer: { self.stops += 1 })
        let model = AppleMusicConnection(services: services, accountContext: { self.account })
        model.bind(account: account, owner: owner)
        return model
    }

    func replaceAccount() {
        priorOwners.append(owner)
        account = UUID()
        owner = "apple-music-regression." + UUID().uuidString
    }

    func clearPreferences() {
        blockedSongs?.resume(returning: AppleMusicPage([]))
        blockedSongs = nil
        blockedPlaylists?.resume(returning: AppleMusicPage([]))
        blockedPlaylists = nil
        for value in priorOwners + [owner] {
            UserDefaults.standard.removeObject(forKey: "bluefin.appleMusic.connected." + value)
        }
    }

    func song(_ id: String, title: String) throws -> MusicKit.Song {
        // Synthetic Apple Music API resource, decoded by the public SDK Codable API.
        let resource: [String: Any] = [
            "id": id, "type": "library-songs",
            "attributes": [
                "name": title, "artistName": "Test Artist", "albumName": "Test Album",
                "composerName": "Test Composer", "genreNames": ["Test"],
                "durationInMillis": 180000, "discNumber": 1, "trackNumber": 1,
                "releaseDate": "2026-01-01", "hasLyrics": false,
                "playParams": ["id": id, "kind": "song", "isLibrary": true]
            ]
        ]
        return try JSONDecoder().decode(MusicKit.Song.self, from: JSONSerialization.data(withJSONObject: resource))
    }
}
