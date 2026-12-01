import Foundation

/// Stable provider identity. It does not carry a Bluefin account or playback rights.
struct SportsFollowTarget: Codable, Equatable, Hashable, Sendable {
    let competitionId: String
    let participantKind: String
    let participantId: String

    var valid: Bool {
        let parts = competitionId.split(separator: ":", omittingEmptySubsequences: false)
        guard parts.count == 3, parts[0] == "espn",
              ["team", "athlete", "roster"].contains(participantKind) else { return false }
        func slug(_ value: Substring, dotted: Bool) -> Bool {
            (1...64).contains(value.utf8.count)
                && value.utf8.allSatisfy { (97...122).contains($0) || (48...57).contains($0) || $0 == 45 || (dotted && $0 == 46) }
                && value.first != "-" && value.first != "." && value.last != "." && !value.contains("..")
        }
        return slug(parts[1], dotted: false) && slug(parts[2], dotted: true)
            && (1...64).contains(participantId.utf8.count)
            && participantId.utf8.allSatisfy { (65...90).contains($0) || (97...122).contains($0)
                || (48...57).contains($0) || $0 == 45 || $0 == 95 }
    }

    var sortKey: String { [competitionId, participantKind, participantId].joined(separator: ":") }

    var legacyTeamKey: String? {
        guard participantKind == "team", (1...20).contains(participantId.utf8.count),
              participantId.utf8.allSatisfy({ (48...57).contains($0) }) else { return nil }
        let aliases = [
            "espn:hockey:nhl": "nhl", "espn:football:nfl": "nfl", "espn:basketball:nba": "nba",
            "espn:baseball:mlb": "mlb", "espn:basketball:wnba": "wnba",
            "espn:soccer:eng.1": "epl", "espn:soccer:usa.1": "mls"
        ]
        return aliases[competitionId].map { "espn:\($0):\(participantId)" }
    }
}

struct SportsPreferences: Codable, Equatable {
    static let deviceFollowingKey = "bluefin.sports.deviceFollowing"
    static let emptyDeviceFollowing = SportsPreferences(schema: 1, sports: [], leagues: [], conferences: [],
        teams: [], players: [], all_conferences: true, all_teams: true, all_players: true,
        home: true, away: true, native_home: false, auto_record: false, sports_only: false, completed: false)

    static func deviceFollowing(_ data: Data) -> SportsPreferences {
        guard data.count <= 32_768,
              let decoded = try? JSONDecoder().decode(Self.self, from: data), decoded.schema == 1 else {
            return emptyDeviceFollowing
        }
        return decoded
    }

    var schema: Int
    var sports: Set<String>
    var leagues: Set<String>
    var conferences: Set<String>
    var teams: Set<String>
    var players: Set<String>
    var all_conferences: Bool
    var all_teams: Bool
    var all_players: Bool
    var home: Bool
    var away: Bool
    var native_home: Bool
    var auto_record: Bool
    var sports_only: Bool
    var completed: Bool
    var followTargets: Set<SportsFollowTarget>? = nil
}

struct SportsSaved: Codable { var version: UInt64; var preferences: SportsPreferences; var etag: String }

struct SportsOption: Codable, Identifiable {
    struct Competitor: Codable, Identifiable {
        var id: String; var name: String; var short_name: String?; var abbreviation: String?
        var side: String?; var score: String?; var logo: String?; var record: String?; var winner: Bool?
    }
    struct Event: Codable {
        var name: String; var league_name: String?; var date: String?; var detail: String?; var state: String?
        var competitors: [Competitor]?; var broadcasters: [String]?; var event_url: String?
    }
    var kind: String
    var item_id: String
    var channel_id: String?
    var channel_name: String?
    var event: Event?
    var title: String?
    var native_title: String?
    var native_start: String?
    var native_end: String?
    var start: String?
    var end: String?
    var provenance: String?
    var recording_status: String?
    var playback_verified: Bool?
    var id: String { item_id + ":" + kind }
    var displayTitle: String { event?.name ?? title ?? native_title ?? "Sports broadcast" }
    var stateLabel: String { status.label }
    var canOpenChannel: Bool {
        ["LIVE", "ON_NOW", "UPCOMING"].contains(kind) && channel_id?.isEmpty == false
    }

    func isAiring(on date: Date) -> Bool {
        guard canOpenChannel,
              let starts = SportsSchedule.date(native_start ?? start),
              let ends = SportsSchedule.date(native_end ?? end) else { return false }
        return starts <= date && date < ends
    }
}

struct SportsFeed: Codable {
    struct Provider: Codable, Identifiable {
        var name: String; var url: String; var kind: String; var access: String; var action: String
        var id: String { url }
    }
    var schema: Int
    var sports_only: Bool
    var games: [SportsOption]
    var local_broadcasts: [SportsOption]
    var presentation_only: Bool
    var providers: [Provider]?
}

extension SportsSchedule {
    /// Compare the published start and both team names. This can identify a
    /// guide lead for the user, but it cannot establish broadcast rights.
    static func guideCandidates(for game: SportsScoreEvent, from listings: [SportsOption]) -> [SportsOption] {
        guard let start = game.dateValue else { return [] }
        func words(_ title: String) -> String {
            let folded = title.folding(options: [.caseInsensitive, .diacriticInsensitive],
                                       locale: Locale(identifier: "en_US_POSIX"))
            return " " + folded.components(separatedBy: CharacterSet.alphanumerics.inverted)
                .filter { !$0.isEmpty }.joined(separator: " ") + " "
        }
        func aliases(_ team: SportsScoreTeam) -> Set<String> {
            Set([team.name, team.shortName].compactMap { $0 }.map(words).filter { $0.count >= 6 })
        }
        let away = aliases(game.away)
        let home = aliases(game.home)
        let distinctAway = away.subtracting(home)
        let distinctHome = home.subtracting(away)
        guard !distinctAway.isEmpty, !distinctHome.isEmpty else { return [] }
        return sorted(listings.filter { row in
            guard row.provenance == "local_guide", row.canOpenChannel,
                  let scheduled = date(row.native_start), abs(scheduled.timeIntervalSince(start)) <= 30 * 60,
                  let title = row.native_title else { return false }
            let normalized = words(title)
            return distinctAway.contains { normalized.contains($0) }
                && distinctHome.contains { normalized.contains($0) }
        })
    }
}
