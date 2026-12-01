import Foundation
import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor
final class PublicSportsScoreboardTests: XCTestCase {
    private actor Requests {
        var items: [[String: String]] = []
        func record(_ value: [String: String]) { items.append(value) }
        func recorded() -> [[String: String]] { items }
    }

    private func board(league: String = "nhl", eventLeague: String = "nhl",
                       provider: String = "ESPN", schema: Int = 1) throws -> SportsScoreboard {
        let data = Data("""
        {"schema":\(schema),"provider":"\(provider)","fetchedAt":"2026-11-29T13:19:08Z","stale":false,"league":"\(league)","events":[
          {"id":"401892823","league":"\(eventLeague)","name":"Minnesota Wild at Chicago Blackhawks","shortName":"MIN @ CHI",
           "date":"2026-11-29T19:00:00Z","status":{"state":"pre","detail":"Scheduled","period":0,"clock":"0:00"},
           "home":{"id":"4","name":"Chicago Blackhawks","shortName":"Blackhawks","abbreviation":"CHI","score":"0"},
           "away":{"id":"30","name":"Minnesota Wild","shortName":"Wild","abbreviation":"MIN","score":"0"},
           "venue":"United Center","broadcasts":[],"stats":[],"plays":[]}
        ]}
        """.utf8)
        return try JSONDecoder().decode(SportsScoreboard.self, from: data)
    }

    func testFieldsContainOnlyLeagueAndLocalCalendarDate() throws {
        let date = try XCTUnwrap(SportsScoreDate.parse("2026-11-29T00:30:00Z"))
        let western = try XCTUnwrap(TimeZone(secondsFromGMT: -3600))
        let utc = try XCTUnwrap(TimeZone(secondsFromGMT: 0))
        XCTAssertEqual(PublicSportsScoreboard.fields(league: .nhl, date: date, timeZone: western),
                       ["league": "nhl", "date": "2026-11-28"])
        for league in SportsScoreLeague.allCases {
            let fields = PublicSportsScoreboard.fields(league: league, date: date, timeZone: utc)
            XCTAssertEqual(fields, ["league": league.rawValue, "date": "2026-11-29"])
        }
    }

    func testAdapterDecodesSharedContractAndPassesNoAccountOrURL() async throws {
        let expected = try board()
        let requests = Requests()
        let date = try XCTUnwrap(SportsScoreDate.parse("2026-11-29T12:00:00Z"))
        let actual = try await PublicSportsScoreboard.load(league: .nhl, date: date) { fields in
            await requests.record(fields)
            return expected
        }
        let sent = await requests.recorded()
        XCTAssertEqual(sent, [["league": "nhl", "date": SportsScoreDate.key(date)]])
        let game = try XCTUnwrap(actual.events.first)
        XCTAssertEqual(game.id, "401892823")
        XCTAssertEqual(game.home.id, "4")
        XCTAssertEqual(game.home.name, "Chicago Blackhawks")
        XCTAssertEqual(game.away.id, "30")
        XCTAssertEqual(game.date, "2026-11-29T19:00:00Z")
        XCTAssertNotNil(game.dateValue)
        XCTAssertTrue(game.isScheduled)
        XCTAssertNil(game.home.logo)
    }

    func testAdapterRejectsMismatchedContract() async throws {
        for invalid in [try board(league: "nba"), try board(eventLeague: "nba"),
                        try board(provider: "Other"), try board(schema: 2)] {
            do {
                _ = try await PublicSportsScoreboard.load(league: .nhl, date: .now) { _ in invalid }
                XCTFail("Mismatched public response was accepted")
            } catch BluefinError.message(let message) {
                XCTAssertEqual(message, "The sports feed returned a different schedule.")
            }
        }
    }

    func testCancellationBeforeReadDoesNotCallFetcher() async throws {
        let expected = try board()
        let requests = Requests()
        let task = Task {
            withUnsafeCurrentTask { $0?.cancel() }
            return try await PublicSportsScoreboard.load(league: .nhl, date: .now) { fields in
                await requests.record(fields)
                return expected
            }
        }
        do { _ = try await task.value; XCTFail("Cancelled read returned a result") }
        catch is CancellationError {}
        let sent = await requests.recorded()
        XCTAssertTrue(sent.isEmpty)
    }

    func testCancellationWhileReadCompletesDoesNotPublishResult() async throws {
        let expected = try board()
        let task = Task {
            try await PublicSportsScoreboard.load(league: .nhl, date: .now) { _ in
                withUnsafeCurrentTask { $0?.cancel() }
                return expected
            }
        }
        do { _ = try await task.value; XCTFail("Cancelled result escaped the adapter") }
        catch is CancellationError {}
    }

    func testFetcherFailureRemainsFailure() async throws {
        enum FeedFailure: Error { case unavailable }
        do {
            _ = try await PublicSportsScoreboard.load(league: .nhl, date: .now) { _ in
                throw FeedFailure.unavailable
            }
            XCTFail("Provider failure became an empty schedule")
        } catch FeedFailure.unavailable {}
    }

    func testTeamDirectoryUsesPublicIdentityAndNativeDisplayOrdering() async throws {
        let game = try XCTUnwrap(try board().events.first)
        let requests = Requests()
        let directory = PublicSportsScoreboard.TeamDirectory(schema: 1, provider: "ESPN", league: "nhl",
                                                            teams: [game.away, game.home])
        let teams = try await PublicSportsScoreboard.teams(.nhl) { fields in
            await requests.record(fields)
            return directory
        }
        let sent = await requests.recorded()
        XCTAssertEqual(sent, [["league": "nhl"]])
        XCTAssertEqual(teams.map(\.id), ["4", "30"])
        XCTAssertEqual(teams.map { $0.preferenceKey(league: "nhl") }, ["espn:nhl:4", "espn:nhl:30"])
        let wrong = PublicSportsScoreboard.TeamDirectory(schema: 1, provider: "ESPN", league: "nba", teams: [])
        do {
            _ = try await PublicSportsScoreboard.teams(.nhl) { _ in wrong }
            XCTFail("Wrong league team directory was accepted")
        } catch BluefinError.message(let message) {
            XCTAssertEqual(message, "The sports feed returned a different team directory.")
        }
    }

    func testTeamDirectoryCancellationDoesNotPublishResult() async throws {
        let directory = PublicSportsScoreboard.TeamDirectory(schema: 1, provider: "ESPN", league: "nhl", teams: [])
        let task = Task {
            try await PublicSportsScoreboard.teams(.nhl) { _ in
                withUnsafeCurrentTask { $0?.cancel() }
                return directory
            }
        }
        do { _ = try await task.value; XCTFail("Cancelled directory escaped the adapter") }
        catch is CancellationError {}
    }

    /// Invalid selectors exercise the real FFI dispatch without contacting a provider.
    func testFreshBridgeRejectsInvalidPublicReadsBeforeAccountLookup() async throws {
        for operation in ["publicSportsScoreboard", "publicSportsTeams", "publicSportsEvent", "publicSportsStandings"] {
            do {
                let _: SportsScoreboard = try await RustBridge.call(operation, fields: ["league": "invalid"])
                XCTFail("Invalid selector was accepted")
            } catch BluefinError.message(let message) {
                XCTAssertEqual(message, "Invalid public sports request")
            }
        }
    }
}
