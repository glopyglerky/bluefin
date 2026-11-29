import Foundation
import SwiftUI
import CryptoKit

@MainActor final class LibraryStore: ObservableObject {
    @Published var session = SessionVault.load()
    @Published var preview = false
    @Published var meshPairing: MeshPairingPresentation?
    @Published private(set) var meshConnectionState: MeshConnectionRecovery.State = .idle
    @Published private(set) var signingOut = false
    @Published var home = HomePage(resume: [], latest: [], nextUp: [])
    @Published private(set) var initialHomeLoaded = false
    @Published private(set) var homeFromCatalog = false
    @Published private var homeLibraryUnavailable = false
    @Published private(set) var searchHistoryGeneration: Int64?
    @Published private(set) var homeHistoryProblem: String?
    @Published private(set) var clearingHomeHistory = false
    var searchHistoryAvailable: Bool { searchHistoryGeneration != nil && !preview && session != nil }
    private var homeRevision = UUID()
    private var recommendationRequest: UUID?
    private var lastHomeSearch: (key: String, date: Date)?
    private var artworkPrefetch: Task<Void, Never>?
    private enum HomeLoadPart { case items(ItemPage), recommendations(HomeRecommendationsPage) }
    @Published var libraries: [MediaItem] = []
    @Published var loading = false
    @Published private(set) var libraryProblem: String?
    @Published var error: String?
    @Published var playback: PlaybackController?
    @Published var startingPlayback = false
    @Published var musicExpanded = false
    @Published var musicQueue: [MediaItem] = []
    @Published var musicIndex = 0
    @Published var musicShuffled = false
    @Published var musicRepeat: MusicRepeatMode = .off
    private var unshuffledQueue: [MediaItem] = []
    private var nextMusicCandidateKey: String?
    let offline = OfflineLibrary()
    let deviceMusic = DeviceMusicLibrary()
    let appleMusic = AppleMusicConnection()
    @Published var deviceMusicVisible = false
    let audio = AudioPreferences()
    let sports = SportsStore()
    @Published private(set) var librarySearchCapability: LibrarySearchCapability?
    private var librarySearchCapabilityContext: UUID?
    private var librarySearchCapabilityObserved = Date.distantPast
    private var librarySearchCapabilityRequest = UUID()
    var supportsExplicitSearchSort: Bool {
        preview || (librarySearchCapabilityContext == accountContext && librarySearchCapability?.supported == true)
    }
    private var accountGeneration = UUID()
    private var refreshID: UUID?
    private var pendingPreparation: PendingPlayback?
    private let playbackTeardowns = PlaybackTeardowns()
    private lazy var meshRecovery = MeshConnectionRecovery(api: .init(
        networkChanged: { let _: EmptyValue? = try? await RustBridge.call("meshNetworkChanged") },
        warm: { try await RustBridge.call("meshWarmConnection", session: $0) },
        refresh: { [weak self] context in
            guard let self, self.accountContext == context, !self.signingOut else { return }
            await self.refresh()
        },
        isCurrent: { [weak self] context in
            guard let self else { return false }
            return self.accountContext == context && !self.signingOut && !self.preview &&
                self.session?.meshSessionId != nil
        },
        stateChanged: { [weak self] state in self?.meshConnectionState = state }
    ))
    init() {
        if let reference = session?.meshSessionId {
            do {
                if try MeshPendingVault.load()?.completion?.id == reference { try MeshPendingVault.clear() }
                if try MeshRevocationVault.contains(reference) {
                    try SessionVault.clear()
                    try MeshSessionVault.clear(reference: reference)
                    session = nil
                }
            } catch {
                session = nil
                self.error = "Unlock this device to finish its saved sign-out request."
            }
        }
        if var restored = session, restored.companionGeneration == nil {
            restored.companionGeneration = UUID()
            do { try SessionVault.save(restored); session = restored }
            catch { self.error = "Watch setup could not save its session identity. Reopen Bluefin to retry." }
        }
        restoreMusicQueue()
    }

    var signedIn: Bool { session != nil || preview }
    var canBrowseLibrary: Bool { preview || (session != nil && !homeLibraryUnavailable) }
    var shouldShowPublicHome: Bool { !preview && (!canBrowseLibrary || home.featured == nil) }
    /// Identifies this signed-in lifetime without exposing credentials to draft identities.
    var accountContext: UUID { accountGeneration }
    /// Survives process eviction, but rotates with each newly saved sign-in.
    var companionContext: UUID? { preview ? nil : session?.companionGeneration }
    func saveIrohPeer(id: String?, address: String?) throws {
        guard var updated = session, !preview else { throw BluefinError.message("Sign in before configuring your server's transport.") }
        updated.irohPeerId = id; updated.irohPeerAddress = address
        try SessionVault.save(updated)
        session = updated
        nextMusicCandidateKey = nil
        updateNextMusicCandidate()
    }
    var deviceId: String {
        if let saved = UserDefaults.standard.string(forKey: "bluefin.deviceId") { return saved }
        let value = UUID().uuidString
        UserDefaults.standard.set(value, forKey: "bluefin.deviceId")
        return value
    }

    func signIn(server: String, username: String, password: String, allowHttp: Bool, context: UUID) async throws {
        try Task.checkCancellation()
        guard !signingOut, accountGeneration == context else { throw CancellationError() }
        let result: LoginResult = try await RustBridge.call("login", fields: ["server": server, "username": username, "password": password, "deviceId": deviceId, "allowHttp": allowHttp])
        try await acceptLogin(result, server: server, allowHttp: allowHttp, context: context)
    }

    func acceptLogin(_ result: LoginResult, server: String, allowHttp: Bool, context: UUID) async throws {
        let generation = context
        try Task.checkCancellation()
        guard !signingOut, accountGeneration == generation else { throw CancellationError() }
        let newSession = AccountSession(server: server, token: result.AccessToken, userId: result.User.Id, username: result.User.Name ?? "Your account", deviceId: deviceId, allowHttp: allowHttp)
        #if os(iOS) && !targetEnvironment(macCatalyst)
        try await WatchCompanion.shared.beginAccountChange()
        defer { WatchCompanion.shared.endAccountChange() }
        #endif
        try Task.checkCancellation()
        guard !signingOut, accountGeneration == generation else { throw CancellationError() }
        try MeshRevocationQueue.shared.saveLogin(newSession)
        appleMusic.unbind()
        #if os(tvOS)
        TopShelfSnapshot.clear()
        home = .init(resume: [], latest: [], nextUp: [])
        #endif
        accountGeneration = UUID()
        resetHomePersonalization()
        initialHomeLoaded = false
        session = newSession
        preview = false
        restoreMusicQueue()
        await refresh()
    }

    func acceptMeshSession(_ mesh: MeshSavedSession, username: String,
                           reconnectTarget: MeshReconnectTarget? = nil, reconnectContext: UUID? = nil) async throws {
        let generation = accountGeneration
        let previous = session
        func canActivate() -> Bool {
            guard !preview, !signingOut, accountGeneration == generation else { return false }
            guard let reconnectTarget else { return session == nil }
            guard reconnectContext == generation, let session, playback == nil, !startingPlayback else { return false }
            return MeshReconnectTarget(session: session) == reconnectTarget &&
                reconnectTarget.matches(origin: mesh.apiOrigin, userId: mesh.userId)
        }
        guard canActivate() else {
            throw BluefinError.message(reconnectTarget == nil
                ? "Sign out before connecting another account."
                : "Keep the same account signed in and stop playback before switching to Iroh.")
        }
        guard try !MeshRevocationVault.contains(mesh.sessionId) else {
            throw BluefinError.message("This device connection is being signed out. Use a new invitation.")
        }
        try MeshSessionVault.save(mesh)
        // Keep the existing local account storage identity across a route change.
        var candidate = AccountSession(server: previous?.server ?? mesh.apiOrigin, token: "",
            userId: previous?.userId ?? mesh.userId,
            username: username, deviceId: mesh.deviceId, allowHttp: false)
        candidate.meshSessionId = mesh.sessionId
        // Exercise the ordinary library entry point before making this sign-in active.
        let page: ItemPage = try await RustBridge.call("libraries", session: candidate)
        try Task.checkCancellation()
        guard canActivate() else { throw CancellationError() }
        #if os(iOS) && !targetEnvironment(macCatalyst)
        try await WatchCompanion.shared.beginAccountChange()
        defer { WatchCompanion.shared.endAccountChange() }
        #endif
        try Task.checkCancellation()
        guard canActivate() else { throw CancellationError() }
        if let previous {
            try MeshRevocationQueue.shared.saveReplacement(candidate, replacing: previous, verifiedBy: mesh)
        } else {
            try SessionVault.save(candidate)
        }
        appleMusic.unbind()
        if previous != nil {
            offline.disconnect()
            sports.disconnect()
        }
        Artwork.clearCache()
        #if os(tvOS)
        TopShelfSnapshot.clear()
        #endif
        accountGeneration = UUID()
        resetHomePersonalization()
        initialHomeLoaded = false
        session = candidate
        preview = false
        libraries = page.Items
        home = .init(resume: [], latest: [], nextUp: [])
        meshPairing = nil
        restoreMusicQueue()
        if previous != nil {
            // The protected queue owns retries. Old remote cleanup never stops
            // the replacement account's native download writer or blocks activation.
            Task { await MeshRevocationQueue.shared.retry() }
        }
        await refresh()
    }

    func openMeshPairing(code: String? = nil) {
        guard !signingOut, meshPairing == nil else { return }
        if let session {
            guard let target = MeshReconnectTarget(session: session) else {
                error = "Sign out before connecting another account."
                return
            }
            meshPairing = MeshPairingPresentation(code: code, target: target, context: accountContext)
        } else if !preview, let code {
            meshPairing = MeshPairingPresentation(code: code)
        }
    }

    func watchMeshConnectivity() {
        meshRecovery.bind(signingOut || preview ? nil : session, context: accountContext)
    }

    func handleMeshScene(_ phase: ScenePhase) async {
        watchMeshConnectivity()
        if phase == .active {
            meshRecovery.setForeground(true)
        } else if phase == .background {
            meshRecovery.setForeground(false)
            if session?.meshSessionId != nil, playback == nil, !startingPlayback {
                // Background audio retains its media route. Idle routes close.
                let _: EmptyValue? = try? await RustBridge.call("meshSuspendResources")
            }
        }
    }

    var canExploreSampleLibrary: Bool {
        guard session == nil, !signingOut, meshPairing == nil else { return false }
        let pairing = MeshPairingModel.shared
        guard pairing.presentationOwner == nil, !pairing.busy, pairing.pending == nil else { return false }
        do { return try MeshPendingVault.load() == nil }
        catch { return false }
    }

    func explore() {
        guard canExploreSampleLibrary else { return }
        appleMusic.unbind()
        accountGeneration = UUID()
        resetHomePersonalization()
        preview = true
        error = nil
        libraryProblem = nil
        home = .init(resume: [], latest: MediaItem.preview, nextUp: [])
        homeFromCatalog = false
        libraries = []
    }

    func refresh() async {
        guard let session, !preview else { return }
        let generation = accountGeneration
        let request = UUID()
        let revision = homeRevision
        refreshID = request
        recommendationRequest = request
        loading = true
        defer { if refreshID == request { loading = false } }

        func current() -> Bool {
            accountGeneration == generation && homeRevision == revision && refreshID == request && !Task.isCancelled
        }

        let sections = ["homeResume", "homeLatest", "homeNextUp", "libraries", "homeRecommendations"]
        var shelfFailed = false
        var libraryFailed = false
        var libraryResponded = false
        await withTaskGroup(of: (String, Result<HomeLoadPart, Error>).self) { group in
            for section in sections {
                group.addTask {
                    do {
                        if section == "homeRecommendations" {
                            let page: HomeRecommendationsPage = try await RustBridge.call(section, session: session)
                            return (section, .success(.recommendations(page)))
                        }
                        let page: ItemPage = try await RustBridge.call(section, session: session)
                        return (section, .success(.items(page)))
                    } catch {
                        return (section, .failure(error))
                    }
                }
            }
            for await (section, result) in group {
                guard current() else { group.cancelAll(); return }
                switch result {
                case .success(.recommendations(let page)):
                    if recommendationRequest == request { applyHomeRecommendations(page) }
                case .success(.items(let page)):
                    libraryResponded = true
                    switch section {
                    case "homeResume": home.resume = page.Items
                    case "homeLatest": home.latest = page.Items; homeFromCatalog = false
                    case "homeNextUp": home.nextUp = page.Items
                    default: libraries = page.Items
                    }
                    if section != "libraries" { initialHomeLoaded = true; home.boundRecommendations() }
                    prefetchHomeArtwork()
                case .failure(let error):
                    if error is CancellationError { continue }
                    if section == "homeRecommendations", recommendationRequest != request { continue }
                    if section == "homeRecommendations" {
                        // Do not keep potentially revoked results after an authorization or network failure.
                        home.recommendations = []
                        searchHistoryGeneration = nil
                    } else {
                        libraryFailed = true
                        if section != "libraries" { shelfFailed = true }
                    }
                }
            }
        }
        if shelfFailed, home.featured == nil, current(),
           let page = try? await items(includeItemTypes: "Movie,Series,Episode"), current() {
            home.latest = page.Items
            homeFromCatalog = true
            libraryResponded = true
        }
        if current() {
            homeLibraryUnavailable = libraryFailed && !libraryResponded
            libraryProblem = homeLibraryUnavailable ? "Your library is unavailable."
                : libraryFailed ? "Some library sections couldn’t refresh." : nil
            initialHomeLoaded = true
        }
    }

    private func resetHomePersonalization() {
        searchHistoryGeneration = nil; homeHistoryProblem = nil; clearingHomeHistory = false
        homeLibraryUnavailable = false
        libraryProblem = nil
        homeRevision = UUID(); recommendationRequest = nil; lastHomeSearch = nil
        home = .init(resume: [], latest: [], nextUp: [])
        artworkPrefetch?.cancel(); artworkPrefetch = nil
    }

    private func applyHomeRecommendations(_ page: HomeRecommendationsPage) {
        home.recommendations = page.recommendations
        home.boundRecommendations()
        searchHistoryGeneration = page.searchHistorySupported ? page.searchHistoryGeneration : nil
        prefetchHomeArtwork()
    }

    private func prefetchHomeArtwork() {
        guard let session, !preview else { return }
        let items = Array((home.resume + home.recommendations.flatMap(\.items) + home.nextUp + home.latest).prefix(24))
        artworkPrefetch?.cancel()
        artworkPrefetch = Task {
            // Coalesce a burst of Home updates so they don't repeatedly queue the same images.
            do { try await Task.sleep(nanoseconds: 150_000_000) } catch { return }
            await Artwork.prefetch(items: items, session: session)
        }
    }

    func refreshHomeRecommendations() async {
        guard let session, !preview else { return }
        let generation = accountGeneration; let revision = homeRevision
        let request = UUID(); recommendationRequest = request
        do {
            let page: HomeRecommendationsPage = try await RustBridge.call("homeRecommendations", session: session)
            try Task.checkCancellation()
            guard accountGeneration == generation, homeRevision == revision, recommendationRequest == request else { return }
            applyHomeRecommendations(page)
        } catch is CancellationError {} catch {
            guard accountGeneration == generation, homeRevision == revision, recommendationRequest == request else { return }
            home.recommendations = []; searchHistoryGeneration = nil
            homeHistoryProblem = "Home recommendations could not refresh. " + error.localizedDescription
        }
    }

    /// Only called by committed search and result-selection actions, never typeahead.
    /// A retry keeps its event ID, timestamp, owner, and clear-history generation.
    func recordHomeSearch(query: String, selectedItem: MediaItem? = nil) async {
        guard let session, !preview, !clearingHomeHistory, let historyGeneration = searchHistoryGeneration else { return }
        let normalized = query.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        guard normalized.count >= 2, normalized.count <= 128,
              !normalized.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }) else { return }
        let key = normalized.lowercased() + "|" + (selectedItem?.Id ?? "")
        if let lastHomeSearch, lastHomeSearch.key == key, Date().timeIntervalSince(lastHomeSearch.date) < 5 { return }
        lastHomeSearch = (key, Date())
        let generation = accountGeneration; let revision = homeRevision
        var event: [String: Any] = ["eventId": UUID().uuidString, "query": normalized,
            "generation": historyGeneration, "occurredAtUnixMs": Int64(Date().timeIntervalSince1970 * 1_000)]
        if let selectedItem { event["selectedItemId"] = selectedItem.Id }
        for attempt in 0..<2 {
            guard accountGeneration == generation, homeRevision == revision, !Task.isCancelled else { return }
            do {
                let response: HomeHistoryState = try await RustBridge.call("homeSearchRecord", session: session, fields: ["event": event])
                guard accountGeneration == generation, homeRevision == revision, !Task.isCancelled else { return }
                searchHistoryGeneration = response.generation; homeHistoryProblem = nil
                await refreshHomeRecommendations()
                return
            } catch is CancellationError { return } catch {
                guard accountGeneration == generation, homeRevision == revision, !Task.isCancelled else { return }
                // Retry only an uncertain network delivery. Never reissue a stale event
                // with the new generation after another device clears this history.
                if attempt == 0 && error.localizedDescription.contains("request failed or timed out") { continue }
                homeHistoryProblem = "This search could not update Home. " + error.localizedDescription
                if error.localizedDescription.contains("409") { await refreshHomeRecommendations() }
                return
            }
        }
    }

    func clearHomeSearchHistory() async {
        guard let session, !preview, !clearingHomeHistory, let historyGeneration = searchHistoryGeneration else { return }
        let generation = accountGeneration
        homeRevision = UUID()
        let revision = homeRevision
        clearingHomeHistory = true; homeHistoryProblem = nil
        defer { if accountGeneration == generation, homeRevision == revision { clearingHomeHistory = false } }
        do {
            let state: HomeHistoryState = try await RustBridge.call("homeSearchClear", session: session, fields: ["generation": historyGeneration])
            try Task.checkCancellation()
            guard accountGeneration == generation, homeRevision == revision else { return }
            searchHistoryGeneration = state.generation
            lastHomeSearch = nil
            home.recommendations.removeAll { $0.reason == "search" }
            await refreshHomeRecommendations()
        } catch is CancellationError {} catch {
            guard accountGeneration == generation, homeRevision == revision else { return }
            homeHistoryProblem = "Search history could not be cleared. " + error.localizedDescription
        }
    }

    func loadSearchCapabilities() async {
        let context = accountContext
        guard !preview else { return }
        if librarySearchCapabilityContext == context,
           Date().timeIntervalSince(librarySearchCapabilityObserved) < 60 { return }
        let request = UUID()
        librarySearchCapabilityRequest = request
        if librarySearchCapabilityContext != context { librarySearchCapability = nil }
        let capability: BluefinCapabilities? = try? await authenticated("bluefinCapabilities")
        guard accountContext == context, librarySearchCapabilityRequest == request, !Task.isCancelled else { return }
        librarySearchCapabilityContext = context
        librarySearchCapabilityObserved = Date()
        librarySearchCapability = capability?.librarySearch
    }

    func items(parent: MediaItem? = nil, query: String = "", start: Int = 0, includeItemTypes: String? = nil,
               limit: Int = MediaPageWindow.pageSize, filters: UnifiedSearchFilters = .init()) async throws -> ItemPage {
        if preview {
            if filters.studioID != nil || filters.tag != nil || filters.collectionID != nil {
                return .init(Items: [], TotalRecordCount: 0)
            }
            let source = query.isEmpty ? MediaItem.preview : MediaItem.preview + [.previewAudio, .previewAlbum, .previewArtist]
            let kinds = includeItemTypes.map { Set($0.split(separator: ",").map(String.init)) }
            var values = source.filter { item in
                (kinds?.contains(item.Type ?? "") ?? true) &&
                (query.isEmpty || [item.title, item.SeriesName, item.Album, item.AlbumArtist, item.Artists?.joined(separator: " ")].compactMap { $0 }.contains { $0.localizedCaseInsensitiveContains(query) }) &&
                (!filters.favoritesOnly || item.UserData?.IsFavorite == true) &&
                (filters.watched == .all || (item.UserData?.Played == true) == (filters.watched == .watched)) &&
                (filters.year == nil || item.ProductionYear == filters.year) &&
                (filters.genre == nil || item.Genres?.contains(filters.genre ?? "") == true)
            }
            switch filters.sort {
            case .titleAscending: values.sort { $0.title.localizedStandardCompare($1.title) == .orderedAscending }
            case .titleDescending: values.sort { $0.title.localizedStandardCompare($1.title) == .orderedDescending }
            case .newestReleased: values.sort { ($0.ProductionYear ?? 0) > ($1.ProductionYear ?? 0) }
            case .oldestReleased: values.sort { ($0.ProductionYear ?? Int.max) < ($1.ProductionYear ?? Int.max) }
            case .relevance, .recentlyAdded: break
            }
            return .init(Items: Array(values.dropFirst(max(0, start)).prefix(max(1, limit))), TotalRecordCount: values.count)
        }
        guard let session else { throw BluefinError.message("Sign in to browse your library.") }
        let generation = accountGeneration
        var fields: [String: Any] = ["startIndex": start, "limit": limit]
        if let parent { fields["parentId"] = parent.Id }
        if let includeItemTypes { fields["includeItemTypes"] = includeItemTypes }
        if !query.isEmpty { fields["searchTerm"] = query }
        filters.apply(to: &fields)
        if query.isEmpty {
            fields.removeValue(forKey: "searchOrder")
        } else if filters.sort != .relevance {
            await loadSearchCapabilities()
            guard accountGeneration == generation else { throw CancellationError() }
            guard supportsExplicitSearchSort else {
                throw BluefinError.message("This server does not support sorting search results. Choose Relevance.")
            }
        }
        let page: ItemPage = try await RustBridge.call("items", session: session, fields: fields)
        try Task.checkCancellation()
        guard accountGeneration == generation else { throw CancellationError() }
        return page
    }

    /// Exact catalog lookup uses the current authenticated account and never the
    /// currently loaded search page. Rust owns provider validation and matching.
    func catalogMatches(identity: PublicCatalogIdentity, start: Int = 0,
                        limit: Int = MediaPageWindow.pageSize) async throws -> CatalogLibraryPage {
        try await authenticated("items", fields: [
            "catalogIdentity": identity.fields,
            "startIndex": start,
            "limit": min(MediaPageWindow.pageSize, max(1, limit))
        ])
    }

    func musicItems(type: String, parent: MediaItem? = nil, start: Int = 0, query: String = "", sort: String = "SortName", descending: Bool = false, favorites: Bool = false, fromLetter: String = "", genre: String = "", limit: Int = 60) async throws -> ItemPage {
        if preview {
            let source: [MediaItem] = type == "MusicAlbum" ? [.previewAlbum] : type == "MusicArtist" ? [.previewArtist] : type == "Audio" ? [.previewAudio] : []
            let values = source.filter {
                (!favorites || $0.UserData?.IsFavorite == true) &&
                (genre.isEmpty || $0.Genres?.contains(where: { $0.caseInsensitiveCompare(genre) == .orderedSame }) == true) &&
                (query.isEmpty || $0.title.localizedCaseInsensitiveContains(query)) &&
                (fromLetter.isEmpty || $0.title.localizedStandardCompare(fromLetter) != .orderedAscending)
            }
            return .init(Items: start == 0 ? values : [], TotalRecordCount: values.count)
        }
        guard let session else { throw BluefinError.message("Sign in to browse music.") }
        let generation = accountGeneration
        let kinds = ["Audio": "songs", "MusicAlbum": "albums", "MusicArtist": "artists", "Playlist": "playlists"]
        var fields: [String: Any] = ["kind": kinds[type] ?? "songs", "startIndex": start, "limit": min(60, max(1, limit)), "sortBy": sort, "sortOrder": descending ? "Descending" : "Ascending"]
        if !query.isEmpty { fields["searchTerm"] = query }
        if favorites { fields["isFavorite"] = true }
        if !genre.isEmpty { fields["genres"] = genre }
        if !fromLetter.isEmpty { fields["nameStartsWithOrGreater"] = fromLetter }
        if let parent {
            switch parent.Type {
            case "MusicArtist": fields["artistId"] = parent.Id
            case "MusicAlbum": fields["albumId"] = parent.Id; fields["sortBy"] = "ParentIndexNumber,IndexNumber"
            case "Playlist": fields["kind"] = "playlistItems"; fields["playlistId"] = parent.Id
            default: fields["parentId"] = parent.Id
            }
        }
        let page: ItemPage = try await RustBridge.call("musicItems", session: session, fields: fields)
        try Task.checkCancellation()
        guard accountGeneration == generation else { throw CancellationError() }
        return page
    }

    func authenticated<T: Decodable & Sendable>(_ operation: String, fields: [String: Any] = [:]) async throws -> T {
        guard let session, !preview else { throw BluefinError.message("Connect your library to use this feature.") }
        let generation = accountGeneration
        let value: T = try await RustBridge.call(operation, session: session, fields: fields)
        try Task.checkCancellation()
        guard accountGeneration == generation else { throw CancellationError() }
        return value
    }

    func lyrics(item: MediaItem) async throws -> BluefinLyrics {
        try await authenticated("lyrics", fields: ["itemId": item.Id])
    }
    func createPlaylist(name: String, items: [MediaItem] = []) async throws -> String {
        struct Created: Decodable { var Id: String }
        let result: Created = try await authenticated("createPlaylist", fields: ["name": name, "itemIds": items.map(\.Id)])
        return result.Id
    }
    func addPlaylistItems(playlist: MediaItem, items: [MediaItem]) async throws {
        let _: EmptyValue = try await authenticated("addPlaylistItems", fields: ["playlistId": playlist.Id, "itemIds": items.map(\.Id)])
    }
    func removePlaylistItems(playlist: MediaItem, entries: [MediaItem]) async throws {
        let ids = entries.compactMap(\.PlaylistItemId)
        guard ids.count == entries.count else { throw BluefinError.message("The server did not provide playlist entry IDs. Reload this playlist before removing tracks.") }
        let _: EmptyValue = try await authenticated("removePlaylistItems", fields: ["playlistId": playlist.Id, "entryIds": ids])
    }
    func renamePlaylist(_ playlist: MediaItem, name: String) async throws {
        let _: EmptyValue = try await authenticated("renamePlaylist", fields: ["playlistId": playlist.Id, "name": name])
    }
    func deletePlaylist(_ playlist: MediaItem) async throws {
        let _: EmptyValue = try await authenticated("deletePlaylist", fields: ["playlistId": playlist.Id])
    }

    func detail(_ item: MediaItem) async throws -> MediaItem {
        guard !preview, let session else { return item }
        let generation = accountGeneration
        let detail: MediaItem = try await RustBridge.call("item", session: session, fields: ["itemId": item.Id])
        guard accountGeneration == generation else { throw CancellationError() }
        return detail
    }

    func play(_ item: MediaItem, fromBeginning: Bool = false, startAtTicks: Int64? = nil, queueIndex: Int? = nil, videoOptions: VideoOptionSelection? = nil) async {
        guard !startingPlayback, !signingOut else { return }
        startingPlayback = true
        let generation = accountGeneration
        var preparation: PendingPlayback?
        defer {
            startingPlayback = false
            if pendingPreparation === preparation { pendingPreparation = nil }
        }
        do {
            NotificationCenter.default.post(name: Notification.Name("bluefin.externalPlaybackWillStart"), object: nil, userInfo: ["provider": "bluefin"])
            await appleMusic.stopPlayback()?.value
            try await deviceMusic.stopPlayback()?.value
            try Task.checkCancellation()
            guard accountGeneration == generation, !signingOut else { throw CancellationError() }
            if let playback, playback.item.Type == "Audio" {
                try await playback.discardNextMusicCandidate().value
                nextMusicCandidateKey = nil
                try Task.checkCancellation()
                guard accountGeneration == generation else { throw CancellationError() }
            }
            if preview {
                // Preview is explicitly separate from a connected library and never reports watch state.
                guard let url = item.previewURL else { throw BluefinError.message("This preview is unavailable.") }
                if let playback { try await playback.stop().value }
                let controller = try PlaybackController(item: item, url: url, plan: nil, session: nil)
                playback = controller
                if item.Type == "Audio" { configureMusic(controller, item: item, queueIndex: queueIndex) }
            } else if let session, let local = offline.localURL(for: item, session: session) {
                if let playback { try await playback.stop().value }
                try Task.checkCancellation()
                guard accountGeneration == generation else { throw CancellationError() }
                let controller = try PlaybackController(item: item, url: local, plan: nil, session: nil)
                playback = controller
                configureMusic(controller, item: item, queueIndex: queueIndex)
            } else if let session {
                let ticks: Int64 = startAtTicks ?? (fromBeginning ? 0 : item.resumeTicks)
                var fields: [String: Any] = ["itemId": item.Id, "startTicks": ticks, "mediaType": item.Type == "Audio" ? "Audio" : "Video"]
                if item.Type != "Audio" {
                    // VOD seeks in the native item timeline. A served manifest's query
                    // string alone cannot prove that its media begins at that position.
                    fields["fullVideoTimeline"] = item.Type != "TvChannel"
                    fields.merge((videoOptions ?? .init()).plannerFields) { _, new in new }
                    fields["videoCapabilities"] = try VideoDeviceCapabilities.current().jsonDictionary()
                }
                func prepare(_ snapshot: [String: Any]) -> PendingPlayback {
                    PendingPlayback(request: {
                        try await RustBridge.call("playback", session: session, fields: snapshot)
                    }, cleanup: { try await RustBridge.cleanupPlaybackPlan($0, session: session) })
                }
                var pending = prepare(fields)
                preparation = pending
                pendingPreparation = pending
                var plan = try await pending.resolve()
                if plan.nativeProbeRequired == true {
                    do {
                        guard let candidate = URL(string: plan.url) else { throw BluefinError.message("The source URL is invalid.") }
                        try await NativeAssetAdmission.validate(candidate)
                    } catch is CancellationError { throw CancellationError() }
                    catch {
                        // Drain this exact candidate before one conservative retry.
                        // Keep the existing player, account, source, tracks and timeline.
                        try await pending.dispose()
                        try Task.checkCancellation()
                        guard accountGeneration == generation else { throw CancellationError() }
                        fields["videoCapabilities"] = try VideoDeviceCapabilities.conservative.jsonDictionary()
                        fields["mediaSourceId"] = plan.mediaSourceId
                        pending = prepare(fields); preparation = pending; pendingPreparation = pending
                        plan = try await pending.resolve()
                        guard plan.nativeProbeRequired != true else { throw BluefinError.message("The server did not provide a supported fallback.") }
                    }
                }
                guard accountGeneration == generation else { throw CancellationError() }
                guard let url = URL(string: plan.url) else { throw BluefinError.message("The server did not provide a playable stream.") }
                if let playback { try await playback.stop().value }
                try Task.checkCancellation()
                guard accountGeneration == generation else { throw CancellationError() }
                let controller = try PlaybackController(item: item, url: url, plan: plan, session: session)
                try pending.transfer()
                playback = controller
                controller.loadSkipSegments(for: session)
                controller.videoSelection = videoOptions ?? .init(mediaSourceID: plan.mediaSourceId, audioStreamIndex: plan.audioStreamIndex, subtitleStreamIndex: (plan.subtitleStreamIndex ?? -1) < 0 ? nil : plan.subtitleStreamIndex)
                controller.onSeekOutsideWindow = { [weak self, weak controller] position in Task { await self?.play(item, startAtTicks: position, videoOptions: controller?.videoSelection) } }
                if item.Type == "Audio" { configureMusic(controller, item: item, queueIndex: queueIndex) }
            }
            if let controller = playback, controller.item.Type != "Audio", accountGeneration == generation {
                controller.onVideoOptions = { [weak self, weak controller] selection in
                    guard let self, let controller, self.playback === controller, self.accountGeneration == generation else { return }
                    Task { await self.play(item, startAtTicks: Int64(max(0, controller.positionSeconds) * 10_000_000), videoOptions: selection) }
                }
                controller.onFinish = { [weak self, weak controller] in
                    guard let self, let controller, self.accountGeneration == generation,
                          self.playback === controller else { return }
                    self.dismissPlayback()
                }
            }
        } catch {
            var cleanupFailed = false
            do { try await preparation?.dispose() }
            catch { cleanupFailed = true }
            if accountGeneration == generation {
                if cleanupFailed { self.error = "Playback preparation cleanup could not be confirmed." }
                else if !(error is CancellationError) { self.error = error.localizedDescription }
            }
        }
    }

    private func configureMusic(_ controller: PlaybackController, item: MediaItem, queueIndex: Int?) {
        if let queueIndex, musicQueue.indices.contains(queueIndex), musicQueue[queueIndex].Id == item.Id { musicIndex = queueIndex }
        else if !musicQueue.indices.contains(musicIndex) || musicQueue[musicIndex].Id != item.Id {
            if let index = musicQueue.firstIndex(where: { $0.Id == item.Id }) { musicIndex = index }
            else { musicQueue = [item]; unshuffledQueue = musicQueue; musicIndex = 0 }
        }
        controller.onNext = { [weak self] in Task { await self?.skipMusic(1) } }
        controller.onPrevious = { [weak self] in Task { await self?.skipMusic(-1) } }
        controller.onFinish = { [weak self] in Task { await self?.musicDidFinish() } }
        controller.onReplay = { [weak self] in Task { await self?.play(item, fromBeginning: true) } }
        controller.onFavorite = { [weak self, weak controller] in
            Task {
                guard let self, let controller else { return }
                do { try await self.setFavorite(item, value: !controller.isFavorite) }
                catch { self.error = error.localizedDescription }
            }
        }
        controller.configureAudio(audio.settings)
        controller.onMusicAdvance = { [weak self, weak controller] item in
            guard let self, let controller else { return }
            let next = self.nextMusicIndex()
            self.nextMusicCandidateKey = nil
            self.configureMusic(controller, item: item, queueIndex: next)
        }
        persistMusicQueue()
    }

    private func nextMusicIndex() -> Int? {
        guard !musicQueue.isEmpty else { return nil }
        if musicRepeat == .one, musicQueue.indices.contains(musicIndex) { return musicIndex }
        let next = musicIndex + 1
        if musicQueue.indices.contains(next) { return next }
        return musicRepeat == .all ? 0 : nil
    }
    private func updateNextMusicCandidate() {
        guard let playback, playback.item.Type == "Audio", let session,
              offline.localURL(for: playback.item, session: session) == nil else { return }
        let next = nextMusicIndex()
        let key = "\(playback.id)|\(next.map(String.init) ?? "end")|\(next.map { musicQueue[$0].Id } ?? "")"
        guard nextMusicCandidateKey != key else { return }
        nextMusicCandidateKey = key
        playback.setNextMusicCandidate(next.map { musicQueue[$0] }, session: session)
    }

    func playMusic(_ tracks: [MediaItem], at index: Int = 0, shuffled: Bool = false) async {
        guard !startingPlayback else { return }
        let audio = Array(tracks.filter { $0.Type == "Audio" }.prefix(500))
        guard !audio.isEmpty else { return }
        unshuffledQueue = audio
        musicShuffled = shuffled
        musicQueue = shuffled ? audio.shuffled() : audio
        musicIndex = shuffled ? 0 : min(max(0, index), musicQueue.count - 1)
        persistMusicQueue()
        await play(musicQueue[musicIndex], fromBeginning: true, queueIndex: musicIndex)
    }

    func playServerQueue(_ items: [MediaItem], index: Int, shuffled: Bool, repeatMode: String) async throws {
        guard !startingPlayback, !items.isEmpty, items.count <= 500, items.allSatisfy({ $0.Type == "Audio" }),
              items.indices.contains(index), ["off", "all", "one"].contains(repeatMode) else {
            throw BluefinError.message("This queue could not be restored.")
        }
        let generation = accountGeneration
        startingPlayback = true
        do {
            dismissPlayback()
            try await playbackTeardowns.drain().value
            try Task.checkCancellation()
            guard accountGeneration == generation else { throw CancellationError() }
            musicQueue = items; unshuffledQueue = items; musicIndex = index; musicShuffled = shuffled
            musicRepeat = repeatMode == "one" ? .one : repeatMode == "all" ? .all : .off
            persistMusicQueue()
        } catch { startingPlayback = false; throw error }
        startingPlayback = false
        await play(items[index], fromBeginning: true, queueIndex: index)
    }

    func skipMusic(_ delta: Int) async {
        guard !startingPlayback else { return }
        if delta < 0, let playback, playback.positionSeconds > 3 { playback.seek(seconds: 0); return }
        var target = musicIndex + delta
        if musicRepeat == .all && !musicQueue.isEmpty { target = (target % musicQueue.count + musicQueue.count) % musicQueue.count }
        guard musicQueue.indices.contains(target) else { return }
        await play(musicQueue[target], fromBeginning: true, queueIndex: target)
    }

    private func musicDidFinish() async {
        if musicRepeat == .one, musicQueue.indices.contains(musicIndex) {
            await play(musicQueue[musicIndex], fromBeginning: true, queueIndex: musicIndex)
        } else { await skipMusic(1) }
    }

    func enqueueMusic(_ items: [MediaItem], next: Bool) {
        let incoming = items.filter { $0.Type == "Audio" }
        guard !incoming.isEmpty else { return }
        if next { musicQueue.insert(contentsOf: incoming, at: min(musicIndex + 1, musicQueue.count)) }
        else { musicQueue.append(contentsOf: incoming) }
        musicQueue = Array(musicQueue.prefix(500))
        unshuffledQueue = musicQueue
        persistMusicQueue()
    }

    func moveMusic(from source: IndexSet, to destination: Int) {
        guard source.allSatisfy({ musicQueue.indices.contains($0) }), (0...musicQueue.count).contains(destination) else { return }
        var order = Array(musicQueue.indices)
        order.move(fromOffsets: source, toOffset: destination)
        let oldIndex = musicIndex
        musicQueue.move(fromOffsets: source, toOffset: destination)
        musicIndex = order.firstIndex(of: oldIndex) ?? oldIndex
        unshuffledQueue = musicQueue
        persistMusicQueue()
    }

    func removeMusic(at offsets: IndexSet) {
        let valid = offsets.intersection(IndexSet(integersIn: musicQueue.indices))
        let removedBefore = valid.filter { $0 < musicIndex }.count
        let removedCurrent = valid.contains(musicIndex)
        musicQueue.remove(atOffsets: valid)
        musicIndex -= removedBefore + (removedCurrent ? 1 : 0)
        musicIndex = min(musicIndex, max(-1, musicQueue.count - 1))
        unshuffledQueue = musicQueue
        persistMusicQueue()
    }

    func clearMusicQueue() {
        musicQueue = playback.map { $0.item.Type == "Audio" ? [$0.item] : [] } ?? []
        unshuffledQueue = musicQueue
        musicIndex = 0
        persistMusicQueue()
    }

    func toggleMusicShuffle() {
        let current = playback?.item
        if musicShuffled {
            musicQueue = unshuffledQueue
            musicIndex = current.flatMap { item in musicQueue.firstIndex { $0.Id == item.Id } } ?? 0
        } else {
            unshuffledQueue = musicQueue
            var remaining = musicQueue
            if remaining.indices.contains(musicIndex), current?.Id == remaining[musicIndex].Id { remaining.remove(at: musicIndex) }
            musicQueue = current.map { [$0] + remaining.shuffled() } ?? remaining.shuffled()
            musicIndex = 0
        }
        musicShuffled.toggle()
        persistMusicQueue()
    }

    func cycleMusicRepeat() {
        switch musicRepeat { case .off: musicRepeat = .all; case .all: musicRepeat = .one; case .one: musicRepeat = .off }
        persistMusicQueue()
    }

    private struct QueueSnapshot: Codable {
        var items: [MediaItem]
        var index: Int
        var shuffled: Bool
        var repeatMode: String
        var original: [MediaItem]?
    }
    private var queueKey: String? {
        session.map { "bluefin.queue." + SHA256.hash(data: Data(($0.server + "\u{0}" + $0.userId).utf8)).map { String(format: "%02x", $0) }.joined() }
    }
    private func persistMusicQueue() {
        updateNextMusicCandidate()
        guard let key = queueKey else { return }
        let mode = musicRepeat == .one ? "one" : musicRepeat == .all ? "all" : "off"
        let snapshot = QueueSnapshot(items: Array(musicQueue.prefix(500)), index: musicIndex, shuffled: musicShuffled, repeatMode: mode, original: Array(unshuffledQueue.prefix(500)))
        guard let data = try? JSONEncoder().encode(snapshot), data.count <= 1_048_576 else { return }
        UserDefaults.standard.set(data, forKey: key)
    }
    private func restoreMusicQueue() {
        musicQueue = []; musicIndex = 0; musicShuffled = false; musicRepeat = .off; unshuffledQueue = []
        guard let key = queueKey, let data = UserDefaults.standard.data(forKey: key), data.count <= 1_048_576,
              let saved = try? JSONDecoder().decode(QueueSnapshot.self, from: data) else { return }
        musicQueue = Array(saved.items.filter { $0.Type == "Audio" }.prefix(500))
        musicIndex = min(max(0, saved.index), max(0, musicQueue.count - 1))
        musicShuffled = saved.shuffled
        musicRepeat = saved.repeatMode == "one" ? .one : saved.repeatMode == "all" ? .all : .off
        unshuffledQueue = Array((saved.original ?? musicQueue).filter { $0.Type == "Audio" }.prefix(500))
    }

    func setFavorite(_ item: MediaItem, value: Bool) async throws {
        guard let session, !preview else { throw BluefinError.message("Connect your library to save favorites.") }
        let generation = accountGeneration
        try await RustBridge.notify("favorite", session: session, fields: ["itemId": item.Id, "favorite": value])
        guard accountGeneration == generation else { throw CancellationError() }
        func update(_ entries: [MediaItem]) -> [MediaItem] {
            entries.map { existing in
                guard existing.Id == item.Id else { return existing }
                var changed = existing
                if changed.UserData == nil { changed.UserData = UserData() }
                changed.UserData?.IsFavorite = value
                return changed
            }
        }
        musicQueue = update(musicQueue)
        unshuffledQueue = update(unshuffledQueue)
        if playback?.item.Id == item.Id { playback?.updateFavorite(value) }
        persistMusicQueue()
        home.resume = update(home.resume)
        home.latest = update(home.latest)
        home.nextUp = update(home.nextUp)
        home.recommendations = home.recommendations.map { shelf in
            var shelf = shelf; shelf.items = update(shelf.items); return shelf
        }
        await refreshHomeRecommendations()
    }

    /// One native audio owner at a time. The local catalog remains independent
    /// of this store's account; this gate only serializes player replacement.
    func withDeviceMusicPlayback(_ operation: @MainActor () async throws -> Void) async throws {
        guard !startingPlayback, !signingOut else { throw BluefinError.message("Wait for playback to finish changing.") }
        startingPlayback = true
        defer { startingPlayback = false }
        let generation = accountGeneration
        await NativeIntegrations.shared.rooms.leave()
        #if BLUEFIN_SHAREPLAY
        NativeIntegrations.shared.sharing.leave()
        #endif
        NotificationCenter.default.post(name: Notification.Name("bluefin.externalPlaybackWillStart"), object: nil, userInfo: ["provider": "bluefin"])
        await appleMusic.stopPlayback()?.value
        let pending = pendingPreparation
        pending?.cancel()
        dismissPlayback()
        let teardown = playbackTeardowns.drain()
        try await pending?.dispose()
        try await teardown.value
        try Task.checkCancellation()
        guard accountGeneration == generation, !signingOut else { throw CancellationError() }
        try await operation()
        guard accountGeneration == generation, !signingOut else {
            deviceMusic.stopPlayback()
            throw CancellationError()
        }
    }

    /// Apple Music remains inside the official player and never receives a
    /// Bluefin media plan, offline URL, effects graph or room forwarding route.
    func withAppleMusicPlayback(_ operation: @MainActor () async throws -> Void) async throws {
        guard !startingPlayback, !signingOut, !preview else {
            throw BluefinError.message("Wait for playback to finish changing.")
        }
        startingPlayback = true
        defer { startingPlayback = false }
        let generation = accountGeneration
        await NativeIntegrations.shared.rooms.leave()
        #if BLUEFIN_SHAREPLAY
        NativeIntegrations.shared.sharing.leave()
        #endif
        try await deviceMusic.stopPlayback()?.value
        let pending = pendingPreparation
        pending?.cancel()
        dismissPlayback()
        let teardown = playbackTeardowns.drain()
        try await pending?.dispose()
        try await teardown.value
        try Task.checkCancellation()
        guard accountGeneration == generation, !signingOut else { throw CancellationError() }
        NotificationCenter.default.post(name: Notification.Name("bluefin.externalPlaybackWillStart"), object: nil, userInfo: ["provider": "appleMusic"])
        try await operation()
        guard accountGeneration == generation, !signingOut else {
            appleMusic.stopPlayback()
            throw CancellationError()
        }
    }

    func dismissPlayback() {
        guard let playback else { return }
        let generation = accountGeneration
        playbackTeardowns.retain(playback.stop()) { [weak self] in
            guard let self, self.accountGeneration == generation else { return }
            self.error = "Playback cleanup could not be confirmed. Check your connection."
        }
        self.playback = nil
        nextMusicCandidateKey = nil
    }

    func signOut() async {
        guard !signingOut else { return }
        signingOut = true
        meshRecovery.stop()
        meshPairing = nil
        defer { signingOut = false }
        let previousSession = session
        appleMusic.disconnect()
        let appleTeardown = appleMusic.stopPlayback()
        NotificationCenter.default.post(name: Notification.Name("bluefin.externalPlaybackWillStart"), object: nil, userInfo: ["provider": "bluefin"])
        let deviceTeardown = deviceMusic.stopPlayback()

        // Stop local work before any Keychain or network operation can fail.
        accountGeneration = UUID()
        resetHomePersonalization()
        initialHomeLoaded = false
        let generation = accountGeneration
        let pending = pendingPreparation
        pending?.cancel()
        dismissPlayback()
        let teardown = playbackTeardowns.drain()
        offline.disconnect()
        sports.disconnect()
        Artwork.clearCache()
        #if os(tvOS)
        TopShelfSnapshot.clear()
        #endif
        home = .init(resume: [], latest: [], nextUp: [])
        libraries = []
        musicQueue = []
        unshuffledQueue = []
        musicIndex = 0
        musicShuffled = false
        musicRepeat = .off
        musicExpanded = false
        error = nil
        var cleanupFailed = false
        await appleTeardown?.value
        do { try await deviceTeardown?.value } catch { cleanupFailed = true }
        do { try await pending?.dispose() } catch { cleanupFailed = true }
        do { try await teardown.value } catch { cleanupFailed = true }
        guard accountGeneration == generation else { return }
        if let previousSession {
            // Local shutdown needs no device key. It must work while Keychain is
            // locked or while persisting a remote-revocation receipt fails.
            do {
                let _: EmptyValue = try await RustBridge.call("meshLocalSignOut", fields: [
                    "server": previousSession.server, "userId": previousSession.userId,
                    "allowLocalHttp": previousSession.allowHttp])
            } catch { cleanupFailed = true }
        } else {
            let _: EmptyValue? = try? await RustBridge.call("meshCloseResources")
        }

        #if os(iOS) && !targetEnvironment(macCatalyst)
        var watchChange = false
        do { try await WatchCompanion.shared.beginAccountChange(); watchChange = true }
        catch { cleanupFailed = true }
        defer { if watchChange { WatchCompanion.shared.endAccountChange() } }
        #endif
        do {
            guard accountGeneration == generation else { return }
            if let previousSession { try await MeshRevocationQueue.shared.prepare(previousSession) }
            guard accountGeneration == generation else { return }
            try SessionVault.clear()
        } catch {
            guard accountGeneration == generation else { return }
            // Keep cleanup credentials if they could not be durably transferred.
            // The active media route has already been stopped above.
            self.error = "Playback stopped, but sign-out could not be saved. Unlock this device and retry. Remote access is unconfirmed."
            return
        }
        session = nil
        preview = false
        if let previousSession {
            if let reference = previousSession.meshSessionId {
                do {
                    if try MeshPendingVault.load()?.completion?.id == reference { try MeshPendingVault.clear() }
                    try MeshSessionVault.clear(reference: reference)
                } catch { cleanupFailed = true }
            }
            await MeshRevocationQueue.shared.retry()
            if MeshRevocationQueue.shared.count > 0 { cleanupFailed = true }
        }
        if cleanupFailed && accountGeneration == generation {
            error = "Signed out on this device. Some remote cleanup is unconfirmed and will retry when Bluefin reconnects."
        }
    }
}
