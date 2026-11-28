import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

final class AppleMusicConnectionTests: XCTestCase {
    func testLateConsentCannotReconnectAfterDisconnect() throws {
        var lifetime = AppleMusicLifetime()
        let account = UUID()
        lifetime.bind(account)
        let consent = try XCTUnwrap(lifetime.begin())
        XCTAssertTrue(lifetime.accepts(consent, account: account))
        lifetime.invalidate()
        XCTAssertFalse(lifetime.accepts(consent, account: account))
        let reconnect = try XCTUnwrap(lifetime.begin())
        XCTAssertFalse(lifetime.accepts(consent, account: account))
        XCTAssertTrue(lifetime.accepts(reconnect, account: account))
    }

    func testAccountReplacementRejectsOldCatalogAndPlaybackCompletions() throws {
        var lifetime = AppleMusicLifetime()
        let oldAccount = UUID(), nextAccount = UUID()
        lifetime.bind(oldAccount)
        let pending = try XCTUnwrap(lifetime.begin())
        lifetime.bind(nextAccount)
        let next = try XCTUnwrap(lifetime.begin())
        XCTAssertFalse(lifetime.accepts(pending, account: oldAccount))
        XCTAssertFalse(lifetime.accepts(pending, account: nextAccount))
        XCTAssertFalse(lifetime.accepts(next, account: oldAccount))
        XCTAssertTrue(lifetime.accepts(next, account: nextAccount))
        XCTAssertFalse(lifetime.accepts(next, account: nil))
    }

    func testSignedOutAndReboundSameAccountDoNotReuseConsentLifetime() throws {
        var lifetime = AppleMusicLifetime()
        XCTAssertNil(lifetime.begin())
        let account = UUID()
        lifetime.bind(account)
        let pending = try XCTUnwrap(lifetime.begin())
        lifetime.bind(nil)
        XCTAssertNil(lifetime.begin())
        lifetime.bind(account)
        let next = try XCTUnwrap(lifetime.begin())
        XCTAssertFalse(lifetime.accepts(pending, account: account))
        XCTAssertTrue(lifetime.accepts(next, account: account))
    }

    func testExactOfficialURLsResolveOnlyCatalogIdentifiers() throws {
        func reference(_ value: String) throws -> AppleMusicCatalogReference? {
            AppleMusicCatalogReference(url: try XCTUnwrap(URL(string: value)))
        }
        XCTAssertEqual(try reference("https://music.apple.com/us/album/example/123?i=456&l=en"), .song("456"))
        XCTAssertEqual(try reference("https://music.apple.com/gb/song/example/456"), .song("456"))
        XCTAssertEqual(try reference("https://music.apple.com/album/123"), .album("123"))
        XCTAssertEqual(try reference("https://music.apple.com/us/playlist/example/pl.abc123"), .playlist("pl.abc123"))
    }

    func testPurchaseLinksImpersonationAndAmbiguousIDsAreRejected() throws {
        for value in [
            "https://itunes.apple.com/us/album/example/123",
            "https://music.apple.com.evil.example/us/album/example/123",
            "https://music.apple.com@evil.example/us/album/example/123",
            "http://music.apple.com/us/album/example/123",
            "https://user@music.apple.com/us/album/example/123",
            "https://music.apple.com:443/us/album/example/123",
            "https://music.apple.com/us/album/example/123#play",
            "https://music.apple.com/us/artist/example/123",
            "https://music.apple.com/us/album/example/no-id",
            "https://music.apple.com/us/album/example/000",
            "https://music.apple.com/us/album/example/123?i=456&i=789",
            "https://music.apple.com/us/album/example/123?i=",
            "https://music.apple.com/us/playlist/example/123",
            "https://music.apple.com/us/playlist/example/pl.test?i=123"
        ] {
            XCTAssertNil(AppleMusicCatalogReference(url: try XCTUnwrap(URL(string: value))), value)
        }
    }
}
