import SwiftUI
import UIKit

/// Pure presentation of an already-issued payload. Rendering and exporting
/// never create an invitation or start/cancel a sign-in ceremony.
struct BluefinQrCode: View {
    let text: String?
    var expiresAt: Date? = nil
    var compactControls = false
    var maximumArtworkWidth: CGFloat = 320
    var connectionCode: String? = nil
    var showCode: (() -> Void)? = nil
    var preparingCode = false
    var showCodeDisabled = false
    @Environment(\.colorScheme) private var colorScheme
    @State private var image: BluefinQrImage?
    @State private var renderedKey: RenderKey?
    @State private var problem: String?
    @State private var retry = UUID()
    @State private var enlarged = false
    @State private var sharing = false
    @State private var sharedPng: Data?
    @State private var copyMessage: String?
    @State private var showingConnectionCode = false

    private struct RenderKey: Hashable {
        let text: String
        let appearance: BluefinQrAppearance
        let retry: UUID
    }

    private var renderKey: RenderKey? {
        text.map { RenderKey(text: $0, appearance: colorScheme == .dark ? .dark : .light, retry: retry) }
    }
    private var currentImage: BluefinQrImage? {
        guard let renderKey, renderedKey == renderKey else { return nil }
        return image
    }

    var body: some View {
        VStack(spacing: 12) {
            // This canvas stays in the hierarchy while issuing, loading, showing,
            // and hiding the code. Only the fin's vector contents change.
            BluefinVectorArtwork(qr: currentImage?.vector)
                .frame(maxWidth: maximumArtworkWidth)
                .padding(compactControls ? 0 : 12)
                .background(BluefinStyle.background)
                .contentShape(Rectangle())
                #if !os(tvOS)
                .onTapGesture {
                    if text == nil, !preparingCode, !showCodeDisabled { showCode?() }
                }
                #endif
            if let image = currentImage, let text {
                if compactControls { Text("Scan this QR code").font(.headline) }
                else { wordmark }
                if compactControls {
                    #if !os(tvOS)
                    Menu {
                        Button("Enlarge QR code") { enlarged = true }
                        Button("Share QR image") { sharedPng = image.png; sharing = true }
                        Button("Copy QR image") { copyImage(image.png) }
                        Button("Copy invitation link") { copyText(text, message: "Invitation link copied.") }
                    } label: { Label("QR options", systemImage: "ellipsis.circle") }
                    #else
                    Button("Enlarge QR code") { enlarged = true }
                    #endif
                } else {
                    Button("Enlarge QR code") { enlarged = true }
                    #if !os(tvOS)
                    Button("Share QR image") { sharedPng = image.png; sharing = true }
                    Button("Copy QR image") { copyImage(image.png) }
                    #endif
                }
            } else if text == nil, let showCode {
                Button(action: showCode) {
                    if preparingCode { ProgressView("Preparing code") }
                    else { Text("Show my code").font(.headline) }
                }
                .disabled(preparingCode || showCodeDisabled)
                .accessibilityLabel("Show my device code")
                .accessibilityIdentifier("bluefinConnectShowCode")
            } else {
                imageStatus
            }
            if let connectionCode {
                Button(showingConnectionCode ? "Hide manual code" : "Show manual code") {
                    showingConnectionCode.toggle()
                }.accessibilityIdentifier("bluefinShowManualCode")
                if let expiresAt {
                    Text("Code expires at \(expiresAt, style: .time)")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                if showingConnectionCode {
                    Text(connectionCode)
                        .font(.system(.footnote, design: .monospaced))
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("bluefinManualCode")
                    #if !os(tvOS)
                    Button("Copy connection code") { copyText(connectionCode, message: "Connection code copied.") }
                    #endif
                }
            }
            if let copyMessage { Text(copyMessage).font(.footnote).foregroundStyle(.secondary) }
        }
        .bluefinActionStyle()
        .task(id: renderKey) {
            guard !Task.isCancelled else { return }
            if let renderKey { await render(renderKey) }
            else { image = nil; renderedKey = nil; problem = nil; copyMessage = nil }
        }
        .onChange(of: text) { _ in
            enlarged = false; sharing = false; sharedPng = nil
            showingConnectionCode = false
        }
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

    private func artwork(_ drawing: BluefinQrDrawing) -> some View {
        BluefinVectorArtwork(qr: drawing)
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
                Button("Done") { enlarged = false }.bluefinActionStyle()
            }.padding(.horizontal, 20).padding(.top, 16)
            if let image = currentImage {
                // The same vector canvas and locator clearance scale to any display size.
                artwork(image.vector).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                imageStatus.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .padding(.bottom, 16)
        #if os(tvOS)
        // Canvas needs a finite ideal size for the TV sheet.
        .frame(
            width: min(640, max(1, UIScreen.main.bounds.width - 80)),
            height: min(800, max(1, UIScreen.main.bounds.height - 80))
        )
        #endif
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
    @MainActor private func copyText(_ value: String, message: String) {
        var options: [UIPasteboard.OptionsKey: Any] = [.localOnly: true]
        if let expiresAt { options[.expirationDate] = expiresAt }
        UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: value]], options: options)
        copyMessage = message
    }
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
