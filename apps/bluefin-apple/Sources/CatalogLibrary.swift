import SwiftUI

/// The Rust bridge returns only exact, typed matches. The next position counts
/// all server candidates, including conflicting rows that were rejected.
struct CatalogLibraryPage: Decodable, Sendable {
    let Items: [MediaItem]
    let NextStartIndex: Int?
}

/// The public-title producer omits catalogIdentity for unavailable enrichment,
/// but sends explicit null when available claims cannot establish one identity.
/// Preserve that distinction in both the initial result and later enrichment.
struct CatalogLibraryTitleEvidence: Decodable, Sendable {
    struct Initial: Decodable, Sendable {
        let catalogIdentity: PublicCatalogIdentity?
        let imdbID: String?
        let identityWasSupplied: Bool
        private enum CodingKeys: String, CodingKey { case catalogIdentity, imdbId }

        init(verifiedIMDbID: String) {
            catalogIdentity = nil
            imdbID = verifiedIMDbID
            identityWasSupplied = false
        }

        init(from decoder: Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            identityWasSupplied = values.contains(.catalogIdentity)
            catalogIdentity = try values.decodeIfPresent(PublicCatalogIdentity.self, forKey: .catalogIdentity)
            imdbID = try values.decodeIfPresent(String.self, forKey: .imdbId)
        }

        func libraryIdentity(kind: String) -> PublicCatalogIdentity? {
            guard !identityWasSupplied || catalogIdentity != nil else { return nil }
            return CatalogLibraryTitleEvidence.normalized(kind: kind, identity: catalogIdentity,
                imdbIDs: imdbID.map { [$0] } ?? [])
        }
    }

    let catalogIdentity: PublicCatalogIdentity?
    let imdbIds: [String]
    let identityWasSupplied: Bool
    private enum CodingKeys: String, CodingKey { case catalogIdentity, imdbIds }

    init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        identityWasSupplied = values.contains(.catalogIdentity)
        catalogIdentity = try values.decodeIfPresent(PublicCatalogIdentity.self, forKey: .catalogIdentity)
        imdbIds = try values.decode([String].self, forKey: .imdbIds)
    }

    func libraryIdentity(kind: String, initial: Initial) -> PublicCatalogIdentity? {
        let initialIdentity = initial.libraryIdentity(kind: kind)
        // Later metadata cannot rehabilitate an explicit refusal or discard any
        // verified namespace supplied by the search result.
        guard (!initial.identityWasSupplied && initial.imdbID == nil) || initialIdentity != nil else { return nil }
        if !identityWasSupplied {
            // This is the exact partial-source response shape. Unexpected
            // identity evidence must not be silently discarded as unavailable.
            return imdbIds.isEmpty ? initialIdentity : nil
        }
        guard let identity = catalogIdentity else { return nil }
        return Self.normalized(kind: kind, identity: identity, imdbIDs: imdbIds,
                               constraints: initialIdentity?.ids ?? [])
    }

    private static func normalized(kind: String, identity: PublicCatalogIdentity?,
                                   imdbIDs: [String], constraints: [PublicCatalogIdentity.Entry] = []) -> PublicCatalogIdentity? {
        guard ["movie", "series"].contains(kind), imdbIDs.count <= 12 else { return nil }
        if let identity {
            guard identity.kind == kind, !identity.ids.isEmpty, identity.ids.count <= 12,
                  identity.ids.contains(where: { ["tmdb", "imdb"].contains($0.source.lowercased()) }) else { return nil }
        }
        let entries = (identity?.ids ?? []) + constraints + imdbIDs.map { PublicCatalogIdentity.Entry(source: "imdb", id: $0) }
        var known: [String: String] = [:]
        for entry in entries {
            let source = entry.source.lowercased()
            guard ["tmdb", "imdb"].contains(source) else { continue }
            let candidate = PublicCatalogIdentity(kind: kind, ids: [entry])
            guard let value = candidate.uniqueID(source: source),
                  known[source] == nil || known[source] == value else { return nil }
            known[source] = value
        }
        guard !known.isEmpty else { return nil }
        return .init(kind: kind, ids: ["tmdb", "imdb"].compactMap { source in
            known[source].map { .init(source: source, id: $0) }
        })
    }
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
    private var lookupEnabled: Bool { supported && store.canBrowseLibrary && !store.preview }

    var body: some View {
        Group {
            if lookupEnabled {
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
        .task(id: lookupEnabled ? request : nil) {
            guard lookupEnabled else { model.cancel(); return }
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
                guard lookupEnabled, store.accountContext == current.account, model.canActivate(media, for: current) else { return }
                Task {
                    guard lookupEnabled, store.accountContext == current.account, model.canActivate(media, for: current) else { return }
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
