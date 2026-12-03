import SwiftUI

struct YouTubePublicCatalogPage: Decodable, Sendable {
    struct Item: Decodable, Sendable {
        let title: String
        let selection: YouTubePublicSelection
        let eligibility: YouTubePublicEligibility
    }
    let availability: String
    let items: [Item]
    let nextCursor: String?
}

/// Keep row positions and exact opaque cursors after the four resident pages are
/// evicted. A playlist can contain the same video more than once; row positions,
/// rather than video IDs, identify those separate provider occurrences.
struct YouTubeCatalogWindow {
    struct Page {
        let start: Int
        let count: Int
        let cursor: String?
        var items: [YouTubePublicCatalogPage.Item]?
        var range: Range<Int> { start..<(start + count) }
    }
    static let cacheLimit = 4
    static let markerLimit = 512
    private(set) var pages: [Page] = []
    private(set) var end = 0
    private(set) var nextCursor: String?
    private(set) var started = false
    var start: Int { pages.first?.start ?? 0 }
    var rows: Range<Int> { start..<end }
    var cachedCount: Int { pages.reduce(0) { $0 + ($1.items?.count ?? 0) } }
    var hasMore: Bool { !started || nextCursor != nil }

    func pageIndex(containing index: Int) -> Int? {
        var low = 0, high = pages.count
        while low < high {
            let middle = (low + high) / 2
            if pages[middle].start <= index { low = middle + 1 } else { high = middle }
        }
        guard low > 0, pages[low - 1].range.contains(index) else { return nil }
        return low - 1
    }
    func item(at index: Int) -> YouTubePublicCatalogPage.Item? {
        guard let position = pageIndex(containing: index), let items = pages[position].items else { return nil }
        let offset = index - pages[position].start
        return items.indices.contains(offset) ? items[offset] : nil
    }
    func cursor(at start: Int) -> String? {
        if let page = pages.first(where: { $0.start == start }) { return page.cursor }
        return nextCursor
    }
    func knows(_ cursor: String) -> Bool { pages.contains { $0.cursor == cursor } }

    mutating func install(_ page: YouTubePublicCatalogPage, at start: Int, cursor: String?) throws {
        guard page.availability == "ready", page.items.count <= 20 else {
            throw BluefinError.message("YouTube returned an invalid page.")
        }
        if let position = pages.firstIndex(where: { $0.start == start }) {
            guard page.items.count == pages[position].count else {
                throw BluefinError.message("This YouTube catalog changed. Refresh to load its current order.")
            }
            pages[position].items = page.items
            return // A reloaded earlier page cannot shrink the discovered range.
        }
        guard start == end, !started || nextCursor != nil else {
            throw BluefinError.message("This YouTube page no longer belongs to the current catalog.")
        }
        let next = end.addingReportingOverflow(page.items.count)
        guard !next.overflow else { throw BluefinError.message("Refresh this YouTube catalog to continue.") }
        if !page.items.isEmpty {
            pages.append(.init(start: start, count: page.items.count, cursor: cursor, items: page.items))
            end = next.partialValue
            if pages.count > Self.markerLimit { pages.removeFirst() }
        }
        nextCursor = page.nextCursor
        started = true
    }
    mutating func trim(around anchor: Int, visible: Set<Int>) {
        let keep = Set(pages.indices.filter { pages[$0].items != nil }.sorted {
            let a = visible.contains(where: pages[$0].range.contains)
            let b = visible.contains(where: pages[$1].range.contains)
            if a != b { return a }
            return abs(pages[$0].start - anchor) < abs(pages[$1].start - anchor)
        }.prefix(Self.cacheLimit))
        for position in pages.indices where !keep.contains(position) { pages[position].items = nil }
    }
}

@MainActor final class YouTubeCatalogModel: ObservableObject {
    typealias Loader = @MainActor (String?) async throws -> YouTubePublicCatalogPage
    @Published private(set) var window = YouTubeCatalogWindow()
    @Published private(set) var loading = false
    @Published private(set) var failures: [Int: String] = [:]
    @Published private(set) var needsRefresh = false
    private var scope: String?
    private var loader: Loader?
    private var generation = UUID()
    private var pending: Task<Void, Never>?
    private var visible = Set<Int>()
    private var anchor = 0
    private var endVisible = false
    var problem: String? { failures.keys.sorted().first.flatMap { failures[$0] } }

    func start(scope: String, loader: @escaping Loader) async {
        guard !Task.isCancelled else { return }
        if self.scope == scope, window.started {
            self.loader = loader
            schedule()
            return
        }
        clear()
        self.scope = scope
        self.loader = loader
        let token = generation
        await read(at: 0, token: token)
        if token == generation { schedule() }
    }
    func cancel() {
        generation = UUID()
        pending?.cancel(); pending = nil; loading = false
        visible = []; endVisible = false
    }
    func clear() {
        cancel()
        loader = nil; scope = nil; window = .init(); failures = [:]; needsRefresh = false; anchor = 0
    }
    func appear(_ index: Int) {
        visible.insert(index); anchor = index
        schedule()
    }
    func disappear(_ index: Int) {
        visible.remove(index)
        window.trim(around: anchor, visible: visible)
    }
    func showEnd(_ show: Bool) { endVisible = show; if show { schedule() } }
    func retry(_ start: Int) {
        guard !needsRefresh else { return }
        failures[start] = nil
        request(start)
    }
    private func schedule() {
        guard pending == nil, !loading, loader != nil, !needsRefresh else { return }
        let pages = Set(visible.compactMap { window.pageIndex(containing: $0) })
            .sorted { abs(window.pages[$0].start - anchor) < abs(window.pages[$1].start - anchor) }
        for position in pages.prefix(YouTubeCatalogWindow.cacheLimit) {
            let page = window.pages[position]
            if page.items == nil, failures[page.start] == nil { request(page.start); return }
        }
        if window.hasMore, failures[window.end] == nil,
           endVisible || visible.contains(where: { $0 >= window.end - 5 }) { request(window.end) }
    }
    private func request(_ start: Int) {
        guard pending == nil, !loading, !needsRefresh, failures[start] == nil else { return }
        let token = generation
        pending = Task { [weak self] in
            guard let self else { return }
            await read(at: start, token: token)
            guard generation == token else { return }
            pending = nil
            schedule()
        }
    }
    private func read(at start: Int, token: UUID) async {
        guard generation == token, let loader else { return }
        loading = true
        defer { if generation == token { loading = false } }
        do {
            let reloading = window.pages.contains { $0.start == start }
            var cursor = window.cursor(at: start)
            var followed = Set<String>()
            for _ in 0..<5 {
                let key = cursor ?? "<first>"
                guard followed.insert(key).inserted else {
                    throw BluefinError.message("YouTube repeated a page. Refresh to try again.")
                }
                let page = try await loader(cursor)
                try Task.checkCancellation()
                guard generation == token else { return }
                guard page.availability == "ready" else {
                    if page.availability == "cursorExpired" { needsRefresh = true }
                    let message = page.availability == "cursorExpired"
                        ? "This page expired. Refresh to start from the beginning."
                        : page.availability == "notFound"
                            ? "This YouTube source is unavailable or private."
                            : "YouTube browsing is currently unavailable."
                    throw BluefinError.message(message)
                }
                if let next = page.nextCursor,
                   next == cursor || (!reloading && (followed.contains(next) || window.knows(next))) {
                    throw BluefinError.message("YouTube repeated a page. Refresh to try again.")
                }
                if reloading || !page.items.isEmpty || page.nextCursor == nil {
                    try window.install(page, at: start, cursor: cursor)
                    window.trim(around: anchor, visible: visible)
                    failures[start] = nil
                    return
                }
                cursor = page.nextCursor
            }
            throw BluefinError.message("YouTube did not return a usable page. Try again.")
        } catch is CancellationError {} catch {
            if generation == token, !Task.isCancelled { failures[start] = error.localizedDescription }
        }
    }
}

struct YouTubePublicCatalogView: View {
    let source: YouTubePublicSource
    let title: String
    let canOpen: () -> Bool
    @EnvironmentObject private var store: LibraryStore
    @StateObject private var model = YouTubeCatalogModel()
    @State private var revision = UUID()
    @ScaledMetric(relativeTo: .body) private var rowHeight: CGFloat = 136

    var body: some View {
        let allowed = canOpen()
        let account = store.accountContext
        let paired = store.session != nil && !store.preview
        let scope = "\(source.watchUrl.absoluteString)|\(account)|\(paired)|\(revision)|\(allowed)"
        return List {
            if allowed {
                ForEach(model.window.rows, id: \.self) { index in
                    row(index)
                        .id(index)
                        .onAppear { model.appear(index) }
                        .onDisappear { model.disappear(index) }
                }
                if model.loading { ProgressView("Loading YouTube videos") }
                if let message = model.problem {
                    Text(message).foregroundStyle(.secondary)
                    if !model.needsRefresh, let start = model.failures.keys.sorted().first {
                        Button("Try again") { model.retry(start) }
                    }
                }
                if model.window.started, model.window.end == 0, !model.loading, model.problem == nil {
                    Text("This source has no public videos to show.").foregroundStyle(.secondary)
                }
                if model.window.hasMore, model.problem == nil {
                    Color.clear.frame(height: 1).accessibilityHidden(true)
                        .onAppear { model.showEnd(true) }
                        .onDisappear { model.showEnd(false) }
                }
                Button("Refresh") { revision = UUID() }
                Link("Open on YouTube", destination: source.watchUrl)
            } else {
                Text("This source is disabled.").foregroundStyle(.secondary)
            }
        }
        .navigationTitle(title)
        .task(id: scope) {
            guard allowed else { model.clear(); return }
            await model.start(scope: scope) { cursor in
                guard canOpen(), store.accountContext == account,
                      (store.session != nil && !store.preview) == paired else { throw CancellationError() }
                var fields: [String: Any] = ["input": source.watchUrl.absoluteString]
                if let cursor { fields["cursor"] = cursor }
                let page: YouTubePublicCatalogPage
                if paired {
                    page = try await store.authenticated("youtubeHostedBrowse", fields: fields)
                } else {
                    guard let origin = YouTubePublicSource.publicOrigin else {
                        throw BluefinError.message("YouTube browsing is currently unavailable.")
                    }
                    fields["publicOrigin"] = origin
                    page = try await RustBridge.call("youtubePublicBrowse", fields: fields)
                }
                try Task.checkCancellation()
                guard canOpen(), store.accountContext == account,
                      (store.session != nil && !store.preview) == paired else { throw CancellationError() }
                return page
            }
        }
        .onDisappear { model.cancel() }
    }

    @ViewBuilder private func row(_ index: Int) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            if let item = model.window.item(at: index) {
                Text(item.title).font(.headline).lineLimit(2)
                if item.eligibility.availability == "ready" {
                    YouTubePublicButton(url: item.selection.watchUrl, title: item.title, canOpen: canOpen)
                }
                Link("Open on YouTube", destination: item.selection.watchUrl)
            } else {
                if let start = model.window.pageIndex(containing: index).map({ model.window.pages[$0].start }),
                   let message = model.failures[start] {
                    Text(message).font(.caption).foregroundStyle(.secondary)
                } else {
                    ProgressView("Loading video")
                }
            }
        }
        .frame(minHeight: rowHeight, alignment: .leading)
        .padding(.vertical, 5)
    }
}
