import Foundation
import SwiftUI
import CryptoKit
import Combine

struct PublicPlaybackProgress {
    let scope: String
    var preferences: UserDefaults = .standard

    private func key(_ item: MediaItem) -> String {
        let itemHash = SHA256.hash(data: Data(item.Id.utf8)).map { String(format: "%02x", $0) }.joined()
        return "bluefin.publicProgress.v1.\(scope).\(itemHash)"
    }

    func read(_ item: MediaItem) -> Int64 {
        bluefin_public_progress_ticks((preferences.object(forKey: key(item)) as? NSNumber)?.int64Value ?? 0,
                                      item.RunTimeTicks ?? 0, 0)
    }

    func observe(_ item: MediaItem, ticks: Int64, event: UInt32 = 0) {
        let retained = bluefin_public_progress_ticks(ticks, item.RunTimeTicks ?? 0, event)
        if retained > 0 { preferences.set(retained, forKey: key(item)) }
        else { clear(item) }
    }

    func clear(_ item: MediaItem) { preferences.removeObject(forKey: key(item)) }
}

@MainActor final class LibraryStore: ObservableObject {
    @Published var session: AccountSession? = nil
    @Published private(set) var requiresNativeReconnect = false
    private var legacySession: AccountSession?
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
    private var freeLibraryPreferenceObservation: AnyCancellable?
    private var freeAudioItems: [String: FreeLibraryItem] = [:]
    private var freeAudioCollection: FreeLibraryItem?
    private static let publicQueueKey = "bluefin.queue.freeLibraries.v1"
    // Preferences are an Apple storage adapter. Rust owns tick admission. Keys
    // retain neither catalog URLs nor credentials; accounts never share records.
    private var publicProgress: PublicPlaybackProgress {
        PublicPlaybackProgress(scope: session.map(OfflineLibrary.identity) ?? "anonymous")
    }

    func publicResumeTicks(_ item: MediaItem) -> Int64 {
        publicProgress.read(item)
    }

    func clearPublicProgress(_ item: MediaItem) {
        if playback?.item.Id == item.Id { playback?.onLocalProgress = nil }
        objectWillChange.send()
        publicProgress.clear(item)
    }
    func freeAudioItem(for item: MediaItem) -> FreeLibraryItem? { freeAudioItems[item.Id] }
    weak var roomMusic: NativeRoomSession?
    private var roomMusicProjection: (context: UUID, queue: QueueSnapshot)?
    private var musicRoomAuthority: NativeRoomSession? {
        guard roomMusicProjection?.context == accountContext, let roomMusic, roomMusic.ownsMusic(self) else { return nil }
        return roomMusic
    }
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
    private var playbackRevision = UUID()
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
    init(loadSession: () throws -> AccountSession? = SessionVault.loadChecked,
         loadConnection: (String) throws -> MeshSavedSession = { try MeshSessionVault.load(reference: $0) },
         clearSession: () throws -> Void = SessionVault.clear) {
        func clearAcknowledgedCompletion(_ reference: String) throws {
            guard let completion = try MeshPendingVault.load()?.completion,
                  completion.kind == "session", completion.id == reference else { return }
            try MeshPendingVault.clear()
        }
        do {
            let saved = try loadSession()
            if let reference = saved?.meshSessionId, try MeshRevocationVault.contains(reference) {
                // A crash may leave the raw active descriptor after its retirement
                // intent was saved. Reconcile custody before loading or admitting
                // the old key. Retire only its acknowledged completion before
                // removing the raw descriptor; unknown/other Finish stays exact.
                try clearAcknowledgedCompletion(reference)
                try clearSession()
                try MeshSessionVault.clear(reference: reference)
            } else if let saved, saved.meshSessionId == nil {
                legacySession = saved
                requiresNativeReconnect = true
                error = "Reconnect your saved library with a Bluefin code or QR image."
            } else {
                session = try MeshAccountAdmission.restore(saved, loadConnection: loadConnection)
            }
        } catch {
            session = nil
            self.error = "Your saved connection is unavailable. Unlock this device and retry."
        }
        if let reference = session?.meshSessionId {
            do {
                try clearAcknowledgedCompletion(reference)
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
        freeLibraryPreferenceObservation = NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)
            .receive(on: RunLoop.main).sink { [weak self] _ in
                Task { @MainActor in self?.checkFreeLibraryPlaybackSettings() }
            }
    }

    private func checkFreeLibraryPlaybackSettings() {
        if let context = playback?.publicLiveContext, !context.isCurrent() {
            dismissPlayback()
        } else if let item = playback?.freeLibraryItem {
            let current = FreeLibraryPreferences.current()
            let collectionAllowed = playback?.item.Type != "Audio" || freeAudioItems[item.mediaItem.Id] == nil ||
                (freeAudioCollection.map { FreeLibraryAudio.allowed($0, configuration: current) } ?? true)
            if !collectionAllowed || !FreeLibraryAudio.allowed(item, configuration: current) {
                dismissPlayback()
            }
        } else if let id = playback?.item.Id, PreloadedSample.entries.contains(where: { $0.id == id }),
                  PreloadedSample.appSelection(id: id) == nil { dismissPlayback() }
    }

    var signedIn: Bool { session != nil || preview }
    var canBrowseLibrary: Bool { preview || (session != nil && !homeLibraryUnavailable) }
    var shouldShowPublicHome: Bool { !preview && home.featured == nil }
    func publicSamples(scope: UnifiedSearchScope, enabled: Bool, removed: String,
                       preferences: UserDefaults = .standard) -> [PreloadedSample] {
        guard shouldShowPublicHome else { return [] }
        let configuration = FreeLibraryPreferences.current(in: preferences)
        return PreloadedSample.visible(enabled: enabled && configuration.enabled, removed: removed).filter {
            !["sample-bunny", "sample-carefree", "sample-citizen-soldiers", "sample-m-pact"].contains($0.id) &&
                $0.appears(in: scope) && $0.allowed(configuration)
        }
    }
    /// Identifies this signed-in lifetime without exposing credentials to draft identities.
    var accountContext: UUID { accountGeneration }
    /// Survives process eviction, but rotates with each newly saved sign-in.
    var companionContext: UUID? { preview ? nil : session?.companionGeneration }
    func saveIrohPeer(id: String?, address: String?) throws {
        throw BluefinError.message("Bluefin Connect manages its encrypted mesh route automatically.")
    }

    /// This is explicit local retirement, not proof of remote revocation or a
    /// same-account replacement. The existing sign-out path fences all work and
    /// preserves the old credential before it clears the active vault.
    func prepareNativeReconnect() async -> Bool {
        guard requiresNativeReconnect, !signingOut else { return !requiresNativeReconnect }
        let presentation = meshPairing?.id
        await retireAccount(preservingPairing: presentation)
        guard presentation == nil || meshPairing?.id == presentation else { return false }
        return !requiresNativeReconnect && session == nil && !signingOut
    }

    func requireNativeConnectionEntry(context: UUID) throws {
        try Task.checkCancellation()
        guard !signingOut, accountContext == context else { throw CancellationError() }
        guard !requiresNativeReconnect, legacySession == nil else {
            throw BluefinError.message("Reconnect the saved library first. Its old remote sign-out will remain unconfirmed.")
        }
        guard session == nil, !preview else {
            throw BluefinError.message("Sign out before connecting another library.")
        }
        guard try SessionVault.loadChecked() == nil else {
            throw BluefinError.message("The saved account changed. Reopen Bluefin before connecting.")
        }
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
        throw BluefinError.message("Use Bluefin Connect with a code or QR image. Your passkey stays in the app.")
    }

    func acceptLogin(_ result: LoginResult, server: String, allowHttp: Bool, context: UUID) async throws {
        try Task.checkCancellation()
        guard !signingOut, accountGeneration == context else { throw CancellationError() }
        throw BluefinError.message("This app accepts native Bluefin Connect accounts only.")
    }

    func acceptMeshSession(_ mesh: MeshSavedSession, username: String,
                           reconnectTarget: MeshReconnectTarget? = nil, reconnectContext: UUID? = nil) async throws {
        let generation = accountGeneration
        if reconnectTarget == nil { try requireNativeConnectionEntry(context: generation) }
        let previous = session
        func canActivate() -> Bool {
            guard !preview, !signingOut, !requiresNativeReconnect, accountGeneration == generation else { return false }
            guard let reconnectTarget else { return session == nil }
            guard reconnectTarget.isBoundToIssuedInvitation,
                  reconnectContext == generation, let session, playback == nil, !startingPlayback else { return false }
            return reconnectTarget.represents(session) &&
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
        // Preserve the display origin; the pinned NAS identity scopes local account data.
        var candidate = AccountSession(server: previous?.server ?? mesh.apiOrigin, token: "",
            userId: previous?.userId ?? mesh.userId,
            username: username, deviceId: mesh.deviceId, allowHttp: false)
        candidate.meshSessionId = mesh.sessionId
        guard let serverIdentity = mesh.serverIdentity else {
            throw BluefinError.message("The connection has no valid pinned Bluefin server identity.")
        }
        candidate.meshServerIdentity = serverIdentity
        // Admission is local and synchronous. Failure keeps the protected saved
        // connection and exact Finish unpublished for an explicit retry.
        try RustBridge.admitMeshSession(mesh)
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
            guard let reconnectTarget else { throw CancellationError() }
            try MeshRevocationQueue.shared.saveReplacement(candidate, replacing: previous, verifiedBy: mesh, reconnectTarget: reconnectTarget)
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

    func openMeshPairingLink(_ url: URL) async {
        guard !signingOut, !preview, meshPairing == nil else { return }
        let code = url.absoluteString
        let invite: MeshInvitePreview? = try? await RustBridge.call("meshInviteDecode", fields: ["code": code])
        guard !signingOut, !preview, meshPairing == nil else { return }
        if invite?.service == "bluefin/device-link/2" {
            meshPairing = MeshPairingPresentation(code: code, peerOnly: true)
        } else {
            openMeshPairing(code: code)
        }
    }

    func openMeshPairing(code: String? = nil) {
        guard !signingOut, meshPairing == nil else { return }
        if let session {
            if let target = MeshReconnectTarget(session: session) {
                meshPairing = MeshPairingPresentation(code: code, target: target, context: accountContext)
            } else {
                meshPairing = MeshPairingPresentation(code: code, peerOnly: true)
            }
        } else if !preview {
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
               limit: Int = MediaPageWindow.pageSize, filters: UnifiedSearchFilters = .init(),
               includeProviderIDs: Bool = false) async throws -> ItemPage {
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
        // This bridge flag includes provider IDs in the metadata projection for every media type.
        if includeProviderIDs { fields["musicLibraryFields"] = true }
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

    func drainRoomPlayback() async throws {
        try await playbackTeardowns.drain().value
        try Task.checkCancellation()
    }

    func play(_ item: MediaItem, fromBeginning: Bool = false, startAtTicks: Int64? = nil,
              queueIndex: Int? = nil, videoOptions: VideoOptionSelection? = nil, publicSample: Bool = false,
              freeLibrary: FreeLibraryItem? = nil, freeAudioQueue: [FreeLibraryItem]? = nil,
              freeAudioBook: FreeLibraryItem? = nil) async {
        guard !startingPlayback, !signingOut else { return }
        let freeLibrary = freeLibrary ?? freeAudioItems[item.Id]
        if item.Id.hasPrefix("free-library:"), freeLibrary == nil {
            error = "This public track is no longer in the queue. Open it from its source again."
            return
        }
        if let freeAudioQueue {
            guard !freeAudioQueue.isEmpty, freeAudioQueue.count <= FreeLibraryAudio.limit,
                  Set(freeAudioQueue.map(\.key)).count == freeAudioQueue.count,
                  freeAudioQueue.allSatisfy(FreeLibraryAudio.playable),
                  let queueIndex, freeAudioQueue.indices.contains(queueIndex),
                  freeAudioQueue[queueIndex].mediaItem.Id == item.Id else { return }
        }
        let sample = freeLibrary == nil && (publicSample || session == nil) ? PreloadedSample.appSelection(id: item.Id) : nil
        guard !publicSample || sample != nil else { return }
        guard freeLibrary == nil || freeLibrary?.mediaItem.Id == item.Id else { return }
        startingPlayback = true
        let revision = UUID()
        playbackRevision = revision
        let generation = accountGeneration
        var preparation: PendingPlayback?
        defer {
            startingPlayback = false
            if pendingPreparation === preparation { pendingPreparation = nil }
        }
        do {
            let publicLiveConfiguration = PublicLiveDirectoryConfiguration.current()
            let publicLive = freeLibrary == nil ? try await PublicLiveCatalog.resolve(item.Id) : nil
            let publicLiveContext = publicLive.map {
                PublicLivePlaybackContext(channel: $0, configuration: publicLiveConfiguration)
            }
            let freePlan: (FreeLibraryPlan, FreeLibraryConfiguration)?
            if let freeLibrary { freePlan = try await FreeLibraryAPI.preparePlayback(freeLibrary) }
            else { freePlan = nil }
            if let freePlan {
                guard freePlan.0.item.mediaItem.Type == item.Type else {
                    throw BluefinError.message("This public item's media type changed. Open it from its source again.")
                }
                let collection = freeAudioBook ?? (freeAudioItems[item.Id] == nil ? nil : freeAudioCollection)
                if let collection, !FreeLibraryAudio.allowed(collection, configuration: freePlan.1) {
                    throw BluefinError.message("This audiobook is unavailable with the current library settings.")
                }
            }
            try Task.checkCancellation()
            guard accountGeneration == generation, playbackRevision == revision, !signingOut else { throw CancellationError() }
            NotificationCenter.default.post(name: Notification.Name("bluefin.externalPlaybackWillStart"), object: nil, userInfo: ["provider": "bluefin"])
            await appleMusic.stopPlayback()?.value
            try await deviceMusic.stopPlayback()?.value
            try Task.checkCancellation()
            guard accountGeneration == generation, playbackRevision == revision, !signingOut else { throw CancellationError() }
            if let playback, playback.item.Type == "Audio" {
                try await playback.discardNextMusicCandidate().value
                nextMusicCandidateKey = nil
                try Task.checkCancellation()
                guard accountGeneration == generation, playbackRevision == revision else { throw CancellationError() }
            }
            if preview || sample != nil || publicLive != nil || freePlan != nil {
                // Released public media and preview never report viewing state to a library.
                if let publicLiveContext, !publicLiveContext.isCurrent() {
                    throw BluefinError.message("The free TV settings changed before playback could start.")
                }
                guard let url = freePlan.flatMap({ FreeLibraryItem.webURL($0.0.streamUrl) }) ?? publicLive?.streamURL
                    ?? sample.flatMap({ PreloadedSample.appSelection(id: $0.id)?.stream }) ?? item.previewURL
                else { throw BluefinError.message("This public media is unavailable.") }
                if let playback { try await playback.stop().value }
                try Task.checkCancellation()
                guard accountGeneration == generation, playbackRevision == revision, !signingOut else { throw CancellationError() }
                if let publicLiveContext, !publicLiveContext.isCurrent() {
                    throw BluefinError.message("The free TV settings changed before playback could start.")
                }
                if let freePlan, freePlan.1 != FreeLibraryPreferences.current() {
                    throw BluefinError.message("The free-library settings changed before playback could start.")
                }
                if let sample, PreloadedSample.appSelection(id: sample.id) == nil {
                    throw BluefinError.message("The free-library settings changed before playback could start.")
                }
                let selection = freePlan?.0.item.mediaItem ?? publicLive?.item ?? sample?.item ?? item
                let keepsProgress = publicLive == nil && selection.Type != "TvChannel"
                    && (freePlan != nil || sample != nil)
                let progressStorage = publicProgress
                let savedTicks = keepsProgress && !fromBeginning ? publicResumeTicks(selection) : 0
                let controller = try PlaybackController(item: selection, url: url, plan: nil, session: nil,
                                                        localStartTicks: savedTicks)
                if keepsProgress {
                    if fromBeginning { clearPublicProgress(selection) }
                    controller.onLocalProgress = { [weak self] ticks, event in
                        self?.objectWillChange.send()
                        progressStorage.observe(selection, ticks: ticks, event: event)
                    }
                }
                controller.freeLibraryItem = freePlan?.0.item
                controller.publicLiveContext = publicLiveContext
                playback = controller
                if let publicItem = freePlan?.0.item, selection.Type == "Audio" {
                    if let freeAudioQueue {
                        freeAudioItems = Dictionary(uniqueKeysWithValues: freeAudioQueue.map { ($0.mediaItem.Id, $0) })
                        freeAudioCollection = freeAudioBook
                        musicQueue = freeAudioQueue.map(\.mediaItem)
                        unshuffledQueue = musicQueue
                        musicShuffled = false
                        musicRepeat = .off
                    } else if !musicQueue.contains(where: { $0.Id == selection.Id }) {
                        freeAudioCollection = nil
                    }
                    freeAudioItems[selection.Id] = publicItem
                }
                if selection.Type == "Audio" {
                    if sample != nil && freeLibrary == nil {
                        controller.configureAudio(audio.settings)
                        controller.onReplay = { [weak self, weak controller] in
                            Task {
                                guard let self, let controller, self.playback === controller,
                                      self.accountGeneration == generation else { return }
                                await self.play(selection, fromBeginning: true, publicSample: sample != nil,
                                                freeLibrary: freePlan?.0.item)
                            }
                        }
                        musicExpanded = true
                    } else {
                        configureMusic(controller, item: selection, queueIndex: queueIndex)
                        if freeLibrary != nil { musicExpanded = true }
                    }
                }
            } else if let session, let local = offline.localURL(for: item, session: session) {
                if let playback { try await playback.stop().value }
                try Task.checkCancellation()
                guard accountGeneration == generation, playbackRevision == revision else { throw CancellationError() }
                let ticks = item.Type == "Audio" ? 0 : startAtTicks ?? (fromBeginning ? 0 : item.resumeTicks)
                let controller = try PlaybackController(item: item, url: local, plan: nil, session: nil,
                                                        localStartTicks: ticks)
                playback = controller
                if item.Type == "Audio" { configureMusic(controller, item: item, queueIndex: queueIndex) }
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
                        guard accountGeneration == generation, playbackRevision == revision else { throw CancellationError() }
                        fields["videoCapabilities"] = try VideoDeviceCapabilities.conservative.jsonDictionary()
                        fields["mediaSourceId"] = plan.mediaSourceId
                        pending = prepare(fields); preparation = pending; pendingPreparation = pending
                        plan = try await pending.resolve()
                        guard plan.nativeProbeRequired != true else { throw BluefinError.message("The server did not provide a supported fallback.") }
                    }
                }
                guard accountGeneration == generation, playbackRevision == revision else { throw CancellationError() }
                guard let url = URL(string: plan.url) else { throw BluefinError.message("The server did not provide a playable stream.") }
                if let playback { try await playback.stop().value }
                try Task.checkCancellation()
                guard accountGeneration == generation, playbackRevision == revision else { throw CancellationError() }
                let controller = try PlaybackController(item: item, url: url, plan: plan, session: session)
                try pending.transfer()
                playback = controller
                controller.loadSkipSegments(for: session)
                controller.videoSelection = videoOptions ?? .init(mediaSourceID: plan.mediaSourceId, audioStreamIndex: plan.audioStreamIndex, subtitleStreamIndex: (plan.subtitleStreamIndex ?? -1) < 0 ? nil : plan.subtitleStreamIndex)
                controller.onSeekOutsideWindow = { [weak self, weak controller] position in Task { await self?.play(item, startAtTicks: position, videoOptions: controller?.videoSelection) } }
                if item.Type == "Audio" { configureMusic(controller, item: item, queueIndex: queueIndex) }
            }
            if let controller = playback, controller.item.Type != "Audio", accountGeneration == generation,
               playbackRevision == revision {
                if controller.isLibraryPlayback {
                    controller.onVideoOptions = { [weak self, weak controller] selection in
                        guard let self, let controller, self.playback === controller, self.accountGeneration == generation else { return }
                        Task { await self.play(item, startAtTicks: Int64(max(0, controller.positionSeconds) * 10_000_000), videoOptions: selection) }
                    }
                }
                controller.onFinish = { [weak self, weak controller] in
                    guard let self, let controller, self.accountGeneration == generation,
                          self.playback === controller else { return }
                    self.dismissPlayback()
                }
            }
        } catch {
            let playbackError = error
            var cleanupWarning: String?
            do { try await preparation?.dispose() }
            catch {
                if error.localizedDescription != playbackError.localizedDescription {
                    cleanupWarning = "Playback preparation cleanup could not be confirmed."
                }
            }
            if accountGeneration == generation, playbackRevision == revision {
                if playbackError is CancellationError {
                    if let cleanupWarning { self.error = cleanupWarning }
                } else {
                    self.error = [playbackError.localizedDescription, cleanupWarning]
                        .compactMap { $0 }.joined(separator: " ")
                }
            }
        }
    }

    private func configureMusic(_ controller: PlaybackController, item: MediaItem, queueIndex: Int?) {
        if controller.roomControlID == nil {
            if let queueIndex, musicQueue.indices.contains(queueIndex), musicQueue[queueIndex].Id == item.Id { musicIndex = queueIndex }
            else if !musicQueue.indices.contains(musicIndex) || musicQueue[musicIndex].Id != item.Id {
                if let index = musicQueue.firstIndex(where: { $0.Id == item.Id }) { musicIndex = index }
                else { musicQueue = [item]; unshuffledQueue = musicQueue; musicIndex = 0 }
            }
        }
        let context = accountContext
        controller.onNext = { [weak self, weak controller] in Task {
            guard let self, let controller, self.accountContext == context, self.playback === controller else { return }
            await self.skipMusic(1)
        } }
        controller.onPrevious = { [weak self, weak controller] in Task {
            guard let self, let controller, self.accountContext == context, self.playback === controller else { return }
            await self.skipMusic(-1)
        } }
        controller.onFinish = { [weak self, weak controller] in Task {
            guard let self, let controller, self.accountContext == context, self.playback === controller,
                  controller.roomControlID == nil else { return }
            await self.musicDidFinish()
        } }
        controller.onReplay = { [weak self, weak controller] in Task {
            guard let self, let controller, self.accountContext == context, self.playback === controller,
                  controller.roomControlID == nil else { return }
            await self.play(item, fromBeginning: true)
        } }
        if controller.isLibraryPlayback {
            controller.onFavorite = { [weak self, weak controller] in
                Task {
                    guard let self, let controller, self.accountContext == context,
                          self.playback === controller else { return }
                    do { try await self.setFavorite(item, value: !controller.isFavorite) }
                    catch { self.error = error.localizedDescription }
                }
            }
        } else { controller.onFavorite = nil }
        controller.configureAudio(audio.settings)
        controller.onMusicAdvance = { [weak self, weak controller] item in
            guard let self, let controller, self.accountContext == context, self.playback === controller,
                  controller.roomControlID == nil else { return }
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
        guard roomMusicProjection == nil, let playback, playback.roomControlID == nil,
              playback.item.Type == "Audio", playback.isLibraryPlayback, let session,
              offline.localURL(for: playback.item, session: session) == nil else { return }
        let next = nextMusicIndex()
        let key = "\(playback.id)|\(next.map(String.init) ?? "end")|\(next.map { musicQueue[$0].Id } ?? "")"
        guard nextMusicCandidateKey != key else { return }
        nextMusicCandidateKey = key
        playback.setNextMusicCandidate(next.map { musicQueue[$0] }, session: session)
    }

    func playFreeLibraryAudio(_ tracks: [FreeLibraryItem], book: FreeLibraryItem,
                              configuration: FreeLibraryConfiguration) async {
        guard !startingPlayback, !signingOut, !tracks.isEmpty,
              configuration == FreeLibraryPreferences.current(),
              FreeLibraryAudio.allowed(book, configuration: configuration),
              tracks.allSatisfy({ FreeLibraryAudio.allowed($0, configuration: configuration) }) else { return }
        await play(tracks[0].mediaItem, fromBeginning: true, queueIndex: 0,
                   freeLibrary: tracks[0], freeAudioQueue: tracks, freeAudioBook: book)
    }

    func playMusic(_ tracks: [MediaItem], at index: Int = 0, shuffled: Bool = false) async {
        guard !startingPlayback else { return }
        if let room = musicRoomAuthority { await room.playMusic(tracks, at: index, shuffled: shuffled).value; return }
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
        if let room = musicRoomAuthority {
            await room.playMusic(items, at: index, shuffled: shuffled, repeatMode: repeatMode).value
            return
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
        if let room = musicRoomAuthority { await room.skipMusic(delta).value; return }
        if delta < 0, let playback, playback.positionSeconds > 3 { playback.seek(seconds: 0); return }
        var target = musicIndex + delta
        if musicRepeat == .all && !musicQueue.isEmpty { target = (target % musicQueue.count + musicQueue.count) % musicQueue.count }
        guard musicQueue.indices.contains(target) else { return }
        await play(musicQueue[target], fromBeginning: true, queueIndex: target)
    }

    private func musicDidFinish() async {
        guard roomMusicProjection == nil else { return }
        if musicRepeat == .one, musicQueue.indices.contains(musicIndex) {
            await play(musicQueue[musicIndex], fromBeginning: true, queueIndex: musicIndex)
        } else { await skipMusic(1) }
    }

    func enqueueMusic(_ items: [MediaItem], next: Bool) {
        if let room = musicRoomAuthority { room.enqueueMusic(items, next: next); return }
        let incoming = items.filter { $0.Type == "Audio" }
        guard !incoming.isEmpty else { return }
        if next { musicQueue.insert(contentsOf: incoming, at: min(musicIndex + 1, musicQueue.count)) }
        else { musicQueue.append(contentsOf: incoming) }
        musicQueue = Array(musicQueue.prefix(500))
        unshuffledQueue = musicQueue
        persistMusicQueue()
    }

    func moveMusic(from source: IndexSet, to destination: Int) {
        if let room = musicRoomAuthority { room.moveMusic(from: source, to: destination); return }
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
        if let room = musicRoomAuthority { room.removeMusic(at: offsets); return }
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
        if let room = musicRoomAuthority { room.performMusic(.clear); return }
        musicQueue = playback.map { $0.item.Type == "Audio" ? [$0.item] : [] } ?? []
        unshuffledQueue = musicQueue
        musicIndex = 0
        persistMusicQueue()
    }

    func toggleMusicShuffle() {
        if let room = musicRoomAuthority {
            room.performMusic(.shuffle(musicShuffled ? .sorted : .shuffle)); return
        }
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
        if let room = musicRoomAuthority {
            room.performMusic(.repeatMode(musicRepeat == .off ? .all : musicRepeat == .all ? .one : .off)); return
        }
        switch musicRepeat { case .off: musicRepeat = .all; case .all: musicRepeat = .one; case .one: musicRepeat = .off }
        persistMusicQueue()
    }

    /// Room state uses the existing music UI without overwriting this account's
    /// saved local queue. Leaving never restarts the saved queue.
    func projectRoomMusic(_ queue: NativeRoomQueue, metadata: [UUID: MediaItem], owner: NativeRoomSession) {
        guard roomMusic === owner else { return }
        if roomMusicProjection == nil {
            roomMusicProjection = (accountContext, QueueSnapshot(items: musicQueue, index: musicIndex,
                shuffled: musicShuffled, repeatMode: musicRepeat == .one ? "one" : musicRepeat == .all ? "all" : "off",
                original: unshuffledQueue))
        }
        guard roomMusicProjection?.context == accountContext else { return }
        musicQueue = queue.playlist.map { entry in
            var item = metadata[entry.itemID] ?? MediaItem(Id: entry.itemID.uuidString, Name: "Loading track", Type: "Audio")
            item.PlaylistItemId = entry.playlistItemID.uuidString
            return item
        }
        musicIndex = queue.playingItemIndex
        musicShuffled = queue.shuffleMode == .shuffle
        musicRepeat = queue.repeatMode == .one ? .one : queue.repeatMode == .all ? .all : .off
        nextMusicCandidateKey = nil
    }
    func finishRoomMusic(owner: NativeRoomSession) {
        guard roomMusic === owner, let saved = roomMusicProjection else { return }
        roomMusicProjection = nil
        nextMusicCandidateKey = nil
        guard saved.context == accountContext else { return }
        musicQueue = saved.queue.items; musicIndex = saved.queue.index
        musicShuffled = saved.queue.shuffled
        musicRepeat = saved.queue.repeatMode == "one" ? .one : saved.queue.repeatMode == "all" ? .all : .off
        unshuffledQueue = saved.queue.original ?? saved.queue.items
    }

    private struct QueueSnapshot: Codable {
        var items: [MediaItem]
        var index: Int
        var shuffled: Bool
        var repeatMode: String
        var original: [MediaItem]?
        var freeLibraries: [FreeLibraryItem]? = nil
        var freeCollection: FreeLibraryItem? = nil
    }
    private var queueKey: String? {
        session.map { "bluefin.queue." + SHA256.hash(data: Data(($0.server + "\u{0}" + $0.userId).utf8)).map { String(format: "%02x", $0) }.joined() }
    }
    private func persistMusicQueue() {
        guard roomMusicProjection == nil else { return }
        let retained = Set(musicQueue.map(\.Id))
        freeAudioItems = freeAudioItems.filter { retained.contains($0.key) }
        if freeAudioItems.isEmpty { freeAudioCollection = nil }
        updateNextMusicCandidate()
        guard session != nil || musicQueue.allSatisfy({ freeAudioItems[$0.Id] != nil }) else { return }
        let key = queueKey ?? Self.publicQueueKey
        let mode = musicRepeat == .one ? "one" : musicRepeat == .all ? "all" : "off"
        let snapshot = QueueSnapshot(items: Array(musicQueue.prefix(500)), index: musicIndex, shuffled: musicShuffled,
            repeatMode: mode, original: Array(unshuffledQueue.prefix(500)),
            freeLibraries: freeAudioItems.values.sorted { $0.key < $1.key }, freeCollection: freeAudioCollection)
        guard let data = try? JSONEncoder().encode(snapshot), data.count <= 1_048_576 else { return }
        UserDefaults.standard.set(data, forKey: key)
    }
    private func restoreMusicQueue() {
        musicQueue = []; musicIndex = 0; musicShuffled = false; musicRepeat = .off; unshuffledQueue = []
        freeAudioItems = [:]; freeAudioCollection = nil
        let key = queueKey ?? Self.publicQueueKey
        guard let data = UserDefaults.standard.data(forKey: key), data.count <= 1_048_576,
              let saved = try? JSONDecoder().decode(QueueSnapshot.self, from: data),
              saved.items.count <= 500, (saved.original?.count ?? 0) <= 500,
              (saved.freeLibraries?.count ?? 0) <= 500 else { return }
        let current = FreeLibraryPreferences.current()
        for item in saved.freeLibraries ?? [] where FreeLibraryAudio.playable(item) &&
            FreeLibraryAudio.allowed(item, configuration: current) {
            guard freeAudioItems[item.mediaItem.Id] == nil else { freeAudioItems = [:]; return }
            freeAudioItems[item.mediaItem.Id] = item
        }
        if let collection = saved.freeCollection {
            guard FreeLibraryAudio.allowed(collection, configuration: current) else { freeAudioItems = [:]; return }
            freeAudioCollection = collection
        }
        func retained(_ item: MediaItem) -> Bool {
            guard item.Type == "Audio" else { return false }
            if item.Id.hasPrefix("free-library:") { return freeAudioItems[item.Id] != nil }
            return session != nil
        }
        musicQueue = Array(saved.items.filter(retained).prefix(500))
        let selectedID = saved.items.indices.contains(saved.index) ? saved.items[saved.index].Id : nil
        musicIndex = selectedID.flatMap { id in musicQueue.firstIndex { $0.Id == id } } ?? 0
        musicShuffled = saved.shuffled
        musicRepeat = saved.repeatMode == "one" ? .one : saved.repeatMode == "all" ? .all : .off
        unshuffledQueue = Array((saved.original ?? musicQueue).filter(retained).prefix(500))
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
        playbackRevision = UUID()
        guard let playback else { return }
        let generation = accountGeneration
        playbackTeardowns.retain(playback.stop()) { [weak self] in
            guard let self, self.accountGeneration == generation else { return }
            self.error = "Playback cleanup could not be confirmed. Check your connection."
        }
        self.playback = nil
        nextMusicCandidateKey = nil
    }

    func signOut() async { await retireAccount(preservingPairing: nil) }

    private func retireAccount(preservingPairing presentation: UUID?) async {
        guard !signingOut else { return }
        signingOut = true
        meshRecovery.stop()
        // A deliberate legacy reconnect keeps its existing native sheet and
        // incoming code. Dismissal or replacement cannot create a new owner.
        if presentation == nil || meshPairing?.id != presentation { meshPairing = nil }
        defer { signingOut = false }
        let previousSession = session ?? legacySession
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
        freeAudioItems = [:]
        freeAudioCollection = nil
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
        legacySession = nil
        requiresNativeReconnect = false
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
