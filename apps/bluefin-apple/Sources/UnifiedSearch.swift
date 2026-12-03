import SwiftUI

enum UnifiedSearchScope: String, CaseIterable, Identifiable, Sendable {
    case all, libraryOnly, tvShows, movies, music, people, liveTv
    var id: Self { self }
    var title: String {
        switch self {
        case .all: "All Media"
        case .libraryOnly: "Library Only"
        case .people: "People"
        case .tvShows: "TV Shows"
        case .movies: "Movies"
        case .music: "Music"
        case .liveTv: "Live TV"
        }
    }
    var includesCatalog: Bool { self == .all || self == .movies || self == .tvShows }
    var includesArtists: Bool { self == .all || self == .music }
    var includesChannels: Bool { self == .all || self == .liveTv }
    var previewTypes: String? {
        switch self {
        case .all, .libraryOnly: nil
        case .people: "Person"
        case .tvShows: "Series,Season,Episode"
        case .movies: "Movie"
        case .music: "Audio,MusicAlbum,MusicArtist,MusicVideo,Playlist"
        case .liveTv: "Program,LiveTvProgram,TvChannel,LiveTvChannel"
        }
    }
}

struct UnifiedSearchFilters: Hashable, Sendable {
    var scope = UnifiedSearchScope.all
    var studioID: String?
    var tag: String?
    var collectionID: String?
    var source = UnifiedSearchSource.allSources
    var sort = LibrarySearchSort.relevance
    var watched = LibraryWatchFilter.all
    var favoritesOnly = false
    var genre: String?
    var year: Int?
    var hasFacets: Bool {
        studioID != nil || tag != nil || collectionID != nil || watched != .all || favoritesOnly || genre != nil || year != nil
    }
    var count: Int {
        [studioID, tag, collectionID, genre].compactMap { $0 }.count +
        (watched == .all ? 0 : 1) + (favoritesOnly ? 1 : 0) + (year == nil ? 0 : 1)
    }
    var libraryOnly: Bool { source == .library || hasFacets || sort != .relevance }
    func apply(to fields: inout [String: Any]) {
        sort.apply(to: &fields)
        if let id = studioID { fields["studioIds"] = [id] }
        if let tag { fields["tags"] = [tag] }
        if let id = collectionID { fields["parentId"] = id }
        if watched != .all { fields["isPlayed"] = watched == .watched }
        if favoritesOnly { fields["isFavorite"] = true }
        if let genre { fields["genres"] = [genre] }
        if let year { fields["years"] = [year] }
    }
}

enum UnifiedSearchSource: String, CaseIterable, Identifiable, Sendable {
    case allSources, library
    var id: Self { self }
    var title: String { self == .library ? "Your library" : "All sources" }
}

enum LibrarySearchSort: String, CaseIterable, Identifiable, Sendable {
    case relevance, titleAscending, titleDescending, recentlyAdded, newestReleased, oldestReleased
    var id: Self { self }
    var title: String {
        switch self {
        case .relevance: "Relevance"
        case .titleAscending: "Title A–Z"
        case .titleDescending: "Title Z–A"
        case .recentlyAdded: "Recently added"
        case .newestReleased: "Newest release"
        case .oldestReleased: "Oldest release"
        }
    }
    func apply(to fields: inout [String: Any]) {
        guard self != .relevance else { return }
        let key: String
        switch self {
        case .relevance: return
        case .titleAscending, .titleDescending: key = "SortName"
        case .recentlyAdded: key = "DateCreated"
        case .newestReleased, .oldestReleased: key = "PremiereDate"
        }
        fields["sortBy"] = key
        fields["sortOrder"] = self == .titleAscending || self == .oldestReleased ? "Ascending" : "Descending"
        fields["searchOrder"] = "SortBy"
    }
}

enum LibraryWatchFilter: String, CaseIterable, Identifiable, Sendable {
    case all, unwatched, watched
    var id: Self { self }
    var title: String {
        switch self { case .all: "All"; case .unwatched: "Unwatched"; case .watched: "Watched" }
    }
}

struct UnifiedSearchIdentity: Hashable {
    let query: String
    let filters: UnifiedSearchFilters
    let account: UUID
}

struct MusicSearchRelevance {
    private let query: String
    private let terms: Set<Substring>

    init(_ query: String) {
        self.query = Self.normalized(query)
        terms = Set(self.query.split(separator: " "))
    }

    func score(_ title: String) -> Int {
        guard !query.isEmpty else { return 0 }
        let value = Self.normalized(title)
        if value == query { return 3 }
        if value.hasPrefix(query) { return 2 }
        if terms.isSubset(of: Set(value.split(separator: " "))) { return 1 }
        return 0
    }

    private static func normalized(_ value: String) -> String {
        value.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive],
                      locale: Locale(identifier: "en_US_POSIX"))
            .split(whereSeparator: { !$0.isLetter && !$0.isNumber })
            .joined(separator: " ")
    }

    static func order<Key: Hashable>(_ preferred: [Key], scores: [Key: Int]) -> [Key] {
        preferred.enumerated().sorted {
            let left = scores[$0.element, default: -1]
            let right = scores[$1.element, default: -1]
            return left == right ? $0.offset < $1.offset : left > right
        }.map(\.element)
    }
}

enum UnifiedSearchLane: String, CaseIterable, Sendable {
    case library, artists, albums, songs, otherMusic, people, programmes, channels

    var itemTypes: String? {
        switch self {
        case .albums: "MusicAlbum"
        case .songs: "Audio"
        case .otherMusic: "MusicVideo,Playlist"
        default: nil
        }
    }
    var title: String {
        switch self {
        case .library: "Your library"
        case .artists: "Artists"
        case .albums: "Albums"
        case .songs: "Songs"
        case .otherMusic: "Music videos and playlists"
        case .people: "People in your library"
        case .programmes: "On now and upcoming"
        case .channels: "Channels"
        }
    }
}

/// Each fetched or rehydrated page carries the complete original search.
struct UnifiedSearchRequest {
    let query: String
    let filters: UnifiedSearchFilters
    let minEndDate: String
    init(query: String, filters: UnifiedSearchFilters, now: Date = Date()) {
        self.query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        self.filters = filters
        minEndDate = ISO8601DateFormatter().string(from: now)
    }
    var ranksMusic: Bool {
        filters.scope == .music && !query.isEmpty && !filters.hasFacets && filters.sort == .relevance
    }
    var lanes: [UnifiedSearchLane] {
        if ranksMusic { return [.artists, .albums, .songs, .otherMusic] }
        if filters.libraryOnly { return [.library] }
        if filters.scope == .liveTv { return [.programmes, .channels] }
        if filters.scope == .people { return [.people] }
        var values: [UnifiedSearchLane] = [.library]
        if filters.scope.includesArtists { values.append(.artists) }
        if filters.scope == .all { values.append(.people) }
        if filters.scope.includesChannels { values += [.programmes, .channels] }
        return values
    }
    var isActive: Bool { !query.isEmpty || filters.scope != .all || filters.libraryOnly }
    func call(for lane: UnifiedSearchLane, start: Int, limit: Int = MediaPageWindow.pageSize) -> (operation: String, fields: [String: Any]) {
        var fields: [String: Any] = ["startIndex": start, "limit": limit]
        if !query.isEmpty { fields["searchTerm"] = query }
        switch lane {
        case .library:
            fields["searchScope"] = filters.scope == .libraryOnly || filters.scope == .people ? "all" : filters.scope.rawValue
            if filters.scope == .people { fields["includeItemTypes"] = "Person"; fields.removeValue(forKey: "searchScope") }
            filters.apply(to: &fields)
            return ("items", fields)
        case .artists:
            fields["kind"] = "artists"
            return ("musicItems", fields)
        case .albums, .songs, .otherMusic:
            fields["includeItemTypes"] = lane.itemTypes
            fields["musicLibraryFields"] = true
            return ("items", fields)
        case .people:
            return ("searchPeople", fields)
        case .programmes:
            fields["minEndDate"] = minEndDate
            return ("livePrograms", fields)
        case .channels:
            return ("liveChannels", fields)
        }
    }
}

typealias UnifiedSearchPage = MediaPageWindow

struct UnifiedSearchFacetOption: Decodable, Identifiable {
    let id: String
    let name: String
}
struct UnifiedSearchFacets: Decodable {
    var studios: [UnifiedSearchFacetOption] = []
    var tags: [String] = []
    var collections: [UnifiedSearchFacetOption] = []
    var genres: [String]?
    var years: [Int]?
    var truncated: Bool?
}

private extension LibraryStore {
    var canSearchLibrary: Bool { preview || session != nil }
}

@MainActor final class UnifiedSearchModel: ObservableObject {
    @Published private(set) var laneModels: [UnifiedSearchLane: PagedMediaModel] = [:]
    @Published private(set) var loading = false
    @Published private(set) var loadedContext: UUID?
    @Published private(set) var loadedQuery = ""
    @Published private(set) var filters = UnifiedSearchFilters()
    @Published private(set) var facets = UnifiedSearchFacets()
    @Published private(set) var facetsLoading = false
    @Published private(set) var facetsProblem: String?
    private var facetsContext: UUID?
    private var generation = UUID()
    private var loadedIdentity: UnifiedSearchIdentity?
    private var loadedRequest: UnifiedSearchRequest?
    private var completedInitialLanes = Set<UnifiedSearchLane>()
    @Published private var musicScores: [UnifiedSearchLane: Int] = [:]
    var orderedLanes: [UnifiedSearchLane] {
        guard let request = loadedRequest else { return [] }
        return request.ranksMusic ? MusicSearchRelevance.order(request.lanes, scores: musicScores) : request.lanes
    }
    typealias FetchPage = @MainActor (UnifiedSearchRequest, UnifiedSearchLane, Int, Int, LibraryStore, UUID) async throws -> ItemPage
    private let fetchPage: FetchPage
    init(fetchPage: FetchPage? = nil) { self.fetchPage = fetchPage ?? Self.fetch }
    private var unfinishedInitialLanes: [UnifiedSearchLane: PagedMediaModel] {
        laneModels.filter {
            !completedInitialLanes.contains($0.key) && $0.value.window.nextIndex == 0 && $0.value.failures[0] == nil
        }
    }
    var pages: [UnifiedSearchLane: UnifiedSearchPage] { laneModels.mapValues(\.window) }
    var items: [MediaItem] {
        [UnifiedSearchLane.library, .albums, .songs, .otherMusic].flatMap { laneModels[$0]?.items ?? [] }
    }
    var artists: [MediaItem] { laneModels[.artists]?.items ?? [] }
    var channels: [MediaItem] { laneModels[.channels]?.items ?? [] }
    var programmes: [MediaItem] { laneModels[.programmes]?.items ?? [] }
    var isEmpty: Bool { laneModels.values.allSatisfy { $0.window.nextIndex == 0 } }

    func load(query: String, store: LibraryStore, filters: UnifiedSearchFilters = .init()) async {
        guard !Task.isCancelled else { return }
        let identity = UnifiedSearchIdentity(query: query, filters: filters, account: store.accountContext)
        let resuming = loadedIdentity == identity && !laneModels.isEmpty
        if resuming && unfinishedInitialLanes.isEmpty { return }
        // A view can disappear before the first page returns. Retain completed
        // lanes, but fence the canceled batch and restart its unfinished lanes.
        cancel()
        if !resuming {
            loadedIdentity = identity
            loadedRequest = UnifiedSearchRequest(query: query, filters: filters)
            self.filters = filters; loadedQuery = loadedRequest?.query ?? ""
            loadedContext = nil; laneModels = [:]; completedInitialLanes = []; musicScores = [:]
        }
        guard store.canSearchLibrary, let request = loadedRequest, request.isActive else { return }
        let current = generation, context = store.accountContext
        loading = true
        defer { if generation == current { loading = false } }
        await store.loadSearchCapabilities()
        guard generation == current, store.accountContext == context, !Task.isCancelled else { return }
        if !resuming {
            laneModels = Dictionary(uniqueKeysWithValues: request.lanes.map { ($0, PagedMediaModel()) })
        }
        loadedContext = context
        let pending = unfinishedInitialLanes
        await withTaskGroup(of: Void.self) { group in
            for (lane, model) in pending {
                group.addTask {
                    await self.startLane(lane, model: model, request: request, store: store,
                                         context: context, generation: current)
                }
            }
            await group.waitForAll()
        }
    }

    private func startLane(_ lane: UnifiedSearchLane, model: PagedMediaModel, request: UnifiedSearchRequest,
                           store: LibraryStore, context: UUID, generation current: UUID) async {
        guard generation == current, store.accountContext == context, !Task.isCancelled else { return }
        var finished = false
        let fetchPage = self.fetchPage
        await model.start { start, limit in
            try Task.checkCancellation()
            guard store.accountContext == context else { throw CancellationError() }
            let page = try await fetchPage(request, lane, start, limit, store, context)
            try Task.checkCancellation()
            guard store.accountContext == context else { throw CancellationError() }
            finished = true
            return page
        }
        guard finished, generation == current, store.accountContext == context, !Task.isCancelled else { return }
        // Empty successful pages are complete too. Failures remain retryable
        // through their visible error state, so an interrupted retry can resume.
        completedInitialLanes.insert(lane)
        if request.ranksMusic {
            let relevance = MusicSearchRelevance(request.query)
            musicScores[lane] = model.items.map { relevance.score($0.title) }.max() ?? -1
        }
    }

    func loadMore(_ lane: UnifiedSearchLane, store: LibraryStore) {
        guard loadedContext == store.accountContext else { return }
        laneModels[lane]?.loadNext()
    }

    func cancel() {
        generation = UUID()
        laneModels.values.forEach { $0.cancel() }
        loading = false
    }

    private static func fetch(_ request: UnifiedSearchRequest, lane: UnifiedSearchLane, start: Int, limit: Int,
                              store: LibraryStore, context: UUID) async throws -> ItemPage {
        try Task.checkCancellation()
        guard store.accountContext == context else { throw CancellationError() }
        if store.preview {
            switch lane {
            case .library, .albums, .songs, .otherMusic:
                return try await store.items(query: request.query, start: start,
                    includeItemTypes: lane.itemTypes ?? request.filters.scope.previewTypes, limit: limit,
                    filters: lane == .library ? request.filters : .init())
            case .artists:
                return try await store.musicItems(type: "MusicArtist", start: start, query: request.query, limit: limit)
            case .people, .programmes, .channels:
                return .init(Items: [], TotalRecordCount: 0)
            }
        }
        if !request.query.isEmpty, request.filters.sort != .relevance, !store.supportsExplicitSearchSort {
            throw BluefinError.message("This server does not support sorting search results. Choose Relevance.")
        }
        var call = request.call(for: lane, start: start, limit: limit)
        if request.query.isEmpty { call.fields.removeValue(forKey: "searchOrder") }
        let page: ItemPage = try await store.authenticated(call.operation, fields: call.fields)
        try Task.checkCancellation()
        guard store.accountContext == context else { throw CancellationError() }
        return page
    }

    func loadFacets(store: LibraryStore) async {
        guard store.canSearchLibrary else { return }
        let context = store.accountContext
        guard facetsContext != context else { return }
        facets = .init(); facetsProblem = nil
        guard !store.preview else { facetsContext = context; return }
        facetsLoading = true
        defer { if store.accountContext == context { facetsLoading = false } }
        do {
            let value: UnifiedSearchFacets = try await store.authenticated("searchFilters")
            try Task.checkCancellation()
            guard store.accountContext == context else { return }
            facets = value; facetsContext = context
        } catch is CancellationError {} catch {
            guard store.accountContext == context else { return }
            facetsProblem = "Search refinements could not be loaded. " + error.localizedDescription
        }
    }
}

struct SearchLaneRows<Row: View>: View {
    let title: String
    @ObservedObject var model: PagedMediaModel
    @ViewBuilder var row: (MediaItem) -> Row
    @ScaledMetric(relativeTo: .body) private var rowHeight: CGFloat = 78
    var body: some View {
        Section(title) {
            ForEach(model.window.pages) { page in
                ForEach(page.range, id: \.self) { index in
                    Group {
                        if model.window.isDuplicate(at: index) {
                            Color.clear.accessibilityHidden(true)
                        } else if let item = model.window.item(at: index) {
                            row(item)
                        } else if let problem = model.failures[page.start] {
                            MediaLoadingRow(message: problem, retry: { model.retry(page.start) })
                        } else if page.items != nil {
                            Text("This title is no longer available.").foregroundStyle(.secondary)
                        } else {
                            MediaLoadingRow()
                        }
                    }
                    .frame(height: rowHeight, alignment: .leading)
                    .onAppear { model.appear(index) }
                    .onDisappear { model.disappear(index) }
                }
            }
            if let problem = model.failures[model.window.nextIndex] {
                MediaLoadingRow(message: problem, retry: { model.retry(model.window.nextIndex) })
            } else if model.loading {
                ProgressView("Loading results")
            } else if model.window.nextIndex > 0 && !model.window.hasMore {
                Text("All results loaded").font(.caption).foregroundStyle(.secondary)
            }
        }
    }
}

struct UnifiedSearchResults: View {
    let query: String
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.bluefinConnect) private var connect
    @StateObject private var model = UnifiedSearchModel()
    @State private var filters: UnifiedSearchFilters
    @State private var showFilters = false
    init(query: String, initialScope: UnifiedSearchScope = .all) {
        self.query = query
        _filters = State(initialValue: .init(scope: initialScope == .libraryOnly ? .all : initialScope,
            source: initialScope == .libraryOnly ? .library : .allSources))
    }
    private var identity: UnifiedSearchIdentity {
        .init(query: query, filters: filters, account: store.accountContext)
    }
    private var active: Bool { !query.isEmpty || filters.scope != .all || filters.libraryOnly }
    private var canSearchLibrary: Bool { store.canSearchLibrary }
    private var current: Bool {
        model.filters == filters && model.loadedContext == store.accountContext &&
        model.loadedQuery == query.trimmingCharacters(in: .whitespacesAndNewlines)
    }
    var body: some View {
        List {
            #if !os(tvOS)
            if !active { Section { SearchWelcomeHeader() } }
            #endif
            Section {
                scopePicker
                Picker("Sources", selection: Binding(get: { filters.source }, set: { source in
                    if source == .allSources { filters = .init(scope: filters.scope, source: source) }
                    else { filters.source = source }
                })) {
                    ForEach(UnifiedSearchSource.allCases) { Text($0.title).tag($0) }
                }.accessibilityIdentifier("searchSources")
                if filters.source == .library && canSearchLibrary {
                    Picker("Sort", selection: $filters.sort) {
                        ForEach(LibrarySearchSort.allCases.filter { query.isEmpty || store.supportsExplicitSearchSort || $0 == .relevance }) {
                            Text($0.title).tag($0)
                        }
                    }.accessibilityIdentifier("searchSort")
                    if !query.isEmpty && !store.supportsExplicitSearchSort {
                        Text("This server supports relevance search. Other search orders are unavailable.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                } else if canSearchLibrary {
                    HStack { Text("Sort"); Spacer(); Text("Relevance").foregroundStyle(.secondary) }
                }
                if canSearchLibrary {
                    Button { showFilters.toggle() } label: {
                        Label(filters.hasFacets ? "Refine search (\(filters.count))" : "Refine search",
                              systemImage: "line.3.horizontal.decrease.circle")
                    }.accessibilityIdentifier("searchRefinements")
                    if showFilters { refinementControls }
                    if filters.hasFacets { activeFilterChips }
                }
                if filters.libraryOnly && canSearchLibrary {
                    HStack {
                        Text("Showing matching titles in your library.").font(.caption).foregroundStyle(.secondary)
                        Spacer()
                        Button("Clear") { filters = .init(scope: filters.scope, source: filters.source) }
                    }
                }
            }
            if active {
                if filters.libraryOnly && !canSearchLibrary {
                    Section {
                        Text("Connect a library to search your saved media.")
                        if let connect { Button("Connect a library", action: connect) }
                    }
                }
                if !store.preview && query.count >= 2 && !filters.libraryOnly {
                    FreeLibrarySearchResults(query: query, scope: filters.scope)
                    if filters.scope == .all || filters.scope == .tvShows {
                        PublicTitleSearchSection(query: query, catalog: .television)
                    }
                    if filters.scope == .all || filters.scope == .movies {
                        PublicTitleSearchSection(query: query, catalog: .film)
                    }
                }
                if canSearchLibrary && current {
                    ForEach(model.orderedLanes, id: \.self) { lane in
                        if let page = model.laneModels[lane] {
                            SearchLaneRows(title: lane.title, model: page) { item in result(item) }
                        }
                    }
                }
                if !store.preview && !filters.libraryOnly && filters.scope.includesArtists {
                    PublicMusicSearchResults(query: query)
                }
                if canSearchLibrary && model.loading && !current { ProgressView("Searching library") }
                if canSearchLibrary && !model.loading && current && model.isEmpty {
                    Text(filters.hasFacets ? "No titles match these refinements." : "No matching titles in your connected library or guide.")
                        .foregroundStyle(.secondary)
                }
                if canSearchLibrary && current && !query.isEmpty {
                    LocalAssistanceSearchSection(query: query, candidates: model.items + model.artists,
                                                 loadedContext: model.loadedContext)
                        .id(identity)
                }
                if !query.isEmpty && !filters.libraryOnly {
                    if filters.scope.includesCatalog { ServerDiscoverySection(query: query, scope: filters.scope) }
                    if filters.scope == .all || filters.scope == .music { ServerDiscoverySection(query: query, scope: .music) }
                }
            } else {
                SearchExploreSection()
            }
        }
        .id(identity)
        .task(id: identity) { await model.load(query: query, store: store, filters: filters) }
        .task(id: showFilters ? store.accountContext : nil) {
            if showFilters { await model.loadFacets(store: store) }
        }
        .onChange(of: filters.hasFacets) { hasFacets in
            if hasFacets { filters.source = .library }
        }
        .onChange(of: store.supportsExplicitSearchSort) { supported in
            if !supported && !query.isEmpty { filters.sort = .relevance }
        }
        .onDisappear { model.cancel() }
    }

    private var scopePicker: some View {
        Group {
            #if os(tvOS)
            picker.pickerStyle(.segmented)
            #else
            picker
            #endif
        }.accessibilityIdentifier("searchScope")
    }
    private var picker: some View {
        Picker("Media type", selection: $filters.scope) {
            ForEach(UnifiedSearchScope.allCases.filter { $0 != .libraryOnly }) { scope in Text(scope.title).tag(scope) }
        }
    }
    private func selection(_ keyPath: WritableKeyPath<UnifiedSearchFilters, String?>) -> Binding<String> {
        Binding(get: { filters[keyPath: keyPath] ?? "" },
                set: { filters[keyPath: keyPath] = $0.isEmpty ? nil : $0 })
    }
    private func filterChip(_ title: String, clear: @escaping () -> Void) -> some View {
        Button(action: clear) { Label(title, systemImage: "xmark.circle.fill") }
            .font(.caption).buttonStyle(.bordered).accessibilityLabel("Remove filter: " + title)
    }
    private var activeFilterChips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack {
                if filters.watched != .all { filterChip(filters.watched.title) { filters.watched = .all } }
                if filters.favoritesOnly { filterChip("Favorites") { filters.favoritesOnly = false } }
                if let genre = filters.genre { filterChip(genre) { filters.genre = nil } }
                if let year = filters.year { filterChip(String(year)) { filters.year = nil } }
                if let tag = filters.tag { filterChip(tag) { filters.tag = nil } }
                if let id = filters.studioID {
                    filterChip(model.facets.studios.first { $0.id == id }?.name ?? "Studio") { filters.studioID = nil }
                }
                if let id = filters.collectionID {
                    filterChip(model.facets.collections.first { $0.id == id }?.name ?? "Collection") { filters.collectionID = nil }
                }
            }
        }
    }
    @ViewBuilder private var refinementControls: some View {
        Picker("Watch status", selection: $filters.watched) {
            ForEach(LibraryWatchFilter.allCases) { Text($0.title).tag($0) }
        }
        Toggle("Favorites only", isOn: $filters.favoritesOnly)
        if model.facetsLoading { ProgressView("Loading refinements") }
        if let genres = model.facets.genres, !genres.isEmpty {
            Picker("Genre", selection: selection(\.genre)) {
                Text("All genres").tag("")
                ForEach(genres, id: \.self) { Text($0).tag($0) }
            }
        }
        if let years = model.facets.years, !years.isEmpty {
            Picker("Release year", selection: Binding(get: { filters.year ?? 0 }, set: { filters.year = $0 == 0 ? nil : $0 })) {
                Text("All years").tag(0)
                ForEach(years, id: \.self) { Text(String($0)).tag($0) }
            }
        }
        Picker("Studio", selection: selection(\.studioID)) {
            Text("All studios").tag("")
            ForEach(model.facets.studios) { Text($0.name).tag($0.id) }
        }
        Picker("Tag", selection: selection(\.tag)) {
            Text("All tags").tag("")
            ForEach(model.facets.tags, id: \.self) { Text($0).tag($0) }
        }
        Picker("Collection", selection: selection(\.collectionID)) {
            Text("All collections").tag("")
            ForEach(model.facets.collections) { Text($0.name).tag($0.id) }
        }
        if model.facets.truncated == true {
            Text("Some refinements are available by opening their collection.")
                .font(.footnote).foregroundStyle(.secondary)
        }
        if let problem = model.facetsProblem {
            Text(problem).font(.footnote).foregroundStyle(.secondary)
            Button("Reload refinements") { Task { await model.loadFacets(store: store) } }
        }
    }
    @ViewBuilder private func result(_ item: MediaItem) -> some View {
        if ["Audio", "MusicAlbum", "MusicArtist", "Playlist"].contains(item.Type ?? "") {
            if item.Type == "Audio" {
                Button {
                    Task { await store.recordHomeSearch(query: query, selectedItem: item) }
                    Task { await store.playMusic([item]) }
                } label: { MusicRow(item: item) }
            } else {
                resultLink(item) { MusicRow(item: item) }
            }
        } else {
            resultLink(item) {
                HStack(spacing: 14) {
                    Artwork(item: item, thumbnailWidth: 128)
                        .aspectRatio(2 / 3, contentMode: .fit).frame(width: 42, height: 63)
                        .clipShape(RoundedRectangle(cornerRadius: 6)).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(item.displayTitle).font(.headline).lineLimit(1)
                        if !item.displaySubtitle.isEmpty {
                            Text(item.displaySubtitle).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                        }
                    }
                }
            }
        }
    }
    private func resultLink<LabelView: View>(_ item: MediaItem, @ViewBuilder label: @escaping () -> LabelView) -> some View {
        MediaNavigationLink(destination: .searchResult(item, query: query, accountContext: store.accountContext), label: label)
    }
}

/// Search has its own landing surface; exploring returns to the existing
/// category owner so playback, retained tabs and navigation history stay intact.
private struct SearchWelcomeHeader: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Welcome").font(.largeTitle.bold())
            Text("Find something to watch, listen to or read.")
                .font(.title3).foregroundStyle(BluefinStyle.secondaryText)
            Text("Search across catalogs or explore a section.")
                .foregroundStyle(BluefinStyle.secondaryText)
        }
        .padding(.vertical, 16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityIdentifier("searchWelcome")
    }
}

private struct SearchExploreSection: View {
    @Environment(\.bluefinExplore) private var explore
    @Environment(\.dynamicTypeSize) private var typeSize
    private let categories: [BluefinCategory] = [.shows, .movies, .music, .sports, .liveTV]

    private var columns: [GridItem] {
        if typeSize.isAccessibilitySize { return [GridItem(.flexible())] }
        #if os(tvOS)
        return [GridItem(.adaptive(minimum: 220), spacing: 18)]
        #else
        return [GridItem(.adaptive(minimum: 145), spacing: 12)]
        #endif
    }

    var body: some View {
        Section("Free libraries") {
            NavigationLink(destination: FreeLibraryDirectoryView()) {
                Label("Books, audiobooks, films and music", systemImage: "books.vertical")
            }.accessibilityIdentifier("searchExploreFreeLibraries")
        }
        if let explore {
            Section("Explore") {
                LazyVGrid(columns: columns, spacing: 16) {
                    ForEach(categories) { category in
                        Button { explore(category) } label: {
                            VStack(alignment: .leading, spacing: 20) {
                                Image(systemName: category.symbol)
                                    .font(.system(size: 30, weight: .regular))
                                    .accessibilityHidden(true)
                                Text(category.title).font(.headline)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                            .foregroundStyle(BluefinStyle.text)
                            .frame(maxWidth: .infinity, minHeight: 100, alignment: .leading)
                            .padding(12)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.bordered)
                        .accessibilityIdentifier("searchExplore-\(category.rawValue)")
                        .accessibilityLabel(category.title)
                        .accessibilityHint("Opens the \(category.title) section")
                    }
                }
                .padding(.vertical, 8)
                .accessibilityIdentifier("searchExplore")
            }
        }
    }
}

struct PublicCatalogExploreView: View {
    @EnvironmentObject private var store: LibraryStore
    let title: String
    let showsNavigationTitle: Bool
    @State private var query = ""
    @State private var scope: UnifiedSearchScope

    init(title: String = "Search", initialScope: UnifiedSearchScope = .all, showsNavigationTitle: Bool = true) {
        self.title = title
        self.showsNavigationTitle = showsNavigationTitle
        _scope = State(initialValue: [.movies, .tvShows, .music].contains(initialScope) ? initialScope : .all)
    }

    private var term: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        List {
            Group {
                #if !os(tvOS)
                if term.isEmpty { Section { SearchWelcomeHeader() } }
                #endif
                Section {
                    TextField("Movies, shows, music, books or audiobooks", text: $query)
                        .submitLabel(.search)
                        .accessibilityLabel("Search public catalogs")
                        .accessibilityIdentifier("publicCatalogQuery")
                    LocalAssistanceSpeechInput(text: $query, context: store.accountContext)
                    Picker("Catalog", selection: $scope) {
                        Text("All media").tag(UnifiedSearchScope.all)
                        Text("Movies").tag(UnifiedSearchScope.movies)
                        Text("TV Shows").tag(UnifiedSearchScope.tvShows)
                        Text("Music").tag(UnifiedSearchScope.music)
                    }.accessibilityIdentifier("publicCatalogScope")
                    if term.count == 1 {
                        Text("Enter at least two characters to search.").foregroundStyle(.secondary)
                    }
                }
                if term.isEmpty { SearchExploreSection() }
                if term.count >= 2 {
                    FreeLibrarySearchResults(query: term, scope: scope)
                    if scope == .all || scope == .tvShows {
                        PublicTitleSearchSection(query: term, catalog: .television)
                    }
                    if scope == .all || scope == .movies {
                        PublicTitleSearchSection(query: term, catalog: .film)
                    }
                    if scope == .all || scope == .music {
                        PublicMusicSearchResults(query: term)
                    }
                }
            }
            .listRowBackground(BluefinStyle.background)
        }
        .listStyle(.plain)
        .accessibilityIdentifier("publicCatalogExplore")
        .bluefinNavigationTitle(title, visible: showsNavigationTitle)
        .bluefinScreenSurface()
    }
}

struct FreeMediaBrowseView: View {
    let title: String
    let scope: UnifiedSearchScope
    @EnvironmentObject private var store: LibraryStore
    @AppStorage(PreloadedSample.enabledPreference) private var enabled = true
    @AppStorage(FreeLibraryPreferences.enabledKey) private var freeEnabled = FreeLibraryPreferences.initialEnabled()
    @AppStorage("publicCatalogCountry") private var country = PublicCatalogRegion.initial
    @AppStorage(PreloadedSample.removedPreference) private var removed = ""
    @ScaledMetric(relativeTo: .body) private var shelfWidth: CGFloat = 154

    private var samples: [PreloadedSample] {
        let _ = country
        return store.publicSamples(scope: scope, enabled: enabled && freeEnabled, removed: removed)
    }
    private var isHome: Bool { scope == .all }
    private var contentInset: CGFloat {
        #if os(tvOS)
        BluefinTVLayout.contentInset
        #else
        20
        #endif
    }

    var body: some View {
        GeometryReader { viewport in
            ScrollView {
                VStack(alignment: .leading, spacing: 30) {
                    #if os(tvOS)
                    if isHome { BluefinTVBrandHeading() }
                    #endif
                    if isHome { HomePersonalSources() }
                    FreeLibraryShelves(scope: scope, featured: true, viewport: viewport.size)
                    let other = samples
                    let videos = other.filter { $0.item.Type != "Audio" }
                    let songs = other.filter { $0.item.Type == "Audio" }
                    if !videos.isEmpty { shelf("Free to watch", samples: videos, availableWidth: viewport.size.width) }
                    if !songs.isEmpty { shelf("Free to listen", samples: songs, availableWidth: viewport.size.width) }
                    if samples.isEmpty && !isHome {
                        Label(scope == .movies ? "No free movies available" : "No free shows available",
                              systemImage: scope == .movies ? "film" : "tv")
                            .font(.headline).foregroundStyle(.secondary)
                            .padding(.horizontal, contentInset)
                    }
                    libraryActions
                        .padding(.horizontal, contentInset)
                }
                .padding(.bottom, 28)
            }
        }
        .background(BluefinBackground())
        #if !os(tvOS)
        .navigationTitle(title)
        #endif
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .bluefinRefresh { if store.session != nil { await store.refresh() } }
        .accessibilityIdentifier(isHome ? "streamingHome" : "freeVideoBrowse")
    }

    private func shelf(_ heading: String, samples: [PreloadedSample], availableWidth: CGFloat) -> some View {
        #if os(tvOS)
        let width: CGFloat = min(370, availableWidth * 0.27)
        #else
        let width = min(max(shelfWidth, availableWidth * 0.41), max(120, availableWidth - 60))
        #endif
        return VStack(alignment: .leading, spacing: 13) {
            Text(heading).font(.title2.bold())
                .accessibilityAddTraits(.isHeader)
                .padding(.horizontal, contentInset)
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(alignment: .top, spacing: 14) {
                    ForEach(samples) { sample in
                        NavigationLink {
                            PreloadedSampleDetail(sample: sample) { remove(sample) }
                        } label: {
                            VStack(alignment: .leading, spacing: 7) {
                                Color.clear.frame(width: width, height: width * 0.57)
                                    .overlay { FreeSampleArtwork(sample: sample) }
                                    .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                                    .accessibilityHidden(true)
                                Text(sample.item.title).font(.headline).lineLimit(2)
                                Text(sample.item.Type == "Audio" ? sample.item.subtitle : sample.category)
                                    .font(.subheadline).foregroundStyle(BluefinStyle.secondaryText).lineLimit(2)
                                    .fixedSize(horizontal: false, vertical: true)
                            }.frame(width: width, alignment: .leading)
                        }
                        .bluefinMediaCardStyle()
                        .accessibilityIdentifier(sample.id)
                    }
                }
                .padding(.horizontal, contentInset)
                #if os(tvOS)
                .padding(.vertical, 20)
                .focusSection()
                #endif
            }
        }
    }

    private var libraryActions: some View {
        VStack(alignment: .leading, spacing: 14) {
            #if !os(tvOS)
            if !isHome {
                NavigationLink(destination: DeviceVideoLibraryView(kind: scope == .movies ? .movie : .episode)) {
                    Label("Videos in Files", systemImage: "folder")
                }
            }
            #endif
            NavigationLink(destination: LibrarySourcePicker().bluefinBackNavigation()) {
                Label("Add to Library", systemImage: "plus.circle")
            }.accessibilityIdentifier("homeAddToLibrary")
            if let problem = store.libraryProblem {
                Text(problem).font(.subheadline).foregroundStyle(.secondary)
                    .accessibilityIdentifier("homeLibraryStatus")
                Button("Retry library") { Task { await store.refresh() } }.disabled(store.loading)
            }
        }
        #if os(tvOS)
        .bluefinActionStyle()
        #else
        .buttonStyle(.plain)
        #endif
        .font(.body.weight(.medium))
        .foregroundStyle(BluefinStyle.text)
    }

    private func remove(_ sample: PreloadedSample) {
        removed = PreloadedSample.removing(sample.id, from: removed)
    }
}

private struct FreeSampleArtwork: View {
    let sample: PreloadedSample

    var body: some View {
        AsyncImage(url: sample.artwork) { phase in
            if let image = phase.image {
                image.resizable().scaledToFill()
            } else {
                ZStack {
                    LinearGradient(colors: [BluefinStyle.brand.opacity(0.68), BluefinStyle.deepNavy],
                                   startPoint: .topLeading, endPoint: .bottomTrailing)
                    Image(systemName: sample.symbol)
                        .font(.largeTitle.weight(.light))
                        .foregroundStyle(BluefinStyle.moonSilver)
                }
            }
        }.accessibilityHidden(true)
    }
}

struct PreloadedSampleShelf: View {
    @EnvironmentObject private var store: LibraryStore
    @AppStorage(PreloadedSample.enabledPreference) private var enabled = true
    @AppStorage(FreeLibraryPreferences.enabledKey) private var freeEnabled = FreeLibraryPreferences.initialEnabled()
    @AppStorage("publicCatalogCountry") private var country = PublicCatalogRegion.initial
    @AppStorage(PreloadedSample.removedPreference) private var removed = ""
    let scope: UnifiedSearchScope
    private var samples: [PreloadedSample] {
        let _ = country
        return store.publicSamples(scope: scope, enabled: enabled && freeEnabled, removed: removed)
    }

    var body: some View {
        if !samples.isEmpty {
            Section("Preloaded Sample Pack") {
                ForEach(samples) { sample in
                    NavigationLink {
                        PreloadedSampleDetail(sample: sample) { remove(sample) }
                    } label: {
                        Label {
                            VStack(alignment: .leading, spacing: 4) {
                                Text(sample.item.title).font(.headline)
                                Text(sample.category).font(.subheadline).foregroundStyle(.secondary)
                            }
                        } icon: {
                            Image(systemName: sample.symbol).foregroundStyle(BluefinStyle.accent)
                        }
                    }
                    #if os(iOS)
                    .swipeActions {
                        Button("Remove") {
                            remove(sample)
                        }
                    }
                    #endif
                    .accessibilityIdentifier(sample.id)
                }
            }
        }
    }

    private func remove(_ sample: PreloadedSample) {
        removed = PreloadedSample.removing(sample.id, from: removed)
    }

}

private struct PreloadedSampleDetail: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.dismiss) private var dismiss
    let sample: PreloadedSample
    let remove: () -> Void

    var body: some View {
        GeometryReader { viewport in
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    HomeFeatureCard(title: sample.item.title, subtitle: sample.category, viewport: viewport.size) {
                        FreeSampleArtwork(sample: sample)
                    } actions: {
                        Button { Task { await store.play(sample.item, publicSample: true) } } label: {
                            Label(store.publicResumeTicks(sample.item) > 0 ? "Resume" : "Play", systemImage: "play.fill")
                        }
                        .bluefinActionStyle(primary: true)
                        .tint(BluefinStyle.primaryFill).foregroundStyle(BluefinStyle.onPrimary)
                        .disabled(store.startingPlayback)
                        .accessibilityIdentifier("freeDetailPlay")
                        if store.publicResumeTicks(sample.item) > 0 {
                            Button("Start over") { Task { await store.play(sample.item, fromBeginning: true, publicSample: true) } }
                                .disabled(store.startingPlayback)
                            Button("Clear progress") { store.clearPublicProgress(sample.item) }
                                .disabled(store.startingPlayback)
                        }
                    }
                    VStack(alignment: .leading, spacing: 14) {
                        if let overview = sample.item.Overview { Text(overview).font(.body) }
                        if let error = store.error { Text(error).foregroundStyle(.secondary) }
                        Text("Credits").font(.headline).accessibilityAddTraits(.isHeader)
                        Text(sample.credit).font(.subheadline).foregroundStyle(.secondary)
                        if let notice = sample.rightsNotice { Text(notice).font(.footnote) }
                        #if !os(tvOS)
                        Link("Original source", destination: sample.source)
                        Link("License and use terms", destination: sample.licenseURL)
                        #else
                        Text("Original source: \(sample.source.absoluteString)").font(.footnote)
                        Text("License and use terms: \(sample.licenseURL.absoluteString)").font(.footnote)
                        #endif
                        Button("Remove from Free libraries") {
                            remove()
                            dismiss()
                        }
                        .padding(.top, 8)
                    }.padding(.horizontal, 20)
                }.padding(.bottom, 32)
            }
        }
        .background(BluefinBackground())
        .navigationTitle(sample.item.title)
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .bluefinBackNavigation()
    }
}

struct PublicTitleSearchView: View {
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        BluefinNavigation {
            PublicCatalogExploreView(title: "Search")
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("Done") { dismiss() } }
                }
        }
    }
}

private enum PublicTitleCatalog {
    case television, film

    var operation: String { self == .television ? "publicTvSearch" : "publicFilmSearch" }
    var heading: String { self == .television ? "TV catalog" : "Film catalog" }
    var provider: String { self == .television ? "TVmaze" : "Wikidata" }
    var icon: String { self == .television ? "tv" : "film" }
}

private struct PublicTitleSearchSection: View {
    struct Page: Decodable, Sendable { let results: [Title] }
    struct Title: Decodable, Identifiable, Sendable {
        var id: URL { sourceUrl }
        let title: String
        let year: String?
        let description: String?
        let artwork: URL?
        let artworkCredit: PublicTitleProviderChoices.ArtworkCredit?
        let sourceUrl: URL
        let links: [PublicTitleProviderChoices.Destination]?
        let libraryEvidence: CatalogLibraryTitleEvidence.Initial
        private enum CodingKeys: String, CodingKey { case title, year, description, artwork, artworkCredit, sourceUrl, links }

        init(from decoder: Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            title = try values.decode(String.self, forKey: .title)
            year = try values.decodeIfPresent(String.self, forKey: .year)
            description = try values.decodeIfPresent(String.self, forKey: .description)
            artwork = try values.decodeIfPresent(URL.self, forKey: .artwork)
            artworkCredit = try values.decodeIfPresent(PublicTitleProviderChoices.ArtworkCredit.self, forKey: .artworkCredit)
            sourceUrl = try values.decode(URL.self, forKey: .sourceUrl)
            links = try values.decodeIfPresent([PublicTitleProviderChoices.Destination].self, forKey: .links)
            libraryEvidence = try CatalogLibraryTitleEvidence.Initial(from: decoder)
        }
    }

    let query: String
    let catalog: PublicTitleCatalog
    @EnvironmentObject private var store: LibraryStore
    @State private var assistanceSelection: Title?
    @State private var page: Page?
    @State private var failed = false
    @State private var retry = 0
    @State private var completedQuery = ""
    private var term: String { String(query.trimmingCharacters(in: .whitespacesAndNewlines).prefix(160)) }

    private func assistanceItem(_ item: Title) -> MediaItem {
        LocalGroundedInput.publicItem(identity: item.sourceUrl.absoluteString, title: item.title,
            description: item.description, kind: catalog == .film ? "Movie" : "Series", year: item.year)
    }

    var body: some View {
        Group {
            if term.count >= 2 {
                Section(catalog.heading) {
                    if completedQuery != term {
                        ProgressView("Searching \(catalog.heading.lowercased())")
                    } else if failed {
                        Text("Could not load \(catalog.provider) results.").foregroundStyle(.secondary)
                        Button("Retry \(catalog.heading.lowercased())") {
                            completedQuery = ""
                            retry += 1
                        }
                    } else if let page, page.results.isEmpty {
                        Text("No matches from \(catalog.provider).").foregroundStyle(.secondary)
                    } else if let page {
                        ForEach(page.results) { item in
                            NavigationLink {
                                PublicTitleProviderChoices(
                                catalogID: item.sourceUrl.lastPathComponent,
                                kind: catalog == .film ? "movie" : "series",
                                initialEvidence: item.libraryEvidence,
                                title: item.title,
                                subtitle: [item.description ?? item.year, catalog.provider].compactMap { $0 }.joined(separator: " · "),
                                artwork: item.artwork,
                                artworkCredit: item.artworkCredit,
                                overview: item.description,
                                initialLinks: item.links ?? [],
                                icon: catalog.icon
                                )
                            } label: {
                                HStack(spacing: 14) {
                                    AsyncImage(url: item.artwork) { image in image.resizable().scaledToFill() }
                                    placeholder: { Image(systemName: catalog.icon).foregroundStyle(.secondary) }
                                        .frame(width: 46, height: 64).clipped().accessibilityHidden(true)
                                    VStack(alignment: .leading, spacing: 4) {
                                        Text(item.title).font(.headline)
                                        Text([item.year, catalog.provider].compactMap { $0 }.joined(separator: " · "))
                                            .font(.caption).foregroundStyle(.secondary)
                                    }
                                }
                            }
                        }
                    }
                }
                if completedQuery == term, !failed, let page, !page.results.isEmpty {
                    LocalAssistanceSearchSection(query: query,
                        candidates: page.results.prefix(12).map(assistanceItem),
                        loadedContext: store.accountContext, openItem: { selected in
                            assistanceSelection = page.results.first { assistanceItem($0).Id == selected.Id }
                        })
                        .id(term)
                }
            }
        }
        .sheet(item: $assistanceSelection) { item in
            BluefinNavigation {
                PublicTitleProviderChoices(catalogID: item.sourceUrl.lastPathComponent,
                    kind: catalog == .film ? "movie" : "series", initialEvidence: item.libraryEvidence,
                    title: item.title, subtitle: [item.year, catalog.provider].compactMap { $0 }.joined(separator: " · "),
                    artwork: item.artwork, artworkCredit: item.artworkCredit, overview: item.description,
                    initialLinks: item.links ?? [], icon: catalog.icon)
            }
        }
        .onChange(of: store.accountContext) { _ in assistanceSelection = nil }
        .task(id: "\(retry):" + term) {
            let requested = term
            guard requested.count >= 2 else { page = nil; failed = false; completedQuery = ""; return }
            do {
                try await Task.sleep(nanoseconds: 650_000_000)
                let response: Page = try await RustBridge.call(catalog.operation, fields: [
                    "query": requested, "language": Locale.current.identifier.lowercased().replacingOccurrences(of: "_", with: "-")
                ])
                try Task.checkCancellation()
                page = response
                failed = false
                completedQuery = requested
            } catch is CancellationError {} catch {
                guard !Task.isCancelled else { return }
                page = nil
                failed = true
                completedQuery = requested
            }
        }
    }
}

private struct PublicTitleProviderChoices: View {
    struct Result: Decodable, Sendable {
        let links: [Destination]
        let description: String?
        let credits: [Credit]?
        let libraryEvidence: CatalogLibraryTitleEvidence
        private enum CodingKeys: String, CodingKey { case links, description, credits }
        init(from decoder: Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            links = try values.decode([Destination].self, forKey: .links)
            description = try values.decodeIfPresent(String.self, forKey: .description)
            credits = try values.decodeIfPresent([Credit].self, forKey: .credits)
            libraryEvidence = try CatalogLibraryTitleEvidence(from: decoder)
        }
    }
    struct Credit: Decodable, Sendable, Hashable { let name: String; let role: String }
    struct ArtworkCredit: Decodable, Sendable { let author: String; let url: URL; let license: String; let licenseUrl: URL? }
    struct Destination: Decodable, Sendable, Identifiable {
        let provider: String
        let url: URL
        let kind: String
        var id: URL { url }
        var action: String { (kind == "player" ? "Watch on " : "Open on ") + provider }
    }

    let catalogID: String
    let kind: String
    let initialEvidence: CatalogLibraryTitleEvidence.Initial
    private var imdbId: String? { initialEvidence.imdbID }
    let title: String
    let subtitle: String
    let artwork: URL?
    let artworkCredit: ArtworkCredit?
    let overview: String?
    let initialLinks: [Destination]
    let icon: String
    @EnvironmentObject private var store: LibraryStore
    @State private var attempt = 1
    @State private var completed = 0
    @State private var loadedResult: Result?
    @State private var resultKey: String?
    private var selectionKey: String { kind + ":" + catalogID }
    private var result: Result? { resultKey == selectionKey ? loadedResult : nil }
    private var destinations: [Destination] {
        var seen = Set<URL>()
        return ((result?.links ?? []) + initialLinks).filter { seen.insert($0.url).inserted }
    }

    @StateObject private var libraryMatches = CatalogLibraryModel()
    private var initialLibraryIdentity: PublicCatalogIdentity? {
        initialEvidence.libraryIdentity(kind: kind)
    }
    private var selectedIdentity: PublicCatalogIdentity? {
        if let result { return result.libraryEvidence.libraryIdentity(kind: kind, initial: initialEvidence) }
        return initialLibraryIdentity
    }

    var body: some View {
        List {
            Section {
                HStack(spacing: 14) {
                    AsyncImage(url: artwork) { image in
                        image.resizable().scaledToFill()
                    } placeholder: {
                        Image(systemName: icon).foregroundStyle(.secondary)
                    }
                    .frame(width: 100, height: 145).clipped().accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(title).font(.headline)
                        Text(subtitle).font(.caption).foregroundStyle(.secondary)
                        if let text = result?.description ?? overview, !text.isEmpty { Text(text) }
                    }
                }
                if let artworkCredit {
                    Link(artworkCredit.author, destination: artworkCredit.url)
                    if let license = artworkCredit.licenseUrl { Link(artworkCredit.license, destination: license) }
                }
            }
            if let text = result?.description ?? overview, !text.isEmpty {
                Section("Explore this description") {
                    LocalAssistanceSummary(item: LocalGroundedInput.publicItem(
                        identity: selectionKey, title: title, description: text,
                        kind: kind == "movie" ? "Movie" : "Series"),
                        description: text, context: store.accountContext)
                        .id(selectionKey)
                }
            }
            if let identity = selectedIdentity {
                CatalogLibrarySection(identity: identity, model: libraryMatches)
            }
            // Keep optional enrichment failures and contradictory claims consistent
            // across library matches and provider availability.
            if let identity = selectedIdentity,
               let reference = CatalogOfferReference(identity: identity) {
                if store.canBrowseLibrary && !store.preview {
                    Section("Availability") { CatalogOfferPanel(reference: reference) }
                } else {
                    PublicCatalogAccessSection(identity: identity)
                }
            } else if result != nil {
                Section("Availability") {
                    Text("The catalog could not confirm which title to use for availability.")
                        .foregroundStyle(.secondary)
                }
            }
            Section("Catalog links") {
                ForEach(destinations) { destination in
                    Link(destination.action, destination: destination.url)
                }
                if resultKey != selectionKey || attempt > completed { ProgressView("Looking up providers") }
                else if result == nil { Button("Retry provider lookup") { attempt += 1 } }
                else if destinations.isEmpty { Text("No direct provider destinations found.").foregroundStyle(.secondary) }
            }
            if let credits = result?.credits, !credits.isEmpty {
                Section("Credits") {
                    ForEach(credits.indices, id: \.self) { index in
                        VStack(alignment: .leading) {
                            Text(credits[index].name)
                            Text(credits[index].role).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
        .navigationTitle(title)
        .task(id: selectionKey + ":" + String(attempt)) {
            let request = attempt
            guard request > 0 else { return }
            var fields = ["id": catalogID, "kind": kind]
            fields["imdbId"] = imdbId
            do {
                let response: Result = try await RustBridge.call("publicTitleSources", fields: fields)
                try Task.checkCancellation()
                let nextIdentity = response.libraryEvidence.libraryIdentity(kind: kind, initial: initialEvidence)
                if selectedIdentity != nextIdentity { libraryMatches.cancel() }
                loadedResult = response
                resultKey = selectionKey
                completed = request
            } catch is CancellationError {} catch {
                guard !Task.isCancelled else { return }
                if selectedIdentity != initialLibraryIdentity { libraryMatches.cancel() }
                loadedResult = nil
                resultKey = selectionKey
                completed = request
            }
        }
    }
}

struct CatalogOfferReference: Hashable, Sendable {
    let kind: String
    let source: String
    let id: String
    var identity: PublicCatalogIdentity { .init(kind: kind, ids: [.init(source: source, id: id)]) }
    var music: Bool { identity.music }

    init?(identity: PublicCatalogIdentity) {
        switch identity.kind {
        case "movie", "series":
            if identity.ids.contains(where: { $0.source.caseInsensitiveCompare("tmdb") == .orderedSame }) {
                guard let id = identity.uniqueID(source: "tmdb") else { return nil }
                self.init(kind: identity.kind, source: "tmdb", id: id)
            } else {
                guard let id = identity.uniqueID(source: "imdb") else { return nil }
                self.init(kind: identity.kind, source: "imdb", id: id)
            }
        case "artist", "release", "releaseGroup", "recording", "musicVideo", "work":
            guard let id = identity.uniqueID(source: "musicbrainz") else { return nil }
            self.init(kind: identity.kind, source: "musicbrainz", id: id)
        default: return nil
        }
    }

    static func video(kind: String, tmdb: String?, imdb: String?) -> Self? {
        guard kind == "movie" || kind == "series" else { return nil }
        if let tmdb, tmdb.range(of: #"^[1-9][0-9]{0,11}$"#, options: .regularExpression) != nil {
            return Self(kind: kind, source: "tmdb", id: tmdb)
        }
        if let imdb, imdb.range(of: #"^tt[0-9]{7,12}$"#, options: .regularExpression) != nil {
            return Self(kind: kind, source: "imdb", id: imdb)
        }
        return nil
    }

    init?(item: MediaItem) {
        let ids = item.ProviderIds ?? [:]
        func provider(_ key: String) -> String? {
            let values = Set(ids.filter { $0.key.caseInsensitiveCompare(key) == .orderedSame }.map(\.value))
            return values.count == 1 ? values.first : nil
        }
        switch item.Type {
        case "Movie", "Series":
            guard let video = Self.video(kind: item.Type == "Movie" ? "movie" : "series",
                                         tmdb: provider("Tmdb"), imdb: provider("Imdb")) else { return nil }
            self = video
        case "MusicArtist", "MusicAlbum", "Audio":
            let mapping: (String, String)
            if item.Type == "MusicArtist" { mapping = ("artist", "MusicBrainzArtist") }
            else if item.Type == "Audio" { mapping = ("recording", "MusicBrainzRecording") }
            else if let group = provider("MusicBrainzReleaseGroup"), UUID(uuidString: group) != nil { mapping = ("releaseGroup", "MusicBrainzReleaseGroup") }
            else { mapping = ("release", "MusicBrainzAlbum") }
            guard let raw = provider(mapping.1), let uuid = UUID(uuidString: raw), uuid.uuidString != "00000000-0000-0000-0000-000000000000" else { return nil }
            self = Self(kind: mapping.0, source: "musicbrainz", id: uuid.uuidString.lowercased())
        default: return nil
        }
    }

    private init(kind: String, source: String, id: String) {
        self.kind = kind
        self.source = source
        self.id = id
    }
}

struct CatalogHostedContext: Hashable, Sendable {
    let account: UUID
    let paired: Bool
    let publicOrigin: String?
    var available: Bool { paired || publicOrigin != nil }
}

/// Each request keeps the selected account lifetime. An expired or changed
/// account never falls back to the anonymous public origin.
@MainActor struct CatalogHostedTransport: Sendable {
    let store: LibraryStore
    let context: CatalogHostedContext

    private func current() throws {
        try Task.checkCancellation()
        guard store.accountContext == context.account,
              (store.session != nil && !store.preview) == context.paired else { throw CancellationError() }
    }

    private func lookup<T: Decodable & Sendable>(_ operation: String,
                                                 fields: [String: Any]) async throws -> T {
        try current()
        let result: T
        if context.paired {
            result = try await store.authenticated(operation, fields: fields)
        } else {
            guard let server = context.publicOrigin else {
                throw BluefinError.message("Availability is unavailable.")
            }
            var request = fields
            request["server"] = server
            result = try await RustBridge.call(operation, fields: request)
        }
        try current()
        return result
    }

    func offers(_ reference: CatalogOfferReference, country: String?) async throws -> PublicCatalogOffers {
        var fields: [String: Any] = ["kind": reference.kind, "source": reference.source, "id": reference.id]
        if let country { fields["country"] = country }
        let response: PublicCatalogOffers = try await lookup("publicHostedCatalogOffers", fields: fields)
        return try response.validated(for: reference.identity, country: country)
    }

    func countries(_ reference: CatalogOfferReference) async throws -> PublicCatalogCountries {
        try await lookup("publicHostedCatalogProviders",
                         fields: ["kind": reference.kind, "source": reference.source, "id": reference.id])
    }
}

struct CatalogOfferPanel: View {
    private struct RegistryKey: Hashable, Sendable {
        let context: CatalogHostedContext
        let reference: CatalogOfferReference
    }
    private struct LookupRequest: Hashable, Sendable {
        let context: CatalogHostedContext
        let reference: CatalogOfferReference
        let country: String
        let retry: Int
        var registry: RegistryKey { .init(context: context, reference: reference) }
    }
    private struct Observation: Identifiable {
        let id = UUID()
        let country: String?
        let value: PublicCatalogSource
    }

    let reference: CatalogOfferReference
    @EnvironmentObject private var store: LibraryStore
    @AppStorage("publicCatalogCountry") private var country = PublicCatalogRegion.initial
    @State private var registry: [PublicCatalogCountries.Country] = []
    @State private var registrySources: [PublicCatalogSource] = []
    @State private var response: PublicCatalogOffers?
    @State private var observations: [Observation] = []
    @State private var retry = 0
    @State private var openMarkets: Set<String> = []
    @State private var registryFor: RegistryKey?
    @State private var responseFor: LookupRequest?
    @State private var requestGate = PublicCatalogRequestGate<LookupRequest>()
    @State private var loading = false
    @State private var completed = 0
    @State private var total = 0
    @State private var message: String?

    private var publicOrigin: String? {
        guard let configured = Bundle.main.object(forInfoDictionaryKey: "BluefinPublicCatalogOrigin") as? String,
              let url = URL(string: configured), url.scheme == "https", url.host != nil,
              url.user == nil, url.password == nil, url.query == nil, url.fragment == nil else { return nil }
        return configured
    }
    private var lookupContext: CatalogHostedContext {
        .init(account: store.accountContext, paired: store.session != nil && !store.preview,
              publicOrigin: publicOrigin)
    }
    private var lookupRequest: LookupRequest {
        .init(context: lookupContext, reference: reference, country: country, retry: retry)
    }
    private var activeRegistry: [PublicCatalogCountries.Country] {
        registryFor == lookupRequest.registry ? registry : []
    }
    private func name(_ code: String) -> String {
        if code.isEmpty { return "Region unverified" }
        return activeRegistry.first { $0.code == code }?.name ?? PublicCatalogRegion.name(code)
    }
    private var countries: [String] {
        let markets = responseFor == lookupRequest ? (response?.offers.map(\.market) ?? []) : []
        return PublicCatalogRegion.choices(reported: activeRegistry.map(\.code) + markets, selected: country)
            .sorted { name($0) < name($1) }
    }

    var body: some View {
        Group {
            PublicCatalogMarketPicker(country: $country, options: countries, name: name)
            if country == PublicCatalogRegion.initial {
                PublicCatalogMarketPrompt(country: $country)
            }
            if loading && responseFor == lookupRequest {
                if total > 0 {
                    ProgressView("Checking regions \(completed) of \(total)",
                                 value: Double(completed), total: Double(total))
                } else { ProgressView("Checking provider availability") }
            }
            if responseFor == lookupRequest, let message {
                Text(message).font(.caption).foregroundStyle(.secondary)
            }
            if !lookupContext.available {
                Text("Availability is unavailable.").foregroundStyle(.secondary)
            } else if let response, responseFor == lookupRequest {
                let groups = Dictionary(grouping: response.offers) { $0.market }
                    .filter { country.isEmpty || $0.key.isEmpty || $0.key == country }
                if groups.isEmpty && !loading {
                    let known = PublicCatalogSource.confirmsNoOffers(in: response.sources)
                        && (total == 0 || completed == total)
                    Text(known ? "No offers were reported for this selection." : "Availability is unknown.")
                        .foregroundStyle(.secondary)
                }
                ForEach(groups.keys.sorted(), id: \.self) { market in
                    let expanded = openMarkets.contains(market)
                    if groups.count == 1 {
                        Text(name(market)).font(.headline)
                    } else {
                        Button {
                            if expanded { openMarkets.remove(market) }
                            else { openMarkets.insert(market) }
                        } label: {
                            Label(name(market), systemImage: expanded ? "chevron.down" : "chevron.right")
                        }
                    }
                    if groups.count == 1 || expanded {
                        ForEach(groups[market] ?? []) { offer in
                            VStack(alignment: .leading, spacing: 4) {
                                TimelineView(.periodic(from: .now, by: 60)) { clock in
                                    if let destination = offer.preferredDestination(at: clock.date) {
                                        Link(destination: destination.url) {
                                            CatalogProviderLabel(service: offer.service, title: offer.action(destination))
                                        }
                                    } else { CatalogProviderLabel(service: offer.service, title: offer.service.name) }
                                }
                                Text(offer.facts).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
            if responseFor == lookupRequest && !observations.isEmpty {
                CatalogCoverageDisclosure {
                    ForEach(observations) { observation in
                        if let country = observation.country { Text(name(country)).font(.caption.bold()) }
                        PublicCatalogCoverage(sources: [observation.value])
                    }
                }
            }
            if lookupContext.available && !loading && country != PublicCatalogRegion.initial {
                Button("Refresh availability") { retry += 1 }
            }
        }
        .task(id: lookupRequest) { [requested = lookupRequest] in await load(requested) }
    }

    @MainActor private func load(_ requested: LookupRequest) async {
        guard let token = requestGate.begin(requested, current: lookupRequest,
                                            cancelled: Task.isCancelled) else { return }
        response = nil; observations = []; message = nil; openMarkets = []
        completed = 0; total = 0; loading = true; responseFor = requested
        defer { if requestGate.finish(token) { loading = false } }
        guard requested.context.available,
              requested.reference.music || requested.country != PublicCatalogRegion.initial else { return }
        let transport = CatalogHostedTransport(store: store, context: requested.context)
        do {
            let cachedRegistry = registryFor == requested.registry && !registry.isEmpty && requested.retry == 0
                ? PublicCatalogCountries(countries: registry, sources: registrySources) : nil
            let first = try await PublicCatalogAcquisition.first(country: requested.country,
                music: requested.reference.music,
                offers: { region in try await transport.offers(requested.reference, country: region) },
                countries: {
                    if let cachedRegistry { return cachedRegistry }
                    return try await transport.countries(requested.reference)
                })
            switch first {
            case .offers(let region, let result):
                try merge(result, for: requested, country: region, token: token)
                if requested.reference.music && region == nil {
                    message = "MusicBrainz links do not include regional availability. Select a country to check exact store listings."
                }
                return
            case .selectCountry: return
            case .countries(let result):
                guard requestGate.allows(token, current: lookupRequest,
                                         cancelled: Task.isCancelled) else { throw CancellationError() }
                var seen = Set<String>()
                registry = result.countries.compactMap { entry in
                    guard let code = PublicCatalogCountryScan.regions([entry.code]).first,
                          seen.insert(code).inserted else { return nil }
                    return .init(code: code, name: entry.name)
                }
                registrySources = result.sources
                registryFor = requested.registry
                observations = result.sources.map { Observation(country: nil, value: $0) }
            }
            let regions = PublicCatalogCountryScan.regions(registry.map(\.code))
            total = regions.count
            guard !regions.isEmpty else {
                message = "This source did not supply a country list. Availability remains unknown."
                return
            }
            if registrySources.contains(where: { $0.interrupted }) {
                message = "The source country list could not be confirmed. Refresh to continue."
                return
            }
            let finished = try await PublicCatalogCountryScan.run(regions: regions,
                fetch: { region in try await transport.offers(requested.reference, country: region) },
                interrupted: { $0.sources.contains(where: { $0.interrupted }) },
                receive: { region, result, count, _ in
                    try merge(result, for: requested, country: region, token: token)
                    completed = count
                })
            guard requestGate.allows(token, current: lookupRequest,
                                     cancelled: Task.isCancelled) else { throw CancellationError() }
            if !finished {
                message = "The source paused or failed. Loaded regions remain visible; refresh to continue."
            }
        } catch is CancellationError {
        } catch {
            guard requestGate.allows(token, current: lookupRequest,
                                     cancelled: Task.isCancelled) else { return }
            message = "Provider availability is temporarily unavailable. Loaded regions remain visible."
        }
    }

    @MainActor private func merge(_ result: PublicCatalogOffers, for requested: LookupRequest,
                                  country: String?,
                                  token: PublicCatalogRequestGate<LookupRequest>.Token) throws {
        guard requestGate.allows(token, current: lookupRequest,
                                 cancelled: Task.isCancelled) else { throw CancellationError() }
        let validated = try result.validated(for: requested.reference.identity, country: country)
        var merged = response?.offers ?? []
        var seen = Set(merged.map(\.id))
        merged.append(contentsOf: validated.offers.filter { seen.insert($0.id).inserted })
        merged.sort { ($0.service.name, $0.country ?? "", $0.accessLabel, $0.id) <
                      ($1.service.name, $1.country ?? "", $1.accessLabel, $1.id) }
        let offerSources = (response?.sources ?? []) + validated.sources
        observations.append(contentsOf: validated.sources.map { Observation(country: validated.country, value: $0) })
        response = .init(schemaVersion: 1, identity: requested.reference.identity,
                         country: requested.country.isEmpty ? nil : requested.country,
                         offers: merged, sources: offerSources)
    }
}

/// Navigation activates this screen for every supported input method. A merely
/// rendered search result does not write a preference or visit the owner.
struct HomeSearchDestination: View {
    let item: MediaItem
    let query: String
    let accountContext: UUID
    var onBack: (() -> Void)? = nil
    @EnvironmentObject private var store: LibraryStore
    @State private var recorded = false
    private var destination: MediaDestination {
        if ["MusicAlbum", "MusicArtist", "Playlist"].contains(item.Type ?? "") {
            return .musicCollection(item, type: item.Type == "MusicArtist" ? "MusicAlbum" : "Audio")
        }
        if ["TvChannel", "LiveTvChannel"].contains(item.Type ?? "") { return .channel(item) }
        return .detail(item)
    }
    var body: some View {
        Group {
            if ["Program", "LiveTvProgram"].contains(item.Type ?? "") {
                SearchProgrammeDestination(programme: item, onBack: onBack)
            } else { destination.screen(back: onBack) }
        }.task {
            guard !recorded, store.accountContext == accountContext else { return }
            recorded = true
            await store.recordHomeSearch(query: query, selectedItem: item)
        }
    }
}

private struct SearchProgrammeDestination: View {
    let programme: MediaItem
    var onBack: (() -> Void)?
    @EnvironmentObject private var store: LibraryStore
    @State private var channel: MediaItem?
    @State private var problem: String?
    @State private var opening = false
    private var isAiring: Bool {
        guard let start = programme.airingStart, let end = programme.airingEnd else { return false }
        let now = Date()
        return start <= now && now < end
    }

    var body: some View {
        Group {
            if let channel { LiveChannelView(channel: channel) }
            else {
                VStack(alignment: .leading, spacing: 16) {
                    Text(programme.title).font(.title.bold())
                    if let start = programme.airingStart {
                        Text(start.formatted(date: .abbreviated, time: .shortened)).foregroundStyle(.secondary)
                    }
                    if let overview = programme.Overview, !overview.isEmpty { Text(overview) }
                    if let problem { Text(problem).foregroundStyle(.secondary) }
                    if opening { ProgressView("Opening channel") }
                    else if isAiring && programme.ChannelId != nil {
                        Button("Watch live channel") { opening = true }
                    }
                }.padding()
            }
        }
        .bluefinBackNavigation(onBack)
        .task(id: opening) {
            guard opening else { return }
            defer { opening = false }
            let context = store.accountContext
            problem = nil
            guard isAiring, let id = programme.ChannelId else { return }
            do {
                let value = try await store.detail(MediaItem(Id: id))
                try Task.checkCancellation()
                guard store.accountContext == context, isAiring else { return }
                guard value.Id.lowercased() == id.lowercased(),
                      ["TvChannel", "LiveTvChannel"].contains(value.Type ?? "") else {
                    problem = "This channel is no longer available."; return
                }
                channel = value
            } catch is CancellationError {} catch {
                if store.accountContext == context { problem = error.localizedDescription }
            }
        }
    }
}

struct HomeHistorySettings: View {
    @EnvironmentObject private var store: LibraryStore
    var body: some View {
        Section("Home personalization") {
            Text("Your viewing progress and favorites shape Home on your account's server.")
                .font(.footnote).foregroundStyle(.secondary)
            if store.searchHistoryAvailable {
                Text("Submitted searches and selected results also help. Search history stays with this account for up to 90 days, with at most 64 recent events.")
                    .font(.footnote).foregroundStyle(.secondary)
                Button { Task { await store.clearHomeSearchHistory() } } label: {
                    Label(store.clearingHomeHistory ? "Clearing search history…" : "Clear search history", systemImage: "clock.arrow.circlepath")
                }.disabled(store.clearingHomeHistory)
            } else {
                Text("Search personalization becomes available when this server supports account search history.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
            if let problem = store.homeHistoryProblem {
                Text(problem).font(.footnote).foregroundStyle(.secondary)
            }
        }
    }
}


// MARK: - Public catalog contracts

struct PublicCatalogIdentity: Codable, Hashable, Sendable {
    struct Entry: Codable, Hashable, Sendable { let source: String; let id: String }
    let kind: String
    let ids: [Entry]
    var fields: [String: Any] { ["kind": kind, "ids": ids.map { ["source": $0.source, "id": $0.id] }] }
    var music: Bool { ["artist", "release", "releaseGroup", "recording", "musicVideo", "work"].contains(kind) }
    var key: String { kind + ":" + ids.map { $0.source + ":" + $0.id }.sorted().joined(separator: "|") }

    /// A namespace must identify exactly one subject. Equivalent duplicates are harmless.
    func uniqueID(source: String) -> String? {
        guard !ids.isEmpty, ids.count <= 12 else { return nil }
        let entries = ids.filter { $0.source.caseInsensitiveCompare(source) == .orderedSame }
        guard !entries.isEmpty else { return nil }
        let values = entries.compactMap { entry -> String? in
            switch source {
            case "tmdb" where kind == "movie" || kind == "series":
                let prefix = kind == "movie" ? "movie/" : "tv/"
                let value = entry.id.hasPrefix(prefix) ? String(entry.id.dropFirst(prefix.count)) : entry.id
                return value.range(of: #"^[1-9][0-9]{0,11}$"#, options: .regularExpression) != nil ? value : nil
            case "imdb" where kind == "movie" || kind == "series":
                return entry.id.range(of: #"^tt[0-9]{7,12}$"#, options: .regularExpression) != nil ? entry.id : nil
            case "musicbrainz", "musicbrainz-release-group":
                guard music, let uuid = UUID(uuidString: entry.id),
                      uuid.uuidString != "00000000-0000-0000-0000-000000000000" else { return nil }
                return uuid.uuidString.lowercased()
            default: return nil
            }
        }
        guard values.count == entries.count, Set(values).count == 1 else { return nil }
        return values.first
    }

    func matchesOfferSubject(_ requested: PublicCatalogIdentity) -> Bool {
        guard let reference = CatalogOfferReference(identity: requested) else { return false }
        if kind == requested.kind {
            return uniqueID(source: reference.source) == reference.id
        }
        return requested.kind == "releaseGroup" && reference.source == "musicbrainz"
            && kind == "release" && uniqueID(source: "musicbrainz") != nil
            && uniqueID(source: "musicbrainz-release-group") == reference.id
    }
}
struct PublicCatalogAttribution: Decodable, Sendable, Hashable { let name: String; let url: URL }
struct PublicCatalogSource: Decodable, Sendable {
    let source: String
    let status: String
    let observedAt: UInt64
    let scope: String
    let coverage: String
    let catalogUrl: URL?
    let attributions: [PublicCatalogAttribution]
    var interrupted: Bool { ["unavailable", "rateLimited", "denied", "invalidResponse", "identityMismatch"].contains(status) }

    var displayName: String {
        switch source {
        case "tmdb": "TMDB"
        case "tmdb-watch-page": "TMDB / JustWatch"
        case "musicbrainz": "MusicBrainz"
        case "itunes": "iTunes Store"
        case "apple": "Apple Music"
        case "movie-of-the-night": "Streaming Availability"
        case "catalog": "Catalog"
        default: "Custom source"
        }
    }

    /// Pass only sources from offer responses. Registry sources can reuse the same scope.
    /// An absent response cannot establish that there are no offers.
    static func confirmsNoOffers(in sources: [Self]) -> Bool {
        let evidence = sources.filter { ["regionalAvailability", "linkedAccess"].contains($0.scope) }
        return !evidence.isEmpty && evidence.allSatisfy {
            ["complete", "noOffers", "notFound"].contains($0.status)
        }
    }
    var description: String {
        switch status {
        case "complete": "Source checked"
        case "partial": "Partial source coverage"
        case "noOffers": "No offers reported"
        case "notFound": "Title not found by this source"
        case "unsupportedIdentity": "This source does not cover this media identity"
        case "unsupportedCountry": "This source cannot confirm this region"
        case "missingCredentials": "Source not configured"
        case "rateLimited": "Source rate limit reached"
        case "denied": "Source declined the request"
        case "identityMismatch": "Source identity did not match"
        case "invalidResponse": "Source returned an unreadable result"
        default: "Source temporarily unavailable"
        }
    }
}
struct PublicCatalogService: Decodable, Sendable {
    let source: String
    let id: String
    let name: String
    let logoUrl: URL?

    init(source: String, id: String, name: String, logoUrl: URL? = nil) {
        self.source = source
        self.id = id
        self.name = name
        self.logoUrl = logoUrl
    }
}

private struct CatalogProviderLabel: View {
    let service: PublicCatalogService
    let title: String

    private var logo: URL? {
        guard let url = service.logoUrl, url.scheme == "https", url.host != nil,
              url.user == nil, url.password == nil else { return nil }
        return url
    }

    var body: some View {
        HStack(spacing: 10) {
            if let logo {
                AsyncImage(url: logo) { image in
                    image.resizable().scaledToFit()
                } placeholder: {
                    Image(systemName: "play.rectangle").foregroundStyle(.secondary)
                }
                .frame(width: 32, height: 32)
                .clipShape(RoundedRectangle(cornerRadius: 6))
                .accessibilityHidden(true)
            }
            Text(title)
        }
    }
}
struct PublicCatalogOffer: Decodable, Identifiable, Sendable {
    struct Destination: Decodable, Sendable, Identifiable { let kind: String; let url: URL; var id: String { kind + url.absoluteString } }
    struct Price: Decodable, Sendable { let amount: String?; let currency: String?; let formatted: String? }
    struct Evidence: Decodable, Sendable {
        let source: String; let observedAt: UInt64; let availableSince: UInt64?
        let expiresAt: UInt64?; let expiresSoon: Bool; let regionVerified: Bool
    }
    let id: String
    let identity: PublicCatalogIdentity
    let country: String?
    let service: PublicCatalogService
    let accessType: String
    let rawAccessType: String?
    let addon: PublicCatalogService?
    let destinations: [Destination]
    let price: Price?
    let quality: String?
    let evidence: Evidence

    func matches(_ requested: PublicCatalogIdentity, country requestedCountry: String?) -> Bool {
        guard identity.matchesOfferSubject(requested) else { return false }
        guard let country else { return !evidence.regionVerified }
        return evidence.regionVerified && country.utf8.count == 2
            && country.utf8.allSatisfy { (65...90).contains($0) }
            && (requestedCountry == nil || country == requestedCountry)
    }
    func appDestination(for destination: Destination) -> ProviderDestination? {
        // A store purchase listing can use an Apple Music URL without being a
        // Music subscription offer. Keep its exact outbound URL, without a
        // Music app install fallback.
        let appleMusicURL = destination.url.host?.lowercased() == "music.apple.com"
        guard service.source.caseInsensitiveCompare("itunes") != .orderedSame,
              !(appleMusicURL && ["buy", "rent", "download"].contains(accessType)) else { return nil }
        return ProviderDestination.validated(name: service.name, rawURL: destination.url.absoluteString)
    }
    var accessLabel: String {
        switch accessType {
        case "subscription": "Subscription"
        case "rent": "Rent"
        case "buy": "Buy"
        case "free": "Free"
        case "ads": "With ads"
        case "addon": "Add-on"
        case "download": "Download"
        default: rawAccessType ?? "Provider listing"
        }
    }
    var priceLabel: String? {
        if let formatted = price?.formatted, !formatted.isEmpty { return formatted }
        guard let amount = price?.amount?.trimmingCharacters(in: .whitespacesAndNewlines),
              !amount.isEmpty, let value = Double(amount), value.isFinite, value >= 0 else { return nil }
        return [amount, price?.currency].compactMap { $0 }.joined(separator: " ")
    }
    var market: String {
        guard evidence.regionVerified, let country,
              PublicCatalogCountryScan.regions([country]) == [country] else { return "" }
        return country
    }
    func preferredDestination(at date: Date) -> Destination? {
        guard unavailableReason(at: date) == nil else { return nil }
        let order = accessType == "download" ? ["download", "title"] : ["player", "title", "download"]
        for kind in order {
            if let destination = destinations.first(where: {
                $0.kind == kind && $0.url.scheme?.lowercased() == "https" &&
                    $0.url.host != nil && $0.url.user == nil && $0.url.password == nil
            }) { return destination }
        }
        return nil
    }
    func action(_ destination: Destination) -> String {
        if ["rent", "buy", "download"].contains(accessType) { return "\(accessLabel) on \(service.name)" }
        let verb = destination.kind == "player" ? "Play" : destination.kind == "download" ? "Download" : "Open"
        return "\(verb) on \(service.name)"
    }
    var facts: String {
        let checked = evidence.observedAt > 0
            ? Date(timeIntervalSince1970: TimeInterval(evidence.observedAt)).formatted(date: .abbreviated, time: .shortened) : nil
        return [accessLabel, addon?.name, quality, priceLabel, unavailableReason(at: .now),
                !evidence.regionVerified ? "Region unverified" : nil, evidence.source, checked]
            .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }
    func unavailableReason(at date: Date) -> String? {
        let now = date.timeIntervalSince1970
        if let end = evidence.expiresAt, end > 0, TimeInterval(end) <= now { return "This offer has expired." }
        if let start = evidence.availableSince, TimeInterval(start) > now { return "This offer is not yet available." }
        return nil
    }
}
struct PublicCatalogOffers: Decodable, Sendable {
    let schemaVersion: Int
    let identity: PublicCatalogIdentity
    let country: String?
    let offers: [PublicCatalogOffer]
    let sources: [PublicCatalogSource]

    func validated(for requested: PublicCatalogIdentity, country requestedCountry: String?,
                   observedAt: UInt64 = UInt64(max(0, Date().timeIntervalSince1970))) throws -> Self {
        guard schemaVersion == 1, identity == requested, country == requestedCountry else {
            throw BluefinError.message("The source returned availability for a different title or country.")
        }
        let retained = offers.filter { $0.matches(requested, country: requestedCountry) }
        var observations = sources
        if retained.count != offers.count {
            observations.append(.init(source: "client-validation", status: "invalidResponse",
                observedAt: observedAt, scope: requested.music ? "linkedAccess" : "regionalAvailability",
                coverage: "partial", catalogUrl: nil, attributions: []))
        }
        return .init(schemaVersion: schemaVersion, identity: identity, country: country,
                     offers: retained, sources: observations)
    }
}
struct PublicCatalogCountries: Decodable, Sendable {
    struct Country: Decodable, Sendable { let code: String; let name: String }
    let countries: [Country]
    let sources: [PublicCatalogSource]
}
enum PublicCatalogAPI {
    static func offers(_ identity: PublicCatalogIdentity, country: String?) async throws -> PublicCatalogOffers {
        var fields: [String: Any] = ["identity": identity.fields]
        if let country, !country.isEmpty { fields["country"] = country }
        let response: PublicCatalogOffers = try await RustBridge.call("publicCatalogOffers", fields: fields)
        return try response.validated(for: identity, country: country)
    }
    static func countries(_ identity: PublicCatalogIdentity) async throws -> PublicCatalogCountries {
        try await RustBridge.call("publicCatalogCountries", fields: ["identity": identity.fields])
    }
}
enum PublicCatalogRegion {
    static let codes = PublicCatalogCountryScan.regions(Locale.isoRegionCodes).sorted()
    static let initial = "unselected"
    static let all = ""
    static func name(_ code: String) -> String { Locale.current.localizedString(forRegionCode: code) ?? code }
    static func suggestion(locale: Locale = .autoupdatingCurrent) -> String? {
        locale.regionCode.flatMap { codes.contains($0) ? $0 : nil }
    }
    static func choices(reported: [String], selected: String) -> [String] {
        PublicCatalogCountryScan.regions(codes + reported + [selected])
    }
}

private struct PublicCatalogMarketPicker: View {
    @Binding var country: String
    let options: [String]
    let name: (String) -> String

    var body: some View {
        PublicCountrySelectionLink(title: "Country", unselectedTitle: "Select a country",
                                   country: $country, options: options,
                                   allRegionsTitle: "All reported regions", name: name)
    }
}

private struct PublicCatalogMarketPrompt: View {
    @Binding var country: String

    var body: some View {
        if let suggested = PublicCatalogRegion.suggestion() {
            Button {
                country = suggested
            } label: {
                Label("Check in " + PublicCatalogRegion.name(suggested), systemImage: "globe")
            }
        } else {
            Text("Select a country to see providers and prices.").foregroundStyle(.secondary)
        }
    }
}

/// A selected country does not depend on the source's country registry. Only
/// all-reported video regions need that registry before bounded acquisition.
enum PublicCatalogAcquisition: Sendable {
    case offers(country: String?, value: PublicCatalogOffers)
    case countries(PublicCatalogCountries)
    case selectCountry

    @MainActor static func first(country: String, music: Bool,
                                 offers: @MainActor (String?) async throws -> PublicCatalogOffers,
                                 countries: @MainActor () async throws -> PublicCatalogCountries) async throws -> Self {
        try Task.checkCancellation()
        if country == PublicCatalogRegion.initial && !music { return .selectCountry }
        if country != PublicCatalogRegion.all || music {
            let region = [PublicCatalogRegion.initial, PublicCatalogRegion.all].contains(country) ? nil : country
            let value = try await offers(region)
            try Task.checkCancellation()
            return .offers(country: region, value: value)
        }
        let value = try await countries()
        try Task.checkCancellation()
        return .countries(value)
    }
}

/// A late canceled task cannot claim state, and an older generation cannot finish a newer one.
struct PublicCatalogRequestGate<Key: Hashable & Sendable>: Sendable {
    struct Token: Hashable, Sendable {
        let key: Key
        let generation: UUID
    }
    private(set) var current: Token? = nil

    mutating func begin(_ requested: Key, current key: Key, cancelled: Bool) -> Token? {
        guard !cancelled, requested == key else { return nil }
        let token = Token(key: requested, generation: UUID())
        current = token
        return token
    }

    func allows(_ token: Token, current key: Key, cancelled: Bool) -> Bool {
        !cancelled && current == token && token.key == key
    }

    mutating func finish(_ token: Token) -> Bool {
        guard current == token else { return false }
        current = nil
        return true
    }
}

/// The same bounded acquisition policy drives paired and standalone video offers.
enum PublicCatalogCountryScan {
    private struct Result<Value: Sendable>: Sendable {
        let country: String
        let value: Value
    }

    static func regions(_ values: [String]) -> [String] {
        var seen = Set<String>()
        return values.compactMap { value in
            guard value.utf8.count == 2, value.utf8.allSatisfy({
                (65...90).contains($0) || (97...122).contains($0)
            }) else { return nil }
            let code = value.uppercased()
            guard seen.insert(code).inserted else { return nil }
            return code
        }
    }

    /// Returns false after a source interruption. Results already delivered remain visible.
    @MainActor static func run<Value: Sendable>(
        regions values: [String],
        fetch: @escaping @Sendable (String) async throws -> Value,
        interrupted: @escaping @Sendable (Value) -> Bool,
        receive: @MainActor (String, Value, Int, Int) throws -> Void
    ) async throws -> Bool {
        let countries = regions(values)
        try Task.checkCancellation()
        return try await withThrowingTaskGroup(of: Result<Value>.self) { group in
            var next = 0
            var completed = 0
            for country in countries.prefix(3) {
                next += 1
                group.addTask {
                    try Task.checkCancellation()
                    return Result(country: country, value: try await fetch(country))
                }
            }
            while let result = try await group.next() {
                try Task.checkCancellation()
                completed += 1
                try receive(result.country, result.value, completed, countries.count)
                if interrupted(result.value) {
                    group.cancelAll()
                    return false
                }
                if next < countries.count {
                    let country = countries[next]; next += 1
                    group.addTask {
                        try Task.checkCancellation()
                        return Result(country: country, value: try await fetch(country))
                    }
                }
            }
            return true
        }
    }
}

private struct CatalogCoverageDisclosure<Content: View>: View {
    let content: Content
    @State private var expanded = false

    init(@ViewBuilder content: () -> Content) {
        self.content = content()
    }

    var body: some View {
        #if os(tvOS)
        Button {
            expanded.toggle()
        } label: {
            Label("Sources and coverage", systemImage: expanded ? "chevron.down" : "chevron.right")
        }
        if expanded { content }
        #else
        DisclosureGroup("Sources and coverage", isExpanded: $expanded) { content }
        #endif
    }
}

struct PublicCatalogCoverage: View {
    let sources: [PublicCatalogSource]
    var body: some View {
        ForEach(sources.indices, id: \.self) { index in
            let source = sources[index]
            VStack(alignment: .leading, spacing: 4) {
                Text(source.displayName + " · " + source.description).font(.caption)
                if source.observedAt > 0 {
                    Text("Checked " + Date(timeIntervalSince1970: TimeInterval(source.observedAt)).formatted(date: .abbreviated, time: .shortened))
                        .font(.caption2).foregroundStyle(.secondary)
                }
                ForEach(source.attributions, id: \.self) { credit in Link(credit.name, destination: credit.url).font(.caption) }
            }
        }
    }
}
struct PublicCatalogAccessSection: View {
    private struct Observation: Identifiable {
        let id = UUID()
        let country: String?
        let value: PublicCatalogSource
    }
    let identity: PublicCatalogIdentity
    @Environment(\.openURL) private var openURL
    @AppStorage("publicCatalogCountry") private var country = PublicCatalogRegion.initial
    @State private var offers: [PublicCatalogOffer] = []
    @State private var observations: [Observation] = []
    @State private var offerSources: [PublicCatalogSource] = []
    @State private var requestGate = PublicCatalogRequestGate<String>()
    @State private var attempt = 0
    @State private var loading = false
    @State private var total = 0
    @State private var completed = 0
    @State private var message: String?
    private var requestKey: String { identity.key + ":" + country + ":" + String(attempt) }
    var body: some View {
        Section(identity.music ? "Listen or buy" : "Where to watch") {
            PublicCatalogMarketPicker(country: $country,
                                       options: PublicCatalogRegion.codes.sorted {
                                           PublicCatalogRegion.name($0).localizedStandardCompare(PublicCatalogRegion.name($1)) == .orderedAscending
                                       }, name: PublicCatalogRegion.name)
            if country == PublicCatalogRegion.initial {
                PublicCatalogMarketPrompt(country: $country)
            }
            if loading {
                if total > 0 { ProgressView("Checking regions \(completed) of \(total)", value: Double(completed), total: Double(total)) }
                else { ProgressView("Checking provider availability") }
            }
            if let message { Text(message).font(.caption).foregroundStyle(.secondary) }
            ForEach(offers) { offer in
                VStack(alignment: .leading, spacing: 5) {
                    CatalogProviderLabel(service: offer.service, title: offer.service.name + (offer.addon.map { " · " + $0.name } ?? ""))
                        .font(.headline)
                    Text([offer.accessLabel, offer.priceLabel, offer.quality].compactMap { $0 }.joined(separator: " · "))
                    Text(offer.evidence.regionVerified
                        ? offer.country.map(PublicCatalogRegion.name) ?? "Region not supplied"
                        : "Region not confirmed").font(.caption).foregroundStyle(.secondary)
                    if let start = offer.evidence.availableSince {
                        Text("Available from " + Date(timeIntervalSince1970: TimeInterval(start)).formatted(date: .abbreviated, time: .omitted)).font(.caption)
                    }
                    if let end = offer.evidence.expiresAt {
                        Text("Available until " + Date(timeIntervalSince1970: TimeInterval(end)).formatted(date: .abbreviated, time: .omitted)).font(.caption)
                    } else if offer.evidence.expiresSoon { Text("Leaving soon").font(.caption) }
                    TimelineView(.periodic(from: .now, by: 60)) { context in
                        if let reason = offer.unavailableReason(at: context.date) {
                            Text(reason).font(.caption).foregroundStyle(.secondary)
                        } else {
                            ForEach(offer.destinations) { destination in
                                if destination.kind != "download",
                                   offer.service.name.caseInsensitiveCompare("Apple Music") == .orderedSame,
                                   !["buy", "rent", "download"].contains(offer.accessType) {
                                    AppleMusicOfferButton(url: destination.url,
                                        canOpen: { offer.unavailableReason(at: .now) == nil })
                                }
                                if destination.kind != "download",
                                   !["buy", "rent", "download"].contains(offer.accessType),
                                   offer.service.name.caseInsensitiveCompare("YouTube") == .orderedSame {
                                    YouTubePublicButton(url: destination.url, title: offer.service.name,
                                        canOpen: { offer.unavailableReason(at: .now) == nil })
                                }
                                if let provider = offer.appDestination(for: destination) {
                                    ProviderHandoffButton(destination: provider, label: "Open on " + offer.service.name,
                                        canOpen: { offer.unavailableReason(at: .now) == nil })
                                } else {
                                    Button("Open on " + offer.service.name) {
                                        // Recheck at the click boundary even if the row's clock has not refreshed.
                                        guard offer.unavailableReason(at: .now) == nil else { return }
                                        openURL(destination.url)
                                    }
                                }
                            }
                            if offer.destinations.isEmpty { Text("Source reports availability without a direct destination.").font(.caption) }
                        }
                    }
                    if offer.evidence.observedAt > 0 {
                        Text("Reported " + Date(timeIntervalSince1970: TimeInterval(offer.evidence.observedAt)).formatted(date: .abbreviated, time: .shortened))
                            .font(.caption2).foregroundStyle(.secondary)
                    }
                }
            }
            if !loading && offers.isEmpty && (identity.music || country != PublicCatalogRegion.initial) {
                let known = PublicCatalogSource.confirmsNoOffers(in: offerSources)
                    && (total == 0 || completed == total)
                Text(known ? "No offers were reported for this selection."
                    : "Availability could not be confirmed for every source. Check coverage or retry.")
                    .foregroundStyle(.secondary)
            }
            if !loading && (identity.music || country != PublicCatalogRegion.initial) {
                Button("Refresh availability") { attempt += 1 }
            }
            CatalogCoverageDisclosure {
                ForEach(observations) { observation in
                    if let code = observation.country { Text(PublicCatalogRegion.name(code)).font(.caption.bold()) }
                    PublicCatalogCoverage(sources: [observation.value])
                }
                Text("Playback is subject to the provider’s subscription and access rules.").font(.caption).foregroundStyle(.secondary)
            }
        }
        .task(id: requestKey) { [requested = requestKey] in await load(requested) }
    }

    @MainActor private func load(_ requested: String) async {
        guard let token = requestGate.begin(requested, current: requestKey,
                                            cancelled: Task.isCancelled) else { return }
        let requestedIdentity = identity
        let selected = country
        offers = []; observations = []; offerSources = []; message = nil
        completed = 0; total = 0; loading = true
        defer { if requestGate.finish(token) { loading = false } }
        do {
            let first = try await PublicCatalogAcquisition.first(country: selected, music: requestedIdentity.music,
                offers: { region in try await PublicCatalogAPI.offers(requestedIdentity, country: region) },
                countries: { try await PublicCatalogAPI.countries(requestedIdentity) })
            let registry: PublicCatalogCountries
            switch first {
            case .offers(let region, let result):
                try merge(result, identity: requestedIdentity, country: region, token: token)
                if requestedIdentity.music && region == nil {
                    message = "MusicBrainz links do not include regional availability. Select a country to check exact store listings."
                }
                return
            case .selectCountry: return
            case .countries(let result):
                registry = result
            }
            guard requestGate.allows(token, current: requestKey,
                                     cancelled: Task.isCancelled) else { throw CancellationError() }
            observations.append(contentsOf: registry.sources.map { Observation(country: nil, value: $0) })
            let regions = PublicCatalogCountryScan.regions(registry.countries.map(\.code))
            total = regions.count
            guard !regions.isEmpty else {
                message = "This source did not supply a country list. Availability remains unknown."
                return
            }
            if registry.sources.contains(where: { $0.interrupted }) {
                message = "The source country list could not be confirmed. Refresh to continue."
                return
            }
            let finished = try await PublicCatalogCountryScan.run(regions: regions,
                fetch: { region in try await PublicCatalogAPI.offers(requestedIdentity, country: region) },
                interrupted: { $0.sources.contains(where: { $0.interrupted }) },
                receive: { region, result, count, _ in
                    try merge(result, identity: requestedIdentity, country: region, token: token)
                    completed = count
                })
            guard requestGate.allows(token, current: requestKey,
                                     cancelled: Task.isCancelled) else { throw CancellationError() }
            if !finished {
                message = "The source paused or failed. Loaded regions remain visible; refresh to continue."
            }
        } catch is CancellationError {
        } catch {
            guard requestGate.allows(token, current: requestKey,
                                     cancelled: Task.isCancelled) else { return }
            message = "Provider availability is temporarily unavailable."
        }
    }

    @MainActor private func merge(_ response: PublicCatalogOffers, identity: PublicCatalogIdentity,
                                  country: String?, token: PublicCatalogRequestGate<String>.Token) throws {
        guard requestGate.allows(token, current: requestKey,
                                 cancelled: Task.isCancelled) else { throw CancellationError() }
        let validated = try response.validated(for: identity, country: country)
        var seen = Set(offers.map(\.id))
        offers.append(contentsOf: validated.offers.filter { seen.insert($0.id).inserted })
        offers.sort { ($0.service.name, $0.country ?? "", $0.accessLabel, $0.id) < ($1.service.name, $1.country ?? "", $1.accessLabel, $1.id) }
        offerSources.append(contentsOf: validated.sources)
        observations.append(contentsOf: validated.sources.map { Observation(country: validated.country, value: $0) })
    }
}
struct PublicMusicItem: Decodable, Identifiable, Sendable {
    struct ArtworkCredit: Decodable, Sendable { let author: String; let url: URL; let license: String; let licenseUrl: URL? }
    let identity: PublicCatalogIdentity
    let title: String
    let subtitle: String
    let artwork: URL?
    let artworkCredit: ArtworkCredit?
    let sourceUrl: URL
    let number: String?
    var id: String { identity.key }
}
struct PublicMusicSearchPage: Decodable, Sendable {
    let results: [PublicMusicItem]
    let total: Int
    let offset: Int
    let sources: [PublicCatalogSource]
}
struct PublicMusicDetail: Decodable, Sendable {
    struct Fact: Decodable, Identifiable, Sendable { let label: String; let value: String; var id: String { label } }
    let item: PublicMusicItem?
    let description: String?
    let facts: [Fact]
    let related: [PublicMusicItem]
    let tracks: [PublicMusicItem]?
    let trackEdition: PublicMusicItem?
    let sources: [PublicCatalogSource]
}
struct PublicMusicSearchResults: View {
    let query: String

    var body: some View {
        RankedPublicMusicResults(term: String(query.trimmingCharacters(in: .whitespacesAndNewlines).prefix(160)))
            .id(query)
    }
}

private enum PublicMusicSearchKind: String, CaseIterable {
    case artist, releaseGroup, recording

    var heading: String {
        switch self {
        case .artist: "Artists"
        case .releaseGroup: "Albums"
        case .recording: "Songs and recordings"
        }
    }
}

private struct RankedPublicMusicResults: View {
    let term: String
    @State private var scores: [PublicMusicSearchKind: Int] = [:]

    var body: some View {
        ForEach(MusicSearchRelevance.order(PublicMusicSearchKind.allCases, scores: scores), id: \.self) { kind in
            PublicMusicSearchSection(term: term, kind: kind) { scores[kind] = $0 }
        }
    }
}

private struct PublicMusicSearchSection: View {
    let term: String
    let kind: PublicMusicSearchKind
    var rankFirstPage: (Int) -> Void
    @State private var items: [PublicMusicItem] = []
    @State private var total = 0
    @State private var offset = 0
    @State private var retry = 0
    @State private var failed = false
    @State private var loading = false
    @State private var completedQuery = ""
    private var heading: String { kind.heading }
    var body: some View {
        Group {
            if term.count >= 2 {
                Section(heading) {
                    if completedQuery != term || loading { ProgressView("Searching \(heading.lowercased())") }
                    if completedQuery == term {
                        ForEach(items) { item in
                            NavigationLink { PublicMusicDetailView(initial: item) } label: {
                                HStack(spacing: 12) {
                                    AsyncImage(url: item.artwork) { image in image.resizable().scaledToFill() }
                                        placeholder: { Image(systemName: kind == .artist ? "person.crop.square" : "music.note") }
                                        .frame(width: 56, height: 56).clipped().accessibilityHidden(true)
                                    VStack(alignment: .leading) { Text(item.title); Text(item.subtitle).font(.caption).foregroundStyle(.secondary) }
                                }
                            }
                        }
                        if failed {
                            Text("MusicBrainz is temporarily unavailable.").foregroundStyle(.secondary)
                            Button("Retry music search") { retry += 1 }
                        }
                        else if items.isEmpty { Text("No matches from MusicBrainz.").foregroundStyle(.secondary) }
                        if items.count < total && !loading { Button("Load more \(heading.lowercased())") { offset += 20 } }
                        Text("MusicBrainz · \(items.count) of \(total) results").font(.caption2).foregroundStyle(.secondary)
                    }
                }
            }
        }
        .task(id: term + ":" + String(offset) + ":" + String(retry)) {
            let requested = term
            guard requested.count >= 2 else { items = []; completedQuery = ""; return }
            let requestedOffset = completedQuery == requested ? offset : 0
            if completedQuery != requested { items = []; total = 0; offset = 0 }
            loading = true
            do {
                if requestedOffset == 0 { try await Task.sleep(nanoseconds: 650_000_000) }
                let result: PublicMusicSearchPage = try await RustBridge.call("publicMusicSearch", fields: [
                    "query": requested, "kind": kind.rawValue, "offset": requestedOffset
                ])
                try Task.checkCancellation()
                let relevance = MusicSearchRelevance(requested)
                var ranked: [(index: Int, result: PublicMusicItem, score: Int)] = []
                for (index, item) in result.results.enumerated() {
                    ranked.append((index: index, result: item, score: relevance.score(item.title)))
                }
                ranked.sort { left, right in
                    if left.score == right.score { return left.index < right.index }
                    return left.score > right.score
                }
                if requestedOffset == 0 { rankFirstPage(ranked.first?.score ?? -1) }
                var seen = Set(items.map(\.id))
                items.append(contentsOf: ranked.map(\.result).filter { seen.insert($0.id).inserted })
                total = result.total
                failed = result.sources.contains(where: { $0.interrupted })
                completedQuery = requested; loading = false
            } catch is CancellationError {} catch {
                guard !Task.isCancelled else { return }
                failed = true; completedQuery = requested; loading = false
            }
        }
    }
}
struct PublicMusicDetailView: View {
    let initial: PublicMusicItem
    @EnvironmentObject private var store: LibraryStore
    @State private var loadedDetail: PublicMusicDetail?
    @State private var detailKey: String?
    private var detail: PublicMusicDetail? { detailKey == initial.id ? loadedDetail : nil }
    @State private var failed = false
    @State private var attempt = 0
    private var item: PublicMusicItem { detail?.item ?? initial }
    @StateObject private var libraryMatches = CatalogLibraryModel()
    var body: some View {
        List {
            TupleView((
                metadataSection,
                CatalogLibrarySection(identity: item.identity, model: libraryMatches),
                PublicCatalogAccessSection(identity: item.identity),
                tracks,
                relatedMusic,
                sourceSection
            ))
        }
        .navigationTitle(item.title)
        .task(id: initial.id + ":" + String(attempt)) {
            do {
                let result: PublicMusicDetail = try await RustBridge.call("publicMusicDetail", fields: ["identity": initial.identity.fields])
                try Task.checkCancellation()
                if item.identity != (result.item?.identity ?? initial.identity) { libraryMatches.cancel() }
                loadedDetail = result
                detailKey = initial.id
                failed = result.item == nil
            } catch is CancellationError {} catch {
                guard !Task.isCancelled else { return }
                failed = true
            }
        }
    }

    private var metadataSection: some View {
        Section {
            TupleView((
                musicHeading,
                artworkCredit,
                musicDescription,
                ForEach(detail?.facts ?? []) { fact in
                    HStack {
                        Text(fact.label)
                        Spacer()
                        Text(fact.value).foregroundStyle(.secondary)
                    }
                    .accessibilityElement(children: .combine)
                },
                loadingStatus
            ))
        }
    }

    private var musicHeading: some View {
        HStack(alignment: .top, spacing: 16) {
            AsyncImage(url: item.artwork) { image in image.resizable().scaledToFit() }
                placeholder: { Image(systemName: item.identity.kind == "artist" ? "person.crop.square" : "music.note") }
                .frame(width: 120, height: 120).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 6) {
                Text(item.title).font(.title2)
                Text(item.subtitle).foregroundStyle(.secondary)
            }
        }
    }

    @ViewBuilder private var artworkCredit: some View {
        if let credit = item.artworkCredit {
            Link(credit.author, destination: credit.url)
            if let license = credit.licenseUrl { Link(credit.license, destination: license) }
        } else if item.artwork != nil {
            Link("Cover Art Archive", destination: URL(string: "https://coverartarchive.org/")!)
        }
    }

    @ViewBuilder private var loadingStatus: some View {
        if failed { Button("Retry music details") { attempt += 1 } }
        else if detail == nil { ProgressView("Loading music details") }
    }

    @ViewBuilder private var musicDescription: some View {
        if let description = detail?.description, !description.isEmpty {
            Text(description)
            LocalAssistanceSummary(item: LocalGroundedInput.publicItem(identity: item.id,
                title: item.title, description: description, kind: "MusicAlbum"),
                description: description, context: store.accountContext)
                .id(item.id)
        }
    }

    @ViewBuilder private var tracks: some View {
        if let tracks = detail?.tracks, !tracks.isEmpty { trackSection(tracks) }
    }

    @ViewBuilder private var relatedMusic: some View {
        if let related = detail?.related, !related.isEmpty {
            Section("Related music") {
                ForEach(related) { relatedItem in
                    NavigationLink { PublicMusicDetailView(initial: relatedItem) } label: {
                        VStack(alignment: .leading) {
                            Text(relatedItem.title)
                            Text(relatedItem.subtitle).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
    }

    private var sourceSection: some View {
        Section("Catalog source") {
            Link("View on MusicBrainz", destination: item.sourceUrl)
            if let detail { PublicCatalogCoverage(sources: detail.sources) }
        }
    }

    private func trackSection(_ tracks: [PublicMusicItem]) -> some View {
        Section("Tracks") {
            if let edition = detail?.trackEdition {
                Text("Edition: " + edition.title + " · " + edition.subtitle)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            ForEach(tracks.indices, id: \.self) { index in
                let track = tracks[index]
                let prefix = track.number.flatMap { $0.isEmpty ? nil : $0 + " · " } ?? ""
                NavigationLink { PublicMusicDetailView(initial: track) } label: {
                    Text(prefix + track.title)
                }
            }
        }
    }
}
