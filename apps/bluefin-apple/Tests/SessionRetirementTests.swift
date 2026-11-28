import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class SessionRetirementTests: XCTestCase {
    func testReplacementProtectsOldCredentialBeforeSavingNewSession() throws {
        let state = RetirementState(active: serverSession())
        let queue = MeshRevocationQueue(api: state.api)
        let previous = try XCTUnwrap(state.active)
        let replacement = meshSession()

        try queue.saveReplacement(replacement, replacing: previous, verifiedBy: connection())

        XCTAssertEqual(state.events, ["intent", "session"])
        let request = try XCTUnwrap(state.records().first)
        XCTAssertEqual(request.serverSession?.token, previous.token)
        XCTAssertEqual(request.serverSession?.server, previous.server)
        XCTAssertEqual(request.serverSession?.userId, previous.userId)
        XCTAssertEqual(request.serverSession?.deviceId, previous.deviceId)
        XCTAssertNil(request.connection)
        XCTAssertEqual(state.active?.meshSessionId, replacement.meshSessionId)
        XCTAssertEqual(queue.count, 1)
        XCTAssertTrue(state.retired.isEmpty)
    }

    func testFailedIntentPersistenceNeverReplacesActiveSession() throws {
        let state = RetirementState(active: serverSession())
        state.failIntentSave = true
        let queue = MeshRevocationQueue(api: state.api)
        let previous = try XCTUnwrap(state.active)

        XCTAssertThrowsError(try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection()))

        XCTAssertEqual(state.active?.token, previous.token)
        XCTAssertEqual(state.sessionWrites, 0)
        XCTAssertTrue(try state.records().isEmpty)
    }

    func testFailedReplacementKeepsIntentButNeverRetiresStillActiveCredential() async throws {
        let state = RetirementState(active: serverSession())
        state.failSessionSave = true
        let queue = MeshRevocationQueue(api: state.api)
        let previous = try XCTUnwrap(state.active)
        XCTAssertThrowsError(try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection()))

        await queue.retry()

        XCTAssertEqual(try state.records().count, 1)
        XCTAssertEqual(state.active?.token, previous.token)
        XCTAssertTrue(state.retired.isEmpty)
        XCTAssertEqual(queue.count, 1)
        XCTAssertNotNil(queue.problem)
    }

    func testRestartRetriesOnlyOldCredentialAndKeepsReplacementAfterNetworkFailure() async throws {
        let state = RetirementState(active: serverSession())
        let previous = try XCTUnwrap(state.active)
        let replacement = meshSession()
        let queue = MeshRevocationQueue(api: state.api)
        try queue.saveReplacement(replacement, replacing: previous, verifiedBy: connection())
        state.remote = { _ in throw BluefinError.message("Server returned HTTP 401") }
        await queue.retry()
        XCTAssertEqual(try state.records().count, 1)
        XCTAssertNotNil(queue.problem)
        XCTAssertEqual(state.active?.meshSessionId, replacement.meshSessionId)

        // Recreate the owner from serialized persistence, as a launch would.
        let restoredQueue = MeshRevocationQueue(api: state.api)
        state.remote = nil
        await restoredQueue.retry()

        XCTAssertEqual(state.retired.map(\.token), [previous.token, previous.token])
        XCTAssertTrue(state.retired.allSatisfy { $0.meshSessionId == nil && $0.server == previous.server })
        XCTAssertTrue(state.meshRevocations.isEmpty)
        XCTAssertTrue(try state.records().isEmpty)
        XCTAssertEqual(state.sessionWrites, 1)
        XCTAssertEqual(state.active?.meshSessionId, replacement.meshSessionId)
        XCTAssertEqual(restoredQueue.count, 0)
        XCTAssertNil(restoredQueue.problem)
    }

    func testLockedActiveVaultRetainsRetirementWithoutSendingCredential() async throws {
        let state = RetirementState(active: serverSession())
        let queue = MeshRevocationQueue(api: state.api)
        let previous = try XCTUnwrap(state.active)
        try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection())
        state.activeLocked = true

        await queue.retry()

        XCTAssertTrue(state.retired.isEmpty)
        XCTAssertEqual(try state.records().count, 1)
        XCTAssertNotNil(queue.problem)
    }

    func testLateAcknowledgementCannotEraseNewIntentOrChangeNewAccount() async throws {
        let state = RetirementState(active: serverSession())
        let queue = MeshRevocationQueue(api: state.api)
        let previous = try XCTUnwrap(state.active)
        try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection())
        let oldID = try XCTUnwrap(state.records().first?.requestId)
        let started = expectation(description: "Old server retirement is in flight")
        var pending: CheckedContinuation<Void, Error>?
        state.remote = { _ in
            try await withCheckedThrowingContinuation { pending = $0; started.fulfill() }
        }
        let first = Task { await queue.retry() }
        await fulfillment(of: [started], timeout: 2)
        guard let pending else { first.cancel(); XCTFail("Retirement never suspended"); return }

        var newAccount = serverSession()
        newAccount.userId = String(repeating: "2", count: 32)
        newAccount.token = "new-account-token"
        newAccount.deviceId = "new-account-device"
        state.active = newAccount
        try await queue.prepare(newAccount)
        let newID = try XCTUnwrap(state.records().last?.requestId)
        XCTAssertNotEqual(oldID, newID)
        pending.resume(returning: ())
        await first.value

        XCTAssertEqual(try state.records().map(\.requestId), [newID])
        XCTAssertEqual(state.active?.token, newAccount.token)
        XCTAssertEqual(state.sessionWrites, 1)
        XCTAssertEqual(state.retired.map(\.token), [previous.token])
        XCTAssertEqual(queue.count, 1)
        XCTAssertFalse(queue.busy)
    }

    func testInFlightRetirementRejectsReactivationButAllowsFreshCredentials() async throws {
        let state = RetirementState(active: serverSession())
        let queue = MeshRevocationQueue(api: state.api)
        let previous = try XCTUnwrap(state.active)
        let replacement = meshSession()
        try queue.saveReplacement(replacement, replacing: previous, verifiedBy: connection())
        let started = expectation(description: "The previous credential is being retired")
        var pending: CheckedContinuation<Void, Error>?
        state.remote = { _ in
            try await withCheckedThrowingContinuation { pending = $0; started.fulfill() }
        }
        let retirement = Task { await queue.retry() }
        await fulfillment(of: [started], timeout: 2)
        guard let pending else { retirement.cancel(); XCTFail("Retirement never suspended"); return }
        var acknowledged = false
        defer { if !acknowledged { pending.resume(throwing: CancellationError()) } }

        var replayed = previous
        replayed.server = "https://LIBRARY.EXAMPLE:443/"
        replayed.companionGeneration = UUID()
        XCTAssertThrowsError(try queue.saveLogin(replayed))
        XCTAssertEqual(state.sessionWrites, 1)
        XCTAssertEqual(state.active?.meshSessionId, replacement.meshSessionId)

        var fresh = previous
        fresh.token = "genuinely-fresh-token"
        fresh.companionGeneration = UUID()
        try queue.saveLogin(fresh)
        XCTAssertEqual(state.active?.token, fresh.token)
        var otherAccount = fresh
        otherAccount.userId = String(repeating: "2", count: 32)
        otherAccount.token = "other-account-token"
        otherAccount.companionGeneration = UUID()
        try queue.saveLogin(otherAccount)
        XCTAssertEqual(state.sessionWrites, 3)

        pending.resume(returning: ())
        acknowledged = true
        await retirement.value
        XCTAssertEqual(state.active?.token, otherAccount.token)
        XCTAssertEqual(state.active?.userId, otherAccount.userId)
        XCTAssertEqual(state.sessionWrites, 3)
        XCTAssertEqual(state.retired.map(\.token), [previous.token])
        XCTAssertTrue(try state.records().isEmpty)
    }

    func testAcknowledgementIsBoundToIntentGenerationEvenForSameCredential() async throws {
        let state = RetirementState(active: serverSession())
        let queue = MeshRevocationQueue(api: state.api)
        let previous = try XCTUnwrap(state.active)
        try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection())
        let started = expectation(description: "The captured intent is in flight")
        var pending: CheckedContinuation<Void, Error>?
        state.remote = { _ in
            try await withCheckedThrowingContinuation { pending = $0; started.fulfill() }
        }
        let first = Task { await queue.retry() }
        await fulfillment(of: [started], timeout: 2)
        guard let pending else { first.cancel(); XCTFail("Retirement never suspended"); return }
        let newer = MeshRevocation(serverSession: previous, requestId: "newer-intent")
        try state.replace([newer])
        pending.resume(returning: ())
        await first.value

        XCTAssertEqual(try state.records().map(\.requestId), [newer.requestId])
        XCTAssertEqual(queue.count, 1)
        XCTAssertEqual(state.active?.meshSessionId, meshSession().meshSessionId)
    }

    func testStaleCredentialAndForeignReplacementAreRejectedBeforePersistence() throws {
        let previous = serverSession()
        let state = RetirementState(active: previous)
        let queue = MeshRevocationQueue(api: state.api)
        state.active?.token = "a-newer-login"
        XCTAssertThrowsError(try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection()))
        state.active = previous
        state.active?.companionGeneration = UUID()
        XCTAssertThrowsError(try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection()))
        state.active = previous
        var foreign = connection()
        foreign = MeshSavedSession(serverAddress: foreign.serverAddress, sessionId: foreign.sessionId,
            deviceSeed: foreign.deviceSeed, apiOrigin: "https://unrelated.example", deviceId: foreign.deviceId,
            userId: foreign.userId)
        XCTAssertThrowsError(try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: foreign))
        var otherAccount = meshSession()
        otherAccount.userId = String(repeating: "2", count: 32)
        XCTAssertThrowsError(try queue.saveReplacement(otherAccount, replacing: previous, verifiedBy: connection()))
        XCTAssertTrue(try state.records().isEmpty)
        XCTAssertEqual(state.sessionWrites, 0)
    }

    func testLegacySignOutPreservesOriginalEndpointAndWaitsForLocalClear() async throws {
        var previous = serverSession()
        previous.server = "http://127.0.0.1:8096/jellyfin"
        previous.allowHttp = true
        let state = RetirementState(active: previous)
        let queue = MeshRevocationQueue(api: state.api)
        try await queue.prepare(previous)
        await queue.retry()
        XCTAssertTrue(state.retired.isEmpty)
        XCTAssertEqual(queue.count, 1)

        state.active = nil // Successful SessionVault.clear is the local sign-out boundary.
        await queue.retry()
        XCTAssertEqual(state.retired.first?.server, previous.server)
        XCTAssertEqual(state.retired.first?.token, previous.token)
        XCTAssertEqual(state.retired.first?.allowHttp, true)
        XCTAssertNil(state.active)
        XCTAssertTrue(try state.records().isEmpty)
    }

    func testLateAuthenticationResultCannotAdoptAnotherAccountLifetime() async throws {
        let store = LibraryStore()
        store.explore()
        let initiatingContext = store.accountContext
        let started = expectation(description: "Authentication started in the old account lifetime")
        var pending: CheckedContinuation<LoginResult, Never>?
        let attempt = Task { () -> Bool in
            let result = await withCheckedContinuation { pending = $0; started.fulfill() }
            do {
                try await store.acceptLogin(result, server: "https://expired-login.example", allowHttp: false,
                                            context: initiatingContext)
                XCTFail("A stale authentication result activated a session")
                return false
            } catch is CancellationError {
                return true
            } catch {
                XCTFail("Stale authentication must stop before WatchCompanion or vault access: \(error)")
                return false
            }
        }
        await fulfillment(of: [started], timeout: 2)
        guard let pending else { attempt.cancel(); XCTFail("Authentication never suspended"); return }
        store.explore() // Account/sign-out transitions rotate this same lifetime.
        let currentContext = store.accountContext
        let currentSession = store.session
        let currentPreview = store.preview
        XCTAssertNotEqual(initiatingContext, currentContext)
        pending.resume(returning: LoginResult(
            User: .init(Id: String(repeating: "9", count: 32), Name: "Late account"),
            AccessToken: "late-authentication-token", ServerId: nil))
        let rejected = await attempt.value

        XCTAssertTrue(rejected)
        XCTAssertEqual(store.accountContext, currentContext)
        XCTAssertEqual(store.session?.token, currentSession?.token)
        XCTAssertEqual(store.session?.userId, currentSession?.userId)
        XCTAssertEqual(store.preview, currentPreview)
    }

    func testLegacyOriginAliasesCannotReactivateOrRetireAnActiveCredential() async throws {
        let cases: [(String, [String], Bool)] = [
            ("https://library.example/jellyfin", ["https://LIBRARY.EXAMPLE:443/jellyfin/", "https://library.example/other"], false),
            ("http://media.local:80/jellyfin", ["http://MEDIA.LOCAL/jellyfin/", "http://media.local/other"], true)
        ]
        for (endpoint, aliases, allowHttp) in cases {
            var previous = serverSession()
            previous.server = endpoint; previous.allowHttp = allowHttp
            let state = RetirementState(active: previous)
            let queue = MeshRevocationQueue(api: state.api)
            try await queue.prepare(previous)
            for alias in aliases {
                var replayed = previous
                replayed.server = alias; replayed.companionGeneration = UUID()
                XCTAssertThrowsError(try queue.saveLogin(replayed))
                XCTAssertEqual(state.sessionWrites, 0)
                // An older installed app may already have saved this equivalent URL.
                state.active = replayed
                await queue.retry()
                XCTAssertTrue(state.retired.isEmpty)
                XCTAssertEqual(queue.count, 1)
            }
            state.active = nil
            await queue.retry()
            XCTAssertEqual(state.retired.map(\.server), [endpoint])
            XCTAssertEqual(state.retired.first?.allowHttp, allowHttp)
            XCTAssertTrue(try state.records().isEmpty)
        }
    }

    func testExistingMeshOnlyRecordRemainsReadableAndUsesMeshRevocation() async throws {
        struct LegacyRecord: Encodable { let connection: MeshSavedSession; let requestId: String }
        let saved = connection()
        let data = try JSONEncoder().encode([LegacyRecord(connection: saved, requestId: "existing-request")])
        let state = RetirementState(active: nil)
        state.data = data
        let request = try XCTUnwrap(state.records().first)
        XCTAssertTrue(request.valid)
        XCTAssertNil(request.serverSession)
        let queue = MeshRevocationQueue(api: state.api)

        await queue.retry()

        XCTAssertEqual(state.meshRevocations, [saved.sessionId + ":existing-request"])
        XCTAssertTrue(state.retired.isEmpty)
        XCTAssertTrue(try state.records().isEmpty)
    }

    private func serverSession() -> AccountSession {
        AccountSession(server: "https://library.example", token: "previous-token",
            userId: String(repeating: "1", count: 32), username: "listener",
            deviceId: "previous-device", allowHttp: false)
    }
    private func meshSession() -> AccountSession {
        var session = serverSession()
        session.token = ""; session.deviceId = "mesh-device"; session.meshSessionId = String(repeating: "a", count: 64)
        return session
    }
    private func connection() -> MeshSavedSession {
        MeshSavedSession(serverAddress: .object([:]), sessionId: String(repeating: "a", count: 64),
            deviceSeed: "synthetic-device-key", apiOrigin: "https://library.example",
            deviceId: "mesh-device", userId: String(repeating: "1", count: 32))
    }
}

@MainActor private final class RetirementState {
    var data = Data("[]".utf8)
    var active: AccountSession?
    var events: [String] = []
    var retired: [AccountSession] = []
    var meshRevocations: [String] = []
    var sessionWrites = 0
    var failIntentSave = false
    var failSessionSave = false
    var activeLocked = false
    var remote: (@MainActor (AccountSession) async throws -> Void)?
    init(active: AccountSession?) { self.active = active }
    func records() throws -> [MeshRevocation] { try JSONDecoder().decode([MeshRevocation].self, from: data) }
    func replace(_ values: [MeshRevocation]) throws { data = try JSONEncoder().encode(values) }
    var api: MeshRevocationAPI {
        MeshRevocationAPI(load: { try self.records() }, save: { values in
            if self.failIntentSave { throw BluefinError.message("Keychain unavailable") }
            try self.replace(values); self.events.append("intent")
        }, activeSession: {
            if self.activeLocked { throw BluefinError.message("Keychain locked") }
            return self.active
        }, saveSession: { session in
            if self.failSessionSave { throw BluefinError.message("Session write failed") }
            self.events.append("session"); self.active = session; self.sessionWrites += 1
        }, requestID: { "synthetic-request" }, revokeMesh: { connection, requestID in
            self.meshRevocations.append(connection.sessionId + ":" + requestID)
        }, retireServer: { session in
            self.retired.append(session)
            try await self.remote?(session)
        })
    }
}

@MainActor final class PasskeyEnrollmentTests: XCTestCase {
    private func enrolledAccount() -> AccountSession {
        AccountSession(server: "https://bluefin.example", token: "current-account-token",
            userId: "423f3461-3b7b-46ae-83d6-034c11a78c13", username: "Current account",
            deviceId: "existing-phone", allowHttp: false)
    }

    func testMatchingPasskeyPreservesTemporaryCredentialWithoutReplacingTheSavedAccount() throws {
        let active = enrolledAccount()
        let original = active
        let context = UUID()
        let enrollment = try XCTUnwrap(PasskeyEnrollmentTarget(session: active, context: context))
        var retirement: [AccountSession] = []
        let result = LoginResult(User: .init(Id: active.userId.replacingOccurrences(of: "-", with: "").uppercased(), Name: "Verified account"),
            AccessToken: "temporary-verification-token", ServerId: nil)

        try enrollment.complete(result, currentSession: active, currentContext: context, signingOut: false,
            preserveTemporaryCredential: { retirement.append($0) })

        XCTAssertEqual(active, original)
        XCTAssertEqual(retirement.map(\.token), [result.AccessToken])
        XCTAssertEqual(retirement.first?.server, active.server)
        XCTAssertEqual(retirement.first?.deviceId, enrollment.deviceId)
        XCTAssertNotEqual(retirement.first?.deviceId, active.deviceId)
        XCTAssertNil(retirement.first?.meshSessionId)
    }

    func testLatePasskeyResponseStillRetiresItsCredentialAfterTheAccountContextChanges() throws {
        let active = enrolledAccount()
        let context = UUID()
        let enrollment = try XCTUnwrap(PasskeyEnrollmentTarget(session: active, context: context))
        var retirement: [AccountSession] = []
        let result = LoginResult(User: .init(Id: active.userId, Name: active.username),
            AccessToken: "late-verification-token", ServerId: nil)

        XCTAssertThrowsError(try enrollment.complete(result, currentSession: active, currentContext: UUID(),
            signingOut: false, preserveTemporaryCredential: { retirement.append($0) })) { error in
            XCTAssertTrue(error is CancellationError)
        }

        XCTAssertEqual(retirement.map(\.token), [result.AccessToken])
    }

    func testPasskeyCompletionCannotRetireTheActiveLibraryCredential() throws {
        let active = enrolledAccount()
        let context = UUID()
        let enrollment = try XCTUnwrap(PasskeyEnrollmentTarget(session: active, context: context))
        var retirement: [AccountSession] = []
        let result = LoginResult(User: .init(Id: active.userId, Name: active.username),
            AccessToken: active.token, ServerId: nil)

        XCTAssertThrowsError(try enrollment.complete(result, currentSession: active, currentContext: context,
            signingOut: false, preserveTemporaryCredential: { retirement.append($0) }))

        XCTAssertTrue(retirement.isEmpty)
    }

    func testPasskeyUpgradeStopsWhenTheTemporaryCredentialCannotBeSavedForRetirement() throws {
        let active = enrolledAccount()
        let context = UUID()
        let enrollment = try XCTUnwrap(PasskeyEnrollmentTarget(session: active, context: context))
        let result = LoginResult(User: .init(Id: active.userId, Name: active.username),
            AccessToken: "temporary-verification-token", ServerId: nil)

        XCTAssertThrowsError(try enrollment.complete(result, currentSession: active, currentContext: context,
            signingOut: false, preserveTemporaryCredential: { _ in throw BluefinError.message("Keychain unavailable") }))
    }

    func testSigningOutOrChangingTheSavedSessionPreventsPasskeyContinuation() throws {
        let active = enrolledAccount()
        let context = UUID()
        let enrollment = try XCTUnwrap(PasskeyEnrollmentTarget(session: active, context: context))
        var changed = active
        changed.token = "replacement-account-token"
        let result = LoginResult(User: .init(Id: active.userId, Name: active.username),
            AccessToken: "temporary-verification-token", ServerId: nil)
        for (current, signingOut) in [(active, true), (changed, false)] {
            var retirement: [AccountSession] = []
            XCTAssertThrowsError(try enrollment.complete(result, currentSession: current, currentContext: context,
                signingOut: signingOut, preserveTemporaryCredential: { retirement.append($0) }))
            XCTAssertEqual(retirement.map(\.token), [result.AccessToken])
        }
    }

    func testAnotherAccountsPasskeyCannotContinueTheSavedAccountsUpgrade() throws {
        let active = enrolledAccount()
        let context = UUID()
        let enrollment = try XCTUnwrap(PasskeyEnrollmentTarget(session: active, context: context))
        var retirement: [AccountSession] = []
        let result = LoginResult(User: .init(Id: "dfdf0edd-a104-42af-9bea-25c61cbd043f", Name: "Other account"),
            AccessToken: "temporary-other-account-token", ServerId: nil)

        XCTAssertThrowsError(try enrollment.complete(result, currentSession: active, currentContext: context,
            signingOut: false, preserveTemporaryCredential: { retirement.append($0) }))

        XCTAssertEqual(retirement.map(\.userId), [result.User.Id])
        XCTAssertEqual(retirement.map(\.token), [result.AccessToken])
        XCTAssertEqual(retirement.first?.server, active.server)
        XCTAssertNotEqual(retirement.first?.deviceId, active.deviceId)
    }
}
