import SwiftUI
import UIKit
#if os(iOS)
import StoreKit
#endif

struct ProviderDestination: Identifiable, Sendable {
    let name: String
    let url: URL
    let storeID: String?
    var id: String { url.absoluteString }
    var storeURL: URL? { storeID.flatMap { URL(string: "https://apps.apple.com/app/id" + $0) } }

    // Official App Store listings checked November 28, 2026. A listing does not
    // assert that its app supports this device, region, or individual title.
    private static let stores = [
        "tv.apple.com": "1174078549", "music.apple.com": "1108187390",
        "open.spotify.com": "324684580", "play.spotify.com": "324684580", "spotify.com": "324684580",
        "tidal.com": "913943275", "listen.tidal.com": "913943275",
        "music.amazon.com": "510855668", "open.qobuz.com": "946429340", "play.qobuz.com": "946429340",
        "www.qobuz.com": "946429340", "qobuz.com": "946429340",
        "www.deezer.com": "292738169", "deezer.com": "292738169",
        "soundcloud.com": "336353151", "www.soundcloud.com": "336353151", "music.youtube.com": "1017492454",
        "youtube.com": "544007664", "www.youtube.com": "544007664",
        "m.youtube.com": "544007664", "youtu.be": "544007664",
        "music.amazon.co.uk": "510855668", "music.amazon.de": "510855668", "music.amazon.fr": "510855668",
        "music.amazon.it": "510855668", "music.amazon.es": "510855668", "music.amazon.co.jp": "510855668",
        "music.amazon.com.au": "510855668", "music.amazon.ca": "510855668", "music.amazon.in": "510855668",
        "music.amazon.com.br": "510855668", "music.amazon.com.mx": "510855668",
        "www.netflix.com": "363590051", "www.disneyplus.com": "1446075923",
        "www.hbomax.com": "1666653815", "play.hbomax.com": "1666653815",
        "www.max.com": "1666653815", "play.max.com": "1666653815",
        "www.espn.com": "317469184", "www.peacocktv.com": "1508186374",
        "www.paramountplus.com": "530168168", "www.fubo.tv": "905401434",
        "tv.youtube.com": "1193350206", "www.hulu.com": "376510438",
        "www.amazon.com": "545519333", "www.primevideo.com": "545519333",
    ]
    private static let hosts: Set<String> = Set(stores.keys).union([
        "www.fox.com", "www.sling.com", "www.dazn.com", "www.nfl.com",
        "www.nba.com", "www.mlb.com", "www.nhl.com", "www.bigtenplus.com",
        "www.flosports.tv", "f1tv.formula1.com", "www.tennistv.com",
    ])

    static func validated(name: String, rawURL: String) -> Self? {
        let title = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard rawURL.count <= 2048, !rawURL.contains("\\"),
              !title.isEmpty, title.count <= 128,
              !title.unicodeScalars.contains(where: CharacterSet.controlCharacters.contains),
              let parts = URLComponents(string: rawURL),
              parts.scheme?.lowercased() == "https", let host = parts.host?.lowercased(),
              hosts.contains(host), parts.user == nil, parts.password == nil,
              parts.port == nil, parts.fragment == nil, let url = parts.url else { return nil }
        if host == "www.amazon.com" && !parts.path.hasPrefix("/gp/video/") { return nil }
        if let query = parts.queryItems {
            // Preserve the exact track in an Apple album link. Only documented
            // item selectors are accepted, never arbitrary credential parameters.
            if host == "music.apple.com" {
                guard query.count == 1, query[0].name == "i",
                      let value = query[0].value, !value.isEmpty,
                      value.utf8.allSatisfy({ $0 >= 48 && $0 <= 57 }) else { return nil }
            } else if host == "music.youtube.com" {
                guard ["/watch", "/playlist"].contains(parts.path), !query.isEmpty, query.count <= 2,
                      query.contains(where: { $0.name == (parts.path == "/watch" ? "v" : "list") }),
                      parts.path != "/playlist" || query.count == 1,
                      Set(query.map(\.name)).count == query.count,
                      query.allSatisfy({ item in
                          ["v", "list"].contains(item.name) && item.value.map {
                              !$0.isEmpty && $0.count <= 128 &&
                              $0.utf8.allSatisfy { (48...57).contains($0) || (65...90).contains($0) ||
                                  (97...122).contains($0) || $0 == 45 || $0 == 95 }
                          } == true
                      }) else { return nil }
            } else if ["youtube.com", "www.youtube.com", "m.youtube.com", "youtu.be"].contains(host) {
                // Keep ordinary video selectors and share-link context intact.
                // Credential parameters and ambiguous duplicate selectors fail closed.
                guard !query.isEmpty, query.count <= 7,
                      Set(query.map(\.name)).count == query.count,
                      !(query.contains { $0.name == "t" } && query.contains { $0.name == "start" }),
                      query.allSatisfy({ item in
                          ["v", "t", "start", "list", "index", "si", "feature"].contains(item.name) &&
                          item.value.map {
                              !$0.isEmpty && $0.count <= 128 &&
                              $0.utf8.allSatisfy { (48...57).contains($0) || (65...90).contains($0) ||
                                  (97...122).contains($0) || $0 == 45 || $0 == 95 }
                          } == true
                      }) else { return nil }
            } else { return nil }
        }
        return Self(name: title, url: url, storeID: stores[host])
    }

    static let music: [Self] = [
        ("Apple Music", "https://music.apple.com/"),
        ("Spotify", "https://open.spotify.com/"),
        ("TIDAL", "https://listen.tidal.com/"),
        ("Amazon Music", "https://music.amazon.com/"),
        ("Qobuz", "https://open.qobuz.com/"),
        ("Deezer", "https://www.deezer.com/"),
        ("SoundCloud", "https://soundcloud.com/"),
        ("YouTube Music", "https://music.youtube.com/"),
    ].compactMap { validated(name: $0.0, rawURL: $0.1) }
    static let video: [Self] = [
        ("Apple TV", "https://tv.apple.com/"),
        ("Netflix", "https://www.netflix.com/"),
        ("Disney+", "https://www.disneyplus.com/"),
        ("Hulu", "https://www.hulu.com/"),
        ("Paramount+", "https://www.paramountplus.com/"),
        ("Peacock", "https://www.peacocktv.com/"),
        ("HBO Max", "https://www.hbomax.com/"),
        ("Prime Video", "https://www.primevideo.com/"),
    ].compactMap { validated(name: $0.0, rawURL: $0.1) }
    static let sports: [Self] = [
        ("ESPN", "https://www.espn.com/watch/"),
        ("YouTube TV", "https://tv.youtube.com/"),
        ("Fubo", "https://www.fubo.tv/"),
    ].compactMap { validated(name: $0.0, rawURL: $0.1) }
    static let common: [Self] = music + video + sports
}

/// A successful URL handoff is only an opened app, never a subscription or
/// playback observation. Each attempt is explicit and late results are fenced.
@MainActor final class ProviderHandoffModel: ObservableObject {
    enum Phase: Equatable {
        case idle, openingApp, openedApp, needsFallback
        case openingWebsite, openedWebsite, websiteUnavailable
    }
    typealias Opener = @MainActor (URL, Bool) async -> Bool
    @Published private(set) var phase: Phase = .idle
    @Published private(set) var needsFallback = false
    private let opener: Opener
    private var generation = UUID()
    private var work: Task<Void, Never>?

    init(opener: Opener? = nil) { self.opener = opener ?? Self.openOnDevice }
    var busy: Bool { phase == .openingApp || phase == .openingWebsite }
    @discardableResult
    func openApp(_ destination: ProviderDestination,
                 canOpen: @escaping @MainActor () -> Bool = { true }) -> Task<Void, Never> {
        begin(destination, appOnly: true, canOpen: canOpen)
    }
    @discardableResult
    func openWebsite(_ destination: ProviderDestination,
                     canOpen: @escaping @MainActor () -> Bool = { true }) -> Task<Void, Never> {
        begin(destination, appOnly: false, canOpen: canOpen)
    }
    private func begin(_ destination: ProviderDestination, appOnly: Bool,
                       canOpen: @escaping @MainActor () -> Bool) -> Task<Void, Never> {
        work?.cancel()
        let request = UUID()
        generation = request
        phase = appOnly ? .openingApp : .openingWebsite
        let task = Task { [weak self] in
            guard let self, self.generation == request, !Task.isCancelled else { return }
            guard canOpen() else { self.cancel(); return }
            let opened = await self.opener(destination.url, appOnly)
            guard self.generation == request, !Task.isCancelled else { return }
            self.phase = appOnly ? (opened ? .openedApp : .needsFallback)
                : (opened ? .openedWebsite : .websiteUnavailable)
            self.needsFallback = !opened
            self.work = nil
        }
        work = task
        return task
    }
    func cancel() {
        generation = UUID()
        work?.cancel(); work = nil
        phase = .idle; needsFallback = false
    }

    private static func openOnDevice(_ url: URL, appOnly: Bool) async -> Bool {
        await withCheckedContinuation { continuation in
            UIApplication.shared.open(url, options: appOnly ? [.universalLinksOnly: true] : [:]) {
                continuation.resume(returning: $0)
            }
        }
    }
}

@MainActor struct ProviderHandoffButton: View {
    let destination: ProviderDestination
    var label: String? = nil
    var canOpen: @MainActor () -> Bool = { true }
    @StateObject private var handoff = ProviderHandoffModel()
    private var fallback: Binding<Bool> {
        Binding(get: { handoff.needsFallback }, set: { if !$0 { handoff.cancel() } })
    }
    var body: some View {
        Button { openApp() } label: {
            Label(handoff.busy ? "Opening \(destination.name)" : label ?? "Open \(destination.name)",
                  systemImage: "arrow.up.forward.app")
        }
        .disabled(handoff.busy)
        .accessibilityHint("Opens the provider app, with its website and App Store as alternatives.")
        #if os(iOS)
        .sheet(isPresented: fallback) {
            ProviderFallbackSheet(destination: destination, handoff: handoff, canOpen: canOpen)
        }
        #else
        .confirmationDialog("Open \(destination.name)", isPresented: fallback, titleVisibility: .visible) {
            Button("Try the app again") { openApp() }
            Button("Open website") { openWebsite() }
            if let store = destination.storeURL {
                Button("View app in App Store") { UIApplication.shared.open(store) }
            }
            Button("Cancel", role: .cancel) { handoff.cancel() }
        } message: {
            Text(handoff.phase == .websiteUnavailable
                 ? "The website could not open. You can try again."
                 : "The app did not open this link. You can use its website or visit the App Store.")
        }
        #endif
        .onDisappear { handoff.cancel() }
    }
    private func openApp() {
        guard canOpen() else { handoff.cancel(); return }
        handoff.openApp(destination, canOpen: canOpen)
    }
    private func openWebsite() {
        guard canOpen() else { handoff.cancel(); return }
        handoff.openWebsite(destination, canOpen: canOpen)
    }
}

#if os(iOS)
@MainActor private struct ProviderFallbackSheet: View {
    let destination: ProviderDestination
    @ObservedObject var handoff: ProviderHandoffModel
    let canOpen: @MainActor () -> Bool
    @State private var storeUnavailable = false
    var body: some View {
        NavigationView {
            VStack(spacing: 16) {
                Text("The app did not open this link.").foregroundStyle(.secondary)
                HStack {
                    Button("Try the app again") {
                        guard canOpen() else { handoff.cancel(); return }
                        handoff.openApp(destination, canOpen: canOpen)
                    }
                    Button("Open website") {
                        guard canOpen() else { handoff.cancel(); return }
                        handoff.openWebsite(destination, canOpen: canOpen)
                    }
                }.disabled(handoff.busy)
                if handoff.phase == .websiteUnavailable {
                    Text("The website could not open. Please try again.").foregroundStyle(.secondary)
                }
                if let storeID = destination.storeID, !storeUnavailable {
                    NativeStoreProduct(productID: storeID,
                        onFailure: { storeUnavailable = true },
                        onFinish: { handoff.cancel() })
                } else {
                    Text(destination.storeID == nil
                         ? "Use the provider website to continue."
                         : "The App Store listing could not load on this device.")
                        .foregroundStyle(.secondary)
                    if let storeURL = destination.storeURL {
                        Button("Open App Store") { UIApplication.shared.open(storeURL) }
                    }
                    Spacer()
                }
            }
            .padding()
            .navigationTitle(destination.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) {
                Button("Done") { handoff.cancel() }
            } }
        }
    }
}
#endif

struct ConnectedAppsView: View {
    var body: some View {
        List {
            Section("Music") {
                ForEach(ProviderDestination.music) { ProviderHandoffButton(destination: $0) }
            }
            Section("Movies and TV") {
                ForEach(ProviderDestination.video) { ProviderHandoffButton(destination: $0) }
            }
            Section {
                ForEach(ProviderDestination.sports) { ProviderHandoffButton(destination: $0) }
            } header: {
                Text("Live TV and sports")
            } footer: {
                Text("Open a provider to sign in and check access. Account connections supported inside Bluefin are managed separately.")
            }
            Section { NavigationLink("Libraries and rights", destination: AuthorizedUseView()) }
        }.navigationTitle("Streaming apps")
    }
}
