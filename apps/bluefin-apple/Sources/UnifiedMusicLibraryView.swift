import SwiftUI
import MusicKit

private enum UnifiedMusicSection: String, CaseIterable, Identifiable {
    case songs = "Songs", albums = "Albums", artists = "Artists", playlists = "Playlists"
    var id: String { rawValue }
    var kind: String { switch self { case .songs: return "track"; case .albums: return "album"; case .artists: return "artist"; case .playlists: return "playlist" } }
}

struct UnifiedMusicLibraryView: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var model = UnifiedMusicLibraryModel.shared
    @StateObject private var assistance = LocalAssistanceModel()
    @Binding var query: String
    @State private var section = UnifiedMusicSection.songs
    @State private var lastIntentQuery: String?
    @State private var literalQuery: String?
    @State private var boundAccount: UUID?

    var body: some View {
        List {
            #if !os(tvOS)
            if !store.signedIn && query.isEmpty {
                Section("On this device") {
                    Button { store.deviceMusicVisible = true } label: {
                        Label("Import or play audio from Files", systemImage: "music.note.house")
                    }
                    .accessibilityIdentifier("musicHubDeviceMusic")
                }
            }
            #endif
            Section {
                if query.isEmpty {
                    Picker("Browse your music", selection: $section) {
                        ForEach(UnifiedMusicSection.allCases) { Text($0.rawValue).tag($0) }
                    }.pickerStyle(.segmented)
                    if model.loading && model.items.isEmpty {
                        ProgressView("Loading your music")
                    }
                } else {
                    Text("\(model.total) \(model.total == 1 ? "result" : "results") in your loaded libraries")
                        .font(.subheadline).foregroundStyle(.secondary)
                }
            }
            if query.isEmpty, model.personalize, !model.recommendations.isEmpty {
                Section("For You") {
                    ForEach(model.recommendations) { entity in
                        NavigationLink(destination: UnifiedMusicEntityView(model: model, entity: entity)) {
                            VStack(alignment: .leading, spacing: 4) {
                                UnifiedMusicRow(model: model, entity: entity)
                                if let reason = model.recommendationReasons[entity.id] {
                                    Text(reason).font(.caption).foregroundStyle(.secondary)
                                }
                            }
                        }
                    }
                }
            }
            if let intent = model.appliedIntent, !query.isEmpty {
                Section {
                    Text("Searching for \(intent.summary)").font(.subheadline)
                    Button("Search literal words") {
                        literalQuery = query
                        assistance.cancel()
                        Task { await model.search(query, kind: section.kind) }
                    }
                }
            }
            if assistance.busy {
                Section {
                    HStack {
                        ProgressView("Understanding your search on this device")
                        Button("Cancel") { assistance.cancel(); literalQuery = query }
                    }
                    Text("Your local search results stay available.").font(.footnote).foregroundStyle(.secondary)
                }
            }
            Section(query.isEmpty ? section.rawValue : "Results") {
                ForEach(model.items) { entity in
                    NavigationLink(destination: UnifiedMusicEntityView(model: model, entity: entity)) {
                        UnifiedMusicRow(model: model, entity: entity)
                    }
                    .onAppear { Task { await model.loadMore(after: entity) } }
                }
                if model.searching { ProgressView("Searching your music") }
                if model.items.isEmpty && !model.searching {
                    if model.loading { Text("Your music is loading.").foregroundStyle(.secondary) }
                    else if model.counts.tracks + model.counts.albums + model.counts.artists + model.counts.playlists == 0 {
                        Text(store.signedIn
                            ? "Choose a music service to add its artists, albums, songs and playlists."
                            : "Your imported audio and music services appear here.")
                            .foregroundStyle(.secondary)
                        NavigationLink(destination: MusicServicesView()) { Label("Connect music", systemImage: "plus.circle") }
                    } else {
                        Text(query.isEmpty ? "No \(section.rawValue.lowercased()) have loaded from your connected libraries." : "No matching music in the loaded library. Try another name or refresh.")
                            .foregroundStyle(.secondary)
                    }
                }
                if model.hasMore {
                    Button("Load more") { if let last = model.items.last { Task { await model.loadMore(after: last) } } }
                        .disabled(model.searching)
                }
            }
            if query.isEmpty {
                Section("Music sources") {
                    if store.signedIn {
                        NavigationLink(destination: MusicLibraryView()) { Label("Connected library", systemImage: "externaldrive") }
                    }
                    NavigationLink(destination: AppleMusicView(preferredSource: .library)) {
                        Label("Apple Music Library", systemImage: "music.note")
                    }
                    if store.signedIn {
                        NavigationLink(destination: DownloadsView(offline: store.offline)) {
                            Label("Downloads", systemImage: "arrow.down.circle")
                        }
                    }
                }
                Section {
                    Button { model.refresh() } label: {
                        Label("Refresh music", systemImage: "arrow.clockwise")
                    }.disabled(model.loading)
                    NavigationLink(destination: UnifiedMusicPreferencesView(model: model)) {
                        Label("Music privacy", systemImage: "hand.raised")
                    }
                }
            }
            if !model.notices.isEmpty {
                Section("Library status") {
                    ForEach(Array(model.notices.enumerated()), id: \.offset) { _, notice in Text(notice).font(.footnote).foregroundStyle(.secondary) }
                }
            }
            if let problem = model.problem {
                Section { Text(problem).foregroundStyle(.secondary); Button("Refresh library") { model.refresh() }.disabled(model.loading) }
            }
            if let message = assistance.message, !query.isEmpty { Section { Text(message).font(.footnote).foregroundStyle(.secondary) } }
        }
        .bluefinScreenSurface()
        .task(id: store.accountContext) {
            if boundAccount != store.accountContext {
                assistance.cancel(); lastIntentQuery = nil; literalQuery = nil
                boundAccount = store.accountContext
            }
            model.bind(to: store)
            #if !os(tvOS)
            if store.deviceMusic.catalog == nil { store.deviceMusic.refresh() }
            #endif
        }
        .task(id: query + "\u{0}" + section.kind + "\u{0}" + (model.revision ?? "")) {
            await model.search(query, kind: section.kind, intent: lastIntentQuery == query ? model.appliedIntent : nil)
            guard !Task.isCancelled, model.needsInterpretation, model.understandQueries,
                  LocalAssistanceAvailability.isAvailable, !query.isEmpty, query.utf8.count <= 1024,
                  lastIntentQuery != query, literalQuery != query else { return }
            lastIntentQuery = query
            let requested = query, epoch = store.accountContext
            assistance.start(input: LocalAssistanceInput.musicIntent(query: requested), context: epoch,
                isCurrent: { store.accountContext == epoch && query == requested && model.understandQueries && scenePhase == .active })
        }
        .onChange(of: assistance.result?.music_intent) { intent in
            guard let intent, lastIntentQuery == query, literalQuery != query, model.understandQueries else { return }
            Task { await model.search(query, kind: section.kind, intent: intent) }
        }
        .onChange(of: query) { _ in assistance.cancel(); lastIntentQuery = nil; literalQuery = nil }
        .onChange(of: model.understandQueries) { enabled in if !enabled { assistance.cancel() } }
        .onChange(of: store.signingOut) { signingOut in if signingOut { assistance.cancel(); model.retire() } }
        .onChange(of: scenePhase) {
            if $0 != .active { assistance.cancel() }
            if $0 == .background { model.pauseRefresh() }
            if $0 == .active { model.bind(to: store); model.resumeRefresh(); store.appleMusic.refreshIfConnected() }
        }
        .onDisappear { assistance.cancel() }
    }
}

private struct UnifiedMusicPreferencesView: View {
    @ObservedObject var model: UnifiedMusicLibraryModel
    var body: some View {
        List {
            Section {
                Toggle("Suggestions from my selections", isOn: Binding(get: { model.personalize }, set: { model.setPersonalize($0) }))
                Text("Uses the music you choose here and observed library favorites. Selection counts stay in this device's private storage. Turning this off clears that history.")
                    .font(.footnote).foregroundStyle(.secondary)
            } header: { Text("Personalization") }
            Section {
                if LocalAssistanceAvailability.isAvailable {
                    Toggle("Understand music requests on this device", isOn: Binding(get: { model.understandQueries }, set: { model.setUnderstandQueries($0) }))
                    Text("Local search runs first. For a descriptive request, Apple's on-device model can suggest search filters using only the words you type. Your libraries, service metadata and selection history are never sent to the model.")
                        .font(.footnote).foregroundStyle(.secondary)
                } else {
                    Text("On-device search understanding is unavailable on this device. Library search and local suggestions still work.")
                        .foregroundStyle(.secondary)
                }
            } header: { Text("Search") }
            Section {
                Text("These options start off. No remote model, paid fallback or shared listening profile is used.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }.navigationTitle("Music Privacy")
    }
}

private struct UnifiedMusicRow: View {
    @ObservedObject var model: UnifiedMusicLibraryModel
    let entity: UnifiedMusicEntity
    var body: some View {
        HStack(spacing: 14) {
            UnifiedMusicArtwork(model: model, entity: entity)
                .frame(width: 54, height: 54)
                .clipShape(RoundedRectangle(cornerRadius: entity.kind == "artist" ? 27 : 8))
            VStack(alignment: .leading, spacing: 4) {
                Text(entity.title).font(.body.weight(.medium)).foregroundStyle(.primary)
                if !entity.artists.isEmpty { Text(entity.artists.joined(separator: ", ")).font(.subheadline).foregroundStyle(.secondary).lineLimit(2) }
                if let variant = entity.variant, !variant.isEmpty { Text(variant).font(.caption).foregroundStyle(.secondary) }
                Text(Array(Set(entity.sources.map(\.label))).sorted().joined(separator: " · "))
                    .font(.caption).foregroundStyle(.secondary)
                if !entity.available { Text("Currently unavailable").font(.caption).foregroundStyle(.secondary) }
            }
        }.padding(.vertical, 5).frame(minHeight: 64).accessibilityElement(children: .combine)
    }
}

private struct UnifiedMusicArtwork: View {
    @ObservedObject var model: UnifiedMusicLibraryModel
    let entity: UnifiedMusicEntity
    var dimension = 160
    private var artworkActions: [UnifiedMusicAction] {
        entity.sources.compactMap { model.action(for: $0, kind: entity.kind) }
    }
    private var officialArtwork: MusicKit.Artwork? {
        artworkActions.lazy.compactMap { action in
            switch action {
            case .song(let value): return value.artwork
            case .album(let value): return value.artwork
            case .artist(let value): return value.artwork
            case .playlist(let value): return value.artwork
            default: return nil
            }
        }.first
    }
    @ViewBuilder var body: some View {
        if let officialArtwork {
            UnifiedMusicOfficialArtwork(artwork: officialArtwork)
        } else if let item = artworkActions.lazy.compactMap({ action -> MediaItem? in
            if case .library(let item) = action { return item }
            return nil
        }).first {
            Artwork(item: item, thumbnailWidth: dimension)
        } else {
            RoundedRectangle(cornerRadius: 8).fill(.secondary.opacity(0.12))
                .overlay(Image(systemName: entity.kind == "artist" ? "person.2" : "music.note").foregroundStyle(.secondary))
        }
    }
}
private struct UnifiedMusicOfficialArtwork: View {
    let artwork: MusicKit.Artwork
    var body: some View {
        GeometryReader { proxy in
            ArtworkImage(artwork, width: proxy.size.width, height: proxy.size.height)
        }.clipped()
    }
}

private struct UnifiedMusicEntityView: View {
    @ObservedObject var model: UnifiedMusicLibraryModel
    let entity: UnifiedMusicEntity
    @EnvironmentObject private var store: LibraryStore
    @State private var selectedCollection: UnifiedMusicSource?

    var body: some View {
        List {
            Section {
                HStack(spacing: 18) {
                    UnifiedMusicArtwork(model: model, entity: entity, dimension: 320)
                        .frame(width: 104, height: 104).clipShape(RoundedRectangle(cornerRadius: entity.kind == "artist" ? 52 : 12))
                    VStack(alignment: .leading, spacing: 6) {
                        Text(entity.title).font(.title2.bold())
                        if !entity.artists.isEmpty { Text(entity.artists.joined(separator: ", ")).foregroundStyle(.secondary) }
                        if let year = entity.year { Text(String(year)).font(.subheadline).foregroundStyle(.secondary) }
                        if let variant = entity.variant { Text(variant).font(.subheadline).foregroundStyle(.secondary) }
                    }
                }.padding(.vertical, 10)
            }
            Section(entity.sources.count == 1 ? "In your library" : "Choose a source") {
                ForEach(entity.sources, id: \.self) { source in
                    if let action = model.action(for: source, kind: entity.kind) {
                        sourceRow(source, action: action)
                    } else {
                        Text("\(source.label) is no longer connected.").foregroundStyle(.secondary)
                    }
                }
            }
            if entity.sources.count > 1 {
                Section { Text("These sources share verified recording or catalog identity. Different editions remain separate when their metadata conflicts.").font(.footnote).foregroundStyle(.secondary) }
            }
        }
        .bluefinScreenSurface()
        .navigationTitle(entity.title)
        .bluefinBackNavigation()
    }

    // A navigation activation also covers remote and keyboard selection on older systems.
    private func collectionSelection(_ source: UnifiedMusicSource) -> Binding<Bool> {
        Binding(get: { selectedCollection == source }, set: { active in
            if active {
                guard selectedCollection != source else { return }
                selectedCollection = source
                model.recordSelection(entity)
            } else if selectedCollection == source {
                selectedCollection = nil
            }
        })
    }

    @ViewBuilder private func sourceRow(_ source: UnifiedMusicSource, action: UnifiedMusicAction) -> some View {
        switch action {
        case .song(let song):
            Button { model.play(entity, source: source) } label: { Label("Play from \(source.label)", systemImage: "play.fill") }
                .disabled(song.playParameters == nil || !store.appleMusic.canPlay(from: .library) || store.startingPlayback)
        case .device:
            Button { model.play(entity, source: source) } label: { Label("Play from \(source.label)", systemImage: "play.fill") }
                .disabled(store.startingPlayback)
        case .album, .artist, .playlist:
            NavigationLink(destination: AppleMusicUnifiedDestination(model: store.appleMusic, item: action, epoch: store.appleMusic.contentEpoch),
                           isActive: collectionSelection(source)) {
                Label(source.label, systemImage: "music.note")
            }
        case .library(let item):
            if item.Type == "Audio" {
                Button { model.play(entity, source: source) } label: { Label("Play from your library", systemImage: "play.fill") }
                    .disabled(store.startingPlayback)
            } else {
                NavigationLink(destination: MusicCollection(title: item.title, type: item.Type == "MusicArtist" ? "MusicAlbum" : "Audio", parent: item),
                               isActive: collectionSelection(source)) {
                    Label("Your library", systemImage: "music.note.house")
                }
            }
        }
    }
}
