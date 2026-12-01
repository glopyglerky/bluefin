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
        .navigationTitle("Live TV")
        .task(id: "\(identity)|\(active)") { await loadIfActive() }
        .onDisappear { model.cancel() }
        .bluefinRefresh { reload = UUID() }
    }

    private var channels: some View {
        List {
            Section {
                #if !os(tvOS)
                MediaNavigationLink(destination: .guide) { Label("Channel guide", systemImage: "rectangle.grid.1x2") }
                #endif
                if store.sports.available {
                    NavigationLink(destination: NativeSportsGuide(sports: store.sports).bluefinBackNavigation()) {
                        Label("Sports", systemImage: "sportscourt")
                    }
                }
            }
            Section {
                Toggle("Favorites", isOn: $favorites)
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
                Artwork(item: channel).frame(width: 96, height: 64).clipShape(RoundedRectangle(cornerRadius: 9))
                VStack(alignment: .leading, spacing: 6) {
                    Text(channel.CurrentProgram?.title ?? channel.title).font(.headline)
                    Text([channel.Number, channel.title].compactMap { $0 }.joined(separator: " · "))
                        .font(.subheadline).foregroundStyle(.secondary)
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
    @State private var programmes: [LiveProgram] = []
    @State private var failure: String?
    private struct Page: Decodable { var Items: [LiveProgram] }
    var body: some View {
        List {
            Section {
                Artwork(item: channel).aspectRatio(16 / 9, contentMode: .fit).clipShape(RoundedRectangle(cornerRadius: 14))
                Text(channel.title).font(.largeTitle.bold())
                Button { Task { await store.play(channel) } } label: { Label("Watch live", systemImage: "play.fill") }
                    .buttonStyle(.borderedProminent).tint(BluefinStyle.primaryFill).foregroundStyle(BluefinStyle.onPrimary).disabled(store.startingPlayback)
            }
            Section("Schedule") {
                ForEach(programmes) { programme in
                    HStack(alignment: .top, spacing: 12) {
                        if let item = programme.artwork {
                            Artwork(item: item, thumbnailWidth: 320)
                                .frame(width: 104, height: 68)
                                .clipShape(RoundedRectangle(cornerRadius: 6))
                        }
                        VStack(alignment: .leading, spacing: 8) {
                            if let start = programme.start, let end = programme.end { Text("\(start.formatted(date: .omitted, time: .shortened)) – \(end.formatted(date: .omitted, time: .shortened))").font(.caption.monospacedDigit()).foregroundStyle(.secondary) }
                            Text(programme.title).font(.headline)
                            if programme.IsSports == true { Label("Sports", systemImage: "sportscourt").font(.caption).foregroundStyle(.secondary) }
                            if let episode = programme.EpisodeTitle { Text(episode).font(.subheadline) }
                            if let overview = programme.Overview { Text(overview).font(.callout).foregroundStyle(.secondary) }
                        }
                    }.padding(.vertical, 8)
                }
                if programmes.isEmpty && failure == nil { Text("No programme information is available.").foregroundStyle(.secondary) }
                if let failure { Text(failure).foregroundStyle(.secondary) }
            }
        }.navigationTitle(channel.title)
        .task(id: "\(store.session?.server ?? "")|\(store.session?.userId ?? "")|\(channel.Id)") {
            guard let session = store.session else { return }
            let identity = OfflineLibrary.identity(session)
            do {
                let page: Page = try await RustBridge.call("livePrograms", session: session, fields: ["channelIds": [channel.Id], "minEndDate": ISO8601DateFormatter().string(from: Date()), "limit": 40])
                try Task.checkCancellation()
                guard store.session.map(OfflineLibrary.identity) == identity else { return }
                programmes = page.Items
            } catch is CancellationError {} catch { if store.session.map(OfflineLibrary.identity) == identity { failure = error.localizedDescription } }
        }
    }
}
