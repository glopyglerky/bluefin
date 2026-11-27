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
    var hasFacets: Bool { studioID != nil || tag != nil || collectionID != nil }
    var count: Int { [studioID, tag, collectionID].compactMap { $0 }.count }
}

struct UnifiedSearchIdentity: Hashable {
    let query: String
    let filters: UnifiedSearchFilters
    let account: UUID
}

enum UnifiedSearchLane: String, CaseIterable, Sendable {
    case library, artists, people, programmes, channels
    var title: String {
        switch self {
        case .library: "Your library"
        case .artists: "Artists"
        case .people: "People in your library"
        case .programmes: "On now and upcoming"
        case .channels: "Channels"
        }
    }
}

/// Every page carries the same server filters. Guide endpoints do not support
/// library metadata facets, so refined searches use the scoped Items endpoint.
struct UnifiedSearchRequest {
    let query: String
    let filters: UnifiedSearchFilters
    let minEndDate: String
    init(query: String, filters: UnifiedSearchFilters, now: Date = Date()) {
        self.query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        self.filters = filters
        minEndDate = ISO8601DateFormatter().string(from: now)
    }
    var lanes: [UnifiedSearchLane] {
        if filters.hasFacets { return [.library] }
        if filters.scope == .liveTv { return [.programmes, .channels] }
        if filters.scope == .people { return [.people] }
        var values: [UnifiedSearchLane] = [.library]
        if filters.scope.includesArtists { values.append(.artists) }
        if filters.scope == .all { values.append(.people) }
        if filters.scope.includesChannels { values += [.programmes, .channels] }
        return values
    }
    var isActive: Bool { !query.isEmpty || filters.scope != .all || filters.hasFacets }
    func call(for lane: UnifiedSearchLane, start: Int) -> (operation: String, fields: [String: Any]) {
        var fields: [String: Any] = ["startIndex": start, "limit": 60]
        if !query.isEmpty { fields["searchTerm"] = query }
        switch lane {
        case .library:
            fields["searchScope"] = filters.scope == .libraryOnly || filters.scope == .people ? "all" : filters.scope.rawValue
            if let id = filters.studioID { fields["studioIds"] = [id] }
            if let tag = filters.tag { fields["tags"] = [tag] }
            if let id = filters.collectionID { fields["parentId"] = id }
            return ("items", fields)
        case .artists:
            fields["kind"] = "artists"
            return ("musicItems", fields)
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

struct UnifiedSearchPage {
    private(set) var items: [MediaItem] = []
    private(set) var nextIndex = 0
    private(set) var total = 0
    var hasMore: Bool { nextIndex < total }
    mutating func append(_ page: ItemPage) {
        var existing = Set(items.map(\.Id))
        items += page.Items.filter { existing.insert($0.Id).inserted }
        nextIndex += page.Items.count
        total = page.Items.isEmpty ? nextIndex : max(nextIndex, page.TotalRecordCount ?? nextIndex)
    }
}

struct UnifiedSearchFacetOption: Decodable, Identifiable {
    let id: String
    let name: String
}
struct UnifiedSearchFacets: Decodable {
    var studios: [UnifiedSearchFacetOption] = []
    var tags: [String] = []
    var collections: [UnifiedSearchFacetOption] = []
    var truncated: Bool?
}

@MainActor final class UnifiedSearchModel: ObservableObject {
    @Published private(set) var pages: [UnifiedSearchLane: UnifiedSearchPage] = [:]
    @Published private(set) var loading = false
    @Published private(set) var loadedContext: UUID?
    @Published private(set) var failures: [String] = []
    @Published private(set) var filters = UnifiedSearchFilters()
    @Published private(set) var facets = UnifiedSearchFacets()
    @Published private(set) var facetsLoading = false
    @Published private(set) var facetsProblem: String?
    private var facetsContext: UUID?
    private var generation = UUID()
    private var request: UnifiedSearchRequest?
    private var moreTask: Task<Void, Never>?
    private enum Part { case page(UnifiedSearchLane, ItemPage), failure(String) }
    var items: [MediaItem] { pages[.library]?.items ?? [] }
    var artists: [MediaItem] { pages[.artists]?.items ?? [] }
    var channels: [MediaItem] { pages[.channels]?.items ?? [] }
    var programmes: [MediaItem] { pages[.programmes]?.items ?? [] }
    var isEmpty: Bool { pages.values.allSatisfy { $0.items.isEmpty } }

    func load(query: String, store: LibraryStore, filters: UnifiedSearchFilters = .init()) async {
        moreTask?.cancel(); moreTask = nil
        let current = UUID(); generation = current
        let context = store.accountContext
        let request = UnifiedSearchRequest(query: query, filters: filters)
        self.request = request; self.filters = filters
        loadedContext = nil; pages = [:]; failures = []; loading = request.isActive
        guard request.isActive else { return }
        defer { if generation == current { loading = false } }
        await withTaskGroup(of: Part.self) { group in
            for lane in request.lanes {
                group.addTask {
                    do { return .page(lane, try await Self.fetch(request, lane: lane, start: 0, store: store, context: context)) }
                    catch is CancellationError { return .failure("") }
                    catch { return .failure(lane.title + ": " + error.localizedDescription) }
                }
            }
            for await part in group {
                guard generation == current, !Task.isCancelled, store.accountContext == context else {
                    group.cancelAll(); continue
                }
                loadedContext = context
                switch part {
                case .page(let lane, let page):
                    var result = UnifiedSearchPage(); result.append(page); pages[lane] = result
                case .failure(let message):
                    if !message.isEmpty { failures.append(message) }
                }
            }
        }
    }

    func loadMore(_ lane: UnifiedSearchLane, store: LibraryStore) {
        guard !loading, let request, let page = pages[lane], page.hasMore,
              loadedContext == store.accountContext else { return }
        let current = generation, context = store.accountContext
        loading = true
        moreTask = Task {
            defer { if generation == current { loading = false } }
            do {
                let next = try await Self.fetch(request, lane: lane, start: page.nextIndex, store: store, context: context)
                try Task.checkCancellation()
                guard generation == current, store.accountContext == context else { return }
                var updated = page; updated.append(next); pages[lane] = updated
            } catch is CancellationError {} catch {
                guard generation == current, store.accountContext == context else { return }
                failures.append(lane.title + ": " + error.localizedDescription)
            }
        }
    }

    func cancel() { moreTask?.cancel(); moreTask = nil; generation = UUID(); loading = false }

    private static func fetch(_ request: UnifiedSearchRequest, lane: UnifiedSearchLane, start: Int,
                              store: LibraryStore, context: UUID) async throws -> ItemPage {
        try Task.checkCancellation()
        guard store.accountContext == context else { throw CancellationError() }
        if store.preview {
            if request.filters.hasFacets { return .init(Items: [], TotalRecordCount: 0) }
            switch lane {
            case .library:
                return try await store.items(query: request.query, start: start, includeItemTypes: request.filters.scope.previewTypes)
            case .artists:
                return try await store.musicItems(type: "MusicArtist", start: start, query: request.query)
            case .people, .programmes, .channels:
                return .init(Items: [], TotalRecordCount: 0)
            }
        }
        let call = request.call(for: lane, start: start)
        let page: ItemPage = try await store.authenticated(call.operation, fields: call.fields)
        guard store.accountContext == context else { throw CancellationError() }
        return page
    }

    func loadFacets(store: LibraryStore) async {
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

struct UnifiedSearchResults: View {
    let query: String
    @EnvironmentObject private var store: LibraryStore
    @StateObject private var model = UnifiedSearchModel()
    @State private var filters: UnifiedSearchFilters
    @State private var showFilters = false
    init(query: String, initialScope: UnifiedSearchScope = .all) {
        self.query = query
        _filters = State(initialValue: .init(scope: initialScope))
    }
    private var identity: UnifiedSearchIdentity {
        .init(query: query, filters: filters, account: store.accountContext)
    }
    private var active: Bool { !query.isEmpty || filters.scope != .all || filters.hasFacets }
    private var current: Bool { model.filters == filters && model.loadedContext == store.accountContext }
    var body: some View {
        List {
            Section {
                scopePicker
                Button { showFilters.toggle() } label: {
                    Label(filters.hasFacets ? "Refine search (\(filters.count))" : "Refine search",
                          systemImage: "line.3.horizontal.decrease.circle")
                }.accessibilityIdentifier("searchRefinements")
                if showFilters { refinementControls }
                if filters.hasFacets {
                    HStack {
                        Text("Filtering your library").font(.caption).foregroundStyle(.secondary)
                        Spacer()
                        Button("Clear refinements") {
                            filters.studioID = nil; filters.tag = nil; filters.collectionID = nil
                        }
                    }
                }
            }
            if active {
                if !store.preview && query.count >= 2 && !filters.hasFacets {
                    if filters.scope == .all || filters.scope == .tvShows {
                        PublicTitleSearchSection(query: query, catalog: .television)
                    }
                    if filters.scope == .all || filters.scope == .movies {
                        PublicTitleSearchSection(query: query, catalog: .film, library: current ? model.items : [])
                    }
                }
                if !store.preview && !filters.hasFacets && filters.scope.includesArtists {
                    PublicMusicSearchSection(query: query, kind: "artist", library: current ? model.items : [])
                    PublicMusicSearchSection(query: query, kind: "releaseGroup", library: current ? model.items : [])
                    PublicMusicSearchSection(query: query, kind: "recording", library: current ? model.items : [])
                }
                if !query.isEmpty && !filters.hasFacets {
                    if filters.scope.includesCatalog { ServerDiscoverySection(query: query, scope: filters.scope) }
                    if filters.scope == .all || filters.scope == .music { ServerDiscoverySection(query: query, scope: .music) }
                }
                if current && !query.isEmpty {
                    LocalAssistanceSearchSection(query: query, candidates: model.items + model.artists,
                                                 loadedContext: model.loadedContext)
                        .id(identity)
                }
                if current {
                    ForEach(UnifiedSearchLane.allCases, id: \.self) { lane in
                        if let page = model.pages[lane], !page.items.isEmpty {
                            Section(lane.title) {
                                ForEach(displayed(page.items, lane: lane)) { item in result(item) }
                                if page.hasMore {
                                    Button("More \(lane.title.lowercased()) results") { model.loadMore(lane, store: store) }
                                        .disabled(model.loading)
                                }
                            }
                        }
                    }
                }
                if model.loading { ProgressView("Searching") }
                ForEach(model.failures, id: \.self) { Text($0).font(.callout).foregroundStyle(.secondary) }
                if !model.loading && current && model.isEmpty {
                    Text(filters.hasFacets ? "No titles match these refinements." : "No matching titles in your connected library or guide.")
                        .foregroundStyle(.secondary)
                }
            } else {
                Section {
                    Label("Find your next favorite", systemImage: "magnifyingglass").font(.headline)
                    Text("Search your connected media and public catalogs. Choose Library only to search your connected library.")
                        .foregroundStyle(.secondary)
                }
            }
        }
        .task(id: identity) { await model.load(query: query, store: store, filters: filters) }
        .task(id: showFilters ? store.accountContext : nil) {
            if showFilters { await model.loadFacets(store: store) }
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
            ForEach(UnifiedSearchScope.allCases) { scope in Text(scope.title).tag(scope) }
        }
    }
    private func selection(_ keyPath: WritableKeyPath<UnifiedSearchFilters, String?>) -> Binding<String> {
        Binding(get: { filters[keyPath: keyPath] ?? "" },
                set: { filters[keyPath: keyPath] = $0.isEmpty ? nil : $0 })
    }
    @ViewBuilder private var refinementControls: some View {
        if model.facetsLoading { ProgressView("Loading your server’s refinements") }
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
        Text("Studios, tags, and collections come from your server. Use its tags for services or custom groups, and its collections for grouped titles. Refinements search library metadata; connected catalogs and the live guide are searched without these refinements.")
            .font(.footnote).foregroundStyle(.secondary)
        if model.facets.truncated == true {
            Text("Your server has more refinements than can be shown here. Open Collections to browse all groups.")
                .font(.footnote).foregroundStyle(.secondary)
        }
        if let problem = model.facetsProblem {
            Text(problem).font(.footnote).foregroundStyle(.secondary)
            Button("Reload refinements") { Task { await model.loadFacets(store: store) } }
        }
    }
    private func displayed(_ items: [MediaItem], lane: UnifiedSearchLane) -> [MediaItem] {
        guard lane == .artists || lane == .programmes else { return items }
        let existing = Set(model.items.map(\.Id))
        return items.filter { !existing.contains($0.Id) }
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
        } else if ["TvChannel", "LiveTvChannel"].contains(item.Type ?? "") {
            resultLink(item) {
                VStack(alignment: .leading, spacing: 5) {
                    Text(item.title).font(.headline)
                    if let programme = item.CurrentProgram?.title { Text(programme).font(.subheadline).foregroundStyle(.secondary) }
                }
            }
        } else if ["Program", "LiveTvProgram"].contains(item.Type ?? "") {
            if item.ChannelId != nil {
                resultLink(item) { Label(item.title, systemImage: "calendar") }
            } else { Label(item.title, systemImage: "calendar") }
        } else {
            resultLink(item) { Label(item.title, systemImage: ["Episode", "Season", "Series"].contains(item.Type ?? "") ? "tv" : "film") }
        }
    }
    private func resultLink<LabelView: View>(_ item: MediaItem, @ViewBuilder label: @escaping () -> LabelView) -> some View {
        MediaNavigationLink(destination: .searchResult(item, query: query, accountContext: store.accountContext), label: label)
    }
}

struct PublicTitleSearchView: View {
    @State private var query = ""
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        BluefinNavigation {
            List {
                TextField("Movie, show, artist, album or song", text: $query)
                    .accessibilityIdentifier("publicCatalogQuery")
                PublicTitleSearchSection(query: query, catalog: .television)
                PublicTitleSearchSection(query: query, catalog: .film)
                PublicMusicSearchSection(query: query, kind: "artist")
                PublicMusicSearchSection(query: query, kind: "releaseGroup")
                PublicMusicSearchSection(query: query, kind: "recording")
            }
            .navigationTitle("Search media")
            .toolbar { Button("Done") { dismiss() } }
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
        let imdbId: String?
        let links: [PublicTitleProviderChoices.Destination]?
    }

    let query: String
    let catalog: PublicTitleCatalog
    var library: [MediaItem] = []
    @State private var page: Page?
    @State private var failed = false
    @State private var completedQuery = ""
    private var term: String { String(query.trimmingCharacters(in: .whitespacesAndNewlines).prefix(160)) }

    var body: some View {
        Group {
            if term.count >= 2 {
                Section(catalog.heading) {
                    if completedQuery != term {
                        ProgressView("Searching \(catalog.heading.lowercased())")
                    } else if failed {
                        Text("Could not load \(catalog.provider) results.").foregroundStyle(.secondary)
                    } else if let page, page.results.isEmpty {
                        Text("No matches from \(catalog.provider).").foregroundStyle(.secondary)
                    } else if let page {
                        ForEach(page.results) { item in
                            NavigationLink {
                                PublicTitleProviderChoices(
                                catalogID: item.sourceUrl.lastPathComponent,
                                kind: catalog == .film ? "movie" : "series",
                                imdbId: item.imdbId,
                                title: item.title,
                                subtitle: [item.description ?? item.year, catalog.provider].compactMap { $0 }.joined(separator: " · "),
                                artwork: item.artwork,
                                artworkCredit: item.artworkCredit,
                                overview: item.description,
                                initialLinks: item.links ?? [],
                                icon: catalog.icon,
                                library: library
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
            }
        }
        .task(id: term) {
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
        let imdbIds: [String]
        let description: String?
        let credits: [Credit]?
        let catalogIdentity: PublicCatalogIdentity?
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
    let imdbId: String?
    let title: String
    let subtitle: String
    let artwork: URL?
    let artworkCredit: ArtworkCredit?
    let overview: String?
    let initialLinks: [Destination]
    let icon: String
    let library: [MediaItem]
    @EnvironmentObject private var store: LibraryStore
    @State private var attempt = 1
    @State private var completed = 0
    @State private var result: Result?
    private var destinations: [Destination] {
        var seen = Set<URL>()
        return ((result?.links ?? []) + initialLinks).filter { seen.insert($0.url).inserted }
    }

    private var playableLibraryItems: [MediaItem] {
        guard kind == "movie" else { return [] }
        return library.filter { media in
            guard media.Type == "Movie", let id = media.ProviderIds?["Imdb"] ?? media.ProviderIds?["IMDb"] else {
                return false
            }
            return id == imdbId || result?.imdbIds.contains(id) == true
        }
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
            if !playableLibraryItems.isEmpty {
                Section {
                    ForEach(playableLibraryItems) { media in
                        Button(media.resumeTicks > 0 ? "Resume in Bluefin" : "Play in Bluefin") {
                            Task { await store.play(media) }
                        }
                    }
                }
            }
            if let identity = result?.catalogIdentity,
               let reference = CatalogOfferReference(identity: identity) {
                if store.session != nil && !store.preview {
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
                if attempt > completed { ProgressView("Looking up providers") }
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
        .task(id: attempt) {
            let request = attempt
            guard request > 0 else { return }
            var fields = ["id": catalogID, "kind": kind]
            fields["imdbId"] = imdbId
            do {
                let response: Result = try await RustBridge.call("publicTitleSources", fields: fields)
                try Task.checkCancellation()
                result = response
                completed = request
            } catch is CancellationError {} catch {
                guard !Task.isCancelled else { return }
                result = nil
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
    @State private var country = ""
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
        return PublicCatalogCountryScan.regions(activeRegistry.map(\.code) + markets + [country])
            .sorted { name($0) < name($1) }
    }

    var body: some View {
        Group {
            Picker("Country", selection: $country) {
                Text("All reported regions").tag("")
                ForEach(countries, id: \.self) { Text(name($0)).tag($0) }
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
                                        Link(offer.action(destination), destination: destination.url)
                                    } else { Text(offer.service.name) }
                                }
                                Text(offer.facts).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
            if responseFor == lookupRequest && !observations.isEmpty {
                DisclosureGroup("Sources and coverage") {
                    ForEach(observations) { observation in
                        if let country = observation.country { Text(name(country)).font(.caption.bold()) }
                        PublicCatalogCoverage(sources: [observation.value])
                    }
                }
            }
            if lookupContext.available && !loading {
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
        guard requested.context.available else { return }
        let transport = CatalogHostedTransport(store: store, context: requested.context)
        do {
            if registryFor != requested.registry || registry.isEmpty || requested.retry > 0 {
                do {
                    let result = try await transport.countries(requested.reference)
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
                } catch is CancellationError { throw CancellationError() }
                catch {
                    guard requestGate.allows(token, current: lookupRequest,
                                             cancelled: Task.isCancelled) else { throw CancellationError() }
                    registry = []; registrySources = []; registryFor = requested.registry
                    message = "The source country list is unavailable."
                }
            }
            guard requestGate.allows(token, current: lookupRequest,
                                     cancelled: Task.isCancelled) else { throw CancellationError() }
            observations = registrySources.map { Observation(country: nil, value: $0) }
            if !requested.country.isEmpty || requested.reference.music {
                let region = requested.country.isEmpty ? nil : requested.country
                let result = try await transport.offers(requested.reference, country: region)
                try merge(result, for: requested, country: region, token: token)
                if requested.reference.music && region == nil {
                    message = "MusicBrainz links do not include regional availability. Select a country to check exact store listings."
                }
                return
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
                Button(role: .destructive) { Task { await store.clearHomeSearchHistory() } } label: {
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
struct PublicCatalogService: Decodable, Sendable { let source: String; let id: String; let name: String }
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
    static var codes: [String] { Locale.isoRegionCodes.sorted { name($0).localizedCaseInsensitiveCompare(name($1)) == .orderedAscending } }
    // A device locale is not evidence of the viewer's requested market.
    static let initial = ""
    static func name(_ code: String) -> String { Locale.current.localizedString(forRegionCode: code) ?? code }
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

struct PublicCatalogCoverage: View {
    let sources: [PublicCatalogSource]
    var body: some View {
        ForEach(sources.indices, id: \.self) { index in
            let source = sources[index]
            VStack(alignment: .leading, spacing: 4) {
                Text(source.source + " · " + source.description).font(.caption)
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
            Picker("Region", selection: $country) {
                Text("All reported regions").tag("")
                ForEach(PublicCatalogRegion.codes, id: \.self) { code in Text(PublicCatalogRegion.name(code)).tag(code) }
            }
            if loading {
                if total > 0 { ProgressView("Checking regions \(completed) of \(total)", value: Double(completed), total: Double(total)) }
                else { ProgressView("Checking provider availability") }
            }
            if let message { Text(message).font(.caption).foregroundStyle(.secondary) }
            ForEach(offers) { offer in
                VStack(alignment: .leading, spacing: 5) {
                    Text(offer.service.name + (offer.addon.map { " · " + $0.name } ?? "")).font(.headline)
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
                                Button((destination.kind == "player" ? "Open player on " : "Open on ") + offer.service.name) {
                                    // Recheck at the click boundary even if the row's clock has not refreshed.
                                    guard offer.unavailableReason(at: .now) == nil else { return }
                                    openURL(destination.url)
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
            if !loading && offers.isEmpty {
                let known = PublicCatalogSource.confirmsNoOffers(in: offerSources)
                    && (total == 0 || completed == total)
                Text(known ? "No offers were reported for this selection."
                    : "Availability could not be confirmed for every source. Check coverage or retry.")
                    .foregroundStyle(.secondary)
            }
            if !loading { Button("Refresh availability") { attempt += 1 } }
            DisclosureGroup("Sources and coverage") {
                ForEach(observations) { observation in
                    if let code = observation.country { Text(PublicCatalogRegion.name(code)).font(.caption.bold()) }
                    PublicCatalogCoverage(sources: [observation.value])
                }
                Text("Provider links do not confirm your account's playback rights.").font(.caption).foregroundStyle(.secondary)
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
            if !selected.isEmpty || requestedIdentity.music {
                let region = selected.isEmpty ? nil : selected
                let result = try await PublicCatalogAPI.offers(requestedIdentity, country: region)
                try merge(result, identity: requestedIdentity, country: region, token: token)
                if requestedIdentity.music && selected.isEmpty {
                    message = "MusicBrainz links do not include regional availability. Select a country to check exact store listings."
                }
                return
            }
            let registry = try await PublicCatalogAPI.countries(requestedIdentity)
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
struct PublicMusicSearchSection: View {
    let query: String
    let kind: String
    var library: [MediaItem] = []
    @State private var items: [PublicMusicItem] = []
    @State private var total = 0
    @State private var offset = 0
    @State private var retry = 0
    @State private var failed = false
    @State private var loading = false
    @State private var completedQuery = ""
    private var term: String { String(query.trimmingCharacters(in: .whitespacesAndNewlines).prefix(160)) }
    private var heading: String { kind == "artist" ? "Artists" : kind == "releaseGroup" ? "Albums" : "Songs and recordings" }
    var body: some View {
        Group {
            if term.count >= 2 {
                Section(heading) {
                    if completedQuery != term || loading { ProgressView("Searching \(heading.lowercased())") }
                    if completedQuery == term {
                        ForEach(items) { item in
                            NavigationLink { PublicMusicDetailView(initial: item, library: library) } label: {
                                HStack(spacing: 12) {
                                    AsyncImage(url: item.artwork) { image in image.resizable().scaledToFill() }
                                        placeholder: { Image(systemName: kind == "artist" ? "person.crop.square" : "music.note") }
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
                let result: PublicMusicSearchPage = try await RustBridge.call("publicMusicSearch", fields: ["query": requested, "kind": kind, "offset": requestedOffset])
                try Task.checkCancellation()
                var seen = Set(items.map(\.id))
                items.append(contentsOf: result.results.filter { seen.insert($0.id).inserted })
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
    var library: [MediaItem] = []
    @EnvironmentObject private var store: LibraryStore
    @State private var detail: PublicMusicDetail?
    @State private var failed = false
    @State private var attempt = 0
    private var item: PublicMusicItem { detail?.item ?? initial }
    private var playable: [MediaItem] {
        guard item.identity.kind == "recording", let id = item.identity.ids.first(where: { $0.source == "musicbrainz" })?.id else { return [] }
        return library.filter { $0.Type == "Audio" && ($0.ProviderIds?["MusicBrainzTrack"] == id || $0.ProviderIds?["MusicBrainzRecording"] == id) }
    }
    var body: some View {
        List {
            Section {
                HStack(alignment: .top, spacing: 16) {
                    AsyncImage(url: item.artwork) { image in image.resizable().scaledToFit() }
                        placeholder: { Image(systemName: item.identity.kind == "artist" ? "person.crop.square" : "music.note") }
                        .frame(width: 120, height: 120).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 6) { Text(item.title).font(.title2); Text(item.subtitle).foregroundStyle(.secondary) }
                }
                if let credit = item.artworkCredit {
                    Link(credit.author, destination: credit.url)
                    if let license = credit.licenseUrl { Link(credit.license, destination: license) }
                } else if item.artwork != nil {
                    Link("Cover Art Archive", destination: URL(string: "https://coverartarchive.org/")!)
                }
                if let description = detail?.description, !description.isEmpty { Text(description) }
                ForEach(detail?.facts ?? []) { fact in LabeledContent(fact.label, value: fact.value) }
                if detail == nil && !failed { ProgressView("Loading music details") }
                if failed { Button("Retry music details") { attempt += 1 } }
            }
            if !playable.isEmpty {
                Section {
                    ForEach(playable) { media in Button(media.resumeTicks > 0 ? "Resume in Bluefin" : "Play in Bluefin") { Task { await store.play(media) } } }
                }
            }
            PublicCatalogAccessSection(identity: item.identity)
            if let tracks = detail?.tracks, !tracks.isEmpty {
                Section("Tracks") {
                    if let edition = detail?.trackEdition { Text("Edition: " + edition.title + " · " + edition.subtitle).font(.caption).foregroundStyle(.secondary) }
                    ForEach(tracks.indices, id: \.self) { index in
                        let track = tracks[index]
                        NavigationLink { PublicMusicDetailView(initial: track, library: library) } label: {
                            Text([track.number, track.title].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · "))
                        }
                    }
                }
            }
            if let related = detail?.related, !related.isEmpty {
                Section("Related music") {
                    ForEach(related) { relatedItem in
                        NavigationLink { PublicMusicDetailView(initial: relatedItem, library: library) } label: {
                            VStack(alignment: .leading) { Text(relatedItem.title); Text(relatedItem.subtitle).font(.caption).foregroundStyle(.secondary) }
                        }
                    }
                }
            }
            Section("Catalog source") {
                Link("View on MusicBrainz", destination: item.sourceUrl)
                if let detail { PublicCatalogCoverage(sources: detail.sources) }
            }
        }
        .navigationTitle(item.title)
        .task(id: initial.id + ":" + String(attempt)) {
            do {
                let result: PublicMusicDetail = try await RustBridge.call("publicMusicDetail", fields: ["identity": initial.identity.fields])
                try Task.checkCancellation()
                detail = result
                failed = result.item == nil
            } catch is CancellationError {} catch {
                guard !Task.isCancelled else { return }
                failed = true
            }
        }
    }
}
