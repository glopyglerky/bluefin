import SwiftUI
import MusicKit
import AuthenticationServices
import CoreImage
import UniformTypeIdentifiers
#if canImport(UIKit)
import UIKit
#endif

/// One compact entry point. Provider lists are revealed only when adding a connection.
struct MusicServicesView: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var model = MusicServicesModel.shared
    @State private var addingService = false
    @State private var importing = false
    @State private var fileProblem: String?

    var body: some View {
        List {
            Section("Your music") {
                NavigationLink(destination: AppleMusicView()) {
                    MusicServiceLabel(title: "Apple Music", subtitle: model.appleConnected ? "Library and playback" : "Connect your library", symbol: "music.note")
                }
                if model.spotify.connected || model.spotify.authorizationURL != nil {
                    NavigationLink(destination: SpotifyServiceView(model: model)) {
                        MusicServiceLabel(title: "Spotify", subtitle: model.spotify.connected ? model.spotify.displayName : "Finish connecting", symbol: "person.crop.circle")
                    }
                }
                Button { addingService = true } label: { Label("Add music service", systemImage: "plus.circle") }
                    .accessibilityIdentifier("musicServicesAdd")
                #if !os(tvOS)
                Button { importing = true } label: { Label("Import playlist file", systemImage: "square.and.arrow.down") }
                    .disabled(model.busy)
                    .accessibilityIdentifier("musicServicesImport")
                #endif
            }
            Section("Your libraries") {
                #if !os(tvOS)
                NavigationLink(destination: DeviceMusicView()) { Label("Music on this device", systemImage: "internaldrive") }
                #endif
                if store.signedIn {
                    NavigationLink(destination: MusicLibraryView()) { Label("Connected library", systemImage: "music.note.house") }
                } else {
                    NavigationLink(destination: LibraryConnectionPrompt(title: "Your music library",
                        message: "Connect your library to browse its artists, albums, songs and playlists.")) {
                        Label("Connect a library", systemImage: "externaldrive.badge.plus")
                    }
                }
            }
            if !model.records.isEmpty {
                Section {
                    ForEach(model.records) { record in
                        NavigationLink(destination: MusicTransferRecordView(model: model, recordID: record.id)) {
                            VStack(alignment: .leading, spacing: 4) {
                                Text(record.destinationName).font(.headline)
                                Text(record.pending != nil ? "Result needs verification" : record.keepAdditions ? "Checks for additions while open" : "Copy saved")
                                    .font(.subheadline).foregroundStyle(.secondary)
                            }
                        }
                    }
                } header: { Text("Playlist transfers") } footer: {
                    Text("Copies and sync add approved songs to playlists Bluefin creates. Existing library changes stay yours.")
                }
            }
            if model.records.contains(where: { $0.sourceProvider == "spotify" }) {
                Section { SpotifyAttribution() }
            }
            if model.busy {
                Section {
                    ProgressView(model.progress.isEmpty ? "Preparing music" : model.progress)
                    Button("Cancel") { model.cancelWork() }
                }
            }
            if let message = model.problem ?? fileProblem { Section { Text(message).foregroundStyle(.secondary) } }
            if let completion = model.completion { Section { Label(completion, systemImage: "checkmark.circle") } }
            Section {
                Text("Music connections are private to this Bluefin identity on this device. Playlist transfers copy song references, not audio.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }
        .navigationTitle("Music Services")
        .bluefinBackNavigation()
        .tint(BluefinStyle.accent)
        .sheet(isPresented: $addingService) {
            NavigationView {
                MusicServicePicker(model: model, importPlaylist: { addingService = false; importing = true })
                    .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { addingService = false } } }
            }.environmentObject(store)
        }
        .sheet(isPresented: Binding(get: { model.previewName != nil }, set: { if !$0 { model.cancelWork() } })) {
            NavigationView { MusicTransferReviewView(model: model) }.environmentObject(store)
        }
        .modifier(MusicPlaylistFileImporter(isPresented: $importing) { result in
            switch result {
            case .success(let file):
                fileProblem = nil
                let context = store.accountContext
                Task {
                    do {
                        let data = try await Task.detached(priority: .userInitiated) {
                            let scoped = file.startAccessingSecurityScopedResource()
                            defer { if scoped { file.stopAccessingSecurityScopedResource() } }
                            guard file.isFileURL else { throw MusicServicesFailure.message("Choose a playlist file from Files.") }
                            let handle = try FileHandle(forReadingFrom: file)
                            defer { try? handle.close() }
                            let data = try handle.read(upToCount: 1024 * 1024 + 1) ?? Data()
                            guard data.count <= 1024 * 1024 else { throw MusicServicesFailure.message("Choose a playlist file up to 1 MB.") }
                            return data
                        }.value
                        guard context == store.accountContext, !store.signingOut else { return }
                        model.importFile(data, filename: file.lastPathComponent)
                    } catch { fileProblem = error.localizedDescription }
                }
            case .failure(let error): fileProblem = error.localizedDescription
            }
        })
        .task(id: store.accountContext) {
            model.bind(to: store)
            while !Task.isCancelled {
                if scenePhase == .active { model.foregroundRefresh() }
                do { try await Task.sleep(nanoseconds: 60_000_000_000) } catch { return }
            }
        }
        .onChange(of: scenePhase) { phase in
            if phase == .active { model.foregroundRefresh() }
            else if phase == .background { model.cancelWork() }
        }
        .onChange(of: store.signingOut) { signingOut in if signingOut { model.retire() } }
    }
}

private struct MusicServiceLabel: View {
    let title: String
    let subtitle: String
    let symbol: String
    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: symbol).font(.title3).frame(width: 28).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.headline)
                Text(subtitle).font(.subheadline).foregroundStyle(.secondary)
            }.padding(.vertical, 5)
        }.frame(minHeight: 44)
    }
}

private struct SpotifyAttribution: View {
    var body: some View {
        Link(destination: URL(string: "https://open.spotify.com/")!) {
            Image("SpotifyLogo").resizable().scaledToFit().frame(width: 112, height: 34)
                .padding(.vertical, 8).accessibilityLabel("Open Spotify")
        }.buttonStyle(.plain)
    }
}

private struct MusicServicePicker: View {
    @ObservedObject var model: MusicServicesModel
    let importPlaylist: () -> Void
    @State private var search = ""
    private let providers: [(String, String, String)] = [
        ("YouTube Music", "Open YouTube Music. Its full music library is not available through the YouTube playlist API.", "https://music.youtube.com/"),
        ("TIDAL", "Account connection and cross-service transfers require TIDAL approval.", "https://tidal.com/"),
        ("Amazon Music", "Account and playlist access is limited to approved Amazon partners.", "https://music.amazon.com/"),
        ("Deezer", "New developer app access is currently restricted by Deezer.", "https://www.deezer.com/"),
        ("Qobuz", "Account connection requires a Qobuz-approved application.", "https://www.qobuz.com/")
    ]
    private func matches(_ name: String) -> Bool { search.isEmpty || name.localizedCaseInsensitiveContains(search) }
    var body: some View {
        List {
            Section("Connect") {
                if matches("Apple Music") { NavigationLink(destination: AppleMusicView()) { Label("Apple Music", systemImage: "music.note") } }
                if matches("Spotify") { NavigationLink(destination: SpotifyServiceView(model: model)) { Label("Spotify", systemImage: "person.crop.circle") } }
            }
            Section("Other services") {
                ForEach(providers.filter { matches($0.0) }, id: \.0) { provider in
                    NavigationLink(destination: MusicServiceInformation(name: provider.0, detail: provider.1, url: URL(string: provider.2)!)) {
                        Text(provider.0)
                    }
                }
            }
            #if !os(tvOS)
            Section {
                Button(action: importPlaylist) { Label("Import playlist file", systemImage: "square.and.arrow.down") }
                Text("Bring a CSV or JSON playlist you already have. Review matches before creating an Apple Music playlist.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
            #endif
        }
        .navigationTitle("Add Music Service")
        .searchable(text: $search, prompt: "Find a service")
    }
}

private struct MusicServiceInformation: View {
    let name: String
    let detail: String
    let url: URL
    var body: some View {
        List {
            Section {
                Text(name).font(.title2.bold())
                Text(detail).foregroundStyle(.secondary)
                #if os(tvOS)
                MusicAuthorizationCode(url: url, instruction: "Scan to open the service on your phone.")
                #else
                Link("Open \(name)", destination: url)
                #endif
            }
            Section {
                Text("Bluefin shows a service as connected only after its official account API verifies access.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }.navigationTitle(name)
    }
}

private struct SpotifyServiceView: View {
    @ObservedObject var model: MusicServicesModel
    @StateObject private var authentication = SpotifyNativeAuthentication()
    @State private var returnAddress = ""
    @State private var publicClientID = ""
    @State private var redirectURI = ""
    @State private var localProblem: String?
    @State private var disconnecting = false

    var body: some View {
        List {
            Section {
                SpotifyAttribution()
                if model.spotify.connected {
                    Label("Connected as \(model.spotify.displayName)", systemImage: "checkmark.circle")
                    Text("Choose your own or collaborative playlists to copy their song references to Apple Music.")
                        .foregroundStyle(.secondary)
                    Button("Disconnect Spotify", role: .destructive) { disconnecting = true }
                        .disabled(model.busy)
                } else if model.spotify.configuration != nil {
                    Text("Connect Spotify to read your playlists and Liked Songs. Spotify streaming stays in Spotify.")
                        .foregroundStyle(.secondary)
                    Button("Connect Spotify") { connect() }
                        .disabled(model.spotify.busy || model.busy)
                        .accessibilityIdentifier("spotifyConnect")
                } else {
                    Text("Spotify connection needs setup by the Bluefin instance owner.")
                        .foregroundStyle(.secondary)
                    Text("Playlist-file import is available now. Spotify needs a registered app and an approved account before it can connect.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
                if model.spotify.busy { ProgressView("Checking Spotify access") }
                if let problem = model.spotify.problem ?? localProblem { Text(problem).foregroundStyle(.secondary) }
            }
            if let url = model.spotify.authorizationURL {
                Section("Finish connecting") {
                    #if os(tvOS)
                    MusicAuthorizationCode(url: url, instruction: "Scan with your phone and approve Spotify. On the return page, choose Copy return address. Paste it here using the Apple TV keyboard on your phone.")
                    #else
                    Link("Continue in browser", destination: url)
                    Text("After approving Spotify, choose Copy return address on the return page and paste it here. A verified app return link finishes automatically.")
                        .font(.footnote).foregroundStyle(.secondary)
                    #endif
                    SecureField("Paste return address", text: $returnAddress)
                        .disableAutocorrection(true)
                        .accessibilityIdentifier("spotifyReturnAddress")
                    Button("Finish connection") {
                        let returned = returnAddress; returnAddress = ""
                        Task { await model.spotify.finishAuthorization(returned) }
                    }.disabled(returnAddress.isEmpty || model.spotify.busy)
                    Button("Cancel sign-in", role: .cancel) {
                        authentication.cancel()
                        returnAddress = ""
                        do { try model.spotify.cancelAuthorization() } catch { localProblem = error.localizedDescription }
                    }
                }
            }
            if model.spotify.connected {
                Section("Copy a playlist") {
                    if !model.appleConnected {
                        Button(model.appleConnecting ? "Connecting Apple Music…" : "Connect Apple Music") { model.connectApple() }
                            .disabled(model.busy || model.appleConnecting)
                        Text("Connect the destination before reviewing songs.").font(.footnote).foregroundStyle(.secondary)
                    }
                    Button { model.prepare(.likedSongs) } label: { Label("Liked Songs", systemImage: "heart") }
                        .disabled(model.busy)
                    ForEach(model.spotify.playlists) { playlist in
                        HStack {
                            Button { model.prepare(playlist) } label: {
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(playlist.title).foregroundStyle(.primary)
                                    if let count = playlist.count { Text("\(count) songs").font(.subheadline).foregroundStyle(.secondary) }
                                    if !playlist.readable { Text("Available in Spotify").font(.caption).foregroundStyle(.secondary) }
                                }.frame(maxWidth: .infinity, alignment: .leading)
                            }.disabled(!playlist.readable || model.busy)
                            #if !os(tvOS)
                            Link(destination: URL(string: "https://open.spotify.com/playlist/" + playlist.id)!) {
                                Image(systemName: "arrow.up.right").frame(minWidth: 44, minHeight: 44)
                            }.accessibilityLabel("Open \(playlist.title) in Spotify")
                            #endif
                        }
                    }
                    if model.spotify.hasMorePlaylists {
                        Button("More playlists") { Task { await model.spotify.loadPlaylists(append: true) } }
                            .disabled(model.spotify.busy)
                    }
                    Button("Refresh playlists") { Task { await model.spotify.loadPlaylists() } }.disabled(model.spotify.busy)
                }
            }
            if !model.spotify.connected {
                Section {
                    #if os(tvOS)
                    NavigationLink("Advanced setup") {
                        Form {
                            advancedSetupFields
                            if let localProblem {
                                Text(localProblem).foregroundStyle(.secondary)
                            }
                        }
                        .navigationTitle("Spotify setup")
                    }
                    #else
                    DisclosureGroup("Advanced setup") {
                        advancedSetupFields
                    }
                    #endif
                }
            }
            Section {
                Text("Disconnect removes Spotify credentials, cached results and Spotify transfer history from this device. Playlists already created in Apple Music remain there.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }
        .navigationTitle("Spotify")
        .confirmationDialog("Disconnect Spotify and remove its saved connection and transfer history?", isPresented: $disconnecting, titleVisibility: .visible) {
            Button("Disconnect Spotify", role: .destructive) { authentication.cancel(); model.disconnectSpotify() }
            Button("Cancel", role: .cancel) {}
        }
        .task(id: model.spotify.connected) {
            if model.spotify.connected && model.spotify.playlists.isEmpty { await model.spotify.loadPlaylists() }
        }
        .onAppear {
            if let configuration = model.spotify.configuration {
                publicClientID = configuration.clientID; redirectURI = configuration.redirectURI
            }
        }
    }

    @ViewBuilder
    private var advancedSetupFields: some View {
        Text("Use the public client ID and exact HTTPS return address registered for this Bluefin instance. Never enter a client secret.")
            .font(.footnote).foregroundStyle(.secondary)
        TextField("Public client ID", text: $publicClientID).disableAutocorrection(true)
        TextField("Registered HTTPS return address", text: $redirectURI).disableAutocorrection(true)
        Button("Save connection settings") {
            do {
                try model.spotify.configure(SpotifyClientConfiguration(
                    clientID: publicClientID.trimmingCharacters(in: .whitespacesAndNewlines),
                    redirectURI: redirectURI.trimmingCharacters(in: .whitespacesAndNewlines)))
                localProblem = nil
            } catch { localProblem = error.localizedDescription }
        }.disabled(model.spotify.busy)
    }

    private func connect() {
        do {
            let url = try model.spotify.beginAuthorization()
            localProblem = nil
            if let configuration = model.spotify.configuration {
                authentication.start(url: url, configuration: configuration) { returned in
                    Task { await model.spotify.finishAuthorization(returned.absoluteString) }
                }
            }
        } catch { localProblem = error.localizedDescription }
    }
}

private struct MusicTransferReviewView: View {
    @ObservedObject var model: MusicServicesModel
    var body: some View {
        List {
            Section {
                if model.previewProvider == "spotify" { SpotifyAttribution() }
                Text(model.previewName ?? "Playlist").font(.title2.bold())
                Text("\(model.selectedCount) selected · \(model.unresolvedCount) need review")
                    .foregroundStyle(.secondary)
                TextField("Apple Music playlist name", text: $model.destinationName)
                    .disabled(model.isSyncPreview || model.busy)
                if model.previewProvider == "spotify" {
                    Toggle("Check for additions automatically", isOn: $model.keepAdditions)
                        .disabled(model.busy)
                    Text("Checks run while Music Services is open. You review additions before they are copied.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
            }
            if model.busy { Section { ProgressView(model.progress) } }
            if let problem = model.problem { Section { Text(problem).foregroundStyle(.secondary) } }
            Section("Review song matches") {
                ForEach(model.rows) { row in
                    NavigationLink(destination: MusicMatchChoiceView(model: model, rowID: row.id)) {
                        VStack(alignment: .leading, spacing: 5) {
                            Text(row.source.title).font(.headline)
                            Text(row.source.artists.joined(separator: ", ")).font(.subheadline).foregroundStyle(.secondary)
                            if !row.included { Text(row.candidates.isEmpty ? "Unavailable in Apple Music · skipped" : "Skipped").font(.caption).foregroundStyle(.secondary) }
                            else if let choice = row.selected { Text("Apple Music: \(choice.title) · \(choice.artists.joined(separator: ", "))").font(.caption).foregroundStyle(.secondary) }
                            else { Text("Choose a match").font(.caption).foregroundStyle(BluefinStyle.accent) }
                        }.padding(.vertical, 4)
                    }.disabled(model.busy)
                }
            }
            Section {
                Button(model.isSyncPreview ? "Add \(model.selectedCount) songs" : "Copy once · \(model.selectedCount) songs") {
                    model.applyReviewed()
                }.disabled(!model.canApply).accessibilityIdentifier("musicServicesApply")
                Text("Unavailable songs stay skipped. Sync preserves the destination's existing songs, order and your edits.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }
        .navigationTitle("Review Playlist")
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button(model.busy ? "Cancel" : "Done") { model.cancelWork() } }
        }
        .interactiveDismissDisabled(model.busy)
    }
}

private struct MusicMatchChoiceView: View {
    @ObservedObject var model: MusicServicesModel
    let rowID: Int
    @Environment(\.dismiss) private var dismiss
    private var row: MusicTransferRow? { model.rows.first { $0.id == rowID } }
    var body: some View {
        List {
            if let row {
                Section("Original song") {
                    Text(row.source.title).font(.headline)
                    Text(row.source.artists.joined(separator: ", ")).foregroundStyle(.secondary)
                    if model.previewProvider == "spotify", SpotifyLibraryConnection.validID(row.source.id) {
                        SpotifyAttribution()
                        #if !os(tvOS)
                        Link("Open song in Spotify", destination: URL(string: "https://open.spotify.com/track/" + row.source.id)!)
                        #endif
                    }
                }
                Section("Apple Music matches") {
                    ForEach(row.candidates) { candidate in
                        Button {
                            model.choose(rowID: rowID, candidateID: candidate.id)
                            dismiss()
                        } label: {
                            HStack {
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(candidate.title).foregroundStyle(.primary)
                                    Text(candidate.artists.joined(separator: ", ")).font(.subheadline).foregroundStyle(.secondary)
                                    if let duration = candidate.durationMs {
                                        Text("\(duration / 60000):\(String(format: "%02d", duration / 1000 % 60))").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                                    }
                                }
                                Spacer()
                                if row.selectedID == candidate.id { Image(systemName: "checkmark").accessibilityLabel("Selected") }
                            }
                        }
                    }
                    if row.candidates.isEmpty { Text("No available Apple Music matches were found.").foregroundStyle(.secondary) }
                    Button("Skip this song") { model.choose(rowID: rowID, candidateID: nil); dismiss() }
                }
            }
        }.navigationTitle("Choose Match")
    }
}

private struct MusicTransferRecordView: View {
    @ObservedObject var model: MusicServicesModel
    let recordID: UUID
    @State private var forgetting = false
    @Environment(\.dismiss) private var dismiss
    private var record: MusicTransferRecord? { model.records.first { $0.id == recordID } }
    var body: some View {
        List {
            if let record {
                Section {
                    Text(record.destinationName).font(.title2.bold())
                    if record.sourceProvider == "spotify" {
                        SpotifyAttribution()
                        Text("Source: \(record.sourceName)").foregroundStyle(.secondary)
                        #if !os(tvOS)
                        if SpotifyLibraryConnection.validID(record.sourceID) {
                            Link("Open source in Spotify", destination: URL(string: "https://open.spotify.com/playlist/" + record.sourceID)!)
                        }
                        #endif
                    }
                    if let date = record.lastCompletedAt { Text("Last copied \(date.formatted(date: .abbreviated, time: .shortened))").font(.subheadline).foregroundStyle(.secondary) }
                    if let problem = record.lastProblem { Text(problem).foregroundStyle(.secondary) }
                }
                if record.pending != nil {
                    Section("Verify the previous result") {
                        Text("Bluefin stopped after an uncertain write. Check the result to avoid copying songs twice.")
                        Button("Check Apple Music result") { model.reconcile(recordID) }.disabled(model.busy)
                    }
                } else if record.sourceProvider == "spotify" {
                    Section {
                        Button("Sync additions with review") { model.sync(record) }.disabled(model.busy || !model.spotify.connected)
                        Toggle("Check for additions automatically", isOn: Binding(
                            get: { record.keepAdditions }, set: { model.setAutomatic(recordID, enabled: $0) }))
                            .disabled(model.busy)
                        Text("Bluefin checks while Music Services is open and asks you to review new matches. It preserves removals, ordering and your destination edits.")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                }
                Section {
                    Button("Remove transfer history", role: .destructive) { forgetting = true }.disabled(model.busy)
                }
            } else { Text("This transfer history was removed.") }
            if model.busy { ProgressView(model.progress) }
            if let problem = model.problem { Text(problem).foregroundStyle(.secondary) }
            if let completion = model.completion { Text(completion) }
        }
        .navigationTitle("Playlist Transfer")
        .confirmationDialog("Remove this transfer history? The Apple Music playlist stays in your library. A later new copy may duplicate songs.", isPresented: $forgetting, titleVisibility: .visible) {
            Button("Remove history", role: .destructive) { model.forget(recordID); dismiss() }
            Button("Cancel", role: .cancel) {}
        }
    }
}

private struct MusicPlaylistFileImporter: ViewModifier {
    @Binding var isPresented: Bool
    let completion: (Result<URL, Error>) -> Void
    @ViewBuilder func body(content: Content) -> some View {
        #if os(tvOS)
        content
        #else
        content.fileImporter(isPresented: $isPresented, allowedContentTypes: [.commaSeparatedText, .json], allowsMultipleSelection: false) { result in
            completion(result.flatMap { files in
                guard let file = files.first else { return .failure(MusicServicesFailure.message("Choose a playlist file.")) }
                return .success(file)
            })
        }
        #endif
    }
}

private struct MusicAuthorizationCode: View {
    let url: URL
    let instruction: String
    private var qr: CGImage? {
        let filter = CIFilter(name: "CIQRCodeGenerator", parameters: [
            "inputMessage": Data(url.absoluteString.utf8), "inputCorrectionLevel": "M"
        ])
        guard let output = filter?.outputImage else { return nil }
        return CIContext().createCGImage(output, from: output.extent)
    }
    var body: some View {
        VStack(spacing: 16) {
            if let qr {
                Image(decorative: qr, scale: 1).interpolation(.none).resizable().scaledToFit()
                    .frame(width: 240, height: 240).padding(20).background(.white)
                    .overlay(RoundedRectangle(cornerRadius: 20).stroke(BluefinStyle.accent, lineWidth: 3))
                    .accessibilityLabel("Spotify sign-in QR code")
            }
            Text(instruction).font(.subheadline)
            if let host = url.host { Text(host).font(.caption).foregroundStyle(.secondary) }
        }.padding(.vertical, 8)
    }
}

@MainActor private final class SpotifyNativeAuthentication: NSObject, ObservableObject {
    #if !os(tvOS)
    private var session: ASWebAuthenticationSession?
    #endif

    /// HTTPS automatic return is used only when the shipped app declares a verified associated-domain configuration.
    func start(url: URL, configuration: SpotifyClientConfiguration, completed: @escaping (URL) -> Void) {
        #if os(iOS) || os(visionOS)
        guard configuration.verifiedNativeCallback,
              let callback = URLComponents(string: configuration.redirectURI), let host = callback.host else { return }
        if #available(iOS 17.4, visionOS 1.1, *) {
            session?.cancel()
            let value = ASWebAuthenticationSession(url: url, callback: .https(host: host, path: callback.path)) { [weak self] returned, _ in
                Task { @MainActor in
                    self?.session = nil
                    if let returned { completed(returned) }
                }
            }
            value.presentationContextProvider = self
            value.prefersEphemeralWebBrowserSession = true
            session = value
            if !value.start() { session = nil }
        }
        #endif
    }
    func cancel() {
        #if !os(tvOS)
        session?.cancel(); session = nil
        #endif
    }
}

#if os(iOS) || os(visionOS)
extension SpotifyNativeAuthentication: ASWebAuthenticationPresentationContextProviding {
    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows).first(where: \.isKeyWindow) ?? UIWindow()
    }
}
#endif
