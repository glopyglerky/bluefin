import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

@MainActor final class PublicLiveTVTests: XCTestCase {
    func testActualCoreCatalogAndPlanNeedNoAccount() async throws {
        let channels = try await PublicLiveCatalog.channels()
        XCTAssertEqual(channels.map(\.id), ["public-live-ebs", "public-live-ebsplus"])
        let name = "bluefin.freeTV.tests." + UUID().uuidString
        let preferences = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { preferences.removePersistentDomain(forName: name) }
        preferences.set(true, forKey: PublicLiveCatalog.enabledPreference)
        for channel in channels {
            let plan = try await PublicLiveCatalog.resolve(channel.id, preferences: preferences)
            XCTAssertEqual(plan?.streamURL, channel.streamURL)
            XCTAssertEqual(plan?.item.Type, "TvChannel")
            XCTAssertNotNil(channel.sourceURL)
            XCTAssertNotNil(channel.licenseURL)
        }
    }

    func testDisabledCatalogCannotResolveAPlayableChannel() async throws {
        let name = "bluefin.freeTV.disabled." + UUID().uuidString
        let preferences = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { preferences.removePersistentDomain(forName: name) }
        preferences.set(false, forKey: PublicLiveCatalog.enabledPreference)
        do {
            _ = try await PublicLiveCatalog.resolve("public-live-ebs", preferences: preferences)
            XCTFail("Disabled free TV must not start playback")
        } catch {
            XCTAssertTrue(error.localizedDescription.contains("turned off"))
        }
        let unrelated = try await PublicLiveCatalog.resolve("library-item", preferences: preferences)
        XCTAssertNil(unrelated)
    }

    func testActualCoreRejectsUnknownChannelAndAccountFields() async throws {
        let requests: [[String: Any]] = [
            ["channelId": "public-live-ebs/../other"],
            ["channelId": "public-live-ebs", "server": "https://example.invalid"],
            ["channelId": "public-live-ebs", "streamUrl": "https://example.invalid/other.m3u8"]
        ]
        for fields in requests {
            do {
                let _: PublicLiveChannel = try await RustBridge.call("publicLiveChannel", fields: fields)
                XCTFail("Only released anonymous channel identifiers are accepted")
            } catch {
                XCTAssertTrue(error.localizedDescription.contains("This free TV channel is unavailable") ||
                    error.localizedDescription.contains("Free TV does not accept account or source fields"),
                    "This regression requires the new shared Rust core: \(error)")
            }
        }
    }

    func testWireMetadataCannotReplaceStreamOrSourceOrigins() throws {
        let channel = PublicLiveChannel(id: "public-live-ebs", name: "EBS", description: "",
            streamUrl: "https://example.invalid/live.m3u8",
            sourceUrl: "https://audiovisual.ec.europa.eu.attacker.invalid/",
            licenseUrl: "https://user:secret@audiovisual.ec.europa.eu/en/conditions-of-use", credit: "")
        XCTAssertNil(channel.streamURL)
        XCTAssertNil(channel.sourceURL)
        XCTAssertNil(channel.licenseURL)
    }

    func testActualCorePublicDirectoryBrowsesPagesAndResolvesCurrentChannel() async throws {
        let name = "bluefin.publicLive.directory.tests." + UUID().uuidString
        let preferences = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { preferences.removePersistentDomain(forName: name) }
        let configuration = PublicLiveDirectoryConfiguration.current(in: preferences)
        XCTAssertTrue(configuration.enabled)
        XCTAssertTrue(configuration.freeTVEnabled)
        let first = try await PublicLiveDirectoryAPI.page(configuration: configuration)
        XCTAssertGreaterThan(first.total, 40)
        XCTAssertEqual(first.items.count, 40)
        let channel = try XCTUnwrap(first.items.first)
        XCTAssertTrue(channel.isDirectoryChannel)
        XCTAssertNotNil(channel.sourceURL)
        XCTAssertNotNil(channel.licenseURL)
        let resolved = try await PublicLiveCatalog.resolve(channel.id, preferences: preferences)
        XCTAssertEqual(resolved?.id, channel.id)
        XCTAssertNotNil(resolved?.streamURL)

        let cursor = try XCTUnwrap(first.nextCursor)
        let second = try await PublicLiveDirectoryAPI.page(configuration: configuration, cursor: cursor)
        XCTAssertFalse(second.items.isEmpty)
        XCTAssertTrue(Set(first.items.map(\.id)).isDisjoint(with: Set(second.items.map(\.id))))

        preferences.set(false, forKey: PublicLiveDirectoryConfiguration.enabledKey)
        XCTAssertFalse(PublicLiveCatalog.enabled(for: channel, in: preferences))
        do {
            _ = try await PublicLiveCatalog.resolve(channel.id, preferences: preferences)
            XCTFail("A disabled directory must not resolve a stream.")
        } catch {
            XCTAssertFalse(error is CancellationError)
        }
        XCTAssertTrue(PublicLiveCatalog.enabled(in: preferences), "The directory switch does not disable other public channels.")
    }

    func testPreparedDirectoryPlaybackLosesPermissionWhenCountryOrSourceChanges() throws {
        let name = "bluefin.publicLive.retirement." + UUID().uuidString
        let preferences = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { preferences.removePersistentDomain(forName: name) }
        let channel = PublicLiveChannel(id: "public-live-iptv-0123456789abcdef01234567",
            name: "Fixture", description: "", streamUrl: "https://media.example.org/live.m3u8",
            sourceUrl: "https://example.org/", licenseUrl: "https://github.com/iptv-org/iptv#legal",
            credit: "Fixture", country: "US", categories: [])
        let prepared = PublicLivePlaybackContext(channel: channel,
            configuration: PublicLiveDirectoryConfiguration.current(in: preferences))
        XCTAssertTrue(prepared.isCurrent(in: preferences))
        preferences.set("US", forKey: PublicLiveDirectoryConfiguration.countryKey)
        XCTAssertFalse(prepared.isCurrent(in: preferences),
            "A plan completed under an earlier directory selection cannot start after teardown.")
        let refreshed = PublicLivePlaybackContext(channel: channel,
            configuration: PublicLiveDirectoryConfiguration.current(in: preferences))
        XCTAssertTrue(refreshed.isCurrent(in: preferences))
        preferences.set(false, forKey: PublicLiveDirectoryConfiguration.enabledKey)
        XCTAssertFalse(refreshed.isCurrent(in: preferences),
            "An already active directory stream must lose permission when its source is disabled.")
        preferences.set(true, forKey: PublicLiveDirectoryConfiguration.enabledKey)
        preferences.set(false, forKey: PublicLiveCatalog.enabledPreference)
        XCTAssertFalse(refreshed.isCurrent(in: preferences))
    }

    func testBuiltInChannelRespectsMasterSwitchWithoutInheritingDirectoryFilters() throws {
        let name = "bluefin.publicLive.builtin.retirement." + UUID().uuidString
        let preferences = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { preferences.removePersistentDomain(forName: name) }
        let channel = PublicLiveChannel(id: "public-live-ebs", name: "EBS", description: "",
            streamUrl: "https://streams.prd.commavservices.eu/live/ebs/index.m3u8",
            sourceUrl: "https://audiovisual.ec.europa.eu/",
            licenseUrl: "https://audiovisual.ec.europa.eu/en/conditions-of-use", credit: "")
        let prepared = PublicLivePlaybackContext(channel: channel,
            configuration: PublicLiveDirectoryConfiguration.current(in: preferences))
        preferences.set(false, forKey: PublicLiveDirectoryConfiguration.enabledKey)
        preferences.set("US", forKey: PublicLiveDirectoryConfiguration.countryKey)
        XCTAssertTrue(prepared.isCurrent(in: preferences),
            "Changing the separate directory must not retire a built-in broadcaster.")
        preferences.set(false, forKey: PublicLiveCatalog.enabledPreference)
        XCTAssertFalse(prepared.isCurrent(in: preferences),
            "The Free TV master switch applies to every public channel.")
    }

    func testDirectoryIDsAndCallerStreamOverridesCannotChoosePlayback() async {
        XCTAssertFalse(PublicLiveChannel.isDirectoryID("public-live-iptv-../../private"))
        XCTAssertFalse(PublicLiveChannel.isDirectoryID("public-live-iptv-0123456789ABCDEF01234567"))
        XCTAssertFalse(PublicLiveChannel.isDirectoryID("public-live-iptv-0123456789abcdef"))
        let fields: [String: Any] = [
            "providerId": "iptv-org", "enabled": true, "freeTVEnabled": true,
            "country": "unselected", "channelId": "public-live-iptv-0123456789abcdef01234567",
            "streamUrl": "https://example.invalid/caller.m3u8"
        ]
        do {
            let _: PublicLiveChannel = try await RustBridge.call("publicLiveDirectoryPlan", fields: fields)
            XCTFail("A caller-selected stream must not create a directory playback plan.")
        } catch {
            XCTAssertFalse(error is CancellationError)
        }
    }

    func testDirectoryKeepsItsCurrentPageWhenReturningToTheTab() async throws {
        let configuration = PublicLiveDirectoryConfiguration(enabled: true, freeTVEnabled: true, country: "unselected")
        let revision = UUID()
        let advanced = expectation(description: "The next channel page loaded")
        var requests: [String?] = []
        let model = PublicLiveDirectoryModel { _, _, cursor in
            requests.append(cursor)
            if cursor == "page-2" {
                advanced.fulfill()
                return Self.directoryFixture(2, next: nil)
            }
            return Self.directoryFixture(1, next: "page-2")
        }

        await model.load(configuration: configuration, query: "", revision: revision)
        model.nextPage()
        await fulfillment(of: [advanced], timeout: 2)
        XCTAssertEqual(model.items.map(\.name), ["Channel 2"])
        XCTAssertTrue(model.hasPrevious)

        model.cancel()
        await model.load(configuration: configuration, query: "", revision: revision)

        XCTAssertEqual(requests.count, 2, "A retained tab must not reload a completed page")
        XCTAssertEqual(model.items.map(\.name), ["Channel 2"])
        XCTAssertTrue(model.hasPrevious, "Returning must preserve the paging history")
        XCTAssertFalse(model.hasNext)
    }

    func testDirectoryReloadsWhenCountryOrExplicitRevisionChanges() async {
        let initial = PublicLiveDirectoryConfiguration(enabled: true, freeTVEnabled: true, country: "unselected")
        let selected = PublicLiveDirectoryConfiguration(enabled: true, freeTVEnabled: true, country: "US")
        let revision = UUID()
        var countries: [String] = []
        let model = PublicLiveDirectoryModel { configuration, _, _ in
            countries.append(configuration.country)
            return Self.directoryFixture(countries.count, next: nil)
        }

        await model.load(configuration: initial, query: "", revision: revision)
        model.cancel()
        await model.load(configuration: selected, query: "", revision: revision)
        await model.load(configuration: selected, query: "", revision: UUID())

        XCTAssertEqual(countries, ["unselected", "US", "US"])
        XCTAssertEqual(model.items.map(\.name), ["Channel 3"])
    }

    func testDirectoryRestartsAnIncompleteLoadAndRejectsTheRetiredResponse() async throws {
        let configuration = PublicLiveDirectoryConfiguration(enabled: true, freeTVEnabled: true, country: "unselected")
        let revision = UUID()
        let started = expectation(description: "The first page request started")
        var held: CheckedContinuation<PublicLiveDirectoryPage, Error>?
        var requests = 0
        let model = PublicLiveDirectoryModel { _, _, _ in
            requests += 1
            if requests == 1 {
                return try await withCheckedThrowingContinuation { continuation in
                    held = continuation
                    started.fulfill()
                }
            }
            return Self.directoryFixture(2, next: nil)
        }

        let retired = Task { await model.load(configuration: configuration, query: "", revision: revision) }
        await fulfillment(of: [started], timeout: 2)
        model.cancel()
        await model.load(configuration: configuration, query: "", revision: revision)
        held?.resume(returning: Self.directoryFixture(1, next: "page-2"))
        held = nil
        await retired.value

        XCTAssertEqual(requests, 2)
        XCTAssertEqual(model.items.map(\.name), ["Channel 2"])
        XCTAssertFalse(model.hasNext, "A retired response cannot restore its old cursor")
        XCTAssertNil(model.failure)
    }

    func testGuideUsesPublishedTimesAndKeepsScheduleGaps() throws {
        let wire = """
        {"programs":[
          {"channelId":"a","title":"Later","start":"2026-12-04T20:00:00.000Z","end":"2026-12-04T20:30:00Z"},
          {"channelId":"a","title":"Earlier","start":"2026-12-04T18:00:00Z","end":"2026-12-04T19:00:00Z"},
          {"channelId":"other","title":"Other","start":"2026-12-04T19:00:00Z","end":"2026-12-04T21:00:00Z"},
          {"channelId":"a","title":"Invalid","start":"2026-12-04T20:00:00Z","end":"2026-12-04T19:00:00Z"}
        ]}
        """
        let results = try JSONDecoder().decode(PublicGuideListings.self, from: Data(wire.utf8))
        let indexed = results.byChannel(["a"])
        let channel = try XCTUnwrap(indexed["a"])
        XCTAssertNil(indexed["other"])
        XCTAssertEqual(channel.map(\.title), ["Earlier", "Later"])
        XCTAssertEqual(PublicChannelSchedule(channel, at: channel[0].start).now?.title, "Earlier")
        let gap = PublicChannelSchedule(channel, at: channel[0].end)
        XCTAssertNil(gap.now)
        XCTAssertEqual(gap.next?.title, "Later")
        XCTAssertNil(PublicChannelSchedule(channel, at: channel[1].end).now)
        XCTAssertNil(PublicChannelSchedule(channel, at: channel[1].end).next)
    }

    func testPublicStationArtIsOptionalAndUsesHTTPS() {
        var channel = Self.directoryFixture(1, next: nil).items[0]
        XCTAssertNil(channel.artworkURL)
        channel.artworkUrl = "http://broadcaster.example/logo.png"
        XCTAssertNil(channel.artworkURL)
        channel.artworkUrl = "https://broadcaster.example/logo.png"
        XCTAssertEqual(channel.artworkURL?.host, "broadcaster.example")
    }

    private static func directoryFixture(_ number: Int, next: String?) -> PublicLiveDirectoryPage {
        let channel = PublicLiveChannel(
            id: "public-live-iptv-" + String(repeating: "0", count: 23) + String(number),
            name: "Channel \(number)", description: "", streamUrl: "https://media.example.org/live.m3u8",
            sourceUrl: "https://example.org/", licenseUrl: "https://github.com/iptv-org/iptv#legal",
            credit: "Fixture", country: "US", categories: [])
        return PublicLiveDirectoryPage(schema: 1, providerId: "iptv-org", items: [channel],
            nextCursor: next, total: 2, sourceUrl: "https://example.org/", notice: "")
    }

}
