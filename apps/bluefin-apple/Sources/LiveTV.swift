import SwiftUI

struct LiveTVView: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.bluefinCategoryIsActive) private var active
    @StateObject private var model = PagedMediaModel()
    @State private var favorites = false
    @State private var reload = UUID()
    @State private var loadedIdentity: String?
    @State private var visibleIndices = Set<Int>()

    private var identity: String {
        "\(store.accountContext)|\(store.session.map(OfflineLibrary.identity) ?? "")|\(favorites)|\(reload)"
    }

    var body: some View {
        Group {
            if store.preview || store.session == nil {
                LibraryConnectionPrompt(title: "Live TV",
                    message: "Connect a library with Live TV to browse its channels and program guide.")
            } else {
                channels
            }
        }
        .bluefinScreenSurface()
        .navigationTitle("Channels")
        .task(id: "\(identity)|\(active)") { await loadIfActive() }
        .onDisappear { model.cancel() }
        .bluefinRefresh { reload = UUID() }
    }

    private var channels: some View {
        List {
            Section {
                HStack(spacing: 16) {
                    MediaNavigationLink(destination: .guide) {
                        Label("Guide", systemImage: "rectangle.grid.1x2")
                    }.accessibilityIdentifier("libraryChannelGuide")
                    Spacer(minLength: 12)
                    Button { favorites.toggle() } label: {
                        Label(favorites ? "Favorites" : "All channels",
                              systemImage: favorites ? "star.fill" : "star")
                    }
                    .accessibilityLabel(favorites ? "Show all channels" : "Show favorite channels")
                    .accessibilityIdentifier("libraryChannelFavorites")
                }
                #if os(tvOS)
                .buttonStyle(.bordered)
                .focusSection()
                #else
                .buttonStyle(.borderless)
                #endif
                if store.sports.available {
                    NavigationLink(destination: NativeSportsGuide(sports: store.sports).bluefinBackNavigation()) {
                        Label("Sports", systemImage: "sportscourt")
                    }
                }
            }
            Section("On now") {
                if loadedIdentity == identity {
                    ForEach(model.window.pages) { page in
                        ForEach(page.range, id: \.self) { index in
                            if !model.window.isDuplicate(at: index) {
                                Group {
                                    if let channel = model.window.item(at: index) {
                                        channelRow(channel)
                                    } else {
                                        MediaLoadingRow(
                                            message: model.failures[page.start] == nil ? "Loading channel" : "This channel could not load.",
                                            retry: model.failures[page.start] == nil ? nil : { model.retry(page.start) }
                                        ).frame(minHeight: 78)
                                    }
                                }
                                .onAppear {
                                    visibleIndices.insert(index)
                                    if active { model.appear(index) }
                                }
                                .onDisappear {
                                    visibleIndices.remove(index)
                                    model.disappear(index)
                                }
                            }
                        }
                    }
                }
            }
            if model.loading || loadedIdentity != identity { ProgressView("Loading channels") }
            ForEach(model.failures.keys.sorted(), id: \.self) { offset in
                if model.window.page(startingAt: offset) == nil {
                    MediaLoadingRow(message: "Live TV could not load from this connection.", retry: { model.retry(offset) })
                }
            }
            if loadedIdentity == identity, !model.loading, model.window.nextIndex == 0, model.failures.isEmpty {
                Text(favorites ? "Your account has no favorite live channels." : "No live channels are available to this account.")
                    .foregroundStyle(.secondary)
            }
        }
        .id(identity)
        .listStyle(.plain)
    }

    private func channelRow(_ channel: MediaItem) -> some View {
        MediaNavigationLink(destination: .channel(channel)) {
            HStack(spacing: 16) {
                Artwork(item: channel, thumbnailWidth: 160, contentMode: .fit)
                    .frame(width: 80, height: 56)
                VStack(alignment: .leading, spacing: 6) {
                    Text(channel.CurrentProgram?.title ?? channel.title).font(.headline).lineLimit(2)
                    Text([channel.Number, channel.title].compactMap { $0 }.joined(separator: " · "))
                        .font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
                    if let programme = channel.CurrentProgram, let begin = programme.start, let end = programme.end, end > begin {
                        TimelineView(.periodic(from: .now, by: 30)) { timeline in
                            ProgressView(value: min(1, max(0, timeline.date.timeIntervalSince(begin) / end.timeIntervalSince(begin))))
                                .accessibilityLabel("Programme progress")
                        }
                    }
                }
            }.padding(.vertical, 7)
        }
    }

    private func loadIfActive() async {
        guard !Task.isCancelled else { return }
        guard active, !store.preview, store.session != nil else {
            model.cancel()
            return
        }
        let requested = identity
        let favoritesOnly = favorites
        if loadedIdentity != requested { visibleIndices = [] }
        loadedIdentity = requested
        await model.start(identity: requested) { start, limit in
            guard active, identity == requested else { throw CancellationError() }
            var fields: [String: Any] = ["startIndex": start, "limit": limit]
            if favoritesOnly { fields["isFavorite"] = true }
            let page: ItemPage = try await store.authenticated("liveChannels", fields: fields)
            try Task.checkCancellation()
            guard identity == requested else { throw CancellationError() }
            let total = page.TotalRecordCount ?? (start + page.Items.count + (page.Items.count == limit ? 1 : 0))
            return ItemPage(Items: page.Items, TotalRecordCount: total)
        }
        guard !Task.isCancelled, active, identity == requested else { return }
        // Retained tabs keep their rows mounted. Restore their viewport after
        // canceling hidden work so an interrupted near-edge page resumes.
        for index in visibleIndices.sorted() { model.appear(index) }
    }
}

struct NativeSportsGuide: View {
    @ObservedObject var sports: SportsStore
    var body: some View {
        SportsDashboard(sports: sports)
    }
}

struct LiveChannelView: View {
    let channel: MediaItem
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.bluefinCategoryIsActive) private var active
    @State private var programmes: [LiveProgram] = []
    @State private var failure: String?
    @State private var loading = false
    @State private var retry = UUID()
    @State private var generation = UUID()
    @State private var loadedIdentity: String?
    private struct Page: Decodable { var Items: [LiveProgram] }
    private var identity: String {
        "\(store.accountContext)|\(store.session.map(OfflineLibrary.identity) ?? "")|\(channel.Id)|\(retry)"
    }
    var body: some View {
        List {
            Section {
                HStack(spacing: 18) {
                    Artwork(item: channel, thumbnailWidth: 240, contentMode: .fit)
                        .frame(width: 112, height: 80)
                    VStack(alignment: .leading, spacing: 6) {
                        Text(channel.title).font(.title2.bold())
                        if let programme = channel.CurrentProgram {
                            Text(programme.title).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
                        }
                    }
                }.padding(.vertical, 8)
                Button { Task { await store.play(channel) } } label: {
                    Label("Watch live", systemImage: "play.fill")
                }
                .buttonStyle(.borderedProminent).tint(BluefinStyle.primaryFill)
                .foregroundStyle(BluefinStyle.onPrimary).disabled(store.startingPlayback)
            }
            Section("Schedule") {
                if loading { ProgressView("Loading programme schedule") }
                ForEach(programmes) { programme in
                    HStack(alignment: .top, spacing: 12) {
                        if let item = programme.artwork {
                            Artwork(item: item, thumbnailWidth: 320)
                                .frame(width: 104, height: 68)
                                .clipShape(RoundedRectangle(cornerRadius: 6))
                        }
                        VStack(alignment: .leading, spacing: 6) {
                            if let start = programme.start, let end = programme.end {
                                Text("\(start.formatted(date: .omitted, time: .shortened)) – \(end.formatted(date: .omitted, time: .shortened))")
                                    .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                            }
                            Text(programme.title).font(.headline)
                            if programme.IsSports == true {
                                Label("Sports", systemImage: "sportscourt").font(.caption).foregroundStyle(.secondary)
                            }
                            if let episode = programme.EpisodeTitle { Text(episode).font(.subheadline) }
                            if let overview = programme.Overview {
                                Text(overview).font(.callout).foregroundStyle(.secondary)
                            }
                        }
                    }.padding(.vertical, 8)
                }
                if !loading, programmes.isEmpty, failure == nil {
                    Text("This channel has not provided a programme schedule.").foregroundStyle(.secondary)
                }
                if let failure {
                    Text(failure).foregroundStyle(.secondary)
                    Button("Try again") { retry = UUID() }
                }
            }
        }
        .listStyle(.plain)
        .navigationTitle(channel.title)
        .bluefinScreenSurface()
        .bluefinRefresh { retry = UUID() }
        .task(id: "\(identity)|\(active)") {
            let token = UUID()
            generation = token
            loading = false
            let requestedIdentity = identity
            if loadedIdentity != requestedIdentity {
                programmes = LiveProgram.schedule(for: channel, listings: []).filter { ($0.end ?? .distantPast) > Date() }
                failure = nil
            }
            guard active, loadedIdentity != requestedIdentity, let session = store.session else { return }
            let account = OfflineLibrary.identity(session)
            loading = true
            defer { if generation == token { loading = false } }
            do {
                let page: Page = try await RustBridge.call("livePrograms", session: session, fields: [
                    "channelIds": [channel.Id], "minEndDate": Date().ISO8601Format(), "limit": 40
                ])
                try Task.checkCancellation()
                guard generation == token, identity == requestedIdentity,
                      store.session.map(OfflineLibrary.identity) == account else { return }
                let listings = page.Items.filter { $0.ChannelId.map { MediaItem.matchesID($0, channel.Id) } ?? true }
                programmes = LiveProgram.schedule(for: channel, listings: listings).filter { ($0.end ?? .distantPast) > Date() }
                loadedIdentity = requestedIdentity
            } catch is CancellationError {
            } catch {
                if generation == token, identity == requestedIdentity,
                   store.session.map(OfflineLibrary.identity) == account {
                    failure = "The programme schedule could not load."
                }
            }
        }
    }
}
