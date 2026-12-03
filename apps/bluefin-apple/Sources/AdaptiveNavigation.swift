import SwiftUI
import CoreGraphics

private struct BluefinShowHomeKey: EnvironmentKey {
    static let defaultValue: (() -> Void)? = nil
}
private struct BluefinConnectKey: EnvironmentKey {
    static let defaultValue: (() -> Void)? = nil
}
private struct BluefinExploreKey: EnvironmentKey {
    static let defaultValue: ((BluefinCategory) -> Void)? = nil
}

private struct BluefinLandscapeShelvesKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var bluefinLandscapeShelves: Bool {
        get { self[BluefinLandscapeShelvesKey.self] }
        set { self[BluefinLandscapeShelvesKey.self] = newValue }
    }
    var bluefinExplore: ((BluefinCategory) -> Void)? {
        get { self[BluefinExploreKey.self] }
        set { self[BluefinExploreKey.self] = newValue }
    }
    var bluefinConnect: (() -> Void)? {
        get { self[BluefinConnectKey.self] }
        set { self[BluefinConnectKey.self] = newValue }
    }
    var bluefinShowHome: (() -> Void)? {
        get { self[BluefinShowHomeKey.self] }
        set { self[BluefinShowHomeKey.self] = newValue }
    }
}

/// Navigation follows the current scene, including resized and folded windows.
struct BluefinNavigation<Content: View>: View {
    private let content: Content
    #if os(tvOS)
    @State private var path: [MediaDestination] = []
    #endif
    init(@ViewBuilder content: () -> Content) { self.content = content() }
    @ViewBuilder var body: some View {
        if #available(iOS 16, tvOS 16, *) {
            #if os(tvOS)
            TVMediaNavigation(path: $path) { content }
            #else
            NavigationStack { content.bluefinNavigationChrome() }.bluefinScreenSurface()
            #endif
        } else {
            NavigationView { content }.navigationViewStyle(.stack).bluefinScreenSurface()
        }
    }
}

#if !os(tvOS)
struct BluefinTabBarVisibility: ViewModifier {
    let hidden: Bool

    @ViewBuilder func body(content: Content) -> some View {
        if #available(iOS 16, macCatalyst 16, visionOS 1, *) {
            content.toolbar(hidden ? .hidden : .automatic, for: .tabBar)
        } else {
            content
        }
    }
}

struct BluefinTabLayout {
    static let more = -1
    static let defaultOrder: [BluefinCategory] = [.home, .shows, .movies, .music, .sports, .liveTV]
    static let visibleCount = 4

    let order: [BluefinCategory]

    init(savedOrder: String) {
        var seen = Set<BluefinCategory>()
        let requested = savedOrder.split(separator: ",").compactMap { Int($0) }
            .compactMap(BluefinCategory.init(rawValue:))
        order = (requested + Self.defaultOrder).filter { seen.insert($0).inserted }
    }

    var overflow: ArraySlice<BluefinCategory> { order.dropFirst(Self.visibleCount) }

    func visible(compact: Bool) -> [BluefinCategory] {
        compact ? Array(order.prefix(Self.visibleCount)) : order
    }

    func selection(_ selected: Int, compact: Bool) -> Int {
        if compact && overflow.contains(where: { $0.rawValue == selected }) { return Self.more }
        if !compact && selected == Self.more { return BluefinCategory.home.rawValue }
        return selected
    }

    func moving(from offsets: IndexSet, to destination: Int) -> String {
        var updated = order
        updated.move(fromOffsets: offsets, toOffset: destination)
        return updated.map { String($0.rawValue) }.joined(separator: ",")
    }
}

/// The system tab view owns safe areas. Compact navigation uses an explicit
/// More destination so opening a nested screen always changes Bluefin's route.
struct BluefinNativeTabs<Content: View, More: View>: View {
    @Binding var selection: Int
    let compact: Bool
    let categories: [BluefinCategory]
    @ViewBuilder let content: (BluefinCategory) -> Content
    @ViewBuilder let more: () -> More

    @ViewBuilder var body: some View {
        if #available(iOS 18.0, macCatalyst 18.0, visionOS 2.0, *) {
            TabView(selection: $selection) {
                ForEach(categories) { category in
                    Tab(category.title, systemImage: category.symbol, value: category.rawValue) {
                        tabContent(category)
                    }
                }
                if compact {
                    Tab("More", systemImage: "ellipsis", value: BluefinTabLayout.more) { more() }
                }
            }
            .tabViewStyle(.sidebarAdaptable)
        } else {
            TabView(selection: $selection) {
                ForEach(categories) { category in
                    tabContent(category)
                        .tabItem { Label(category.title, systemImage: category.symbol) }
                        .tag(category.rawValue)
                }
                if compact {
                    more()
                        .tabItem { Label("More", systemImage: "ellipsis") }
                        .tag(BluefinTabLayout.more)
                }
            }
        }
    }

    @ViewBuilder private func tabContent(_ category: BluefinCategory) -> some View {
        if #available(iOS 17.0, macCatalyst 17.0, macOS 14.0, visionOS 1.0, *) {
            content(category)
                // Scroll margins reach through navigation containers and add to
                // the native tab bar and player safe area without moving either.
                .contentMargins(.bottom, 16, for: .scrollContent)
        } else {
            content(category)
                .safeAreaInset(edge: .bottom, spacing: 0) {
                    Color.clear.frame(height: 16)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
        }
    }
}
#endif

/// Expanded text needs a measured player height outside the native accessory slot.
enum BluefinPlayerPlacement {
    static func usesNativeAccessory(at textSize: DynamicTypeSize) -> Bool {
        #if os(iOS)
        if #available(iOS 26.0, macCatalyst 26.0, *) {
            return !textSize.isAccessibilitySize
        }
        #endif
        return false
    }
}

#if os(iOS)
/// Custom players use the native accessory's material and reserved content area.
struct BluefinNativeBottomAccessory<Accessory: View>: ViewModifier {
    let enabled: Bool
    @ViewBuilder let accessory: () -> Accessory
    @Environment(\.dynamicTypeSize) private var textSize

    private var usesNativeAccessory: Bool {
        enabled && BluefinPlayerPlacement.usesNativeAccessory(at: textSize)
    }

    @ViewBuilder func body(content: Content) -> some View {
        if #available(iOS 26.1, macCatalyst 26.1, *) {
            content.tabViewBottomAccessory(isEnabled: usesNativeAccessory) { accessory() }
        } else if #available(iOS 26.0, macCatalyst 26.0, *) {
            content.tabViewBottomAccessory {
                if usesNativeAccessory { accessory() }
            }
        } else {
            content
        }
    }
}
#endif

enum MediaDestination: Hashable {
    case detail(MediaItem)
    case searchResult(MediaItem, query: String, accountContext: UUID)
    case trailers(String)
    case collections
    case collection(title: String, parent: MediaItem?, types: String?)
    case account
    case trailerCatalog
    case channel(MediaItem)
    case channels
    case guide
    case musicCollection(MediaItem, type: String)
    case rights
    #if os(tvOS)
    case description(title: String, text: String)
    #endif

    @ViewBuilder func screen(back: (() -> Void)? = nil) -> some View {
        switch self {
        case .detail(let item): DetailView(item: item, onBack: back)
        case .searchResult(let item, let query, let context):
            HomeSearchDestination(item: item, query: query, accountContext: context, onBack: back)
        case .trailers(let id): TrailersDetailView(itemID: id, onBack: back)
        case .collections: LibrariesView().bluefinBackNavigation(back)
        case .collection(let title, let parent, let types):
            ItemGrid(title: title, parent: parent, includeItemTypes: types).bluefinBackNavigation(back)
        case .account: SettingsView().bluefinBackNavigation(back)
        case .trailerCatalog: TrailersView(onBack: back)
        case .channel(let channel): LiveChannelView(channel: channel).bluefinBackNavigation(back)
        case .channels: LiveTVView().bluefinBackNavigation(back)
        case .guide: LiveGuideView().bluefinBackNavigation(back)
        case .musicCollection(let item, let type):
            MusicCollection(title: item.title, type: type, parent: item).bluefinBackNavigation(back)
        case .rights: AuthorizedUseView().bluefinBackNavigation(back)
        #if os(tvOS)
        case .description(let title, let text): TVDescriptionScreen(title: title, text: text).bluefinBackNavigation(back)
        #endif
        }
    }
}

struct MediaNavigationLink<Label: View>: View {
    let destination: MediaDestination
    @ViewBuilder let label: () -> Label

    var body: some View {
        #if os(tvOS)
        if #available(tvOS 16, *) {
            NavigationLink(value: destination, label: label)
        } else {
            NavigationLink(destination: destination.screen(), label: label)
        }
        #else
        NavigationLink(destination: destination.screen(), label: label)
        #endif
    }
}

#if os(tvOS)
private struct TVDescriptionScreen: View {
    let title: String
    let text: String
    @Namespace private var readingFocus

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 24) {
                Text(title).font(.largeTitle.bold()).accessibilityAddTraits(.isHeader)
                ForEach(Array(Self.blocks(text).enumerated()), id: \.offset) { index, block in
                    Text(block)
                        .font(.body).lineSpacing(8)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.vertical, 10)
                        .focusable()
                        .prefersDefaultFocus(index == 0, in: readingFocus)
                }
            }
            .frame(maxWidth: 1160).frame(maxWidth: .infinity).padding(44)
            .focusSection()
        }
        .focusScope(readingFocus)
    }

    static func blocks(_ text: String) -> [String] {
        text.split(separator: "\n").flatMap { paragraph -> [String] in
            var remaining = paragraph
            var result: [String] = []
            while !remaining.isEmpty {
                let part = remaining.prefix(480)
                let end = part.endIndex == remaining.endIndex
                    ? part.endIndex : part.lastIndex(where: \.isWhitespace) ?? part.endIndex
                let boundary = end == remaining.startIndex ? part.endIndex : end
                let block = remaining[..<boundary].trimmingCharacters(in: .whitespaces)
                if !block.isEmpty { result.append(block) }
                remaining = remaining[boundary...].drop(while: \.isWhitespace)
            }
            return result
        }
    }
}

@available(tvOS 16, *)
struct TVMediaNavigation<Content: View>: View {
    @Binding var path: [MediaDestination]
    @ViewBuilder let content: () -> Content

    var body: some View {
        NavigationStack(path: $path) {
            content()
                .navigationDestination(for: MediaDestination.self) { destination in
                    destination.screen {
                        guard path.last == destination else { return }
                        path.removeLast()
                    }
                }
        }
    }
}

private struct TVBackControl: ViewModifier {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.bluefinShowHome) private var showHome
    let action: (() -> Void)?
    private func goBack() {
        if let action { action() }
        else { dismiss() }
    }
    func body(content: Content) -> some View {
        content
            .safeAreaInset(edge: .top, spacing: 0) {
                HStack(spacing: BluefinTVLayout.controlSpacing) {
                    Button(action: goBack) { Label("Back", systemImage: "chevron.left") }
                        .accessibilityIdentifier("bluefinBack")
                    if let showHome {
                        Button(action: showHome) { Label("Home", systemImage: "house") }
                            .accessibilityIdentifier("bluefinHome")
                    }
                    Spacer()
                }
                .bluefinActionStyle()
                .padding(.horizontal, BluefinTVLayout.contentInset)
                .padding(.vertical, 12)
                .focusSection()
            }
            .onExitCommand(perform: goBack)
    }
}
#endif

private struct BluefinHomeControl: ViewModifier {
    @Environment(\.bluefinShowHome) private var showHome

    func body(content: Content) -> some View {
        content.toolbar {
            if let showHome {
                ToolbarItem(placement: .primaryAction) {
                    Button(action: showHome) { Label("Home", systemImage: "house") }
                        .accessibilityIdentifier("bluefinHome")
                }
            }
        }
    }
}

extension View {
    /// TV tasks need a landscape screen. Phones retain their native sheet and
    /// dismissal lifecycle, including picker-to-passkey handoffs.
    @ViewBuilder func bluefinUtilityPresentation<Item: Identifiable, Content: View>(
        item: Binding<Item?>, onDismiss: (() -> Void)? = nil,
        @ViewBuilder content: @escaping (Item) -> Content
    ) -> some View {
        #if os(tvOS)
        fullScreenCover(item: item, onDismiss: onDismiss) { destination in
            content(destination).background(BluefinBackground())
        }
        #else
        sheet(item: item, onDismiss: onDismiss, content: content)
        #endif
    }

    @ViewBuilder func bluefinUtilityPresentation<Content: View>(
        isPresented: Binding<Bool>, onDismiss: (() -> Void)? = nil,
        @ViewBuilder content: @escaping () -> Content
    ) -> some View {
        #if os(tvOS)
        fullScreenCover(isPresented: isPresented, onDismiss: onDismiss) {
            content().background(BluefinBackground())
        }
        #else
        sheet(isPresented: isPresented, onDismiss: onDismiss, content: content)
        #endif
    }

    /// One presented Connect route owns its Back and Done actions at every step.
    @ViewBuilder func bluefinConnectControls(back: (() -> Void)? = nil,
                                            done: @escaping () -> Void) -> some View {
        #if os(tvOS)
        safeAreaInset(edge: .top, spacing: 0) {
            HStack {
                if let back {
                    Button(action: back) { Label("Back", systemImage: "chevron.left") }
                        .accessibilityIdentifier("bluefinConnectBack")
                }
                Spacer()
                Button("Done", action: done).accessibilityIdentifier("bluefinConnectDone")
            }
            .bluefinActionStyle()
            .padding(.horizontal, BluefinTVLayout.contentInset).padding(.vertical, 12)
            .focusSection()
        }
        .onExitCommand { if let back { back() } else { done() } }
        #else
        navigationBarBackButtonHidden(back != nil)
            .toolbar {
                if let back {
                    ToolbarItem(placement: .cancellationAction) {
                        Button(action: back) { Label("Back", systemImage: "chevron.left") }
                            .accessibilityIdentifier("bluefinConnectBack")
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done", action: done).accessibilityIdentifier("bluefinConnectDone")
                }
            }
        #endif
    }

    @ViewBuilder func bluefinNavigationChrome() -> some View {
        #if os(iOS)
        if #available(iOS 26, *) {
            // Let native scroll-edge chrome place the large title and glass controls.
            self
        } else if #available(iOS 16, *) {
            self.toolbarBackground(BluefinStyle.background, for: .navigationBar)
                .toolbarBackground(.visible, for: .navigationBar)
        } else { self }
        #else
        self
        #endif
    }

    @ViewBuilder func bluefinNavigationTitle(_ title: String, visible: Bool) -> some View {
        if visible { navigationTitle(title) }
        else { self }
    }

    @ViewBuilder func bluefinBackNavigation(_ action: (() -> Void)? = nil) -> some View {
        #if os(tvOS)
        modifier(TVBackControl(action: action))
        #else
        modifier(BluefinHomeControl())
        #endif
    }
}

struct TVWelcomeView: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.dismiss) private var dismiss
    @State private var meshPairing = false
    @State private var publicSearch = false
    @Namespace private var signInFocus
    #if os(iOS) && !targetEnvironment(macCatalyst)
    @ObservedObject private var watch = WatchCompanion.shared
    #endif

    private var maximumWidth: CGFloat {
        #if os(tvOS)
        680
        #else
        520
        #endif
    }
    private var inset: CGFloat {
        #if os(tvOS)
        80
        #else
        48
        #endif
    }

    var body: some View {
        BluefinNavigation {
            GeometryReader { geometry in
                ScrollView(.vertical, showsIndicators: false) {
                    VStack(spacing: 30) {
                        HStack(spacing: 16) {
                            BluefinMark().frame(width: 38, height: 38)
                            Text("Bluefin").font(.system(size: 56, weight: .bold, design: .rounded))
                        }.accessibilityAddTraits(.isHeader)
                        VStack(spacing: 24) {
                            Text("Scan a Bluefin QR code or enter its connection code. Bluefin automatically creates or reuses this device’s built-in identity key.")
                                .multilineTextAlignment(.center).foregroundStyle(.secondary)
                            Button { meshPairing = true } label: {
                                AccountActionLabel(title: store.requiresNativeReconnect
                                    ? "Reconnect saved library" : "Connect with QR or code", primary: true)
                            }
                            .accountButtonStyle(primary: true).accountDefaultFocus(signInFocus)
                            .accessibilityIdentifier("meshPairing")
                            .disabled(store.signingOut)
                            Button { publicSearch = true } label: { AccountActionLabel(title: "Search media") }
                                .accountButtonStyle().accessibilityIdentifier("publicTVSearch")
                            #if !os(tvOS)
                            Button { store.deviceMusicVisible = true } label: { AccountActionLabel(title: "Music on this device") }
                                .accountButtonStyle().accessibilityIdentifier("ownedMusicOpen")
                            #endif
                            if let problem = store.error {
                                Text(problem).font(.callout).foregroundStyle(.secondary)
                                    .multilineTextAlignment(.center)
                            }
                            #if os(iOS) && !targetEnvironment(macCatalyst)
                            if let problem = watch.cleanupProblem {
                                Text(problem).font(.footnote).foregroundStyle(.secondary)
                            }
                            #endif
                        }.accountFocusSection()
                        HStack(spacing: 24) {
                            if store.canExploreSampleLibrary {
                                Button { store.explore() } label: { AccountActionLabel(title: "Sample library") }
                                    .accountButtonStyle().accessibilityIdentifier("explorePreview")
                            }
                            MediaNavigationLink(destination: .rights) { AccountActionLabel(title: "Libraries and rights") }
                                .accountButtonStyle()
                        }.accountFocusSection()
                    }
                    .frame(width: min(maximumWidth, max(1, geometry.size.width - inset)))
                    .padding(.vertical, 34).frame(minHeight: geometry.size.height)
                    .frame(maxWidth: .infinity)
                }
            }
            .background(BluefinBackground()).accountFocusScope(signInFocus)
            .navigationTitle("Bluefin Connect")
            #if os(tvOS)
            .bluefinBackNavigation { dismiss() }
            #else
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } } }
            #endif
        }
        .onChange(of: store.signedIn) { connected in if connected { dismiss() } }
        .sheet(isPresented: $meshPairing) { MeshPairingView().environmentObject(store) }
        .sheet(isPresented: $publicSearch) { PublicTitleSearchView() }
    }
}

private struct AccountActionLabel: View {
    let title: String
    var primary = false
    #if os(tvOS)
    @Environment(\.isFocused) private var focused
    @Environment(\.isEnabled) private var enabled
    #endif
    var body: some View {
        #if os(tvOS)
        Text(title)
            .font(.callout.weight(primary ? .semibold : .medium))
            .foregroundStyle(focused && enabled ? BluefinStyle.onPrimary : BluefinStyle.text.opacity(enabled ? 1 : 0.55))
            .padding(.horizontal, 24).padding(.vertical, 16)
            .frame(maxWidth: primary ? .infinity : nil)
            .background(focused && enabled ? BluefinStyle.primaryFill : (primary && enabled ? BluefinStyle.hover : BluefinStyle.secondaryBackground),
                        in: Capsule())
        #else
        Text(title).frame(maxWidth: primary ? .infinity : nil)
        #endif
    }
}

private extension View {
    @ViewBuilder func accountButtonStyle(primary: Bool = false) -> some View {
        #if os(tvOS)
        buttonStyle(.plain)
        #else
        if primary { buttonStyle(.borderedProminent).tint(BluefinStyle.primaryFill).foregroundStyle(BluefinStyle.onPrimary) }
        else { buttonStyle(.bordered) }
        #endif
    }

    @ViewBuilder func accountFocusSection() -> some View {
        #if os(tvOS)
        focusSection()
        #else
        self
        #endif
    }

    @ViewBuilder func accountFocusScope(_ scope: Namespace.ID) -> some View {
        #if os(tvOS)
        focusScope(scope)
        #else
        self
        #endif
    }

    @ViewBuilder func accountDefaultFocus(_ scope: Namespace.ID) -> some View {
        #if os(tvOS)
        prefersDefaultFocus(true, in: scope)
        #else
        self
        #endif
    }
}

struct AccountOptions: Decodable, Sendable {
    var allowSignups = false
    var quickConnect = false
    var passkeys = false
}

struct AccountOptionsDiscovery: Sendable {
    var choices = AccountOptions()
    var discoveryFailed = false
}

struct AccountHTTP: Sendable {
    let server: String
    let device: String
    let allowHttp: Bool

    private struct StatusFailure: LocalizedError {
        let code: Int
        var errorDescription: String? { "Server returned HTTP \(code)." }
    }

    private final class StopRedirects: NSObject, URLSessionTaskDelegate {
        func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                        newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
            completionHandler(nil)
        }
    }

    private static let client: URLSession = {
        let settings = URLSessionConfiguration.ephemeral
        settings.httpShouldSetCookies = false
        settings.urlCache = nil
        settings.timeoutIntervalForRequest = 12
        settings.timeoutIntervalForResource = 18
        return URLSession(configuration: settings, delegate: StopRedirects(), delegateQueue: nil)
    }()

    func get<T: Decodable>(_ endpoint: String) async throws -> T {
        try JSONDecoder().decode(T.self, from: await request(endpoint, body: nil))
    }

    func discoverOptions() async -> AccountOptionsDiscovery {
        let discoveryFailed: Bool
        do {
            let options: AccountOptions = try await get("Bluefin/Accounts/Options")
            return AccountOptionsDiscovery(choices: options)
        } catch let failure as StatusFailure where failure.code == 404 || failure.code == 405 {
            discoveryFailed = false
        } catch {
            discoveryFailed = true
        }
        guard !Task.isCancelled else { return AccountOptionsDiscovery() }
        let legacy: Bool? = try? await get("QuickConnect/Enabled")
        return AccountOptionsDiscovery(choices: AccountOptions(quickConnect: legacy == true),
                                       discoveryFailed: discoveryFailed)
    }

    func post<T: Decodable>(_ endpoint: String, body: some Encodable) async throws -> T {
        try JSONDecoder().decode(T.self, from: await request(endpoint, body: JSONEncoder().encode(body)))
    }

    func write(_ endpoint: String, body: some Encodable) async throws {
        _ = try await request(endpoint, body: JSONEncoder().encode(body))
    }

    private func request(_ endpoint: String, body: Data?) async throws -> Data {
        guard let parts = URLComponents(string: server),
              let scheme = parts.scheme?.lowercased(),
              (scheme == "https" || (allowHttp && scheme == "http")),
              parts.host != nil, parts.user == nil, parts.password == nil,
              parts.query == nil, parts.fragment == nil, let base = parts.url else {
            throw BluefinError.message("Enter a valid server address.")
        }
        let url = endpoint.split(separator: "/").reduce(base) { $0.appendingPathComponent(String($1)) }
        #if os(tvOS)
        let platform = "Apple TV"
        #elseif os(visionOS)
        let platform = "Apple Vision Pro"
        #elseif targetEnvironment(macCatalyst)
        let platform = "Mac"
        #else
        let platform = "iOS"
        #endif
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        request.setValue("MediaBrowser Client=\"Bluefin\", Device=\"\(platform)\", DeviceId=\"\(device)\", Version=\"0.1.0\"", forHTTPHeaderField: "Authorization")
        if let body {
            request.httpMethod = "POST"
            request.httpBody = body
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        let (data, response) = try await Self.client.data(for: request)
        guard let status = (response as? HTTPURLResponse)?.statusCode else {
            throw BluefinError.message("The server did not return an HTTP response.")
        }
        guard (200..<300).contains(status) else {
            throw StatusFailure(code: status)
        }
        guard data.count <= 65536 else { throw BluefinError.message("Server response too large.") }
        return data
    }
}

#if os(tvOS)
struct TVHomeView: View {
    @EnvironmentObject private var store: LibraryStore
    @Binding var shelfItem: MediaItem?
    @ObservedObject var sports: SportsStore

    private var shelfIsPresented: Binding<Bool> {
        Binding(get: { shelfItem != nil }, set: { if !$0 { shelfItem = nil } })
    }

    @ViewBuilder var body: some View {
        if #available(tvOS 16, *) {
            home.navigationDestination(isPresented: shelfIsPresented) {
                if let shelfItem { DetailView(item: shelfItem) }
            }
        } else {
            home.background {
                NavigationLink(isActive: shelfIsPresented) {
                    if let shelfItem { DetailView(item: shelfItem) }
                } label: { EmptyView() }
            }
        }
    }

    private var home: some View {
        GeometryReader { viewport in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: BluefinTVLayout.sectionSpacing) {
                    BluefinTVBrandHeading()
                    if store.preview {
                        Label("Sample library", systemImage: "sparkles")
                            .font(.callout).foregroundStyle(.secondary)
                            .padding(.horizontal, BluefinTVLayout.contentInset)
                    }
                    if let featured = store.home.resume.first ?? store.home.featured {
                        TVFeaturedItem(item: featured, height: min(460, max(320, viewport.size.height * 0.46)))
                    }
                    if (store.loading || (!store.initialHomeLoaded && !store.preview)) && store.home.latest.isEmpty && store.home.resume.isEmpty && store.home.nextUp.isEmpty {
                        ProgressView("Loading your library").padding(.horizontal, BluefinTVLayout.contentInset)
                    }
                    if !store.home.resume.isEmpty { MediaShelf(title: "Continue watching", items: store.home.resume, landscape: true) }
                    if !store.home.nextUp.isEmpty { MediaShelf(title: "Up next", items: store.home.nextUp, landscape: true) }
                    ForEach(store.home.recommendations) { shelf in
                        if !shelf.items.isEmpty { MediaShelf(title: shelf.title, items: shelf.items) }
                    }
                    let movies = store.home.latest.filter { $0.Type == "Movie" }
                    let shows = store.home.latest.filter { ["Series", "Season", "Episode"].contains($0.Type ?? "") }
                    if !movies.isEmpty { MediaShelf(title: store.homeFromCatalog ? "Movies" : "Recently added movies", items: movies) }
                    if !shows.isEmpty { MediaShelf(title: store.homeFromCatalog ? "TV Shows" : "Recently added shows", items: shows) }
                    if !store.preview { HomePersonalSources() }
                    if let issue = store.libraryProblem {
                        VStack(alignment: .leading, spacing: 12) {
                            Label(issue, systemImage: "arrow.clockwise").font(.callout).foregroundStyle(.secondary).lineLimit(2)
                            Button("Refresh library") { Task { await store.refresh() } }.disabled(store.loading)
                        }.padding(.horizontal, BluefinTVLayout.contentInset)
                    }
                    if !store.preview {
                        NavigationLink(destination: FreeLibraryDirectoryView()) {
                            Label("Free libraries", systemImage: "books.vertical")
                        }
                        .bluefinActionStyle()
                        .padding(.horizontal, BluefinTVLayout.contentInset)
                        .accessibilityIdentifier("homeFreeLibraries")
                    }
                    if !store.preview {
                        FreeLibraryShelves(scope: .all, viewport: viewport.size)
                        if sports.feed == nil {
                            NavigationLink(destination: SportsDashboard(sports: sports).bluefinBackNavigation()) {
                                Label("Sports guide", systemImage: "sportscourt")
                            }.bluefinActionStyle().padding(.horizontal, BluefinTVLayout.contentInset)
                        }
                        SportsHomeSection(sports: sports)
                    }
                    NavigationLink(destination: LibrarySourcePicker().bluefinBackNavigation()) {
                        Label("Add to Library", systemImage: "plus.circle")
                    }
                    .bluefinActionStyle()
                    .padding(.horizontal, BluefinTVLayout.contentInset)
                    .accessibilityIdentifier("homeAddToLibrary")
                }.padding(.vertical, 24)
            }
        }
        .background(BluefinBackground())
    }
}

private struct TVFeaturedItem: View {
    @EnvironmentObject private var store: LibraryStore
    let item: MediaItem
    let height: CGFloat

    var body: some View {
        ZStack(alignment: .bottomLeading) {
            Artwork(item: item, backdrop: true, thumbnailWidth: 1440, showsFallbackSymbol: false)
            LinearGradient(colors: [BluefinStyle.deepNavy.opacity(0.97), BluefinStyle.deepNavy.opacity(0.50), .clear],
                           startPoint: .bottomLeading, endPoint: .topTrailing)
            VStack(alignment: .leading, spacing: 14) {
                Text(item.displayTitle).font(.largeTitle.weight(.bold)).lineLimit(2)
                if !item.displaySubtitle.isEmpty { Text(item.displaySubtitle).font(.callout).foregroundStyle(BluefinStyle.moonSilver.opacity(0.8)) }
                if let overview = item.Overview, !overview.isEmpty {
                    Text(overview).font(.body).foregroundStyle(BluefinStyle.moonSilver.opacity(0.9)).lineLimit(2).frame(maxWidth: 780, alignment: .leading)
                }
                HStack(spacing: 20) {
                    if !item.isContainer {
                        Button { Task { await store.play(item) } } label: {
                            Label(item.resumeTicks > 0 ? "Resume" : "Play", systemImage: "play.fill")
                        }.bluefinActionStyle(primary: true).disabled(store.startingPlayback)
                    }
                    MediaNavigationLink(destination: .detail(item)) {
                        Text(item.Type == "Series" ? "Episodes" : "Details")
                    }.bluefinActionStyle()
                }
                .environment(\.colorScheme, .dark)
                .focusSection()
            }.foregroundStyle(BluefinStyle.moonSilver).padding(36)
        }.frame(height: height).clipShape(RoundedRectangle(cornerRadius: 28))
            .padding(.horizontal, BluefinTVLayout.contentInset)
    }
}

enum TVVideoLibraryKind {
    case movies, shows
    var title: String { self == .movies ? "Movies" : "TV Shows" }
    var itemType: String { self == .movies ? "Movie" : "Series" }
    var collectionType: String { self == .movies ? "movies" : "tvshows" }
    var icon: String { self == .movies ? "film" : "tv" }
}

struct TVVideoLibrary: View {
    @EnvironmentObject private var store: LibraryStore
    let kind: TVVideoLibraryKind

    var body: some View {
        let collections = store.libraries.filter { $0.CollectionType == kind.collectionType }
        ItemGrid(title: kind.title, parent: nil, includeItemTypes: kind.itemType, showsHeading: false)
            .safeAreaInset(edge: .top) {
                if collections.count > 1 {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 18) {
                            ForEach(collections) { collection in
                                MediaNavigationLink(destination: .collection(title: collection.title, parent: collection, types: kind.itemType)) {
                                    Label(collection.title, systemImage: kind.icon)
                                }.bluefinActionStyle()
                            }
                        }.padding(.horizontal, BluefinTVLayout.contentInset).padding(.vertical, 10)
                    }.background(BluefinStyle.background).focusSection()
                }
            }
            .background(BluefinBackground())
    }
}

struct TVEpisodeShelf: View {
    @EnvironmentObject private var store: LibraryStore
    let parent: MediaItem
    @State private var entries: [MediaItem] = []
    @State private var failure: String?
    @State private var loaded = false
    @State private var isSeasons = false
    @State private var hasMore = false
    @State private var retry = UUID()

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            if !loaded { ProgressView("Loading episodes") }
            if let failure {
                Text(failure).font(.callout).foregroundStyle(.secondary)
                Button("Try again") { retry = UUID() }
            } else if loaded && entries.isEmpty {
                Text("No episodes are available to this account.").foregroundStyle(.secondary)
            } else {
                if !entries.isEmpty {
                    MediaShelf(title: isSeasons ? "Seasons" : "Episodes", items: entries)
                }
                if hasMore {
                    MediaNavigationLink(destination: .collection(title: parent.title, parent: parent,
                                                                  types: isSeasons ? "Season" : "Episode")) {
                        Text(isSeasons ? "All seasons" : "All episodes")
                    }.buttonStyle(.bordered)
                }
            }
        }.task(id: retry) { await load() }
    }

    private func load() async {
        loaded = false; failure = nil
        defer { if !Task.isCancelled { loaded = true } }
        do {
            if parent.Type == "Series" {
                let seasons = try await store.items(parent: parent, includeItemTypes: "Season")
                try Task.checkCancellation()
                if !seasons.Items.isEmpty { show(seasons, seasons: true); return }
            }
            let episodes = try await store.items(parent: parent, includeItemTypes: "Episode")
            try Task.checkCancellation()
            show(episodes, seasons: false)
        } catch is CancellationError {} catch { failure = error.localizedDescription }
    }

    private func show(_ page: ItemPage, seasons: Bool) {
        isSeasons = seasons
        entries = page.Items.sorted {
            let left = ($0.ParentIndexNumber ?? 0, $0.IndexNumber ?? 0)
            let right = ($1.ParentIndexNumber ?? 0, $1.IndexNumber ?? 0)
            if left != right { return left < right }
            return $0.title.localizedStandardCompare($1.title) == .orderedAscending
        }
        hasMore = (page.TotalRecordCount ?? page.Items.count) > page.Items.count
    }
}
#endif

extension View {
    @ViewBuilder func bluefinMediaCardStyle() -> some View {
        #if os(tvOS)
        buttonStyle(.card).tint(BluefinStyle.brand).foregroundStyle(BluefinStyle.text)
        #else
        buttonStyle(.plain)
        #endif
    }
}
