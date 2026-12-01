import SwiftUI
import UniformTypeIdentifiers

/// Text transforms keep the generated text visibly distinct from exact source
/// citations. Playback eligibility is frozen at the explicit request; growing
/// played intervals do not cancel it, but a source/seek revision does.
struct LocalTextAction: View {
    let title: String
    let context: UUID
    let itemID: String
    var sourceID: String?
    let identity: [String: Any]
    let makeInput: () -> [String: Any]
    var enabled = true
    var cues: [LocalTranscriptCue] = []
    var onSeek: ((Double) -> Void)?
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var model = LocalAssistanceModel()
    @State private var submitted: LocalAssistanceSnapshot?
    @State private var generation = UUID()

    private var snapshot: LocalAssistanceSnapshot? {
        LocalAssistanceSnapshot(account: context, fields: identity)
    }
    private var current: Bool {
        !store.preview && context == store.accountContext &&
        submitted != nil && submitted == snapshot
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            LocalAssistanceControls(model: model, actionTitle: title) {
                guard enabled, !store.preview, context == store.accountContext,
                      let snapshot else { return }
                let input = makeInput()
                guard LocalAssistanceSnapshot(account: context, fields: input) != nil else { return }
                generation = UUID()
                let requestGeneration = generation
                submitted = snapshot
                model.start(input: input, context: context, isCurrent: {
                    generation == requestGeneration && !store.preview &&
                    store.accountContext == context && submitted == snapshot
                })
            }
            .disabled(!enabled || snapshot == nil || context != store.accountContext || store.preview)
            if current, let result = model.result?.transformed,
               result.source_item_id == itemID, result.media_source_id == sourceID {
                output(result)
            }
        }
        .onChange(of: snapshot) { _ in invalidate() }
        .onChange(of: store.accountContext) { _ in invalidate() }
        .onChange(of: scenePhase) { if $0 != .active { invalidate() } }
        .onDisappear { invalidate() }
    }

    @ViewBuilder private func output(_ result: LocalTextResult) -> some View {
        if let generated = result.generated_text {
            Text(result.purpose == .simplify ? "Generated reading aid" : "Generated excerpt recap")
                .font(.headline)
            Text(generated).fixedSize(horizontal: false, vertical: true)
            Text("Generated from the supplied text. Check the source excerpts below.")
                .font(.footnote).foregroundStyle(.secondary)
            LocalAssistanceReadAloud(text: generated, context: context)
        } else {
            Text("Exact dialogue from played intervals").font(.headline)
        }
        ForEach(result.citations) { citation in
            VStack(alignment: .leading, spacing: 6) {
                Text(citation.text).fixedSize(horizontal: false, vertical: true)
                if let cue = matchingCue(citation) {
                    Text(cue.timeLabel).font(.caption).foregroundStyle(.secondary)
                    if let onSeek {
                        Button("Go to this line") {
                            guard current, matchingCue(citation) == cue else { return }
                            onSeek(Double(cue.start_ticks) / 10_000_000)
                        }
                    }
                } else if result.purpose == .simplify {
                    Text("Source description").font(.caption).foregroundStyle(.secondary)
                }
            }
        }
        if result.generated_text == nil, !result.citations.isEmpty {
            LocalAssistanceReadAloud(text: result.citations.map(\.text).joined(separator: "\n"), context: context)
        }
    }

    private func matchingCue(_ citation: LocalTextCitation) -> LocalTranscriptCue? {
        guard let ordinal = citation.ordinal, let start = citation.start_ticks, let end = citation.end_ticks else { return nil }
        return cues.first {
            $0.ordinal == ordinal && $0.start_ticks == start && $0.end_ticks == end &&
            $0.text.contains(citation.text)
        }
    }

    private func invalidate() {
        generation = UUID()
        submitted = nil
        model.cancel()
    }
}

/// A transcript is supplied explicitly for the currently displayed title/source.
/// It remains in memory and is never discovered, transcribed or fetched for the
/// user. The application uses the selected cue window, not the entire file.
struct LocalTranscriptView: View {
    let item: MediaItem
    let sourceID: String?
    let context: UUID
    var watchedPlayback: LocalWatchedPlayback?
    var onSeek: ((Double) -> Void)?
    @EnvironmentObject private var store: LibraryStore
    @State private var raw = ""
    @State private var cues: [LocalTranscriptCue] = []
    @State private var message: String?
    @State private var authorized = false
    @State private var start: UInt16 = 0
    @State private var count = 6
    @State private var mode = LocalTranscriptMode.recap
    @State private var importing = false

    private var current: Bool { context == store.accountContext && !store.preview }
    private var selected: [LocalTranscriptCue] {
        guard let index = cues.firstIndex(where: { $0.ordinal == start }) else { return [] }
        return Array(cues.dropFirst(index).prefix(count))
    }
    private var available: [LocalTranscriptCue] {
        if mode == .watched { return selected.filter { watchedPlayback?.contains($0) == true } }
        return selected
    }
    private var eligible: Bool {
        authorized && !available.isEmpty && selected.reduce(0, { $0 + $1.text.utf8.count }) <= 2800
    }
    private var identity: [String: Any] {
        [
            "item": item.Id, "source": sourceID ?? "", "mode": mode.rawValue,
            "segments": selected.map(\.fields), "authorized": authorized,
            "watched_revision": mode == .watched ? watchedPlayback?.revision.uuidString ?? "" : ""
        ]
    }
    private var input: [String: Any] {
        LocalTextInput.transcript(item: item, sourceID: sourceID, cues: selected,
            mode: mode, watched: watchedPlayback, authorized: authorized)
    }

    var body: some View {
        content
        #if os(iOS) || os(macOS) || os(visionOS)
        .fileImporter(isPresented: $importing, allowedContentTypes: [
            UTType(filenameExtension: "srt") ?? .plainText,
            UTType(filenameExtension: "vtt") ?? .plainText, .plainText
        ]) { result in
            do {
                raw = try LocalTranscript.read(result.get())
                message = "Review the supplied text, then choose Use transcript."
            } catch {
                message = (error as? LocalTranscriptFailure)?.localizedDescription ??
                    "This transcript could not be read. Choose a small SRT or WebVTT text file."
            }
        }
        #endif
        .onChange(of: raw) { _ in cues = []; authorized = false }
        .onChange(of: item.Id) { _ in clear() }
        .onChange(of: sourceID) { _ in clear() }
        .onChange(of: context) { _ in clear() }
        .onChange(of: store.accountContext) { _ in clear() }
        .onDisappear { clear() }
    }

    private var content: some View {
        List {
            if current {
                Section {
                    Text(item.title).font(.headline)
                    Text("Supply an SRT or WebVTT excerpt you have permission to use for this title. Only the selected lines are sent to the model on this device.")
                        .font(.subheadline).foregroundStyle(.secondary)
                }
                Section("Supplied transcript") {
                    #if os(tvOS)
                    TextField("Paste timed transcript text", text: $raw)
                    #else
                    TextEditor(text: $raw).frame(minHeight: 144).accessibilityLabel("Timed transcript text")
                    #endif
                    #if os(iOS) || os(macOS) || os(visionOS)
                    Button("Choose transcript file") { importing = true }
                    #endif
                    Button("Use transcript") { parse() }.disabled(raw.isEmpty)
                    if let message { Text(message).font(.footnote).foregroundStyle(.secondary) }
                    Text("Up to 32 KiB and 200 timed cues. The transcript is discarded when you leave this screen.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
                if !cues.isEmpty {
                    Section("Choose an excerpt") {
                        Picker("Starting line", selection: $start) {
                            ForEach(cues) { cue in Text("\(Int(cue.ordinal) + 1) · \(cue.timeLabel)").tag(cue.ordinal) }
                        }
                        Picker("Number of lines", selection: $count) {
                            ForEach([1, 3, 6, 12], id: \.self) { Text("\($0)").tag($0) }
                        }
                        Picker("Reading aid", selection: $mode) {
                            ForEach(LocalTranscriptMode.allCases) { Text($0.title).tag($0) }
                        }
                        Toggle("I have permission to use these transcript lines", isOn: $authorized)
                        ForEach(selected) { cue in
                            VStack(alignment: .leading, spacing: 4) {
                                Text(cue.timeLabel).font(.caption).foregroundStyle(.secondary)
                                Text(cue.text)
                                if mode == .watched && watchedPlayback?.contains(cue) != true {
                                    Text("This complete cue has not been played in the current uninterrupted playback.")
                                        .font(.caption).foregroundStyle(.secondary)
                                }
                            }
                        }
                        if mode == .watched {
                            Text("Highlights use only complete cues inside intervals actually played in this occurrence. Seeking or changing source clears that history.")
                                .font(.footnote).foregroundStyle(.secondary)
                            if watchedPlayback == nil {
                                Text("Open Transcript from the current player's options to use played dialogue.")
                                    .font(.footnote).foregroundStyle(.secondary)
                            }
                        }
                    }
                    Section {
                        if LocalAssistanceAvailability.isAvailable {
                            LocalTextAction(title: mode.title, context: context, itemID: item.Id,
                                sourceID: sourceID, identity: identity, makeInput: { input },
                                enabled: eligible, cues: selected, onSeek: onSeek)
                            Text("Use a smaller excerpt if the selected lines exceed 2,800 bytes or 24 sentences.")
                                .font(.footnote).foregroundStyle(.secondary)
                        } else {
                            Text("The on-device language model is not available on this device. You can still read the supplied transcript.")
                                .foregroundStyle(.secondary)
                        }
                    }
                }
            } else {
                Text("Open the title again in your current session to use a transcript.")
            }
        }
        .bluefinScreenSurface()
        .navigationTitle("Transcript")
    }

    private func parse() {
        do {
            cues = try LocalTranscript.parse(raw)
            start = cues.first?.ordinal ?? 0
            authorized = false
            message = "\(cues.count) timed cues loaded. Choose the excerpt and confirm permission."
        } catch {
            cues = []
            authorized = false
            message = (error as? LocalTranscriptFailure)?.localizedDescription ?? "This excerpt could not be read."
        }
    }

    private func clear() {
        raw = ""
        cues = []
        authorized = false
        message = nil
    }
}
