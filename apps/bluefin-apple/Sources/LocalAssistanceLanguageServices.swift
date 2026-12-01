import AVFoundation
import Combine
import SwiftUI
#if canImport(NaturalLanguage)
import NaturalLanguage
#endif
#if canImport(Speech) && (os(iOS) || os(visionOS))
import Speech
#endif
#if canImport(Translation) && os(iOS)
import Translation
#endif

/// A request retains only the exact visible text and its account generation.
/// Callers must pass authorized descriptions/excerpts, never transport or session data.
struct LocalLanguageRequest: Equatable {
    let id = UUID()
    let source: String
    let context: UUID?

    init?(source: String, context: UUID?) {
        guard !source.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              source.utf8.count <= 8_192 else { return nil }
        self.source = source
        self.context = context
    }

    func matches(source: String, context: UUID?) -> Bool {
        self.source == source && self.context == context
    }

    static func boundedDictation(_ text: String) -> String {
        var result = ""
        var count = 0
        for character in text {
            let next = String(character)
            guard count + next.utf8.count <= 512 else { break }
            result += next
            count += next.utf8.count
        }
        return result
    }
}

@MainActor protocol LocalSpeechInputDriving: AnyObject {
    var available: Bool { get }
    func requestPermission() async -> Bool
    func start(receive: @escaping @MainActor (String?, Bool, Bool) -> Void) throws
    func stop()
}

@MainActor private final class UnavailableLocalSpeechInput: LocalSpeechInputDriving {
    var available: Bool { false }
    func requestPermission() async -> Bool { false }
    func start(receive: @escaping @MainActor (String?, Bool, Bool) -> Void) throws {}
    func stop() {}
}

@MainActor final class LocalSpeechInputModel: ObservableObject {
    @Published private(set) var draft = ""
    @Published private(set) var message: String?
    @Published private(set) var busy = false
    @Published private(set) var listening = false
    private let driver: LocalSpeechInputDriving
    private let timeoutNanoseconds: UInt64
    private var generation: UUID?
    private var permission: Task<Void, Never>?
    private var timeout: Task<Void, Never>?

    init(driver: LocalSpeechInputDriving? = nil, timeoutNanoseconds: UInt64 = 30_000_000_000) {
        #if canImport(Speech) && (os(iOS) || os(visionOS))
        self.driver = driver ?? SystemLocalSpeechInput()
        #else
        self.driver = driver ?? UnavailableLocalSpeechInput()
        #endif
        self.timeoutNanoseconds = timeoutNanoseconds
    }

    func start() {
        guard !busy else { return }
        draft = ""
        message = nil
        guard driver.available else {
            message = "On-device dictation is unavailable for this language. You can type your words."
            return
        }
        let request = UUID()
        generation = request
        busy = true
        permission = Task { [weak self] in
            guard let self else { return }
            let allowed = await self.driver.requestPermission()
            guard !Task.isCancelled, self.generation == request else { return }
            self.permission = nil
            guard allowed else {
                self.stop()
                self.message = "Microphone and speech permission are needed for dictation. You can type instead."
                return
            }
            guard self.driver.available else {
                self.stop()
                self.message = "On-device dictation is unavailable for this language. You can type your words."
                return
            }
            do {
                try self.driver.start { [weak self] text, final, failed in
                    guard let self, self.generation == request else { return }
                    if let text { self.draft = LocalLanguageRequest.boundedDictation(text) }
                    if final || failed || self.draft.utf8.count >= 512 {
                        self.stop()
                        if failed { self.message = "Dictation stopped. Review the words or type your query." }
                    }
                }
                guard self.generation == request else { return }
                self.listening = true
                self.timeout = Task { [weak self] in
                    guard let self else { return }
                    try? await Task.sleep(nanoseconds: self.timeoutNanoseconds)
                    guard !Task.isCancelled, self.generation == request else { return }
                    self.stop()
                    self.message = "Dictation stopped after 30 seconds. Review the words before using them."
                }
            } catch {
                self.stop()
                self.message = "Dictation could not start with this audio route. You can type instead."
            }
        }
    }

    /// Stops capture while preserving the preview for an explicit user decision.
    func stop() {
        generation = nil
        permission?.cancel()
        permission = nil
        timeout?.cancel()
        timeout = nil
        driver.stop()
        busy = false
        listening = false
    }

    func cancel() {
        stop()
        draft = ""
        message = nil
    }
}

#if canImport(Speech) && (os(iOS) || os(visionOS))
@MainActor private final class SystemLocalSpeechInput: LocalSpeechInputDriving {
    private var recognizer = SFSpeechRecognizer(locale: .current)
    private var resource: LocalSpeechCapture?
    private var task: SFSpeechRecognitionTask?
    private var observers: [NSObjectProtocol] = []

    var available: Bool {
        recognizer?.supportsOnDeviceRecognition == true && recognizer?.isAvailable == true
    }

    func requestPermission() async -> Bool {
        // Missing privacy metadata must not reach APIs that terminate the app.
        for key in ["NSMicrophoneUsageDescription", "NSSpeechRecognitionUsageDescription"] {
            guard let value = Bundle.main.object(forInfoDictionaryKey: key) as? String,
                  !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        }
        let authorized = await withCheckedContinuation { continuation in
            SFSpeechRecognizer.requestAuthorization { continuation.resume(returning: $0 == .authorized) }
        }
        guard authorized, !Task.isCancelled else { return false }
        return await withCheckedContinuation { continuation in
            if #available(iOS 17.0, macCatalyst 17.0, visionOS 1.0, *) {
                AVAudioApplication.requestRecordPermission { continuation.resume(returning: $0) }
            } else {
                AVAudioSession.sharedInstance().requestRecordPermission { continuation.resume(returning: $0) }
            }
        }
    }

    func start(receive: @escaping @MainActor (String?, Bool, Bool) -> Void) throws {
        stop()
        guard let recognizer, recognizer.supportsOnDeviceRecognition, recognizer.isAvailable else {
            throw CaptureFailure.unavailable
        }
        let capture = LocalSpeechCapture()
        resource = capture
        do {
            try capture.start()
            task = recognizer.recognitionTask(with: capture.request) { result, error in
                let words = result?.bestTranscription.formattedString
                let final = result?.isFinal == true
                let failed = error != nil
                // Neither audio, transcription nor raw framework errors enter logs or files.
                Task { @MainActor in receive(words, final, failed) }
            }
            for name in [AVAudioSession.interruptionNotification,
                         AVAudioSession.routeChangeNotification,
                         AVAudioSession.mediaServicesWereResetNotification] {
                observers.append(NotificationCenter.default.addObserver(
                    forName: name, object: nil, queue: .main
                ) { [weak self] notification in
                    let reason = (notification.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt)
                        .flatMap(AVAudioSession.RouteChangeReason.init(rawValue:))
                    let categoryChanged = notification.name == AVAudioSession.routeChangeNotification &&
                        reason == .categoryChange
                    Task { @MainActor [weak self] in
                        guard let self else { return }
                        // Read capture ownership on its actor, including our delayed category notification.
                        if categoryChanged, self.resource?.ownsCurrentCategory == true { return }
                        receive(nil, false, true)
                    }
                })
            }
        } catch {
            stop()
            throw error
        }
    }

    func stop() {
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        task?.cancel()
        task = nil
        resource?.stop()
        resource = nil
    }

    deinit {
        observers.forEach(NotificationCenter.default.removeObserver)
        task?.cancel()
    }

    private enum CaptureFailure: Error { case unavailable }
}

/// Owns capture independently of the view, so release also removes the microphone tap.
/// The playback owner keeps activation control; restore only the category we still own.
private final class LocalSpeechCapture {
    let request = SFSpeechAudioBufferRecognitionRequest()
    private let engine = AVAudioEngine()
    private let session = AVAudioSession.sharedInstance()
    private var previous: (AVAudioSession.Category, AVAudioSession.Mode, AVAudioSession.CategoryOptions)?
    private let options: AVAudioSession.CategoryOptions = [.duckOthers, .defaultToSpeaker]
    private var tapped = false

    var ownsCurrentCategory: Bool {
        previous != nil && session.category == .playAndRecord &&
            session.mode == .measurement && session.categoryOptions == options
    }

    func start() throws {
        request.requiresOnDeviceRecognition = true
        request.shouldReportPartialResults = true
        request.taskHint = .search
        previous = (session.category, session.mode, session.categoryOptions)
        try session.setCategory(.playAndRecord, mode: .measurement, options: options)
        try session.setActive(true)
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard session.isInputAvailable, format.channelCount > 0, format.sampleRate > 0 else {
            throw CaptureFailure.unavailable
        }
        input.installTap(onBus: 0, bufferSize: 1024, format: format) { [request] buffer, _ in
            request.append(buffer)
        }
        tapped = true
        engine.prepare()
        try engine.start()
    }

    func stop() {
        engine.stop()
        if tapped { engine.inputNode.removeTap(onBus: 0); tapped = false }
        request.endAudio()
        if let previous, ownsCurrentCategory {
            try? session.setCategory(previous.0, mode: previous.1, options: previous.2)
        }
        previous = nil
    }

    deinit { stop() }
    private enum CaptureFailure: Error { case unavailable }
}
#endif

@MainActor struct LocalAssistanceSpeechInput: View {
    @Binding var text: String
    var context: UUID? = nil
    @State private var presented = false
    @StateObject private var model = LocalSpeechInputModel()
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        Button { presented = true } label: {
            Label("Dictate on device", systemImage: "mic")
        }
        .sheet(isPresented: $presented, onDismiss: { model.cancel() }) {
            NavigationView {
                VStack(alignment: .leading, spacing: 16) {
                    if model.listening {
                        Label("Listening on this device…", systemImage: "waveform")
                    } else if model.busy {
                        ProgressView("Waiting for permission…")
                    }
                    if !model.draft.isEmpty {
                        Text(model.draft)
                        if !model.busy {
                            Button("Use words") {
                                text = model.draft
                                model.cancel()
                                presented = false
                            }
                        }
                    }
                    Button {
                        if model.busy { model.stop() } else { model.start() }
                    } label: {
                        Label(model.busy ? (model.listening ? "Stop listening" : "Cancel dictation") : "Start dictation",
                              systemImage: model.busy ? "stop.circle" : "mic")
                    }
                    if let message = model.message {
                        Text(message).font(.caption).foregroundStyle(.secondary)
                    }
                    Text("Review the words before using them. Audio stays on this device.")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                }
                .padding()
                .navigationTitle("Dictate")
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Done") { model.cancel(); presented = false }
                    }
                }
            }
            .onAppear { model.start() }
        }
        .onChange(of: text) { _ in dismiss() }
        .onChange(of: context) { _ in dismiss() }
        .onChange(of: scenePhase) { if $0 == .background { dismiss() } }
        .onDisappear { dismiss() }
    }

    private func dismiss() {
        model.cancel()
        presented = false
    }
}

@MainActor final class LocalReadAloudModel: NSObject, ObservableObject, AVSpeechSynthesizerDelegate {
    @Published private(set) var speaking = false
    private let synthesizer = AVSpeechSynthesizer()
    private var utterance: AVSpeechUtterance?

    override init() {
        super.init()
        synthesizer.delegate = self
        // Give speech its own audio session rather than reconfiguring media playback.
        synthesizer.usesApplicationAudioSession = false
    }

    func speak(_ text: String) {
        stop()
        guard let request = LocalLanguageRequest(source: text, context: nil) else { return }
        let value = AVSpeechUtterance(string: request.source)
        #if canImport(NaturalLanguage)
        // Translated descriptions may differ from the device's interface language.
        if let language = NLLanguageRecognizer.dominantLanguage(for: request.source) {
            value.voice = AVSpeechSynthesisVoice(language: language.rawValue)
        }
        #endif
        value.rate = AVSpeechUtteranceDefaultSpeechRate
        utterance = value
        speaking = true
        synthesizer.speak(value)
    }

    func stop() {
        utterance = nil
        speaking = false
        synthesizer.stopSpeaking(at: .immediate)
    }

    nonisolated func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        Task { @MainActor [weak self] in
            guard let self, self.utterance === utterance else { return }
            self.utterance = nil
            self.speaking = false
        }
    }

    nonisolated func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance) {
        Task { @MainActor [weak self] in
            guard let self, self.utterance === utterance else { return }
            self.utterance = nil
            self.speaking = false
        }
    }

    deinit { synthesizer.stopSpeaking(at: .immediate) }
}

@MainActor struct LocalAssistanceReadAloud: View {
    let text: String
    var context: UUID? = nil
    @StateObject private var model = LocalReadAloudModel()
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        Button {
            if model.speaking { model.stop() } else { model.speak(text) }
        } label: {
            Label(model.speaking ? "Stop reading" : "Read aloud",
                  systemImage: model.speaking ? "stop.circle" : "speaker.wave.2")
        }
        .disabled(LocalLanguageRequest(source: text, context: context) == nil)
        .onChange(of: text) { _ in model.stop() }
        .onChange(of: context) { _ in model.stop() }
        .onChange(of: scenePhase) { if $0 == .background { model.stop() } }
        .onDisappear { model.stop() }
    }
}

@MainActor struct LocalAssistanceTranslation: View {
    let source: String
    var context: UUID? = nil

    var body: some View {
        #if canImport(Translation) && os(iOS)
        if #available(iOS 18.0, macCatalyst 26.0, *) {
            LocalTranslationControls(source: source, context: context)
        } else {
            Text("On-device translation requires a newer system version. The original text remains available.")
                .font(.caption).foregroundStyle(.secondary)
        }
        #else
        Text("On-device translation is unavailable on this device. The original text remains available.")
            .font(.caption).foregroundStyle(.secondary)
        #endif
    }
}

#if canImport(Translation) && os(iOS)
@available(iOS 18.0, macCatalyst 26.0, *)
@MainActor private struct LocalTranslationControls: View {
    let source: String
    let context: UUID?
    @State private var languages: [Locale.Language] = []
    @State private var target = ""
    @State private var configuration: TranslationSession.Configuration?
    @State private var request: LocalLanguageRequest?
    @State private var session: TranslationSession?
    @State private var timeout: Task<Void, Never>?
    @State private var translated: String?
    @State private var message: String?
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Picker("Translate to", selection: $target) {
                Text("Device language").tag("")
                ForEach(languages, id: \.minimalIdentifier) { language in
                    Text(Locale.current.localizedString(forIdentifier: language.minimalIdentifier)
                         ?? language.minimalIdentifier).tag(language.minimalIdentifier)
                }
            }
            .disabled(request != nil)
            Button {
                if request != nil { cancel() } else { start() }
            } label: {
                Label(request != nil ? "Cancel translation" : "Translate on device",
                      systemImage: "character.bubble")
            }
            .disabled(LocalLanguageRequest(source: source, context: context) == nil)
            if request != nil { ProgressView("Translating…") }
            if let translated {
                Text("Translation").font(.caption).foregroundStyle(.secondary)
                Text(translated)
                LocalAssistanceReadAloud(text: translated, context: context)
            }
            if let message { Text(message).font(.caption).foregroundStyle(.secondary) }
        }
        .task {
            let available = await LanguageAvailability().supportedLanguages
            guard !Task.isCancelled else { return }
            languages = available.sorted { $0.minimalIdentifier < $1.minimalIdentifier }
        }
        .translationTask(configuration) { currentSession in
            guard let current = request, current.matches(source: source, context: context) else { return }
            session = currentSession
            do {
                let response = try await currentSession.translate(current.source)
                guard !Task.isCancelled, request == current,
                      current.matches(source: source, context: context) else { return }
                guard response.sourceText == current.source,
                      !response.targetText.isEmpty, response.targetText.utf8.count <= 16_384 else {
                    finish()
                    message = "Translation could not be verified for the supplied text."
                    return
                }
                translated = response.targetText
                finish()
            } catch {
                guard request == current, !Task.isCancelled else { return }
                finish()
                // Framework errors may include supplied text; show no raw error.
                message = "Translation is unavailable for this text or language. The original text remains available."
            }
        }
        .onChange(of: source) { _ in cancel() }
        .onChange(of: context) { _ in cancel() }
        .onChange(of: target) { _ in cancel() }
        .onChange(of: scenePhase) { if $0 == .background { cancel() } }
        .onDisappear { cancel() }
    }

    private func start() {
        cancel()
        guard let current = LocalLanguageRequest(source: source, context: context) else { return }
        request = current
        configuration = .init(source: nil, target: target.isEmpty ? nil : Locale.Language(identifier: target))
        timeout = Task { @MainActor in
            try? await Task.sleep(nanoseconds: 30_000_000_000)
            guard !Task.isCancelled, request == current else { return }
            cancel()
            message = "Translation took too long. Try again after the language download finishes."
        }
    }

    private func finish() {
        timeout?.cancel()
        timeout = nil
        request = nil
        session = nil
        configuration = nil
    }

    private func cancel() {
        if #available(iOS 26.0, macCatalyst 26.0, *) { session?.cancel() }
        finish()
        translated = nil
        message = nil
    }
}
#endif
