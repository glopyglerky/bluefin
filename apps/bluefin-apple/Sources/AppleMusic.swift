import Foundation
import MusicKit
import Combine

/// An official catalog identifier, never a media stream URL. The current
/// MusicKit storefront and subscription decide whether this item can play.
enum AppleMusicCatalogReference: Equatable {
    case song(String), album(String), playlist(String)

    init?(url: URL) {
        guard url.absoluteString.utf8.count <= 4096,
              let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
              parts.scheme?.lowercased() == "https", parts.host?.lowercased() == "music.apple.com",
              parts.user == nil, parts.password == nil, parts.port == nil, parts.fragment == nil else { return nil }
        var path = parts.path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        guard path.first == "" else { return nil }
        path.removeFirst()
        guard !path.contains("") else { return nil }
        if let first = path.first, first.utf8.count == 2,
           first.utf8.allSatisfy({ (97...122).contains($0) }) { path.removeFirst() }
        guard (2...3).contains(path.count), let kind = path.first, let identifier = path.last else { return nil }
        let songQueries = (parts.queryItems ?? []).filter { $0.name == "i" }
        guard songQueries.count <= 1 else { return nil }
        func numeric(_ value: String) -> Bool {
            (1...20).contains(value.utf8.count) && value.utf8.allSatisfy { (48...57).contains($0) }
                && value.contains(where: { $0 != "0" })
        }
        switch kind {
        case "song":
            guard songQueries.isEmpty, numeric(identifier) else { return nil }
            self = .song(identifier)
        case "album":
            guard numeric(identifier) else { return nil }
            if let song = songQueries.first {
                guard let value = song.value, numeric(value) else { return nil }
                self = .song(value)
            } else { self = .album(identifier) }
        case "playlist":
            guard songQueries.isEmpty, identifier.hasPrefix("pl."),
                  (4...200).contains(identifier.utf8.count),
                  identifier.utf8.allSatisfy({ (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) || $0 == 45 || $0 == 46 }) else { return nil }
            self = .playlist(identifier)
        default: return nil
        }
    }
}

/// Invalidates asynchronous provider work when consent or the Bluefin account changes.
struct AppleMusicLifetime {
    private(set) var account: UUID?
    private(set) var generation = UUID()
    private(set) var enabled = false

    mutating func bind(_ account: UUID?) {
        self.account = account
        invalidate()
    }
    @discardableResult mutating func begin() -> UUID? {
        guard account != nil else { return nil }
        generation = UUID()
        enabled = true
        return generation
    }
    mutating func invalidate() {
        generation = UUID()
        enabled = false
    }
    func accepts(_ generation: UUID, account: UUID?) -> Bool {
        enabled && self.account != nil && self.account == account && self.generation == generation
    }
}

/// Official MusicKit owns authentication tokens, network delivery, DRM and decoding.
/// No provider media URL or credential enters the server, offline library, DSP or mesh.
@MainActor final class AppleMusicConnection: ObservableObject {
    enum Source: String, CaseIterable, Identifiable {
        case catalog = "Apple Music", library = "Your Apple Music library"
        var id: String { rawValue }
    }

    @Published private(set) var connected = false
    @Published private(set) var checking = false
    @Published private(set) var canPlay = false
    @Published private(set) var libraryEnabled = false
    @Published private(set) var permissionDenied = false
    @Published private(set) var loading = false
    @Published private(set) var changingPlayback = false
    @Published private(set) var songs: [MusicKit.Song] = []
    @Published private(set) var hasMore = false
    @Published private(set) var problem: String?
    @Published private(set) var hasPlayback = false
    @Published private(set) var playbackRevision = UUID()
    @Published var expanded = false
    @Published var source = Source.catalog
    @Published var query = ""

    let player = ApplicationMusicPlayer.shared
    private(set) var owner: String?
    private weak var store: LibraryStore?
    private var lifetime = AppleMusicLifetime()
    private var searchGeneration = UUID()
    private var playbackGeneration = UUID()
    private var nextSongs: MusicItemCollection<MusicKit.Song>?
    private var authorization: Task<Void, Never>?
    private var search: Task<Void, Never>?
    private var playbackWork: Task<Void, Never>?
    private var retirement: Task<Void, Never>?
    private var subscription: Task<Void, Never>?
    private var externalPlaybackObserver: AnyCancellable?
    private let pageSize = 25

    init() {
        externalPlaybackObserver = NotificationCenter.default.publisher(
            for: Notification.Name("bluefin.externalPlaybackWillStart")
        ).sink { [weak self] notification in
            guard notification.userInfo?["provider"] as? String != "appleMusic" else { return }
            // These notifications are posted synchronously by MainActor player owners.
            self?.stopPlayback()
        }
    }

    private var preference: String? { owner.map { "bluefin.appleMusic.connected." + $0 } }
    private var currentAccount: UUID? {
        guard let store, !store.preview, !store.signingOut, store.session != nil else { return nil }
        return store.accountContext
    }
    private func current(_ generation: UUID) -> Bool {
        lifetime.accepts(generation, account: currentAccount)
    }

    func bind(to store: LibraryStore) {
        let nextOwner = !store.preview && !store.signingOut ? store.session.map(OfflineLibrary.identity) : nil
        let nextAccount = nextOwner == nil ? nil : store.accountContext
        guard nextOwner != owner || nextAccount != lifetime.account else { return }
        unbind()
        self.store = store
        owner = nextOwner
        lifetime.bind(nextAccount)
        if let preference, UserDefaults.standard.bool(forKey: preference) {
            refreshAccess(requestPermission: false)
        }
    }

    /// Local disconnect. Apple provides system permission revocation in Settings.
    func disconnect() {
        if let preference { UserDefaults.standard.removeObject(forKey: preference) }
        clearAccess()
        source = .catalog
        query = ""
        problem = nil
    }

    func unbind() {
        clearAccess()
        owner = nil
        lifetime.bind(nil)
        store = nil
        source = .catalog
        query = ""
        problem = nil
    }

    private func clearAccess() {
        lifetime.invalidate()
        authorization?.cancel(); authorization = nil
        subscription?.cancel(); subscription = nil
        cancelSearch()
        stopPlayback()
        connected = false; checking = false; canPlay = false; libraryEnabled = false
        permissionDenied = false
    }

    func connect() { refreshAccess(requestPermission: true) }

    func refreshIfConnected() {
        guard connected || (preference.map { UserDefaults.standard.bool(forKey: $0) } ?? false) else { return }
        refreshAccess(requestPermission: false)
    }

    private func refreshAccess(requestPermission: Bool) {
        guard currentAccount != nil, !checking, !changingPlayback else { return }
        cancelSearch()
        authorization?.cancel()
        subscription?.cancel(); subscription = nil
        guard let generation = lifetime.begin() else { return }
        checking = true
        problem = nil
        authorization = Task { [weak self] in
            guard let self else { return }
            defer { if self.current(generation) { self.checking = false; self.authorization = nil } }
            let status = requestPermission ? await MusicAuthorization.request() : MusicAuthorization.currentStatus
            guard self.current(generation), !Task.isCancelled else { return }
            guard status == .authorized else {
                self.connected = false
                self.canPlay = false
                self.permissionDenied = status == .denied || status == .restricted
                self.cancelSearch()
                self.stopPlayback()
                self.problem = status == .restricted
                    ? "Apple Music access is restricted on this device."
                    : status == .denied ? "Allow Bluefin access to Media & Apple Music in system settings, then reconnect."
                    : "Connect Apple Music to authorize this device."
                return
            }
            do {
                let value = try await MusicSubscription.current
                guard self.current(generation), !Task.isCancelled else { return }
                self.connected = true
                self.permissionDenied = false
                self.apply(value)
                if let preference = self.preference { UserDefaults.standard.set(true, forKey: preference) }
                self.observeSubscription(generation: generation)
                if self.songs.isEmpty { self.reload() }
            } catch {
                guard self.current(generation), !Task.isCancelled else { return }
                self.connected = false; self.canPlay = false
                self.cancelSearch()
                self.stopPlayback()
                self.problem = "Apple Music could not verify access. Check this device's Apple Music account and connection, then retry."
            }
        }
    }

    private func apply(_ value: MusicSubscription) {
        canPlay = value.canPlayCatalogContent
        libraryEnabled = value.hasCloudLibraryEnabled
        if !canPlay {
            stopPlayback()
            problem = "An Apple Music subscription that supports playback is required for these songs."
        } else {
            problem = nil
        }
    }

    private func observeSubscription(generation: UUID) {
        subscription = Task { [weak self] in
            for await value in MusicSubscription.subscriptionUpdates {
                guard let self, self.current(generation), !Task.isCancelled else { return }
                guard MusicAuthorization.currentStatus == .authorized else {
                    self.clearAccess()
                    self.problem = "Apple Music permission changed. Reconnect to continue."
                    return
                }
                self.apply(value)
            }
        }
    }

    func cancelSearch() {
        searchGeneration = UUID()
        search?.cancel(); search = nil
        songs = []; nextSongs = nil; hasMore = false; loading = false
    }

    func reload() {
        cancelSearch()
        guard connected, MusicAuthorization.currentStatus == .authorized else { return }
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard term.utf8.count <= 512 else { problem = "Use a shorter search."; return }
        if source == .catalog && term.isEmpty { return }
        let generation = lifetime.generation, queryID = searchGeneration, selectedSource = source
        loading = true
        problem = nil
        search = Task { [weak self] in
            guard let self else { return }
            defer { if self.current(generation), self.searchGeneration == queryID { self.loading = false; self.search = nil } }
            do {
                let collection: MusicItemCollection<MusicKit.Song>
                if selectedSource == .catalog {
                    var request = MusicCatalogSearchRequest(term: term, types: [MusicKit.Song.self])
                    request.limit = self.pageSize
                    collection = try await request.response().songs
                } else if #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) {
                    var request = MusicLibraryRequest<MusicKit.Song>()
                    request.limit = self.pageSize
                    if !term.isEmpty { request.filter(text: term) }
                    collection = try await request.response().items
                } else {
                    throw BluefinError.message("Your Apple Music library needs iOS or tvOS 16 or later. Catalog search is available on this device.")
                }
                guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                self.accept(collection, append: false)
            } catch {
                guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                if #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) {
                    self.problem = "Apple Music could not load these songs. Check your connection and retry."
                } else {
                    self.problem = selectedSource == .library
                        ? "Your Apple Music library needs a newer system version. You can search the Apple Music catalog."
                        : "Apple Music could not load these songs. Try again."
                }
            }
        }
    }

    func loadMore(after song: MusicKit.Song) {
        guard song.id == songs.last?.id, hasMore, !loading, let collection = nextSongs,
              connected, MusicAuthorization.currentStatus == .authorized else { return }
        let generation = lifetime.generation, queryID = searchGeneration
        loading = true
        search = Task { [weak self] in
            guard let self else { return }
            defer { if self.current(generation), self.searchGeneration == queryID { self.loading = false; self.search = nil } }
            do {
                let next = try await collection.nextBatch(limit: self.pageSize)
                guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                if let next { self.accept(next, append: true) }
                else { self.nextSongs = nil; self.hasMore = false }
            } catch {
                guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                self.problem = "More Apple Music songs could not load. Try again."
            }
        }
    }

    private func accept(_ collection: MusicItemCollection<MusicKit.Song>, append: Bool) {
        var seen = Set((append ? songs : []).map(\.id))
        let added = collection.filter { seen.insert($0.id).inserted }
        songs = (append ? songs : []) + added
        nextSongs = collection
        hasMore = collection.hasNextBatch && !collection.isEmpty
    }

    private func playbackAccess(_ generation: UUID) async throws {
        guard current(generation), connected, MusicAuthorization.currentStatus == .authorized else {
            throw CancellationError()
        }
        let value = try await MusicSubscription.current
        guard current(generation), !Task.isCancelled else { throw CancellationError() }
        apply(value)
        guard value.canPlayCatalogContent else {
            throw BluefinError.message("Apple Music playback is not available for this subscription.")
        }
    }

    func play(_ song: MusicKit.Song) {
        guard song.playParameters != nil else { return }
        startPlayback { ApplicationMusicPlayer.Queue(for: [song]) }
    }

    func playCatalogURL(_ url: URL, canOpen: @escaping @MainActor () -> Bool = { true }) {
        guard canOpen(), let reference = AppleMusicCatalogReference(url: url) else {
            problem = "This Apple Music offer is no longer available."
            return
        }
        startPlayback(canOpen: canOpen) {
            switch reference {
            case .song(let id):
                let request = MusicCatalogResourceRequest<MusicKit.Song>(matching: \.id, equalTo: MusicItemID(id))
                guard let item = try await request.response().items.first, item.playParameters != nil else {
                    throw BluefinError.message("This song is not available in your Apple Music storefront.")
                }
                return ApplicationMusicPlayer.Queue(for: [item])
            case .album(let id):
                let request = MusicCatalogResourceRequest<MusicKit.Album>(matching: \.id, equalTo: MusicItemID(id))
                guard let item = try await request.response().items.first, item.playParameters != nil else {
                    throw BluefinError.message("This album is not available in your Apple Music storefront.")
                }
                return ApplicationMusicPlayer.Queue(for: [item])
            case .playlist(let id):
                let request = MusicCatalogResourceRequest<MusicKit.Playlist>(matching: \.id, equalTo: MusicItemID(id))
                guard let item = try await request.response().items.first, item.playParameters != nil else {
                    throw BluefinError.message("This playlist is not available in your Apple Music storefront.")
                }
                return ApplicationMusicPlayer.Queue(for: [item])
            }
        }
    }

    private func startPlayback(canOpen: @escaping @MainActor () -> Bool = { true },
                               queue: @escaping @MainActor () async throws -> ApplicationMusicPlayer.Queue) {
        guard connected, canPlay, !changingPlayback, let store, canOpen() else { return }
        let generation = lifetime.generation, operation = UUID()
        playbackGeneration = operation
        changingPlayback = true
        problem = nil
        let previous = retirement
        playbackWork = Task { [weak self, weak store] in
            guard let self, let store else { return }
            defer { if self.playbackGeneration == operation { self.changingPlayback = false; self.playbackWork = nil } }
            do {
                await previous?.value
                try Task.checkCancellation()
                try await self.playbackAccess(generation)
                let selection = try await queue()
                try await self.playbackAccess(generation)
                guard self.current(generation), self.playbackGeneration == operation, !Task.isCancelled, canOpen() else { throw CancellationError() }
                try await store.withAppleMusicPlayback {
                    guard self.current(generation), self.playbackGeneration == operation, canOpen() else { throw CancellationError() }
                    self.player.queue = selection
                    self.playbackRevision = UUID()
                    self.hasPlayback = true
                    try await self.player.play()
                    guard self.current(generation), self.playbackGeneration == operation, !Task.isCancelled else {
                        self.player.stop()
                        throw CancellationError()
                    }
                }
            } catch is CancellationError {
                if self.playbackGeneration == operation { self.stopPlayback() }
            } catch {
                guard self.current(generation), self.playbackGeneration == operation else { return }
                self.stopPlayback()
                self.problem = "Apple Music could not play this selection. Check your subscription, region and connection, then try again."
            }
        }
    }

    func add(_ song: MusicKit.Song) {
        guard connected, canPlay, hasPlayback, song.playParameters != nil, !changingPlayback else { return }
        performPlayback { try await self.player.queue.insert(song, position: .tail) }
    }

    func togglePlayback() {
        if player.state.playbackStatus == .playing { player.pause(); return }
        guard hasPlayback, let store else { return }
        performPlayback {
            try await store.withAppleMusicPlayback { try await self.player.play() }
        }
    }

    func skip(forward: Bool) {
        guard hasPlayback else { return }
        performPlayback {
            if forward { try await self.player.skipToNextEntry() }
            else { try await self.player.skipToPreviousEntry() }
        }
    }

    func seek(to seconds: TimeInterval) {
        guard connected, canPlay, hasPlayback, !changingPlayback,
              MusicAuthorization.currentStatus == .authorized, seconds.isFinite else { return }
        player.playbackTime = max(0, seconds)
    }

    private func performPlayback(_ operation: @escaping @MainActor () async throws -> Void) {
        guard !changingPlayback, connected, hasPlayback else { return }
        let generation = lifetime.generation, request = UUID()
        playbackGeneration = request
        changingPlayback = true
        let previous = retirement
        playbackWork = Task { [weak self] in
            guard let self else { return }
            defer { if self.playbackGeneration == request { self.changingPlayback = false; self.playbackWork = nil } }
            do {
                await previous?.value
                try Task.checkCancellation()
                try await self.playbackAccess(generation)
                guard self.playbackGeneration == request else { throw CancellationError() }
                try await operation()
                guard self.current(generation), self.playbackGeneration == request, !Task.isCancelled else {
                    self.player.stop()
                    throw CancellationError()
                }
            } catch is CancellationError {
                if self.playbackGeneration == request { self.stopPlayback() }
            } catch {
                guard self.current(generation), self.playbackGeneration == request else { return }
                self.problem = "Apple Music could not complete the playback action. Check playback before trying again."
            }
        }
    }

    /// Stops immediately, then drains an in-flight official SDK command before
    /// another player is admitted. A late play() result cannot resume old audio.
    @discardableResult func stopPlayback() -> Task<Void, Never>? {
        playbackGeneration = UUID()
        let pending = playbackWork
        pending?.cancel()
        playbackWork = nil
        player.stop()
        player.queue = ApplicationMusicPlayer.Queue(for: [MusicKit.Song]())
        hasPlayback = false
        changingPlayback = false
        expanded = false
        playbackRevision = UUID()
        if let pending {
            let previous = retirement
            retirement = Task { [weak self] in
                await previous?.value
                await pending.value
                guard let self else { return }
                self.player.stop()
                self.player.queue = ApplicationMusicPlayer.Queue(for: [MusicKit.Song]())
            }
        }
        return retirement
    }
}
