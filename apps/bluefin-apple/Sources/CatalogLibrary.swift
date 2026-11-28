import SwiftUI

/// The Rust bridge returns only exact, typed matches. The next position counts
/// all server candidates, including conflicting rows that were rejected.
struct CatalogLibraryPage: Decodable, Sendable {
    let Items: [MediaItem]
    let NextStartIndex: Int?
}

struct CatalogLibraryRequest: Hashable, Sendable {
    let identity: PublicCatalogIdentity
    let account: UUID
}

@MainActor final class CatalogLibraryModel: ObservableObject {
    typealias Loader = @MainActor (PublicCatalogIdentity, Int, Int) async throws -> CatalogLibraryPage
    @Published private(set) var request: CatalogLibraryRequest?
    @Published private(set) var items: [MediaItem] = []
    @Published private(set) var loading = false
    @Published private(set) var problem: String?
    @Published private(set) var nextStart: Int?
    @Published private(set) var completed = false
    private var generation = UUID()
    private var loader: Loader?
    private var pending: Task<CatalogLibraryPage, Error>?

    func load(request: CatalogLibraryRequest, loader: @escaping Loader) async {
        guard !Task.isCancelled else { return }
        cancel()
        self.request = request
        self.loader = loader
        nextStart = 0
        await loadMore()
    }

    func loadMore() async {
        guard !Task.isCancelled, !loading, let request, let loader, let start = nextStart else { return }
        let current = generation
        loading = true
        problem = nil
        let task = Task { try await loader(request.identity, start, MediaPageWindow.pageSize) }
        pending = task
        defer {
            if generation == current { loading = false; pending = nil }
        }
        do {
            let page = try await withTaskCancellationHandler {
                try await task.value
            } onCancel: { task.cancel() }
            try Task.checkCancellation()
            guard generation == current, self.request == request else { return }
            guard page.Items.count <= MediaPageWindow.pageSize,
                  page.NextStartIndex.map({ $0 > start && $0 <= 1_000_000 }) ?? true else {
                throw BluefinError.message("The server returned an invalid library lookup page.")
            }
            for item in page.Items where !items.contains(where: { MediaItem.matchesID($0.Id, item.Id) }) {
                items.append(item)
            }
            nextStart = page.NextStartIndex
            completed = true
        } catch is CancellationError {} catch {
            guard generation == current, self.request == request, !Task.isCancelled else { return }
            problem = error.localizedDescription
        }
    }

    /// Called before publishing enriched detail identities, as well as on
    /// navigation/account changes. Old buttons and late responses lose authority.
    func cancel() {
        generation = UUID()
        pending?.cancel()
        pending = nil
        request = nil
        loader = nil
        items = []
        nextStart = nil
        loading = false
        problem = nil
        completed = false
    }

    func canActivate(_ item: MediaItem, for request: CatalogLibraryRequest) -> Bool {
        self.request == request && items.contains(item)
    }
}

struct CatalogLibrarySection: View {
    let identity: PublicCatalogIdentity
    @ObservedObject var model: CatalogLibraryModel
    @EnvironmentObject private var store: LibraryStore
    private var request: CatalogLibraryRequest { .init(identity: identity, account: store.accountContext) }
    private var supported: Bool { ["movie", "series", "recording", "artist", "release", "releaseGroup"].contains(identity.kind) }

    var body: some View {
        Group {
            if supported, store.session != nil, !store.preview {
                Section("In your library") {
                    if model.request == request {
                        ForEach(model.items) { media in
                            libraryAction(media)
                        }
                        if let problem = model.problem {
                            Text(problem).foregroundStyle(.secondary)
                            Button("Retry library lookup") { Task { await model.loadMore() } }
                        } else if model.loading {
                            ProgressView("Checking your library")
                        } else if model.nextStart != nil {
                            Button("Show more library matches") { Task { await model.loadMore() } }
                        } else if model.completed && model.items.isEmpty {
                            Text("No matching copy in your library.").foregroundStyle(.secondary)
                        }
                    } else {
                        ProgressView("Checking your library")
                    }
                }
            }
        }
        .task(id: request) {
            guard supported, store.session != nil, !store.preview else { model.cancel(); return }
            await model.load(request: request) { identity, start, limit in
                try await store.catalogMatches(identity: identity, start: start, limit: limit)
            }
        }
        .onDisappear { model.cancel() }
    }

    @ViewBuilder private func libraryAction(_ media: MediaItem) -> some View {
        let current = request
        if media.Type == "Movie" || media.Type == "Audio" {
            Button {
                guard store.accountContext == current.account, model.canActivate(media, for: current) else { return }
                Task {
                    guard store.accountContext == current.account, model.canActivate(media, for: current) else { return }
                    await store.play(media)
                }
            } label: {
                actionLabel(media, title: media.resumeTicks > 0 ? "Resume in Bluefin" : "Play in Bluefin", icon: "play.fill")
            }
        } else if media.Type == "Series" {
            MediaNavigationLink(destination: .detail(media)) {
                actionLabel(media, title: "Browse episodes in Bluefin", icon: "tv")
            }
            .disabled(!model.canActivate(media, for: current))
        } else if media.Type == "MusicAlbum" {
            MediaNavigationLink(destination: .musicCollection(media, type: "Audio")) {
                actionLabel(media, title: "Open album in Bluefin", icon: "square.stack")
            }
            .disabled(!model.canActivate(media, for: current))
        } else if media.Type == "MusicArtist" {
            MediaNavigationLink(destination: .musicCollection(media, type: "MusicAlbum")) {
                actionLabel(media, title: "Open artist in Bluefin", icon: "music.mic")
            }
            .disabled(!model.canActivate(media, for: current))
        }
    }

    private func actionLabel(_ media: MediaItem, title: String, icon: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Label(title, systemImage: icon)
            Text([media.title, media.subtitle].filter { !$0.isEmpty }.joined(separator: " · "))
                .font(.caption).foregroundStyle(.secondary)
        }
    }
}
