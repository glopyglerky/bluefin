import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

final class ProviderHandoffTests: XCTestCase {
    func testProviderHandoffsDoNotAcceptCredentialsOrUnknownDestinations() {
        XCTAssertNotNil(ProviderDestination.validated(name: "ESPN", rawURL: "https://www.espn.com/watch/"))
        for url in ["http://www.espn.com/watch/", "https://user:password@www.espn.com/watch/",
                    "https://www.espn.com/watch/?Token=secret", "https://www.espn.com.evil.invalid/watch/",
                    "https://www.amazon.com/cart", "https://www.espn.com:9443/watch/"] {
            XCTAssertNil(ProviderDestination.validated(name: "Provider", rawURL: url))
        }
    }
    func testStreamingDirectoriesHaveStoreFallbacksWithoutAccountClaims() throws {
        XCTAssertEqual(ProviderDestination.music.count, 8)
        XCTAssertEqual(ProviderDestination.video.count, 8)
        XCTAssertTrue((ProviderDestination.music + ProviderDestination.video).allSatisfy { $0.storeURL != nil })
        let current = try XCTUnwrap(ProviderDestination.validated(name: "HBO Max", rawURL: "https://play.hbomax.com/movie/example"))
        XCTAssertEqual(current.storeID, "1666653815")
        let regional = try XCTUnwrap(ProviderDestination.validated(name: "Amazon Music", rawURL: "https://music.amazon.co.uk/albums/example"))
        XCTAssertEqual(regional.storeID, "510855668")
    }

    func testExactTrackSelectorsSurviveHandoffButCredentialQueriesDoNot() throws {
        let track = "https://music.apple.com/us/album/example/100?i=200"
        let destination = try XCTUnwrap(ProviderDestination.validated(name: "Apple Music", rawURL: track))
        XCTAssertEqual(destination.url.absoluteString, track)
        XCTAssertNotNil(ProviderDestination.validated(name: "YouTube Music", rawURL: "https://music.youtube.com/watch?v=abcdefghijk&list=PLexample"))
        XCTAssertNotNil(ProviderDestination.validated(name: "YouTube Music", rawURL: "https://music.youtube.com/playlist?list=PLexample"))
        for url in [
            "https://music.apple.com/us/album/example/100?i=200&i=201",
            "https://music.apple.com/us/album/example/100?i=200&token=secret",
            "https://music.apple.com/us/album/example/100#token=secret",
            "https://music.youtube.com/watch?list=PLexample",
            "https://music.youtube.com/watch?v=abcdefghijk&token=secret",
            "https://music.youtube.com/watch?v=abcdefghijk&v=another"
        ] {
            XCTAssertNil(ProviderDestination.validated(name: "Music", rawURL: url), url)
        }
    }

    func testYouTubeDestinationsKeepExactVideoAndSeparateMusicStore() throws {
        for raw in [
            "https://www.youtube.com/watch?v=abcdefghijk&t=1m30s",
            "https://youtube.com/shorts/abcdefghijk",
            "https://m.youtube.com/watch?v=abcdefghijk&list=PLexample&index=2",
            "https://youtu.be/abcdefghijk?si=shareContext"
        ] {
            let destination = try XCTUnwrap(ProviderDestination.validated(name: "YouTube", rawURL: raw))
            XCTAssertEqual(destination.url.absoluteString, raw)
            XCTAssertEqual(destination.storeID, "544007664")
        }
        let music = try XCTUnwrap(ProviderDestination.validated(name: "YouTube Music",
            rawURL: "https://music.youtube.com/watch?v=abcdefghijk"))
        XCTAssertEqual(music.storeID, "1017492454")
        for raw in [
            "https://www.youtube.com/watch?v=abcdefghijk&token=secret",
            "https://www.youtube.com/watch?v=abcdefghijk&v=another",
            "https://youtu.be/abcdefghijk?t=30&start=40",
            "https://www.youtube.com.evil.invalid/watch?v=abcdefghijk"
        ] {
            XCTAssertNil(ProviderDestination.validated(name: "YouTube", rawURL: raw), raw)
        }
    }

    @MainActor
    func testYouTubeFailedAppOpenOffersItsStoreAndExactWebsite() async throws {
        let raw = "https://www.youtube.com/watch?v=abcdefghijk&t=30"
        let destination = try XCTUnwrap(ProviderDestination.validated(name: "YouTube", rawURL: raw))
        var attempts: [(URL, Bool)] = []
        let model = ProviderHandoffModel { url, appOnly in
            attempts.append((url, appOnly))
            return !appOnly
        }
        await model.openApp(destination).value
        XCTAssertEqual(model.phase, .needsFallback)
        XCTAssertTrue(model.needsFallback)
        XCTAssertEqual(destination.storeURL?.absoluteString, "https://apps.apple.com/app/id544007664")
        await model.openWebsite(destination).value
        XCTAssertEqual(model.phase, .openedWebsite)
        XCTAssertFalse(model.needsFallback)
        XCTAssertEqual(attempts.map { $0.0.absoluteString }, [raw, raw])
        XCTAssertEqual(attempts.map { $0.1 }, [true, false])
    }

    func testStorePurchaseURLDoesNotOfferMusicAppInstallation() throws {
        let url = try XCTUnwrap(URL(string: "https://music.apple.com/us/album/example/100?i=200"))
        let destination = PublicCatalogOffer.Destination(kind: "title", url: url)
        func offer(source: String, access: String) -> PublicCatalogOffer {
            PublicCatalogOffer(id: "offer", identity: .init(kind: "recording", ids: []),
                country: "US", service: .init(source: source, id: "apple", name: "Apple Music"),
                accessType: access, rawAccessType: nil, addon: nil,
                destinations: [destination], price: nil, quality: nil,
                evidence: .init(source: source, observedAt: 1, availableSince: nil,
                    expiresAt: nil, expiresSoon: false, regionVerified: true))
        }
        XCTAssertNil(offer(source: "itunes", access: "buy").appDestination(for: destination))
        XCTAssertNil(offer(source: "domain", access: "buy").appDestination(for: destination))
        XCTAssertEqual(offer(source: "domain", access: "other").appDestination(for: destination)?.url, url)
    }

    @MainActor
    func testAppHandoffUsesActualOpenResultAndKeepsExactDestination() async throws {
        let destination = try XCTUnwrap(ProviderDestination.validated(name: "Spotify", rawURL: "https://open.spotify.com/track/example"))
        var attempts: [(URL, Bool)] = []
        let model = ProviderHandoffModel { url, appOnly in
            attempts.append((url, appOnly))
            return true
        }
        await model.openApp(destination).value
        XCTAssertEqual(attempts.count, 1)
        XCTAssertEqual(attempts.first?.0, destination.url)
        XCTAssertEqual(attempts.first?.1, true)
        XCTAssertEqual(model.phase, .openedApp)
        XCTAssertFalse(model.needsFallback)
    }

    @MainActor
    func testFailedAppOpenOffersExplicitWebsiteAndWebsiteFailureStaysVisible() async throws {
        let destination = try XCTUnwrap(ProviderDestination.validated(name: "TIDAL", rawURL: "https://listen.tidal.com/album/123"))
        var modes: [Bool] = []
        var responses = [false, false, true]
        let model = ProviderHandoffModel { _, appOnly in
            modes.append(appOnly)
            return responses.removeFirst()
        }
        await model.openApp(destination).value
        XCTAssertEqual(model.phase, .needsFallback)
        XCTAssertTrue(model.needsFallback)
        await model.openWebsite(destination).value
        XCTAssertEqual(model.phase, .websiteUnavailable)
        XCTAssertTrue(model.needsFallback)
        await model.openWebsite(destination).value
        XCTAssertEqual(model.phase, .openedWebsite)
        XCTAssertFalse(model.needsFallback)
        XCTAssertEqual(modes, [true, false, false])
    }

    @MainActor
    func testDisappearanceBeforeQueuedOpenDoesNotLaunchProvider() async throws {
        let destination = try XCTUnwrap(ProviderDestination.music.first)
        var opened = false
        let model = ProviderHandoffModel { _, _ in opened = true; return false }
        let pending = model.openApp(destination)
        model.cancel()
        await pending.value
        XCTAssertFalse(opened)
        XCTAssertEqual(model.phase, .idle)
        XCTAssertFalse(model.needsFallback)
    }

    @MainActor
    func testOfferBecomingUnavailableBeforeQueuedOpenDoesNotLaunchProvider() async throws {
        let destination = try XCTUnwrap(ProviderDestination.music.first)
        var available = true
        var opened = false
        let model = ProviderHandoffModel { _, _ in opened = true; return false }
        let pending = model.openApp(destination, canOpen: { available })
        available = false
        await pending.value
        XCTAssertFalse(opened)
        XCTAssertEqual(model.phase, .idle)
    }

    @MainActor
    func testCanceledOpenCannotPresentALateFallback() async throws {
        let destination = try XCTUnwrap(ProviderDestination.music.first)
        var cancel: (@MainActor () -> Void)?
        let model = ProviderHandoffModel { _, _ in
            cancel?()
            return false
        }
        cancel = { model.cancel() }
        await model.openApp(destination).value
        XCTAssertEqual(model.phase, .idle)
        XCTAssertFalse(model.needsFallback)
        cancel = nil
    }

    func testUnknownSportsStatusDoesNotOfferAChannelAsVerifiedGamePlayback() throws {
        let data = Data(#"{"kind":"UNKNOWN","item_id":"item","channel_id":"channel","event":{"name":"A vs B","league_name":"League","competitors":[{"id":"a","name":"A","score":"3"},{"id":"b","name":"B","score":null}]},"playback_verified":false}"#.utf8)
        let value = try JSONDecoder().decode(SportsOption.self, from: data)
        XCTAssertFalse(value.canOpenChannel)
        XCTAssertEqual(value.event?.competitors?.first?.score, "3")
        XCTAssertNil(value.event?.competitors?.last?.score)
        XCTAssertEqual(value.stateLabel, "Status unavailable")
    }
}
