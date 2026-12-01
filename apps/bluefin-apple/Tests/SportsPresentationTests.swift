import XCTest
#if !SPORTS_STANDALONE
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif
#endif

final class SportsPresentationTests: XCTestCase {
    func testGuideAndUnknownNeverImplyLiveGameOrScores() {
        for kind in ["ON_NOW", "UNKNOWN"] {
            let item = SportsFixtures.game(kind: kind, state: "IN")
            XCTAssertEqual(item.status, .unknown)
            XCTAssertFalse(item.showsScores)
        }
        XCTAssertFalse(SportsFixtures.game(kind: "UNKNOWN").canOpenChannel)
    }
    func testFinalUpcomingAndDelayedStates() {
        XCTAssertEqual(SportsFixtures.game(state: "POST").status, .final)
        XCTAssertTrue(SportsFixtures.game(state: "POST").showsScores)
        XCTAssertEqual(SportsFixtures.game(kind: "UPCOMING", state: "PRE").status, .upcoming)
        XCTAssertFalse(SportsFixtures.game(kind: "UPCOMING", state: "PRE").showsScores)
        XCTAssertEqual(SportsFixtures.game(state: "POSTPONED").status, .postponed)
        XCTAssertEqual(SportsFixtures.game(state: "CANCELED").status, .cancelled)
    }
    func testWatchChannelRequiresAChannelAndCurrentGuideWindow() throws {
        var item = SportsFixtures.game(kind: "ON_NOW")
        item.native_start = "2026-11-08T00:00:00Z"
        item.native_end = "2026-11-08T01:00:00Z"
        let start = try XCTUnwrap(SportsSchedule.date(item.native_start))
        let end = try XCTUnwrap(SportsSchedule.date(item.native_end))
        XCTAssertFalse(item.isAiring(on: start.addingTimeInterval(-1)))
        XCTAssertTrue(item.isAiring(on: start))
        XCTAssertFalse(item.isAiring(on: end))
        item.channel_id = nil
        XCTAssertFalse(item.isAiring(on: start))
    }
    func testLocalDayIncludesGameAcrossUTCMidnight() throws {
        let zone = try XCTUnwrap(TimeZone(identifier: "America/Los_Angeles"))
        let game = try XCTUnwrap(SportsFixtures.game().scheduleDate)
        let selected = try XCTUnwrap(SportsSchedule.date("2026-11-07T12:00:00-08:00"))
        XCTAssertTrue(SportsSchedule.sameDay(game, as: selected, timeZone: zone))
        XCTAssertFalse(SportsSchedule.sameDay(game, as: selected, timeZone: TimeZone(secondsFromGMT: 0)!))
    }
    func testDSTDayUsesCalendarRatherThan24Hours() throws {
        let zone = try XCTUnwrap(TimeZone(identifier: "America/Los_Angeles"))
        let start = try XCTUnwrap(SportsSchedule.date("2026-11-01T00:00:00-07:00"))
        let end = try XCTUnwrap(SportsSchedule.calendar(timeZone: zone).date(byAdding: .day, value: 1, to: start))
        XCTAssertEqual(end.timeIntervalSince(start), 25 * 3600)
        XCTAssertNotNil(SportsSchedule.date("2026-11-08T00:30:00.123Z"))
        XCTAssertNil(SportsSchedule.date("unknown"))
    }
    func testFavoritesUseStableTeamIDs() {
        XCTAssertTrue(SportsFixtures.game().matchesFavorites(SportsFixtures.preferences))
        var preferences = SportsFixtures.preferences; preferences.teams = ["Harbor Herons"]
        XCTAssertFalse(SportsFixtures.game().matchesFavorites(preferences))
    }

    #if !SPORTS_STANDALONE
    func testManageFollowingUsesStableTeamAndLeagueIdentities() throws {
        let first = SportsScoreTeam(id: "1", name: "Wolves", shortName: nil, abbreviation: nil,
                                    logo: nil, color: nil, score: nil, record: nil)
        let second = SportsScoreTeam(id: "2", name: "Mountaineers", shortName: nil, abbreviation: nil,
                                     logo: nil, color: nil, score: nil, record: nil)
        let group = SportsScoreStandings.Group(id: "east", name: "East", entries: [first, second, first].map {
            .init(team: $0, rank: nil, stats: [:])
        })
        let directory = SportsScoreStandings(schema: 1, provider: "ESPN", fetchedAt: "",
                                             stale: false, league: "nhl", groups: [group])
        XCTAssertEqual(directory.followedTeamChoices(for: .nhl).map(\.id), ["2", "1"])
        XCTAssertTrue(directory.followedTeamChoices(for: .nfl).isEmpty)

        let event = SportsScoreEvent(id: "123", league: "nhl", name: "Game", shortName: nil, date: nil,
                                    status: .init(state: nil, detail: nil, period: nil, clock: nil),
                                    home: first, away: second, venue: nil, broadcasts: nil, stats: nil, plays: nil)
        var preferences = SportsFixtures.preferences
        preferences.teams = []
        preferences.leagues = [SportsScoreLeague.nfl.preferenceKey]
        XCTAssertFalse(event.isFollowed(in: preferences))
        preferences.teams = [first.preferenceKey(league: "nhl")]
        XCTAssertTrue(event.isFollowed(in: preferences))
        preferences.teams = []
        preferences.leagues = [SportsScoreLeague.nhl.preferenceKey]
        XCTAssertTrue(event.isFollowed(in: preferences))
    }
    #endif
}

#if os(iOS) && !targetEnvironment(macCatalyst) && canImport(ActivityKit) && !SPORTS_STANDALONE
@available(iOS 17.0, *)
extension SportsPresentationTests {
    @MainActor
    func testUnavailablePushKeepsForegroundTrackingUntilFollowedTeamOptOut() throws {
        let event = foregroundScoreEvent()
        let live = SportsLiveActivity(activitiesEnabled: { true })
        let followed: Set<String> = [event.home.preferenceKey(league: event.league)]
        XCTAssertTrue(live.canAutomaticallyTrack(event, teams: followed))
        live.toggle(event, automatic: true)
        let owner = try XCTUnwrap(live.trackingID)
        XCTAssertTrue(live.includes(event))
        XCTAssertNotNil(live.playbackScore)

        // This is the production registration-failure transition, after local
        // tracking has already started. It must not retire that local owner.
        live.stopBackground(.unavailable)
        XCTAssertEqual(live.backgroundState, .unavailable)
        XCTAssertEqual(live.trackingID, owner)
        XCTAssertTrue(live.includes(event))
        XCTAssertNotNil(live.playbackScore)
        live.retireAutomatic(unless: followed)
        XCTAssertEqual(live.trackingID, owner)
        live.retireAutomatic(unless: [])
        XCTAssertNil(live.trackingID)
        XCTAssertNil(live.event)
        XCTAssertNil(live.playbackScore)
    }

    @MainActor
    func testForegroundTrackingStillRequiresSystemPermissionAndExactFollowedIdentity() {
        let event = foregroundScoreEvent()
        let live = SportsLiveActivity(activitiesEnabled: { false })
        live.toggle(event, automatic: true)
        XCTAssertNil(live.event)
        XCTAssertNil(live.trackingID)
        XCTAssertFalse(live.canAutomaticallyTrack(event, teams: [event.home.preferenceKey(league: "nfl")]))
        XCTAssertFalse(live.canAutomaticallyTrack(event, teams: [event.home.displayName]))
    }

    private func foregroundScoreEvent() -> SportsScoreEvent {
        let home = SportsScoreTeam(id: "10", name: "Home", shortName: nil, abbreviation: "HOM",
                                   logo: nil, color: nil, score: "2", record: nil)
        let away = SportsScoreTeam(id: "20", name: "Away", shortName: nil, abbreviation: "AWY",
                                   logo: nil, color: nil, score: "1", record: nil)
        return SportsScoreEvent(id: "123", league: "nhl", name: "Away at Home", shortName: nil,
                                date: nil, status: .init(state: "in", detail: "2nd", period: 2, clock: "4:12"),
                                home: home, away: away, venue: nil, broadcasts: nil, stats: nil, plays: nil)
    }
}
#endif
