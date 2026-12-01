import SwiftUI

/// One explicit request binds its result and actions to the same account and
/// minimized input. Updating a picker, source, note or search cancels old output.
struct LocalGroundedAction: View {
    let title: String
    let fields: [String: Any]
    let context: UUID
    var candidates: [MediaItem] = []
    var chapters: [MediaChapter] = []
    var itemID: String?
    var sourceID: String?
    var enabled = true
    var onApplyDuration: ((LocalDurationFilter) -> Void)?
    var onOpenItem: ((MediaItem) -> Void)?
    var onSeek: ((Double) -> Void)?
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var model = LocalAssistanceModel()
    @State private var submitted: LocalAssistanceSnapshot?

    private var snapshot: LocalAssistanceSnapshot? {
        LocalAssistanceSnapshot(account: context, fields: fields)
    }
    private var current: Bool {
        context == store.accountContext && submitted != nil && submitted == snapshot
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            LocalAssistanceControls(model: model, actionTitle: title) {
                guard enabled, context == store.accountContext, let snapshot else { return }
                submitted = snapshot
                model.start(input: fields, context: context, isCurrent: {
                    snapshot.matches(account: store.accountContext, fields: fields)
                })
            }
            .disabled(!enabled || snapshot == nil || context != store.accountContext)
            if current, let result = model.result?.grounded {
                LocalGroundedOutput(result: result, context: store.accountContext, candidates: candidates,
                    chapters: chapters, itemID: itemID, sourceID: sourceID,
                    onApplyDuration: { filter in
                        guard current, submitted?.matches(account: store.accountContext, fields: fields) == true else { return }
                        onApplyDuration?(filter)
                    }, allowsDuration: onApplyDuration != nil,
                    onSeek: { seconds in
                        guard current, submitted?.matches(account: store.accountContext, fields: fields) == true else { return }
                        onSeek?(seconds)
                    }, allowsSeek: onSeek != nil, onOpenItem: onOpenItem.map { open in { item in
                        guard current, submitted?.matches(account: store.accountContext, fields: fields) == true else { return }
                        open(item)
                    } })
            }
        }
        .onChange(of: snapshot) { _ in model.cancel(); submitted = nil }
        .onChange(of: store.accountContext) { _ in model.cancel(); submitted = nil }
        .onChange(of: scenePhase) { if $0 != .active { model.cancel(); submitted = nil } }
        .onDisappear { model.cancel() }
    }
}

private struct LocalGroundedOutput: View {
    let result: LocalGroundedResult
    let context: UUID
    let candidates: [MediaItem]
    let chapters: [MediaChapter]
    let itemID: String?
    let sourceID: String?
    let onApplyDuration: (LocalDurationFilter) -> Void
    let allowsDuration: Bool
    let onSeek: (Double) -> Void
    let allowsSeek: Bool
    let onOpenItem: ((MediaItem) -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            switch result {
            case .evidence(let evidence):
                citations(evidence.excerpts)
            case .mood(let mood):
                if candidates.contains(where: { MediaItem.matchesID($0.Id, mood.item_id) }) {
                    Text(mood.labels.joined(separator: " · ")).font(.headline)
                    citations(mood.excerpts)
                    Text("Suggested from this description. Your library's metadata stays unchanged.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
            case .references(let reference):
                ForEach(reference.entries) { entry in
                    VStack(alignment: .leading, spacing: 6) {
                        Text(entry.title).font(.headline)
                        ForEach(Array(entry.paragraphs.enumerated()), id: \.offset) { _, paragraph in
                            Text(paragraph).fixedSize(horizontal: false, vertical: true)
                        }
                        if let link = entry.source_link, let url = URL(string: link), url.scheme == "https" {
                            Link("Reference", destination: url)
                        }
                    }
                }
            case .duration(let duration):
                Text(duration.filter.label).font(.headline)
                Text("\(duration.matches.count) of \(duration.examined_count) selected titles match. \(duration.unknown_count) have no known runtime.")
                    .font(.subheadline).foregroundStyle(.secondary)
                if allowsDuration {
                    Button("Apply to these titles") { onApplyDuration(duration.filter) }
                }
            case .groups(let result):
                ForEach(result.groups) { group in
                    Text(group.title).font(.headline)
                    suggestions(group.items)
                }
            case .shortlist(let shortlist):
                suggestions(shortlist.items)
            case .chapters(let result):
                if result.item_id == itemID && result.media_source_id == sourceID {
                    ForEach(result.chapters) { chapter in
                        if chapter.identity.matches(chapters) {
                            VStack(alignment: .leading, spacing: 6) {
                                Text(chapter.name).font(.headline)
                                ForEach(Array(chapter.excerpts.enumerated()), id: \.offset) { _, text in
                                    Text(text).fixedSize(horizontal: false, vertical: true)
                                }
                                if allowsSeek {
                                    Button("Go to chapter") { onSeek(Double(chapter.identity.start_ticks) / 10_000_000) }
                                }
                            }
                        }
                    }
                }
            }
            if !spokenText.isEmpty {
                LocalAssistanceReadAloud(text: spokenText, context: context)
            }
        }
    }

    private var spokenText: String {
        switch result {
        case .evidence(let evidence):
            return evidence.excerpts.filter { value in
                candidates.contains { MediaItem.matchesID($0.Id, value.source_item_id) }
            }.map(\.text).joined(separator: "\n")
        case .mood(let mood):
            guard candidates.contains(where: { MediaItem.matchesID($0.Id, mood.item_id) }) else { return "" }
            return (mood.labels + mood.excerpts.map(\.text)).joined(separator: "\n")
        case .references(let reference):
            return reference.entries.flatMap { [$0.title] + $0.paragraphs }.joined(separator: "\n")
        case .duration(let duration):
            return "\(duration.filter.label). \(duration.matches.count) matching titles."
        case .groups(let grouped):
            return grouped.groups.flatMap { group in
                [group.title] + group.items.compactMap { suggestion in
                    candidates.first { MediaItem.matchesID($0.Id, suggestion.id) }?.title
                }
            }.joined(separator: "\n")
        case .shortlist(let shortlist):
            return shortlist.items.compactMap { suggestion in
                candidates.first { MediaItem.matchesID($0.Id, suggestion.id) }?.title
            }.joined(separator: "\n")
        case .chapters(let found):
            guard found.item_id == itemID, found.media_source_id == sourceID else { return "" }
            return found.chapters.filter { $0.identity.matches(chapters) }
                .flatMap { [$0.name] + $0.excerpts }.joined(separator: "\n")
        }
    }

    private func citations(_ values: [LocalCitedExcerpt]) -> some View {
        ForEach(values) { excerpt in
            if candidates.contains(where: { MediaItem.matchesID($0.Id, excerpt.source_item_id) }) {
                VStack(alignment: .leading, spacing: 5) {
                    Text(excerpt.text).fixedSize(horizontal: false, vertical: true)
                    Text(excerpt.source_title).font(.caption).foregroundStyle(.secondary)
                }
            }
        }
    }

    private func suggestions(_ values: [LocalAssistanceSuggestion]) -> some View {
        ForEach(values, id: \.id) { value in
            if let item = candidates.first(where: { MediaItem.matchesID($0.Id, value.id) }) {
                if let onOpenItem {
                    Button { onOpenItem(item) } label: { Label(item.title, systemImage: "play.rectangle") }
                } else {
                    MediaNavigationLink(destination: .detail(item)) {
                        Label(item.title, systemImage: "play.rectangle")
                    }
                }
            }
        }
    }
}

struct LocalGroundedCatalogView: View {
    let items: [MediaItem]
    let query: String
    let context: UUID
    var openItem: ((MediaItem) -> Void)?
    @EnvironmentObject private var store: LibraryStore
    @State private var firstID = ""
    @State private var secondID = ""
    @State private var amount = "90"
    @State private var unit = LocalTimeUnit.minutes
    @State private var relation = LocalDurationRelation.atMost
    @State private var preferences = ""
    @State private var appliedDuration: LocalDurationFilter?
    private var candidates: [MediaItem] { LocalGroundedInput.boundedItems(items) }
    private var comparison: [MediaItem] {
        [firstID, secondID].compactMap { id in candidates.first { $0.Id == id } }
    }
    private var durationAmount: UInt16? { UInt16(amount.trimmingCharacters(in: .whitespacesAndNewlines)) }
    private var durationIsValid: Bool {
        guard let value = durationAmount else { return false }
        return value > 0 && value <= (unit == .hours ? 24 : 1440)
    }
    private var suppliedPreferences: [String] {
        preferences.components(separatedBy: .newlines).map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
    }

    var body: some View {
        List {
            if context == store.accountContext {
                Section {
                    Text("Choose from these \(candidates.count) loaded titles. Opening a title uses your normal library controls.")
                        .foregroundStyle(.secondary)
                }
                if candidates.count >= 2 {
                    Section("Compare descriptions") {
                        Picker("First title", selection: $firstID) {
                            ForEach(candidates) { Text($0.title).tag($0.Id) }
                        }
                        Picker("Second title", selection: $secondID) {
                            ForEach(candidates) { Text($0.title).tag($0.Id) }
                        }
                        LocalGroundedAction(title: "Compare these titles", fields: LocalGroundedInput.compare(comparison),
                            context: context, candidates: comparison,
                            enabled: comparison.count == 2 && firstID != secondID)
                    }
                }
                Section("Time to watch") {
                    TextField("Duration", text: $amount)
                    Picker("Unit", selection: $unit) {
                        ForEach(LocalTimeUnit.allCases) { Text($0.title).tag($0) }
                    }
                    Picker("Length", selection: $relation) {
                        ForEach(LocalDurationRelation.allCases) { Text($0.title).tag($0) }
                    }
                    LocalGroundedAction(title: "Find titles for this time",
                        fields: LocalGroundedInput.duration(amount: durationAmount ?? 0, unit: unit, relation: relation, items: candidates),
                        context: context, candidates: candidates, enabled: durationIsValid,
                        onApplyDuration: { appliedDuration = $0 })
                    if let appliedDuration {
                        Text(appliedDuration.label).font(.headline)
                        ForEach(candidates.filter { appliedDuration.includes($0.RunTimeTicks) }) { item in
                            if let openItem {
                                Button(item.title) { if context == store.accountContext { openItem(item) } }
                            } else {
                                MediaNavigationLink(destination: .detail(item)) { Text(item.title) }
                            }
                        }
                        Button("Clear time filter") { self.appliedDuration = nil }
                    }
                }
                Section("Group these results") {
                    LocalGroundedAction(title: "Group by mood", fields: LocalGroundedInput.group(candidates),
                        context: context, candidates: candidates, onOpenItem: openItem)
                }
                Section("Choose something together") {
                    Text("Enter up to four preferences, one per line. Only the preferences you enter are used.")
                        .font(.subheadline).foregroundStyle(.secondary)
                    #if os(tvOS)
                    TextField("Viewing preferences", text: $preferences)
                    #else
                    TextEditor(text: $preferences).frame(minHeight: 96).accessibilityLabel("Viewing preferences")
                    #endif
                    LocalAssistanceSpeechInput(text: $preferences, context: store.accountContext)
                    LocalGroundedAction(title: "Make a shortlist",
                        fields: LocalGroundedInput.shortlist(preferences: suppliedPreferences, items: candidates),
                        context: context, candidates: candidates, enabled: (1...4).contains(suppliedPreferences.count), onOpenItem: openItem)
                }
            } else {
                Text("These titles belong to an earlier library session. Open the current search results to continue.")
            }
        }
        .bluefinScreenSurface()
        .navigationTitle("Explore these results")
        .onAppear {
            if firstID.isEmpty { firstID = candidates.first?.Id ?? "" }
            if secondID.isEmpty { secondID = candidates.dropFirst().first?.Id ?? "" }
            if preferences.isEmpty { preferences = query }
        }
        .onChange(of: items) { _ in appliedDuration = nil }
        .onChange(of: store.accountContext) { _ in appliedDuration = nil; preferences = "" }
    }
}

struct LocalGroundedDetailView: View {
    let item: MediaItem
    let context: UUID
    @EnvironmentObject private var store: LibraryStore
    @State private var query = ""
    @State private var ratingSystem = LocalRatingSystem.unspecified
    private var source: MediaSource? { item.MediaSources?.first }

    var body: some View {
        List {
            if context == store.accountContext {
                Section { Text(item.title).font(.headline) }
                if let description = item.Overview, !description.isEmpty {
                    Section("Why it fits") {
                        TextField("What are you looking for?", text: $query)
                        LocalAssistanceSpeechInput(text: $query, context: store.accountContext)
                        LocalGroundedAction(title: "Find supporting details",
                            fields: LocalGroundedInput.match(query: query, item: item),
                            context: context, candidates: [item], enabled: !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                    Section("Mood") {
                        LocalGroundedAction(title: "Suggest mood labels", fields: LocalGroundedInput.mood(item),
                            context: context, candidates: [item])
                    }
                }
                ForEach(Array(Set(item.Genres ?? [])).sorted(), id: \.self) { genre in
                    Section(genre) {
                        LocalGroundedAction(title: "Explain this genre", fields: LocalGroundedInput.genre(genre), context: context)
                    }
                }
                if let rating = item.OfficialRating, !rating.isEmpty {
                    Section("Content rating: \(rating)") {
                        Picker("Rating system", selection: $ratingSystem) {
                            ForEach(LocalRatingSystem.allCases) { Text($0.title).tag($0) }
                        }
                        LocalGroundedAction(title: "Explain supplied rating",
                            fields: LocalGroundedInput.rating(rating, system: ratingSystem), context: context)
                    }
                }
                Section("Playback support") {
                    LocalGroundedAction(title: "Explain available playback information",
                        fields: LocalGroundedInput.capability(item: item, source: source, device: .current()), context: context)
                }
                LocalGroundedVideoTools(item: item, source: source, chapters: item.Chapters ?? [], context: context)
            } else {
                Text("Open this title again from your current library.")
            }
        }
        .bluefinScreenSurface()
        .navigationTitle("Explore this title")
    }
}

/// Works from the actual selected source. Suggestions never choose a track or
/// seek; an existing player callback is used only after the user selects a chapter.
struct LocalGroundedVideoTools: View {
    let item: MediaItem
    let source: MediaSource?
    let chapters: [MediaChapter]
    let context: UUID
    var watchedPlayback: LocalWatchedPlayback?
    var onSeek: ((Double) -> Void)?
    private var streams: [MediaStream] { source?.MediaStreams ?? item.MediaStreams ?? [] }

    var body: some View {
        if LocalAssistanceAvailability.isAvailable {
            let entries = streams.compactMap(LocalGroundedInput.track)
            if !entries.isEmpty {
                Section("Understand audio and subtitles") {
                    ForEach(Array(entries.enumerated()), id: \.offset) { _, fields in
                        LocalGroundedAction(title: trackTitle(fields), fields: fields, context: context)
                    }
                }
            }
            if !chapters.isEmpty {
                Section("Explore chapters") {
                    NavigationLink(destination: LocalGroundedChaptersView(item: item, sourceID: source?.Id,
                        chapters: chapters, context: context, onSeek: onSeek)) {
                        Label("Find or highlight chapter notes", systemImage: "text.magnifyingglass")
                    }
                }
            }
        }
        Section("Transcript") {
            NavigationLink(destination: LocalTranscriptView(item: item, sourceID: source?.Id,
                context: context, watchedPlayback: watchedPlayback, onSeek: onSeek)) {
                Label("Recap or highlight a transcript", systemImage: "text.quote")
            }
        }
    }
    private func trackTitle(_ fields: [String: Any]) -> String {
        let request = fields["request"] as? [String: Any]
        let tracks = request?["tracks"] as? [[String: Any]]
        return "Explain " + (tracks?.first?["label"] as? String ?? "track")
    }
}

struct LocalGroundedChaptersView: View {
    let item: MediaItem
    let sourceID: String?
    let chapters: [MediaChapter]
    let context: UUID
    var onSeek: ((Double) -> Void)?
    @EnvironmentObject private var store: LibraryStore
    @State private var notes: [String: String] = [:]
    @State private var mode = LocalChapterMode.highlights
    @State private var query = ""
    private var fields: [String: Any] {
        LocalGroundedInput.chapters(item: item, sourceID: sourceID, chapters: chapters,
            notes: notes, mode: mode, query: query, authorized: !notes.isEmpty)
    }

    var body: some View {
        List {
            Section {
                Text("Add your notes to the chapters you want to explore. Notes stay in this screen and are discarded when you leave.")
                    .foregroundStyle(.secondary)
            }
            ForEach(Array(chapters.prefix(12).enumerated()), id: \.offset) { index, chapter in
                if let identity = LocalChapterIdentity(ordinal: index, chapter: chapter) {
                    Section(chapter.Name?.isEmpty == false ? chapter.Name! : "Chapter \(index + 1)") {
                        TextField("Your notes", text: Binding(
                            get: { notes[identity.id] ?? "" },
                            set: { notes[identity.id] = $0 }
                        ))
                    }
                }
            }
            Section {
                Picker("Find", selection: $mode) {
                    Text("Highlights").tag(LocalChapterMode.highlights)
                    Text("A described moment").tag(LocalChapterMode.find)
                }
                if mode == .find { TextField("Describe the moment", text: $query) }
                LocalGroundedAction(title: mode == .find ? "Find a chapter" : "Highlight my notes",
                    fields: fields, context: context, chapters: chapters, itemID: item.Id, sourceID: sourceID,
                    enabled: notes.values.contains { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty } &&
                        (mode == .highlights || !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty),
                    onSeek: onSeek)
            }
        }
        .bluefinScreenSurface()
        .navigationTitle("Chapter notes")
        .onChange(of: chapters) { _ in notes = [:] }
        .onChange(of: sourceID) { _ in notes = [:] }
        .onChange(of: store.accountContext) { _ in notes = [:]; query = "" }
        .onDisappear { notes = [:]; query = "" }
    }
}

struct LocalGroundedHelpView: View {
    let context: UUID
    @EnvironmentObject private var store: LibraryStore
    @State private var query = ""
    @State private var setting = LocalAccessibilitySetting.captions

    var body: some View {
        List {
            Section("Help with Bluefin") {
                TextField("What do you need help with?", text: $query)
                LocalAssistanceSpeechInput(text: $query, context: store.accountContext)
                LocalGroundedAction(title: "Find relevant help", fields: LocalGroundedInput.help(query),
                    context: context, enabled: !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            Section("Accessibility") {
                Picker("Setting", selection: $setting) {
                    ForEach(LocalAccessibilitySetting.allCases) { Text($0.title).tag($0) }
                }
                LocalGroundedAction(title: "Explain this setting",
                    fields: LocalGroundedInput.accessibility(setting), context: context)
            }
        }
        .bluefinScreenSurface()
        .navigationTitle("Help on this device")
    }
}
