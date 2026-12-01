import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class FreeLibraryAudioTests: XCTestCase {
    private func preferences() throws -> (String, UserDefaults) {
        let name = "bluefin.freeAudio.tests." + UUID().uuidString
        let value = try XCTUnwrap(UserDefaults(suiteName: name))
        value.set(true, forKey: FreeLibraryPreferences.enabledKey)
        value.set("US", forKey: "publicCatalogCountry")
        return (name, value)
    }
    private var source: FreeLibrarySource {
        .init(id: "librivox", title: "LibriVox", description: "Audiobooks", mediaTypes: ["audiobook"],
              defaultEnabled: true, requiresAccount: false,
              eligibility: .init(kind: "country", allowedCountries: ["US"], eligible: true, reason: nil),
              permittedActions: ["browse", "play", "openSource"], supportsSearch: true)
    }
    private func item(_ id: String, collection: Bool = false) -> FreeLibraryItem {
        .init(sourceId: "librivox", id: id, title: "Chapter " + id, kind: "audiobook", creator: "Reader",
              description: "", durationSeconds: collection ? nil : 60, artwork: nil,
              sourceUrl: "https://librivox.org/book", license: .init(name: "Public domain",
                url: "https://librivox.org/pages/public-domain/", label: "Public domain in the United States"),
              attribution: "Reader", allowedCountries: ["US"],
              permittedActions: collection ? ["browse", "openSource"] : ["play", "openSource"], hasChildren: collection)
    }

    func testWholeBookFollowsEveryActualCursorAndKeepsChapterOrder() async throws {
        let (name, preferences) = try preferences()
        defer { preferences.removePersistentDomain(forName: name) }
        preferences.set(FreeLibraryConfiguration.removing(item("2"), from: "[]"),
                        forKey: FreeLibraryPreferences.removedKey)
        var visited: [String?] = []
        let result = try await FreeLibraryAudio.chapters(book: item("book", collection: true), source: source,
            configuration: FreeLibraryPreferences.current(in: preferences), preferences: preferences) { cursor in
                visited.append(cursor)
                if cursor == nil { return .init(schema: 1, sourceId: "librivox", items: [self.item("1"), self.item("2")], nextCursor: "final-page") }
                return .init(schema: 1, sourceId: "librivox", items: [self.item("3")], nextCursor: nil)
            }
        XCTAssertEqual(visited, [nil, "final-page"])
        XCTAssertEqual(result.map(\.id), ["1", "3"])
    }

    func testSourceOffWhilePageIsLoadingRejectsTheEntireQueue() async throws {
        let (name, preferences) = try preferences()
        defer { preferences.removePersistentDomain(forName: name) }
        do {
            _ = try await FreeLibraryAudio.chapters(book: item("book", collection: true), source: source,
                configuration: FreeLibraryPreferences.current(in: preferences), preferences: preferences) { _ in
                    preferences.set(false, forKey: FreeLibraryPreferences.enabledKey)
                    return .init(schema: 1, sourceId: "librivox", items: [self.item("late")], nextCursor: nil)
                }
            XCTFail("A late page must not create a playable queue after source settings change.")
        } catch { XCTAssertFalse(error is CancellationError) }
    }

    func testRepeatedCursorOrDuplicateChapterFailsWithoutPartialQueue() async throws {
        for duplicate in [false, true] {
            let (name, preferences) = try preferences()
            defer { preferences.removePersistentDomain(forName: name) }
            var calls = 0
            do {
                _ = try await FreeLibraryAudio.chapters(book: item("book", collection: true), source: source,
                    configuration: FreeLibraryPreferences.current(in: preferences), preferences: preferences) { _ in
                        calls += 1
                        return .init(schema: 1, sourceId: "librivox",
                            items: [self.item(duplicate ? "same" : String(calls))], nextCursor: "repeated")
                    }
                XCTFail("A malformed book must not silently become a partial queue.")
            } catch { XCTAssertEqual(calls, 2) }
        }
    }

    func testActualCoreFullBookHasEveryPlayableChapterWithoutAnAccount() async throws {
        let (name, preferences) = try preferences()
        defer { preferences.removePersistentDomain(forName: name) }
        let configuration = FreeLibraryPreferences.current(in: preferences)
        let sources = try await FreeLibraryAPI.sources(country: "US", preferences: preferences)
        let source = try XCTUnwrap(sources.first { $0.id == "librivox" })
        let page = try await FreeLibraryAPI.page(source: source, configuration: configuration)
        let book = try XCTUnwrap(page.items.first { $0.id == "book-253" })
        let chapters = try await FreeLibraryAudio.chapters(book: book, source: source,
            configuration: configuration, preferences: preferences)
        XCTAssertEqual(chapters.count, 37)
        XCTAssertEqual(Set(chapters.map(\.id)).count, 37)
        XCTAssertTrue(chapters.allSatisfy(FreeLibraryAudio.playable))
        let encoded = try JSONEncoder().encode(chapters)
        let json = try XCTUnwrap(try JSONSerialization.jsonObject(with: encoded) as? [[String: Any]])
        XCTAssertTrue(json.allSatisfy { $0["streamUrl"] == nil })
        let restored = try JSONDecoder().decode([FreeLibraryItem].self, from: encoded)
        XCTAssertEqual(restored.map(\.key), chapters.map(\.key))
    }
}
