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

        try queue.saveReplacement(replacement, replacing: previous, verifiedBy: connection(), reconnectTarget: target())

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

        XCTAssertThrowsError(try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection(), reconnectTarget: target()))

        XCTAssertEqual(state.active?.token, previous.token)
        XCTAssertEqual(state.sessionWrites, 0)
        XCTAssertTrue(try state.records().isEmpty)
    }

    func testFailedReplacementKeepsIntentButNeverRetiresStillActiveCredential() async throws {
        let state = RetirementState(active: serverSession())
        state.failSessionSave = true
        let queue = MeshRevocationQueue(api: state.api)
        let previous = try XCTUnwrap(state.active)
        XCTAssertThrowsError(try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection(), reconnectTarget: target()))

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
        try queue.saveReplacement(replacement, replacing: previous, verifiedBy: connection(), reconnectTarget: target())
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
        try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection(), reconnectTarget: target())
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
        try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection(), reconnectTarget: target())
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
        try queue.saveReplacement(replacement, replacing: previous, verifiedBy: connection(), reconnectTarget: target())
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
        try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection(), reconnectTarget: target())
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
        XCTAssertThrowsError(try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection(), reconnectTarget: target()))
        state.active = previous
        state.active?.companionGeneration = UUID()
        XCTAssertThrowsError(try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: connection(), reconnectTarget: target()))
        state.active = previous
        var foreign = connection()
        foreign = MeshSavedSession(serverAddress: .object([
            "endpoint_id": .array(Array(repeating: .integer(3), count: 32)),
            "server_certificate_sha256": .array(Array(repeating: .integer(2), count: 32)),
            "service": .string("bluefin/connect/1")]), sessionId: foreign.sessionId,
            deviceSeed: foreign.deviceSeed, apiOrigin: "https://library.example", deviceId: foreign.deviceId,
            userId: foreign.userId)
        XCTAssertThrowsError(try queue.saveReplacement(meshSession(), replacing: previous, verifiedBy: foreign, reconnectTarget: target()))
        var otherAccount = meshSession()
        otherAccount.userId = String(repeating: "2", count: 32)
        XCTAssertThrowsError(try queue.saveReplacement(otherAccount, replacing: previous, verifiedBy: connection(), reconnectTarget: target()))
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

    func testShippedOwnerDoesNotRestoreOrAdoptLegacyBearerAccounts() async throws {
        let legacy = serverSession()
        var protectedReads = 0
        let store = LibraryStore(loadSession: { legacy }, loadConnection: { _ in
            protectedReads += 1
            throw CancellationError()
        })
        XCTAssertNil(store.session)
        XCTAssertFalse(store.signedIn)
        XCTAssertTrue(store.requiresNativeReconnect)
        XCTAssertEqual(protectedReads, 0)
        let context = store.accountContext
        do {
            try await store.signIn(server: legacy.server, username: legacy.username,
                password: "synthetic", allowHttp: false, context: context)
            XCTFail("The shipped entry sent a legacy login")
        } catch {
            XCTAssertTrue(error.localizedDescription.contains("Bluefin Connect"))
        }
        do {
            try await store.acceptLogin(.init(User: .init(Id: legacy.userId, Name: legacy.username),
                AccessToken: legacy.token, ServerId: nil), server: legacy.server, allowHttp: false, context: context)
            XCTFail("A bearer result became the active owner")
        } catch {
            XCTAssertTrue(error.localizedDescription.contains("native Bluefin Connect"))
        }
        do {
            try await store.acceptMeshSession(connection(), username: "New account")
            XCTFail("Native activation silently overwrote an unretired legacy owner")
        } catch {
            XCTAssertTrue(error.localizedDescription.contains("Reconnect the saved library"))
        }
        XCTAssertNil(store.session)
        XCTAssertEqual(store.accountContext, context)
        XCTAssertTrue(store.requiresNativeReconnect)
    }

    func testNativeRestorationRequiresItsProtectedMatchingMeshConnection() throws {
        let legacy = serverSession()
        XCTAssertNil(try MeshAccountAdmission.restore(legacy,
            hasPendingRevocation: { _ in XCTFail("A bearer record cannot request retirement state"); return false },
            admit: { _ in XCTFail("A bearer record cannot admit a native owner") }) { _ in
                XCTFail("A bearer record cannot request a mesh key")
                throw CancellationError()
            })
        let saved = meshSession(), mesh = connection()
        var events: [String] = []
        XCTAssertEqual(try MeshAccountAdmission.restore(saved,
            hasPendingRevocation: { reference in
                XCTAssertEqual(reference, mesh.sessionId); events.append("debt"); return false
            }, admit: { candidate in
                XCTAssertEqual(candidate.sessionId, mesh.sessionId)
                XCTAssertEqual(candidate.serverIdentity, saved.meshServerIdentity)
                events.append("admit")
            }) { reference in
                XCTAssertEqual(reference, mesh.sessionId); events.append("key"); return mesh
            }, saved)
        XCTAssertEqual(events, ["debt", "key", "admit"])
        let invalidSessions: [AccountSession] = [
            { var value = saved; value.token = "untrusted-bearer"; return value }(),
            { var value = saved; value.allowHttp = true; return value }(),
            { var value = saved; value.deviceId = "other-device"; return value }(),
            { var value = saved; value.meshServerIdentity = String(repeating: "f", count: 64); return value }()
        ]
        for invalid in invalidSessions {
            XCTAssertThrowsError(try MeshAccountAdmission.restore(invalid,
                hasPendingRevocation: { _ in false },
                admit: { _ in XCTFail("A mismatched protected credential cannot be admitted") }) { _ in mesh })
        }
        XCTAssertThrowsError(try MeshAccountAdmission.restore(saved,
            hasPendingRevocation: { _ in false },
            admit: { _ in XCTFail("Unavailable protected custody cannot be admitted") }) { _ in
                throw BluefinError.message("Protected key unavailable")
            })
    }

    func testNativeRestorationRefusesDebtAndLocalAdmissionFailureBeforePublishing() throws {
        let saved = meshSession(), mesh = connection()
        XCTAssertThrowsError(try MeshAccountAdmission.restore(saved,
            hasPendingRevocation: { _ in true },
            admit: { _ in XCTFail("An indebted grant cannot receive a process owner") }) { _ in
                XCTFail("An indebted grant cannot load an ordinary protected key")
                return mesh
            })
        var published: AccountSession?
        var admissions = 0
        do {
            published = try MeshAccountAdmission.restore(saved,
                hasPendingRevocation: { _ in false }, admit: { _ in
                    admissions += 1
                    throw BluefinError.message("Local owner admission is unavailable")
                }) { _ in mesh }
            XCTFail("A refused local admission published the saved account")
        } catch {
            XCTAssertTrue(error.localizedDescription.contains("Local owner admission"))
        }
        XCTAssertNil(published)
        XCTAssertEqual(admissions, 1)
        XCTAssertEqual(saved.meshSessionId, mesh.sessionId)
    }

    func testNativeRestartReconcilesSavedRetirementBeforeOwnerAdmissionAndRetriesFailedClear() throws {
        let original = try SessionVault.loadChecked()
        let originalDebt = try MeshRevocationVault.load()
        let originalPending = try MeshPendingVault.load()
        let reference = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased() +
            UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
        let template = connection()
        let retired = MeshSavedSession(serverAddress: template.serverAddress, sessionId: reference,
            deviceSeed: String(repeating: "e", count: 64), apiOrigin: template.apiOrigin,
            deviceId: template.deviceId, userId: template.userId)
        var saved = meshSession()
        saved.meshSessionId = reference
        defer {
            do {
                if let original { try SessionVault.save(original) } else { try SessionVault.clear() }
                try MeshRevocationVault.save(originalDebt)
                if let originalPending { try MeshPendingVault.save(originalPending) } else { try MeshPendingVault.clear() }
                try MeshSessionVault.clear(reference: reference)
            } catch { XCTFail("The isolated retirement fixture could not be restored: \(error)") }
        }
        try SessionVault.save(saved)
        try MeshSessionVault.save(retired)
        let request = MeshRevocation(connection: retired, requestId: String(repeating: "f", count: 64))
        try MeshRevocationVault.save([request])
        var pending = MeshPending(identity: .init(deviceSeed: "pending-device", deviceId: "pending-device",
            beginRequestId: "pending-begin", finishRequestId: "pending-finish"), code: nil, accountName: nil)
        pending.prepared = .init(request: .object(["requestId": .string("pending-finish"),
            "signature": .string("exact-pending-signature")]))
        try MeshPendingVault.save(pending)
        var keyLoads = 0
        let failed = LibraryStore(loadConnection: { _ in keyLoads += 1; return retired },
            clearSession: { throw BluefinError.message("Fixture active descriptor is locked") })
        XCTAssertNil(failed.session)
        XCTAssertFalse(failed.signedIn)
        XCTAssertFalse(failed.requiresNativeReconnect)
        XCTAssertNotNil(failed.error)
        XCTAssertEqual(keyLoads, 0)
        XCTAssertEqual(try SessionVault.loadChecked(), saved)
        XCTAssertEqual(try MeshSessionVault.load(reference: reference).sessionId, reference)
        XCTAssertEqual(try MeshRevocationVault.load().map(\.requestId), [request.requestId])
        XCTAssertThrowsError(try failed.requireNativeConnectionEntry(context: failed.accountContext))
        XCTAssertEqual(try MeshPendingVault.load()?.prepared?.request, pending.prepared?.request)

        let restarted = LibraryStore(loadConnection: { _ in keyLoads += 1; return retired })
        XCTAssertNil(restarted.session)
        XCTAssertFalse(restarted.signedIn)
        XCTAssertFalse(restarted.requiresNativeReconnect)
        XCTAssertEqual(keyLoads, 0, "Restart reconciliation must precede owner admission")
        XCTAssertNil(try SessionVault.loadChecked())
        XCTAssertThrowsError(try MeshSessionVault.load(reference: reference))
        XCTAssertEqual(try MeshRevocationVault.load().map(\.requestId), [request.requestId],
            "Local retirement must retain the exact remote revocation authority")
        XCTAssertEqual(try MeshRevocationVault.load().first?.connection?.deviceSeed, retired.deviceSeed)
        XCTAssertEqual(try MeshPendingVault.load()?.prepared?.request, pending.prepared?.request,
            "Restart reconciliation cannot consume another operation's signed Finish")
        XCTAssertNoThrow(try restarted.requireNativeConnectionEntry(context: restarted.accountContext))
    }

    func testNativeRestartClearsOnlyAcknowledgedCompletionForRetiredReference() throws {
        let original = try SessionVault.loadChecked()
        let originalDebt = try MeshRevocationVault.load()
        let originalPending = try MeshPendingVault.load()
        let reference = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased() +
            UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
        let template = connection()
        let retired = MeshSavedSession(serverAddress: template.serverAddress, sessionId: reference,
            deviceSeed: String(repeating: "e", count: 64), apiOrigin: template.apiOrigin,
            deviceId: template.deviceId, userId: template.userId)
        var saved = meshSession()
        saved.meshSessionId = reference
        defer {
            do {
                if let original { try SessionVault.save(original) } else { try SessionVault.clear() }
                try MeshRevocationVault.save(originalDebt)
                if let originalPending { try MeshPendingVault.save(originalPending) } else { try MeshPendingVault.clear() }
                try MeshSessionVault.clear(reference: reference)
            } catch { XCTFail("The isolated completion fixture could not be restored: \(error)") }
        }
        let request = MeshRevocation(connection: retired, requestId: String(repeating: "f", count: 64))
        for completionReference in [String(repeating: "b", count: 64), reference] {
            try SessionVault.save(saved)
            try MeshSessionVault.save(retired)
            try MeshRevocationVault.save([request])
            var pending = MeshPending(identity: .init(deviceSeed: retired.deviceSeed,
                deviceId: retired.deviceId, beginRequestId: "completed-begin", finishRequestId: "completed-finish"),
                code: nil, accountName: nil)
            pending.begin = .init(challengeId: String(repeating: "2", count: 64), expiresAtUnixMs: 1,
                passkey: .null, deviceProofMessage: "completed-proof", serverAddress: retired.serverAddress,
                apiOrigin: retired.apiOrigin)
            pending.prepared = .init(request: .object(["requestId": .string("completed-finish"),
                "signature": .string("exact-completed-signature")]))
            pending.completion = .init(kind: "session", id: completionReference, userId: retired.userId)
            try MeshPendingVault.save(pending)

            let restarted = LibraryStore(loadConnection: { _ in
                XCTFail("An indebted account cannot load or admit its ordinary key")
                return retired
            })
            XCTAssertNil(restarted.session)
            XCTAssertNil(try SessionVault.loadChecked())
            XCTAssertEqual(try MeshRevocationVault.load().map(\.requestId), [request.requestId])
            if completionReference == reference {
                XCTAssertNil(try MeshPendingVault.load(), "A completed retired grant must not force another Resume")
            } else {
                XCTAssertEqual(try MeshPendingVault.load()?.completion?.id, completionReference)
                XCTAssertEqual(try MeshPendingVault.load()?.prepared?.request, pending.prepared?.request,
                    "Another operation retains its exact saved Finish and acknowledged result")
            }
            XCTAssertNoThrow(try restarted.requireNativeConnectionEntry(context: restarted.accountContext))
        }
    }

    func testExplicitLegacyReconnectPreservesDeepLinkFinishAndRemoteCleanupCustody() async throws {
        let original = try SessionVault.loadChecked()
        let originalDebt = try MeshRevocationVault.load()
        let originalPending = try MeshPendingVault.load()
        defer {
            do {
                if let original { try SessionVault.save(original) } else { try SessionVault.clear() }
                try MeshRevocationVault.save(originalDebt)
                if let originalPending { try MeshPendingVault.save(originalPending) } else { try MeshPendingVault.clear() }
            } catch { XCTFail("The isolated custody fixture could not be restored: \(error)") }
        }
        let legacy = serverSession()
        try SessionVault.save(legacy)
        try MeshRevocationVault.save([])
        var pending = MeshPending(identity: .init(deviceSeed: "saved-device", deviceId: "saved-device",
            beginRequestId: "saved-begin", finishRequestId: "saved-finish"), code: nil, accountName: nil)
        pending.begin = MeshBeginResponse(challengeId: "saved-claim", expiresAtUnixMs: 1, passkey: .null,
            deviceProofMessage: "saved-proof", serverAddress: .null, apiOrigin: "https://library.example")
        pending.prepared = .init(request: .object(["requestId": .string("saved-finish"), "signature": .string("exact-saved-signature")]))
        try MeshPendingVault.save(pending)
        let store = LibraryStore()
        let presentation = MeshPairingPresentation(code: "incoming-native-code")
        store.meshPairing = presentation
        XCTAssertNil(store.session)
        XCTAssertNil(SessionVault.load(), "Ordinary clients cannot restore raw bearer custody")
        XCTAssertEqual(try SessionVault.loadChecked()?.token, legacy.token)

        let retired = await store.prepareNativeReconnect()
        XCTAssertTrue(retired)
        XCTAssertFalse(store.requiresNativeReconnect)
        XCTAssertNil(store.session)
        XCTAssertNil(try SessionVault.loadChecked())
        XCTAssertEqual(store.meshPairing?.id, presentation.id)
        XCTAssertEqual(store.meshPairing?.code, "incoming-native-code")
        let retained = try XCTUnwrap(MeshRevocationVault.load().first)
        XCTAssertEqual(retained.serverSession, legacy)
        XCTAssertEqual(retained.serverSession?.companionGeneration, legacy.companionGeneration)
        let retainedFinish = try XCTUnwrap(MeshPendingVault.load())
        XCTAssertEqual(retainedFinish.prepared?.request, pending.prepared?.request,
            "The exact signed Finish remains owned by its existing journal")
        XCTAssertEqual(retainedFinish.identity.deviceSeed, pending.identity.deviceSeed)
        XCTAssertEqual(retainedFinish.identity.beginRequestId, pending.identity.beginRequestId)
        XCTAssertEqual(retainedFinish.identity.finishRequestId, pending.identity.finishRequestId)
        XCTAssertEqual(retainedFinish.begin?.challengeId, pending.begin?.challengeId)

        let restarted = MeshRevocationQueue()
        await restarted.retry()
        XCTAssertEqual(try MeshRevocationVault.load().count, 1)
        XCTAssertEqual(try MeshRevocationVault.load().first?.serverSession, legacy)
        XCTAssertNotNil(restarted.problem, "Unimplemented trusted cleanup cannot be acknowledged")
        let restoredOwner = LibraryStore()
        XCTAssertNil(restoredOwner.session)
        XCTAssertFalse(restoredOwner.requiresNativeReconnect)
    }

    private func serverSession() -> AccountSession {
        AccountSession(server: "https://library.example", token: "previous-token",
            userId: String(repeating: "1", count: 32), username: "listener",
            deviceId: "previous-device", allowHttp: false)
    }
    private func target() throws -> MeshReconnectTarget {
        try XCTUnwrap(MeshReconnectTarget(session: serverSession()))
            .bindingIssuedInvitation("synthetic-current-account-invitation")
    }

    private func meshSession() -> AccountSession {
        var session = serverSession()
        session.token = ""; session.deviceId = "mesh-device"; session.meshSessionId = String(repeating: "a", count: 64)
        session.meshServerIdentity = connection().serverIdentity
        return session
    }
    private func connection() -> MeshSavedSession {
        MeshSavedSession(serverAddress: .object([
            "endpoint_id": .array(Array(repeating: .integer(1), count: 32)),
            "server_certificate_sha256": .array(Array(repeating: .integer(2), count: 32)),
            "service": .string("bluefin/connect/1")]), sessionId: String(repeating: "a", count: 64),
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

final class PasskeyEnrollmentTests: XCTestCase {
    private var serverAddress: MeshJSON {
        .object(["endpoint_id": .array(Array(repeating: .integer(1), count: 32)),
            "server_certificate_sha256": .array(Array(repeating: .integer(2), count: 32)),
            "service": .string("bluefin/connect/1")])
    }
    private let binding = String(repeating: "1", count: 32)

    private func options(_ kind: String = "registration", modify: (inout [String: Any]) -> Void = { _ in }) throws -> MeshPasskeyOptions {
        let challenge = MeshNativePasskeyRequest.encode(Data(repeating: 7, count: 32))
        let profile = MeshPasskeyOptions(kind: kind, username: "Current account", rpId: "accounts.example",
            origin: "https://accounts.example", publicKey: .null, accountBindingId: binding)
        let handle = try MeshNativePasskeyRequest.userHandle(profile, serverAddress: serverAddress)
        var key: [String: Any] = ["challenge": challenge]
        if kind == "registration" {
            key["rp"] = ["id": "accounts.example", "name": "Bluefin"]
            key["user"] = ["id": MeshNativePasskeyRequest.encode(handle),
                "name": "Current account", "displayName": "Current account"]
            key["pubKeyCredParams"] = [["type": "public-key", "alg": -7]]
            key["authenticatorSelection"] = ["userVerification": "required", "residentKey": "required"]
        } else {
            key["rpId"] = "accounts.example"
            key["userVerification"] = "required"
            key["allowCredentials"] = [["type": "public-key", "id": "AQID"]]
        }
        modify(&key)
        return MeshPasskeyOptions(kind: kind, username: "Current account", rpId: "accounts.example",
            origin: "https://accounts.example", publicKey: try MeshJSON.from(key), accountBindingId: binding)
    }

    func testNativeRegistrationUsesServerBoundUserHandleAndRequiredVerification() throws {
        let request = try MeshNativePasskeyRequest(options(), relyingParty: "accounts.example", serverAddress: serverAddress)
        XCTAssertEqual(request.kind, "registration")
        XCTAssertEqual(request.userID, try MeshNativePasskeyRequest.userHandle(options(), serverAddress: serverAddress))
        XCTAssertEqual(request.challenge, Data(repeating: 7, count: 32))
        XCTAssertEqual(request.name, "Current account")
    }

    func testNativeAssertionPreservesAllowedCredentialIDs() throws {
        let request = try MeshNativePasskeyRequest(options("assertion"), relyingParty: "accounts.example", serverAddress: serverAddress)
        XCTAssertEqual(request.allowedCredentials, [Data([1, 2, 3])])
        XCTAssertNil(request.userID)
    }

    func testDifferentRelyingPartyCannotOpenTheNativePrompt() throws {
        XCTAssertThrowsError(try MeshNativePasskeyRequest(options(), relyingParty: "other.example", serverAddress: serverAddress))
    }

    func testMissingOrMalformedPackagedIdentityFailsBeforePairing() {
        for identity in ["", "$(BLUEFIN_PASSKEY_RP_ID)", "https://accounts.example", ".accounts.example", "Accounts.example", "accounts..example", "accounts.example.", "127.0.0.1"] {
            XCTAssertThrowsError(try MeshNativePasskeyRequest.validateRelyingParty(identity), identity)
        }
    }

    func testCrossOriginOrInsecureProfileCannotRequestAnAccountPassword() throws {
        let valid = try options()
        for origin in ["http://accounts.example", "https://other.example", "https://accounts.example@other.example", "https://accounts.example:444", "https://accounts.example/signin", "https://sub.accounts.example", "https://accounts.example:443", "https://accounts.example/"] {
            let invalid = MeshPasskeyOptions(kind: "account_verification", username: valid.username,
                rpId: valid.rpId, origin: origin, publicKey: .null)
            XCTAssertThrowsError(try MeshNativePasskeyRequest.validateProfile(invalid, relyingParty: "accounts.example"))
        }
    }

    func testNativePromptCannotWeakenUserVerification() throws {
        let assertion = try options("assertion") { $0["userVerification"] = "preferred" }
        let registration = try options { $0["authenticatorSelection"] = ["userVerification": "discouraged"] }
        XCTAssertThrowsError(try MeshNativePasskeyRequest(assertion, relyingParty: "accounts.example", serverAddress: serverAddress))
        XCTAssertThrowsError(try MeshNativePasskeyRequest(registration, relyingParty: "accounts.example", serverAddress: serverAddress))
    }

    func testMalformedChallengeOrNestedRelyingPartyIsRejected() throws {
        for challenge in ["", "AQID", "AA==", "not a challenge", String(repeating: "A", count: 4096)] {
            XCTAssertThrowsError(try MeshNativePasskeyRequest(options { $0["challenge"] = challenge }, relyingParty: "accounts.example", serverAddress: serverAddress))
        }
        XCTAssertThrowsError(try MeshNativePasskeyRequest(options { $0["rp"] = ["id": "other.example"] }, relyingParty: "accounts.example", serverAddress: serverAddress))
    }

    func testExistingExcludedCredentialIsNotSilentlyOverwritten() throws {
        let value = try options { $0["excludeCredentials"] = [["type": "public-key", "id": "AQID"]] }
        XCTAssertThrowsError(try MeshNativePasskeyRequest(value, relyingParty: "accounts.example", serverAddress: serverAddress))
    }
    func testScopedUserHandleMatchesRustAndCannotTargetAnotherNAS() throws {
        let value = try options()
        let handle = try MeshNativePasskeyRequest.userHandle(value, serverAddress: serverAddress)
        XCTAssertEqual(MeshNativePasskeyRequest.encode(handle), "yHb_gwWt1l1xeKtETfWsuA")
        let other: MeshJSON = .object([
            "endpoint_id": .array(Array(repeating: .integer(3), count: 32)),
            "server_certificate_sha256": .array(Array(repeating: .integer(2), count: 32)),
            "service": .string("bluefin/connect/1")])
        XCTAssertNotEqual(try MeshNativePasskeyRequest.userHandle(value, serverAddress: other), handle)
        XCTAssertThrowsError(try MeshNativePasskeyRequest(value, relyingParty: "accounts.example", serverAddress: other),
            "Another NAS cannot overwrite the original OS passkey user handle")
        var forged = value
        forged.expectedUserHandle = "AAAAAAAAAAAAAAAAAAAAAA"
        XCTAssertThrowsError(try MeshNativePasskeyRequest.userHandle(forged, serverAddress: serverAddress))
        var empty = value
        empty.accountBindingId = String(repeating: "0", count: 32)
        XCTAssertThrowsError(try MeshNativePasskeyRequest.userHandle(empty, serverAddress: serverAddress))
    }

    func testAssertionForAnotherNASCannotLeaveTheNativeProvider() throws {
        let expected = try MeshNativePasskeyRequest.userHandle(options("assertion"), serverAddress: serverAddress)
        XCTAssertNoThrow(try MeshNativePasskeyRequest.validateAssertionUserHandle(expected, expected: expected))
        XCTAssertThrowsError(try MeshNativePasskeyRequest.validateAssertionUserHandle(Data(), expected: expected))
        XCTAssertThrowsError(try MeshNativePasskeyRequest.validateAssertionUserHandle(Data(repeating: 0, count: 16), expected: expected))
    }

}
