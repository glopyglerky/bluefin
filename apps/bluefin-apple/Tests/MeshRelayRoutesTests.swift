import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

final class MeshRelayRoutesTests: XCTestCase {
    private let approved = [
        "https://use1-1.relay.n0.iroh.link./",
        "https://usw1-1.relay.n0.iroh.link./"
    ]
    private func saved(relays: [String] = []) -> [String: Any] {
        ["operation": "items", "relayAllowlist": approved,
         "mesh": [
            "serverAddress": ["endpoint_id": Array(repeating: 1, count: 32),
                              "server_certificate_sha256": Array(repeating: 2, count: 32),
                              "service": "bluefin/connect/1", "relay_urls": relays,
                              "direct_addresses": ["192.0.2.8:4433"]],
            "sessionId": "synthetic-session", "deviceSeed": "synthetic-key",
            "apiOrigin": "https://account.example/"
         ]]
    }
    private func encoded(_ value: [String: Any]) throws -> Data {
        try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])
    }

    func testOnlyRoutesChangeAndSavedRequestIsUnmodified() throws {
        let original = saved()
        let originalBytes = try encoded(original)
        var routed = MeshRelayRoutes.applyingApprovedFallback(to: original, approvedRelays: Array(approved.reversed()))
        var mesh = try XCTUnwrap(routed["mesh"] as? [String: Any])
        var address = try XCTUnwrap(mesh["serverAddress"] as? [String: Any])
        XCTAssertEqual(address["relay_urls"] as? [String], approved)
        address["relay_urls"] = [String]()
        mesh["serverAddress"] = address
        routed["mesh"] = mesh
        XCTAssertEqual(try encoded(routed), originalBytes)
        XCTAssertEqual(try encoded(original), originalBytes)
    }

    func testExistingUnapprovedHintsAreNeverReplaced() throws {
        let original = saved(relays: ["https://unapproved.example/"])
        XCTAssertEqual(try encoded(MeshRelayRoutes.applyingApprovedFallback(to: original, approvedRelays: approved)),
                       try encoded(original))
    }

    func testFreshPairingRequestIsUntouched() throws {
        let original: [String: Any] = [
            "operation": "meshFinish", "serverAddress": ["relay_urls": [String]()],
            "deviceSeed": "synthetic-key", "request": ["synthetic": true]
        ]
        XCTAssertEqual(try encoded(MeshRelayRoutes.applyingApprovedFallback(to: original, approvedRelays: approved)),
                       try encoded(original))
    }

    func testInvalidOrAbsentPolicyCannotCreateRoutes() throws {
        let original = saved()
        for policy in [[], ["http://relay.example/"], ["https://user@relay.example/"],
                       ["https://relay.example/?secret=bad"], ["https://relay.example/#bad"],
                       approved + ["https://extra.example/"]] {
            XCTAssertEqual(try encoded(MeshRelayRoutes.applyingApprovedFallback(to: original, approvedRelays: policy)),
                           try encoded(original))
        }
    }

    func testQueuedRevocationUsesTheSamePinnedFallback() throws {
        var original = saved()
        original["operation"] = "meshRevoke"
        original["requestId"] = "synthetic-request"
        let routed = MeshRelayRoutes.applyingApprovedFallback(to: original, approvedRelays: approved)
        let mesh = try XCTUnwrap(routed["mesh"] as? [String: Any])
        let address = try XCTUnwrap(mesh["serverAddress"] as? [String: Any])
        XCTAssertEqual(address["relay_urls"] as? [String], approved)
        XCTAssertEqual(routed["requestId"] as? String, "synthetic-request")
        XCTAssertEqual(mesh["sessionId"] as? String, "synthetic-session")
        XCTAssertEqual(mesh["deviceSeed"] as? String, "synthetic-key")
    }
}


@MainActor final class MeshConnectionRecoveryTests: XCTestCase {
    private var ready: MeshWarmConnectionResult {
        .init(connected: true, retryable: false, reason: "ready")
    }
    private var interrupted: MeshWarmConnectionResult {
        .init(connected: false, retryable: true, reason: "network")
    }
    private func session() -> AccountSession {
        var value = AccountSession(server: "https://library.example", token: "",
            userId: "same-account", username: "listener", deviceId: "same-device", allowHttp: false)
        value.meshSessionId = String(repeating: "a", count: 64)
        return value
    }

    func testPathChangeSupersedesStalledConnectAndKeepsSavedIdentity() async {
        let context = UUID()
        let started = expectation(description: "Original path is connecting")
        let recovered = expectation(description: "Replacement path refreshes")
        var first: CheckedContinuation<MeshWarmConnectionResult, Never>?
        var requests: [AccountSession] = []
        var refreshes: [UUID] = []
        let owner = MeshConnectionRecovery(api: .init(networkChanged: {}, warm: { session in
            requests.append(session)
            if requests.count == 1 {
                return await withCheckedContinuation { first = $0; started.fulfill() }
            }
            return self.ready
        }, refresh: { value in refreshes.append(value); recovered.fulfill() },
        isCurrent: { $0 == context }))
        defer { owner.stop() }

        owner.bind(session(), context: context, observeNetwork: false)
        await fulfillment(of: [started], timeout: 2)
        // Both paths are available: a status-only observer would miss this event.
        owner.pathChanged(available: true)
        await fulfillment(of: [recovered], timeout: 2)
        first?.resume(returning: ready)
        await Task.yield()
        guard requests.count == 2 else { XCTFail("Both path attempts must be observed"); return }
        XCTAssertEqual(requests[0], requests[1])
        XCTAssertEqual(refreshes, [context])
        XCTAssertEqual(owner.state, .ready)
    }

    func testTransientLossRetriesThenRefreshesWithoutAnotherUserAction() async {
        let context = UUID()
        let recovered = expectation(description: "Retry restores the current library")
        var requests = 0
        var retryPauses: [UInt64] = []
        let owner = MeshConnectionRecovery(api: .init(networkChanged: {}, warm: { _ in
            requests += 1
            return requests == 1 ? self.interrupted : self.ready
        }, refresh: { _ in recovered.fulfill() }, isCurrent: { $0 == context },
        sleep: { pause in
            if pause < 1_000_000_000 { retryPauses.append(pause); return }
            try await Task.sleep(nanoseconds: pause)
        }))
        defer { owner.stop() }

        owner.bind(session(), context: context, observeNetwork: false)
        await fulfillment(of: [recovered], timeout: 2)
        XCTAssertEqual(requests, 2)
        XCTAssertEqual(retryPauses.count, 1)
        XCTAssertEqual(owner.state, .ready)
    }

    func testAdmissionBusyRetriesWithoutRefusingTheSavedIdentity() async {
        let context = UUID()
        let recovered = expectation(description: "Native admission becomes available")
        var requests = 0
        var retryPauses: [UInt64] = []
        let owner = MeshConnectionRecovery(api: .init(networkChanged: {}, warm: { _ in
            requests += 1
            if requests == 1 { throw RustBridgeAdmissionError.busy }
            return self.ready
        }, refresh: { _ in recovered.fulfill() }, isCurrent: { $0 == context },
        sleep: { pause in
            if pause < 1_000_000_000 { retryPauses.append(pause); return }
            try await Task.sleep(nanoseconds: pause)
        }))
        defer { owner.stop() }

        owner.bind(session(), context: context, observeNetwork: false)
        await fulfillment(of: [recovered], timeout: 2)
        XCTAssertEqual(requests, 2)
        XCTAssertEqual(retryPauses.count, 1)
        XCTAssertEqual(owner.state, .ready)
    }

    func testWarmAdmissionRemainsAvailableDuringOrdinarySaturationAndCancelsOldWaiters() async throws {
        var held: [RustBridge.Admission] = []
        defer {
            let releases = held
            Task { for admission in releases { await admission.release() } }
        }
        for _ in 0..<3 { held.append(try await RustBridge.acquireAdmission(for: "homeLatest")) }
        let admitted = expectation(description: "Warm probe uses reserved capacity")
        let warming = Task {
            let permit = try await RustBridge.acquireAdmission(for: "meshWarmConnection")
            admitted.fulfill()
            return permit
        }
        await fulfillment(of: [admitted], timeout: 2)
        warming.cancel()
        let first = try await warming.value
        held.append(first)

        let queued = expectation(description: "Obsolete path waits for the existing native probe")
        let obsolete = Task {
            queued.fulfill()
            return try await RustBridge.acquireAdmission(for: "meshWarmConnection")
        }
        await fulfillment(of: [queued], timeout: 2)
        obsolete.cancel()
        do {
            let unexpected = try await obsolete.value
            held.append(unexpected)
            XCTFail("A cancelled recovery attempt must not enter native work")
        } catch { XCTAssertTrue(error is CancellationError) }

        let replacement = Task { try await RustBridge.acquireAdmission(for: "meshWarmConnection") }
        await first.release()
        held.append(try await replacement.value)
    }

    func testUnclassifiedBridgeFailureDoesNotBecomeAnAutomaticRetry() async {
        let context = UUID()
        let attempted = expectation(description: "Protected saved connection is unavailable")
        var requests = 0
        var sleeps = 0
        let owner = MeshConnectionRecovery(api: .init(networkChanged: {}, warm: { _ in
            requests += 1
            attempted.fulfill()
            throw BluefinError.message("Saved device connection does not match this account.")
        }, refresh: { _ in XCTFail("An unproved connection must not refresh") },
        isCurrent: { $0 == context }, sleep: { _ in sleeps += 1 }))
        defer { owner.stop() }
        owner.bind(session(), context: context, observeNetwork: false)
        await fulfillment(of: [attempted], timeout: 2)
        await Task.yield()
        XCTAssertEqual(requests, 1)
        XCTAssertEqual(sleeps, 0)
        XCTAssertEqual(owner.state, .refused)
    }

    func testPermanentIdentityFailureDoesNotEnterRetryLoop() async {
        let context = UUID()
        let attempted = expectation(description: "Pinned handshake is rejected")
        var requests = 0
        var refreshes = 0
        var sleeps = 0
        let owner = MeshConnectionRecovery(api: .init(networkChanged: {}, warm: { _ in
            requests += 1
            attempted.fulfill()
            return .init(connected: false, retryable: false, reason: "authentication")
        }, refresh: { _ in refreshes += 1 }, isCurrent: { $0 == context },
        sleep: { _ in sleeps += 1 }))
        defer { owner.stop() }

        owner.bind(session(), context: context, observeNetwork: false)
        await fulfillment(of: [attempted], timeout: 2)
        await Task.yield()
        XCTAssertEqual(owner.state, .refused)
        XCTAssertEqual(requests, 1)
        XCTAssertEqual(refreshes, 0)
        XCTAssertEqual(sleeps, 0)
    }

    func testAccountRetirementFencesLateRecoveryCompletion() async {
        let context = UUID()
        let started = expectation(description: "Old account is connecting")
        var pending: CheckedContinuation<MeshWarmConnectionResult, Never>?
        var refreshes = 0
        let owner = MeshConnectionRecovery(api: .init(networkChanged: {}, warm: { _ in
            await withCheckedContinuation { pending = $0; started.fulfill() }
        }, refresh: { _ in refreshes += 1 }, isCurrent: { $0 == context }))

        owner.bind(session(), context: context, observeNetwork: false)
        await fulfillment(of: [started], timeout: 2)
        owner.stop()
        pending?.resume(returning: ready)
        await Task.yield()
        XCTAssertEqual(refreshes, 0)
        XCTAssertEqual(owner.state, .idle)
    }

    func testOfflinePathCancelsRetryAndOnlinePathRestartsImmediately() async {
        let context = UUID()
        let started = expectation(description: "Original path is waiting")
        let recovered = expectation(description: "Restored Internet refreshes")
        var pending: CheckedContinuation<MeshWarmConnectionResult, Never>?
        var requests = 0
        var refreshes = 0
        let owner = MeshConnectionRecovery(api: .init(networkChanged: {}, warm: { _ in
            requests += 1
            if requests == 1 { return await withCheckedContinuation { pending = $0; started.fulfill() } }
            return self.ready
        }, refresh: { _ in refreshes += 1; recovered.fulfill() }, isCurrent: { $0 == context }))
        defer { owner.stop() }

        owner.bind(session(), context: context, observeNetwork: false)
        await fulfillment(of: [started], timeout: 2)
        owner.pathChanged(available: false)
        pending?.resume(returning: interrupted)
        await Task.yield()
        XCTAssertEqual(owner.state, .waitingForNetwork)
        XCTAssertEqual(requests, 1)
        XCTAssertEqual(refreshes, 0)
        owner.pathChanged(available: true)
        await fulfillment(of: [recovered], timeout: 2)
        XCTAssertEqual(requests, 2)
        XCTAssertEqual(owner.state, .ready)
    }

    func testForegroundRecoveryIsNotLostBehindAnOlderLibraryRefresh() async {
        let context = UUID()
        let firstRefresh = expectation(description: "Old library read is pending")
        let resumedRefresh = expectation(description: "Foreground starts a fresh library read")
        var pending: CheckedContinuation<Void, Never>?
        var refreshes = 0
        let owner = MeshConnectionRecovery(api: .init(networkChanged: {}, warm: { _ in self.ready },
        refresh: { _ in
            refreshes += 1
            if refreshes == 1 {
                await withCheckedContinuation { pending = $0; firstRefresh.fulfill() }
            } else { resumedRefresh.fulfill() }
        }, isCurrent: { $0 == context }))
        defer { owner.stop() }

        owner.bind(session(), context: context, observeNetwork: false)
        await fulfillment(of: [firstRefresh], timeout: 2)
        owner.setForeground(false)
        owner.setForeground(true)
        await fulfillment(of: [resumedRefresh], timeout: 2)
        pending?.resume()
        await Task.yield()
        XCTAssertEqual(refreshes, 2)
        XCTAssertEqual(owner.state, .ready)
    }

    func testHealthyHeartbeatKeepsChannelWarmWithoutReloadingLibrary() async {
        let context = UUID()
        let firstHeartbeatWait = expectation(description: "Healthy channel waits for its heartbeat")
        let secondHeartbeat = expectation(description: "Authenticated heartbeat repeats")
        var heartbeat: CheckedContinuation<Void, Error>?
        var requests = 0
        var refreshes = 0
        var sleeps = 0
        let owner = MeshConnectionRecovery(api: .init(networkChanged: {}, warm: { _ in
            requests += 1
            if requests == 2 { secondHeartbeat.fulfill() }
            return self.ready
        }, refresh: { _ in refreshes += 1 }, isCurrent: { $0 == context },
        sleep: { pause in
            sleeps += 1
            if sleeps == 1 {
                XCTAssertEqual(pause, 15_000_000_000)
                try await withCheckedThrowingContinuation { heartbeat = $0; firstHeartbeatWait.fulfill() }
            } else { try await Task.sleep(nanoseconds: pause) }
        }))
        defer { owner.stop() }

        owner.bind(session(), context: context, observeNetwork: false)
        await fulfillment(of: [firstHeartbeatWait], timeout: 2)
        heartbeat?.resume()
        await fulfillment(of: [secondHeartbeat], timeout: 2)
        XCTAssertEqual(requests, 2)
        XCTAssertEqual(refreshes, 1)
        XCTAssertEqual(owner.state, .ready)
    }
}
