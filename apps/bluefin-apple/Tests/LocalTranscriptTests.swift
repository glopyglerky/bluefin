import XCTest
import Foundation
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class LocalTranscriptTests: XCTestCase {
    func testSRTKeepsTimestampedVisibleTextAndNormalizesWhitespace() throws {
        let value = "1\r\n00:00:01,250 --> 00:00:03,000\r\n<b>Hello.</b>\r\nA second line.\r\n  \r\n2\r\n00:00:02,500 --> 00:00:04,000\r\nAn overlapping voice.\r\n"
        let cues = try LocalTranscript.parse(value)
        XCTAssertEqual(cues.count, 2)
        XCTAssertEqual(cues[0].start_ticks, 12_500_000)
        XCTAssertEqual(cues[0].end_ticks, 30_000_000)
        XCTAssertEqual(cues[0].text, "Hello.\nA second line.")
        XCTAssertEqual(cues[1].ordinal, 1)
        XCTAssertLessThan(cues[1].start_ticks, cues[0].end_ticks)
    }

    func testWebVTTPreservesCueTimingButDiscardsStylingAndExternalIdentifiers() throws {
        let text = """
        WEBVTT

        NOTE private identifier is not dialogue

        external-cue-id
        00:01.000 --> 00:02.250 align:start
        <v Speaker>Hello &amp; welcome.</v>
        """
        let cues = try LocalTranscript.parse(text)
        XCTAssertEqual(cues.count, 1)
        XCTAssertEqual(cues[0].text, "Hello & welcome.")
        XCTAssertEqual(cues[0].end_ticks, 22_500_000)
        XCTAssertEqual(cues[0].ordinal, 0)
        let input = LocalTextInput.transcript(item: .init(Id: "known", Name: "Title"), sourceID: "source",
            cues: cues, mode: .recap, watched: nil, authorized: true)
        let encoded = String(decoding: try JSONSerialization.data(withJSONObject: input), as: UTF8.self)
        XCTAssertFalse(encoded.contains("external-cue-id"))
        XCTAssertFalse(encoded.contains("private identifier"))
    }

    func testTranscriptRejectsMalformedOutOfOrderAndOversizedInputs() {
        for value in [
            "00:01.000 --> 00:01.000\nNo duration.",
            "00:61.000 --> 01:02.000\nInvalid seconds.",
            "24:00:00.000 --> 24:00:01.000\nOutside the window.",
            "00:03.000 --> 00:04.000\nFirst.\n\n00:01.000 --> 00:02.000\nBackwards.",
            "Plain text without time authority."
        ] {
            XCTAssertThrowsError(try LocalTranscript.parse(value))
        }
        XCTAssertThrowsError(try LocalTranscript.parse(String(repeating: "x", count: 32_769)))
        XCTAssertNil(LocalTranscript.timestamp("00:01.1"))
        XCTAssertNil(LocalTranscript.timestamp("00:00:NaN.000"))
        XCTAssertEqual(LocalTranscript.timestamp("01:02:03.456"), 37_234_560_000)
    }

    func testSavedOrSeekedPositionAloneNeverCountsAsPlayed() {
        var watched = LocalWatchedPlayback()
        watched.observe(scope: "account-item-occurrence", seconds: 30, uptime: 100, rate: 1, playing: true)
        XCTAssertTrue(watched.intervals.isEmpty)
        watched.observe(scope: "account-item-occurrence", seconds: 90, uptime: 100.5, rate: 1, playing: true)
        XCTAssertTrue(watched.intervals.isEmpty)
        watched.observe(scope: "account-item-occurrence", seconds: 90.5, uptime: 101, rate: 1, playing: true)
        XCTAssertEqual(watched.intervals, [.init(start_ticks: 900_000_000, end_ticks: 905_000_000)])
        XCTAssertFalse(watched.contains(.init(ordinal: 0, start_ticks: 300_000_000, end_ticks: 900_000_000, text: "Skipped.")))
    }

    func testActualAdvancementQualifiesOnlyEntireCues() {
        var watched = LocalWatchedPlayback()
        for step in 0...4 {
            watched.observe(scope: "one", seconds: Double(step) / 2, uptime: 50 + Double(step) / 2, rate: 1, playing: true)
        }
        XCTAssertEqual(watched.intervals, [.init(start_ticks: 0, end_ticks: 20_000_000)])
        XCTAssertTrue(watched.contains(.init(ordinal: 0, start_ticks: 0, end_ticks: 20_000_000, text: "Played.")))
        XCTAssertFalse(watched.contains(.init(ordinal: 1, start_ticks: 0, end_ticks: 20_000_001, text: "Not complete.")))
    }

    func testPauseAndBufferingBreakSamplingWithoutAddingUnplayedGaps() {
        var watched = LocalWatchedPlayback()
        watched.observe(scope: "one", seconds: 0, uptime: 0, rate: 1, playing: true)
        watched.observe(scope: "one", seconds: 1, uptime: 1, rate: 1, playing: true)
        watched.observe(scope: "one", seconds: 1, uptime: 2, rate: 0, playing: false)
        watched.observe(scope: "one", seconds: 1.2, uptime: 9, rate: 1, playing: false)
        watched.observe(scope: "one", seconds: 1.2, uptime: 10, rate: 1, playing: true)
        watched.observe(scope: "one", seconds: 1.7, uptime: 10.5, rate: 1, playing: true)
        XCTAssertEqual(watched.intervals.count, 2)
        XCTAssertFalse(watched.contains(.init(ordinal: 0, start_ticks: 0, end_ticks: 17_000_000, text: "Includes unobserved gap.")))
    }

    func testSourceAccountAndOccurrenceChangesDiscardPreviouslyPlayedEvidence() {
        var watched = LocalWatchedPlayback()
        for scope in ["account-one:item:source-one:occurrence-one", "account-two:item:source-one:occurrence-one",
                      "account-two:item:source-two:occurrence-one", "account-two:item:source-two:occurrence-two"] {
            let oldRevision = watched.revision
            watched.observe(scope: scope, seconds: 0, uptime: 0, rate: 1, playing: true)
            XCTAssertNotEqual(watched.revision, oldRevision)
            XCTAssertTrue(watched.intervals.isEmpty)
            watched.observe(scope: scope, seconds: 1, uptime: 1, rate: 1, playing: true)
            XCTAssertEqual(watched.intervals.count, 1)
        }
        watched.reset()
        XCTAssertNil(watched.scope)
        XCTAssertTrue(watched.intervals.isEmpty)
    }

    func testDiscontinuityAndLongCallbackGapInvalidateResultRevision() {
        for (seconds, uptime) in [(8.0, 1.5), (0.5, 1.5), (2.0, 5.0)] {
            var watched = LocalWatchedPlayback()
            watched.observe(scope: "one", seconds: 0, uptime: 0, rate: 1, playing: true)
            watched.observe(scope: "one", seconds: 1, uptime: 1, rate: 1, playing: true)
            let revision = watched.revision
            watched.observe(scope: "one", seconds: seconds, uptime: uptime, rate: 1, playing: true)
            XCTAssertNotEqual(watched.revision, revision)
            XCTAssertTrue(watched.intervals.isEmpty)
        }
    }

    func testNormalProgressKeepsEligibilityRevisionAndHonorsPlaybackRate() {
        var watched = LocalWatchedPlayback()
        watched.observe(scope: "one", seconds: 0, uptime: 0, rate: 2, playing: true)
        let revision = watched.revision
        watched.observe(scope: "one", seconds: 1, uptime: 0.5, rate: 2, playing: true)
        watched.observe(scope: "one", seconds: 2, uptime: 1, rate: 2, playing: true)
        XCTAssertEqual(watched.revision, revision)
        XCTAssertEqual(watched.intervals, [.init(start_ticks: 0, end_ticks: 20_000_000)])
    }

    func testRecapInputDoesNotCopyPlaybackIntervalsOrTransport() throws {
        var watched = LocalWatchedPlayback()
        watched.observe(scope: "private-account", seconds: 0, uptime: 0, rate: 1, playing: true)
        watched.observe(scope: "private-account", seconds: 1, uptime: 1, rate: 1, playing: true)
        var item = MediaItem(Id: "known", Name: "Title")
        item.ExternalUrls = [.init(Name: "Private", Url: "https://private.example")]
        let cue = LocalTranscriptCue(ordinal: 4, start_ticks: 0, end_ticks: 10_000_000, text: "Supplied text.")
        let input = LocalTextInput.transcript(item: item, sourceID: "source", cues: [cue], mode: .recap,
            watched: watched, authorized: true)
        let request = try XCTUnwrap(input["request"] as? [String: Any])
        XCTAssertEqual((request["watched"] as? [[String: Any]])?.count, 0)
        let text = String(decoding: try JSONSerialization.data(withJSONObject: input), as: UTF8.self)
        XCTAssertFalse(text.contains("private-account"))
        XCTAssertFalse(text.contains("private.example"))
    }

    func testNativeBridgeSimplificationReturnsLabeledTextAndOriginalCitation() async throws {
        let item = MediaItem(Id: "known", Name: "Title", Overview: "A traveler visits a coastal town.")
        let prepared = try await prepare(LocalTextInput.simplify(item: item, description: item.Overview!))
        XCTAssertEqual(prepared.value.response_format, "text_transform")
        let result = try await complete(prepared, output: #"{"text":"A traveler visits a town by the sea.","sentences":[0]}"#)
        XCTAssertEqual(result.transformed?.purpose, .simplify)
        XCTAssertEqual(result.transformed?.generated_text, "A traveler visits a town by the sea.")
        XCTAssertEqual(result.transformed?.citations.first?.text, item.Overview)
        XCTAssertNil(result.grounded)
    }

    func testNativeBridgeRecapKeepsAuthorizedSourceAndCueTiming() async throws {
        let item = MediaItem(Id: "known", Name: "Title", RunTimeTicks: 100_000_000)
        let cues = [LocalTranscriptCue(ordinal: 7, start_ticks: 10_000_000, end_ticks: 20_000_000, text: "A speaker says hello.")]
        let prepared = try await prepare(LocalTextInput.transcript(item: item, sourceID: "selected-source",
            cues: cues, mode: .recap, watched: nil, authorized: true))
        let result = try await complete(prepared, output: #"{"text":"A speaker offers a greeting.","sentences":[0]}"#)
        XCTAssertEqual(result.transformed?.purpose, .recap)
        XCTAssertEqual(result.transformed?.media_source_id, "selected-source")
        XCTAssertEqual(result.transformed?.citations.first?.ordinal, 7)
        XCTAssertEqual(result.transformed?.citations.first?.start_ticks, 10_000_000)
    }

    func testNativeBridgeWatchedPromptExcludesUnplayedDialogue() async throws {
        var watched = LocalWatchedPlayback()
        watched.observe(scope: "current", seconds: 1, uptime: 0, rate: 1, playing: true)
        watched.observe(scope: "current", seconds: 2, uptime: 1, rate: 1, playing: true)
        let cues = [
            LocalTranscriptCue(ordinal: 0, start_ticks: 10_000_000, end_ticks: 20_000_000, text: "A speaker says hello."),
            LocalTranscriptCue(ordinal: 1, start_ticks: 30_000_000, end_ticks: 40_000_000, text: "Unplayed future dialogue.")
        ]
        let prepared = try await prepare(LocalTextInput.transcript(item: .init(Id: "known", Name: "Title"),
            sourceID: "source", cues: cues, mode: .watched, watched: watched, authorized: true))
        XCTAssertEqual(prepared.value.response_format, "selection")
        XCTAssertFalse(prepared.value.prompt.contains("Unplayed future dialogue."))
        let result = try await complete(prepared, output: #"{"items":[],"sentences":[0]}"#)
        XCTAssertEqual(result.transformed?.purpose, .watched)
        XCTAssertNil(result.transformed?.generated_text)
        XCTAssertEqual(result.transformed?.citations.map(\.ordinal), [0])
    }

    private func prepare(_ input: [String: Any]) async throws -> (context: String, value: LocalAssistancePrepared) {
        let context = UUID().uuidString
        let value: LocalAssistancePrepared = try await RustBridge.call("localAssistPrepare",
            fields: ["context_generation": context, "input": input])
        return (context, value)
    }
    private func complete(_ prepared: (context: String, value: LocalAssistancePrepared), output: String) async throws -> LocalAssistanceResult {
        try await RustBridge.call("localAssistComplete", fields: [
            "context_generation": prepared.context, "ticket": prepared.value.ticket.fields, "model_output": output
        ])
    }
}
