import SwiftUI
#if os(iOS)
import CoreSpotlight
#endif
#if os(iOS) && !targetEnvironment(macCatalyst)
import ActivityKit
import CryptoKit
import ImageIO
import MusicKit
import Security
import UIKit
#endif

@main struct BluefinApp: App {
    @StateObject private var store = LibraryStore()
    @AppStorage("bluefin.appearance") private var appearance = 0
    init() {
        #if DEBUG && os(iOS) && targetEnvironment(simulator)
        let initialStore: LibraryStore
        if #available(iOS 17, *), LibraryNavigationUITestFixture.requested {
            initialStore = LibraryNavigationUITestFixture.makeStore()
        } else {
            initialStore = LibraryStore()
        }
        #else
        let initialStore = LibraryStore()
        #endif
        _store = StateObject(wrappedValue: initialStore)
        NativeIntegrations.attach(to: initialStore)
        BluefinStyle.configureChrome()
    }
    var body: some Scene {
        WindowGroup {
            if ProcessInfo.processInfo.arguments.contains(BluefinPublicPeerDiagnostic.launchArgument) {
                // Do not mount normal mesh startup, which can create a first
                // installation identity. This launch only reads an existing one.
                Color.clear.task { await BluefinDeviceLinks.shared.reportPublicIdentityIfRequested() }
            } else {
                #if DEBUG && os(iOS) && targetEnvironment(simulator)
                if #available(iOS 17, *), LibraryNavigationUITestFixture.requested {
                    LibraryNavigationUITestFixture(store: store)
                } else {
                    normalEntry
                }
                #else
                normalEntry
                #endif
            }
        }
        #if targetEnvironment(macCatalyst)
        .commands { BluefinMacCommands(store: store) }
        #elseif os(visionOS)
        .defaultSize(width: 1100, height: 760)
        .windowResizability(.contentMinSize)
        #endif
    }
    private var normalEntry: some View {
        RootView().environmentObject(store).foregroundStyle(BluefinStyle.text).tint(BluefinStyle.accent).preferredColorScheme(appearance == 1 ? .light : appearance == 2 ? .dark : nil)
            #if targetEnvironment(macCatalyst)
            .frame(minWidth: 680, minHeight: 480)
            #endif
    }
}

struct RootView: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var nearby = MeshNearbyBrowser()
    @State private var liveActivityGame: SportsScoreEvent?
    @State private var liveActivityFallback = false
    @AppStorage("publicCatalogCountry") private var musicChartCountry = PublicCatalogRegion.initial
    var body: some View {
        let accountContext = store.accountContext
        let chartMarket = scenePhase == .active ? AppleMusicCharts.market(for: musicChartCountry) : nil
        return Group {
            LibraryTabs()
        }
        .bluefinScreenSurface()
        #if os(iOS) && !targetEnvironment(macCatalyst)
        .background {
            if #available(iOS 17.0, *) {
                FollowedScoreMonitor(sports: store.sports)
                PlaybackActivityMonitor(store: store, device: store.deviceMusic, apple: store.appleMusic,
                                        queue: store.appleMusic.player.queue, state: store.appleMusic.player.state)
            }
        }
        .onChange(of: accountContext) { _ in
            if #available(iOS 17.0, *) { SportsLiveActivity.shared.invalidate() }
        }
        .onChange(of: store.signingOut) { signingOut in
            if #available(iOS 17.0, *), signingOut { SportsLiveActivity.shared.invalidate() }
        }
        .sheet(item: $liveActivityGame) { event in
            SportsEventView(event: event, sports: store.sports).environmentObject(store)
        }
        .sheet(isPresented: $liveActivityFallback) {
            BluefinNavigation {
                SportsDashboard(sports: store.sports).environmentObject(store)
                        .toolbar {
                            ToolbarItem(placement: .confirmationAction) {
                                Button("Done") { liveActivityFallback = false }
                            }
                        }
            }
        }
        #endif
        #if os(iOS) || os(visionOS)
        .background {
            NativeVideoPresentation(playback: store.playback.flatMap { $0.item.Type == "Audio" ? nil : $0 }) { playback in
                guard store.playback === playback else { return }
                store.dismissPlayback()
                Task { await store.refresh() }
            }.frame(width: 0, height: 0)
        }
        #elseif !os(tvOS)
        .fullScreenCover(item: Binding(get: { store.playback?.item.Type == "Audio" ? nil : store.playback }, set: { if $0 == nil && store.playback?.item.Type != "Audio" { store.dismissPlayback() } }), onDismiss: { Task { await store.refresh() } }) { PlaybackScreen(playback: $0).environmentObject(store) }
        #endif
        .fullScreenCover(isPresented: $store.musicExpanded) {
            if let playback = store.playback, playback.item.Type == "Audio" { MusicPlayer(playback: playback).environmentObject(store).id(playback.id) }
        }
        .environmentObject(nearby)
        .task(id: chartMarket, priority: .utility) {
            let selected = store.preview ? nil : chartMarket
            AppleMusicCharts.shared.selectMarket(selected)
            if let selected { await AppleMusicCharts.shared.preload(selected) }
        }
        .task(id: store.signingOut ? nil : accountContext) {
            guard !Task.isCancelled, accountContext == store.accountContext else { return }
            store.appleMusic.bind(to: store)
        }
        #if !os(tvOS)
        .sheet(isPresented: $store.deviceMusicVisible) { DeviceMusicView().environmentObject(store) }
        #endif
        .task {
            BluefinPeerNearby.shared.setForeground(scenePhase != .background)
            await BluefinDeviceLinks.shared.startMesh()
            MeshRevocationQueue.shared.watchConnectivity()
            Task { await MeshRevocationQueue.shared.retry() }
            NativeIntegrations.attach(to: store)
            #if os(iOS)
            if #available(iOS 16.0, *) { BluefinAppShortcuts.updateAppShortcutParameters() }
            #endif
        }
        .bluefinUtilityPresentation(item: $store.meshPairing) { pairing in
            MeshPairingView(initialCode: pairing.code, reconnectTarget: pairing.target, reconnectContext: pairing.context,
                peerOnly: pairing.peerOnly, automaticallyRequestApproval: pairing.automaticallyRequestApproval)
                .environmentObject(store).environmentObject(nearby)
        }
        #if !os(tvOS)
        .onOpenURL { url in
            #if os(iOS) && !targetEnvironment(macCatalyst)
            if #available(iOS 17.0, *), url.absoluteString == BluefinPlaybackActivity.playerURL.absoluteString {
                openActiveMusicPlayer()
                return
            }
            if #available(iOS 17.0, *), url.absoluteString == BluefinPlaybackActivity.scoreURL.absoluteString {
                if let game = SportsLiveActivity.shared.event { liveActivityGame = game }
                else { liveActivityFallback = true }
                return
            }
            #endif
            guard url.scheme == "bluefin", url.host == "connect" else { return }
            Task { await store.openMeshPairingLink(url) }
        }
        #endif
        .onChange(of: scenePhase) { phase in
            BluefinPeerNearby.shared.setForeground(phase != .background)
            if phase == .active {
                store.appleMusic.refreshIfConnected()
                Task { await MeshRevocationQueue.shared.retry() }
                Task { await BluefinMeshProtocols.shared.reconnect() }
            }
            Task { await store.handleMeshScene(phase) }
        }
        .task(id: store.signingOut ? nil : store.accountContext) {
            store.watchMeshConnectivity()
            NativeIntegrations.shared.rooms.connect(to: store)
        }
        .onAppear { nearby.updateContext(foreground: scenePhase != .background, paired: store.session?.meshSessionId != nil) }
        .onChange(of: scenePhase) { phase in
            nearby.updateContext(foreground: phase != .background, paired: store.session?.meshSessionId != nil)
        }
        .onChange(of: store.session?.meshSessionId) { reference in
            nearby.updateContext(foreground: scenePhase != .background, paired: reference != nil)
        }
        .task(id: nearby.revision.uuidString + (store.session?.meshSessionId ?? "")) {
            await nearby.refresh(store.session)
        }
        .task(id: store.signingOut ? nil : accountContext) {
            guard !Task.isCancelled, !store.signingOut, accountContext == store.accountContext else { return }
            await store.offline.connect(store.session, context: accountContext)
        }
        .task(id: store.initialHomeLoaded ? accountContext : nil) {
            guard !Task.isCancelled, !store.signingOut, accountContext == store.accountContext, store.initialHomeLoaded else { return }
            await store.sports.connect(store.session)
        }
        #if BLUEFIN_SHAREPLAY
        .safeAreaInset(edge: .bottom, spacing: 12) { NativeSharePlayControls().padding() }
        #endif
        #if os(iOS)
        .onContinueUserActivity(CSSearchableItemActionType) { activity in
            Task { do { try await NativeIntegrations.shared.continueSpotlight(activity) } catch { store.error = error.localizedDescription } }
        }
        #endif
        .alert("Bluefin", isPresented: Binding(get: { store.error != nil }, set: { if !$0 { store.error = nil } })) {
            Button("OK") { store.error = nil }
        } message: { Text(store.error ?? "") }
    }

    #if os(iOS) && !targetEnvironment(macCatalyst)
    private func openActiveMusicPlayer() {
        guard !store.preview, !store.signingOut else { return }
        if let playback = store.playback, playback.item.Type == "Audio",
           !playback.isLibraryPlayback || store.session != nil {
            store.musicExpanded = true
        } else if store.deviceMusic.player != nil {
            store.deviceMusicVisible = true
        } else if store.appleMusic.permissionGranted, store.appleMusic.hasPlayback {
            store.appleMusic.expanded = true
        }
    }
    #endif
}

#if os(iOS) && !targetEnvironment(macCatalyst)
@available(iOS 17.0, *)
@MainActor private enum PlaybackActivitySource {
    enum Identity: Equatable {
        case native(UUID, String)
        case apple(String)
    }

    case native(PlaybackController)
    case apple(AppleMusicConnection, MusicKit.MusicPlayer.Queue.Entry)

    static func current(in store: LibraryStore) -> Self? {
        guard !store.preview, !store.signingOut else { return nil }
        if let playback = store.playback, playback.item.Type == "Audio",
           !playback.isLibraryPlayback || store.session != nil {
            return .native(playback)
        }
        if let playback = store.deviceMusic.player { return .native(playback) }
        let apple = store.appleMusic
        if apple.permissionGranted, apple.hasPlayback, let entry = apple.player.queue.currentEntry {
            return .apple(apple, entry)
        }
        return nil
    }

    var identity: Identity {
        switch self {
        case let .native(playback): .native(playback.id, playback.item.Id)
        case let .apple(_, entry): .apple(entry.id)
        }
    }

    func canSkip(forward: Bool) -> Bool {
        switch self {
        case let .native(playback):
            return (forward ? playback.onNext : playback.onPrevious) != nil
        case let .apple(apple, entry):
            let entries = apple.player.queue.entries
            guard let index = entries.firstIndex(where: { $0.id == entry.id }), entries.count > 1 else { return false }
            if apple.player.state.repeatMode == .all { return true }
            return forward ? entries.index(after: index) != entries.endIndex : index != entries.startIndex
        }
    }

    func perform(_ action: BluefinPlaybackAction) {
        switch self {
        case let .native(playback):
            switch action {
            case .play: playback.resume()
            case .pause: playback.pause()
            case .previous: if canSkip(forward: false) { playback.previousTrack() }
            case .next: if canSkip(forward: true) { playback.nextTrack() }
            }
        case let .apple(apple, _):
            switch action {
            case .play:
                if apple.player.state.playbackStatus != .playing { apple.togglePlayback() }
            case .pause: apple.player.pause()
            case .previous: if canSkip(forward: false) { apple.skip(forward: false) }
            case .next: if canSkip(forward: true) { apple.skip(forward: true) }
            }
        }
    }
}

@available(iOS 17.0, *)
private struct PlaybackActivitySnapshot: Equatable {
    let identity: PlaybackActivitySource.Identity
    let state: BluefinPlaybackActivity.ContentState
    let previous: Bool
    let next: Bool

    @MainActor init(source: PlaybackActivitySource, state: BluefinPlaybackActivity.ContentState) {
        identity = source.identity
        self.state = state
        previous = source.canSkip(forward: false)
        next = source.canSkip(forward: true)
    }
}

@available(iOS 17.0, *)
private struct PlaybackActivityMonitor: View {
    @ObservedObject var store: LibraryStore
    @ObservedObject var device: DeviceMusicLibrary
    @ObservedObject var apple: AppleMusicConnection
    @ObservedObject var queue: ApplicationMusicPlayer.Queue
    @ObservedObject var state: MusicKit.MusicPlayer.State

    var body: some View {
        switch PlaybackActivitySource.current(in: store) {
        case let .native(playback): LocalPlaybackActivity(playback: playback)
        case let .apple(apple, entry):
            ApplePlaybackActivity(apple: apple, entry: entry, isPlaying: state.playbackStatus == .playing)
        case nil: PlaybackActivityUpdate(snapshot: nil)
        }
    }
}

@available(iOS 17.0, *)
private struct LocalPlaybackActivity: View {
    @ObservedObject var playback: PlaybackController

    var body: some View {
        PlaybackActivityUpdate(snapshot: .init(source: .native(playback),
            state: .init(title: playback.item.title,
                         artist: playback.item.Artists?.joined(separator: ", ") ?? playback.item.AlbumArtist,
                         isPlaying: playback.isPlaying, artwork: playback.activityArtwork)))
    }
}

@available(iOS 17.0, *)
private struct ApplePlaybackActivity: View {
    let apple: AppleMusicConnection
    let entry: MusicKit.MusicPlayer.Queue.Entry
    let isPlaying: Bool
    @State private var artwork: (entryID: String, thumbnail: Data)?

    var body: some View {
        PlaybackActivityUpdate(snapshot: .init(source: .apple(apple, entry),
            state: .init(title: entry.title, artist: entry.subtitle, isPlaying: isPlaying,
                         artwork: artwork?.entryID == entry.id ? artwork?.thumbnail : nil)))
            .task(id: entry.id) {
                guard let url = entry.artwork?.url(width: 64, height: 64),
                      let thumbnail = await PlaybackActivityArtwork.load(url), !Task.isCancelled else { return }
                artwork = (entry.id, thumbnail)
            }
    }
}

@available(iOS 17.0, *)
enum PlaybackActivityArtwork {
    @MainActor static func thumbnail(_ image: UIImage) -> Data? {
        let side: CGFloat = 44
        let size = image.size
        guard size.width > 0, size.height > 0 else { return nil }
        let scale = min(side / size.width, side / size.height)
        let output = CGSize(width: max(1, floor(size.width * scale)), height: max(1, floor(size.height * scale)))
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = true
        let rendered = UIGraphicsImageRenderer(size: output, format: format).image { _ in
            image.draw(in: CGRect(origin: .zero, size: output))
        }
        for quality: CGFloat in [0.78, 0.52, 0.28] {
            if let data = rendered.jpegData(compressionQuality: quality),
               data.count <= BluefinPlaybackActivity.ContentState.artworkByteLimit { return data }
        }
        return nil
    }

    @MainActor static func load(_ url: URL) async -> Data? {
        guard url.scheme == "https" else { return nil }
        do {
            let (bytes, response) = try await URLSession.shared.bytes(from: url)
            guard let response = response as? HTTPURLResponse, response.statusCode == 200,
                  response.mimeType?.hasPrefix("image/") == true, response.url?.scheme == "https" else { return nil }
            let limit = 64 * 1024
            var data = Data()
            for try await byte in bytes {
                guard data.count < limit, !Task.isCancelled else { return nil }
                data.append(byte)
            }
            let options: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
                                            kCGImageSourceThumbnailMaxPixelSize: 44]
            guard let source = CGImageSourceCreateWithData(data as CFData, nil),
                  let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return nil }
            return thumbnail(UIImage(cgImage: image))
        } catch { return nil }
    }
}

@available(iOS 17.0, *)
private struct PlaybackActivityUpdate: View {
    let snapshot: PlaybackActivitySnapshot?
    @Environment(\.scenePhase) private var scenePhase
    @ObservedObject private var live = SportsLiveActivity.shared

    var body: some View {
        Color.clear.frame(width: 0, height: 0).accessibilityHidden(true)
            .onChange(of: snapshot, initial: true) { _, latest in
                PlaybackActivityCoordinator.shared.update(latest, score: live.playbackScore, foreground: scenePhase == .active)
            }
            .onChange(of: scenePhase) { _, phase in
                PlaybackActivityCoordinator.shared.update(snapshot, score: live.playbackScore, foreground: phase == .active)
            }
            .onChange(of: live.playbackScore) { _, score in
                PlaybackActivityCoordinator.shared.update(snapshot, score: score, foreground: scenePhase == .active)
            }
            .task(id: scenePhase == .active) {
                if scenePhase == .active { await live.reconcileBackground() }
            }
            .task {
                for await enabled in ActivityAuthorizationInfo().activityEnablementUpdates {
                    if !enabled { live.invalidate() }
                }
            }
            .task(id: scenePhase == .active ? live.trackingID : nil) {
                guard scenePhase == .active, let key = live.trackingID else { return }
                await live.refresh(key: key)
            }
    }
}

@available(iOS 17.0, *)
@MainActor private final class PlaybackActivityCoordinator {
    static let shared = PlaybackActivityCoordinator()
    private var activity: Activity<BluefinPlaybackActivity>?
    private var lastContent: BluefinPlaybackActivity.ContentState?
    private var revision = UUID()
    private var pending: Task<Void, Never>?
    private var reconciled = false
    private var owner: PlaybackActivitySource.Identity?
    private var commandToken: UUID?

    private init() {
        BluefinPlaybackControlIntent.handler = { [weak self] action, token in
            guard let self, commandToken == token, let owner,
                  let store = NativeIntegrations.shared.store,
                  let source = PlaybackActivitySource.current(in: store),
                  source.identity == owner,
                  activity?.activityState == .active ||
                    (activity?.activityState == .stale && lastContent?.liveScore != nil) else { return }
            source.perform(action)
        }
    }

    func update(_ snapshot: PlaybackActivitySnapshot?, score: BluefinPlaybackActivity.ContentState.LiveScore?, foreground: Bool) {
        if owner != snapshot?.identity {
            owner = snapshot?.identity
            commandToken = owner.map { _ in UUID() }
        }
        var state = snapshot?.state
        if let snapshot, let commandToken {
            state?.controls = .init(token: commandToken, previous: snapshot.previous, next: snapshot.next)
        }
        if let score {
            if state == nil { state = .init(title: "", artist: nil, isPlaying: false) }
            state?.attach(score)
        }
        let ticket = UUID()
        revision = ticket
        let previous = pending
        pending = Task { [weak self] in
            await previous?.value
            guard let self, revision == ticket else { return }
            await apply(state, foreground: foreground, ticket: ticket)
        }
    }

    private func apply(_ state: BluefinPlaybackActivity.ContentState?, foreground: Bool, ticket: UUID) async {
        if !reconciled {
            for orphan in Activity<BluefinPlaybackActivity>.activities {
                await orphan.end(nil, dismissalPolicy: .immediate)
            }
            reconciled = true
        }
        guard revision == ticket else { return }
        guard let state, ActivityAuthorizationInfo().areActivitiesEnabled else {
            let retired = activity
            activity = nil
            lastContent = nil
            await retired?.end(nil, dismissalPolicy: .immediate)
            return
        }
        let stale = state.liveScore?.refreshBy ?? Date().addingTimeInterval(state.isPlaying ? 7200 : 300)
        let content = ActivityContent(state: state, staleDate: stale)
        if let activity {
            guard state != lastContent else { return }
            lastContent = state
            await activity.update(content)
        } else if foreground, state.isPlaying || state.liveScore != nil {
            activity = try? Activity.request(attributes: BluefinPlaybackActivity(), content: content, pushType: nil)
            lastContent = state
        }
    }
}

@available(iOS 17.0, *)
struct ForegroundFollowedContest: Decodable, Sendable {
    typealias Identity = BluefinScoreActivity.Followed.Contest

    let identity: Identity
    let startsAt: String
    let multiDay: Bool
    let targets: [SportsFollowTarget]
    let content: BluefinScoreActivity.ContentState

    var observedAt: Date { Date(timeIntervalSince1970: Double(content.observedAt)) }

    func admissible(in scope: Scope, now: Date) -> Bool {
        let eventLifetime: TimeInterval = multiDay ? 7 * 86_400 : 8 * 3600
        guard identity.competitionId == scope.competitionID, identity.date == scope.date,
              !identity.eventId.isEmpty, !identity.contestId.isEmpty,
              !targets.isEmpty, targets.count <= 3, Set(targets).count == targets.count,
              targets.allSatisfy({ $0.valid && scope.targets.contains($0) }),
              !content.final, let contest = content.contest,
              let start = SportsScoreDate.parse(startsAt),
              (-5...45).contains(now.timeIntervalSince(observedAt)),
              (-300...eventLifetime).contains(now.timeIntervalSince(start)) else { return false }
        switch contest.kind {
        case "teamMatch", "athleteMatch":
            guard let ordered = identity.participantIds, ordered.count == 2,
                  Set(ordered).count == 2 else { return false }
            return contest.rows.map(\.id) == ordered
        case "leaderboard":
            return identity.participantIds == nil && (1...3).contains(contest.rows.count)
                && Set(contest.rows.map(\.id)).count == contest.rows.count
        default:
            return false
        }
    }

    struct Feed: Decodable, Sendable {
        let schema: Int
        let competitionId: String
        let date: String
        let matches: [ForegroundFollowedContest]

        func admitted(in scope: Scope, now: Date) -> [ForegroundFollowedContest]? {
            guard schema == 1, competitionId == scope.competitionID, date == scope.date,
                  matches.count <= 32, Set(matches.map(\.identity)).count == matches.count else { return nil }
            let current = matches.filter { $0.admissible(in: scope, now: now) }
            // Rejected projections cannot establish that a tracked event disappeared.
            return current.count == matches.count ? current : nil
        }
    }

    struct Scope: Sendable {
        let competitionID: String
        let date: String
        let targets: [SportsFollowTarget]

        func load() async throws -> Feed {
            try await RustBridge.call("publicSportsFollowedForeground", fields: [
                "competitionId": competitionID, "date": date,
                "targets": targets.map { ["competitionId": $0.competitionId,
                    "participantKind": $0.participantKind, "participantId": $0.participantId] }
            ])
        }

        static func poll(_ targets: Set<SportsFollowTarget>, preserving existing: ForegroundFollowedContest?,
                         now: Date, turn: Int) -> [Self] {
            let pinned = (existing?.targets ?? []).filter(targets.contains)
            let remaining = targets.filter { $0.valid && !pinned.contains($0) }.sorted { $0.sortKey < $1.sortKey }
            let budget = 48 - pinned.count
            let offset = remaining.isEmpty ? 0 : (turn * max(1, budget)) % remaining.count
            let ordered = Array(remaining.dropFirst(offset)) + Array(remaining.prefix(offset))
            let grouped = Dictionary(grouping: pinned + Array(ordered.prefix(budget)), by: \.competitionId)
            let keys = grouped.keys.sorted()
            guard !keys.isEmpty else { return [] }
            let rotation = turn % keys.count
            let competitions = Array(keys.dropFirst(rotation)) + Array(keys.prefix(rotation))
            var utc = Calendar(identifier: .gregorian)
            utc.timeZone = TimeZone(secondsFromGMT: 0)!
            func day(_ date: Date) -> String {
                let fields = utc.dateComponents([.year,.month,.day], from: date)
                return String(format:"%04d-%02d-%02d", fields.year ?? 0, fields.month ?? 0, fields.day ?? 0)
            }
            let today = day(now)
            let yesterday = day(now.addingTimeInterval(-86_400))
            var scopes: [Self] = []
            var available = 48
            func add(_ key: String, _ date: String) {
                guard scopes.count < 4, available > 0, let group = grouped[key],
                      !scopes.contains(where: { $0.competitionID == key && $0.date == date }) else { return }
                let selected = Array(group.prefix(available))
                available -= selected.count
                scopes.append(.init(competitionID: key, date: date, targets: selected))
            }
            if let existing { add(existing.identity.competitionId, existing.identity.date) }
            for date in turn.isMultiple(of: 2) ? [today, yesterday] : [yesterday, today] {
                for key in competitions { add(key, date) }
            }
            return scopes
        }
    }
}

@available(iOS 17.0, *)
private struct FollowedScoreMonitor: View {
    @ObservedObject var sports: SportsStore
    @ObservedObject var live = SportsLiveActivity.shared
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var phase
    @AppStorage(SportsPreferences.deviceFollowingKey) private var deviceFollowing = Data()
    @AppStorage("bluefin.sports.automaticLiveActivities") private var automatic = false
    @AppStorage("bluefin.sports.followedPushToStart") private var pushToStart = false
    @State private var push = FollowedScorePush()

    private struct Selection: Equatable {
        let account: UUID
        let companion: UUID?
        let awaitingAccountPreferences: Bool
        let preferenceRevision: String?
        let teams: Set<String>
        let targets: Set<SportsFollowTarget>
        let enabled: Bool
        let remote: Bool
    }

    private var selection: Selection {
        let preferences = sports.saved?.preferences ?? SportsPreferences.deviceFollowing(deviceFollowing)
        let targets = (preferences.followTargets ?? []).filter(\.valid)
        let teams = preferences.teams.union(targets.compactMap(\.legacyTeamKey))
        return .init(account: store.accountContext, companion: store.companionContext,
                     awaitingAccountPreferences: store.session != nil && sports.saved == nil,
                     preferenceRevision: sports.saved?.etag, teams: Set(teams.filter { $0.hasPrefix("espn:") }),
                     targets: targets, enabled: automatic && !store.preview && !store.signingOut,
                     remote: pushToStart && (store.session == nil || store.companionContext != nil))
    }

    var body: some View {
        Color.clear.frame(width: 0, height: 0).accessibilityHidden(true)
            .onChange(of: selection) { previous, current in
                if previous.account != current.account || previous.targets != current.targets
                    || current.awaitingAccountPreferences || !current.enabled {
                    live.retireForegroundContest(resetSuppression: previous.account != current.account)
                }
                live.retireAutomatic(unless: current.enabled ? current.teams : [])
            }
            .onChange(of: phase) { _, current in
                if current == .background { live.retireForegroundContest() }
            }
            .task(id: selection) {
                if #available(iOS 18, *) {
                    let current = selection
                    let teams = current.awaitingAccountPreferences ? nil : current.teams
                    let targets = current.awaitingAccountPreferences ? nil : current.targets
                    await push.run(owner: current.companion, teams: current.enabled && current.remote ? teams : [],
                                   targets: current.enabled && current.remote ? targets : [])
                }
            }
            .task(id: phase == .active ? selection : nil) {
                let current = selection
                guard phase == .active, current.enabled, !current.awaitingAccountPreferences,
                      !current.teams.isEmpty || !current.targets.isEmpty else { return }
                await discover(current)
            }
    }

    private func discover(_ current: Selection) async {
        let leagues = SportsScoreLeague.allCases.filter { league in
            current.teams.contains { $0.hasPrefix("espn:\(league.rawValue):") }
        }
        var turn = 0
        while isCurrent(current) {
            let activitiesAllowed = ActivityAuthorizationInfo().areActivitiesEnabled
            if !activitiesAllowed { live.retireForegroundContest() }
            if live.event == nil, !current.targets.isEmpty, activitiesAllowed {
                await discoverTyped(current, turn: turn)
            }
            if isCurrent(current), live.event == nil, live.foregroundContest == nil, activitiesAllowed {
                for league in leagues {
                    guard isCurrent(current), live.event == nil, live.foregroundContest == nil else { break }
                    guard let board = try? await PublicSportsScoreboard.load(league: league, date: Date()),
                          isCurrent(current), live.foregroundContest == nil, !board.stale,
                          let asOf = SportsScoreDate.parse(board.fetchedAt), abs(asOf.timeIntervalSinceNow) <= 45 else {
                        continue
                    }
                    if let event = board.events.first(where: { live.canAutomaticallyTrack($0, teams: current.teams) }) {
                        live.toggle(event, automatic: true)
                        if #available(iOS 18, *), current.remote {
                            break
                        }
                        live.enableBackground()
                        break
                    }
                }
            }
            turn = (turn + 1) % 8192
            do { try await Task.sleep(for: .seconds(live.foregroundContest == nil ? 120 : 30)) } catch { return }
        }
    }

    private func isCurrent(_ current: Selection) -> Bool {
        !Task.isCancelled && phase == .active && current == selection
    }

    private func discoverTyped(_ current: Selection, turn: Int) async {
        let previouslyTracked = live.foregroundContest?.identity
        let scopes = ForegroundFollowedContest.Scope.poll(current.targets, preserving: live.foregroundContest,
                                                          now: Date(), turn: turn)
        for scope in scopes {
            guard isCurrent(current), live.event == nil else { return }
            let pinned = live.foregroundContest
            if let pinned, pinned.identity.competitionId != scope.competitionID || pinned.identity.date != scope.date {
                continue
            }
            guard let feed = try? await scope.load(), isCurrent(current), live.event == nil,
                  let matches = feed.admitted(in: scope, now: Date()) else { continue }
            if let pinned {
                guard live.foregroundContest?.identity == pinned.identity else { return }
                if let match = matches.first(where: { $0.identity == pinned.identity }) {
                    await live.showForegroundContest(match) { isCurrent(current) }
                } else {
                    live.retireForegroundContest()
                }
                return
            }
            if previouslyTracked == nil {
                for match in matches {
                    guard isCurrent(current), live.event == nil else { return }
                    await live.showForegroundContest(match) { isCurrent(current) }
                    if live.foregroundContest != nil { return }
                }
            }
        }
        guard isCurrent(current), let stillTracked = live.foregroundContest,
              stillTracked.identity == previouslyTracked,
              Date().timeIntervalSince(stillTracked.observedAt) > 90 else { return }
        live.retireForegroundContest()
    }
}

@available(iOS 17.0, *)
private struct ScorePushLease: Codable, Equatable {
    struct Game: Codable, Equatable {
        let league: String?
        let id: String?
        let homeId: String?
        let awayId: String?
        var contest: BluefinScoreActivity.Followed.Contest? = nil
        var scope: UUID? = nil
    }

    let epoch: UUID
    let id: UUID
    let secret: String
    let activityId: String
    let game: Game
    let expiresAt: UInt64
}

@available(iOS 17.0, *)
@MainActor private enum ScorePushService {
    struct Availability: Decodable {
        let epoch: UUID
        let leaseSeconds: UInt64
        let serverTime: UInt64
    }
    struct Change: Encodable {
        let lease: ScorePushLease
        let revision: Int
        let token: String?

        func encode(to encoder: Encoder) throws {
            try lease.encode(to: encoder)
            var fields = encoder.container(keyedBy: Key.self)
            try fields.encode(revision, forKey: .revision)
            try fields.encodeIfPresent(token, forKey: .token)
        }

        private enum Key: String, CodingKey { case revision, token }
    }

    private static func endpoint(followed: Bool = false) -> URL? {
        guard let origin = Bundle.main.object(forInfoDictionaryKey: "BluefinPublicCatalogOrigin") as? String,
              var url = URLComponents(string: origin), url.scheme == "https",
              let host = url.host, !host.isEmpty, url.port == nil || url.port == 443,
              url.user == nil, url.password == nil, url.query == nil, url.fragment == nil,
              url.path.isEmpty || url.path == "/" else { return nil }
        url.path = "/Bluefin/Public/v1/sports-activity" + (followed ? "/followed" : "")
        return url.url
    }

    static var availableToConfigure: Bool { endpoint() != nil }

    private final class NoRedirect: NSObject, URLSessionTaskDelegate {
        func urlSession(_ session: URLSession, task: URLSessionTask,
                        willPerformHTTPRedirection response: HTTPURLResponse,
                        newRequest request: URLRequest) async -> URLRequest? { nil }
    }

    private static let transport: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.httpCookieStorage = nil
        config.urlCredentialStorage = nil
        config.urlCache = nil
        config.timeoutIntervalForRequest = 6
        config.timeoutIntervalForResource = 8
        return URLSession(configuration: config, delegate: NoRedirect(), delegateQueue: nil)
    }()

    static func keychain(account: String = "release-receipt") -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "org.glopyglerky.bluefin.score-activity",
         kSecAttrAccount as String: account,
         kSecAttrSynchronizable as String: false]
    }

    static func stored() throws -> ScorePushLease? {
        var request = keychain()
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else { throw Failure.unavailable }
        return try JSONDecoder().decode(ScorePushLease.self, from: data)
    }

    static func save(_ lease: ScorePushLease) throws {
        let data = try JSONEncoder().encode(lease)
        var request = keychain()
        request[kSecValueData as String] = data
        request[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        guard SecItemAdd(request as CFDictionary, nil) == errSecSuccess else { throw Failure.unavailable }
    }

    static func discard(_ lease: ScorePushLease) {
        guard (try? stored()) == lease else { return }
        SecItemDelete(keychain() as CFDictionary)
    }

    static func availability(followed: Bool = false) async throws -> Availability {
        guard let endpoint = endpoint(followed: followed) else { throw Failure.unavailable }
        let (bytes, response) = try await transport.bytes(from: endpoint)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw Failure.unavailable }
        var data = Data()
        for try await byte in bytes {
            guard data.count < 1024 else { throw Failure.unavailable }
            data.append(byte)
        }
        let result = try JSONDecoder().decode(Availability.self, from: data)
        let maxLease: UInt64 = followed ? 7 * 24 * 60 * 60 : 7200
        guard (60...maxLease).contains(result.leaseSeconds),
              abs(Double(result.serverTime) - Date().timeIntervalSince1970) <= 120 else {
            throw Failure.unavailable
        }
        return result
    }

    static func modify(_ change: some Encodable) async throws {
        try await post(JSONEncoder().encode(change), followed: false)
    }

    static func post(_ body: Data, followed: Bool) async throws {
        guard let endpoint = endpoint(followed: followed) else { throw Failure.unavailable }
        var request = URLRequest(url: endpoint)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = body
        let (_, response) = try await transport.bytes(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 204 else { throw Failure.unavailable }
    }

    static func revoke(_ lease: ScorePushLease) async {
        if Date().timeIntervalSince1970 > Double(lease.expiresAt) + 120 {
            discard(lease)
            return
        }
        do {
            try await modify(Change(lease: lease, revision: 0, token: nil))
            discard(lease)
        } catch {
            // A server restart invalidates every earlier lease. Keep the
            // private receipt for the next foreground retry if status is unknown.
            if let capability = try? await availability(), capability.epoch != lease.epoch {
                discard(lease)
            }
        }
    }

    enum Failure: Error { case unavailable }
}

struct FollowedScoreEnrollment: Encodable {
    // Compact JSON for the largest accepted scope. Keep in sync with Rust MAX_ENROLLMENT_BODY.
    static let maxBodyBytes = 13_367

    struct Selection {
        let legacyTeams: Set<String>
        let targets: Set<SportsFollowTarget>

        init(teams: Set<String>, targets: Set<SportsFollowTarget>) {
            legacyTeams = teams.filter { key in
                let parts = key.split(separator: ":", omittingEmptySubsequences: false)
                return parts.count == 3 && parts[0] == "espn"
                    && SportsScoreLeague(rawValue: String(parts[1])) != nil
                    && (1...20).contains(parts[2].utf8.count)
                    && parts[2].utf8.allSatisfy { (48...57).contains($0) }
            }
            self.targets = targets.filter(\.valid)
        }

        var enrollmentTeams: Set<String> {
            legacyTeams.subtracting(targets.compactMap(\.legacyTeamKey))
        }

        var canEnroll: Bool {
            (1...48).contains(enrollmentTeams.count + targets.count)
        }
    }

    struct Scope: Encodable {
        let id: UUID
        let teams: [String]
        let targets: [SportsFollowTarget]?
        let token: String
    }

    let epoch: UUID
    let id: UUID
    let secret: String
    let issuedAt: UInt64
    let expiresAt: UInt64
    let revision: UInt32
    let scope: Scope?

    func requestBody() throws -> Data? {
        let body = try JSONEncoder().encode(self)
        return body.count <= Self.maxBodyBytes ? body : nil
    }
}

@available(iOS 17.0, *)
@MainActor private final class FollowedScorePush {
    private typealias ScoreActivity = Activity<BluefinScoreActivity>

    // Account identity and token digest stay in the device Keychain.
    private struct Receipt: Codable, Equatable {
        let id: UUID
        let secret: String
        var revision: UInt32 = 0
        var epoch: UUID?
        var owner: UUID?
        var scope: UUID?
        var teams: Set<String> = []
        var targets: Set<SportsFollowTarget>? = nil
        var tokenDigest: Data?
        var expiresAt: UInt64 = 0
        var confirmed = false
    }

    private var generation = UUID()
    private var reading: Set<String> = []
    private var contestObservers: [String: Task<Void, Never>] = [:]
    private var submitting = false
    private var pendingRefresh = false
    private var observedToken: Data?
    private let keychain = ScorePushService.keychain(account: "followed-score-receipt")

    private func read() throws -> Receipt? {
        var query = keychain
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else {
            throw ScorePushService.Failure.unavailable
        }
        return try JSONDecoder().decode(Receipt.self, from: data)
    }

    private func save(_ receipt: Receipt, replacing: Bool) throws {
        let encoded = try JSONEncoder().encode(receipt)
        var attributes: [String: Any] = [kSecValueData as String: encoded]
        let status: OSStatus
        if replacing {
            status = SecItemUpdate(keychain as CFDictionary, attributes as CFDictionary)
        } else {
            attributes[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            status = SecItemAdd(keychain.merging(attributes) { _, value in value } as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw ScorePushService.Failure.unavailable }
    }

    private func isCurrent(_ run: UUID) -> Bool { !Task.isCancelled && run == generation }

    private func desiredSelection(
        teams: Set<String>?, targets: Set<SportsFollowTarget>?, owner: UUID?, receipt: Receipt?
    ) -> FollowedScoreEnrollment.Selection {
        // Wait for signed-in preferences on a cold launch. Only the same
        // signed-in lifetime may reuse its last accepted selection.
        let fallback = receipt?.owner == owner ? receipt : nil
        return .init(teams: teams ?? fallback?.teams ?? [], targets: targets ?? fallback?.targets ?? [])
    }

    @available(iOS 18, *)
    func run(owner: UUID?, teams: Set<String>?, targets: Set<SportsFollowTarget>?) async {
        let run = UUID()
        generation = run
        cancelContestObservers()
        defer { if generation == run { cancelContestObservers() } }
        submitting = false
        pendingRefresh = false
        observedToken = ScoreActivity.pushToStartToken
        reading.removeAll()
        await withTaskGroup(of: Void.self) { group in
            group.addTask { @MainActor in
                while self.isCurrent(run) {
                    for activity in ScoreActivity.activities {
                        await self.reconcile(activity, run: run, owner: owner, teams: teams, targets: targets)
                    }
                    await self.synchronize(run: run, owner: owner, teams: teams, targets: targets)
                    do { try await Task.sleep(for: .seconds(120)) } catch { return }
                }
            }
            group.addTask { @MainActor in
                for await token in ScoreActivity.pushToStartTokenUpdates {
                    guard self.isCurrent(run) else { return }
                    self.observedToken = token
                    await self.synchronize(run: run, owner: owner, teams: teams, targets: targets)
                }
            }
            group.addTask { @MainActor in
                for await activity in ScoreActivity.activityUpdates {
                    guard self.isCurrent(run) else { return }
                    await self.reconcile(activity, run: run, owner: owner, teams: teams, targets: targets)
                }
            }
        }
    }

    @available(iOS 18, *)
    private func synchronize(run: UUID, owner: UUID?, teams: Set<String>?, targets: Set<SportsFollowTarget>?) async {
        guard isCurrent(run) else { return }
        if submitting {
            pendingRefresh = true
            return
        }
        submitting = true
        repeat {
            pendingRefresh = false
            do { try await submit(run: run, owner: owner, teams: teams, targets: targets) } catch {}
            guard isCurrent(run) else { return }
        } while pendingRefresh
        submitting = false
    }

    @available(iOS 18, *)
    private func submit(run: UUID, owner: UUID?, teams: Set<String>?, targets: Set<SportsFollowTarget>?) async throws {
        let old = try read()
        let selection = desiredSelection(teams: teams, targets: targets, owner: owner, receipt: old)
        let legacy = selection.enrollmentTeams
        let selectedTargets = selection.targets
        // An oversized selection follows the same retirement path as opt-out.
        let hasSelection = ActivityAuthorizationInfo().areActivitiesEnabled && selection.canEnroll
        let token = !hasSelection ? nil : (ScoreActivity.pushToStartToken ?? observedToken)
        // An unmodified selection without a current system token can wait.
        // Account, follow and opt-out changes must still retire the old scope.
        if token == nil {
            guard let old, !old.confirmed || old.scope != nil else { return }
            if hasSelection, old.owner == owner, old.teams == legacy, old.targets ?? [] == selectedTargets { return }
        }
        let capability = try await ScorePushService.availability(followed: true)
        guard isCurrent(run) else { return }
        // Resolve the token after the await to avoid sending a generation the
        // system rotated while the capability was being read.
        let currentToken = !hasSelection ? nil : (ScoreActivity.pushToStartToken ?? observedToken)
        let digest = currentToken.map { Data(SHA256.hash(data: $0)) }
        let scope: UUID? = currentToken.map { _ in
            if let old, old.epoch == capability.epoch, old.owner == owner, old.teams == legacy,
               old.targets ?? [] == selectedTargets, old.tokenDigest == digest, let scope = old.scope { return scope }
            return UUID()
        }
        if currentToken == nil, old == nil { return }
        if let old, old.confirmed, old.epoch == capability.epoch, old.scope == scope,
           old.tokenDigest == digest, old.expiresAt > capability.serverTime + capability.leaseSeconds / 2 {
            return
        }
        var receipt: Receipt
        if let old {
            guard old.revision < UInt32.max else { throw ScorePushService.Failure.unavailable }
            receipt = old
        } else {
            var secret = [UInt8](repeating: 0, count: 32)
            guard SecRandomCopyBytes(kSecRandomDefault, secret.count, &secret) == errSecSuccess else {
                throw ScorePushService.Failure.unavailable
            }
            receipt = Receipt(id: UUID(), secret: secret.map { String(format: "%02x", $0) }.joined())
        }
        receipt.revision += 1
        receipt.epoch = capability.epoch
        receipt.owner = scope == nil ? nil : owner
        receipt.scope = scope
        receipt.teams = scope == nil ? [] : legacy
        receipt.targets = scope == nil ? [] : selectedTargets
        receipt.tokenDigest = digest
        receipt.expiresAt = capability.serverTime + capability.leaseSeconds
        receipt.confirmed = false
        let enrollment = scope.flatMap { scope in
            currentToken.map { token in
                FollowedScoreEnrollment.Scope(
                    id: scope,
                    teams: legacy.sorted(),
                    targets: selectedTargets.isEmpty ? nil : selectedTargets.sorted { $0.sortKey < $1.sortKey },
                    token: token.map { String(format: "%02x", $0) }.joined()
                )
            }
        }
        let change = FollowedScoreEnrollment(
            epoch: capability.epoch, id: receipt.id, secret: receipt.secret,
            issuedAt: capability.serverTime, expiresAt: receipt.expiresAt,
            revision: receipt.revision, scope: enrollment
        )
        guard let body = try change.requestBody() else {
            // Never leave a previous selection active when its replacement exceeds the service limit.
            if old?.scope != nil { try await submit(run: run, owner: owner, teams: [], targets: []) }
            return
        }
        try save(receipt, replacing: old != nil)
        try await ScorePushService.post(body, followed: true)
        guard isCurrent(run), try read() == receipt else { return }
        receipt.confirmed = true
        try save(receipt, replacing: true)
    }

    private func reconcile(_ activity: ScoreActivity, run: UUID, owner: UUID?, teams: Set<String>?, targets: Set<SportsFollowTarget>?) async {
        guard isCurrent(run), let followed = activity.attributes.followed else { return }
        let receipt: Receipt?
        do { receipt = try read() } catch { return }
        let selection = desiredSelection(teams: teams, targets: targets, owner: owner, receipt: receipt)
        if let contest = followed.contest {
            let matches = (followed.targets ?? []).map {
                SportsFollowTarget(competitionId: $0.competitionId, participantKind: $0.participantKind, participantId: $0.participantId)
            }
            guard ActivityAuthorizationInfo().areActivitiesEnabled,
                  let receipt, receipt.owner == owner, receipt.scope == followed.scope,
                  receipt.expiresAt > UInt64(max(0, Date().timeIntervalSince1970)),
                  !matches.isEmpty, matches.count <= 4,
                  matches.allSatisfy({ $0.competitionId == contest.competitionId && selection.targets.contains($0) }) else {
                contestObservers.removeValue(forKey: activity.id)?.cancel()
                await activity.end(nil, dismissalPolicy: .immediate)
                if let old = try? readContest(activity.id) { await revokeContest(old, activityId: activity.id) }
                return
            }
            SportsLiveActivity.shared.retireForegroundContest()
            if receipt.confirmed, contestObservers[activity.id] == nil, contestObservers.count < 4 {
                contestObservers[activity.id] = Task { [weak self] in
                    guard let self else { return }
                    await self.observeContest(activity, contest: contest, scope: followed.scope, receipt: receipt, run: run)
                }
            }
            return
        }
        guard let game = followed.game, followed.targets == nil else { return }
        let followedTeams = selection.legacyTeams
        let live = SportsLiveActivity.shared
        guard ActivityAuthorizationInfo().areActivitiesEnabled,
              receipt?.owner == owner, receipt?.scope == followed.scope,
              (receipt?.expiresAt ?? 0) > UInt64(max(0, Date().timeIntervalSince1970)),
              followedTeams.contains("espn:\(game.league):\(game.homeId)")
                || followedTeams.contains("espn:\(game.league):\(game.awayId)") else {
            await live.endUnselectedFollowed(activity)
            return
        }
        guard !live.ownsScoreActivity(activity), reading.insert(activity.id).inserted else { return }
        defer { if isCurrent(run) { reading.remove(activity.id) } }
        let report: SportsScoreDetail
        do {
            report = try await RustBridge.call("publicSportsEvent", fields: [
                "league": game.league, "event": ["league": game.league, "id": game.id,
                    "name": game.id, "homeId": game.homeId, "awayId": game.awayId]
            ])
        } catch { return }
        guard isCurrent(run), (try? read())?.scope == followed.scope else { return }
        guard report.schema == 1, report.provider == "ESPN", report.league == game.league,
              report.event.league == game.league, report.event.id == game.id,
              report.event.home.id == game.homeId, report.event.away.id == game.awayId,
              !report.stale, let asOf = SportsScoreDate.parse(report.fetchedAt),
              abs(asOf.timeIntervalSinceNow) <= 45 else { return }
        if report.event.isLive {
            live.adoptFollowed(activity, report: report)
        } else if report.event.status.state == "post" {
            await live.endUnselectedFollowed(activity)
        }
    }

    private struct ContestReceipt: Codable, Equatable {
        let lease: ScorePushLease
        var revision = 0
        var digest: Data?
    }

    private func contestKey(_ activityId: String) -> [String: Any] {
        ScorePushService.keychain(account: "followed-contest-" + activityId)
    }

    private func readContest(_ activityId: String) throws -> ContestReceipt? {
        var query = contestKey(activityId)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else { throw ScorePushService.Failure.unavailable }
        return try JSONDecoder().decode(ContestReceipt.self, from: data)
    }

    private func writeContest(_ value: ContestReceipt, activityId: String, replacing: Bool) throws {
        let query = contestKey(activityId)
        let data = try JSONEncoder().encode(value)
        var fields: [String: Any] = [kSecValueData as String: data]
        let status: OSStatus
        if replacing {
            status = SecItemUpdate(query as CFDictionary, fields as CFDictionary)
        } else {
            fields[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            status = SecItemAdd(query.merging(fields) { _, value in value } as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw ScorePushService.Failure.unavailable }
    }

    private func revokeContest(_ value: ContestReceipt, activityId: String) async {
        let lease = value.lease
        let expired = Date().timeIntervalSince1970 >= Double(lease.expiresAt)
        do {
            if !expired {
                try await ScorePushService.modify(ScorePushService.Change(lease: lease, revision: 0, token: nil))
            }
        } catch { return }
        if let current = try? readContest(activityId), current == value {
            SecItemDelete(contestKey(activityId) as CFDictionary)
        }
    }

    private func cancelContestObservers() {
        for task in contestObservers.values { task.cancel() }
        contestObservers.removeAll()
    }

    private func observeContest(_ activity: ScoreActivity, contest: BluefinScoreActivity.Followed.Contest,
                                scope: UUID, receipt: Receipt, run: UUID) async {
        defer { if generation == run { contestObservers.removeValue(forKey: activity.id) } }
        do {
            let capability = try await ScorePushService.availability()
            guard isCurrent(run), capability.epoch == receipt.epoch,
                  (try read())?.scope == scope else { return }
            let game = ScorePushLease.Game(league: nil, id: nil, homeId: nil, awayId: nil, contest: contest, scope: scope)
            let prior = try readContest(activity.id)
            var value: ContestReceipt
            if let prior, prior.lease.epoch == capability.epoch, prior.lease.game == game,
               prior.lease.expiresAt > capability.serverTime {
                value = prior
            } else {
                let lease = ScorePushLease(epoch: capability.epoch, id: UUID(), secret: receipt.secret,
                    activityId: activity.id, game: game,
                    expiresAt: min(receipt.expiresAt, capability.serverTime + capability.leaseSeconds))
                value = ContestReceipt(lease: lease)
                try writeContest(value, activityId: activity.id, replacing: prior != nil)
            }

            if let token = activity.pushToken {
                try await submitContest(token, activityId: activity.id, scope: scope, run: run)
            }
            // Race token rotation, terminal OS state and lease expiration in
            // this generation. A later reconciliation can renew a live contest.
            guard value.lease.expiresAt > capability.serverTime else { return }
            let remaining = value.lease.expiresAt - capability.serverTime
            try await withThrowingTaskGroup(of: Void.self) { group in
                group.addTask { @MainActor in
                    for await token in activity.pushTokenUpdates {
                        try await self.submitContest(token, activityId: activity.id, scope: scope, run: run)
                    }
                }
                group.addTask { @MainActor in
                    for await state in activity.activityStateUpdates where state == .ended || state == .dismissed { return }
                }
                group.addTask { try await Task.sleep(for: .seconds(Int64(remaining))) }
                defer { group.cancelAll() }
                _ = try await group.next()
            }
            if isCurrent(run), activity.activityState == .ended || activity.activityState == .dismissed,
               let current = try readContest(activity.id) {
                await revokeContest(current, activityId: activity.id)
            }
        } catch {
            // A retry observes the same still-retained lease and revision.
        }
    }
    private func submitContest(_ token: Data, activityId: String, scope: UUID, run: UUID) async throws {
        guard isCurrent(run), (try read())?.scope == scope,
              var value = try readContest(activityId), value.lease.game.scope == scope else {
            throw CancellationError()
        }
        let digest = Data(SHA256.hash(data: token))
        if value.digest != digest {
            guard value.revision < 8 else { throw ScorePushService.Failure.unavailable }
            value.revision += 1
            value.digest = digest
            try writeContest(value, activityId: activityId, replacing: true)
        }
        let change = ScorePushService.Change(lease: value.lease, revision: value.revision,
            token: token.map { String(format: "%02x", $0) }.joined())
        try await ScorePushService.modify(change)
    }

}

@available(iOS 17.0, *)
@MainActor final class SportsLiveActivity: ObservableObject {
    enum BackgroundState: Equatable { case off, connecting, requested, unavailable }
    private typealias Score = BluefinPlaybackActivity.ContentState.LiveScore
    static let shared = SportsLiveActivity()
    private let activitiesEnabled: @MainActor () -> Bool

    init(activitiesEnabled: @escaping @MainActor () -> Bool = {
        ActivityAuthorizationInfo().areActivitiesEnabled
    }) {
        self.activitiesEnabled = activitiesEnabled
    }

    @Published private(set) var event: SportsScoreEvent?
    @Published private(set) var score: BluefinPlaybackActivity.ContentState.LiveScore?
    private var fetchedAt: Date?
    private(set) var foregroundContest: ForegroundFollowedContest?
    private var foregroundActivity: Activity<BluefinScoreActivity>?
    private var retiringForeground = false
    private var foregroundSuppressed: ForegroundFollowedContest.Identity?
    private var automaticTracking = false
    private var suppressedGame: String?
    @Published private(set) var trackingID: UUID?
    @Published private(set) var backgroundState: BackgroundState = .off
    var playbackScore: BluefinPlaybackActivity.ContentState.LiveScore? {
        backgroundState == .requested ? nil : score
    }
    private var reconciledBackground = false
    private var backgroundOwner: UUID?
    private var backgroundActivity: Activity<BluefinScoreActivity>?
    private var backgroundLease: ScorePushLease?
    private var registration: Task<Void, Never>?
    private var stateObserver: Task<Void, Never>?
    private var deadline: Task<Void, Never>?

    func includes(_ candidate: SportsScoreEvent) -> Bool {
        event?.league == candidate.league && event?.id == candidate.id
            && event?.home.id == candidate.home.id && event?.away.id == candidate.away.id
    }

    func canAutomaticallyTrack(_ candidate: SportsScoreEvent, teams: Set<String>) -> Bool {
        candidate.isLive && suppressedGame != "\(candidate.league)/\(candidate.id)"
            && matchesFollowed(candidate, teams: teams)
    }

    func retireAutomatic(unless teams: Set<String>) {
        if automaticTracking, let event, !matchesFollowed(event, teams: teams) { invalidate() }
    }

    private func matchesFollowed(_ candidate: SportsScoreEvent, teams: Set<String>) -> Bool {
        teams.contains(candidate.home.preferenceKey(league: candidate.league))
            || teams.contains(candidate.away.preferenceKey(league: candidate.league))
    }

    func toggle(_ candidate: SportsScoreEvent, automatic: Bool = false) {
        if includes(candidate) {
            suppressedGame = "\(candidate.league)/\(candidate.id)"
            invalidate()
            return
        }
        guard candidate.isLive, activitiesEnabled() else { return }
        invalidate()
        automaticTracking = automatic
        event = candidate
        // Board data is usable immediately. Its age is unknown until the first
        // verified detail arrives, so never label it as a fresh live update.
        score = makeScore(candidate, asOf: .distantPast)
        trackingID = UUID()
    }

    func observe(_ report: SportsScoreDetail) {
        guard includes(report.event), !report.stale,
              let asOf = SportsScoreDate.parse(report.fetchedAt),
              abs(asOf.timeIntervalSinceNow) <= 90,
              fetchedAt.map({ asOf >= $0 }) ?? true,
              report.event.isLive || report.event.status.state == "post" else { return }
        fetchedAt = asOf
        event = report.event
        let position = report.progression?.football?.fieldPosition(in: report.event)
        score = makeScore(report.event, asOf: asOf,
            footballPosition: position.map { Int(($0 * 100).rounded()) },
            gameState: report.progression?.state?.activityState(in: report.event))
    }

    func refresh(key: UUID) async {
        while !Task.isCancelled, key == trackingID, let current = event {
            if let score, score.final {
                let delay = max(0, score.refreshBy.timeIntervalSinceNow)
                do { try await Task.sleep(for: .seconds(delay)) } catch { return }
                if !Task.isCancelled, key == trackingID, self.score?.final == true { invalidate() }
                return
            }
            if (fetchedAt?.timeIntervalSinceNow ?? -.infinity) < -24,
               let league = SportsScoreLeague(rawValue: current.league) {
                do {
                    let report = try await PublicSportsScoreboard.detail(current, league: league)
                    try Task.checkCancellation()
                    guard key == trackingID else { return }
                    observe(report)
                } catch is CancellationError { return } catch {}
            }
            do { try await Task.sleep(for: .seconds(30)) } catch { return }
        }
    }

    func invalidate() {
        retireForegroundContest()
        stopBackground()
        automaticTracking = false
        trackingID = nil
        event = nil
        score = nil
        fetchedAt = nil
    }


    func showForegroundContest(_ match: ForegroundFollowedContest, current: @MainActor () -> Bool) async {
        guard current(), !Task.isCancelled, activitiesEnabled(), event == nil, !retiringForeground,
              foregroundSuppressed != match.identity,
              !Activity<BluefinScoreActivity>.activities.contains(where: {
                  $0.attributes.followed != nil && ($0.activityState == .active || $0.activityState == .stale)
              }) else { return }
        if let suppressedGame, match.identity.eventId == match.identity.contestId,
           match.targets.contains(where: { target in
               guard let key = target.legacyTeamKey, let league = key.split(separator: ":").dropFirst().first else { return false }
               return suppressedGame == "\(league)/\(match.identity.eventId)"
           }) { return }
        let content = ActivityContent(state: match.content, staleDate: match.observedAt.addingTimeInterval(90))
        if let existing = foregroundContest, let activity = foregroundActivity {
            guard existing.identity == match.identity, existing.observedAt <= match.observedAt else { return }
            if activity.activityState == .dismissed {
                foregroundSuppressed = existing.identity
                retireForegroundContest()
                return
            }
            if activity.activityState == .ended {
                retireForegroundContest()
                return
            }
            foregroundContest = match
            await activity.update(content)
        } else if let activity = try? Activity.request(attributes: BluefinScoreActivity(foregroundContest: match.identity),
                                                       content: content, pushType: nil) {
            foregroundContest = match
            foregroundActivity = activity
        }
    }

    func retireForegroundContest(resetSuppression: Bool = false) {
        if resetSuppression { foregroundSuppressed = nil }
        guard let activity = foregroundActivity else { return }
        if !resetSuppression, activity.activityState == .dismissed {
            foregroundSuppressed = foregroundContest?.identity
        }
        foregroundContest = nil
        foregroundActivity = nil
        retiringForeground = true
        Task {
            await activity.end(nil, dismissalPolicy: .immediate)
            retiringForeground = false
        }
    }

    func ownsScoreActivity(_ activity: Activity<BluefinScoreActivity>) -> Bool {
        backgroundActivity?.id == activity.id || foregroundActivity?.id == activity.id
    }

    func endUnselectedFollowed(_ activity: Activity<BluefinScoreActivity>) async {
        if ownsScoreActivity(activity) { invalidate() }
        else { await activity.end(nil, dismissalPolicy: .immediate) }
    }

    func adoptFollowed(_ activity: Activity<BluefinScoreActivity>, report: SportsScoreDetail) {
        guard backgroundActivity?.id != activity.id else { return }
        if event == nil, suppressedGame != "\(report.event.league)/\(report.event.id)" {
            toggle(report.event, automatic: true)
        }
        guard includes(report.event), backgroundOwner == nil else {
            Task { await activity.end(nil, dismissalPolicy: .immediate) }
            return
        }
        observe(report)
        enableBackground(adopting: activity)
    }

    func enableBackground(adopting: Activity<BluefinScoreActivity>? = nil) {
        guard backgroundOwner == nil, let event, event.isLive, let trackingID,
              activitiesEnabled() else { return }
        let owner = UUID()
        backgroundOwner = owner
        backgroundActivity = adopting
        backgroundState = .connecting
        registration = Task { [weak self] in
            guard let self else { return }
            do {
                if let old = try ScorePushService.stored() {
                    await ScorePushService.revoke(old)
                }
                guard try ScorePushService.stored() == nil else { throw ScorePushService.Failure.unavailable }
                let service = try await ScorePushService.availability()
                try Task.checkCancellation()
                guard backgroundOwner == owner, trackingID == self.trackingID,
                      let current = self.event, includes(event), current.isLive,
                      let score else { throw CancellationError() }
                var random = [UInt8](repeating: 0, count: 32)
                guard SecRandomCopyBytes(kSecRandomDefault, random.count, &random) == errSecSuccess else {
                    throw ScorePushService.Failure.unavailable
                }
                let initial = BluefinScoreActivity.ContentState(
                    away: score.away, home: score.home, awayScore: score.awayScore, homeScore: score.homeScore,
                    status: score.status, observedAt: UInt64(max(0, fetchedAt?.timeIntervalSince1970 ?? 0)),
                    final: score.final, footballPosition: score.footballPosition, gameState: score.gameState)
                let activity = try adopting ?? Activity.request(attributes: BluefinScoreActivity(),
                    content: .init(state: initial, staleDate: score.refreshBy), pushType: .token)
                backgroundActivity = activity
                let lease = ScorePushLease(epoch: service.epoch, id: UUID(),
                    secret: random.map { String(format: "%02x", $0) }.joined(), activityId: activity.id,
                    game: .init(league: event.league, id: event.id, homeId: event.home.id, awayId: event.away.id),
                    expiresAt: service.serverTime + service.leaseSeconds)
                try ScorePushService.save(lease)
                backgroundLease = lease
                watchActivity(activity, owner: owner, seconds: service.leaseSeconds)

                var revision = 0
                var lastToken: Data?
                // A token can be ready before the asynchronous sequence is observed.
                if let initialToken = activity.pushToken {
                    revision = 1
                    try await submit(initialToken, lease: lease, revision: revision, owner: owner)
                    lastToken = initialToken
                }
                for await token in activity.pushTokenUpdates {
                    try Task.checkCancellation()
                    guard backgroundOwner == owner else { return }
                    guard token != lastToken else { continue }
                    revision += 1
                    guard revision <= 8 else { throw ScorePushService.Failure.unavailable }
                    try await submit(token, lease: lease, revision: revision, owner: owner)
                    lastToken = token
                }
                if !Task.isCancelled, backgroundOwner == owner { stopBackground(.unavailable) }
            } catch {
                if !Task.isCancelled, backgroundOwner == owner { stopBackground(.unavailable) }
            }
        }
    }

    private func submit(_ token: Data, lease: ScorePushLease, revision: Int, owner: UUID) async throws {
        let change = ScorePushService.Change(lease: lease, revision: revision,
            token: token.map { String(format: "%02x", $0) }.joined())
        do {
            try await ScorePushService.modify(change)
        } catch {
            // A lost response can safely retry the exact generation.
            try await Task.sleep(for: .seconds(1))
            guard backgroundOwner == owner else { throw CancellationError() }
            try await ScorePushService.modify(change)
        }
        try Task.checkCancellation()
        guard backgroundOwner == owner else { throw CancellationError() }
        backgroundState = .requested
    }

    private func watchActivity(_ activity: Activity<BluefinScoreActivity>, owner: UUID, seconds: UInt64) {
        stateObserver = Task { [weak self] in
            for await state in activity.activityStateUpdates {
                guard let self, !Task.isCancelled, backgroundOwner == owner else { return }
                if state == .ended || state == .dismissed {
                    if activity.content.state.final || state == .dismissed { invalidate() }
                    else { stopBackground(.unavailable) }
                    return
                }
            }
        }
        deadline = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(18)) } catch { return }
            guard let self, backgroundOwner == owner else { return }
            guard backgroundState == .requested else { stopBackground(.unavailable); return }
            do { try await Task.sleep(for: .seconds(Int64(seconds) - 18)) } catch { return }
            if backgroundOwner == owner { stopBackground(.unavailable) }
        }
    }

    func reconcileBackground() async {
        if !reconciledBackground {
            reconciledBackground = true
            for orphan in Activity<BluefinScoreActivity>.activities
                where !ownsScoreActivity(orphan) && orphan.attributes.followed == nil {
                await orphan.end(nil, dismissalPolicy: .immediate)
            }
        }
        if backgroundOwner == nil, let lease = try? ScorePushService.stored() {
            await ScorePushService.revoke(lease)
        } else if backgroundState == .requested, let lease = backgroundLease {
            let capability = try? await ScorePushService.availability()
            guard !Task.isCancelled, backgroundLease == lease else { return }
            if let capability, capability.epoch != lease.epoch { stopBackground(.unavailable) }
        }
    }

    func stopBackground(_ state: BackgroundState = .off) {
        let activity = backgroundActivity
        let lease = backgroundLease
        backgroundOwner = nil
        backgroundActivity = nil
        backgroundLease = nil
        registration?.cancel()
        stateObserver?.cancel()
        deadline?.cancel()
        registration = nil
        stateObserver = nil
        deadline = nil
        backgroundState = state
        Task {
            await activity?.end(nil, dismissalPolicy: .immediate)
            if let lease { await ScorePushService.revoke(lease) }
        }
    }

    private func makeScore(_ event: SportsScoreEvent, asOf: Date, footballPosition: Int? = nil,
                           gameState: BluefinActivityGameState? = nil) -> Score {
        let final = event.status.state == "post"
        let status = asOf == .distantPast ? "Waiting for update" :
            event.status.detail ?? (final ? "Final" : event.status.clock ?? "Live")
        return Score(away: event.away.abbreviation ?? event.away.displayName,
                     home: event.home.abbreviation ?? event.home.displayName,
                     awayScore: event.away.score ?? "—", homeScore: event.home.score ?? "—",
                     status: status, asOf: asOf, final: final, footballPosition: footballPosition, gameState: gameState)
    }
}

@available(iOS 17.0, *)
struct SportsLiveActivityButton: View {
    let event: SportsScoreEvent
    @ObservedObject private var live = SportsLiveActivity.shared
    @State private var enabled = ActivityAuthorizationInfo().areActivitiesEnabled

    var body: some View {
        if enabled {
            let tracking = live.includes(event)
            VStack(spacing: 8) {
                Button { live.toggle(event) } label: {
                    Label(tracking ? "Stop tracking score" : "Track live score",
                          systemImage: tracking ? "bell.slash" : "dot.radiowaves.left.and.right")
                }
                .buttonStyle(.bordered)

                if tracking, ScorePushService.availableToConfigure {
                    switch live.backgroundState {
                    case .connecting, .requested:
                        Button { live.stopBackground() } label: {
                            Label("Stop background updates", systemImage: "bell.slash")
                        }
                        Text(live.backgroundState == .connecting ? "Requesting background score updates…" :
                                "Background score updates requested")
                            .font(.caption).foregroundStyle(.secondary)
                    case .off, .unavailable:
                        Button { live.enableBackground() } label: {
                            Label("Update score in background", systemImage: "bell")
                        }
                        if live.backgroundState == .unavailable {
                            Text("Background updates are unavailable. Scores refresh while Bluefin is open.")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }
            .tint(BluefinStyle.accent)
            .task {
                for await allowed in ActivityAuthorizationInfo().activityEnablementUpdates {
                    enabled = allowed
                }
            }
        }
    }
}
#endif

enum BluefinCategory: Int, CaseIterable, Identifiable {
    case home = 0, sports = 6, shows = 5, movies = 1, liveTV = 4, music = 2
    var id: Int { rawValue }
    var title: String {
        switch self {
        case .home: "Home"
        case .sports: "Sports"
        case .shows: "TV Shows"
        case .movies: "Movies"
        case .liveTV: "Live TV"
        case .music: "Music"
        }
    }
    var symbol: String {
        switch self {
        case .home: "house"
        case .sports: "sportscourt"
        case .shows: "tv"
        case .movies: "film"
        case .liveTV: "dot.radiowaves.left.and.right"
        case .music: "music.note"
        }
    }
    var videoItemType: String? {
        switch self { case .shows: "Series"; case .movies: "Movie"; default: nil }
    }
    var searchScope: UnifiedSearchScope {
        switch self {
        case .shows: .tvShows
        case .movies: .movies
        case .music: .music
        case .liveTV: .liveTv
        case .home, .sports: .all
        }
    }
}

private enum BluefinUtility: String, Identifiable {
    case search, collections, rooms, account, connect, addToLibrary
    var id: String { rawValue }
}

#if os(tvOS)
private struct TVVideoPlaybackPresentation: ViewModifier {
    @EnvironmentObject private var store: LibraryStore
    let active: Bool

    private var video: Binding<PlaybackController?> {
        Binding(get: {
            guard active, let playback = store.playback, playback.item.Type != "Audio" else { return nil }
            return playback
        }, set: { playback in
            guard active, playback == nil, let current = store.playback, current.item.Type != "Audio" else { return }
            store.dismissPlayback()
        })
    }

    func body(content: Content) -> some View {
        content.fullScreenCover(item: video, onDismiss: { Task { await store.refresh() } }) { playback in
            PlaybackScreen(playback: playback).environmentObject(store)
        }
    }
}
#endif

struct LibraryTabs: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.dynamicTypeSize) private var textSize
    @State private var selectedTab = BluefinCategory.home.rawValue
    @State private var visitedTabs: Set<Int> = [BluefinCategory.home.rawValue]
    @State private var homeVisit = UUID()
    @State private var hadLibraryConnection = false
    @State private var utility: BluefinUtility?
    @State private var searchScope = UnifiedSearchScope.all
    @FocusState private var focusedSidebarCategory: Int?
    #if os(tvOS)
    @State private var topShelfItem: MediaItem?
    @State private var topShelfRequest: URL?
    @State private var previousTab = BluefinCategory.home.rawValue
    #endif

    #if !os(tvOS)
    @AppStorage("bluefin.tabOrder") private var tabOrder = ""
    @State private var showingTabEditor = false
    private var tabLayout: BluefinTabLayout { BluefinTabLayout(savedOrder: tabOrder) }

    private var tabSelection: Binding<Int> {
        Binding(get: { tabLayout.selection(selectedTab, compact: true) }, set: select)
    }
    #endif

    private func select(_ tab: Int) {
        #if !os(tvOS)
        if tab == BluefinTabLayout.more {
            selectedTab = tab
            return
        }
        #endif
        guard BluefinCategory(rawValue: tab) != nil else { return }
        visitedTabs.insert(tab)
        if tab == BluefinCategory.home.rawValue { showHome() }
        else { selectedTab = tab }
    }

    private func openSearch(category: BluefinCategory? = nil) {
        searchScope = category?.searchScope ?? .all
        utility = .search
    }

    private func explore(_ category: BluefinCategory) {
        utility = nil
        select(category.rawValue)
    }

    private func showHome() {
        utility = nil
        #if os(tvOS)
        topShelfRequest = nil
        topShelfItem = nil
        #endif
        homeVisit = UUID()
        selectedTab = BluefinCategory.home.rawValue
    }

    var body: some View {
        GeometryReader { viewport in
            navigation(viewport: viewport.size)
                .environment(\.bluefinLandscapeShelves, BluefinNavigationLayout.usesSidebar(
                    width: viewport.size.width, height: viewport.size.height))
        }
            .environment(\.bluefinShowHome, showHome)
            .environment(\.bluefinConnect, { utility = .connect })
            .environment(\.bluefinExplore, explore)
            #if os(tvOS)
            .modifier(TVVideoPlaybackPresentation(active: utility == nil))
            #endif
            .bluefinUtilityPresentation(item: $utility) { destination in
                BluefinNavigation {
                    #if os(tvOS)
                    if destination == .connect { utilityContent(destination) }
                    else { utilityContent(destination).bluefinBackNavigation { utility = nil } }
                    #else
                    utilityContent(destination)
                        .toolbar {
                            if destination != .connect {
                                ToolbarItem(placement: .cancellationAction) {
                                    Button("Done") { utility = nil }
                                }
                            }
                        }
                    #endif
                }
                .environment(\.bluefinShowHome, showHome)
                .environment(\.bluefinConnect, { utility = .connect })
                .environment(\.bluefinExplore, explore)
                .foregroundStyle(BluefinStyle.text)
                #if os(tvOS)
                .modifier(TVVideoPlaybackPresentation(active: true))
                #else
                .tint(BluefinStyle.accent)
                #endif
            }
            #if os(iOS) && !targetEnvironment(macCatalyst)
            .onOpenURL { url in
                guard let route = WidgetRoute.admitted(url, authenticated: store.session != nil, preview: store.preview) else { return }
                switch route {
                case .library: utility = .collections
                case .search: openSearch(category: .home)
                case .music, .liveTV: select(route.tab)
                }
            }
            #elseif os(tvOS)
            .background { TVTopShelfSync(sports: store.sports) }
            .onChange(of: selectedTab) { next in
                if previousTab == 0 && next != 0 {
                    topShelfItem = nil
                    homeVisit = UUID()
                }
                previousTab = next
            }
            .onOpenURL { url in
                if url.scheme == "bluefin", url.host == "connect" {
                    Task { await store.openMeshPairingLink(url) }
                } else if TopShelfSnapshot.itemID(for: url) != nil {
                    topShelfRequest = url
                }
            }
            .task(id: topShelfRequest) {
                guard let url = topShelfRequest, store.session != nil, !store.preview,
                      let id = TopShelfSnapshot.itemID(for: url) else { return }
                defer { if topShelfRequest == url { topShelfRequest = nil } }
                do {
                    let item = try await store.detail(MediaItem(Id: id))
                    try Task.checkCancellation()
                    selectedTab = BluefinCategory.home.rawValue
                    topShelfItem = item
                } catch is CancellationError {} catch {
                    store.error = "This title is no longer available."
                }
            }
            #endif
            .onAppear { hadLibraryConnection = store.signedIn }
            .onChange(of: store.accountContext) { _ in
                if hadLibraryConnection {
                    // Retire the old account's navigation, including private detail paths.
                    visitedTabs = [BluefinCategory.home.rawValue]
                    showHome()
                }
                hadLibraryConnection = store.signedIn
            }
            .onChange(of: store.signedIn) { connected in
                if connected && utility == .connect { utility = nil }
                hadLibraryConnection = connected
            }
            .task {
                NativeIntegrations.attach(to: store)
                NativeIntegrations.shared.openLibrary = { utility = .collections }
                if store.signedIn && !store.loading { await store.refresh() }
            }
    }

    @ViewBuilder private func navigation(viewport: CGSize) -> some View {
        #if os(tvOS)
        televisionTabs.safeAreaInset(edge: .bottom, spacing: 0) {
            miniPlayer
        }
        .background(BluefinBackground())
        #else
        let wide = BluefinNavigationLayout.usesSidebar(width: viewport.width, height: viewport.height)
        let width = min(260, max(140, viewport.width * 0.23))
        #if os(iOS)
        if #available(iOS 16, macCatalyst 16, *) {
            HStack(alignment: .top, spacing: 0) {
                if wide { navigationSidebar(width: width, compact: viewport.height < 580) }
                nativeNavigation(wide: wide)
                    .modifier(NativeTabBarAccessory(appleMusic: store.appleMusic, deviceMusic: store.deviceMusic, hidden: wide))
                    .safeAreaInset(edge: .bottom, spacing: 0) {
                        if wide { miniPlayer }
                    }
            }
            .background(BluefinStyle.background)
        } else if wide {
            BluefinBottomChromeLayout {
                HStack(alignment: .top, spacing: 0) {
                    navigationSidebar(width: width, compact: true)
                    sidebarCategories
                }
            } chrome: { miniPlayer }
            .background(BluefinStyle.background)
        } else {
            nativeNavigation(wide: false)
        }
        #else
        HStack(alignment: .top, spacing: 0) {
            if wide { navigationSidebar(width: width, compact: viewport.height < 580) }
            nativeNavigation(wide: wide)
                .safeAreaInset(edge: .bottom, spacing: 0) {
                    if wide { miniPlayer }
                }
        }
        .background(BluefinStyle.background)
        #endif
        #endif
    }

    #if os(tvOS)
    private static let libraryTab = -1
    private static let searchTab = -2
    private var televisionCategories: [BluefinCategory] {
        [.home, .movies, .shows, .liveTV, .sports, .music]
    }
    private var televisionSelection: Binding<Int> {
        Binding(get: { selectedTab }, set: { tab in
            if tab == Self.libraryTab || tab == Self.searchTab {
                selectedTab = tab
            } else {
                select(tab)
            }
        })
    }

    @ViewBuilder private var televisionTabs: some View {
        if #available(tvOS 18, *) {
            TabView(selection: televisionSelection) {
                ForEach(televisionCategories) { category in
                    Tab(category.title, systemImage: category.symbol, value: category.rawValue) {
                        televisionTabContent(category)
                    }
                }
                Tab("Library", systemImage: "rectangle.stack", value: Self.libraryTab) { televisionLibrary }
                Tab(value: Self.searchTab, role: .search) { televisionSearch }
            }
            .tabViewStyle(.tabBarOnly)
        } else {
            TabView(selection: televisionSelection) {
                ForEach(televisionCategories) { category in
                    televisionTabContent(category)
                        .tabItem { Label(category.title, systemImage: category.symbol) }
                        .tag(category.rawValue)
                }
                televisionLibrary.tabItem { Label("Library", systemImage: "rectangle.stack") }.tag(Self.libraryTab)
                televisionSearch.tabItem { Label("Search", systemImage: "magnifyingglass") }.tag(Self.searchTab)
            }
        }
    }

    @ViewBuilder private func televisionTabContent(_ category: BluefinCategory) -> some View {
        if visitedTabs.contains(category.rawValue) {
            categoryNavigation(category)
                .accessibilityIdentifier("category-\(category.rawValue)")
        } else {
            Color.clear.accessibilityHidden(true)
        }
    }

    private var televisionSearch: some View {
        BluefinNavigation {
            if store.canBrowseLibrary { SearchView(showsNavigationTitle: false) }
            else { PublicCatalogExploreView(title: "Search", showsNavigationTitle: false) }
        }.id(store.accountContext)
    }

    private var televisionLibrary: some View {
        BluefinNavigation {
            ScrollView {
                HStack(alignment: .top, spacing: BluefinTVLayout.sectionSpacing) {
                    VStack(alignment: .leading, spacing: BluefinTVLayout.controlSpacing) {
                        if store.signedIn {
                            MediaNavigationLink(destination: .collections) {
                                televisionLibraryLabel("My library", symbol: "rectangle.stack")
                            }
                            .bluefinActionStyle(primary: true)
                            .accessibilityIdentifier("openCollections")
                        }
                        Button { utility = .addToLibrary } label: {
                            televisionLibraryLabel("Sources", symbol: "line.3.horizontal.decrease")
                        }
                        .bluefinActionStyle()
                        .accessibilityIdentifier("addToLibrary")
                        Button { utility = .rooms } label: {
                            televisionLibraryLabel("Watch together", symbol: "person.2")
                        }
                        .bluefinActionStyle()
                        .accessibilityIdentifier("openWatchRooms")
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .focusSection()
                    VStack(alignment: .leading, spacing: BluefinTVLayout.controlSpacing) {
                        Button { utility = .connect } label: {
                            televisionLibraryLabel(store.signedIn ? "Bluefin Connect" : "Connect a library",
                                                   symbol: "qrcode")
                        }
                        .bluefinActionStyle()
                        .accessibilityIdentifier("connect")
                        MediaNavigationLink(destination: .account) {
                            televisionLibraryLabel("Settings", symbol: "gearshape")
                        }
                        .bluefinActionStyle()
                        .accessibilityIdentifier("openAccount")
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .focusSection()
                }
                .padding(.horizontal, BluefinTVLayout.contentInset)
                .padding(.vertical, 12)
                .frame(maxWidth: 1200, alignment: .leading)
                .frame(maxWidth: .infinity)
            }
            .background(BluefinBackground())
        }.id(store.accountContext)
    }

    private func televisionLibraryLabel(_ title: String, symbol: String) -> some View {
        Label(title, systemImage: symbol)
            .font(.headline)
            .frame(maxWidth: .infinity, minHeight: 50, alignment: .leading)
    }
    #else
    private var sidebarCategories: some View {
        ZStack {
            if selectedTab == BluefinTabLayout.more { moreContent(wide: true) }
            ForEach(BluefinCategory.allCases) { category in
                if visitedTabs.contains(category.rawValue) {
                    categoryNavigation(category)
                        .opacity(selectedTab == category.rawValue ? 1 : 0)
                        .allowsHitTesting(selectedTab == category.rawValue)
                        .accessibilityHidden(selectedTab != category.rawValue)
                        .disabled(selectedTab != category.rawValue)
                        .zIndex(selectedTab == category.rawValue ? 1 : 0)
                }
            }
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func nativeNavigation(wide: Bool) -> some View {
        BluefinNativeTabs(selection: tabSelection, compact: true, categories: tabLayout.visible(compact: true)) { category in
            nativeTabContent(category, wide: wide)
        } more: {
            moreContent(wide: wide)
        }
        #if os(iOS)
        // The window orientation picks the rail. Keep UIKit from introducing a
        // second sidebar or switching the portrait tabs to the top on iPad.
        .environment(\.horizontalSizeClass, .compact)
        #endif
        .background(BluefinStyle.background)
        .tint(BluefinStyle.accent)
        .sheet(isPresented: $showingTabEditor) {
            tabEditor
        }
    }

    private var tabEditor: some View {
        BluefinNavigation {
            List {
                Section {
                    ForEach(tabLayout.order) { category in
                        Label(category.title, systemImage: category.symbol)
                            .listRowBackground(BluefinStyle.secondaryBackground)
                    }
                    .onMove { offsets, destination in
                        tabOrder = tabLayout.moving(from: offsets, to: destination)
                    }
                } footer: {
                    Text("The first four sections appear in the tab bar. The others appear in More.")
                }
            }
            .environment(\.editMode, .constant(.active))
            .navigationTitle("Edit Tabs")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { showingTabEditor = false }
                }
            }
        }
    }

    @ViewBuilder private func moreContent(wide: Bool) -> some View {
        if let category = BluefinCategory(rawValue: selectedTab),
           tabLayout.overflow.contains(category) {
            nativeTabContent(category, wide: wide, returnToMore: !wide)
        } else {
            BluefinNavigation {
                List {
                    ForEach(tabLayout.overflow) { category in
                        Button { select(category.rawValue) } label: {
                            Label(category.title, systemImage: category.symbol)
                        }
                        .accessibilityIdentifier("more-\(category.rawValue)")
                        .listRowBackground(BluefinStyle.secondaryBackground)
                    }
                    addToLibraryButton
                }
                .navigationTitle("More")
                .modifier(BluefinTabBarVisibility(hidden: wide))
                .toolbar {
                    ToolbarItem(placement: .primaryAction) {
                        Button("Edit") { showingTabEditor = true }
                            .accessibilityIdentifier("editTabs")
                    }
                }
            }
        }
    }

    @ViewBuilder private func nativeTabContent(_ category: BluefinCategory, wide: Bool, returnToMore: Bool = false) -> some View {
        if visitedTabs.contains(category.rawValue) {
            Group {
                if usesPlayerSafeAreaFallback && selectedTab == category.rawValue {
                    categoryNavigation(category, returnToMore: returnToMore, hideTabBar: wide)
                        .safeAreaInset(edge: .bottom, spacing: 0) {
                            if !wide { miniPlayer }
                        }
                } else {
                    categoryNavigation(category, returnToMore: returnToMore, hideTabBar: wide)
                }
            }
            .accessibilityIdentifier("category-\(category.rawValue)")
        } else {
            Color.clear
        }
    }

    private var usesPlayerSafeAreaFallback: Bool {
        !BluefinPlayerPlacement.usesNativeAccessory(at: textSize)
    }
    #endif

    private func categoryNavigation(_ category: BluefinCategory, returnToMore: Bool = false, hideTabBar: Bool = false) -> some View {
        BluefinNavigation {
            #if os(tvOS)
            categoryContent(category)
            #else
            categoryContent(category)
                .modifier(BluefinTabBarVisibility(hidden: hideTabBar))
                .toolbar {
                    #if os(iOS)
                    if returnToMore {
                        ToolbarItem(placement: .navigationBarLeading) {
                            Button { select(BluefinTabLayout.more) } label: {
                                Label("More", systemImage: "chevron.left")
                            }.accessibilityIdentifier("backToMore")
                        }
                    }
                    #endif
                    if category != .music {
                        ToolbarItemGroup(placement: .primaryAction) { utilityButtons }
                    }
                }
            #endif
        }
        .id(category == .home ? homeVisit.uuidString : category.title)
        .environment(\.bluefinCategoryIsActive, selectedTab == category.rawValue)
    }

    @ViewBuilder private func categoryContent(_ category: BluefinCategory) -> some View {
        if category == .home && store.shouldShowPublicHome {
            FreeMediaBrowseView(title: category.title, scope: .all)
        } else if category == .sports {
            SportsDashboard(sports: store.sports)
        } else if category == .liveTV {
            PublicLiveTVView { connectedCategoryContent(category) }
        } else if !store.canBrowseLibrary && category != .music {
            switch category {
            case .home: EmptyView()
            case .shows, .movies:
                FreeMediaBrowseView(title: category.title, scope: category.searchScope)
            case .sports, .liveTV: EmptyView()
            case .music: EmptyView()
            }
        } else {
            connectedCategoryContent(category)
        }
    }

    @ViewBuilder private func connectedCategoryContent(_ category: BluefinCategory) -> some View {
        switch category {
        case .home:
            #if os(tvOS)
            TVHomeView(shelfItem: $topShelfItem, sports: store.sports)
            #else
            HomeView(sports: store.sports)
            #endif
        case .sports:
            SportsDashboard(sports: store.sports)
        case .shows:
            #if os(tvOS)
            TVVideoLibrary(kind: .shows)
            #else
            VideoCategoryView(category: .shows)
            #endif
        case .movies:
            #if os(tvOS)
            TVVideoLibrary(kind: .movies)
            #else
            VideoCategoryView(category: .movies)
            #endif
        case .liveTV:
            #if os(tvOS)
            LiveGuideView()
            #else
            LiveTVView()
            #endif
        case .music:
            MusicHubView(openSearch: { openSearch(category: .music) }, openSettings: { utility = .account })
        }
    }

    @ViewBuilder private func utilityContent(_ destination: BluefinUtility) -> some View {
        switch destination {
        case .search:
            if store.canBrowseLibrary { SearchView(initialScope: searchScope) }
            else { PublicCatalogExploreView(title: "Search", initialScope: searchScope) }
        case .collections:
            if store.signedIn { LibrariesView() }
            else {
                LibraryConnectionPrompt(title: "Bring your library to Bluefin",
                    message: "Connect a library to browse your movies, shows, music and saved collections.")
            }
        case .addToLibrary: LibrarySourcePicker()
        case .rooms:
            if store.session != nil && !store.preview { NativeRoomBrowser() }
            else {
                LibraryConnectionPrompt(title: "Watch together",
                    message: "Connect a library to join a watch room with people who have access to the same media.")
            }
        case .account: SettingsView()
        case .connect: MeshConnectionsView()
        }
    }

    private var addToLibraryButton: some View {
        Button { utility = .addToLibrary } label: {
            Label("Add to Library", systemImage: "plus.circle")
        }
        .accessibilityIdentifier("addToLibrary")
    }

    private var utilityButtons: some View {
        Group {
            #if os(tvOS)
            if store.session == nil {
                Button("Connect") { utility = .connect }
                    .accessibilityIdentifier("connect")
            }
            Button { openSearch() } label: { Label("Search", systemImage: "magnifyingglass") }
                .accessibilityIdentifier("openSearch")
            Button { utility = .collections } label: { Label("Collections", systemImage: "square.stack") }
                .accessibilityIdentifier("openCollections")
            Button { utility = .rooms } label: { Label("Watch together", systemImage: "person.2") }
                .accessibilityIdentifier("openWatchRooms")
            Button { utility = .account } label: { Label("Account", systemImage: "person.crop.circle") }
                .accessibilityIdentifier("openAccount")
            #else
            Button { openSearch() } label: { Image(systemName: "magnifyingglass") }
                .accessibilityLabel("Search all media").accessibilityIdentifier("openSearch")
            if store.session == nil {
                Button("Connect") { utility = .connect }
                    .font(.body.weight(.semibold)).accessibilityIdentifier("connect")
            }
            Menu {
                Button { utility = .connect } label: {
                    Label("Bluefin Connect", systemImage: "qrcode")
                }
                .accessibilityIdentifier("moreBluefinConnect")
                addToLibraryButton
                Button { utility = .collections } label: { Label("Collections", systemImage: "square.stack") }
                    .accessibilityIdentifier("openCollections")
                Button { utility = .rooms } label: { Label("Watch together", systemImage: "person.2") }
                    .accessibilityIdentifier("openWatchRooms")
                Button { utility = .account } label: { Label("Settings", systemImage: "gearshape") }
                    .accessibilityIdentifier("openAccount")
            } label: { Image(systemName: "ellipsis.circle") }
                .accessibilityLabel("More").accessibilityIdentifier("openMore")
            #endif
        }
    }

    private var miniPlayer: some View { LibraryMiniPlayer() }

    #if !os(tvOS)
    private func sidebarUtility(_ title: String, symbol: String, identifier: String,
                                action: @escaping () -> Void) -> some View {
        Button(action: action) { BluefinSidebarRow(title: title, symbol: symbol) }
            .buttonStyle(.plain).accessibilityIdentifier(identifier)
    }

    private func navigationSidebar(width: CGFloat?, compact: Bool) -> some View {
        ScrollView {
        VStack(alignment: .leading, spacing: compact ? 4 : 8) {
            Button { utility = .connect } label: {
                HStack(spacing: 6) {
                    BluefinMark().frame(width: 40, height: 40)
                    Text("Bluefin").font(.system(.title3, design: .rounded).bold())
                }
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Bluefin Connect")
            .accessibilityIdentifier("sidebar-bluefin-connect")
            .padding(.bottom, compact ? 6 : 12)
            ForEach(BluefinCategory.allCases) { category in
                let selected = selectedTab == category.rawValue
                Button { select(category.rawValue) } label: {
                    BluefinSidebarRow(title: category.title, symbol: category.symbol, selected: selected)
                }
                .buttonStyle(.plain)
                .focused($focusedSidebarCategory, equals: category.rawValue)
                .accessibilityAddTraits(selected ? .isSelected : [])
                .accessibilityIdentifier("sidebar-category-\(category.rawValue)")
            }
            Divider().overlay(BluefinStyle.decorativeLine).padding(.vertical, compact ? 4 : 8)
            sidebarUtility("Sources", symbol: "line.3.horizontal.decrease", identifier: "addToLibrary") {
                utility = .addToLibrary
            }
            sidebarUtility("Watch together", symbol: "person.2", identifier: "openWatchRooms") {
                utility = .rooms
            }
            Spacer()
        }
        }
        .padding(.horizontal, compact ? 8 : 20).padding(.top, compact ? 10 : 38).frame(width: width)
        .frame(maxHeight: .infinity)
        .background(BluefinStyle.background)
        .overlay(alignment: .trailing) {
            Rectangle().fill(BluefinStyle.decorativeLine).frame(width: 1).allowsHitTesting(false)
        }
        .accessibilityIdentifier("navigationSidebar")
    }
    #endif


}

private struct BluefinSidebarRow: View {
    let title: String
    let symbol: String
    var selected = false
    @Environment(\.isFocused) private var focused

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: symbol).frame(width: 28)
            Text(title).lineLimit(1)
                #if os(tvOS)
                .fixedSize(horizontal: true, vertical: false)
                #endif
            Spacer(minLength: 0)
        }
        .font(.callout.weight(selected ? .semibold : .medium))
        .frame(minHeight: 48, alignment: .leading)
        #if !os(tvOS)
        .frame(maxWidth: .infinity, alignment: .leading)
        #endif
        .padding(.horizontal, 12)
        .foregroundStyle(selected || focused ? BluefinStyle.onPrimary : BluefinStyle.text)
        .background(selected || focused ? BluefinStyle.primaryFill : BluefinStyle.background, in: Capsule())
        .overlay {
            if focused { Capsule().strokeBorder(BluefinStyle.text, lineWidth: 2) }
        }
        .contentShape(Capsule())
    }
}


struct LibrarySourcePicker: View {
    @EnvironmentObject private var store: LibraryStore
    #if !os(tvOS)
    @State private var browsingFiles = false
    #endif

    var body: some View {
        Group {
            #if os(tvOS)
            List { sections }.bluefinScreenSurface()
            #else
            BluefinForm { sections }
            #endif
        }
        .navigationTitle("Libraries & sources")
        #if !os(tvOS)
        .sheet(isPresented: $browsingFiles) {
            DeviceMusicView(startImport: true).environmentObject(store)
        }
        #endif
    }

    @ViewBuilder private var sections: some View {
        Section("Devices & libraries") {
            NavigationLink(destination: MeshConnectionsView()) {
                Label("Bluefin Connect", systemImage: "qrcode")
            }
            .accessibilityIdentifier("libraryBluefinConnect")
        }
        #if !os(tvOS)
        Section {
            Button { browsingFiles = true } label: {
                Label("Import audio from Files", systemImage: "folder")
            }
            .accessibilityIdentifier("addLibraryAudioFiles")
            NavigationLink(destination: DeviceVideoLibraryView().bluefinBackNavigation()) {
                Label("Add movies, shows, or music videos", systemImage: "film")
            }
            .accessibilityIdentifier("addLibraryVideoFiles")
        } footer: {
            Text("Choose media from this device, cloud storage, or a network share connected in Files.")
        }
        #endif
        Section {
            NavigationLink(destination: MusicServicesView()) {
                Label("Music services and playlists", systemImage: "music.note.list")
            }
            .accessibilityIdentifier("addLibraryMusicServices")
            NavigationLink(destination: ConnectedAppsView().bluefinBackNavigation()) {
                Label("Streaming apps and purchases", systemImage: "play.rectangle.on.rectangle")
            }
        }
        FreeLibrarySettingsSections()
    }
}

private struct LibraryMiniPlayer: View {
    @EnvironmentObject private var store: LibraryStore
    var nativeAccessory = false

    var body: some View {
        VStack(spacing: 0) {
            AppleMusicAccessory(model: store.appleMusic, nativeAccessory: nativeAccessory)
            #if !os(tvOS)
            DeviceMusicAccessory(model: store.deviceMusic, nativeAccessory: nativeAccessory)
                .environmentObject(store)
            #endif
            if let playback = store.playback, playback.item.Type == "Audio" {
                #if os(iOS)
                if #available(iOS 26.0, *), nativeAccessory {
                    MusicNativeAccessory(playback: playback)
                } else {
                    MusicMiniPlayer(playback: playback)
                }
                #else
                MusicMiniPlayer(playback: playback)
                #endif
            }
        }
    }
}

#if os(iOS)
private struct NativeTabBarAccessory: ViewModifier {
    @EnvironmentObject private var store: LibraryStore
    @ObservedObject var appleMusic: AppleMusicConnection
    @ObservedObject var deviceMusic: DeviceMusicLibrary
    var hidden = false

    private var enabled: Bool {
        !hidden && (appleMusic.hasPlayback || (deviceMusic.player != nil && !store.deviceMusicVisible)
            || store.playback?.item.Type == "Audio")
    }

    func body(content: Content) -> some View {
        content.modifier(BluefinNativeBottomAccessory(enabled: enabled) {
            LibraryMiniPlayer(nativeAccessory: true)
        })
    }
}
#endif

private struct VideoCategoryView: View {
    @EnvironmentObject private var store: LibraryStore
    let category: BluefinCategory
    private var collectionType: String { category == .movies ? "movies" : "tvshows" }
    var body: some View {
        let collections = store.libraries.filter { $0.CollectionType == collectionType }
        ItemGrid(title: category.title, parent: nil, includeItemTypes: category.videoItemType)
            .safeAreaInset(edge: .top) {
                if collections.count > 1 {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 12) {
                            ForEach(collections) { collection in
                                MediaNavigationLink(destination: .collection(title: collection.title, parent: collection, types: category.videoItemType)) {
                                    Text(collection.title)
                                }.buttonStyle(.bordered)
                            }
                        }.padding(.horizontal, 24).padding(.vertical, 8)
                    }.background(BluefinStyle.background)
                }
            }
            .background(BluefinBackground())
    }
}

struct HomeView: View {
    @EnvironmentObject private var store: LibraryStore
    @ObservedObject var sports: SportsStore
    var body: some View {
        GeometryReader { viewport in
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 30) {
                if store.preview { Label("Preview library", systemImage: "sparkles").font(.caption.bold()).foregroundStyle(.secondary).padding(.horizontal, 24) }
                if let featured = store.home.featured { FeaturedItem(item: featured, viewport: viewport.size) }
                if !store.home.resume.isEmpty { MediaShelf(title: "Continue watching", items: store.home.resume, landscape: true) }
                if !store.home.nextUp.isEmpty { MediaShelf(title: "Up next", items: store.home.nextUp, landscape: true) }
                ForEach(store.home.recommendations) { shelf in
                    if !shelf.items.isEmpty { MediaShelf(title: shelf.title, items: shelf.items) }
                }
                if !store.home.latest.isEmpty { MediaShelf(title: store.homeFromCatalog ? "Browse your library" : "Recently added", items: store.home.latest) }
                if !store.preview {
                    HomePersonalSources()
                }
                if let issue = store.libraryProblem {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(issue).font(.callout).foregroundStyle(.secondary)
                        Button("Refresh library") { Task { await store.refresh() } }.disabled(store.loading)
                        if let session = store.session, MeshReconnectTarget(session: session) != nil {
                            NavigationLink(destination: MeshConnectionsView()) {
                                Text("Connect a library")
                            }.disabled(store.signingOut)
                        }
                    }.padding(.horizontal, 24)
                }
                if store.home.latest.isEmpty && store.home.resume.isEmpty && store.home.nextUp.isEmpty {
                    if store.loading || (!store.initialHomeLoaded && !store.preview) { ProgressView("Loading your library").frame(maxWidth: .infinity).padding(40) }
                    else if store.libraryProblem == nil {
                        EmptyLibrary(title: "Browse your library", message: "Open Collections to see your libraries.", symbol: "square.stack")
                    }
                }
                if !store.preview {
                    if sports.feed == nil {
                        NavigationLink(destination: SportsDashboard(sports: sports).bluefinBackNavigation()) {
                            Label("Sports", systemImage: "sportscourt")
                        }.padding(.horizontal, 24)
                    }
                    SportsHomeSection(sports: sports)
                }
                if !store.preview {
                    NavigationLink(destination: FreeLibraryDirectoryView()) {
                        Label("Free libraries", systemImage: "books.vertical")
                    }
                    .padding(.horizontal, 24)
                    .accessibilityIdentifier("homeFreeLibraries")
                    FreeLibraryShelves(scope: .all, viewport: viewport.size)
                }
                NavigationLink(destination: LibrarySourcePicker().bluefinBackNavigation()) {
                    Label("Add to Library", systemImage: "plus.circle")
                }
                .padding(.horizontal, 24)
                .accessibilityIdentifier("homeAddToLibrary")
            }.padding(.vertical, 16)
        }
        }
        .background(BluefinBackground())
        .navigationTitle("Home")
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .bluefinRefresh { await store.refresh(); await sports.connect(store.session) }
    }
}

struct HomePersonalSources: View {
    @EnvironmentObject private var store: LibraryStore

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if store.canBrowseLibrary, !store.libraries.isEmpty {
                NavigationLink(destination: LibrariesView().bluefinBackNavigation()) {
                    Label("Your libraries", systemImage: "square.stack")
                }
                .accessibilityIdentifier("homePersonalLibraries")
            }
            #if !os(tvOS)
            HomeDeviceMedia(model: store.deviceMusic)
            #endif
        }
        .font(.body.weight(.medium))
        .foregroundStyle(BluefinStyle.text)
        .buttonStyle(.plain)
        .padding(.horizontal, 24)
    }
}

#if !os(tvOS)
private struct HomeDeviceMedia: View {
    @EnvironmentObject private var store: LibraryStore
    @ObservedObject var model: DeviceMusicLibrary
    @AppStorage("bluefin.deviceVideos.v1") private var savedVideos = Data()

    private var recentTracks: [DeviceMusicTrack] {
        (model.catalog?.items ?? []).sorted { $0.importedAtUnixMs > $1.importedAtUnixMs }
            .prefix(3).map { $0 }
    }

    var body: some View {
        let videos = DeviceVideoLibraryView.recentTitles(savedVideos)
        Group {
            if !recentTracks.isEmpty || !videos.isEmpty {
                VStack(alignment: .leading, spacing: 10) {
                    Text("On this device").font(.title2.bold()).accessibilityAddTraits(.isHeader)
                    ForEach(recentTracks) { track in
                        Button { model.play(track.id, store: store) } label: {
                            Label(track.title, systemImage: "play.circle")
                                .frame(minHeight: 44, alignment: .leading)
                        }
                        .accessibilityHint("Play from your imported music")
                        .disabled(model.busy || store.startingPlayback)
                    }
                    if !recentTracks.isEmpty {
                        Button { store.deviceMusicVisible = true } label: {
                            Label("Music on this device", systemImage: "music.note")
                        }
                        .accessibilityIdentifier("homeDeviceMusic")
                    }
                    if !videos.isEmpty {
                        NavigationLink(destination: DeviceVideoLibraryView().bluefinBackNavigation()) {
                            VStack(alignment: .leading, spacing: 4) {
                                Label("Videos in Files", systemImage: "film")
                                Text(videos.joined(separator: " · "))
                                    .font(.subheadline).foregroundStyle(BluefinStyle.secondaryText).lineLimit(2)
                            }
                        }
                        .accessibilityIdentifier("homeDeviceVideos")
                    }
                }
            }
        }
        .task {
            if model.catalog == nil, !model.busy { model.refresh() }
        }
    }
}
#endif

struct FeaturedItem: View {
    let item: MediaItem
    var viewport = CGSize(width: 390, height: 750)
    @EnvironmentObject private var store: LibraryStore

    var body: some View {
        HomeFeatureCard(title: item.displayTitle, subtitle: item.displaySubtitle, viewport: viewport) {
            Artwork(item: item, backdrop: true, thumbnailWidth: 1200)
        } actions: {
            if !item.isContainer {
                Button { Task { await store.play(item) } } label: {
                    Label(item.resumeTicks > 0 ? "Resume" : "Play", systemImage: "play.fill")
                }
                .buttonStyle(.borderedProminent)
                .tint(BluefinStyle.primaryFill).foregroundStyle(BluefinStyle.onPrimary)
                .disabled(store.startingPlayback)
                .accessibilityIdentifier("featuredPlay")
            }
            MediaNavigationLink(destination: .detail(item)) {
                Label("Details", systemImage: "info.circle")
            }
            .buttonStyle(.bordered).tint(BluefinStyle.accent).foregroundStyle(BluefinStyle.text)
            .accessibilityIdentifier("featuredDetails")
        }
    }
}

struct HomeFeatureLayout {
    let viewport: CGSize
    let largeText: Bool
    var wide: Bool { viewport.width >= 460 && viewport.width > viewport.height && !largeText }
    var artworkHeight: CGFloat {
        if wide { return min(420, max(185, viewport.height * 0.69)) }
        if largeText { return min(280, max(155, viewport.height * 0.32)) }
        return min(470, max(250, viewport.height * 0.59))
    }
}

struct HomeFeatureCard<Art: View, Actions: View>: View {
    let title: String
    let subtitle: String
    let viewport: CGSize
    @ViewBuilder let art: () -> Art
    @ViewBuilder let actions: () -> Actions
    @Environment(\.dynamicTypeSize) private var textSize

    var body: some View {
        let layout = HomeFeatureLayout(viewport: viewport, largeText: textSize.isAccessibilitySize)
        let artHeight = min(layout.artworkHeight, max(160, viewport.width * 0.76))
        Group {
            if layout.wide {
                HStack(spacing: 0) {
                    information.frame(maxWidth: viewport.width * 0.45, alignment: .leading)
                    boundedArt(height: artHeight)
                        .mask(LinearGradient(colors: [.clear, BluefinStyle.deepNavy, BluefinStyle.deepNavy], startPoint: .leading, endPoint: .trailing))
                }
            } else if textSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 0) {
                    boundedArt(height: artHeight)
                    information
                }
            } else {
                VStack(alignment: .leading, spacing: 0) {
                    boundedArt(height: artHeight)
                        .mask(LinearGradient(stops: [
                            .init(color: BluefinStyle.deepNavy, location: 0.0),
                            .init(color: BluefinStyle.deepNavy, location: 0.61),
                            .init(color: .clear, location: 1.0)
                        ], startPoint: .top, endPoint: .bottom))
                    information.padding(.top, -min(artHeight * 0.10, 30))
                }
            }
        }
        .background(BluefinStyle.background)
        .accessibilityIdentifier("homeFeaturedTitle")
    }

    private func boundedArt(height: CGFloat) -> some View {
        Color.clear
            .frame(maxWidth: .infinity)
            .frame(height: height)
            .overlay { art() }
            .clipped()
            .accessibilityHidden(true)
    }

    private var information: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title).font(.largeTitle.bold())
                .lineLimit(textSize.isAccessibilitySize ? nil : 2)
                .accessibilityAddTraits(.isHeader)
            if !subtitle.isEmpty {
                Text(subtitle).font(.subheadline)
                    .lineLimit(textSize.isAccessibilitySize ? nil : 2)
            }
            actionsBody
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .foregroundStyle(BluefinStyle.text)
        .padding(20)
    }

    @ViewBuilder private var actionsBody: some View {
        if textSize.isAccessibilitySize {
            VStack(alignment: .leading, spacing: 8, content: actions)
        } else if #available(iOS 16, tvOS 16, macCatalyst 16, *) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10, content: actions)
                    .fixedSize(horizontal: true, vertical: false)
                VStack(alignment: .leading, spacing: 8, content: actions)
            }
        } else {
            HStack(spacing: 10, content: actions)
        }
    }
}

enum MediaShelfLayout {
    static func usesLandscape(type: String?, wide: Bool) -> Bool {
        wide && ["Movie", "Series", "Season", "Episode", "Video", "MusicVideo", "Trailer"].contains(type ?? "")
    }
}

struct MediaShelf: View {
    let title: String
    let items: [MediaItem]
    var landscape = false
    @Environment(\.bluefinLandscapeShelves) private var wide
    private var usesLandscape: Bool {
        #if os(tvOS)
        true
        #else
        landscape || wide
        #endif
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(title).font(.title2.weight(.semibold)).padding(.horizontal, shelfInset).accessibilityAddTraits(.isHeader)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: shelfSpacing) {
                    ForEach(items) { item in
                        MediaNavigationLink(destination: .detail(item)) {
                            if MediaShelfLayout.usesLandscape(type: item.Type, wide: usesLandscape) {
                                LandscapeMediaTile(item: item).frame(width: landscapeWidth)
                            }
                            else { Poster(item: item).frame(width: posterWidth) }
                        }
                            .bluefinMediaCardStyle()
                    }
                }.padding(.horizontal, shelfInset).padding(.vertical, shelfVerticalInset)
                #if os(tvOS)
                .focusSection()
                #endif
            }
        }
    }
    private var shelfInset: CGFloat {
        #if os(tvOS)
        BluefinTVLayout.contentInset
        #else
        24
        #endif
    }
    private var shelfVerticalInset: CGFloat {
        #if os(tvOS)
        20
        #else
        8
        #endif
    }
    private var shelfSpacing: CGFloat {
        #if os(tvOS)
        32
        #else
        16
        #endif
    }
    private var landscapeWidth: CGFloat {
        #if os(tvOS)
        360
        #else
        280
        #endif
    }
    private var posterWidth: CGFloat {
        #if os(tvOS)
        224
        #else
        152
        #endif
    }
}

struct Poster: View {
    let item: MediaItem
    @Environment(\.dynamicTypeSize) private var dynamicType
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Artwork(item: item)
                .aspectRatio(["Audio", "MusicAlbum", "MusicArtist", "Playlist"].contains(item.Type ?? "") ? 1 : 2 / 3, contentMode: .fit)
                .overlay(alignment: .bottom) {
                    if item.progress > 0 {
                        ProgressView(value: item.progress).tint(BluefinStyle.accent).padding(10).accessibilityHidden(true)
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
            Text(item.displayTitle).font(.subheadline.weight(.semibold))
                .lineLimit(dynamicType.isAccessibilitySize ? 3 : 2)
            if !item.displaySubtitle.isEmpty {
                Text(item.displaySubtitle).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(item.displayTitle + (item.displaySubtitle.isEmpty ? "" : ", " + item.displaySubtitle))
        .accessibilityValue(item.progress > 0 ? "\(Int(item.progress * 100)) percent watched" : "")
    }
}

struct LandscapeMediaTile: View {
    let item: MediaItem
    private var hasLandscapeArt: Bool {
        item.ImageTags?["Thumb"] != nil || item.BackdropImageTags?.isEmpty == false ||
        item.ParentThumbImageTag != nil || item.ParentBackdropImageTags?.isEmpty == false
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Artwork(item: item, backdrop: hasLandscapeArt, thumbnailWidth: 640)
                .aspectRatio(16 / 9, contentMode: .fit)
                .overlay(alignment: .bottom) {
                    if item.progress > 0 {
                        ProgressView(value: item.progress).tint(BluefinStyle.accent).padding(12).accessibilityHidden(true)
                            .background(LinearGradient(colors: [.clear, BluefinStyle.deepNavy.opacity(0.65)], startPoint: .top, endPoint: .bottom))
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
            Text(item.displayTitle).font(.headline).lineLimit(1)
            if !item.displaySubtitle.isEmpty { Text(item.displaySubtitle).font(.subheadline).foregroundStyle(.secondary).lineLimit(1) }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(item.displayTitle + (item.displaySubtitle.isEmpty ? "" : ", " + item.displaySubtitle))
        .accessibilityValue(item.progress > 0 ? "\(Int(item.progress * 100)) percent watched" : "")
    }
}

struct LibrariesView: View {
    @EnvironmentObject private var store: LibraryStore
    var body: some View {
        List {
            Section("Collections") {
                if store.preview {
                    MediaNavigationLink(destination: .collection(title: "Sample movies", parent: nil, types: "Movie")) {
                        Label("Sample movies", systemImage: "film")
                    }
                }
                ForEach(store.libraries) { library in
                    MediaNavigationLink(destination: .collection(title: library.title, parent: library, types: nil)) {
                        Label(library.title, systemImage: symbol(library.CollectionType)).padding(.vertical, 12)
                    }
                }
                if !store.preview && store.libraries.isEmpty {
                    if store.loading { ProgressView("Loading collections") }
                    else if let problem = store.libraryProblem {
                        Text(problem).foregroundStyle(.secondary)
                        Button("Refresh library") { Task { await store.refresh() } }
                    } else { Text("No libraries are available to this account.").foregroundStyle(.secondary) }
                }
            }
            Section("More") {
                NavigationLink(destination: DownloadsView(offline: store.offline).bluefinBackNavigation()) { Label("Downloads", systemImage: "arrow.down.circle") }
                NavigationLink(destination: ConnectedAppsView().bluefinBackNavigation()) { Label("Streaming apps", systemImage: "arrow.up.forward.app") }
                if !store.preview {
                    MediaNavigationLink(destination: .trailerCatalog) { Label("Trailers", systemImage: "film.stack") }
                    MediaNavigationLink(destination: .channels) { Label("Live TV", systemImage: "dot.radiowaves.left.and.right") }
                }
            }
        }.navigationTitle("Library")
    }
    private func symbol(_ collection: String?) -> String {
        switch collection { case "movies": return "film"; case "tvshows": return "tv"; case "music": return "music.note"; case "livetv": return "dot.radiowaves.left.and.right"; case "books": return "book"; default: return "square.stack" }
    }
}

struct ItemGrid: View {
    let title: String
    let parent: MediaItem?
    var query: String = ""
    var includeItemTypes: String? = nil
    var showsHeading = true
    @EnvironmentObject private var store: LibraryStore
    @StateObject private var model = PagedMediaModel()
    @State private var sort = LibrarySearchSort.titleAscending
    @ScaledMetric(relativeTo: .subheadline) private var textHeight: CGFloat = 76
    private var identity: String {
        "\(parent?.Id ?? "")|\(query)|\(includeItemTypes ?? "")|\(sort.rawValue)|\(store.accountContext)"
    }
    private var minimumWidth: CGFloat {
        #if os(tvOS)
        260
        #else
        140
        #endif
    }
    private var spacing: CGFloat {
        #if os(tvOS)
        30
        #else
        18
        #endif
    }
    private var contentInset: CGFloat {
        #if os(tvOS)
        BluefinTVLayout.contentInset
        #else
        24
        #endif
    }
    var body: some View {
        GeometryReader { geometry in
            let width = max(1, geometry.size.width - contentInset * 2)
            let count = max(1, Int((width + spacing) / (minimumWidth + spacing)))
            let cardWidth = max(1, (width - CGFloat(count - 1) * spacing) / CGFloat(count))
            let height = cardWidth * 1.5 + textHeight
            ScrollView {
                HStack {
                    #if os(tvOS)
                    if showsHeading {
                        Text(title).font(.largeTitle.weight(.semibold)).accessibilityAddTraits(.isHeader)
                    }
                    Spacer(minLength: 24)
                    #endif
                    Picker("Sort", selection: $sort) {
                        ForEach(LibrarySearchSort.allCases.filter { (query.isEmpty && $0 != .relevance) || (!query.isEmpty && (store.supportsExplicitSearchSort || $0 == .relevance)) }) {
                            Text($0.title).tag($0)
                        }
                    }.accessibilityIdentifier("librarySort")
                }.padding(.horizontal, contentInset)
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: spacing, alignment: .top), count: count), alignment: .leading, spacing: 26) {
                    ForEach(model.window.pages) { page in
                        ForEach(page.range, id: \.self) { index in
                            Group {
                                if model.window.isDuplicate(at: index) {
                                    Color.clear.accessibilityHidden(true)
                                } else if let item = model.window.item(at: index) {
                                    MediaNavigationLink(destination: .detail(item)) { Poster(item: item) }.bluefinMediaCardStyle()
                                } else {
                                    VStack(alignment: .leading, spacing: 12) {
                                        RoundedRectangle(cornerRadius: 14).fill(.quaternary).aspectRatio(2 / 3, contentMode: .fit)
                                        if let problem = model.failures[page.start] {
                                            MediaLoadingRow(message: problem, retry: { model.retry(page.start) })
                                        } else if page.items != nil {
                                            Text("No longer available").font(.caption).foregroundStyle(.secondary)
                                        } else { MediaLoadingRow() }
                                    }
                                }
                            }
                            .frame(height: height, alignment: .top)
                            .onAppear { model.appear(index) }
                            .onDisappear { model.disappear(index) }
                        }
                    }
                }.padding(contentInset)
                if model.loading { ProgressView("Loading titles").padding(24) }
                if let problem = model.failures[model.window.nextIndex] {
                    MediaLoadingRow(message: problem, retry: { model.retry(model.window.nextIndex) }).padding(24)
                } else if !model.loading && model.window.nextIndex == 0 {
                    EmptyLibrary(title: "Nothing here yet", message: query.isEmpty ? "This collection has no items available to your account." : "Try another title, artist, or show.", symbol: "magnifyingglass")
                } else if !model.window.hasMore {
                    Text("All titles loaded").font(.caption).foregroundStyle(.secondary).padding(24)
                }
            }.id(identity)
        }
        #if !os(tvOS)
        .navigationTitle(title)
        #endif
        .task(id: identity) {
            await store.loadSearchCapabilities()
            guard !Task.isCancelled else { return }
            if !query.isEmpty && !store.supportsExplicitSearchSort && sort != .relevance {
                sort = .relevance
                return
            }
            let filters = UnifiedSearchFilters(sort: sort)
            let context = store.accountContext
            await model.start(identity: identity) { start, limit in
                guard store.accountContext == context else { throw CancellationError() }
                return try await store.items(parent: parent, query: query, start: start,
                    includeItemTypes: includeItemTypes, limit: limit, filters: filters)
            }
        }
        .onDisappear { model.cancel() }
    }
}

struct SearchView: View {
    var initialScope = UnifiedSearchScope.all
    var showsNavigationTitle = true
    @EnvironmentObject private var store: LibraryStore
    @State private var query = ""
    @State private var committed = ""
    var body: some View {
        UnifiedSearchResults(query: committed, initialScope: initialScope)
        .bluefinNavigationTitle("Search", visible: showsNavigationTitle)
        .searchable(text: $query, prompt: Text("Movies, shows, music and live TV"))
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                LocalAssistanceSpeechInput(text: $query, context: store.accountContext)
            }
        }
        .onSubmit(of: .search) { Task { await store.recordHomeSearch(query: query) } }
        .task(id: query) {
            do { try await Task.sleep(nanoseconds: 350_000_000); try Task.checkCancellation(); committed = query.trimmingCharacters(in: .whitespacesAndNewlines) } catch {}
        }
    }
}

struct DetailView: View {
    let item: MediaItem
    var onBack: (() -> Void)? = nil
    @EnvironmentObject private var store: LibraryStore
    #if os(iOS) || os(visionOS)
    @State private var videoOptionsVisible = false
    @State private var videoSelection = VideoOptionSelection()
    @State private var startAtTicks: Int64?
    #endif
    #if os(tvOS)
    @Namespace private var detailFocus
    #endif
    @State private var detail: MediaItem?
    @State private var problem: String?
    @State private var favorite = false
    @State private var favoriteBusy = false
    private var current: MediaItem { detail ?? item }
    private var resumeTicks: Int64 { current.resumeTicks > 0 ? current.resumeTicks : item.resumeTicks }
    private var overview: String? {
        [current.Overview, item.Overview].compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
            .first { !$0.isEmpty }
    }
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                #if os(tvOS)
                tvTitleCard
                if current.Type == "Series" || current.Type == "Season" {
                    TVEpisodeShelf(parent: current)
                }
                #else
                Artwork(item: current, backdrop: true).aspectRatio(16 / 9, contentMode: .fit).clipShape(RoundedRectangle(cornerRadius: 20))
                Text(current.title).font(.largeTitle.bold()).accessibilityAddTraits(.isHeader)
                if !current.subtitle.isEmpty { Text(current.subtitle).foregroundStyle(.secondary) }
                if current.isContainer {
                    MediaNavigationLink(destination: .collection(title: current.title, parent: current, types: nil)) { Label("Browse \(current.Type == "Series" ? "episodes" : "collection")", systemImage: "square.grid.2x2") }.buttonStyle(.borderedProminent).tint(BluefinStyle.primaryFill).foregroundStyle(BluefinStyle.onPrimary)
                } else { playActions }
                if let overview {
                    Text(overview).font(.body).lineSpacing(5).fixedSize(horizontal: false, vertical: true)
                    LocalAssistanceSummary(item: current, description: overview, context: store.accountContext)
                }
                #endif
                NativeIntegrationActions(item: current)
                if let offer = CatalogOfferReference(item: current) {
                    VStack(alignment: .leading, spacing: 12) {
                        Text("Availability").font(.headline)
                        CatalogOfferPanel(reference: offer)
                    }
                }
                if !store.preview && ["Movie", "Series"].contains(current.Type ?? "") {
                    #if os(tvOS)
                    MediaNavigationLink(destination: .trailers(current.Id)) {
                        Label("Trailers", systemImage: "play.rectangle")
                    }.bluefinActionStyle()
                    #else
                    MediaNavigationLink(destination: .trailers(current.Id)) { Label("Trailers", systemImage: "play.rectangle") }.buttonStyle(.bordered)
                    #endif
                }
                if let problem { Label(problem, systemImage: "exclamationmark.circle").font(.callout).foregroundStyle(.secondary) }
            }.padding(detailInset).frame(maxWidth: detailWidth).frame(maxWidth: .infinity)
        }
        .task {
            favorite = item.UserData?.IsFavorite == true
            do { detail = try await store.detail(item); favorite = current.UserData?.IsFavorite == true }
            catch { problem = error.localizedDescription }
        }
        #if !os(tvOS)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button(action: toggleFavorite) { Image(systemName: favorite ? "star.fill" : "star") }
                .accessibilityLabel(favorite ? "Remove favorite" : "Add favorite").disabled(favoriteBusy)
            }
        }
        #endif
        .navigationTitle("")
        #if os(tvOS)
        .focusScope(detailFocus)
        #endif
        .bluefinBackNavigation(onBack)
    }

    #if os(tvOS)
    private var tvTitleCard: some View {
        VStack(alignment: .leading, spacing: 20) {
            Text(current.title)
                .font(.largeTitle.weight(.bold))
                .lineLimit(2)
                .accessibilityAddTraits(.isHeader)
            if !current.subtitle.isEmpty {
                Text(current.subtitle).font(.headline).foregroundStyle(BluefinStyle.moonSilver.opacity(0.8))
            }
            if let overview {
                Text(overview).font(.body).lineLimit(3)
                    .foregroundStyle(BluefinStyle.moonSilver.opacity(0.85))
                    .frame(maxWidth: 760, alignment: .leading)
            }
            HStack(spacing: BluefinTVLayout.controlSpacing) {
                if !current.isContainer { playActions }
                else if current.Type != "Series" && current.Type != "Season" {
                    MediaNavigationLink(destination: .collection(title: current.title, parent: current, types: nil)) {
                        Label("Browse collection", systemImage: "rectangle.stack")
                    }.bluefinActionStyle(primary: true).prefersDefaultFocus(in: detailFocus)
                }
                if let overview {
                    MediaNavigationLink(destination: .description(title: current.title, text: overview)) {
                        Label("Description", systemImage: "text.alignleft")
                    }.bluefinActionStyle()
                }
                Button(action: toggleFavorite) {
                    Image(systemName: favorite ? "star.fill" : "star")
                }
                .bluefinActionStyle()
                .accessibilityLabel(favorite ? "Remove favorite" : "Add favorite")
                .disabled(favoriteBusy)
            }
            .focusSection()
        }
        .frame(maxWidth: .infinity, alignment: .bottomLeading)
        .padding(46)
        .frame(minHeight: 420, alignment: .bottomLeading)
        .foregroundStyle(BluefinStyle.moonSilver)
        .environment(\.colorScheme, .dark)
        .background {
            GeometryReader { bounds in
                Artwork(item: current, backdrop: true, thumbnailWidth: 1440)
                    .frame(width: bounds.size.width, height: bounds.size.height).clipped()
                    .overlay {
                        LinearGradient(colors: [BluefinStyle.deepNavy.opacity(0.97),
                                                BluefinStyle.deepNavy.opacity(0.72),
                                                BluefinStyle.deepNavy.opacity(0.10)],
                                       startPoint: .bottomLeading, endPoint: .topTrailing)
                    }
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 28))
    }
    #endif

    private func toggleFavorite() {
        Task {
            favoriteBusy = true
            defer { favoriteBusy = false }
            do { try await store.setFavorite(current, value: !favorite); favorite.toggle() }
            catch { problem = error.localizedDescription }
        }
    }

    private var detailInset: CGFloat {
        #if os(tvOS)
        BluefinTVLayout.contentInset
        #else
        24
        #endif
    }
    private var detailWidth: CGFloat {
        #if os(tvOS)
        .infinity
        #else
        1100
        #endif
    }

    @ViewBuilder private var playActions: some View {
        HStack(spacing: 20) {
            #if os(tvOS)
            Button { playDetail() } label: {
                Label(resumeTicks > 0 ? "Resume" : "Play", systemImage: "play.fill")
            }.bluefinActionStyle(primary: true).disabled(store.startingPlayback).prefersDefaultFocus(in: detailFocus)
            if resumeTicks > 0 {
                Button { playDetail(fromBeginning: true) } label: {
                    Label("Start over", systemImage: "arrow.counterclockwise")
                }.bluefinActionStyle().disabled(store.startingPlayback)
            }
            #else
            Button { playDetail() } label: {
                Label(resumeTicks > 0 ? "Resume" : "Play", systemImage: "play.fill")
            }.buttonStyle(.borderedProminent).tint(BluefinStyle.primaryFill).foregroundStyle(BluefinStyle.onPrimary).disabled(store.startingPlayback)
            if resumeTicks > 0 {
                Button("Start over") { playDetail(fromBeginning: true) }.disabled(store.startingPlayback)
            }
            #endif
            if store.startingPlayback { ProgressView() }
        }
        #if os(iOS) || os(visionOS)
        if current.Type != "Audio" && !store.preview {
            Button("Video options") { videoOptionsVisible = true }.buttonStyle(.bordered)
                .sheet(isPresented: $videoOptionsVisible) {
                    BluefinNavigation {
                        VideoOptionsView(chapters: current.Chapters ?? [], source: current.MediaSources?.first,
                            selection: videoSelection, isRenegotiating: false, supportedRates: [], presentationRate: 1,
                            nextEpisodeTitle: nil, onSeek: { seconds in
                                startAtTicks = Int64(exactly: (seconds * 10_000_000).rounded())
                                videoOptionsVisible = false
                            }, onRenegotiate: { videoSelection = $0 }, onPresentationRate: { _ in }, onNextEpisode: {},
                            assistanceItem: current, assistanceContext: store.accountContext)
                            .toolbar { ToolbarItem(placement: .primaryAction) { Button("Done") { videoOptionsVisible = false } } }
                    }
                }
        }
        #endif
    }

    private func playDetail(fromBeginning: Bool = false) {
        Task {
            #if os(iOS) || os(visionOS)
            let ticks = fromBeginning ? 0 : startAtTicks ?? resumeTicks
            startAtTicks = nil
            await store.play(current, fromBeginning: fromBeginning, startAtTicks: ticks, videoOptions: videoSelection)
            #else
            await store.play(current, fromBeginning: fromBeginning, startAtTicks: fromBeginning ? 0 : resumeTicks)
            #endif
        }
    }
}

struct SettingsView: View {
    @Environment(\.bluefinConnect) private var connect
    @AppStorage("bluefin.appearance") private var appearance = 0
    #if os(tvOS)
    @AppStorage(TopShelfSnapshot.preference) private var showTopShelf = true
    #endif
    @EnvironmentObject private var store: LibraryStore
    var body: some View {
        BluefinForm {
            Section("Your library") {
                NavigationLink(destination: LibrarySourcePicker().bluefinBackNavigation()) {
                    Label("Libraries & sources", systemImage: "rectangle.stack.badge.plus")
                }.accessibilityIdentifier("settingsLibrariesAndSources")
                NavigationLink(destination: MeshConnectionsView()) {
                    Label("Bluefin Connect", systemImage: "qrcode")
                }
                if let session = store.session {
                    LabeledContentCompat("Account", value: session.username)
                    Text(session.server).font(.footnote).foregroundStyle(.secondary)
                } else {
                    Text(store.preview ? "Sample library" : "No library connected").foregroundStyle(.secondary)
                    if let connect { Button("Connect", action: connect) }
                }
                if store.signedIn {
                    Button(store.preview ? "Leave preview" : "Sign out") { Task { Artwork.clearCache(); await store.signOut() } }
                }
            }
            if store.session != nil && !store.preview { HomeHistorySettings() }
            Section("Appearance") {
                Picker("Appearance", selection: $appearance) {
                    Text("System").tag(0)
                    Text("Light").tag(1)
                    Text("Dark").tag(2)
                }
                .tint(BluefinStyle.text)
            }
            #if !os(tvOS)
            Section("On this device") {
                Button { store.deviceMusicVisible = true } label: { Label("Music on this device", systemImage: "music.note.house") }
            }
            #endif
            if !store.preview {
                Section("Music services") {
                    NavigationLink(destination: MusicServicesView()) { Label("Accounts and playlist transfers", systemImage: "music.note.list") }
                }
            }
            Section("Playback") {
                NavigationLink(destination: AudioSettingsView(preferences: store.audio)) { Label("Audio and equalizer", systemImage: "slider.horizontal.3") }
                if store.session != nil && !store.preview { NavigationLink(destination: IrohSettingsView()) { Label("Direct Iroh transport", systemImage: "network") } }
            }
            Section("Home integrations") {
                #if os(tvOS)
                if TopShelfSnapshot.directory != nil {
                    Toggle("Show recently added titles on the Apple TV Home Screen", isOn: $showTopShelf)
                }
                #endif
                if store.sports.available { NavigationLink(destination: SportsSettingsView(sports: store.sports)) { Label("Sports preferences", systemImage: "sportscourt") } }
                NavigationLink(destination: HomeAssistantView()) { Label("Home Assistant", systemImage: "house") }
                if store.session != nil && !store.preview { NavigationLink(destination: MusicAssistantView()) { Label("Music Assistant", systemImage: "music.note.list") } }
            }
            if LocalAssistanceAvailability.isAvailable {
                Section("Help") {
                    NavigationLink(destination: LocalGroundedHelpView(context: store.accountContext)) {
                        Label("Help on this device", systemImage: "questionmark.circle")
                    }
                }
            }
            Section("Bluefin") {
                NavigationLink(destination: AuthorizedUseView()) { Label("Libraries and rights", systemImage: "checkmark.shield") }
                LabeledContentCompat("Version", value: "0.1.0 · Development")
                Text("Development build. No analytics or advertising. Bluefin is an independent client for Bluefin, Ferrofin and Jellyfin servers.").font(.footnote).foregroundStyle(.secondary)
                NavigationLink("Software licenses", destination: SoftwareLicensesView())
                Link("Project source", destination: URL(string: "https://github.com/glopyglerky/bluefin")!)
            }
        }.navigationTitle("Settings")
    }
}

/// Account-required destinations stay visible and explain their next useful action.
struct LibraryConnectionPrompt: View {
    let title: String
    let message: String
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.bluefinConnect) private var connect
    var body: some View {
        List {
            Section {
                Image(systemName: "square.stack.3d.up").font(.largeTitle)
                    .foregroundStyle(BluefinStyle.accent).accessibilityHidden(true)
                Text(title).font(.title2.bold()).accessibilityAddTraits(.isHeader)
                Text(message).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                if let connect {
                    Button("Connect", action: connect)
                        .buttonStyle(.borderedProminent).tint(BluefinStyle.primaryFill)
                        .foregroundStyle(BluefinStyle.onPrimary)
                        .accessibilityIdentifier("connectLibrary")
                }
            }
            Section("Keep exploring") {
                NavigationLink(destination: PublicCatalogExploreView(title: "Search")) {
                    Label("Search movies, shows and music", systemImage: "magnifyingglass")
                }
                NavigationLink(destination: MusicServicesView()) {
                    Label("Music services", systemImage: "music.note.list")
                }
                #if !os(tvOS)
                Button { store.deviceMusicVisible = true } label: {
                    Label("Music on this device", systemImage: "music.note.house")
                }
                #endif
            }
        }
        .navigationTitle(title)
        .background(BluefinBackground())
    }
}

struct LabeledContentCompat: View {
    let title: String
    let value: String
    init(_ title: String, value: String) { self.title = title; self.value = value }
    var body: some View { HStack { Text(title); Spacer(); Text(value).foregroundStyle(.secondary) } }
}

struct EmptyLibrary: View {
    let title: String
    let message: String
    let symbol: String
    var body: some View {
        VStack(spacing: 16) {
            Image(systemName: symbol).font(.system(size: 44, weight: .light)).foregroundStyle(.secondary).accessibilityHidden(true)
            Text(title).font(.title2.bold())
            Text(message).foregroundStyle(.secondary).multilineTextAlignment(.center).frame(maxWidth: 420)
        }.padding(40).frame(maxWidth: .infinity, minHeight: 320)
    }
}

extension View {
    @ViewBuilder func bluefinTextFields() -> some View {
        #if os(iOS)
        self.textFieldStyle(.roundedBorder)
        #else
        self
        #endif
    }
    @ViewBuilder func bluefinAddressInput() -> some View {
        #if os(iOS)
        self.textInputAutocapitalization(.never).disableAutocorrection(true).keyboardType(.URL)
        #else
        self
        #endif
    }
    @ViewBuilder func bluefinRefresh(_ action: @escaping () async -> Void) -> some View {
        #if os(iOS)
        self.refreshable { await action() }
        #else
        self
        #endif
    }
}
