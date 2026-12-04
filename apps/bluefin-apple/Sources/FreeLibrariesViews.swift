import SwiftUI
import ImageIO

/// Device preferences deliberately outlive individual server sign-ins.
struct FreeLibrarySettings: DynamicProperty {
    @AppStorage(FreeLibraryPreferences.enabledKey) var enabled = FreeLibraryPreferences.initialEnabled()
    @AppStorage(FreeLibraryPreferences.choicesKey) var choices = "{}"
    @AppStorage(FreeLibraryPreferences.removedKey) var removed = "[]"
    @AppStorage("publicCatalogCountry") var country = PublicCatalogRegion.initial
    @AppStorage(PreloadedSample.removedPreference) var legacyRemoved = ""
    @AppStorage(PreloadedSample.enabledPreference) var legacyEnabled = true
    @AppStorage(ExternalLibraryPreferences.key) var customSources = "[]"

    var configuration: FreeLibraryConfiguration {
        .init(enabled: enabled, choices: choices,
              country: PublicCatalogRegion.codes.contains(country) ? country : "unselected",
              removed: removed, legacyRemoved: legacyRemoved, customSources: customSources)
    }
    func remove(_ item: FreeLibraryItem) {
        removed = FreeLibraryConfiguration.removing(item, from: removed)
    }
}

struct PublicCountrySelectionLink: View {
    let title: String
    let unselectedTitle: String
    @Binding var country: String
    var options = PublicCatalogRegion.codes
    var allRegionsTitle: String? = nil
    var name: (String) -> String = PublicCatalogRegion.name

    private var selected: String {
        if country == PublicCatalogRegion.all, let allRegionsTitle { return allRegionsTitle }
        return options.contains(country) ? name(country) : unselectedTitle
    }

    var body: some View {
        NavigationLink {
            PublicCountrySelectionView(title: title, unselectedTitle: unselectedTitle,
                                       country: $country, options: options,
                                       allRegionsTitle: allRegionsTitle, name: name)
                .bluefinBackNavigation()
        } label: {
            HStack {
                Text(title)
                Spacer(minLength: 12)
                Text(selected).foregroundStyle(.secondary)
            }
        }
        .accessibilityValue(selected)
    }
}

private struct PublicCountrySelectionView: View {
    private struct Country: Identifiable {
        let id: String
        let title: String
    }

    @Environment(\.dismiss) private var dismiss
    let title: String
    let unselectedTitle: String
    @Binding var country: String
    let options: [String]
    let allRegionsTitle: String?
    let name: (String) -> String
    @State private var query = ""

    private var matches: [Country] {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return options.map { Country(id: $0, title: name($0)) }
            .filter { term.isEmpty || $0.title.localizedStandardContains(term) || $0.id.localizedStandardContains(term) }
            .sorted { $0.title.localizedStandardCompare($1.title) == .orderedAscending }
    }

    var body: some View {
        let matches = self.matches
        BluefinForm {
            TextField("Search countries", text: $query)
                .submitLabel(.search)
                .accessibilityIdentifier("publicCountrySearch")
            Section {
                if allRegionsTitle == nil || country == PublicCatalogRegion.initial {
                    option(PublicCatalogRegion.initial, title: unselectedTitle)
                }
                if let allRegionsTitle { option(PublicCatalogRegion.all, title: allRegionsTitle) }
                ForEach(matches) { choice in option(choice.id, title: choice.title) }
                if matches.isEmpty { Text("No matching countries").foregroundStyle(.secondary) }
            }
        }
        .navigationTitle(title)
    }

    private func option(_ code: String, title: String) -> some View {
        Button {
            country = code
            dismiss()
        } label: {
            HStack {
                Text(title)
                Spacer(minLength: 12)
                if country == code {
                    Image(systemName: "checkmark").accessibilityHidden(true)
                }
            }
        }
        .accessibilityAddTraits(country == code ? .isSelected : [])
        .accessibilityIdentifier("publicCountryOption-" + code)
    }
}

struct FreeLibrarySettingsSections: View {
    private var settings = FreeLibrarySettings()
    @AppStorage(PublicLiveCatalog.enabledPreference) private var freeTVEnabled = true
    @AppStorage(PublicLiveDirectoryConfiguration.enabledKey) private var liveDirectoryEnabled = true
    @StateObject private var registry = FreeLibraryRegistry()
    @State private var retry = UUID()

    var body: some View {
        Group {
            Section {
                Toggle("Show free libraries", isOn: settings.$enabled)
                    .accessibilityIdentifier("freeLibrariesEnabled")
                PublicCountrySelectionLink(title: "Country for availability", unselectedTitle: "Select a country",
                                           country: Binding(get: { settings.configuration.country }, set: { settings.country = $0 }))
                    .accessibilityIdentifier("freeLibraryCountry")
                if settings.configuration.country == "unselected",
                   let suggested = PublicCatalogRegion.suggestion() {
                    Button("Use " + PublicCatalogRegion.name(suggested)) { settings.country = suggested }
                }
            } header: { Text("Free libraries") } footer: {
                Text("Browse free films, music, books and audiobooks before you connect an account. Media opens only when you choose Play or Read. Your choices stay on this device when you sign in or update.")
            }
            ForEach(registry.sources) { source in
                Section {
                    Toggle(source.title, isOn: Binding(
                        get: { settings.configuration.overrides[source.id] ?? source.defaultEnabled },
                        set: { settings.choices = FreeLibraryConfiguration.setting(source.id, enabled: $0, in: settings.choices) }))
                        .accessibilityIdentifier("freeLibrarySource-" + source.id)
                    Text(source.description).font(.subheadline).foregroundStyle(.secondary)
                    Text(FreeLibraryPresentation.actions(source.permittedActions))
                        .font(.caption).foregroundStyle(.secondary)
                    if source.eligibility.eligible {
                        NavigationLink(destination: FreeLibraryBrowseView(source: source)) {
                            Label("Browse " + source.title, systemImage: "rectangle.stack")
                        }
                        .disabled(!settings.configuration.enabled(source))
                        .accessibilityIdentifier("browseFreeLibrary-" + source.id)
                    } else {
                        Text(source.eligibility.reason ?? "Choose an eligible country to browse this library.")
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                    if source.id.hasPrefix("custom-") {
                        Button("Remove source") {
                            settings.customSources = ExternalLibraryPreferences.removing(source.id, from: settings.customSources)
                        }.accessibilityIdentifier("removeExternalLibrary-" + source.id)
                    }
                }
            }
            if let failure = registry.failure {
                Section {
                    Text(failure).foregroundStyle(.secondary)
                    Button("Retry free libraries") { retry = UUID() }
                }
            }
            Section {
                NavigationLink(destination: AddExternalLibraryView()) {
                    Label("Add a source", systemImage: "plus")
                }.accessibilityIdentifier("addPublicLibrarySource")
            } header: { Text("Your sources") } footer: {
                Text("Add podcasts, books, public video channels, websites and your own media catalogs.")
            }
            Section {
                Toggle("Show free channels", isOn: $freeTVEnabled)
                    .accessibilityIdentifier("freeTVEnabled")
                Toggle("IPTV.org public channel directory", isOn: $liveDirectoryEnabled)
                    .accessibilityIdentifier("freeTVDirectoryEnabled")
                NavigationLink(destination: PublicLiveTVView { LiveTVView() }.bluefinBackNavigation()) {
                    Label("Browse free live TV", systemImage: "dot.radiowaves.left.and.right")
                }.disabled(!freeTVEnabled)
            } header: { Text("Free live TV") }
            Section {
                if settings.enabled {
                    Button("Remove Preloaded Sample Pack") {
                        settings.enabled = false
                        settings.legacyEnabled = false
                    }.accessibilityIdentifier("removeSamplePack")
                } else {
                    Button("Restore Preloaded Sample Pack") {
                        settings.removed = "[]"
                        settings.legacyRemoved = ""
                        settings.legacyEnabled = true
                        settings.enabled = true
                    }.accessibilityIdentifier("restoreSamplePack")
                }
                if settings.removed != "[]" || !settings.legacyRemoved.isEmpty {
                    Button("Restore removed items") {
                        settings.removed = "[]"; settings.legacyRemoved = ""
                    }.accessibilityIdentifier("restoreFreeLibraryItems")
                }
            } footer: {
                Text("Removing the starter catalog turns off free libraries. Restoring items preserves each source switch.")
            }
        }
        .task(id: settings.configuration.country + settings.customSources + retry.uuidString) {
            await registry.load(country: settings.configuration.country)
        }
    }
}

enum FreeLibraryPresentation {
    static func actions(_ actions: [String]) -> String {
        var result = ["No account required"]
        if actions.contains("play") { result.append("Plays in Bluefin") }
        else if actions.contains("read") { result.append("Read in Bluefin") }
        else if actions.contains("openSource") { result.append("Opens on the source website") }
        if actions.contains("download") { result.append("Source permits downloads") }
        return result.joined(separator: " · ")
    }
    static func itemAction(_ item: FreeLibraryItem) -> String {
        if item.childrenAvailable {
            switch item.kind {
            case "book": return "Book collection"
            case "audiobook": return "Audiobook · Chapters"
            default: return "Media collection"
            }
        }
        if item.permittedActions.contains("read") { return "Read in Bluefin" }
        if item.permittedActions.contains("play") { return "Free to play" }
        return "Original source"
    }
    static func matches(_ kind: String, scope: UnifiedSearchScope) -> Bool {
        switch scope {
        case .movies: return kind == "movie"
        case .tvShows: return kind == "episode" || kind == "series"
        case .music: return ["audio", "audiobook", "musicVideo"].contains(kind)
        case .liveTv: return kind == "tvChannel"
        case .all: return true
        default: return false
        }
    }
}

struct SavedLiveLibrarySources: View {
    private var settings = FreeLibrarySettings()
    @StateObject private var registry = FreeLibraryRegistry()
    private var savedIDs: Set<String> {
        Set(ExternalLibraryPreferences.decode(settings.customSources)
            .filter { $0.descriptor.kind == "m3u" }.map(\.id))
    }
    private var sources: [FreeLibrarySource] {
        registry.sources.filter {
            savedIDs.contains($0.id) && settings.configuration.enabled($0) && $0.eligibility.eligible
        }
    }
    var body: some View {
        ForEach(sources) { source in
            NavigationLink(destination: FreeLibraryBrowseView(source: source)) {
                Label(source.title, systemImage: "list.bullet.rectangle")
            }.accessibilityIdentifier("savedLivePlaylist-" + source.id)
        }
        NavigationLink(destination: AddExternalLibraryView(kind: "m3u")) {
            Label("Add a live TV playlist", systemImage: "plus")
        }
        .accessibilityIdentifier("addLiveTVPlaylist")
        .task(id: settings.configuration.taskKey) {
            if settings.enabled && !savedIDs.isEmpty {
                await registry.load(country: settings.configuration.country)
            }
        }
    }
}

private enum FreeLibraryMediaFilter: String, CaseIterable, Identifiable {
    case all = "All media"
    case movies = "Movies"
    case shows = "TV shows"
    case music = "Music"
    case books = "Books"
    case audiobooks = "Audiobooks"
    case liveTV = "Live TV"
    case images = "Images"

    var id: String { rawValue }
    var symbol: String {
        switch self {
        case .all: return "rectangle.stack"
        case .movies: return "film"
        case .shows: return "tv"
        case .music: return "music.note"
        case .books: return "book"
        case .audiobooks: return "headphones"
        case .liveTV: return "dot.radiowaves.left.and.right"
        case .images: return "photo"
        }
    }
    func includes(_ types: [String]) -> Bool {
        switch self {
        case .all: return true
        case .movies: return types.contains("movie")
        case .shows: return types.contains("episode")
        case .music: return types.contains("audio") || types.contains("musicVideo")
        case .books: return types.contains("book")
        case .audiobooks: return types.contains("audiobook")
        case .liveTV: return types.contains("tvChannel")
        case .images: return types.contains("image")
        }
    }
    static func summary(_ types: [String]) -> String {
        allCases.filter { $0 != .all && $0.includes(types) }.map(\.rawValue).joined(separator: " · ")
    }
}

/// Filtering changes what is shown, without changing the user's source switches.
struct FreeLibraryDirectoryView: View {
    private var settings = FreeLibrarySettings()
    @StateObject private var registry = FreeLibraryRegistry()
    @State private var query = ""
    @State private var media: FreeLibraryMediaFilter = .all
    @State private var enabledOnly = false
    @State private var retry = UUID()

    private var sources: [FreeLibrarySource] {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return registry.sources.filter { source in
            media.includes(source.mediaTypes) &&
                (!enabledOnly || settings.configuration.enabled(source)) &&
                (term.isEmpty || (source.title + " " + source.description + " " +
                    FreeLibraryMediaFilter.summary(source.mediaTypes))
                    .localizedCaseInsensitiveContains(term))
        }
    }
    var body: some View {
        List {
            Section {
                TextField("Find a source", text: $query)
                    .accessibilityIdentifier("freeLibraryDirectorySearch")
                Picker("Media type", selection: $media) {
                    ForEach(FreeLibraryMediaFilter.allCases) { type in
                        Label(type.rawValue, systemImage: type.symbol).tag(type)
                    }
                }.accessibilityIdentifier("freeLibraryMediaFilter")
                Toggle("Enabled sources only", isOn: $enabledOnly)
                    .accessibilityIdentifier("freeLibraryEnabledFilter")
            }
            Section("Sources") {
                ForEach(sources) { source in
                    if settings.configuration.enabled(source) && source.eligibility.eligible {
                        NavigationLink(destination: FreeLibraryBrowseView(source: source)) {
                            sourceLabel(source)
                        }.accessibilityIdentifier("directoryFreeLibrary-" + source.id)
                    } else {
                        NavigationLink(destination: LibrarySourcePicker().bluefinBackNavigation()) {
                            sourceLabel(source)
                        }.accessibilityIdentifier("configureFreeLibrary-" + source.id)
                    }
                }
                if let failure = registry.failure {
                    Text(failure).foregroundStyle(.secondary)
                    Button("Retry libraries") { retry = UUID() }
                } else if registry.country == nil {
                    ProgressView("Loading libraries")
                } else if sources.isEmpty {
                    Text("No sources match these filters.").foregroundStyle(.secondary)
                    Button("Clear filters") { query = ""; media = .all; enabledOnly = false }
                        .accessibilityIdentifier("clearFreeLibraryFilters")
                }
            }
            Section {
                NavigationLink(destination: PublicLiveTVView { LiveTVView() }.bluefinBackNavigation()) {
                    Label("Live TV and guide", systemImage: "dot.radiowaves.left.and.right")
                }.accessibilityIdentifier("directoryFreeLiveTV")
                NavigationLink(destination: AddExternalLibraryView()) {
                    Label("Add a source", systemImage: "plus")
                }.accessibilityIdentifier("directoryAddSource")
                NavigationLink(destination: LibrarySourcePicker().bluefinBackNavigation()) {
                    Label("Manage sources", systemImage: "slider.horizontal.3")
                }.accessibilityIdentifier("manageFreeLibrarySources")
            }
        }
        .navigationTitle("Free libraries")
        .bluefinScreenSurface().bluefinBackNavigation()
        .accessibilityIdentifier("freeLibraryDirectory")
        .task(id: settings.configuration.country + settings.customSources + retry.uuidString) {
            await registry.load(country: settings.configuration.country)
        }
    }
    private func sourceLabel(_ source: FreeLibrarySource) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(source.title).font(.headline)
            Text(FreeLibraryMediaFilter.summary(source.mediaTypes))
                .font(.subheadline).foregroundStyle(.secondary)
            if !settings.configuration.enabled(source) {
                Text("Turned off").font(.caption).foregroundStyle(.secondary)
            } else if !source.eligibility.eligible {
                Text(source.eligibility.reason ?? "Choose your country to check availability")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }
}

private struct FreeLibrarySourceInfoView: View {
    let source: FreeLibrarySource
    var body: some View {
        List {
            Section(source.title) {
                Text(source.description)
                Label(FreeLibraryMediaFilter.summary(source.mediaTypes), systemImage: "rectangle.stack")
                Text(FreeLibraryPresentation.actions(source.permittedActions))
                    .foregroundStyle(.secondary)
            }
            Section {
                NavigationLink(destination: LibrarySourcePicker().bluefinBackNavigation()) {
                    Label("Manage sources", systemImage: "slider.horizontal.3")
                }
            }
        }
        .navigationTitle("About this source")
        .bluefinScreenSurface().bluefinBackNavigation()
    }
}

/// Browse sources individually from the directory. The default shelf pools their titles.
struct FreeLibraryShelves: View {
    @Environment(\.bluefinCategoryIsActive) private var active
    let scope: UnifiedSearchScope
    var featured = false
    var viewport = CGSize(width: 390, height: 700)
    private var settings = FreeLibrarySettings()

    var body: some View {
        if active && settings.enabled {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text("Library").font(.title2.bold()).accessibilityAddTraits(.isHeader)
                    Spacer()
                    NavigationLink("Browse all", destination: CombinedLibraryView(title: "Library", scope: scope))
                    NavigationLink(destination: FreeLibraryDirectoryView()) {
                        Label("Sources", systemImage: "slider.horizontal.3")
                    }.accessibilityIdentifier("browseFreeLibraries")
                }
                CombinedCatalogResults(query: "", scope: scope, sort: .titleAscending, shelf: true)
            }.padding(.horizontal, 20)
        }
    }
}


struct FreeLibraryBrowseView: View {
    let source: FreeLibrarySource
    var parent: FreeLibraryItem? = nil
    private var settings = FreeLibrarySettings()
    @StateObject private var model = FreeLibraryBrowseModel()
    @State private var query = ""
    @State private var retry = UUID()

    init(source: FreeLibrarySource, parent: FreeLibraryItem? = nil, query: String = "") {
        self.source = source
        self.parent = parent
        _query = State(initialValue: query)
    }

    private var visible: [FreeLibraryItem] {
        guard model.configuration == settings.configuration else { return [] }
        return model.items.filter(settings.configuration.visible)
    }
    var body: some View {
        List {
            if !settings.configuration.enabled(source) {
                Section {
                    Text("This free library is turned off on this device.")
                    NavigationLink("Libraries & sources", destination: LibrarySourcePicker())
                }
            } else if !source.eligibility.eligible ||
                        (source.eligibility.kind == "countries" &&
                         !source.eligibility.allowedCountries.contains(settings.configuration.country)) {
                Text(source.eligibility.reason ?? "This library is unavailable in the selected country.")
            } else {
                if parent == nil {
                    NavigationLink(destination: FreeLibrarySourceInfoView(source: source)) {
                        Label("About this source", systemImage: "info.circle")
                    }.accessibilityIdentifier("freeLibrarySourceInfo")
                }
                if source.supportsSearch && parent == nil {
                    TextField("Search " + source.title, text: $query)
                        .submitLabel(.search).accessibilityIdentifier("freeLibrarySearch")
                }
                if model.hasEarlier {
                    Button("Load earlier items") { model.loadEarlier() }
                        .disabled(model.loading).accessibilityIdentifier("freeLibraryEarlier")
                }
                ForEach(visible) { item in
                    NavigationLink(destination: FreeLibraryItemDetail(item: item, source: source)) {
                        HStack(alignment: .top, spacing: 14) {
                            FreeLibraryArtwork(item: item).frame(width: 86, height: 62).clipped()
                                .clipShape(RoundedRectangle(cornerRadius: 8))
                            VStack(alignment: .leading, spacing: 5) {
                                Text(item.title).font(.headline)
                                Text(item.creator).font(.subheadline).foregroundStyle(.secondary)
                                Text(item.license.label).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                    .accessibilityIdentifier(item.id)
                    .onAppear { if item.key == visible.last?.key { model.loadMore() } }
                }
                if model.loading { ProgressView("Loading " + source.title) }
                if let failure = model.failure {
                    Text(failure).foregroundStyle(.secondary)
                    Button("Retry") { retry = UUID() }
                } else if !model.loading && visible.isEmpty {
                    Text(query.isEmpty ? "No items are available with these library settings." :
                        "No items match this search.").foregroundStyle(.secondary)
                }
                if model.hasMore {
                    Button("Load more") { model.loadMore() }.disabled(model.loading)
                        .accessibilityIdentifier("freeLibraryMore")
                }
            }
        }
        .navigationTitle(parent?.title ?? source.title)
        .bluefinScreenSurface().bluefinBackNavigation()
        .task(id: settings.configuration.taskKey + query + retry.uuidString) {
            await model.load(source: source, configuration: settings.configuration,
                             query: query, parent: source.id.hasPrefix("custom-") ? nil : parent?.id,
                             initialCursor: source.id.hasPrefix("custom-") ? parent?.catalogCursor : nil)
        }
        .onDisappear { model.cancel() }
    }
}

struct FreeLibraryItemDetail: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    let item: FreeLibraryItem
    let source: FreeLibrarySource
    private var settings = FreeLibrarySettings()
    @State private var downloading = false
    @State private var downloadFailure: String?
    @State private var playbackTask: Task<Void, Never>?
    @State private var downloadTask: Task<Void, Never>?
    @State private var preparingBook = false
    @State private var bookFailure: String?
    private var available: Bool {
        settings.configuration.enabled(source) && settings.configuration.visible(item) &&
            settings.configuration.eligible(item)
    }
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                FreeLibraryArtwork(item: item).frame(maxWidth: .infinity).frame(height: 260).clipped()
                VStack(alignment: .leading, spacing: 16) {
                    Text(item.title).font(.largeTitle.bold())
                    Text(item.creator).font(.title3).foregroundStyle(.secondary)
                    Text(source.title).font(.subheadline.weight(.semibold))
                    if !item.description.isEmpty { Text(item.description) }
                    if item.childrenAvailable {
                        if item.kind == "audiobook" {
                            Button {
                                playbackTask?.cancel()
                                let context = store.accountContext
                                let configuration = settings.configuration
                                preparingBook = true; bookFailure = nil
                                playbackTask = Task {
                                    defer { preparingBook = false }
                                    do {
                                        let chapters = try await FreeLibraryAudio.chapters(book: item, source: source,
                                            configuration: configuration)
                                        try Task.checkCancellation()
                                        guard context == store.accountContext, !store.signingOut else { return }
                                        await store.playFreeLibraryAudio(chapters, book: item, configuration: configuration)
                                    } catch is CancellationError {} catch { bookFailure = error.localizedDescription }
                                }
                            } label: {
                                Label(preparingBook ? "Loading chapters" : "Play audiobook", systemImage: "play.fill")
                            }.buttonStyle(.borderedProminent).disabled(!available || preparingBook || store.startingPlayback)
                                .accessibilityIdentifier("play-audiobook-" + item.id)
                        }
                        NavigationLink(destination: FreeLibraryBrowseView(source: source, parent: item)) {
                            Label(item.kind == "book" ? "Browse collection" : item.kind == "audiobook" ? "Browse all chapters" : "Browse media",
                                  systemImage: item.kind == "audiobook" ? "list.number" : "square.stack")
                        }.buttonStyle(.borderedProminent).disabled(!available)
                            .accessibilityIdentifier("freeLibraryChapters")
                    } else if item.kind == "image" && item.permittedActions.contains("download") {
                        NavigationLink(destination: FreeImageViewer(item: item)) {
                            Label("View image", systemImage: "photo")
                        }.buttonStyle(.borderedProminent).disabled(!available)
                            .accessibilityIdentifier("view-image-" + item.id)
                    } else if item.permittedActions.contains("read") {
                        NavigationLink(destination: FreeBookReader(item: item)) {
                            Label("Read", systemImage: "book")
                        }.buttonStyle(.borderedProminent).disabled(!available)
                            .accessibilityIdentifier("read-" + item.id)
                    } else if item.permittedActions.contains("play") {
                        Button {
                    playbackTask?.cancel()
                    playbackTask = Task { await store.play(item.mediaItem, freeLibrary: item) }
                } label: {
                            Label(store.publicResumeTicks(item.mediaItem) > 0 ? "Resume" : "Play", systemImage: "play.fill")
                        }.buttonStyle(.borderedProminent).disabled(!available || store.startingPlayback)
                            .accessibilityIdentifier("play-" + item.id)
                        if store.publicResumeTicks(item.mediaItem) > 0 {
                            Button("Start over") {
                                playbackTask?.cancel()
                                playbackTask = Task { await store.play(item.mediaItem, fromBeginning: true, freeLibrary: item) }
                            }.disabled(!available || store.startingPlayback)
                            Button("Clear progress") { store.clearPublicProgress(item.mediaItem) }
                                .disabled(store.startingPlayback)
                        }
                    }
                    if let bookFailure { Text(bookFailure).foregroundStyle(.secondary) }
                    if !available { Text("This item is unavailable with the current library settings.").foregroundStyle(.secondary) }
                    Text(item.license.label).font(.headline)
                    Text(item.attribution).font(.subheadline)
                    if item.permittedActions.contains("openSource") {
                        if let url = FreeLibraryItem.webURL(item.sourceUrl),
                           ExternalLibraryPreferences.decode(settings.configuration.customSources)
                            .contains(where: { $0.id == source.id && $0.descriptor.kind == "youtube" }) {
                            YouTubePublicButton(url: url, title: item.title, canOpen: { available })
                            YouTubePublicCatalogLink(url: url, title: item.title, canOpen: { available })
                        }
                        FreeLibraryReference(title: "Original source", value: item.sourceUrl)
                    }
                    FreeLibraryReference(title: "License and usage terms", value: item.license.url)
                    #if !os(tvOS)
                    if item.permittedActions.contains("download") && !item.childrenAvailable {
                        Button("Open source download") {
                            downloading = true; downloadFailure = nil
                            downloadTask?.cancel()
                            downloadTask = Task {
                                defer { downloading = false }
                                do {
                                    let (plan, _) = try await FreeLibraryAPI.preparePlayback(item, action: "download")
                                    guard let url = FreeLibraryItem.webURL(plan.streamUrl) else { return }
                                    openURL(url)
                                } catch { downloadFailure = error.localizedDescription }
                            }
                        }.disabled(!available || downloading)
                        Text("The download opens outside Bluefin. It is not saved to Bluefin's offline library.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    #endif
                    if let downloadFailure { Text(downloadFailure).foregroundStyle(.secondary) }
                    if let artwork = item.artwork {
                        Text("Artwork").font(.headline)
                        Text(artwork.attribution).font(.subheadline)
                        FreeLibraryReference(title: "Artwork source", value: artwork.sourceUrl)
                        FreeLibraryReference(title: artwork.licenseName, value: artwork.licenseUrl)
                    }
                    Button("Remove from free libraries") {
                        settings.remove(item); dismiss()
                    }.accessibilityIdentifier("remove-" + item.id)
                }.padding(.horizontal, 20)
            }.padding(.bottom, 32)
        }
        .navigationTitle(item.title).bluefinScreenSurface().bluefinBackNavigation()
        .onDisappear {
            playbackTask?.cancel(); playbackTask = nil
            downloadTask?.cancel(); downloadTask = nil
        }
    }
}

final class FreeLibraryImages: NSObject, URLSessionTaskDelegate {
    private static let delegate = FreeLibraryImages()
    private static let session: URLSession = {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpShouldSetCookies = false
        configuration.httpCookieStorage = nil
        configuration.urlCredentialStorage = nil
        configuration.urlCache = nil
        configuration.timeoutIntervalForRequest = 12
        configuration.timeoutIntervalForResource = 18
        configuration.httpMaximumConnectionsPerHost = 4
        return URLSession(configuration: configuration, delegate: delegate, delegateQueue: nil)
    }()
    @MainActor private static let cache: NSCache<NSURL, CGImage> = {
        let cache = NSCache<NSURL, CGImage>()
        cache.totalCostLimit = 24 * 1024 * 1024
        cache.countLimit = 80
        return cache
    }()

    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest) async -> URLRequest? {
        // The catalog admitted one canonical artwork URL. A redirect is a new
        // destination and is never authorized by that earlier decision.
        nil
    }

    @MainActor private static func admittedURL(for selected: URL?) async -> URL? {
        guard let selected, !Task.isCancelled else { return nil }
        do {
            // Reuse the portable public-URL policy without fetching a feed.
            // URLSession still resolves DNS itself; this is not a DNS-pinned
            // transport. Unverified URLs and redirects keep the placeholder.
            let inspected: ExternalLibraryInspection = try await FreeLibraryAPI.request(
                "externalSourceInspect",
                fields: ["source": ["kind": "website", "url": selected.absoluteString],
                         "country": "unselected"])
            guard !Task.isCancelled, inspected.schema == 1,
                  inspected.descriptor.kind == "website", !inspected.source.requiresAccount,
                  let canonical = FreeLibraryItem.webURL(inspected.descriptor.url) else { return nil }
            return canonical
        } catch { return nil }
    }

    @MainActor static func load(_ selected: URL?) async -> CGImage? {
        guard let url = await admittedURL(for: selected), !Task.isCancelled else { return nil }
        if let image = cache.object(forKey: url as NSURL) { return image }
        guard let image = await fetch(url), !Task.isCancelled else { return nil }
        cache.setObject(image, forKey: url as NSURL, cost: image.bytesPerRow * image.height)
        return image
    }

    nonisolated private static func fetch(_ url: URL) async -> CGImage? {
        do {
            var request = URLRequest(url: url)
            request.setValue("image/webp,image/jpeg,image/png,image/*;q=0.8", forHTTPHeaderField: "Accept")
            let (bytes, response) = try await session.bytes(for: request)
            let limit = 5 * 1024 * 1024
            guard let response = response as? HTTPURLResponse, response.statusCode == 200,
                  response.mimeType?.hasPrefix("image/") == true,
                  response.expectedContentLength <= limit else { return nil }
            var data = Data()
            for try await byte in bytes {
                guard data.count < limit, !Task.isCancelled else { return nil }
                data.append(byte)
            }
            guard !Task.isCancelled,
                  let source = CGImageSourceCreateWithData(data as CFData,
                      [kCGImageSourceShouldCache: false] as CFDictionary) else { return nil }
            return CGImageSourceCreateThumbnailAtIndex(source, 0, [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceThumbnailMaxPixelSize: 1200,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceShouldCacheImmediately: true,
            ] as CFDictionary)
        } catch { return nil }
    }
}

struct FreeLibraryArtwork: View {
    let item: FreeLibraryItem
    var atmosphereIdentity: String? = nil
    @State private var image: CGImage?
    @State private var loadedURL: URL?

    var body: some View {
        ZStack {
            BluefinStyle.secondaryBackground
            if let image, loadedURL == item.artworkURL {
                Image(decorative: image, scale: 1).resizable().scaledToFill()
            } else {
                Image(systemName: item.symbol).font(.largeTitle.weight(.light))
                    .foregroundStyle(BluefinStyle.secondaryText)
            }
        }
        .preference(key: DisplayedMusicArtworkKey.self, value: displayedAtmosphere)
        .task(id: item.artworkURL) {
            guard let url = item.artworkURL else { image = nil; loadedURL = nil; return }
            let first = await FreeLibraryImages.load(url)
            if let first, !Task.isCancelled {
                image = first
                loadedURL = url
                return
            }
            do { try await Task.sleep(nanoseconds: 1_000_000_000) } catch { return }
            let retried = await FreeLibraryImages.load(url)
            guard !Task.isCancelled else { return }
            image = retried
            loadedURL = url
        }
        .accessibilityHidden(true)
    }
    private var displayedAtmosphere: DisplayedMusicArtwork? {
        guard let atmosphereIdentity, let image, loadedURL == item.artworkURL else { return nil }
        return DisplayedMusicArtwork(identity: atmosphereIdentity, image: Image(decorative: image, scale: 1))
    }
}

struct FreeLibraryReference: View {
    let title: String
    let value: String
    var body: some View {
        if let url = FreeLibraryItem.webURL(value) {
            #if os(tvOS)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.headline)
                Text(value).font(.footnote).foregroundStyle(.secondary)
            }
            #else
            Link(title, destination: url)
            #endif
        }
    }
}
