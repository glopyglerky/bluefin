import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class PublicLyricsTests: XCTestCase {
    private func request(_ id: String = "track-a") -> PublicLyricsRequest {
        PublicLyricsRequest(identity: id, title: "Blue Water", artist: "Sample Artist",
            album: "Sample Album", durationSeconds: 120)!
    }
    private func response() throws -> PublicLyricsResponse {
        try JSONDecoder().decode(PublicLyricsResponse.self, from: Data("""
        {"status":"available","provider":"LRCLIB","sourceUrl":"https://lrclib.net/api/get/42",
         "lyrics":{"Metadata":{"IsSynced":true,"Offset":0,"Length":1200000000},
         "Lyrics":[{"Text":"Original test line","Start":10000000}]}}
        """.utf8))
    }
    func testPublicLookupSendsOnlyTrackMetadataWithoutIdentityOrAccount() {
        let value = request()
        let fields = value.fields
        XCTAssertEqual(Set(fields.keys), ["track"])
        let track = fields["track"] as? [String: Any]
        XCTAssertEqual(Set(track?.keys.map { $0 } ?? []), ["title", "artist", "album", "durationSeconds"])
        XCTAssertNil(PublicLyricsRequest(identity: "a", title: "Song", artist: nil, album: nil, durationSeconds: 120))
        XCTAssertNil(PublicLyricsRequest(identity: "a", title: "Song", artist: "Artist", album: nil, durationSeconds: .nan))
        XCTAssertNil(PublicLyricsRequest(identity: "a", title: "Song", artist: "Artist", album: nil, durationSeconds: 3601))
    }
    func testCanceledLookupCannotRestorePreviousTrackLyrics() async throws {
        let result = try response()
        let latch = PublicLyricsContinuation()
        let model = PublicLyricsModel()
        let work = Task { await model.load(request(), using: { _ in await latch.wait() }) }
        while !(await latch.waiting) { await Task.yield() }
        model.cancel()
        await latch.finish(result)
        await work.value
        XCTAssertNil(model.response)
        XCTAssertFalse(model.loading)
    }
    func testLaterTrackKeepsItsLyricsWhenEarlierRequestFinishes() async throws {
        let result = try response()
        let latch = PublicLyricsContinuation()
        let model = PublicLyricsModel()
        let first = Task { await model.load(request(), using: { _ in await latch.wait() }) }
        while !(await latch.waiting) { await Task.yield() }
        await model.load(request("track-b"), using: { _ in result })
        await latch.finish(try JSONDecoder().decode(PublicLyricsResponse.self,
            from: Data(#"{"status":"notFound","provider":"LRCLIB","sourceUrl":null,"lyrics":null}"#.utf8)))
        await first.value
        XCTAssertEqual(model.response?.status, .available)
        XCTAssertFalse(model.loading)
    }
    func testProviderSourceLinkRejectsExternalDestinations() throws {
        for source in ["https://example.invalid/api/get/42", "https://lrclib.net/api/get/42?token=extra", "http://lrclib.net/api/get/42"] {
            let data = try JSONSerialization.data(withJSONObject: ["status":"notFound", "provider":"LRCLIB", "sourceUrl":source])
            XCTAssertNil(try JSONDecoder().decode(PublicLyricsResponse.self, from: data).sourceURL)
        }
    }
    func testActualCoreRejectsDurationBeforeAnyPublicNetworkRequest() async {
        do {
            let _: PublicLyricsResponse = try await RustBridge.call("publicLyrics",
                fields: ["track":["title":"Blue Water","artist":"Sample Artist","durationSeconds":3601]])
            XCTFail("Invalid duration was accepted")
        } catch {
            XCTAssertTrue(error.localizedDescription.contains("Unsupported lyric track duration"),
                "The app must link the current lyric core: \(error.localizedDescription)")
        }
    }
}
private actor PublicLyricsContinuation {
    private var continuation: CheckedContinuation<PublicLyricsResponse, Never>?
    var waiting: Bool { continuation != nil }
    func wait() async -> PublicLyricsResponse {
        await withCheckedContinuation { continuation = $0 }
    }
    func finish(_ value: PublicLyricsResponse) { continuation?.resume(returning: value); continuation = nil }
}
