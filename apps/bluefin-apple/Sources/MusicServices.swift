import Foundation
import Combine
import CryptoKit
import MusicKit

struct MusicServiceTrack: Codable, Identifiable, Equatable, Sendable {
    var id: String
    var title: String
    var artists: [String]
    var isrc: String? = nil
    var durationMs: Int? = nil
    var explicit: Bool? = nil
    var playable: Bool? = nil

    var canMatch: Bool {
        func validText(_ value: String, bytes: Int) -> Bool {
            !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && value.utf8.count <= bytes &&
                !value.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) && ![9, 10, 13].contains($0.value) })
        }
        let normalized = artists.map { $0.lowercased().split(whereSeparator: { $0.isWhitespace }).joined(separator: " ") }
        return playable != false && !id.isEmpty && id.utf8.count <= 256 &&
            id.utf8.allSatisfy { (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) || [45, 46, 58, 95].contains($0) } &&
            validText(title, bytes: 1024) && (1...16).contains(artists.count) &&
            artists.allSatisfy { validText($0, bytes: 512) } && Set(normalized).count == artists.count &&
            (durationMs == nil || (1...86_400_000).contains(durationMs!))
    }

    var fields: [String: Any] {
        var value: [String: Any] = ["id": id, "title": title, "artists": artists]
        if let isrc {
            let normalized = isrc.uppercased().replacingOccurrences(of: "-", with: "")
            if normalized.range(of: "^[A-Z]{2}[A-Z0-9]{3}[0-9]{7}$", options: .regularExpression) != nil { value["isrc"] = normalized }
        }
        if let durationMs, (1...86_400_000).contains(durationMs) { value["durationMs"] = durationMs }
        if let explicit { value["explicit"] = explicit }
        if let playable { value["playable"] = playable }
        return value
    }
}

struct MusicServicesMatch: Decodable, Sendable {
    let kind: String
    let selectedId: String?
    let candidateIds: [String]
    let reason: String
}
private struct MusicServicesAdditions: Decodable, Sendable { let indices: [Int] }
private struct MusicServicesImport: Decodable, Sendable { let name: String; let tracks: [MusicServiceTrack] }

/// OS authorization alone does not restore a connection the user disconnected in Bluefin.
struct MusicTransferDestinationScope: Equatable {
    let account: UUID
    let contentEpoch: UUID

    init?(account: UUID, contentEpoch: UUID, connected: Bool, authorized: Bool) {
        guard connected && authorized else { return nil }
        self.account = account; self.contentEpoch = contentEpoch
    }

    func accepts(account: UUID, contentEpoch: UUID, connected: Bool, authorized: Bool) -> Bool {
        self.account == account && self.contentEpoch == contentEpoch && connected && authorized
    }
}

struct MusicTransferRow: Identifiable {
    let id: Int
    let source: MusicServiceTrack
    let occurrence: Int
    let candidates: [MusicServiceTrack]
    let reason: String
    var selectedID: String?
    var included: Bool
    var selected: MusicServiceTrack? { candidates.first { $0.id == selectedID } }
}

struct MusicTransferPending: Codable, Equatable {
    enum Kind: String, Codable { case create, append }
    let kind: Kind
    let before: [String]
    let intended: [String]
    let highWaterAfter: [String: Int]
    let createdAt: Date
}

struct MusicTransferRecord: Codable, Identifiable {
    var id: UUID
    var sourceProvider: String
    var spotifyAccountID: String?
    var sourceID: String
    var sourceName: String
    var sourceRevision: String
    var destinationID: String?
    var destinationName: String
    var highWater: [String: Int]
    var pending: MusicTransferPending?
    var keepAdditions: Bool
    var lastCompletedAt: Date?
    var lastProblem: String?

    var previousIDs: [String] {
        highWater.keys.sorted().flatMap { Array(repeating: $0, count: min(10_000, max(0, highWater[$0] ?? 0))) }
    }
    var marker: String { "Bluefin transfer " + id.uuidString.lowercased() }
}

private struct MusicServicesConfigurationReply: Decodable, Sendable {
    struct Spotify: Decodable, Sendable {
        let configured: Bool
        let clientId: String?
        let redirectUri: String?
        let nativeRedirectUri: String?
    }
    let spotify: Spotify
}

/// MusicKit owns Apple credentials. Only catalog identifiers and playlist metadata cross this adapter.
enum AppleMusicTransferAPI {
    @MainActor static func request(_ path: String, method: String = "GET", body: [String: Any]? = nil,
        access: @MainActor () throws -> Void) async throws -> [String: Any] {
        try access()
        guard MusicAuthorization.currentStatus == .authorized else {
            throw MusicServicesFailure.message("Connect Apple Music before copying a playlist.")
        }
        guard let components = URLComponents(string: "https://api.music.apple.com" + path),
              components.scheme == "https", components.host == "api.music.apple.com",
              components.user == nil, components.password == nil, components.fragment == nil,
              components.path.hasPrefix("/v1/"), let url = components.url else {
            throw MusicServicesFailure.message("This Apple Music request is invalid.")
        }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        if let body {
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = try JSONSerialization.data(withJSONObject: body)
        }
        try access()
        let reply = try await MusicDataRequest(urlRequest: request).response()
        try access()
        guard reply.data.count <= 4 * 1024 * 1024 else {
            throw MusicServicesFailure.message("Apple Music returned too much playlist data.")
        }
        if reply.data.isEmpty { return [:] }
        guard let value = try JSONSerialization.jsonObject(with: reply.data) as? [String: Any] else {
            throw MusicServicesFailure.message("Apple Music returned an unreadable response.")
        }
        return value
    }

    @MainActor static func storefront(access: @MainActor () throws -> Void) async throws -> String {
        let reply = try await request("/v1/me/storefront", access: access)
        guard let id = (reply["data"] as? [[String: Any]])?.first?["id"] as? String,
              id.utf8.count == 2, id.utf8.allSatisfy({ (97...122).contains($0) }) else {
            throw MusicServicesFailure.message("Apple Music could not determine your catalog region.")
        }
        return id
    }

    private static func path(_ path: String, query: [URLQueryItem]) throws -> String {
        var url = URLComponents()
        url.path = path; url.queryItems = query
        guard let value = url.string else { throw MusicServicesFailure.message("The music search could not be prepared.") }
        return value
    }

    @MainActor static func candidates(for source: MusicServiceTrack, storefront: String,
        access: @MainActor () throws -> Void) async throws -> [MusicServiceTrack] {
        guard source.playable != false else { return [] }
        if let raw = source.isrc {
            let isrc = raw.uppercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }
            if isrc.utf8.count == 12 {
                let reply = try await request(path("/v1/catalog/\(storefront)/songs", query: [URLQueryItem(name: "filter[isrc]", value: isrc)]), access: access)
                let rows = tracks(reply["data"])
                if !rows.isEmpty { return rows }
            }
        }
        let term = ([source.title] + Array(source.artists.prefix(2))).joined(separator: " ")
        let reply = try await request(path("/v1/catalog/\(storefront)/search",
            query: [URLQueryItem(name: "term", value: String(term.prefix(500))), URLQueryItem(name: "types", value: "songs"),
                    URLQueryItem(name: "limit", value: "10")]), access: access)
        let songs = (reply["results"] as? [String: Any])?["songs"] as? [String: Any]
        return tracks(songs?["data"])
    }

    static func tracks(_ raw: Any?) -> [MusicServiceTrack] {
        (raw as? [[String: Any]] ?? []).compactMap { row in
            guard let id = row["id"] as? String, validID(id),
                  let attributes = row["attributes"] as? [String: Any], let title = attributes["name"] as? String,
                  let artist = attributes["artistName"] as? String else { return nil }
            let rating = attributes["contentRating"] as? String
            let track = MusicServiceTrack(id: id, title: title, artists: [artist],
                isrc: attributes["isrc"] as? String, durationMs: attributes["durationInMillis"] as? Int,
                explicit: rating.map { $0 == "explicit" }, playable: attributes["playParams"] != nil)
            return track.canMatch ? track : nil
        }
    }

    static func validID(_ id: String) -> Bool {
        (1...200).contains(id.utf8.count) && id.utf8.allSatisfy {
            (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) || $0 == 45 || $0 == 46
        }
    }

    @MainActor static func destinationTracks(_ playlistID: String, access: @MainActor () throws -> Void) async throws -> [String] {
        guard validID(playlistID) else { throw MusicServicesFailure.message("This Apple Music playlist is invalid.") }
        var next: String? = "/v1/me/library/playlists/\(playlistID)/tracks?limit=100"
        let expected = "/v1/me/library/playlists/\(playlistID)/tracks"
        var visited = Set<String>(), ids: [String] = []
        while let path = next {
            guard visited.insert(path).inserted, visited.count <= 101 else {
                throw MusicServicesFailure.message("Apple Music returned a repeating playlist page.")
            }
            let reply = try await request(path, access: access)
            guard let rows = reply["data"] as? [[String: Any]] else {
                throw MusicServicesFailure.message("The destination playlist could not be verified.")
            }
            for row in rows {
                let attributes = row["attributes"] as? [String: Any]
                let play = attributes?["playParams"] as? [String: Any]
                // Library IDs are different from catalog IDs. Never compare them as if they were the same.
                if let catalog = play?["catalogId"] as? String, validID(catalog) { ids.append(catalog) }
                else if row["type"] as? String == "songs", let id = row["id"] as? String, validID(id) { ids.append(id) }
                else if let id = row["id"] as? String { ids.append("library:" + String(id.prefix(200))) }
                else { throw MusicServicesFailure.message("Apple Music returned an unidentifiable playlist entry.") }
            }
            guard ids.count <= 10_000 else { throw MusicServicesFailure.message("This destination playlist is too large to verify safely.") }
            next = try nextPage(reply["next"], expectedPath: expected)
        }
        return ids
    }

    private static func nextPage(_ raw: Any?, expectedPath: String) throws -> String? {
        guard let raw, !(raw is NSNull) else { return nil }
        guard let raw = raw as? String, raw.utf8.count <= 4096,
              let result = URLComponents(string: raw.hasPrefix("/") ? "https://api.music.apple.com" + raw : raw),
              result.scheme == "https", result.host == "api.music.apple.com", result.port == nil,
              result.user == nil, result.password == nil, result.fragment == nil, result.path == expectedPath else {
            throw MusicServicesFailure.message("Apple Music returned an invalid playlist page.")
        }
        return result.percentEncodedPath + (result.percentEncodedQuery.map { "?" + $0 } ?? "")
    }

    @MainActor static func create(name: String, marker: String, access: @MainActor () throws -> Void) async throws -> String {
        let response = try await request("/v1/me/library/playlists", method: "POST", body: [
            "attributes": ["name": String(name.prefix(300)), "description": marker]
        ], access: access)
        guard let id = (response["data"] as? [[String: Any]])?.first?["id"] as? String, validID(id) else {
            throw MusicServicesFailure.message("Apple Music may have created the playlist, but its identity was not returned.")
        }
        return id
    }

    @MainActor static func append(_ ids: [String], to playlist: String, access: @MainActor () throws -> Void) async throws {
        guard validID(playlist), (1...100).contains(ids.count), ids.allSatisfy(validID) else {
            throw MusicServicesFailure.message("This playlist addition is invalid.")
        }
        _ = try await request("/v1/me/library/playlists/\(playlist)/tracks", method: "POST",
                              body: ["data": ids.map { ["id": $0, "type": "songs"] }], access: access)
    }

    @MainActor static func findCreatedPlaylist(marker: String, access: @MainActor () throws -> Void) async throws -> String? {
        var next: String? = "/v1/me/library/playlists?limit=100"
        var visited = Set<String>(), matches: [String] = []
        while let path = next {
            guard visited.insert(path).inserted, visited.count <= 100 else {
                throw MusicServicesFailure.message("Your library is too large to finish this verification. The transfer remains paused.")
            }
            let response = try await request(path, access: access)
            guard let rows = response["data"] as? [[String: Any]] else { throw MusicServicesFailure.message("Apple Music could not verify this transfer.") }
            for row in rows {
                guard let attrs = row["attributes"] as? [String: Any], let id = row["id"] as? String, validID(id) else { continue }
                let description = attrs["description"] as? [String: Any]
                if description?["standard"] as? String == marker || attrs["description"] as? String == marker { matches.append(id) }
            }
            next = try nextPage(response["next"], expectedPath: "/v1/me/library/playlists")
        }
        guard matches.count <= 1 else { throw MusicServicesFailure.message("More than one matching playlist exists. Check Apple Music before starting another transfer.") }
        return matches.first
    }
}

@MainActor final class MusicServicesModel: ObservableObject {
    static let shared = MusicServicesModel()
    let spotify = SpotifyLibraryConnection()
    @Published private(set) var records: [MusicTransferRecord] = []
    @Published private(set) var rows: [MusicTransferRow] = []
    @Published private(set) var busy = false
    @Published private(set) var reviewComplete = false
    @Published private(set) var progress = ""
    @Published private(set) var problem: String?
    @Published private(set) var completion: String?
    @Published private(set) var previewName: String?
    @Published private(set) var previewProvider = "spotify"
    @Published var destinationName = ""
    @Published var keepAdditions = false
    private var namespace: String?
    private weak var store: LibraryStore?
    private var accountEpoch: UUID?
    private var generation = UUID()
    private var snapshot: SpotifySourceSnapshot?
    private var existingRecordID: UUID?
    private var subscription: AnyCancellable?
    private var appleSubscription: AnyCancellable?
    private var destinationScope: MusicTransferDestinationScope?
    private var work: Task<Void, Never>?
    private var configurationWork: Task<Void, Never>?
    private var lastAutomaticCheck = Date.distantPast
    private var automaticChecks: [UUID: Date] = [:]

    init() {
        subscription = spotify.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }
    }

    var selectedCount: Int { rows.filter { $0.included && $0.selected != nil }.count }
    var unresolvedCount: Int { rows.filter { $0.included && $0.selected == nil }.count }
    var canApply: Bool { !busy && destinationIsCurrent && reviewComplete && selectedCount > 0 && unresolvedCount == 0 && !destinationName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    var isSyncPreview: Bool { existingRecordID != nil }
    var appleConnected: Bool {
        guard let store, store.accountContext == accountEpoch, !store.preview, !store.signingOut else { return false }
        return store.appleMusic.connected && MusicAuthorization.currentStatus == .authorized
    }
    var appleConnecting: Bool { store?.appleMusic.checking == true }
    private var destinationIsCurrent: Bool {
        guard let store, let destinationScope else { return false }
        return destinationScope.accepts(account: store.accountContext, contentEpoch: store.appleMusic.contentEpoch,
            connected: store.appleMusic.connected, authorized: MusicAuthorization.currentStatus == .authorized)
    }

    func bind(to store: LibraryStore) {
        if !store.preview && !store.signingOut { store.appleMusic.bind(to: store) }
        let next = !store.preview && !store.signingOut ? (store.session.map(OfflineLibrary.identity) ?? "device") : nil
        guard next != namespace || accountEpoch != store.accountContext else { return }
        retire()
        namespace = next; accountEpoch = store.accountContext
        self.store = store
        let context = store.accountContext
        spotify.contextIsCurrent = { [weak store] in
            guard let store else { return false }
            return store.accountContext == context && !store.preview && !store.signingOut
        }
        spotify.bind(namespace: next)
        guard let next else { return }
        appleSubscription = store.appleMusic.objectWillChange.sink { [weak self, weak store] _ in
            Task { @MainActor in
                guard let self, let store, self.accountEpoch == store.accountContext else { return }
                self.objectWillChange.send()
                if self.destinationScope != nil && !self.destinationIsCurrent {
                    let interrupted = self.busy || self.previewName != nil
                    self.cancelWork()
                    if interrupted { self.problem = "The Apple Music connection changed. Reconnect and review this transfer again. Unverified writes remain paused." }
                }
            }
        }
        do { records = try MusicServicesVault.load([MusicTransferRecord].self, namespace: next, item: "transfers") ?? [] }
        catch { problem = "Saved transfer history could not be read. No automatic sync will run." }
        if spotify.configuration == nil, let session = store.session {
            let epoch = generation
            configurationWork = Task { [weak self] in
                guard let self else { return }
                do {
                    let response: MusicServicesConfigurationReply = try await RustBridge.call("musicServicesConfiguration", session: session)
                    guard self.generation == epoch, response.spotify.configured,
                          let id = response.spotify.clientId,
                          let redirect = response.spotify.nativeRedirectUri ?? response.spotify.redirectUri else { return }
                    self.spotify.useServerConfiguration(SpotifyClientConfiguration(clientID: id, redirectURI: redirect))
                } catch { /* Missing registration is explained by the connection screen. */ }
            }
        }
    }

    func retire() {
        generation = UUID(); work?.cancel(); work = nil; configurationWork?.cancel(); configurationWork = nil
        spotify.retire()
        appleSubscription?.cancel(); appleSubscription = nil; destinationScope = nil
        namespace = nil; accountEpoch = nil; store = nil; records = []; rows = []; snapshot = nil; existingRecordID = nil
        busy = false; reviewComplete = false; progress = ""; problem = nil; completion = nil; previewName = nil; destinationName = ""; keepAdditions = false
        lastAutomaticCheck = .distantPast; automaticChecks = [:]
    }

    func disconnectSpotify() {
        cancelWork()
        rows = []; snapshot = nil; previewName = nil; completion = nil
        let retainedFiles = records.filter { $0.sourceProvider != "spotify" }
        var failure: Error?
        do { try spotify.disconnect() } catch { failure = error }
        records = retainedFiles
        do { try persist() } catch { failure = failure ?? error }
        problem = failure?.localizedDescription
    }

    private func check(_ epoch: UUID) throws {
        try Task.checkCancellation()
        guard generation == epoch, namespace != nil, let store,
              store.accountContext == accountEpoch, !store.preview, !store.signingOut,
              destinationIsCurrent else { throw CancellationError() }
    }
    private func persist() throws {
        guard let namespace, let store, store.accountContext == accountEpoch,
              !store.preview, !store.signingOut else { throw CancellationError() }
        try MusicServicesVault.save(records, namespace: namespace, item: "transfers")
    }

    func cancelWork() {
        work?.cancel(); work = nil
        generation = UUID()
        busy = false; reviewComplete = false; progress = ""
        rows = []; snapshot = nil; existingRecordID = nil; previewName = nil; destinationScope = nil
        // Pending effect records stay held. Cancellation is never treated as a remote rollback.
    }

    func connectApple() {
        guard !busy, namespace != nil, let store, store.accountContext == accountEpoch,
              !store.preview, !store.signingOut else { return }
        problem = nil; completion = nil
        store.appleMusic.bind(to: store)
        store.appleMusic.connect()
    }

    func prepare(_ source: SpotifyPlaylistReference, recordID: UUID? = nil, automatically: Bool = false) {
        guard !busy else { return }
        start { epoch in
            self.progress = "Reading Spotify playlist"
            let sourceSnapshot = try await self.spotify.snapshot(source)
            try self.check(epoch)
            let record = recordID.flatMap { id in self.records.first { $0.id == id } }
            if let record {
                guard record.pending == nil, record.spotifyAccountID == sourceSnapshot.accountID else {
                    throw MusicServicesFailure.message("This transfer is paused. Verify its earlier result before syncing.")
                }
            }
            try await self.review(sourceSnapshot, provider: "spotify", existing: record, epoch: epoch)
            if automatically, !self.rows.isEmpty {
                self.completion = "New songs are ready to review. Choose Add songs after checking their matches."
            }
        }
    }

    func importFile(_ data: Data, filename: String) {
        guard !busy else { return }
        start { epoch in
            guard data.count <= 1024 * 1024, let text = String(data: data, encoding: .utf8) else {
                throw MusicServicesFailure.message("Choose a UTF-8 CSV or JSON playlist file up to 1 MB.")
            }
            let format = filename.lowercased().hasSuffix(".csv") ? "csv" : "json"
            let imported: MusicServicesImport = try await RustBridge.call("musicServicesImport", fields: ["format": format, "text": text])
            try self.check(epoch)
            let name = imported.name.isEmpty ? URL(fileURLWithPath: filename).deletingPathExtension().lastPathComponent : imported.name
            let playlist = SpotifyPlaylistReference(id: "import-" + UUID().uuidString, title: name, count: imported.tracks.count, readable: true, snapshot: nil)
            let value = SpotifySourceSnapshot(playlist: playlist, accountID: "file", tracks: imported.tracks, revision: UUID().uuidString)
            try await self.review(value, provider: "file", existing: nil, epoch: epoch)
        }
    }

    private func review(_ source: SpotifySourceSnapshot, provider: String, existing: MusicTransferRecord?, epoch: UUID) async throws {
        try check(epoch)
        guard appleConnected else {
            throw MusicServicesFailure.message("Connect Apple Music, then choose this playlist again.")
        }
        let subscription = try await MusicSubscription.current
        try check(epoch)
        guard subscription.hasCloudLibraryEnabled else {
            throw MusicServicesFailure.message("Turn on Sync Library for your Apple Music account in the Music app's settings before copying playlists.")
        }
        let country = try await AppleMusicTransferAPI.storefront(access: { try self.check(epoch) })
        try check(epoch)
        let prior = existing?.previousIDs ?? []
        guard prior.count <= 10_000 else { throw MusicServicesFailure.message("This sync has reached its retained history limit. Keep this playlist and start a new destination.") }
        let additions: MusicServicesAdditions = try await RustBridge.call("musicServicesAdditions",
            fields: ["previous": prior, "current": source.tracks.map(\.id)])
        try check(epoch)
        guard additions.indices.allSatisfy({ source.tracks.indices.contains($0) }) else {
            throw MusicServicesFailure.message("The playlist review could not be validated.")
        }
        reviewComplete = false
        rows = []; snapshot = source; existingRecordID = existing?.id; previewName = source.playlist.title
        previewProvider = provider; destinationName = existing?.destinationName ?? source.playlist.title
        keepAdditions = existing?.keepAdditions ?? false; completion = nil
        var occurrences: [String: Int] = [:], occurrenceByIndex: [Int] = []
        for song in source.tracks {
            occurrences[song.id, default: 0] += 1
            occurrenceByIndex.append(occurrences[song.id]!)
        }
        var cache: [String: [MusicServiceTrack]] = [:]
        for (position, index) in additions.indices.enumerated() {
            try check(epoch)
            progress = "Matching \(position + 1) of \(additions.indices.count) songs"
            let sourceTrack = source.tracks[index]
            guard sourceTrack.canMatch else {
                rows.append(MusicTransferRow(id: index, source: sourceTrack, occurrence: occurrenceByIndex[index],
                    candidates: [], reason: "This source song is unavailable or has incomplete metadata.",
                    selectedID: nil, included: false))
                continue
            }
            let key = sourceTrack.id
            let candidates: [MusicServiceTrack]
            if let previous = cache[key] { candidates = previous }
            else {
                candidates = try await AppleMusicTransferAPI.candidates(for: sourceTrack, storefront: country, access: { try self.check(epoch) })
                try check(epoch); cache[key] = candidates
            }
            let match: MusicServicesMatch = try await RustBridge.call("musicServicesMatch",
                fields: ["source": sourceTrack.fields, "candidates": candidates.map(\.fields)])
            try check(epoch)
            let selected = match.kind == "matched" ? match.selectedId : nil
            rows.append(MusicTransferRow(id: index, source: sourceTrack, occurrence: occurrenceByIndex[index],
                candidates: candidates, reason: match.reason, selectedID: selected, included: !candidates.isEmpty))
        }
        reviewComplete = true
        if rows.isEmpty { completion = "This playlist has no new songs to copy." }
        else if selectedCount == 0 && rows.allSatisfy({ $0.candidates.isEmpty }) { problem = "None of these songs are currently available in your Apple Music catalog." }
    }

    func choose(rowID: Int, candidateID: String?) {
        guard !busy, let index = rows.firstIndex(where: { $0.id == rowID }) else { return }
        guard candidateID == nil || rows[index].candidates.contains(where: { $0.id == candidateID }) else { return }
        rows[index].selectedID = candidateID
        rows[index].included = candidateID != nil
    }
    func include(rowID: Int, value: Bool) {
        guard !busy, let index = rows.firstIndex(where: { $0.id == rowID }) else { return }
        rows[index].included = value
    }
    func applyReviewed() {
        guard canApply else { return }
        start(preservingDestination: true) { epoch in try await self.apply(epoch: epoch) }
    }

    private func apply(epoch: UUID) async throws {
        try check(epoch)
        guard let source = snapshot, let namespace, reviewComplete, selectedCount > 0, unresolvedCount == 0 else {
            throw MusicServicesFailure.message("Review the playlist matches before copying.")
        }
        if previewProvider == "spotify" {
            guard spotify.connected, spotify.accountID == source.accountID else {
                throw MusicServicesFailure.message("The Spotify account changed. Review the playlist again.")
            }
        }
        guard MusicAuthorization.currentStatus == .authorized else { throw MusicServicesFailure.message("Reconnect Apple Music before copying.") }
        let selected = rows.filter { $0.included && $0.selected != nil }
        let identifier: UUID
        if let existingRecordID { identifier = existingRecordID }
        else {
            guard records.count < 32 else { throw MusicServicesFailure.message("Remove an old transfer record before starting another. Your playlists remain in Apple Music.") }
            let record = MusicTransferRecord(id: UUID(), sourceProvider: previewProvider,
                spotifyAccountID: previewProvider == "spotify" ? source.accountID : nil,
                sourceID: source.playlist.id, sourceName: source.playlist.title, sourceRevision: source.revision,
                destinationID: nil, destinationName: String(destinationName.trimmingCharacters(in: .whitespacesAndNewlines).prefix(300)),
                highWater: [:], pending: nil, keepAdditions: previewProvider == "spotify" && keepAdditions,
                lastCompletedAt: nil, lastProblem: nil)
            identifier = record.id; records.append(record); existingRecordID = identifier
            try persist()
        }
        guard var index = records.firstIndex(where: { $0.id == identifier }), records[index].pending == nil else {
            throw MusicServicesFailure.message("This transfer has an unverified earlier result. Check it before trying again.")
        }
        var highWater = records[index].highWater
        for row in selected { highWater[row.source.id] = max(highWater[row.source.id] ?? 0, row.occurrence) }
        guard highWater.values.reduce(0, +) <= 10_000 else {
            throw MusicServicesFailure.message("This sync has reached its retained history limit. Keep this playlist and start a new destination.")
        }
        if records[index].destinationID == nil {
            progress = "Creating your Apple Music playlist"
            records[index].pending = MusicTransferPending(kind: .create, before: [], intended: [], highWaterAfter: records[index].highWater, createdAt: Date())
            try persist()
            let name = records[index].destinationName, marker = records[index].marker
            do {
                let id = try await AppleMusicTransferAPI.create(name: name, marker: marker, access: { try self.check(epoch) })
                try check(epoch)
                guard self.namespace == namespace, let current = records.firstIndex(where: { $0.id == identifier }) else { throw CancellationError() }
                index = current
                records[index].destinationID = id; records[index].pending = nil
                try persist()
            } catch {
                if generation == epoch { records[index].lastProblem = "Apple Music may have created this playlist. Check the result before starting another copy."; try? persist() }
                throw error
            }
        }
        guard let destination = records[index].destinationID else { throw MusicServicesFailure.message("The destination playlist could not be identified.") }
        var completed = 0
        for start in stride(from: 0, to: selected.count, by: 100) {
            try check(epoch)
            guard let current = records.firstIndex(where: { $0.id == identifier }), records[current].pending == nil else { throw CancellationError() }
            index = current
            let batch = Array(selected[start..<min(selected.count, start + 100)])
            let ids = batch.compactMap(\.selectedID)
            let before = try await AppleMusicTransferAPI.destinationTracks(destination, access: { try self.check(epoch) })
            try check(epoch)
            var nextWater = records[index].highWater
            for row in batch { nextWater[row.source.id] = max(nextWater[row.source.id] ?? 0, row.occurrence) }
            progress = "Copying songs \(start + 1)–\(start + batch.count) of \(selected.count)"
            records[index].pending = MusicTransferPending(kind: .append, before: before, intended: ids, highWaterAfter: nextWater, createdAt: Date())
            try persist()
            do {
                try await AppleMusicTransferAPI.append(ids, to: destination, access: { try self.check(epoch) })
                try check(epoch)
                records[index].highWater = nextWater; records[index].pending = nil
                records[index].sourceRevision = source.revision; records[index].lastCompletedAt = Date()
                records[index].lastProblem = nil
                try persist()
                completed += ids.count
            } catch {
                if generation == epoch {
                    records[index].lastProblem = "Apple Music may have received these songs. Automatic retries are paused until the result is verified."
                    try? persist()
                }
                throw error
            }
        }
        records[index].keepAdditions = previewProvider == "spotify" && keepAdditions
        try persist()
        completion = "\(completed) \(completed == 1 ? "song was" : "songs were") copied to \(records[index].destinationName)."
        rows = []; snapshot = nil; previewName = nil; existingRecordID = nil
    }

    func reconcile(_ id: UUID) {
        guard !busy else { return }
        start { epoch in
            guard let index = self.records.firstIndex(where: { $0.id == id }), let pending = self.records[index].pending else { return }
            self.progress = "Checking Apple Music"
            switch pending.kind {
            case .create:
                let destination = try await AppleMusicTransferAPI.findCreatedPlaylist(marker: self.records[index].marker, access: { try self.check(epoch) })
                try self.check(epoch)
                guard let destination else {
                    throw MusicServicesFailure.message("Apple Music has not returned a matching playlist. This transfer remains paused to avoid a duplicate.")
                }
                self.records[index].destinationID = destination
            case .append:
                guard let destination = self.records[index].destinationID else { throw MusicServicesFailure.message("The destination playlist is unknown.") }
                let actual = try await AppleMusicTransferAPI.destinationTracks(destination, access: { try self.check(epoch) })
                try self.check(epoch)
                guard Self.confirmsAppend(before: pending.before, intended: pending.intended, actual: actual) else {
                    throw MusicServicesFailure.message("The playlist does not exactly confirm this addition. Check it in Apple Music. Bluefin will not repeat the uncertain write.")
                }
                self.records[index].highWater = pending.highWaterAfter
                self.records[index].lastCompletedAt = Date()
            }
            self.records[index].pending = nil; self.records[index].lastProblem = nil
            try self.persist()
            self.completion = "The previous result was verified. Choose Sync now to review any remaining songs."
        }
    }

    nonisolated static func confirmsAppend(before: [String], intended: [String], actual: [String]) -> Bool {
        !intended.isEmpty && actual == before + intended
    }

    func setAutomatic(_ id: UUID, enabled: Bool) {
        guard !busy, let index = records.firstIndex(where: { $0.id == id }), records[index].sourceProvider == "spotify",
              records[index].pending == nil else { return }
        records[index].keepAdditions = enabled
        do { try persist() } catch { records[index].keepAdditions = false; problem = error.localizedDescription }
    }

    func sync(_ record: MusicTransferRecord) {
        prepare(SpotifyPlaylistReference(id: record.sourceID, title: record.sourceName, count: nil, readable: true, snapshot: nil), recordID: record.id)
    }

    func foregroundRefresh() {
        guard !busy, previewName == nil, spotify.connected, appleConnected,
              Date().timeIntervalSince(lastAutomaticCheck) >= 60,
              let record = records.first(where: {
                  $0.keepAdditions && $0.pending == nil && $0.spotifyAccountID == spotify.accountID &&
                  Date().timeIntervalSince(automaticChecks[$0.id] ?? .distantPast) >= 900
              }) else { return }
        lastAutomaticCheck = Date()
        automaticChecks[record.id] = Date()
        prepare(SpotifyPlaylistReference(id: record.sourceID, title: record.sourceName, count: nil, readable: true, snapshot: nil),
                recordID: record.id, automatically: true)
    }

    func forget(_ id: UUID) {
        guard !busy else { return }
        let previous = records
        records.removeAll { $0.id == id }
        do { try persist() } catch { records = previous; problem = error.localizedDescription }
    }

    private func start(preservingDestination: Bool = false, _ operation: @escaping (UUID) async throws -> Void) {
        guard !busy, namespace != nil, let store, store.accountContext == accountEpoch,
              !store.preview, !store.signingOut else { return }
        if preservingDestination {
            guard destinationIsCurrent else {
                cancelWork(); problem = "Reconnect Apple Music and review the playlist again."
                return
            }
        } else {
            guard let scope = MusicTransferDestinationScope(account: store.accountContext,
                contentEpoch: store.appleMusic.contentEpoch, connected: store.appleMusic.connected,
                authorized: MusicAuthorization.currentStatus == .authorized) else {
                problem = "Connect Apple Music before preparing or verifying a playlist transfer."
                return
            }
            destinationScope = scope
        }
        let epoch = generation
        busy = true; problem = nil; completion = nil
        work = Task { [weak self] in
            guard let self else { return }
            defer { if self.generation == epoch { self.busy = false; self.progress = ""; self.work = nil } }
            do { try self.check(epoch); try await operation(epoch) }
            catch is CancellationError {}
            catch { if self.generation == epoch { self.problem = error.localizedDescription } }
        }
    }
}
