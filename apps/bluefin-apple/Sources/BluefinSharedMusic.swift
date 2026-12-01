import AVFoundation
import SwiftUI
import UIKit
import UniformTypeIdentifiers

struct BluefinMusicGrant: Codable, Sendable {
    let address: MeshJSON
    let grantID: [UInt8]

    enum CodingKeys: String, CodingKey {
        case address
        case grantID = "grant_id"
    }

    func matches(_ peer: BluefinDevicePeer) -> Bool {
        address["endpoint_id"] == .array(peer.endpointID.map { .integer(Int64($0)) })
            && address["server_certificate_sha256"] == .array(peer.certificateSHA256.map { .integer(Int64($0)) })
            && address["service"].string == "bluefin/peer-media/1"
    }
}

struct BluefinMusicOffer: Codable, Sendable {
    let share: BluefinMusicGrant
    let item: DeviceMusicTrack

    private static let prefix = "BFM1-"
    private static let maximumCodeLength = 8192

    func code() throws -> String {
        try validate()
        let value = Self.prefix + (try JSONEncoder().encode(self)).base64EncodedString()
        guard value.utf8.count <= Self.maximumCodeLength else { throw Self.invalid }
        return value
    }

    static func decode(_ text: String) throws -> Self {
        guard text.utf8.count <= maximumCodeLength else { throw invalid }
        let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard value.hasPrefix(prefix), let bytes = Data(base64Encoded: String(value.dropFirst(prefix.count))),
              let offer = try? JSONDecoder().decode(Self.self, from: bytes) else { throw invalid }
        try offer.validate()
        return offer
    }

    private func validate() throws {
        guard share.grantID.count == 32, share.grantID.contains(where: { $0 != 0 }),
              item.byteLength > 0, item.byteLength <= 2 * 1024 * 1024 * 1024,
              item.id.utf8.count == 64,
              item.id.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }),
              !item.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, item.title.utf8.count <= 512,
              item.title.unicodeScalars.allSatisfy({ !CharacterSet.controlCharacters.contains($0) }),
              ["mp3", "aac", "m4a", "flac", "wav", "aiff"].contains(item.format),
              item.source == "user_file_import" else { throw Self.invalid }
    }

    private static var invalid: BluefinError { .message("Enter a valid Bluefin shared song code.") }
}

struct BluefinMusicShare {
    let offer: BluefinMusicOffer
    let recipient: BluefinDevicePeer
    let code: String
    let expiresAt: Date
    var isCurrent: Bool { expiresAt > .now }
}

struct BluefinMusicReader: Decodable, Sendable {
    let handle: String
}

/// AVFoundation supplies native range requests on the main queue. Rust checks
/// the authenticated grant and serves only the requested track bytes.
@MainActor final class BluefinSharedMusicStream: NSObject, @preconcurrency AVAssetResourceLoaderDelegate {
    private struct Chunk: Decodable, Sendable { let bytes: Data }
    let handle: String
    private let length: Int64
    private let contentType: String
    private var loading: [ObjectIdentifier: Task<Void, Never>] = [:]
    private var closed = false

    init(handle: String, track: DeviceMusicTrack) throws {
        guard let type = UTType(filenameExtension: track.format), type.conforms(to: .audio) else {
            throw BluefinError.message("This device does not support the shared audio format.")
        }
        self.handle = handle
        self.length = Int64(track.byteLength)
        self.contentType = type.identifier
    }

    func makeAsset(format: String) throws -> AVURLAsset {
        guard let url = URL(string: "bluefin-shared-audio://track/stream.\(format)") else { throw Self.ended }
        let asset = AVURLAsset(url: url)
        asset.resourceLoader.setDelegate(self, queue: .main)
        return asset
    }

    func resourceLoader(_ resourceLoader: AVAssetResourceLoader,
                        shouldWaitForLoadingOfRequestedResource request: AVAssetResourceLoadingRequest) -> Bool {
        guard !closed else { return false }
        let id = ObjectIdentifier(request)
        guard loading[id] == nil, loading.count < 6 else { return false }
        loading[id] = Task {
            defer { loading[id] = nil }
            do {
                if let info = request.contentInformationRequest {
                    info.contentType = contentType
                    info.contentLength = length
                    info.isByteRangeAccessSupported = true
                }
                if let data = request.dataRequest { try await load(data) }
                try Task.checkCancellation()
                request.finishLoading()
            } catch is CancellationError {
                if closed && !request.isCancelled { request.finishLoading(with: Self.ended) }
            } catch {
                if !request.isCancelled { request.finishLoading(with: error) }
            }
        }
        return true
    }

    func resourceLoader(_ resourceLoader: AVAssetResourceLoader, didCancel request: AVAssetResourceLoadingRequest) {
        loading[ObjectIdentifier(request)]?.cancel()
    }

    func close() async throws {
        if !closed {
            closed = true
            for task in loading.values { task.cancel() }
        }
        try await BluefinDeviceLinks.shared.closeSharedMusic(handle)
    }

    private func load(_ request: AVAssetResourceLoadingDataRequest) async throws {
        let offset = request.requestedOffset
        guard offset >= 0, offset <= length, request.requestedLength >= 0 else { throw Self.ended }
        let requested = min(length - offset, Int64(request.requestedLength))
        let end = request.requestsAllDataToEndOfResource ? length : offset + requested
        var next = max(offset, request.currentOffset)
        while next < end {
            try Task.checkCancellation()
            let count = Int(min(end - next, 60 * 1024))
            let value: Chunk = try await RustBridge.call("peerMediaRead",
                fields: ["handle": handle, "offset": next, "count": count])
            try Task.checkCancellation()
            guard !value.bytes.isEmpty, value.bytes.count <= count else { throw Self.ended }
            request.respond(with: value.bytes)
            next += Int64(value.bytes.count)
        }
    }

    private static var ended: BluefinError { .message("This shared song is no longer available.") }
}

#if !os(tvOS)
struct BluefinShareMusicView: View {
    let peer: BluefinDevicePeer
    @ObservedObject var library: DeviceMusicLibrary
    @ObservedObject private var links = BluefinDeviceLinks.shared
    @State private var query = ""
    @State private var candidate: DeviceMusicTrack?
    @State private var issue: String?
    @State private var copied = false

    var body: some View {
        List {
            if let active = links.musicShare, active.recipient == peer {
                Section("Sharing with Bluefin \(peer.id.prefix(8).uppercased())") {
                    Text(active.offer.item.title)
                    if active.isCurrent {
                        Text("Available until \(active.expiresAt.formatted(date: .omitted, time: .shortened)).")
                            .foregroundStyle(.secondary)
                        Button(copied ? "Copied" : "Copy song code") {
                            UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: active.code]],
                                options: [.localOnly: true, .expirationDate: active.expiresAt])
                            copied = true
                        }.accessibilityIdentifier("bluefinCopySharedSong")
                        if #available(iOS 16, *) {
                            ShareLink(item: active.code, subject: Text("Bluefin shared song")) {
                                Label("Send song code", systemImage: "square.and.arrow.up")
                            }
                        }
                    }
                    Button("Stop sharing") { change { try await links.stopSharingMusic() } }
                        .disabled(links.sharingMusic)
                }
            } else if links.musicShare?.isCurrent == true {
                Text("Stop the current track share before starting another.")
            } else {
                Section("Choose a song") {
                    if library.catalog?.items.isEmpty != false && !library.busy {
                        Text("Import an audio file to share it with this device.").foregroundStyle(.secondary)
                    }
                    ForEach(library.catalog?.items.filter {
                        query.isEmpty || $0.title.localizedCaseInsensitiveContains(query)
                    } ?? []) { track in
                        Button { candidate = track } label: {
                            Label(track.title, systemImage: "music.note")
                        }.disabled(links.sharingMusic || library.busy)
                    }
                }
            }
            if links.sharingMusic { ProgressView("Updating share") }
            if let issue { Text(issue).foregroundStyle(.secondary) }
        }
        .bluefinScreenSurface()
        .navigationTitle("Share a song")
        .searchable(text: $query)
        .task { if library.catalog == nil { library.refresh() } }
        .confirmationDialog("Share this song?", isPresented: Binding(
            get: { candidate != nil }, set: { if !$0 { candidate = nil } }
        ), presenting: candidate) { track in
            Button("Share for 10 minutes") {
                change { try await links.shareMusic(track, to: peer, from: library) }
            }
        } message: { track in
            Text("Share \(track.title) with Bluefin \(peer.id.prefix(8).uppercased()).")
        }
    }

    private func change(_ operation: @escaping @MainActor () async throws -> Void) {
        issue = nil
        copied = false
        Task {
            do { try await operation() }
            catch { issue = error.localizedDescription }
        }
    }
}
#endif

struct BluefinReceiveMusicView: View {
    @EnvironmentObject private var store: LibraryStore
    @ObservedObject var library: DeviceMusicLibrary
    @State private var code = ""
    @State private var offer: BluefinMusicOffer?
    @State private var issue: String?
    @State private var work: Task<Void, Never>?

    var body: some View {
        Form {
            if let playback = library.player, playback.isSharedSong {
                Section {
                    Text(playback.item.title)
                    SharedSongControls(playback: playback)
                    Button("Stop") { library.stopPlayback(playback) }
                        .onReceive(playback.$failure) { failure in
                            guard let failure, library.player?.id == playback.id else { return }
                            issue = failure
                            library.stopPlayback(playback)
                        }
                }
            } else if let offer {
                Section {
                    Text(offer.item.title)
                    Button("Play shared song") { play(offer) }.disabled(work != nil || library.busy)
                    Button("Use another code") { self.offer = nil; issue = nil }.disabled(work != nil)
                }
            } else {
                Section {
                    TextField("Song code", text: $code)
                        .bluefinAddressInput()
                        .accessibilityIdentifier("bluefinSharedSongCode")
                    #if !os(tvOS)
                    Button("Paste song code") {
                        if let pasted = UIPasteboard.general.string { code = pasted; openCode() }
                    }
                    #endif
                    Button("Continue", action: openCode).disabled(code.isEmpty)
                }
            }
            if work != nil { ProgressView("Opening shared song") }
            if let issue { Text(issue).foregroundStyle(.secondary) }
        }
        .bluefinScreenSurface()
        .navigationTitle("Open shared song")
        .onDisappear {
            work?.cancel()
            code = ""
        }
    }

    private func openCode() {
        issue = nil
        do { offer = try BluefinMusicOffer.decode(code); code = "" }
        catch { issue = error.localizedDescription }
    }

    private func play(_ offer: BluefinMusicOffer) {
        work = Task {
            issue = nil
            defer { work = nil }
            do {
                try await library.playShared(offer, store: store)
            } catch is CancellationError {} catch {
                issue = error.localizedDescription
            }
        }
    }
}

struct SharedSongControls: View {
    @ObservedObject var playback: PlaybackController
    #if !os(tvOS)
    @State private var scrubPosition: Double?
    #endif

    private var elapsed: Double { playback.positionSeconds }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let duration = playback.sharedSongDuration {
                timeline(duration: duration)
                HStack {
                    #if os(tvOS)
                    Text(musicTime(elapsed))
                    #else
                    Text(musicTime(scrubPosition ?? elapsed))
                    #endif
                    Spacer()
                    Text(musicTime(duration))
                }
                .font(.caption.monospacedDigit())
                .foregroundStyle(.secondary)
                .accessibilityIdentifier("bluefinSharedSongTiming")
            }
            HStack {
                #if os(tvOS)
                Button { playback.seek(seconds: max(0, elapsed - 15)) } label: {
                    Label("Back 15 seconds", systemImage: "gobackward.15")
                }.disabled(playback.sharedSongDuration == nil)
                #endif
                Button(playback.isPlaying ? "Pause" : "Play") { playback.toggle() }
                #if os(tvOS)
                Button { playback.seek(seconds: elapsed + 15) } label: {
                    Label("Forward 15 seconds", systemImage: "goforward.15")
                }.disabled(playback.sharedSongDuration == nil)
                #elseif os(iOS)
                Spacer()
                MusicRoutePicker().frame(width: 44, height: 44)
                #endif
            }
            #if os(iOS)
            MusicVolumeControl().frame(height: 40)
            #endif
        }
    }

    @ViewBuilder private func timeline(duration: Double) -> some View {
        #if os(tvOS)
        ProgressView(value: min(elapsed, duration), total: duration)
            .accessibilityLabel("Playback position")
        #else
        Slider(value: Binding(get: { min(scrubPosition ?? elapsed, duration) }, set: { value in
            if scrubPosition != nil { scrubPosition = value }
            else { playback.seek(seconds: value) }
        }), in: 0...duration, onEditingChanged: { editing in
            if editing {
                scrubPosition = min(elapsed, duration)
            } else if let scrubPosition {
                self.scrubPosition = nil
                playback.seek(seconds: scrubPosition)
            }
        })
        .accessibilityLabel("Playback position")
        #endif
    }
}
