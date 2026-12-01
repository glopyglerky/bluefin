import XCTest
#if !SPORTS_STANDALONE
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif
#endif

@MainActor final class SportsStoreTests: XCTestCase {
    func testTypedDeviceFollowsRoundTripAlongsideLegacyTeams() throws {
        let previous = SportsFixtures.preferences
        XCTAssertNil(SportsPreferences.deviceFollowing(try JSONEncoder().encode(previous)).followTargets)
        let athlete = SportsFollowTarget(competitionId: "espn:golf:pga", participantKind: "athlete", participantId: "player-21")
        let team = SportsFollowTarget(competitionId: "espn:soccer:eng.1", participantKind: "team", participantId: "31")
        let wrong = SportsFollowTarget(competitionId: "espn:soccer:../eng.1", participantKind: "team", participantId: "31")
        XCTAssertTrue(athlete.valid)
        XCTAssertNil(athlete.legacyTeamKey)
        XCTAssertEqual(team.legacyTeamKey, "espn:epl:31")
        XCTAssertFalse(wrong.valid)
        var next = previous
        next.followTargets = [athlete, team]
        let observed = SportsPreferences.deviceFollowing(try JSONEncoder().encode(next))
        XCTAssertEqual(observed.followTargets, next.followTargets)
        XCTAssertEqual(observed.teams, previous.teams)
    }

    #if os(iOS) && !SPORTS_STANDALONE
    @available(iOS 17.0, *)
    func testLeaderboardActivityDecodesWithoutHomeAwayFields() throws {
        let json = #"""
        {"status":"Round 4","observedAt":1770000000,"final":false,
         "contest":{"title":"Final round","kind":"leaderboard","rows":[{"id":"p21","name":"Player","score":"−6"}]}}
        """#
        let state = try JSONDecoder().decode(BluefinScoreActivity.ContentState.self, from: Data(json.utf8))
        XCTAssertEqual(state.contest?.rows.first?.id, "p21")
        XCTAssertEqual(state.contest?.rows.first?.score, "−6")
        XCTAssertNil(state.home)
        XCTAssertNil(state.away)
    }

    @available(iOS 17.0, *)
    func testTypedForegroundSelectionRejectsStaleAndCrossScopeMatches() throws {
        let target = SportsFollowTarget(competitionId: "espn:golf:pga", participantKind: "athlete", participantId: "p28")
        let instant = try XCTUnwrap(SportsScoreDate.parse("2026-11-30T12:00:00Z"))
        let json = """
        {"schema":1,"competitionId":"espn:golf:pga","date":"2026-11-30","matches":[{
          "identity":{"competitionId":"espn:golf:pga","date":"2026-11-30","eventId":"open-3","contestId":"round-2"},
          "startsAt":"2026-11-30T11:00:00Z","multiDay":true,
          "targets":[{"competitionId":"espn:golf:pga","participantKind":"athlete","participantId":"p28"}],
          "content":{"status":"Round 2","observedAt":\(Int(instant.timeIntervalSince1970)),"final":false,
           "contest":{"title":"Open","kind":"leaderboard","rows":[{"id":"p28","name":"Player","score":"−6"}]}}
        }]}
        """
        let feed = try JSONDecoder().decode(ForegroundFollowedContest.Feed.self, from: Data(json.utf8))
        let scope = ForegroundFollowedContest.Scope(competitionID: target.competitionId, date:"2026-11-30", targets: [target])
        let matches = try XCTUnwrap(feed.admitted(in: scope, now: instant))
        XCTAssertEqual(matches[0].identity.contestId, "round-2")
        XCTAssertEqual(matches[0].content.contest?.rows.first?.score, "−6")
        XCTAssertNil(feed.admitted(in: scope, now: instant.addingTimeInterval(46)))
        XCTAssertNil(feed.admitted(in: .init(competitionID: target.competitionId, date:"2026-11-30", targets: []), now: instant))
        XCTAssertNil(feed.admitted(in: .init(competitionID: target.competitionId, date:"2026-11-29", targets: [target]), now: instant))
    }

    @available(iOS 17.0, *)
    func testTypedForegroundPollRotatesExactCompetitionsWithinRequestBudget() throws {
        let instant = try XCTUnwrap(SportsScoreDate.parse("2026-11-30T12:00:00Z"))
        let follows = Set((0..<72).map {
            SportsFollowTarget(competitionId: "espn:golf:league-\($0 % 9)", participantKind: "athlete", participantId: "p-\($0)")
        })
        let first = ForegroundFollowedContest.Scope.poll(follows, preserving: nil, now: instant, turn: 0)
        let second = ForegroundFollowedContest.Scope.poll(follows, preserving: nil, now: instant, turn: 1)
        for scopes in [first, second] {
            XCTAssertLessThanOrEqual(scopes.count, 4)
            XCTAssertLessThanOrEqual(scopes.flatMap(\.targets).count, 48)
            XCTAssertTrue(scopes.allSatisfy { scope in
                scope.targets.allSatisfy { $0.competitionId == scope.competitionID && follows.contains($0) }
            })
        }
        XCTAssertEqual(first.first?.date, "2026-11-30")
        XCTAssertEqual(second.first?.date, "2026-11-29")
        XCTAssertNotEqual(first.map(\.competitionID), second.map(\.competitionID))
    }
    #endif

    func testConflictKeepsDraftAndAcceptedRevision() async throws {
        var observedTag: String?
        let api = SportsAPI(preferences: { _ in SportsFixtures.saved() }, home: { _ in SportsFixtures.feed }, save: { _, tag, _ in
            observedTag = tag; throw BluefinError.message("HTTP 412")
        })
        let store = SportsStore(api: api); let session = SportsFixtures.session("one")
        await store.connect(session)
        do { try await store.save(SportsFixtures.preferences, session: session, expectedETag: "\"7\""); XCTFail("Expected conflict") }
        catch { XCTAssertTrue(error is SportsPreferenceError) }
        XCTAssertEqual(observedTag, "\"7\""); XCTAssertEqual(store.saved?.version, 7)
        XCTAssertFalse(store.saving)
    }
    func testMissingRevisionRequiresReloadWithoutRetry() async {
        var writes = 0
        let api = SportsAPI(preferences: { _ in SportsFixtures.saved() }, home: { _ in SportsFixtures.feed }, save: { _, _, _ in
            writes += 1; throw BluefinError.message("HTTP 428")
        })
        let store = SportsStore(api: api); let session = SportsFixtures.session("one")
        await store.connect(session)
        do { try await store.save(SportsFixtures.preferences, session: session); XCTFail("Expected reload requirement") }
        catch { XCTAssertEqual(error as? SportsPreferenceError, .revisionRequired) }
        XCTAssertEqual(writes, 1); XCTAssertEqual(store.saved?.version, 7)
    }
    func testStaleEditorDoesNotAdoptRefreshedRevision() async throws {
        var revision: UInt64 = 7; var writes = 0
        let api = SportsAPI(preferences: { _ in SportsFixtures.saved(revision) }, home: { _ in SportsFixtures.feed }, save: { _, _, _ in writes += 1; return SportsFixtures.saved(9) })
        let store = SportsStore(api: api); let session = SportsFixtures.session("one")
        await store.connect(session); revision = 8; await store.connect(session)
        do { try await store.save(SportsFixtures.preferences, session: session, expectedETag: "\"7\""); XCTFail("Expected conflict") }
        catch { XCTAssertTrue(error is SportsPreferenceError) }
        XCTAssertEqual(writes, 0); XCTAssertEqual(store.saved?.version, 8)
    }
    func testAccountSwitchDiscardsLateResponse() async {
        var pending: CheckedContinuation<SportsFeed, Error>?
        let api = SportsAPI(preferences: { _ in SportsFixtures.saved() }, home: { session in
            if session.userId == "one" { return try await withCheckedThrowingContinuation { pending = $0 } }
            return SportsFeed(schema: 1, sports_only: false, games: [], local_broadcasts: [], presentation_only: true)
        }, save: { _, _, _ in SportsFixtures.saved(8) })
        let store = SportsStore(api: api)
        let first = Task { await store.connect(SportsFixtures.session("one")) }
        // Yield only to reach the controlled suspension, never wait on external work.
        while pending == nil { await Task.yield() }
        await store.connect(SportsFixtures.session("two"))
        pending?.resume(returning: SportsFixtures.feed); await first.value
        XCTAssertEqual(store.feed?.games.count, 0)
        store.disconnect(); XCTAssertNil(store.feed); XCTAssertNil(store.saved); XCTAssertNil(store.lastUpdated)
    }
    func testCrossAccountSaveIsRejectedBeforeTransport() async {
        var writes = 0
        let api = SportsAPI(preferences: { _ in SportsFixtures.saved() }, home: { _ in SportsFixtures.feed }, save: { _, _, _ in writes += 1; return SportsFixtures.saved(8) })
        let store = SportsStore(api: api); await store.connect(SportsFixtures.session("one"))
        do { try await store.save(SportsFixtures.preferences, session: SportsFixtures.session("two")); XCTFail("Expected rejection") } catch {}
        XCTAssertEqual(writes, 0)
    }
    func testSavedRevisionSurvivesOfflineHomeRefresh() async throws {
        var offline = false
        let api = SportsAPI(preferences: { _ in SportsFixtures.saved() }, home: { _ in
            if offline { throw BluefinError.message("offline") }; return SportsFixtures.feed
        }, save: { _, _, _ in offline = true; return SportsFixtures.saved(8) })
        let store = SportsStore(api: api); let session = SportsFixtures.session("one")
        await store.connect(session)
        try await store.save(SportsFixtures.preferences, session: session)
        XCTAssertEqual(store.saved?.version, 8); XCTAssertNotNil(store.feed); XCTAssertNotNil(store.failure)
    }
}
