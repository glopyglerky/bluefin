import Foundation
import SwiftUI
import CoreGraphics

@MainActor final class FreeBookReaderModel: ObservableObject {
    @Published private(set) var text: String?
    @Published private(set) var pageImage: CGImage?
    @Published private(set) var pageNumber = 0
    @Published private(set) var pageCount = 0
    @Published private(set) var loading = false
    @Published private(set) var failure: String?
    private var pdf: CGPDFDocument?
    private var generation = UUID()
    private var resource: FreeLibraryResourceRequest?
    private let maximumBytes = 8 * 1024 * 1024

    func load(_ item: FreeLibraryItem, configuration: FreeLibraryConfiguration,
              preferences: UserDefaults = .standard) async {
        cancel()
        let token = generation
        text = nil; pdf = nil; pageImage = nil; pageCount = 0; pageNumber = 0
        failure = nil; loading = true
        defer { if generation == token { loading = false } }
        do {
            let (plan, current) = try await FreeLibraryAPI.preparePlayback(item, action: "read", preferences: preferences)
            guard current == configuration else { throw CancellationError() }
            let mime = (plan.mimeType ?? "").lowercased()
            guard ["text/plain", "application/pdf"].contains(mime),
                  FreeLibraryItem.webURL(plan.streamUrl) != nil else {
                throw BluefinError.message("This book opens at its original publisher.")
            }
            guard generation == token else { throw CancellationError() }
            let connection = FreeLibraryResourceRequest()
            resource = connection
            defer {
                connection.cancel()
                if generation == token { resource = nil }
            }
            let data = try await connection.load(plan, allowedTypes: ["text/plain", "application/pdf"],
                                                 maximumBytes: maximumBytes)
            try Task.checkCancellation()
            guard generation == token, configuration == FreeLibraryPreferences.current(in: preferences) else { throw CancellationError() }
            if mime == "text/plain" {
                guard let content = String(data: data, encoding: .utf8), content.count <= 2_000_000 else {
                    throw BluefinError.message("This text needs the publisher's reader.")
                }
                text = content
            } else {
                guard let provider = CGDataProvider(data: data as CFData), let document = CGPDFDocument(provider),
                      !document.isEncrypted, (1...2000).contains(document.numberOfPages) else {
                    throw BluefinError.message("This PDF needs the publisher's reader.")
                }
                pdf = document; pageCount = document.numberOfPages
                showPage(1)
            }
        } catch {
            if generation == token && !Task.isCancelled {
                failure = error.localizedDescription
            }
        }
    }
    func showPage(_ number: Int) {
        guard let document = pdf, (1...document.numberOfPages).contains(number),
              let page = document.page(at: number) else { return }
        let box = page.getBoxRect(.cropBox)
        guard box.width.isFinite, box.height.isFinite, box.width > 0, box.height > 0 else { return }
        let scale = min(1600 / box.width, 2200 / box.height)
        let width = max(1, Int(box.width * scale)), height = max(1, Int(box.height * scale))
        guard let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
            bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else {
            failure = "This PDF page could not be drawn."; return
        }
        context.setFillColor(CGColor(red: 204.0 / 255, green: 208.0 / 255, blue: 211.0 / 255, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        context.concatenate(page.getDrawingTransform(.cropBox, rect: CGRect(x: 0, y: 0, width: width, height: height), rotate: 0, preserveAspectRatio: true))
        context.drawPDFPage(page)
        pageImage = context.makeImage(); pageNumber = number
    }
    func cancel() {
        generation = UUID(); resource?.cancel(); resource = nil; loading = false
        text = nil; pdf = nil; pageImage = nil; pageNumber = 0; pageCount = 0
    }
}

struct FreeBookReader: View {
    let item: FreeLibraryItem
    @StateObject private var model = FreeBookReaderModel()
    @AppStorage(FreeLibraryPreferences.enabledKey) private var enabled = FreeLibraryPreferences.initialEnabled()
    @AppStorage(FreeLibraryPreferences.choicesKey) private var choices = "{}"
    @AppStorage(FreeLibraryPreferences.removedKey) private var removed = "[]"
    @AppStorage(ExternalLibraryPreferences.key) private var sources = "[]"
    @AppStorage("publicCatalogCountry") private var country = PublicCatalogRegion.initial
    @AppStorage(PreloadedSample.removedPreference) private var legacyRemoved = ""
    private var configuration: FreeLibraryConfiguration {
        .init(enabled: enabled, choices: choices,
              country: PublicCatalogRegion.codes.contains(country) ? country : "unselected",
              removed: removed, legacyRemoved: legacyRemoved, customSources: sources)
    }
    var body: some View {
        Group {
            if let text = model.text {
                ScrollView {
                    VStack(alignment: .leading, spacing: 20) {
                        Text(item.title).font(.largeTitle.bold())
                        Text(item.creator).font(.headline)
                        Text(text).font(.body).lineSpacing(7)
                        Text(item.attribution).font(.footnote)
                    }.frame(maxWidth: 780, alignment: .leading).frame(maxWidth: .infinity)
                        .padding(24)
                }.accessibilityIdentifier("publicBookText")
            } else if let page = model.pageImage {
                VStack(spacing: 16) {
                    Image(decorative: page, scale: 1).resizable().scaledToFit()
                        .accessibilityLabel("Book page " + String(model.pageNumber))
                    HStack(spacing: 24) {
                        Button { model.showPage(model.pageNumber - 1) } label: { Label("Previous", systemImage: "chevron.left") }
                            .disabled(model.pageNumber <= 1)
                        Text("\(model.pageNumber) of \(model.pageCount)").monospacedDigit()
                        Button { model.showPage(model.pageNumber + 1) } label: { Label("Next", systemImage: "chevron.right") }
                            .disabled(model.pageNumber >= model.pageCount)
                    }
                }.padding(20).accessibilityIdentifier("publicBookPDF")
            } else if model.loading {
                ProgressView("Opening " + item.title)
            } else {
                VStack(spacing: 16) {
                    Text(model.failure ?? "This book is unavailable with the current source settings.")
                    Text(item.attribution).font(.footnote)
                    #if os(tvOS)
                    Text(item.sourceUrl).font(.footnote)
                    #else
                    if let url = FreeLibraryItem.webURL(item.sourceUrl) { Link("Open original source", destination: url) }
                    #endif
                }.padding(24)
            }
        }
        .foregroundStyle(BluefinStyle.text)
        .navigationTitle(item.title).bluefinScreenSurface().bluefinBackNavigation()
        .task(id: configuration.taskKey) { await model.load(item, configuration: configuration) }
        .onDisappear { model.cancel() }
    }
}
