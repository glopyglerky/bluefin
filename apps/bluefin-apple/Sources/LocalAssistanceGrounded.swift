import Foundation
import CryptoKit

enum LocalRatingSystem: String, CaseIterable, Identifiable, Codable, Sendable {
    case unspecified, usFilm = "us_film", usTelevision = "us_television"
    var id: String { rawValue }
    var title: String {
        switch self {
        case .unspecified: "System not supplied"
        case .usFilm: "U.S. film glossary"
        case .usTelevision: "U.S. television glossary"
        }
    }
}
enum LocalTimeUnit: String, CaseIterable, Identifiable, Codable, Sendable {
    case minutes, hours
    var id: String { rawValue }
    var title: String { self == .minutes ? "Minutes" : "Hours" }
}
enum LocalDurationRelation: String, CaseIterable, Identifiable, Codable, Sendable {
    case atMost = "at_most", atLeast = "at_least"
    var id: String { rawValue }
    var title: String { self == .atMost ? "At most" : "At least" }
}
enum LocalAccessibilitySetting: String, CaseIterable, Identifiable, Sendable {
    case captions, textSize = "text_size", reduceMotion = "reduce_motion", contrast
    case screenReader = "screen_reader", audioDescription = "audio_description"
    var id: String { rawValue }
    var title: String {
        switch self {
        case .captions: "Captions and subtitles"
        case .textSize: "Text size"
        case .reduceMotion: "Reduce motion"
        case .contrast: "Contrast and transparency"
        case .screenReader: "Screen reader"
        case .audioDescription: "Audio description"
        }
    }
}
enum LocalChapterMode: String, Codable, Sendable { case highlights, find }

struct LocalCitedExcerpt: Decodable, Identifiable, Sendable {
    let source_item_id: String
    let source_title: String
    let sentence_index: Int
    let text: String
    var id: String { source_item_id + ":" + String(sentence_index) }
}
struct LocalReferenceEntry: Decodable, Identifiable, Sendable {
    let id: String
    let title: String
    let paragraphs: [String]
    let source_link: String?
}
struct LocalDurationFilter: Codable, Equatable, Sendable {
    let amount: UInt16
    let unit: LocalTimeUnit
    let relation: LocalDurationRelation
    let ticks: UInt64
    let label: String
    func includes(_ runtime: Int64?) -> Bool {
        guard let runtime, runtime > 0, runtime <= 864_000_000_000 else { return false }
        return relation == .atMost ? UInt64(runtime) <= ticks : UInt64(runtime) >= ticks
    }
}
struct LocalChapterIdentity: Codable, Hashable, Identifiable, Sendable {
    let ordinal: UInt16
    let start_ticks: UInt64
    var id: String { String(ordinal) + ":" + String(start_ticks) }
    init?(ordinal: Int, chapter: MediaChapter) {
        guard let index = UInt16(exactly: ordinal), let ticks = UInt64(exactly: chapter.StartPositionTicks),
              ticks <= 864_000_000_000 else { return nil }
        self.ordinal = index
        self.start_ticks = ticks
    }
    func matches(_ chapters: [MediaChapter]) -> Bool {
        let index = Int(ordinal)
        return chapters.indices.contains(index) && UInt64(exactly: chapters[index].StartPositionTicks) == start_ticks
    }
}
struct LocalChapterResult: Decodable, Identifiable, Sendable {
    let identity: LocalChapterIdentity
    let name: String
    let excerpts: [String]
    var id: String { identity.id }
}
struct LocalCatalogGroup: Decodable, Identifiable, Sendable {
    let id: String
    let title: String
    let items: [LocalAssistanceSuggestion]
}
struct LocalEvidenceResult: Decodable, Sendable {
    enum Purpose: String, Decodable, Sendable { case comparison, match }
    let purpose: Purpose
    let excerpts: [LocalCitedExcerpt]
}
struct LocalMoodResult: Decodable, Sendable {
    let item_id: String
    let labels: [String]
    let excerpts: [LocalCitedExcerpt]
}
struct LocalReferenceResult: Decodable, Sendable {
    enum Purpose: String, Decodable, Sendable { case genre, rating, tracks, help, capability, accessibility }
    let purpose: Purpose
    let supplied: [String]
    let entries: [LocalReferenceEntry]
}
struct LocalDurationResult: Decodable, Sendable {
    let filter: LocalDurationFilter
    let matches: [LocalAssistanceSuggestion]
    let unknown_count: Int
    let examined_count: Int
}
struct LocalGroupsResult: Decodable, Sendable { let groups: [LocalCatalogGroup] }
struct LocalShortlistResult: Decodable, Sendable { let items: [LocalAssistanceSuggestion] }
struct LocalChaptersResult: Decodable, Sendable {
    let purpose: LocalChapterMode
    let item_id: String
    let media_source_id: String?
    let chapters: [LocalChapterResult]
}
enum LocalGroundedResult: Decodable, Sendable {
    case evidence(LocalEvidenceResult)
    case mood(LocalMoodResult)
    case references(LocalReferenceResult)
    case duration(LocalDurationResult)
    case groups(LocalGroupsResult)
    case shortlist(LocalShortlistResult)
    case chapters(LocalChaptersResult)

    private enum Keys: String, CodingKey { case kind }
    private enum Kind: String, Decodable { case evidence, mood, references, duration, groups, shortlist, chapters }
    init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: Keys.self)
        switch try values.decode(Kind.self, forKey: .kind) {
        case .evidence: self = .evidence(try LocalEvidenceResult(from: decoder))
        case .mood: self = .mood(try LocalMoodResult(from: decoder))
        case .references: self = .references(try LocalReferenceResult(from: decoder))
        case .duration: self = .duration(try LocalDurationResult(from: decoder))
        case .groups: self = .groups(try LocalGroupsResult(from: decoder))
        case .shortlist: self = .shortlist(try LocalShortlistResult(from: decoder))
        case .chapters: self = .chapters(try LocalChaptersResult(from: decoder))
        }
    }
}

/// Used only in memory. Every completion and action rechecks the same minimized input.
struct LocalAssistanceSnapshot: Equatable, Sendable {
    let account: UUID
    let input: Data
    init?(account: UUID, fields: [String: Any]) {
        guard JSONSerialization.isValidJSONObject(fields),
              let data = try? JSONSerialization.data(withJSONObject: fields, options: [.sortedKeys]),
              data.count <= 32_768 else { return nil }
        self.account = account
        self.input = data
    }
    func matches(account: UUID, fields: [String: Any]) -> Bool {
        self == LocalAssistanceSnapshot(account: account, fields: fields)
    }
}

enum LocalGroundedInput {
    static func publicItem(identity: String, title: String, description: String?, kind: String, year: String? = nil) -> MediaItem {
        // The source URL stays in the public catalog view. A local digest binds
        // the displayed result without copying transport fields into assistance.
        let digest = SHA256.hash(data: Data(identity.utf8)).map { String(format: "%02x", $0) }.joined()
        return MediaItem(Id: "public-" + digest, Name: title, Type: kind,
            Overview: description, ProductionYear: year.flatMap(Int.init))
    }
    static func request(_ kind: String, _ fields: [String: Any]) -> [String: Any] {
        var request = fields
        request["kind"] = kind
        return ["task": "grounded", "request": request]
    }
    static func boundedItems(_ items: [MediaItem]) -> [MediaItem] {
        var values: [MediaItem] = []
        for item in items {
            if !values.contains(where: { MediaItem.matchesID($0.Id, item.Id) }) {
                values.append(item)
                if values.count == 12 { break }
            }
        }
        return values
    }
    static func exactDescription(_ item: MediaItem) -> [String: Any] {
        var fields = LocalAssistanceInput.itemFields(item, descriptionLimit: 0)
        fields["description"] = item.Overview ?? ""
        return fields
    }
    static func compare(_ items: [MediaItem]) -> [String: Any] {
        request("compare", ["items": items.map(exactDescription)])
    }
    static func match(query: String, item: MediaItem) -> [String: Any] {
        request("match", ["query": query, "item": exactDescription(item)])
    }
    static func mood(_ item: MediaItem) -> [String: Any] {
        request("mood", ["item": exactDescription(item)])
    }
    static func genre(_ genre: String) -> [String: Any] { request("genre", ["genre": genre]) }
    static func rating(_ value: String, system: LocalRatingSystem) -> [String: Any] {
        request("rating", ["rating": value, "system": system.rawValue])
    }
    static func duration(amount: UInt16, unit: LocalTimeUnit, relation: LocalDurationRelation,
                         items: [MediaItem]) -> [String: Any] {
        let values: [[String: Any]] = boundedItems(items).map { item in
            var fields: [String: Any] = ["id": item.Id,
                "title": LocalAssistanceInput.boundedPrefix(item.title, bytes: 200)]
            if let ticks = item.RunTimeTicks, ticks > 0, ticks <= 864_000_000_000 {
                fields["runtime_ticks"] = ticks
            }
            return fields
        }
        return request("duration", ["amount": amount, "unit": unit.rawValue,
            "relation": relation.rawValue, "items": values])
    }
    static func group(_ items: [MediaItem]) -> [String: Any] {
        request("group", ["items": boundedItems(items).map { LocalAssistanceInput.itemFields($0, descriptionLimit: 320) }])
    }
    static func shortlist(preferences: [String], items: [MediaItem]) -> [String: Any] {
        request("shortlist", ["preferences": preferences,
            "items": boundedItems(items).map { LocalAssistanceInput.itemFields($0, descriptionLimit: 320) }])
    }
    static func help(_ query: String) -> [String: Any] { request("help", ["query": query]) }
    static func accessibility(_ value: LocalAccessibilitySetting) -> [String: Any] {
        request("accessibility", ["setting": value.rawValue])
    }

    static func track(_ stream: MediaStream) -> [String: Any]? {
        guard let index = stream.Index, let value = UInt16(exactly: index),
              let kind = stream.Type?.lowercased(), ["audio", "subtitle"].contains(kind) else { return nil }
        let label = [stream.DisplayTitle, stream.Title, stream.Language, stream.Codec]
            .compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }.first { !$0.isEmpty }
            ?? "Track \(index + 1)"
        let raw = stream.Codec?.lowercased() ?? ""
        let codec: String
        switch raw {
        case "aac", "ac3", "eac3", "truehd", "flac", "alac", "opus", "dts", "mp3", "ass", "srt", "webvtt", "pgs", "dvdsub":
            codec = raw
        case "subrip": codec = "srt"
        case "ssa": codec = "ass"
        case "hdmv_pgs_subtitle": codec = "pgs"
        case "dvd_subtitle": codec = "dvdsub"
        default: codec = raw.hasPrefix("pcm_") ? "pcm" : "other"
        }
        var fields: [String: Any] = ["kind": kind, "index": value, "label": label, "codec": codec]
        if let language = stream.Language, !language.isEmpty { fields["language"] = language }
        return request("tracks", ["tracks": [fields]])
    }

    @MainActor static func capability(item: MediaItem, source: MediaSource?, device: VideoDeviceCapabilities) -> [String: Any] {
        let kind: String
        if item.isContainer { kind = "container" }
        else { kind = ["Movie": "movie", "Episode": "episode", "Audio": "audio"][item.Type ?? ""] ?? "other" }
        let stream = (source?.MediaStreams ?? item.MediaStreams ?? []).first { $0.Type?.lowercased() == "video" }
        let codec: String
        switch stream?.Codec?.lowercased() {
        case "h264", "avc": codec = "h264"
        case "hevc", "h265": codec = "hevc"
        case "av1": codec = "av1"
        case nil, "": codec = "unknown"
        default: codec = "other"
        }
        let ranges = [stream?.VideoRange, stream?.VideoRangeType].compactMap { $0?.lowercased() }
        let hdr = ranges.contains { $0.contains("hdr") || $0.contains("dolby") || $0.contains("hlg") }
        return request("capability", ["observation": [
            "media_kind": kind, "has_sources": source != nil || item.MediaSources?.isEmpty == false,
            "codec": codec, "hevc_hardware": device.hevcHardwareDecode,
            "av1_hardware": device.av1HardwareDecode, "hdr_eligible": device.hdrPlaybackEligible,
            "hdr_source": hdr
        ]])
    }

    static func chapters(item: MediaItem, sourceID: String?, chapters: [MediaChapter],
                         notes: [String: String], mode: LocalChapterMode, query: String,
                         authorized: Bool) -> [String: Any] {
        var values: [[String: Any]] = []
        for (index, chapter) in chapters.enumerated() {
            guard let identity = LocalChapterIdentity(ordinal: index, chapter: chapter),
                  let note = notes[identity.id], !note.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { continue }
            values.append(["identity": ["ordinal": identity.ordinal, "start_ticks": identity.start_ticks],
                           "name": chapter.Name?.isEmpty == false ? chapter.Name! : "Chapter \(index + 1)",
                           "annotation": note])
        }
        var fields: [String: Any] = ["item_id": item.Id, "chapters": values, "mode": mode.rawValue,
                                    "query": mode == .find ? query : "", "notes_authorized": authorized]
        if let sourceID { fields["media_source_id"] = sourceID }
        if let ticks = item.RunTimeTicks, ticks > 0 { fields["runtime_ticks"] = ticks }
        return request("chapters", fields)
    }
}
