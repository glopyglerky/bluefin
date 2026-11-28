import Foundation
import Combine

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
    @Published var failure: String?
    var joined: Bool { membership != nil }
    var working: Bool { busy || finishing }
    var groupID: UUID? { membership?.group }
    var playback: PlaybackController? { ownedPlayer as? PlaybackController }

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
    }
    func attach(_ next: NativeRoomHost) {
        if host !== next {
            _ = retire()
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
        guard NativeRoomID.playable(item), let id = NativeRoomID.parse(item.Id) else {
            failure = "Choose a movie or episode from this library."; return
        }
        let player = host?.player
        let position = player.flatMap { $0.roomItemID == id ? $0.roomObservation.positionTicks : nil } ?? UInt64(max(0, item.resumeTicks))
        await enter(.create(name: name, item: id, positionTicks: position))
    }
    func join(_ group: UUID) async { await enter(.join(group)) }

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
        let request: NativeRoomRequest
        switch command {
        case .pause: request = .pause(member.group)
        case .resume: request = .resume(member.group)
        case let .seek(ticks): request = .seek(member.group, ticks)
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
        guard let next = latest.item else {
            let old = ownedPlayer; ownedPlayer = nil; occurrence = nil; authorizedItem = nil
            if let old { host.stop(old) }
            return
        }
        guard next.itemID != NativeRoomID.zero, next.playlistItemID != NativeRoomID.zero, latest.positionTicks <= UInt64(Int64.max) else {
            throw BluefinError.message("The room returned an invalid title or position.")
        }
        if occurrence != next {
            let item = try await host.resolve(next.itemID)
            guard current(member) else { throw CancellationError() }
            guard NativeRoomID.parse(item.Id) == next.itemID, NativeRoomID.playable(item) else {
                throw BluefinError.message("This room needs a movie or episode that your library account can play.")
            }
            try await loadPlayer(item, occurrence: next, ticks: latest.positionTicks, options: nil, member: member)
            return // Re-read Current after asynchronous authorization and native preparation.
        }
        guard let player = ownedPlayer, host.player?.id == player.id, player.roomItemID == next.itemID else {
            throw BluefinError.message("The room player changed.")
        }
        if let failure = player.roomObservation.failure { throw BluefinError.message(failure) }
        guard !player.roomObservation.stopped else { throw BluefinError.message("The room player stopped.") }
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
            try await api.control(member.account.session, .ready(member.group, next.playlistItemID, observed.positionTicks, when, observed.playing))
            guard current(member) else { throw CancellationError() }
            reportedWaiting = waiting; reportedBuffering = false
        } else if !ready && !reportedBuffering && !reportTarget.paused {
            try await api.control(member.account.session, .buffering(member.group, next.playlistItemID, observed.positionTicks, when, observed.playing))
            guard current(member) else { throw CancellationError() }
            reportedBuffering = true
        }
        if latest.state == .playing, reportTarget.paused {
            let remaining = try NativeRoomTime.milliseconds(latest.anchorTime) - reportTarget.serverNowMs
            delay = UInt64(max(30, min(400, remaining))) * 1_000_000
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
                            options: VideoOptionSelection?, member: Membership) async throws {
        guard current(member), let host else { throw CancellationError() }
        let ticket = Load(membership: member, occurrence: next, host: host)
        load = ticket
        defer { if load?.id == ticket.id { load = nil } }
        do {
            let claim = NativeRoomPlaybackClaim(validate: { [weak self] candidate in
                guard let self, self.current(member), self.host === host,
                      NativeRoomID.parse(candidate.Id) == next.itemID else { throw CancellationError() }
            }, capture: { [weak self] player in
                guard let self, self.current(member), self.host === host, ticket.candidate == nil,
                      player.roomItemID == next.itemID else { throw CancellationError() }
                try player.claimRoom(member.lease.id) { [weak self] command in
                    Task {
                        guard let self, self.current(member) else { return }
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
            occurrence = next; authorizedItem = item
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
        let player = ownedPlayer; ownedPlayer = nil
        timeline = nil; occurrence = nil; authorizedItem = nil; clock = nil
        busy = false
        if let player {
            player.releaseRoom(lease?.id ?? UUID())
            host?.stop(player)
        }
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
