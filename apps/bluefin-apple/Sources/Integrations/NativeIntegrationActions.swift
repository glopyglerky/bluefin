import SwiftUI
import UIKit
#if os(iOS)
import StoreKit
#endif

/// Only explicit server metadata is accepted. ProviderIds are deliberately never converted to URLs.
struct NativeProviderLink: Identifiable, Hashable {
    let url: URL
    var id: String { url.absoluteString }
    var title: String { url.host == "music.apple.com" ? "Apple Music" : url.host == "tv.apple.com" ? "Apple TV" : "Spotify" }
    var storeID: String { url.host == "music.apple.com" ? "1108187390" : url.host == "tv.apple.com" ? "1174078549" : "324684580" }

    static func validated(_ raw: String) -> NativeProviderLink? {
        guard ProviderDestination.validated(name: "Provider", rawURL: raw) != nil,
              raw.count <= 2048, let parts = URLComponents(string: raw),
              parts.scheme == "https", parts.user == nil, parts.password == nil,
              parts.port == nil, parts.fragment == nil,
              let host = parts.host, ["open.spotify.com", "music.apple.com", "tv.apple.com"].contains(host),
              let url = parts.url else { return nil }
        let path = parts.path.split(separator: "/")
        if host == "open.spotify.com" {
            guard parts.query == nil, path.count == 2, ["track", "album", "artist", "playlist", "episode", "show"].contains(String(path[0])),
                  path[1].count == 22, path[1].allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber) }) else { return nil }
        } else if host == "music.apple.com" {
            guard path.count == 4, path[0].count == 2, ["album", "song", "artist", "playlist"].contains(String(path[1])),
                  path[3].allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "." || $0 == "-") }) else { return nil }
            // Apple's catalog song links can use an album URL with an i= song identifier.
            guard (parts.queryItems ?? []).allSatisfy({ $0.name == "i" && !($0.value ?? "").isEmpty && ($0.value ?? "").allSatisfy(\.isNumber) }) else { return nil }
        } else {
            guard parts.query == nil, path.count == 4, path[0].count == 2,
                  ["movie", "show", "episode", "season"].contains(String(path[1])), path[3].hasPrefix("umc."),
                  path[3].allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == ".") }) else { return nil }
        }
        return .init(url: url)
    }

    static func links(for item: MediaItem) -> [NativeProviderLink] {
        Array(Set((item.ExternalUrls ?? []).compactMap { $0.Url.flatMap(validated) })).sorted { $0.id < $1.id }.prefix(8).map { $0 }
    }
}

@MainActor struct NativeIntegrationActions: View {
    let item: MediaItem
    @EnvironmentObject private var store: LibraryStore
    @State private var share = false
    @State private var message: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            #if os(iOS)
            Button { share = true } label: { Label("Share title", systemImage: "square.and.arrow.up") }
                .sheet(isPresented: $share) { NativeShareSheet(values: [item.title]) }
            #endif
            ForEach(NativeProviderLink.links(for: item)) { link in
                ProviderHandoffButton(destination: ProviderDestination(
                    name: link.title, url: link.url, storeID: link.storeID),
                    label: "Open on \(link.title)")
                #if os(tvOS)
                .buttonStyle(.plain)
                #endif
            }
            NativeWatchTogetherButton(item: item)
            #if BLUEFIN_SHAREPLAY
            if store.session != nil && !store.preview {
                Button {
                    Task { do { try await NativeIntegrations.shared.startSharing(item) } catch { message = error.localizedDescription } }
                } label: { integrationLabel("SharePlay", symbol: "shareplay") }
                #if os(tvOS)
                .buttonStyle(.plain)
                #endif
            }
            #endif
        }
        .alert("Native integration", isPresented: Binding(get: { message != nil }, set: { if !$0 { message = nil } })) {
            Button("OK") { message = nil }
        } message: { Text(message ?? "") }
    }

    @ViewBuilder
    private func integrationLabel(_ title: String, symbol: String) -> some View {
        #if os(tvOS)
        TVDetailAction(title: title, symbol: symbol)
        #else
        Text(title)
        #endif
    }
}

#if os(iOS)
private struct NativeShareSheet: UIViewControllerRepresentable {
    let values: [Any]
    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: values, applicationActivities: nil)
    }
    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}

@MainActor struct NativeStoreProduct: UIViewControllerRepresentable {
    let productID: String
    var onFailure: @MainActor () -> Void = {}
    var onFinish: @MainActor () -> Void = {}
    func makeCoordinator() -> Coordinator { Coordinator(onFinish: onFinish) }
    func makeUIViewController(context: Context) -> SKStoreProductViewController {
        let controller = SKStoreProductViewController()
        controller.delegate = context.coordinator
        controller.loadProduct(withParameters: [SKStoreProductParameterITunesItemIdentifier: productID]) { success, _ in
            if !success { Task { @MainActor in onFailure() } }
        }
        return controller
    }
    func updateUIViewController(_ controller: SKStoreProductViewController, context: Context) {}
    @MainActor final class Coordinator: NSObject, SKStoreProductViewControllerDelegate {
        let onFinish: @MainActor () -> Void
        init(onFinish: @escaping @MainActor () -> Void) { self.onFinish = onFinish }
        func productViewControllerDidFinish(_ viewController: SKStoreProductViewController) {
            onFinish()
        }
    }
}
#endif
