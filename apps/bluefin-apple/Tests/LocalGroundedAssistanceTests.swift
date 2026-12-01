import XCTest
import Foundation
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class LocalGroundedAssistanceTests: XCTestCase {
    func testSnapshotFencesAccountAndAnyInputChangeWithoutPersistingTransport() throws {
        let account = UUID()
        let fields = LocalGroundedInput.help("How do I choose subtitles?")
        let snapshot = try XCTUnwrap(LocalAssistanceSnapshot(account: account, fields: fields))
        XCTAssertTrue(snapshot.matches(account: account, fields: fields))
        XCTAssertFalse(snapshot.matches(account: UUID(), fields: fields))
        XCTAssertFalse(snapshot.matches(account: account, fields: LocalGroundedInput.help("How do I download?")))
        XCTAssertNil(LocalAssistanceSnapshot(account: account, fields: ["note": String(repeating: "x", count: 33_000)]))
    }

    func testGroundedAdaptersRetainOnlyApprovedMetadataAndBoundCandidateWindow() throws {
        var first = MediaItem(Id: "first", Name: "A supplied title", Type: "Movie", Overview: "A supplied description.")
        first.ProviderIds = ["private-provider": "do-not-copy"]
        first.ExternalUrls = [.init(Name: "Private", Url: "https://private.example/token")]
        var items = [first, first]
        items += (0..<20).map { MediaItem(Id: "fixture-\($0)", Name: "Title \($0)") }
        let bounded = LocalGroundedInput.boundedItems(items)
        XCTAssertEqual(bounded.count, 12)
        XCTAssertEqual(bounded.first?.Id, "first")
        let data = try JSONSerialization.data(withJSONObject: LocalGroundedInput.group(items))
        let text = String(decoding: data, as: UTF8.self)
        XCTAssertFalse(text.contains("private-provider"))
        XCTAssertFalse(text.contains("private.example"))
        XCTAssertFalse(text.contains("UserData"))
        XCTAssertFalse(text.contains("ExternalUrls"))
    }

    func testChapterActionRejectsMovedOrRemovedChapter() throws {
        let original = [MediaChapter(Name: "First", StartPositionTicks: 0),
                        MediaChapter(Name: "Second", StartPositionTicks: 60_000_000)]
        let identity = try XCTUnwrap(LocalChapterIdentity(ordinal: 1, chapter: original[1]))
        XCTAssertTrue(identity.matches(original))
        XCTAssertFalse(identity.matches(Array(original.reversed())))
        XCTAssertFalse(identity.matches(Array(original.prefix(1))))
        XCTAssertFalse(identity.matches([original[0], .init(Name: "Second", StartPositionTicks: 61_000_000)]))
        XCTAssertNil(LocalChapterIdentity(ordinal: 0, chapter: .init(StartPositionTicks: -1)))
    }

    func testAppliedDurationUsesExactKnownRuntimeAndKeepsUnknownsOut() {
        let filter = LocalDurationFilter(amount: 2, unit: .hours, relation: .atMost,
            ticks: 72_000_000_000, label: "At most 120 minutes")
        XCTAssertTrue(filter.includes(72_000_000_000))
        XCTAssertTrue(filter.includes(71_999_999_999))
        XCTAssertFalse(filter.includes(72_000_000_001))
        XCTAssertFalse(filter.includes(nil))
        XCTAssertFalse(filter.includes(0))
        XCTAssertFalse(filter.includes(-1))
    }

    func testTrackInputUsesCanonicalEnumsAndActualStreamIndex() throws {
        let fields = try XCTUnwrap(LocalGroundedInput.track(.init(Type: "Subtitle", Codec: "hdmv_pgs_subtitle",
            Index: 5, Language: "en", DisplayTitle: "English captions")))
        let request = try XCTUnwrap(fields["request"] as? [String: Any])
        let tracks = try XCTUnwrap(request["tracks"] as? [[String: Any]])
        XCTAssertEqual(tracks.first?["codec"] as? String, "pgs")
        XCTAssertEqual(tracks.first?["index"] as? UInt16, 5)
        XCTAssertNil(LocalGroundedInput.track(.init(Type: "Video", Codec: "hevc", Index: 0)))
        XCTAssertNil(LocalGroundedInput.track(.init(Type: "Audio", Codec: "aac", Index: -1)))
    }

    func testNativeBridgeReturnsExactComparisonCitations() async throws {
        let first = MediaItem(Id: "first", Name: "Coast", Overview: "Friends meet by the sea.")
        let second = MediaItem(Id: "second", Name: "Mountain", Overview: "A traveler climbs a mountain.")
        let result = try await complete(LocalGroundedInput.compare([first, second]),
            output: #"{"items":[],"sentences":[0,1]}"#)
        guard case .some(.evidence(let evidence)) = result.grounded else { return XCTFail("Missing comparison") }
        XCTAssertEqual(evidence.purpose, .comparison)
        XCTAssertEqual(evidence.excerpts.map(\.source_item_id), ["first", "second"])
        XCTAssertEqual(evidence.excerpts.map(\.text), [first.Overview!, second.Overview!])
        XCTAssertTrue(result.provenance.admitted)
        XCTAssertNil(result.music_intent, "Existing music intent and grounded results have distinct contracts")
    }

    func testNativeBridgeReturnsDurationUnknownCountAndMatchingIDs() async throws {
        let items = [MediaItem(Id: "short", Name: "Short", RunTimeTicks: 36_000_000_000),
                     MediaItem(Id: "long", Name: "Long", RunTimeTicks: 108_000_000_000),
                     MediaItem(Id: "unknown", Name: "Unknown")]
        let result = try await complete(LocalGroundedInput.duration(
            amount: 2, unit: .hours, relation: .atMost, items: items),
            output: #"{"items":["duration_0000"],"sentences":[]}"#)
        guard case .some(.duration(let duration)) = result.grounded else { return XCTFail("Missing duration") }
        XCTAssertEqual(duration.filter.ticks, 72_000_000_000)
        XCTAssertEqual(duration.matches.map(\.id), ["short"])
        XCTAssertEqual(duration.unknown_count, 1)
        XCTAssertEqual(duration.examined_count, 3)
    }

    func testNativeBridgeKeepsChapterSourceAndSeekIdentity() async throws {
        let chapters = [MediaChapter(Name: "Opening", StartPositionTicks: 0),
                        MediaChapter(Name: "Arrival", StartPositionTicks: 600_000_000)]
        let item = MediaItem(Id: "movie", Name: "Supplied movie", RunTimeTicks: 12_000_000_000)
        let identity = try XCTUnwrap(LocalChapterIdentity(ordinal: 1, chapter: chapters[1]))
        let fields = LocalGroundedInput.chapters(item: item, sourceID: "selected-source", chapters: chapters,
            notes: [identity.id: "The traveler arrives at the station."], mode: .find,
            query: "station", authorized: true)
        let result = try await complete(fields, output: #"{"items":["chapter_0000"],"sentences":[]}"#)
        guard case .some(.chapters(let found)) = result.grounded else { return XCTFail("Missing chapters") }
        XCTAssertEqual(found.item_id, item.Id)
        XCTAssertEqual(found.media_source_id, "selected-source")
        XCTAssertEqual(found.chapters.first?.identity, identity)
        XCTAssertTrue(found.chapters.first?.identity.matches(chapters) == true)
    }

    func testPublicCatalogAdapterKeepsSourceURLAndAuthorityOutOfInput() throws {
        let item = LocalGroundedInput.publicItem(identity: "https://catalog.example/title/123",
            title: "A public title", description: "A public description.", kind: "Movie", year: "2024")
        let other = LocalGroundedInput.publicItem(identity: "https://catalog.example/title/456",
            title: "A public title", description: "A public description.", kind: "Movie", year: "2024")
        XCTAssertNotEqual(item.Id, other.Id)
        XCTAssertEqual(item.ProductionYear, 2024)
        XCTAssertNil(item.ProviderIds)
        XCTAssertNil(item.ExternalUrls)
        let fields = LocalGroundedInput.mood(item)
        let text = String(decoding: try JSONSerialization.data(withJSONObject: fields), as: UTF8.self)
        XCTAssertFalse(text.contains("catalog.example"))
        XCTAssertFalse(text.contains("https://"))
        XCTAssertTrue(item.Id.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") })
    }

    private func complete(_ input: [String: Any], output: String) async throws -> LocalAssistanceResult {
        let context = UUID().uuidString
        let prepared: LocalAssistancePrepared = try await RustBridge.call("localAssistPrepare",
            fields: ["context_generation": context, "input": input])
        XCTAssertTrue(prepared.provenance.admitted)
        return try await RustBridge.call("localAssistComplete",
            fields: ["context_generation": context, "ticket": prepared.ticket.fields, "model_output": output])
    }
}
