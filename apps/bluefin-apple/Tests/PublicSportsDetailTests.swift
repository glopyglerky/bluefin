import Foundation
import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor
final class PublicSportsDetailTests: XCTestCase {
    private enum Failure: Error { case unexpectedFetch, wrongSelection }

    private func event(id: String = "401892824", league: String = "nhl",
                       home: String = "1", away: String = "22", state: String = "pre",
                       plays: String = "[]") throws -> SportsScoreEvent {
        try JSONDecoder().decode(SportsScoreEvent.self, from: Data("""
        {"id":"\(id)","league":"\(league)","name":"Vancouver at Boston","shortName":"VAN @ BOS",
         "date":"2026-11-29T22:00:00Z","status":{"state":"\(state)"},
         "home":{"id":"\(home)","name":"Boston Bruins"},"away":{"id":"\(away)","name":"Vancouver Canucks"},
         "venue":"TD Garden","broadcasts":[],"stats":[],"plays":\(plays)}
        """.utf8))
    }

    private func detail(_ event: SportsScoreEvent, schema: Int = 1,
                        provider: String = "ESPN", league: String = "nhl") -> SportsScoreDetail {
        SportsScoreDetail(schema: schema, provider: provider, fetchedAt: "2026-11-29T13:00:00Z",
                          stale: false, league: league, event: event, players: nil, progression: nil, drives: nil)
    }

    func testProviderGameStateKeepsMissingBasesUnknownAndRejectsAnotherSportOrTeam() throws {
        let plays = """
        [{"id":"120","text":"Reported pitch","scoring":false,"teamId":"22"}]
        """
        let selected = try event(league: "mlb", state: "in", plays: plays)
        let raw = """
        {"sport":"baseball","phase":"in","possessionTeamId":"22","metrics":[],
         "latestPlay":{"id":"120","text":"Reported pitch","scoring":false,"teamId":"22"},
         "baseball":{"playId":"120","inning":7,"half":"top","balls":2,"strikes":1,"outs":1,"onFirst":true,"onThird":false}}
        """
        let state = try JSONDecoder().decode(SportsGameProgression.State.self, from: Data(raw.utf8))
        XCTAssertTrue(state.matches(selected))
        XCTAssertEqual(state.possession(in: selected)?.id, "22")
        XCTAssertEqual(state.baseball?.onFirst, true)
        XCTAssertNil(state.baseball?.onSecond)
        XCTAssertEqual(state.baseball?.onThird, false)
        XCTAssertTrue(state.baseball?.countLabel.contains("2 balls") == true)
        XCTAssertFalse(state.matches(try event(league: "nba", state: "in")))
        XCTAssertFalse(state.matches(try event(league: "mlb", away: "37", state: "in", plays: plays)))
        XCTAssertFalse(state.matches(try event(league: "mlb", state: "in")))
        for changed in [
            raw.replacingOccurrences(of: "\"text\":\"Reported pitch\"", with: "\"text\":\"Another play\""),
            raw.replacingOccurrences(of: "\"playId\":\"120\"", with: "\"playId\":\"999\""),
            raw.replacingOccurrences(of: "\"phase\":\"in\"", with: "\"phase\":\"post\"")
        ] {
            XCTAssertFalse(try JSONDecoder().decode(SportsGameProgression.State.self,
                from: Data(changed.utf8)).matches(selected))
        }
        let completed = raw.replacingOccurrences(of: "\"phase\":\"in\"", with: "\"phase\":\"post\"")
        XCTAssertFalse(try JSONDecoder().decode(SportsGameProgression.State.self,
            from: Data(completed.utf8)).matches(try event(league: "mlb", state: "post", plays: plays)))
        let invalid = raw.replacingOccurrences(of: "\"balls\":2", with: "\"balls\":9")
        XCTAssertFalse(try JSONDecoder().decode(SportsGameProgression.State.self,
            from: Data(invalid.utf8)).matches(selected))
    }

    func testCoverageKeepsRadioListingDistinctFromPlaybackAndBindsExactGameAndSource() throws {
        let selected = try event(id: "401907965", league: "mlb")
        let raw = """
        {"event":{"providerId":"espn","league":"mlb","id":"401907965","homeId":"1","awayId":"22"},
         "sourceUrl":"https://site.api.espn.com/apis/site/v2/sports/baseball/mlb/summary?event=401907965",
         "observedAt":"2026-11-29T13:00:00Z","offers":[{
           "id":"radio-example","broadcaster":"Example radio","medium":"radio","reportedCountry":"us",
           "territory":"unverified","carriage":"providerListing","entitlement":"unknown","playback":"sourceOnly",
           "sourceUrl":"https://www.espn.com/mlb/game/_/gameId/401907965"}]}
        """
        let evidence = try JSONDecoder().decode(SportsCoverageEvidence.self, from: Data(raw.utf8))
        XCTAssertTrue(evidence.matches(selected))
        let radio = try XCTUnwrap(evidence.listings(for: selected, medium: "radio").first)
        XCTAssertEqual(radio.reportedCountry, "us")
        XCTAssertEqual(radio.playback, "sourceOnly")
        XCTAssertEqual(radio.sourceURL(for: selected), SportsScoreLeague.mlb.eventURL(id: selected.id))
        XCTAssertTrue(evidence.listings(for: try event(id: "401907966", league: "mlb"), medium: "radio").isEmpty)
        let substituted = raw.replacingOccurrences(of: "https://www.espn.com/", with: "https://other.example/")
        XCTAssertTrue(try JSONDecoder().decode(SportsCoverageEvidence.self,
            from: Data(substituted.utf8)).listings(for: selected, medium: "radio").isEmpty)
        let inventedAccess = raw.replacingOccurrences(of: "\"sourceOnly\"", with: "\"playable\"")
        XCTAssertTrue(try JSONDecoder().decode(SportsCoverageEvidence.self,
            from: Data(inventedAccess.utf8)).listings(for: selected, medium: "radio").isEmpty)
    }

    #if os(iOS) && !targetEnvironment(macCatalyst) && canImport(ActivityKit) && !SPORTS_STANDALONE
    func testLiveGameStateAndFullMusicControlsRemainWithinActivityPayloadLimit() throws {
        if #available(iOS 17.0, *) {
            let text = String(repeating: "🌊", count: 1000) + "\n"
            let state = BluefinActivityGameState(sport: "baseball", period: 7, clock: text,
                possession: text, latestPlay: text, baseball: .init(inning: 7, half: "top",
                    balls: 2, strikes: 1, outs: 1, onFirst: true, onSecond: nil, onThird: false))
            XCTAssertEqual(state.latestPlay?.unicodeScalars.count, 140)
            XCTAssertEqual(state.possession?.unicodeScalars.count, 8)
            XCTAssertNil(state.baseball?.onSecond)
            var music = BluefinPlaybackActivity.ContentState(title: text, artist: text,
                isPlaying: true, artwork: Data(repeating: 1, count: 1024))
            music.controls = .init(token: UUID(), previous: true, next: true)
            music.attach(.init(away: text, home: text, awayScore: "3", homeScore: "7",
                status: text, asOf: Date(timeIntervalSince1970: 1000), final: false, gameState: state))
            let encoded = try JSONEncoder().encode(music)
            XCTAssertLessThan(encoded.count, 4096)
            let restored = try JSONDecoder().decode(BluefinPlaybackActivity.ContentState.self, from: encoded)
            XCTAssertEqual(restored.liveScore?.gameState, state)
            XCTAssertEqual(restored.controls?.token, music.controls?.token)
        }
    }
    #endif

    func testFootballLineToGainUsesThePossessionDirectionAndRejectsInconsistentYardage() throws {
        let selected = try event(league: "nfl")
        let decoder = JSONDecoder()
        func football(team: String, remaining: Int, target: Int) throws -> SportsGameProgression.Football {
            try decoder.decode(SportsGameProgression.Football.self, from: Data("""
            {"possessionTeamId":"\(team)","yardsToEndzone":\(remaining),"downAndDistance":"1st & 10",
             "firstDown":{"yardsToGain":10,"yardsToEndzone":\(target)}}
            """.utf8))
        }
        let home = try football(team: selected.home.id, remaining: 34, target: 24)
        XCTAssertEqual(home.fieldPosition(in: selected), 0.34)
        XCTAssertEqual(home.firstDownPosition(in: selected), 0.24)
        let away = try football(team: selected.away.id, remaining: 34, target: 24)
        XCTAssertEqual(away.fieldPosition(in: selected), 0.66)
        XCTAssertEqual(away.firstDownPosition(in: selected), 0.76)
        XCTAssertNil(try football(team: selected.home.id, remaining: 0, target: 0).firstDownPosition(in: selected))
        XCTAssertNil(try football(team: selected.home.id, remaining: 34, target: 25).firstDownPosition(in: selected))
        XCTAssertNil(try football(team: "99", remaining: 34, target: 24).firstDownPosition(in: selected))
    }

    private func standings(league: String = "nhl", schema: Int = 1,
                           provider: String = "ESPN") throws -> SportsScoreStandings {
        try JSONDecoder().decode(SportsScoreStandings.self, from: Data("""
        {"schema":\(schema),"provider":"\(provider)","fetchedAt":"2026-11-29T13:00:00Z","stale":false,
         "league":"\(league)","groups":[{"id":"7","name":"Eastern Conference","entries":[
          {"team":{"id":"7","name":"Carolina Hurricanes"},"rank":1,"stats":{"points":"43"}}]}]}
        """.utf8))
    }

    func testSelectedGameGuideLeadRequiresBothTeamsAndNearbyStart() throws {
        let game = try event()
        var exact = SportsFixtures.game(kind: "ON_NOW")
        exact.provenance = "local_guide"
        exact.native_title = "Vancouver Canucks at Boston Bruins"
        exact.native_start = "2026-11-29T22:20:00Z"
        var unrelated = exact
        unrelated.item_id = "unrelated"
        unrelated.native_title = "Vancouver Canucks highlights"
        var late = exact
        late.item_id = "late"
        late.native_start = "2026-11-30T05:00:00Z"
        var spoof = exact
        spoof.item_id = "spoof"
        spoof.provenance = nil
        var disabled = exact
        disabled.item_id = "disabled"
        disabled.channel_id = nil
        let candidates = SportsSchedule.guideCandidates(for: game,
            from: [unrelated, late, spoof, disabled, exact])
        XCTAssertEqual(candidates.map(\.item_id), [exact.item_id])
        XCTAssertEqual(candidates.first?.playback_verified, false)
    }

    func testDetailRequestCarriesSelectedIdentityWithoutAccountOrProviderURL() throws {
        let selected = try event()
        let fields = PublicSportsScoreboard.detailFields(selected, league: .nhl)
        XCTAssertEqual(Set(fields.keys), Set(["league", "event"]))
        XCTAssertEqual(fields["league"] as? String, "nhl")
        let game = try XCTUnwrap(fields["event"] as? [String: Any])
        XCTAssertEqual(game["id"] as? String, selected.id)
        XCTAssertEqual(game["homeId"] as? String, "1")
        XCTAssertEqual(game["awayId"] as? String, "22")
        XCTAssertEqual(game["date"] as? String, selected.date)
        XCTAssertEqual(game["venue"] as? String, "TD Garden")
        XCTAssertNil(game["logo"])
        XCTAssertNoThrow(try JSONSerialization.data(withJSONObject: fields))
    }

    func testDetailAdapterKeepsExactGameAndDoesNotInventScheduledPlays() async throws {
        let selected = try event()
        let expected = detail(selected)
        let result = try await PublicSportsScoreboard.detail(selected, league: .nhl) { game, league in
            guard game.id == selected.id, game.home.id == "1", game.away.id == "22", league == .nhl else {
                throw Failure.wrongSelection
            }
            return expected
        }
        XCTAssertEqual(result.event.id, selected.id)
        XCTAssertEqual(result.event.date, selected.date)
        XCTAssertEqual(result.event.plays?.count, 0)
        XCTAssertNil(result.players)
    }

    func testDetailAdapterRejectsWrongGameTeamsAndContract() async throws {
        let selected = try event()
        let invalid = [
            detail(try event(id: "401892810")),
            detail(try event(home: "37")),
            detail(try event(away: "10")),
            detail(try event(league: "nba")),
            detail(selected, schema: 2),
            detail(selected, provider: "Other"),
            detail(selected, league: "nba")
        ]
        for response in invalid {
            do {
                _ = try await PublicSportsScoreboard.detail(selected, league: .nhl) { _, _ in response }
                XCTFail("Unmatched detail response was accepted")
            } catch BluefinError.message(let message) {
                XCTAssertEqual(message, "The scores feed returned a different game.")
            }
        }
    }

    func testInvalidSelectedIdentityStopsBeforeFetching() async throws {
        for selected in [try event(id: "../other"), try event(league: "nba"), try event(home: "22")] {
            do {
                _ = try await PublicSportsScoreboard.detail(selected, league: .nhl) { _, _ in
                    throw Failure.unexpectedFetch
                }
                XCTFail("Invalid selected game was accepted")
            } catch BluefinError.message(let message) {
                XCTAssertEqual(message, "The selected game does not match this league.")
            }
        }
    }

    func testStandingsAdapterRetainsProviderRowsAndRejectsWrongContract() async throws {
        let expected = try standings()
        let result = try await PublicSportsScoreboard.standings(.nhl) { league in
            guard league == .nhl else { throw Failure.wrongSelection }
            return expected
        }
        let entry = try XCTUnwrap(result.groups.first?.entries.first)
        XCTAssertEqual(entry.team.id, "7")
        XCTAssertEqual(entry.rank, 1)
        XCTAssertEqual(entry.stats["points"], "43")
        for invalid in [try standings(league: "nba"), try standings(schema: 2), try standings(provider: "Other")] {
            do {
                _ = try await PublicSportsScoreboard.standings(.nhl) { _ in invalid }
                XCTFail("Unmatched standings were accepted")
            } catch BluefinError.message(let message) {
                XCTAssertEqual(message, "The scores feed returned different standings.")
            }
        }
    }

    func testDetailAndStandingsCancellationCannotPublishResults() async throws {
        let selected = try event()
        let expectedDetail = detail(selected)
        let detailTask = Task {
            try await PublicSportsScoreboard.detail(selected, league: .nhl) { _, _ in
                withUnsafeCurrentTask { $0?.cancel() }
                return expectedDetail
            }
        }
        do { _ = try await detailTask.value; XCTFail("Cancelled detail was published") }
        catch is CancellationError {}
        let expectedStandings = try standings()
        let standingsTask = Task {
            try await PublicSportsScoreboard.standings(.nhl) { _ in
                withUnsafeCurrentTask { $0?.cancel() }
                return expectedStandings
            }
        }
        do { _ = try await standingsTask.value; XCTFail("Cancelled standings were published") }
        catch is CancellationError {}
    }
}
