import SwiftUI
import UIKit
#if os(iOS)
import WebKit
#endif

/// The official YouTube player is a platform SDK boundary. Rust validates the
/// source identity and current server admission; no URL enters AVPlayer.
struct YouTubeVideoButton: View {
    let url: URL
    var title: String
    var canOpen: () -> Bool
    @State private var presented = false
    @State private var unavailable = false

    init(url: URL, title: String = "YouTube video", canOpen: @escaping () -> Bool = { true }) {
        self.url = url
        self.title = title
        self.canOpen = canOpen
    }

    static func supports(url: URL) -> Bool {
        let raw = url.absoluteString
        guard raw.count <= 2048, !raw.contains("\\"), !raw.contains("%"),
              raw.utf8.allSatisfy({ $0 > 32 && $0 < 127 }),
              let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
              parts.scheme == "https", parts.user == nil, parts.password == nil,
              parts.port == nil, parts.fragment == nil, let host = parts.host,
              ["youtube.com", "www.youtube.com", "m.youtube.com", "youtu.be"].contains(host) else { return false }
        let query = parts.queryItems ?? []
        guard Set(query.map(\.name)).count == query.count,
              !(query.contains { $0.name == "t" } && query.contains { $0.name == "start" }) else { return false }
        let id: String
        if host == "youtu.be" {
            guard !query.contains(where: { $0.name == "v" }) else { return false }
            let path = String(parts.path.dropFirst())
            id = path.hasSuffix("/") ? String(path.dropLast()) : path
        } else if parts.path == "/watch" {
            guard let value = query.first(where: { $0.name == "v" })?.value else { return false }
            id = value
        } else {
            guard !query.contains(where: { $0.name == "v" }) else { return false }
            let path = parts.path.split(separator: "/", omittingEmptySubsequences: false)
            guard path.count == 3 || (path.count == 4 && path[3].isEmpty),
                  path[0].isEmpty, ["shorts", "live", "embed"].contains(String(path[1])) else { return false }
            id = String(path[2])
        }
        return id.count == 11 && id.utf8.allSatisfy {
            (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || $0 == 45 || $0 == 95
        }
    }

    var body: some View {
        Group {
            #if os(iOS)
            Button {
                guard canOpen(), Self.supports(url: url) else { unavailable = true; return }
                presented = true
            } label: {
                Label("Play with YouTube", systemImage: "play.rectangle")
            }
            .sheet(isPresented: $presented) {
                YouTubeVideoSheet(url: url, title: title, canOpen: canOpen)
            }
            #else
            if Self.supports(url: url),
               let destination = ProviderDestination.validated(name: "YouTube", rawURL: url.absoluteString) {
                ProviderHandoffButton(destination: destination, label: "Open on YouTube",
                                      canOpen: { canOpen() && Self.supports(url: url) })
            } else {
                Button { unavailable = true } label: {
                    Label("Open on YouTube", systemImage: "arrow.up.forward.app")
                }
            }
            #endif
        }
        .alert("YouTube video unavailable", isPresented: $unavailable) {
            Button("OK", role: .cancel) {}
        } message: {
            Text("This link is no longer available here. Open the video in YouTube on a supported device.")
        }
    }
}

#if os(iOS)
private struct YouTubePreparation: Decodable, Sendable {
    let videoId: String
    let startSeconds: UInt32
    let watchUrl: URL
    let availability: String
    let canEmbed: Bool
    let madeForKids: Bool?
    let expiresAt: UInt64?
}

@MainActor private final class YouTubeVideoModel: ObservableObject {
    @Published var preparation: YouTubePreparation?
    @Published var status = "YouTube provides this video through its official player."
    @Published var busy = false
    private var work: Task<Void, Never>?
    private var generation = UUID()
    private(set) var claimingPlayback = false
    private var active = true
    weak var webView: WKWebView?

    func prepare(library: LibraryStore, url: URL, canOpen: @escaping () -> Bool) {
        guard !busy, active, canOpen() else { return }
        let owner = generation
        let account = TrailersAccount.identity(library.session)
        busy = true
        status = "Checking this video’s playback availability…"
        work = Task {
            defer { if generation == owner { busy = false; work = nil } }
            do {
                try Task.checkCancellation()
                guard generation == owner, active, canOpen(),
                      account == TrailersAccount.identity(library.session) else { throw CancellationError() }
                let value: YouTubePreparation = try await library.authenticated("youtubePrepare", fields: ["url": url.absoluteString])
                try Task.checkCancellation()
                guard generation == owner, active, canOpen(),
                      account == TrailersAccount.identity(library.session) else { return }
                guard value.canEmbed, value.madeForKids != nil,
                      let expires = value.expiresAt, Double(expires) > Date().timeIntervalSince1970 else {
                    switch value.availability {
                    case "notConfigured": status = "The in-app YouTube player is unavailable on this Bluefin server. Open this video on YouTube."
                    case "notEmbeddable": status = "This video’s owner does not allow embedded playback. Open it on YouTube."
                    case "notFound": status = "This video is unavailable or private. Open it on YouTube to check access."
                    default: status = "This video’s playback status could not be verified. Open it on YouTube."
                    }
                    return
                }
                claimingPlayback = true
                defer { claimingPlayback = false }
                try await library.withDeviceMusicPlayback {
                    try await library.deviceMusic.stopPlayback()?.value
                    try Task.checkCancellation()
                    guard self.generation == owner, self.active, canOpen(),
                          account == TrailersAccount.identity(library.session),
                          Double(expires) > Date().timeIntervalSince1970 else { throw CancellationError() }
                    NotificationCenter.default.post(name: Notification.Name("bluefin.externalPlaybackWillStart"),
                                                    object: nil, userInfo: ["provider": "youtube"])
                    self.status = "Loading YouTube’s player…"
                    self.preparation = value
                }
            } catch is CancellationError {
            } catch {
                if generation == owner { status = "This video’s playback status could not be verified. Open it on YouTube." }
            }
        }
    }

    func setActive(_ value: Bool) {
        active = value
        if !value {
            work?.cancel()
            webView?.evaluateJavaScript("window.bluefinPause?.()")
        }
        webView?.setAllMediaPlaybackSuspended(!value, completionHandler: nil)
    }

    func stop() {
        generation = UUID()
        work?.cancel(); work = nil; busy = false
        disposeWebView()
        preparation = nil
    }

    func disposeWebView(_ target: WKWebView? = nil) {
        guard let webView = target ?? self.webView else { return }
        webView.setAllMediaPlaybackSuspended(true, completionHandler: nil)
        webView.evaluateJavaScript("window.bluefinDispose?.()")
        webView.stopLoading()
        webView.configuration.userContentController.removeScriptMessageHandler(forName: "bluefinYouTube")
        webView.loadHTMLString("", baseURL: nil)
        if self.webView === webView { self.webView = nil }
    }

    func providerFailed(code: Int) {
        switch code {
        case 101, 150: status = "This video’s owner does not allow embedded playback. Open it on YouTube."
        case 100: status = "This video is unavailable or private. Open it on YouTube to check access."
        case 153: status = "YouTube could not verify this app’s player. Open this video on YouTube."
        default: status = "YouTube could not play this video here. Open it on YouTube."
        }
        disposeWebView()
        preparation = nil
    }
}

private struct YouTubeVideoSheet: View {
    let url: URL
    let title: String
    let canOpen: () -> Bool
    @EnvironmentObject private var library: LibraryStore
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var model = YouTubeVideoModel()
    @State private var privacyExpanded = false

    var body: some View {
        NavigationView {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    Text(title).font(.title2.bold())
                    if let preparation = model.preparation {
                        YouTubeOfficialPlayer(preparation: preparation, model: model)
                            .frame(minWidth: 200, maxWidth: .infinity, minHeight: 270, idealHeight: 300)
                            .accessibilityLabel("YouTube video player")
                    }
                    Text(model.status).foregroundStyle(.secondary)
                    if model.preparation == nil {
                        Text("Continue to accept YouTube’s Terms of Service and the Bluefin YouTube privacy notice below.")
                        Button("Agree and continue with YouTube") {
                            model.prepare(library: library, url: url, canOpen: canOpen)
                        }.buttonStyle(.borderedProminent).disabled(model.busy || !canOpen())
                    }
                    if model.busy { ProgressView() }
                    DisclosureGroup("Bluefin YouTube privacy notice", isExpanded: $privacyExpanded) {
                        VStack(alignment: .leading, spacing: 12) {
                            Text("Bluefin uses YouTube API Services. When you continue, your Bluefin server sends the video ID to Google to check playback eligibility and keeps only that video’s status in memory for up to five minutes. The server does not link that status cache to your account.")
                            Text("YouTube’s player connects directly to Google and may receive your IP address, app identity, device information and cookies under Google’s Privacy Policy. Bluefin does not collect YouTube playback events, add these videos to your watch history, store Google credentials, or download their media. This applies to every video, including videos marked Made for Kids. Close the player to stop playback.")
                            Link("YouTube Terms of Service", destination: URL(string: "https://www.youtube.com/t/terms")!)
                            Link("Google Privacy Policy", destination: URL(string: "https://policies.google.com/privacy")!)
                        }.padding(.top, 10)
                    }
                    Button("Open on YouTube") {
                        guard canOpen() else { model.stop(); return }
                        model.stop()
                        UIApplication.shared.open(url)
                        dismiss()
                    }.buttonStyle(.bordered)
                }.padding(20)
            }
            .navigationTitle("YouTube")
            .toolbar { ToolbarItem(placement: .cancellationAction) {
                Button("Close") { model.stop(); dismiss() }
            } }
        }
        .navigationViewStyle(.stack)
        .onAppear { model.setActive(scenePhase == .active) }
        .onChange(of: scenePhase) { model.setActive($0 == .active) }
        .onChange(of: TrailersAccount.identity(library.session)) { _ in model.stop(); dismiss() }
        .onReceive(NotificationCenter.default.publisher(for: Notification.Name("bluefin.externalPlaybackWillStart"))) { event in
            if event.userInfo?["provider"] as? String != "youtube", !model.claimingPlayback {
                model.stop(); dismiss()
            }
        }
        .onDisappear { model.stop() }
    }
}

private struct YouTubeOfficialPlayer: UIViewRepresentable {
    let preparation: YouTubePreparation
    @ObservedObject var model: YouTubeVideoModel

    func makeCoordinator() -> Coordinator { Coordinator(model: model) }

    func makeUIView(context: Context) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.allowsInlineMediaPlayback = true
        configuration.allowsPictureInPictureMediaPlayback = false
        configuration.mediaTypesRequiringUserActionForPlayback = .all
        configuration.userContentController.add(context.coordinator, name: "bluefinYouTube")
        let view = WKWebView(frame: .zero, configuration: configuration)
        view.navigationDelegate = context.coordinator
        view.uiDelegate = context.coordinator
        view.isOpaque = false
        view.scrollView.isScrollEnabled = false
        model.webView = view
        // The provider requires the installed app's real bundle ID, not the
        // media server, a fabricated web domain, or a credential-bearing URL.
        guard let identifier = Bundle.main.bundleIdentifier?.lowercased(),
              identifier.utf8.allSatisfy({ (97...122).contains($0) || (48...57).contains($0) || $0 == 45 || $0 == 46 }),
              let origin = URL(string: "https://" + identifier),
              preparation.videoId.count == 11,
              preparation.videoId.utf8.allSatisfy({ (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || $0 == 45 || $0 == 95 }),
              let expires = preparation.expiresAt, Double(expires) > Date().timeIntervalSince1970 else {
            DispatchQueue.main.async { model.providerFailed(code: 153) }
            return view
        }
        context.coordinator.origin = origin
        let html = """
        <!doctype html><html><head><meta name="viewport" content="width=device-width,initial-scale=1">
        <meta name="referrer" content="strict-origin-when-cross-origin">
        <style>html,body{margin:0;width:100%;height:100%;background:#000}iframe{display:block;width:100%;height:100%;min-width:200px;min-height:200px;border:0}</style></head><body>
        <iframe id="player" title="YouTube video" allow="encrypted-media; fullscreen" allowfullscreen
        referrerpolicy="strict-origin-when-cross-origin"
        src="https://www.youtube.com/embed/\(preparation.videoId)?enablejsapi=1&amp;origin=\(origin.absoluteString)&amp;playsinline=1&amp;controls=1&amp;autoplay=0&amp;start=\(preparation.startSeconds)"></iframe>
        <script>
        let player,ready=false,retired=false;
        const report=(kind,code)=>window.webkit.messageHandlers.bluefinYouTube.postMessage({kind,code});
        const deadline=setTimeout(()=>{if(!ready&&!retired)report('error',0)},15000);
        window.bluefinPause=()=>{try{player?.pauseVideo()}catch(_){}};
        window.bluefinDispose=()=>{retired=true;clearTimeout(deadline);try{player?.stopVideo();player?.destroy()}catch(_){}};
        window.onYouTubeIframeAPIReady=()=>{if(retired)return;player=new YT.Player('player',{events:{
          onReady:()=>{if(!retired){ready=true;clearTimeout(deadline);report('ready',0)}},
          onError:event=>{if(!retired)report('error',event.data)}
        }})};
        </script>
        <script src="https://www.youtube.com/iframe_api" referrerpolicy="strict-origin-when-cross-origin" onerror="report('error',0)"></script>
        </body></html>
        """
        view.loadHTMLString(html, baseURL: origin)
        return view
    }

    func updateUIView(_ uiView: WKWebView, context: Context) {}

    static func dismantleUIView(_ uiView: WKWebView, coordinator: Coordinator) {
        coordinator.model?.disposeWebView(uiView)
        uiView.navigationDelegate = nil
        uiView.uiDelegate = nil
    }

    final class Coordinator: NSObject, WKScriptMessageHandler, WKNavigationDelegate, WKUIDelegate {
        weak var model: YouTubeVideoModel?
        var origin: URL?
        init(model: YouTubeVideoModel) { self.model = model }

        func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
            guard let source = message.webView, source === model?.webView,
                  message.frameInfo.isMainFrame, let body = message.body as? [String: Any] else { return }
            if body["kind"] as? String == "ready" { model?.status = "Use YouTube’s controls to play." }
            else if body["kind"] as? String == "error" { model?.providerFailed(code: body["code"] as? Int ?? 0) }
        }

        func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
                     decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
            guard webView === model?.webView else { decisionHandler(.cancel); return }
            guard navigationAction.targetFrame?.isMainFrame != false else { decisionHandler(.allow); return }
            guard let url = navigationAction.request.url else { decisionHandler(.cancel); return }
            if url.scheme == "about" || url == origin { decisionHandler(.allow); return }
            if navigationAction.navigationType == .linkActivated, url.scheme == "https" {
                model?.setActive(false)
                UIApplication.shared.open(url)
            }
            decisionHandler(.cancel)
        }

        func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                     for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
            guard webView === model?.webView else { return nil }
            if navigationAction.navigationType == .linkActivated,
               let url = navigationAction.request.url, url.scheme == "https" {
                model?.setActive(false)
                UIApplication.shared.open(url)
            }
            return nil
        }
    }
}
#endif
