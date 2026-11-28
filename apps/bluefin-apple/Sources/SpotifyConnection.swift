import Foundation
import Combine
import CryptoKit
import Security

enum MusicServicesFailure: LocalizedError {
    case message(String)
    var errorDescription: String? { if case let .message(value) = self { return value }; return nil }
}

/// Public OAuth configuration, never a client secret.
struct SpotifyClientConfiguration: Codable, Equatable {
    var clientID: String
    var redirectURI: String
    var verifiedNativeCallback: Bool = false

    var isValid: Bool {
        guard clientID.utf8.count == 32, clientID.utf8.allSatisfy({ $0.isHexDigitASCII }),
              let url = URLComponents(string: redirectURI), url.scheme == "https",
              let host = url.host, !host.isEmpty, url.user == nil, url.password == nil,
              url.port == nil || url.port == 443, url.query == nil, url.fragment == nil,
              !url.path.isEmpty, redirectURI.utf8.count <= 2048 else { return false }
        return url.url != nil
    }

    static var bundled: Self? {
        guard let id = Bundle.main.object(forInfoDictionaryKey: "BluefinSpotifyClientID") as? String,
              let redirect = Bundle.main.object(forInfoDictionaryKey: "BluefinSpotifyRedirectURI") as? String else { return nil }
        let value = Self(clientID: id, redirectURI: redirect,
                         verifiedNativeCallback: Bundle.main.object(forInfoDictionaryKey: "BluefinSpotifyNativeCallbackEnabled") as? Bool == true)
        return value.isValid ? value : nil
    }
}

private extension UInt8 {
    var isHexDigitASCII: Bool { (48...57).contains(self) || (65...70).contains(self) || (97...102).contains(self) }
}

struct SpotifyAuthorizationAttempt: Codable {
    let state: String
    let verifier: String
    let configuration: SpotifyClientConfiguration
    let expiresAt: Date

    static func make(configuration: SpotifyClientConfiguration, now: Date = Date()) throws -> Self {
        guard configuration.isValid else { throw MusicServicesFailure.message("Spotify needs a registered client ID and HTTPS return address.") }
        func random() throws -> String {
            var bytes = [UInt8](repeating: 0, count: 32)
            guard SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes) == errSecSuccess else {
                throw MusicServicesFailure.message("A secure sign-in could not be started. Try again.")
            }
            return Data(bytes).base64URLEncoded
        }
        return try Self(state: "bluefin-native-" + random(), verifier: random(), configuration: configuration,
                        expiresAt: now.addingTimeInterval(600))
    }

    var authorizationURL: URL {
        var url = URLComponents(string: "https://accounts.spotify.com/authorize")!
        url.queryItems = [
            URLQueryItem(name: "client_id", value: configuration.clientID),
            URLQueryItem(name: "response_type", value: "code"),
            URLQueryItem(name: "redirect_uri", value: configuration.redirectURI),
            URLQueryItem(name: "state", value: state),
            URLQueryItem(name: "code_challenge_method", value: "S256"),
            URLQueryItem(name: "code_challenge", value: Data(SHA256.hash(data: Data(verifier.utf8))).base64URLEncoded),
            URLQueryItem(name: "scope", value: "playlist-read-private playlist-read-collaborative user-library-read"),
            URLQueryItem(name: "show_dialog", value: "true")
        ]
        return url.url!
    }

    /// Matching state alone is insufficient. The complete registered destination must match.
    func authorizationCode(from value: String, now: Date = Date()) throws -> String {
        guard now < expiresAt else { throw MusicServicesFailure.message("This Spotify sign-in expired. Start again.") }
        guard value.utf8.count <= 8192,
              let result = URLComponents(string: value.trimmingCharacters(in: .whitespacesAndNewlines)),
              let expected = URLComponents(string: configuration.redirectURI),
              result.scheme == expected.scheme, result.host?.lowercased() == expected.host?.lowercased(),
              result.port == expected.port, result.path == expected.path,
              result.user == nil, result.password == nil, result.fragment == nil else {
            throw MusicServicesFailure.message("Paste the complete return address from this Spotify sign-in.")
        }
        let items = result.queryItems ?? []
        let states = items.filter { $0.name == "state" }
        guard states.count == 1, states[0].value == state else {
            throw MusicServicesFailure.message("This return address belongs to another sign-in. Start again here.")
        }
        guard !items.contains(where: { $0.name == "error" }) else {
            throw MusicServicesFailure.message("Spotify access was not approved. You can try connecting again.")
        }
        let codes = items.filter { $0.name == "code" }
        guard codes.count == 1, let code = codes[0].value, !code.isEmpty, code.utf8.count <= 4096,
              !code.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }) else {
            throw MusicServicesFailure.message("Spotify did not return a valid sign-in code. Start again.")
        }
        return code
    }
}

private extension Data {
    var base64URLEncoded: String {
        base64EncodedString().replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
    }
}

/// Provider credentials and transfer checkpoints are device-only and scoped to one Bluefin identity.
enum MusicServicesVault {
    private static let service = "org.glopyglerky.bluefin.music-services"

    private static func query(namespace: String, item: String) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
         kSecAttrAccount as String: namespace + "." + item]
    }
    static func load<T: Decodable>(_ type: T.Type, namespace: String, item: String) throws -> T? {
        var query = query(namespace: namespace, item: item)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else {
            throw MusicServicesFailure.message("Your saved music connection is unavailable. Unlock this device and try again.")
        }
        return try JSONDecoder().decode(type, from: data)
    }
    static func save<T: Encodable>(_ value: T, namespace: String, item: String) throws {
        let data = try JSONEncoder().encode(value)
        guard data.count <= 2 * 1024 * 1024 else { throw MusicServicesFailure.message("This music history is too large to save safely.") }
        var query = query(namespace: namespace, item: item)
        let update = [kSecValueData as String: data]
        let status = SecItemUpdate(query as CFDictionary, update as CFDictionary)
        if status == errSecItemNotFound {
            query[kSecValueData as String] = data
            query[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            guard SecItemAdd(query as CFDictionary, nil) == errSecSuccess else {
                throw MusicServicesFailure.message("The music connection could not be saved securely.")
            }
        } else if status != errSecSuccess {
            throw MusicServicesFailure.message("The music connection could not be saved securely.")
        }
    }
    static func remove(namespace: String, item: String) throws {
        let status = SecItemDelete(query(namespace: namespace, item: item) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw MusicServicesFailure.message("The saved music connection could not be removed. Unlock and try again.")
        }
    }
}

struct SpotifyPlaylistReference: Identifiable, Equatable {
    let id: String
    let title: String
    let count: Int?
    let readable: Bool
    let snapshot: String?
    var isLikedSongs: Bool { id == "liked-songs" }
    static let likedSongs = Self(id: "liked-songs", title: "Liked Songs", count: nil, readable: true, snapshot: nil)
}

struct SpotifySourceSnapshot {
    let playlist: SpotifyPlaylistReference
    let accountID: String
    let tracks: [MusicServiceTrack]
    let revision: String
}

private struct SpotifyCredential: Codable {
    var accessToken: String
    var refreshToken: String
    var expiresAt: Date
    var configuration: SpotifyClientConfiguration
    var accountID: String
    var displayName: String
}

private final class SpotifyNoRedirects: NSObject, URLSessionTaskDelegate {
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}

@MainActor final class SpotifyLibraryConnection: ObservableObject {
    @Published private(set) var configuration: SpotifyClientConfiguration?
    @Published private(set) var connected = false
    @Published private(set) var busy = false
    @Published private(set) var displayName = ""
    @Published private(set) var accountID: String?
    @Published private(set) var playlists: [SpotifyPlaylistReference] = []
    @Published private(set) var hasMorePlaylists = false
    @Published private(set) var authorizationURL: URL?
    @Published private(set) var problem: String?
    private(set) var namespace: String?
    private(set) var generation = UUID()
    var contextIsCurrent: () -> Bool = { false }
    private var credential: SpotifyCredential?
    private var attempt: SpotifyAuthorizationAttempt?
    private var nextPlaylists: String?
    private let transport: URLSession
    private var restoreTask: Task<Void, Never>?
    private var refreshTask: Task<SpotifyCredential, Error>?

    init() {
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        config.timeoutIntervalForRequest = 30
        config.timeoutIntervalForResource = 45
        transport = URLSession(configuration: config, delegate: SpotifyNoRedirects(), delegateQueue: nil)
    }

    func bind(namespace: String?) {
        guard namespace != self.namespace else { return }
        retire()
        self.namespace = namespace
        guard let namespace else { return }
        do {
            configuration = try MusicServicesVault.load(SpotifyClientConfiguration.self, namespace: namespace, item: "spotify-config") ?? .bundled
            if configuration?.isValid != true { configuration = nil }
            attempt = try MusicServicesVault.load(SpotifyAuthorizationAttempt.self, namespace: namespace, item: "spotify-attempt")
            if let attempt, attempt.expiresAt > Date() { authorizationURL = attempt.authorizationURL }
            else { attempt = nil; try MusicServicesVault.remove(namespace: namespace, item: "spotify-attempt") }
            let disabled = try MusicServicesVault.load(Bool.self, namespace: namespace, item: "spotify-disabled") ?? false
            credential = disabled ? nil : try MusicServicesVault.load(SpotifyCredential.self, namespace: namespace, item: "spotify")
            if credential != nil {
                let epoch = generation
                restoreTask = Task { [weak self] in
                    guard let self else { return }
                    self.busy = true
                    defer { if self.generation == epoch { self.busy = false } }
                    do { try await self.verify(epoch: epoch) }
                    catch is CancellationError {}
                    catch { if self.generation == epoch { self.problem = error.localizedDescription } }
                }
            }
        } catch { problem = error.localizedDescription }
    }

    func retire() {
        generation = UUID()
        restoreTask?.cancel(); restoreTask = nil
        refreshTask?.cancel(); refreshTask = nil
        namespace = nil; configuration = nil; credential = nil; attempt = nil
        connected = false; busy = false; displayName = ""; accountID = nil
        playlists = []; nextPlaylists = nil; hasMorePlaylists = false
        authorizationURL = nil; problem = nil
    }

    func configure(_ value: SpotifyClientConfiguration) throws {
        guard let namespace, value.isValid else {
            throw MusicServicesFailure.message("Enter the public Spotify client ID and its exact registered HTTPS return address.")
        }
        guard !busy, !connected, credential == nil else {
            throw MusicServicesFailure.message("Disconnect Spotify before changing its registration.")
        }
        try MusicServicesVault.remove(namespace: namespace, item: "spotify-attempt")
        try MusicServicesVault.save(value, namespace: namespace, item: "spotify-config")
        configuration = value; attempt = nil; authorizationURL = nil; problem = nil
    }

    func useServerConfiguration(_ value: SpotifyClientConfiguration) {
        guard configuration == nil, !connected, credential == nil, value.isValid else { return }
        configuration = value
    }

    @discardableResult func beginAuthorization() throws -> URL {
        guard let namespace, let configuration, !busy, !connected else {
            throw MusicServicesFailure.message("Spotify account connection needs server setup before sign-in.")
        }
        let value = try SpotifyAuthorizationAttempt.make(configuration: configuration)
        try MusicServicesVault.save(value, namespace: namespace, item: "spotify-attempt")
        attempt = value; authorizationURL = value.authorizationURL; problem = nil
        return value.authorizationURL
    }

    func cancelAuthorization() throws {
        guard let namespace else { return }
        try MusicServicesVault.remove(namespace: namespace, item: "spotify-attempt")
        attempt = nil; authorizationURL = nil
    }

    func finishAuthorization(_ returnedURL: String) async {
        guard !busy, let namespace, let attempt else { return }
        let epoch = generation
        busy = true; problem = nil
        defer { if generation == epoch { busy = false } }
        do {
            let code = try attempt.authorizationCode(from: returnedURL)
            // Consume before exchange. A lost exchange requires a fresh authorization.
            try MusicServicesVault.remove(namespace: namespace, item: "spotify-attempt")
            self.attempt = nil; authorizationURL = nil
            let reply = try await tokenRequest([
                "grant_type": "authorization_code", "client_id": attempt.configuration.clientID,
                "code": code, "redirect_uri": attempt.configuration.redirectURI,
                "code_verifier": attempt.verifier
            ], epoch: epoch)
            guard let token = reply["access_token"] as? String, !token.isEmpty, token.utf8.count <= 8192,
                  let refresh = reply["refresh_token"] as? String, !refresh.isEmpty, refresh.utf8.count <= 8192 else {
                throw MusicServicesFailure.message("Spotify did not provide a renewable account connection. Reconnect and approve library access.")
            }
            if let scope = reply["scope"] as? String {
                let scopes = Set(scope.split(separator: " ").map(String.init))
                guard Set(["playlist-read-private", "playlist-read-collaborative", "user-library-read"]).isSubset(of: scopes) else {
                    throw MusicServicesFailure.message("Spotify did not grant the requested library permissions. Connect again to choose them.")
                }
            }
            credential = SpotifyCredential(accessToken: token, refreshToken: refresh,
                expiresAt: Date().addingTimeInterval(Self.expiry(reply)), configuration: attempt.configuration,
                accountID: "", displayName: "")
            try await verify(epoch: epoch)
        } catch is CancellationError {}
        catch {
            if generation == epoch {
                credential = nil; connected = false; accountID = nil; displayName = ""
                problem = error.localizedDescription
            }
        }
    }

    private static func expiry(_ reply: [String: Any]) -> TimeInterval {
        min(86400, max(60, (reply["expires_in"] as? NSNumber)?.doubleValue ?? 3600))
    }

    private func check(_ epoch: UUID) throws {
        try Task.checkCancellation()
        guard generation == epoch, namespace != nil, contextIsCurrent() else { throw CancellationError() }
    }

    private func verify(epoch: UUID) async throws {
        let profile = try await get("/v1/me", epoch: epoch)
        try check(epoch)
        guard let id = profile["id"] as? String, !id.isEmpty, id.utf8.count <= 256,
              var value = credential, let namespace else {
            throw MusicServicesFailure.message("Spotify could not verify this account.")
        }
        if !value.accountID.isEmpty, value.accountID != id {
            throw MusicServicesFailure.message("The Spotify account changed. Disconnect, then connect the account you want.")
        }
        value.accountID = id
        value.displayName = (profile["display_name"] as? String).flatMap { $0.isEmpty ? nil : String($0.prefix(160)) } ?? id
        try MusicServicesVault.save(value, namespace: namespace, item: "spotify")
        try MusicServicesVault.remove(namespace: namespace, item: "spotify-disabled")
        credential = value; accountID = id; displayName = value.displayName; connected = true; problem = nil
    }

    func disconnect() throws {
        guard let namespace else { return }
        let oldNamespace = namespace, oldConfiguration = configuration
        retire()
        self.namespace = oldNamespace; configuration = oldConfiguration
        var failure: Error?
        // This retained opt-out prevents a failed deletion from silently restoring access.
        do { try MusicServicesVault.save(true, namespace: oldNamespace, item: "spotify-disabled") } catch { failure = error }
        for item in ["spotify", "spotify-attempt"] {
            do { try MusicServicesVault.remove(namespace: oldNamespace, item: item) } catch { failure = failure ?? error }
        }
        if let failure { throw failure }
    }

    func loadPlaylists(append: Bool = false) async {
        guard connected, !busy else { return }
        let epoch = generation
        busy = true; problem = nil
        defer { if generation == epoch { busy = false } }
        do {
            if !append { playlists = []; nextPlaylists = nil }
            guard !append || nextPlaylists != nil else { return }
            let response = try await get(append ? nextPlaylists! : "/v1/me/playlists?limit=50", epoch: epoch)
            try check(epoch)
            guard let items = response["items"] as? [[String: Any]] else { throw MusicServicesFailure.message("Spotify returned an unreadable playlist list.") }
            let rows = items.compactMap { row -> SpotifyPlaylistReference? in
                guard let id = row["id"] as? String, Self.validID(id), let name = row["name"] as? String else { return nil }
                let owner = (row["owner"] as? [String: Any])?["id"] as? String
                let count = ((row["items"] ?? row["tracks"]) as? [String: Any])?["total"] as? Int
                return SpotifyPlaylistReference(id: id, title: String(name.prefix(300)), count: count,
                    readable: owner == accountID || row["collaborative"] as? Bool == true, snapshot: row["snapshot_id"] as? String)
            }
            let existing = Set(playlists.map(\.id))
            playlists += rows.filter { !existing.contains($0.id) }
            nextPlaylists = try Self.next(response["next"], expectedPath: "/v1/me/playlists")
            hasMorePlaylists = nextPlaylists != nil
        } catch is CancellationError {}
        catch { if generation == epoch { problem = error.localizedDescription } }
    }

    func snapshot(_ playlist: SpotifyPlaylistReference) async throws -> SpotifySourceSnapshot {
        guard connected, let accountID, playlist.readable else {
            throw MusicServicesFailure.message("Spotify allows this connection to read your own and collaborative playlists.")
        }
        let epoch = generation
        var revision = ""
        if !playlist.isLikedSongs {
            guard Self.validID(playlist.id) else { throw MusicServicesFailure.message("This playlist is unavailable.") }
            let before = try await get("/v1/playlists/" + playlist.id, epoch: epoch)
            guard let snapshot = before["snapshot_id"] as? String, !snapshot.isEmpty else {
                throw MusicServicesFailure.message("Spotify could not verify this playlist's version.")
            }
            revision = snapshot
        }
        let path = playlist.isLikedSongs ? "/v1/me/tracks" : "/v1/playlists/" + playlist.id + "/items"
        var next: String? = path + "?limit=50"
        var visited = Set<String>()
        var tracks: [MusicServiceTrack] = []
        var firstSignature: String?
        var expectedTotal: Int?
        while let current = next {
            try check(epoch)
            guard visited.insert(current).inserted, visited.count <= 101 else {
                throw MusicServicesFailure.message("Spotify returned a repeating library page. Try refreshing the playlist.")
            }
            let response = try await get(current, epoch: epoch)
            guard let rows = response["items"] as? [[String: Any]] else { throw MusicServicesFailure.message("Spotify returned an unreadable playlist page.") }
            if let total = response["total"] as? Int, total > 5000 { throw MusicServicesFailure.message("Choose a playlist with up to 5,000 songs for this transfer.") }
            if tracks.isEmpty {
                expectedTotal = response["total"] as? Int
                firstSignature = Self.pageSignature(response)
            }
            if let total = response["total"] as? Int, let expectedTotal, total != expectedTotal {
                throw MusicServicesFailure.message("This playlist changed while it loaded. Review it again before copying.")
            }
            guard tracks.count + rows.count <= 5000 else {
                throw MusicServicesFailure.message("Choose a playlist with up to 5,000 songs for this transfer.")
            }
            for row in rows {
                let item = (row["item"] ?? row["track"]) as? [String: Any]
                tracks.append(Self.track(item, ordinal: tracks.count))
            }
            next = try Self.next(response["next"], expectedPath: path)
        }
        if playlist.isLikedSongs {
            let after = try await get(path + "?limit=50", epoch: epoch)
            guard Self.pageSignature(after) == firstSignature else {
                throw MusicServicesFailure.message("Your Liked Songs changed while they loaded. Review them again.")
            }
            revision = Self.digest(tracks.map(\.id).joined(separator: "\u{0}"))
        } else {
            let after = try await get("/v1/playlists/" + playlist.id, epoch: epoch)
            guard after["snapshot_id"] as? String == revision else {
                throw MusicServicesFailure.message("This playlist changed while it loaded. Review it again before copying.")
            }
        }
        try check(epoch)
        return SpotifySourceSnapshot(playlist: playlist, accountID: accountID, tracks: tracks, revision: revision)
    }

    nonisolated static func validID(_ value: String) -> Bool {
        (1...128).contains(value.utf8.count) && value.utf8.allSatisfy { (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) }
    }
    nonisolated static func next(_ raw: Any?, expectedPath: String) throws -> String? {
        guard let raw, !(raw is NSNull) else { return nil }
        guard let value = raw as? String, value.utf8.count <= 4096, let url = URLComponents(string: value),
              url.scheme == "https", url.host == "api.spotify.com", url.port == nil,
              url.user == nil, url.password == nil, url.fragment == nil, url.path == expectedPath else {
            throw MusicServicesFailure.message("Spotify returned an invalid library page.")
        }
        return value
    }
    nonisolated static func track(_ value: [String: Any]?, ordinal: Int) -> MusicServiceTrack {
        guard let value else {
            return MusicServiceTrack(id: "unavailable-\(ordinal)", title: "Unavailable song", artists: [], playable: false)
        }
        let identifier = value["id"] as? String
        let artists = (value["artists"] as? [[String: Any]] ?? []).compactMap { $0["name"] as? String }
        let valid = value["type"] as? String == "track" && value["is_local"] as? Bool != true &&
            value["is_playable"] as? Bool != false && identifier.map(validID) == true
        var track = MusicServiceTrack(id: identifier ?? "unavailable-\(ordinal)", title: value["name"] as? String ?? "Unavailable song",
            artists: artists, isrc: (value["external_ids"] as? [String: Any])?["isrc"] as? String,
            durationMs: value["duration_ms"] as? Int, explicit: value["explicit"] as? Bool,
            playable: valid ? value["is_playable"] as? Bool : false)
        if !track.canMatch {
            // Bounded display text is not promoted into a replacement recording identity.
            track.playable = false
            track.title = String(track.title.prefix(500))
            track.artists = Array(track.artists.prefix(16)).map { String($0.prefix(300)) }
        }
        return track
    }
    private static func pageSignature(_ page: [String: Any]) -> String {
        let rows = (page["items"] as? [[String: Any]] ?? []).map { item -> String in
            let track = (item["item"] ?? item["track"]) as? [String: Any]
            return (track?["id"] as? String ?? "") + "|" + (item["added_at"] as? String ?? "")
        }
        return digest(String(page["total"] as? Int ?? -1) + "\u{0}" + rows.joined(separator: "\u{0}"))
    }
    private static func digest(_ value: String) -> String { SHA256.hash(data: Data(value.utf8)).map { String(format: "%02x", $0) }.joined() }

    private func get(_ path: String, epoch: UUID, refresh: Bool = true) async throws -> [String: Any] {
        try check(epoch)
        guard credential != nil else { throw MusicServicesFailure.message("Connect Spotify to read your music library.") }
        if credential!.expiresAt <= Date().addingTimeInterval(60) { try await renew(epoch: epoch) }
        guard let credential else { throw CancellationError() }
        let raw = path.hasPrefix("https://") ? path : "https://api.spotify.com" + path
        guard let url = URLComponents(string: raw), url.scheme == "https", url.host == "api.spotify.com",
              url.user == nil, url.password == nil, url.port == nil, url.fragment == nil,
              url.path.hasPrefix("/v1/"), let endpoint = url.url else {
            throw MusicServicesFailure.message("This Spotify request is invalid.")
        }
        var request = URLRequest(url: endpoint)
        request.setValue("Bearer " + credential.accessToken, forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        let (data, response) = try await transport.data(for: request)
        try check(epoch)
        guard let response = response as? HTTPURLResponse else { throw MusicServicesFailure.message("Spotify did not return a response.") }
        if response.statusCode == 401, refresh {
            try await renew(epoch: epoch)
            return try await get(path, epoch: epoch, refresh: false)
        }
        try Self.checkResponse(response, data: data)
        guard let value = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw MusicServicesFailure.message("Spotify returned an unreadable library response.")
        }
        return value
    }

    private func renew(epoch: UUID) async throws {
        if let refreshTask {
            let updated = try await refreshTask.value
            try check(epoch)
            credential = updated
            return
        }
        guard let current = credential, let namespace else { throw MusicServicesFailure.message("Reconnect Spotify to continue.") }
        let task = Task<SpotifyCredential, Error> { [weak self] in
            guard let self else { throw CancellationError() }
            let response = try await self.tokenRequest(["grant_type": "refresh_token", "refresh_token": current.refreshToken,
                "client_id": current.configuration.clientID], epoch: epoch)
            try self.check(epoch)
            guard let token = response["access_token"] as? String, !token.isEmpty, token.utf8.count <= 8192 else {
                throw MusicServicesFailure.message("Spotify access expired. Connect again to continue.")
            }
            var updated = current
            updated.accessToken = token
            if let refresh = response["refresh_token"] as? String, !refresh.isEmpty, refresh.utf8.count <= 8192 { updated.refreshToken = refresh }
            updated.expiresAt = Date().addingTimeInterval(Self.expiry(response))
            if !updated.accountID.isEmpty { try MusicServicesVault.save(updated, namespace: namespace, item: "spotify") }
            return updated
        }
        refreshTask = task
        defer { if generation == epoch { refreshTask = nil } }
        do {
            let updated = try await task.value
            try check(epoch)
            credential = updated
        } catch {
            if generation == epoch { connected = false }
            throw error
        }
    }

    private func tokenRequest(_ fields: [String: String], epoch: UUID) async throws -> [String: Any] {
        try check(epoch)
        var request = URLRequest(url: URL(string: "https://accounts.spotify.com/api/token")!)
        request.httpMethod = "POST"
        request.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
        var encoded = URLComponents()
        encoded.queryItems = fields.sorted(by: { $0.key < $1.key }).map { URLQueryItem(name: $0.key, value: $0.value) }
        request.httpBody = encoded.percentEncodedQuery?.replacingOccurrences(of: "+", with: "%2B").data(using: .utf8)
        let (data, response) = try await transport.data(for: request)
        try check(epoch)
        guard let response = response as? HTTPURLResponse else { throw MusicServicesFailure.message("Spotify sign-in could not be verified.") }
        try Self.checkResponse(response, data: data)
        guard let value = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw MusicServicesFailure.message("Spotify returned an unreadable sign-in response.")
        }
        return value
    }

    private static func checkResponse(_ response: HTTPURLResponse, data: Data) throws {
        guard data.count <= 4 * 1024 * 1024 else { throw MusicServicesFailure.message("Spotify returned too much data. Choose a smaller playlist.") }
        switch response.statusCode {
        case 200..<300: return
        case 401: throw MusicServicesFailure.message("Spotify access expired. Disconnect and connect again.")
        case 403: throw MusicServicesFailure.message("Spotify has not granted this app access to your account or this playlist. Development apps require the account to be approved by the app owner.")
        case 404: throw MusicServicesFailure.message("This Spotify playlist is no longer available to your account.")
        case 429:
            let wait = min(3600, max(1, Int(response.value(forHTTPHeaderField: "Retry-After") ?? "") ?? 60))
            throw MusicServicesFailure.message("Spotify asked Bluefin to wait. Try again in \(wait) seconds.")
        default: throw MusicServicesFailure.message("Spotify could not complete this request. Check your connection and try again.")
        }
    }
}
