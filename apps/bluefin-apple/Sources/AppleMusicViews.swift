import SwiftUI
import MusicKit
import UIKit

struct AppleMusicView: View {
    @EnvironmentObject private var store: LibraryStore
    var requestedURL: URL? = nil
    var canOpen: () -> Bool = { true }
    var preferredSource: AppleMusicConnection.Source? = nil
    var hubQuery: String? = nil
    var body: some View {
        AppleMusicContent(model: store.appleMusic, requestedURL: requestedURL, canOpen: canOpen,
            preferredSource: preferredSource, hubQuery: hubQuery).environmentObject(store)
    }
}

private struct AppleMusicNavigation: ViewModifier {
    @Binding var query: String
    let title: String
    let prompt: String
    let isRoot: Bool

    @ViewBuilder func body(content: Content) -> some View {
        if isRoot { content }
        else {
            content
                .navigationTitle(title)
                .searchable(text: $query, prompt: prompt)
                .bluefinBackNavigation()
        }
    }
}

/// Exact-title entry from discovery. Catalog availability is not subscriber entitlement.
struct AppleMusicOfferButton: View {
    let url: URL
    var canOpen: () -> Bool = { true }
    @EnvironmentObject private var store: LibraryStore
    @State private var showingConnection = false

    var body: some View {
        if AppleMusicCatalogReference(url: url) != nil {
            Button {
                guard canOpen() else { return }
                store.appleMusic.bind(to: store)
                if store.appleMusic.connected && store.appleMusic.canPlay {
                    store.appleMusic.playCatalogURL(url, canOpen: canOpen)
                } else { showingConnection = true }
            } label: { Label("Play in Bluefin", systemImage: "play.circle.fill") }
            .disabled(store.preview || store.signingOut || store.startingPlayback)
            .sheet(isPresented: $showingConnection) {
                NavigationView {
                    AppleMusicView(requestedURL: url, canOpen: canOpen)
                        .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { showingConnection = false } } }
                }.environmentObject(store)
            }
        }
    }
}

private struct AppleMusicContent: View {
    @ObservedObject var model: AppleMusicConnection
    let requestedURL: URL?
    let canOpen: () -> Bool
    let preferredSource: AppleMusicConnection.Source?
    let hubQuery: String?
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @State private var showingAccount = false
    @ObservedObject private var charts = AppleMusicCharts.shared
    @AppStorage("publicCatalogCountry") private var country = PublicCatalogRegion.initial
    private var publicChartCountry: String? { AppleMusicCharts.market(for: country) }
    private var isRoot: Bool { hubQuery != nil }
    private var query: String { (hubQuery ?? model.query).trimmingCharacters(in: .whitespacesAndNewlines) }
    private var browsingCatalog: Bool { (preferredSource ?? (model.connected ? model.source : .catalog)) == .catalog }
    private var browsingCharts: Bool { browsingCatalog && query.isEmpty }
    private var availableSources: [AppleMusicConnection.Source] {
        #if os(tvOS)
        // Apple TV offers the synced library without a user-managed download library.
        return [.library, .catalog]
        #else
        return AppleMusicConnection.Source.allCases
        #endif
    }

    private func hasPublicChart(_ kind: AppleMusicChartKind) -> Bool {
        guard browsingCharts, let market = publicChartCountry else { return false }
        return charts.snapshot(kind, market: market) != nil
    }

    var body: some View {
        List {
            Group {
            if browsingCharts, let market = publicChartCountry {
                PublicAppleMusicChart(kind: .albums, market: market)
                PublicAppleMusicChart(kind: .songs, market: market)
            }
            if model.connected {
                if preferredSource == nil {
                    Section {
                        Picker("Music source", selection: $model.source) {
                            ForEach(availableSources) { Text($0.rawValue).tag($0) }
                        }.pickerStyle(.segmented)
                    }
                }
                if let accessProblem = model.accessProblem, model.source == .catalog {
                    Section("Apple Music access") {
                        Text(accessProblem)
                        Button("Check access again") { model.refreshIfConnected() }.disabled(model.checking)
                    }
                }
                if model.source == .library && availableSources.contains(.downloaded) {
                    Section {
                        NavigationLink {
                            AppleMusicView(preferredSource: .downloaded)
                        } label: {
                            Label("Downloaded on this device", systemImage: "arrow.down.circle")
                        }
                    }
                } else if model.source == .downloaded {
                    Section {
                        Text("Songs downloaded in the Music app on this device. Apple Music handles playback, including available offline downloads.")
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                }
                if model.source == .library && model.subscriptionChecked && !model.libraryEnabled {
                    Section {
                        Label("Sync Library is off", systemImage: "icloud.slash")
                        Text("Music stored on this device may still appear. To see your cloud library, turn on Sync Library for this Apple Music account in the Music app's settings.")
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                }
                if let requestedURL, AppleMusicCatalogReference(url: requestedURL) != nil {
                    Section("Selected title") {
                        Button { if canOpen() { model.playCatalogURL(requestedURL, canOpen: canOpen) } } label: {
                            Label("Play in Bluefin", systemImage: "play.fill")
                        }.disabled(!model.canPlay || model.changingPlayback || store.startingPlayback || !canOpen())
                        Link("Open in Apple Music", destination: requestedURL)
                    }
                }
                if model.loading && model.isEmpty && !browsingCharts {
                    Section { ProgressView(model.source == .downloaded ? "Loading downloaded music…" : model.source == .library ? "Loading your music library…" : "Loading Apple Music…") }
                } else if model.loaded && model.isEmpty && model.problem == nil && model.categoryProblems.isEmpty && !browsingCharts {
                    Section {
                        Label(model.source == .downloaded ? "No downloaded songs" : model.source == .library ? "No music to show yet" : "No results", systemImage: "music.note")
                            .font(.headline)
                        Text(emptyMessage).foregroundStyle(.secondary)
                        if model.source == .library {
                            if preferredSource == nil {
                                Button("Browse Apple Music") { model.source = .catalog; model.query = "" }
                            }
                        }
                        Button("Refresh") { model.reload() }
                    }
                }
                if !model.albums.isEmpty && !hasPublicChart(.albums) {
                    Section(model.source == .library ? "Albums in Your Library" : "Albums") {
                        ScrollView(.horizontal, showsIndicators: false) {
                            LazyHStack(alignment: .top, spacing: 16) {
                                ForEach(Array(model.albums.prefix(12)), id: \.id) { album in
                                    NavigationLink {
                                        AppleMusicAlbumView(model: model, album: album, source: model.source, epoch: model.contentEpoch)
                                    } label: {
                                        AppleMusicCoverCard(artwork: album.artwork, title: album.title, subtitle: album.artistName)
                                    }.buttonStyle(.plain)
                                }
                            }.padding(.vertical, 8)
                        }.listRowInsets(EdgeInsets(top: 0, leading: 16, bottom: 0, trailing: 0))
                    }
                }
                if !model.playlists.isEmpty {
                    Section(model.source == .library ? "Your Playlists" : "Playlists") {
                        ScrollView(.horizontal, showsIndicators: false) {
                            LazyHStack(alignment: .top, spacing: 16) {
                                ForEach(Array(model.playlists.prefix(12)), id: \.id) { playlist in
                                    NavigationLink {
                                        AppleMusicPlaylistDestination(model: model, playlist: playlist, source: model.source, epoch: model.contentEpoch)
                                    } label: {
                                        AppleMusicCoverCard(artwork: playlist.artwork, title: playlist.name, subtitle: playlist.curatorName ?? "Playlist")
                                    }.buttonStyle(.plain)
                                }
                            }.padding(.vertical, 8)
                        }
                    }
                }
                if !model.songs.isEmpty && !hasPublicChart(.songs) {
                    Section(model.source == .downloaded ? "Downloaded Songs" : model.source == .library ? "Your Songs" : model.query.isEmpty ? "Popular Songs" : "Songs") {
                        ForEach(Array(model.songs.prefix(8)), id: \.id) { song in
                            AppleMusicSongRow(model: model, song: song, source: model.source)
                        }
                        NavigationLink("Show all songs") {
                            AppleMusicCategoryView(model: model, kind: .songs, epoch: model.contentEpoch)
                        }
                    }
                }
                if !browsingCatalog || model.source.kinds.contains(where: {
                    (!browsingCharts || $0 != .albums && $0 != .songs) && hasCatalogResults($0)
                }) {
                    Section(model.source == .downloaded ? "Downloaded" : model.source == .library ? "Your Library" : browsingCharts ? "Browse Apple Music" : "Search Results") {
                        ForEach(model.source.kinds) { kind in
                            if (!browsingCharts || kind != .albums && kind != .songs) &&
                                (!browsingCatalog || hasCatalogResults(kind)) {
                                NavigationLink {
                                    AppleMusicCategoryView(model: model, kind: kind, epoch: model.contentEpoch)
                                } label: {
                                    HStack {
                                        Label(kind.rawValue, systemImage: kind.symbol).font(.headline)
                                        Spacer()
                                        if model.loadingKinds.contains(kind) { ProgressView().accessibilityLabel("Loading " + kind.rawValue.lowercased()) }
                                        else if model.categoryProblems[kind] != nil {
                                            Image(systemName: "exclamationmark.circle")
                                                .accessibilityLabel(kind.rawValue + " need attention")
                                        }
                                    }.padding(.vertical, 5)
                                }
                            }
                        }
                    }
                }
                if model.hasPlayback {
                    Section("Now Playing") {
                        Button { model.expanded = true } label: {
                            Label("Open player and queue", systemImage: "play.circle.fill")
                        }
                    }
                }
            } else {
                Section {
                    VStack(alignment: .leading, spacing: 16) {
                        Image(systemName: "music.note.list").font(.system(size: 44)).foregroundStyle(.tint)
                        Text("Your music, in Bluefin").font(.largeTitle.bold())
                        Text("Connect Apple Music to browse your songs, albums, artists and playlists, then listen here.")
                            .font(.title3).foregroundStyle(.secondary)
                        Text("Use the Apple Music account on this device. A Bluefin server connection isn't required.")
                            .foregroundStyle(.secondary)
                        Button { model.connect() } label: {
                            Label(model.checking ? "Checking Apple Music…" : "Connect Apple Music", systemImage: "person.crop.circle.badge.checkmark")
                                .frame(maxWidth: .infinity).padding(.vertical, 6)
                        }.buttonStyle(.borderedProminent)
                            .disabled(model.checking || store.preview || store.signingOut)
                            .accessibilityIdentifier("appleMusicConnect")
                        if model.checking { ProgressView("Checking permission and subscription") }
                        if model.permissionGranted { Label("Media & Apple Music permission approved", systemImage: "checkmark.circle") }
                        if let problem = model.accessProblem { Text(problem).foregroundStyle(.secondary) }
                        if model.permissionDenied {
                            #if os(iOS)
                            Button("Open system settings") {
                                if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                            }
                            #endif
                        }
                        Text("An eligible Apple Music subscription is required for catalog streaming. Apple handles authorization and playback.")
                            .font(.footnote).foregroundStyle(.secondary)
                    }.padding(.vertical, 12)
                }
                if let requestedURL {
                    Section("Selected title") { Link("Open in Apple Music", destination: requestedURL) }
                }
            }
            if browsingCatalog && query.count >= 2 {
                PublicMusicSearchResults(query: query)
            }
            if let problem = model.problem, model.connected, !browsingCharts {
                Section("Apple Music access") {
                    Text(problem).foregroundStyle(.secondary)
                    Button("Retry connected catalog") { model.reload() }.disabled(model.loading)
                }
            }
            }.listRowBackground(BluefinStyle.secondaryBackground)
        }
        .bluefinScreenSurface()
        #if os(iOS)
        .refreshable {
            if browsingCharts, let market = publicChartCountry {
                await AppleMusicCharts.shared.preload(market, force: true)
            } else {
                await model.refreshLibrary()
            }
        }
        #endif
        .modifier(AppleMusicNavigation(query: $model.query,
            title: preferredSource == .library ? "Apple Music Library" : "Apple Music",
            prompt: browsingCatalog ? "Search music" : "Search your library", isRoot: isRoot))
        .toolbar {
            if !isRoot {
                ToolbarItem(placement: .primaryAction) {
                    Button { showingAccount = true } label: {
                        Label("Apple Music access", systemImage: "person.crop.circle")
                    }
                }
            }
        }
        .sheet(isPresented: $showingAccount) {
            NavigationView { AppleMusicAccountView(model: model) }.environmentObject(store)
        }
        .task(id: store.accountContext) {
            model.bind(to: store)
            if let hubQuery { model.query = hubQuery }
            if let preferredSource, model.source != preferredSource {
                model.source = preferredSource
            } else if model.connected {
                model.reloadIfNeeded()
            }
        }
        .onChange(of: model.source) { _ in model.query = hubQuery ?? ""; model.reloadIfNeeded() }
        .task(id: query) {
            guard model.connected else { return }
            do {
                try await Task.sleep(nanoseconds: 350_000_000)
                try Task.checkCancellation()
                if let hubQuery { model.query = hubQuery }
                model.reloadIfNeeded()
            } catch {}
        }
        .onChange(of: scenePhase) { if $0 == .active { model.refreshIfConnected() } }
    }

    private func hasCatalogResults(_ kind: AppleMusicConnection.Kind) -> Bool {
        switch kind {
        case .playlists: !model.playlists.isEmpty
        case .artists: !model.artists.isEmpty
        case .albums: !model.albums.isEmpty
        case .songs: !model.songs.isEmpty
        }
    }

    private var emptyMessage: String {
        if !model.query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return "Try another song, album, artist or playlist name."
        }
        if model.source == .downloaded {
            return "Download songs in the Music app on this device, then refresh. Downloads on another device or your NAS do not appear here."
        }
        if model.source == .library {
            return "Add music in the Music app or check that the correct Apple Music account and Sync Library are enabled. You can also browse the catalog now."
        }
        return "Search for a song, album, artist or playlist to start listening."
    }
}

// The public chart is a browse surface, with exact links into the provider. It
// does not use the listener’s Apple Music account or grant streaming access.
enum AppleMusicChartKind: String, CaseIterable, Sendable {
    case albums, songs
    var title: String { self == .albums ? "Top Albums" : "Top Songs" }
}

struct AppleMusicChartItem: Decodable, Identifiable, Sendable {
    let id: String
    let name: String
    let artistName: String
    let url: URL
    let artworkUrl100: URL?

    var artwork: URL? { artworkUrl100 }

    static func decode(_ data: Data, kind: AppleMusicChartKind, market: String,
                       responseLimit: Int = 25) async throws -> [Self] {
        guard data.count <= 256 * 1024, let payload = String(data: data, encoding: .utf8) else {
            throw URLError(.cannotParseResponse)
        }
        return try await RustBridge.call("publicAppleMusicChart", fields: [
            "kind": kind.rawValue, "country": market, "cachedResponse": payload,
            "responseLimit": responseLimit
        ])
    }
}

struct AppleMusicChartSnapshot: Sendable {
    let items: [AppleMusicChartItem]
    let fetchedAt: Date
    var historical = false
    var age: TimeInterval { Date().timeIntervalSince(fetchedAt) }
}

@MainActor
final class AppleMusicCharts: ObservableObject {
    static let shared = AppleMusicCharts(
        restore: { await AppleMusicChartFeed.shared.restore($0, market: $1) },
        fetch: { try await AppleMusicChartFeed.shared.fetch($0, market: $1) })

    private struct Request {
        let id: UUID
        let task: Task<Void, Never>
    }
    @Published private var entries: [String: AppleMusicChartSnapshot] = [:]
    @Published private var failures: [String: Date] = [:]
    private var requests: [String: Request] = [:]
    private var activeMarket: String?
    private var generation = UUID()
    private let restore: (AppleMusicChartKind, String) async -> AppleMusicChartSnapshot?
    private let fetch: (AppleMusicChartKind, String) async throws -> AppleMusicChartSnapshot

    init(restore: @escaping (AppleMusicChartKind, String) async -> AppleMusicChartSnapshot? = { _, _ in nil },
         fetch: @escaping (AppleMusicChartKind, String) async throws -> AppleMusicChartSnapshot) {
        self.restore = restore
        self.fetch = fetch
    }

    static func market(for country: String) -> String? {
        PublicCatalogRegion.codes.contains(country) ? country : PublicCatalogRegion.suggestion()
    }

    func selectMarket(_ market: String?) {
        let selected = market.flatMap { PublicCatalogRegion.codes.contains($0) ? $0 : nil }
        guard selected != activeMarket else { return }
        generation = UUID()
        activeMarket = selected
        for request in requests.values { request.task.cancel() }
        requests.removeAll()
    }

    func snapshot(_ kind: AppleMusicChartKind, market: String) -> AppleMusicChartSnapshot? {
        guard let entry = entries[market + kind.rawValue], (0..<86_400).contains(entry.age) else { return nil }
        return entry
    }

    func failed(_ kind: AppleMusicChartKind, market: String) -> Bool {
        failures[market + kind.rawValue] != nil
    }

    func preload(_ market: String, force: Bool = false) async {
        guard !Task.isCancelled else { return }
        selectMarket(market)
        let epoch = generation
        async let albums: Void = refresh(.albums, market: market, force: force, epoch: epoch)
        async let songs: Void = refresh(.songs, market: market, force: force, epoch: epoch)
        _ = await (albums, songs)
    }

    func refresh(_ kind: AppleMusicChartKind, market: String, force: Bool = false) async {
        guard !Task.isCancelled, PublicCatalogRegion.codes.contains(market) else { return }
        if activeMarket != market { selectMarket(market) }
        await refresh(kind, market: market, force: force, epoch: generation)
    }

    private func refresh(_ kind: AppleMusicChartKind, market: String, force: Bool, epoch: UUID) async {
        guard !Task.isCancelled, activeMarket == market, generation == epoch else { return }
        let key = market + kind.rawValue
        if let pending = requests[key] {
            await pending.task.value
            return
        }
        if !force, let failure = failures[key], Date().timeIntervalSince(failure) < 30 { return }
        let requestID = UUID()
        let task = Task(priority: .utility) {
            defer { if requests[key]?.id == requestID { requests[key] = nil } }
            if snapshot(kind, market: market) == nil, var saved = await restore(kind, market) {
                guard current(key, requestID, epoch) else { return }
                saved.historical = true
                publish(saved, key: key)
            }
            do {
                // A displayed observation remains visible, but never suppresses
                // revalidation of a provider response marked must-revalidate.
                let fresh = try await fetch(kind, market)
                guard current(key, requestID, epoch) else { return }
                publish(fresh, key: key)
                failures[key] = nil
            } catch is CancellationError {
            } catch {
                guard current(key, requestID, epoch) else { return }
                if failures.count >= 12, let oldest = failures.min(by: { $0.value < $1.value }) {
                    failures[oldest.key] = nil
                }
                failures[key] = Date()
            }
        }
        requests[key] = Request(id: requestID, task: task)
        await task.value
    }

    private func current(_ key: String, _ id: UUID, _ epoch: UUID) -> Bool {
        !Task.isCancelled && generation == epoch && requests[key]?.id == id
    }

    private func publish(_ value: AppleMusicChartSnapshot, key: String) {
        if entries[key] == nil, entries.count >= 12,
           let oldest = entries.min(by: { $0.value.fetchedAt < $1.value.fetchedAt }) {
            entries[oldest.key] = nil
        }
        entries[key] = value
    }
}

private actor AppleMusicChartFeed {
    static let shared = AppleMusicChartFeed()
    private let maxBytes = 256 * 1024
    private struct Reply: Decodable, Sendable {
        let items: [AppleMusicChartItem]
        let reusablePayload: String?
    }

    func restore(_ kind: AppleMusicChartKind, market: String) async -> AppleMusicChartSnapshot? {
        guard !Task.isCancelled, let file = cacheFile(kind),
              let values = try? file.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey]),
              let size = values.fileSize, size <= maxBytes, let updated = values.contentModificationDate,
              (0..<86_400).contains(Date().timeIntervalSince(updated)),
              let data = try? Data(contentsOf: file),
              let items = try? await AppleMusicChartItem.decode(data, kind: kind, market: market, responseLimit: 50),
              !Task.isCancelled, !items.isEmpty else { return nil }
        return AppleMusicChartSnapshot(items: items, fetchedAt: updated, historical: true)
    }

    func fetch(_ kind: AppleMusicChartKind, market: String) async throws -> AppleMusicChartSnapshot {
        guard PublicCatalogRegion.codes.contains(market) else { throw URLError(.badURL) }
        let reply: Reply = try await RustBridge.call("publicAppleMusicChart", fields: [
            "kind": kind.rawValue, "country": market, "snapshot": true
        ])
        try Task.checkCancellation()
        guard !reply.items.isEmpty, reply.items.count <= 25 else { throw URLError(.cannotParseResponse) }
        if let cache = cacheFile(kind) {
            if let payload = reply.reusablePayload, payload.utf8.count <= maxBytes {
                try? Data(payload.utf8).write(to: cache, options: .atomic)
            } else {
                try? FileManager.default.removeItem(at: cache)
            }
        }
        let covers = Set(reply.items.prefix(kind == .albums ? 3 : 2).compactMap(\.artwork))
        Task(priority: .utility) {
            await withTaskGroup(of: Void.self) { group in
                for cover in covers {
                    group.addTask {
                        // AsyncImage uses the same URLSession cache when the artwork appears.
                        _ = try? await URLSession.shared.data(for: URLRequest(url: cover, timeoutInterval: 5))
                    }
                }
            }
        }
        return AppleMusicChartSnapshot(items: reply.items, fetchedAt: Date())
    }

    private func cacheFile(_ kind: AppleMusicChartKind) -> URL? {
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first?
            .appendingPathComponent("bluefin-apple-music-chart-\(kind.rawValue).json")
    }
}

struct PublicAppleMusicChart: View {
    let kind: AppleMusicChartKind
    let market: String
    var expanded = false
    @ObservedObject private var charts = AppleMusicCharts.shared
    private var snapshot: AppleMusicChartSnapshot? { charts.snapshot(kind, market: market) }

    init(kind: AppleMusicChartKind, market: String, expanded: Bool = false) {
        self.kind = kind
        self.market = market
        self.expanded = expanded
    }

    var body: some View {
        Group {
            if let snapshot {
                chart(snapshot)
            } else if charts.failed(kind, market: market) {
                Section(kind.title) {
                    Text("Chart unavailable in " + PublicCatalogRegion.name(market) + ".")
                        .foregroundStyle(.secondary)
                    Button("Retry chart") { Task { await charts.refresh(kind, market: market, force: true) } }
                }
            } else if expanded {
                ProgressView("Loading " + kind.title.lowercased())
            }
        }
        .task(id: market + kind.rawValue) { await charts.refresh(kind, market: market) }
    }

    private func chart(_ snapshot: AppleMusicChartSnapshot) -> some View {
        let items = snapshot.items
        return Section {
                if kind == .albums && !expanded {
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: 16) {
                            ForEach(items) { item in
                                NavigationLink { detail(item) } label: {
                                    VStack(alignment: .leading, spacing: 6) {
                                        artwork(item, size: 156)
                                        Text(item.name).font(.headline).lineLimit(2)
                                        Text(item.artistName).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                                    }.frame(width: 156, alignment: .leading)
                                }.buttonStyle(.plain)
                            }
                        }.padding(.vertical, 6)
                    }
                } else {
                    ForEach(expanded ? items[...] : items.prefix(8)) { item in
                        NavigationLink { detail(item) } label: {
                            HStack(spacing: 12) {
                                artwork(item, size: 48)
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(item.name).font(.headline)
                                    Text(item.artistName).font(.caption).foregroundStyle(.secondary)
                                }
                            }
                        }
                    }
                }
        } header: {
            VStack(alignment: .leading, spacing: 4) {
                let title = kind.title + " · " + PublicCatalogRegion.name(market)
                if expanded {
                    Text(title)
                } else {
                    NavigationLink {
                        List { PublicAppleMusicChart(kind: kind, market: market, expanded: true) }
                            .bluefinScreenSurface().navigationTitle(kind.title)
                    } label: {
                        HStack(alignment: .firstTextBaseline) {
                            Text(title)
                            Spacer(minLength: 8)
                            Image(systemName: "chevron.right").font(.caption.weight(.semibold))
                                .accessibilityHidden(true)
                        }
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityHint("Show the complete chart")
                }
                if snapshot.age >= 900 || snapshot.historical || charts.failed(kind, market: market) {
                    Text("Last checked \(snapshot.fetchedAt.formatted(.relative(presentation: .named)))")
                        .font(.caption).foregroundStyle(BluefinStyle.secondaryText)
                }
                if snapshot.historical || charts.failed(kind, market: market) {
                    Text(charts.failed(kind, market: market)
                        ? "Showing a previous chart. Apple could not be reached."
                        : "Showing a previous chart while Apple checks for updates.")
                        .font(.caption).foregroundStyle(BluefinStyle.secondaryText)
                }
            }
        }
    }

    private func artwork(_ item: AppleMusicChartItem, size: CGFloat) -> some View {
        AsyncImage(url: item.artwork) { image in
            image.resizable().scaledToFill()
        } placeholder: {
            RoundedRectangle(cornerRadius: 10).fill(.quaternary)
                .overlay(Image(systemName: "music.note").foregroundStyle(.secondary))
        }
        .frame(width: size, height: size)
        .clipShape(RoundedRectangle(cornerRadius: 10))
        .accessibilityHidden(true)
    }

    private func detail(_ item: AppleMusicChartItem) -> some View {
        List {
            Section {
                HStack(spacing: 14) {
                    artwork(item, size: 96)
                    VStack(alignment: .leading) {
                        Text(item.name).font(.headline)
                        Text(item.artistName).foregroundStyle(.secondary)
                    }
                }
                AppleMusicChartPlayback(url: item.url)
                Link(destination: item.url) { Label("Open in Apple Music", systemImage: "arrow.up.right") }
            } footer: {
                Text("Apple Music chart · " + PublicCatalogRegion.name(market))
            }
        }.navigationTitle(item.name)
    }

}

private struct AppleMusicChartPlayback: View {
    @EnvironmentObject private var store: LibraryStore
    let url: URL

    var body: some View {
        if store.appleMusic.connected && store.appleMusic.canPlay {
            AppleMusicOfferButton(url: url)
        }
    }
}

private struct AppleMusicAccountView: View {
    @ObservedObject var model: AppleMusicConnection
    @Environment(\.dismiss) private var dismiss
    @State private var disconnecting = false
    var body: some View {
        List {
            Section("Access on this device") {
                Label(model.permissionGranted ? "Music permission approved" : "Music permission needed",
                      systemImage: model.permissionGranted ? "checkmark.circle" : "person.crop.circle")
                Label(model.subscriptionChecked ? (model.canPlay ? "Subscription playback available" : "Subscription playback unavailable") : "Subscription playback not verified",
                      systemImage: model.canPlay ? "play.circle" : "exclamationmark.circle")
                Label(model.subscriptionChecked ? (model.libraryEnabled ? "Cloud library enabled" : "Cloud library not enabled") : "Cloud library status not verified",
                      systemImage: model.libraryEnabled ? "icloud" : "icloud.slash")
                if let problem = model.accessProblem { Text(problem).foregroundStyle(.secondary) }
                Button("Check access again") { model.connected ? model.refreshIfConnected() : model.connect() }
                    .disabled(model.checking)
                if model.checking { ProgressView("Checking Apple Music") }
                if model.connected {
                    Button("Disconnect Apple Music") { disconnecting = true }
                }
            }
            Section("Playback and privacy") {
                Text("Apple manages your sign-in and streaming. Library information stays on this device and is cleared when you disconnect or switch Bluefin accounts.")
                Text("Apple Music uses Apple's player. Bluefin downloads, karaoke processing, room forwarding and audio effects do not apply to these streams.")
                Text("Disconnect stops playback in Bluefin. To revoke system permission, use Media & Apple Music in this device's settings.")
                Link("Open Apple Music", destination: URL(string: "https://music.apple.com/")!)
            }.font(.footnote).foregroundStyle(.secondary)
        }
        .navigationTitle("Apple Music Account")
        .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        .confirmationDialog("Disconnect Apple Music?", isPresented: $disconnecting, titleVisibility: .visible) {
            Button("Disconnect") { model.disconnect(); dismiss() }
            Button("Cancel", role: .cancel) {}
        } message: { Text("Playback stops and Apple Music results are cleared. Your Apple account and subscription are unchanged.") }
    }
}

struct AppleMusicListenShelf: View {
    @ObservedObject var model: AppleMusicConnection

    var body: some View {
        let epoch = model.contentEpoch
        let library = model.listenLibrary
        if model.contentIsCurrent(epoch) {
            if !library.albums.isEmpty || !library.playlists.isEmpty {
                Section {
                    ScrollView(.horizontal, showsIndicators: false) {
                        LazyHStack(alignment: .top, spacing: 16) {
                            ForEach(library.playlists) { playlist in
                                NavigationLink {
                                    AppleMusicPlaylistDestination(model: model, playlist: playlist, source: .library, epoch: epoch)
                                } label: {
                                    AppleMusicCoverCard(artwork: playlist.artwork, title: playlist.name,
                                                        subtitle: playlist.curatorName ?? "Playlist")
                                }
                                .modifier(MusicContentLinkStyle())
                            }
                            ForEach(library.albums) { album in
                                NavigationLink {
                                    AppleMusicAlbumView(model: model, album: album, source: .library, epoch: epoch)
                                } label: {
                                    AppleMusicCoverCard(artwork: album.artwork, title: album.title, subtitle: album.artistName)
                                }
                                .modifier(MusicContentLinkStyle())
                            }
                        }
                        .padding(.horizontal, 20)
                    }
                    .listRowInsets(EdgeInsets())
                } header: {
                    Text("From your Apple Music library")
                }
                .listRowBackground(BluefinStyle.background)
            }
            if !library.songs.isEmpty {
                Section("Songs in your Apple Music library") {
                    ForEach(Array(library.songs.prefix(3))) { song in
                        AppleMusicSongRow(model: model, song: song, source: .library) {
                            guard model.contentIsCurrent(epoch) else { return }
                            model.play(song, source: .library, among: library.songs)
                        }
                    }
                }
                .listRowBackground(BluefinStyle.background)
            }
        }
        NavigationLink(destination: AppleMusicView(preferredSource: .library)) {
            Label(model.connected ? "Apple Music library" : "Connect Apple Music", systemImage: "music.note")
        }
        .listRowBackground(BluefinStyle.background)
    }
}

private struct AppleMusicCoverCard: View {
    let artwork: MusicKit.Artwork?
    let title: String
    let subtitle: String
    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            AppleMusicArtwork(artwork: artwork, size: 168)
            Text(title).font(.headline).lineLimit(2)
            Text(subtitle).font(.caption).foregroundStyle(.secondary).lineLimit(1)
        }.frame(width: 168, alignment: .leading).contentShape(Rectangle())
    }
}

private struct AppleMusicSongRow: View {
    @ObservedObject var model: AppleMusicConnection
    let song: MusicKit.Song
    let source: AppleMusicConnection.Source
    var action: (() -> Void)? = nil
    @EnvironmentObject private var store: LibraryStore
    var body: some View {
        HStack(spacing: 12) {
            Button { if let action { action() } else { model.play(song, source: source) } } label: {
                AppleMusicItemRow(artwork: song.artwork, title: song.title, subtitle: song.artistName,
                                  unavailable: song.playParameters == nil, symbol: "play.fill")
            }.buttonStyle(.plain)
                .disabled(!model.canPlay(from: source) || song.playParameters == nil || model.changingPlayback || store.startingPlayback)
            if model.hasPlayback {
                #if os(tvOS)
                Button { model.add(song, source: source, next: true) } label: {
                    Label("Play next", systemImage: "text.line.first.and.arrowtriangle.forward")
                }.disabled(!model.canAdd(from: source) || song.playParameters == nil || model.changingPlayback)
                Button { model.add(song, source: source) } label: {
                    Label("Add to queue", systemImage: "text.badge.plus")
                }.disabled(!model.canAdd(from: source) || song.playParameters == nil || model.changingPlayback)
                #else
                Menu {
                    Button { model.add(song, source: source, next: true) } label: {
                        Label("Play next", systemImage: "text.line.first.and.arrowtriangle.forward")
                    }
                    Button { model.add(song, source: source) } label: {
                        Label("Add to queue", systemImage: "text.badge.plus")
                    }
                } label: {
                    Image(systemName: "ellipsis.circle").frame(minWidth: 44, minHeight: 44)
                }
                .accessibilityLabel("Queue options for \(song.title)")
                .disabled(!model.canAdd(from: source) || song.playParameters == nil || model.changingPlayback)
                #endif
            }
        }
    }
}

private struct AppleMusicItemRow: View {
    let artwork: MusicKit.Artwork?
    let title: String
    let subtitle: String
    var unavailable = false
    var symbol: String? = nil
    var body: some View {
        HStack(spacing: 12) {
            AppleMusicArtwork(artwork: artwork, size: 52)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.headline).lineLimit(2)
                Text(subtitle).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                if unavailable { Text("Unavailable for playback").font(.caption).foregroundStyle(.secondary) }
            }
            Spacer()
            if let symbol { Image(systemName: symbol) }
        }.contentShape(Rectangle()).padding(.vertical, 3)
    }
}

private struct AppleMusicCategoryView: View {
    @ObservedObject var model: AppleMusicConnection
    let kind: AppleMusicConnection.Kind
    let epoch: UUID
    var body: some View {
        List {
            if model.contentIsCurrent(epoch) {
                switch kind {
                case .songs:
                    ForEach(model.songs, id: \.id) { song in
                        AppleMusicSongRow(model: model, song: song, source: model.source).onAppear { model.loadMore(after: song) }
                    }
                case .albums:
                    ForEach(model.albums, id: \.id) { album in
                        NavigationLink {
                            AppleMusicAlbumView(model: model, album: album, source: model.source, epoch: epoch)
                        } label: { AppleMusicItemRow(artwork: album.artwork, title: album.title, subtitle: album.artistName) }
                        .onAppear { if album.id == model.albums.last?.id { model.loadMore(.albums) } }
                    }
                case .artists:
                    ForEach(model.artists, id: \.id) { artist in
                        NavigationLink {
                            AppleMusicArtistView(model: model, artist: artist, source: model.source, epoch: epoch)
                        } label: { AppleMusicItemRow(artwork: artist.artwork, title: artist.name, subtitle: "Artist") }
                        .onAppear { if artist.id == model.artists.last?.id { model.loadMore(.artists) } }
                    }
                case .playlists:
                    ForEach(model.playlists, id: \.id) { playlist in
                        NavigationLink {
                            AppleMusicPlaylistDestination(model: model, playlist: playlist, source: model.source, epoch: epoch)
                        } label: { AppleMusicItemRow(artwork: playlist.artwork, title: playlist.name, subtitle: playlist.curatorName ?? "Playlist") }
                        .onAppear { if playlist.id == model.playlists.last?.id { model.loadMore(.playlists) } }
                    }
                }
                if model.loadingKinds.contains(kind) { ProgressView("Loading \(kind.rawValue.lowercased())…") }
                if let problem = model.categoryProblems[kind] ?? model.problem {
                    Text(problem).foregroundStyle(.secondary)
                    Button("Retry " + kind.rawValue.lowercased()) { model.retryCategory(kind) }.disabled(model.loading)
                } else if empty && !model.loadingKinds.contains(kind) {
                    Text("No \(kind.rawValue.lowercased()) to show. Try searching or check your library in the Music app.")
                        .foregroundStyle(.secondary)
                }
                if model.hasMore(kind) {
                    Button("Load more \(kind.rawValue.lowercased())") { model.loadMore(kind) }.disabled(model.loading)
                }
            } else { AppleMusicContextEnded() }
        }.navigationTitle(kind.rawValue).bluefinScreenSurface().bluefinBackNavigation()
    }
    private var empty: Bool {
        switch kind {
        case .songs: return model.songs.isEmpty
        case .albums: return model.albums.isEmpty
        case .artists: return model.artists.isEmpty
        case .playlists: return model.playlists.isEmpty
        }
    }
}

private struct AppleMusicContextEnded: View {
    var body: some View {
        Text("This Apple Music connection changed. Go back to your music library to continue.")
            .foregroundStyle(.secondary)
    }
}

private struct AppleMusicCollectionHeader: View {
    let artwork: MusicKit.Artwork?
    var fallbackArtwork: [MusicKit.Artwork] = []
    let title: String
    let subtitle: String
    let enabled: Bool
    let play: () -> Void
    let shuffle: () -> Void

    var body: some View {
        MusicCollectionFeature(title: title, subtitle: subtitle) { size in
            if let artwork {
                AppleMusicArtwork(artwork: artwork, size: size)
            } else if fallbackArtwork.count == 4 {
                VStack(spacing: 0) {
                    ForEach(0..<2) { row in
                        HStack(spacing: 0) {
                            ForEach(0..<2) { column in
                                let image = fallbackArtwork[2 * row + column]
                                ArtworkImage(image, width: size / 2, height: size / 2)
                            }
                        }
                    }
                }.frame(width: size, height: size)
                    .clipShape(RoundedRectangle(cornerRadius: BluefinStyle.artworkRadius))
            } else {
                AppleMusicArtwork(artwork: fallbackArtwork.first, size: size)
            }
        } actions: {
            MusicPlayActions(pageOnly: false, songCount: 0, disabled: !enabled) { shuffled in
                if shuffled { shuffle() } else { play() }
            }
        }
    }
}

private struct AppleMusicQueueActions<Item: PlayableMusicItem>: View {
    @ObservedObject var model: AppleMusicConnection
    let item: Item
    let source: AppleMusicConnection.Source
    let title: String

    var body: some View {
        #if !os(tvOS)
        if model.canAdd(from: source) && item.playParameters != nil {
            Menu {
                Button { model.add(item, source: source, next: true) } label: {
                    Label("Play next", systemImage: "text.line.first.and.arrowtriangle.forward")
                }
                Button { model.add(item, source: source) } label: { Label("Add to queue", systemImage: "text.badge.plus") }
            } label: {
                Image(systemName: "ellipsis").frame(minWidth: 44, minHeight: 44)
            }
            .buttonStyle(.borderless)
            .accessibilityLabel("Queue options for \(title)")
            .disabled(model.changingPlayback)
        }
        #else
        EmptyView()
        #endif
    }
}

private struct AppleMusicAlbumView: View {
    @ObservedObject var model: AppleMusicConnection
    let album: MusicKit.Album
    let source: AppleMusicConnection.Source
    let epoch: UUID
    @State private var detail: MusicKit.Album?
    @State private var tracks: [MusicKit.Track] = []
    @State private var next: MusicItemCollection<MusicKit.Track>?
    @State private var loading = false
    @State private var problem: String?
    var body: some View {
        List {
            if model.contentIsCurrent(epoch) {
                Section {
                    AppleMusicCollectionHeader(artwork: detail?.artwork ?? album.artwork, title: album.title, subtitle: album.artistName,
                        enabled: model.canPlay(from: source) && album.playParameters != nil && !model.changingPlayback,
                        play: { model.play(detail ?? album, source: source) }, shuffle: { model.play(detail ?? album, source: source, shuffle: true) })
                }
                Section("Tracks") {
                    ForEach(tracks, id: \.id) { track in
                        HStack(spacing: 4) {
                            Button { model.play(detail ?? album, source: source, startingAt: track) } label: {
                                AppleMusicItemRow(artwork: track.artwork, title: track.title, subtitle: track.artistName,
                                                  unavailable: track.playParameters == nil)
                            }.buttonStyle(.plain)
                                .disabled(!model.canPlay(from: source) || track.playParameters == nil || model.changingPlayback)
                            AppleMusicQueueActions(model: model, item: track, source: source, title: track.title)
                        }.onAppear { if track.id == tracks.last?.id { Task { await more() } } }
                    }
                    if loading { ProgressView("Loading tracks…") }
                    if let problem { Text(problem); Button("Retry") { Task { if detail == nil { await load() } else { await more() } } } }
                    else if !loading && detail != nil && tracks.isEmpty { Text("No tracks are available for this album.") }
                    if next?.hasNextBatch == true { Button("Load more tracks") { Task { await more() } }.disabled(loading) }
                }
                if let url = album.url { Link("Open album in Apple Music", destination: url) }
            } else { AppleMusicContextEnded() }
        }.navigationTitle(model.contentIsCurrent(epoch) ? album.title : "Apple Music")
            .bluefinScreenSurface().bluefinBackNavigation().task { await load() }
    }
    private func load() async {
        guard model.contentIsCurrent(epoch), !loading, detail == nil else { return }
        loading = true; problem = nil
        defer { loading = false }
        do {
            let value = try await model.albumDetails(album, source: source, epoch: epoch)
            guard model.contentIsCurrent(epoch), !Task.isCancelled else { return }
            detail = value; tracks = value.tracks.map { Array($0) } ?? []; next = value.tracks
        } catch is CancellationError {} catch { if model.contentIsCurrent(epoch) { problem = "The album's tracks could not load. Try again." } }
    }
    private func more() async {
        guard model.contentIsCurrent(epoch), !loading, let page = next, page.hasNextBatch else { return }
        loading = true; problem = nil
        defer { loading = false }
        do {
            let value = try await page.nextBatch(limit: 50)
            guard model.contentIsCurrent(epoch), !Task.isCancelled else { return }
            if let value {
                var ids = Set(tracks.map(\.id)); tracks += value.filter { ids.insert($0.id).inserted }; next = value.isEmpty ? nil : value
            } else { next = nil }
        } catch { if model.contentIsCurrent(epoch) { problem = "More album tracks could not load. Try again." } }
    }
}

private struct AppleMusicPlaylistDestination: View {
    @ObservedObject var model: AppleMusicConnection
    let playlist: MusicKit.Playlist
    let source: AppleMusicConnection.Source
    let epoch: UUID
    var body: some View {
        if #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) {
            AppleMusicPlaylistView(model: model, playlist: playlist, source: source, epoch: epoch)
        } else {
            List {
                if model.contentIsCurrent(epoch) {
                    AppleMusicCollectionHeader(artwork: playlist.artwork, title: playlist.name, subtitle: playlist.curatorName ?? "Playlist",
                        enabled: model.canPlay(from: source) && playlist.playParameters != nil && !model.changingPlayback,
                        play: { model.play(playlist, source: source) }, shuffle: { model.play(playlist, source: source, shuffle: true) })
                    Text("Playlist track browsing needs a newer system version. You can play or shuffle the complete playlist here.")
                    if let url = playlist.url { Link("Open playlist in Apple Music", destination: url) }
                } else { AppleMusicContextEnded() }
            }.navigationTitle("Playlist").bluefinScreenSurface().bluefinBackNavigation()
        }
    }
}

@available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *)
private struct AppleMusicPlaylistView: View {
    @ObservedObject var model: AppleMusicConnection
    let playlist: MusicKit.Playlist
    let source: AppleMusicConnection.Source
    let epoch: UUID
    @State private var detail: MusicKit.Playlist?
    @State private var entries: [MusicKit.Playlist.Entry] = []
    @State private var next: MusicItemCollection<MusicKit.Playlist.Entry>?
    @State private var loading = false
    @State private var problem: String?
    @State private var query = ""

    private var searchTerm: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var visibleEntries: [MusicKit.Playlist.Entry] {
        guard !searchTerm.isEmpty else { return entries }
        return entries.filter {
            $0.title.localizedStandardContains(searchTerm) || $0.artistName.localizedStandardContains(searchTerm)
        }
    }

    private var fallbackArtwork: [MusicKit.Artwork] {
        guard detail?.artwork == nil && playlist.artwork == nil else { return [] }
        var knownURLs = Set<URL>()
        return Array(entries.prefix(24).compactMap { entry -> MusicKit.Artwork? in
            guard let image = entry.artwork, let url = image.url(width: 96, height: 96),
                  knownURLs.insert(url).inserted else { return nil }
            return image
        }.prefix(4))
    }

    var body: some View {
        List {
            if model.contentIsCurrent(epoch) {
                Section {
                    AppleMusicCollectionHeader(artwork: detail?.artwork ?? playlist.artwork,
                        fallbackArtwork: fallbackArtwork, title: playlist.name, subtitle: playlist.curatorName ?? "Playlist",
                        enabled: model.canPlay(from: source) && playlist.playParameters != nil && !model.changingPlayback,
                        play: { model.play(detail ?? playlist, source: source) }, shuffle: { model.play(detail ?? playlist, source: source, shuffle: true) })
                    if let description = playlist.standardDescription { Text(description).foregroundStyle(.secondary) }
                }
                Section("Songs") {
                    ForEach(visibleEntries, id: \.id) { entry in
                        HStack(spacing: 4) {
                            Button { model.play(detail ?? playlist, source: source, startingAt: entry) } label: {
                                AppleMusicItemRow(artwork: entry.artwork, title: entry.title, subtitle: entry.artistName,
                                                  unavailable: entry.playParameters == nil)
                            }.buttonStyle(.plain)
                                .disabled(!model.canPlay(from: source) || entry.playParameters == nil || model.changingPlayback)
                            AppleMusicQueueActions(model: model, item: entry, source: source, title: entry.title)
                        }.onAppear {
                            if searchTerm.isEmpty && entry.id == entries.last?.id { Task { await more() } }
                        }
                    }
                    if !searchTerm.isEmpty && visibleEntries.isEmpty && !loading {
                        Text("No matching songs in the loaded tracks.").foregroundStyle(.secondary)
                    }
                    if loading { ProgressView("Loading playlist…") }
                    if let problem { Text(problem); Button("Retry") { Task { if detail == nil { await load() } else { await more() } } } }
                    else if !loading && detail != nil && entries.isEmpty { Text("This playlist has no available entries.") }
                    if next?.hasNextBatch == true { Button("Load more songs") { Task { await more() } }.disabled(loading) }
                }
                if let url = playlist.url { Link("Open playlist in Apple Music", destination: url) }
            } else { AppleMusicContextEnded() }
        }.navigationTitle(model.contentIsCurrent(epoch) ? playlist.name : "Apple Music")
            .bluefinScreenSurface().bluefinBackNavigation()
            .searchable(text: $query, prompt: "Find in loaded songs")
            .task { await load() }
    }
    private func load() async {
        guard model.contentIsCurrent(epoch), !loading, detail == nil else { return }
        loading = true; problem = nil
        defer { loading = false }
        do {
            let value = try await model.playlistDetails(playlist, source: source, epoch: epoch)
            guard model.contentIsCurrent(epoch), !Task.isCancelled else { return }
            detail = value; entries = value.entries.map { Array($0) } ?? []; next = value.entries
        } catch is CancellationError {} catch { if model.contentIsCurrent(epoch) { problem = "This playlist could not load. Try again." } }
    }
    private func more() async {
        guard model.contentIsCurrent(epoch), !loading, let page = next, page.hasNextBatch else { return }
        loading = true; problem = nil
        defer { loading = false }
        do {
            let value = try await page.nextBatch(limit: 50)
            guard model.contentIsCurrent(epoch), !Task.isCancelled else { return }
            if let value {
                var ids = Set(entries.map(\.id)); entries += value.filter { ids.insert($0.id).inserted }; next = value.isEmpty ? nil : value
            } else { next = nil }
        } catch { if model.contentIsCurrent(epoch) { problem = "More playlist songs could not load. Try again." } }
    }
}

private struct AppleMusicArtistView: View {
    @ObservedObject var model: AppleMusicConnection
    let artist: MusicKit.Artist
    let source: AppleMusicConnection.Source
    let epoch: UUID
    @State private var detail: MusicKit.Artist?
    @State private var albums: [MusicKit.Album] = []
    @State private var next: MusicItemCollection<MusicKit.Album>?
    @State private var loading = false
    @State private var problem: String?
    var body: some View {
        List {
            if model.contentIsCurrent(epoch) {
                Section {
                    HStack { Spacer(); AppleMusicArtwork(artwork: artist.artwork, size: 180); Spacer() }
                    Text(artist.name).font(.largeTitle.bold())
                }
                if let songs = detail?.topSongs, !songs.isEmpty {
                    Section("Top Songs") {
                        ForEach(songs, id: \.id) { song in
                            AppleMusicSongRow(model: model, song: song, source: .catalog, action: { model.play(song, source: .catalog, among: Array(songs), continuing: songs) })
                        }
                    }
                }
                Section(source == .library ? "Albums in Your Library" : "Albums") {
                    ForEach(albums, id: \.id) { album in
                        NavigationLink {
                            AppleMusicAlbumView(model: model, album: album, source: source, epoch: epoch)
                        } label: { AppleMusicItemRow(artwork: album.artwork, title: album.title, subtitle: album.artistName) }
                            .onAppear { if album.id == albums.last?.id { Task { await more() } } }
                    }
                    if loading { ProgressView("Loading artist…") }
                    if let problem { Text(problem); Button("Retry") { Task { if detail == nil { await load() } else { await more() } } } }
                    else if !loading && detail != nil && albums.isEmpty { Text("No albums to show for this artist.") }
                    if next?.hasNextBatch == true { Button("Load more albums") { Task { await more() } }.disabled(loading) }
                }
                if let url = artist.url { Link("Open artist in Apple Music", destination: url) }
            } else { AppleMusicContextEnded() }
        }.navigationTitle(model.contentIsCurrent(epoch) ? artist.name : "Apple Music")
            .bluefinBackNavigation().task { await load() }
    }
    private func load() async {
        guard model.contentIsCurrent(epoch), !loading, detail == nil else { return }
        loading = true; problem = nil
        defer { loading = false }
        do {
            let value = try await model.artistDetails(artist, source: source, epoch: epoch)
            guard model.contentIsCurrent(epoch), !Task.isCancelled else { return }
            detail = value; albums = value.albums.map { Array($0) } ?? []; next = value.albums
        } catch is CancellationError {} catch { if model.contentIsCurrent(epoch) { problem = "This artist could not load. Try again." } }
    }
    private func more() async {
        guard model.contentIsCurrent(epoch), !loading, let page = next, page.hasNextBatch else { return }
        loading = true; problem = nil
        defer { loading = false }
        do {
            let value = try await page.nextBatch(limit: 50)
            guard model.contentIsCurrent(epoch), !Task.isCancelled else { return }
            if let value {
                var ids = Set(albums.map(\.id)); albums += value.filter { ids.insert($0.id).inserted }; next = value.isEmpty ? nil : value
            } else { next = nil }
        } catch { if model.contentIsCurrent(epoch) { problem = "More artist albums could not load. Try again." } }
    }
}

private struct AppleMusicArtwork: View {
    let artwork: MusicKit.Artwork?
    let size: CGFloat
    var body: some View {
        Group {
            if let artwork { ArtworkImage(artwork, width: size, height: size) }
            else { RoundedRectangle(cornerRadius: 9).fill(.quaternary).overlay { Image(systemName: "music.note").font(.title) } }
        }.frame(width: size, height: size).clipShape(RoundedRectangle(cornerRadius: 9))
    }
}

struct AppleMusicAccessory: View {
    @ObservedObject var model: AppleMusicConnection
    var nativeAccessory = false

    var body: some View {
        Group {
            if model.hasPlayback { miniPlayer.id(model.playbackRevision) }
        }.fullScreenCover(isPresented: $model.expanded) { AppleMusicNowPlaying(model: model) }
    }

    @ViewBuilder private var miniPlayer: some View {
        #if os(iOS)
        if #available(iOS 26.0, *), nativeAccessory {
            AppleMusicNativeAccessory(model: model)
        } else {
            AppleMusicMiniPlayer(model: model, queue: model.player.queue, state: model.player.state)
        }
        #else
        AppleMusicMiniPlayer(model: model, queue: model.player.queue, state: model.player.state)
        #endif
    }
}

#if os(iOS)
@available(iOS 26.0, *)
private struct AppleMusicNativeAccessory: View {
    @ObservedObject var model: AppleMusicConnection
    @Environment(\.tabViewBottomAccessoryPlacement) private var placement

    var body: some View {
        AppleMusicMiniPlayer(model: model, queue: model.player.queue, state: model.player.state,
                             nativeAccessory: true, inline: placement == .inline)
    }
}
#endif

private struct AppleMusicMiniPlayer: View {
    @ObservedObject var model: AppleMusicConnection
    @ObservedObject var queue: ApplicationMusicPlayer.Queue
    @ObservedObject var state: MusicKit.MusicPlayer.State
    var nativeAccessory = false
    var inline = false

    var body: some View {
        AppleMusicMiniPlayerContent(
            artwork: queue.currentEntry?.artwork,
            title: queue.currentEntry?.title ?? "Apple Music",
            subtitle: "Apple Music" + (queue.currentEntry?.subtitle.map { " · " + $0 } ?? ""),
            playing: state.playbackStatus == .playing,
            changingPlayback: model.changingPlayback,
            nativeAccessory: nativeAccessory, inline: inline,
            open: { model.expanded = true }, toggle: model.togglePlayback,
            next: { model.skip(forward: true) })
    }
}

/// Presentation is separate from MusicKit ownership so it can be measured without playback.
struct AppleMusicMiniPlayerContent: View {
    let artwork: MusicKit.Artwork?
    let title: String
    let subtitle: String
    let playing: Bool
    let changingPlayback: Bool
    var nativeAccessory = false
    var inline = false
    let open: () -> Void
    let toggle: () -> Void
    let next: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Group {
            if inline {
                HStack(spacing: 8) {
                    Button(action: open) { Text(title).font(.subheadline).lineLimit(1) }
                        .buttonStyle(.plain).accessibilityLabel("Open Apple Music Now Playing")
                    playButton
                }
            } else if typeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 8) {
                    selection
                    HStack(spacing: 8) { Spacer(); controls }
                }
            } else {
                HStack(spacing: 8) { selection; controls }
            }
        }
        .padding(.horizontal, inline ? 0 : 12)
        .padding(.vertical, nativeAccessory ? 4 : 8)
        .modifier(BluefinGlassSurface(enabled: !nativeAccessory, cornerRadius: 26))
        .padding(.horizontal, nativeAccessory ? 0 : 12)
        .padding(.vertical, nativeAccessory ? 0 : 5)
    }

    private var selection: some View {
        Button(action: open) {
            HStack(spacing: 8) {
                AppleMusicArtwork(artwork: artwork, size: 44)
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).font(.headline).lineLimit(typeSize.isAccessibilitySize ? 2 : 1)
                    Text(subtitle).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }.frame(maxWidth: .infinity, alignment: .leading)
            }.contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityLabel("Open Apple Music Now Playing")
    }

    private var playButton: some View {
        Button(action: toggle) {
            Image(systemName: playing ? "pause.fill" : "play.fill")
                .font(.title3.weight(.semibold)).frame(minWidth: 44, minHeight: 44)
        }.accessibilityLabel(playing ? "Pause" : "Play").disabled(changingPlayback)
    }

    private var controls: some View {
        HStack(spacing: 8) {
            playButton
            Button(action: next) {
                Image(systemName: "forward.fill").font(.title3.weight(.semibold))
                    .frame(minWidth: 44, minHeight: 44)
            }.accessibilityLabel("Next Apple Music song").disabled(changingPlayback)
        }
    }
}

struct AppleMusicNowPlaying: View {
    @ObservedObject var model: AppleMusicConnection
    var body: some View {
        AppleMusicPlayerContent(model: model, queue: model.player.queue, state: model.player.state)
            .id(model.playbackRevision)
    }
}

private struct AppleMusicPlayerContent: View {
    @ObservedObject var model: AppleMusicConnection
    @ObservedObject var queue: ApplicationMusicPlayer.Queue
    @ObservedObject var state: MusicKit.MusicPlayer.State
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.displayScale) private var displayScale
    @State private var visibleQueueEntries = 100
    @State private var showingQueue = false
    @State private var showingLyrics = false

    private var atmosphereIdentity: String {
        "\(model.contentEpoch)/\(model.playbackRevision)/\(String(describing: queue.currentEntry?.id))"
    }
    private var currentSong: MusicKit.Song? {
        if case let .song(song)? = queue.currentEntry?.item { return song }
        return nil
    }
    var body: some View {
        GeometryReader { geometry in
            VStack(spacing: 12) {
                playerHeader
                let layout = NowPlayingLayout(viewport: geometry.size, largeText: typeSize.isAccessibilitySize)
                if layout.wide {
                    HStack(spacing: 28) {
                        playerPage(coverSize: layout.coverSize)
                        ScrollView { playerControls }.frame(maxWidth: 520)
                    }
                } else {
                    playerPage(coverSize: layout.coverSize)
                    if typeSize.isAccessibilitySize {
                        ScrollView { playerControls }
                    } else { playerControls }
                }
            }
            .padding(.horizontal, 24).padding(.bottom, 12)
            .frame(maxWidth: 1060).frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .backgroundPreferenceValue(DisplayedMusicArtworkKey.self) { displayed in
            NowPlayingAtmosphere(playing: state.playbackStatus == .playing,
                artwork: model.contentIsCurrent(model.contentEpoch) && displayed?.identity == atmosphereIdentity
                    ? displayed?.image : nil)
        }
        .collapseNowPlayingOnSwipe { dismiss() }
    }

    private var playerHeader: some View {
        HStack {
            Button { dismiss() } label: {
                Image(systemName: "chevron.down").frame(width: 44, height: 44)
            }.accessibilityLabel("Close Now Playing")
            Spacer()
            Text("Now Playing").font(.headline)
            Spacer()
            Button { model.stopPlayback(); dismiss() } label: {
                Image(systemName: "stop.fill").frame(width: 44, height: 44)
            }.accessibilityLabel("Stop playback")
        }
        .buttonStyle(.plain)
    }

    private var lyricsRequest: PublicLyricsRequest? {
        guard let song = currentSong else { return nil }
        return PublicLyricsRequest(identity: song.id.rawValue, title: song.title,
            artist: song.artistName, album: song.albumTitle, durationSeconds: song.duration)
    }

    @ViewBuilder private func playerPage(coverSize: CGFloat) -> some View {
        if showingLyrics {
            ScrollView {
                PublicLyricsView(request: lyricsRequest, context: model.playbackRevision,
                    position: { model.player.playbackTime }, onSeek: { model.seek(to: $0) })
                    .frame(maxWidth: 820)
            }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                .accessibilityIdentifier("appleMusicLyrics")
        } else if showingQueue {
            VStack(alignment: .leading, spacing: 12) {
                AppleMusicItemRow(artwork: currentSong?.artwork ?? queue.currentEntry?.artwork,
                    title: queue.currentEntry?.title ?? "Apple Music", subtitle: queue.currentEntry?.subtitle ?? "")
                HStack {
                    shuffleButton
                    Spacer()
                    repeatButton
                }
                .disabled(model.changingPlayback)
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 12) { upcomingTracks }
                        .frame(maxWidth: .infinity, alignment: .leading)
                }.accessibilityIdentifier("appleMusicPlayingNext")
            }
        } else {
            ScrollView {
                let artwork = currentSong?.artwork ?? queue.currentEntry?.artwork
                let pixels = min(1_400, max(1, Int(coverSize * displayScale)))
                if let url = artwork?.url(width: pixels, height: pixels) {
                    AsyncImage(url: url) { phase in
                        if let image = phase.image {
                            image.resizable().scaledToFit()
                                .preference(key: DisplayedMusicArtworkKey.self,
                                    value: DisplayedMusicArtwork(identity: atmosphereIdentity, image: image))
                        } else { AppleMusicArtwork(artwork: artwork, size: coverSize) }
                    }
                    .id(atmosphereIdentity + url.absoluteString)
                    .frame(width: coverSize, height: coverSize)
                    .clipShape(RoundedRectangle(cornerRadius: 18))
                } else {
                    AppleMusicArtwork(artwork: artwork, size: coverSize)
                }
            }.frame(maxWidth: .infinity)
        }
    }

    @ViewBuilder private var upcomingTracks: some View {
        let entries = queue.entries
        let nextIndex = queue.currentEntry.flatMap { current in entries.firstIndex { $0.id == current.id } }
            .map { entries.index(after: $0) } ?? entries.startIndex
        let upcoming = entries[nextIndex...]
        Text("Playing next").font(.headline).accessibilityAddTraits(.isHeader)
        if upcoming.isEmpty {
            Text("No upcoming songs").foregroundStyle(.secondary)
        }
        ForEach(Array(upcoming.prefix(visibleQueueEntries))) { entry in
            Button { model.playQueued(entry) } label: {
                AppleMusicItemRow(artwork: entry.artwork, title: entry.title, subtitle: entry.subtitle ?? "")
                    .frame(maxWidth: .infinity, alignment: .leading)
            }.buttonStyle(.plain).disabled(model.changingPlayback)
        }
        if upcoming.count > visibleQueueEntries {
            Button("Show more songs") { visibleQueueEntries += 100 }
        }
        if model.loadingQueue {
            ProgressView("Adding more songs to the queue…")
        } else if model.canLoadMoreQueue {
            Button("Load more songs into the queue") { model.extendQueueIfNeeded(force: true) }
        }
    }

    private var playerControls: some View {
        VStack(alignment: .leading, spacing: 12) {
            if !showingQueue {
                Text(queue.currentEntry?.title ?? "Apple Music").font(.title2.bold())
                if let subtitle = queue.currentEntry?.subtitle { Text(subtitle).foregroundStyle(.secondary) }
            }
            TimelineView(.periodic(from: .now, by: 1)) { _ in
                let duration = max(1, currentSong?.duration ?? 1)
                let position = min(duration, max(0, model.player.playbackTime))
                VStack {
                    #if os(tvOS)
                    ProgressView(value: position, total: duration)
                    HStack {
                        Button("Back 15 seconds") { model.seek(to: max(0, position - 15)) }
                        Button("Forward 15 seconds") { model.seek(to: min(duration, position + 15)) }
                    }
                    #else
                    Slider(value: Binding(get: { position }, set: { model.seek(to: $0) }), in: 0...duration)
                        .accessibilityLabel("Apple Music playback position")
                    #endif
                    HStack { Text(musicTime(position)); Spacer(); Text(musicTime(duration)) }
                        .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                }
            }
            HStack(spacing: 16) {
                Spacer()
                Button { model.skip(forward: false) } label: { Image(systemName: "backward.fill").font(.system(size: 28, weight: .semibold)).frame(width: 48, height: 48) }
                    .accessibilityLabel("Previous song")
                Button { model.togglePlayback() } label: {
                    Image(systemName: state.playbackStatus == .playing ? "pause.fill" : "play.fill")
                        .font(.system(size: 36, weight: .semibold)).frame(width: 60, height: 60)
                }.accessibilityLabel(state.playbackStatus == .playing ? "Pause" : "Play")
                Button { model.skip(forward: true) } label: { Image(systemName: "forward.fill").font(.system(size: 28, weight: .semibold)).frame(width: 48, height: 48) }
                    .accessibilityLabel("Next song")
                Spacer()
            }.disabled(model.changingPlayback)
            if let problem = model.problem { Text(problem).foregroundStyle(.secondary) }
            HStack(spacing: 14) {
                #if os(iOS)
                MusicRoutePicker().frame(width: 44, height: 44)
                MusicVolumeControl().frame(height: 40)
                #else
                Spacer()
                #endif
                Button {
                    showingQueue.toggle()
                    if showingQueue { showingLyrics = false }
                } label: {
                    Image(systemName: showingQueue ? "music.note" : "list.bullet")
                        .frame(width: 44, height: 44)
                }
                .accessibilityLabel(showingQueue ? "Show artwork" : "Playing Next")
                Button {
                    showingLyrics.toggle()
                    if showingLyrics { showingQueue = false }
                } label: {
                    Image(systemName: showingLyrics ? "quote.bubble.fill" : "quote.bubble")
                        .frame(width: 44, height: 44)
                }
                .accessibilityLabel(showingLyrics ? "Hide lyrics" : "Lyrics")
                .accessibilityIdentifier("appleMusicLyricsToggle")
                #if !os(tvOS)
                if let song = currentSong, let url = song.url {
                    Link(destination: url) {
                        Image(systemName: "arrow.up.right").frame(width: 44, height: 44)
                    }.accessibilityLabel("Open this song in Apple Music")
                }
                #endif
            }
        }
    }

    private var shuffleButton: some View {
        Button { model.toggleShuffle() } label: { Label("Shuffle", systemImage: "shuffle") }
            .tint(state.shuffleMode == .songs ? .accentColor : .secondary)
            .accessibilityValue(state.shuffleMode == .songs ? "On" : "Off")
    }
    private var repeatButton: some View {
        Button { model.cycleRepeat() } label: {
            Label(state.repeatMode == .one ? "Repeat One" : "Repeat", systemImage: state.repeatMode == .one ? "repeat.1" : "repeat")
        }.tint(state.repeatMode == .all || state.repeatMode == .one ? .accentColor : .secondary)
            .accessibilityValue(state.repeatMode == .one ? "One song" : state.repeatMode == .all ? "All" : "Off")
    }
}


// The unified library reuses the existing MusicKit owner and collection screens.
struct AppleMusicUnifiedDestination: View {
    @ObservedObject var model: AppleMusicConnection
    let item: UnifiedMusicAction
    let epoch: UUID

    @ViewBuilder var body: some View {
        switch item {
        case .album(let album):
            AppleMusicAlbumView(model: model, album: album, source: .library, epoch: epoch)
        case .artist(let artist):
            AppleMusicArtistView(model: model, artist: artist, source: .library, epoch: epoch)
        case .playlist(let playlist):
            AppleMusicPlaylistDestination(model: model, playlist: playlist, source: .library, epoch: epoch)
        default:
            Text("Open this music from its current library entry.")
        }
    }
}
