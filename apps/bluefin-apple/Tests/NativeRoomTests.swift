import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class NativeRoomTests: XCTestCase {
    func testSharedRequestAndTimelineBoundaryUsesTheActualContract() throws {
        let request = NativeRoomRequest.ready(RoomFixture.group, RoomFixture.occurrence, 42, "2026-11-28T12:00:00.000Z", false)
        let encoded = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(request)) as? [String: Any])
        XCTAssertEqual(Set(encoded.keys), ["kind", "group", "playlistItem", "positionTicks", "when", "playing"])
        XCTAssertEqual(encoded["kind"] as? String, "ready")
        XCTAssertEqual(encoded["positionTicks"] as? Int, 42)
        let reply = """
        {"GroupId":"\(RoomFixture.group)","State":"Waiting","Item":{"ItemId":"\(RoomFixture.item)","PlaylistItemId":"\(RoomFixture.occurrence)"},"PositionTicks":42,"AnchorTime":"2026-11-28T12:00:00Z"}
        """
        let timeline = try JSONDecoder().decode(NativeRoomTimeline.self, from: Data(reply.utf8))
        XCTAssertEqual(timeline.groupID, RoomFixture.group)
        XCTAssertEqual(timeline.item?.playlistItemID, RoomFixture.occurrence)
        XCTAssertEqual(timeline.state, .waiting)
        XCTAssertEqual(NativeRoomID.parse(RoomFixture.item.uuidString.replacingOccurrences(of: "-", with: "")), RoomFixture.item)
    }

    func testCancelledCallerCannotLetOldMutationOvertakeNewAdmission() async throws {
        let serial = NativeRoomSerial()
        var held: CheckedContinuation<Void, Never>?
        var order: [String] = []
        let began = expectation(description: "Old native mutation is in flight")
        let first = Task {
            try await serial.run {
                order.append("old-start")
                await withCheckedContinuation { held = $0; began.fulfill() }
                order.append("old-finish")
            }
        }
        await fulfillment(of: [began], timeout: 5)
        first.cancel()
        let second = Task { try await serial.run { order.append("new-admission") } }
        await Task.yield()
        XCTAssertEqual(order, ["old-start"])
        held?.resume()
        try await first.value; try await second.value
        XCTAssertEqual(order, ["old-start", "old-finish", "new-admission"])
    }

    func testLateAdmissionAfterAccountChangeIsLeftBeforeAnotherOwnerCanEnter() async {
        let fixture = RoomFixture()
        var held: CheckedContinuation<NativeRoomTimeline, Error>?
        let began = expectation(description: "Admission is in flight")
        fixture.enterHook = { _ in try await withCheckedThrowingContinuation { held = $0; began.fulfill() } }
        let rooms = fixture.makeRooms()
        let entering = Task { await rooms.join(RoomFixture.group) }
        await fulfillment(of: [began], timeout: 5)
        fixture.host.changeAccount(context: UUID())
        held?.resume(returning: fixture.timeline())
        await entering.value
        await rooms.leave() // Wait for retained old-operation cleanup.
        XCTAssertFalse(rooms.joined)
        XCTAssertEqual(fixture.host.loads, 0)
        XCTAssertEqual(fixture.commands.filter { if case .leave = $0 { return true }; return false }.count, 1)
        XCTAssertNil(fixture.gate.lease)
    }

    func testEmptyRoomStopsPreviousLocalPlayerBeforeMembershipStarts() async {
        let fixture = RoomFixture()
        let previous = RoomPlayerFixture(item: RoomFixture.item)
        previous.playing = true
        fixture.host.publish(previous)
        fixture.enterHook = { _ in fixture.timeline(item: nil) }
        let rooms = fixture.makeRooms()
        await rooms.join(RoomFixture.group)
        XCTAssertTrue(rooms.joined)
        XCTAssertTrue(previous.stopped)
        XCTAssertNil(fixture.host.player)
        XCTAssertEqual(fixture.host.loads, 0)
        await rooms.leave()
    }

    func testAuthorizedConstructionIsClaimedBeforePublicationAndServerUpdatesDoNotEcho() async {
        let fixture = RoomFixture()
        let rooms = fixture.makeRooms()
        await rooms.join(RoomFixture.group)
        await rooms.refreshNow()
        XCTAssertEqual(fixture.host.loads, 1)
        XCTAssertTrue(fixture.host.claimedBeforePublication)
        let player = fixture.host.lastConstructed
        XCTAssertNotNil(player?.token)
        await rooms.refreshNow()
        XCTAssertEqual(fixture.commands.filter { if case .ready = $0 { return true }; return false }.count, 1)
        await rooms.refreshNow()
        XCTAssertEqual(fixture.commands.filter { if case .ready = $0 { return true }; return false }.count, 1)
        XCTAssertFalse(fixture.commands.contains { if case .pause = $0 { return true }; if case .resume = $0 { return true }; if case .seek = $0 { return true }; return false })

        fixture.currentTimeline = fixture.timeline(state: .playing)
        player?.ready = false
        await rooms.refreshNow()
        XCTAssertEqual(fixture.commands.filter { if case .buffering = $0 { return true }; return false }.count, 1)
        await rooms.refreshNow()
        XCTAssertEqual(fixture.commands.filter { if case .buffering = $0 { return true }; return false }.count, 1)
        player?.ready = true
        fixture.currentTimeline = fixture.timeline(state: .waiting)
        await rooms.refreshNow()
        XCTAssertEqual(fixture.commands.filter { if case .ready = $0 { return true }; return false }.count, 2)
        await rooms.leave()
    }

    func testRoomAssistanceOnlyUsesTheCurrentOwnedPlayerAccount() async throws {
        let fixture = RoomFixture()
        let rooms = fixture.makeRooms()
        XCTAssertNil(rooms.assistanceContext(for: RoomPlayerFixture(item: RoomFixture.item)))
        await rooms.join(RoomFixture.group)
        await rooms.refreshNow()
        let player = try XCTUnwrap(fixture.host.lastConstructed)
        XCTAssertEqual(rooms.assistanceContext(for: player), fixture.host.account?.context)
        // A synthetic host cannot provide a real library environment to hosted controls.
        XCTAssertNil(rooms.assistanceStore(for: player))
        XCTAssertNil(rooms.assistanceContext(for: RoomPlayerFixture(item: RoomFixture.item)))
        fixture.host.changeAccount(context: UUID())
        XCTAssertNil(rooms.assistanceContext(for: player))
        await rooms.leave()
    }

    func testLeavingDuringLoadCannotClaimOrStopAnIndependentSameTitlePlayer() async {
        let fixture = RoomFixture()
        var held: CheckedContinuation<Void, Never>?
        let began = expectation(description: "Authorized old load is suspended before construction")
        fixture.host.beforeConstruction = {
            await withCheckedContinuation { held = $0; began.fulfill() }
        }
        let rooms = fixture.makeRooms()
        await rooms.join(RoomFixture.group)
        let loading = Task { await rooms.refreshNow() }
        await fulfillment(of: [began], timeout: 5)
        let leaving = Task { await rooms.leave() }
        while rooms.joined { await Task.yield() }
        let independent = RoomPlayerFixture(item: RoomFixture.item)
        fixture.host.publish(independent)
        held?.resume()
        await loading.value; await leaving.value
        XCTAssertNil(independent.token)
        XCTAssertFalse(independent.stopped)
        XCTAssertTrue(fixture.host.player === independent)
        XCTAssertNil(fixture.host.lastConstructed)
        XCTAssertNil(fixture.gate.lease)
    }

    func testQueuedProjectionIsResampledBeforeItCanCommandPlayback() async {
        let fixture = RoomFixture()
        let rooms = fixture.makeRooms()
        await rooms.join(RoomFixture.group)
        await rooms.refreshNow()
        var first = true
        fixture.projectionHook = { input in
            if first { first = false; fixture.time += 250 }
            return NativeRoomTarget(positionTicks: input.positionTicks, serverNowMs: Int64(input.localNow), paused: true, seek: false)
        }
        await rooms.refreshNow()
        XCTAssertEqual(fixture.projections.map(\.localNow), [1_000, 1_250, 1_250])
        XCTAssertEqual(fixture.host.lastConstructed?.applied.map(\.serverNowMs), [1_250])
        await rooms.leave()
    }

    func testListeningTurnRestartsTheSameOccurrenceAndRejectsOldPlayerCommands() async throws {
        let fixture = RoomFixture()
        fixture.host.mediaType = "Audio"
        let first = fixture.musicTimeline(state: .playing)
        fixture.enterHook = { _ in first }
        let rooms = fixture.makeRooms()
        await rooms.join(RoomFixture.group)
        await rooms.refreshNow()
        XCTAssertTrue(rooms.listening, rooms.failure ?? "Listening admission failed")
        let old = try XCTUnwrap(fixture.host.lastConstructed)
        let oldCommand = try XCTUnwrap(old.command)
        old.ended = true
        let nextTurn = fixture.musicTimeline(state: .waiting, revision: UUID(), playbackID: UUID())
        fixture.controlHook = { request in
            if case let .queueControl(group, expected, .ended) = request {
                XCTAssertEqual(group, RoomFixture.group)
                XCTAssertEqual(expected, first.queue?.expected)
                fixture.currentTimeline = nextTurn
            }
        }
        await rooms.refreshNow() // Report EOS against the captured first turn.
        await rooms.refreshNow() // Observe the new turn of the same occurrence.
        XCTAssertEqual(fixture.host.loads, 2)
        XCTAssertNotEqual(fixture.host.lastConstructed?.id, old.id)
        XCTAssertEqual(fixture.host.lastConstructed?.roomItemID, old.roomItemID)
        XCTAssertEqual(rooms.timeline?.item, first.item)
        XCTAssertEqual(fixture.commands.filter {
            if case .queueControl(_, _, .ended) = $0 { return true }; return false
        }.count, 1)
        let forbidden = expectation(description: "An old player must not command a new turn")
        forbidden.isInverted = true
        fixture.controlHook = { request in
            if case .queueControl(_, _, .next) = request { forbidden.fulfill() }
        }
        oldCommand(.next)
        await fulfillment(of: [forbidden], timeout: 0.1)
        await rooms.leave()
        XCTAssertNil(fixture.gate.lease)
    }

    func testListeningRetriesReadyAfterARevisionOnlyQueueEdit() async throws {
        let fixture = RoomFixture()
        fixture.host.mediaType = "Audio"
        let original = fixture.musicTimeline()
        let changed = fixture.musicTimeline(revision: UUID(), playbackID: original.queue!.playbackID)
        XCTAssertEqual(original.item, changed.item)
        XCTAssertEqual(original.anchorTime, changed.anchorTime)
        fixture.enterHook = { _ in original }
        var reports: [NativeRoomQueueExpectation] = []
        fixture.controlHook = { request in
            guard case let .queueControl(_, expected, .ready) = request else { return }
            reports.append(expected)
            if reports.count == 1 {
                fixture.currentTimeline = changed
                throw BluefinError.message("Queue changed while Ready was in flight.")
            }
        }
        let rooms = fixture.makeRooms()
        await rooms.join(RoomFixture.group)
        await rooms.refreshNow() // Claim and construct Audio.
        await rooms.refreshNow() // First Ready loses the queue-revision race.
        XCTAssertTrue(rooms.joined)
        XCTAssertEqual(reports, [original.queue!.expected])
        await rooms.refreshNow() // Same waiting anchor must not suppress this retry.
        XCTAssertEqual(reports, [original.queue!.expected, changed.queue!.expected])
        await rooms.refreshNow()
        XCTAssertEqual(reports.count, 2, "Only an admitted report suppresses duplicate Ready")
        XCTAssertEqual(fixture.host.loads, 1, "A queue-only edit must preserve the player turn")
        await rooms.leave()
    }

    func testListeningPlaylistSelectionAndReorderKeepServerOccurrenceIdentity() async throws {
        let fixture = RoomFixture()
        fixture.host.mediaType = "Audio"
        let entries = [RoomFixture.occurrence, UUID(), UUID()].map {
            NativeRoomItem(itemID: RoomFixture.item, playlistItemID: $0)
        }
        let admitted = fixture.musicTimeline(entries: entries, index: 1)
        fixture.enterHook = { _ in admitted }
        let rooms = fixture.makeRooms()
        let tracks = entries.map { MediaItem(Id: $0.itemID.uuidString, Name: "Repeated track", Type: "Audio") }
        await rooms.createMusic(name: "Listening", tracks: tracks, index: 1)
        XCTAssertTrue(fixture.commands.contains(.createQueue(name: "Listening",
            items: entries.map(\.itemID), index: 1, positionTicks: 0)))
        await rooms.refreshNow()
        await rooms.playMusic(tracks, at: 2, shuffled: false).value
        XCTAssertTrue(fixture.commands.contains(.queueControl(RoomFixture.group,
            admitted.queue!.expected, .select(entries[2].playlistItemID))))
        let reordered = expectation(description: "One bound reorder is sent")
        fixture.controlHook = { request in
            guard case let .queueControl(group, expected, .reorder(ids)) = request else { return }
            XCTAssertEqual(group, RoomFixture.group)
            XCTAssertEqual(expected, admitted.queue?.expected)
            XCTAssertEqual(ids, [entries[1].playlistItemID, entries[2].playlistItemID, entries[0].playlistItemID])
            reordered.fulfill()
            throw BluefinError.message("A peer changed the queue.")
        }
        rooms.moveMusic(from: IndexSet(integer: 0), to: 3)
        fixture.currentTimeline = fixture.musicTimeline(revision: UUID(), playbackID: admitted.queue!.playbackID,
                                                       entries: Array(entries.reversed()), index: 1)
        await fulfillment(of: [reordered], timeout: 5)
        await rooms.leave() // Drains the command and refresh before retirement.
        XCTAssertEqual(fixture.commands.filter {
            if case .queueControl(_, _, .reorder) = $0 { return true }; return false
        }.count, 1, "A stale move must not be rebuilt against the peer's new order")
    }

    func testSharePlayAndWatchRoomCannotBothOwnAdmissionOrPlayback() async throws {
        let fixture = RoomFixture()
        let sharePlay = try fixture.gate.acquire(.sharePlay)
        let rooms = fixture.makeRooms()
        await rooms.join(RoomFixture.group)
        XCTAssertFalse(rooms.joined)
        XCTAssertFalse(fixture.commands.contains { if case .join = $0 { return true }; return false })
        fixture.gate.release(sharePlay)
        await rooms.join(RoomFixture.group)
        XCTAssertTrue(rooms.joined)
        XCTAssertThrowsError(try fixture.gate.acquire(.sharePlay))
        await rooms.leave()
        let next = try fixture.gate.acquire(.sharePlay)
        fixture.gate.release(next)
    }
}

@MainActor private final class RoomFixture {
    static let group = UUID(uuidString: "10000000-0000-0000-0000-000000000001")!
    static let item = UUID(uuidString: "20000000-0000-0000-0000-000000000002")!
    static let occurrence = UUID(uuidString: "30000000-0000-0000-0000-000000000003")!
    let gate = NativeSharingGate()
    let host = RoomHostFixture()
    var time: UInt64 = 1_000
    var commands: [NativeRoomRequest] = []
    var projections: [NativeRoomProjection] = []
    var currentTimeline: NativeRoomTimeline?
    var enterHook: ((NativeRoomRequest) async throws -> NativeRoomTimeline)?
    var projectionHook: ((NativeRoomProjection) async throws -> NativeRoomTarget)?
    var controlHook: ((NativeRoomRequest) async throws -> Void)?

    func timeline(state: NativeRoomPhase = .waiting, item: NativeRoomItem? = NativeRoomItem(itemID: RoomFixture.item, playlistItemID: RoomFixture.occurrence)) -> NativeRoomTimeline {
        NativeRoomTimeline(groupID: Self.group, state: state, item: item, positionTicks: 0, anchorTime: "2026-11-28T12:00:00Z")
    }
    func musicTimeline(state: NativeRoomPhase = .waiting,
                       revision: UUID = UUID(uuidString: "40000000-0000-0000-0000-000000000004")!,
                       playbackID: UUID = UUID(uuidString: "50000000-0000-0000-0000-000000000005")!,
                       entries: [NativeRoomItem] = [NativeRoomItem(itemID: RoomFixture.item, playlistItemID: RoomFixture.occurrence)],
                       index: Int = 0) -> NativeRoomTimeline {
        NativeRoomTimeline(groupID: Self.group, state: state, item: entries[index], positionTicks: 0,
            anchorTime: "2026-11-28T12:00:00Z", queue: NativeRoomQueue(version: 1, revision: revision,
                playbackID: playbackID, playlist: entries, playingItemIndex: index, repeatMode: .one, shuffleMode: .sorted))
    }
    func makeRooms() -> NativeRoomSession {
        let api = NativeRoomAPI(
            list: { _ in [] },
            enter: { [self] _, request in
                commands.append(request)
                let reply = try await enterHook?(request) ?? timeline()
                currentTimeline = reply
                return reply
            },
            current: { [self] _ in currentTimeline },
            clock: { _ in NativeRoomClock(received: "2026-11-28T12:00:00Z", sent: "2026-11-28T12:00:00Z") },
            control: { [self] _, request in
                commands.append(request)
                try await controlHook?(request)
                if case let .leave(group) = request, currentTimeline?.groupID == group { currentTimeline = nil }
            },
            project: { [self] input in
                projections.append(input)
                if let projectionHook { return try await projectionHook(input) }
                return NativeRoomTarget(positionTicks: input.positionTicks, serverNowMs: 1_796_256_000_000,
                                        paused: !input.playing, seek: input.playerTicks != input.positionTicks)
            })
        let rooms = NativeRoomSession(api: api, gate: gate, now: { [self] in time }, automaticPolling: false)
        rooms.attach(host)
        return rooms
    }
}

@MainActor private final class RoomHostFixture: NativeRoomHost {
    var accountChanged: ((NativeRoomAccount?) -> Void)?
    var playerChanged: ((NativeRoomPlayer?) -> Void)?
    private var storedAccount = NativeRoomAccount(session: AccountSession(server: "https://library.example",
        token: "fixture-token", userId: "account", username: "listener", deviceId: "fixture-device", allowHttp: false), context: UUID())
    var account: NativeRoomAccount? { storedAccount }
    private var currentPlayer: NativeRoomPlayer?
    var player: NativeRoomPlayer? { currentPlayer }
    var beforeConstruction: (() async -> Void)?
    var mediaType = "Movie"
    var loads = 0
    var claimedBeforePublication = false
    var lastConstructed: RoomPlayerFixture?

    func changeAccount(context: UUID) {
        storedAccount = NativeRoomAccount(session: storedAccount.session, context: context)
        accountChanged?(storedAccount)
    }
    func publish(_ player: NativeRoomPlayer?) { playerChanged?(player); currentPlayer = player }
    func resolve(_ id: UUID) async throws -> MediaItem { MediaItem(Id: id.uuidString, Name: "Fixture title", Type: mediaType) }
    func play(_ item: MediaItem, at ticks: UInt64, options: VideoOptionSelection?, claim: NativeRoomPlaybackClaim) async throws {
        loads += 1
        try await NativeRoomLoadScope.$claim.withValue(claim) {
            if let beforeConstruction { await beforeConstruction() }
            guard let claim = NativeRoomLoadScope.claim else { throw CancellationError() }
            try claim.validate(item)
            let player = RoomPlayerFixture(item: NativeRoomID.parse(item.Id)!)
            player.position = ticks
            try claim.capture(player)
            lastConstructed = player
            claimedBeforePublication = player.token != nil
            publish(player)
        }
    }
    func stop(_ player: NativeRoomPlayer) {
        player.stopRoomPlayer()
        if currentPlayer?.id == player.id { publish(nil) }
    }
}

@MainActor private final class RoomPlayerFixture: NativeRoomPlayer {
    let id = UUID()
    let roomItemID: UUID?
    var token: UUID?
    var command: ((NativeRoomControl) -> Void)?
    var position: UInt64 = 0
    var playing = false
    var ready = true
    var stopped = false
    var ended = false
    var applied: [NativeRoomTarget] = []
    init(item: UUID) { roomItemID = item }
    var roomObservation: NativeRoomObservation {
        NativeRoomObservation(positionTicks: position, ready: ready, playing: playing, stopped: stopped, failure: nil, ended: ended)
    }
    func claimRoom(_ token: UUID, command: @escaping (NativeRoomControl) -> Void) throws {
        self.token = token; self.command = command; playing = false
    }
    func applyRoom(_ target: NativeRoomTarget, token: UUID) async throws {
        guard self.token == token, !stopped else { throw CancellationError() }
        applied.append(target)
        if target.seek { position = target.positionTicks }
        if target.paused || target.seek { playing = false }
    }
    func setRoomPlaying(_ playing: Bool, token: UUID) throws {
        guard self.token == token, !stopped else { throw CancellationError() }
        self.playing = playing && ready
    }
    func allowRoomResume(_ token: UUID) throws { guard self.token == token else { throw CancellationError() } }
    func releaseRoom(_ token: UUID) { if self.token == token { self.token = nil; playing = false } }
    func stopRoomPlayer() { stopped = true; playing = false }
}
