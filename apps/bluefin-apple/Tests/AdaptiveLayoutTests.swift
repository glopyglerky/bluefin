import XCTest
import SwiftUI
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class AdaptiveLayoutTests: XCTestCase {
    #if os(iOS)
    func testNowPlayingCollapseNeedsAnIntentionalDownwardSwipe() {
        XCTAssertTrue(NowPlayingSwipe.shouldCollapse(CGSize(width: 12, height: 68)))
        XCTAssertFalse(NowPlayingSwipe.shouldCollapse(CGSize(width: 78, height: 30)))
        XCTAssertFalse(NowPlayingSwipe.shouldCollapse(CGSize(width: 8, height: -64)))
        XCTAssertFalse(NowPlayingSwipe.shouldCollapse(CGSize(width: 1, height: 20)))
    }
    #endif

    #if os(iOS) && !targetEnvironment(macCatalyst)
    func testFollowedEnrollmentUsesEveryValidLegacyTeamWhenCheckingTheLimit() {
        let teams = Set((1...49).map { "espn:nfl:\($0)" })
        let selection = FollowedScoreEnrollment.Selection(teams: teams.union(["espn:nfl:invalid"]), targets: [])
        XCTAssertEqual(selection.enrollmentTeams, teams)
        XCTAssertFalse(selection.canEnroll)

        let exactLimit = FollowedScoreEnrollment.Selection(teams: teams.subtracting(["espn:nfl:49"]), targets: [])
        XCTAssertEqual(exactLimit.enrollmentTeams.count, 48)
        XCTAssertTrue(exactLimit.canEnroll)
    }

    func testFollowedEnrollmentCountsEquivalentLegacyAndTypedTeamsOnce() {
        let teams = Set((1...47).map { "espn:nfl:\($0)" })
        let team = SportsFollowTarget(competitionId: "espn:football:nfl", participantKind: "team", participantId: "1")
        let athlete = SportsFollowTarget(competitionId: "espn:golf:pga", participantKind: "athlete", participantId: "1")
        let roster = SportsFollowTarget(competitionId: "espn:tennis:atp", participantKind: "roster", participantId: "1")
        let selection = FollowedScoreEnrollment.Selection(teams: teams, targets: [team, athlete])
        XCTAssertEqual(selection.legacyTeams, teams)
        XCTAssertEqual(selection.enrollmentTeams, teams.subtracting(["espn:nfl:1"]))
        XCTAssertEqual(selection.targets, [team, athlete])
        XCTAssertTrue(selection.canEnroll)

        let overLimit = FollowedScoreEnrollment.Selection(teams: teams, targets: [team, athlete, roster])
        XCTAssertFalse(overLimit.canEnroll)
        XCTAssertEqual(overLimit.targets, [team, athlete, roster])
    }

    func testFollowedEnrollmentUsesTheExactSharedMaximumBodySize() throws {
        let id = UUID()
        let competition = "espn:" + String(repeating: "s", count: 64) + ":" + String(repeating: "c", count: 64)
        let targets = (0..<49).map { index in
            SportsFollowTarget(competitionId: competition, participantKind: "athlete",
                participantId: String(repeating: "a", count: 62) + String(format: "%02d", index))
        }
        XCTAssertTrue(targets.allSatisfy(\.valid))
        let token = String(repeating: "b", count: 256)
        func change(_ count: Int) -> FollowedScoreEnrollment {
            FollowedScoreEnrollment(epoch: id, id: id, secret: String(repeating: "a", count: 64),
                issuedAt: UInt64.max - 604_800, expiresAt: UInt64.max, revision: UInt32.max,
                scope: .init(id: id, teams: [], targets: Array(targets.prefix(count)), token: token))
        }
        let body = try XCTUnwrap(change(48).requestBody())
        XCTAssertEqual(body.count, 13_367)
        XCTAssertEqual(body.count, FollowedScoreEnrollment.maxBodyBytes)
        XCTAssertNil(try change(49).requestBody())
    }
    #endif

    func testCategoryRoutesPreserveWidgetMusicAndVideoFilters() {
        XCTAssertEqual(BluefinCategory.allCases.map(\.title),
                       ["Home", "Sports", "TV Shows", "Movies", "Live TV", "Music"])
        XCTAssertEqual(Set(BluefinCategory.allCases.map(\.rawValue)).count, 6)
        XCTAssertEqual(BluefinCategory.movies.videoItemType, "Movie")
        XCTAssertEqual(BluefinCategory.shows.videoItemType, "Series")
        XCTAssertNil(BluefinCategory.home.videoItemType)
        #if os(iOS)
        XCTAssertEqual(BluefinCategory(rawValue: WidgetRoute.music.tab), .music)
        XCTAssertEqual(BluefinCategory(rawValue: WidgetRoute.liveTV.tab), .liveTV)
        XCTAssertNil(BluefinCategory(rawValue: WidgetRoute.search.tab),
                     "Search stays a utility, not a media category")
        #endif
    }

    func testPreloadedSamplePackCanRemoveOneItemOrAll() {
        let all = PreloadedSample.visible(enabled: true, removed: "")
        XCTAssertEqual(Set(all.compactMap(\.item.Type)), Set(["Movie", "Episode", "MusicVideo", "Audio"]))
        let hidden = PreloadedSample.removing("sample-bunny", from: "invalid,invalid")
        XCTAssertEqual(hidden, "sample-bunny")
        XCTAssertEqual(PreloadedSample.visible(enabled: true, removed: hidden).count, 3)
        XCTAssertTrue(PreloadedSample.visible(enabled: false, removed: "").isEmpty)
        XCTAssertTrue(all.allSatisfy { $0.stream.scheme == "https" && !$0.credit.isEmpty })
    }

    func testSignedOutBluefinConnectCanStartWithoutAnInvitationURL() throws {
        let store = LibraryStore()
        store.session = nil
        store.openMeshPairing()
        let request = try XCTUnwrap(store.meshPairing)
        XCTAssertNil(request.code)
        XCTAssertNil(request.target)
        XCTAssertNil(store.session)
    }

    #if os(iOS)
    func testLiveActivityPayloadIsBoundedAndCarriesNoLibraryIdentifier() throws {
        guard #available(iOS 17.0, *) else { throw XCTSkip("Live Activities require iOS 17.") }
        var state = BluefinPlaybackActivity.ContentState(
            title: "Track\u{2028}\n" + String(repeating: "🎵", count: 180),
            artist: "Artist\t", isPlaying: true,
            artwork: Data(repeating: 255, count: BluefinPlaybackActivity.ContentState.artworkByteLimit))
        state.controls = .init(token: UUID(), previous: true, next: true)
        XCTAssertEqual(state.artist, "Artist")
        XCTAssertFalse(state.title.contains("\n"))
        XCTAssertLessThanOrEqual(state.title.unicodeScalars.count, 120)
        let payload = try JSONEncoder().encode(state)
        XCTAssertLessThan(payload.count, 4096)
        XCTAssertEqual(try JSONDecoder().decode(BluefinPlaybackActivity.ContentState.self, from: payload), state)
        let oversized = BluefinPlaybackActivity.ContentState(title: "Track", artist: nil, isPlaying: true,
            artwork: Data(count: BluefinPlaybackActivity.ContentState.artworkByteLimit + 1))
        XCTAssertNil(oversized.artwork)
        let priorPayload = Data(#"{"title":"Track","artist":"","isPlaying":false}"#.utf8)
        XCTAssertNil(try JSONDecoder().decode(BluefinPlaybackActivity.ContentState.self, from: priorPayload).controls)
        let url = BluefinPlaybackActivity.playerURL
        XCTAssertEqual(url.absoluteString, "bluefin-widget://open/now-playing")
        XCTAssertNil(WidgetRoute(url: url))
    }

    func testLiveScoreFitsWithArtworkAndAllMusicControls() throws {
        guard #available(iOS 17.0, *) else { throw XCTSkip("Live Activities require iOS 17.") }
        let title = String(repeating: "🎵", count: 120)
        let art = Data(repeating: 255, count: BluefinPlaybackActivity.ContentState.artworkByteLimit)
        var state = BluefinPlaybackActivity.ContentState(title: title, artist: title, isPlaying: true, artwork: art)
        let token = UUID()
        state.controls = .init(token: token, previous: true, next: true)
        let asOf = Date(timeIntervalSince1970: 123)
        state.attach(.init(away: "VIS", home: "HOM", awayScore: "3", homeScore: "14",
                           status: "Q2 · 1:43", asOf: asOf, final: false))
        let payload = try JSONEncoder().encode(state)
        XCTAssertLessThan(payload.count, 4096)
        let decoded = try JSONDecoder().decode(BluefinPlaybackActivity.ContentState.self, from: payload)
        XCTAssertEqual(decoded.liveScore?.awayScore, "3")
        XCTAssertEqual(decoded.liveScore?.refreshBy, asOf.addingTimeInterval(90))
        XCTAssertEqual(decoded.artwork, art)
        XCTAssertEqual(decoded.controls?.token, token)
        XCTAssertEqual(decoded.controls?.previous, true)
        XCTAssertEqual(decoded.controls?.next, true)
    }

    func testReorderedTabsStayCompleteAndMapMoreToTheirRealDestination() {
        let original = BluefinTabLayout(savedOrder: "6,4,6,999")
        XCTAssertEqual(original.visible(compact: true), [.sports, .liveTV, .home, .shows])
        XCTAssertEqual(Array(original.overflow), [.movies, .music])
        XCTAssertEqual(original.selection(BluefinCategory.music.rawValue, compact: true), BluefinTabLayout.more)
        XCTAssertEqual(original.selection(BluefinCategory.liveTV.rawValue, compact: true), BluefinCategory.liveTV.rawValue)
        XCTAssertEqual(original.selection(BluefinCategory.music.rawValue, compact: false), BluefinCategory.music.rawValue)
        let restored = BluefinTabLayout(savedOrder: original.moving(from: IndexSet(integer: 5), to: 0))
        XCTAssertEqual(restored.visible(compact: true).first, .music)
        XCTAssertEqual(Set(restored.order), Set(BluefinCategory.allCases))
    }

    func testBrandPaletteUsesNavySilverAndPeriwinkle() {
        XCTAssertEqual([BluefinStyle.navy, BluefinStyle.silver, BluefinStyle.periwinkle],
                       [0x061727, 0xCCD0D3, 0x8289A5])
    }

    func testNavigationUsesOrientationInsteadOfPlatformWidthCutoff() {
        XCTAssertFalse(BluefinNavigationLayout.usesSidebar(width: 402, height: 874))
        XCTAssertTrue(BluefinNavigationLayout.usesSidebar(width: 874, height: 402))
        XCTAssertFalse(BluefinNavigationLayout.usesSidebar(width: 1024, height: 1366))
        XCTAssertTrue(BluefinNavigationLayout.usesSidebar(width: 768, height: 600))
        XCTAssertFalse(BluefinNavigationLayout.usesSidebar(width: 800, height: 800))
        XCTAssertTrue(BluefinNavigationLayout.usesSidebar(width: 800, height: 800, television: true))
    }

    func testConnectionCodeShowsRecoveryForBothServerRoutes() {
        XCTAssertEqual(MeshInviteFailure(BluefinError.message("Server returned HTTP 404")), .server)
        XCTAssertEqual(MeshInviteFailure(BluefinError.message("Add a passkey before creating a connection code.")), .passkey)
        XCTAssertEqual(MeshInviteFailure(BluefinError.message("The server refused this request (HTTP 409).")), .retry)
        XCTAssertEqual(MeshInviteFailure(BluefinError.message("Server returned HTTP 409")), .retry)
        XCTAssertEqual(MeshInviteFailure(BluefinError.message("Server returned HTTP 401")), .signIn)
        XCTAssertEqual(MeshInviteFailure(BluefinError.message("Server request failed or timed out")), .retry)
    }

    func testMusicHeaderStaysFixedWhenSwitchingDestinations() async throws {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let oldWindow = scene.windows.first(where: \.isKeyWindow)
        let store = LibraryStore()
        store.explore()
        let host = UIHostingController(rootView: BluefinNavigation {
            MusicHubView(openSearch: {}, openSettings: {})
        }.environmentObject(store))
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 390, height: 760)
        window.rootViewController = host
        window.makeKeyAndVisible()
        defer {
            window.isHidden = true
            oldWindow?.makeKey()
        }

        func find<T: UIView>(_ type: T.Type, in view: UIView, where matches: (T) -> Bool) -> T? {
            if let candidate = view as? T, matches(candidate) { return candidate }
            for subview in view.subviews {
                if let found = find(type, in: subview, where: matches) { return found }
            }
            return nil
        }

        func settle() async throws {
            await Task.yield()
            try await Task.sleep(nanoseconds: 450_000_000)
            host.view.layoutIfNeeded()
        }

        func picker() throws -> UISegmentedControl {
            try XCTUnwrap(find(UISegmentedControl.self, in: window) {
                $0.numberOfSegments == 4 && $0.titleForSegment(at: 0) == "Listen"
            })
        }

        func searchField() -> UITextField? {
            find(UITextField.self, in: window) { $0.placeholder == "Search music" && !$0.isHidden }
        }

        try await settle()
        let listen = try picker()
        let baseline = listen.convert(listen.bounds, to: window)
        XCTAssertGreaterThan(baseline.height, 0)
        XCTAssertNil(searchField(), "The field must be absent on entry")

        if #available(iOS 18, *) {
            let list = try XCTUnwrap(find(UICollectionView.self, in: window) { $0.bounds.height > 100 })
            list.setContentOffset(CGPoint(x: 0, y: -list.adjustedContentInset.top - 70), animated: false)
            try await settle()
            let field = try XCTUnwrap(searchField(), "Pulling past the top must reveal the field")
            XCTAssertGreaterThanOrEqual(field.convert(field.bounds, to: window).minY, baseline.maxY)
        }

        for section in [1, 2, 0] {
            let control = try picker()
            control.selectedSegmentIndex = section
            control.sendActions(for: .valueChanged)
            try await settle()
            let current = try picker()
            XCTAssertEqual(current.selectedSegmentIndex, section)
            XCTAssertEqual(current.convert(current.bounds, to: window).minY, baseline.minY, accuracy: 1)
            XCTAssertNil(searchField(), "Switching sections must hide the field")
        }

        let control = try picker()
        control.selectedSegmentIndex = 3
        control.sendActions(for: .valueChanged)
        try await settle()
        let field = try XCTUnwrap(searchField(), "Selecting Search must reopen the same field")
        XCTAssertGreaterThanOrEqual(field.convert(field.bounds, to: window).minY, baseline.maxY)
    }

    func testLandscapeFeatureAndNowPlayingKeepArtworkInsideShortWindows() {
        let landscape = CGSize(width: 720, height: 340)
        let portrait = CGSize(width: 390, height: 760)
        XCTAssertTrue(HomeFeatureLayout(viewport: landscape, largeText: false).wide)
        XCTAssertTrue(HomeFeatureLayout(viewport: CGSize(width: 510, height: 340), largeText: false).wide)
        XCTAssertGreaterThan(HomeFeatureLayout(viewport: portrait, largeText: false).artworkHeight, 350)
        XCTAssertFalse(HomeFeatureLayout(viewport: landscape, largeText: true).wide)
        XCTAssertTrue(NowPlayingLayout(viewport: landscape, largeText: false).wide)
        XCTAssertLessThan(NowPlayingLayout(viewport: landscape, largeText: false).coverSize, landscape.height)
        XCTAssertFalse(NowPlayingLayout(viewport: portrait, largeText: false).wide)
        XCTAssertFalse(NowPlayingLayout(viewport: landscape, largeText: true).wide)
    }

    func testPlayerPalettePreservesPrimaryContrastInBothAppearances() {
        let light = UITraitCollection(userInterfaceStyle: .light)
        let dark = UITraitCollection(userInterfaceStyle: .dark)
        func resolved(_ color: Color, _ traits: UITraitCollection) -> UIColor {
            UIColor(color).resolvedColor(with: traits)
        }
        XCTAssertEqual(resolved(BluefinStyle.onPrimary, light), resolved(BluefinStyle.deepNavy, light))
        XCTAssertEqual(resolved(BluefinStyle.onPrimary, dark), resolved(BluefinStyle.deepNavy, dark))
        XCTAssertEqual(resolved(BluefinStyle.primaryFill, dark), resolved(BluefinStyle.brand, dark))
        XCTAssertEqual(resolved(BluefinStyle.primaryFill, light), resolved(BluefinStyle.brand, light))
    }

    func testHomeAndSixCategoriesFitBothAppearances() async throws {
        guard #available(iOS 16, *) else { throw XCTSkip("Hosting size measurement requires iOS 16") }
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let oldWindow = scene.windows.first(where: \.isKeyWindow)
        let viewports: [(CGSize, DynamicTypeSize)] = [
            (CGSize(width: 320, height: 680), .large),
            (CGSize(width: 390, height: 844), .large),
            (CGSize(width: 1024, height: 768), .large),
            (CGSize(width: 1024, height: 768), .accessibility5),
        ]
        for scheme in [ColorScheme.light, .dark] {
            for (size, textSize) in viewports {
                let store = LibraryStore()
                store.explore()
                let host = UIHostingController(rootView: LibraryTabs()
                    .environmentObject(store).dynamicTypeSize(textSize).preferredColorScheme(scheme))
                let window = UIWindow(windowScene: scene)
                window.frame = CGRect(origin: .zero, size: size)
                window.rootViewController = host
                window.makeKeyAndVisible()
                host.view.frame = window.bounds
                host.view.setNeedsLayout()
                host.view.layoutIfNeeded()
                await Task.yield()
                let fitting = host.sizeThatFits(in: size)
                XCTAssertLessThanOrEqual(fitting.width, size.width + 0.5)
                let format = UIGraphicsImageRendererFormat()
                format.scale = 1
                let captured = UIGraphicsImageRenderer(size: size, format: format).image { context in
                    host.view.layer.render(in: context.cgContext)
                }
                let attachment = XCTAttachment(image: captured)
                attachment.name = "Bluefin Home \(scheme == .light ? "light" : "dark") \(Int(size.width))x\(Int(size.height)) \(textSize)"
                attachment.lifetime = .keepAlways
                add(attachment)
                window.isHidden = true
                oldWindow?.makeKey()
            }
        }
    }
    #endif

    func testGuideArtworkUsesOnlyTheProgramsAdvertisedPrimaryImage() throws {
        let payload = """
        {"Id":"programme","ChannelId":"channel","ImageTags":{"Primary":"version"}}
        """
        let program = try JSONDecoder().decode(LiveProgram.self, from: Data(payload.utf8))
        XCTAssertEqual(program.artwork?.Id, "programme")
        XCTAssertEqual(program.artwork?.ImageTags?["Primary"], "version")
        XCTAssertNil(LiveProgram(Id: "missing").artwork)
        XCTAssertNil(LiveProgram(Id: "other", ImageTags: ["Primary": ""]).artwork)
    }

    func testDeviceSportsFollowingRetainsExactProviderTeamIdentity() throws {
        let data = Data("""
        {"id":"401892823","league":"nhl","name":"Wild at Hurricanes",
         "status":{"state":"pre","detail":"Scheduled"},
         "home":{"id":"4","name":"Carolina Hurricanes"},
         "away":{"id":"30","name":"Minnesota Wild"}}
        """.utf8)
        let game = try JSONDecoder().decode(SportsScoreEvent.self, from: data)
        var following = SportsPreferences.emptyDeviceFollowing
        XCTAssertFalse(game.isFollowed(in: following))
        following.teams.insert(game.home.preferenceKey(league: game.league))
        let restored = SportsPreferences.deviceFollowing(try JSONEncoder().encode(following))
        XCTAssertTrue(game.isFollowed(in: restored))
        XCTAssertEqual(restored.teams, ["espn:nhl:4"])

        XCTAssertNil(SportsLogoResource.publicURL("https://other.example/i/teamlogos/nhl/500/bos.png"))
        XCTAssertNotNil(SportsLogoResource.publicURL("https://a.espncdn.com/i/teamlogos/nhl/500/bos.png"))
    }

    func testGuideTimelineKeepsChannelRowsAligned() {
        let midnight = Date(timeIntervalSince1970: 0)
        func program(_ id: String, _ start: String, _ end: String) -> LiveProgram {
            LiveProgram(Id: id, StartDate: start, EndDate: end)
        }
        let guide = GuideTimeline(start: midnight, end: midnight.addingTimeInterval(7200))
        let programmes = [
            program("before", "1969-12-31T23:00:00Z", "1970-01-01T00:00:00Z"),
            program("first", "1969-12-31T23:45:00Z", "1970-01-01T00:30:00Z"),
            program("overlap", "1970-01-01T00:20:00Z", "1970-01-01T00:45:00Z"),
            program("later", "1970-01-01T01:00:00Z", "1970-01-01T03:00:00Z"),
            program("invalid", "1970-01-01T01:15:00Z", "1970-01-01T01:00:00Z"),
        ]
        let cells = guide.segments(programmes)
        XCTAssertEqual(cells.map { $0.program?.Id }, ["first", "overlap", nil, "later"])
        XCTAssertEqual(cells.map { guide.fraction(at: $0.start) }, [0, 0.25, 0.375, 0.5])
        XCTAssertEqual(cells.map { guide.fraction(at: $0.end) }, [0.25, 0.375, 0.5, 1])
        XCTAssertEqual(guide.segments([]).first?.end, guide.end)
    }

    #if os(tvOS)
    func testTVSignInRendersAtWideAndCompactSizes() throws {
        guard #available(tvOS 16.0, *) else { throw XCTSkip("Hosting size measurement requires tvOS 16") }
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let store = LibraryStore()
        let oldWindow = scene.windows.first(where: \.isKeyWindow)
        for size in [CGSize(width: 1920, height: 1080), CGSize(width: 1280, height: 720)] {
            let host = UIHostingController(rootView: TVWelcomeView().environmentObject(store).preferredColorScheme(.dark))
            let window = UIWindow(windowScene: scene)
            window.frame = CGRect(origin: .zero, size: size)
            window.rootViewController = host
            window.makeKeyAndVisible()
            host.view.frame = window.bounds
            host.view.setNeedsLayout()
            host.view.layoutIfNeeded()
            defer { window.isHidden = true; oldWindow?.makeKey() }

            let fitting = host.sizeThatFits(in: size)
            XCTAssertLessThanOrEqual(fitting.width, size.width + 0.5)
            let attributes = UIGraphicsImageRendererFormat()
            attributes.scale = 1
            let captured = UIGraphicsImageRenderer(size: size, format: attributes).image { context in
                host.view.layer.render(in: context.cgContext)
            }
            let attachment = XCTAttachment(image: captured)
            attachment.name = "Bluefin sign-in \(Int(size.width))x\(Int(size.height))"
            attachment.lifetime = .keepAlways
            add(attachment)
        }
    }
    #endif

    #if os(iOS)
    func testBottomActionsRemainAboveNavigationWithLargeTextAndPlayer() async throws {
        guard #available(iOS 26, *) else {
            XCTFail("This native tab accessory regression requires the qualified iOS 26 simulator")
            return
        }
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let oldWindow = scene.windows.first(where: \.isKeyWindow)
        let scenarios: [(CGSize, DynamicTypeSize, ColorScheme, BottomChromePlayer, Bool)] = [
            (CGSize(width: 390, height: 844), .large, .light, .none, true),
            (CGSize(width: 320, height: 680), .accessibility3, .dark, .local, true),
            (CGSize(width: 390, height: 844), .accessibility5, .light, .local, true),
            (CGSize(width: 844, height: 390), .large, .dark, .local, true),
            (CGSize(width: 320, height: 680), .accessibility3, .dark, .appleMusic, true),
            (CGSize(width: 390, height: 844), .accessibility5, .light, .appleMusic, true),
            (CGSize(width: 320, height: 680), .accessibility3, .dark, .local, false),
            (CGSize(width: 390, height: 844), .accessibility5, .light, .appleMusic, false),
        ]
        // Small phone fixtures must not inherit a larger scene's native tab traits.
        // Keep the actual scene as well, including its sidebar/ornament placement.
        let sceneSize = scene.coordinateSpace.bounds.size
        let sceneScenarios: [(CGSize, DynamicTypeSize, ColorScheme, BottomChromePlayer, Bool)] = [
            (sceneSize, .large, .light, .none, true),
            (sceneSize, .accessibility3, .dark, .appleMusic, true),
            (sceneSize, .accessibility5, .light, .appleMusic, true),
        ]
        let deviceMusicScenarios: [(CGSize, DynamicTypeSize, ColorScheme, BottomChromePlayer, Bool)] = [
            (CGSize(width: 320, height: 680), .accessibility3, .dark, .deviceMusic, true),
            (CGSize(width: 390, height: 844), .accessibility5, .light, .deviceMusic, true),
            (CGSize(width: 844, height: 390), .large, .dark, .deviceMusic, true),
            (CGSize(width: 320, height: 680), .accessibility3, .dark, .deviceMusic, false),
        ]
        let deviceMusicSceneScenarios: [(CGSize, DynamicTypeSize, ColorScheme, BottomChromePlayer, Bool)] = [
            (sceneSize, .accessibility3, .dark, .deviceMusic, true),
            (sceneSize, .accessibility5, .light, .deviceMusic, true),
        ]
        let fixtures = scenarios.map { ($0.0, $0.1, $0.2, $0.3, $0.4, false) }
            + sceneScenarios.map { ($0.0, $0.1, $0.2, $0.3, $0.4, true) }
            + deviceMusicScenarios.map { ($0.0, $0.1, $0.2, $0.3, $0.4, false) }
            + deviceMusicSceneScenarios.map { ($0.0, $0.1, $0.2, $0.3, $0.4, true) }
        for (size, textSize, scheme, player, nativeAccessory, usesSceneTraits) in fixtures {
            let store = LibraryStore()
            store.explore()
            let playback = try PlaybackController(item: .previewAudio,
                url: XCTUnwrap(MediaItem.previewAudio.previewURL), plan: nil, session: nil)
            defer { playback.stop() }
            let frames = BottomChromeFrames()
            let host = UIHostingController(rootView:
                BottomChromeFixture(frames: frames, playback: playback,
                                    player: player, nativeAccessory: nativeAccessory)
                    .environmentObject(store).dynamicTypeSize(textSize)
                    .preferredColorScheme(scheme))
            let window = UIWindow(windowScene: scene)
            window.frame = CGRect(origin: .zero, size: size)
            window.traitOverrides.horizontalSizeClass = usesSceneTraits
                ? scene.traitCollection.horizontalSizeClass : .compact
            window.traitOverrides.verticalSizeClass = usesSceneTraits
                ? scene.traitCollection.verticalSizeClass : (size.width > size.height ? .compact : .regular)
            // The native accessory container and SwiftUI content must see the same
            // text size. A SwiftUI-only override does not set the window's traits.
            window.traitOverrides.preferredContentSizeCategory = UIContentSizeCategory(textSize)
            window.traitOverrides.userInterfaceStyle = scheme == .light ? .light : .dark
            window.rootViewController = host
            window.makeKeyAndVisible()
            host.view.frame = window.bounds
            host.view.setNeedsLayout()
            host.view.layoutIfNeeded()
            defer {
                frames.scrollToLastAction = nil
                window.isHidden = true
                oldWindow?.makeKey()
            }
            // Read UIKit coordinates across the native tab/accessory hosting boundary.
            // Reaching the last row must remain possible after the safe area settles.
            for _ in 0..<40 {
                frames.scrollToLastAction?()
                await Task.yield()
                host.view.layoutIfNeeded()
                if let action = frames.frame("action", in: window),
                   let chrome = frames.measurement(in: window, hasPlayer: player != .none),
                   let viewport = frames.frame("viewport", in: window),
                   chrome.hasClearance(from: action, gap: 10),
                   viewport.insetBy(dx: -1, dy: -1).contains(action),
                   chrome.occupiedFrames.allSatisfy({ window.bounds.insetBy(dx: -1, dy: -1).contains($0) }) {
                    break
                }
                try await Task.sleep(nanoseconds: 25_000_000)
            }
            let action = try XCTUnwrap(frames.frame("action", in: window))
            let chrome = try XCTUnwrap(frames.measurement(in: window, hasPlayer: player != .none),
                                       "The actual system tab bar and expected player must be present")
            let viewport = try XCTUnwrap(frames.frame("viewport", in: window))
            XCTAssertEqual(host.traitCollection.horizontalSizeClass, window.traitCollection.horizontalSizeClass)
            XCTAssertEqual(host.traitCollection.verticalSizeClass, window.traitCollection.verticalSizeClass)
            XCTAssertEqual(host.traitCollection.preferredContentSizeCategory, UIContentSizeCategory(textSize))
            XCTAssertEqual(frames.typeSize("action"), .some(textSize),
                           "The page must use the same text size as its native container")
            XCTAssertGreaterThanOrEqual(action.minY, viewport.minY - 1,
                                        "The final action must be visible after scrolling")
            XCTAssertLessThanOrEqual(action.maxY, viewport.maxY + 1)
            XCTAssertGreaterThanOrEqual(action.minX, viewport.minX - 1)
            XCTAssertLessThanOrEqual(action.maxX, viewport.maxX + 1)
            XCTAssertTrue(window.bounds.insetBy(dx: -1, dy: -1).contains(action),
                          "The final action must remain entirely in the window")
            for (name, control) in chrome.namedFrames {
                XCTAssertTrue(BottomChromeMeasurement.hasClearance(action, control, gap: 10),
                              "\(name) must leave ten points of side-or-bottom clearance from the final action")
                XCTAssertGreaterThan(control.height, 0)
                XCTAssertTrue(window.bounds.insetBy(dx: -1, dy: -1).contains(control),
                              "\(name) must remain entirely in the window")
            }
            if player != .none {
                let accessory = try XCTUnwrap(frames.frame("player", in: window))
                XCTAssertGreaterThanOrEqual(accessory.height, 44)
                XCTAssertGreaterThanOrEqual(accessory.minY, 0)
                XCTAssertEqual(frames.typeSize("player"), .some(textSize),
                               "The player must not silently reduce the chosen text size")
            }
            let fixtureKind = usesSceneTraits ? "actual-scene" : "compact-phone"
            let legacyUnion = chrome.legacyUnion
            let pageEnvironment = frames.environmentDescription("action")
            let playerEnvironment = frames.environmentDescription("player")
            print("bottom_chrome fixture=\(fixtureKind) size=\(Int(size.width))x\(Int(size.height)) type=\(textSize) player=\(player.rawValue) native=\(nativeAccessory) resolvedNative=\(nativeAccessory && BluefinPlayerPlacement.usesNativeAccessory(at: textSize)) action=\(action) viewport=\(viewport) tabBar=\(chrome.tabBar) playerFrame=\(String(describing: chrome.player)) nativeContent=\(String(describing: chrome.nativeContent)) nativeContainer=\(String(describing: chrome.nativeContainer)) legacyUnion=\(legacyUnion) legacyBottomClearance=\(action.maxY + 10 <= legacyUnion.minY) correctedClearance=\(chrome.hasClearance(from: action, gap: 10))")
            print("bottom_chrome_traits fixture=\(fixtureKind) sceneBounds=\(scene.coordinateSpace.bounds) windowBounds=\(window.bounds) safeArea=\(window.safeAreaInsets) sceneHorizontal=\(scene.traitCollection.horizontalSizeClass.rawValue) sceneVertical=\(scene.traitCollection.verticalSizeClass.rawValue) windowHorizontal=\(window.traitCollection.horizontalSizeClass.rawValue) windowVertical=\(window.traitCollection.verticalSizeClass.rawValue) windowText=\(window.traitCollection.preferredContentSizeCategory.rawValue) pageEnvironment=\(pageEnvironment) playerEnvironment=\(playerEnvironment)")
            let format = UIGraphicsImageRendererFormat()
            format.scale = 1
            let captured = UIGraphicsImageRenderer(size: size, format: format).image { context in
                window.layer.render(in: context.cgContext)
            }
            let attachment = XCTAttachment(image: captured)
            attachment.name = "Bottom action \(fixtureKind) \(Int(size.width))x\(Int(size.height)) \(textSize) \(player.rawValue) native-\(nativeAccessory)"
            attachment.lifetime = .keepAlways
            add(attachment)
        }
    }

    func testOverflowAndExpandedMoreKeepTheProductionFallbackPlayer() async throws {
        guard #available(iOS 17, *) else {
            XCTFail("The production navigation regression requires native window trait overrides")
            return
        }
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let oldWindow = scene.windows.first(where: \.isKeyWindow)
        let defaults = UserDefaults.standard
        let savedOrder = defaults.object(forKey: "bluefin.tabOrder")
        let order = BluefinTabLayout.defaultOrder.filter { $0 != .home } + [.home]
        defaults.set(order.map { String($0.rawValue) }.joined(separator: ","), forKey: "bluefin.tabOrder")
        defer {
            if let savedOrder { defaults.set(savedOrder, forKey: "bluefin.tabOrder") }
            else { defaults.removeObject(forKey: "bluefin.tabOrder") }
        }
        let store = LibraryStore(); store.explore()
        XCTAssertTrue(store.preview, "This fixture must start in an eligible guest lifetime")
        let playback = try PlaybackController(item: .previewAudio,
            url: XCTUnwrap(MediaItem.previewAudio.previewURL), plan: nil, session: nil)
        defer { playback.stop() }
        store.playback = playback
        let textSize = DynamicTypeSize.accessibility3
        let host = UIHostingController(rootView: LibraryTabs().environmentObject(store)
            .dynamicTypeSize(textSize).preferredColorScheme(.dark))
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        window.traitOverrides.horizontalSizeClass = .compact
        window.traitOverrides.verticalSizeClass = .regular
        window.traitOverrides.preferredContentSizeCategory = UIContentSizeCategory(textSize)
        window.traitOverrides.userInterfaceStyle = .dark
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.frame = window.bounds
        defer { window.isHidden = true; oldWindow?.makeKey() }

        let playerLabel = "Now playing, \(MediaItem.previewAudio.title)"
        let overflowPlayer = try await waitForLibraryElement(in: window, label: playerLabel)
        assertLibraryPlayer(overflowPlayer, in: window)
        let back = try await waitForLibraryElement(in: window, identifier: "backToMore")
        XCTAssertTrue(back.accessibilityActivate(), "The overflow route must retain its actual More back action")
        _ = try await waitForLibraryElement(in: window, identifier: "editTabs")

        window.frame = CGRect(x: 0, y: 0, width: 1024, height: 768)
        window.traitOverrides.horizontalSizeClass = .regular
        host.view.frame = window.bounds
        host.view.setNeedsLayout()
        let homePlayer = try await waitForLibraryElement(in: window, label: playerLabel)
        _ = try await waitForLibraryElement(in: window, identifier: "category-\(BluefinCategory.home.rawValue)")
        assertLibraryPlayer(homePlayer, in: window)
        XCTAssertNil(libraryElement(in: window, identifier: "editTabs"))
        XCTAssertEqual(host.traitCollection.horizontalSizeClass, .regular)
        XCTAssertEqual(host.traitCollection.preferredContentSizeCategory, UIContentSizeCategory(textSize))
        XCTAssertTrue(store.playback === playback)
    }

    private func waitForLibraryElement(in window: UIWindow, identifier: String? = nil,
                                       label: String? = nil) async throws -> NSObject {
        for _ in 0..<40 {
            await Task.yield()
            window.rootViewController?.view.layoutIfNeeded()
            if let element = libraryElement(in: window, identifier: identifier, label: label) { return element }
            try await Task.sleep(nanoseconds: 25_000_000)
        }
        return try XCTUnwrap(libraryElement(in: window, identifier: identifier, label: label),
                            "The actual LibraryTabs hierarchy must expose \(identifier ?? label ?? "the requested element")")
    }

    private func libraryElement(in window: UIWindow, identifier: String? = nil, label: String? = nil) -> NSObject? {
        var visited = Set<ObjectIdentifier>()
        func find(_ object: NSObject) -> NSObject? {
            guard visited.insert(ObjectIdentifier(object)).inserted, !object.accessibilityElementsHidden else { return nil }
            if let view = object as? UIView, view.isHidden || view.alpha <= 0 { return nil }
            let matches = identifier.map { (object as? UIAccessibilityIdentification)?.accessibilityIdentifier == $0 }
                ?? label.map { object.accessibilityLabel == $0 } ?? false
            if matches {
                let frame = window.convert(object.accessibilityFrame, from: window.screen.coordinateSpace)
                if frame.width > 0, frame.height > 0, window.bounds.intersects(frame) { return object }
            }
            for child in object.accessibilityElements ?? [] {
                if let child = child as? NSObject, let found = find(child) { return found }
            }
            let count = object.accessibilityElementCount()
            if count > 0, count != NSNotFound {
                for index in 0..<count {
                    if let child = object.accessibilityElement(at: index) as? NSObject,
                       let found = find(child) { return found }
                }
            }
            if let view = object as? UIView {
                for child in view.subviews { if let found = find(child) { return found } }
            }
            return nil
        }
        return find(window)
    }

    private func assertLibraryPlayer(_ player: NSObject, in window: UIWindow,
                                     file: StaticString = #filePath, line: UInt = #line) {
        let frame = window.convert(player.accessibilityFrame, from: window.screen.coordinateSpace)
        XCTAssertGreaterThanOrEqual(frame.height, 44, file: file, line: line)
        XCTAssertTrue(window.bounds.insetBy(dx: -1, dy: -1).contains(frame), file: file, line: line)
        func tabBar(_ view: UIView) -> CGRect? {
            guard !view.isHidden, view.alpha > 0 else { return nil }
            if let bar = view as? UITabBar, bar.bounds.height > 0 {
                let rect = bar.convert(bar.bounds, to: window)
                if rect.intersects(window.bounds) { return rect }
            }
            for child in view.subviews { if let frame = tabBar(child) { return frame } }
            return nil
        }
        if let bar = tabBar(window) {
            XCTAssertTrue(BottomChromeMeasurement.hasClearance(frame, bar, gap: 0),
                          "The production player must not overlap native navigation", file: file, line: line)
        } else {
            XCTFail("The native navigation bar must be present", file: file, line: line)
        }
    }

    func testNowPlayingFitsNarrowWindow() async throws {
        guard #available(iOS 16, tvOS 16, *) else { throw XCTSkip("Hosting size measurement requires OS 16") }
        let store = LibraryStore()
        store.explore()
        let url = try XCTUnwrap(MediaItem.previewAudio.previewURL)
        let playback = try PlaybackController(item: .previewAudio, url: url, plan: nil, session: nil)
        defer { playback.stop() }
        let host = UIHostingController(rootView: MusicPlayer(playback: playback).environmentObject(store))
        let size = host.sizeThatFits(in: CGSize(width: 320, height: 2_000))
        XCTAssertLessThanOrEqual(size.width, 320.5, "Now Playing must not overflow a narrow app window")
    }
    func testResizingPreservesPlaybackAndDuplicateQueue() async throws {
        guard #available(iOS 16, *) else { throw XCTSkip("Hosting size measurement requires OS 16") }
        let store = LibraryStore(); store.explore()
        let playback = try PlaybackController(item: .previewAudio, url: XCTUnwrap(MediaItem.previewAudio.previewURL), plan: nil, session: nil)
        defer { playback.stop() }
        store.playback = playback; store.musicQueue = [.previewAudio, .previewAudio]; store.musicIndex = 1
        let host = UIHostingController(rootView: LibraryTabs().environmentObject(store))
        // These are viewport fixtures, not a claim of actual Duo hardware/pose acceptance.
        for size in [CGSize(width: 1024, height: 768), CGSize(width: 320, height: 680),
                     CGSize(width: 626, height: 890), CGSize(width: 890, height: 626),
                     CGSize(width: 768, height: 1024)] {
            host.view.frame = CGRect(origin: .zero, size: size)
            host.view.setNeedsLayout(); host.view.layoutIfNeeded()
            let fitted = host.sizeThatFits(in: size)
            XCTAssertLessThanOrEqual(fitted.width, size.width + 0.5)
            XCTAssertTrue(store.playback === playback)
            XCTAssertEqual(store.musicQueue.map(\.Id), [MediaItem.previewAudio.Id, MediaItem.previewAudio.Id])
            XCTAssertEqual(store.musicIndex, 1)
        }
    }
    #endif
}

#if os(iOS)
private enum BottomChromePlayer: String { case none, local, appleMusic, deviceMusic }

private struct BottomChromeMeasurement {
    let tabBar: CGRect
    let player: CGRect?
    let nativeContent: CGRect?
    let nativeContainer: CGRect?

    var namedFrames: [(String, CGRect)] {
        var frames = [("System tab bar", tabBar)]
        if let player { frames.append(("Player", player)) }
        return frames
    }

    var occupiedFrames: [CGRect] { namedFrames.map { $0.1 } }
    var legacyUnion: CGRect { player.map { tabBar.union($0) } ?? tabBar }

    static func hasClearance(_ action: CGRect, _ control: CGRect, gap: CGFloat) -> Bool {
        action.maxX + gap <= control.minX || control.maxX + gap <= action.minX
            || action.maxY + gap <= control.minY || control.maxY + gap <= action.minY
    }

    func hasClearance(from action: CGRect, gap: CGFloat) -> Bool {
        occupiedFrames.allSatisfy { Self.hasClearance(action, $0, gap: gap) }
    }
}

@MainActor private final class BottomChromeFrames {
    private final class WeakView {
        weak var value: UIView?
        init(_ value: UIView) { self.value = value }
    }
    private struct EnvironmentSnapshot {
        let typeSize: DynamicTypeSize
        let horizontal: UserInterfaceSizeClass?
        let vertical: UserInterfaceSizeClass?
        let scheme: ColorScheme
        let accessoryPlacement: String

        init(_ environment: EnvironmentValues) {
            typeSize = environment.dynamicTypeSize
            horizontal = environment.horizontalSizeClass
            vertical = environment.verticalSizeClass
            scheme = environment.colorScheme
            if #available(iOS 26, *) {
                accessoryPlacement = String(describing: environment.tabViewBottomAccessoryPlacement)
            } else {
                accessoryPlacement = "unavailable"
            }
        }

        var description: String {
            "type=\(typeSize),horizontal=\(String(describing: horizontal)),vertical=\(String(describing: vertical)),scheme=\(scheme),accessory=\(accessoryPlacement)"
        }
    }
    private var views: [String: WeakView] = [:]
    private var environments: [String: EnvironmentSnapshot] = [:]
    var scrollToLastAction: (() -> Void)?

    func register(_ view: UIView, name: String, environment: EnvironmentValues) {
        views[name] = WeakView(view)
        environments[name] = EnvironmentSnapshot(environment)
    }

    func typeSize(_ name: String) -> DynamicTypeSize? { environments[name]?.typeSize }
    func environmentDescription(_ name: String) -> String {
        environments[name]?.description ?? "unavailable"
    }

    func frame(_ name: String, in window: UIWindow) -> CGRect? {
        guard let view = views[name]?.value, view.window === window,
              !view.isHidden, view.bounds.width > 0, view.bounds.height > 0 else { return nil }
        return view.convert(view.bounds, to: window)
    }

    @available(iOS 26, *)
    func measurement(in window: UIWindow, hasPlayer: Bool) -> BottomChromeMeasurement? {
        func tabBar(in view: UIView) -> CGRect? {
            guard !view.isHidden, view.alpha > 0 else { return nil }
            if let bar = view as? UITabBar, bar.bounds.height > 0 {
                let rect = bar.convert(bar.bounds, to: window)
                if rect.intersects(window.bounds) { return rect }
            }
            for child in view.subviews {
                if let rect = tabBar(in: child) { return rect }
            }
            return nil
        }
        guard let bar = tabBar(in: window) else { return nil }
        let player = hasPlayer ? frame("player", in: window) : nil
        guard !hasPlayer || player != nil else { return nil }

        func tabController(in controller: UIViewController) -> UITabBarController? {
            if let tabs = controller as? UITabBarController,
               tabs.viewIfLoaded?.window === window { return tabs }
            for child in controller.children {
                if let tabs = tabController(in: child) { return tabs }
            }
            return nil
        }
        func visibleFrame(_ view: UIView?) -> CGRect? {
            guard let view, view.window === window,
                  view.bounds.width > 0, view.bounds.height > 0 else { return nil }
            var ancestor: UIView? = view
            while let current = ancestor {
                guard !current.isHidden, current.alpha > 0 else { return nil }
                ancestor = current.superview
            }
            return view.convert(view.bounds, to: window)
        }
        let controller = window.rootViewController.flatMap { tabController(in: $0) }
        let content = controller?.bottomAccessory?.contentView
        // These public UIKit views are additional evidence. They are not a guessed
        // fixed-height slot, and an unavailable view cannot replace a required probe.
        return BottomChromeMeasurement(tabBar: bar, player: player,
                                       nativeContent: visibleFrame(content),
                                       nativeContainer: visibleFrame(content?.superview))
    }
}

private struct BottomChromeFrameProbe: UIViewRepresentable {
    let frames: BottomChromeFrames
    let name: String

    func makeUIView(context: Context) -> UIView {
        let view = UIView()
        view.isUserInteractionEnabled = false
        frames.register(view, name: name, environment: context.environment)
        return view
    }

    func updateUIView(_ view: UIView, context: Context) {
        frames.register(view, name: name, environment: context.environment)
    }
}

private struct BottomChromeFixture: View {
    let frames: BottomChromeFrames
    let playback: PlaybackController
    let player: BottomChromePlayer
    let nativeAccessory: Bool
    @Environment(\.dynamicTypeSize) private var textSize
    @EnvironmentObject private var store: LibraryStore
    @State private var selection = BluefinCategory.home.rawValue

    private var usesNativeAccessory: Bool {
        nativeAccessory && BluefinPlayerPlacement.usesNativeAccessory(at: textSize)
    }

    var body: some View {
        BluefinNativeTabs(selection: $selection, compact: true,
                         categories: BluefinTabLayout(savedOrder: "").visible(compact: true)) { category in
            if category == .home {
                if usesNativeAccessory {
                    page
                } else {
                    BluefinBottomChromeLayout { page } chrome: { miniPlayer }
                }
            } else {
                Color.clear
            }
        } more: {
            Color.clear
        }
        .modifier(BluefinNativeBottomAccessory(enabled: usesNativeAccessory && player != .none) {
            if usesNativeAccessory { miniPlayer }
        })
        .background(BluefinStyle.background)
    }

    private var page: some View {
        BluefinNavigation {
            ScrollViewReader { reader in
                ScrollView {
                    VStack(alignment: .leading, spacing: 16) {
                        ForEach(0..<18) { number in
                            Text("Library row \(number + 1)").font(.body)
                        }
                        Button("Last page action") {}.buttonStyle(.borderedProminent)
                            .frame(minHeight: 44).id("last-action")
                            .background(BottomChromeFrameProbe(frames: frames, name: "action"))
                    }
                    .frame(maxWidth: .infinity, alignment: .leading).padding(16)
                }
                .background(BottomChromeFrameProbe(frames: frames, name: "viewport"))
                .navigationTitle("Library")
                .onAppear {
                    frames.scrollToLastAction = { reader.scrollTo("last-action", anchor: .bottom) }
                }
            }
        }
    }

    private var miniPlayer: some View {
        Group {
            switch player {
            case .none: EmptyView()
            case .local:
                if #available(iOS 26, *), usesNativeAccessory {
                    MusicNativeAccessory(playback: playback)
                } else {
                    MusicMiniPlayer(playback: playback)
                }
            case .appleMusic:
                if #available(iOS 26, *), usesNativeAccessory {
                    BottomChromeAppleMusicNativePlayer()
                } else {
                    Self.appleMusicContent(native: false)
                }
            case .deviceMusic:
                DeviceMusicAccessory.playerContent(model: store.deviceMusic, player: playback,
                                                   nativeAccessory: usesNativeAccessory)
            }
        }
        .background(BottomChromeFrameProbe(frames: frames, name: "player"))
    }

    static func appleMusicContent(native: Bool, inline: Bool = false) -> some View {
        AppleMusicMiniPlayerContent(artwork: nil, title: "A song from the music library",
            subtitle: "Apple Music · The artist", playing: false, changingPlayback: false,
            nativeAccessory: native, inline: inline, open: {}, toggle: {}, next: {})
    }
}

@available(iOS 26, *)
private struct BottomChromeAppleMusicNativePlayer: View {
    @Environment(\.tabViewBottomAccessoryPlacement) private var placement
    var body: some View {
        BottomChromeFixture.appleMusicContent(native: true, inline: placement == .inline)
    }
}
#endif
