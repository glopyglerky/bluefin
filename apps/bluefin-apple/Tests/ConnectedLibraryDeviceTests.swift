import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class ConnectedLibraryDeviceTests: XCTestCase {
    private func session() -> AccountSession {
        var session = AccountSession(server: "https://library.example", token: "", userId: "test-user", username: "User", deviceId: "test-device", allowHttp: false)
        session.meshSessionId = String(repeating: "a", count: 64)
        return session
    }
    private func reply(_ edit: (inout [String: Any]) -> Void = { _ in }) throws -> ConnectedLibraryDeviceSnapshot {
        var value: [String: Any] = ["state": "linked", "peers": [["endpoint_id": Array(repeating: 1, count: 32), "certificate_sha256": Array(repeating: 2, count: 32)]],
            "issuing": false, "canCancelPending": false,
            "protocols": ["running": true, "starting": false, "paused": false, "receiving": false, "received_bytes": 0, "error": "", "groups": [], "imports": [], "shares": [], "max_import_bytes": 32768, "refresh_required": false, "events": []]]
        edit(&value)
        return try JSONDecoder().decode(ConnectedLibraryDeviceSnapshot.self, from: JSONSerialization.data(withJSONObject: value))
    }
    func testCurrentAccountOnlyAndNoMutationOnRetirement() async throws {
        var requests: [MeshJSON] = []; let response = try reply()
        let model = ConnectedLibraryDevice { _, body in requests.append(body); return response }
        var legacy = session(); legacy.meshSessionId = nil; legacy.token = "old-bearer"
        model.attach(session: legacy, current: { true }); await model.send("status")
        XCTAssertTrue(requests.isEmpty); XCTAssertNil(model.ownerID)
        model.attach(session: session(), current: { true }); await model.send("status")
        XCTAssertEqual(requests, [.object(["action": .string("status")])]); XCTAssertNotNil(model.snapshot)
        let captured = model.ownerID; model.retire(); await model.send("issue", owner: captured)
        XCTAssertEqual(requests.count, 1); XCTAssertNil(model.snapshot)
    }
    func testLateResponseCannotEnterAReplacementOwner() async throws {
        let entered = expectation(description: "Captured request started")
        var release: CheckedContinuation<ConnectedLibraryDeviceSnapshot, Error>?
        var eligible = true; let response = try reply()
        let model = ConnectedLibraryDevice { _, _ in
            try await withCheckedThrowingContinuation { release = $0; entered.fulfill() }
        }
        model.attach(session: session(), current: { eligible })
        let request = Task { await model.send("status") }
        await fulfillment(of: [entered], timeout: 2)
        eligible = false; model.retire(); release?.resume(returning: response); await request.value
        XCTAssertNil(model.snapshot); XCTAssertNil(model.ownerID)
    }
    func testUncertainMutationReadsStatusWithoutReplayingTheClaim() async throws {
        var actions: [String] = []; let response = try reply { value in
            value["state"] = "linking"; value["pendingPhase"] = "confirming"; value["expiresAtUnixMs"] = 1234
        }
        let model = ConnectedLibraryDevice { _, body in
            let action = body["action"].string!; actions.append(action)
            if action == "claim" { throw BluefinError.message("Connection interrupted") }
            return response
        }
        model.attach(session: session(), current: { true })
        await model.send("claim", fields: ["code": .string("MC1-EXAMPLE")])
        XCTAssertEqual(actions, ["claim", "status"]); XCTAssertEqual(model.snapshot?.pendingPhase, "confirming")
        XCTAssertEqual(model.problem, "Connection interrupted")
    }
    func testSnapshotRejectsUnpairedScopesAndAcceptsVerifiedEmptyResult() throws {
        XCTAssertThrowsError(try reply { value in
            var p = value["protocols"] as! [String: Any]
            p["groups"] = [["topic": String(repeating: "b", count: 64), "code": "BFG1-" + String(repeating: "b", count: 64), "label": "Not approved", "peers": [String(repeating: "c", count: 64)]]]
            value["protocols"] = p
        }.validated())
        let empty = try reply { value in
            var p = value["protocols"] as! [String: Any]
            p["received"] = ["hash": String(repeating: "d", count: 64), "sender": String(repeating: "01", count: 32), "bytes": 0, "data": ""]
            value["protocols"] = p
        }.validated()
        XCTAssertEqual(try empty.protocols.received?.decoded(), Data())
    }
    func testOldImportCannotUseAReopenedPresentation() async throws {
        var calls = 0; let response = try reply()
        let model = ConnectedLibraryDevice { _, _ in calls += 1; return response }
        model.attach(session: session(), current: { true }); let old = try XCTUnwrap(model.ownerID)
        model.retire(); model.attach(session: session(), current: { true })
        await model.importData(Data([1, 2, 3]), label: "Selected file", owner: old)
        XCTAssertEqual(calls, 0)
        await model.importData(Data([1, 2, 3]), label: "Selected file", owner: try XCTUnwrap(model.ownerID))
        XCTAssertEqual(calls, 1)
    }
}
