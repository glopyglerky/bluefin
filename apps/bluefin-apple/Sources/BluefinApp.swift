import SwiftUI
#if os(iOS)
import CoreSpotlight
#endif

@main struct BluefinApp: App {
    @StateObject private var store = LibraryStore()
    @AppStorage("bluefin.appearance") private var appearance = 0
    init() {
        let initialStore = LibraryStore()
        _store = StateObject(wrappedValue: initialStore)
        NativeIntegrations.attach(to: initialStore)
        BluefinStyle.configureChrome()
    }
    var body: some Scene {
        WindowGroup {
            RootView().environmentObject(store).foregroundStyle(BluefinStyle.text).tint(BluefinStyle.accent).preferredColorScheme(appearance == 1 ? .light : appearance == 2 ? .dark : nil)
                #if targetEnvironment(macCatalyst)
                .frame(minWidth: 680, minHeight: 480)
                #endif
        }
        #if targetEnvironment(macCatalyst)
        .commands { BluefinMacCommands(store: store) }
        #elseif os(visionOS)
        .defaultSize(width: 1100, height: 760)
        .windowResizability(.contentMinSize)
        #endif
    }
}

struct RootView: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var nearby = MeshNearbyBrowser()
    var body: some View {
        let accountContext = store.accountContext
        return Group {
            LibraryTabs()
        }
        .bluefinScreenSurface()
        #if os(iOS) || os(visionOS)
        .background {
            NativeVideoPresentation(playback: store.playback.flatMap { $0.item.Type == "Audio" ? nil : $0 }) { playback in
                guard store.playback === playback else { return }
                store.dismissPlayback()
                Task { await store.refresh() }
            }.frame(width: 0, height: 0)
        }
        #else
        .fullScreenCover(item: Binding(get: { store.playback?.item.Type == "Audio" ? nil : store.playback }, set: { if $0 == nil && store.playback?.item.Type != "Audio" { store.dismissPlayback() } }), onDismiss: { Task { await store.refresh() } }) { PlaybackScreen(playback: $0).environmentObject(store) }
        #endif
        .sheet(isPresented: $store.musicExpanded) {
            if let playback = store.playback, playback.item.Type == "Audio" { MusicPlayer(playback: playback).environmentObject(store).id(playback.id) }
        }
        .environmentObject(nearby)
        .task(id: store.signingOut ? nil : accountContext) {
            guard !Task.isCancelled, accountContext == store.accountContext else { return }
            store.appleMusic.bind(to: store)
        }
        #if !os(tvOS)
        .sheet(isPresented: $store.deviceMusicVisible) { DeviceMusicView().environmentObject(store) }
        #endif
        .task {
            MeshRevocationQueue.shared.watchConnectivity()
            Task { await MeshRevocationQueue.shared.retry() }
            NativeIntegrations.attach(to: store)
            #if os(iOS)
            if #available(iOS 16.0, *) { BluefinAppShortcuts.updateAppShortcutParameters() }
            #endif
        }
        .sheet(item: $store.meshPairing) { pairing in
            MeshPairingView(initialCode: pairing.code, reconnectTarget: pairing.target, reconnectContext: pairing.context)
                .environmentObject(store).environmentObject(nearby)
        }
        .onOpenURL { url in
            guard url.scheme == "bluefin", url.host == "connect" else { return }
            // The shared Rust parser validates the complete URL before any effect.
            store.openMeshPairing(code: url.absoluteString)
        }
        .onChange(of: scenePhase) { phase in
            if phase == .active { store.appleMusic.refreshIfConnected(); Task { await MeshRevocationQueue.shared.retry() } }
            Task { await store.handleMeshScene(phase) }
        }
        .task(id: store.signingOut ? nil : store.accountContext) {
            store.watchMeshConnectivity()
            NativeIntegrations.shared.rooms.connect(to: store)
        }
        .onAppear { nearby.updateContext(foreground: scenePhase != .background, paired: store.session?.meshSessionId != nil) }
        .onChange(of: scenePhase) { phase in
            nearby.updateContext(foreground: phase != .background, paired: store.session?.meshSessionId != nil)
        }
        .onChange(of: store.session?.meshSessionId) { reference in
            nearby.updateContext(foreground: scenePhase != .background, paired: reference != nil)
        }
        .task(id: nearby.revision.uuidString + (store.session?.meshSessionId ?? "")) {
            await nearby.refresh(store.session)
        }
        .task(id: store.signingOut ? nil : accountContext) {
            guard !Task.isCancelled, !store.signingOut, accountContext == store.accountContext else { return }
            await store.offline.connect(store.session, context: accountContext)
        }
        .task(id: store.initialHomeLoaded ? accountContext : nil) {
            guard !Task.isCancelled, !store.signingOut, accountContext == store.accountContext, store.initialHomeLoaded else { return }
            await store.sports.connect(store.session)
        }
        #if BLUEFIN_SHAREPLAY
        .safeAreaInset(edge: .bottom, spacing: 12) { NativeSharePlayControls().padding() }
        #endif
        #if os(iOS)
        .onContinueUserActivity(CSSearchableItemActionType) { activity in
            Task { do { try await NativeIntegrations.shared.continueSpotlight(activity) } catch { store.error = error.localizedDescription } }
        }
        #endif
        .alert("Bluefin", isPresented: Binding(get: { store.error != nil }, set: { if !$0 { store.error = nil } })) {
            Button("OK") { store.error = nil }
        } message: { Text(store.error ?? "") }
    }
}

struct QuickConnectView: View {
    let server: String
    let allowHttp: Bool
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.dismiss) private var dismiss
    @State private var code: String?
    @State private var problem: String?
    @State private var retry = UUID()
    var body: some View {
        NavigationView {
            VStack(spacing: 24) {
                Image(systemName: "key.viewfinder").font(.system(size: 50, weight: .light)).foregroundColor(BluefinStyle.accent).accessibilityHidden(true)
                Text("Quick Connect").font(.title2.bold())
                Text("Enter this code in another client signed in to your server.").multilineTextAlignment(.center).foregroundStyle(.secondary)
                if let code { Text(code).font(.system(size: 42, weight: .semibold, design: .monospaced)).tracking(6).accessibilityLabel("Quick Connect code, \(code.map(String.init).joined(separator: ", "))").accessibilityIdentifier("quickConnectCode") }
                if let problem { Text(problem).foregroundColor(.red).multilineTextAlignment(.center); Button("Try again") { retry = UUID() } }
                else { ProgressView(code == nil ? "Getting a code" : "Waiting for your approval") }
                Button("Cancel") { dismiss() }
            }.padding(32).frame(maxWidth: quickConnectWidth).frame(maxWidth: .infinity, maxHeight: .infinity)
                .navigationTitle("Quick Connect")
        }.navigationViewStyle(.stack)
        .task(id: retry) { await connect() }
    }
    private var quickConnectWidth: CGFloat {
        #if os(tvOS)
        920
        #else
        550
        #endif
    }
    private func connect() async {
        let context = store.accountContext
        guard !Task.isCancelled, !store.signingOut else { return }
        problem = nil; code = nil
        let fields: [String: Any] = ["server": server, "allowHttp": allowHttp, "deviceId": store.deviceId]
        do {
            let challenge: QuickConnectChallenge = try await RustBridge.call("quickConnectInitiate", fields: fields)
            try Task.checkCancellation()
            code = challenge.Code
            for _ in 0..<100 {
                try await Task.sleep(nanoseconds: 3_000_000_000)
                var request = fields; request["secret"] = challenge.Secret
                let status: QuickConnectChallenge = try await RustBridge.call("quickConnectStatus", fields: request)
                if status.Authenticated == true {
                    let result: LoginResult = try await RustBridge.call("quickConnectAuthenticate", fields: request)
                    try await store.acceptLogin(result, server: server, allowHttp: allowHttp, context: context)
                    dismiss()
                    return
                }
            }
            problem = "This code has expired. Request a new one to sign in."
        } catch is CancellationError {} catch { problem = error.localizedDescription }
    }
}

enum BluefinCategory: Int, CaseIterable, Identifiable {
    case home = 0, sports = 6, shows = 5, movies = 1, liveTV = 4, music = 2
    var id: Int { rawValue }
    var title: String {
        switch self {
        case .home: "Home"
        case .sports: "Sports"
        case .shows: "TV Shows"
        case .movies: "Movies"
        case .liveTV: "Live TV"
        case .music: "Music"
        }
    }
    var symbol: String {
        switch self {
        case .home: "house"
        case .sports: "sportscourt"
        case .shows: "tv"
        case .movies: "film"
        case .liveTV: "dot.radiowaves.left.and.right"
        case .music: "music.note"
        }
    }
    var videoItemType: String? {
        switch self { case .shows: "Series"; case .movies: "Movie"; default: nil }
    }
    var searchScope: UnifiedSearchScope {
        switch self {
        case .shows: .tvShows
        case .movies: .movies
        case .music: .music
        case .liveTV: .liveTv
        case .home, .sports: .all
        }
    }
}

private enum BluefinUtility: String, Identifiable {
    case search, collections, rooms, account, connect
    var id: String { rawValue }
}

struct LibraryTabs: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.dynamicTypeSize) private var textSize
    @State private var selectedTab = BluefinCategory.home.rawValue
    @State private var visitedTabs: Set<Int> = [BluefinCategory.home.rawValue]
    @State private var homeVisit = UUID()
    @State private var hadLibraryConnection = false
    @State private var utility: BluefinUtility?
    @State private var searchScope = UnifiedSearchScope.all
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    #endif
    #if os(tvOS)
    @State private var topShelfItem: MediaItem?
    @State private var topShelfRequest: URL?
    @State private var previousTab = BluefinCategory.home.rawValue
    #endif

    #if !os(tvOS)
    @AppStorage("bluefin.tabOrder") private var tabOrder = ""
    @State private var showingTabEditor = false
    private var tabLayout: BluefinTabLayout { BluefinTabLayout(savedOrder: tabOrder) }

    private var compactTabs: Bool {
        #if os(iOS) && !targetEnvironment(macCatalyst)
        return horizontalSizeClass == .compact
        #else
        return false
        #endif
    }

    private var tabSelection: Binding<Int> {
        Binding(get: { tabLayout.selection(selectedTab, compact: compactTabs) }, set: select)
    }
    #endif

    private func select(_ tab: Int) {
        #if !os(tvOS)
        if compactTabs && tab == BluefinTabLayout.more {
            selectedTab = tab
            return
        }
        #endif
        guard BluefinCategory(rawValue: tab) != nil else { return }
        visitedTabs.insert(tab)
        if tab == BluefinCategory.home.rawValue { showHome() }
        else { selectedTab = tab }
    }

    private func openSearch(category: BluefinCategory? = nil) {
        searchScope = category?.searchScope ?? .all
        utility = .search
    }

    private func showHome() {
        utility = nil
        #if os(tvOS)
        topShelfRequest = nil
        topShelfItem = nil
        #endif
        homeVisit = UUID()
        selectedTab = BluefinCategory.home.rawValue
    }

    var body: some View {
        navigation
            .environment(\.bluefinShowHome, showHome)
            .environment(\.bluefinConnect, { utility = .connect })
            .sheet(item: $utility) { destination in
                Group {
                    if destination == .connect {
                        TVWelcomeView()
                    } else {
                        BluefinNavigation {
                            #if os(tvOS)
                            utilityContent(destination).bluefinBackNavigation { utility = nil }
                            #else
                            utilityContent(destination)
                                .toolbar {
                                    ToolbarItem(placement: .cancellationAction) {
                                        Button("Done") { utility = nil }
                                    }
                                }
                            #endif
                        }
                    }
                }
                .environment(\.bluefinShowHome, showHome)
                .environment(\.bluefinConnect, { utility = .connect })
                .tint(BluefinStyle.accent)
                .foregroundStyle(BluefinStyle.text)
            }
            #if os(iOS) && !targetEnvironment(macCatalyst)
            .onOpenURL { url in
                guard let route = WidgetRoute.admitted(url, authenticated: store.session != nil, preview: store.preview) else { return }
                switch route {
                case .library: utility = .collections
                case .search: openSearch(category: .home)
                case .music, .liveTV: select(route.tab)
                }
            }
            #elseif os(tvOS)
            .background { TVTopShelfSync(sports: store.sports) }
            .onChange(of: selectedTab) { next in
                if previousTab == 0 && next != 0 {
                    topShelfItem = nil
                    homeVisit = UUID()
                }
                previousTab = next
            }
            .onOpenURL { topShelfRequest = $0 }
            .task(id: topShelfRequest) {
                guard let url = topShelfRequest, store.session != nil, !store.preview,
                      let id = TopShelfSnapshot.itemID(for: url) else { return }
                defer { if topShelfRequest == url { topShelfRequest = nil } }
                do {
                    let item = try await store.detail(MediaItem(Id: id))
                    try Task.checkCancellation()
                    selectedTab = BluefinCategory.home.rawValue
                    topShelfItem = item
                } catch is CancellationError {} catch {
                    store.error = "This title is no longer available."
                }
            }
            #endif
            .onAppear { hadLibraryConnection = store.signedIn }
            .onChange(of: store.accountContext) { _ in
                if hadLibraryConnection {
                    // Retire the old account's navigation, including private detail paths.
                    visitedTabs = [BluefinCategory.home.rawValue]
                    showHome()
                }
                hadLibraryConnection = store.signedIn
            }
            .onChange(of: store.signedIn) { connected in
                if connected && utility == .connect { utility = nil }
                hadLibraryConnection = connected
            }
            .task {
                NativeIntegrations.attach(to: store)
                NativeIntegrations.shared.openLibrary = { utility = .collections }
                if store.signedIn && !store.loading { await store.refresh() }
            }
    }

    @ViewBuilder private var navigation: some View {
        #if os(tvOS)
        BluefinBottomChromeLayout {
            HStack(alignment: .top, spacing: 0) {
                televisionSidebar
                ZStack {
                    ForEach(BluefinCategory.allCases) { category in
                        if visitedTabs.contains(category.rawValue) {
                            categoryNavigation(category)
                                .opacity(selectedTab == category.rawValue ? 1 : 0)
                                .allowsHitTesting(selectedTab == category.rawValue)
                                .accessibilityHidden(selectedTab != category.rawValue)
                                .disabled(selectedTab != category.rawValue)
                                .zIndex(selectedTab == category.rawValue ? 1 : 0)
                        }
                    }
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        } chrome: {
            miniPlayer
        }
        .background(BluefinStyle.background)
        #else
        nativeNavigation
            .background(BluefinStyle.background)
            .tint(BluefinStyle.accent)
            #if os(iOS)
            .modifier(NativeTabBarAccessory(appleMusic: store.appleMusic, deviceMusic: store.deviceMusic))
            #endif
        #endif
    }

    #if !os(tvOS)
    private var nativeNavigation: some View {
        BluefinNativeTabs(selection: tabSelection, compact: compactTabs, categories: tabLayout.visible(compact: compactTabs)) { category in
            nativeTabContent(category)
        } more: {
            moreContent
        }
        .onChange(of: compactTabs) { compact in
            if !compact && selectedTab == BluefinTabLayout.more {
                select(BluefinCategory.home.rawValue)
            }
        }
        .sheet(isPresented: $showingTabEditor) {
            tabEditor
        }
    }

    private var tabEditor: some View {
        BluefinNavigation {
            List {
                Section {
                    ForEach(tabLayout.order) { category in
                        Label(category.title, systemImage: category.symbol)
                            .listRowBackground(BluefinStyle.secondaryBackground)
                    }
                    .onMove { offsets, destination in
                        tabOrder = tabLayout.moving(from: offsets, to: destination)
                    }
                } footer: {
                    Text("The first four sections appear in the tab bar. The others appear in More.")
                }
            }
            .environment(\.editMode, .constant(.active))
            .navigationTitle("Edit Tabs")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { showingTabEditor = false }
                }
            }
        }
    }

    @ViewBuilder private var moreContent: some View {
        if let category = BluefinCategory(rawValue: selectedTab),
           tabLayout.overflow.contains(category) {
            nativeTabContent(category, returnToMore: true)
        } else {
            BluefinNavigation {
                List {
                    ForEach(tabLayout.overflow) { category in
                        Button { select(category.rawValue) } label: {
                            Label(category.title, systemImage: category.symbol)
                        }
                        .accessibilityIdentifier("more-\(category.rawValue)")
                        .listRowBackground(BluefinStyle.secondaryBackground)
                    }
                }
                .navigationTitle("More")
                .toolbar {
                    ToolbarItem(placement: .primaryAction) {
                        Button("Edit") { showingTabEditor = true }
                            .accessibilityIdentifier("editTabs")
                    }
                }
            }
        }
    }

    @ViewBuilder private func nativeTabContent(_ category: BluefinCategory, returnToMore: Bool = false) -> some View {
        if visitedTabs.contains(category.rawValue) {
            Group {
                if usesPlayerSafeAreaFallback && selectedTab == category.rawValue {
                    BluefinBottomChromeLayout {
                        categoryNavigation(category, returnToMore: returnToMore)
                    } chrome: {
                        miniPlayer
                    }
                } else {
                    categoryNavigation(category, returnToMore: returnToMore)
                }
            }
            .accessibilityIdentifier("category-\(category.rawValue)")
        } else {
            Color.clear
        }
    }

    private var usesPlayerSafeAreaFallback: Bool {
        !BluefinPlayerPlacement.usesNativeAccessory(at: textSize)
    }
    #endif

    private func categoryNavigation(_ category: BluefinCategory, returnToMore: Bool = false) -> some View {
        BluefinNavigation {
            #if os(tvOS)
            if category == .home && store.signedIn { categoryContent(category) }
            else {
                categoryContent(category)
                    .safeAreaInset(edge: .top, spacing: 0) {
                        HStack(spacing: 18) { Spacer(); utilityButtons }
                            .buttonStyle(.bordered).padding(.horizontal, 32).padding(.vertical, 10)
                            .background(BluefinStyle.background).focusSection()
                    }
            }
            #else
            categoryContent(category)
                .toolbar {
                    #if os(iOS)
                    if returnToMore {
                        ToolbarItem(placement: .navigationBarLeading) {
                            Button { select(BluefinTabLayout.more) } label: {
                                Label("More", systemImage: "chevron.left")
                            }.accessibilityIdentifier("backToMore")
                        }
                    }
                    #endif
                    if category != .music {
                        ToolbarItemGroup(placement: .primaryAction) { utilityButtons }
                    }
                }
            #endif
        }
        .id(category == .home ? homeVisit.uuidString : category.title)
        .environment(\.bluefinCategoryIsActive, selectedTab == category.rawValue)
    }

    @ViewBuilder private func categoryContent(_ category: BluefinCategory) -> some View {
        if category == .home && store.shouldShowPublicHome {
            PublicCatalogExploreView(title: "Home", showsWelcome: true,
                                     openMusic: { select(BluefinCategory.music.rawValue) })
        } else if category == .sports || category == .liveTV {
            if store.session != nil {
                connectedCategoryContent(category)
            } else if category == .sports {
                LibraryConnectionPrompt(title: "Sports",
                    message: "Connect Bluefin to see live scores, schedules and available channels.")
            } else {
                LibraryConnectionPrompt(title: "Live TV",
                    message: "Connect a library with Live TV to browse its channels and program guide.")
            }
        } else if !store.canBrowseLibrary && category != .music {
            switch category {
            case .home: EmptyView()
            case .shows, .movies:
                PublicCatalogExploreView(title: category.title, initialScope: category.searchScope)
            case .sports, .liveTV: EmptyView()
            case .music: EmptyView()
            }
        } else {
            connectedCategoryContent(category)
        }
    }

    @ViewBuilder private func connectedCategoryContent(_ category: BluefinCategory) -> some View {
        switch category {
        case .home:
            #if os(tvOS)
            TVHomeView(shelfItem: $topShelfItem, sports: store.sports,
                       openSearch: { openSearch(category: .home) }, openCollections: { utility = .collections },
                       openAccount: { utility = .account })
            #else
            HomeView(sports: store.sports)
            #endif
        case .sports:
            SportsDashboard(sports: store.sports)
        case .shows:
            #if os(tvOS)
            TVVideoLibrary(kind: .shows)
            #else
            VideoCategoryView(category: .shows)
            #endif
        case .movies:
            #if os(tvOS)
            TVVideoLibrary(kind: .movies)
            #else
            VideoCategoryView(category: .movies)
            #endif
        case .liveTV:
            #if os(tvOS)
            LiveGuideView()
            #else
            LiveTVView()
            #endif
        case .music:
            MusicHubView(openSearch: { openSearch(category: .music) }, openSettings: { utility = .account })
        }
    }

    @ViewBuilder private func utilityContent(_ destination: BluefinUtility) -> some View {
        switch destination {
        case .search:
            if store.canBrowseLibrary { SearchView(initialScope: searchScope) }
            else { PublicCatalogExploreView(title: "Search", initialScope: searchScope) }
        case .collections:
            if store.signedIn { LibrariesView() }
            else {
                LibraryConnectionPrompt(title: "Bring your library to Bluefin",
                    message: "Connect a library to browse your movies, shows, music and saved collections.")
            }
        case .rooms:
            if store.session != nil && !store.preview { NativeRoomBrowser() }
            else {
                LibraryConnectionPrompt(title: "Watch together",
                    message: "Connect a library to join a watch room with people who have access to the same media.")
            }
        case .account: SettingsView()
        case .connect: EmptyView()
        }
    }

    private var utilityButtons: some View {
        Group {
            #if os(tvOS)
            if store.session == nil {
                Button("Connect") { utility = .connect }
                    .accessibilityIdentifier("connect")
            }
            Button { openSearch() } label: { Label("Search", systemImage: "magnifyingglass") }
                .accessibilityIdentifier("openSearch")
            Button { utility = .collections } label: { Label("Collections", systemImage: "square.stack") }
                .accessibilityIdentifier("openCollections")
            Button { utility = .rooms } label: { Label("Watch together", systemImage: "person.2") }
                .accessibilityIdentifier("openWatchRooms")
            Button { utility = .account } label: { Label("Account", systemImage: "person.crop.circle") }
                .accessibilityIdentifier("openAccount")
            #else
            Button { openSearch() } label: { Image(systemName: "magnifyingglass") }
                .accessibilityLabel("Search all media").accessibilityIdentifier("openSearch")
            if store.session == nil {
                Button("Connect") { utility = .connect }
                    .font(.body.weight(.semibold)).accessibilityIdentifier("connect")
            }
            Menu {
                Button { utility = .collections } label: { Label("Collections and libraries", systemImage: "square.stack") }
                    .accessibilityIdentifier("openCollections")
                Button { utility = .rooms } label: { Label("Watch together", systemImage: "person.2") }
                    .accessibilityIdentifier("openWatchRooms")
                Button { utility = .account } label: { Label("Settings", systemImage: "gearshape") }
                    .accessibilityIdentifier("openAccount")
            } label: { Image(systemName: "ellipsis.circle") }
                .accessibilityLabel("More").accessibilityIdentifier("openMore")
            #endif
        }
    }

    private var miniPlayer: some View { LibraryMiniPlayer() }

    #if os(tvOS)
    private var televisionSidebar: some View {
        ScrollView {
        VStack(alignment: .leading, spacing: 20) {
            HStack(spacing: 6) {
                BluefinMark().frame(width: 40, height: 40)
                Text("Bluefin").font(.system(.title3, design: .rounded).bold())
            }.padding(.bottom, 24)
            ForEach(BluefinCategory.allCases) { category in
                Button { select(category.rawValue) } label: {
                    Label(category.title, systemImage: category.symbol)
                        .font(.callout.weight(.semibold))
                        .frame(width: 178, alignment: .leading).frame(minHeight: 44, alignment: .leading)
                }
                .buttonStyle(.bordered)
                .tint(selectedTab == category.rawValue ? BluefinStyle.primaryFill : BluefinStyle.secondaryBackground)
                .foregroundStyle(selectedTab == category.rawValue ? BluefinStyle.onPrimary : BluefinStyle.text)
                .accessibilityAddTraits(selectedTab == category.rawValue ? .isSelected : [])
                .accessibilityIdentifier("category-\(category.rawValue)")
            }
            Button { utility = .rooms } label: { Label("Watch together", systemImage: "person.2") }
                .buttonStyle(.bordered).accessibilityIdentifier("openWatchRooms")
            Spacer()
        }
        }
        .padding(.horizontal, 20).padding(.top, 38).frame(width: 260)
        .frame(maxHeight: .infinity).focusSection()
        .modifier(BluefinGlassSurface(cornerRadius: 26))
    }
    #endif


}

private struct LibraryMiniPlayer: View {
    @EnvironmentObject private var store: LibraryStore
    var nativeAccessory = false

    var body: some View {
        VStack(spacing: 0) {
            AppleMusicAccessory(model: store.appleMusic, nativeAccessory: nativeAccessory)
            #if !os(tvOS)
            DeviceMusicAccessory(model: store.deviceMusic, nativeAccessory: nativeAccessory)
                .environmentObject(store)
            #endif
            if let playback = store.playback, playback.item.Type == "Audio" {
                #if os(iOS)
                if #available(iOS 26.0, *), nativeAccessory {
                    MusicNativeAccessory(playback: playback)
                } else {
                    MusicMiniPlayer(playback: playback)
                }
                #else
                MusicMiniPlayer(playback: playback)
                #endif
            }
        }
    }
}

#if os(iOS)
private struct NativeTabBarAccessory: ViewModifier {
    @EnvironmentObject private var store: LibraryStore
    @ObservedObject var appleMusic: AppleMusicConnection
    @ObservedObject var deviceMusic: DeviceMusicLibrary

    private var enabled: Bool {
        appleMusic.hasPlayback || (deviceMusic.player != nil && !store.deviceMusicVisible)
            || store.playback?.item.Type == "Audio"
    }

    func body(content: Content) -> some View {
        content.modifier(BluefinNativeBottomAccessory(enabled: enabled) {
            LibraryMiniPlayer(nativeAccessory: true)
        })
    }
}
#endif

private struct VideoCategoryView: View {
    @EnvironmentObject private var store: LibraryStore
    let category: BluefinCategory
    private var collectionType: String { category == .movies ? "movies" : "tvshows" }
    var body: some View {
        let collections = store.libraries.filter { $0.CollectionType == collectionType }
        ItemGrid(title: category.title, parent: nil, includeItemTypes: category.videoItemType)
            .safeAreaInset(edge: .top) {
                if collections.count > 1 {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 12) {
                            ForEach(collections) { collection in
                                MediaNavigationLink(destination: .collection(title: collection.title, parent: collection, types: category.videoItemType)) {
                                    Text(collection.title)
                                }.buttonStyle(.bordered)
                            }
                        }.padding(.horizontal, 24).padding(.vertical, 8)
                    }.background(BluefinStyle.background)
                }
            }
            .background(BluefinBackground())
    }
}

struct HomeView: View {
    @EnvironmentObject private var store: LibraryStore
    @ObservedObject var sports: SportsStore
    var body: some View {
        GeometryReader { viewport in
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 30) {
                if store.preview { Label("Preview library", systemImage: "sparkles").font(.caption.bold()).foregroundStyle(.secondary).padding(.horizontal, 24) }
                if let featured = store.home.featured { FeaturedItem(item: featured, viewport: viewport.size) }
                if !store.home.resume.isEmpty { MediaShelf(title: "Continue watching", items: store.home.resume, landscape: true) }
                if !store.home.nextUp.isEmpty { MediaShelf(title: "Up next", items: store.home.nextUp, landscape: true) }
                ForEach(store.home.recommendations) { shelf in
                    if !shelf.items.isEmpty { MediaShelf(title: shelf.title, items: shelf.items) }
                }
                if !store.home.latest.isEmpty { MediaShelf(title: store.homeFromCatalog ? "Browse your library" : "Recently added", items: store.home.latest) }
                if let issue = store.libraryProblem {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(issue).font(.callout).foregroundStyle(.secondary)
                        Button("Refresh library") { Task { await store.refresh() } }.disabled(store.loading)
                        if let session = store.session, MeshReconnectTarget(session: session) != nil {
                            NavigationLink(destination: MeshConnectionsView().bluefinBackNavigation()) {
                                Text("Connect through Iroh")
                            }.disabled(store.signingOut)
                        }
                    }.padding(.horizontal, 24)
                }
                if store.home.latest.isEmpty && store.home.resume.isEmpty && store.home.nextUp.isEmpty {
                    if store.loading || (!store.initialHomeLoaded && !store.preview) { ProgressView("Loading your library").frame(maxWidth: .infinity).padding(40) }
                    else if store.libraryProblem == nil {
                        EmptyLibrary(title: "Browse your library", message: "Open Collections to see your libraries.", symbol: "square.stack")
                    }
                }
                if !store.preview {
                    if sports.feed == nil {
                        NavigationLink(destination: SportsDashboard(sports: sports).bluefinBackNavigation()) {
                            Label("Sports", systemImage: "sportscourt")
                        }.padding(.horizontal, 24)
                    }
                    SportsHomeSection(sports: sports)
                }
            }.padding(.vertical, 16)
        }
        }
        .background(BluefinBackground())
        .navigationTitle("Home")
        #if os(iOS)
        .navigationBarTitleDisplayMode(.large)
        #endif
        .bluefinRefresh { await store.refresh(); await sports.connect(store.session) }
    }
}

struct FeaturedItem: View {
    let item: MediaItem
    var viewport = CGSize(width: 390, height: 750)
    @EnvironmentObject private var store: LibraryStore

    var body: some View {
        HomeFeatureCard(title: item.displayTitle, subtitle: item.displaySubtitle, viewport: viewport) {
            Artwork(item: item, backdrop: true, thumbnailWidth: 1200)
        } actions: {
            if !item.isContainer {
                Button { Task { await store.play(item) } } label: {
                    Label(item.resumeTicks > 0 ? "Resume" : "Play", systemImage: "play.fill")
                }
                .buttonStyle(.borderedProminent)
                .tint(BluefinStyle.moonSilver).foregroundStyle(BluefinStyle.deepNavy)
                .disabled(store.startingPlayback)
                .accessibilityIdentifier("featuredPlay")
            }
            MediaNavigationLink(destination: .detail(item)) {
                Label("Details", systemImage: "info.circle")
            }
            .buttonStyle(.bordered).tint(BluefinStyle.moonSilver).foregroundStyle(BluefinStyle.moonSilver)
            .accessibilityIdentifier("featuredDetails")
        }.padding(.horizontal, 20)
    }
}

struct HomeFeatureLayout {
    let viewport: CGSize
    let largeText: Bool
    var wide: Bool { viewport.width >= 580 && viewport.width > viewport.height && !largeText }
    var artworkHeight: CGFloat {
        if wide { return min(420, max(185, viewport.height * 0.69)) }
        if largeText { return min(280, max(155, viewport.height * 0.32)) }
        return min(470, max(250, viewport.height * 0.59))
    }
}

struct HomeFeatureCard<Art: View, Actions: View>: View {
    let title: String
    let subtitle: String
    let viewport: CGSize
    @ViewBuilder let art: () -> Art
    @ViewBuilder let actions: () -> Actions
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        let layout = HomeFeatureLayout(viewport: viewport, largeText: textSize.isAccessibilitySize)
        Group {
            if layout.wide {
                HStack(spacing: 0) {
                    information.frame(maxWidth: viewport.width * 0.39, alignment: .leading)
                    boundedArt(height: layout.artworkHeight)
                }
            } else if textSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 0) {
                    boundedArt(height: layout.artworkHeight)
                    information
                }
            } else {
                ZStack(alignment: .bottomLeading) {
                    boundedArt(height: layout.artworkHeight)
                    LinearGradient(stops: [
                        .init(color: .clear, location: 0.28),
                        .init(color: BluefinStyle.deepNavy.opacity(0.92), location: 0.79),
                        .init(color: BluefinStyle.deepNavy, location: 1)
                    ], startPoint: .top, endPoint: .bottom)
                    .allowsHitTesting(false)
                    information
                }
            }
        }
        .background(BluefinStyle.deepNavy)
        .clipShape(RoundedRectangle(cornerRadius: 24))
        .overlay { RoundedRectangle(cornerRadius: 24).strokeBorder(BluefinStyle.brand.opacity(0.45)) }
        .accessibilityIdentifier("homeFeaturedTitle")
    }

    private func boundedArt(height: CGFloat) -> some View {
        Color.clear
            .frame(maxWidth: .infinity)
            .frame(height: height)
            .overlay { art() }
            .clipped()
            .accessibilityHidden(true)
    }

    private var information: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title).font(.largeTitle.bold())
                .lineLimit(textSize.isAccessibilitySize ? nil : 2)
                .accessibilityAddTraits(.isHeader)
            if !subtitle.isEmpty {
                Text(subtitle).font(.subheadline)
                    .lineLimit(textSize.isAccessibilitySize ? nil : 2)
            }
            actionsBody
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .foregroundStyle(BluefinStyle.moonSilver)
        .padding(20)
    }

    @ViewBuilder private var actionsBody: some View {
        if textSize.isAccessibilitySize {
            VStack(alignment: .leading, spacing: 8, content: actions)
        } else {
            HStack(spacing: 10, content: actions)
        }
    }
}

struct MediaShelf: View {
    let title: String
    let items: [MediaItem]
    var landscape = false
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(title).font(.title2.bold()).padding(.horizontal, 24).accessibilityAddTraits(.isHeader)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: 16) {
                    ForEach(items) { item in
                        MediaNavigationLink(destination: .detail(item)) {
                            if landscape { LandscapeMediaTile(item: item).frame(width: landscapeWidth) }
                            else { Poster(item: item).frame(width: posterWidth) }
                        }
                            .buttonStyle(.plain)
                    }
                }.padding(.horizontal, 24).padding(.vertical, 8)
            }
        }
    }
    private var landscapeWidth: CGFloat {
        #if os(tvOS)
        390
        #else
        280
        #endif
    }
    private var posterWidth: CGFloat {
        #if os(tvOS)
        240
        #else
        152
        #endif
    }
}

struct Poster: View {
    let item: MediaItem
    @Environment(\.dynamicTypeSize) private var dynamicType
    #if os(tvOS)
    @Environment(\.isFocused) private var focused
    #endif
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Artwork(item: item)
                .aspectRatio(["Audio", "MusicAlbum", "MusicArtist", "Playlist"].contains(item.Type ?? "") ? 1 : 2 / 3, contentMode: .fit)
                .overlay(alignment: .bottom) {
                    if item.progress > 0 {
                        ProgressView(value: item.progress).tint(BluefinStyle.accent).padding(10).accessibilityHidden(true)
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                #if os(tvOS)
                .overlay {
                    if focused { RoundedRectangle(cornerRadius: 14).strokeBorder(BluefinStyle.accent, lineWidth: 3) }
                }
                #endif
            Text(item.displayTitle).font(.subheadline.weight(.semibold))
                .lineLimit(dynamicType.isAccessibilitySize ? 3 : 2)
            if !item.displaySubtitle.isEmpty {
                Text(item.displaySubtitle).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(item.displayTitle + (item.displaySubtitle.isEmpty ? "" : ", " + item.displaySubtitle))
        .accessibilityValue(item.progress > 0 ? "\(Int(item.progress * 100)) percent watched" : "")
    }
}

struct LandscapeMediaTile: View {
    let item: MediaItem
    #if os(tvOS)
    @Environment(\.isFocused) private var focused
    #endif
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Artwork(item: item, backdrop: true, thumbnailWidth: 640)
                .aspectRatio(16 / 9, contentMode: .fit)
                .overlay(alignment: .bottom) {
                    if item.progress > 0 {
                        ProgressView(value: item.progress).tint(.white).padding(12)
                            .background(LinearGradient(colors: [.clear, .black.opacity(0.65)], startPoint: .top, endPoint: .bottom))
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                #if os(tvOS)
                .overlay {
                    if focused { RoundedRectangle(cornerRadius: 16).strokeBorder(BluefinStyle.accent, lineWidth: 3) }
                }
                #endif
            Text(item.displayTitle).font(.headline).lineLimit(1)
            if !item.displaySubtitle.isEmpty { Text(item.displaySubtitle).font(.subheadline).foregroundStyle(.secondary).lineLimit(1) }
        }.accessibilityElement(children: .combine)
    }
}

struct LibrariesView: View {
    @EnvironmentObject private var store: LibraryStore
    var body: some View {
        List {
            Section("Collections") {
                if store.preview {
                    MediaNavigationLink(destination: .collection(title: "Sample movies", parent: nil, types: "Movie")) {
                        Label("Sample movies", systemImage: "film")
                    }
                }
                ForEach(store.libraries) { library in
                    MediaNavigationLink(destination: .collection(title: library.title, parent: library, types: nil)) {
                        Label(library.title, systemImage: symbol(library.CollectionType)).padding(.vertical, 12)
                    }
                }
                if !store.preview && store.libraries.isEmpty {
                    if store.loading { ProgressView("Loading collections") }
                    else if let problem = store.libraryProblem {
                        Text(problem).foregroundStyle(.secondary)
                        Button("Refresh library") { Task { await store.refresh() } }
                    } else { Text("No libraries are available to this account.").foregroundStyle(.secondary) }
                }
            }
            Section("More") {
                NavigationLink(destination: DownloadsView(offline: store.offline).bluefinBackNavigation()) { Label("Downloads", systemImage: "arrow.down.circle") }
                NavigationLink(destination: ConnectedAppsView().bluefinBackNavigation()) { Label("Streaming apps", systemImage: "arrow.up.forward.app") }
                if !store.preview {
                    MediaNavigationLink(destination: .trailerCatalog) { Label("Trailers", systemImage: "film.stack") }
                    MediaNavigationLink(destination: .channels) { Label("Live TV", systemImage: "dot.radiowaves.left.and.right") }
                }
            }
        }.navigationTitle("Library")
    }
    private func symbol(_ collection: String?) -> String {
        switch collection { case "movies": return "film"; case "tvshows": return "tv"; case "music": return "music.note"; case "livetv": return "dot.radiowaves.left.and.right"; case "books": return "book"; default: return "square.stack" }
    }
}

struct ItemGrid: View {
    let title: String
    let parent: MediaItem?
    var query: String = ""
    var includeItemTypes: String? = nil
    @EnvironmentObject private var store: LibraryStore
    @StateObject private var model = PagedMediaModel()
    @State private var sort = LibrarySearchSort.titleAscending
    @ScaledMetric(relativeTo: .subheadline) private var textHeight: CGFloat = 76
    private var identity: String {
        "\(parent?.Id ?? "")|\(query)|\(includeItemTypes ?? "")|\(sort.rawValue)|\(store.accountContext)"
    }
    private var minimumWidth: CGFloat {
        #if os(tvOS)
        230
        #else
        140
        #endif
    }
    private var spacing: CGFloat {
        #if os(tvOS)
        30
        #else
        18
        #endif
    }
    var body: some View {
        GeometryReader { geometry in
            let width = max(1, geometry.size.width - 48)
            let count = max(1, Int((width + spacing) / (minimumWidth + spacing)))
            let cardWidth = max(1, (width - CGFloat(count - 1) * spacing) / CGFloat(count))
            let height = cardWidth * 1.5 + textHeight
            ScrollView {
                VStack(alignment: .leading) {
                    #if os(tvOS)
                    Text(title).font(.largeTitle.bold()).accessibilityAddTraits(.isHeader)
                    #endif
                    Picker("Sort", selection: $sort) {
                        ForEach(LibrarySearchSort.allCases.filter { (query.isEmpty && $0 != .relevance) || (!query.isEmpty && (store.supportsExplicitSearchSort || $0 == .relevance)) }) {
                            Text($0.title).tag($0)
                        }
                    }.accessibilityIdentifier("librarySort")
                }.padding(.horizontal, 24)
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: spacing, alignment: .top), count: count), alignment: .leading, spacing: 26) {
                    ForEach(model.window.pages) { page in
                        ForEach(page.range, id: \.self) { index in
                            Group {
                                if model.window.isDuplicate(at: index) {
                                    Color.clear.accessibilityHidden(true)
                                } else if let item = model.window.item(at: index) {
                                    MediaNavigationLink(destination: .detail(item)) { Poster(item: item) }.buttonStyle(.plain)
                                } else {
                                    VStack(alignment: .leading, spacing: 12) {
                                        RoundedRectangle(cornerRadius: 14).fill(.quaternary).aspectRatio(2 / 3, contentMode: .fit)
                                        if let problem = model.failures[page.start] {
                                            MediaLoadingRow(message: problem, retry: { model.retry(page.start) })
                                        } else if page.items != nil {
                                            Text("No longer available").font(.caption).foregroundStyle(.secondary)
                                        } else { MediaLoadingRow() }
                                    }
                                }
                            }
                            .frame(height: height, alignment: .top)
                            .onAppear { model.appear(index) }
                            .onDisappear { model.disappear(index) }
                        }
                    }
                }.padding(24)
                if model.loading { ProgressView("Loading titles").padding(24) }
                if let problem = model.failures[model.window.nextIndex] {
                    MediaLoadingRow(message: problem, retry: { model.retry(model.window.nextIndex) }).padding(24)
                } else if !model.loading && model.window.nextIndex == 0 {
                    EmptyLibrary(title: "Nothing here yet", message: query.isEmpty ? "This collection has no items available to your account." : "Try another title, artist, or show.", symbol: "magnifyingglass")
                } else if !model.window.hasMore {
                    Text("All titles loaded").font(.caption).foregroundStyle(.secondary).padding(24)
                }
            }.id(identity)
        }
        #if !os(tvOS)
        .navigationTitle(title)
        #endif
        .task(id: identity) {
            await store.loadSearchCapabilities()
            guard !Task.isCancelled else { return }
            if !query.isEmpty && !store.supportsExplicitSearchSort && sort != .relevance {
                sort = .relevance
                return
            }
            let filters = UnifiedSearchFilters(sort: sort)
            let context = store.accountContext
            await model.start(identity: identity) { start, limit in
                guard store.accountContext == context else { throw CancellationError() }
                return try await store.items(parent: parent, query: query, start: start,
                    includeItemTypes: includeItemTypes, limit: limit, filters: filters)
            }
        }
        .onDisappear { model.cancel() }
    }
}

struct SearchView: View {
    var initialScope = UnifiedSearchScope.all
    @EnvironmentObject private var store: LibraryStore
    @State private var query = ""
    @State private var committed = ""
    var body: some View {
        UnifiedSearchResults(query: committed, initialScope: initialScope)
        .navigationTitle("Search").searchable(text: $query, prompt: Text("Movies, shows, music and live TV"))
        .onSubmit(of: .search) { Task { await store.recordHomeSearch(query: query) } }
        .task(id: query) {
            do { try await Task.sleep(nanoseconds: 350_000_000); try Task.checkCancellation(); committed = query.trimmingCharacters(in: .whitespacesAndNewlines) } catch {}
        }
    }
}

struct DetailView: View {
    let item: MediaItem
    var onBack: (() -> Void)? = nil
    @EnvironmentObject private var store: LibraryStore
    #if os(iOS) || os(visionOS)
    @State private var videoOptionsVisible = false
    @State private var videoSelection = VideoOptionSelection()
    @State private var startAtTicks: Int64?
    #endif
    #if os(tvOS)
    @Namespace private var detailFocus
    #endif
    @State private var detail: MediaItem?
    @State private var problem: String?
    @State private var favorite = false
    @State private var favoriteBusy = false
    private var current: MediaItem { detail ?? item }
    private var resumeTicks: Int64 { current.resumeTicks > 0 ? current.resumeTicks : item.resumeTicks }
    private var overview: String? {
        [current.Overview, item.Overview].compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
            .first { !$0.isEmpty }
    }
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                #if os(tvOS)
                HStack(alignment: .center, spacing: 52) {
                    Artwork(item: current, backdrop: true).aspectRatio(16 / 9, contentMode: .fit)
                        .frame(maxWidth: 640).clipShape(RoundedRectangle(cornerRadius: 20))
                    VStack(alignment: .leading, spacing: 18) {
                        Text(current.title).font(.largeTitle.bold()).lineLimit(3).accessibilityAddTraits(.isHeader)
                        if !current.subtitle.isEmpty { Text(current.subtitle).foregroundStyle(.secondary) }
                        if let overview { Text(overview).lineLimit(3).foregroundStyle(.secondary) }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
                HStack(spacing: 22) {
                    if !current.isContainer { playActions }
                    if let overview {
                        MediaNavigationLink(destination: .description(title: current.title, text: overview)) {
                            TVDetailAction(title: "Full description", symbol: "text.alignleft")
                        }.buttonStyle(.plain)
                    }
                }.frame(maxWidth: .infinity, alignment: .leading).focusSection()
                if current.Type == "Series" || current.Type == "Season" {
                    TVEpisodeShelf(parent: current)
                } else if current.isContainer {
                    MediaNavigationLink(destination: .collection(title: current.title, parent: current, types: nil)) {
                        TVDetailAction(title: "Browse collection", symbol: "square.grid.2x2")
                    }.buttonStyle(.plain)
                }
                #else
                Artwork(item: current, backdrop: true).aspectRatio(16 / 9, contentMode: .fit).clipShape(RoundedRectangle(cornerRadius: 20))
                Text(current.title).font(.largeTitle.bold()).accessibilityAddTraits(.isHeader)
                if !current.subtitle.isEmpty { Text(current.subtitle).foregroundStyle(.secondary) }
                if current.isContainer {
                    MediaNavigationLink(destination: .collection(title: current.title, parent: current, types: nil)) { Label("Browse \(current.Type == "Series" ? "episodes" : "collection")", systemImage: "square.grid.2x2") }.buttonStyle(.borderedProminent).tint(BluefinStyle.primaryFill).foregroundStyle(BluefinStyle.onPrimary)
                } else { playActions }
                if let overview {
                    Text(overview).font(.body).lineSpacing(5).fixedSize(horizontal: false, vertical: true)
                    LocalAssistanceSummary(item: current, description: overview, context: store.accountContext)
                }
                #endif
                NativeIntegrationActions(item: current)
                if let offer = CatalogOfferReference(item: current) {
                    VStack(alignment: .leading, spacing: 12) {
                        Text("Availability").font(.headline)
                        CatalogOfferPanel(reference: offer)
                    }
                }
                if !store.preview && ["Movie", "Series"].contains(current.Type ?? "") {
                    #if os(tvOS)
                    MediaNavigationLink(destination: .trailers(current.Id)) {
                        TVDetailAction(title: "Trailers", symbol: "play.rectangle")
                    }.buttonStyle(.plain)
                    #else
                    MediaNavigationLink(destination: .trailers(current.Id)) { Label("Trailers", systemImage: "play.rectangle") }.buttonStyle(.bordered)
                    #endif
                }
                if let problem { Label(problem, systemImage: "exclamationmark.circle").font(.callout).foregroundStyle(.secondary) }
            }.padding(24).frame(maxWidth: detailWidth).frame(maxWidth: .infinity)
        }
        .task {
            favorite = item.UserData?.IsFavorite == true
            do { detail = try await store.detail(item); favorite = current.UserData?.IsFavorite == true }
            catch { problem = error.localizedDescription }
        }
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button {
                    Task {
                        favoriteBusy = true; defer { favoriteBusy = false }
                        do { try await store.setFavorite(current, value: !favorite); favorite.toggle() }
                        catch { problem = error.localizedDescription }
                    }
                } label: { Image(systemName: favorite ? "star.fill" : "star") }
                .accessibilityLabel(favorite ? "Remove favorite" : "Add favorite").disabled(favoriteBusy)
            }
        }
        .navigationTitle("")
        #if os(tvOS)
        .focusScope(detailFocus)
        #endif
        .bluefinBackNavigation(onBack)
    }

    private var detailWidth: CGFloat {
        #if os(tvOS)
        1600
        #else
        1100
        #endif
    }

    @ViewBuilder private var playActions: some View {
        HStack(spacing: 20) {
            #if os(tvOS)
            Button { playDetail() } label: {
                TVDetailAction(title: resumeTicks > 0 ? "Resume" : "Play", symbol: "play.fill", prominent: true)
            }.buttonStyle(.plain).disabled(store.startingPlayback).prefersDefaultFocus(in: detailFocus)
            if resumeTicks > 0 {
                Button { playDetail(fromBeginning: true) } label: {
                    TVDetailAction(title: "Start over", symbol: "arrow.counterclockwise")
                }.buttonStyle(.plain).disabled(store.startingPlayback)
            }
            #else
            Button { playDetail() } label: {
                Label(resumeTicks > 0 ? "Resume" : "Play", systemImage: "play.fill")
            }.buttonStyle(.borderedProminent).tint(BluefinStyle.primaryFill).foregroundStyle(BluefinStyle.onPrimary).disabled(store.startingPlayback)
            if resumeTicks > 0 {
                Button("Start over") { playDetail(fromBeginning: true) }.disabled(store.startingPlayback)
            }
            #endif
            if store.startingPlayback { ProgressView() }
        }
        #if os(iOS) || os(visionOS)
        if current.Type != "Audio" && !store.preview {
            Button("Video options") { videoOptionsVisible = true }.buttonStyle(.bordered)
                .sheet(isPresented: $videoOptionsVisible) {
                    BluefinNavigation {
                        VideoOptionsView(chapters: current.Chapters ?? [], source: current.MediaSources?.first,
                            selection: videoSelection, isRenegotiating: false, supportedRates: [], presentationRate: 1,
                            nextEpisodeTitle: nil, onSeek: { seconds in
                                startAtTicks = Int64(exactly: (seconds * 10_000_000).rounded())
                                videoOptionsVisible = false
                            }, onRenegotiate: { videoSelection = $0 }, onPresentationRate: { _ in }, onNextEpisode: {})
                            .toolbar { ToolbarItem(placement: .primaryAction) { Button("Done") { videoOptionsVisible = false } } }
                    }
                }
        }
        #endif
    }

    private func playDetail(fromBeginning: Bool = false) {
        Task {
            #if os(iOS) || os(visionOS)
            let ticks = fromBeginning ? 0 : startAtTicks ?? resumeTicks
            startAtTicks = nil
            await store.play(current, fromBeginning: fromBeginning, startAtTicks: ticks, videoOptions: videoSelection)
            #else
            await store.play(current, fromBeginning: fromBeginning, startAtTicks: fromBeginning ? 0 : resumeTicks)
            #endif
        }
    }
}

struct SettingsView: View {
    @Environment(\.bluefinConnect) private var connect
    @AppStorage("bluefin.appearance") private var appearance = 0
    #if os(tvOS)
    @AppStorage(TopShelfSnapshot.preference) private var showTopShelf = true
    #endif
    @EnvironmentObject private var store: LibraryStore
    var body: some View {
        Form {
            Section("Your library") {
                if let session = store.session {
                    LabeledContentCompat("Account", value: session.username)
                    Text(session.server).font(.footnote).foregroundStyle(.secondary)
                    NavigationLink(destination: MeshConnectionsView()) { Label("Connections and invitations", systemImage: "qrcode") }
                } else {
                    Text(store.preview ? "Sample library" : "No library connected").foregroundStyle(.secondary)
                    if let connect { Button("Connect", action: connect) }
                }
                if store.signedIn {
                    Button(store.preview ? "Leave preview" : "Sign out", role: .destructive) { Task { Artwork.clearCache(); await store.signOut() } }
                }
            }
            if store.session != nil && !store.preview { HomeHistorySettings() }
            Section("Appearance") {
                Picker("Appearance", selection: $appearance) {
                    Text("System").tag(0)
                    Text("Light").tag(1)
                    Text("Dark").tag(2)
                }
            }
            #if !os(tvOS)
            Section("On this device") {
                Button { store.deviceMusicVisible = true } label: { Label("Music on this device", systemImage: "music.note.house") }
            }
            #endif
            if !store.preview {
                Section("Music services") {
                    NavigationLink(destination: MusicServicesView()) { Label("Accounts and playlist transfers", systemImage: "music.note.list") }
                }
            }
            Section("Playback") {
                NavigationLink(destination: AudioSettingsView(preferences: store.audio)) { Label("Audio and equalizer", systemImage: "slider.horizontal.3") }
                if store.session != nil && !store.preview { NavigationLink(destination: IrohSettingsView()) { Label("Direct Iroh transport", systemImage: "network") } }
                Label("Apple native player", systemImage: "play.rectangle")
                Text("AirPlay, audio and subtitle menus, accessibility controls, and supported Picture in Picture use the system player. Available formats depend on your device and server.").font(.footnote).foregroundStyle(.secondary)
            }
            Section("Home integrations") {
                #if os(tvOS)
                if TopShelfSnapshot.directory != nil {
                    Toggle("Show recently added titles on the Apple TV Home Screen", isOn: $showTopShelf)
                }
                #endif
                if store.sports.available { NavigationLink(destination: SportsSettingsView(sports: store.sports)) { Label("Sports preferences", systemImage: "sportscourt") } }
                NavigationLink(destination: HomeAssistantView()) { Label("Home Assistant", systemImage: "house") }
                if store.session != nil && !store.preview { NavigationLink(destination: MusicAssistantView()) { Label("Music Assistant", systemImage: "music.note.list") } }
            }
            Section("Bluefin") {
                NavigationLink(destination: AuthorizedUseView()) { Label("Libraries and rights", systemImage: "checkmark.shield") }
                LabeledContentCompat("Version", value: "0.1.0 · Development")
                Text("Development build. No analytics or advertising. Bluefin is an independent client for Bluefin, Ferrofin and Jellyfin servers.").font(.footnote).foregroundStyle(.secondary)
                NavigationLink("Software licenses", destination: SoftwareLicensesView())
                Link("Project source", destination: URL(string: "https://github.com/glopyglerky/bluefin")!)
            }
        }.navigationTitle("Settings")
    }
}

/// Account-required destinations stay visible and explain their next useful action.
struct LibraryConnectionPrompt: View {
    let title: String
    let message: String
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.bluefinConnect) private var connect
    var body: some View {
        List {
            Section {
                Image(systemName: "square.stack.3d.up").font(.largeTitle)
                    .foregroundStyle(BluefinStyle.accent).accessibilityHidden(true)
                Text(title).font(.title2.bold()).accessibilityAddTraits(.isHeader)
                Text(message).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                if let connect {
                    Button("Connect", action: connect)
                        .buttonStyle(.borderedProminent).tint(BluefinStyle.primaryFill)
                        .foregroundStyle(BluefinStyle.onPrimary)
                        .accessibilityIdentifier("connectLibrary")
                }
            }
            Section("Keep exploring") {
                NavigationLink(destination: PublicCatalogExploreView(title: "Search")) {
                    Label("Search movies, shows and music", systemImage: "magnifyingglass")
                }
                NavigationLink(destination: MusicServicesView()) {
                    Label("Music services", systemImage: "music.note.list")
                }
                #if !os(tvOS)
                Button { store.deviceMusicVisible = true } label: {
                    Label("Music on this device", systemImage: "music.note.house")
                }
                #endif
            }
        }
        .navigationTitle(title)
        .background(BluefinBackground())
    }
}

struct LabeledContentCompat: View {
    let title: String
    let value: String
    init(_ title: String, value: String) { self.title = title; self.value = value }
    var body: some View { HStack { Text(title); Spacer(); Text(value).foregroundStyle(.secondary) } }
}

struct EmptyLibrary: View {
    let title: String
    let message: String
    let symbol: String
    var body: some View {
        VStack(spacing: 16) {
            Image(systemName: symbol).font(.system(size: 44, weight: .light)).foregroundStyle(.secondary).accessibilityHidden(true)
            Text(title).font(.title2.bold())
            Text(message).foregroundStyle(.secondary).multilineTextAlignment(.center).frame(maxWidth: 420)
        }.padding(40).frame(maxWidth: .infinity, minHeight: 320)
    }
}

extension View {
    @ViewBuilder func bluefinTextFields() -> some View {
        #if os(iOS)
        self.textFieldStyle(.roundedBorder)
        #else
        self
        #endif
    }
    @ViewBuilder func bluefinAddressInput() -> some View {
        #if os(iOS)
        self.textInputAutocapitalization(.never).disableAutocorrection(true).keyboardType(.URL)
        #else
        self
        #endif
    }
    @ViewBuilder func bluefinRefresh(_ action: @escaping () async -> Void) -> some View {
        #if os(iOS)
        self.refreshable { await action() }
        #else
        self
        #endif
    }
}
