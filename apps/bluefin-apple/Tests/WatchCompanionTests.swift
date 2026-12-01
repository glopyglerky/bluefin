#if os(iOS) && !targetEnvironment(macCatalyst)
import XCTest
import AppIntents
@testable import Bluefin
@available(iOS 16.0, *)
final class WatchCompanionTests: XCTestCase {
    func testPermitFencesAccountPairingAndExpiry() {
        let account = UUID(), pairing = UUID(), now = Date()
        let permit = WatchCompanionPermit(generation: account, pairing: pairing, expires: now.addingTimeInterval(60))
        XCTAssertTrue(permit.accepts(generation: account, pairing: pairing, now: now))
        XCTAssertFalse(permit.accepts(generation: UUID(), pairing: pairing, now: now))
        XCTAssertFalse(permit.accepts(generation: account, pairing: UUID(), now: now))
        XCTAssertFalse(permit.accepts(generation: account, pairing: pairing, now: now.addingTimeInterval(60)))
    }
    func testExactTitleRefusesAmbiguousFuzzyUnknownOrIncompleteResults() {
        XCTAssertEqual(NativeTitleSelection.index(titles: ["Song"], containers: [false], total: 1, query: "song"), 0)
        XCTAssertNil(NativeTitleSelection.index(titles: ["Song", "Song"], containers: [false, false], total: 2, query: "song"))
        XCTAssertNil(NativeTitleSelection.index(titles: ["Songs"], containers: [false], total: 1, query: "song"))
        XCTAssertNil(NativeTitleSelection.index(titles: [], containers: [], total: 0, query: "song"))
        XCTAssertNil(NativeTitleSelection.index(titles: ["Song"], containers: [false], total: nil, query: "song"))
        XCTAssertNil(NativeTitleSelection.index(titles: ["Song"], containers: [false], total: 61, query: "song"))
        XCTAssertNil(NativeTitleSelection.index(titles: ["Song"], containers: [true], total: 1, query: "song"))
    }
    @MainActor func testPostAwaitMeshSessionRotationRejectsCapturedSession() async throws {
        let original = try SessionVault.loadChecked()
        let first = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased() +
            UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
        let second = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased() +
            UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
        defer {
            if let original { try? SessionVault.save(original) } else { try? SessionVault.clear() }
            try? MeshSessionVault.clear(reference: first)
            try? MeshSessionVault.clear(reference: second)
        }
        func connection(_ reference: String) -> MeshSavedSession {
            MeshSavedSession(serverAddress: .object([
                "endpoint_id": .array(Array(repeating: .integer(1), count: 32)),
                "server_certificate_sha256": .array(Array(repeating: .integer(2), count: 32)),
                "service": .string("bluefin/connect/1"), "relay_urls": .array([]),
                "direct_addresses": .array([.string("127.0.0.1:1")])]), sessionId: reference,
                deviceSeed: String(repeating: "d", count: 64), apiOrigin: "https://example.invalid",
                deviceId: "fixture", userId: String(repeating: "1", count: 32))
        }
        let mesh = connection(first)
        try MeshSessionVault.save(mesh)
        try MeshSessionVault.save(connection(second))
        var account = AccountSession(server: mesh.apiOrigin, token: "", userId: mesh.userId,
            username: "Fixture", deviceId: mesh.deviceId, allowHttp: false)
        account.meshSessionId = first
        account.meshServerIdentity = mesh.serverIdentity
        try SessionVault.save(account)
        try NativeLibraryAccess.check(account)
        await Task.yield()
        var replacement = account
        replacement.meshSessionId = second
        try SessionVault.save(replacement)
        XCTAssertThrowsError(try NativeLibraryAccess.check(account))
        try NativeLibraryAccess.check(replacement)
    }
    @MainActor func testNativeAccountTransitionRetainsOldWatchLedgerAndFencesLateRepliesAcrossRestart() async throws {
        let old = PhonePairingOwner(id: UUID(), server: URL(string: "https://example.invalid")!,
            generation: UUID(), proof: .init(challenge: "old-challenge", secret: "old-proof"),
            device: "old-watch")
        var durable = try JSONEncoder().encode([old])
        var writes = 0
        let read = { try JSONDecoder().decode([PhonePairingOwner].self, from: durable) }
        let write: ([PhonePairingOwner]) throws -> Void = {
            writes += 1
            durable = try JSONEncoder().encode($0)
        }
        let companion = WatchCompanion(owners: PhonePairingLedger(read: read, write: write))
        let bytes = durable
        try await companion.beginAccountChange()
        companion.endAccountChange()
        let messages: [[String: Any]] = [
            ["action": "bootstrap", "nonce": UUID().uuidString],
            ["action": "authorizeManaged", "nonce": UUID().uuidString,
             "generation": old.generation.uuidString, "challenge": old.proof.challenge,
             "secret": old.proof.secret, "device": old.device]
        ]
        for message in messages {
            do { _ = try await companion.respond(message); XCTFail("A late legacy reply authorized a Watch") }
            catch { XCTAssertTrue(error.localizedDescription.contains("not available")) }
        }
        XCTAssertEqual(durable, bytes)
        XCTAssertEqual(writes, 0)
        XCTAssertEqual(companion.retainedCleanupCount, 1)
        XCTAssertNotNil(companion.cleanupProblem)
        let restarted = WatchCompanion(owners: PhonePairingLedger(read: read, write: write))
        restarted.start()
        do {
            _ = try await restarted.respond(["action": "authorizeManaged", "nonce": UUID().uuidString])
            XCTFail("Restart reactivated the retained owner")
        } catch { XCTAssertTrue(error.localizedDescription.contains("not available")) }
        XCTAssertEqual(restarted.retainedCleanupCount, 1)
        XCTAssertEqual(durable, bytes)
        XCTAssertEqual(writes, 0)
    }

    func testUnsupportedWatchNetworkBoundaryRefusesBeforeDispatch() async throws {
        do {
            _ = try await WatchAPI.request(URL(string: "https://example.invalid")!, "System/Info/Public")
            XCTFail("An unsupported Watch sent a NAS request")
        } catch { XCTAssertTrue(error.localizedDescription.contains("not available")) }
    }

    func testWatchRequiresHTTPSAndRejectsCredentialURLs() throws {
        XCTAssertEqual(try WatchAPI.server("https://example.com/base").path, "/base")
        for value in ["http://example.com", "https://u:p@example.com", "https://example.com/?token=x", "https://example.com/#x"] { XCTAssertThrowsError(try WatchAPI.server(value)) }
    }
    func testWatchPagePreservesUnknownTotalAndMetadata() throws {
        let page = try JSONDecoder().decode(WatchPage.self, from: Data(#"{"Items":[{"Id":"a","Name":"Song","Type":"Audio","Artists":["Artist"],"Album":"Album"}]}"#.utf8))
        XCTAssertNil(page.TotalRecordCount); XCTAssertEqual(page.Items.first?.Artists, ["Artist"])
    }
    @MainActor func testIntentEntitiesFenceServerUserAndTokenRotation() {
        let a = AccountSession(server: "https://example.com", token: "one", userId: "a", username: "A", deviceId: "phone", allowHttp: false)
        var b = a; b.token = "two"; XCTAssertNotEqual(NativeLibraryAccess.scope(a), NativeLibraryAccess.scope(b))
        b = a; b.userId = "b"; XCTAssertNotEqual(NativeLibraryAccess.scope(a), NativeLibraryAccess.scope(b))
        b = a; b.server = "https://other.example.com"; XCTAssertNotEqual(NativeLibraryAccess.scope(a), NativeLibraryAccess.scope(b))
    }
    @MainActor func testNoAutomaticLibrarySuggestionsOrNilForegroundPlayback() async throws {
        let suggestions = try await BluefinLibraryQuery().suggestedEntities()
        XCTAssertTrue(suggestions.isEmpty)
        NativeIntegrations.shared.detach()
        XCTAssertThrowsError(try NativeIntegrations.shared.requireStore())
    }
}
#endif
