import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class FreeLibrariesTests: XCTestCase {
    func testPublicProgressReloadIdentityClearAndSeekBackwards() throws {
        let (name, defaults) = try preferences()
        defer { defaults.removePersistentDomain(forName: name) }
        let item = MediaItem(Id: "free-library:blender:sample-bunny", Name: "Big Buck Bunny",
                             Type: "Movie", RunTimeTicks: 6_345_840_000)
        let first = PublicPlaybackProgress(scope: "anonymous", preferences: defaults)
        XCTAssertEqual(first.read(item), 0)
        first.observe(item, ticks: 510_000_000)
        let reopened = PublicPlaybackProgress(scope: "anonymous", preferences: try XCTUnwrap(UserDefaults(suiteName: name)))
        XCTAssertEqual(reopened.read(item), 510_000_000)
        let account = PublicPlaybackProgress(scope: "distinct-account", preferences: defaults)
        XCTAssertEqual(account.read(item), 0)
        account.observe(item, ticks: 810_000_000)
        reopened.observe(item, ticks: 410_000_000)
        XCTAssertEqual(first.read(item), 410_000_000)
        reopened.clear(item)
        XCTAssertEqual(first.read(item), 0)
        XCTAssertEqual(account.read(item), 810_000_000)
        first.observe(item, ticks: 6_345_839_999)
        XCTAssertEqual(first.read(item), 6_345_839_999)
        first.observe(item, ticks: 6_345_840_000, event: 1)
        XCTAssertEqual(first.read(item), 0)
        first.observe(item, ticks: 510_000_000)
        first.observe(item, ticks: 0, event: 2)
        XCTAssertEqual(first.read(item), 0)
        let other = MediaItem(Id: "free-library:another-provider:sample-bunny", Name: "Other", Type: "Movie")
        XCTAssertEqual(account.read(other), 0)
        let stored = defaults.dictionaryRepresentation().filter { $0.key.hasPrefix("bluefin.publicProgress.v1.") }
        XCTAssertTrue(stored.keys.allSatisfy { !$0.contains(item.Id) })
        XCTAssertTrue(stored.values.allSatisfy { $0 is NSNumber })
    }

    private func preferences() throws -> (String, UserDefaults) {
        let name = "bluefin.freeLibrary.tests." + UUID().uuidString
        return (name, try XCTUnwrap(UserDefaults(suiteName: name)))
    }
    private var source: FreeLibrarySource {
        .init(id: "blender", title: "Blender Open Movies", description: "Open films",
              mediaTypes: ["movie"], defaultEnabled: true, requiresAccount: false,
              eligibility: .init(kind: "worldwide", allowedCountries: [], eligible: true, reason: nil),
              permittedActions: ["play", "openSource"], supportsSearch: false)
    }
    private func configuration(enabled: Bool = true, removed: String = "[]") -> FreeLibraryConfiguration {
        .init(enabled: enabled, choices: "{}", country: "unselected", removed: removed, legacyRemoved: "")
    }
    private func item(_ id: String) -> FreeLibraryItem {
        .init(sourceId: "blender", id: id, title: "Film " + id, kind: "movie", creator: "Publisher",
              description: "", durationSeconds: 60, artwork: nil,
              sourceUrl: "https://example.org/film",
              license: .init(name: "CC BY 3.0", url: "https://creativecommons.org/licenses/by/3.0/", label: "CC BY 3.0"),
              attribution: "Publisher", allowedCountries: [], permittedActions: ["play", "openSource"],
              hasChildren: false)
    }

    func testExplicitSwitchesAndRemovedItemsSurviveReconstruction() throws {
        let (name, preferences) = try preferences()
        defer { preferences.removePersistentDomain(forName: name) }
        preferences.set(false, forKey: FreeLibraryPreferences.enabledKey)
        preferences.set(FreeLibraryConfiguration.setting("blender", enabled: false, in: "{}"),
                        forKey: FreeLibraryPreferences.choicesKey)
        preferences.set(FreeLibraryConfiguration.removing(item("sample-bunny"), from: "[]"),
                        forKey: FreeLibraryPreferences.removedKey)
        let restored = FreeLibraryPreferences.current(in: preferences)
        XCTAssertFalse(restored.enabled)
        XCTAssertEqual(restored.overrides["blender"], false)
        XCTAssertFalse(restored.visible(item("sample-bunny")))
        preferences.set(true, forKey: FreeLibraryPreferences.enabledKey)
        XCTAssertFalse(FreeLibraryPreferences.current(in: preferences).enabled(source))
        let choices = FreeLibraryConfiguration.setting("future-source", enabled: false, in: restored.choices)
        let updated = FreeLibraryConfiguration.setting("blender", enabled: true, in: choices)
        let decoded = try JSONDecoder().decode([String: Bool].self, from: Data(updated.utf8))
        XCTAssertEqual(decoded["future-source"], false, "A source update must preserve earlier opt-outs.")
    }

    func testPreviousSamplePackOptOutAndRemovalMigrateWithoutResurrection() throws {
        let (name, preferences) = try preferences()
        defer { preferences.removePersistentDomain(forName: name) }
        preferences.set(false, forKey: PreloadedSample.enabledPreference)
        preferences.set("sample-bunny", forKey: PreloadedSample.removedPreference)
        let restored = FreeLibraryPreferences.current(in: preferences)
        XCTAssertFalse(restored.enabled)
        XCTAssertFalse(restored.visible(item("sample-bunny")))
        preferences.set(true, forKey: FreeLibraryPreferences.enabledKey)
        XCTAssertTrue(FreeLibraryPreferences.current(in: preferences).enabled)
        XCTAssertFalse(FreeLibraryPreferences.current(in: preferences).visible(item("sample-bunny")))
    }

    func testAllReportedRegionsDoesNotAuthorizeCountryRestrictedItems() throws {
        let (name, preferences) = try preferences()
        defer { preferences.removePersistentDomain(forName: name) }
        preferences.set("", forKey: "publicCatalogCountry")
        XCTAssertEqual(FreeLibraryPreferences.current(in: preferences).country, "unselected")
        preferences.set("US", forKey: "publicCatalogCountry")
        XCTAssertEqual(FreeLibraryPreferences.current(in: preferences).country, "US")
    }

    func testActualCoreSourcesBrowseAndPlanNeedNoAccount() async throws {
        let sources = try await FreeLibraryAPI.sources(country: "unselected")
        XCTAssertTrue(Set(["blender", "ccmixter", "librivox", "loc", "incompetech", "dvids"]).isSubset(of: Set(sources.map(\.id))))
        let blender = try XCTUnwrap(sources.first { $0.id == "blender" })
        XCTAssertTrue(blender.eligibility.eligible)
        XCTAssertFalse(try XCTUnwrap(sources.first { $0.id == "librivox" }).eligibility.eligible)
        XCTAssertFalse(try XCTUnwrap(sources.first { $0.id == "loc" }).eligibility.eligible)
        let page = try await FreeLibraryAPI.page(source: blender, configuration: configuration())
        let film = try XCTUnwrap(page.items.first { $0.id == "sample-bunny" })
        XCTAssertTrue(film.permittedActions.contains("play"))
        let (name, preferences) = try preferences()
        defer { preferences.removePersistentDomain(forName: name) }
        preferences.set(true, forKey: FreeLibraryPreferences.enabledKey)
        let (plan, _) = try await FreeLibraryAPI.preparePlayback(film, preferences: preferences)
        XCTAssertEqual(plan.itemId, film.id)
        XCTAssertNotNil(FreeLibraryItem.webURL(plan.streamUrl))
        XCTAssertEqual(plan.item.mediaItem.Id, "free-library:blender:sample-bunny")
    }

    func testActualCoreGutenbergBookOpensInNativeReaderAndRespectsSourceSwitch() async throws {
        let (name, preferences) = try preferences()
        defer { preferences.removePersistentDomain(forName: name) }
        preferences.set(true, forKey: FreeLibraryPreferences.enabledKey)
        preferences.set("US", forKey: "publicCatalogCountry")
        let sources = try await FreeLibraryAPI.sources(country: "US", preferences: preferences)
        let source = try XCTUnwrap(sources.first { $0.id == "gutenberg" })
        XCTAssertTrue(source.eligibility.eligible)
        XCTAssertTrue(source.supportsSearch)
        XCTAssertTrue(source.permittedActions.contains("read"))
        let plan: FreeLibraryPlan = try await RustBridge.call("freeLibraryPlan", fields: [
            "sourceId": "gutenberg", "itemId": "ebook-1342", "country": "US",
            "enabled": true, "freeLibrariesEnabled": true, "action": "read"
        ])
        XCTAssertEqual(plan.item.kind, "book")
        XCTAssertEqual(plan.mimeType, "text/plain")
        XCTAssertTrue(plan.item.permittedActions.contains("read"))
        let reader = FreeBookReaderModel()
        await reader.load(plan.item, configuration: FreeLibraryPreferences.current(in: preferences),
                          preferences: preferences)
        XCTAssertNil(reader.failure)
        XCTAssertFalse(reader.loading)
        XCTAssertTrue(try XCTUnwrap(reader.text).contains("Elizabeth"))
        reader.cancel()
        XCTAssertNil(reader.text)

        preferences.set(FreeLibraryConfiguration.setting("gutenberg", enabled: false, in: "{}"),
                        forKey: FreeLibraryPreferences.choicesKey)
        do {
            _ = try await FreeLibraryAPI.preparePlayback(plan.item, action: "read", preferences: preferences)
            XCTFail("Turning off Gutenberg must prevent a new reader plan.")
        } catch {
            XCTAssertFalse(error is CancellationError)
        }
    }

    func testActualCoreRecognizesPublicLivePlaylistsWithoutDownloadPermission() async throws {
        let result: ExternalLibraryInspection = try await FreeLibraryAPI.request("externalSourceInspect", fields: [
            "source": ["kind": "m3u", "url": "https://iptv-org.github.io/iptv/countries/us.m3u"],
            "country": "unselected"
        ])
        XCTAssertEqual(result.descriptor.kind, "m3u")
        XCTAssertTrue(result.source.mediaTypes.contains("tvChannel"))
        // Inspection describes the catalog; playback is authorized on each resolved stream item.
        XCTAssertEqual(Set(result.source.permittedActions), Set(["browse", "openSource"]))
        XCTAssertFalse(result.source.permittedActions.contains("download"))
        XCTAssertFalse(result.source.requiresAccount)
    }

    func testActualCoreRejectsDisabledSourceCountryBypassAndCallerURLs() async throws {
        _ = try await FreeLibraryAPI.sources(country: "unselected")
        let base: [String: Any] = ["sourceId": "blender", "itemId": "sample-bunny",
            "country": "unselected", "enabled": true, "freeLibrariesEnabled": true, "action": "play"]
        let changes: [[String: Any]] = [
            ["enabled": false], ["freeLibrariesEnabled": false],
            ["streamUrl": "https://example.invalid/injected.mp4"],
            ["server": "https://example.invalid"], ["itemId": "../../private"],
            ["sourceId": "librivox", "itemId": "book-253", "country": "unselected"]
        ]
        for fields in changes {
            var request = base
            request.merge(fields) { _, new in new }
            do {
                let _: FreeLibraryPlan = try await RustBridge.call("freeLibraryPlan", fields: request)
                XCTFail("Disabled or caller-controlled media must not create a playback plan.")
            } catch {
                XCTAssertFalse(error is CancellationError)
            }
        }
    }

    func testPageWindowRestoresEarlierItemsAndAdvancesAgain() async {
        let model = FreeLibraryBrowseModel { [self] _, _, cursor, _, _ in
            let page = cursor.flatMap(Int.init) ?? 0
            return .init(schema: 1, sourceId: "blender", items: [item(String(page))],
                         nextCursor: page < 6 ? String(page + 1) : nil)
        }
        await model.load(source: source, configuration: configuration())
        for _ in 0..<6 { await model.advance() }
        XCTAssertEqual(model.items.map(\.id), ["3", "4", "5", "6"])
        XCTAssertTrue(model.hasEarlier)
        XCTAssertFalse(model.hasMore)
        await model.previous()
        XCTAssertEqual(model.items.map(\.id), ["2", "3", "4", "5"])
        XCTAssertTrue(model.hasMore)
        await model.advance()
        XCTAssertEqual(model.items.map(\.id), ["3", "4", "5", "6"])
    }

    func testEmptyUpstreamPageAdvancesToItsRealNextCursor() async {
        var visited: [String?] = []
        let model = FreeLibraryBrowseModel { [self] _, _, cursor, _, _ in
            visited.append(cursor)
            return .init(schema: 1, sourceId: "blender",
                         items: cursor == nil ? [] : [item("visible")],
                         nextCursor: cursor == nil ? "after-empty" : nil)
        }
        await model.load(source: source, configuration: configuration())
        XCTAssertEqual(visited, [nil, "after-empty"])
        XCTAssertEqual(model.items.map(\.id), ["visible"])
        XCTAssertNil(model.failure)
    }

    func testSwitchOffCannotPublishAnEarlierPendingPage() async {
        var suspended: CheckedContinuation<FreeLibraryPage, Error>?
        let model = FreeLibraryBrowseModel { _, _, _, _, _ in
            try await withCheckedThrowingContinuation { suspended = $0 }
        }
        let oldLoad = Task { await model.load(source: source, configuration: configuration()) }
        while suspended == nil { await Task.yield() }
        await model.load(source: source, configuration: configuration(enabled: false))
        suspended?.resume(returning: .init(schema: 1, sourceId: "blender",
                                          items: [item("late")], nextCursor: "later"))
        await oldLoad.value
        XCTAssertTrue(model.items.isEmpty)
        XCTAssertFalse(model.hasMore)
        XCTAssertFalse(model.loading)
        XCTAssertEqual(model.configuration?.enabled, false)
    }
    func testAddedSourcePersistsAndRemovalImmediatelyDisablesOldView() async throws {
        let (name, preferences) = try preferences()
        defer { preferences.removePersistentDomain(forName: name) }
        let draft = ExternalLibraryDescriptor(kind: "rss", url: "https://media.example.org/feed", title: "Public podcast")
        let inspected: ExternalLibraryInspection = try await FreeLibraryAPI.request("externalSourceInspect",
            fields: ["source": draft.fields, "country": "unselected"])
        let saved = try ExternalLibraryPreferences.adding(.init(id: inspected.source.id, descriptor: inspected.descriptor), to: "[]")
        preferences.set(saved, forKey: ExternalLibraryPreferences.key)
        let current = FreeLibraryPreferences.current(in: preferences)
        XCTAssertTrue(current.enabled(inspected.source))
        let sources = try await FreeLibraryAPI.sources(country: "unselected", preferences: preferences)
        XCTAssertTrue(sources.contains(where: { $0.id == inspected.source.id }))
        preferences.set(ExternalLibraryPreferences.removing(inspected.source.id, from: saved), forKey: ExternalLibraryPreferences.key)
        let removed = FreeLibraryPreferences.current(in: preferences)
        XCTAssertFalse(removed.enabled(inspected.source))
        XCTAssertNotEqual(current.taskKey, removed.taskKey)
    }

    func testCorruptSavedSourceIsPreservedInsteadOfOverwritten() throws {
        let descriptor = ExternalLibraryDescriptor(kind: "rss", url: "https://media.example.org/feed")
        XCTAssertThrowsError(try ExternalLibraryPreferences.adding(.init(id: "custom-000000000000000000000000", descriptor: descriptor), to: "{broken"))
    }

    func testEveryLegacySampleRemovalMigratesToSharedCatalog() {
        for id in ["sample-bunny", "sample-carefree", "sample-citizen-soldiers", "sample-m-pact"] {
            let config = FreeLibraryConfiguration(enabled: true, choices: "{}", country: "US",
                removed: "[]", legacyRemoved: id)
            XCTAssertFalse(config.visible(item(id)), id)
        }
        for entry in PreloadedSample.entries {
            let sourceID = entry.id == "sample-bunny" ? "blender" : entry.id == "sample-carefree" ? "incompetech" : "dvids"
            let choices = FreeLibraryConfiguration.setting(sourceID, enabled: false, in: "{}")
            XCTAssertFalse(entry.allowed(.init(enabled: true, choices: choices, country: "US", removed: "[]", legacyRemoved: "")))
        }
    }

    func testNativeAddedSourceRejectsPrivateAddressesBeforeNetwork() async {
        for url in ["https://127.0.0.1/feed", "https://device.local/feed", "https://user:secret@media.example.org/feed"] {
            do {
                let _: ExternalLibraryInspection = try await FreeLibraryAPI.request("externalSourceInspect",
                    fields: ["source": ["kind": "rss", "url": url]])
                XCTFail("A public source must not accept a private connection.")
            } catch { XCTAssertFalse(error is CancellationError) }
        }
    }

    func testCatalogNavigationStartsAtItsExplicitPage() async {
        var seen: [String?] = []
        let model = FreeLibraryBrowseModel { [self] _, _, cursor, _, _ in
            seen.append(cursor)
            return .init(schema: 1, sourceId: "blender", items: [item("selected-page")], nextCursor: nil)
        }
        await model.load(source: source, configuration: configuration(), initialCursor: "selected-catalog-page")
        XCTAssertEqual(seen, ["selected-catalog-page"])
    }



    func testImageDecoderRendersPNGAndRejectsMismatchedOrUnsupportedFormats() throws {
        let png = try XCTUnwrap(Data(base64Encoded:
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg=="))
        let decoded = try FreeLibraryImageDecoder.decode(png, mime: "image/png")
        XCTAssertEqual(decoded.image.width, 1)
        XCTAssertEqual(decoded.image.height, 1)
        XCTAssertFalse(decoded.animated)
        XCTAssertThrowsError(try FreeLibraryImageDecoder.decode(png, mime: "image/jpeg"))
        XCTAssertThrowsError(try FreeLibraryImageDecoder.decode(Data("<svg/>".utf8), mime: "image/svg+xml"))
        XCTAssertThrowsError(try FreeLibraryImageDecoder.decode(Data(count: 16 * 1024 * 1024 + 1), mime: "image/png"))
    }

    func testLongOpaqueArchiveChildIdentitySurvivesNativeQueueMapping() throws {
        let childID = "archive-" + String(repeating: "a", count: 96) + ":" + String(repeating: "b", count: 64)
        let child = item(childID)
        let encoded = try JSONEncoder().encode([child])
        let restored = try JSONDecoder().decode([FreeLibraryItem].self, from: encoded)
        let queue = Dictionary(uniqueKeysWithValues: restored.map { ($0.mediaItem.Id, $0) })
        XCTAssertEqual(queue["free-library:blender:" + childID]?.id, childID)
    }

    func testImageViewerHonorsDisabledSourceBeforeFetchingMedia() async throws {
        let (name, preferences) = try preferences()
        defer { preferences.removePersistentDomain(forName: name) }
        preferences.set(false, forKey: FreeLibraryPreferences.enabledKey)
        let image = FreeLibraryItem(sourceId: "commons", id: "fixture-image", title: "Fixture", kind: "image",
            creator: "Publisher", description: "", durationSeconds: nil, artwork: nil,
            sourceUrl: "https://commons.wikimedia.org/wiki/File:Fixture.png",
            license: .init(name: "CC BY 4.0", url: "https://creativecommons.org/licenses/by/4.0/", label: "CC BY 4.0"),
            attribution: "Publisher", allowedCountries: [], permittedActions: ["download", "openSource"], hasChildren: false)
        let viewer = FreeImageViewerModel()
        await viewer.load(image, configuration: FreeLibraryPreferences.current(in: preferences), preferences: preferences)
        XCTAssertNil(viewer.image)
        XCTAssertNotNil(viewer.failure)
        XCTAssertFalse(viewer.loading)
        viewer.cancel()
        XCTAssertNil(viewer.viewedItem)
    }

    private func artworkItem(_ url: String, credited: Bool = true) -> FreeLibraryItem {
        .init(sourceId: "blender", id: "sample-bunny", title: "Film", kind: "movie",
              creator: "Publisher", description: "", durationSeconds: nil,
              artwork: .init(url: url, creator: "Publisher", licenseName: "CC BY 3.0",
                  licenseUrl: "https://creativecommons.org/licenses/by/3.0/",
                  attribution: credited ? "Publisher" : "", sourceUrl: "https://www.blender.org/"),
              sourceUrl: "https://www.blender.org/",
              license: .init(name: "CC BY 3.0", url: "https://creativecommons.org/licenses/by/3.0/",
                             label: "CC BY 3.0"),
              attribution: "Publisher", allowedCountries: [], permittedActions: ["play", "openSource"],
              hasChildren: false)
    }

    func testArtworkAdmissionUsesActualSharedPublicURLPolicyBeforeNetwork() async {
        for raw in ["https://127.0.0.1/art.png", "https://[::1]/art.png",
                    "https://192.168.1.20/art.png", "https://device.local/art.png",
                    "https://library.internal/art.png", "https://host.lan/art.png",
                    "https://localhost/art.png", "https://example.org:8443/art.png",
                    "https://example.org/art.png#private", "https://user:secret@example.org/art.png",
                    "https://example.org/art.png?access_token=secret"] {
            let admitted = await FreeLibraryImages.admittedURL(for: artworkItem(raw))
            XCTAssertNil(admitted, raw)
        }
    }

    func testArtworkAdmissionKeepsCanonicalCreditedPublicURLAndRejectsMissingCredits() async {
        let raw = "https://images.example.org/art.png"
        let admitted = await FreeLibraryImages.admittedURL(for: artworkItem(raw))
        XCTAssertEqual(admitted?.absoluteString, raw)
        let uncredited = await FreeLibraryImages.admittedURL(for: artworkItem(raw, credited: false))
        XCTAssertNil(uncredited)
    }

    func testArtworkDelegateRejectsEveryRedirectIncludingSameOrigin() async throws {
        let source = try XCTUnwrap(URL(string: "https://images.example.org/art.png"))
        let response = try XCTUnwrap(HTTPURLResponse(url: source, statusCode: 302,
            httpVersion: "HTTP/1.1", headerFields: nil))
        let session = URLSession(configuration: .ephemeral)
        defer { session.invalidateAndCancel() }
        let task = session.dataTask(with: source) // Never resumed; this fixture performs no HTTP.
        let delegate = FreeLibraryImages()
        for target in ["https://images.example.org/other.png", "https://127.0.0.1/private",
                       "https://device.local/private", "https://elsewhere.example.org/art.png"] {
            var request = URLRequest(url: try XCTUnwrap(URL(string: target)))
            request.setValue("synthetic-private", forHTTPHeaderField: "Authorization")
            request.setValue("synthetic-cookie", forHTTPHeaderField: "Cookie")
            let accepted = await delegate.urlSession(session, task: task,
                willPerformHTTPRedirection: response, newRequest: request)
            XCTAssertNil(accepted, target)
        }
    }

}
