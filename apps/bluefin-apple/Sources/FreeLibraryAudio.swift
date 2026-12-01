import Foundation

/// Queue metadata never carries a stream URL. Each transition resolves a new
/// playback plan under the current source and territory settings.
@MainActor enum FreeLibraryAudio {
    static let limit = 500

    static func playable(_ item: FreeLibraryItem) -> Bool {
        item.mediaItem.Type == "Audio" && !item.childrenAvailable &&
            item.permittedActions.contains("play")
    }

    static func allowed(_ item: FreeLibraryItem, configuration: FreeLibraryConfiguration) -> Bool {
        configuration.enabled && configuration.overrides[item.sourceId] != false &&
            configuration.visible(item) && configuration.eligible(item) &&
            (!item.sourceId.hasPrefix("custom-") ||
                ExternalLibraryPreferences.decode(configuration.customSources).contains { $0.id == item.sourceId })
    }

    typealias PageLoader = @MainActor (String?) async throws -> FreeLibraryPage

    static func chapters(book: FreeLibraryItem, source: FreeLibrarySource,
                         configuration: FreeLibraryConfiguration,
                         preferences: UserDefaults = .standard,
                         loadPage: PageLoader? = nil) async throws -> [FreeLibraryItem] {
        guard book.kind == "audiobook", book.childrenAvailable, book.sourceId == source.id,
              configuration.enabled(source), source.eligibility.eligible,
              allowed(book, configuration: configuration) else {
            throw BluefinError.message("This audiobook is unavailable with the current library settings.")
        }
        var cursor: String?
        var seenCursors = Set<String>()
        var seenItems = Set<String>()
        var tracks: [FreeLibraryItem] = []
        for _ in 0..<128 {
            try Task.checkCancellation()
            guard configuration == FreeLibraryPreferences.current(in: preferences) else {
                throw BluefinError.message("The free-library settings changed while loading this audiobook.")
            }
            let page: FreeLibraryPage
            if let loadPage { page = try await loadPage(cursor) }
            else {
                page = try await FreeLibraryAPI.page(source: source, configuration: configuration,
                    cursor: cursor, parent: book.id)
            }
            try Task.checkCancellation()
            guard configuration == FreeLibraryPreferences.current(in: preferences),
                  page.schema == 1, page.sourceId == source.id, page.items.count <= 100 else {
                throw BluefinError.message("The audiobook changed while its chapters were loading.")
            }
            for item in page.items {
                guard item.sourceId == source.id, seenItems.insert(item.id).inserted else {
                    throw BluefinError.message("This audiobook returned an invalid chapter list.")
                }
                if playable(item) && allowed(item, configuration: configuration) { tracks.append(item) }
                guard tracks.count <= limit else {
                    throw BluefinError.message("This audiobook has too many chapters for one queue. Choose a chapter instead.")
                }
            }
            guard let next = page.nextCursor else {
                guard !tracks.isEmpty else { throw BluefinError.message("This audiobook has no available audio chapters.") }
                return tracks
            }
            guard !next.isEmpty, next.utf8.count <= 4096, seenCursors.insert(next).inserted else {
                throw BluefinError.message("This audiobook returned a repeated page.")
            }
            cursor = next
        }
        throw BluefinError.message("This audiobook has too many pages. Choose a chapter instead.")
    }
}
