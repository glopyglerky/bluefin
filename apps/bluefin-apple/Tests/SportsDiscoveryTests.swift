import Foundation
import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

final class SportsDiscoveryTests: XCTestCase {
    private var request: SportsDiscoveryRequest {
        SportsDiscoveryRequest(operation: .contest, competitionId: "espn:golf:pga", date: "2026-11-29", eventId: "9", contestId: "9")
    }
    private func participant(_ id: String) -> [String: Any] {
        ["id": id, "kind": "athlete", "name": "Fixture competitor " + id, "order": 14,
         "score": "-3", "segments": [["period": 3, "label": "Round 3", "value": "69", "children": [
            ["period": 7, "label": "Hole 7", "value": "4", "children": []]
         ]]], "metrics": [["name": "position", "label": "Position", "value": "T12"]], "members": []]
    }
    private func fixture() -> [String: Any] {
        let status: [String: Any] = ["state": "in", "detail": "Round 3", "completed": false]
        let people = [participant("athlete-21"), participant("athlete-22")]
        return ["schema": 1, "provider": "ESPN", "fetchedAt": "2026-11-29T18:00:00Z", "stale": false,
            "sourceUrl": "https://site.api.espn.com/apis/site/v2/sports/golf/pga/scoreboard?dates=20261129",
            "dataAuthorization": "operatorEvidenceRequired", "availability": "ready", "unsupportedRecords": 0,
            "competition": ["id": "espn:golf:pga", "providerId": "espn", "sport": "golf", "slug": "pga",
                "name": "Fixture Golf", "nameStatus": "publisherName",
                "sourceUrl": "https://sports.core.api.espn.com/v2/sports/golf/leagues/pga?lang=en&region=us",
                "dataAuthorization": "operatorEvidenceRequired"],
            "date": "2026-11-29",
            "event": ["id": "9", "kind": "leaderboard", "name": "Fixture event", "status": status,
                "sourceUrl": "https://www.espn.com/golf/leaderboard?tournamentId=9", "contestCount": 1,
                "participantCount": 147, "participants": people],
            "contest": ["id": "9", "kind": "leaderboard", "name": "Fixture leaderboard", "status": status,
                "participantCount": 147, "participants": people, "state": [:],
                "detailCapabilities": ["summary": false, "stats": "available", "plays": "unsupported",
                    "state": "notReported", "source": "scoreboard"], "stats": [], "plays": [], "drives": []],
            "identity": ["providerId": "espn", "competitionId": "espn:golf:pga", "eventId": "9", "contestId": "9"],
            "coverage": ["event": ["providerId": "espn", "competitionId": "espn:golf:pga", "eventId": "9"],
                "scope": "event", "observedAt": "2026-11-29T18:00:00Z", "playback": "sourceOnly", "offers": []],
            "nextCursor": "cGFnZTI"]
    }
    private func decode(_ value: [String: Any]) throws -> SportsDiscoveryResponse {
        try JSONDecoder().decode(SportsDiscoveryResponse.self, from: JSONSerialization.data(withJSONObject: value))
    }
    func testLeaderboardKeepsFieldSizeProviderOrderActualRankAndNestedScores() throws {
        let response = try decode(fixture())
        XCTAssertNoThrow(try response.validate(for: request))
        let contest = try XCTUnwrap(response.contest)
        XCTAssertEqual(contest.participantCount, 147)
        XCTAssertEqual(contest.participants.count, 2)
        XCTAssertNil(contest.selectionIds)
        XCTAssertEqual(contest.participants[0].order, 14)
        XCTAssertEqual(contest.participants[0].metrics[0].value, "T12")
        XCTAssertEqual(contest.participants[0].segments[0].title, "Round 3")
        XCTAssertEqual(contest.participants[0].segments[0].children[0].title, "Hole 7")
        XCTAssertFalse(contest.detailCapabilities.summary)
        XCTAssertEqual(contest.detailCapabilities.plays, "unsupported")
    }
    func testExactParentContestDateAndCompetitionCannotBeSubstituted() throws {
        let response = try decode(fixture())
        for changed in [
            SportsDiscoveryRequest(operation: .contest, competitionId: "espn:golf:lpga", date: request.date, eventId: "9", contestId: "9"),
            SportsDiscoveryRequest(operation: .contest, competitionId: request.competitionId, date: "2026-11-28", eventId: "9", contestId: "9"),
            SportsDiscoveryRequest(operation: .contest, competitionId: request.competitionId, date: request.date, eventId: "8", contestId: "9"),
            SportsDiscoveryRequest(operation: .contest, competitionId: request.competitionId, date: request.date, eventId: "9", contestId: "8"),
            SportsDiscoveryRequest(operation: .contest, competitionId: request.competitionId, date: request.date, eventId: "9", contestId: "9", participantIds: ["athlete-21", "athlete-22"])
        ] { XCTAssertThrowsError(try response.validate(for: changed)) }
    }
    func testDirectoryAndSummaryRequestsContainOnlyTheirSelectors() throws {
        let fields = try request.fields(cursor: "cGFnZTI")
        XCTAssertEqual(Set(fields.keys), ["competitionId", "date", "eventId", "contestId", "cursor"])
        XCTAssertThrowsError(try SportsDiscoveryRequest(operation: .competition,
            competitionId: "https://example.invalid", date: "2026-11-29").fields())
        XCTAssertThrowsError(try request.fields(cursor: "../other"))
        let leagueCup = SportsDiscoveryRequest(operation: .competition,
            competitionId: "espn:soccer:eng.league_cup", date: "2026-11-29")
        XCTAssertEqual(try leagueCup.fields()["competitionId"] as? String, "espn:soccer:eng.league_cup")
        XCTAssertThrowsError(try SportsDiscoveryRequest(sport: "soc_cer").fields())
        XCTAssertFalse(SportsDiscoveryValidation.date("2026-02-30"))
        XCTAssertTrue(SportsDiscoveryValidation.date("2028-02-29"))
    }
    func testUnknownBaseDiffersFromExplicitlyEmptyBase() throws {
        let state = try JSONDecoder().decode(SportsDiscoveryContest.State.self,
            from: Data(#"{"onFirst":false,"onThird":true,"balls":0}"#.utf8))
        XCTAssertEqual(state.onFirst, false)
        XCTAssertNil(state.onSecond)
        XCTAssertEqual(state.onThird, true)
        XCTAssertEqual(state.balls, 0)
    }
    func testCoverageIsEventScopedAndCannotBecomeAPlaybackGrant() throws {
        var raw = fixture()
        let offer: [String: Any] = ["id": "fixture-offer", "broadcaster": "Fixture broadcaster", "medium": "radio",
            "territory": "unverified", "carriage": "providerListing", "entitlement": "unknown",
            "playback": "sourceOnly", "sourceUrl": "https://www.espn.com/golf/leaderboard?tournamentId=9"]
        var coverage = try XCTUnwrap(raw["coverage"] as? [String: Any]); coverage["offers"] = [offer]; raw["coverage"] = coverage
        XCTAssertNoThrow(try decode(raw).validate(for: request))
        var changed = offer; changed["sourceUrl"] = "https://audio.example.invalid/live.mp3"
        coverage["offers"] = [changed]; raw["coverage"] = coverage
        XCTAssertThrowsError(try decode(raw).validate(for: request))
        changed = offer; changed["territory"] = "verified"; coverage["offers"] = [changed]; raw["coverage"] = coverage
        XCTAssertThrowsError(try decode(raw).validate(for: request))
    }
    func testOversizedAndDuplicateParticipantPagesAreRejected() throws {
        var raw = fixture(); var contest = try XCTUnwrap(raw["contest"] as? [String: Any])
        contest["participants"] = (1...21).map { participant(String($0)) }; raw["contest"] = contest
        XCTAssertThrowsError(try decode(raw).validate(for: request))
        contest["participants"] = [participant("same"), participant("same")]; raw["contest"] = contest
        XCTAssertThrowsError(try decode(raw).validate(for: request))
    }
    func testUnsupportedProviderRecordsRemainDistinctFromNoEvents() throws {
        var raw = fixture(); raw["availability"] = "unsupported"; raw["unsupportedRecords"] = 16
        let response = try decode(raw)
        XCTAssertNoThrow(try response.validate(for: request))
        XCTAssertEqual(response.availability, "unsupported")
        XCTAssertEqual(response.unsupportedRecords, 16)
    }
    func testCancellationAfterFetchDoesNotPublishAResponse() async throws {
        let response = try decode(fixture()), selected = request
        let task = Task {
            try await PublicSportsDiscovery.load(selected) { _, _ in
                withUnsafeCurrentTask { $0?.cancel() }
                return response
            }
        }
        do { _ = try await task.value; XCTFail("A cancelled response escaped") }
        catch is CancellationError {}
    }
    func testProviderFailureDoesNotBecomeAnEmptyCompetition() async throws {
        enum Failure: Error { case offline }
        do {
            _ = try await PublicSportsDiscovery.load(request) { _, _ in throw Failure.offline }
            XCTFail("Provider failure became a successful response")
        } catch Failure.offline {}
    }
    private func page(_ number: Int, next: Bool = true) throws -> SportsDiscoveryResponse {
        var raw = fixture()
        var contest = try XCTUnwrap(raw["contest"] as? [String: Any])
        contest["participants"] = [participant("page-\(number)-a"), participant("page-\(number)-b")]
        raw["contest"] = contest
        raw["nextCursor"] = next ? "page\(number + 1)" as Any : NSNull()
        return try decode(raw)
    }

    private var teamRequest: SportsDiscoveryRequest {
        SportsDiscoveryRequest(operation: .contest, competitionId: "espn:football:nfl",
            date: "2026-11-29", eventId: "99", contestId: "99", participantIds: ["10", "20"])
    }

    private func teamFixture(detail: Bool = false) throws -> SportsDiscoveryResponse {
        var raw = fixture()
        raw["sourceUrl"] = detail
            ? "https://site.api.espn.com/apis/site/v2/sports/football/nfl/summary?event=99"
            : "https://site.api.espn.com/apis/site/v2/sports/football/nfl/scoreboard?dates=20261129"
        raw["competition"] = ["id": "espn:football:nfl", "providerId": "espn", "sport": "football",
            "slug": "nfl", "name": "Fixture football", "nameStatus": "publisherName",
            "sourceUrl": "https://sports.core.api.espn.com/v2/sports/football/leagues/nfl?lang=en&region=us",
            "dataAuthorization": "operatorEvidenceRequired"]
        let people = [("10", "home"), ("20", "away")].map { id, side -> [String: Any] in
            ["id": id, "kind": "team", "name": "Fixture " + side, "side": side,
             "score": "0", "segments": [], "metrics": [], "members": []]
        }
        var event = try XCTUnwrap(raw["event"] as? [String: Any])
        event["id"] = "99"; event["kind"] = "teamMatch"; event["participantCount"] = 2
        event["sourceUrl"] = "https://www.espn.com/nfl/game/_/gameId/99"; event["participants"] = people
        raw["event"] = event
        var contest = try XCTUnwrap(raw["contest"] as? [String: Any])
        contest["id"] = "99"; contest["kind"] = "teamMatch"
        contest["participantCount"] = 2; contest["participants"] = people
        contest["detailCapabilities"] = ["summary": true, "stats": detail ? "available" : "notReported",
            "plays": "notReported", "state": "notReported", "source": detail ? "summary" : "scoreboard"]
        contest["stats"] = detail ? [["name": "firstDowns", "label": "First downs", "home": "8", "away": "6"]] : []
        raw["contest"] = contest
        let identity: [String: Any] = ["providerId": "espn", "competitionId": "espn:football:nfl",
            "eventId": "99", "contestId": "99", "participantIds": ["10", "20"]]
        raw["identity"] = identity
        var coverage = try XCTUnwrap(raw["coverage"] as? [String: Any])
        coverage["event"] = ["providerId": "espn", "competitionId": "espn:football:nfl", "eventId": "99"]
        raw["coverage"] = coverage; raw["nextCursor"] = NSNull()
        return try decode(raw)
    }

    @MainActor func testRetryRequestsTheFailedNextPageAndRetainsLoadedRows() async throws {
        let selected = request
        let script = SportsDiscoveryFetchScript(responses: [
            SportsDiscoveryFetchScript.key(selected, nil): try page(0),
            SportsDiscoveryFetchScript.key(selected, "page1"): try page(1)
        ])
        await script.failNext(selected, cursor: "page1")
        let store = SportsDiscoveryStore(fetch: { try await script.fetch($0, cursor: $1) })
        await store.activate(selected, current: { true })
        await store.move(1, current: { true })
        XCTAssertNotNil(store.failure)
        XCTAssertEqual(store.participants.map(\.id), ["page-0-a", "page-0-b"])
        await store.retry(current: { true })
        XCTAssertNil(store.failure)
        XCTAssertEqual(store.participants.map(\.id), ["page-0-a", "page-0-b", "page-1-a", "page-1-b"])
        let calls = await script.calls
        XCTAssertEqual(calls, [SportsDiscoveryFetchScript.key(selected, nil),
            SportsDiscoveryFetchScript.key(selected, "page1"), SportsDiscoveryFetchScript.key(selected, "page1")])
    }

    @MainActor func testResidentWindowIsBoundedAndEarlierPagesCanBeRecovered() async throws {
        let selected = request
        var pages: [String: SportsDiscoveryResponse] = [:]
        for number in 0...5 {
            pages[SportsDiscoveryFetchScript.key(selected, number == 0 ? nil : "page\(number)")] = try page(number, next: number < 5)
        }
        let script = SportsDiscoveryFetchScript(responses: pages)
        let store = SportsDiscoveryStore(fetch: { try await script.fetch($0, cursor: $1) })
        await store.activate(selected, current: { true })
        for _ in 1...5 { await store.move(1, current: { true }) }
        XCTAssertEqual(store.visiblePageCount, 4)
        XCTAssertEqual(store.firstPage, 2); XCTAssertEqual(store.page, 5)
        XCTAssertEqual(store.participants.count, 8)
        XCTAssertFalse(store.canNext)
        await store.move(-1, current: { true })
        XCTAssertNil(store.failure)
        XCTAssertEqual(store.firstPage, 1)
        XCTAssertEqual(store.participants.map(\.id), ["page-1-a", "page-1-b"])
        await store.move(1, current: { true })
        XCTAssertEqual(store.participants.map(\.id), ["page-1-a", "page-1-b", "page-2-a", "page-2-b"])
    }

    @MainActor func testLatePreviousSelectionCannotReplaceCurrentSelection() async throws {
        let old = request
        var next = old; next.date = "2026-11-28"
        var raw = fixture(); raw["date"] = next.date
        raw["sourceUrl"] = "https://site.api.espn.com/apis/site/v2/sports/golf/pga/scoreboard?dates=20261128"
        let script = SportsDiscoveryFetchScript(responses: [
            SportsDiscoveryFetchScript.key(old, nil): try page(0),
            SportsDiscoveryFetchScript.key(next, nil): try decode(raw)
        ])
        await script.holdNext(old)
        let store = SportsDiscoveryStore(fetch: { try await script.fetch($0, cursor: $1) })
        let previous = Task { await store.activate(old, current: { true }) }
        await script.waitForHold()
        await store.activate(next, current: { true })
        await script.release()
        await previous.value
        XCTAssertEqual(store.response?.date, next.date)
        XCTAssertNil(store.failure)
        XCTAssertFalse(store.loading)
    }

    @MainActor func testOptionalSummaryFailureKeepsPreviousDetailsAcrossBaseRefresh() async throws {
        let selected = teamRequest
        var detailed = selected; detailed.detail = true
        let script = SportsDiscoveryFetchScript(responses: [
            SportsDiscoveryFetchScript.key(selected, nil): try teamFixture(),
            SportsDiscoveryFetchScript.key(detailed, nil): try teamFixture(detail: true)
        ])
        let store = SportsDiscoveryStore(fetch: { try await script.fetch($0, cursor: $1) })
        await store.activate(selected, current: { true })
        await store.loadDetails(current: { true })
        XCTAssertEqual(store.details?.contest?.stats.first?.home, "8")
        await store.activate(selected, current: { true })
        XCTAssertEqual(store.details?.contest?.stats.first?.home, "8")
        await script.failNext(detailed, cursor: nil)
        await store.loadDetails(current: { true })
        XCTAssertNotNil(store.detailFailure)
        XCTAssertEqual(store.details?.contest?.stats.first?.home, "8")
        XCTAssertTrue(store.isStale)
    }

    @MainActor func testDuplicateContinuationRowsCannotReplaceTheLastGoodWindow() async throws {
        let selected = request
        let script = SportsDiscoveryFetchScript(responses: [
            SportsDiscoveryFetchScript.key(selected, nil): try page(0),
            SportsDiscoveryFetchScript.key(selected, "page1"): try page(0)
        ])
        let store = SportsDiscoveryStore(fetch: { try await script.fetch($0, cursor: $1) })
        await store.activate(selected, current: { true })
        await store.move(1, current: { true })
        XCTAssertNotNil(store.failure)
        XCTAssertEqual(store.visiblePageCount, 1)
        XCTAssertEqual(store.participants.map(\.id), ["page-0-a", "page-0-b"])
    }

    func testSummaryCapabilityRequiresTheExactNumericTwoTeamParentContest() throws {
        var selected = teamRequest; selected.detail = true
        XCTAssertNoThrow(try selected.fields())
        XCTAssertNoThrow(try teamFixture(detail: true).validate(for: selected))
        selected.eventId = "100"
        XCTAssertThrowsError(try selected.fields())
        var golf = request; golf.detail = true
        XCTAssertThrowsError(try golf.fields())
        var raw = fixture()
        var contest = try XCTUnwrap(raw["contest"] as? [String: Any])
        var capability = try XCTUnwrap(contest["detailCapabilities"] as? [String: Any])
        capability["summary"] = true; contest["detailCapabilities"] = capability; raw["contest"] = contest
        XCTAssertThrowsError(try decode(raw).validate(for: request))
        XCTAssertFalse(SportsDiscoveryValidation.identifier("99\n"))
        XCTAssertFalse(SportsDiscoveryValidation.cursor("abc\n"))
    }

    func testPublisherEventLinkCannotCollideAcrossSports() {
        XCTAssertNotNil(SportsDiscoveryValidation.eventURL("https://www.espn.com/nfl/game/_/gameId/99",
            eventId: "99", competitionId: "espn:football:nfl"))
        XCTAssertNil(SportsDiscoveryValidation.eventURL("https://www.espn.com/nba/game/_/gameId/99",
            eventId: "99", competitionId: "espn:football:nfl"))
    }

}

private actor SportsDiscoveryFetchScript {
    enum Failure: Error { case offline, missingFixture }
    private let responses: [String: SportsDiscoveryResponse]
    private var failures = Set<String>()
    private var holdKey: String?
    private var held: CheckedContinuation<Void, Never>?
    private var holdWaiter: CheckedContinuation<Void, Never>?
    private(set) var calls: [String] = []
    init(responses: [String: SportsDiscoveryResponse]) { self.responses = responses }
    nonisolated static func key(_ request: SportsDiscoveryRequest, _ cursor: String?) -> String {
        request.key + "@" + (cursor ?? "first")
    }
    func failNext(_ request: SportsDiscoveryRequest, cursor: String?) {
        failures.insert(Self.key(request, cursor))
    }
    func holdNext(_ request: SportsDiscoveryRequest) { holdKey = Self.key(request, nil) }
    func waitForHold() async {
        if held != nil { return }
        await withCheckedContinuation { holdWaiter = $0 }
    }
    func release() { held?.resume(); held = nil }
    func fetch(_ request: SportsDiscoveryRequest, cursor: String?) async throws -> SportsDiscoveryResponse {
        let key = Self.key(request, cursor); calls.append(key)
        if holdKey == key {
            holdKey = nil
            await withCheckedContinuation { continuation in
                held = continuation; holdWaiter?.resume(); holdWaiter = nil
            }
        }
        if failures.remove(key) != nil { throw Failure.offline }
        guard let response = responses[key] else { throw Failure.missingFixture }
        return response
    }
}
