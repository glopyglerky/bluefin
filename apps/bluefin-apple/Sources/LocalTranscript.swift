import Foundation

struct LocalTextCitation: Decodable, Identifiable, Sendable {
    let sentence_index: Int
    let ordinal: UInt16?
    let start_ticks: UInt64?
    let end_ticks: UInt64?
    let text: String
    var id: Int { sentence_index }
}
struct LocalTextResult: Decodable, Sendable {
    enum Purpose: String, Decodable, Sendable { case simplify, recap, watched }
    let purpose: Purpose
    let source_item_id: String
    let media_source_id: String?
    let generated_text: String?
    let citations: [LocalTextCitation]
}
enum LocalTranscriptMode: String, CaseIterable, Identifiable, Sendable {
    case recap, watched
    var id: String { rawValue }
    var title: String { self == .recap ? "Recap this excerpt" : "Highlight played dialogue" }
}
struct LocalTranscriptCue: Codable, Equatable, Identifiable, Sendable {
    let ordinal: UInt16
    let start_ticks: UInt64
    let end_ticks: UInt64
    let text: String
    var id: UInt16 { ordinal }
    var fields: [String: Any] {
        ["ordinal": ordinal, "start_ticks": start_ticks, "end_ticks": end_ticks, "text": text]
    }
    var timeLabel: String {
        let start = start_ticks / 10_000_000, end = end_ticks / 10_000_000
        return String(format: "%02llu:%02llu – %02llu:%02llu", start / 60, start % 60, end / 60, end % 60)
    }
}
struct LocalWatchedInterval: Codable, Equatable, Sendable {
    let start_ticks: UInt64
    var end_ticks: UInt64
    func contains(_ cue: LocalTranscriptCue) -> Bool {
        start_ticks <= cue.start_ticks && end_ticks >= cue.end_ticks
    }
    var fields: [String: Any] { ["start_ticks": start_ticks, "end_ticks": end_ticks] }
}

/// Ephemeral evidence from one native item, source, account and occurrence.
/// Pausing breaks the sampling baseline. Seeking/discontinuities discard the
/// evidence; merely reporting a saved or seeked position never marks it played.
struct LocalWatchedPlayback: Equatable, Sendable {
    private(set) var scope: String?
    private(set) var revision = UUID()
    private(set) var intervals: [LocalWatchedInterval] = []
    private struct Sample: Equatable, Sendable {
        let ticks: UInt64
        let uptime: Double
        let rate: Double
    }
    private var sample: Sample?

    mutating func reset(scope: String? = nil) {
        self.scope = scope
        revision = UUID()
        intervals = []
        sample = nil
    }
    mutating func suspend() { sample = nil }
    mutating func observe(scope: String, seconds: Double, uptime: Double, rate: Double, playing: Bool) {
        if self.scope != scope { reset(scope: scope) }
        guard seconds.isFinite, seconds >= 0, seconds <= 86_400,
              uptime.isFinite, uptime >= 0, rate.isFinite, playing, rate > 0, rate <= 4 else {
            sample = nil
            return
        }
        let current = Sample(ticks: UInt64(seconds * 10_000_000), uptime: uptime, rate: rate)
        defer { sample = current }
        guard let previous = sample else { return }
        let elapsed = uptime - previous.uptime
        guard elapsed > 0, elapsed <= 2, current.ticks > previous.ticks,
              abs(rate - previous.rate) < 0.001 else {
            if elapsed < 0 || elapsed > 2 || current.ticks < previous.ticks {
                reset(scope: scope)
            }
            return
        }
        let advanced = Double(current.ticks - previous.ticks) / 10_000_000
        let expected = elapsed * rate
        guard abs(advanced - expected) <= max(0.05, expected * 0.1) else {
            reset(scope: scope)
            return
        }
        if let last = intervals.indices.last, intervals[last].end_ticks == previous.ticks {
            intervals[last].end_ticks = current.ticks
        } else {
            intervals.append(.init(start_ticks: previous.ticks, end_ticks: current.ticks))
        }
        if intervals.count > 128 {
            intervals.removeFirst(intervals.count - 128)
            revision = UUID()
        }
    }
    func contains(_ cue: LocalTranscriptCue) -> Bool { intervals.contains { $0.contains(cue) } }
}

enum LocalTranscriptFailure: Error, LocalizedError {
    case tooLarge, timing, empty, encoding
    var errorDescription: String? {
        switch self {
        case .tooLarge: "Choose a smaller transcript excerpt (up to 32 KiB and 200 cues)."
        case .timing: "Use SRT or WebVTT cues with valid start and end times in chronological order."
        case .empty: "This excerpt has no readable timed transcript cues."
        case .encoding: "Use a UTF-8 or UTF-16 text transcript."
        }
    }
}

/// Bounded plain-text SRT/WebVTT ingestion. Cue identifiers and styling are
/// discarded; timestamps and visible text are retained. No media is discovered,
/// downloaded, transcribed or persisted by this reader.
enum LocalTranscript {
    static let maximumBytes = 32_768
    static let maximumCues = 200

    static func read(_ url: URL) throws -> String {
        let access = url.startAccessingSecurityScopedResource()
        defer { if access { url.stopAccessingSecurityScopedResource() } }
        let file = try FileHandle(forReadingFrom: url)
        defer { try? file.close() }
        let data = try file.read(upToCount: maximumBytes + 1) ?? Data()
        guard data.count <= maximumBytes else { throw LocalTranscriptFailure.tooLarge }
        guard let text = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .utf16) else {
            throw LocalTranscriptFailure.encoding
        }
        return text
    }

    static func parse(_ text: String) throws -> [LocalTranscriptCue] {
        guard text.utf8.count <= maximumBytes else { throw LocalTranscriptFailure.tooLarge }
        let normalized = text.replacingOccurrences(of: "\u{FEFF}", with: "")
            .replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        let blocks = normalized.components(separatedBy: "\n")
            .map { $0.trimmingCharacters(in: .whitespaces) }.joined(separator: "\n")
            .components(separatedBy: "\n\n")
        var cues: [LocalTranscriptCue] = []
        for block in blocks {
            let lines = block.components(separatedBy: "\n")
                .map { $0.trimmingCharacters(in: .whitespaces) }
                .drop(while: { $0.isEmpty })
            guard let first = lines.first else { continue }
            if first.hasPrefix("WEBVTT") || first == "STYLE" || first == "REGION" ||
                first == "NOTE" || first.hasPrefix("NOTE ") { continue }
            let values = Array(lines)
            guard let timingIndex = values.firstIndex(where: { $0.contains("-->") }), timingIndex <= 1,
                  !values.dropFirst(timingIndex + 1).contains(where: { $0.contains("-->") }) else {
                throw LocalTranscriptFailure.timing
            }
            let timing = values[timingIndex].components(separatedBy: "-->")
            guard timing.count == 2,
                  let start = timestamp(timing[0].trimmingCharacters(in: .whitespaces)),
                  let endValue = timing[1].split(whereSeparator: \.isWhitespace).first,
                  let end = timestamp(String(endValue)), start < end,
                  cues.last.map({ $0.start_ticks <= start }) ?? true else { throw LocalTranscriptFailure.timing }
            let payload = values.dropFirst(timingIndex + 1).joined(separator: "\n")
                .replacingOccurrences(of: "<[^>]*>", with: "", options: .regularExpression)
                .replacingOccurrences(of: "&nbsp;", with: " ")
                .replacingOccurrences(of: "&lt;", with: "<")
                .replacingOccurrences(of: "&gt;", with: ">")
                .replacingOccurrences(of: "&amp;", with: "&")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard !payload.isEmpty, payload.utf8.count <= 800 else { throw LocalTranscriptFailure.empty }
            guard cues.count < maximumCues else { throw LocalTranscriptFailure.tooLarge }
            cues.append(.init(ordinal: UInt16(cues.count), start_ticks: start, end_ticks: end, text: payload))
        }
        guard !cues.isEmpty else { throw LocalTranscriptFailure.empty }
        return cues
    }

    static func timestamp(_ value: String) -> UInt64? {
        let parts = value.replacingOccurrences(of: ",", with: ".").split(separator: ":", omittingEmptySubsequences: false)
        guard parts.count == 2 || parts.count == 3 else { return nil }
        let fraction = parts.last!.split(separator: ".", omittingEmptySubsequences: false)
        guard fraction.count == 2, fraction[0].count == 2, fraction[1].count == 3 else { return nil }
        func digits(_ value: Substring) -> UInt64? {
            guard !value.isEmpty, value.utf8.allSatisfy({ (48...57).contains($0) }) else { return nil }
            return UInt64(value)
        }
        let hourText: Substring = parts.count == 3 ? parts[0] : "00"
        let minuteText = parts[parts.count - 2]
        guard hourText.count >= 2, minuteText.count == 2,
              let hours = digits(hourText), hours <= 24,
              let minutes = digits(minuteText), minutes < 60,
              let seconds = digits(fraction[0]), seconds < 60,
              let milliseconds = digits(fraction[1]) else { return nil }
        let ticks = ((hours * 3600 + minutes * 60 + seconds) * 1000 + milliseconds) * 10_000
        return ticks <= 864_000_000_000 ? ticks : nil
    }
}

enum LocalTextInput {
    static func simplify(item: MediaItem, description: String) -> [String: Any] {
        var source = LocalAssistanceInput.itemFields(item, descriptionLimit: 0)
        source["description"] = description
        return ["task": "text", "request": ["kind": "simplify", "item": source]]
    }
    static func transcript(item: MediaItem, sourceID: String?, cues: [LocalTranscriptCue],
                           mode: LocalTranscriptMode, watched: LocalWatchedPlayback?, authorized: Bool) -> [String: Any] {
        var request: [String: Any] = [
            "kind": "transcript", "item_id": item.Id, "mode": mode.rawValue,
            "segments": cues.map(\.fields), "authorized": authorized,
            "watched": mode == .watched ? (watched?.intervals.map(\.fields) ?? []) : []
        ]
        if let sourceID { request["media_source_id"] = sourceID }
        if let runtime = item.RunTimeTicks, runtime > 0 { request["runtime_ticks"] = runtime }
        return ["task": "text", "request": request]
    }
}
