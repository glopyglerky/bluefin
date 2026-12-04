import AVKit
import Combine
import MediaPlayer
import SwiftUI

@MainActor final class PlaybackController: ObservableObject, Identifiable, NativeRoomPlayer {
    let id = UUID()
    @Published private(set) var item: MediaItem
    let player: AVPlayer
    @Published var failure: String?
    @Published var reportingFailure: String?
    @Published var positionSeconds: Double = 0
    @Published private(set) var watchedPlayback = LocalWatchedPlayback()
    /// Lyrics sample the media clock, including a server seek-window offset.
    /// Sampling never advances a separate timer through pause or buffering.
    var lyricPositionSeconds: Double {
        let seconds = player.currentItem == nil ? positionSeconds : player.currentTime().seconds + Double(timelineOffsetTicks) / 10_000_000
        return seconds.isFinite ? max(0, seconds) : positionSeconds
    }
    @Published var isPlaying = false
    @Published var isBuffering = false
    @Published private(set) var roomControlID: UUID?
    private var roomCommand: ((NativeRoomControl) -> Void)?
    private var roomSeeking = false
    private var roomInterrupted = false
    private var roomEnded = false
    var roomItemID: UUID? { NativeRoomID.parse(item.Id) }
    var roomObservation: NativeRoomObservation {
        let native = player.currentItem
        return NativeRoomObservation(positionTicks: UInt64(max(0, ticks)),
            ready: !stopped && initialSeekDone && !roomSeeking && !roomInterrupted && !isBuffering &&
                native?.status == .readyToPlay && (native?.isPlaybackLikelyToKeepUp == true || native?.isPlaybackBufferFull == true),
            playing: player.rate > 0, stopped: stopped, failure: failure, ended: roomEnded)
    }
    func claimRoom(_ token: UUID, command: @escaping (NativeRoomControl) -> Void) throws {
        guard !stopped, NativeRoomID.playable(item), karaoke == nil,
              nextPrepared == nil, preparationTail == nil,
              roomControlID == nil || roomControlID == token else {
            throw BluefinError.message("This player cannot join the watch room.")
        }
        videoAutoplayPending = false
        roomControlID = token; roomCommand = command
        presentationRate = 1; player.pause()
        if item.Type == "Audio" { player.actionAtItemEnd = .pause }
        #if !os(visionOS)
        player.allowsExternalPlayback = false
        #endif
    }
    func releaseRoom(_ token: UUID) {
        guard roomControlID == token else { return }
        player.pause(); player.cancelPendingPrerolls()
        roomCommand = nil; roomControlID = nil
    }
    func stopRoomPlayer() { stop() }
    func applyRoom(_ target: NativeRoomTarget, token: UUID) async throws {
        guard roomControlID == token, !stopped else { throw CancellationError() }
        guard let native = player.currentItem, native === currentNativeItem,
              native.status == .readyToPlay, player.status == .readyToPlay,
              initialSeekDone, !roomInterrupted else { player.pause(); return }
        guard target.positionTicks <= UInt64(Int64.max), target.positionTicks >= UInt64(max(0, timelineOffsetTicks)) else {
            throw BluefinError.message("The room position is outside this playable stream.")
        }
        if target.paused || target.seek { player.pause() }
        if target.seek {
            watchedPlayback.reset()
            roomSeeking = true
            defer { roomSeeking = false }
            let position = CMTime(value: Int64(target.positionTicks) - timelineOffsetTicks, timescale: 10_000_000)
            let finished = await player.seek(to: position, toleranceBefore: .zero, toleranceAfter: .zero)
            guard roomControlID == token, !stopped, player.currentItem === native else { throw CancellationError() }
            guard finished else { throw BluefinError.message("The player could not synchronize with the room.") }
            positionSeconds = lyricPositionSeconds
        }
        guard roomControlID == token, !stopped else { throw CancellationError() }
        if !native.isPlaybackLikelyToKeepUp && !native.isPlaybackBufferFull {
            player.pause() // AVPlayer requires zero rate before preroll.
            roomSeeking = true
            defer { roomSeeking = false }
            let prepared = await withCheckedContinuation { continuation in
                player.preroll(atRate: 1) { continuation.resume(returning: $0) }
            }
            guard roomControlID == token, !stopped, player.currentItem === native else { throw CancellationError() }
            guard prepared else { throw BluefinError.message("The room's stream could not be prepared.") }
        }
        // The caller reprojects after this asynchronous preparation before resuming.
    }
    func setRoomPlaying(_ playing: Bool, token: UUID) throws {
        guard roomControlID == token, !stopped else { throw CancellationError() }
        if playing && roomObservation.ready && !roomEnded { player.play(); player.rate = 1 }
        else { player.pause() }
    }
    func allowRoomResume(_ token: UUID) throws {
        guard roomControlID == token, !stopped else { throw CancellationError() }
        try AVAudioSession.sharedInstance().setActive(true)
        roomInterrupted = false
    }

    @Published var isFavorite = false
    var onNext: (() -> Void)? { didSet { MPRemoteCommandCenter.shared().nextTrackCommand.isEnabled = onNext != nil } }
    var onPrevious: (() -> Void)? { didSet { MPRemoteCommandCenter.shared().previousTrackCommand.isEnabled = onPrevious != nil } }
    var onFinish: (() -> Void)?
    var onReplay: (() -> Void)?
    var onFavorite: (() -> Void)? { didSet { MPRemoteCommandCenter.shared().likeCommand.isEnabled = onFavorite != nil } }
    var onSeekOutsideWindow: ((Int64) -> Void)?
    @Published var videoSelection = VideoOptionSelection()
    var onVideoOptions: ((VideoOptionSelection) -> Void)?
    @Published private(set) var presentationRate: Float = 1
    @Published private(set) var source: MediaSource?
    @Published private(set) var selectedAudioStreamIndex: Int?
    var audioSourceStream: MediaStream? {
        AudioQualitySummary.selectedStream(source: source, index: selectedAudioStreamIndex)
    }
    private(set) var selectedMediaSourceID: String?
    @Published private(set) var playMethod: String
    private var reporter: PlaybackReporter?
    private var proxyId: String?
    private let accountSession: AccountSession?
    let isSharedSong: Bool
    @Published private(set) var sharedSongDuration: Double?
    var isLibraryPlayback: Bool { accountSession != nil }
    var freeLibraryItem: FreeLibraryItem?
    var publicLiveContext: PublicLivePlaybackContext?
    private var currentNativeItem: AVPlayerItem?
    private var currentItemObserver: NSKeyValueObservation?
    private var durationObserver: NSKeyValueObservation?
    private var candidateGeneration = 0
    private var preparationTail: Task<Void, Never>?
    private var retirement: Task<Void, Error>?
    private var candidateCleanupFailed = false
    private var nextPrepared: (item: MediaItem, native: AVPlayerItem, plan: PlaybackPlan, reporter: PlaybackReporter)?
    var onMusicAdvance: ((MediaItem) -> Void)?
    @Published private(set) var audioProcessingStatus = "Bypassed"
    @Published private(set) var preloadingFailure: String?
    @Published private(set) var karaoke: KaraokeAudio?
    var isStopped: Bool { stopped }
    let karaokeMicrophone = KaraokeMicrophone()
    #if os(tvOS)
    private var continuityMicrophoneStorage: AnyObject?
    @available(tvOS 17.0, *)
    var continuityMicrophone: KaraokeContinuityMicrophone {
        if let existing = continuityMicrophoneStorage as? KaraokeContinuityMicrophone { return existing }
        let microphone = KaraokeContinuityMicrophone()
        continuityMicrophoneStorage = microphone
        return microphone
    }
    #endif
    func stopKaraokeMicrophones() {
        karaokeMicrophone.stop()
        #if os(tvOS)
        if #available(tvOS 17.0, *) { (continuityMicrophoneStorage as? KaraokeContinuityMicrophone)?.stop() }
        #endif
    }
    private var karaokeOriginal: AVPlayerItem?
    private var karaokeGeneration = 0
    private var audioSettings = NativeAudioSettings()
    private var audioGeneration = 0
    private var audioTask: Task<Void, Never>?
    private var externalObserver: NSKeyValueObservation?
    private var timeObserver: Any?
    private var statusObserver: NSKeyValueObservation?
    private var rateObserver: NSKeyValueObservation?
    private var controlObserver: NSKeyValueObservation?
    private var endObserver: NSObjectProtocol?
    private var audioObservers: [NSObjectProtocol] = []
    private var artworkTask: Task<Void, Never>?
    private var nowPlayingArtwork: MPMediaItemArtwork?
    #if os(iOS) && !targetEnvironment(macCatalyst)
    @Published private(set) var activityArtwork: Data?
    #endif
    private var resumeAfterInterruption = false
    private var commandTargets: [(MPRemoteCommand, Any)] = []
    private var stopped = false
    private var teardownTask: Task<Void, Error>?
    private var started = false
    private var initialSeekDone = false
    private var videoPresentationReady = false
    private var videoAutoplayPending = true
    private var seekingInitialPosition = false
    @Published private(set) var skipSegments: [MediaSkipSegment] = []
    private var segmentRequest: Task<Void, Never>?
    @Published private(set) var activeSkipSegment: MediaSkipSegment?
    private var initialTicks: Int64
    var onLocalProgress: ((Int64, UInt32) -> Void)?
    private var localProgressCompleted = false
    private var timelineOffsetTicks: Int64
    private var lastReport: TimeInterval = 0

    init(item: MediaItem, url: URL, plan: PlaybackPlan?, session: AccountSession?,
         nativeAsset: AVURLAsset? = nil, isSharedSong: Bool = false, localStartTicks: Int64 = 0) throws {
        try NativeRoomLoadScope.claim?.validate(item)
        self.item = item
        if session == nil { skipSegments = MediaSkipSegment.chapterMarkers(for: item) }
        accountSession = session
        self.isSharedSong = isSharedSong
        isFavorite = item.UserData?.IsFavorite == true
        proxyId = plan?.proxyId
        let observedSource = plan?.source ?? item.MediaSources?.first ?? item.MediaStreams.map { MediaSource(MediaStreams: $0) }
        source = observedSource
        selectedAudioStreamIndex = plan?.audioStreamIndex
        selectedMediaSourceID = plan?.mediaSourceId ?? observedSource?.Id
        playMethod = plan?.playMethod ?? "DirectPlay"
        timelineOffsetTicks = max(0, plan?.startOffsetTicks ?? 0)
        initialTicks = max(0, (plan?.startTicks ?? localStartTicks) - (plan?.startOffsetTicks ?? 0))
        // Server URLs come from the pinned Rust planner. Local files and
        // the released sample catalog are supplied by their own adapters.
        // No custom AVFoundation keys or third-party software decoder are used.
        let native = nativeAsset.map { AVPlayerItem(asset: $0) } ?? AVPlayerItem(url: url)
        if nativeAsset != nil { native.preferredForwardBufferDuration = 6 }
        native.externalMetadata = Self.displayMetadata(for: item)
        currentNativeItem = native
        player = item.Type == "Audio" ? AVQueuePlayer(items: [native]) : AVPlayer(playerItem: native)
        #if !os(visionOS)
        player.allowsExternalPlayback = true
        #endif
        player.automaticallyWaitsToMinimizeStalling = true
        if let plan, let session {
            reporter = PlaybackReporter(session: session, itemId: item.Id, plan: plan) { operation, session, fields in
                try await RustBridge.notify(operation, session: session, fields: fields)
            }
        }
        else { reporter = nil }
        try AVAudioSession.sharedInstance().setCategory(.playback, mode: item.Type == "Audio" ? .default : .moviePlayback, options: [])
        try NativeRoomLoadScope.claim?.capture(self)
        observeCurrentStatus()
        if isSharedSong {
            durationObserver = native.observe(\.duration, options: [.initial, .new]) { [weak self] item, _ in
                Task { @MainActor [weak self, weak item] in
                    guard let self, let item, !self.stopped, self.player.currentItem === item else { return }
                    let seconds = item.duration.seconds
                    let duration = seconds.isFinite && seconds > 0 ? seconds : nil
                    guard self.sharedSongDuration != duration else { return }
                    self.sharedSongDuration = duration
                    self.updateNowPlaying()
                }
            }
        }
        currentItemObserver = player.observe(\.currentItem, options: [.new]) { [weak self] _, _ in
            Task { @MainActor [weak self] in self?.adoptPreparedItem() }
        }
        #if !os(visionOS)
        externalObserver = player.observe(\.isExternalPlaybackActive, options: [.new]) { [weak self] _, _ in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.configureAudio(self.audioSettings)
            }
        }
        #endif
        rateObserver = player.observe(\.rate, options: [.new]) { [weak self] _, _ in
            Task { @MainActor [weak self] in
                guard let self, !self.stopped else { return }
                self.isPlaying = self.player.rate > 0
                if !self.isPlaying { self.stopKaraokeMicrophones() }
                guard self.initialSeekDone else { return }
                if self.player.rate > 0 { self.presentationRate = self.player.rate }
                if self.player.rate > 0 && !self.started {
                    self.started = true
                    await self.report("started")
                } else if self.started { await self.report("progress") }
                self.updateNowPlaying()
            }
        }
        controlObserver = player.observe(\.timeControlStatus, options: [.initial, .new]) { [weak self] player, _ in
            Task { @MainActor [weak self] in
                guard let self, !self.stopped else { return }
                self.isBuffering = player.timeControlStatus == .waitingToPlayAtSpecifiedRate
                self.observeWatchedPlayback()
            }
        }
        timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.5, preferredTimescale: 600), queue: .main) { [weak self] time in
            Task { @MainActor [weak self] in
                guard let self, self.started, !self.stopped, self.player.currentItem === self.currentNativeItem else { return }
                // Read the native current time after ownership reconciliation. The
                // callback's captured time can belong to the preceding queue item.
                self.updateSkipSegment()
                let seconds = self.player.currentTime().seconds
                self.positionSeconds = seconds.isFinite ? max(0, seconds + Double(self.timelineOffsetTicks) / 10_000_000) : 0
                self.observeWatchedPlayback()
                guard ProcessInfo.processInfo.systemUptime - self.lastReport >= 10 else { return }
                self.lastReport = ProcessInfo.processInfo.systemUptime
                await self.report("progress")
                self.updateNowPlaying()
            }
        }
        endObserver = NotificationCenter.default.addObserver(forName: .AVPlayerItemDidPlayToEndTime, object: nil, queue: .main) { [weak self] note in
            let ended = note.object as? AVPlayerItem
            Task { @MainActor [weak self] in
                guard let self, !self.stopped else { return }
                if self.roomControlID != nil, self.item.Type == "Audio" {
                    guard ended === self.currentNativeItem else { return }
                    self.player.pause(); self.isPlaying = false; self.roomEnded = true
                    return // The room consumes this turn; local callbacks cannot advance it.
                }
                self.adoptPreparedItem(ended: ended)
                guard ended === self.currentNativeItem else { return }
                // End notification may precede AVQueuePlayer's currentItem KVO.
                // Let the native queue advance rather than tearing down its successor.
                if self.nextPrepared != nil { return }
                if let duration = self.item.RunTimeTicks { self.positionSeconds = Double(duration) / 10_000_000 }
                self.localProgressCompleted = true
                self.stop(); self.onFinish?()
            }
        }
        audioObservers.append(NotificationCenter.default.addObserver(forName: .AVPlayerItemTimeJumped,
            object: nil, queue: .main) { [weak self] notification in
                let jumped = notification.object as? AVPlayerItem
                Task { @MainActor [weak self, weak jumped] in
                    guard let self, let jumped, self.currentNativeItem === jumped else { return }
                    self.watchedPlayback.reset()
                    self.updateSkipSegment()
                }
            })
        installRemoteCommands()
        installAudioObservers()
        updateNowPlaying()
        refreshArtwork()
    }

    private struct MediaFailureReply: Decodable, Sendable {
        struct Detail: Decodable, Sendable {
            enum Stage: String, Decodable, Sendable {
                case requestTarget, requestHeaders, pinnedRoute, upstreamRequest, upstreamStatus
                case playlistRange, playlistBody, playlistRewrite, responseHeaders

                var description: String {
                    switch self {
                    case .requestTarget: "local request target"
                    case .requestHeaders: "local request headers"
                    case .pinnedRoute: "Bluefin Connect media route"
                    case .upstreamRequest: "upstream request"
                    case .upstreamStatus: "upstream response"
                    case .playlistRange: "partial playlist"
                    case .playlistBody: "playlist download"
                    case .playlistRewrite: "playlist processing"
                    case .responseHeaders: "response headers"
                    }
                }
            }

            let stage: Stage
            let playlist: Bool?
            let upstreamStatus: Int?
            let rangeRequested: Bool
            let targetHadQuery: Bool

            var description: String {
                var parts = [stage.description]
                if let playlist { parts.append(playlist ? "playlist" : "media") }
                if let upstreamStatus { parts.append("upstream HTTP \(upstreamStatus)") }
                if rangeRequested { parts.append("byte range requested") }
                if targetHadQuery { parts.append("query present") }
                return parts.joined(separator: ", ")
            }
        }

        let failure: Detail?
    }

    private static func streamFailureMessage(for item: AVPlayerItem) -> String {
        let guidance = "Try a different quality or check the library’s playback settings."
        if let status = item.errorLog()?.events.last?.errorStatusCode, (400...599).contains(status) {
            return "A media request failed (HTTP \(status)). \(guidance)"
        }
        let error = item.error as NSError?
        let underlying = error?.userInfo[NSUnderlyingErrorKey] as? NSError
        let playerDomains = [AVFoundationErrorDomain, NSURLErrorDomain, NSOSStatusErrorDomain, "CoreMediaErrorDomain"]
        if let failure = [underlying, error].compactMap({ $0 }).first(where: { playerDomains.contains($0.domain) }) {
            return "The player could not open this stream (\(failure.domain) \(failure.code)). \(guidance)"
        }
        return "This stream could not be played. \(guidance)"
    }

    private func observeCurrentStatus() {
        statusObserver?.invalidate()
        statusObserver = currentNativeItem?.observe(\.status, options: [.initial, .new]) { [weak self] playerItem, _ in
            Task { @MainActor [weak self] in
                guard let self, !self.stopped, self.currentNativeItem === playerItem, self.player.currentItem === playerItem else { return }
                self.isPlaying = self.player.rate > 0
                if playerItem.status == .failed {
                    var message = self.isSharedSong ? "This shared song is no longer available."
                        : Self.streamFailureMessage(for: playerItem)
                    if let proxyId = self.proxyId, !self.isSharedSong {
                        let reply: MediaFailureReply? = try? await RustBridge.call(
                            "playbackProxyFailure", fields: ["proxyId": proxyId])
                        if let failure = reply?.failure { message += "\n" + failure.description }
                    }
                    guard !self.stopped, self.currentNativeItem === playerItem,
                          self.player.currentItem === playerItem else { return }
                    self.failure = message
                    return
                }
                if playerItem.status == .readyToPlay, !self.initialSeekDone, !self.seekingInitialPosition {
                    self.seekingInitialPosition = true
                    defer { self.seekingInitialPosition = false }
                    do { try AVAudioSession.sharedInstance().setActive(true) }
                    catch { self.failure = "The audio output could not be activated."; return }
                    if self.initialTicks > 0 {
                        self.player.pause()
                        let position = CMTime(value: self.initialTicks, timescale: 10_000_000)
                        let completed = await self.player.seek(to: position, toleranceBefore: .zero, toleranceAfter: .zero)
                        guard !self.stopped, self.currentNativeItem === playerItem, self.player.currentItem === playerItem else { return }
                        guard completed else {
                            self.failure = "The player could not reach your saved position."
                            return
                        }
                    }
                    guard !self.stopped, self.currentNativeItem === playerItem, self.player.currentItem === playerItem else { return }
                    self.initialSeekDone = true
                    if self.item.Type == "Audio" {
                        if self.roomControlID == nil { self.resume() }
                    } else {
                        self.startPresentedVideoIfReady()
                    }
                    self.updateSkipSegment()
                }
            }
        }
    }

    func loadSkipSegments(for session: AccountSession) {
        guard item.Type != "Audio", item.Type != "TvChannel" else { return }
        let itemID = item.Id
        segmentRequest?.cancel()
        segmentRequest = Task { [weak self] in
            struct Page: Decodable, Sendable { let Items: [MediaSkipSegment] }
            guard let page: Page = try? await RustBridge.call("mediaSegments", session: session, fields: ["itemId": itemID]),
                  !Task.isCancelled else { return }
            self?.setSkipSegments(page.Items)
        }
    }

    func setSkipSegments(_ segments: [MediaSkipSegment]) {
        guard !stopped else { return }
        skipSegments = MediaSkipSegment.admitted(segments, for: item)
        updateSkipSegment()
    }

    private func updateSkipSegment() {
        guard !skipSegments.isEmpty || activeSkipSegment != nil else { return }
        let position = ticks
        let active = initialSeekDone ? skipSegments.first { $0.contains(position) } : nil
        if activeSkipSegment != active { activeSkipSegment = active }
    }

    func skip(_ segment: MediaSkipSegment) {
        guard !stopped, initialSeekDone, activeSkipSegment == segment, segment.contains(ticks) else { return }
        activeSkipSegment = nil
        jumpToEnd(of: segment)
    }

    func jumpToEnd(of segment: MediaSkipSegment) {
        guard !stopped, initialSeekDone, skipSegments.contains(segment) else { return }
        seek(seconds: Double(segment.end) / 10_000_000, exact: true)
    }

    private func refreshArtwork() {
        artworkTask?.cancel()
        nowPlayingArtwork = nil
        #if os(iOS) && !targetEnvironment(macCatalyst)
        activityArtwork = nil
        #endif
        guard let session = accountSession else { return }
        let requested = item.Id
        let item = item
        artworkTask = Task { [weak self] in
            let image = await Artwork.nativeImage(for: item, session: session)
            guard !Task.isCancelled, let self, !self.stopped, self.item.Id == requested, let image else { return }
            self.nowPlayingArtwork = MPMediaItemArtwork(boundsSize: image.size) { _ in image }
            #if os(iOS) && !targetEnvironment(macCatalyst)
            if #available(iOS 17.0, *), self.item.Type == "Audio" {
                self.activityArtwork = PlaybackActivityArtwork.thumbnail(image)
            }
            #endif
            self.updateNowPlaying()
        }
    }

    /// Store owns ordering/repeat. This method owns only the exact supplied candidate.
    func setNextMusicCandidate(_ candidate: MediaItem?, session: AccountSession) {
        guard item.Type == "Audio", !stopped, karaoke == nil, let queue = player as? AVQueuePlayer,
              candidate == nil || roomControlID == nil else { return }
        guard let owner = accountSession, owner.server == session.server, owner.userId == session.userId,
              owner.deviceId == session.deviceId, owner.token == session.token,
              owner.meshSessionId == session.meshSessionId, owner.meshServerIdentity == session.meshServerIdentity else {
            preloadingFailure = "The next track belongs to a different playback account."; return
        }
        adoptPreparedItem()
        candidateGeneration += 1
        let generation = candidateGeneration
        let previous = preparationTail
        let retired = retirement
        let old = nextPrepared
        nextPrepared = nil
        if let old { queue.remove(old.native) }
        preparationTail = Task { [weak self] in
            await previous?.value
            do {
                if let old { try await old.reporter.finish(ticks: 0, wasStarted: false) }
                try await retired?.value
            } catch { self?.candidateCleanupFailed = true; self?.preloadingFailure = "Previous stream cleanup failed; preloading is paused."; return }
            guard let self, !self.stopped, self.candidateGeneration == generation, !self.candidateCleanupFailed, let candidate, candidate.Type == "Audio" else { return }
            var owned: PlaybackPlan?
            do {
                let plan: PlaybackPlan = try await RustBridge.call("playback", session: session, fields: ["itemId": candidate.Id, "startTicks": 0, "mediaType": "Audio"])
                owned = plan
                guard !self.stopped, self.candidateGeneration == generation, self.roomControlID == nil else { throw CancellationError() }
                guard let url = URL(string: plan.url), (plan.startTicks ?? 0) == 0, (plan.startOffsetTicks ?? 0) == 0 else { throw BluefinError.message("Next stream cannot be preloaded from its beginning.") }
                let native = AVPlayerItem(url: url)
                native.externalMetadata = Self.displayMetadata(for: item)
                guard queue.canInsert(native, after: self.currentNativeItem) else { throw BluefinError.message("The next track could not be queued.") }
                let reporter = PlaybackReporter(session: session, itemId: candidate.Id, plan: plan) { operation, session, fields in
                    try await RustBridge.notify(operation, session: session, fields: fields)
                }
                self.nextPrepared = (candidate, native, plan, reporter)
                queue.insert(native, after: self.currentNativeItem)
                owned = nil
                self.preloadingFailure = nil
                self.attachAudio(to: native, media: candidate, generation: self.audioGeneration, isCurrent: false)
            } catch {
                if let owned {
                    do { try await RustBridge.cleanupPlaybackPlan(owned, session: session) }
                    catch { self.candidateCleanupFailed = true; self.preloadingFailure = "Unused stream cleanup could not be confirmed."; return }
                }
                if !(error is CancellationError) { self.preloadingFailure = error.localizedDescription }
            }
        }
    }

    /// Await before a manual replacement allocates another Rust playback plan.
    func discardNextMusicCandidate() -> Task<Void, Error> {
        if let session = accountSession { setNextMusicCandidate(nil, session: session) }
        let preparation = preparationTail, retired = retirement
        return Task {
            await preparation?.value
            try await retired?.value
            if self.candidateCleanupFailed { throw BluefinError.message("Prefetched stream cleanup could not be confirmed.") }
        }
    }

    private func adoptPreparedItem(ended: AVPlayerItem? = nil) {
        guard !stopped, roomControlID == nil, let next = nextPrepared, player.currentItem === next.native || ended === next.native else { return }
        stopKaraokeMicrophones()
        let oldReporter = reporter, oldStarted = started
        let endTicks = item.RunTimeTicks ?? Int64(positionSeconds * 10_000_000)
        let prior = retirement
        retirement = Task {
            var failure: Error?
            do { try await prior?.value } catch { failure = error }
            do { try await oldReporter?.finish(ticks: endTicks, wasStarted: oldStarted) } catch { failure = failure ?? error }
            if let failure { throw failure }
        }
        nextPrepared = nil
        watchedPlayback.reset()
        currentNativeItem = next.native
        item = next.item; source = next.plan.source; playMethod = next.plan.playMethod ?? "DirectPlay"
        selectedAudioStreamIndex = next.plan.audioStreamIndex
        selectedMediaSourceID = next.plan.mediaSourceId
        reporter = next.reporter; proxyId = next.plan.proxyId
        timelineOffsetTicks = 0; initialTicks = 0; initialSeekDone = true
        started = true; positionSeconds = 0; lastReport = 0
        isFavorite = item.UserData?.IsFavorite == true
        failure = nil
        observeCurrentStatus(); refreshArtwork(); updateNowPlaying()
        configureAudio(audioSettings)
        Task { await self.report("started") }
        onMusicAdvance?(item)
    }

    func configureAudio(_ settings: NativeAudioSettings) {
        stopKaraokeMicrophones()
        audioSettings = settings
        audioGeneration += 1
        audioTask?.cancel()
        guard let currentNativeItem else { return }
        attachAudio(to: currentNativeItem, media: item, generation: audioGeneration, isCurrent: true)
        if let nextPrepared { attachAudio(to: nextPrepared.native, media: nextPrepared.item, generation: audioGeneration, isCurrent: false) }
    }

    private func attachAudio(to native: AVPlayerItem, media: MediaItem, generation: Int, isCurrent: Bool) {
        if karaoke?.nativeItem === native { return }
        native.audioMix = nil
        let settings = audioSettings, gain = settings.gainDB(for: media)
        let publish: (String) -> Void = { [weak self, weak native] value in
            Task { @MainActor [weak self, weak native] in
                guard let self, !self.stopped, self.audioGeneration == generation, self.currentNativeItem === native else { return }
                self.audioProcessingStatus = value
            }
        }
        guard media.Type == "Audio", settings.bands.contains(where: { $0 != 0 }) || gain != 0 else { if isCurrent { audioProcessingStatus = "Bypassed" }; return }
        guard !externalPlaybackActive else { publish("Unavailable: external playback uses the receiver's audio path"); return }
        guard let url = (native.asset as? AVURLAsset)?.url, url.pathExtension.lowercased() != "m3u8", (isCurrent ? source?.Container : nextPrepared?.plan.source?.Container)?.lowercased() != "hls" else { publish("Unavailable: HLS audio processing is bypassed"); return }
        let fileContainers: Set<String> = ["mp3", "mp4", "m4a", "aac", "flac", "alac", "wav", "aiff", "aif", "caf", "ogg", "opus"]
        guard url.isFileURL || fileContainers.contains(url.pathExtension.lowercased()) || fileContainers.contains((isCurrent ? source?.Container : nextPrepared?.plan.source?.Container)?.lowercased() ?? "") else {
            publish("Unavailable: source is not identified as file/progressive audio"); return
        }
        publish("Checking decoded audio format")
        let task = Task { [weak self, weak native] in
            guard let native else { return }
            do {
                let tracks = try await native.asset.loadTracks(withMediaType: .audio)
                let protected = try await native.asset.load(.hasProtectedContent)
                let composable = try await native.asset.load(.isComposable)
                guard let self, !self.stopped, self.audioGeneration == generation,
                      self.currentNativeItem === native || self.nextPrepared?.native === native else { return }
                // A single file audio track only; playlists/protected content never receive a tap.
                guard !protected, composable, tracks.count == 1, let track = tracks.first else { publish("Unavailable: streaming, protected or multiple audio tracks; bypassed"); return }
                guard let mix = NativeAudioDSP.mix(track: track, bands: settings.bands, gainDB: gain, status: publish) else { publish("Unavailable: native audio tap could not be created"); return }
                native.audioMix = mix
            } catch { publish("Unavailable: audio format could not be loaded") }
        }
        if isCurrent { audioTask = task }
    }

    /// Caller admits rights, verifies files and binds this package to the current authenticated account.
    /// Original playback plan/reporter remains owned until normal teardown; no new proxy is allocated.
    func enableKaraoke(_ package: KaraokePackage, retaining resource: AnyObject? = nil,
                       isCurrent: () -> Bool = { true }) async throws {
        guard !stopped, roomControlID == nil, item.Type == "Audio", karaoke == nil, timelineOffsetTicks == 0,
              !externalPlaybackActive, presentationRate == 1, initialSeekDone,
              currentNativeItem?.status == .readyToPlay else { throw KaraokeError.unavailable }
        guard let accountSession, package.itemID == item.Id, package.accountUserID == accountSession.userId, package.accountServer == accountSession.server else { throw KaraokeError.unauthorized }
        guard isCurrent() else { throw KaraokeError.stale }
        karaokeGeneration += 1; let generation = karaokeGeneration
        let original = currentNativeItem
        let prepared = try await KaraokeAudio.prepare(package)
        // Retain local inputs before publishing the item or suspending for a seek.
        if let resource { prepared.retainResources(resource) }
        if let ticks = item.RunTimeTicks {
            guard abs(Double(ticks) / 10_000_000 - prepared.duration) <= 0.05 else { throw KaraokeError.invalidStems }
        }
        try Task.checkCancellation()
        guard generation == karaokeGeneration, !stopped, currentNativeItem === original else { throw KaraokeError.stale }
        try await discardNextMusicCandidate().value
        try Task.checkCancellation()
        guard generation == karaokeGeneration, !stopped, currentNativeItem === original,
              !externalPlaybackActive, isCurrent() else { throw KaraokeError.stale }
        let position = player.currentTime(), playing = player.rate > 0
        guard position.seconds.isFinite else { throw KaraokeError.unavailable }
        player.pause()
        karaokeOriginal = original; karaoke = prepared
        watchedPlayback.reset()
        currentNativeItem = prepared.nativeItem
        prepared.nativeItem.externalMetadata = Self.displayMetadata(for: item)
        initialSeekDone = true
        #if !os(visionOS)
        player.allowsExternalPlayback = false
        #endif
        player.replaceCurrentItem(with: prepared.nativeItem)
        observeCurrentStatus()
        await player.seek(to: position, toleranceBefore: .zero, toleranceAfter: .zero)
        guard !stopped, karaoke === prepared else { return }
        audioProcessingStatus = prepared.qualityDescription
        if playing { resume() }
    }

    func disableKaraoke() async {
        karaokeGeneration += 1
        stopKaraokeMicrophones()
        guard karaoke != nil, let original = karaokeOriginal, !stopped else { return }
        let position = player.currentTime(), playing = player.rate > 0
        player.pause(); karaoke = nil; karaokeOriginal = nil
        watchedPlayback.reset()
        currentNativeItem = original
        player.replaceCurrentItem(with: original)
        #if !os(visionOS)
        player.allowsExternalPlayback = true
        #endif
        observeCurrentStatus(); configureAudio(audioSettings)
        await player.seek(to: position, toleranceBefore: .zero, toleranceAfter: .zero)
        if playing, !stopped, currentNativeItem === original { resume() }
    }

    private var externalPlaybackActive: Bool {
        #if os(visionOS)
        false
        #else
        player.isExternalPlaybackActive
        #endif
    }

    func nextTrack() {
        if roomControlID != nil { roomCommand?(.next) } else { onNext?() }
    }
    func previousTrack() {
        if roomControlID != nil { roomCommand?(.previous) } else { onPrevious?() }
    }
    /// AVKit can pause the item as it enters full screen. Submit the initial play
    /// once both the presentation and the saved-position seek have finished.
    func videoPresentationDidAppear() {
        guard item.Type != "Audio", !stopped else { return }
        videoPresentationReady = true
        startPresentedVideoIfReady()
    }

    private func startPresentedVideoIfReady() {
        guard videoAutoplayPending, videoPresentationReady, initialSeekDone,
              roomControlID == nil, !stopped else { return }
        resume()
    }

    func pause() {
        videoAutoplayPending = false
        resumeAfterInterruption = false
        if roomControlID != nil { roomCommand?(.pause); return }
        stopKaraokeMicrophones(); player.pause()
    }
    func toggle() {
        if roomControlID != nil { roomCommand?(player.rate > 0 ? .pause : .resume); return }
        if stopped { onReplay?(); return }
        if player.rate > 0 { pause() } else { resume() }
    }
    var supportedPresentationRates: [Float] {
        if roomControlID != nil || karaoke != nil { return [1] }
        guard let current = player.currentItem, current.status == .readyToPlay else { return [1] }
        return (current.canPlaySlowForward ? [0.5] : []) + [1] + (current.canPlayFastForward ? [1.25, 1.5, 2] : [])
    }
    func setPresentationRate(_ rate: Float) {
        guard supportedPresentationRates.contains(rate) else { return }
        presentationRate = rate
        if player.rate > 0 { player.rate = rate }
    }
    func resume() {
        if roomControlID != nil { roomCommand?(.resume); return }
        if stopped { onReplay?() }
        else if item.Type != "Audio" && (!initialSeekDone || !videoPresentationReady) {
            videoAutoplayPending = true
        } else if initialSeekDone || initialTicks == 0 && !seekingInitialPosition {
            videoAutoplayPending = false
            player.play()
            player.rate = presentationRate
        }
    }
    func seek(seconds: Double, exact: Bool = false) {
        guard seconds.isFinite, seconds >= 0 else { return }
        var target = seconds
        if isSharedSong {
            guard let sharedSongDuration else { return }
            target = min(target, sharedSongDuration)
        }
        watchedPlayback.reset()
        if roomControlID != nil {
            guard seconds < Double(Int64.max) / 10_000_000 else { return }
            roomCommand?(.seek(UInt64(seconds * 10_000_000))); return
        }
        let offset = Double(timelineOffsetTicks) / 10_000_000
        if seconds < offset {
            guard seconds <= Double(Int64.max / 10_000_000) else { return }
            onSeekOutsideWindow?(Int64(seconds * 10_000_000))
        } else {
            let native = player.currentItem
            let tolerance: CMTime = exact || item.Type == "Audio" ? .zero : .positiveInfinity
            player.seek(to: CMTime(seconds: target - offset, preferredTimescale: 10_000_000),
                        toleranceBefore: tolerance, toleranceAfter: tolerance) { [weak self, weak native] finished in
                Task { @MainActor [weak self, weak native] in
                    guard let self, finished, !self.stopped, self.player.currentItem === native else { return }
                    // Publish the completed seek so a paused TimelineView re-samples the native clock.
                    self.positionSeconds = self.lyricPositionSeconds
                    self.updateSkipSegment()
                    if self.isSharedSong { self.updateNowPlaying() }
                }
            }
        }
    }

    private func observeWatchedPlayback() {
        guard let native = currentNativeItem, player.currentItem === native else {
            watchedPlayback.reset()
            return
        }
        let account = accountSession.map(OfflineLibrary.identity) ?? "local"
        let scope = "\(id)|\(account)|\(item.Id)|\(selectedMediaSourceID ?? "")|\(ObjectIdentifier(native))"
        var observed = watchedPlayback
        observed.observe(scope: scope, seconds: lyricPositionSeconds,
            uptime: ProcessInfo.processInfo.systemUptime, rate: Double(player.rate),
            playing: started && !stopped && initialSeekDone && !seekingInitialPosition &&
                !roomSeeking && native.status == .readyToPlay && player.timeControlStatus == .playing)
        if observed != watchedPlayback { watchedPlayback = observed }
    }

    func assistanceContext(in store: LibraryStore) -> UUID? {
        guard !stopped, !store.preview, !store.signingOut, store.playback === self,
              store.session.map(OfflineLibrary.identity) == accountSession.map(OfflineLibrary.identity) else { return nil }
        return store.accountContext
    }

    private static func displayMetadata(for item: MediaItem) -> [AVMetadataItem] {
        [(AVMetadataIdentifier.commonIdentifierTitle, item.title),
         (AVMetadataIdentifier.commonIdentifierDescription, item.Overview ?? item.subtitle)]
            .filter { !$0.1.isEmpty }.map { identifier, text in
                let value = AVMutableMetadataItem()
                value.identifier = identifier; value.value = text as NSString
                value.extendedLanguageTag = "und"
                return value
            }
    }

    private var ticks: Int64 {
        let seconds = player.currentItem == nil ? positionSeconds - Double(timelineOffsetTicks) / 10_000_000 : player.currentTime().seconds
        return seconds.isFinite ? Int64(max(0, min(seconds * 10_000_000 + Double(timelineOffsetTicks), Double(Int64.max - 1024)))) : timelineOffsetTicks
    }

    private func report(_ operation: String) async {
        if initialSeekDone && started && !stopped { onLocalProgress?(ticks, 0) }
        guard player.currentItem === currentNativeItem, let reporter else { return }
        do {
            try await reporter.report(operation, ticks: ticks, paused: player.rate == 0)
            reportingFailure = nil
        } catch {
            reportingFailure = "Watch progress could not sync. Check your connection before leaving playback."
        }
    }

    @discardableResult func stop() -> Task<Void, Error> {
        if let teardownTask { return teardownTask }
        adoptPreparedItem()
        stopped = true
        watchedPlayback.reset()
        player.cancelPendingPrerolls()
        karaokeGeneration += 1
        stopKaraokeMicrophones()
        karaoke = nil; karaokeOriginal = nil
        candidateGeneration += 1
        audioGeneration += 1
        audioTask?.cancel()
        currentItemObserver?.invalidate()
        durationObserver?.invalidate()
        externalObserver?.invalidate()
        let position = ticks
        if initialSeekDone && started { onLocalProgress?(position, localProgressCompleted ? 1 : 0) }
        player.pause()
        isPlaying = false
        isBuffering = false
        if let observer = timeObserver { player.removeTimeObserver(observer); timeObserver = nil }
        statusObserver?.invalidate()
        rateObserver?.invalidate()
        controlObserver?.invalidate()
        artworkTask?.cancel()
        segmentRequest?.cancel()
        activeSkipSegment = nil
        for observer in audioObservers { NotificationCenter.default.removeObserver(observer) }
        audioObservers.removeAll()
        if let endObserver { NotificationCenter.default.removeObserver(endObserver) }
        for (command, target) in commandTargets { command.removeTarget(target) }
        commandTargets.removeAll()
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
        let wasStarted = started, reporter = reporter, proxyId = proxyId
        let preparation = preparationTail, retirement = retirement
        let queued = nextPrepared
        nextPrepared = nil
        let task = Task {
            await preparation?.value
            var cleanupError: Error? = self.candidateCleanupFailed ? BluefinError.message("Prefetched stream cleanup could not be confirmed.") : nil
            do { try await retirement?.value } catch { cleanupError = error }
            if let queued {
                do { try await queued.reporter.finish(ticks: 0, wasStarted: false) } catch { cleanupError = cleanupError ?? error }
            }
            do {
            if let reporter { try await reporter.finish(ticks: position, wasStarted: wasStarted) }
            else if let proxyId { let _: EmptyValue = try await RustBridge.call("stopPlaybackProxy", fields: ["proxyId": proxyId]) }
            } catch { cleanupError = cleanupError ?? error }
            if let cleanupError { throw cleanupError }
        }
        teardownTask = task
        Task { [weak self] in
            do { try await task.value }
            catch { self?.reportingFailure = "Playback cleanup could not be confirmed. Check your connection." }
        }
        if let queue = player as? AVQueuePlayer { queue.removeAllItems() }
        else { player.replaceCurrentItem(with: nil) }
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        return task
    }

    private func updateNowPlaying() {
        guard !stopped else { return }
        var info: [String: Any] = [MPMediaItemPropertyTitle: item.title, MPNowPlayingInfoPropertyElapsedPlaybackTime: Double(ticks) / 10_000_000, MPNowPlayingInfoPropertyPlaybackRate: player.rate, MPNowPlayingInfoPropertyMediaType: item.Type == "Audio" ? MPNowPlayingInfoMediaType.audio.rawValue : MPNowPlayingInfoMediaType.video.rawValue]
        if let artist = item.Artists?.joined(separator: ", ") ?? item.AlbumArtist { info[MPMediaItemPropertyArtist] = artist }
        if let album = item.Album { info[MPMediaItemPropertyAlbumTitle] = album }
        info[MPNowPlayingInfoPropertyIsLiveStream] = item.Type == "TvChannel"
        if item.Type != "TvChannel",
           let duration = isSharedSong ? sharedSongDuration : item.RunTimeTicks.map({ Double($0) / 10_000_000 }) {
            info[MPMediaItemPropertyPlaybackDuration] = duration
        }
        if let nowPlayingArtwork { info[MPMediaItemPropertyArtwork] = nowPlayingArtwork }
        info[MPNowPlayingInfoPropertyDefaultPlaybackRate] = 1.0
        if isSharedSong {
            MPRemoteCommandCenter.shared().changePlaybackPositionCommand.isEnabled = sharedSongDuration != nil
        }
        MPRemoteCommandCenter.shared().likeCommand.isActive = isFavorite
        MPNowPlayingInfoCenter.default().nowPlayingInfo = info
    }

    func updateFavorite(_ value: Bool) { isFavorite = value; updateNowPlaying() }

    private func installAudioObservers() {
        let notifications = NotificationCenter.default
        audioObservers.append(notifications.addObserver(forName: AVAudioSession.interruptionNotification, object: AVAudioSession.sharedInstance(), queue: .main) { [weak self] note in
            let type = (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt).flatMap(AVAudioSession.InterruptionType.init(rawValue:))
            let options = AVAudioSession.InterruptionOptions(rawValue: note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0)
            Task { @MainActor [weak self] in
                guard let self, !self.stopped else { return }
                if type == .began {
                    self.stopKaraokeMicrophones()
                    self.roomInterrupted = true
                    self.resumeAfterInterruption = self.player.rate > 0 || (self.item.Type != "Audio" && self.videoAutoplayPending)
                    self.videoAutoplayPending = false
                    self.player.pause()
                } else if type == .ended {
                    if self.roomControlID != nil {
                        if options.contains(.shouldResume) {
                            do { try AVAudioSession.sharedInstance().setActive(true); self.roomInterrupted = false }
                            catch { self.failure = "The audio output could not resume." }
                        }
                    } else if self.resumeAfterInterruption && options.contains(.shouldResume) {
                        do { try AVAudioSession.sharedInstance().setActive(true); self.resume() }
                        catch { self.failure = "The audio output could not resume." }
                    }
                    self.resumeAfterInterruption = false
                }
            }
        })
        audioObservers.append(notifications.addObserver(forName: AVAudioSession.routeChangeNotification, object: AVAudioSession.sharedInstance(), queue: .main) { [weak self] note in
            let reason = (note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt).flatMap(AVAudioSession.RouteChangeReason.init(rawValue:))
            Task { @MainActor [weak self] in
                guard let self, !self.stopped else { return }
                if reason == .oldDeviceUnavailable {
                    self.videoAutoplayPending = false
                    self.resumeAfterInterruption = false
                    self.player.pause()
                    if self.roomControlID != nil {
                        self.roomInterrupted = true
                        self.roomCommand?(.pause)
                    }
                }
            }
        })
        audioObservers.append(notifications.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: AVAudioSession.sharedInstance(), queue: .main) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.stop()
                self.failure = "The audio service restarted. Play this title again to reconnect."
            }
        })
    }

    private func installRemoteCommands() {
        let center = MPRemoteCommandCenter.shared()
        let play = center.playCommand.addTarget { [weak self] _ in Task { @MainActor in self?.resume() }; return .success }
        let pause = center.pauseCommand.addTarget { [weak self] _ in Task { @MainActor in self?.pause() }; return .success }
        let position = center.changePlaybackPositionCommand.addTarget { [weak self] event in
            guard let event = event as? MPChangePlaybackPositionCommandEvent else { return .commandFailed }
            Task { @MainActor in self?.seek(seconds: event.positionTime) }
            return .success
        }
        let next = center.nextTrackCommand.addTarget { [weak self] _ in Task { @MainActor in self?.nextTrack() }; return .success }
        let previous = center.previousTrackCommand.addTarget { [weak self] _ in Task { @MainActor in self?.previousTrack() }; return .success }
        let toggle = center.togglePlayPauseCommand.addTarget { [weak self] _ in Task { @MainActor in self?.toggle() }; return .success }
        let favorite = center.likeCommand.addTarget { [weak self] _ in Task { @MainActor in self?.onFavorite?() }; return .success }
        center.nextTrackCommand.isEnabled = onNext != nil
        center.previousTrackCommand.isEnabled = onPrevious != nil
        center.changePlaybackPositionCommand.isEnabled = !isSharedSong || sharedSongDuration != nil
        center.likeCommand.isEnabled = onFavorite != nil
        center.likeCommand.localizedTitle = "Favorite"
        commandTargets = [(center.playCommand, play), (center.pauseCommand, pause), (center.changePlaybackPositionCommand, position), (center.nextTrackCommand, next), (center.previousTrackCommand, previous), (center.togglePlayPauseCommand, toggle), (center.likeCommand, favorite)]
    }
}

#if os(iOS) || os(tvOS)
@MainActor private func segmentMenu(_ segments: [MediaSkipSegment], playback: PlaybackController) -> UIMenu? {
    let actions = segments.compactMap { segment -> UIAction? in
        guard let title = segment.destinationTitle else { return nil }
        return UIAction(title: title) { [weak playback] _ in
            guard let playback, playback.roomControlID == nil else { return }
            playback.jumpToEnd(of: segment)
        }
    }
    guard !actions.isEmpty else { return nil }
    return UIMenu(title: "Jump to end of segment", image: UIImage(systemName: "list.bullet"), children: actions)
}
#endif

#if os(iOS) || os(visionOS)
/// Present AVKit itself so the system owns the close button and its visibility.
struct NativeVideoPresentation: UIViewControllerRepresentable {
    let playback: PlaybackController?
    let onClose: (PlaybackController) -> Void

    func makeUIViewController(context: Context) -> Host { Host() }

    func updateUIViewController(_ host: Host, context: Context) {
        host.pending = playback
        host.onClose = onClose
        Task { @MainActor [weak host] in host?.reconcile() }
    }

    final class Host: UIViewController, AVPlayerViewControllerDelegate, UIAdaptivePresentationControllerDelegate {
        var pending: PlaybackController?
        var onClose: ((PlaybackController) -> Void)?
        private var shown: PlaybackController?
        private var native: AVPlayerViewController?
        private var transitioning = false
        private var pictureInPicture = false
        private var failureObservation: AnyCancellable?
        private var skipObservation: AnyCancellable?
        private var roomObservation: AnyCancellable?
        private var roomOverlay: NativeRoomControlOverlay?
        #if os(iOS)
        private var skipButton: UIButton?
        private var segmentMenuButton: UIButton?
        private var segmentMenuObservation: AnyCancellable?
        #endif

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            if let native, native.presentingViewController == nil, !transitioning, !pictureInPicture { didClose(native) }
            reconcile()
        }

        func reconcile() {
            guard !transitioning, viewIfLoaded?.window != nil else { return }
            if let native {
                if let pending {
                    if shown !== pending {
                        native.player = pending.player
                        observe(pending)
                        pending.videoPresentationDidAppear()
                    }
                } else {
                    transitioning = true
                    native.dismiss(animated: true) { [weak self, weak native] in
                        guard let self, let native else { return }
                        self.transitioning = false
                        self.didClose(native)
                        self.reconcile()
                    }
                }
                return
            }
            guard let pending, presentedViewController == nil else { return }
            let controller = AVPlayerViewController()
            controller.player = pending.player
            controller.modalPresentationStyle = .fullScreen
            controller.delegate = self
            #if os(iOS)
            controller.allowsPictureInPicturePlayback = true
            #endif
            native = controller
            observe(pending)
            transitioning = true
            present(controller, animated: true) { [weak self, weak pending] in
                guard let self else { return }
                self.transitioning = false
                if let pending, self.pending === pending { pending.videoPresentationDidAppear() }
                self.reconcile()
                if let message = self.shown?.failure { self.showFailure(message) }
            }
            controller.presentationController?.delegate = self
        }

        private func observe(_ playback: PlaybackController) {
            shown = playback
            failureObservation = playback.$failure.compactMap { $0 }.sink { [weak self] text in
                self?.showFailure(text)
            }
            roomObservation = playback.$roomControlID.sink { [weak self, weak playback] token in
                guard let self, let playback else { return }
                self.installRoomControls(playback, owned: token != nil)
            }
            #if os(iOS)
            segmentMenuObservation = playback.$skipSegments.combineLatest(playback.$isPlaying.removeDuplicates(), playback.$roomControlID)
                .sink { [weak self, weak playback] segments, playing, room in
                    guard let self, let playback, let native = self.native else { return }
                    self.segmentMenuButton?.removeFromSuperview()
                    self.segmentMenuButton = nil
                    guard !playing, room == nil, let menu = segmentMenu(segments, playback: playback) else { return }
                    var style = UIButton.Configuration.tinted()
                    style.title = "Segments"
                    style.image = UIImage(systemName: "list.bullet")
                    style.imagePadding = 6
                    style.cornerStyle = .capsule
                    let button = UIButton(configuration: style)
                    button.menu = menu
                    button.showsMenuAsPrimaryAction = true
                    button.accessibilityLabel = menu.title
                    button.accessibilityIdentifier = "bluefinSegments"
                    button.translatesAutoresizingMaskIntoConstraints = false
                    native.view.addSubview(button)
                    let guide = native.view.safeAreaLayoutGuide
                    NSLayoutConstraint.activate([
                        button.leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: 16),
                        button.bottomAnchor.constraint(equalTo: guide.bottomAnchor, constant: -110)
                    ])
                    self.segmentMenuButton = button
                }
            #endif
            skipObservation = playback.$activeSkipSegment.combineLatest(playback.$roomControlID)
                .sink { [weak self, weak playback] active, room in
                guard let self, let playback, let native = self.native else { return }
                let segment = room == nil ? active : nil
                #if os(visionOS)
                native.contextualActions = segment.flatMap { value in
                    value.kind.map { kind in UIAction(title: kind.title) { [weak playback] _ in playback?.skip(value) } }
                }.map { [$0] } ?? []
                #else
                self.skipButton?.removeFromSuperview()
                self.skipButton = nil
                guard let segment, let kind = segment.kind else { return }
                var style = UIButton.Configuration.filled()
                style.title = kind.title
                style.cornerStyle = .capsule
                let button = UIButton(configuration: style, primaryAction: UIAction { [weak playback] _ in playback?.skip(segment) })
                button.accessibilityIdentifier = "bluefinSkipSegment"
                button.translatesAutoresizingMaskIntoConstraints = false
                native.view.addSubview(button)
                let safeArea = native.view.safeAreaLayoutGuide
                NSLayoutConstraint.activate([
                    button.trailingAnchor.constraint(equalTo: safeArea.trailingAnchor, constant: -16),
                    button.bottomAnchor.constraint(equalTo: safeArea.bottomAnchor, constant: -110)
                ])
                self.skipButton = button
                #endif
            }
        }

        private func installRoomControls(_ playback: PlaybackController, owned: Bool) {
            guard let native else { return }
            native.showsPlaybackControls = !owned
            #if os(iOS)
            native.allowsPictureInPicturePlayback = !owned
            #endif
            roomOverlay?.willMove(toParent: nil)
            roomOverlay?.view.removeFromSuperview()
            roomOverlay?.removeFromParent()
            roomOverlay = nil
            guard owned else { return }
            let overlay = NativeRoomControlOverlay(rootView: NativeRoomPlayerControls(playback: playback))
            if #available(iOS 16.0, *) { overlay.sizingOptions = .intrinsicContentSize }
            else { overlay.useLegacySizing(width: native.view.bounds.width) }
            overlay.view.backgroundColor = .clear
            overlay.view.translatesAutoresizingMaskIntoConstraints = false
            native.addChild(overlay)
            let container = native.view!
            overlay.view.isUserInteractionEnabled = true
            container.addSubview(overlay.view)
            NSLayoutConstraint.activate([
                overlay.view.leadingAnchor.constraint(equalTo: container.safeAreaLayoutGuide.leadingAnchor),
                overlay.view.trailingAnchor.constraint(equalTo: container.safeAreaLayoutGuide.trailingAnchor),
                overlay.view.bottomAnchor.constraint(equalTo: container.safeAreaLayoutGuide.bottomAnchor)
            ])
            overlay.didMove(toParent: native)
            roomOverlay = overlay
        }

        private func showFailure(_ text: String) {
            guard !transitioning, let native, native.viewIfLoaded?.window != nil,
                  native.presentedViewController == nil else { return }
            let alert = UIAlertController(title: "Playback interrupted", message: text, preferredStyle: .alert)
            alert.addAction(UIAlertAction(title: "Close player", style: .default) { [weak self, weak native] _ in
                guard let self, let native, native === self.native else { return }
                self.pending = nil
                self.reconcile()
            })
            native.present(alert, animated: true)
        }

        private func didClose(_ controller: UIViewController) {
            guard controller === native, let shown else { return }
            native = nil
            self.shown = nil
            failureObservation = nil
            skipObservation = nil
            roomObservation = nil
            roomOverlay?.willMove(toParent: nil)
            roomOverlay?.view.removeFromSuperview(); roomOverlay?.removeFromParent(); roomOverlay = nil
            #if os(iOS)
            skipButton?.removeFromSuperview()
            skipButton = nil
            segmentMenuObservation = nil
            segmentMenuButton?.removeFromSuperview()
            segmentMenuButton = nil
            #endif
            if pending === shown { pending = nil }
            onClose?(shown)
        }

        func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
            if !pictureInPicture { didClose(presentationController.presentedViewController) }
        }

        func playerViewController(_ playerViewController: AVPlayerViewController,
                                  willEndFullScreenPresentationWithAnimationCoordinator coordinator: any UIViewControllerTransitionCoordinator) {
            coordinator.animate(alongsideTransition: nil) { [weak self, weak playerViewController] context in
                guard !context.isCancelled, let self, let playerViewController, !self.pictureInPicture else { return }
                self.didClose(playerViewController)
            }
        }

        #if os(iOS)
        func playerViewControllerWillStartPictureInPicture(_ playerViewController: AVPlayerViewController) {
            pictureInPicture = true
        }

        func playerViewController(_ playerViewController: AVPlayerViewController,
                                  restoreUserInterfaceForPictureInPictureStopWithCompletionHandler completion: @escaping (Bool) -> Void) {
            if playerViewController.presentingViewController != nil {
                completion(true)
            } else if viewIfLoaded?.window != nil {
                present(playerViewController, animated: true) { completion(true) }
            } else {
                completion(false)
            }
        }

        func playerViewControllerDidStopPictureInPicture(_ playerViewController: AVPlayerViewController) {
            pictureInPicture = false
            if playerViewController.presentingViewController == nil { didClose(playerViewController) }
        }

        func playerViewController(_ playerViewController: AVPlayerViewController, failedToStartPictureInPictureWithError error: any Error) {
            pictureInPicture = false
        }
        #endif
    }
}
#endif

struct NativePlayer: UIViewControllerRepresentable {
    @ObservedObject var playback: PlaybackController
    var onOptions: (() -> Void)? = nil
    final class Coordinator: UIViewController {
        private weak var videoPlayback: PlaybackController?
        private var appeared = false

        func display(_ playback: PlaybackController) {
            guard videoPlayback !== playback else { return }
            videoPlayback = playback
            if appeared { playback.videoPresentationDidAppear() }
        }

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            appeared = true
            videoPlayback?.videoPresentationDidAppear()
        }

        override func viewWillDisappear(_ animated: Bool) {
            super.viewWillDisappear(animated)
            appeared = false
        }

        var segment: MediaSkipSegment?
        weak var playback: PlaybackController?
        #if os(tvOS)
        weak var metadataItem: AVPlayerItem?
        var menuSegments: [MediaSkipSegment]?
        #endif
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIViewController(context: Context) -> AVPlayerViewController {
        let controller = AVPlayerViewController()
        controller.player = playback.player
        let lifecycle = context.coordinator
        lifecycle.display(playback)
        controller.addChild(lifecycle)
        lifecycle.view.frame = .zero
        lifecycle.view.isUserInteractionEnabled = false
        controller.view.addSubview(lifecycle.view)
        lifecycle.didMove(toParent: controller)
        controller.showsPlaybackControls = playback.roomControlID == nil
        #if os(tvOS)
        controller.appliesPreferredDisplayCriteriaAutomatically = true
        controller.view.backgroundColor = BluefinStyle.uiColor(BluefinStyle.navy)
        controller.view.tintColor = BluefinStyle.uiColor(BluefinStyle.periwinkle)
        controller.transportBarIncludesTitleView = true
        #endif
        #if os(iOS)
        controller.allowsPictureInPicturePlayback = true
        controller.canStartPictureInPictureAutomaticallyFromInline = true
        #endif
        return controller
    }
    func updateUIViewController(_ controller: AVPlayerViewController, context: Context) {
        if controller.player !== playback.player {
            controller.player = playback.player
            context.coordinator.display(playback)
        }
        controller.showsPlaybackControls = playback.roomControlID == nil
        #if os(tvOS)
        if let item = playback.player.currentItem, context.coordinator.metadataItem !== item {
            context.coordinator.metadataItem = item
            let title = AVMutableMetadataItem()
            title.identifier = .commonIdentifierTitle
            title.value = playback.item.displayTitle as NSString
            let description = AVMutableMetadataItem()
            description.identifier = .commonIdentifierDescription
            description.value = playback.item.displaySubtitle as NSString
            item.externalMetadata = [title, description]
        }
        let segments = playback.roomControlID == nil ? playback.skipSegments : []
        if context.coordinator.menuSegments != segments || context.coordinator.playback !== playback {
            context.coordinator.menuSegments = segments
            var items: [UIMenuElement] = []
            if let menu = segmentMenu(segments, playback: playback) { items.append(menu) }
            if let onOptions {
                items.append(UIAction(title: "Video options", image: UIImage(systemName: "slider.horizontal.3")) { _ in onOptions() })
            }
            controller.transportBarCustomMenuItems = items
        }
        let segment = playback.roomControlID == nil ? playback.activeSkipSegment : nil
        guard context.coordinator.segment != segment || context.coordinator.playback !== playback else { return }
        context.coordinator.segment = segment
        context.coordinator.playback = playback
        if let segment, let kind = segment.kind {
            controller.contextualActions = [UIAction(title: kind.title) { [weak playback] _ in
                playback?.skip(segment)
            }]
        } else {
            controller.contextualActions = []
        }
        #endif
    }
}

struct PlaybackScreen: View {
    @ObservedObject var playback: PlaybackController
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.dismiss) private var dismiss
    @State private var optionsVisible = false
    var body: some View {
        ZStack {
            NativePlayer(playback: playback, onOptions: { optionsVisible = true }).ignoresSafeArea()
            if playback.roomControlID != nil {
                VStack { Spacer(); NativeRoomPlayerControls(playback: playback) }
            }
            if let failure = playback.failure {
                VStack(spacing: 20) {
                    Text("Playback interrupted").font(.title2.bold())
                    Text(failure).multilineTextAlignment(.center)
                    Button("Close player") { dismiss() }.bluefinActionStyle(primary: true)
                }.padding(32).modifier(BluefinGlassSurface(cornerRadius: 20)).padding()
            }
        }
        .sheet(isPresented: $optionsVisible) {
            NavigationView {
                VideoOptionsView(chapters: playback.item.Chapters ?? [], source: playback.source,
                    selection: playback.videoSelection, isRenegotiating: store.startingPlayback || store.preview,
                    supportedRates: playback.supportedPresentationRates, presentationRate: playback.presentationRate,
                    nextEpisodeTitle: nil, onSeek: { playback.seek(seconds: $0); optionsVisible = false },
                    onRenegotiate: { selection in playback.onVideoOptions?(selection); optionsVisible = false },
                    onPresentationRate: { playback.setPresentationRate($0) }, onNextEpisode: {},
                    assistanceItem: playback.item, assistanceContext: playback.assistanceContext(in: store),
                    watchedPlayback: playback.watchedPlayback)
                .toolbar { ToolbarItem(placement: .primaryAction) { Button("Done") { optionsVisible = false } } }
            }.navigationViewStyle(.stack)
        }
        .alert("Watch progress", isPresented: Binding(get: { playback.reportingFailure != nil }, set: { if !$0 { playback.reportingFailure = nil } })) {
            Button("OK") { playback.reportingFailure = nil }
        } message: { Text(playback.reportingFailure ?? "") }
    }
}
