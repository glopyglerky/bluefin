import Foundation
import Combine
import MusicKit
import CryptoKit

struct UnifiedMusicSource: Codable, Hashable, Sendable {
    let provider: String
    let account: String
    let id: String
    var label: String {
        switch provider { case "appleMusic": return "Apple Music"; case "personalLibrary": return "Your library"; case "fileImport": return "On this device"; default: return "Music" }
    }
}
struct UnifiedMusicIdentity: Codable, Sendable { let namespace: String; let id: String }
struct UnifiedMusicObservation: Codable, Sendable {
    let kind: String
    let source: UnifiedMusicSource
    let title: String
    var artists: [String] = []
    var album: String?
    var identities: [UnifiedMusicIdentity] = []
    var isrc: String?
    var durationMs: Int?
    var explicit: Bool?
    var version: String?
    var year: Int?
    var genres: [String] = []
    var available: Bool
}
struct UnifiedMusicEntity: Decodable, Identifiable, Sendable {
    let id: String
    let kind: String
    let title: String
    let artists: [String]
    let album: String?
    let year: Int?
    let genres: [String]
    let sources: [UnifiedMusicSource]
    let available: Bool
    let variant: String?
}
struct UnifiedMusicCounts: Decodable, Sendable {
    let artists: Int
    let albums: Int
    let tracks: Int
    let playlists: Int
    static let empty = Self(artists: 0, albums: 0, tracks: 0, playlists: 0)
}
private struct UnifiedMusicReplacement: Decodable, Sendable {
    struct Conflict: Decodable, Sendable { let reason: String; let sources: [UnifiedMusicSource] }
    let revision: String
    let total: Int
    let counts: UnifiedMusicCounts
    let conflicts: [Conflict]
    let excludedProviders: [String]
}
private struct UnifiedMusicPage: Decodable, Sendable {
    let items: [UnifiedMusicEntity]
    let total: Int
    let hasMore: Bool
    let needsInterpretation: Bool?
}
struct UnifiedMusicRecommendations: Decodable, Sendable {
    struct Reason: Decodable, Sendable { let id: String; let reason: String }
    let items: [UnifiedMusicEntity]
    let reasons: [Reason]
    let ignoredSignalIds: [String]?
}
private struct UnifiedMusicPreferences: Codable {
    var personalize = false
    var understandQueries = false
}
struct UnifiedMusicSignal: Codable, Sendable {
    let id: String
    var selectedCount: UInt32
    var liked: Bool
    var lastSelectedDay: UInt32?
}

enum UnifiedMusicAction {
    case song(MusicKit.Song)
    case album(MusicKit.Album)
    case artist(MusicKit.Artist)
    case playlist(MusicKit.Playlist)
    case library(MediaItem)
    case device(DeviceMusicTrack)
}

/// Native adapters retain real authorized items. Rust owns deduplication, indexing, search and ranking.
@MainActor final class UnifiedMusicLibraryModel: ObservableObject {
    static let shared = UnifiedMusicLibraryModel()
    @Published private(set) var items: [UnifiedMusicEntity] = []
    @Published private(set) var recommendations: [UnifiedMusicEntity] = []
    @Published private(set) var recommendationReasons: [String: String] = [:]
    @Published private(set) var counts = UnifiedMusicCounts.empty
    @Published private(set) var total = 0
    @Published private(set) var loading = false
    @Published private(set) var searching = false
    @Published private(set) var progress = ""
    @Published private(set) var problem: String?
    @Published private(set) var notices: [String] = []
    @Published private(set) var hasMore = false
    @Published private(set) var needsInterpretation = false
    @Published private(set) var revision: String?
    @Published private(set) var appliedIntent: MusicSearchIntent?
    @Published private(set) var personalize = false
    @Published private(set) var understandQueries = false
    private weak var store: LibraryStore?
    private var accountEpoch: UUID?
    private var appleEpoch: UUID?
    private var appleConnected = false
    private var namespace: String?
    private var context = UUID().uuidString
    private var generation = UUID()
    private var queryGeneration = UUID()
    private var recommendationGeneration = UUID()
    private var work: Task<Void, Never>?
    private var retirement: Task<Void, Never>?
    private var appleObserver: AnyCancellable?
    private var deviceObserver: AnyCancellable?
    private var observations: [String: UnifiedMusicObservation] = [:]
    private var actions: [String: UnifiedMusicAction] = [:]
    private var stagedObservations: [String: UnifiedMusicObservation] = [:]
    private var stagedActions: [String: UnifiedMusicAction] = [:]
    private var signals: [String: UnifiedMusicSignal] = [:]
    private var preferences = UnifiedMusicPreferences()
    private var currentQuery = ""
    private var currentKind: String?
    private var capped = false
    private var refreshWasPaused = false
    private var refreshHadIncompleteSource = false
    private var snapshotIsComplete = false
    private var rawRowsConsumed = 0
    private let observationLimit = 10_000

    private static func key(kind: String, source: UnifiedMusicSource) -> String {
        kind + "\u{0}" + source.provider + "\u{0}" + source.account + "\u{0}" + source.id
    }
    private var current: Bool {
        guard let store else { return false }
        return !store.preview && !store.signingOut && store.accountContext == accountEpoch &&
            store.appleMusic.contentEpoch == appleEpoch &&
            (store.appleMusic.connected && MusicAuthorization.currentStatus == .authorized) == appleConnected
    }

    func bind(to store: LibraryStore) {
        if !store.preview && !store.signingOut { store.appleMusic.bind(to: store) }
        let availableApple = store.appleMusic.connected && MusicAuthorization.currentStatus == .authorized
        let next = !store.preview && !store.signingOut ? (store.session.map(OfflineLibrary.identity) ?? "device") : nil
        guard next != namespace || store.accountContext != accountEpoch || store.appleMusic.contentEpoch != appleEpoch || availableApple != appleConnected else { return }
        retire()
        guard let next else { return }
        self.store = store; namespace = next; accountEpoch = store.accountContext; appleEpoch = store.appleMusic.contentEpoch; appleConnected = availableApple
        do {
            preferences = try MusicServicesVault.load(UnifiedMusicPreferences.self, namespace: next, item: "unified-preferences") ?? UnifiedMusicPreferences()
            personalize = preferences.personalize; understandQueries = preferences.understandQueries
            if personalize {
                signals = try MusicServicesVault.load([String: UnifiedMusicSignal].self, namespace: next, item: "unified-activity") ?? [:]
            }
        } catch { preferences = UnifiedMusicPreferences(); personalize = false; understandQueries = false; signals = [:]; problem = "Saved music preferences could not be read. Personalization is off." }
        appleObserver = Publishers.CombineLatest(store.appleMusic.$contentEpoch, store.appleMusic.$connected).dropFirst().sink { [weak self, weak store] _ in
            Task { @MainActor in if let self, let store { self.bind(to: store) } }
        }
        deviceObserver = store.deviceMusic.$catalog.map { $0?.revision }.removeDuplicates().dropFirst().sink { [weak self] _ in
            Task { @MainActor in self?.refresh() }
        }
        refresh()
    }

    func retire() {
        let oldContext = context
        generation = UUID(); queryGeneration = UUID(); recommendationGeneration = UUID(); context = UUID().uuidString
        let retiringWork = work, previousRetirement = retirement
        retiringWork?.cancel(); work = nil
        appleObserver?.cancel(); appleObserver = nil; deviceObserver?.cancel(); deviceObserver = nil
        retirement = Task {
            await previousRetirement?.value
            await retiringWork?.value
            let _: EmptyValue? = try? await RustBridge.call("musicLibraryClear", fields: ["context": oldContext])
        }
        store = nil; namespace = nil; accountEpoch = nil; appleEpoch = nil; appleConnected = false
        items = []; recommendations = []; recommendationReasons = [:]; observations = [:]; actions = [:]
        stagedObservations = [:]; stagedActions = [:]; signals = [:]
        counts = .empty; total = 0; revision = nil; hasMore = false; loading = false; searching = false
        progress = ""; notices = []; problem = nil; appliedIntent = nil; needsInterpretation = false
        preferences = UnifiedMusicPreferences(); snapshotIsComplete = false; refreshHadIncompleteSource = false
        personalize = false; understandQueries = false; currentQuery = ""; currentKind = nil; refreshWasPaused = false
    }

    private func check(_ epoch: UUID) throws {
        try Task.checkCancellation()
        guard generation == epoch, current else { throw CancellationError() }
    }

    func refresh() {
        guard current, !loading, let store else { return }
        let epoch = generation
        loading = true; problem = nil; notices = []; capped = false; refreshWasPaused = false
        snapshotIsComplete = false; refreshHadIncompleteSource = false; rawRowsConsumed = 0
        stagedObservations = observations; stagedActions = actions
        seedKnownItems(store)
        work = Task { [weak self, weak store] in
            guard let self, let store else { return }
            defer { if self.generation == epoch { self.loading = false; self.progress = ""; self.work = nil } }
            do {
                await self.retirement?.value
                try self.check(epoch)
                if self.revision == nil { try await self.publish(epoch: epoch) }
                if store.appleMusic.connected && MusicAuthorization.currentStatus == .authorized {
                    if #available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *) {
                        await self.loadAppleKind(MusicKit.Song.self, kind: "track", epoch: epoch) { self.appleObservation($0) }
                        await self.loadAppleKind(MusicKit.Artist.self, kind: "artist", epoch: epoch) { self.appleObservation($0) }
                        await self.loadAppleKind(MusicKit.Album.self, kind: "album", epoch: epoch) { self.appleObservation($0) }
                        await self.loadAppleKind(MusicKit.Playlist.self, kind: "playlist", epoch: epoch) { self.appleObservation($0) }
                    } else { self.refreshHadIncompleteSource = true; self.notices.append("Apple Music library indexing needs iOS or tvOS 16 or later.") }
                }
                try self.check(epoch)
                if store.session != nil {
                    for pair in [("Audio", "track"), ("MusicAlbum", "album"), ("MusicArtist", "artist"), ("Playlist", "playlist")] {
                        await self.loadPersonalKind(type: pair.0, kind: pair.1, epoch: epoch)
                    }
                }
                try self.check(epoch)
                self.stageDeviceItems(store)
                #if !os(tvOS)
                if store.deviceMusic.catalog == nil { self.refreshHadIncompleteSource = true }
                #endif
                let complete = !self.capped && !self.refreshHadIncompleteSource
                if self.capped { self.notices.append("Showing up to 10,000 loaded items. Open the original library to browse items beyond this local index.") }
                try await self.publish(epoch: epoch, complete: complete)
            } catch is CancellationError { if self.generation == epoch { self.snapshotIsComplete = false } }
            catch { if self.generation == epoch { self.snapshotIsComplete = false; self.problem = "Your music index could not refresh. Existing loaded results remain available." } }
        }
    }

    func pauseRefresh() {
        refreshWasPaused = loading
        if loading { snapshotIsComplete = false }
        work?.cancel()
    }

    func resumeRefresh() {
        guard refreshWasPaused else { return }
        let epoch = generation, previousWork = work
        Task {
            await previousWork?.value
            guard generation == epoch, current, refreshWasPaused else { return }
            refresh()
        }
    }

    private func seedKnownItems(_ store: LibraryStore) {
        if store.appleMusic.connected, store.appleMusic.source == .library,
           store.appleMusic.query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
           MusicAuthorization.currentStatus == .authorized {
            for value in store.appleMusic.artists { stage(appleObservation(value)) }
            for value in store.appleMusic.albums { stage(appleObservation(value)) }
            for value in store.appleMusic.playlists { stage(appleObservation(value)) }
            for value in store.appleMusic.songs { stage(appleObservation(value)) }
        }
        if store.session != nil {
            for value in store.musicQueue { stage(personalObservation(value)) }
        }
        stageDeviceItems(store)
    }

    private func stage(_ pair: (UnifiedMusicObservation, UnifiedMusicAction)?) {
        guard let (observation, action) = pair else { return }
        let key = Self.key(kind: observation.kind, source: observation.source)
        guard stagedObservations[key] != nil || stagedObservations.count < observationLimit else { capped = true; return }
        guard Self.validObservation(observation) else {
            refreshHadIncompleteSource = true
            if !notices.contains("Some items have incomplete or unusually large metadata and were left in their original library.") {
                notices.append("Some items have incomplete or unusually large metadata and were left in their original library.")
            }
            return
        }
        stagedObservations[key] = observation; stagedActions[key] = action
    }

    private func removeMissing(provider: String, kind: String, seen: Set<String>) {
        let removed = stagedObservations.filter { $0.value.source.provider == provider && $0.value.kind == kind && !seen.contains($0.key) }.map(\.key)
        for key in removed { stagedObservations.removeValue(forKey: key); stagedActions.removeValue(forKey: key) }
    }

    @available(iOS 16.0, tvOS 16.0, macCatalyst 17.0, *)
    private func loadAppleKind<T: MusicLibraryRequestable>(_ type: T.Type, kind: String, epoch: UUID,
        transform: (T) -> (UnifiedMusicObservation, UnifiedMusicAction)?) async {
        do {
            try check(epoch)
            guard rawRowsConsumed < observationLimit else { capped = true; return }
            progress = "Loading Apple Music \(Self.kindTitle(kind))"
            var request = MusicLibraryRequest<T>(); request.limit = min(100, observationLimit - rawRowsConsumed)
            var page: MusicItemCollection<T>? = try await request.response().items
            var seen = Set<String>(), pageCount = 0
            while let values = page {
                try check(epoch)
                guard MusicAuthorization.currentStatus == .authorized, store?.appleMusic.connected == true else { throw CancellationError() }
                pageCount += 1
                guard pageCount <= 101 else { capped = true; return }
                let admittedCount = min(values.count, observationLimit - rawRowsConsumed)
                rawRowsConsumed += admittedCount
                for item in values.prefix(admittedCount) {
                    guard let pair = transform(item) else { continue }
                    let key = Self.key(kind: pair.0.kind, source: pair.0.source)
                    guard seen.insert(key).inserted else { throw MusicServicesFailure.message("Apple Music changed during paging. Refresh this library again.") }
                    stage(pair)
                }
                progress = "Loaded \(stagedObservations.count) music items"
                if pageCount == 1 || pageCount % 5 == 0 { try await publish(epoch: epoch) }
                if admittedCount < values.count || (rawRowsConsumed >= observationLimit && values.hasNextBatch) { capped = true; return }
                if stagedObservations.count >= observationLimit && values.hasNextBatch { capped = true; return }
                if values.isEmpty && values.hasNextBatch { throw MusicServicesFailure.message("Apple Music returned an incomplete library page.") }
                if !values.hasNextBatch { break }
                guard let next = try await values.nextBatch(limit: min(100, observationLimit - rawRowsConsumed)) else {
                    throw MusicServicesFailure.message("Apple Music returned an incomplete library page.")
                }
                page = next
            }
            removeMissing(provider: "appleMusic", kind: kind, seen: seen)
            try await publish(epoch: epoch)
        } catch is CancellationError { if generation == epoch { refreshHadIncompleteSource = true } }
        catch {
            if generation == epoch { refreshHadIncompleteSource = true; notices.append("Apple Music \(Self.kindTitle(kind)) could not finish refreshing. Previously loaded items are retained.") }
        }
    }

    private func loadPersonalKind(type: String, kind: String, epoch: UUID) async {
        guard let store else { return }
        do {
            var start = 0, pages = 0, seen = Set<String>()
            var expectedTotal: Int?
            while true {
                try check(epoch)
                guard rawRowsConsumed < observationLimit else { capped = true; return }
                progress = "Loading library \(Self.kindTitle(kind))"
                let pageLimit = min(60, observationLimit - rawRowsConsumed)
                let page = try await store.musicItems(type: type, start: start, limit: pageLimit)
                try check(epoch)
                pages += 1
                guard pages <= 168 else { capped = true; return }
                if let total = page.TotalRecordCount {
                    guard total >= 0, expectedTotal == nil || expectedTotal == total else {
                        throw MusicServicesFailure.message("Your library changed during paging. Refresh it again.")
                    }
                    expectedTotal = total
                }
                let admittedCount = min(page.Items.count, observationLimit - rawRowsConsumed)
                rawRowsConsumed += admittedCount
                for item in page.Items.prefix(admittedCount) {
                    guard let pair = personalObservation(item) else { refreshHadIncompleteSource = true; continue }
                    guard seen.insert(Self.key(kind: pair.0.kind, source: pair.0.source)).inserted else {
                        throw MusicServicesFailure.message("Your library repeated a page. Refresh it again.")
                    }
                    stage(pair)
                }
                progress = "Loaded \(stagedObservations.count) music items"
                if pages == 1 || pages % 9 == 0 { try await publish(epoch: epoch) }
                if admittedCount < page.Items.count { capped = true; return }
                start += page.Items.count
                if let expectedTotal, start > expectedTotal {
                    throw MusicServicesFailure.message("Your library changed during paging. Refresh it again.")
                }
                if page.Items.isEmpty {
                    guard expectedTotal == nil || start == expectedTotal else {
                        throw MusicServicesFailure.message("Your library returned an incomplete page.")
                    }
                    break
                }
                if let total = page.TotalRecordCount, start >= total { break }
                if page.TotalRecordCount == nil && page.Items.count < pageLimit { break }
                if rawRowsConsumed >= observationLimit { capped = true; return }
                if stagedObservations.count >= observationLimit { capped = true; return }
            }
            removeMissing(provider: "personalLibrary", kind: kind, seen: seen)
            try await publish(epoch: epoch)
        } catch is CancellationError { if generation == epoch { refreshHadIncompleteSource = true } }
        catch { if generation == epoch { refreshHadIncompleteSource = true; notices.append("Your library \(Self.kindTitle(kind)) could not finish refreshing. Previously loaded items are retained.") } }
    }

    private func stageDeviceItems(_ store: LibraryStore) {
        guard let catalog = store.deviceMusic.catalog else { return }
        var seen = Set<String>()
        for track in catalog.items.prefix(observationLimit) {
            let source = UnifiedMusicSource(provider: "fileImport", account: "device", id: track.id)
            let value = UnifiedMusicObservation(kind: "track", source: source, title: track.title, available: true)
            seen.insert(Self.key(kind: "track", source: source)); stage((value, .device(track)))
        }
        guard catalog.items.count <= observationLimit else { capped = true; return }
        removeMissing(provider: "fileImport", kind: "track", seen: seen)
    }

    private func appleSource(id: MusicItemID) -> UnifiedMusicSource {
        UnifiedMusicSource(provider: "appleMusic", account: namespace ?? "device", id: id.rawValue)
    }
    private func appleObservation(_ value: MusicKit.Song) -> (UnifiedMusicObservation, UnifiedMusicAction)? {
        var row = UnifiedMusicObservation(kind: "track", source: appleSource(id: value.id), title: value.title,
            artists: [value.artistName], album: value.albumTitle.flatMap { $0.isEmpty ? nil : $0 }, available: value.playParameters != nil)
        row.isrc = Self.isrc(value.isrc); row.durationMs = value.duration.flatMap(Self.milliseconds)
        row.explicit = value.contentRating.map { $0 == .explicit }; row.year = Self.year(value.releaseDate)
        row.genres = Self.genres(value.genreNames); row.identities = Self.appleIdentity(value.url, kind: "track")
        return (row, .song(value))
    }
    private func appleObservation(_ value: MusicKit.Album) -> (UnifiedMusicObservation, UnifiedMusicAction)? {
        var row = UnifiedMusicObservation(kind: "album", source: appleSource(id: value.id), title: value.title,
            artists: [value.artistName], available: value.playParameters != nil)
        row.explicit = value.contentRating.map { $0 == .explicit }; row.year = Self.year(value.releaseDate)
        row.genres = Self.genres(value.genreNames); row.identities = Self.appleIdentity(value.url, kind: "album")
        return (row, .album(value))
    }
    private func appleObservation(_ value: MusicKit.Artist) -> (UnifiedMusicObservation, UnifiedMusicAction)? {
        var row = UnifiedMusicObservation(kind: "artist", source: appleSource(id: value.id), title: value.name, available: true)
        row.genres = Self.genres(value.genreNames ?? []); row.identities = Self.appleIdentity(value.url, kind: "artist")
        return (row, .artist(value))
    }
    private func appleObservation(_ value: MusicKit.Playlist) -> (UnifiedMusicObservation, UnifiedMusicAction)? {
        let row = UnifiedMusicObservation(kind: "playlist", source: appleSource(id: value.id), title: value.name,
            available: value.playParameters != nil)
        return (row, .playlist(value))
    }

    private func personalObservation(_ item: MediaItem) -> (UnifiedMusicObservation, UnifiedMusicAction)? {
        guard let session = store?.session,
              let kind = ["Audio": "track", "MusicAlbum": "album", "MusicArtist": "artist", "Playlist": "playlist"][item.Type ?? ""] else { return nil }
        let source = UnifiedMusicSource(provider: "personalLibrary", account: OfflineLibrary.identity(session), id: item.Id)
        var row = UnifiedMusicObservation(kind: kind, source: source, title: item.title,
            artists: item.Artists ?? item.ArtistItems?.compactMap(\.Name) ?? item.AlbumArtist.map { [$0] } ?? [],
            album: item.Album.flatMap { $0.isEmpty ? nil : $0 }, available: true)
        row.year = item.ProductionYear.flatMap { (1000...3000).contains($0) ? $0 : nil }
        row.genres = Self.genres(item.Genres ?? [])
        row.durationMs = item.RunTimeTicks.flatMap { $0 >= 10_000 && $0 <= 864_000_000_000 ? Int($0 / 10_000) : nil }
        row.identities = Self.personalIdentities(item.ProviderIds ?? [:], kind: kind)
        if kind == "track" {
            row.isrc = (item.ProviderIds ?? [:]).first(where: { $0.key.lowercased() == "isrc" }).flatMap { Self.isrc($0.value) }
        }
        return (row, .library(item))
    }

    /// Provider identity keys describe different entity kinds. In particular,
    /// MusicBrainzTrack identifies a release track, not a MusicBrainz recording.
    nonisolated static func personalIdentities(_ values: [String: String], kind: String) -> [UnifiedMusicIdentity] {
        let namespaces: [String: String]
        switch kind {
        case "artist": namespaces = ["musicbrainzartist": "musicbrainzArtist"]
        case "track": namespaces = ["musicbrainzrecording": "musicbrainzRecording"]
        case "album": namespaces = ["musicbrainzalbum": "musicbrainzRelease",
            "musicbrainzrelease": "musicbrainzRelease", "musicbrainzreleasegroup": "musicbrainzReleaseGroup"]
        default: return []
        }
        var result: [UnifiedMusicIdentity] = []
        for key in values.keys.sorted() {
            guard let value = values[key] else { continue }
            let name = key.lowercased()
            let identity: UnifiedMusicIdentity?
            if let namespace = namespaces[name], let uuid = UUID(uuidString: value),
               uuid.uuidString != "00000000-0000-0000-0000-000000000000" {
                identity = UnifiedMusicIdentity(namespace: namespace, id: uuid.uuidString.lowercased())
            } else if ["applemusic", "applemusiccatalog"].contains(name), numericID(value) {
                identity = UnifiedMusicIdentity(namespace: "appleMusicCatalog", id: value)
            } else { identity = nil }
            if let identity, !result.contains(where: { $0.namespace == identity.namespace && $0.id == identity.id }) {
                // Conflicting aliases stay visible to validation; never choose an arbitrary identity.
                result.append(identity)
            }
        }
        return result
    }

    nonisolated static func numericID(_ value: String) -> Bool {
        (1...32).contains(value.utf8.count) && value.contains(where: { $0 != "0" }) &&
            value.utf8.allSatisfy { (48...57).contains($0) }
    }
    nonisolated static func appleIdentity(_ url: URL?, kind: String) -> [UnifiedMusicIdentity] {
        guard let url, let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
              parts.scheme == "https", parts.host == "music.apple.com", parts.user == nil, parts.password == nil,
              parts.port == nil, parts.fragment == nil else { return [] }
        var paths = parts.path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        guard paths.first == "" else { return [] }
        paths.removeFirst()
        if let country = paths.first, country.utf8.count == 2,
           country.utf8.allSatisfy({ (97...122).contains($0) }) { paths.removeFirst() }
        guard (2...3).contains(paths.count), !paths.contains(""), let pathKind = paths.first, let last = paths.last else { return [] }
        let song = parts.queryItems?.filter { $0.name == "i" } ?? []
        guard song.count <= 1 else { return [] }
        let id: String
        if kind == "track" {
            if pathKind == "song", song.isEmpty { id = last }
            else if pathKind == "album", let value = song.first?.value { id = value }
            else { return [] }
        } else {
            guard pathKind == kind, song.isEmpty else { return [] }
            id = last
        }
        guard numericID(id) else { return [] }
        return [UnifiedMusicIdentity(namespace: "appleMusicCatalog", id: id)]
    }

    nonisolated static func validObservation(_ value: UnifiedMusicObservation) -> Bool {
        func text(_ value: String, maximum: Int) -> Bool {
            !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty &&
                value.utf8.count <= maximum &&
                !value.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) })
        }
        guard ["artist", "album", "track", "playlist"].contains(value.kind),
              ["appleMusic", "personalLibrary", "fileImport"].contains(value.source.provider),
              text(value.source.account, maximum: 512), text(value.source.id, maximum: 256),
              value.source.account == value.source.account.trimmingCharacters(in: .whitespacesAndNewlines),
              value.source.id == value.source.id.trimmingCharacters(in: .whitespacesAndNewlines),
              text(value.title, maximum: 1024), value.artists.count <= 16,
              value.artists.allSatisfy({ text($0, maximum: 512) }),
              value.genres.count <= 32, value.genres.allSatisfy({ text($0, maximum: 128) }),
              value.identities.count <= 16,
              Set(value.identities.map(\.namespace)).count == value.identities.count else { return false }
        if let album = value.album, !text(album, maximum: 1024) { return false }
        if let version = value.version, !text(version, maximum: 1024) { return false }
        if let duration = value.durationMs, !(1...86_400_000).contains(duration) { return false }
        if let year = value.year, !(1000...3000).contains(year) { return false }
        let namespaces: Set<String>
        switch value.kind {
        case "artist": namespaces = ["musicbrainzArtist", "appleMusicCatalog"]
        case "album": namespaces = ["musicbrainzRelease", "musicbrainzReleaseGroup", "appleMusicCatalog"]
        case "track": namespaces = ["musicbrainzRecording", "appleMusicCatalog"]
        default: namespaces = []
        }
        for identity in value.identities {
            guard namespaces.contains(identity.namespace) else { return false }
            if identity.namespace == "appleMusicCatalog" {
                guard (1...128).contains(identity.id.utf8.count),
                      identity.id.utf8.allSatisfy({ (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) || [45, 46, 95].contains($0) }) else { return false }
            } else {
                guard let uuid = UUID(uuidString: identity.id),
                      uuid.uuidString != "00000000-0000-0000-0000-000000000000" else { return false }
            }
        }
        if let code = value.isrc, value.kind != "track" || isrc(code) == nil { return false }
        return true
    }
    nonisolated private static func isrc(_ value: String?) -> String? {
        guard let value else { return nil }
        let normalized = value.uppercased().replacingOccurrences(of: "-", with: "")
        return normalized.range(of: "^[A-Z]{2}[A-Z0-9]{3}[0-9]{7}$", options: .regularExpression) != nil ? normalized : nil
    }
    nonisolated private static func milliseconds(_ duration: Double) -> Int? {
        duration.isFinite && duration > 0 && duration <= 86400 ? Int(duration * 1000) : nil
    }
    nonisolated private static func year(_ date: Date?) -> Int? {
        date.map { Calendar(identifier: .gregorian).component(.year, from: $0) }.flatMap { (1000...3000).contains($0) ? $0 : nil }
    }
    nonisolated private static func genres(_ values: [String]) -> [String] {
        values
    }
    nonisolated static func kindTitle(_ kind: String) -> String {
        ["artist": "artists", "album": "albums", "track": "songs", "playlist": "playlists"][kind] ?? "items"
    }

    private func publish(epoch: UUID, complete: Bool = false) async throws {
        try check(epoch)
        let captured = stagedObservations
        let retainedActions = stagedActions
        let data = try await Task.detached(priority: .utility) {
            try JSONEncoder().encode(captured.keys.sorted().compactMap { captured[$0] })
        }.value
        try check(epoch)
        guard data.count <= 8 * 1024 * 1024 else { throw MusicServicesFailure.message("The local music index reached its size limit.") }
        let encoded = try JSONSerialization.jsonObject(with: data)
        let reply: UnifiedMusicReplacement = try await RustBridge.call("musicLibraryReplace", fields: ["context": context, "observations": encoded])
        try check(epoch)
        observations = captured; actions = retainedActions; revision = reply.revision; counts = reply.counts
        snapshotIsComplete = complete && !capped && !refreshHadIncompleteSource
        if !reply.conflicts.isEmpty {
            let note = "\(reply.conflicts.count) identity conflicts were kept as separate recordings."
            if !notices.contains(note) { notices.append(note) }
        }
        await search(currentQuery, kind: currentKind, intent: appliedIntent)
        await loadRecommendations()
    }

    func search(_ query: String, kind: String? = nil, intent: MusicSearchIntent? = nil) async {
        let sameSearch = currentQuery == query && currentKind == kind && appliedIntent == intent
        currentQuery = query; currentKind = kind; appliedIntent = intent
        queryGeneration = UUID()
        let visibleCount = sameSearch ? max(80, items.count) : 80
        if !sameSearch { items = []; hasMore = false; total = 0; needsInterpretation = false }
        await loadPage(append: false, visibleCount: visibleCount)
    }

    func loadMore(after entity: UnifiedMusicEntity) async {
        guard entity.id == items.last?.id, hasMore, !searching else { return }
        await loadPage(append: true)
    }

    private func loadPage(append: Bool, visibleCount: Int = 80) async {
        guard current, let revision else { return }
        let request = queryGeneration, epoch = generation, term = currentQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        var offset = append ? items.count : 0
        let targetCount = min(observationLimit, max(80, visibleCount))
        var refreshed: [UnifiedMusicEntity] = []
        searching = true
        defer { if queryGeneration == request { searching = false } }
        do {
            while true {
                var fields: [String: Any] = ["context": context, "revision": revision, "offset": offset,
                    "limit": append ? 80 : min(80, targetCount - refreshed.count)]
                let operation: String
                if term.isEmpty {
                    operation = "musicLibraryPage"
                    if let currentKind { fields["kind"] = currentKind }
                } else {
                    operation = "musicLibrarySearch"; fields["query"] = term
                    if let appliedIntent { fields["intent"] = appliedIntent.fields }
                }
                let page: UnifiedMusicPage = try await RustBridge.call(operation, fields: fields)
                try check(epoch)
                guard queryGeneration == request, self.revision == revision else { return }
                guard !page.items.isEmpty || !page.hasMore else {
                    throw MusicServicesFailure.message("The local index returned an incomplete page.")
                }
                if append {
                    let prior = Set(items.map(\.id))
                    items += page.items.filter { !prior.contains($0.id) }
                } else {
                    refreshed += page.items
                }
                if append || !page.hasMore || refreshed.count >= targetCount {
                    if !append { items = refreshed }
                    total = page.total; hasMore = page.hasMore; needsInterpretation = page.needsInterpretation ?? false
                    return
                }
                // Refill the entire already-visible prefix when an index revision changes.
                // Cached rows remain on screen until that replacement prefix is complete.
                offset += page.items.count
            }
        } catch is CancellationError {}
        catch { if queryGeneration == request && generation == epoch { problem = "The local search could not complete. Refresh your music library and try again." } }
    }

    func action(for source: UnifiedMusicSource, kind: String) -> UnifiedMusicAction? {
        guard current else { return nil }
        if source.provider == "appleMusic" {
            guard store?.appleMusic.connected == true, MusicAuthorization.currentStatus == .authorized else { return nil }
        }
        return actions[Self.key(kind: kind, source: source)]
    }

    func play(_ entity: UnifiedMusicEntity, source: UnifiedMusicSource) {
        guard current, let store, let action = action(for: source, kind: entity.kind) else { return }
        recordSelection(entity)
        switch action {
        case .song(let song): store.appleMusic.play(song, source: .library, among: [song])
        case .album(let album): store.appleMusic.play(album, source: .library)
        case .playlist(let playlist): store.appleMusic.play(playlist, source: .library)
        case .library(let item):
            if item.Type == "Audio" { Task { await store.playMusic([item]) } }
        case .device(let track): store.deviceMusic.play(track.id, store: store)
        case .artist: break
        }
    }

    func setPersonalize(_ enabled: Bool) {
        guard current, let namespace else { return }
        personalize = enabled; preferences.personalize = enabled
        if !enabled { signals = [:]; recommendations = []; recommendationReasons = [:]; recommendationGeneration = UUID() }
        if !enabled {
            do { try MusicServicesVault.remove(namespace: namespace, item: "unified-activity") }
            catch { problem = "Personalization is off, but saved selection history could not be removed from this device." }
        }
        do { try MusicServicesVault.save(preferences, namespace: namespace, item: "unified-preferences") }
        catch { personalize = false; preferences.personalize = false; problem = "The music privacy preference could not be saved. Personalization is off for this session." }
        if personalize { Task { await loadRecommendations() } }
    }
    func setUnderstandQueries(_ enabled: Bool) {
        guard current, let namespace else { return }
        understandQueries = enabled; preferences.understandQueries = enabled
        do { try MusicServicesVault.save(preferences, namespace: namespace, item: "unified-preferences") }
        catch { understandQueries = false; preferences.understandQueries = false; problem = "The local search preference could not be saved." }
    }

    func recordSelection(_ entity: UnifiedMusicEntity) {
        guard current, personalize, let namespace else { return }
        let day = UInt32(max(0, min(Double(UInt32.max), floor(Date().timeIntervalSince1970 / 86400))))
        var value = signals[entity.id] ?? UnifiedMusicSignal(id: entity.id, selectedCount: 0, liked: false, lastSelectedDay: nil)
        value.selectedCount = min(999_999, value.selectedCount) + 1; value.lastSelectedDay = day
        value.liked = entity.sources.contains { source in
            if case .library(let item)? = action(for: source, kind: entity.kind) { return item.UserData?.IsFavorite == true }
            return false
        }
        signals[entity.id] = value
        if signals.count > 2048 {
            let kept = signals.values.sorted { ($0.lastSelectedDay ?? 0, $0.selectedCount) > ($1.lastSelectedDay ?? 0, $1.selectedCount) }.prefix(2048)
            signals = Dictionary(uniqueKeysWithValues: kept.map { ($0.id, $0) })
        }
        do { try MusicServicesVault.save(signals, namespace: namespace, item: "unified-activity") }
        catch { problem = "This music selection could not be saved for local suggestions." }
    }

    private func loadRecommendations() async {
        guard current, personalize, let revision, !signals.isEmpty else { recommendations = []; return }
        let request = UUID(); recommendationGeneration = request
        let epoch = generation, mayPruneHistory = snapshotIsComplete
        do {
            let day = UInt32(max(0, min(Double(UInt32.max), floor(Date().timeIntervalSince1970 / 86400))))
            let encoded = try JSONSerialization.jsonObject(with: JSONEncoder().encode(Array(signals.values)))
            let result: UnifiedMusicRecommendations = try await RustBridge.call("musicLibraryRecommend",
                fields: ["context": context, "revision": revision, "signals": encoded, "nowDay": day, "limit": 12])
            try check(epoch)
            guard recommendationGeneration == request, self.revision == revision, personalize else { return }
            // An ID absent from a partial index may belong to a page not loaded yet.
            if mayPruneHistory, snapshotIsComplete, let namespace, let ignored = result.ignoredSignalIds, !ignored.isEmpty {
                for id in ignored { signals.removeValue(forKey: id) }
                do { try MusicServicesVault.save(signals, namespace: namespace, item: "unified-activity") }
                catch { problem = "Removed music could not be cleared from local selection history." }
            }
            recommendations = result.items
            recommendationReasons = Dictionary(result.reasons.map { ($0.id, $0.reason) }, uniquingKeysWith: { first, _ in first })
        } catch { if recommendationGeneration == request && generation == epoch { recommendations = [] } }
    }
}
