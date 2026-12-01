import Foundation
import SwiftUI
import ImageIO

enum FreeLibraryImageDecoder {
    static let mimeTypes: Set<String> = ["image/jpeg", "image/png", "image/gif", "image/webp"]
    private static let formats = [
        "image/jpeg": "public.jpeg", "image/png": "public.png",
        "image/gif": "com.compuserve.gif", "image/webp": "org.webmproject.webp"
    ]

    static func decode(_ data: Data, mime: String) throws -> (image: CGImage, animated: Bool) {
        guard data.count <= 16 * 1024 * 1024, let format = formats[mime],
              let source = CGImageSourceCreateWithData(data as CFData,
                  [kCGImageSourceShouldCache as String: false] as CFDictionary),
              let detected = CGImageSourceGetType(source), detected as String == format,
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [String: Any],
              let width = properties[kCGImagePropertyPixelWidth as String] as? NSNumber,
              let height = properties[kCGImagePropertyPixelHeight as String] as? NSNumber else {
            throw BluefinError.message("This image needs its original source's viewer.")
        }
        let w = width.doubleValue, h = height.doubleValue
        guard w.isFinite, h.isFinite, w > 0, h > 0, w * h <= 100_000_000,
              let image = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                  kCGImageSourceCreateThumbnailFromImageAlways as String: true,
                  kCGImageSourceCreateThumbnailWithTransform as String: true,
                  kCGImageSourceShouldCacheImmediately as String: true,
                  kCGImageSourceThumbnailMaxPixelSize as String: 2048
              ] as CFDictionary) else {
            throw BluefinError.message("This image is too large to display in Bluefin.")
        }
        return (image, CGImageSourceGetCount(source) > 1)
    }
}

@MainActor final class FreeImageViewerModel: ObservableObject {
    @Published private(set) var image: CGImage?
    @Published private(set) var animated = false
    @Published private(set) var viewedItem: FreeLibraryItem?
    @Published private(set) var loading = false
    @Published private(set) var failure: String?
    private var generation = UUID()
    private var resource: FreeLibraryResourceRequest?

    func load(_ item: FreeLibraryItem, configuration: FreeLibraryConfiguration,
              preferences: UserDefaults = .standard) async {
        cancel()
        let token = generation
        failure = nil; loading = true
        defer { if generation == token { loading = false } }
        do {
            guard item.kind == "image", !item.childrenAvailable else {
                throw BluefinError.message("Open this collection to choose an image.")
            }
            let (plan, current) = try await FreeLibraryAPI.preparePlayback(item, action: "download", preferences: preferences)
            guard generation == token, current == configuration, plan.item.kind == "image" else {
                throw CancellationError()
            }
            let connection = FreeLibraryResourceRequest()
            resource = connection
            defer {
                connection.cancel()
                if generation == token { resource = nil }
            }
            let data = try await connection.load(plan, allowedTypes: FreeLibraryImageDecoder.mimeTypes,
                                                 maximumBytes: 16 * 1024 * 1024)
            try Task.checkCancellation()
            guard generation == token, configuration == FreeLibraryPreferences.current(in: preferences) else {
                throw CancellationError()
            }
            let decoded = try FreeLibraryImageDecoder.decode(data, mime: (plan.mimeType ?? "").lowercased())
            image = decoded.image; animated = decoded.animated; viewedItem = plan.item
        } catch is CancellationError {
        } catch {
            if generation == token && !Task.isCancelled { failure = error.localizedDescription }
        }
    }

    func cancel() {
        generation = UUID(); resource?.cancel(); resource = nil
        image = nil; viewedItem = nil; animated = false; loading = false
    }
}

struct FreeImageViewer: View {
    let item: FreeLibraryItem
    @StateObject private var model = FreeImageViewerModel()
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
        VStack(spacing: 18) {
            if let image = model.image {
                Image(decorative: image, scale: 1).resizable().scaledToFit()
                    .accessibilityLabel(item.title)
                    .accessibilityIdentifier("publicLibraryImage")
                Text((model.viewedItem ?? item).attribution).font(.footnote)
                Text((model.viewedItem ?? item).license.label).font(.footnote)
                if model.animated { Text("First frame of the animated image.").font(.caption) }
            } else if model.loading {
                ProgressView("Opening " + item.title)
            } else {
                Text(model.failure ?? "This image is unavailable with the current source settings.")
                FreeLibraryReference(title: "Original source", value: item.sourceUrl)
                Text(item.attribution).font(.footnote)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(24).foregroundStyle(BluefinStyle.text)
        .navigationTitle(item.title).bluefinScreenSurface().bluefinBackNavigation()
        .task(id: configuration.taskKey) { await model.load(item, configuration: configuration) }
        .onDisappear { model.cancel() }
    }
}
