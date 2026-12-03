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
    typealias PageLoader = @MainActor (PublicLiveDirectoryConfiguration, String, String?) async throws -> PublicLiveDirectoryPage
    private struct LoadIdentity: Equatable {
        let configuration: PublicLiveDirectoryConfiguration
        let query: String
        let revision: UUID
    }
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
    private let loadPage: PageLoader
    private var loadIdentity: LoadIdentity?
    private var hasLoadedPage = false

    init(loadPage: @escaping PageLoader = { configuration, query, cursor in
        try await PublicLiveDirectoryAPI.page(configuration: configuration, query: query, cursor: cursor)
    }) {
        self.loadPage = loadPage
    }

    func load(configuration: PublicLiveDirectoryConfiguration, query: String, revision: UUID) async {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let requested = LoadIdentity(configuration: configuration, query: term, revision: revision)
        // Activity changes retire in-flight work, not an already displayed page.
        guard loadIdentity != requested || !hasLoadedPage else { return }
        cancel()
        let token = generation
        if loadIdentity != requested {
            loadIdentity = requested
            self.configuration = configuration; self.query = term
            items = []; total = 0; notice = ""; failure = nil
            cursor = nil; next = nil; previous = []; hasNext = false; hasPrevious = false
            hasLoadedPage = false
        }
        guard configuration.enabled && configuration.freeTVEnabled else { return }
        if !term.isEmpty {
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
            let page = try await loadPage(configuration, query, requested)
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
            hasLoadedPage = true
        } catch {
            if token == generation && !Task.isCancelled { failure = error.localizedDescription }
        }
    }
}

private struct PublicLiveDirectorySection: View {
    @Environment(\.bluefinCategoryIsActive) private var active
    @AppStorage(PublicLiveCatalog.enabledPreference) private var freeTVEnabled = true
    @AppStorage(PublicLiveDirectoryConfiguration.enabledKey) private var enabled = true
    @AppStorage(PublicLiveDirectoryConfiguration.countryKey) private var country = "unselected"
    @Binding var query: String
    @Binding var revision: UUID
    @StateObject private var model = PublicLiveDirectoryModel()
    private var configuration: PublicLiveDirectoryConfiguration {
        .init(enabled: enabled, freeTVEnabled: freeTVEnabled,
              country: PublicCatalogRegion.codes.contains(country) ? country : "unselected")
    }
    private var taskKey: String {
        String(enabled) + String(freeTVEnabled) + country + query + revision.uuidString + String(active)
    }
    var body: some View {
        Section {
            if freeTVEnabled && enabled {
                PublicCountrySelectionLink(title: "Broadcaster country", unselectedTitle: "All countries", country: $country)
                    .accessibilityIdentifier("freeTVDirectoryCountry")
                if model.configuration == configuration {
                    ForEach(model.items) { channel in
                        NavigationLink(destination: PublicLiveChannelDetail(channel: channel)) {
                            PublicLiveChannelRow(channel: channel)
                        }.accessibilityIdentifier(channel.id)
                    }
                    if model.hasPrevious || model.hasNext {
                        HStack {
                            Button {
                                model.previousPage()
                            } label: { Label("Previous", systemImage: "chevron.left") }
                                .disabled(model.loading || !model.hasPrevious)
                                .accessibilityIdentifier("freeTVDirectoryEarlier")
                            Spacer(minLength: 16)
                            Button {
                                model.nextPage()
                            } label: { Label("Next", systemImage: "chevron.right") }
                                .disabled(model.loading || !model.hasNext)
                                .accessibilityIdentifier("freeTVDirectoryNext")
                        }
                        #if os(tvOS)
                        .buttonStyle(.bordered)
                        .focusSection()
                        #else
                        .buttonStyle(.borderless)
                        #endif
                    }
                }
                if model.loading { ProgressView("Loading channels") }
                if let failure = model.failure {
                    Text(failure).foregroundStyle(.secondary)
                    Button("Try again") { revision = UUID() }
                } else if !model.loading && model.items.isEmpty && model.configuration == configuration {
                    Text("No channels match. Try another search or country.").foregroundStyle(.secondary)
                }
            } else if freeTVEnabled {
                Text("The public channel directory is turned off.")
                Button("Show public channels") { enabled = true }
            }
        } header: {
            if freeTVEnabled {
                HStack {
                    Text("Public channels")
                    Spacer()
                    if model.configuration == configuration, model.total > 0 {
                        Text(model.total.formatted()).monospacedDigit()
                    }
                }
            }
        } footer: {
            if freeTVEnabled && enabled && !model.notice.isEmpty {
                Text(model.notice).font(.footnote)
            }
        }
        .task(id: taskKey) {
            guard active else { model.cancel(); return }
            await model.load(configuration: configuration, query: query, revision: revision)
        }
        .onDisappear { model.cancel() }
    }
}

private struct PublicLiveChannelRow: View {
    let channel: PublicLiveChannel
    private var detail: String {
        if channel.isDirectoryChannel {
            return [channel.country.map(PublicCatalogRegion.name),
                    channel.categories?.filter { !$0.isEmpty }.prefix(2).joined(separator: ", ")]
                .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
        }
        return channel.description
    }

    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: "dot.radiowaves.left.and.right")
                .font(.title3).foregroundStyle(BluefinStyle.brand)
                .frame(width: 30).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(channel.name).font(.headline).lineLimit(2)
                if !detail.isEmpty {
                    Text(detail).font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 5)
        .accessibilityElement(children: .combine)
    }
}

private enum LiveTVSourceFilter: String, CaseIterable, Identifiable {
    case all = "All", free = "Free", library = "Library", playlists = "Playlists"
    var id: String { rawValue }
    var showsFree: Bool { self == .all || self == .free }
    var showsPlaylists: Bool { self == .all || self == .playlists }
}

struct PublicLiveTVView<LibraryContent: View>: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.bluefinCategoryIsActive) private var active
    @Environment(\.dynamicTypeSize) private var dynamicType
    @AppStorage(PublicLiveCatalog.enabledPreference) private var enabled = true
    @AppStorage(ExternalLibraryPreferences.key) private var customSources = "[]"
    @State private var selectedSource: LiveTVSourceFilter?
    @State private var query = ""
    @State private var channels: [PublicLiveChannel] = []
    @State private var loading = false
    @State private var failure: String?
    @State private var revision = UUID()
    @State private var loadGeneration = UUID()
    @State private var loadedRevision: UUID?
    @ViewBuilder let library: () -> LibraryContent

    private struct Load: Hashable { let enabled: Bool; let revision: UUID }
    private var hasLibrary: Bool { store.session != nil && !store.preview }
    private var source: LiveTVSourceFilter {
        if let selectedSource { return selectedSource }
        #if os(tvOS)
        return hasLibrary ? .library : .all
        #else
        return .all
        #endif
    }
    private var hasSavedPlaylists: Bool {
        ExternalLibraryPreferences.decode(customSources).contains { $0.descriptor.kind == "m3u" }
    }
    private var horizontalPadding: CGFloat {
        #if os(tvOS)
        BluefinTVLayout.contentInset
        #else
        16
        #endif
    }
    private var matchingChannels: [PublicLiveChannel] {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return channels.filter {
            term.isEmpty || ($0.name + " " + $0.description).localizedCaseInsensitiveContains(term)
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            controls
            if source == .library {
                if hasLibrary {
                    library()
                } else {
                    LibraryConnectionPrompt(title: "Your live TV",
                        message: "Connect a library to watch its channels and browse the programme guide.")
                }
            } else {
                channelList
            }
        }
        #if !os(tvOS)
        .navigationTitle("Live TV")
        #endif
        .bluefinScreenSurface()
        .bluefinRefresh { revision = UUID() }
        .task(id: Load(enabled: enabled && active && source.showsFree, revision: revision)) {
            let generation = UUID()
            loadGeneration = generation
            loading = false
            guard enabled else {
                channels = []; failure = nil; loadedRevision = nil
                return
            }
            guard active, source.showsFree, loadedRevision != revision else { return }
            let requestedRevision = revision
            failure = nil
            loading = true
            defer { if loadGeneration == generation { loading = false } }
            do {
                let result = try await PublicLiveCatalog.channels()
                try Task.checkCancellation()
                guard loadGeneration == generation else { return }
                channels = result
                loadedRevision = requestedRevision
            } catch {
                if loadGeneration == generation && !Task.isCancelled {
                    failure = "Free channels could not load."
                }
            }
        }
    }

    private var guideAction: some View {
        MediaNavigationLink(destination: .guide) {
            Label("Guide", systemImage: "rectangle.grid.1x2")
        }
        .bluefinActionStyle(primary: true)
        .accessibilityIdentifier("liveTVGuide")
        .accessibilityHint("Browse the programme schedule from your connected library.")
    }

    private var sourcesAction: some View {
        NavigationLink(destination: LibrarySourcePicker().bluefinBackNavigation()) {
            Label("Sources", systemImage: "slider.horizontal.3")
        }
        .bluefinActionStyle()
        .accessibilityIdentifier("liveTVManageSources")
    }

    private var sourcePicker: some View {
        Picker("Source", selection: Binding(get: { source }, set: { selectedSource = $0 })) {
            ForEach(LiveTVSourceFilter.allCases) { source in
                Text(source.rawValue).tag(source)
            }
        }
        .accessibilityIdentifier("liveTVSourceFilter")
    }

    private var standardSourceControls: some View {
        VStack(spacing: 12) {
            HStack(spacing: 12) {
                guideAction
                Spacer(minLength: 8)
                sourcesAction
            }
            sourcePicker.pickerStyle(.segmented)
        }
    }

    private var controls: some View {
        VStack(spacing: 12) {
            #if os(tvOS)
            HStack(spacing: BluefinTVLayout.controlSpacing) {
                if source == .library && hasLibrary {
                    Text("Guide")
                        .font(.title.weight(.semibold))
                        .accessibilityAddTraits(.isHeader)
                }
                Spacer(minLength: 16)
                HStack(spacing: 10) {
                    ForEach(LiveTVSourceFilter.allCases) { option in
                        Button(option.rawValue) { selectedSource = option }
                            .bluefinTVChoice(selected: source == option)
                    }
                }
                .accessibilityIdentifier("liveTVSourceFilter")
                if source != .library { guideAction }
                sourcesAction
            }
            #else
            if dynamicType.isAccessibilitySize {
                HStack { guideAction; Spacer(minLength: 0) }
                HStack { sourcesAction; Spacer(minLength: 0); sourcePicker.pickerStyle(.menu) }
            } else {
                standardSourceControls
            }
            #endif
            if source.showsFree && enabled {
                HStack(spacing: 10) {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
                    TextField("Search free channels", text: $query)
                        .submitLabel(.search).accessibilityIdentifier("freeTVDirectorySearch")
                    if !query.isEmpty {
                        Button { query = "" } label: { Image(systemName: "xmark.circle.fill") }
                            #if os(tvOS)
                            .bluefinActionStyle()
                            #else
                            .buttonStyle(.plain).foregroundStyle(.secondary)
                            #endif
                            .accessibilityLabel("Clear channel search")
                    }
                }
                #if !os(tvOS)
                .padding(.horizontal, 12).padding(.vertical, 10)
                .background(BluefinStyle.text.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
                #endif
            }
        }
        .padding(.horizontal, horizontalPadding).padding(.top, 8).padding(.bottom, 12)
        .background(BluefinStyle.background)
        #if os(tvOS)
        .focusSection()
        #endif
    }

    private var channelList: some View {
        List {
            if source == .all && hasLibrary {
                Section("Your library") {
                    Button { selectedSource = .library } label: {
                        Label("Browse library channels", systemImage: "tv")
                    }.accessibilityIdentifier("liveTVLibraryChannels")
                }
            }
            if source == .playlists || (source.showsPlaylists && hasSavedPlaylists) {
                Section("Your playlists") { SavedLiveLibrarySources() }
            }
            if source.showsFree {
                if enabled {
                    if !matchingChannels.isEmpty || loading || failure != nil {
                        Section("Featured broadcasters") {
                            if loading { ProgressView("Loading free channels") }
                            ForEach(matchingChannels) { channel in
                                NavigationLink(destination: PublicLiveChannelDetail(channel: channel)) {
                                    PublicLiveChannelRow(channel: channel)
                                }.accessibilityIdentifier(channel.id)
                            }
                            if let failure {
                                Text(failure).foregroundStyle(.secondary)
                                Button("Try again") { revision = UUID() }
                            }
                        }
                    }
                    PublicLiveDirectorySection(query: $query, revision: $revision)
                } else {
                    Section {
                        Text("Free TV is turned off on this device.")
                        Button("Show free channels") { enabled = true }
                    }
                }
            }
        }
        .listStyle(.plain)
        .bluefinScreenSurface()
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
