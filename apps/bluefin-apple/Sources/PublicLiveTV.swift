import Foundation
import SwiftUI

struct PublicLiveChannel: Decodable, Sendable, Identifiable {
    let id: String
    let name: String
    let description: String
    let streamUrl: String
    let sourceUrl: String
    let licenseUrl: String
    let credit: String
    var country: String? = nil
    var categories: [String]? = nil

    static func isDirectoryID(_ value: String) -> Bool {
        let prefix = "public-live-iptv-"
        guard value.hasPrefix(prefix) else { return false }
        let suffix = value.dropFirst(prefix.count)
        return suffix.utf8.count == 24 && suffix.utf8.allSatisfy {
            (48...57).contains($0) || (97...102).contains($0)
        }
    }
    var isDirectoryChannel: Bool { Self.isDirectoryID(id) }
    var item: MediaItem { .init(Id: id, Name: name, Type: "TvChannel", Overview: description) }
    var streamURL: URL? {
        if isDirectoryChannel { return FreeLibraryItem.webURL(streamUrl) }
        let slug: String
        switch id {
        case "public-live-ebs": slug = "ebs"
        case "public-live-ebsplus": slug = "ebsplus"
        default: return nil
        }
        guard streamUrl == "https://streams.prd.commavservices.eu/live/\(slug)/index.m3u8" else { return nil }
        return URL(string: streamUrl)
    }
    var sourceURL: URL? {
        isDirectoryChannel ? FreeLibraryItem.webURL(sourceUrl) : publicSource(sourceUrl)
    }
    var licenseURL: URL? {
        if isDirectoryChannel {
            return licenseUrl == "https://github.com/iptv-org/iptv#legal" ? URL(string: licenseUrl) : nil
        }
        return publicSource(licenseUrl)
    }
    private func publicSource(_ value: String) -> URL? {
        guard let url = URL(string: value), url.scheme == "https",
              url.host == "audiovisual.ec.europa.eu", url.port == nil || url.port == 443,
              url.user == nil, url.password == nil, url.query == nil, url.fragment == nil else { return nil }
        return url
    }
}

@MainActor enum PublicLiveCatalog {
    static let enabledPreference = "bluefin.freeTV.enabled"
    static func enabled(in preferences: UserDefaults = .standard) -> Bool {
        preferences.object(forKey: enabledPreference) as? Bool ?? true
    }
    static func enabled(for channel: PublicLiveChannel, in preferences: UserDefaults = .standard) -> Bool {
        enabled(in: preferences) &&
            (!channel.isDirectoryChannel || PublicLiveDirectoryConfiguration.current(in: preferences).enabled)
    }
    static func channels() async throws -> [PublicLiveChannel] {
        let result: [PublicLiveChannel] = try await RustBridge.call("publicLiveChannels")
        guard !result.isEmpty, result.count <= 32, Set(result.map(\.id)).count == result.count,
              result.allSatisfy({ $0.streamURL != nil && $0.sourceURL != nil && $0.licenseURL != nil }) else {
            throw BluefinError.message("The free TV catalog is unavailable.")
        }
        return result
    }
    static func resolve(_ id: String, preferences: UserDefaults = .standard) async throws -> PublicLiveChannel? {
        guard id.hasPrefix("public-live-") else { return nil }
        guard enabled(in: preferences) else { throw BluefinError.message("Free TV is turned off in Settings.") }
        let result: PublicLiveChannel
        let directory = PublicLiveDirectoryConfiguration.current(in: preferences)
        if PublicLiveChannel.isDirectoryID(id) {
            guard directory.enabled else { throw BluefinError.message("The public channel directory is turned off in Settings.") }
            var fields = directory.fields
            fields["channelId"] = id
            result = try await FreeLibraryAPI.request("publicLiveDirectoryPlan", fields: fields)
            guard directory == PublicLiveDirectoryConfiguration.current(in: preferences) else {
                throw BluefinError.message("The channel settings changed before playback could start.")
            }
        } else {
            result = try await RustBridge.call("publicLiveChannel", fields: ["channelId": id])
        }
        try Task.checkCancellation()
        guard result.id == id, result.streamURL != nil, result.sourceURL != nil,
              result.licenseURL != nil, enabled(for: result, in: preferences) else {
            throw BluefinError.message("This free TV channel is unavailable.")
        }
        return result
    }
}

struct PublicLiveDirectoryConfiguration: Hashable, Sendable {
    static let enabledKey = "bluefin.freeTV.iptvOrg.enabled"
    static let countryKey = "bluefin.freeTV.iptvOrg.country"
    let enabled: Bool
    let freeTVEnabled: Bool
    let country: String

    @MainActor static func current(in preferences: UserDefaults = .standard) -> Self {
        let saved = preferences.string(forKey: countryKey) ?? "unselected"
        return .init(enabled: preferences.object(forKey: enabledKey) as? Bool ?? true,
            freeTVEnabled: PublicLiveCatalog.enabled(in: preferences),
            country: PublicCatalogRegion.codes.contains(saved) ? saved : "unselected")
    }
    var fields: [String: Any] {
        ["providerId": "iptv-org", "enabled": enabled, "freeTVEnabled": freeTVEnabled, "country": country]
    }
}

/// Keeps a prepared or active public stream bound to the settings that admitted it.
struct PublicLivePlaybackContext: Sendable {
    let channel: PublicLiveChannel
    let configuration: PublicLiveDirectoryConfiguration

    @MainActor func isCurrent(in preferences: UserDefaults = .standard) -> Bool {
        guard configuration.freeTVEnabled, PublicLiveCatalog.enabled(for: channel, in: preferences) else {
            return false
        }
        return !channel.isDirectoryChannel ||
            configuration == PublicLiveDirectoryConfiguration.current(in: preferences)
    }
}

struct PublicLiveDirectoryPage: Decodable, Sendable {
    let schema: Int
    let providerId: String
    let items: [PublicLiveChannel]
    let nextCursor: String?
    let total: Int
    let sourceUrl: String
    let notice: String
}

@MainActor enum PublicLiveDirectoryAPI {
    static func page(configuration: PublicLiveDirectoryConfiguration, query: String = "",
                     cursor: String? = nil) async throws -> PublicLiveDirectoryPage {
        guard configuration.enabled && configuration.freeTVEnabled else {
            throw BluefinError.message("The public channel directory is turned off.")
        }
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard term.utf8.count <= 256, cursor == nil || cursor!.utf8.count <= 96 else {
            throw BluefinError.message("Use a shorter channel search.")
        }
        var fields = configuration.fields
        if !term.isEmpty { fields["query"] = term }
        if let cursor { fields["cursor"] = cursor }
        let page: PublicLiveDirectoryPage = try await FreeLibraryAPI.request("publicLiveDirectoryBrowse", fields: fields)
        guard page.schema == 1, page.providerId == "iptv-org", page.items.count <= 40,
              page.total >= page.items.count, page.total <= 100_000,
              page.nextCursor == nil || page.nextCursor!.utf8.count <= 96,
              FreeLibraryItem.webURL(page.sourceUrl) != nil,
              Set(page.items.map(\.id)).count == page.items.count,
              page.items.allSatisfy({ $0.isDirectoryChannel && !$0.name.isEmpty &&
                  $0.streamURL != nil && $0.sourceURL != nil && $0.licenseURL != nil &&
                  $0.country != nil && $0.categories != nil }) else {
            throw BluefinError.message("The public channel directory returned an invalid page.")
        }
        return page
    }
}

@MainActor final class PublicLiveDirectoryModel: ObservableObject {
    @Published private(set) var items: [PublicLiveChannel] = []
    @Published private(set) var loading = false
    @Published private(set) var failure: String?
    @Published private(set) var total = 0
    @Published private(set) var notice = ""
    @Published private(set) var hasNext = false
    @Published private(set) var hasPrevious = false
    @Published private(set) var configuration: PublicLiveDirectoryConfiguration?
    private var query = ""
    private var cursor: String?
    private var next: String?
    private var previous: [String?] = []
    private var generation = UUID()
    private var pending: Task<Void, Never>?

    func load(configuration: PublicLiveDirectoryConfiguration, query: String) async {
        cancel()
        let token = generation
        self.configuration = configuration; self.query = query
        items = []; total = 0; notice = ""; failure = nil
        cursor = nil; next = nil; previous = []; hasNext = false; hasPrevious = false
        guard configuration.enabled && configuration.freeTVEnabled else { return }
        if !query.isEmpty {
            do { try await Task.sleep(nanoseconds: 300_000_000) }
            catch { return }
        }
        await read(at: nil, backwards: false, token: token)
    }
    func nextPage() {
        guard !loading, let next else { return }
        pending?.cancel()
        let token = generation
        pending = Task { await read(at: next, backwards: false, token: token) }
    }
    func previousPage() {
        guard !loading, let earlier = previous.last else { return }
        pending?.cancel()
        let token = generation
        pending = Task { await read(at: earlier, backwards: true, token: token) }
    }
    func cancel() {
        pending?.cancel(); pending = nil; generation = UUID(); loading = false
    }
    private func read(at requested: String?, backwards: Bool, token: UUID) async {
        guard token == generation, let configuration else { return }
        loading = true
        defer { if token == generation { loading = false } }
        do {
            let page = try await PublicLiveDirectoryAPI.page(configuration: configuration, query: query, cursor: requested)
            try Task.checkCancellation()
            guard token == generation else { return }
            guard page.nextCursor == nil || (page.nextCursor != requested &&
                !previous.contains(where: { $0 == page.nextCursor })) else {
                throw BluefinError.message("The channel directory repeated a page. Try again.")
            }
            if backwards { _ = previous.popLast() }
            else if requested != nil { previous.append(cursor) }
            cursor = requested; next = page.nextCursor
            items = page.items; total = page.total; notice = page.notice; failure = nil
            hasNext = next != nil; hasPrevious = !previous.isEmpty
        } catch {
            if token == generation && !Task.isCancelled { failure = error.localizedDescription }
        }
    }
}

private struct PublicLiveDirectorySection: View {
    @AppStorage(PublicLiveCatalog.enabledPreference) private var freeTVEnabled = true
    @AppStorage(PublicLiveDirectoryConfiguration.enabledKey) private var enabled = true
    @AppStorage(PublicLiveDirectoryConfiguration.countryKey) private var country = "unselected"
    @StateObject private var model = PublicLiveDirectoryModel()
    @State private var query = ""
    @State private var retry = UUID()
    private var configuration: PublicLiveDirectoryConfiguration {
        .init(enabled: enabled, freeTVEnabled: freeTVEnabled,
              country: PublicCatalogRegion.codes.contains(country) ? country : "unselected")
    }
    private var taskKey: String {
        String(enabled) + String(freeTVEnabled) + country + query + retry.uuidString
    }
    var body: some View {
        Section {
            if freeTVEnabled && enabled {
                TextField("Search public live channels", text: $query)
                    .submitLabel(.search).accessibilityIdentifier("freeTVDirectorySearch")
                Picker("Broadcaster country", selection: $country) {
                    Text("All countries").tag("unselected")
                    ForEach(PublicCatalogRegion.codes, id: \.self) {
                        Text(PublicCatalogRegion.name($0)).tag($0)
                    }
                }.accessibilityIdentifier("freeTVDirectoryCountry")
                if model.configuration == configuration {
                    if model.total > 0 {
                        Text("\(model.total) public channels").font(.subheadline).foregroundStyle(.secondary)
                    }
                    ForEach(model.items) { channel in
                        NavigationLink(destination: PublicLiveChannelDetail(channel: channel)) {
                            VStack(alignment: .leading, spacing: 4) {
                                Text(channel.name).font(.headline)
                                if let country = channel.country, !country.isEmpty {
                                    Text(PublicCatalogRegion.name(country)).font(.caption).foregroundStyle(.secondary)
                                }
                                if let categories = channel.categories, !categories.isEmpty {
                                    Text(categories.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary)
                                }
                            }
                        }.accessibilityIdentifier(channel.id)
                    }
                    if model.hasPrevious {
                        Button("Previous channels") { model.previousPage() }
                            .disabled(model.loading).accessibilityIdentifier("freeTVDirectoryEarlier")
                    }
                    if model.hasNext {
                        Button("Next channels") { model.nextPage() }
                            .disabled(model.loading).accessibilityIdentifier("freeTVDirectoryNext")
                    }
                }
                if model.loading { ProgressView("Loading public channels") }
                if let failure = model.failure {
                    Text(failure).foregroundStyle(.secondary)
                    Button("Retry public channels") { retry = UUID() }
                } else if !model.loading && model.items.isEmpty && model.configuration == configuration {
                    Text("No channels match this search.").foregroundStyle(.secondary)
                }
                if !model.notice.isEmpty {
                    Text(model.notice).font(.footnote).foregroundStyle(.secondary)
                }
            } else if freeTVEnabled {
                Text("The public channel directory is turned off on this device.")
                Button("Show public channel directory") { enabled = true }
            }
        } header: {
            if freeTVEnabled { Text("IPTV.org public channels") }
        }
        .task(id: taskKey) { await model.load(configuration: configuration, query: query) }
        .onDisappear { model.cancel() }
    }
}

struct PublicLiveTVView<LibraryContent: View>: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.bluefinConnect) private var connect
    @AppStorage(PublicLiveCatalog.enabledPreference) private var enabled = true
    @State private var channels: [PublicLiveChannel] = []
    @State private var loading = false
    @State private var failure: String?
    @State private var revision = UUID()
    @ViewBuilder let library: () -> LibraryContent

    private struct Load: Hashable { let enabled: Bool; let revision: UUID }
    var body: some View {
        List {
            Section {
                if enabled {
                    Text("Watch free public channels without connecting a library.")
                    if loading { ProgressView("Loading free channels") }
                    ForEach(channels) { channel in
                        NavigationLink {
                            PublicLiveChannelDetail(channel: channel)
                        } label: {
                            Label {
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(channel.name).font(.headline)
                                    Text(channel.description).font(.subheadline).foregroundStyle(.secondary)
                                }
                            } icon: { Image(systemName: "dot.radiowaves.left.and.right") }
                        }
                        .accessibilityIdentifier(channel.id)
                    }
                    if let failure {
                        Text(failure).foregroundStyle(.secondary)
                        Button("Try free channels again") { revision = UUID() }
                    }
                } else {
                    Text("Free TV is turned off on this device.")
                    Button("Show free channels") { enabled = true }
                }
            } header: { Text("Free TV") }
            PublicLiveDirectorySection()
            Section("Your channels") {
                SavedLiveLibrarySources()
                if store.session != nil {
                    NavigationLink(destination: library()) {
                        Label("Library channels and guide", systemImage: "tv")
                    }
                } else if let connect {
                    Button(action: connect) { Label("Connect a library", systemImage: "qrcode") }
                    Text("Add your own channels and programme guide through a connected library.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
            }
            Section {
                Text("Streams come directly from the broadcaster. Programmes and audio languages depend on its current schedule.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }
        .navigationTitle("Live TV")
        .bluefinScreenSurface()
        .task(id: Load(enabled: enabled, revision: revision)) {
            channels = []
            failure = nil
            guard enabled else { loading = false; return }
            loading = true
            defer { if !Task.isCancelled { loading = false } }
            do {
                let result = try await PublicLiveCatalog.channels()
                try Task.checkCancellation()
                channels = result
            } catch {
                if !Task.isCancelled { failure = "Free channels could not load. Try again." }
            }
        }
    }
}

private struct PublicLiveChannelDetail: View {
    @EnvironmentObject private var store: LibraryStore
    let channel: PublicLiveChannel
    var body: some View {
        List {
            Section {
                Text(channel.description)
                Button {
                    Task { await store.play(channel.item) }
                } label: { Label("Watch channel", systemImage: "play.fill") }
                .disabled(store.startingPlayback)
                .accessibilityIdentifier("watch-" + channel.id)
                if let error = store.error { Text(error).foregroundStyle(.secondary) }
            }
            Section("Source") {
                Text(channel.credit).font(.footnote)
                #if !os(tvOS)
                if let source = channel.sourceURL { Link("Broadcaster and schedule", destination: source) }
                if let license = channel.licenseURL {
                    Link(channel.isDirectoryChannel ? "Channel directory information" : "License and use terms", destination: license)
                }
                #else
                Text(channel.sourceUrl).font(.footnote)
                Text(channel.licenseUrl).font(.footnote)
                #endif
            }
        }
        .navigationTitle(channel.name)
        .bluefinBackNavigation()
        .bluefinScreenSurface()
    }
}
