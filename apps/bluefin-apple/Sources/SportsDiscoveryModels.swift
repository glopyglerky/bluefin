import Foundation

enum SportsDiscoveryOperation: String, Sendable {
    case directory = "publicSportsDirectory"
    case info = "publicSportsCompetitionInfo"
    case competition = "publicSportsCompetition"
    case event = "publicSportsEventContests"
    case contest = "publicSportsContest"
}

struct SportsDiscoveryRequest: Equatable, Sendable {
    var operation: SportsDiscoveryOperation = .directory
    var sport: String?
    var competitionId: String?
    var date: String?
    var eventId: String?
    var contestId: String?
    var participantIds: [String]?
    var detail = false

    var key: String {
        [operation.rawValue, sport ?? "", competitionId ?? "", date ?? "", eventId ?? "",
         contestId ?? "", participantIds?.joined(separator: "/") ?? "", String(detail)].joined(separator: "|")
    }
    var polls: Bool { operation == .competition || operation == .event || operation == .contest }

    var supportsSummary: Bool {
        guard operation == .contest, let competitionId,
              SportsDiscoveryValidation.competition(competitionId),
              ["football", "basketball", "baseball", "hockey", "soccer"].contains(String(competitionId.split(separator: ":")[1])),
              let eventId, eventId == contestId, SportsDiscoveryValidation.numericID(eventId),
              let participantIds, participantIds.count == 2, Set(participantIds).count == 2,
              participantIds.allSatisfy(SportsDiscoveryValidation.numericID) else { return false }
        return true
    }

    func fields(cursor: String? = nil) throws -> [String: Any] {
        guard !detail || supportsSummary else { throw SportsDiscoveryValidation.failure() }
        var result: [String: Any] = [:]
        if operation == .directory {
            if let sport {
                guard SportsDiscoveryValidation.slug(sport) else { throw SportsDiscoveryValidation.failure() }
                result["sport"] = sport
            }
        } else {
            guard let competitionId, SportsDiscoveryValidation.competition(competitionId) else {
                throw SportsDiscoveryValidation.failure()
            }
            result["competitionId"] = competitionId
            if operation != .info {
                guard let date, SportsDiscoveryValidation.date(date) else { throw SportsDiscoveryValidation.failure() }
                result["date"] = date
            }
            if operation == .event || operation == .contest {
                guard let eventId, SportsDiscoveryValidation.identifier(eventId) else { throw SportsDiscoveryValidation.failure() }
                result["eventId"] = eventId
            }
            if operation == .contest {
                guard let contestId, SportsDiscoveryValidation.identifier(contestId) else { throw SportsDiscoveryValidation.failure() }
                result["contestId"] = contestId
                if let participantIds {
                    guard participantIds.count == 2, Set(participantIds).count == 2,
                          participantIds.allSatisfy(SportsDiscoveryValidation.identifier) else { throw SportsDiscoveryValidation.failure() }
                    result["participantIds"] = participantIds
                }
                if detail { result["detail"] = true }
            }
        }
        if let cursor {
            guard operation != .info, SportsDiscoveryValidation.cursor(cursor) else { throw SportsDiscoveryValidation.failure() }
            result["cursor"] = cursor
        }
        return result
    }
}

enum SportsDiscoveryValidation {
    static func failure() -> BluefinError { .message("The sports response no longer matches this selection. Refresh and try again.") }
    static func matches(_ value: String, _ pattern: String) -> Bool {
        guard let range = value.range(of: pattern, options: .regularExpression) else { return false }
        return range == value.startIndex..<value.endIndex
    }
    static func slug(_ value: String, dotted: Bool = false) -> Bool {
        matches(value, dotted ? "^[a-z0-9][a-z0-9._-]{0,63}$" : "^[a-z0-9][a-z0-9-]{0,63}$")
            && !value.contains("..") && !value.hasSuffix(".")
    }
    static func identifier(_ value: String) -> Bool { matches(value, "^[A-Za-z0-9_-]{1,64}$") }
    static func numericID(_ value: String) -> Bool { matches(value, "^[0-9]{1,20}$") }
    static func cursor(_ value: String) -> Bool { matches(value, "^[A-Za-z0-9_-]{1,1024}$") }
    static func competition(_ value: String) -> Bool {
        let parts = value.split(separator: ":", omittingEmptySubsequences: false)
        return parts.count == 3 && parts[0] == "espn" && slug(String(parts[1])) && slug(String(parts[2]), dotted: true)
    }
    static func text(_ value: String, limit: Int) -> Bool {
        !value.isEmpty && value.utf8.count <= limit && !value.unicodeScalars.contains { CharacterSet.controlCharacters.contains($0) }
    }
    static func optional(_ value: String?, limit: Int) -> Bool { value.map { text($0, limit: limit) } ?? true }
    static func date(_ value: String) -> Bool {
        guard matches(value, "^[0-9]{4}-[0-9]{2}-[0-9]{2}$"),
              let year = Int(value.prefix(4)), (1900...2200).contains(year) else { return false }
        let formatter = DateFormatter()
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(secondsFromGMT: 0)
        formatter.dateFormat = "yyyy-MM-dd"; formatter.isLenient = false
        return formatter.date(from: value).map { formatter.string(from: $0) == value } ?? false
    }
    static func source(_ raw: String, request: SportsDiscoveryRequest) -> Bool {
        guard let parts = URLComponents(string: raw), parts.scheme == "https", parts.port == nil,
              parts.user == nil, parts.password == nil, parts.fragment == nil,
              raw.utf8.count <= 1024, !raw.contains("%"), !raw.contains("\\"),
              !parts.path.contains("..") else { return false }
        if request.operation == .directory {
            let path = "/v2/sports" + (request.sport.map { "/\($0)/leagues" } ?? "")
            guard parts.host == "sports.core.api.espn.com", parts.path == path,
                  let query = parts.queryItems, query.count == 2,
                  query.first(where: { $0.name == "limit" })?.value == "20",
                  let pageText = query.first(where: { $0.name == "page" })?.value,
                  let page = Int(pageText), (1...5000).contains(page) else { return false }
            return true
        }
        guard let id = request.competitionId else { return false }
        let path = id.split(separator: ":").dropFirst().joined(separator: "/")
        if request.operation == .info {
            return raw == "https://sports.core.api.espn.com/v2/sports/" + path.replacingOccurrences(of: "/", with: "/leagues/", options: [], range: path.range(of: "/")) + "?lang=en&region=us"
        }
        let expected = request.detail
            ? "https://site.api.espn.com/apis/site/v2/sports/\(path)/summary?event=\(request.contestId ?? "")"
            : "https://site.api.espn.com/apis/site/v2/sports/\(path)/scoreboard?dates=\((request.date ?? "").replacingOccurrences(of: "-", with: ""))"
        return raw == expected
    }
    static func eventURL(_ raw: String?, eventId: String, competitionId: String?) -> URL? {
        guard let raw, raw.utf8.count <= 1024, raw.utf8.allSatisfy({ $0 >= 33 && $0 <= 126 }),
              !raw.contains("%"), !raw.contains("\\"), !raw.contains(".."),
              let parts = URLComponents(string: raw), parts.scheme == "https", parts.host == "www.espn.com",
              parts.port == nil, parts.user == nil, parts.password == nil, parts.fragment == nil else { return nil }
        guard let competitionId, competition(competitionId) else { return nil }
        let key = competitionId.split(separator: ":").map(String.init)
        let sport = key[1], slug = key[2]
        let segments = parts.path.split(separator: "/").map(String.init)
        let prefix = segments.first ?? ""
        let permitted: Bool
        switch sport {
        case "soccer", "rugby", "tennis", "golf", "mma": permitted = prefix == sport
        case "australian-football": permitted = prefix == "afl"
        case "racing": permitted = prefix == slug || prefix == "racing"
        default: permitted = prefix == slug || prefix == sport
        }
        guard permitted else { return nil }
        if sport == "golf", parts.path == "/golf/leaderboard", parts.query == "tournamentId=" + eventId { return parts.url }
        guard parts.query == nil else { return nil }
        for index in segments.indices.dropLast() {
            if ["gameId", "eventId", "id"].contains(segments[index]), segments[index + 1] == eventId { return parts.url }
        }
        return nil
    }
}

struct SportsDiscoveryRecord: Decodable, Identifiable, Sendable {
    let id: String
    let providerId: String
    let sport: String
    let name: String
    let sourceUrl: String
    let dataAuthorization: String
    let slug: String?
    let nameStatus: String?
    let abbreviation: String?
    let legacyLeague: String?
    func valid(competition: Bool) -> Bool {
        guard providerId == "espn", SportsDiscoveryValidation.slug(sport),
              SportsDiscoveryValidation.text(name, limit: 256),
              SportsDiscoveryValidation.optional(abbreviation, limit: 64),
              dataAuthorization == "operatorEvidenceRequired" else { return false }
        if let legacyLeague {
            let canonical = ["nhl": "espn:hockey:nhl", "nfl": "espn:football:nfl",
                "nba": "espn:basketball:nba", "mlb": "espn:baseball:mlb", "wnba": "espn:basketball:wnba",
                "epl": "espn:soccer:eng.1", "mls": "espn:soccer:usa.1"]
            guard canonical[legacyLeague] == id else { return false }
        }
        if competition {
            guard let slug, SportsDiscoveryValidation.slug(slug, dotted: true), id == "espn:\(sport):\(slug)",
                  ["publisherName", "providerKey"].contains(nameStatus ?? "") else { return false }
            return sourceUrl == "https://sports.core.api.espn.com/v2/sports/\(sport)/leagues/\(slug)?lang=en&region=us"
        }
        return id == "espn:" + sport && sourceUrl == "https://sports.core.api.espn.com/v2/sports/" + sport
    }
}

struct SportsDiscoveryStatus: Decodable, Sendable {
    let state: String
    let detail: String?
    let period: Int?
    let clock: String?
    let completed: Bool?
    var label: String {
        detail ?? (state == "in" ? "Live" : state == "pre" ? "Scheduled" : state == "post" ? "Completed" : "Status not reported")
    }
    var valid: Bool {
        ["pre", "in", "post", "unknown"].contains(state) && (period.map { (0...10000).contains($0) } ?? true)
            && (detail.map { SportsDiscoveryValidation.text($0, limit: 256) } ?? true)
            && (clock.map { SportsDiscoveryValidation.text($0, limit: 64) } ?? true)
    }
}

struct SportsDiscoverySegment: Decodable, Sendable {
    let period: Int?
    let label: String?
    let value: String
    let tiebreak: String?
    let winner: Bool?
    let children: [SportsDiscoverySegment]
    var title: String { label ?? period.map { "Period \($0)" } ?? "Reported score" }
    func validate(depth: Int, count: inout Int) -> Bool {
        count += 1
        guard depth <= 2, count <= 256, children.count <= 100,
              SportsDiscoveryValidation.text(value, limit: 64),
              period.map({ (0...10000).contains($0) }) ?? true,
              label.map({ SportsDiscoveryValidation.text($0, limit: 64) }) ?? true,
              SportsDiscoveryValidation.optional(tiebreak, limit: 32) else { return false }
        for child in children { if !child.validate(depth: depth + 1, count: &count) { return false } }
        return true
    }
}

struct SportsDiscoveryParticipant: Decodable, Identifiable, Sendable {
    struct Metric: Decodable, Sendable { let name: String; let label: String; let value: String }
    struct Member: Decodable, Sendable { let id: String?; let name: String }
    let id: String
    let kind: String
    let name: String
    let abbreviation: String?
    let shortName: String?
    let side: String?
    let order: Int?
    let score: String?
    let winner: Bool?
    let segments: [SportsDiscoverySegment]
    let metrics: [Metric]
    let members: [Member]
    let logo: String?
    var valid: Bool {
        guard SportsDiscoveryValidation.identifier(id), ["team", "athlete", "roster"].contains(kind),
              SportsDiscoveryValidation.text(name, limit: 256), metrics.count <= 20, members.count <= 4,
              segments.count <= 100, side.map({ ["home", "away"].contains($0) }) ?? true,
              SportsDiscoveryValidation.optional(abbreviation, limit: 32),
              SportsDiscoveryValidation.optional(shortName, limit: 128),
              order.map({ (0...10000).contains($0) }) ?? true,
              logo.map({ SportsLogoResource.publicURL($0) != nil }) ?? true,
              score.map({ SportsDiscoveryValidation.text($0, limit: 64) }) ?? true,
              metrics.allSatisfy({ SportsDiscoveryValidation.text($0.name, limit: 96)
                && SportsDiscoveryValidation.text($0.label, limit: 128) && SportsDiscoveryValidation.text($0.value, limit: 128) }),
              Set(metrics.map(\.name)).count == metrics.count,
              members.allSatisfy({ SportsDiscoveryValidation.text($0.name, limit: 256)
                && ($0.id.map(SportsDiscoveryValidation.identifier) ?? true) }) else { return false }
        var count = 0
        return segments.allSatisfy { $0.validate(depth: 0, count: &count) }
    }
}

struct SportsDiscoveryEvent: Decodable, Identifiable, Sendable {
    let id: String
    let kind: String
    let name: String
    let date: String?
    let endDate: String?
    let status: SportsDiscoveryStatus
    let sourceUrl: String?
    let contestCount: Int
    let participantCount: Int?
    let participants: [SportsDiscoveryParticipant]
    func valid(competitionId: String) -> Bool {
        SportsDiscoveryValidation.identifier(id) && SportsDiscoveryValidation.text(name, limit: 256)
            && ["teamMatch", "athleteMatch", "leaderboard", "tournament", "unsupported"].contains(kind)
            && status.valid && (0...512).contains(contestCount) && participants.count <= 2
            && (participantCount.map { (0...512).contains($0) } ?? true)
            && participants.allSatisfy(\.valid) && Set(participants.map(\.id)).count == participants.count
            && (date.map { SportsScoreDate.parse($0) != nil } ?? true)
            && (endDate.map { SportsScoreDate.parse($0) != nil } ?? true)
            && (sourceUrl.map { SportsDiscoveryValidation.eventURL($0, eventId: id, competitionId: competitionId) != nil } ?? true)
    }
}

struct SportsDiscoveryContest: Decodable, Identifiable, Sendable {
    struct Grouping: Decodable, Sendable { let id: String?; let name: String? }
    struct State: Decodable, Sendable {
        let possessionParticipantId: String?
        let downAndDistance: String?
        let yardsToEndzone: Int?
        let balls: Int?
        let strikes: Int?
        let outs: Int?
        let onFirst: Bool?
        let onSecond: Bool?
        let onThird: Bool?
        var hasValue: Bool {
            possessionParticipantId != nil || downAndDistance != nil || yardsToEndzone != nil
                || balls != nil || strikes != nil || outs != nil || onFirst != nil || onSecond != nil || onThird != nil
        }
    }
    struct Capabilities: Decodable, Sendable {
        let summary: Bool
        let stats: String
        let plays: String
        let state: String
        let source: String
    }
    let id: String
    let kind: String
    let name: String?
    let grouping: Grouping?
    let date: String?
    let endDate: String?
    let status: SportsDiscoveryStatus
    let round: String?
    let participantCount: Int
    let participants: [SportsDiscoveryParticipant]
    let state: State
    let detailCapabilities: Capabilities
    let stats: [SportsScoreEvent.Statistic]
    let plays: [SportsScoreEvent.Play]
    let latestPlay: SportsScoreEvent.Play?
    let reportedState: SportsGameProgression.State?
    let football: SportsGameProgression.Football?
    let drives: [SportsFootballDrive]
    var selectionIds: [String]? {
        ["teamMatch", "athleteMatch"].contains(kind) && participants.count == 2 ? participants.map(\.id) : nil
    }
    func valid(preview: Bool, sport: String) -> Bool {
        guard SportsDiscoveryValidation.identifier(id), status.valid,
              ["teamMatch", "athleteMatch", "leaderboard", "unsupported"].contains(kind),
              (0...512).contains(participantCount), participants.count <= (preview ? 2 : 20),
              participants.count <= participantCount, participants.allSatisfy(\.valid),
              Set(participants.map(\.id)).count == participants.count, stats.count <= 50,
              plays.count <= 1000, drives.count <= 64, latestPlay == plays.last,
              SportsDiscoveryValidation.optional(name, limit: 256),
              SportsDiscoveryValidation.optional(round, limit: 128),
              SportsDiscoveryValidation.optional(grouping?.id, limit: 64),
              SportsDiscoveryValidation.optional(grouping?.name, limit: 128),
              SportsDiscoveryValidation.optional(state.downAndDistance, limit: 128),
              date.map({ SportsScoreDate.parse($0) != nil }) ?? true,
              endDate.map({ SportsScoreDate.parse($0) != nil }) ?? true,
              stats.allSatisfy(Self.validStatistic),
              ["available", "notReported"].contains(detailCapabilities.stats),
              ["available", "notReported", "unsupported"].contains(detailCapabilities.plays),
              ["available", "notReported"].contains(detailCapabilities.state),
              ["scoreboard", "summary"].contains(detailCapabilities.source) else { return false }
        if ["teamMatch", "athleteMatch"].contains(kind), participantCount != 2 { return false }
        if kind == "teamMatch", participants.map(\.side) != [Optional("home"), Optional("away")] { return false }
        let ids = Set(participants.map(\.id))
        guard state.possessionParticipantId.map({ status.state == "in" && ids.contains($0) }) ?? true,
              state.yardsToEndzone.map({ (0...100).contains($0) }) ?? true,
              state.balls.map({ (0...4).contains($0) }) ?? true,
              state.strikes.map({ (0...3).contains($0) }) ?? true,
              state.outs.map({ (0...3).contains($0) }) ?? true,
              status.state == "in" || !state.hasValue,
              plays.allSatisfy({ SportsDiscoveryValidation.matches($0.id, "^[0-9]{1,20}$")
                && SportsDiscoveryValidation.text($0.text, limit: 2048)
                && SportsDiscoveryValidation.optional($0.clock, limit: 64)
                && SportsDiscoveryValidation.optional($0.homeScore, limit: 64)
                && SportsDiscoveryValidation.optional($0.awayScore, limit: 64)
                && ($0.period.map { (0...50).contains($0) } ?? true)
                && ($0.teamId.map(ids.contains) ?? true) }),
              Set(plays.map(\.id)).count == plays.count else { return false }
        let playIDs = Set(plays.map(\.id))
        var groupedPlays = Set<String>()
        guard Set(drives.map(\.id)).count == drives.count,
              drives.allSatisfy({ drive in
                sport == "football" && SportsDiscoveryValidation.numericID(drive.id)
                    && (drive.teamId.map(ids.contains) ?? true)
                    && SportsDiscoveryValidation.optional(drive.description, limit: 240)
                    && SportsDiscoveryValidation.optional(drive.result, limit: 64)
                    && !drive.playIds.isEmpty && drive.playIds.count <= 1000
                    && drive.playIds.allSatisfy { playIDs.contains($0) && groupedPlays.insert($0).inserted }
              }) else { return false }
        if let reportedState {
            guard reportedState.sport == sport, reportedState.phase == status.state,
                  reportedState.latestPlay.map({ $0 == latestPlay }) ?? true,
                  reportedState.possessionTeamId.map({ status.state == "in" && ids.contains($0) }) ?? true,
                  (reportedState.metrics?.count ?? 0) <= 6,
                  reportedState.metrics?.allSatisfy(Self.validStatistic) ?? true,
                  reportedState.baseball.map({ sport == "baseball" && $0.valid && $0.playId == latestPlay?.id }) ?? true else { return false }
        }
        if let football {
            guard sport == "football", status.state == "in", ids.contains(football.possessionTeamId),
                  (0...100).contains(football.yardsToEndzone),
                  SportsDiscoveryValidation.text(football.downAndDistance, limit: 256) else { return false }
            if let first = football.firstDown {
                guard (1...100).contains(football.yardsToEndzone),
                      (1...football.yardsToEndzone).contains(first.yardsToGain),
                      first.yardsToEndzone == football.yardsToEndzone - first.yardsToGain else { return false }
            }
        }
        return true
    }
    private static func validStatistic(_ value: SportsScoreEvent.Statistic) -> Bool {
        SportsDiscoveryValidation.text(value.name, limit: 256)
            && SportsDiscoveryValidation.text(value.label, limit: 512)
            && SportsDiscoveryValidation.optional(value.home, limit: 512)
            && SportsDiscoveryValidation.optional(value.away, limit: 512)
    }
}

struct SportsDiscoveryCoverage: Decodable, Sendable {
    struct Event: Decodable, Sendable { let providerId: String; let competitionId: String; let eventId: String }
    struct Offer: Decodable, Identifiable, Sendable {
        let id: String; let broadcaster: String; let medium: String
        let reportedCountry: String?; let market: String?; let language: String?
        let territory: String; let carriage: String; let entitlement: String; let playback: String; let sourceUrl: String
    }
    let event: Event
    let scope: String
    let observedAt: String
    let playback: String
    let offers: [Offer]
    func valid(request: SportsDiscoveryRequest, selected: SportsDiscoveryEvent) -> Bool {
        event.providerId == "espn" && event.competitionId == request.competitionId && event.eventId == selected.id
            && scope == "event" && playback == "sourceOnly" && SportsScoreDate.parse(observedAt) != nil
            && offers.count <= 32 && Set(offers.map(\.id)).count == offers.count
            && offers.allSatisfy { offer in
                SportsDiscoveryValidation.text(offer.id, limit: 100)
                    && SportsDiscoveryValidation.text(offer.broadcaster, limit: 160)
                    && ["television", "radio", "online", "unknown"].contains(offer.medium)
                    && offer.territory == "unverified" && offer.carriage == "providerListing"
                    && offer.entitlement == "unknown" && offer.playback == "sourceOnly"
                    && offer.sourceUrl == selected.sourceUrl
                    && SportsDiscoveryValidation.optional(offer.market, limit: 64)
                    && SportsDiscoveryValidation.optional(offer.language, limit: 16)
                    && (offer.reportedCountry.map { SportsDiscoveryValidation.matches($0, "^[A-Z]{2}$") } ?? true)
                    && SportsDiscoveryValidation.eventURL(offer.sourceUrl, eventId: selected.id, competitionId: request.competitionId) != nil
            }
    }
}

struct SportsDiscoveryResponse: Decodable, Sendable {
    struct Identity: Decodable, Sendable {
        let providerId: String; let competitionId: String; let eventId: String
        let contestId: String; let participantIds: [String]?
    }
    let schema: Int
    let provider: String
    let fetchedAt: String
    let stale: Bool
    let sourceUrl: String
    let dataAuthorization: String
    let availability: String
    let unsupportedRecords: Int?
    let kind: String?
    let sport: String?
    let items: [SportsDiscoveryRecord]?
    let competition: SportsDiscoveryRecord?
    let date: String?
    let events: [SportsDiscoveryEvent]?
    let event: SportsDiscoveryEvent?
    let contests: [SportsDiscoveryContest]?
    let contest: SportsDiscoveryContest?
    let identity: Identity?
    let coverage: SportsDiscoveryCoverage?
    let total: Int?
    let nextCursor: String?

    func validate(for request: SportsDiscoveryRequest) throws {
        guard schema == 1, provider == "ESPN", dataAuthorization == "operatorEvidenceRequired",
              let fetched = SportsScoreDate.parse(fetchedAt), fetched.timeIntervalSinceNow <= 300,
              SportsDiscoveryValidation.source(sourceUrl, request: request),
              ["ready", "empty", "partial", "unsupported"].contains(availability),
              nextCursor.map(SportsDiscoveryValidation.cursor) ?? true,
              unsupportedRecords.map({ (0...512).contains($0) }) ?? true else { throw SportsDiscoveryValidation.failure() }
        if request.operation == .directory {
            guard kind == (request.sport == nil ? "sports" : "competitions"), sport == request.sport,
                  let items, items.count <= 20, let total, (items.count...100000).contains(total),
                  Set(items.map(\.id)).count == items.count,
                  items.allSatisfy({ $0.valid(competition: request.sport != nil) && (request.sport == nil || $0.sport == request.sport) }) else { throw SportsDiscoveryValidation.failure() }
            return
        }
        guard let competition, competition.valid(competition: true), competition.id == request.competitionId else { throw SportsDiscoveryValidation.failure() }
        if request.operation == .info { return }
        guard date == request.date else { throw SportsDiscoveryValidation.failure() }
        if request.operation == .competition {
            guard let events, events.count <= 20, let total, (events.count...512).contains(total),
                  events.allSatisfy({ $0.valid(competitionId: competition.id) }), Set(events.map(\.id)).count == events.count else { throw SportsDiscoveryValidation.failure() }
            return
        }
        guard let event, event.valid(competitionId: competition.id), event.id == request.eventId,
              let coverage, coverage.valid(request: request, selected: event) else { throw SportsDiscoveryValidation.failure() }
        if request.operation == .event {
            guard let contests, contests.count <= 20, let total, (contests.count...512).contains(total),
                  contests.allSatisfy({ $0.valid(preview: true, sport: competition.sport) }),
                  Set(contests.map(\.id)).count == contests.count else { throw SportsDiscoveryValidation.failure() }
        } else {
            guard let contest, contest.id == request.contestId, contest.valid(preview: false, sport: competition.sport),
                  let identity, identity.providerId == "espn", identity.competitionId == competition.id,
                  identity.eventId == event.id, identity.contestId == contest.id,
                  identity.participantIds == request.participantIds,
                  contest.selectionIds == request.participantIds else { throw SportsDiscoveryValidation.failure() }
            guard !request.detail || (contest.detailCapabilities.summary && contest.detailCapabilities.source == "summary") else {
                throw SportsDiscoveryValidation.failure()
            }
        }
        for item in contests ?? contest.map({ [$0] }) ?? [] {
            if item.detailCapabilities.summary {
                let selection = SportsDiscoveryRequest(operation: .contest, competitionId: competition.id,
                    date: request.date, eventId: event.id, contestId: item.id, participantIds: item.selectionIds)
                guard item.kind == "teamMatch", selection.supportsSummary else { throw SportsDiscoveryValidation.failure() }
            }
        }
    }
    var isStale: Bool { stale || (SportsScoreDate.parse(fetchedAt).map { Date().timeIntervalSince($0) > 120 } ?? true) }
}

enum PublicSportsDiscovery {
    static func load(_ request: SportsDiscoveryRequest, cursor: String? = nil,
                     fetch: (@Sendable (SportsDiscoveryRequest, String?) async throws -> SportsDiscoveryResponse)? = nil) async throws -> SportsDiscoveryResponse {
        _ = try request.fields(cursor: cursor)
        try Task.checkCancellation()
        let result: SportsDiscoveryResponse
        if let fetch { result = try await fetch(request, cursor) }
        else { result = try await RustBridge.call(request.operation.rawValue, fields: request.fields(cursor: cursor)) }
        try Task.checkCancellation()
        try result.validate(for: request)
        return result
    }
}
