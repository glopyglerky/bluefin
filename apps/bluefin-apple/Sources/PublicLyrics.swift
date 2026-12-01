import SwiftUI
import Foundation

struct PublicLyricsRequest: Hashable, Sendable {
    let identity: String
    let title: String
    let artist: String
    let album: String?
    let durationSeconds: Double?

    init?(identity: String, title: String, artist: String?, album: String?, durationSeconds: Double?) {
        func clean(_ value: String?) -> String? {
            guard let value else { return nil }
            let text = value.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty, text.utf8.count <= 512,
                  !text.unicodeScalars.contains(where: CharacterSet.controlCharacters.contains) else { return nil }
            return text
        }
        guard !identity.isEmpty, let title = clean(title), let artist = clean(artist) else { return nil }
        if let durationSeconds, !durationSeconds.isFinite || !(1...3600).contains(durationSeconds) { return nil }
        self.identity = identity
        self.title = title
        self.artist = artist
        self.album = clean(album)
        self.durationSeconds = durationSeconds
    }
    init?(item: MediaItem) {
        self.init(identity: item.Id, title: item.title,
            artist: item.Artists?.first ?? item.AlbumArtist, album: item.Album,
            durationSeconds: item.RunTimeTicks.map { Double($0) / 10_000_000 })
    }
    var fields: [String: Any] {
        var track: [String: Any] = ["title": title, "artist": artist]
        if let album { track["album"] = album }
        if let durationSeconds { track["durationSeconds"] = durationSeconds }
        return ["track": track]
    }
}

struct PublicLyricsResponse: Decodable, Sendable {
    enum Status: String, Decodable, Sendable, Equatable { case available, notFound, instrumental, mismatch }
    let status: Status
    let provider: String
    let sourceUrl: String?
    let lyrics: BluefinLyrics?

    var sourceURL: URL? {
        guard provider == "LRCLIB", let sourceUrl, let url = URL(string: sourceUrl),
              url.scheme == "https", url.host == "lrclib.net", url.port == nil || url.port == 443,
              url.user == nil, url.password == nil, url.query == nil, url.fragment == nil,
              url.path.hasPrefix("/api/get/"), url.path.split(separator: "/").count == 3,
              let last = url.path.split(separator: "/").last,
              !last.isEmpty, last.utf8.allSatisfy({ (48...57).contains($0) }) else { return nil }
        return url
    }
}

@MainActor final class PublicLyricsModel: ObservableObject {
    typealias Loader = @Sendable (PublicLyricsRequest) async throws -> PublicLyricsResponse
    @Published private(set) var response: PublicLyricsResponse?
    @Published private(set) var loadedRequest: PublicLyricsRequest?
    @Published private(set) var loadedContext: UUID?
    @Published private(set) var loading = false
    @Published private(set) var failure: String?
    private var generation = UUID()

    func load(_ request: PublicLyricsRequest, context: UUID? = nil, using loader: Loader? = nil) async {
        let token = UUID()
        generation = token
        loadedRequest = request
        loadedContext = context
        response = nil
        failure = nil
        loading = true
        defer { if generation == token { loading = false } }
        do {
            let result: PublicLyricsResponse
            if let loader { result = try await loader(request) }
            else { result = try await RustBridge.call("publicLyrics", fields: request.fields) }
            try Task.checkCancellation()
            guard token == generation else { return }
            guard result.provider == "LRCLIB",
                  result.status != .available || (result.sourceURL != nil && result.lyrics?.Lyrics.isEmpty == false) else {
                throw BluefinError.message("Lyrics returned an invalid response.")
            }
            response = result
        } catch {
            if token == generation && !Task.isCancelled {
                failure = "Lyrics could not load. Try again shortly."
            }
        }
    }
    func cancel() {
        generation = UUID()
        loadedRequest = nil
        loadedContext = nil
        response = nil
        failure = nil
        loading = false
    }
}

/// Shared native lyrics pane for Apple Music and local/owned tracks. The caller
/// supplies the actual current player clock; this view never advances a clock.
struct PublicLyricsView: View {
    let request: PublicLyricsRequest?
    let context: UUID
    let position: () -> Double
    var onSeek: ((Double) -> Void)?
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @StateObject private var model = PublicLyricsModel()
    @State private var retry = UUID()
    @State private var following = true

    private struct Scope: Hashable {
        let request: PublicLyricsRequest?
        let context: UUID
        let retry: UUID
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let request {
                HStack {
                    Text("Lyrics").font(.title2.bold()).accessibilityAddTraits(.isHeader)
                    Spacer()
                    if model.loadedRequest == request, model.loadedContext == context,
                       let response = model.response, let url = response.sourceURL {
                        Link("LRCLIB", destination: url).font(.caption)
                    }
                }
                if model.loading || model.loadedRequest != request || model.loadedContext != context {
                    ProgressView("Loading lyrics").frame(maxWidth: .infinity, minHeight: 120)
                } else if let response = model.response, let lyrics = response.lyrics,
                          response.status == .available {
                    Text(lyrics.isSynced ? "Lyrics follow the playing track." : "Lyrics are available without timing for this recording.")
                        .font(.caption).foregroundStyle(.secondary)
                    lyricLines(lyrics).accessibilityIdentifier("public-lyrics-lines")
                    if lyrics.isSynced {
                        Button(following ? "Browse lyrics" : "Follow lyrics") { following.toggle() }
                    }
                } else {
                    Text(unavailableText).foregroundStyle(.secondary)
                    if model.failure != nil {
                        Button("Try lyrics again") { retry = UUID() }
                    }
                }
                Text("Lyrics matched to \(request.title) · \(request.artist).")
                    .font(.caption).foregroundStyle(.secondary)
            } else {
                Text("Lyrics need this song’s title and artist metadata.")
                    .foregroundStyle(.secondary)
            }
        }
        .task(id: Scope(request: request, context: context, retry: retry)) {
            following = true
            if let request { await model.load(request, context: context) } else { model.cancel() }
        }
        .onChange(of: scenePhase) { phase in
            if phase != .active { model.cancel() }
            else { retry = UUID() }
        }
        .onDisappear { model.cancel() }
    }
    private var unavailableText: String {
        if model.failure != nil { return "Lyrics could not load. Playback can continue." }
        switch model.response?.status {
        case .instrumental: return "This recording is marked as instrumental."
        case .mismatch: return "No matching lyrics were found for this recording."
        default: return "Lyrics aren’t available for this song."
        }
    }
    private func lyricLines(_ lyrics: BluefinLyrics) -> some View {
        TimelineView(.periodic(from: .now, by: 0.25)) { _ in
            let active = lyrics.activeIndex(at: position())
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 22) {
                        ForEach(Array(lyrics.Lyrics.enumerated()), id: \.offset) { index, line in
                            Group {
                                if let onSeek, let seconds = lyrics.seekSeconds(for: index), !line.Text.isEmpty {
                                    Button { onSeek(seconds) } label: { lineText(line, active: active == index, synced: lyrics.isSynced) }
                                        .buttonStyle(.plain).accessibilityHint("Play from this lyric")
                                } else { lineText(line, active: active == index, synced: lyrics.isSynced) }
                            }.id(index)
                        }
                    }.padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading)
                }
                #if !os(tvOS)
                .simultaneousGesture(DragGesture(minimumDistance: 12).onChanged { _ in following = false })
                #endif
                .onChange(of: active) { index in
                    guard following, let index else { return }
                    if reduceMotion { proxy.scrollTo(index, anchor: .center) }
                    else { withAnimation(.easeOut(duration: 0.25)) { proxy.scrollTo(index, anchor: .center) } }
                }
                .onChange(of: following) { enabled in
                    if enabled, let active { proxy.scrollTo(active, anchor: .center) }
                }
            }.frame(height: 380)
        }
    }
    private func lineText(_ line: BluefinLyrics.Line, active: Bool, synced: Bool) -> some View {
        Text(line.Text.isEmpty ? " " : line.Text)
            .font(.title2.weight(active || !synced ? .bold : .medium))
            .foregroundStyle(active || !synced ? BluefinStyle.text : BluefinStyle.text.opacity(0.55))
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}
