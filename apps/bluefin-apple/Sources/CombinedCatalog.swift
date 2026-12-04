import SwiftUI

struct CatalogSearchTerm {
    let input: String
    let title: String
    let year: Int?
    init(_ input: String, currentYear: Int = Calendar.current.component(.year, from: Date())) {
        self.input = input.trimmingCharacters(in: .whitespacesAndNewlines)
        let range = self.input.range(of: #"\s+(?:\([0-9]{4}\)|[0-9]{4})$"#, options: .regularExpression)
        if let range, let value = Int(self.input[range].filter(\.isNumber)),
           (1870...(currentYear + 1)).contains(value) {
            title = String(self.input[..<range.lowerBound]); year = value
        } else { title = self.input; year = nil }
    }
    func includes(_ work: CatalogWork) -> Bool {
        guard let year else { return true }
        return work.hits.contains { $0.year == year || CatalogHit.normalize($0.title) == CatalogHit.normalize(input) }
    }
}

struct HostedCatalogPage: Decodable, Sendable {
    struct Title: Decodable, Sendable {
        struct Identifier: Decodable, Sendable { let kind: String; let value: Int }
        struct ImageCredit: Decodable, Sendable { let url: URL; let credit: String; let sourceUrl: URL }
        let id: Identifier
        let title: String
        let year: Int?
        let summary: String?
        let artwork: ImageCredit?
        let imdbId: String?
        var kind: String { id.kind == "tmdbSeries" ? "series" : "movie" }
        var identity: PublicCatalogIdentity {
            var ids = [PublicCatalogIdentity.Entry(source: "tmdb", id: String(id.value))]
            if let imdbId { ids.append(.init(source: "imdb", id: imdbId)) }
            return .init(kind: kind, ids: ids)
        }
    }
    let results: [Title]
    let nextPage: Int?
}

/// Each hit keeps the original destination, even when another source supplies the card.
enum CatalogHit: Identifiable {
    case library(MediaItem)
    case publicTitle(PublicTitleCatalog, PublicTitleSearch.Title)
    case discovery(ServerDiscoveryItem)
    case free(FreeLibrarySource, FreeLibraryItem)
    case hosted(HostedCatalogPage.Title)
    case music(PublicMusicItem)

    var id: String {
        switch self {
        case .hosted(let item): return "hosted:" + item.identity.key
        case .library(let item): return "library:" + MediaItem.identityKey(item.Id)
        case .publicTitle(_, let item): return "catalog:" + item.sourceUrl.absoluteString
        case .discovery(let item): return "discovery:" + item.id
        case .free(_, let item): return "free:" + item.key
        case .music(let item): return "music:" + item.id
        }
    }
    var title: String {
        switch self {
        case .hosted(let item): return item.title
        case .library(let item): return item.title
        case .publicTitle(_, let item): return item.title
        case .discovery(let item): return item.title
        case .free(_, let item): return item.title
        case .music(let item): return item.title
        }
    }
    var kind: String {
        switch self {
        case .hosted(let item): return item.kind
        case .library(let item):
            switch item.Type {
            case "MusicArtist": return "artist"
            case "MusicAlbum": return "release"
            case "Audio": return "recording"
            default: return item.Type?.lowercased() ?? "media"
            }
        case .publicTitle(let catalog, _): return catalog == .film ? "movie" : "series"
        case .discovery(let item): return item.kind
        case .free(_, let item): return item.kind
        case .music(let item): return item.identity.kind
        }
    }
    var year: Int? {
        switch self {
        case .hosted(let item): return item.year
        case .library(let item): return item.ProductionYear
        case .publicTitle(_, let item): return item.year.flatMap(Int.init)
        case .discovery(let item): return item.year.flatMap(Int.init)
        default: return nil
        }
    }
    var source: String {
        switch self {
        case .hosted: return "TMDB"
        case .library: return "Your library"
        case .publicTitle(let catalog, _): return catalog.provider
        case .discovery: return "Connected catalog"
        case .free(let source, _): return source.title
        case .music: return "MusicBrainz"
        }
    }
    var priority: Int {
        switch self {
        case .library: return 0
        case .free: return 1
        case .discovery: return 2
        case .hosted: return 3
        case .publicTitle, .music: return 3
        }
    }
    var subtitle: String {
        switch self {
        case .library(let item) where item.Type == "Episode": return [item.SeriesName, item.displaySubtitle].compactMap { $0 }.joined(separator: " · ")
        case .music(let item): return item.subtitle
        case .free(_, let item) where !item.creator.isEmpty: return item.creator
        default: return [kind == "series" ? "TV show" : kind.capitalized, year.map(String.init)].compactMap { $0 }.joined(separator: " · ")
        }
    }
    var artwork: URL? {
        switch self {
        case .hosted(let item): return item.artwork?.url
        case .free(_, let item): return item.artworkURL
        case .publicTitle(_, let item): return item.artwork
        case .music(let item): return item.artwork
        default: return nil
        }
    }

    var identifiers: [String: String] {
        switch self {
        case .library(let item):
            let video = kind == "movie" || kind == "series"
            let entries = (item.ProviderIds ?? [:]).compactMap { provider, id -> PublicCatalogIdentity.Entry? in
                switch provider.lowercased() {
                case "tmdb" where video, "imdb" where video: return .init(source: provider.lowercased(), id: id)
                case "musicbrainzrecording" where kind == "recording",
                     "musicbrainzalbum" where kind == "release",
                     "musicbrainzartist" where kind == "artist": return .init(source: "musicbrainz", id: id)
                default: return nil
                }
            }
            return Self.ids(.init(kind: kind, ids: entries))
        case .hosted(let item): return Self.ids(item.identity)
        case .publicTitle(_, let item): return Self.ids(item.libraryEvidence.libraryIdentity(kind: kind))
        case .discovery(let item):
            return Self.ids(.init(kind: kind, ids: item.tmdbId.map { [.init(source: "tmdb", id: String($0))] } ?? []))
        case .music(let item): return Self.ids(item.identity)
        case .free(_, let item):
            guard let url = FreeLibraryItem.webURL(item.sourceUrl), !url.path.isEmpty,
                  url.path != "/", item.sourceUrl != item.license.url else { return [:] }
            // Feeds may use their home page for multiple entries. The title is part of this key.
            return ["url": url.absoluteString + "|" + Self.normalize(item.title)]
        }
    }
    private static func ids(_ identity: PublicCatalogIdentity?) -> [String: String] {
        guard let identity else { return [:] }
        var result: [String: String] = [:]
        for source in ["imdb", "tmdb", "musicbrainz"] { result[source] = identity.uniqueID(source: source) }
        return result
    }
    static func normalize(_ s: String) -> String {
        s.folding(options: [.caseInsensitive, .widthInsensitive, .diacriticInsensitive], locale: Locale(identifier: "en_US_POSIX"))
            .split(whereSeparator: { !$0.isNumber && !$0.isLetter }).joined(separator: " ")
    }
}

struct CatalogWork: Identifiable {
    var hits: [CatalogHit]
    var ids: [String: String]
    var id: String { hits[0].id }
    var first: CatalogHit { hits[0] }
    var sources: String { Array(Set(hits.map(\.source))).sorted().joined(separator: " · ") }
    var year: Int? { first.year ?? hits.lazy.compactMap(\.year).first }
    var subtitle: String {
        if first.year == nil, let year { return first.subtitle + " · " + String(year) }
        return first.subtitle
    }
    var independentSources: Int { Set(hits.map(\.source)).count }
    var requested: Bool { hits.contains {
        if case .discovery(let item) = $0 { return ["requested", "partiallyAvailable"].contains(item.availability) }
        return false
    } }

    /// Match typed IDs first, then unambiguous movie/show title + year. Never join conflicting IDs.
    static func grouped(_ values: [CatalogHit], query: String, sort: LibrarySearchSort,
                        sourceRanks: [String: Int] = [:]) -> [Self] {
        struct Entry {
            let hit: CatalogHit
            let ids: [String: String]
            let titleKey: String?
        }
        var seen = Set<String>()
        let ordered = values.sorted { ($0.priority, $0.id) < ($1.priority, $1.id) }
        let entries = ordered.filter { seen.insert($0.id).inserted }.map { hit -> Entry in
            let title = CatalogHit.normalize(hit.title)
            let key = ["movie", "series"].contains(hit.kind) && !title.isEmpty
                ? hit.year.map { hit.kind + "|" + title + "|" + String($0) } : nil
            return Entry(hit: hit, ids: hit.identifiers, titleKey: key)
        }
        // A same-name remake or two conflicting provider IDs make the weak title key ambiguous.
        var claims: [String: [String: String]] = [:]
        var ambiguous = Set<String>()
        for entry in entries {
            guard let key = entry.titleKey, !ambiguous.contains(key) else { continue }
            for (provider, id) in entry.ids {
                if let prior = claims[key]?[provider], prior != id { ambiguous.insert(key); break }
                claims[key, default: [:]][provider] = id
            }
        }
        var parents = Array(entries.indices)
        var known = entries.map(\.ids)
        func root(_ index: Int) -> Int {
            var id = index
            while parents[id] != id { id = parents[id] }
            return id
        }
        func join(_ left: Int, _ right: Int) {
            let a = root(left), b = root(right)
            guard a != b, known[a].allSatisfy({ known[b][$0.key] == nil || known[b][$0.key] == $0.value }) else { return }
            let keep = min(a, b), drop = max(a, b)
            parents[drop] = keep
            known[keep].merge(known[drop]) { first, _ in first }
        }
        var aliases: [String: Int] = [:]
        for (index, entry) in entries.enumerated() {
            for (provider, id) in entry.ids.sorted(by: { $0.key < $1.key }) {
                let key = entry.hit.kind + "|" + provider + "|" + id
                if let previous = aliases[key] { join(index, previous) } else { aliases[key] = index }
            }
        }
        var names: [String: Int] = [:]
        for (index, entry) in entries.enumerated() {
            guard let key = entry.titleKey, !ambiguous.contains(key) else { continue }
            if let previous = names[key] { join(index, previous) } else { names[key] = index }
        }
        var groups: [Int: [CatalogHit]] = [:]
        for (index, entry) in entries.enumerated() { groups[root(index), default: []].append(entry.hit) }
        let rows = groups.keys.sorted().map { Self(hits: groups[$0] ?? [], ids: known[$0]) }
        let relevance = MusicSearchRelevance(query)
        let scores = rows.map { work in work.hits.map { relevance.score($0.title) }.max() ?? 0 }
        let corroboration = rows.map(\.independentSources)
        let ranks = rows.map { $0.hits.compactMap { sourceRanks[$0.id] }.min() ?? Int.max }
        return rows.indices.sorted { lhs, rhs in
            let left = rows[lhs].first, right = rows[rhs].first
            switch sort {
            case .relevance:
                if scores[lhs] != scores[rhs] { return scores[lhs] > scores[rhs] }
                let lv = ["series", "movie"].contains(left.kind), rv = ["series", "movie"].contains(right.kind)
                if lv != rv { return lv }
                let ownedL = left.priority == 0, ownedR = right.priority == 0
                if ownedL != ownedR { return ownedL }
                if rows[lhs].requested != rows[rhs].requested { return rows[lhs].requested }
                if corroboration[lhs] != corroboration[rhs] { return corroboration[lhs] > corroboration[rhs] }
                if ranks[lhs] != ranks[rhs] { return ranks[lhs] < ranks[rhs] }
                if left.priority != right.priority { return left.priority < right.priority }
            case .newestReleased, .oldestReleased:
                let unknown = sort == .oldestReleased ? Int.max : Int.min
                let ly = rows[lhs].year ?? unknown, ry = rows[rhs].year ?? unknown
                if ly != ry { return sort == .oldestReleased ? ly < ry : ly > ry }
            case .recentlyAdded:
                if ranks[lhs] != ranks[rhs] { return ranks[lhs] < ranks[rhs] }
            default: break
            }
            let order = left.title.localizedStandardCompare(right.title)
            if order != .orderedSame { return sort == .titleDescending ? order == .orderedDescending : order == .orderedAscending }
            return left.id < right.id
        }.map { rows[$0] }
    }
}

private enum CombinedCatalogSource {
    case library(UnifiedSearchLane)
    case hosted(String)
    case publicTitle(PublicTitleCatalog)
    case discovery(UnifiedSearchScope)
    case music(PublicMusicSearchKind)
    case free(FreeLibrarySource)

    var key: String {
        switch self {
        case .hosted(let kind): return "tmdb-" + kind
        case .library(let lane): return "library-" + lane.rawValue
        case .publicTitle(let catalog): return catalog.operation
        case .discovery(let scope): return "discovery-" + scope.rawValue
        case .music(let kind): return "music-" + kind.rawValue
        case .free(let source): return source.id
        }
    }
    var name: String {
        switch self {
        case .hosted: return "TMDB"
        case .library(let lane): return lane.title
        case .publicTitle(let catalog): return catalog.provider
        case .discovery: return "Connected catalog"
        case .music: return "MusicBrainz"
        case .free(let source): return source.title
        }
    }
}

@MainActor private final class CombinedCatalogModel: ObservableObject {
    private struct Feed {
        var source: CombinedCatalogSource
        var cursor: String? = nil
        var hits: [CatalogHit] = []
        var finished = false
        var error = false
        var visited = Set<String>()
    }
    @Published private var feeds: [String: Feed] = [:]
    @Published private(set) var busy = false
    @Published private(set) var registryFailed = false
    private var generation = UUID()
    var hits: [CatalogHit] { feeds.values.flatMap(\.hits) }
    var sourceRanks: [String: Int] {
        var ranks: [String: Int] = [:]
        for feed in feeds.values {
            for (rank, hit) in feed.hits.enumerated() { ranks[hit.id] = min(rank, ranks[hit.id] ?? rank) }
        }
        return ranks
    }
    var failed: [String] { Array(Set(feeds.values.filter(\.error).map { $0.source.name })).sorted() }
    var more: Bool { feeds.values.contains { !$0.finished && !$0.error } }

    func start(_ request: UnifiedSearchRequest, store: LibraryStore, configuration: FreeLibraryConfiguration) async {
        let token = UUID()
        generation = token
        feeds = [:]; registryFailed = false; busy = true
        let context = store.accountContext
        var sources: [CombinedCatalogSource] = []
        let term = request.query, scope = request.filters.scope
        if store.canBrowseLibrary || store.preview {
            sources += (term.isEmpty ? [.library] : request.lanes).map { .library($0) }
        }
        if !request.filters.libraryOnly && !store.preview && term.count >= 2 {
            if scope == .all || scope == .tvShows { sources.append(.publicTitle(.television)) }
            if scope == .all || scope == .movies { sources.append(.publicTitle(.film)) }
            if CatalogHostedContext(store: store).available {
                if scope == .all || scope == .movies { sources.append(.hosted("movie")) }
                if scope == .all || scope == .tvShows { sources.append(.hosted("series")) }
            }
            if scope.includesArtists { sources += PublicMusicSearchKind.allCases.map { .music($0) } }
            if store.session != nil {
                if scope.includesCatalog { sources.append(.discovery(scope)) }
                if scope == .all || scope == .music { sources.append(.discovery(.music)) }
            }
        }
        if store.session != nil && request.filters.libraryOnly && request.filters.sort != .relevance {
            await store.loadSearchCapabilities()
        }
        guard !Task.isCancelled, generation == token, store.accountContext == context else { return }
        for source in sources { feeds[source.key] = .init(source: source) }
        await withTaskGroup(of: Void.self) { group in
            group.addTask { await self.read(sources, request, store, configuration, context, token) }
            if !request.filters.libraryOnly && !store.preview && configuration.enabled {
                group.addTask { await self.loadFree(request, store, configuration, context, token) }
            }
        }
        if generation == token { busy = false }
    }

    private func loadFree(_ request: UnifiedSearchRequest, _ store: LibraryStore, _ configuration: FreeLibraryConfiguration,
                          _ context: UUID, _ token: UUID) async {
        do {
            let registry = try await FreeLibraryAPI.sources(country: configuration.country)
            guard !Task.isCancelled, generation == token, store.accountContext == context else { return }
            let sources: [CombinedCatalogSource] = registry.filter { source in
                configuration.enabled(source) && source.eligibility.eligible &&
                    source.mediaTypes.contains { FreeLibraryPresentation.matches($0, scope: request.filters.scope) }
            }.map { .free($0) }
            for source in sources { feeds[source.key] = .init(source: source) }
            await read(sources, request, store, configuration, context, token)
        } catch {
            if !Task.isCancelled && generation == token && store.accountContext == context { registryFailed = true }
        }
    }

    func advance(_ request: UnifiedSearchRequest, store: LibraryStore, configuration: FreeLibraryConfiguration, retry: Bool) async {
        guard !busy else { return }
        let token = generation, context = store.accountContext
        busy = true
        defer { if generation == token { busy = false } }
        let sources = feeds.values.filter { !$0.finished && $0.error == retry }.map(\.source)
        await read(sources, request, store, configuration, context, token)
        if retry && registryFailed {
            registryFailed = false
            await loadFree(request, store, configuration, context, token)
        }
    }

    private func read(_ sources: [CombinedCatalogSource], _ request: UnifiedSearchRequest, _ store: LibraryStore,
                      _ configuration: FreeLibraryConfiguration, _ context: UUID, _ token: UUID) async {
        // Limit simultaneous requests without making fast sources wait for the slowest source.
        await withTaskGroup(of: Void.self) { group in
            for (index, source) in sources.enumerated() {
                if index >= 4 { await group.next() }
                guard !Task.isCancelled, generation == token else { break }
                group.addTask { await self.readPage(source, request, store, configuration, context, token) }
            }
        }
    }

    private func readPage(_ source: CombinedCatalogSource, _ request: UnifiedSearchRequest, _ store: LibraryStore,
                          _ configuration: FreeLibraryConfiguration, _ context: UUID, _ token: UUID) async {
        guard var feed = feeds[source.key], generation == token, store.accountContext == context else { return }
        do {
            var next: String?
            var hits: [CatalogHit] = []
            let offset = feed.cursor.flatMap(Int.init) ?? 0, query = String(request.query.prefix(160))
            switch source {
            case .library(let lane):
                let page: ItemPage
                if query.isEmpty && (request.filters.scope == .tvShows || request.filters.scope == .movies) {
                    page = try await store.items(start: offset, includeItemTypes: request.filters.scope == .movies ? "Movie" : "Series",
                                                 filters: .init(sort: request.filters.sort), includeProviderIDs: true)
                } else {
                    page = try await UnifiedSearchModel.fetch(request, lane: lane, start: offset,
                        limit: MediaPageWindow.pageSize, store: store, context: context)
                }
                hits = page.Items.map(CatalogHit.library)
                let end = offset + hits.count
                if !hits.isEmpty && end < (page.TotalRecordCount ?? end) { next = String(end) }
            case .hosted(let kind):
                let transport = CatalogHostedTransport(store: store, context: CatalogHostedContext(store: store))
                let page = try await transport.search(kind: kind, query: query, page: max(1, offset))
                let tag = kind == "series" ? "tmdbSeries" : "tmdbMovie"
                hits = page.results.filter { $0.id.kind == tag && $0.id.value > 0 }.map(CatalogHit.hosted)
                next = page.nextPage.map(String.init)
            case .publicTitle(let catalog):
                let page: PublicTitleSearch.Page = try await RustBridge.call(catalog.operation, fields: [
                    "query": query, "language": Locale.current.identifier.lowercased().replacingOccurrences(of: "_", with: "-")])
                hits = page.results.map { .publicTitle(catalog, $0) }
            case .discovery(let scope):
                guard let session = store.session else { return }
                if feed.cursor == nil {
                    let capability: BluefinCapabilities = try await RustBridge.call("bluefinCapabilities", session: session)
                    guard generation == token, store.accountContext == context, !Task.isCancelled else { return }
                    if capability.protocolVersion != 1 || capability.discovery?.search != true {
                        feed.finished = true; feeds[source.key] = feed; return
                    }
                }
                let page: ServerDiscoveryPage = try await RustBridge.call("serverDiscoverySearch", session: session,
                    fields: ["query": query, "scope": scope.rawValue, "page": max(1, offset)])
                hits = page.results.map(CatalogHit.discovery)
                if page.page < page.totalPages { next = String(page.page + 1) }
            case .music(let kind):
                let page: PublicMusicSearchPage = try await RustBridge.call("publicMusicSearch", fields: [
                    "query": query, "kind": kind.rawValue, "offset": offset])
                if page.results.isEmpty && page.sources.contains(where: \.interrupted) {
                    throw BluefinError.message("Music catalog unavailable.")
                }
                hits = page.results.map(CatalogHit.music)
                if !hits.isEmpty && offset + hits.count < page.total { next = String(offset + hits.count) }
            case .free(let source):
                let page = try await FreeLibraryAPI.page(source: source, configuration: configuration,
                                                          cursor: feed.cursor, query: source.supportsSearch ? query : "")
                let term = CatalogHit.normalize(query)
                hits = page.items.filter { configuration.visible($0) && configuration.eligible($0) &&
                    FreeLibraryPresentation.matches($0.kind, scope: request.filters.scope) &&
                    (term.isEmpty || source.supportsSearch || CatalogHit.normalize($0.title + " " + $0.creator).contains(term))
                }.map { .free(source, $0) }
                next = page.nextCursor
            }
            guard !Task.isCancelled, generation == token, store.accountContext == context else { return }
            if let next, !feed.visited.insert(next).inserted { throw BluefinError.message("Source repeated a page.") }
            var seen = Set(feed.hits.map(\.id))
            feed.hits += hits.filter { seen.insert($0.id).inserted }
            feed.cursor = next
            feed.finished = next == nil
            feed.error = false
        } catch {
            guard !Task.isCancelled, generation == token, store.accountContext == context else { return }
            feed.error = true
        }
        feeds[source.key] = feed
    }
}

struct CombinedLibraryView: View {
    let title: String
    let scope: UnifiedSearchScope
    @State private var sort = LibrarySearchSort.titleAscending
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                Picker("Sort", selection: $sort) {
                    ForEach(LibrarySearchSort.allCases.filter { $0 != .relevance && $0 != .recentlyAdded }) {
                        Text($0.title).tag($0)
                    }
                }.accessibilityIdentifier("librarySort")
                CombinedCatalogResults(query: "", scope: scope, sort: sort, grid: true)
            }.padding()
        }.navigationTitle(title).background(BluefinBackground())
    }
}

struct CombinedCatalogResults: View {
    let query: String
    let scope: UnifiedSearchScope
    let sort: LibrarySearchSort
    var grid = false
    var shelf = false
    var filters: UnifiedSearchFilters? = nil
    @EnvironmentObject private var store: LibraryStore
    private var settings = FreeLibrarySettings()
    var body: some View {
        let configuration = settings.configuration
        let sourceFilters = filters ?? UnifiedSearchFilters(scope: scope, sort: query.isEmpty ? sort : .relevance)
        CombinedCatalogPage(query: query, scope: scope, sort: sort, grid: grid, shelf: shelf,
                            configuration: configuration, filters: sourceFilters)
            .id(UnifiedSearchIdentity(query: query + "|" + configuration.taskKey,
                filters: sourceFilters, account: store.accountContext))
    }
}

private struct CombinedCatalogPage: View {
    let query: String
    let scope: UnifiedSearchScope
    let sort: LibrarySearchSort
    let grid: Bool
    let shelf: Bool
    let configuration: FreeLibraryConfiguration
    let filters: UnifiedSearchFilters
    @StateObject private var model = CombinedCatalogModel()
    @EnvironmentObject private var store: LibraryStore
    @State private var command = 0
    @State private var retry = false
    @State private var loaded = false
    @State private var yearFilter: Int?

    private var term: CatalogSearchTerm { .init(query) }
    private var request: UnifiedSearchRequest { .init(query: term.title, filters: filters) }
    private var cardWidth: CGFloat {
        #if os(tvOS)
        250
        #else
        138
        #endif
    }
    var body: some View {
        let parsed = term
        let all = CatalogWork.grouped(model.hits, query: parsed.title, sort: sort, sourceRanks: model.sourceRanks)
            .filter(parsed.includes)
        let years = Set(all.flatMap { $0.hits.compactMap(\.year) }).sorted(by: >)
        let works = all.filter { work in yearFilter == nil || work.hits.contains { $0.year == yearFilter } }
        Group {
            if let year = parsed.year {
                Text("Release year " + String(year)).font(.caption).foregroundStyle(.secondary)
            } else if !shelf && !filters.libraryOnly && scope.includesCatalog && years.count > 1 {
                Picker("Release year", selection: $yearFilter) {
                    Text("All years").tag(Int?.none)
                    ForEach(years, id: \.self) { year in Text(String(year)).tag(Optional(year)) }
                }.accessibilityIdentifier("combinedCatalogYear")
            }
            if shelf {
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: 18) {
                        ForEach(works.prefix(16)) { work in
                            card(work).frame(width: cardWidth)
                        }
                    }
                }
            } else if grid {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: cardWidth), spacing: 20)], alignment: .leading, spacing: 24) {
                    ForEach(works) { work in card(work) }
                }
            } else {
                ForEach(works) { work in card(work) }
            }
            if !loaded || model.busy { ProgressView(query.isEmpty ? "Loading library" : "Searching") }
            if loaded && !model.busy && works.isEmpty {
                Text(query.isEmpty ? "No titles available." : "No matching titles.").foregroundStyle(.secondary)
            }
            if !shelf && model.more && !model.busy {
                Button("Load more results") { retry = false; command += 1 }
            }
            if !model.failed.isEmpty || model.registryFailed {
                let failed = model.failed + (model.registryFailed ? ["Library sources"] : [])
                Text("Unavailable: " + failed.joined(separator: ", ")).font(.footnote).foregroundStyle(.secondary)
                Button("Retry unavailable sources") { retry = true; command += 1 }.disabled(model.busy)
            }
            if !grid && !shelf && !query.isEmpty {
                let local = works.compactMap { work -> MediaItem? in
                    if case .library(let item) = work.first { return item }; return nil
                }
                if !local.isEmpty {
                    LocalAssistanceSearchSection(query: query, candidates: Array(local.prefix(12)), loadedContext: store.accountContext)
                }
            }
        }
        .task(id: command) {
            if !loaded {
                await model.start(request, store: store, configuration: configuration)
                if !Task.isCancelled { loaded = true }
            } else {
                await model.advance(request, store: store, configuration: configuration, retry: retry)
            }
        }
    }

    @ViewBuilder private func card(_ work: CatalogWork) -> some View {
        if work.hits.count == 1 {
            CatalogHitLink(hit: work.first, query: query) { label(work) }
        } else {
            NavigationLink {
                List {
                    ForEach(work.hits) { hit in
                        CatalogHitLink(hit: hit, query: query) {
                            VStack(alignment: .leading) {
                                Text(hit.source).font(.headline)
                                Text(hit.subtitle).foregroundStyle(.secondary)
                            }
                        }
                    }
                }.navigationTitle(work.first.title)
            } label: { label(work) }
        }
    }
    @ViewBuilder private func label(_ work: CatalogWork) -> some View {
        if grid || shelf {
            VStack(alignment: .leading, spacing: 6) {
                picture(work.first).aspectRatio(2 / 3, contentMode: .fit).clipShape(RoundedRectangle(cornerRadius: 10))
                Text(work.first.title).font(.headline).lineLimit(2)
                Text(work.subtitle).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
        } else {
            HStack(spacing: 14) {
                picture(work.first).frame(width: 46, height: 64).clipped()
                VStack(alignment: .leading, spacing: 4) {
                    Text(work.first.title).font(.headline)
                    Text(work.subtitle).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
                    Text(work.sources + (work.requested ? " · Requested" : "")).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
            }
        }
    }
    @ViewBuilder private func picture(_ hit: CatalogHit) -> some View {
        if case .library(let item) = hit {
            Artwork(item: item, thumbnailWidth: grid ? 320 : 128)
        } else if case .free(_, let item) = hit {
            FreeLibraryArtwork(item: item)
        } else {
            AsyncImage(url: hit.artwork) { image in image.resizable().scaledToFit() } placeholder: {
                ZStack {
                    BluefinStyle.secondaryBackground
                    Image(systemName: hit.kind == "series" ? "tv" : (hit.kind == "movie" ? "film" : "rectangle.stack"))
                        .foregroundStyle(.secondary)
                }
            }.accessibilityHidden(true)
        }
    }
}

private struct CatalogHitLink<Content: View>: View {
    let hit: CatalogHit
    let query: String
    @ViewBuilder let label: () -> Content
    @EnvironmentObject private var store: LibraryStore
    @ViewBuilder var body: some View {
        switch hit {
        case .library(let item):
            if item.Type == "Audio" {
                Button {
                    Task {
                        if !query.isEmpty { await store.recordHomeSearch(query: query, selectedItem: item) }
                        await store.playMusic([item])
                    }
                } label: { label() }
            } else {
                MediaNavigationLink(destination: query.isEmpty ? .detail(item) :
                        .searchResult(item, query: query, accountContext: store.accountContext), label: label)
            }
        case .free(let source, let item):
            NavigationLink(destination: FreeLibraryItemDetail(item: item, source: source), label: label)
        case .hosted(let item):
            NavigationLink(destination: HostedCatalogDetail(item: item), label: label)
        case .music(let item):
            NavigationLink(destination: PublicMusicDetailView(initial: item), label: label)
        case .discovery(let item):
            NavigationLink(destination: ServerDiscoveryDetail(item: item), label: label)
        case .publicTitle(let catalog, let item):
            NavigationLink {
                PublicTitleProviderChoices(catalogID: item.sourceUrl.lastPathComponent,
                    kind: catalog == .film ? "movie" : "series", initialEvidence: item.libraryEvidence,
                    title: item.title, subtitle: [item.year, catalog.provider].compactMap { $0 }.joined(separator: " · "),
                    artwork: item.artwork, artworkCredit: item.artworkCredit, overview: item.description,
                    initialLinks: item.links ?? [], icon: catalog.icon)
            } label: { label() }
        }
    }
}

private struct HostedCatalogDetail: View {
    let item: HostedCatalogPage.Title
    @StateObject private var matches = CatalogLibraryModel()
    var body: some View {
        List {
            Section {
                if let year = item.year { Text(String(year)) }
                if let summary = item.summary, !summary.isEmpty { Text(summary) }
                if let credit = item.artwork { Link(credit.credit, destination: credit.sourceUrl) }
            }
            CatalogLibrarySection(identity: item.identity, model: matches)
            if let reference = CatalogOfferReference(identity: item.identity) {
                Section("Availability") { CatalogOfferPanel(reference: reference) }
            }
        }.navigationTitle(item.title)
    }
}
