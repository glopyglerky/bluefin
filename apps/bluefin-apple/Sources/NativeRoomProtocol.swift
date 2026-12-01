import Foundation

enum NativeRoomID {
    static let zero = UUID(uuid: (0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0))
    static func parse(_ text: String) -> UUID? {
        var value = text
        if value.count == 32, value.allSatisfy({ $0.isASCII && $0.isHexDigit }) {
            for index in [20, 16, 12, 8] { value.insert("-", at: value.index(value.startIndex, offsetBy: index)) }
        }
        guard let id = UUID(uuidString: value), id != zero else { return nil }
        return id
    }
    static func playable(_ item: MediaItem) -> Bool {
        ["Movie", "Episode", "Audio"].contains(item.Type ?? "") && !item.isContainer && parse(item.Id) != nil
    }
}

enum NativeRoomPhase: String, Decodable, Sendable { case idle = "Idle", waiting = "Waiting", paused = "Paused", playing = "Playing" }

struct NativeRoomInfo: Decodable, Identifiable, Sendable {
    let groupID: UUID
    let groupName: String
    let state: NativeRoomPhase
    var id: UUID { groupID }
    enum CodingKeys: String, CodingKey { case groupID = "GroupId", groupName = "GroupName", state = "State" }
}

struct NativeRoomItem: Decodable, Equatable, Sendable {
    let itemID: UUID
    let playlistItemID: UUID
    enum CodingKeys: String, CodingKey { case itemID = "ItemId", playlistItemID = "PlaylistItemId" }
}

enum NativeRoomRepeat: String, Codable, Sendable { case off = "RepeatNone", all = "RepeatAll", one = "RepeatOne" }
enum NativeRoomShuffle: String, Codable, Sendable { case sorted = "Sorted", shuffle = "Shuffle" }
struct NativeRoomQueue: Decodable, Equatable, Sendable {
    let version: Int
    let revision: UUID
    let playbackID: UUID
    let playlist: [NativeRoomItem]
    let playingItemIndex: Int
    let repeatMode: NativeRoomRepeat
    let shuffleMode: NativeRoomShuffle
    enum CodingKeys: String, CodingKey {
        case version = "Version", revision = "Revision", playbackID = "PlaybackId", playlist = "Playlist"
        case playingItemIndex = "PlayingItemIndex", repeatMode = "RepeatMode", shuffleMode = "ShuffleMode"
    }
    var expected: NativeRoomQueueExpectation {
        .init(revision: revision, playbackID: playbackID,
              playlistItemID: playlist.indices.contains(playingItemIndex) ? playlist[playingItemIndex].playlistItemID : nil)
    }
}
struct NativeRoomQueueExpectation: Codable, Equatable, Sendable {
    let revision: UUID
    let playbackID: UUID
    let playlistItemID: UUID?
    enum CodingKeys: String, CodingKey { case revision = "Revision", playbackID = "PlaybackId", playlistItemID = "PlaylistItemId" }
}
enum NativeRoomQueueCommand: Encodable, Equatable, Sendable {
    case replace([UUID], Int, UInt64, NativeRoomRepeat?, NativeRoomShuffle?), enqueue([UUID], Bool), select(UUID), move(UUID, Int), remove([UUID]), reorder([UUID])
    case ready(UInt64, String, Bool), buffering(UInt64, String, Bool)
    case clear, next, previous, ended, repeatMode(NativeRoomRepeat), shuffle(NativeRoomShuffle), seek(UInt64), pause, resume
    private enum Keys: String, CodingKey { case kind = "Kind", items = "Items", index = "Index", positionTicks = "PositionTicks", next = "Next", playlistItemID = "PlaylistItemId", playlistItemIDs = "PlaylistItemIds", mode = "Mode", when = "When", playing = "Playing", repeatMode = "RepeatMode", shuffleMode = "ShuffleMode" }
    func encode(to encoder: Encoder) throws {
        var out = encoder.container(keyedBy: Keys.self)
        let kind: String
        switch self {
        case let .replace(items, index, ticks, repeatMode, shuffleMode):
            kind = "Replace"; try out.encode(items, forKey: .items); try out.encode(index, forKey: .index); try out.encode(ticks, forKey: .positionTicks)
            try out.encodeIfPresent(repeatMode, forKey: .repeatMode); try out.encodeIfPresent(shuffleMode, forKey: .shuffleMode)
        case let .enqueue(items, next):
            kind = "Enqueue"; try out.encode(items, forKey: .items); try out.encode(next, forKey: .next)
        case let .select(id): kind = "Select"; try out.encode(id, forKey: .playlistItemID)
        case let .move(id, index): kind = "Move"; try out.encode(id, forKey: .playlistItemID); try out.encode(index, forKey: .index)
        case let .remove(ids): kind = "Remove"; try out.encode(ids, forKey: .playlistItemIDs)
        case let .reorder(ids): kind = "Reorder"; try out.encode(ids, forKey: .playlistItemIDs)
        case .clear: kind = "Clear"
        case .next: kind = "Next"
        case .previous: kind = "Previous"
        case .ended: kind = "Ended"
        case let .ready(ticks, when, playing), let .buffering(ticks, when, playing):
            if case .ready = self { kind = "Ready" } else { kind = "Buffering" }
            try out.encode(ticks, forKey: .positionTicks); try out.encode(when, forKey: .when); try out.encode(playing, forKey: .playing)
        case let .repeatMode(mode): kind = "Repeat"; try out.encode(mode, forKey: .mode)
        case let .shuffle(mode): kind = "Shuffle"; try out.encode(mode, forKey: .mode)
        case let .seek(ticks): kind = "Seek"; try out.encode(ticks, forKey: .positionTicks)
        case .pause: kind = "Pause"
        case .resume: kind = "Resume"
        }
        try out.encode(kind, forKey: .kind)
    }
}

struct NativeRoomTimeline: Decodable, Sendable {
    let groupID: UUID
    let state: NativeRoomPhase
    let item: NativeRoomItem?
    let positionTicks: UInt64
    let anchorTime: String
    var queue: NativeRoomQueue? = nil
    enum CodingKeys: String, CodingKey {
        case groupID = "GroupId", state = "State", item = "Item", positionTicks = "PositionTicks", anchorTime = "AnchorTime", queue = "Queue"
    }
}

struct NativeRoomClock: Decodable, Sendable {
    let received: String
    let sent: String
    enum CodingKeys: String, CodingKey { case received = "RequestReceptionTime", sent = "ResponseTransmissionTime" }
}

/// Mirrors bluefin_sync_play::requests::RoomRequest; Rust owns wire validation and admission.
enum NativeRoomRequest: Encodable, Equatable, Sendable {
    case list, current, clock
    case create(name: String, item: UUID, positionTicks: UInt64)
    case createQueue(name: String, items: [UUID], index: Int, positionTicks: UInt64)
    case queueControl(UUID, NativeRoomQueueExpectation, NativeRoomQueueCommand)
    case join(UUID), leave(UUID), pause(UUID), resume(UUID), seek(UUID, UInt64)
    case ready(UUID, UUID, UInt64, String, Bool), buffering(UUID, UUID, UInt64, String, Bool)

    private enum Keys: String, CodingKey { case kind, name, item, positionTicks, group, playlistItem, when, playing, items, index, expected, command }
    func encode(to encoder: Encoder) throws {
        var out = encoder.container(keyedBy: Keys.self)
        switch self {
        case .list: try out.encode("list", forKey: .kind)
        case .current: try out.encode("current", forKey: .kind)
        case .clock: try out.encode("clock", forKey: .kind)
        case let .createQueue(name, items, index, ticks):
            try out.encode("createQueue", forKey: .kind); try out.encode(name, forKey: .name)
            try out.encode(items, forKey: .items); try out.encode(index, forKey: .index); try out.encode(ticks, forKey: .positionTicks)
        case let .queueControl(group, expected, command):
            try out.encode("queueControl", forKey: .kind); try out.encode(group, forKey: .group)
            try out.encode(expected, forKey: .expected); try out.encode(command, forKey: .command)
        case let .create(name, item, ticks):
            try out.encode("create", forKey: .kind); try out.encode(name, forKey: .name)
            try out.encode(item, forKey: .item); try out.encode(ticks, forKey: .positionTicks)
        case let .join(group), let .leave(group), let .pause(group), let .resume(group), let .seek(group, _):
            let kind: String
            switch self {
            case .join: kind = "join"
            case .leave: kind = "leave"
            case .pause: kind = "pause"
            case .resume: kind = "resume"
            default: kind = "seek"
            }
            try out.encode(kind, forKey: .kind); try out.encode(group, forKey: .group)
            if case let .seek(_, ticks) = self { try out.encode(ticks, forKey: .positionTicks) }
        case let .ready(group, item, ticks, when, playing), let .buffering(group, item, ticks, when, playing):
            let kind: String
            if case .ready = self { kind = "ready" } else { kind = "buffering" }
            try out.encode(kind, forKey: .kind); try out.encode(group, forKey: .group)
            try out.encode(item, forKey: .playlistItem); try out.encode(ticks, forKey: .positionTicks)
            try out.encode(when, forKey: .when); try out.encode(playing, forKey: .playing)
        }
    }
}

struct NativeRoomProjection: Encodable, Sendable {
    let localSent: UInt64
    let localReceived: UInt64
    let serverReceived: Int64
    let serverSent: Int64
    let localNow: UInt64
    let anchorMs: Int64
    let positionTicks: UInt64
    let playerTicks: UInt64
    let playing: Bool
}

struct NativeRoomTarget: Decodable, Sendable {
    let positionTicks: UInt64
    let serverNowMs: Int64
    let paused: Bool
    let seek: Bool
}

enum NativeRoomTime {
    static func monotonic() -> UInt64 { UInt64(max(0, ProcessInfo.processInfo.systemUptime * 1_000)) }
    static func milliseconds(_ text: String) throws -> Int64 {
        let parser = ISO8601DateFormatter()
        parser.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        var date = parser.date(from: text)
        if date == nil { parser.formatOptions = [.withInternetDateTime]; date = parser.date(from: text) }
        guard let date, let value = Int64(exactly: (date.timeIntervalSince1970 * 1_000).rounded(.down)) else {
            throw BluefinError.message("The room returned an invalid clock.")
        }
        return value
    }
    static func timestamp(_ milliseconds: Int64) -> String {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return formatter.string(from: Date(timeIntervalSince1970: Double(milliseconds) / 1_000))
    }
}

@MainActor struct NativeRoomAPI {
    var list: (AccountSession) async throws -> [NativeRoomInfo]
    var enter: (AccountSession, NativeRoomRequest) async throws -> NativeRoomTimeline
    var current: (AccountSession) async throws -> NativeRoomTimeline?
    var clock: (AccountSession) async throws -> NativeRoomClock
    var control: (AccountSession, NativeRoomRequest) async throws -> Void
    var project: (NativeRoomProjection) async throws -> NativeRoomTarget

    private static func fields<T: Encodable>(_ value: T) throws -> [String: Any] {
        guard let result = try JSONSerialization.jsonObject(with: JSONEncoder().encode(value)) as? [String: Any] else {
            throw BluefinError.message("The room request could not be encoded.")
        }
        return result
    }
    private static func request<T: Decodable & Sendable>(_ operation: NativeRoomRequest, _ session: AccountSession) async throws -> T {
        try await RustBridge.call("syncPlay", session: session, fields: ["request": try fields(operation)])
    }
    static let live = NativeRoomAPI(
        list: { try await request(.list, $0) },
        enter: { try await request($1, $0) },
        current: { try await request(.current, $0) },
        clock: { try await request(.clock, $0) },
        control: { session, operation in let _: EmptyValue = try await request(operation, session) },
        project: { try await RustBridge.call("syncPlayProjection", fields: ["observation": try fields($0)]) })
}

/// Shares only local player-command ownership, never an account or media capability.
@MainActor final class NativeSharingGate {
    enum Kind: Equatable { case room, sharePlay }
    struct Lease: Equatable { let id: UUID; let kind: Kind }
    private(set) var lease: Lease?
    func acquire(_ kind: Kind) throws -> Lease {
        guard lease == nil else { throw BluefinError.message("Leave the current shared playback session before starting another.") }
        let next = Lease(id: UUID(), kind: kind); lease = next; return next
    }
    func release(_ candidate: Lease) { if lease == candidate { lease = nil } }
}

/// Cancellation cannot let an old native mutation overtake a new room admission.
@MainActor final class NativeRoomSerial {
    private var tail: Task<Void, Never>?
    func run(_ operation: @escaping @MainActor () async throws -> Void) async throws {
        let preceding = tail
        let task = Task { if let preceding { await preceding.value }; try await operation() }
        tail = Task { _ = try? await task.value }
        try await task.value
    }
}

struct NativeRoomAccount {
    let session: AccountSession
    let context: UUID
    func matches(_ other: NativeRoomAccount?) -> Bool {
        guard let other else { return false }
        return context == other.context && session.server == other.session.server &&
            session.userId == other.session.userId && session.deviceId == other.session.deviceId &&
            session.meshSessionId == other.session.meshSessionId && session.meshServerIdentity == other.session.meshServerIdentity && session.token == other.session.token &&
            session.allowHttp == other.session.allowHttp
    }
}

enum NativeRoomControl { case pause, resume, seek(UInt64), next, previous }
struct NativeRoomObservation {
    let positionTicks: UInt64
    let ready: Bool
    let playing: Bool
    let stopped: Bool
    let failure: String?
    var ended: Bool = false
}

/// Task-local admission follows only the existing authorized LibraryStore.play call.
@MainActor final class NativeRoomPlaybackClaim {
    let validate: (MediaItem) throws -> Void
    let capture: (NativeRoomPlayer) throws -> Void
    init(validate: @escaping (MediaItem) throws -> Void, capture: @escaping (NativeRoomPlayer) throws -> Void) {
        self.validate = validate; self.capture = capture
    }
}
enum NativeRoomLoadScope {
    @TaskLocal static var claim: NativeRoomPlaybackClaim?
}

@MainActor protocol NativeRoomPlayer: AnyObject {
    var id: UUID { get }
    var roomItemID: UUID? { get }
    var roomObservation: NativeRoomObservation { get }
    func claimRoom(_ token: UUID, command: @escaping (NativeRoomControl) -> Void) throws
    func applyRoom(_ target: NativeRoomTarget, token: UUID) async throws
    func setRoomPlaying(_ playing: Bool, token: UUID) throws
    func allowRoomResume(_ token: UUID) throws
    func releaseRoom(_ token: UUID)
    func stopRoomPlayer()
}

@MainActor protocol NativeRoomHost: AnyObject {
    var account: NativeRoomAccount? { get }
    var player: NativeRoomPlayer? { get }
    var accountChanged: ((NativeRoomAccount?) -> Void)? { get set }
    var playerChanged: ((NativeRoomPlayer?) -> Void)? { get set }
    func resolve(_ id: UUID) async throws -> MediaItem
    func play(_ item: MediaItem, at ticks: UInt64, options: VideoOptionSelection?, claim: NativeRoomPlaybackClaim) async throws
    func stop(_ player: NativeRoomPlayer)
}
