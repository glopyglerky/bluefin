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
        case library = "Your Library", catalog = "Apple Music"
        var id: String { rawValue }
    }

    enum Kind: String, CaseIterable, Identifiable {
        case playlists = "Playlists", artists = "Artists", albums = "Albums", songs = "Songs"
        var id: String { rawValue }
        var symbol: String {
            switch self {
            case .playlists: return "music.note.list"
            case .artists: return "person.2"
            case .albums: return "square.stack"
            case .songs: return "music.note"
            }
        }
    }

    @Published private(set) var connected = false
    @Published private(set) var permissionGranted = false
    @Published private(set) var accessProblem: String?
    @Published private(set) var contentEpoch = UUID()
    @Published private(set) var loaded = false
    @Published private(set) var albums: [MusicKit.Album] = []
    @Published private(set) var artists: [MusicKit.Artist] = []
    @Published private(set) var playlists: [MusicKit.Playlist] = []
    @Published private(set) var loadingQueue = false
    @Published private(set) var categoryProblems: [Kind: String] = [:]
    @Published private(set) var loadingKinds = Set<Kind>()
    @Published private(set) var checking = false
    @Published private(set) var canPlay = false
    @Published private(set) var subscriptionChecked = false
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
    @Published var source = Source.library
    @Published var query = ""

    let player = ApplicationMusicPlayer.shared
    private(set) var owner: String?
    private weak var store: LibraryStore?
    private var lifetime = AppleMusicLifetime()
    private var searchGeneration = UUID()
    private var requestedSearchKey: String?
    private var paginationFailures = Set<Kind>()
    private var playbackGeneration = UUID()
    private var nextSongs: MusicItemCollection<MusicKit.Song>?
    private var nextAlbums: MusicItemCollection<MusicKit.Album>?
    private var nextArtists: MusicItemCollection<MusicKit.Artist>?
    private var nextPlaylists: MusicItemCollection<MusicKit.Playlist>?
    private var queueContinuation: MusicItemCollection<MusicKit.Song>?
    private var queuedSongIDs = Set<MusicItemID>()
    private var queueLoading: Task<Void, Never>?
    private var queueObserver: AnyCancellable?
    private var authorization: Task<Void, Never>?
    private var search: Task<Void, Never>?
    private var playbackWork: Task<Void, Never>?
    private var retirement: Task<Void, Never>?
    private var subscription: Task<Void, Never>?
    private var externalPlaybackObserver: AnyCancellable?
    private let pageSize = 50

    init() {
        externalPlaybackObserver = NotificationCenter.default.publisher(
            for: Notification.Name("bluefin.externalPlaybackWillStart")
        ).sink { [weak self] notification in
            guard notification.userInfo?["provider"] as? String != "appleMusic" else { return }
            // These notifications are posted synchronously by MainActor player owners.
            self?.stopPlayback()
        }
        queueObserver = player.queue.objectWillChange.sink { [weak self] in
            Task { @MainActor in self?.extendQueueIfNeeded() }
        }
    }

    private var preference: String? { owner.map { "bluefin.appleMusic.connected." + $0 } }
    private var currentAccount: UUID? {
        guard let store, !store.preview, !store.signingOut else { return nil }
        return store.accountContext
    }
    private func current(_ generation: UUID) -> Bool {
        lifetime.accepts(generation, account: currentAccount)
    }

    func bind(to store: LibraryStore) {
        // Native MusicKit uses the device's Apple account independently of a server.
        // A Bluefin account transition still retires all provider data and output.
        let nextOwner = !store.preview && !store.signingOut ? (store.session.map(OfflineLibrary.identity) ?? "device") : nil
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
        source = .library
        query = ""
        problem = nil
    }

    func unbind() {
        clearAccess()
        owner = nil
        lifetime.bind(nil)
        store = nil
        source = .library
        query = ""
        problem = nil
    }

    private func clearAccess() {
        lifetime.invalidate()
        contentEpoch = UUID()
        authorization?.cancel(); authorization = nil
        subscription?.cancel(); subscription = nil
        cancelSearch()
        stopPlayback()
        connected = false; checking = false; canPlay = false; libraryEnabled = false; subscriptionChecked = false
        permissionDenied = false; permissionGranted = false; accessProblem = nil
    }

    func connect() { refreshAccess(requestPermission: true) }

    func refreshIfConnected() {
        guard connected || (preference.map { UserDefaults.standard.bool(forKey: $0) } ?? false) else { return }
        refreshAccess(requestPermission: false)
    }

    private func refreshAccess(requestPermission: Bool) {
        guard currentAccount != nil, !checking, !changingPlayback else { return }
        if loading { cancelSearch() }
        authorization?.cancel()
        subscription?.cancel(); subscription = nil
        guard let generation = lifetime.begin() else { return }
        checking = true
        accessProblem = nil
        authorization = Task { [weak self] in
            guard let self else { return }
            defer { if self.current(generation) { self.checking = false; self.authorization = nil } }
            let status = requestPermission ? await MusicAuthorization.request() : MusicAuthorization.currentStatus
            guard self.current(generation), !Task.isCancelled else { return }
            self.permissionGranted = status == .authorized
            guard status == .authorized else {
                self.connected = false
                self.canPlay = false
                self.libraryEnabled = false
                self.subscriptionChecked = false
                self.permissionDenied = status == .denied || status == .restricted
                self.cancelSearch()
                self.stopPlayback()
                self.accessProblem = status == .restricted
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
                if !self.loaded { self.reload() }
            } catch {
                guard self.current(generation), !Task.isCancelled else { return }
                // Device-library permission remains useful when an online
                // subscription check fails. Streaming stays disabled until verified.
                self.connected = true; self.canPlay = false; self.libraryEnabled = false
                self.subscriptionChecked = false; self.permissionDenied = false
                self.stopPlayback()
                if let preference = self.preference { UserDefaults.standard.set(true, forKey: preference) }
                self.observeSubscription(generation: generation)
                self.accessProblem = "Music permission is approved, so Bluefin can try to read your library. Subscription playback could not be verified. Check the Apple Music account in the Music app, then check access again. If this continues, Bluefin's MusicKit configuration may need attention."
                if !self.loaded { self.reload() }
            }
        }
    }

    private func apply(_ value: MusicSubscription) {
        subscriptionChecked = true
        canPlay = value.canPlayCatalogContent
        libraryEnabled = value.hasCloudLibraryEnabled
        if !canPlay {
            stopPlayback()
            accessProblem = "Your music library can be browsed. An Apple Music subscription that supports catalog playback is needed to stream Apple Music here."
        } else {
            accessProblem = nil
        }
    }

    private func observeSubscription(generation: UUID) {
        subscription = Task { [weak self] in
            for await value in MusicSubscription.subscriptionUpdates {
                guard let self, self.current(generation), !Task.isCancelled else { return }
                guard MusicAuthorization.currentStatus == .authorized else {
                    self.clearAccess()
                    self.accessProblem = "Apple Music permission changed. Reconnect to continue."
                    return
                }
                self.apply(value)
            }
        }
    }

    var isEmpty: Bool { songs.isEmpty && albums.isEmpty && artists.isEmpty && playlists.isEmpty }
    var canLoadMoreQueue: Bool { hasPlayback && queueContinuation?.hasNextBatch == true }

    func contentIsCurrent(_ epoch: UUID) -> Bool {
        epoch == contentEpoch && connected && current(lifetime.generation)
            && MusicAuthorization.currentStatus == .authorized
    }

    func cancelSearch(clearResults: Bool = true) {
        searchGeneration = UUID()
        search?.cancel(); search = nil
        loading = false; loadingKinds = []; categoryProblems = [:]; paginationFailures = []
        if clearResults {
            songs = []; albums = []; artists = []; playlists = []
            requestedSearchKey = nil
            nextSongs = nil; nextAlbums = nil; nextArtists = nil; nextPlaylists = nil
            hasMore = false; loaded = false
        }
    }

    @available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *)
    private func libraryPage<T: MusicLibraryRequestable>(_ type: T.Type, term: String) async -> Result<MusicItemCollection<T>, Error> {
        do {
            var request = MusicLibraryRequest<T>()
            request.limit = pageSize
            if !term.isEmpty { request.filter(text: term) }
            return .success(try await request.response().items)
        } catch { return .failure(error) }
    }

    func reloadIfNeeded() {
        let key = source.rawValue + ":" + query.trimmingCharacters(in: .whitespacesAndNewlines)
        if requestedSearchKey != key { reload() }
    }

    func reload() {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let key = source.rawValue + ":" + term
        // Refresh keeps readable results and the current queue while requests run.
        // Changing the search/source intentionally replaces only the browse context.
        cancelSearch(clearResults: requestedSearchKey != key)
        guard connected, MusicAuthorization.currentStatus == .authorized else { return }
        guard term.utf8.count <= 512 else { problem = "Use a shorter search."; return }
        let generation = lifetime.generation, queryID = searchGeneration, selectedSource = source
        requestedSearchKey = key
        loading = true; loadingKinds = Set(Kind.allCases)
        problem = nil
        search = Task { [weak self] in
            guard let self else { return }
            defer {
                if self.current(generation), self.searchGeneration == queryID {
                    self.loading = false; self.loadingKinds = []; self.search = nil
                }
            }
            do {
                if selectedSource == .library {
                    if #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) {
                        async let songPage = self.libraryPage(MusicKit.Song.self, term: term)
                        async let albumPage = self.libraryPage(MusicKit.Album.self, term: term)
                        async let artistPage = self.libraryPage(MusicKit.Artist.self, term: term)
                        async let playlistPage = self.libraryPage(MusicKit.Playlist.self, term: term)
                        let pages = await (songPage, albumPage, artistPage, playlistPage)
                        guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                        switch pages.0 { case .success(let page): self.accept(page, append: false); case .failure: self.categoryFailed(.songs) }
                        switch pages.1 { case .success(let page): self.acceptAlbums(page, append: false); case .failure: self.categoryFailed(.albums) }
                        switch pages.2 { case .success(let page): self.acceptArtists(page, append: false); case .failure: self.categoryFailed(.artists) }
                        switch pages.3 { case .success(let page): self.acceptPlaylists(page, append: false); case .failure: self.categoryFailed(.playlists) }
                    } else {
                        self.problem = "Library browsing needs iOS or tvOS 16 or later. Choose Apple Music to search the catalog on this device."
                    }
                } else if term.isEmpty {
                    if #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) {
                        var request = MusicCatalogChartsRequest(types: [MusicKit.Song.self, MusicKit.Album.self, MusicKit.Playlist.self])
                        request.limit = pageSize
                        let response = try await request.response()
                        guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                        if let page = response.songCharts.first?.items { self.accept(page, append: false) }
                        if let page = response.albumCharts.first?.items { self.acceptAlbums(page, append: false) }
                        if let page = response.playlistCharts.first?.items { self.acceptPlaylists(page, append: false) }
                    }
                } else {
                    var request = MusicCatalogSearchRequest(term: term, types: [
                        MusicKit.Song.self, MusicKit.Album.self, MusicKit.Artist.self, MusicKit.Playlist.self
                    ])
                    request.limit = pageSize
                    let response = try await request.response()
                    guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                    self.accept(response.songs, append: false)
                    self.acceptAlbums(response.albums, append: false)
                    self.acceptArtists(response.artists, append: false)
                    self.acceptPlaylists(response.playlists, append: false)
                }
                guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                self.loaded = true
            } catch {
                guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                self.loaded = true
                self.problem = "Apple Music could not load this music. Check your connection and try again."
            }
        }
    }

    private func categoryFailed(_ kind: Kind) {
        paginationFailures.remove(kind)
        categoryProblems[kind] = "Your " + kind.rawValue.lowercased() + " could not load. Check the Music app and your connection, then retry this section."
    }

    func retryCategory(_ kind: Kind) {
        guard connected, !loading, MusicAuthorization.currentStatus == .authorized else { return }
        if paginationFailures.contains(kind), hasMore(kind) { loadMore(kind); return }
        guard source == .library else { reload(); return }
        guard #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) else { reload(); return }
        let generation = lifetime.generation, queryID = searchGeneration
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        loading = true; loadingKinds = [kind]; categoryProblems[kind] = nil
        search = Task { [weak self] in
            guard let self else { return }
            defer {
                if self.current(generation), self.searchGeneration == queryID {
                    self.loading = false; self.loadingKinds = []; self.search = nil
                }
            }
            switch kind {
            case .songs:
                let result = await self.libraryPage(MusicKit.Song.self, term: term)
                guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                switch result { case .success(let page): self.accept(page, append: false); case .failure: self.categoryFailed(kind) }
            case .albums:
                let result = await self.libraryPage(MusicKit.Album.self, term: term)
                guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                switch result { case .success(let page): self.acceptAlbums(page, append: false); case .failure: self.categoryFailed(kind) }
            case .artists:
                let result = await self.libraryPage(MusicKit.Artist.self, term: term)
                guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                switch result { case .success(let page): self.acceptArtists(page, append: false); case .failure: self.categoryFailed(kind) }
            case .playlists:
                let result = await self.libraryPage(MusicKit.Playlist.self, term: term)
                guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                switch result { case .success(let page): self.acceptPlaylists(page, append: false); case .failure: self.categoryFailed(kind) }
            }
        }
    }

    func hasMore(_ kind: Kind) -> Bool {
        switch kind {
        case .songs: return nextSongs?.hasNextBatch == true
        case .albums: return nextAlbums?.hasNextBatch == true
        case .artists: return nextArtists?.hasNextBatch == true
        case .playlists: return nextPlaylists?.hasNextBatch == true
        }
    }

    func loadMore(after song: MusicKit.Song) {
        if song.id == songs.last?.id { loadMore(.songs) }
    }

    func loadMore(_ kind: Kind) {
        guard hasMore(kind), !loading, connected, MusicAuthorization.currentStatus == .authorized else { return }
        let generation = lifetime.generation, queryID = searchGeneration
        loading = true; loadingKinds = [kind]; categoryProblems[kind] = nil
        search = Task { [weak self] in
            guard let self else { return }
            defer { if self.current(generation), self.searchGeneration == queryID { self.loading = false; self.loadingKinds = []; self.search = nil } }
            do {
                switch kind {
                case .songs:
                    let page = try await self.nextSongs?.nextBatch(limit: self.pageSize)
                    guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                    if let page { self.accept(page, append: true) } else { self.nextSongs = nil; self.hasMore = false }
                case .albums:
                    let page = try await self.nextAlbums?.nextBatch(limit: self.pageSize)
                    guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                    if let page { self.acceptAlbums(page, append: true) } else { self.nextAlbums = nil }
                case .artists:
                    let page = try await self.nextArtists?.nextBatch(limit: self.pageSize)
                    guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                    if let page { self.acceptArtists(page, append: true) } else { self.nextArtists = nil }
                case .playlists:
                    let page = try await self.nextPlaylists?.nextBatch(limit: self.pageSize)
                    guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                    if let page { self.acceptPlaylists(page, append: true) } else { self.nextPlaylists = nil }
                }
            } catch {
                guard self.current(generation), self.searchGeneration == queryID, !Task.isCancelled else { return }
                self.paginationFailures.insert(kind)
                self.categoryProblems[kind] = "More " + kind.rawValue.lowercased() + " could not load. The items already loaded are still available."
            }
        }
    }

    private func merged<T: MusicItem>(_ collection: MusicItemCollection<T>, with existing: [T]) -> [T] {
        var seen = Set(existing.map(\.id))
        return existing + collection.filter { seen.insert($0.id).inserted }
    }
    private func accept(_ collection: MusicItemCollection<MusicKit.Song>, append: Bool) {
        categoryProblems[.songs] = nil; paginationFailures.remove(.songs)
        songs = merged(collection, with: append ? songs : [])
        nextSongs = collection.isEmpty ? nil : collection
        hasMore = collection.hasNextBatch && !collection.isEmpty
    }
    private func acceptAlbums(_ collection: MusicItemCollection<MusicKit.Album>, append: Bool) {
        categoryProblems[.albums] = nil; paginationFailures.remove(.albums)
        albums = merged(collection, with: append ? albums : [])
        nextAlbums = collection.isEmpty ? nil : collection
    }
    private func acceptArtists(_ collection: MusicItemCollection<MusicKit.Artist>, append: Bool) {
        categoryProblems[.artists] = nil; paginationFailures.remove(.artists)
        artists = merged(collection, with: append ? artists : [])
        nextArtists = collection.isEmpty ? nil : collection
    }
    private func acceptPlaylists(_ collection: MusicItemCollection<MusicKit.Playlist>, append: Bool) {
        categoryProblems[.playlists] = nil; paginationFailures.remove(.playlists)
        playlists = merged(collection, with: append ? playlists : [])
        nextPlaylists = collection.isEmpty ? nil : collection
    }

    func albumDetails(_ album: MusicKit.Album, source: Source, epoch: UUID) async throws -> MusicKit.Album {
        guard contentIsCurrent(epoch) else { throw CancellationError() }
        let detail: MusicKit.Album
        if #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) {
            detail = try await album.with([.tracks], preferredSource: source == .library ? .library : .catalog)
        } else { detail = try await album.with([.tracks]) }
        guard contentIsCurrent(epoch), !Task.isCancelled else { throw CancellationError() }
        return detail
    }

    func artistDetails(_ artist: MusicKit.Artist, source: Source, epoch: UUID) async throws -> MusicKit.Artist {
        guard contentIsCurrent(epoch) else { throw CancellationError() }
        let detail: MusicKit.Artist
        if #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) {
            if source == .library { detail = try await artist.with([.albums], preferredSource: .library) }
            else { detail = try await artist.with([.albums, .topSongs], preferredSource: .catalog) }
        } else { detail = try await artist.with([.albums, .topSongs]) }
        guard contentIsCurrent(epoch), !Task.isCancelled else { throw CancellationError() }
        return detail
    }

    @available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *)
    func playlistDetails(_ playlist: MusicKit.Playlist, source: Source, epoch: UUID) async throws -> MusicKit.Playlist {
        guard contentIsCurrent(epoch) else { throw CancellationError() }
        let detail = try await playlist.with([.entries], preferredSource: source == .library ? .library : .catalog)
        guard contentIsCurrent(epoch), !Task.isCancelled else { throw CancellationError() }
        return detail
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

    func play(_ song: MusicKit.Song, among items: [MusicKit.Song]? = nil, continuing page: MusicItemCollection<MusicKit.Song>? = nil) {
        guard song.playParameters != nil else { return }
        let usesBrowseResults = items == nil && songs.contains(where: { $0.id == song.id })
        let contextSongs = (items ?? (usesBrowseResults ? songs : [song])).filter { $0.playParameters != nil }
        let continuation = page ?? (usesBrowseResults ? nextSongs : nil)
        startPlayback(continuation: continuation, queued: contextSongs) {
            ApplicationMusicPlayer.Queue(for: contextSongs, startingAt: song)
        }
    }

    func play(_ album: MusicKit.Album, shuffle: Bool = false) {
        guard album.playParameters != nil else { problem = "This album is not available for playback."; return }
        startPlayback(shuffle: shuffle) { ApplicationMusicPlayer.Queue(for: [album]) }
    }

    func play(_ playlist: MusicKit.Playlist, shuffle: Bool = false) {
        guard playlist.playParameters != nil else { problem = "This playlist is not available for playback."; return }
        startPlayback(shuffle: shuffle) { ApplicationMusicPlayer.Queue(for: [playlist]) }
    }

    func play(_ album: MusicKit.Album, startingAt track: MusicKit.Track) {
        if #available(iOS 16.4, tvOS 16.4, macCatalyst 17.0, *) {
            startPlayback { ApplicationMusicPlayer.Queue(album: album, startingAt: track) }
        } else {
            startPlayback { ApplicationMusicPlayer.Queue(for: [track]) }
        }
    }

    @available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *)
    func play(_ playlist: MusicKit.Playlist, startingAt entry: MusicKit.Playlist.Entry) {
        guard entry.playParameters != nil else { problem = "This playlist entry is not available for playback."; return }
        if #available(iOS 16.4, tvOS 16.4, macCatalyst 17.0, *) {
            startPlayback { ApplicationMusicPlayer.Queue(playlist: playlist, startingAt: entry) }
        } else {
            startPlayback { ApplicationMusicPlayer.Queue(for: [entry]) }
        }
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
                               shuffle: Bool = false,
                               continuation: MusicItemCollection<MusicKit.Song>? = nil,
                               queued: [MusicKit.Song] = [],
                               queue: @escaping @MainActor () async throws -> ApplicationMusicPlayer.Queue) {
        guard connected, canPlay, !changingPlayback, let store, canOpen() else { return }
        let generation = lifetime.generation, operation = UUID()
        playbackGeneration = operation
        changingPlayback = true
        problem = nil
        let previous = retirement
        let previousQueue = queueLoading
        previousQueue?.cancel(); queueLoading = nil; loadingQueue = false
        playbackWork = Task { [weak self, weak store] in
            guard let self, let store else { return }
            defer {
                if self.playbackGeneration == operation {
                    self.changingPlayback = false; self.playbackWork = nil
                    self.extendQueueIfNeeded()
                }
            }
            do {
                await previous?.value
                await previousQueue?.value
                try Task.checkCancellation()
                try await self.playbackAccess(generation)
                let selection = try await queue()
                try await self.playbackAccess(generation)
                guard self.current(generation), self.playbackGeneration == operation, !Task.isCancelled, canOpen() else { throw CancellationError() }
                try await store.withAppleMusicPlayback {
                    guard self.current(generation), self.playbackGeneration == operation, canOpen() else { throw CancellationError() }
                    self.player.queue = selection
                    self.player.state.shuffleMode = shuffle ? .songs : .off
                    self.playbackRevision = UUID()
                    self.queueContinuation = continuation
                    self.queuedSongIDs = Set(queued.map(\.id))
                    self.queueObserver = self.player.queue.objectWillChange.sink { [weak self] in
                        Task { @MainActor in self?.extendQueueIfNeeded() }
                    }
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

    func extendQueueIfNeeded(force: Bool = false) {
        guard connected, canPlay, hasPlayback, !changingPlayback, queueLoading == nil,
              let page = queueContinuation, page.hasNextBatch else { return }
        let entries = Array(player.queue.entries)
        let currentIndex = entries.firstIndex { $0.id == player.queue.currentEntry?.id } ?? 0
        guard force || entries.count - currentIndex <= 10 else { return }
        let epoch = contentEpoch, revision = playbackRevision, targetQueue = player.queue
        loadingQueue = true
        queueLoading = Task { [weak self] in
            guard let self else { return }
            defer {
                if self.playbackRevision == revision {
                    self.queueLoading = nil; self.loadingQueue = false
                }
            }
            do {
                let next = try await page.nextBatch(limit: self.pageSize)
                guard self.contentIsCurrent(epoch), self.playbackRevision == revision, !Task.isCancelled else { return }
                guard let next else { self.queueContinuation = nil; return }
                let added = next.filter { $0.playParameters != nil && !self.queuedSongIDs.contains($0.id) }
                if !added.isEmpty { try await targetQueue.insert(added, position: .tail) }
                guard self.contentIsCurrent(epoch), self.playbackRevision == revision, !Task.isCancelled else { return }
                self.queuedSongIDs.formUnion(added.map(\.id))
                self.queueContinuation = next.isEmpty ? nil : next
            } catch {
                guard self.contentIsCurrent(epoch), self.playbackRevision == revision, !Task.isCancelled else { return }
                self.problem = "More songs could not be added to the queue. Your current music can continue; retry from Now Playing."
            }
        }
    }

    func toggleShuffle() {
        guard hasPlayback, !changingPlayback else { return }
        player.state.shuffleMode = player.state.shuffleMode == .songs ? .off : .songs
    }

    func cycleRepeat() {
        guard hasPlayback, !changingPlayback else { return }
        switch player.state.repeatMode {
        case .all?: player.state.repeatMode = .one
        case .one?: player.state.repeatMode = MusicKit.MusicPlayer.RepeatMode.none
        default: player.state.repeatMode = .all
        }
    }

    func playQueued(_ entry: MusicKit.MusicPlayer.Queue.Entry) {
        guard let store else { return }
        performPlayback {
            guard self.player.queue.entries.contains(where: { $0.id == entry.id }) else { throw CancellationError() }
            self.player.queue.currentEntry = entry
            try await store.withAppleMusicPlayback { try await self.player.play() }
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
        let pendingQueue = queueLoading
        pending?.cancel(); pendingQueue?.cancel()
        playbackWork = nil; queueLoading = nil
        queueContinuation = nil; queuedSongIDs = []; loadingQueue = false
        player.stop()
        player.queue = ApplicationMusicPlayer.Queue(for: [MusicKit.Song]())
        hasPlayback = false
        changingPlayback = false
        expanded = false
        playbackRevision = UUID()
        if pending != nil || pendingQueue != nil {
            let previous = retirement
            retirement = Task { [weak self] in
                await previous?.value
                await pending?.value
                await pendingQueue?.value
                guard let self else { return }
                self.player.stop()
                self.player.queue = ApplicationMusicPlayer.Queue(for: [MusicKit.Song]())
            }
        }
        return retirement
    }
}
