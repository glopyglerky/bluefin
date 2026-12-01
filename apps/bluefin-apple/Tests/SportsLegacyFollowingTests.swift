import XCTest
import SwiftUI
#if !SPORTS_STANDALONE
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif
#endif

@MainActor final class SportsLegacyFollowingTests: XCTestCase {
    @MainActor private final class Draft {
        var preferences: SportsPreferences?
        var failure: String?
        init(_ preferences: SportsPreferences?) { self.preferences = preferences }
        func membership(_ key: WritableKeyPath<SportsPreferences, Set<String>>, id: String,
                        canChange: @escaping () -> Bool = { true }) -> Binding<Bool> {
            SportsSettingsMembership.binding(
                preferences: Binding(get: { self.preferences }, set: { self.preferences = $0 }),
                failure: Binding(get: { self.failure }, set: { self.failure = $0 }), key: key, id: id, canChange: canChange)
        }
    }
    private func team(_ id: String = "11") -> SportsFollowTarget {
        SportsFollowTarget(competitionId: "espn:football:nfl", participantKind: "team", participantId: id)
    }

    func testLegacyBindingUnfollowsTypedOnlyTeamWithoutOpeningDiscoveryEditor() throws {
        let target = team()
        var preferences = SportsPreferences.emptyDeviceFollowing
        preferences.followTargets = [target]
        let draft = Draft(preferences)
        let oldEditor = draft.membership(\.teams, id: "espn:nfl:11")
        XCTAssertTrue(oldEditor.wrappedValue)
        XCTAssertTrue(preferences.teams.isEmpty)
        oldEditor.wrappedValue = false
        let saved = try XCTUnwrap(draft.preferences)
        XCTAssertFalse(oldEditor.wrappedValue)
        XCTAssertFalse(SportsDiscoveryFollowing.targets(saved).contains(target))
        XCTAssertTrue(saved.teams.isEmpty)
        XCTAssertEqual(saved.followTargets, Set<SportsFollowTarget>())
        let payload = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(saved)) as? [String: Any])
        XCTAssertEqual((payload["followTargets"] as? [Any])?.count, 0)
        XCTAssertNil(draft.failure)
    }

    func testLegacyBindingRemovesBothTeamRepresentationsAndPreservesOtherChoices() throws {
        let target = team()
        let athlete = SportsFollowTarget(competitionId: "espn:tennis:atp", participantKind: "athlete", participantId: "2725")
        var preferences = SportsPreferences.emptyDeviceFollowing
        preferences.teams = ["espn:nfl:11", "library-team"]
        preferences.leagues = ["saved-league"]
        preferences.players = ["saved-player"]
        preferences.native_home = true
        preferences.followTargets = [target, athlete]
        let draft = Draft(preferences)
        draft.membership(\.teams, id: "espn:nfl:11").wrappedValue = false
        let saved = try XCTUnwrap(draft.preferences)
        XCTAssertEqual(saved.teams, ["library-team"])
        XCTAssertEqual(saved.followTargets, Set([athlete]))
        XCTAssertEqual(saved.leagues, preferences.leagues)
        XCTAssertEqual(saved.players, preferences.players)
        XCTAssertEqual(saved.native_home, preferences.native_home)
        XCTAssertNil(draft.failure)
    }

    func testLegacyBindingFollowsOneCanonicalTeamAndRejectsUnionOverflowWithoutChangingDraft() throws {
        let draft = Draft(SportsPreferences.emptyDeviceFollowing)
        draft.membership(\.teams, id: "espn:nfl:11").wrappedValue = true
        XCTAssertEqual(draft.preferences?.teams, Set(["espn:nfl:11"]))
        XCTAssertEqual(draft.preferences?.followTargets, Set<SportsFollowTarget>())
        var full = SportsPreferences.emptyDeviceFollowing
        full.followTargets = Set((0..<256).map {
            SportsFollowTarget(competitionId: "espn:golf:pga", participantKind: "athlete", participantId: String($0))
        })
        let limited = Draft(full)
        limited.membership(\.teams, id: "espn:nfl:11").wrappedValue = true
        XCTAssertEqual(limited.preferences, full)
        XCTAssertNotNil(limited.failure)
    }

    func testLegacyNonTeamMembershipKeepsTypedFollowsAndUnrelatedFields() throws {
        var preferences = SportsPreferences.emptyDeviceFollowing
        preferences.followTargets = [team()]
        preferences.teams = ["library-team"]
        let draft = Draft(preferences)
        draft.membership(\.leagues, id: "espn:nfl").wrappedValue = true
        let saved = try XCTUnwrap(draft.preferences)
        XCTAssertEqual(saved.leagues, ["espn:nfl"])
        XCTAssertEqual(saved.teams, preferences.teams)
        XCTAssertEqual(saved.followTargets, preferences.followTargets)
        XCTAssertNil(draft.failure)
    }

    @MainActor private final class Memory {
        var data: Data
        var writes = 0
        var failBeforeWrite = false
        var failAfterWrite = false
        init(_ data: Data) { self.data = data }
        var storage: SportsDiscoveryFollowingStorage {
            SportsDiscoveryFollowingStorage(read: { self.data }, write: {
                self.writes += 1
                if self.failBeforeWrite { throw SportsDiscoveryFollowingError.storage }
                self.data = $0
                if self.failAfterWrite {
                    self.failAfterWrite = false
                    throw SportsDiscoveryFollowingError.storage
                }
            }, readNames: { Data() }, writeNames: { _ in })
        }
    }

    func testLegacyUnreadableAndOverBudgetStorageNeverBecomesAnEditableEmptyDraft() async throws {
        for original in [Data("unreadable saved choices".utf8), Data(repeating: 65, count: 32_769)] {
            let memory = Memory(original)
            let following = SportsDiscoveryFollowingStore(storage: memory.storage)
            let sports = SportsStore()
            let context = UUID()
            following.capture(sports: sports, session: nil, context: context)
            let draft = Draft(following.preferences)
            draft.membership(\.teams, id: "espn:nfl:11", canChange: { following.canChange }).wrappedValue = true
            XCTAssertNil(draft.preferences)
            XCTAssertFalse(following.canChange)
            XCTAssertNotNil(following.failure)
            let accepted = await following.saveDraft(.emptyDeviceFollowing, sports: sports,
                session: nil, context: context, current: { true })
            XCTAssertFalse(accepted)
            XCTAssertEqual(memory.writes, 0)
            XCTAssertEqual(memory.data, original)
        }
    }

    func testLegacyEditedDraftOverDeviceBudgetKeepsOriginalBytesAndShowsFailure() async throws {
        let previous = SportsPreferences.emptyDeviceFollowing
        let original = try SportsDiscoveryFollowing.encoded(previous, onDevice: true)
        let memory = Memory(original)
        let following = SportsDiscoveryFollowingStore(storage: memory.storage)
        let sports = SportsStore()
        let context = UUID()
        following.capture(sports: sports, session: nil, context: context)
        var large = previous
        large.sports = Set((0..<256).map { String(format: "%03d", $0) + String(repeating: "x", count: 125) })
        let draft = Draft(large)
        XCTAssertGreaterThan(try JSONEncoder().encode(large).count, 32_768)
        let accepted = await following.saveDraft(try XCTUnwrap(draft.preferences), sports: sports,
            session: nil, context: context, current: { true })
        XCTAssertFalse(accepted)
        XCTAssertEqual(memory.data, original)
        XCTAssertEqual(memory.writes, 0)
        XCTAssertEqual(following.preferences, previous)
        XCTAssertEqual(draft.preferences, large)
        XCTAssertNotNil(following.failure)
    }

    func testLegacyFailedWriteKeepsTheEditedDraftAndLastAcceptedSelection() async throws {
        let previous = SportsPreferences.emptyDeviceFollowing
        let original = try SportsDiscoveryFollowing.encoded(previous, onDevice: true)
        let memory = Memory(original)
        let following = SportsDiscoveryFollowingStore(storage: memory.storage)
        let sports = SportsStore()
        let context = UUID()
        following.capture(sports: sports, session: nil, context: context)
        let draft = Draft(following.preferences)
        let binding = draft.membership(\.teams, id: "espn:nfl:11", canChange: { following.canChange })
        binding.wrappedValue = true
        memory.failBeforeWrite = true
        let accepted = await following.saveDraft(try XCTUnwrap(draft.preferences), sports: sports,
            session: nil, context: context, current: { true })
        XCTAssertFalse(accepted)
        XCTAssertTrue(binding.wrappedValue)
        XCTAssertEqual(following.preferences, previous)
        XCTAssertEqual(memory.data, original)
        XCTAssertNotNil(following.failure)
    }

    func testLegacyWriterThatThrowsAfterMutationRestoresOnlyItsAttemptedBytes() async throws {
        let previous = SportsPreferences.emptyDeviceFollowing
        let original = try SportsDiscoveryFollowing.encoded(previous, onDevice: true)
        let memory = Memory(original)
        let following = SportsDiscoveryFollowingStore(storage: memory.storage)
        let sports = SportsStore()
        let context = UUID()
        following.capture(sports: sports, session: nil, context: context)
        let draft = Draft(following.preferences)
        draft.membership(\.teams, id: "espn:nfl:11").wrappedValue = true
        memory.failAfterWrite = true
        let accepted = await following.saveDraft(try XCTUnwrap(draft.preferences), sports: sports,
            session: nil, context: context, current: { true })
        XCTAssertFalse(accepted)
        XCTAssertEqual(memory.writes, 2)
        XCTAssertEqual(memory.data, original)
        XCTAssertEqual(following.preferences, previous)
        XCTAssertNotNil(following.failure)
    }

    func testLegacyDeviceRevisionConflictPreservesOtherEditorsBytesAndRequiresReload() async throws {
        let previous = SportsPreferences.emptyDeviceFollowing
        let memory = Memory(try SportsDiscoveryFollowing.encoded(previous, onDevice: true))
        let following = SportsDiscoveryFollowingStore(storage: memory.storage)
        let sports = SportsStore()
        let context = UUID()
        following.capture(sports: sports, session: nil, context: context)
        let draft = Draft(following.preferences)
        draft.membership(\.teams, id: "espn:nfl:11").wrappedValue = true
        var other = previous
        other.teams = ["espn:nhl:4"]
        let otherBytes = try SportsDiscoveryFollowing.encoded(other, onDevice: true)
        memory.data = otherBytes
        let accepted = await following.saveDraft(try XCTUnwrap(draft.preferences), sports: sports,
            session: nil, context: context, current: { true })
        XCTAssertFalse(accepted)
        XCTAssertEqual(memory.writes, 0)
        XCTAssertEqual(memory.data, otherBytes)
        XCTAssertTrue(following.reloadRequired)
        let unchanged = draft.preferences
        draft.membership(\.teams, id: "espn:nfl:11", canChange: { following.canChange }).wrappedValue = false
        XCTAssertEqual(draft.preferences, unchanged)
    }

    func testLegacyExplicitLastUnfollowPersistsAnEmptyTypedArray() async throws {
        var previous = SportsPreferences.emptyDeviceFollowing
        previous.followTargets = [team()]
        previous.leagues = ["saved-league"]
        let memory = Memory(try SportsDiscoveryFollowing.encoded(previous, onDevice: true))
        let following = SportsDiscoveryFollowingStore(storage: memory.storage)
        let sports = SportsStore()
        let context = UUID()
        following.capture(sports: sports, session: nil, context: context)
        let draft = Draft(following.preferences)
        draft.membership(\.teams, id: "espn:nfl:11").wrappedValue = false
        let accepted = await following.saveDraft(try XCTUnwrap(draft.preferences), sports: sports,
            session: nil, context: context, current: { true })
        XCTAssertTrue(accepted)
        let saved = try SportsDiscoveryFollowing.decodedDevice(memory.data)
        XCTAssertEqual(saved.followTargets, Set<SportsFollowTarget>())
        XCTAssertTrue(saved.teams.isEmpty)
        XCTAssertEqual(saved.leagues, previous.leagues)
        XCTAssertNil(following.failure)
    }


    func testLegacyWrongTypedDefaultsRemainUntouchedInsteadOfLookingAbsent() async throws {
        let suite = "bluefin.following-test." + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set("wrong stored type", forKey: SportsPreferences.deviceFollowingKey)
        let following = SportsDiscoveryFollowingStore(storage: .defaults(defaults))
        let sports = SportsStore()
        let context = UUID()
        following.capture(sports: sports, session: nil, context: context)
        XCTAssertNil(following.preferences)
        XCTAssertFalse(following.canChange)
        XCTAssertNotNil(following.failure)
        let accepted = await following.saveDraft(.emptyDeviceFollowing, sports: sports,
            session: nil, context: context, current: { true })
        XCTAssertFalse(accepted)
        XCTAssertEqual(defaults.string(forKey: SportsPreferences.deviceFollowingKey), "wrong stored type")
    }

    func testLegacyFailedWriteNeverRollsBackAnotherEditorsNewerBytes() async throws {
        let previous = SportsPreferences.emptyDeviceFollowing
        var other = previous
        other.teams = ["espn:nhl:4"]
        let otherBytes = try SportsDiscoveryFollowing.encoded(other, onDevice: true)
        let memory = Memory(try SportsDiscoveryFollowing.encoded(previous, onDevice: true))
        var storage = memory.storage
        storage.write = { _ in
            memory.writes += 1
            memory.data = otherBytes
            throw SportsDiscoveryFollowingError.storage
        }
        let following = SportsDiscoveryFollowingStore(storage: storage)
        let sports = SportsStore()
        let context = UUID()
        following.capture(sports: sports, session: nil, context: context)
        let draft = Draft(following.preferences)
        draft.membership(\.teams, id: "espn:nfl:11").wrappedValue = true
        let accepted = await following.saveDraft(try XCTUnwrap(draft.preferences), sports: sports,
            session: nil, context: context, current: { true })
        XCTAssertFalse(accepted)
        XCTAssertEqual(memory.writes, 1)
        XCTAssertEqual(memory.data, otherBytes)
        XCTAssertEqual(following.preferences, previous)
        XCTAssertTrue(following.reloadRequired)
    }

}
