import Foundation
#if os(iOS) && !targetEnvironment(macCatalyst)
import ActivityKit
import AppIntents

@available(iOS 17.0, *)
enum BluefinPlaybackAction: String, AppEnum {
    case previous, play, pause, next

    static var typeDisplayRepresentation: TypeDisplayRepresentation = "Playback control"
    static var caseDisplayRepresentations: [Self: DisplayRepresentation] = [
        .previous: "Previous track", .play: "Play", .pause: "Pause", .next: "Next track"
    ]
}

@available(iOS 17.0, *)
struct BluefinPlaybackControlIntent: AudioPlaybackIntent {
    static var title: LocalizedStringResource = "Control Bluefin Music"
    static var openAppWhenRun = false
    static var isDiscoverable = false

    @Parameter(title: "Control") var action: BluefinPlaybackAction
    @Parameter(title: "Playback session") var token: String

    init() {}

    init(_ action: BluefinPlaybackAction, token: UUID) {
        self.action = action
        self.token = token.uuidString
    }

    // AudioPlaybackIntent executes in the app process. The widget extension
    // never owns a player and never receives the user's library credentials.
    @MainActor static var handler: ((BluefinPlaybackAction, UUID) -> Void)?

    @MainActor func perform() async throws -> some IntentResult {
        if token.utf8.count == 36, let id = UUID(uuidString: token) {
            Self.handler?(action, id)
        }
        return .result()
    }
}

@available(iOS 17.0, *)
struct BluefinActivityGameState: Codable, Hashable, Sendable {
    struct Baseball: Codable, Hashable, Sendable {
        let inning: Int?
        let half: String?
        let balls: Int?
        let strikes: Int?
        let outs: Int?
        let onFirst: Bool?
        let onSecond: Bool?
        let onThird: Bool?

        var valid: Bool {
            (inning.map { (1...50).contains($0) } ?? true)
                && (half.map { ["top", "bottom"].contains($0) } ?? true)
                && (balls.map { (0...4).contains($0) } ?? true)
                && (strikes.map { (0...3).contains($0) } ?? true)
                && (outs.map { (0...3).contains($0) } ?? true)
        }
        var label: String {
            var parts: [String] = []
            if let inning { parts.append("\(half?.capitalized ?? "Inning") \(inning)") }
            if let balls, let strikes { parts.append("\(balls)–\(strikes) count") }
            else if let balls { parts.append("\(balls) balls") }
            else if let strikes { parts.append("\(strikes) strikes") }
            if let outs { parts.append("\(outs) \(outs == 1 ? "out" : "outs")") }
            return parts.joined(separator: " · ")
        }
    }
    let sport: String
    let period: Int?
    let clock: String?
    let possession: String?
    let latestPlay: String?
    let baseball: Baseball?

    init(sport: String, period: Int?, clock: String?, possession: String?,
         latestPlay: String?, baseball: Baseball?) {
        self.sport = ["football", "hockey", "basketball", "baseball", "soccer"].contains(sport) ? sport : ""
        self.period = period.flatMap { (0...50).contains($0) ? $0 : nil }
        self.clock = Self.label(clock, limit: 24)
        self.possession = Self.label(possession, limit: 8)
        self.latestPlay = Self.label(latestPlay, limit: 140)
        self.baseball = baseball.flatMap { sport == "baseball" && $0.valid ? $0 : nil }
    }
    var sanitized: Self {
        .init(sport: sport, period: period, clock: clock, possession: possession,
              latestPlay: latestPlay, baseball: baseball)
    }
    private static func label(_ value: String?, limit: Int) -> String? {
        guard let value else { return nil }
        let text = String(String.UnicodeScalarView(value.unicodeScalars.lazy
            .filter { !CharacterSet.controlCharacters.contains($0) }.prefix(limit)))
        return text.isEmpty ? nil : text
    }
}

@available(iOS 17.0, *)
struct BluefinPlaybackActivity: ActivityAttributes {
    struct ContentState: Codable, Hashable {
        struct Controls: Codable, Hashable {
            let token: UUID
            let previous: Bool
            let next: Bool
        }
        struct LiveScore: Codable, Hashable {
            let away: String
            let home: String
            let awayScore: String
            let homeScore: String
            let status: String
            let refreshBy: Date
            let final: Bool
            let footballPosition: Int?
            let gameState: BluefinActivityGameState?

            init(away: String, home: String, awayScore: String, homeScore: String,
                 status: String, asOf: Date, final: Bool, footballPosition: Int? = nil,
                 gameState: BluefinActivityGameState? = nil) {
                self.away = ContentState.label(away, limit: 8)
                self.home = ContentState.label(home, limit: 8)
                self.awayScore = ContentState.label(awayScore, limit: 5)
                self.homeScore = ContentState.label(homeScore, limit: 5)
                self.status = ContentState.label(status, limit: 40)
                self.refreshBy = asOf.addingTimeInterval(90)
                self.final = final
                self.footballPosition = footballPosition
                self.gameState = gameState?.sanitized
            }
        }
        static let artworkByteLimit = 1_024
        var title: String
        var artist: String
        var isPlaying: Bool
        var artwork: Data?
        var controls: Controls?
        var liveScore: LiveScore?

        init(title: String, artist: String?, isPlaying: Bool, artwork: Data? = nil) {
            // Leave room for the ActivityKit payload even for unusually long tags.
            self.title = Self.label(title)
            self.artist = Self.label(artist ?? "")
            self.isPlaying = isPlaying
            self.artwork = artwork.flatMap { $0.count <= Self.artworkByteLimit ? $0 : nil }
        }

        mutating func attach(_ score: LiveScore) {
            liveScore = score
            title = Self.label(title, limit: 64)
            artist = Self.label(artist, limit: 64)
        }

        private static func label(_ text: String, limit: Int = 120) -> String {
            String(String.UnicodeScalarView(text.unicodeScalars.lazy
                .filter { !CharacterSet.controlCharacters.contains($0) }.prefix(limit)))
        }
    }

    // Opens the current player only. It carries no account, item, or playback command.
    static let playerURL = URL(string: "bluefin-widget://open/now-playing")!
    static let scoreURL = URL(string: "bluefin-widget://open/live-score")!
}

@available(iOS 17.0, *)
struct BluefinScoreActivity: ActivityAttributes {
    struct Followed: Codable, Hashable {
        struct Game: Codable, Hashable {
            let league: String
            let id: String
            let homeId: String
            let awayId: String
        }
        struct Contest: Codable, Hashable, Sendable {
            let competitionId: String
            let date: String
            let eventId: String
            let contestId: String
            let participantIds: [String]?
        }

        struct Target: Codable, Hashable, Sendable {
            let competitionId: String
            let participantKind: String
            let participantId: String
        }

        let scope: UUID
        let game: Game?
        var contest: Contest? = nil
        var targets: [Target]? = nil
    }

    var followed: Followed? = nil
    var foregroundContest: Followed.Contest? = nil

    struct ContentState: Codable, Hashable, Sendable {
        struct Contest: Codable, Hashable, Sendable {
            struct Row: Codable, Hashable, Identifiable, Sendable {
                let id: String
                let name: String
                let score: String?
            }
            let title: String
            let kind: String
            let rows: [Row]
            let clock: String?
            let period: Int?
            let bases: BluefinActivityGameState.Baseball?
            let downAndDistance: String?
        }

        let away: String?
        let home: String?
        let awayScore: String?
        let homeScore: String?
        let status: String
        let observedAt: UInt64
        let final: Bool
        let footballPosition: Int?
        var gameState: BluefinActivityGameState? = nil
        var contest: Contest? = nil
    }
}
#endif

/// Navigation only. Never carries an account, server, media identifier or playback command.
enum WidgetRoute: String, CaseIterable, Codable, Sendable {
    case library, music, liveTV, search

    var url: URL { URL(string: "bluefin-widget://open/" + rawValue)! }
    var tab: Int {
        switch self { case .library: 1; case .music: 2; case .liveTV: 4; case .search: 3 }
    }
    var title: String {
        switch self { case .library: "Library"; case .music: "Music"; case .liveTV: "Live TV"; case .search: "Search" }
    }
    var symbol: String {
        switch self {
        case .library: "square.stack"
        case .music: "music.note"
        case .liveTV: "dot.radiowaves.left.and.right"
        case .search: "magnifyingglass"
        }
    }

    init?(url: URL) {
        // Exact canonical strings also reject userinfo, ports, encoding tricks, queries and fragments.
        guard let route = Self.allCases.first(where: { $0.url.absoluteString == url.absoluteString }) else { return nil }
        self = route
    }

    /// Call synchronously on the app's main actor, using live session state, immediately before navigation.
    static func admitted(_ url: URL, authenticated: Bool, preview: Bool) -> Self? {
        guard authenticated, !preview else { return nil }
        return Self(url: url)
    }
}
