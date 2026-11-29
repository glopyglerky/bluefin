import SwiftUI
import MusicKit
import UIKit

struct AppleMusicView: View {
    @EnvironmentObject private var store: LibraryStore
    var requestedURL: URL? = nil
    var canOpen: () -> Bool = { true }
    var isRoot = false
    var body: some View {
        AppleMusicContent(model: store.appleMusic, requestedURL: requestedURL, canOpen: canOpen, isRoot: isRoot).environmentObject(store)
    }
}

private struct AppleMusicNavigation: ViewModifier {
    let isRoot: Bool
    @ViewBuilder func body(content: Content) -> some View {
        if isRoot { content }
        else { content.bluefinBackNavigation() }
    }
}

private struct AppleMusicSearchControl: ViewModifier {
    @Binding var query: String
    let prompt: String

    func body(content: Content) -> some View {
        content.searchable(text: $query, prompt: prompt)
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
    let isRoot: Bool
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @State private var showingAccount = false
    @AppStorage("publicCatalogCountry") private var country = PublicCatalogRegion.initial
    private var publicChartCountry: String? {
        PublicCatalogRegion.codes.contains(country) ? country : PublicCatalogRegion.suggestion()
    }
    private var query: String { model.query.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var browsingCatalog: Bool { !model.connected || model.source == .catalog }
    private var browsingCharts: Bool { browsingCatalog && query.isEmpty }

    var body: some View {
        List {
            Group {
            if browsingCharts, let market = publicChartCountry {
                if !model.connected || model.albums.isEmpty { PublicAppleMusicChart(kind: .albums, market: market) }
                if !model.connected || model.songs.isEmpty { PublicAppleMusicChart(kind: .songs, market: market) }
            }
            if model.connected {
                Section {
                    Picker("Music source", selection: $model.source) {
                        ForEach(AppleMusicConnection.Source.allCases) { Text($0.rawValue).tag($0) }
                    }.pickerStyle(.segmented)
                }
                if let accessProblem = model.accessProblem {
                    Section("Apple Music access") {
                        Text(accessProblem)
                        Button("Check access again") { model.refreshIfConnected() }.disabled(model.checking)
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
                    Section { ProgressView(model.source == .library ? "Loading your music library…" : "Loading Apple Music…") }
                } else if model.loaded && model.isEmpty && model.problem == nil && model.categoryProblems.isEmpty && !browsingCharts {
                    Section {
                        Label(model.source == .library ? "No music to show yet" : "No results", systemImage: "music.note")
                            .font(.headline)
                        Text(emptyMessage).foregroundStyle(.secondary)
                        if model.source == .library {
                            Button("Browse Apple Music") { model.source = .catalog; model.query = "" }
                        }
                        Button("Refresh") { model.reload() }
                    }
                }
                if !model.albums.isEmpty {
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
                if !model.songs.isEmpty {
                    Section(model.source == .library ? "Your Songs" : model.query.isEmpty ? "Popular Songs" : "Songs") {
                        ForEach(Array(model.songs.prefix(8)), id: \.id) { song in
                            AppleMusicSongRow(model: model, song: song)
                        }
                        NavigationLink("Show all songs") {
                            AppleMusicCategoryView(model: model, kind: .songs, epoch: model.contentEpoch)
                        }
                    }
                }
                if !browsingCatalog || !model.isEmpty || browsingCharts {
                    Section(model.source == .library ? "Your Library" : browsingCharts ? "Browse Apple Music" : "Search Results") {
                        ForEach(AppleMusicConnection.Kind.allCases) { kind in
                            if browsingCharts, let market = publicChartCountry,
                               (kind == .albums && model.albums.isEmpty || kind == .songs && model.songs.isEmpty) {
                                let chartKind: AppleMusicChartKind = kind == .albums ? .albums : .songs
                                NavigationLink {
                                    List { PublicAppleMusicChart(kind: chartKind, market: market, expanded: true) }
                                        .bluefinScreenSurface().navigationTitle(chartKind.title)
                                } label: {
                                    Label(chartKind.title, systemImage: kind.symbol).font(.headline)
                                }
                            } else if !browsingCatalog || hasCatalogResults(kind) {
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
                PublicMusicSearchSection(query: query, kind: "artist")
                PublicMusicSearchSection(query: query, kind: "releaseGroup")
                PublicMusicSearchSection(query: query, kind: "recording")
            }
            if let problem = model.problem, model.connected {
                Section("Apple Music access") {
                    Text(problem).foregroundStyle(.secondary)
                    Button("Retry connected catalog") { model.reload() }.disabled(model.loading)
                }
            }
            }.listRowBackground(BluefinStyle.secondaryBackground)
        }
        .bluefinScreenSurface()
        #if os(iOS)
        .refreshable { await model.refreshLibrary() }
        #endif
        .navigationTitle("Apple Music")
        .modifier(AppleMusicNavigation(isRoot: isRoot))
        .modifier(AppleMusicSearchControl(query: $model.query,
                                          prompt: browsingCatalog ? "Search music" : "Search your library"))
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
            if model.connected && !model.loaded && !model.loading { model.reload() }
        }
        .onChange(of: model.source) { _ in model.query = ""; model.reload() }
        .task(id: model.query) {
            guard model.connected else { return }
            do {
                try await Task.sleep(nanoseconds: 350_000_000)
                try Task.checkCancellation()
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
        if model.source == .library {
            return "Add music in the Music app or check that the correct Apple Music account and Sync Library are enabled. You can also browse the catalog now."
        }
        return "Search for a song, album, artist or playlist to start listening."
    }
}

// The public chart is a browse surface, with exact links into the provider. It
// does not use the listener’s Apple Music account or grant streaming access.
enum AppleMusicChartKind: String {
    case albums, songs
    var title: String { self == .albums ? "Top Albums" : "Top Songs" }
}

struct AppleMusicChartItem: Decodable, Identifiable {
    let id: String
    let kind: String
    let name: String
    let artistName: String
    let url: URL
    let artworkUrl100: URL?

    var artwork: URL? {
        guard let url = artworkUrl100, url.scheme == "https", url.host?.hasSuffix(".mzstatic.com") == true,
              url.user == nil, url.password == nil, url.port == nil else { return nil }
        return url
    }

    static func decode(_ data: Data, kind: AppleMusicChartKind, market: String) throws -> [Self] {
        struct Envelope: Decodable {
            struct Feed: Decodable { let country: String; let results: [AppleMusicChartItem] }
            let feed: Feed
        }
        let feed = try JSONDecoder().decode(Envelope.self, from: data).feed
        guard feed.country.uppercased() == market, feed.results.count <= 25 else {
            throw BluefinError.message("The chart belongs to a different country.")
        }
        var seen = Set<String>()
        return feed.results.filter {
            let reference: AppleMusicCatalogReference = kind == .albums ? .album($0.id) : .song($0.id)
            return $0.kind == kind.rawValue && !$0.name.isEmpty && $0.name.utf8.count <= 512
                && $0.artistName.utf8.count <= 512 && $0.url.pathComponents.dropFirst().first == market.lowercased()
                && AppleMusicCatalogReference(url: $0.url) == reference && seen.insert($0.id).inserted
        }
    }
}

@MainActor
private final class CachedAppleMusicChart {
    static let entries: NSCache<NSString, CachedAppleMusicChart> = {
        let cache = NSCache<NSString, CachedAppleMusicChart>()
        cache.countLimit = 12
        return cache
    }()

    let items: [AppleMusicChartItem]
    private let fetchedAt = ProcessInfo.processInfo.systemUptime
    var age: TimeInterval { ProcessInfo.processInfo.systemUptime - fetchedAt }

    init(items: [AppleMusicChartItem]) { self.items = items }
}

private struct PublicAppleMusicChart: View {
    let kind: AppleMusicChartKind
    let market: String
    var expanded = false
    @State private var items: [AppleMusicChartItem] = []
    @State private var completedMarket: String?
    @State private var retry = 0

    var body: some View {
        Group {
            if completedMarket != market {
                ProgressView("Loading " + kind.title.lowercased())
            } else if items.isEmpty {
                Section(kind.title) {
                    Text("Chart unavailable in " + PublicCatalogRegion.name(market) + ".")
                        .foregroundStyle(.secondary)
                    Button("Retry chart") { retry += 1 }
                }
            } else {
                chart
            }
        }
        .task(id: "\(market):\(kind.rawValue):\(retry)") { await load() }
    }

    private var chart: some View {
        Section(kind.title + " · " + PublicCatalogRegion.name(market)) {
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

    @MainActor private func load() async {
        let requested = market
        let key = "\(requested):\(kind.rawValue)" as NSString
        let cached = CachedAppleMusicChart.entries.object(forKey: key)
        let retained = cached.flatMap { $0.age < 3_600 ? $0.items : nil } ?? []
        items = retained
        completedMarket = retained.isEmpty ? nil : requested
        if let cached, cached.age < 300 { return }
        defer { if !Task.isCancelled { completedMarket = requested } }
        guard PublicCatalogRegion.codes.contains(market),
              let url = URL(string: "https://rss.marketingtools.apple.com/api/v2/" + market.lowercased()
                            + "/music/most-played/25/" + kind.rawValue + ".json") else { return }
        do {
            let (bytes, response) = try await URLSession.shared.bytes(for: URLRequest(url: url, timeoutInterval: 8))
            guard (response as? HTTPURLResponse)?.statusCode == 200, response.url == url else { return }
            var data = Data()
            for try await byte in bytes {
                guard data.count < 256 * 1024 else { return }
                data.append(byte)
            }
            try Task.checkCancellation()
            let fresh = try AppleMusicChartItem.decode(data, kind: kind, market: requested)
            items = fresh
            if !fresh.isEmpty {
                CachedAppleMusicChart.entries.setObject(CachedAppleMusicChart(items: fresh), forKey: key)
            }
        } catch {}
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
                    Button("Disconnect Apple Music", role: .destructive) { disconnecting = true }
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
            Button("Disconnect", role: .destructive) { model.disconnect(); dismiss() }
            Button("Cancel", role: .cancel) {}
        } message: { Text("Playback stops and Apple Music results are cleared. Your Apple account and subscription are unchanged.") }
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
    var action: (() -> Void)? = nil
    @EnvironmentObject private var store: LibraryStore
    var body: some View {
        HStack(spacing: 12) {
            Button { if let action { action() } else { model.play(song) } } label: {
                AppleMusicItemRow(artwork: song.artwork, title: song.title, subtitle: song.artistName,
                                  unavailable: song.playParameters == nil, symbol: "play.fill")
            }.buttonStyle(.plain)
                .disabled(!model.canPlay || song.playParameters == nil || model.changingPlayback || store.startingPlayback)
            if model.hasPlayback {
                Button { model.add(song) } label: { Image(systemName: "text.badge.plus").frame(minWidth: 44, minHeight: 44) }
                    .accessibilityLabel("Add \(song.title) to the queue")
                    .disabled(!model.canPlay || song.playParameters == nil || model.changingPlayback)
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
                        AppleMusicSongRow(model: model, song: song).onAppear { model.loadMore(after: song) }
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
        }.navigationTitle(kind.rawValue).bluefinBackNavigation()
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
    let title: String
    let subtitle: String
    let enabled: Bool
    let play: () -> Void
    let shuffle: () -> Void
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack { Spacer(); AppleMusicArtwork(artwork: artwork, size: 220); Spacer() }
            Text(title).font(.title.bold())
            Text(subtitle).font(.title3).foregroundStyle(.secondary)
            HStack(spacing: 16) {
                Button(action: play) { Label("Play", systemImage: "play.fill").frame(maxWidth: .infinity) }
                Button(action: shuffle) { Label("Shuffle", systemImage: "shuffle").frame(maxWidth: .infinity) }
            }.buttonStyle(.bordered).disabled(!enabled)
        }.padding(.vertical, 12)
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
                    AppleMusicCollectionHeader(artwork: album.artwork, title: album.title, subtitle: album.artistName,
                        enabled: model.canPlay && album.playParameters != nil && !model.changingPlayback,
                        play: { model.play(detail ?? album) }, shuffle: { model.play(detail ?? album, shuffle: true) })
                }
                Section("Tracks") {
                    ForEach(tracks, id: \.id) { track in
                        Button { model.play(detail ?? album, startingAt: track) } label: {
                            AppleMusicItemRow(artwork: track.artwork, title: track.title, subtitle: track.artistName,
                                              unavailable: track.playParameters == nil, symbol: "play.fill")
                        }.buttonStyle(.plain)
                            .disabled(!model.canPlay || track.playParameters == nil || model.changingPlayback)
                            .onAppear { if track.id == tracks.last?.id { Task { await more() } } }
                    }
                    if loading { ProgressView("Loading tracks…") }
                    if let problem { Text(problem); Button("Retry") { Task { if detail == nil { await load() } else { await more() } } } }
                    else if !loading && detail != nil && tracks.isEmpty { Text("No tracks are available for this album.") }
                    if next?.hasNextBatch == true { Button("Load more tracks") { Task { await more() } }.disabled(loading) }
                }
                if let url = album.url { Link("Open album in Apple Music", destination: url) }
            } else { AppleMusicContextEnded() }
        }.navigationTitle(model.contentIsCurrent(epoch) ? album.title : "Apple Music")
            .bluefinBackNavigation().task { await load() }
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
                        enabled: model.canPlay && playlist.playParameters != nil && !model.changingPlayback,
                        play: { model.play(playlist) }, shuffle: { model.play(playlist, shuffle: true) })
                    Text("Playlist track browsing needs a newer system version. You can play or shuffle the complete playlist here.")
                    if let url = playlist.url { Link("Open playlist in Apple Music", destination: url) }
                } else { AppleMusicContextEnded() }
            }.navigationTitle("Playlist").bluefinBackNavigation()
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
    var body: some View {
        List {
            if model.contentIsCurrent(epoch) {
                Section {
                    AppleMusicCollectionHeader(artwork: playlist.artwork, title: playlist.name, subtitle: playlist.curatorName ?? "Playlist",
                        enabled: model.canPlay && playlist.playParameters != nil && !model.changingPlayback,
                        play: { model.play(detail ?? playlist) }, shuffle: { model.play(detail ?? playlist, shuffle: true) })
                    if let description = playlist.standardDescription { Text(description).foregroundStyle(.secondary) }
                }
                Section("Songs") {
                    ForEach(entries, id: \.id) { entry in
                        Button { model.play(detail ?? playlist, startingAt: entry) } label: {
                            AppleMusicItemRow(artwork: entry.artwork, title: entry.title, subtitle: entry.artistName,
                                              unavailable: entry.playParameters == nil, symbol: "play.fill")
                        }.buttonStyle(.plain)
                            .disabled(!model.canPlay || entry.playParameters == nil || model.changingPlayback)
                            .onAppear { if entry.id == entries.last?.id { Task { await more() } } }
                    }
                    if loading { ProgressView("Loading playlist…") }
                    if let problem { Text(problem); Button("Retry") { Task { if detail == nil { await load() } else { await more() } } } }
                    else if !loading && detail != nil && entries.isEmpty { Text("This playlist has no available entries.") }
                    if next?.hasNextBatch == true { Button("Load more songs") { Task { await more() } }.disabled(loading) }
                }
                if let url = playlist.url { Link("Open playlist in Apple Music", destination: url) }
            } else { AppleMusicContextEnded() }
        }.navigationTitle(model.contentIsCurrent(epoch) ? playlist.name : "Apple Music")
            .bluefinBackNavigation().task { await load() }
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
                            AppleMusicSongRow(model: model, song: song, action: { model.play(song, among: Array(songs), continuing: songs) })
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
        }.sheet(isPresented: $model.expanded) { AppleMusicNowPlaying(model: model) }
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
    @State private var visibleQueueEntries = 100

    private var currentSong: MusicKit.Song? {
        if case let .song(song)? = queue.currentEntry?.item { return song }
        return nil
    }
    var body: some View {
        GeometryReader { geometry in
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                HStack {
                    Button("Close") { dismiss() }
                    Spacer()
                    if !typeSize.isAccessibilitySize { Text("Apple Music").font(.headline) }
                    Spacer()
                    Button("Stop") { model.stopPlayback(); dismiss() }
                }
                let layout = NowPlayingLayout(viewport: geometry.size, largeText: typeSize.isAccessibilitySize)
                if layout.wide {
                    HStack(alignment: .top, spacing: 30) {
                        AppleMusicArtwork(artwork: queue.currentEntry?.artwork, size: layout.coverSize)
                        playerControls.frame(maxWidth: 520)
                    }
                } else {
                    AppleMusicArtwork(artwork: queue.currentEntry?.artwork, size: layout.coverSize)
                        .frame(maxWidth: .infinity)
                    playerControls
                }
                if !queue.entries.isEmpty {
                    Text("Apple Music queue").font(.headline)
                    ForEach(Array(queue.entries.prefix(visibleQueueEntries))) { entry in
                        Button { model.playQueued(entry) } label: {
                            HStack {
                                if entry.id == queue.currentEntry?.id { Image(systemName: "speaker.wave.2.fill") }
                                VStack(alignment: .leading) {
                                    Text(entry.title)
                                    if let subtitle = entry.subtitle { Text(subtitle).font(.caption).foregroundStyle(.secondary) }
                                }
                                Spacer()
                            }.contentShape(Rectangle())
                        }.buttonStyle(.plain).disabled(model.changingPlayback)
                    }
                    if queue.entries.count > visibleQueueEntries {
                        Button("Show more of the queue") { visibleQueueEntries += 100 }
                    }
                }
            }.padding(16).frame(maxWidth: 1060).frame(maxWidth: .infinity)
        }
        }
        .background {
            let artwork = queue.currentEntry?.artwork
            let colors = [artwork?.backgroundColor, artwork?.secondaryTextColor].compactMap { $0.map(Color.init(cgColor:)) }
            NowPlayingAtmosphere(colors: colors, playing: state.playbackStatus == .playing)
        }
    }

    private var playerControls: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(queue.currentEntry?.title ?? "Apple Music").font(.title.bold())
            if let subtitle = queue.currentEntry?.subtitle { Text(subtitle).font(.title3).foregroundStyle(.secondary) }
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
            Group {
                if typeSize.isAccessibilitySize {
                    VStack(alignment: .leading, spacing: 16) { shuffleButton; repeatButton }
                } else {
                    HStack { shuffleButton; Spacer(); repeatButton }
                }
            }.disabled(model.changingPlayback)
            if let problem = model.problem { Text(problem).foregroundStyle(.secondary) }
            if model.loadingQueue { ProgressView("Adding more songs to the queue…") }
            else if model.canLoadMoreQueue { Button("Load more songs into the queue") { model.extendQueueIfNeeded(force: true) } }
            #if os(iOS)
            HStack { MusicRoutePicker().frame(width: 44, height: 44); MusicVolumeControl().frame(height: 40) }
            #endif
            if let song = currentSong, let url = song.url { Link("Open this song in Apple Music", destination: url) }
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
