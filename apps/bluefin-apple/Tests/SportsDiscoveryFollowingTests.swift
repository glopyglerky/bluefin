import XCTest
#if !SPORTS_STANDALONE
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif
#endif

@MainActor final class SportsDiscoveryFollowingTests: XCTestCase {
    private final class Memory {
        var data = Data()
        var names = Data()
        var writes = 0
        var failWrite = false
        var storage: SportsDiscoveryFollowingStorage {
            SportsDiscoveryFollowingStorage(read: { self.data }, write: {
                self.writes += 1
                if self.failWrite { throw SportsDiscoveryFollowingError.storage }
                self.data = $0
            }, readNames: { self.names }, writeNames: { self.names = $0 })
        }
    }
    private func target(_ id: String, competition: String = "espn:golf:pga", kind: String = "athlete") -> SportsFollowTarget {
        SportsFollowTarget(competitionId: competition, participantKind: kind, participantId: id)
    }
    private func choice(_ target: SportsFollowTarget, name: String = "Observed player") -> SportsDiscoveryFollowChoice {
        SportsDiscoveryFollowChoice(target: target, name: name, competitionName: "Observed competition")
    }
    nonisolated private func saved(_ preferences: SportsPreferences, _ version: UInt64 = 7) -> SportsSaved {
        SportsSaved(version: version, preferences: preferences, etag: "\"\(version)\"")
    }
    private var feed: SportsFeed {
        SportsFeed(schema: 1, sports_only: false, games: [], local_broadcasts: [], presentation_only: true)
    }
    private func participant(_ json: String) throws -> SportsDiscoveryParticipant {
        try JSONDecoder().decode(SportsDiscoveryParticipant.self, from: Data(json.utf8))
    }

    func testLegacyMigrationLeavesOneAuthorityAndOldUnfollowCannotReviveTheTeam() throws {
        let legacy = target("11", competition: "espn:football:nfl", kind: "team")
        let golfer = target("21")
        var preferences = SportsPreferences.emptyDeviceFollowing
        preferences.teams = ["espn:nfl:12", "guide-team-a"]
        preferences.leagues = ["saved-league"]
        preferences.followTargets = [legacy, golfer]
        let next = try SportsDiscoveryFollowing.changed(preferences, target: target("22"), selected: true)
        XCTAssertTrue(next.teams.contains("espn:nfl:11"))
        XCTAssertFalse(next.followTargets!.contains(legacy))
        XCTAssertTrue(next.followTargets!.contains(golfer))
        XCTAssertTrue(next.teams.contains("guide-team-a"))
        XCTAssertEqual(next.leagues, preferences.leagues)
        var oldEditor = next
        oldEditor.teams.remove("espn:nfl:11")
        XCTAssertFalse(SportsDiscoveryFollowing.targets(oldEditor).contains(legacy))
        let removed = try SportsDiscoveryFollowing.changed(preferences, target: legacy, selected: false)
        XCTAssertFalse(SportsDiscoveryFollowing.targets(removed).contains(legacy))
        XCTAssertFalse(removed.teams.contains("espn:nfl:11"))
    }

    func testExactCompetitionAndParticipantKindRemainDistinct() throws {
        let athlete = target("21")
        let sameIDTeam = target("21", kind: "team")
        let otherCompetition = target("21", competition: "espn:tennis:atp")
        var preferences = SportsPreferences.emptyDeviceFollowing
        preferences.followTargets = [athlete, sameIDTeam, otherCompetition]
        let next = try SportsDiscoveryFollowing.changed(preferences, target: athlete, selected: false)
        XCTAssertEqual(next.followTargets, Set([sameIDTeam, otherCompetition]))
        XCTAssertThrowsError(try SportsDiscoveryFollowing.changed(next,
            target: target("21", competition: "espn:golf:../pga"), selected: true))
    }

    func testRosterChoicesOnlyIncludeExplicitVerifiedMemberIDs() throws {
        let roster = try participant(#"""
        {"id":"pair-1","kind":"roster","name":"Actual doubles pair","segments":[],"metrics":[],
         "members":[{"id":"17","name":"First player"},{"name":"Unidentified player"},
                    {"id":"18","name":"Second player"},{"id":"17","name":"Repeated identity"}]}
        """#)
        let choices = SportsDiscoveryFollowing.choices(competitionId: "espn:tennis:atp",
            competitionName: "ATP", participant: roster)
        XCTAssertEqual(choices.map(\.target.participantKind), ["roster", "athlete", "athlete"])
        XCTAssertEqual(choices.map(\.target.participantId), ["pair-1", "17", "18"])
        XCTAssertFalse(choices.contains { $0.target.participantId == "Unidentified player" })
        XCTAssertTrue(SportsDiscoveryFollowing.choices(competitionId: "espn:tennis:../atp",
            competitionName: "ATP", participant: roster).isEmpty)
    }

    func testCombined256TargetLimitDeduplicatesLegacyButRejectsTheNextTarget() throws {
        var preferences = SportsPreferences.emptyDeviceFollowing
        let legacy = target("11", competition: "espn:football:nfl", kind: "team")
        preferences.teams = ["espn:nfl:11"]
        preferences.followTargets = Set((1...255).map { target(String($0)) }).union([legacy])
        XCTAssertEqual(SportsDiscoveryFollowing.targets(preferences).count, 256)
        XCTAssertNoThrow(try SportsDiscoveryFollowing.encoded(preferences, onDevice: false))
        XCTAssertThrowsError(try SportsDiscoveryFollowing.changed(preferences, target: target("256"), selected: true)) {
            XCTAssertEqual($0 as? SportsDiscoveryFollowingError, .limit)
        }
    }

    func testExactEncodedDeviceBudgetIsSeparateFromAccountBudget() throws {
        var preferences = SportsPreferences.emptyDeviceFollowing
        preferences.teams = Set((0..<256).map { String(repeating: "t", count: 124) + String(format: "%04d", $0) })
        let encoded = try JSONEncoder().encode(preferences)
        XCTAssertGreaterThan(encoded.count, 32_768)
        XCTAssertLessThan(encoded.count, 60_000)
        XCTAssertThrowsError(try SportsDiscoveryFollowing.encoded(preferences, onDevice: true)) {
            XCTAssertEqual($0 as? SportsDiscoveryFollowingError, .deviceBudget)
        }
        XCTAssertEqual(try SportsDiscoveryFollowing.encoded(preferences, onDevice: false).count, encoded.count)
    }

    func testDeviceWriteFailureKeepsThePreviousChoiceAndStoredBytes() async throws {
        let memory = Memory(); let selected = target("21")
        var preferences = SportsPreferences.emptyDeviceFollowing
        preferences.followTargets = [selected]
        memory.data = try SportsDiscoveryFollowing.encoded(preferences, onDevice: true)
        let before = memory.data
        let sports = SportsStore(); let editor = SportsDiscoveryFollowingStore(storage: memory.storage)
        let context = UUID()
        editor.capture(sports: sports, session: nil, context: context)
        memory.failWrite = true
        await editor.change(choice(selected), selected: false, sports: sports, session: nil, context: context, current: { true })
        XCTAssertTrue(editor.contains(selected))
        XCTAssertEqual(memory.data, before)
        XCTAssertNotNil(editor.failure)
        XCTAssertFalse(editor.saving)
    }

    func testDeviceRevisionConflictDoesNotOverwriteAnotherEditorsChoices() async throws {
        let memory = Memory(); let old = target("21"), newer = target("22")
        var preferences = SportsPreferences.emptyDeviceFollowing
        preferences.followTargets = [old]
        memory.data = try SportsDiscoveryFollowing.encoded(preferences, onDevice: true)
        let sports = SportsStore(); let editor = SportsDiscoveryFollowingStore(storage: memory.storage)
        let context = UUID()
        editor.capture(sports: sports, session: nil, context: context)
        preferences.followTargets = [old, newer]
        memory.data = try SportsDiscoveryFollowing.encoded(preferences, onDevice: true)
        let accepted = memory.data
        await editor.change(choice(old), selected: false, sports: sports, session: nil, context: context, current: { true })
        XCTAssertEqual(memory.writes, 0)
        XCTAssertEqual(memory.data, accepted)
        XCTAssertTrue(editor.contains(old))
        XCTAssertTrue(editor.reloadRequired)
        editor.capture(sports: sports, session: nil, context: context)
        XCTAssertTrue(editor.contains(newer))
    }

    func testSignedInSaveUsesCapturedETagAndKeepsOtherAccountPreferences() async throws {
        var initial = SportsPreferences.emptyDeviceFollowing
        initial.native_home = true; initial.auto_record = true; initial.teams = ["guide-owned"]
        var observed: (SportsPreferences, String, String)?
        let responseFeed = feed
        let api = SportsAPI(preferences: { _ in self.saved(initial) }, home: { _ in responseFeed },
            save: { preferences, tag, session in
                observed = (preferences, tag, session.userId)
                return self.saved(preferences, 8)
            })
        let sports = SportsStore(api: api), memory = Memory()
        let editor = SportsDiscoveryFollowingStore(storage: memory.storage)
        let session = SportsFixtures.session("one"), context = UUID(), selected = target("21")
        await sports.connect(session)
        editor.capture(sports: sports, session: session, context: context)
        await editor.change(choice(selected), selected: true, sports: sports, session: session, context: context, current: { true })
        XCTAssertEqual(observed?.1, "\"7\"")
        XCTAssertEqual(observed?.2, "one")
        XCTAssertEqual(observed?.0.teams, initial.teams)
        XCTAssertEqual(observed?.0.native_home, true)
        XCTAssertEqual(observed?.0.auto_record, true)
        XCTAssertTrue(editor.contains(selected))
        XCTAssertEqual(sports.saved?.version, 8)
        XCTAssertEqual(memory.writes, 0)
    }


    func testDifferentAcceptedPreferenceResponseRequiresReloadWithoutPromotingTheChoice() async {
        let responseFeed = feed
        let api = SportsAPI(preferences: { _ in self.saved(.emptyDeviceFollowing) },
            home: { _ in responseFeed }, save: { _, _, _ in self.saved(.emptyDeviceFollowing, 8) })
        let sports = SportsStore(api: api), editor = SportsDiscoveryFollowingStore(storage: Memory().storage)
        let session = SportsFixtures.session("one"), context = UUID(), selected = target("21")
        await sports.connect(session)
        editor.capture(sports: sports, session: session, context: context)
        await editor.change(choice(selected), selected: true, sports: sports, session: session, context: context, current: { true })
        XCTAssertFalse(editor.contains(selected))
        XCTAssertTrue(editor.reloadRequired)
        XCTAssertNotNil(editor.failure)
    }

    func testRefreshedAccountRevisionNeverPromotesTheCapturedDraft() async {
        var version: UInt64 = 7
        var writes = 0
        let responseFeed = feed
        let api = SportsAPI(preferences: { _ in self.saved(.emptyDeviceFollowing, version) },
            home: { _ in responseFeed }, save: { preferences, _, _ in
                writes += 1; return self.saved(preferences, 9)
            })
        let sports = SportsStore(api: api), editor = SportsDiscoveryFollowingStore(storage: Memory().storage)
        let session = SportsFixtures.session("one"), context = UUID(), selected = target("21")
        await sports.connect(session)
        editor.capture(sports: sports, session: session, context: context)
        version = 8; await sports.connect(session)
        await editor.change(choice(selected), selected: true, sports: sports, session: session, context: context, current: { true })
        XCTAssertEqual(writes, 0)
        XCTAssertFalse(editor.contains(selected))
        XCTAssertTrue(editor.reloadRequired)
        XCTAssertEqual(sports.saved?.version, 8)
    }

    func testAccountSwitchDuringSaveCannotPublishIntoTheNewAccount() async {
        var pending: CheckedContinuation<SportsSaved, Error>?
        let responseFeed = feed
        let api = SportsAPI(preferences: { session in self.saved(.emptyDeviceFollowing, session.userId == "one" ? 7 : 20) },
            home: { _ in responseFeed }, save: { _, _, _ in
                try await withCheckedThrowingContinuation { pending = $0 }
            })
        let sports = SportsStore(api: api), editor = SportsDiscoveryFollowingStore(storage: Memory().storage)
        let one = SportsFixtures.session("one"), two = SportsFixtures.session("two")
        let firstContext = UUID(); var currentContext = firstContext
        await sports.connect(one)
        editor.capture(sports: sports, session: one, context: firstContext)
        let selected = target("21")
        let write = Task {
            await editor.change(choice(selected), selected: true, sports: sports, session: one,
                context: firstContext, current: { currentContext == firstContext })
        }
        while pending == nil { await Task.yield() }
        currentContext = UUID(); editor.invalidate()
        await sports.connect(two)
        editor.capture(sports: sports, session: two, context: currentContext)
        var accepted = SportsPreferences.emptyDeviceFollowing; accepted.followTargets = [selected]
        pending?.resume(returning: saved(accepted, 8))
        await write.value
        XCTAssertFalse(editor.contains(selected))
        XCTAssertEqual(sports.saved?.version, 20)
        XCTAssertFalse(editor.saving)
    }

    func testExplicitClearSendsEmptyTypedArrayAndPreservesGuideSettings() throws {
        var preferences = SportsPreferences.emptyDeviceFollowing
        preferences.followTargets = [target("21")]
        preferences.teams = ["espn:nfl:11", "owned-guide-team"]
        preferences.leagues = ["espn:nfl"]
        preferences.auto_record = true
        let next = try SportsDiscoveryFollowing.changed(preferences, target: nil, selected: false)
        let value = try JSONSerialization.jsonObject(with: SportsDiscoveryFollowing.encoded(next, onDevice: true)) as? [String: Any]
        XCTAssertEqual((value?["followTargets"] as? [Any])?.count, 0)
        XCTAssertEqual(next.teams, ["owned-guide-team"])
        XCTAssertEqual(next.leagues, preferences.leagues)
        XCTAssertTrue(next.auto_record)
    }

    func testUnreadableSavedDataCannotBeSilentlyReplacedWithEmptyChoices() async {
        let memory = Memory(); memory.data = Data(#"{"schema":1,"teams":["saved"]}"#.utf8)
        let before = memory.data
        let sports = SportsStore(), editor = SportsDiscoveryFollowingStore(storage: memory.storage)
        let context = UUID()
        editor.capture(sports: sports, session: nil, context: context)
        XCTAssertNil(editor.preferences)
        XCTAssertNotNil(editor.failure)
        await editor.change(choice(target("21")), selected: true, sports: sports, session: nil, context: context, current: { true })
        XCTAssertEqual(memory.data, before)
        XCTAssertEqual(memory.writes, 0)
    }

    func testAutomaticLimitNoticeCountsTheWholeSavedSelectionWithoutTruncating() throws {
        let memory = Memory()
        var preferences = SportsPreferences.emptyDeviceFollowing
        preferences.followTargets = Set((1...48).map { target(String($0)) })
        preferences.teams = ["espn:nfl:11"]
        memory.data = try SportsDiscoveryFollowing.encoded(preferences, onDevice: true)
        let editor = SportsDiscoveryFollowingStore(storage: memory.storage)
        editor.capture(sports: SportsStore(), session: nil, context: UUID())
        XCTAssertEqual(editor.targets.count, 49)
        XCTAssertTrue(editor.exceedsAutomaticActivityLimit)
        XCTAssertEqual(try SportsDiscoveryFollowing.decodedDevice(memory.data).followTargets?.count, 48)
    }

    func testSavedFollowOpensExactCompetitionAndChosenDateWithoutInferringAnEvent() throws {
        let selected = target("31", competition: "espn:tennis:atp")
        let request = try SportsDiscoveryFollowing.request(for: selected, date: "2026-11-29")
        XCTAssertEqual(request.operation, .competition)
        XCTAssertEqual(request.competitionId, "espn:tennis:atp")
        XCTAssertEqual(request.date, "2026-11-29")
        XCTAssertNil(request.eventId)
        XCTAssertNil(request.contestId)
        XCTAssertThrowsError(try SportsDiscoveryFollowing.request(for: selected, date: "2026-11-29\n"))
    }

    func testObservedNamesPersistAsLabelsWithoutReplacingIdentity() async {
        let memory = Memory(), sports = SportsStore()
        let selected = target("21")
        let editor = SportsDiscoveryFollowingStore(storage: memory.storage), context = UUID()
        editor.capture(sports: sports, session: nil, context: context)
        await editor.change(choice(selected, name: "Actual provider name"), selected: true, sports: sports,
            session: nil, context: context, current: { true })
        let reloaded = SportsDiscoveryFollowingStore(storage: memory.storage)
        reloaded.capture(sports: sports, session: nil, context: context)
        XCTAssertEqual(reloaded.choice(for: selected).name, "Actual provider name")
        XCTAssertEqual(reloaded.choice(for: selected).target.participantId, "21")
        XCTAssertEqual(reloaded.targets, [selected])
    }
}
