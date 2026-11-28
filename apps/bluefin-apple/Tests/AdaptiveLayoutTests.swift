import XCTest
import SwiftUI
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class AdaptiveLayoutTests: XCTestCase {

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

    #if os(iOS)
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
        for (size, textSize, scheme, player, nativeAccessory) in scenarios {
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
                    .environment(\.accessibilityReduceMotion, true)
                    .environment(\.accessibilityReduceTransparency, true)
                    .environment(\.accessibilityDifferentiateWithoutColor, true)
                    .environment(\.colorSchemeContrast, .increased)
                    .preferredColorScheme(scheme))
            let window = UIWindow(windowScene: scene)
            window.frame = CGRect(origin: .zero, size: size)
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
                   let chrome = frames.chrome(in: window, hasPlayer: player != .none),
                   let viewport = frames.frame("viewport", in: window),
                   action.maxY + 10 <= chrome.minY, action.minY >= viewport.minY - 1 {
                    break
                }
                try await Task.sleep(nanoseconds: 25_000_000)
            }
            let action = try XCTUnwrap(frames.frame("action", in: window))
            let chrome = try XCTUnwrap(frames.chrome(in: window, hasPlayer: player != .none),
                                       "The actual system tab bar and expected player must be present")
            let viewport = try XCTUnwrap(frames.frame("viewport", in: window))
            XCTAssertGreaterThanOrEqual(action.minY, viewport.minY - 1,
                                        "The final action must be visible after scrolling")
            XCTAssertLessThanOrEqual(action.maxY, viewport.maxY + 1)
            XCTAssertLessThanOrEqual(action.maxY + 10, chrome.minY,
                                     "Navigation and playback controls must not cover the last page action")
            XCTAssertGreaterThan(chrome.height, 0)
            XCTAssertLessThanOrEqual(chrome.maxY, window.bounds.maxY + 1)
            if player != .none {
                let accessory = try XCTUnwrap(frames.frame("player", in: window))
                XCTAssertGreaterThanOrEqual(accessory.height, 44)
                XCTAssertGreaterThanOrEqual(accessory.minY, 0)
            }
            print("bottom_chrome size=\(Int(size.width))x\(Int(size.height)) type=\(textSize) player=\(player.rawValue) native=\(nativeAccessory) action=\(action) viewport=\(viewport) chrome=\(chrome)")
            let format = UIGraphicsImageRendererFormat()
            format.scale = 1
            let captured = UIGraphicsImageRenderer(size: size, format: format).image { context in
                window.layer.render(in: context.cgContext)
            }
            let attachment = XCTAttachment(image: captured)
            attachment.name = "Bottom action \(Int(size.width))x\(Int(size.height)) \(textSize) \(player.rawValue) native-\(nativeAccessory)"
            attachment.lifetime = .keepAlways
            add(attachment)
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
private enum BottomChromePlayer: String { case none, local, appleMusic }

@MainActor private final class BottomChromeFrames {
    private final class WeakView {
        weak var value: UIView?
        init(_ value: UIView) { self.value = value }
    }
    private var views: [String: WeakView] = [:]
    var scrollToLastAction: (() -> Void)?

    func register(_ view: UIView, name: String) { views[name] = WeakView(view) }

    func frame(_ name: String, in window: UIWindow) -> CGRect? {
        guard let view = views[name]?.value, view.window === window,
              !view.isHidden, view.bounds.width > 0, view.bounds.height > 0 else { return nil }
        return view.convert(view.bounds, to: window)
    }

    func chrome(in window: UIWindow, hasPlayer: Bool) -> CGRect? {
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
        guard hasPlayer else { return bar }
        guard let player = frame("player", in: window) else { return nil }
        return bar.union(player)
    }
}

private struct BottomChromeFrameProbe: UIViewRepresentable {
    let frames: BottomChromeFrames
    let name: String

    func makeUIView(context: Context) -> UIView {
        let view = UIView()
        view.isUserInteractionEnabled = false
        frames.register(view, name: name)
        return view
    }

    func updateUIView(_ view: UIView, context: Context) { frames.register(view, name: name) }
}

private struct BottomChromeFixture: View {
    let frames: BottomChromeFrames
    let playback: PlaybackController
    let player: BottomChromePlayer
    let nativeAccessory: Bool
    @State private var selection = BluefinCategory.home.rawValue

    var body: some View {
        BluefinNativeTabs(selection: $selection) { category in
            if category == .home {
                if nativeAccessory {
                    page
                } else {
                    BluefinBottomChromeLayout { page } chrome: { miniPlayer }
                }
            } else {
                Color.clear
            }
        }
        .modifier(BluefinNativeBottomAccessory(enabled: nativeAccessory && player != .none) {
            if nativeAccessory { miniPlayer }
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
                if #available(iOS 26, *), nativeAccessory {
                    MusicNativeAccessory(playback: playback)
                } else {
                    MusicMiniPlayer(playback: playback)
                }
            case .appleMusic:
                if #available(iOS 26, *), nativeAccessory {
                    BottomChromeAppleMusicNativePlayer()
                } else {
                    Self.appleMusicContent(native: false)
                }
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
