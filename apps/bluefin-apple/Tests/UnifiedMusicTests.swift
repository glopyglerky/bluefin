import XCTest
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

final class UnifiedMusicTests: XCTestCase {
    private func observation(provider: String = "personalLibrary") -> UnifiedMusicObservation {
        UnifiedMusicObservation(kind: "track", source: UnifiedMusicSource(provider: provider, account: "account", id: "track"),
            title: "An observed song", artists: ["Observed artist"], available: true)
    }

    func testRestrictedProviderMetadataCannotEnterNativeUnifiedAdapter() {
        XCTAssertTrue(UnifiedMusicLibraryModel.validObservation(observation()))
        XCTAssertFalse(UnifiedMusicLibraryModel.validObservation(observation(provider: "spotify")))
        XCTAssertFalse(UnifiedMusicLibraryModel.validObservation(observation(provider: "tidal")))
    }

    func testMissingArtistMetadataIsPreservedWithoutInventingAnArtist() {
        var value = observation(provider: "fileImport")
        value.artists = []
        XCTAssertTrue(UnifiedMusicLibraryModel.validObservation(value))
    }

    func testOversizedOrConflictingMetadataIsRejectedBeforeSnapshotPublication() {
        var value = observation()
        value.artists = Array(repeating: "Artist", count: 17)
        XCTAssertFalse(UnifiedMusicLibraryModel.validObservation(value))
        value = observation()
        value.identities = [UnifiedMusicIdentity(namespace: "musicbrainzRecording", id: "one"),
                            UnifiedMusicIdentity(namespace: "musicbrainzRecording", id: "two")]
        XCTAssertFalse(UnifiedMusicLibraryModel.validObservation(value))
        value = observation()
        value.album = ""
        XCTAssertFalse(UnifiedMusicLibraryModel.validObservation(value))
        value = observation()
        value.durationMs = 0
        XCTAssertFalse(UnifiedMusicLibraryModel.validObservation(value))
    }

    func testOfficialAppleIdentityRequiresExactTypedURL() throws {
        func identity(_ value: String, kind: String) -> String? {
            UnifiedMusicLibraryModel.appleIdentity(URL(string: value), kind: kind).first?.id
        }
        XCTAssertEqual(identity("https://music.apple.com/us/song/example/456", kind: "track"), "456")
        XCTAssertEqual(identity("https://music.apple.com/us/album/example/123?i=456", kind: "track"), "456")
        XCTAssertEqual(identity("https://music.apple.com/us/artist/example/789", kind: "artist"), "789")
        XCTAssertEqual(identity("https://music.apple.com/us/album/example/123", kind: "album"), "123")
        XCTAssertNil(identity("https://music.apple.com/us/album/example/123", kind: "track"))
        XCTAssertNil(identity("https://music.apple.com.evil.test/us/song/example/456", kind: "track"))
        XCTAssertNil(identity("https://user@music.apple.com/us/song/example/456", kind: "track"))
        XCTAssertNil(identity("https://music.apple.com/us/album/example/123?i=456&i=789", kind: "track"))
        XCTAssertNil(identity("https://music.apple.com/us/artist/example/000", kind: "artist"))
    }

    func testMusicIntentInputContainsOnlyTheUsersQuery() {
        let input = LocalAssistanceInput.musicIntent(query: "studio jazz albums from the 1990s")
        XCTAssertEqual(Set(input.keys), Set(["task", "query"]))
        XCTAssertEqual(input["task"] as? String, "music_intent")
        XCTAssertEqual(input["query"] as? String, "studio jazz albums from the 1990s")
        XCTAssertNil(input["items"])
        XCTAssertNil(input["history"])
        XCTAssertNil(input["provider"])
    }

    func testPreparedAssistanceRemainsCompatibleAndDecodesTypedMusicFormat() throws {
        let base: [String: Any] = [
            "ticket": ["id": 1, "generation": 1], "instructions": "Bounded instructions",
            "prompt": "User query", "maximum_response_tokens": 256, "timeout_ms": 10000,
            "provenance": ["provider": "apple_system_language_model", "on_device": true, "no_tools": true, "no_training": true, "ephemeral": true]
        ]
        let old = try JSONDecoder().decode(LocalAssistancePrepared.self, from: JSONSerialization.data(withJSONObject: base))
        XCTAssertNil(old.response_format)
        var music = base
        music["response_format"] = "music_intent"
        let prepared = try JSONDecoder().decode(LocalAssistancePrepared.self, from: JSONSerialization.data(withJSONObject: music))
        XCTAssertEqual(prepared.response_format, "music_intent")
    }
    func testProviderIdentitiesDescribeOnlyTheActualEntityKind() {
        let recording = "22222222-2222-4222-8222-222222222222"
        let release = "33333333-3333-4333-8333-333333333333"
        let input = ["MusicBrainzTrack": "11111111-1111-4111-8111-111111111111",
            "MusicBrainzRecording": recording, "MusicBrainzAlbum": release,
            "MusicBrainzArtist": "44444444-4444-4444-8444-444444444444"]
        let tracks = UnifiedMusicLibraryModel.personalIdentities(input, kind: "track")
        XCTAssertEqual(tracks.map(\.namespace), ["musicbrainzRecording"])
        XCTAssertEqual(tracks.map(\.id), [recording])
        let albums = UnifiedMusicLibraryModel.personalIdentities(input, kind: "album")
        XCTAssertEqual(albums.map(\.namespace), ["musicbrainzRelease"])
        XCTAssertEqual(albums.map(\.id), [release])
        XCTAssertTrue(UnifiedMusicLibraryModel.personalIdentities(input, kind: "playlist").isEmpty)
        XCTAssertTrue(UnifiedMusicLibraryModel.personalIdentities(["MusicBrainzTrack": recording], kind: "track").isEmpty)
        var value = observation()
        value.identities = [UnifiedMusicIdentity(namespace: "musicbrainzArtist", id: recording)]
        XCTAssertFalse(UnifiedMusicLibraryModel.validObservation(value))
        value.identities = tracks
        XCTAssertTrue(UnifiedMusicLibraryModel.validObservation(value))
    }

    func testRecommendationReplySupportsAbsentAndExplicitStaleSignalIDs() throws {
        let prior = try JSONDecoder().decode(UnifiedMusicRecommendations.self,
            from: Data(#"{"items":[],"reasons":[]}"#.utf8))
        XCTAssertEqual(prior.ignoredSignalIds ?? [], [])
        let current = try JSONDecoder().decode(UnifiedMusicRecommendations.self,
            from: Data(#"{"items":[],"reasons":[],"ignoredSignalIds":["removed-entity"]}"#.utf8))
        XCTAssertEqual(current.ignoredSignalIds, ["removed-entity"])
    }

}
