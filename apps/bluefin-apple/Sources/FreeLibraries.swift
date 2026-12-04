import Foundation
import SwiftUI

struct FreeLibrarySource: Decodable, Sendable, Identifiable {
    struct Eligibility: Decodable, Sendable {
        let kind: String
        let allowedCountries: [String]
        let eligible: Bool
        let reason: String?
    }
    let id: String
    let title: String
    let description: String
    let mediaTypes: [String]
    let defaultEnabled: Bool
    let requiresAccount: Bool
    let eligibility: Eligibility
    let permittedActions: [String]
    let supportsSearch: Bool
}
struct FreeLibraryItem: Codable, Sendable, Identifiable {
    struct License: Codable, Sendable { let name: String; let url: String; let label: String }
    struct Artwork: Codable, Sendable {
        let url: String
        let creator: String
        let licenseName: String
        let licenseUrl: String
        let attribution: String
        let sourceUrl: String
    }
    let sourceId: String
    let id: String
    let title: String
    let kind: String
    let creator: String
    let description: String
    let durationSeconds: Double?
    let artwork: Artwork?
    let sourceUrl: String
    let license: License
    let attribution: String
    let allowedCountries: [String]
    let permittedActions: [String]
    let hasChildren: Bool?
    var catalogCursor: String? = nil

    var key: String { sourceId + ":" + id }
    var childrenAvailable: Bool { hasChildren == true }
    var symbol: String {
        switch kind {
        case "audio": return "music.note"
        case "audiobook": return "books.vertical"
        case "episode", "series": return "tv"
        case "musicVideo": return "music.note.tv"
        case "book": return "book"
        case "image": return "photo"
        case "tvChannel": return "dot.radiowaves.left.and.right"
        default: return "film"
        }
    }
    var mediaItem: MediaItem {
        let type: String
        switch kind {
        case "audio", "audiobook": type = "Audio"
        case "episode": type = "Episode"
        case "series": type = "Series"
        case "musicVideo": type = "MusicVideo"
        case "book": type = "Book"
        case "image": type = "Photo"
        case "tvChannel": type = "TvChannel"
        default: type = "Movie"
        }
        let ticks = durationSeconds.flatMap { seconds -> Int64? in
            guard seconds.isFinite, seconds > 0, seconds < Double(Int64.max) / 10_000_000 else { return nil }
            return Int64(seconds * 10_000_000)
        }
        return .init(Id: "free-library:" + key, Name: title, Type: type, Overview: description,
                     RunTimeTicks: ticks, Artists: creator.isEmpty ? nil : [creator])
    }
    var artworkURL: URL? {
        guard let artwork, !artwork.licenseName.isEmpty, !artwork.attribution.isEmpty,
              Self.webURL(artwork.licenseUrl) != nil, Self.webURL(artwork.sourceUrl) != nil else { return nil }
        return Self.webURL(artwork.url)
    }
    static func webURL(_ value: String) -> URL? {
        guard value.utf8.count <= 4096, let url = URL(string: value), url.scheme == "https",
              let host = url.host, !host.isEmpty, url.user == nil, url.password == nil else { return nil }
        return url
    }
}
struct FreeLibrarySourcesResponse: Decodable, Sendable {
    let schema: Int
    let sources: [FreeLibrarySource]
}
struct FreeLibraryPage: Decodable, Sendable {
    let schema: Int
    let sourceId: String
    let items: [FreeLibraryItem]
    let nextCursor: String?
}
struct FreeLibraryPlan: Decodable, Sendable {
    let schema: Int
    let sourceId: String
    let itemId: String
    let streamUrl: String
    let mimeType: String?
    let item: FreeLibraryItem
}

struct FreeLibraryConfiguration: Hashable, Sendable {
    let enabled: Bool
    let choices: String
    let country: String
    let removed: String
    let legacyRemoved: String
    var customSources: String = "[]"

    var taskKey: String {
        let values = [enabled ? "1" : "0", choices, country, removed, legacyRemoved, customSources]
        return String(data: try! JSONEncoder().encode(values), encoding: .utf8)!
    }
    var overrides: [String: Bool] {
        guard let data = choices.data(using: .utf8), data.count <= 65_536 else { return [:] }
        return (try? JSONDecoder().decode([String: Bool].self, from: data)) ?? [:]
    }
    var removedKeys: Set<String> {
        guard let data = removed.data(using: .utf8), data.count <= 524_288 else { return [] }
        return Set((try? JSONDecoder().decode([String].self, from: data)) ?? [])
    }
    func enabled(_ source: FreeLibrarySource) -> Bool {
        enabled && (!source.id.hasPrefix("custom-") || ExternalLibraryPreferences.decode(customSources).contains(where: { $0.id == source.id })) &&
            (overrides[source.id] ?? source.defaultEnabled)
    }
    func visible(_ item: FreeLibraryItem) -> Bool {
        !removedKeys.contains(item.key) &&
            !(["sample-bunny", "sample-carefree", "sample-citizen-soldiers", "sample-m-pact"].contains(item.id) &&
              legacyRemoved.split(separator: ",").contains(Substring(item.id)))
    }
    func eligible(_ item: FreeLibraryItem) -> Bool {
        item.allowedCountries.isEmpty || item.allowedCountries.contains(country)
    }
    func fields(for source: FreeLibrarySource) -> [String: Any] {
        var fields: [String: Any] = ["sourceId": source.id, "country": country,
            "enabled": overrides[source.id] ?? source.defaultEnabled, "freeLibrariesEnabled": enabled]
        if let saved = ExternalLibraryPreferences.decode(customSources).first(where: { $0.id == source.id }) {
            fields["source"] = saved.descriptor.fields
        }
        return fields
    }
    static func setting(_ id: String, enabled: Bool, in raw: String) -> String {
        var values = (raw.data(using: .utf8).flatMap {
            try? JSONDecoder().decode([String: Bool].self, from: $0)
        }) ?? [:]
        values[id] = enabled
        let encoder = JSONEncoder(); encoder.outputFormatting = [.sortedKeys]
        return (try? encoder.encode(values)).flatMap { String(data: $0, encoding: .utf8) } ?? raw
    }
    static func removing(_ item: FreeLibraryItem, from raw: String) -> String {
        var keys = Set((raw.data(using: .utf8).flatMap {
            try? JSONDecoder().decode([String].self, from: $0)
        }) ?? [])
        keys.insert(item.key)
        return (try? JSONEncoder().encode(keys.sorted())).flatMap { String(data: $0, encoding: .utf8) } ?? raw
    }
}

enum FreeLibraryPreferences {
    static let enabledKey = "bluefin.freeLibraries.enabled"
    static let choicesKey = "bluefin.freeLibraries.choices"
    static let removedKey = "bluefin.freeLibraries.removed"
    static func initialEnabled(in preferences: UserDefaults = .standard) -> Bool {
        preferences.object(forKey: enabledKey) as? Bool
            ?? preferences.object(forKey: PreloadedSample.enabledPreference) as? Bool ?? true
    }
    static func current(in preferences: UserDefaults = .standard) -> FreeLibraryConfiguration {
        let country = preferences.string(forKey: "publicCatalogCountry") ?? PublicCatalogRegion.initial
        return .init(enabled: initialEnabled(in: preferences),
            choices: preferences.string(forKey: choicesKey) ?? "{}",
            country: PublicCatalogRegion.codes.contains(country) ? country : "unselected",
            removed: preferences.string(forKey: removedKey) ?? "[]",
            legacyRemoved: preferences.string(forKey: PreloadedSample.removedPreference) ?? "",
            customSources: preferences.string(forKey: ExternalLibraryPreferences.key) ?? "[]")
    }
}

@MainActor enum FreeLibraryAPI {
    private struct CancellationReply: Decodable, Sendable { let cancelled: Bool }
    static func request<T: Decodable & Sendable>(_ operation: String, fields: [String: Any]) async throws -> T {
        let id = UUID().uuidString
        var payload = fields
        payload["requestId"] = id
        return try await withTaskCancellationHandler(operation: {
            try Task.checkCancellation()
            return try await RustBridge.call(operation, fields: payload)
        }, onCancel: {
            Task.detached(priority: .userInitiated) {
                let _: CancellationReply? = try? await RustBridge.call("freeLibraryCancel", fields: ["requestId": id])
            }
        })
    }
    static func sources(country: String, preferences: UserDefaults = .standard) async throws -> [FreeLibrarySource] {
        let response: FreeLibrarySourcesResponse = try await request("freeLibrarySources",
            fields: ["country": country])
        guard response.schema == 1, response.sources.count <= 32,
              Set(response.sources.map(\.id)).count == response.sources.count,
              response.sources.allSatisfy({ !$0.id.isEmpty && !$0.title.isEmpty && !$0.requiresAccount }) else {
            throw BluefinError.message("The free-library catalog is unavailable.")
        }
        var sources = response.sources
        for saved in ExternalLibraryPreferences.saved(in: preferences) {
            try Task.checkCancellation()
            let result: ExternalLibraryInspection = try await request("externalSourceInspect",
                fields: ["source": saved.descriptor.fields, "country": country])
            guard result.schema == 1, result.source.id == saved.id, !result.source.requiresAccount else {
                throw BluefinError.message("A saved public source no longer matches its address.")
            }
            sources.append(result.source)
        }
        return sources
    }
    static func page(source: FreeLibrarySource, configuration: FreeLibraryConfiguration,
                     cursor: String? = nil, query: String = "", parent: String? = nil) async throws -> FreeLibraryPage {
        guard configuration.enabled(source), source.eligibility.eligible else {
            throw BluefinError.message("This free library is turned off or unavailable in the selected country.")
        }
        var fields = configuration.fields(for: source)
        if let cursor { fields["cursor"] = cursor }
        if !query.isEmpty { fields["query"] = query }
        let external = source.id.hasPrefix("custom-")
        if let parent, !external { fields["parentItemId"] = parent }
        let page: FreeLibraryPage = try await request(external ? "externalSourceBrowse" : "freeLibraryBrowse", fields: fields)
        guard page.schema == 1, page.sourceId == source.id, page.items.count <= 100,
              page.items.allSatisfy({ $0.sourceId == source.id && !$0.id.isEmpty &&
                  $0.id.utf8.count <= 2048 && !$0.title.isEmpty && !$0.license.name.isEmpty &&
                  FreeLibraryItem.webURL($0.sourceUrl) != nil && FreeLibraryItem.webURL($0.license.url) != nil }),
              Set(page.items.map(\.id)).count == page.items.count else {
            throw BluefinError.message("This free library returned an invalid page.")
        }
        return page
    }
    static func preparePlayback(_ item: FreeLibraryItem, action: String = "play",
                                preferences: UserDefaults = .standard) async throws -> (FreeLibraryPlan, FreeLibraryConfiguration) {
        let configuration = FreeLibraryPreferences.current(in: preferences)
        guard configuration.enabled, configuration.visible(item), configuration.eligible(item),
              !item.childrenAvailable, ["play", "download", "read"].contains(action), item.permittedActions.contains(action) else {
            throw BluefinError.message("This item is unavailable with the current library settings.")
        }
        let sources = try await sources(country: configuration.country, preferences: preferences)
        try Task.checkCancellation()
        guard let source = sources.first(where: { $0.id == item.sourceId }),
              source.eligibility.eligible, configuration.enabled(source) else {
            throw BluefinError.message("This free library is turned off or unavailable in the selected country.")
        }
        var fields = configuration.fields(for: source)
        fields["itemId"] = item.id
        fields["action"] = action
        let external = item.sourceId.hasPrefix("custom-")
        if external, let cursor = item.catalogCursor { fields["cursor"] = cursor }
        let plan: FreeLibraryPlan = try await request(external ? "externalSourcePlan" : "freeLibraryPlan", fields: fields)
        try Task.checkCancellation()
        guard configuration == FreeLibraryPreferences.current(in: preferences), plan.schema == 1,
              plan.sourceId == item.sourceId, plan.itemId == item.id,
              plan.item.sourceId == item.sourceId, plan.item.id == item.id,
              configuration.visible(plan.item), configuration.eligible(plan.item),
              plan.item.permittedActions.contains(action), !plan.item.childrenAvailable,
              FreeLibraryItem.webURL(plan.streamUrl) != nil else {
            throw BluefinError.message("The library settings changed or the item is no longer available.")
        }
        return (plan, configuration)
    }
}

@MainActor final class FreeLibraryRegistry: ObservableObject {
    @Published private(set) var sources: [FreeLibrarySource] = []
    @Published private(set) var country: String?
    @Published private(set) var failure: String?
    private var generation = UUID()
    func load(country: String) async {
        let token = UUID(); generation = token
        self.country = nil; sources = []; failure = nil
        do {
            let result = try await FreeLibraryAPI.sources(country: country)
            try Task.checkCancellation()
            guard generation == token else { return }
            sources = result; self.country = country
        } catch {
            if generation == token && !Task.isCancelled { failure = "Free libraries could not load. Try again." }
        }
    }
}

@MainActor final class FreeLibraryBrowseModel: ObservableObject {
    @Published private(set) var items: [FreeLibraryItem] = []
    @Published private(set) var loading = false
    @Published private(set) var failure: String?
    @Published private(set) var configuration: FreeLibraryConfiguration?
    @Published private(set) var hasMore = false
    @Published private(set) var hasEarlier = false
    private var generation = UUID()
    private var next: String?
    private var pages: [(cursor: String?, items: [FreeLibraryItem], next: String?)] = []
    private var earlier: [String?] = []
    private var source: FreeLibrarySource?
    private var query = ""
    private var parent: String?
    private var pending: Task<Void, Never>?
    typealias Loader = @MainActor (FreeLibrarySource, FreeLibraryConfiguration, String?, String, String?) async throws -> FreeLibraryPage
    private let loadPage: Loader

    init(loadPage: @escaping Loader = { source, configuration, cursor, query, parent in
        try await FreeLibraryAPI.page(source: source, configuration: configuration,
                                      cursor: cursor, query: query, parent: parent)
    }) { self.loadPage = loadPage }

    func load(source: FreeLibrarySource, configuration: FreeLibraryConfiguration,
              query: String = "", parent: String? = nil, initialCursor: String? = nil) async {
        cancel()
        let token = generation
        self.configuration = configuration
        self.source = source; self.query = query; self.parent = parent
        items = []; pages = []; earlier = []; hasMore = false; hasEarlier = false
        failure = nil
        guard configuration.enabled(source), source.eligibility.eligible else { return }
        if !query.isEmpty {
            do { try await Task.sleep(nanoseconds: 300_000_000) }
            catch { return }
        }
        await read(cursor: initialCursor, backwards: false, token: token)
    }
    func loadMore() {
        guard !loading, hasMore, next != nil else { return }
        pending?.cancel()
        pending = Task { await advance() }
    }
    func advance() async {
        guard !loading, hasMore, let next else { return }
        await read(cursor: next, backwards: false, token: generation)
    }
    func loadEarlier() {
        guard !loading, !earlier.isEmpty else { return }
        pending?.cancel()
        pending = Task { await previous() }
    }
    func previous() async {
        guard !loading, !earlier.isEmpty else { return }
        await read(cursor: earlier.last!, backwards: true, token: generation)
    }
    func cancel() {
        pending?.cancel(); pending = nil
        generation = UUID(); loading = false
    }
    private func read(cursor: String?, backwards: Bool, token: UUID) async {
        guard generation == token, let source, let configuration else { return }
        loading = true
        defer { if generation == token { loading = false } }
        do {
            var at = cursor
            var seen = Set<String>()
            var accepted: FreeLibraryPage?
            var acceptedCursor: String?
            for _ in 0..<5 {
                let key = at ?? "<first>"
                guard seen.insert(key).inserted else {
                    throw BluefinError.message("The free library repeated a page.")
                }
                let page = try await loadPage(source, configuration, at, query, parent)
                try Task.checkCancellation()
                guard generation == token else { return }
                if !page.items.isEmpty || page.nextCursor == nil {
                    accepted = page; acceptedCursor = at; break
                }
                at = page.nextCursor
            }
            guard let page = accepted else {
                throw BluefinError.message("The free library did not return a usable page. Try again.")
            }
            guard generation == token else { return }
            let retained = page.items.filter { configuration.visible($0) && configuration.eligible($0) }
            if backwards {
                _ = earlier.popLast()
                pages.insert((acceptedCursor, retained, page.nextCursor), at: 0)
                if pages.count > 4 { pages.removeLast() }
            } else {
                pages.append((acceptedCursor, retained, page.nextCursor))
                if pages.count > 4 {
                    let dropped = pages.removeFirst()
                    earlier.append(dropped.cursor)
                    if earlier.count > 128 { earlier.removeFirst() }
                }
            }
            var ids = Set<String>()
            items = pages.flatMap { $0.items }.filter { ids.insert($0.key).inserted }
            next = pages.last?.next
            hasMore = next != nil
            hasEarlier = !earlier.isEmpty
            failure = nil
        } catch {
            if generation == token && !Task.isCancelled {
                failure = error.localizedDescription
            }
        }
    }
}
