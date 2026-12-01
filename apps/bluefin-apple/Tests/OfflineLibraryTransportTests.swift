import XCTest
import Combine
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class OfflineLibraryTransportTests: XCTestCase {
    func testMeshActivationReconnectsSameAccountWithoutChangingCacheIdentity() async {
        let https = session()
        let mesh = session(mesh: true)
        let saved = record(state: "completed", bytes: 300)
        var routes: [String] = []
        let library = OfflineLibrary(readDownloads: { session in
            routes.append(session.meshSessionId ?? "https")
            return [saved]
        })
        defer { library.disconnect() }

        await library.connect(https, context: UUID())
        library.disconnect() // Same-account activation clears the old observer.
        await library.connect(mesh, context: UUID())

        XCTAssertEqual(OfflineLibrary.identity(https), OfflineLibrary.identity(mesh))
        XCTAssertEqual(routes, ["https", mesh.meshSessionId!])
        XCTAssertEqual(library.records.map(\.itemId), [saved.itemId])
        XCTAssertEqual(library.records.first?.localUrl, saved.localUrl)
        XCTAssertEqual(library.records.first?.state, "completed")
        XCTAssertNil(library.failure)
    }

    func testTransportChangeDiscardsLateHTTPSReadAndRejectsOldRefresh() async {
        let https = session()
        let mesh = session(mesh: true)
        var pending: CheckedContinuation<[OfflineRecord], Error>?
        var oldReads = 0
        let library = OfflineLibrary(readDownloads: { session in
            if session.meshSessionId == nil {
                oldReads += 1
                return try await withCheckedThrowingContinuation { pending = $0 }
            }
            return [self.record(state: "completed", bytes: 300)]
        })
        defer { library.disconnect() }
        let first = Task { await library.connect(https, context: UUID()) }
        // Yield only until the controlled old transport read has suspended.
        while pending == nil { await Task.yield() }

        await library.connect(mesh, context: UUID())
        pending?.resume(returning: [record(state: "downloading", bytes: 1)])
        await first.value
        await library.refresh(https)

        XCTAssertEqual(oldReads, 1)
        XCTAssertEqual(library.records.first?.state, "completed")
        XCTAssertEqual(library.records.first?.bytes, 300)
        XCTAssertFalse(library.loading)
        XCTAssertNil(library.failure)
    }

    func testReconnectTransfersObservationWhileOldNativeReadIsStillFinishing() async {
        let https = session()
        let mesh = session(mesh: true)
        let oldPollStarted = expectation(description: "The old observer has an in-flight native read")
        let meshCompleted = expectation(description: "The new observer follows the existing writer to completion")
        var pending: CheckedContinuation<[OfflineRecord], Error>?
        var httpsReads = 0
        var meshReads = 0
        let library = OfflineLibrary(readDownloads: { session in
            if session.meshSessionId == nil {
                httpsReads += 1
                if httpsReads == 1 { return [self.record(state: "downloading", bytes: 1)] }
                return try await withCheckedThrowingContinuation {
                    pending = $0
                    oldPollStarted.fulfill()
                }
            }
            meshReads += 1
            return [self.record(state: meshReads == 1 ? "downloading" : "completed",
                                bytes: meshReads == 1 ? 100 : 300)]
        })
        defer { library.disconnect() }
        let observation = library.$records.sink { records in
            if records.first?.state == "completed", records.first?.bytes == 300 {
                meshCompleted.fulfill()
            }
        }
        defer { observation.cancel() }
        await library.connect(https, context: UUID())
        await fulfillment(of: [oldPollStarted], timeout: 5)
        guard let pending else { XCTFail("The old observer never reached its controlled read"); return }

        library.disconnect()
        await library.connect(mesh, context: UUID())
        // An uncancellable native read can finish after the replacement observer starts.
        pending.resume(returning: [record(state: "completed", bytes: 2)])
        await fulfillment(of: [meshCompleted], timeout: 5)

        XCTAssertEqual(httpsReads, 2)
        XCTAssertEqual(meshReads, 2)
        XCTAssertEqual(library.records.first?.bytes, 300)
        XCTAssertNil(library.failure)
    }

    func testCancellingInitialViewReadDoesNotLoseConnectionObservation() async {
        let session = session(mesh: true)
        let context = UUID()
        let initialRead = expectation(description: "The initiating view has a suspended native read")
        let observed = expectation(description: "The connection continues after that view disappears")
        var pending: CheckedContinuation<[OfflineRecord], Error>?
        var reads = 0
        let library = OfflineLibrary(readDownloads: { _ in
            reads += 1
            if reads == 1 {
                return try await withCheckedThrowingContinuation {
                    pending = $0
                    initialRead.fulfill()
                }
            }
            return [self.record(state: "completed", bytes: 300)]
        })
        defer { library.disconnect() }
        let observation = library.$records.sink { records in
            if records.first?.state == "completed" { observed.fulfill() }
        }
        defer { observation.cancel() }
        let firstView = Task { await library.connect(session, context: context) }
        await fulfillment(of: [initialRead], timeout: 5)
        guard let pending else { firstView.cancel(); XCTFail("The first read never suspended"); return }
        // A second caller joins the same connection while the first read is loading.
        await library.connect(session, context: context)
        firstView.cancel()
        pending.resume(returning: [record(state: "downloading", bytes: 1)])
        await firstView.value
        await fulfillment(of: [observed], timeout: 5)

        XCTAssertEqual(reads, 2)
        XCTAssertEqual(library.records.first?.bytes, 300)
        XCTAssertFalse(library.loading)
        XCTAssertNil(library.failure)
    }

    private func session(mesh: Bool = false) -> AccountSession {
        var session = AccountSession(server: "https://library.example", token: mesh ? "" : "old-token",
            userId: "same-account", username: "listener", deviceId: mesh ? "mesh-device" : "https-device", allowHttp: false)
        if mesh { session.meshSessionId = String(repeating: "a", count: 64) }
        return session
    }

    private func record(state: String, bytes: UInt64) -> OfflineRecord {
        OfflineRecord(itemId: "song", state: state, bytes: bytes, totalBytes: 300,
            localUrl: state == "completed" ? "file:///existing-download/song.audio" : nil,
            item: nil, error: nil)
    }
}
