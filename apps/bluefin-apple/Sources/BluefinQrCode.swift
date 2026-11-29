import SwiftUI
import UIKit

/// Pure presentation of an already-issued payload. Rendering and exporting
/// never create an invitation or start/cancel a sign-in ceremony.
struct BluefinQrCode: View {
    let text: String
    var expiresAt: Date? = nil
    @Environment(\.colorScheme) private var colorScheme
    @State private var image: BluefinQrImage?
    @State private var renderedKey: RenderKey?
    @State private var problem: String?
    @State private var retry = UUID()
    @State private var enlarged = false
    @State private var sharing = false
    @State private var sharedPng: Data?
    @State private var copyMessage: String?

    private struct RenderKey: Hashable {
        let text: String
        let appearance: BluefinQrAppearance
        let retry: UUID
    }

    private var renderKey: RenderKey {
        RenderKey(text: text, appearance: colorScheme == .dark ? .dark : .light, retry: retry)
    }
    private var currentImage: BluefinQrImage? { renderedKey == renderKey ? image : nil }

    var body: some View {
        VStack(spacing: 12) {
            if let image = currentImage {
                artwork(image.image).frame(maxWidth: 320).padding(12)
                    .background(BluefinStyle.background)
                wordmark
                Button("Enlarge QR code") { enlarged = true }
                #if !os(tvOS)
                Button("Share QR image") { sharedPng = image.png; sharing = true }
                Button("Copy QR image") { copyImage(image.png) }
                if let copyMessage { Text(copyMessage).font(.footnote).foregroundStyle(.secondary) }
                #endif
            } else {
                imageStatus
            }
        }
        .buttonStyle(.bordered)
        .task(id: renderKey) { await render(renderKey) }
        .onChange(of: text) { _ in enlarged = false; sharing = false; sharedPng = nil }
        .sheet(isPresented: $enlarged) {
            expandedCode
        }
        #if !os(tvOS)
        .sheet(isPresented: $sharing) {
            if let sharedPng { BluefinQrShare(png: sharedPng) }
        }
        .onChange(of: sharing) { shown in if !shown { sharedPng = nil } }
        #endif
    }

    private var wordmark: some View {
        Text("Bluefin").font(.system(.headline, design: .rounded).bold())
            .foregroundStyle(BluefinStyle.text).accessibilityHidden(true)
    }

    private func artwork(_ image: CGImage) -> some View {
        Image(decorative: image, scale: 1).interpolation(.none).resizable().scaledToFit()
            .accessibilityHidden(true)
    }

    @ViewBuilder private var imageStatus: some View {
        if let problem {
            Text(problem).font(.footnote).foregroundStyle(.secondary)
            Button("Try again") { retry = UUID() }
        } else {
            ProgressView("Preparing connection code")
        }
    }

    private var expandedCode: some View {
        VStack(spacing: 16) {
            HStack {
                wordmark
                Spacer()
                Button("Done") { enlarged = false }.buttonStyle(.bordered)
            }.padding(.horizontal, 20).padding(.top, 16)
            if let image = currentImage {
                // Keep the whole canvas and protected locator clearance. Full width
                // preserves 640 backing pixels on a 320-point, 2x display.
                artwork(image.image).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                imageStatus.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .padding(.bottom, 16)
        .background(BluefinBackground())
        .foregroundStyle(BluefinStyle.text).tint(BluefinStyle.accent)
    }

    @MainActor private func render(_ key: RenderKey) async {
        guard !Task.isCancelled else { return }
        if renderedKey == key, image != nil { return }
        image = nil; renderedKey = nil; problem = nil; copyMessage = nil
        do {
            let rendered = try await RustBridge.qrPresentation(for: key.text, appearance: key.appearance)
            try Task.checkCancellation()
            guard key == renderKey else { return }
            image = rendered; renderedKey = key
        } catch is CancellationError {} catch {
            guard !Task.isCancelled, key == renderKey else { return }
            problem = error.localizedDescription
        }
    }

    #if !os(tvOS)
    @MainActor private func copyImage(_ png: Data) {
        var options: [UIPasteboard.OptionsKey: Any] = [.localOnly: true]
        if let expiresAt { options[.expirationDate] = expiresAt }
        UIPasteboard.general.setItems([["public.png": png]], options: options)
        copyMessage = "QR image copied."
    }
    #endif
}

#if !os(tvOS)
/// Supplies the original PNG to the chosen share action without re-encoding it.
@MainActor final class BluefinQrPngShareItem: NSObject, UIActivityItemSource {
    let png: Data

    init(png: Data) {
        self.png = png
        super.init()
    }

    func activityViewControllerPlaceholderItem(_ activityViewController: UIActivityViewController) -> Any {
        png
    }

    func activityViewController(_ activityViewController: UIActivityViewController,
                                itemForActivityType activityType: UIActivity.ActivityType?) -> Any? {
        png
    }

    func activityViewController(_ activityViewController: UIActivityViewController,
                                dataTypeIdentifierForActivityType activityType: UIActivity.ActivityType?) -> String {
        "public.png"
    }
}

private struct BluefinQrShare: UIViewControllerRepresentable {
    let png: Data
    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: [BluefinQrPngShareItem(png: png)], applicationActivities: nil)
    }
    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}
#endif
