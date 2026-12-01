import Foundation
import Combine
import SwiftUI

@MainActor final class NativeRoomStoreHost: NativeRoomHost {
    private weak var store: LibraryStore?
    private var subscriptions: Set<AnyCancellable> = []
    var accountChanged: ((NativeRoomAccount?) -> Void)?
    var playerChanged: ((NativeRoomPlayer?) -> Void)?
    var account: NativeRoomAccount? {
        guard let store else { return nil }
        return snapshot(store, session: store.session, preview: store.preview, signingOut: store.signingOut)
    }
    var player: NativeRoomPlayer? { store?.playback }
    func owns(_ store: LibraryStore) -> Bool { self.store === store }

    init(_ store: LibraryStore) {
        self.store = store
        store.$playback.sink { [weak self] player in self?.playerChanged?(player) }.store(in: &subscriptions)
        store.$session.sink { [weak self, weak store] session in
            guard let self, let store else { return }
            self.accountChanged?(self.snapshot(store, session: session, preview: store.preview, signingOut: store.signingOut))
        }.store(in: &subscriptions)
        store.$signingOut.sink { [weak self, weak store] signingOut in
            guard let self, let store else { return }
            self.accountChanged?(self.snapshot(store, session: store.session, preview: store.preview, signingOut: signingOut))
        }.store(in: &subscriptions)
        store.$preview.sink { [weak self, weak store] preview in
            guard let self, let store else { return }
            self.accountChanged?(self.snapshot(store, session: store.session, preview: preview, signingOut: store.signingOut))
        }.store(in: &subscriptions)
    }

    private func snapshot(_ store: LibraryStore, session: AccountSession?, preview: Bool, signingOut: Bool) -> NativeRoomAccount? {
        guard let session, !preview, !signingOut else { return nil }
        return NativeRoomAccount(session: session, context: store.accountContext)
    }
    func resolve(_ id: UUID) async throws -> MediaItem {
        guard let store else { throw CancellationError() }
        return try await store.detail(MediaItem(Id: id.uuidString.lowercased()))
    }
    func play(_ item: MediaItem, at ticks: UInt64, options: VideoOptionSelection?, claim: NativeRoomPlaybackClaim) async throws {
        guard let store, let before = account, ticks <= UInt64(Int64.max) else { throw CancellationError() }
        let previous = store.playback?.id
        try await store.drainRoomPlayback()
        guard before.matches(account) else { throw CancellationError() }
        await NativeRoomLoadScope.$claim.withValue(claim) {
            await store.play(item, fromBeginning: true, startAtTicks: Int64(ticks), videoOptions: options)
        }
        guard before.matches(account) else { throw CancellationError() }
        guard let player = store.playback, player.id != previous, NativeRoomID.parse(player.item.Id) == NativeRoomID.parse(item.Id) else {
            throw BluefinError.message(store.error ?? "The room's title could not be opened with this account.")
        }
    }
    func stop(_ player: NativeRoomPlayer) {
        if store?.playback?.id == player.id { store?.dismissPlayback() }
        else { player.stopRoomPlayer() }
    }
    func showFailure(_ message: String) { store?.error = message }
}

@MainActor final class NativeRoomSession: ObservableObject {
    @Published private(set) var rooms: [NativeRoomInfo] = []
    @Published private(set) var timeline: NativeRoomTimeline?
    @Published private(set) var busy = false
    @Published private(set) var finishing = false
    @Published private(set) var listening = false
    @Published var failure: String?
    var joined: Bool { membership != nil }
    var working: Bool { busy || finishing }
    var groupID: UUID? { membership?.group }
    var playback: PlaybackController? { ownedPlayer as? PlaybackController }

    func assistanceContext(for player: NativeRoomPlayer) -> UUID? {
        guard let member = membership, current(member), ownedPlayer?.id == player.id else { return nil }
        return member.account.context
    }

    func assistanceStore(for player: NativeRoomPlayer) -> LibraryStore? {
        guard assistanceContext(for: player) != nil, let store = musicStore,
              let currentHost = host as? NativeRoomStoreHost, currentHost.owns(store) else { return nil }
        return store
    }

    private struct Membership {
        let group: UUID
        let epoch: UUID
        let account: NativeRoomAccount
        let lease: NativeSharingGate.Lease
    }
    private final class Load {
        let id = UUID()
        let membership: Membership
        let occurrence: NativeRoomItem
        let hostID: ObjectIdentifier
        var candidate: NativeRoomPlayer?
        init(membership: Membership, occurrence: NativeRoomItem, host: NativeRoomHost) {
            self.membership = membership; self.occurrence = occurrence; hostID = ObjectIdentifier(host)
        }
    }
    private struct Clock {
        let sent: UInt64
        let received: UInt64
        let serverReceived: Int64
        let serverSent: Int64
    }

    private let api: NativeRoomAPI
    private let gate: NativeSharingGate
    private let serial = NativeRoomSerial()
    private let now: () -> UInt64
    private let automaticPolling: Bool
    private var host: NativeRoomHost?
    private var account: NativeRoomAccount?
    private var epoch = UUID()
    private var membership: Membership?
    private var pendingLease: NativeSharingGate.Lease?
    private var ownedPlayer: NativeRoomPlayer?
    private var load: Load?
    private var occurrence: NativeRoomItem?
    private var authorizedItem: MediaItem?
    private var occurrencePlaybackID: UUID?
    private weak var musicStore: LibraryStore?
    private var musicMetadata: [UUID: MediaItem] = [:]
    private var metadataRevision: UUID?
    private var metadataWork: Task<Void, Never>?
    private var clock: Clock?
    private var reportedWaiting: String?
    private var reportedBuffering = false
    private var poll: Task<Void, Never>?
    private var watchdog: Task<Void, Never>?
    private var retirement: Task<Void, Never>?
    private var retirementID: UUID?
    private var lastProgress: UInt64 = 0
    private var delay: UInt64 = 400_000_000

    init(api: NativeRoomAPI? = nil, gate: NativeSharingGate, now: @escaping () -> UInt64 = NativeRoomTime.monotonic, automaticPolling: Bool = true) {
        self.api = api ?? .live; self.gate = gate; self.now = now; self.automaticPolling = automaticPolling
    }

    func connect(to store: LibraryStore) {
        if let current = host as? NativeRoomStoreHost, current.owns(store) { connectionChanged(current.account); return }
        attach(NativeRoomStoreHost(store))
        musicStore = store; store.roomMusic = self
    }
    func attach(_ next: NativeRoomHost) {
        if host !== next {
            _ = retire()
            musicStore?.roomMusic = nil; musicStore = nil
            host?.accountChanged = nil
            if let old = host, let pending = load, pending.hostID == ObjectIdentifier(old) {
                // A detached old store may still publish its authorized candidate.
                old.playerChanged = { player in
                    if let player, player.id == pending.candidate?.id { player.stopRoomPlayer() }
                }
            } else { host?.playerChanged = nil }
            host = next
            next.accountChanged = { [weak self] value in self?.connectionChanged(value) }
            next.playerChanged = { [weak self] value in self?.playerChanged(value) }
        }
        connectionChanged(next.account)
    }
    func disconnect() { connectionChanged(nil) }
    private func connectionChanged(_ next: NativeRoomAccount?) {
        if let account, account.matches(next) { return }
        if account == nil, next == nil { return }
        _ = retire()
        account = next; rooms = []; failure = nil
    }
    private func current(_ member: Membership) -> Bool {
        membership?.epoch == member.epoch && epoch == member.epoch && member.account.matches(host?.account)
    }
    private func current(_ captured: NativeRoomAccount, _ generation: UUID) -> Bool {
        epoch == generation && captured.matches(account) && captured.matches(host?.account)
    }

    func refreshRooms() async {
        guard !working, let captured = account, captured.matches(host?.account) else { return }
        let generation = epoch
        busy = true
        defer { if epoch == generation { busy = false } }
        do {
            try await serial.run { [self] in
                guard current(captured, generation) else { throw CancellationError() }
                let result = try await api.list(captured.session)
                guard current(captured, generation) else { throw CancellationError() }
                rooms = result; failure = nil
            }
        } catch is CancellationError {} catch { if epoch == generation { failure = error.localizedDescription } }
    }

    func create(name: String, item: MediaItem) async {
        if item.Type == "Audio" { await createMusic(name: name, tracks: [item], index: 0); return }
        guard NativeRoomID.playable(item), let id = NativeRoomID.parse(item.Id) else {
            failure = "Choose a movie or episode from this library."; return
        }
        let player = host?.player
        let position = player.flatMap { $0.roomItemID == id ? $0.roomObservation.positionTicks : nil } ?? UInt64(max(0, item.resumeTicks))
        await enter(.create(name: name, item: id, positionTicks: position))
    }
    func join(_ group: UUID) async { await enter(.join(group)) }

    func ownsMusic(_ store: LibraryStore) -> Bool {
        guard musicStore === store, listening, let member = membership else { return false }
        return current(member)
    }

    func createMusic(name: String, tracks: [MediaItem], index: Int) async {
        guard !tracks.isEmpty, tracks.count <= 500, tracks.indices.contains(index),
              tracks.allSatisfy({ $0.Type == "Audio" && NativeRoomID.playable($0) }) else {
            failure = "Choose up to 500 library tracks for this listening room."; return
        }
        let ids = tracks.compactMap { NativeRoomID.parse($0.Id) }
        let player = host?.player
        let position = player.flatMap { $0.roomItemID == ids[index] ? $0.roomObservation.positionTicks : nil } ?? 0
        for (id, item) in zip(ids, tracks) { musicMetadata[id] = item }
        await enter(.createQueue(name: name, items: ids, index: index, positionTicks: position))
    }

    /// Capture queue identity before creating a task. Delayed UI/remote work may
    /// not borrow a later membership or playback turn.
    @discardableResult func performMusic(_ command: NativeRoomQueueCommand) -> Task<Void, Never> {
        guard !working, listening, let member = membership, current(member),
              let queue = timeline?.queue else { return Task {} }
        busy = true; failure = nil
        return Task { [weak self] in
            guard let self else { return }
            defer { if self.current(member) { self.busy = false } }
            do {
                try await self.serial.run {
                    guard self.current(member) else { throw CancellationError() }
                    if case .resume = command { try self.ownedPlayer?.allowRoomResume(member.lease.id) }
                    try await self.api.control(member.account.session, .queueControl(member.group, queue.expected, command))
                    guard self.current(member) else { throw CancellationError() }
                    try await self.follow(member)
                }
            } catch is CancellationError {
            } catch {
                guard self.current(member) else { return }
                self.failure = error.localizedDescription
                // A simultaneous member edit is a refresh, not a new local queue.
                await self.refreshNow()
            }
        }
    }

    func playMusic(_ tracks: [MediaItem], at index: Int, shuffled: Bool, repeatMode: String? = nil) -> Task<Void, Never> {
        guard !tracks.isEmpty, tracks.count <= 500, tracks.indices.contains(index),
              tracks.allSatisfy({ $0.Type == "Audio" && NativeRoomID.playable($0) }),
              let member = membership, current(member), let snapshot = timeline?.queue else {
            failure = "This listening room needs playable library tracks."; return Task {}
        }
        let ids = tracks.compactMap { NativeRoomID.parse($0.Id) }
        for (id, item) in zip(ids, tracks) { musicMetadata[id] = item }
        let existing = snapshot.playlist.map(\.itemID) == ids && !shuffled && repeatMode == nil
        let repeatSetting = repeatMode.map { $0 == "one" ? NativeRoomRepeat.one : $0 == "all" ? .all : .off } ?? snapshot.repeatMode
        let operation: NativeRoomQueueCommand = existing ? .select(snapshot.playlist[index].playlistItemID)
            : .replace(ids, index, 0, repeatSetting, shuffled ? .shuffle : .sorted)
        return performMusic(operation)
    }
    func skipMusic(_ delta: Int) -> Task<Void, Never> {
        if delta < 0, let player = ownedPlayer, player.roomObservation.positionTicks > 30_000_000 {
            return performMusic(.seek(0))
        }
        return performMusic(delta < 0 ? .previous : .next)
    }
    func enqueueMusic(_ tracks: [MediaItem], next: Bool) {
        guard !tracks.isEmpty, tracks.count <= 500,
              tracks.allSatisfy({ $0.Type == "Audio" && NativeRoomID.playable($0) }) else {
            failure = "Only playable library tracks can enter this listening queue."; return
        }
        let ids = tracks.compactMap { NativeRoomID.parse($0.Id) }
        for (id, item) in zip(ids, tracks) { musicMetadata[id] = item }
        performMusic(.enqueue(ids, next))
    }
    func removeMusic(at offsets: IndexSet) {
        guard let queue = timeline?.queue, offsets.allSatisfy({ queue.playlist.indices.contains($0) }) else { return }
        let ids = offsets.map { queue.playlist[$0].playlistItemID }
        if !ids.isEmpty { performMusic(.remove(ids)) }
    }
    func moveMusic(from source: IndexSet, to destination: Int) {
        guard !working, let member = membership, current(member), let queue = timeline?.queue,
              source.allSatisfy({ queue.playlist.indices.contains($0) }),
              (0...queue.playlist.count).contains(destination) else { return }
        var desired = queue.playlist.map(\.playlistItemID)
        desired.move(fromOffsets: source, toOffset: destination)
        if !source.isEmpty { performMusic(.reorder(desired)) }
    }

    private func projectMusic(_ queue: NativeRoomQueue, member: Membership) {
        guard current(member), listening else { return }
        musicStore?.projectRoomMusic(queue, metadata: musicMetadata, owner: self)
        guard metadataRevision != queue.revision, let host else { return }
        metadataRevision = queue.revision
        metadataWork?.cancel()
        metadataWork = Task { [weak self] in
            var seen = Set<UUID>()
            for entry in queue.playlist where seen.insert(entry.itemID).inserted {
                guard let self, !Task.isCancelled, self.current(member), self.metadataRevision == queue.revision else { return }
                if self.musicMetadata[entry.itemID] != nil { continue }
                do {
                    let item = try await host.resolve(entry.itemID)
                    guard !Task.isCancelled, self.current(member), self.metadataRevision == queue.revision,
                          NativeRoomID.parse(item.Id) == entry.itemID else { return }
                    self.musicMetadata[entry.itemID] = item
                    self.musicStore?.projectRoomMusic(queue, metadata: self.musicMetadata, owner: self)
                } catch is CancellationError { return }
                catch {
                    guard self.current(member) else { return }
                    self.failure = "Some queue details could not load. Playback still requires this account's authorization."
                }
            }
        }
    }

    private func enter(_ request: NativeRoomRequest) async {
        guard !working, membership == nil, let captured = account, captured.matches(host?.account) else { return }
        let generation = epoch
        let lease: NativeSharingGate.Lease
        do { lease = try gate.acquire(.room) } catch { failure = error.localizedDescription; return }
        pendingLease = lease; busy = true; failure = nil
        do {
            try await serial.run { [self] in
                guard current(captured, generation) else { throw CancellationError() }
                // Drain any prior server-side membership before a fresh admission.
                if let old = try await api.current(captured.session) {
                    guard current(captured, generation) else { throw CancellationError() }
                    try await api.control(captured.session, .leave(old.groupID))
                }
                guard current(captured, generation) else { throw CancellationError() }
                do {
                    let reply = try await api.enter(captured.session, request)
                    guard current(captured, generation) else {
                        try? await api.control(captured.session, .leave(reply.groupID))
                        throw CancellationError()
                    }
                    guard reply.groupID != NativeRoomID.zero else { throw BluefinError.message("Room admission was not confirmed.") }
                    // An empty room must not leave unrelated local content playing.
                    if let previous = host?.player { host?.stop(previous) }
                    let member = Membership(group: reply.groupID, epoch: generation, account: captured, lease: lease)
                    membership = member; pendingLease = nil; timeline = reply
                    clock = nil; occurrence = nil; authorizedItem = nil
                    reportedWaiting = nil; reportedBuffering = false
                    lastProgress = now()
                    startFollowing(member)
                } catch {
                    // A failed create can already have joined before queue admission fails.
                    // This executes before another admission can pass the same serial owner.
                    if let stranded = try? await api.current(captured.session) {
                        try? await api.control(captured.session, .leave(stranded.groupID))
                    }
                    throw error
                }
            }
        } catch is CancellationError {
        } catch {
            if epoch == generation { failure = error.localizedDescription }
        }
        if epoch == generation {
            busy = false
            if membership == nil { pendingLease = nil; gate.release(lease) }
        }
    }

    private func playerChanged(_ player: NativeRoomPlayer?) {
        // @Published passes its new value before LibraryStore.playback is assigned.
        if let load, let host, load.hostID == ObjectIdentifier(host),
           let player, player.id == load.candidate?.id {
            if current(load.membership) { ownedPlayer = player }
            else { player.stopRoomPlayer() }
            return
        }
        guard let member = membership, load == nil, player?.id != ownedPlayer?.id else { return }
        ownedPlayer?.stopRoomPlayer()
        // Do not mutate the Published property recursively from its willSet callback.
        Task { [weak self] in
            guard let self, self.current(member) else { return }
            _ = self.retire("Watch together stopped because the player changed.")
        }
    }

    func control(_ command: NativeRoomControl) async {
        guard !working, let member = membership, current(member) else { return }
        if listening {
            let operation: NativeRoomQueueCommand
            switch command {
            case .pause: operation = .pause
            case .resume: operation = .resume
            case let .seek(ticks): operation = .seek(ticks)
            case .next: operation = .next
            case .previous:
                await skipMusic(-1).value; return
            }
            await performMusic(operation).value; return
        }
        let request: NativeRoomRequest
        switch command {
        case .pause: request = .pause(member.group)
        case .resume: request = .resume(member.group)
        case let .seek(ticks): request = .seek(member.group, ticks)
        case .next, .previous: return
        }
        busy = true
        defer { if current(member) { busy = false } }
        do {
            try await serial.run { [self] in
                guard current(member) else { throw CancellationError() }
                if case .resume = command { try ownedPlayer?.allowRoomResume(member.lease.id) }
                try await api.control(member.account.session, request)
                guard current(member) else { throw CancellationError() }
                try await follow(member)
            }
        } catch is CancellationError {} catch { if current(member) { _ = retire(error.localizedDescription) } }
    }

    func changeVideoOptions(_ selection: VideoOptionSelection) async {
        guard !working, let member = membership, current(member), let item = authorizedItem,
              let occurrence, let player = ownedPlayer else { return }
        busy = true
        defer { if current(member) { busy = false } }
        let ticks = player.roomObservation.positionTicks
        do {
            try await serial.run { [self] in
                guard current(member) else { throw CancellationError() }
                try await loadPlayer(item, occurrence: occurrence, ticks: ticks, options: selection, member: member)
                guard current(member) else { throw CancellationError() }
                try await follow(member)
            }
        } catch is CancellationError {} catch { if current(member) { _ = retire(error.localizedDescription) } }
    }

    func refreshNow() async {
        guard let member = membership, current(member) else { return }
        do {
            try await serial.run { [self] in
                guard current(member) else { throw CancellationError() }
                try await follow(member)
                guard current(member) else { throw CancellationError() }
                lastProgress = now()
            }
        } catch is CancellationError {} catch { if current(member) { _ = retire(error.localizedDescription) } }
    }

    private func startFollowing(_ member: Membership) {
        guard automaticPolling else { return }
        poll?.cancel(); watchdog?.cancel()
        poll = Task { [weak self] in
            while let self, self.current(member), !Task.isCancelled {
                await self.refreshNow()
                guard self.current(member), !Task.isCancelled else { return }
                do { try await Task.sleep(nanoseconds: self.delay) } catch { return }
            }
        }
        watchdog = Task { [weak self] in
            while !Task.isCancelled {
                do { try await Task.sleep(nanoseconds: 1_000_000_000) } catch { return }
                guard let self, self.current(member) else { return }
                if self.now() >= self.lastProgress, self.now() - self.lastProgress > 7_000 {
                    _ = self.retire("Watch together stopped because the room connection stopped responding.")
                    return
                }
            }
        }
    }

    private func follow(_ member: Membership) async throws {
        guard current(member), let host else { throw CancellationError() }
        if clock == nil || now() < clock!.received || now() - clock!.received > 8_000 {
            let sent = now()
            let response = try await api.clock(member.account.session)
            let received = now()
            guard current(member) else { throw CancellationError() }
            clock = Clock(sent: sent, received: received, serverReceived: try NativeRoomTime.milliseconds(response.received),
                          serverSent: try NativeRoomTime.milliseconds(response.sent))
        }
        let latest = try await api.current(member.account.session)
        guard current(member) else { throw CancellationError() }
        guard let latest, latest.groupID == member.group else { throw BluefinError.message("This account is no longer in the room.") }
        timeline = latest; delay = 400_000_000
        if listening, let queue = latest.queue { projectMusic(queue, member: member) }
        guard let next = latest.item else {
            let old = ownedPlayer; ownedPlayer = nil; occurrence = nil; authorizedItem = nil; occurrencePlaybackID = nil
            if let old { host.stop(old) }
            return
        }
        guard next.itemID != NativeRoomID.zero, next.playlistItemID != NativeRoomID.zero, latest.positionTicks <= UInt64(Int64.max) else {
            throw BluefinError.message("The room returned an invalid title or position.")
        }
        if occurrence != next || listening && occurrencePlaybackID != latest.queue?.playbackID {
            let item = try await host.resolve(next.itemID)
            guard current(member) else { throw CancellationError() }
            guard NativeRoomID.parse(item.Id) == next.itemID, NativeRoomID.playable(item) else {
                throw BluefinError.message("This room needs a movie, episode or library track that this account can play.")
            }
            listening = item.Type == "Audio"
            if listening {
                guard let queue = latest.queue, queue.version == 1 else {
                    throw BluefinError.message("This server does not support listening queues.")
                }
                musicMetadata[next.itemID] = item
                projectMusic(queue, member: member)
            } else { musicStore?.finishRoomMusic(owner: self) }
            try await loadPlayer(item, occurrence: next, ticks: latest.positionTicks, options: nil, member: member,
                                 playbackID: listening ? latest.queue?.playbackID : nil)
            return // Re-read Current after asynchronous authorization and native preparation.
        }
        guard let player = ownedPlayer, host.player?.id == player.id, player.roomItemID == next.itemID else {
            throw BluefinError.message("The room player changed.")
        }
        if let failure = player.roomObservation.failure { throw BluefinError.message(failure) }
        guard !player.roomObservation.stopped else { throw BluefinError.message("The room player stopped.") }
        if listening, player.roomObservation.ended, let queue = latest.queue {
            guard queue.playbackID == occurrencePlaybackID else { throw CancellationError() }
            if latest.state == .playing {
                do {
                    try await api.control(member.account.session, .queueControl(member.group, queue.expected, .ended))
                } catch {
                    // Another participant can consume the same turn first. Read
                    // its result; never replay this end against a new turn.
                    guard current(member), let after = try await api.current(member.account.session),
                          after.groupID == member.group else { throw error }
                    if after.queue?.playbackID == queue.playbackID,
                       after.queue?.revision == queue.revision, after.state == .playing { throw error }
                    timeline = after
                }
            }
            return
        }
        let target = try await project(latest, player: player, member: member)
        guard current(member), host.player?.id == player.id else { throw CancellationError() }
        try await player.applyRoom(target, token: member.lease.id)
        guard current(member), host.player?.id == player.id else { throw CancellationError() }
        let reportTarget = try await project(latest, player: player, member: member)
        guard current(member), host.player?.id == player.id else { throw CancellationError() }
        let prepared = player.roomObservation
        let difference = prepared.positionTicks > reportTarget.positionTicks ? prepared.positionTicks - reportTarget.positionTicks : reportTarget.positionTicks - prepared.positionTicks
        let ready = prepared.ready && !reportTarget.seek && difference < 4_500_000
        try player.setRoomPlaying(latest.state != .idle && !reportTarget.paused && ready, token: member.lease.id)
        if latest.state == .idle { return }
        let observed = player.roomObservation
        let waiting = next.playlistItemID.uuidString + "/" + latest.anchorTime + "/" + String(latest.positionTicks)
        if latest.state != .waiting { reportedWaiting = nil }
        let when = NativeRoomTime.timestamp(reportTarget.serverNowMs)
        if ready && ((latest.state == .waiting && reportedWaiting != waiting) || reportedBuffering) {
            let admitted = try await reportRoom(.ready(observed.positionTicks, when, observed.playing),
                                 legacy: .ready(member.group, next.playlistItemID, observed.positionTicks, when, observed.playing),
                                 timeline: latest, member: member)
            guard current(member) else { throw CancellationError() }
            if admitted { reportedWaiting = waiting; reportedBuffering = false }
        } else if !ready && !reportedBuffering && !reportTarget.paused {
            let admitted = try await reportRoom(.buffering(observed.positionTicks, when, observed.playing),
                                 legacy: .buffering(member.group, next.playlistItemID, observed.positionTicks, when, observed.playing),
                                 timeline: latest, member: member)
            guard current(member) else { throw CancellationError() }
            if admitted { reportedBuffering = true }
        }
        if latest.state == .playing, reportTarget.paused {
            let remaining = try NativeRoomTime.milliseconds(latest.anchorTime) - reportTarget.serverNowMs
            delay = UInt64(max(30, min(400, remaining))) * 1_000_000
        }
    }

    private func reportRoom(_ command: NativeRoomQueueCommand, legacy: NativeRoomRequest,
                            timeline observed: NativeRoomTimeline, member: Membership) async throws -> Bool {
        guard listening, let queue = observed.queue else {
            try await api.control(member.account.session, legacy); return true
        }
        do {
            try await api.control(member.account.session, .queueControl(member.group, queue.expected, command))
            return true
        }
        catch {
            guard current(member), let fresh = try await api.current(member.account.session),
                  fresh.groupID == member.group, fresh.queue?.expected != queue.expected else { throw error }
            timeline = fresh // A newer turn will be followed; this old report never mutates it.
            return false
        }
    }

    private func project(_ timeline: NativeRoomTimeline, player: NativeRoomPlayer, member: Membership) async throws -> NativeRoomTarget {
        guard current(member), let clock else { throw CancellationError() }
        // Native admission can queue even this pure operation. Never use an old
        // localNow as though it described the time when the response arrived.
        for _ in 0..<3 {
            let sampled = now()
            let result = try await api.project(NativeRoomProjection(
                localSent: clock.sent, localReceived: clock.received, serverReceived: clock.serverReceived, serverSent: clock.serverSent,
                localNow: sampled, anchorMs: try NativeRoomTime.milliseconds(timeline.anchorTime),
                positionTicks: timeline.positionTicks, playerTicks: player.roomObservation.positionTicks, playing: timeline.state == .playing))
            guard current(member) else { throw CancellationError() }
            let received = now()
            if received >= sampled, received - sampled <= 100 { return result }
        }
        throw BluefinError.message("The room clock response was delayed. Rejoin to synchronize playback.")
    }

    private func loadPlayer(_ item: MediaItem, occurrence next: NativeRoomItem, ticks: UInt64,
                            options: VideoOptionSelection?, member: Membership, playbackID: UUID? = nil) async throws {
        guard current(member), let host else { throw CancellationError() }
        let ticket = Load(membership: member, occurrence: next, host: host)
        load = ticket
        defer { if load?.id == ticket.id { load = nil } }
        do {
            let claim = NativeRoomPlaybackClaim(validate: { [weak self] candidate in
                guard let self, self.current(member), self.host === host,
                      self.load?.id == ticket.id, NativeRoomID.parse(candidate.Id) == next.itemID else { throw CancellationError() }
            }, capture: { [weak self] player in
                guard let self, self.current(member), self.host === host, self.load?.id == ticket.id, ticket.candidate == nil,
                      player.roomItemID == next.itemID else { throw CancellationError() }
                let playerID = player.id
                try player.claimRoom(member.lease.id) { [weak self] command in
                    Task {
                        guard let self, self.current(member), self.occurrence == next,
                              self.occurrencePlaybackID == playbackID, self.ownedPlayer?.id == playerID else { return }
                        await self.control(command)
                    }
                }
                ticket.candidate = player
                self.ownedPlayer = player
            })
            try await host.play(item, at: ticks, options: options, claim: claim)
            guard current(member) else {
                if let candidate = ticket.candidate { host.stop(candidate) }
                throw CancellationError()
            }
            guard let player = ownedPlayer, host.player?.id == player.id, player.roomItemID == next.itemID else {
                throw BluefinError.message("The authorized room player was not attached.")
            }
            occurrence = next; authorizedItem = item; occurrencePlaybackID = playbackID
            reportedWaiting = nil; reportedBuffering = false
        } catch {
            if let candidate = ticket.candidate { host.stop(candidate) }
            throw error
        }
    }

    func leave() async { await retire()?.value }

    @discardableResult private func retire(_ reason: String? = nil) -> Task<Void, Never>? {
        let old = membership
        let lease = old?.lease ?? pendingLease
        epoch = UUID(); membership = nil; pendingLease = nil
        poll?.cancel(); poll = nil; watchdog?.cancel(); watchdog = nil
        metadataWork?.cancel(); metadataWork = nil; metadataRevision = nil
        let player = ownedPlayer; ownedPlayer = nil
        timeline = nil; occurrence = nil; authorizedItem = nil; occurrencePlaybackID = nil; clock = nil
        listening = false
        busy = false
        if let player {
            player.releaseRoom(lease?.id ?? UUID())
            host?.stop(player)
        }
        musicStore?.finishRoomMusic(owner: self)
        musicMetadata = [:]
        if let reason { failure = reason; (host as? NativeRoomStoreHost)?.showFailure(reason) }
        guard let lease else { return retirement }
        finishing = true
        let id = UUID(); retirementID = id
        let task = Task { [self] in
            do {
                try await serial.run { [self] in
                    if let old { try await api.control(old.account.session, .leave(old.group)) }
                }
            } catch { if retirementID == id && failure == nil { failure = "Playback stopped, but leaving the room could not be confirmed." } }
            gate.release(lease)
            if retirementID == id { finishing = false; retirement = nil; retirementID = nil }
        }
        retirement = task
        return task
    }
}
