import SwiftUI

struct LocalAssistanceSearchSection: View {
    let query: String
    let candidates: [MediaItem]
    let loadedContext: UUID?
    var openItem: ((MediaItem) -> Void)?
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var model = LocalAssistanceModel()
    @State private var preference = ""

    private var eligible: Bool {
        LocalAssistanceAvailability.isAvailable && !store.preview &&
        loadedContext == store.accountContext && !candidates.isEmpty
    }

    var body: some View {
        if eligible {
            Section("Suggestions on this device") {
                TextField("Describe what you want from these titles", text: $preference)
                LocalAssistanceSpeechInput(text: $preference, context: store.accountContext)
                LocalAssistanceControls(model: model, actionTitle: "Find relevant titles") {
                    let context = store.accountContext
                    model.start(
                        input: LocalAssistanceInput.catalog(query: preference, items: candidates),
                        context: context,
                        isCurrent: { !store.preview && store.accountContext == context }
                    )
                }
                NavigationLink(destination: LocalGroundedCatalogView(
                    items: candidates, query: preference, context: store.accountContext, openItem: openItem)) {
                    Label("Explore these results", systemImage: "sparkles.rectangle.stack")
                }
                if let result = model.result {
                    ForEach(result.items, id: \.id) { suggestion in
                        if let item = candidates.first(where: { $0.Id == suggestion.id }) {
                            if let openItem {
                                Button { if loadedContext == store.accountContext { openItem(item) } } label: {
                                    Label(item.title, systemImage: "sparkles")
                                }
                            } else {
                                MediaNavigationLink(destination: .detail(item)) {
                                    Label(item.title, systemImage: "sparkles")
                                }
                            }
                        }
                    }
                }
                Text("Chooses from up to 12 loaded results. Suggestions stay on this device; opening a title uses the normal library controls.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
            .onAppear { preference = query }
            .onChange(of: query) { _ in model.cancel(); preference = query }
            .onChange(of: loadedContext) { _ in model.cancel() }
            .onChange(of: candidates) { _ in model.cancel() }
            .onChange(of: store.accountContext) { _ in model.cancel() }
            .onChange(of: scenePhase) { if $0 != .active { model.cancel() } }
            .onDisappear { model.cancel() }
        }
    }
}

struct LocalAssistanceSummary: View {
    let item: MediaItem
    let description: String
    @State private var inputContext: UUID
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var model = LocalAssistanceModel()

    init(item: MediaItem, description: String, context: UUID) {
        self.item = item
        self.description = description
        _inputContext = State(initialValue: context)
    }

    var body: some View {
        if !store.preview && inputContext == store.accountContext {
            VStack(alignment: .leading, spacing: 12) {
                LocalAssistanceReadAloud(text: description, context: store.accountContext)
                LocalAssistanceTranslation(source: description, context: store.accountContext)
                if LocalAssistanceAvailability.isAvailable {
                    LocalAssistanceControls(model: model, actionTitle: "Highlight this description") {
                        model.start(
                            input: LocalAssistanceInput.summary(item: item, description: description),
                            context: inputContext,
                            isCurrent: { !store.preview && store.accountContext == inputContext }
                        )
                    }
                    LocalTextAction(title: "Use simpler language", context: inputContext, itemID: item.Id,
                        identity: LocalTextInput.simplify(item: item, description: description),
                        makeInput: { LocalTextInput.simplify(item: item, description: description) })
                    NavigationLink(destination: LocalGroundedDetailView(item: item, context: inputContext)) {
                        Label("Explore this title", systemImage: "sparkles")
                    }
                    if let result = model.result, result.source_item_id == item.Id {
                        ForEach(Array(result.excerpts.enumerated()), id: \.offset) { _, excerpt in
                            Text(excerpt).font(.callout).fixedSize(horizontal: false, vertical: true)
                        }
                        if !result.excerpts.isEmpty {
                            Text("Selected excerpts from this description. The description may include spoilers.")
                                .font(.footnote).foregroundStyle(.secondary)
                            LocalAssistanceReadAloud(text: result.excerpts.joined(separator: "\n"),
                                context: store.accountContext)
                        }
                    }
                }
            }
            .onChange(of: description) { _ in model.cancel() }
            .onChange(of: store.accountContext) { _ in model.cancel() }
            .onChange(of: scenePhase) { if $0 != .active { model.cancel() } }
            .onDisappear { model.cancel() }
        }
    }
}

struct LocalAssistancePlayback: View {
    let status: LocalAssistancePlaybackStatus
    let context: UUID

    var body: some View {
        LocalAssistanceExplanation(observation: status, context: context, actionTitle: "Explain playback status",
            input: LocalAssistanceInput.playback(status:))
    }
}

struct LocalAssistanceExplanation<Observation: Equatable>: View {
    let observation: Observation
    @State private var inputContext: UUID
    let actionTitle: String
    let input: (Observation) -> [String: Any]
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var model = LocalAssistanceModel()

    init(observation: Observation, context: UUID, actionTitle: String,
         input: @escaping (Observation) -> [String: Any]) {
        self.observation = observation
        _inputContext = State(initialValue: context)
        self.actionTitle = actionTitle
        self.input = input
    }

    var body: some View {
        if LocalAssistanceAvailability.isAvailable && store.signedIn && inputContext == store.accountContext {
            VStack(alignment: .leading, spacing: 10) {
                LocalAssistanceControls(model: model, actionTitle: actionTitle) {
                    model.start(input: input(observation), context: inputContext,
                        isCurrent: { store.signedIn && store.accountContext == inputContext })
                }
                if let result = model.result {
                    ForEach(Array(result.excerpts.enumerated()), id: \.offset) { _, excerpt in
                        Text(excerpt).font(.callout).foregroundStyle(.secondary)
                    }
                }
            }
            .onChange(of: observation) { _ in model.cancel() }
            .onChange(of: store.accountContext) { _ in model.cancel() }
            .onChange(of: scenePhase) { if $0 != .active { model.cancel() } }
            .onDisappear { model.cancel() }
        }
    }
}

struct LocalAssistanceControls: View {
    @ObservedObject var model: LocalAssistanceModel
    let actionTitle: String
    let action: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Button(action: action) { Label(actionTitle, systemImage: "sparkles") }
                    .disabled(model.busy)
                if model.busy {
                    ProgressView()
                    Button("Cancel") { model.cancel() }
                }
            }
            if let message = model.message { Text(message).font(.footnote).foregroundStyle(.secondary) }
        }
    }
}
