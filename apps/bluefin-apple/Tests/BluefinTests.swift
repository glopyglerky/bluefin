import XCTest
import AVFoundation
import Vision
import ImageIO
import UIKit
#if os(tvOS)
@testable import BluefinTV
#else
@testable import Bluefin
#endif

final class BluefinTests: XCTestCase {
    func testPeerBackupManifestRejectsDuplicateAndReservedAliases() throws {
        let recordAlias = [UInt8](repeating: 0xaa, count: 32)
        let block = [UInt8](repeating: 0xbb, count: 32)
        let record = BluefinStorageBackup.Record(name: "Sample.m4a", aliases: [block])
        try record.validate(excluding: recordAlias)
        let duplicate = BluefinStorageBackup.Record(name: record.name, aliases: [block, block])
        XCTAssertThrowsError(try duplicate.validate(excluding: recordAlias))
        let reserved = BluefinStorageBackup.Record(name: record.name, aliases: [recordAlias])
        XCTAssertThrowsError(try reserved.validate(excluding: recordAlias))
    }

    func testPeerBackupManifestRejectsUnsafeExportNamesAndPreservesOrder() throws {
        let first = [UInt8](repeating: 0x12, count: 32)
        let second = [UInt8](repeating: 0x34, count: 32)
        let relative = BluefinStorageBackup.Record(name: "../Sample.m4a", aliases: [first, second])
        XCTAssertThrowsError(try relative.validate(excluding: []))
        let ordered = BluefinStorageBackup.Record(name: "Sample.m4a", aliases: [second, first])
        let recovered = try JSONDecoder().decode(BluefinStorageBackup.Record.self,
            from: JSONEncoder().encode(ordered))
        try recovered.validate(excluding: [])
        XCTAssertEqual(recovered.aliases, [second, first])
    }

    @MainActor func testBrandedPasskeyQrUsesStandardAppleScannerAtDisplaySize() async throws {
        let challenge = String(repeating: "a", count: 64)
        let secret = String(repeating: "b", count: 64)
        // Fixed, inert capsule from mesh-connect's qr-preview example.
        let invitation = [
            "https://bluefin.test/web/bluefin/#bluefin-connect=MC1-9N1G2-00104-0G208-1040G-20810-40G20-81040-G208",
            "1-040G2-08104-0G208-10400-00000-00001-R2081-040G2-08104-0G208-1040G-20810-40G20-81040-G2081-040G2-08",
            "1G6-0R30C-1G60R-30C1G-60R30-C1G60-R30C1-G60R3-0C1G6-0R30C-1G610-40G20-81040-G2081-040G2-08104-0G208-",
            "1040G-20810-40G20-81040-M2GA1-850M2-GA185-0M2GA-1850M-2GA18-50M2G-A1850-M2GA1-850M2-GC1G6-0R30C-1G60",
            "R-30C1G-60R30-C1G60-R30C1-G60R3-0C1G6-0R30C-1G000-0X3AA-A4001-2RKCE-NJPCT-BE5XH-PYVKE-CNHQ8-BSH00-0G",
            "C1G-60R30-C1G60-R30C1-G60R3-0C1G6-0R30C-1G60R-30C1G-60R30-C1G20-0B6GX-3ME1S-KMBSF-E9JPR-RBS5S-JQGRB-",
            "DE1P6-ABR03-NM78X-3GECX-2YBVK-CNHPY-VK45N-S6AV3-1F4Q6-AY31D-NR6RS-9F082-C0002-048N2-1H004-6VG00-0000",
            "0-00000-00000-01258-STSCD-B6NJM-AKT"
        ].joined()
        let cases: [(name: String, payload: String, widths: [Int])] = [
            ("server", "https://bluefin.test/web/bluefin/", [320]),
            ("passkey", "https://bluefin.test/Bluefin/Accounts/Passkey#0123456789abcdef0123456789abcdef", [320]),
            ("mesh-passkey", "https://bluefin.test/Bluefin/Accounts/Mesh/Passkey#\(challenge).\(secret)", [320, 640, 960]),
            ("invitation", invitation, [640, 960])
        ]
        for appearance in BluefinQrAppearance.allCases {
            for sample in cases {
                let rendered = try await RustBridge.qrPresentation(for: sample.payload, appearance: appearance)
                let image = rendered.image
                let originalSource = try XCTUnwrap(CGImageSourceCreateWithData(rendered.png as CFData, nil))
                var candidates = [image, try XCTUnwrap(CGImageSourceCreateImageAtIndex(originalSource, 0, nil))]
                #if !os(tvOS)
                let shareItem = BluefinQrPngShareItem(png: rendered.png)
                let activity = UIActivityViewController(activityItems: [shareItem], applicationActivities: nil)
                XCTAssertEqual(shareItem.activityViewControllerPlaceholderItem(activity) as? Data, rendered.png)
                XCTAssertEqual(shareItem.activityViewController(activity, itemForActivityType: nil) as? Data, rendered.png)
                XCTAssertEqual(shareItem.activityViewController(activity, dataTypeIdentifierForActivityType: nil), "public.png")
                #endif
                for width in sample.widths {
                    let height = max(1, Int((Double(image.height) * Double(width) / Double(image.width)).rounded()))
                    let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height,
                        bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
                        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
                    context.interpolationQuality = .none
                    context.draw(image, in: CGRect(x: 0, y: 0, width: CGFloat(width), height: CGFloat(height)))
                    candidates.append(try XCTUnwrap(context.makeImage()))
                }
                // Also qualify downstream UIImage PNG export at source resolution.
                let png = try XCTUnwrap(UIImage(cgImage: image).pngData())
                let source = try XCTUnwrap(CGImageSourceCreateWithData(png as CFData, nil))
                let exported = try XCTUnwrap(CGImageSourceCreateImageAtIndex(source, 0, nil))
                XCTAssertEqual(exported.width, image.width)
                XCTAssertEqual(exported.height, image.height)
                candidates.append(exported)
                for candidate in candidates {
                    let scan = VNDetectBarcodesRequest()
                    scan.symbologies = [.qr]
                    try VNImageRequestHandler(cgImage: candidate, options: [:]).perform([scan])
                    XCTAssertEqual(scan.results?.compactMap(\.payloadStringValue), [sample.payload],
                        "\(sample.name), \(appearance.rawValue), \(candidate.width) pixels")
                }
            }
        }
    }

    @MainActor func testLocalAssistanceUsesTheNativeBridgeWithoutNetworkFields() async throws {
        let context = UUID().uuidString
        let input = ["task": "playback", "status": "paused"]
        let prepared: LocalAssistancePrepared = try await RustBridge.call(
            "localAssistPrepare", fields: ["context_generation": context, "input": input])
        XCTAssertTrue(prepared.provenance.admitted)
        let result: LocalAssistanceResult = try await RustBridge.call(
            "localAssistComplete", fields: ["context_generation": context, "ticket": prepared.ticket.fields,
                "model_output": #"{"items":[],"sentences":[0]}"#])
        XCTAssertEqual(result.excerpts, ["Playback is paused."])

        let pending: LocalAssistancePrepared = try await RustBridge.call(
            "localAssistPrepare", fields: ["context_generation": context, "input": input])
        let _: EmptyValue = try await RustBridge.call(
            "localAssistCancel", fields: ["context_generation": context, "ticket": pending.ticket.fields])
        do {
            let _: LocalAssistanceResult = try await RustBridge.call(
                "localAssistComplete", fields: ["context_generation": context, "ticket": pending.ticket.fields,
                    "model_output": #"{"items":[],"sentences":[0]}"#])
            XCTFail("A cancelled local request accepted a completion.")
        } catch let error as BluefinError {
            XCTAssertEqual(error.localizedDescription, "This local assistance request is no longer current.")
        }
    }

    @MainActor func testBundledPreviewIsOriginalLocalAndDecodable() async throws {
        XCTAssertFalse(MediaItem.preview.isEmpty)
        for item in MediaItem.preview {
            let url = try XCTUnwrap(item.previewURL, "Preview video is missing from the built app")
            XCTAssertTrue(url.isFileURL)
            let asset = AVURLAsset(url: url)
            let playable = try await asset.load(.isPlayable)
            let duration = try await asset.load(.duration)
            XCTAssertTrue(playable)
            XCTAssertEqual(duration.seconds, 30, accuracy: 0.1)
        }
        let audioURL = try XCTUnwrap(MediaItem.previewAudio.previewURL, "Preview audio is missing from the built app")
        XCTAssertTrue(audioURL.isFileURL)
        let audio = try AVAudioFile(forReading: audioURL)
        XCTAssertEqual(audio.fileFormat.streamDescription.pointee.mFormatID, kAudioFormatAppleLossless)
        XCTAssertEqual(audio.fileFormat.channelCount, 1)
        XCTAssertNotNil(Bundle.main.url(forResource: "PrivacyInfo", withExtension: "xcprivacy"))
    }
    func testEpisodeMetadataAndResumeTicks() throws {
        let data = Data(#"{"Id":"episode-1","Name":"Arrival","Type":"Episode","SeriesName":"A show","ParentIndexNumber":2,"IndexNumber":4,"RunTimeTicks":18000000000,"UserData":{"PlaybackPositionTicks":4500000000}}"#.utf8)
        let item = try JSONDecoder().decode(MediaItem.self, from: data)
        XCTAssertEqual(item.subtitle, "A show · S2 E4")
        XCTAssertEqual(item.progress, 0.25, accuracy: 0.0001)
        XCTAssertFalse(item.isContainer)
    }
    func testServerStateCannotProduceInvalidProgress() throws {
        for (duration, position, expected) in [(0, 20, 0.0), (100, -10, 0.0), (100, 200, 1.0)] {
            let data = Data("{\"Id\":\"item\",\"RunTimeTicks\":\(duration),\"UserData\":{\"PlaybackPositionTicks\":\(position)}}".utf8)
            XCTAssertEqual(try JSONDecoder().decode(MediaItem.self, from: data).progress, expected)
        }
    }
    func testFolderAndSeriesNavigateInsteadOfPlaying() throws {
        for kind in ["Series", "Season", "MusicAlbum", "Playlist", "CollectionFolder"] {
            let data = Data("{\"Id\":\"item\",\"Type\":\"\(kind)\"}".utf8)
            XCTAssertTrue(try JSONDecoder().decode(MediaItem.self, from: data).isContainer)
        }
    }
    func testRustBridgeRejectsForeignCredentialsAndUnknownOperations() async throws {
        do {
            let _: EmptyValue = try await RustBridge.call("info", fields: ["server": "https://user:secretnotallowedxyz@example.com"])
            XCTFail("Credential-bearing server URLs must be rejected")
        } catch { XCTAssertFalse(error.localizedDescription.contains("secretnotallowedxyz")) }
        do {
            let _: EmptyValue = try await RustBridge.call("invalid_operation", fields: ["server": "https://example.com"])
            XCTFail("Unknown operations must be rejected")
        } catch { XCTAssertFalse(error.localizedDescription.isEmpty) }
    }
}


@MainActor final class MeshReconnectTargetTests: XCTestCase {
    private let userId = "423f3461-3b7b-46ae-83d6-034c11a78c13"

    func testOnlyTheSameHTTPSOriginAndAccountCanReplaceTheSession() throws {
        let session = AccountSession(server: "https://Example.com/", token: "", userId: userId,
            username: "Fixture", deviceId: "fixture", allowHttp: false)
        let target = try XCTUnwrap(MeshReconnectTarget(session: session))
        XCTAssertTrue(target.matches(origin: "https://example.com:443", userId: "423F34613B7B46AE83D6034C11A78C13"))
        XCTAssertFalse(target.matches(origin: "https://example.org", userId: userId))
        XCTAssertFalse(target.matches(origin: "https://example.com:8443", userId: userId))
        XCTAssertFalse(target.matches(origin: "https://example.com@other.example", userId: userId))
        XCTAssertFalse(target.matches(origin: "https://example.com/other", userId: userId))
        XCTAssertFalse(target.matches(origin: "https://example.com", userId: "dfdf0edd-a104-42af-9bea-25c61cbd043f"))
    }

    func testHTTPAndAlreadyPairedSessionsAreIneligible() {
        var session = AccountSession(server: "http://example.com", token: "", userId: userId,
            username: "Fixture", deviceId: "fixture", allowHttp: true)
        XCTAssertNil(MeshReconnectTarget(session: session))
        session.server = "https://example.com"
        session.meshSessionId = "existing-mesh-session"
        XCTAssertNil(MeshReconnectTarget(session: session))
    }

    func testTheBridgeCanKeepExistingLocalAccountSpelling() {
        var session = AccountSession(server: "https://example.com:443/", token: "", userId: userId,
            username: "Fixture", deviceId: "fixture", allowHttp: false)
        let mesh = MeshSavedSession(serverAddress: .null, sessionId: "fixture-session", deviceSeed: "",
            apiOrigin: "https://example.com", deviceId: "fixture", userId: "423F34613B7B46AE83D6034C11A78C13")
        XCTAssertTrue(MeshReconnectTarget.sameAccount(session, as: mesh))
        session.server = "https://example.com/other-library"
        XCTAssertFalse(MeshReconnectTarget.sameAccount(session, as: mesh))
    }
    private func pinnedAddress(endpoint: Int64 = 1, certificate: Int64 = 2, relay: String = "https://relay.example/") -> MeshJSON {
        .object(["endpoint_id": .array(Array(repeating: .integer(endpoint), count: 32)),
            "server_certificate_sha256": .array(Array(repeating: .integer(certificate), count: 32)),
            "service": .string("bluefin/connect/1"),
            "relay_urls": .array([.string(relay)])])
    }

    func testPinnedNASDigestMatchesRustAndIgnoresRouteHints() throws {
        let digest = try XCTUnwrap(MeshServerIdentity.digest(pinnedAddress()))
        XCTAssertEqual(digest, "a9979b6ead97297f8a355d5c4f413ef03e6884323c0cb72ed8f1fac4ce42d0ae")
        XCTAssertEqual(MeshServerIdentity.digest(pinnedAddress(relay: "https://other-relay.example/")), digest)
        XCTAssertNotEqual(MeshServerIdentity.digest(pinnedAddress(endpoint: 3)), digest)
        XCTAssertNotEqual(MeshServerIdentity.digest(pinnedAddress(certificate: 4)), digest)
    }

    func testSharedPasskeyOriginAndUserCannotMergeDifferentNASNamespaces() throws {
        var first = AccountSession(server: "https://accounts.example", token: "", userId: userId,
            username: "Fixture", deviceId: "same-device", allowHttp: false)
        first.meshSessionId = "same-session"
        first.meshServerIdentity = try XCTUnwrap(MeshServerIdentity.digest(pinnedAddress()))
        var second = first
        second.meshServerIdentity = try XCTUnwrap(MeshServerIdentity.digest(pinnedAddress(endpoint: 3)))
        XCTAssertNotEqual(OfflineLibrary.identity(first), OfflineLibrary.identity(second))
        XCTAssertNotEqual(NativeIntegrations.identity(first), NativeIntegrations.identity(second))
        let current = MeshSavedSession(serverAddress: pinnedAddress(), sessionId: "same-session", deviceSeed: "",
            apiOrigin: "https://accounts.example", deviceId: "same-device", userId: userId)
        XCTAssertTrue(MeshReconnectTarget.sameAccount(first, as: current))
        XCTAssertFalse(MeshReconnectTarget.sameAccount(second, as: current))
    }

    func testOldMeshNamespaceIsIsolatedWithoutGuessingANASIdentity() {
        var first = AccountSession(server: "https://accounts.example", token: "", userId: userId,
            username: "Fixture", deviceId: "first-device", allowHttp: false)
        first.meshSessionId = "first-session"
        var second = first
        second.meshSessionId = "second-session"
        second.deviceId = "second-device"
        XCTAssertNotEqual(OfflineLibrary.identity(first), OfflineLibrary.identity(second))
        var legacy = first
        legacy.meshSessionId = nil
        XCTAssertNotEqual(OfflineLibrary.identity(first), OfflineLibrary.identity(legacy))
    }

    func testOnlyExactAuthenticatedIssuedInvitationCanBindLegacyConversion() throws {
        let session = AccountSession(server: "https://library.example", token: "existing", userId: userId,
            username: "Fixture", deviceId: "fixture", allowHttp: false)
        let original = try XCTUnwrap(MeshReconnectTarget(session: session))
        XCTAssertFalse(original.isBoundToIssuedInvitation)
        XCTAssertFalse(original.acceptsInvitation("untrusted"))
        let bound = original.bindingIssuedInvitation("issued-by-current-account")
        XCTAssertTrue(bound.isBoundToIssuedInvitation)
        XCTAssertTrue(bound.acceptsInvitation("issued-by-current-account"))
        XCTAssertFalse(bound.acceptsInvitation("untrusted"))
        XCTAssertTrue(bound.represents(session))
        XCTAssertTrue(bound.matches(origin: "https://accounts.example", userId: userId))
        XCTAssertFalse(bound.matches(origin: "https://accounts.example", userId: "dfdf0edd-a104-42af-9bea-25c61cbd043f"))
        let restored = try JSONDecoder().decode(MeshReconnectTarget.self, from: JSONEncoder().encode(bound))
        XCTAssertEqual(restored, bound)
    }

}

/// These fixtures hold the same task used by the real decoder/FFI. They exercise
/// presentation ownership without opening a system sheet or changing saved accounts.
@MainActor final class MeshPairingPresentationTests: XCTestCase {
    private var preview: MeshInvitePreview {
        MeshInvitePreview(code: "synthetic-local-invitation", link: "bluefin://synthetic",
            expiresAtUnixMs: 1, intent: "login", accountLinked: true, singleUse: true,
            service: "bluefin/connect/1")
    }

    private var deviceApprovalPreview: MeshInvitePreview {
        MeshInvitePreview(code: "synthetic-device-approval", link: "bluefin://synthetic",
            expiresAtUnixMs: UInt64(Date().addingTimeInterval(240).timeIntervalSince1970 * 1_000),
            intent: "device_approval", accountLinked: true, singleUse: true, service: "bluefin/connect/1")
    }

    private var deviceRequestPreview: MeshInvitePreview {
        MeshInvitePreview(code: "synthetic-public-device-request", link: "bluefin://synthetic",
            expiresAtUnixMs: UInt64(Date().addingTimeInterval(290).timeIntervalSince1970 * 1_000),
            intent: "device_request", accountLinked: false, singleUse: false,
            service: "bluefin/device-approval-request/1", recipientFingerprint: String(repeating: "a", count: 64),
            deviceLabel: "Living room TV")
    }

    private func issuerStore() throws -> LibraryStore {
        let reference = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased() +
            UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
        let address: MeshJSON = .object([
            "endpoint_id": .array(Array(repeating: .integer(1), count: 32)),
            "server_certificate_sha256": .array(Array(repeating: .integer(2), count: 32)),
            "service": .string("bluefin/connect/1"), "relay_urls": .array([]),
            "direct_addresses": .array([.string("127.0.0.1:1")])])
        let connection = MeshSavedSession(serverAddress: address, sessionId: reference,
            deviceSeed: String(repeating: "b", count: 64), apiOrigin: "https://accounts.example",
            deviceId: "fixture-issuer", userId: String(repeating: "1", count: 32))
        var session = AccountSession(server: connection.apiOrigin, token: "", userId: connection.userId,
            username: "Current account", deviceId: connection.deviceId, allowHttp: false)
        session.meshSessionId = reference
        session.meshServerIdentity = connection.serverIdentity
        session.companionGeneration = UUID()
        let store = LibraryStore(loadSession: { session }, loadConnection: { _ in connection })
        _ = try XCTUnwrap(store.session, store.error ?? "The protected issuer fixture was not admitted")
        return store
    }

    func testApprovedDeviceImportsAutomaticallyAndReplaysTheExactSavedRequest() async throws {
        for source in ["text", "camera", "image", "deepLink"] {
            let expected = deviceApprovalPreview
            var saved: MeshPending?, sent: [MeshJSON] = []
            var keys = 0
            var io = MeshPairingIO()
            io.preflight = { XCTFail("Device approval does not open an Apple passkey ceremony") }
            io.createIdentity = { XCTFail("Approval must reuse the installation key"); throw CancellationError() }
            io.installationIdentity = {
                keys += 1
                return MeshIdentity(deviceSeed: "installation-key", deviceId: "installation-id",
                    beginRequestId: "unused-begin", finishRequestId: "unused-finish")
            }
            io.newFinishRequestId = { "durable-enrollment-id" }
            io.save = { saved = $0 }
            io.load = { saved }
            io.decodeImage = { _ in expected }
            io.deviceApproval = { fields in
                XCTAssertEqual(saved?.identity.finishRequestId, "durable-enrollment-id")
                XCTAssertEqual(saved?.code, expected.code, "Persist before sending a capability")
                sent.append(try MeshJSON.from(fields))
                throw BluefinError.message("Reply lost")
            }
            let model = MeshPairingModel(io: io) { _ in expected }
            let owner = UUID(), store = LibraryStore(loadSession: { nil })
            XCTAssertTrue(model.claimPresentation(owner))
            if source == "image" {
                try await XCTUnwrap(model.decodeImage(Data([1]), owner: owner, store: store)).value
            } else {
                try await XCTUnwrap(model.decode(source, owner: owner, linkAutomatically: true, store: store)).value
            }
            XCTAssertEqual(sent.count, 1, source)
            XCTAssertEqual(keys, 1)
            try await XCTUnwrap(model.resume(owner: owner)).value
            XCTAssertEqual(sent.count, 1, "Quiet restoration cannot invoke another enrollment or Apple passkey flow")
            try await XCTUnwrap(model.resume(owner: owner, store: store)).value
            XCTAssertEqual(sent.count, 2)
            XCTAssertEqual(sent[0], sent[1], "Lost replies preserve the exact key, code, request ID and label")
            XCTAssertEqual(keys, 1, "Retry cannot replace the enrolled installation key")
            model.releasePresentation(owner)
        }
    }

    func testDeviceApprovalCannotSendBeforeItsProtectedJournalIsSaved() async throws {
        let expected = deviceApprovalPreview
        var io = MeshPairingIO()
        io.installationIdentity = { MeshIdentity(deviceSeed: "key", deviceId: "id", beginRequestId: "begin", finishRequestId: "old") }
        io.newFinishRequestId = { "new" }
        io.save = { _ in throw BluefinError.message("Protected storage unavailable") }
        io.deviceApproval = { _ in XCTFail("An unsaved approval cannot be sent"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.decode("code", owner: owner, store: LibraryStore(loadSession: { nil }))).value
        XCTAssertNil(model.pending)
        XCTAssertEqual(model.problem, "Protected storage unavailable")
        model.releasePresentation(owner)
    }

    func testRetiredApprovalPresentationKeepsItsReceiptWithoutAdoptingAnAccount() async throws {
        let expected = deviceApprovalPreview, entered = expectation(description: "Enrollment sent")
        var reply: CheckedContinuation<MeshDeviceApprovalResult, Never>?
        var saved: MeshPending?
        var io = MeshPairingIO()
        io.installationIdentity = { MeshIdentity(deviceSeed: "key", deviceId: "id", beginRequestId: "begin", finishRequestId: "old") }
        io.newFinishRequestId = { "same-request" }
        io.save = { saved = $0 }
        io.deviceApproval = { _ in await withCheckedContinuation { reply = $0; entered.fulfill() } }
        io.acceptSession = { _, _, _, _, _ in XCTFail("A retired window cannot adopt a returned account") }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        let work = try XCTUnwrap(model.decode("code", owner: owner, store: LibraryStore(loadSession: { nil })))
        await fulfillment(of: [entered], timeout: 5)
        model.releasePresentation(owner)
        let completed = MeshCompletion(kind: "session", id: "receipt", userId: "account", apiOrigin: "https://accounts.example")
        reply?.resume(returning: MeshDeviceApprovalResult(kind: "session", session: completed,
            serverAddress: .object(["service": .string("bluefin/connect/1")])))
        reply = nil
        await work.value
        XCTAssertEqual(saved?.completion?.id, "receipt")
        XCTAssertNotNil(saved?.deviceApprovalAddress)
        XCTAssertNil(saved?.code)
        XCTAssertNil(model.presentationOwner)
    }

    func testAccountChangeDuringInstallationKeyLookupCannotSpendApproval() async throws {
        let expected = deviceApprovalPreview, entered = expectation(description: "Installation key loading")
        var reply: CheckedContinuation<MeshIdentity, Never>?
        var saved: MeshPending?
        var io = MeshPairingIO()
        io.installationIdentity = { await withCheckedContinuation { reply = $0; entered.fulfill() } }
        io.newFinishRequestId = { "request" }
        io.save = { saved = $0 }
        io.deviceApproval = { _ in XCTFail("A changed account cannot spend approval"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID(), store = LibraryStore(loadSession: { nil })
        XCTAssertTrue(model.claimPresentation(owner))
        let work = try XCTUnwrap(model.decode("code", owner: owner, store: store))
        await fulfillment(of: [entered], timeout: 5)
        store.explore()
        reply?.resume(returning: MeshIdentity(deviceSeed: "key", deviceId: "id", beginRequestId: "begin", finishRequestId: "old"))
        reply = nil
        await work.value
        XCTAssertNil(saved)
        XCTAssertNil(model.pending)
        model.releasePresentation(owner)
    }

    func testImportedDeviceRequestRequiresExplicitApprovalFromTheSignedInIssuer() async throws {
        let expected = deviceRequestPreview, store = try issuerStore()
        var approvals = 0
        var io = MeshPairingIO()
        io.load = { nil }
        io.issueDeviceApproval = { session, code in
            approvals += 1
            XCTAssertEqual(session.meshSessionId, store.session?.meshSessionId)
            XCTAssertEqual(code, expected.code)
            return MeshIssuedInvite(code: "approved", link: "https://accounts.example/#bluefin-connect=approved",
                expiresAtUnixMs: UInt64(Date().addingTimeInterval(240).timeIntervalSince1970 * 1_000),
                intent: "device_approval", singleUse: true, handle: String(repeating: "c", count: 64))
        }
        io.acceptSession = { _, _, _, _, _ in XCTFail("Issuing approval cannot enroll the issuer") }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        XCTAssertTrue(model.restore(owner: owner, reconnectTarget: nil, reconnectContext: nil, peerOnly: true))
        try await XCTUnwrap(model.decode("request", owner: owner, linkAutomatically: true, store: store)).value
        XCTAssertEqual(approvals, 0, "An untrusted code cannot authorize its own request")
        XCTAssertNotNil(model.preview)
        try await XCTUnwrap(model.begin(store: store, owner: owner)).value
        XCTAssertEqual(approvals, 0, "Generic Connect is not an issuer approval action")
        try await XCTUnwrap(model.approveDevice(store: store, owner: owner)).value
        XCTAssertEqual(approvals, 1)
        XCTAssertEqual(model.approvalInvitation?.code, "approved")
        XCTAssertEqual(model.approvedDeviceLabel, "Living room TV")
        XCTAssertNil(model.pending)
        model.releasePresentation(owner)
    }

    func testChangedIssuerAccountCannotPublishALateApprovalCode() async throws {
        let expected = deviceRequestPreview, store = try issuerStore()
        let entered = expectation(description: "Issuer approval sent")
        var reply: CheckedContinuation<MeshIssuedInvite, Never>?
        var io = MeshPairingIO()
        io.issueDeviceApproval = { _, _ in await withCheckedContinuation { reply = $0; entered.fulfill() } }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.decode("request", owner: owner, store: store)).value
        let work = try XCTUnwrap(model.approveDevice(store: store, owner: owner))
        await fulfillment(of: [entered], timeout: 5)
        store.explore()
        reply?.resume(returning: MeshIssuedInvite(code: "late", link: "https://accounts.example/#bluefin-connect=late",
            expiresAtUnixMs: UInt64(Date().addingTimeInterval(240).timeIntervalSince1970 * 1_000),
            intent: "device_approval", singleUse: true, handle: String(repeating: "d", count: 64)))
        reply = nil
        await work.value
        XCTAssertNil(model.approvalInvitation)
        XCTAssertNil(model.approvedDeviceLabel)
        model.releasePresentation(owner)
    }

    func testPickerResultWaitsForItsDismissalAndCannotBeConsumedTwice() async throws {
        let owner = UUID(), store = LibraryStore(loadSession: { nil })
        let handoff = MeshInputHandoff()
        let ticket = handoff.begin(presentation: owner, account: store.accountContext)
        let expected = preview
        var claims = 0, prompts = 0
        var io = MeshPairingIO()
        io.preflight = {}
        io.validatePasskey = { _, _ in }
        io.decodeImage = { _ in expected }
        io.createIdentity = { MeshIdentity(deviceSeed: "device", deviceId: "device",
            beginRequestId: "begin", finishRequestId: "finish") }
        io.save = { _ in }
        io.begin = { _ in
            claims += 1
            return MeshBeginResponse(challengeId: "claim", expiresAtUnixMs: 1, passkey: .null,
                deviceProofMessage: "proof", serverAddress: .null, apiOrigin: "https://accounts.example")
        }
        io.passkeyOptions = { _ in MeshPasskeyOptions(kind: "assertion", username: nil,
            rpId: "accounts.example", origin: "https://accounts.example", publicKey: .null) }
        io.authenticate = { _ in prompts += 1; throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in expected }
        XCTAssertTrue(model.claimPresentation(owner))
        XCTAssertTrue(handoff.receive(.image(Data([1])), from: ticket))
        XCTAssertFalse(handoff.receive(.image(Data([2])), from: ticket))
        XCTAssertEqual(claims, 0)
        XCTAssertEqual(prompts, 0, "The picker still owns presentation")
        let input = try XCTUnwrap(handoff.dismissed(ticket, presentation: owner, account: store.accountContext))
        guard case .image(let bytes) = input else { return XCTFail("The selected image changed") }
        try await XCTUnwrap(model.decodeImage(bytes, owner: owner, store: store)).value
        XCTAssertEqual(claims, 1)
        XCTAssertEqual(prompts, 1)
        XCTAssertNil(handoff.dismissed(ticket, presentation: owner, account: store.accountContext))
        try await XCTUnwrap(model.decodeImage(bytes, owner: owner, store: store)).value
        XCTAssertEqual(claims, 1, "A pending claim cannot be replaced by another import")
        XCTAssertEqual(prompts, 1)
        model.releasePresentation(owner)
    }

    func testPickerRetirementAndAccountChangeRejectLateResults() throws {
        let handoff = MeshInputHandoff(), owner = UUID(), account = UUID()
        let original = handoff.begin(presentation: owner, account: account)
        XCTAssertTrue(handoff.receive(.code("original"), from: original))
        handoff.retire(owner)
        XCTAssertFalse(handoff.receive(.code("late"), from: original))
        XCTAssertNil(handoff.dismissed(original, presentation: owner, account: account))

        let current = handoff.begin(presentation: owner, account: account)
        XCTAssertTrue(handoff.receive(.image(Data([1])), from: current))
        XCTAssertNil(handoff.dismissed(original, presentation: owner, account: account),
            "An old dismissal cannot consume the current picker")
        XCTAssertNil(handoff.dismissed(current, presentation: owner, account: UUID()),
            "A changed account cannot authorize the captured selection")
        XCTAssertNil(handoff.dismissed(current, presentation: owner, account: account))
    }

    func testInvalidImageNeverClaimsOrPrompts() async throws {
        var io = MeshPairingIO()
        io.decodeImage = { _ in throw BluefinError.message("Invalid invitation image") }
        io.createIdentity = { XCTFail("An invalid image cannot create authority"); throw CancellationError() }
        io.begin = { _ in XCTFail("An invalid image cannot spend a code"); throw CancellationError() }
        io.authenticate = { _ in XCTFail("An invalid image cannot prompt"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in throw CancellationError() }
        let owner = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.decodeImage(Data([1]), owner: owner,
            store: LibraryStore(loadSession: { nil }))).value
        XCTAssertNil(model.pending)
        XCTAssertNil(model.preview)
        XCTAssertEqual(model.problem, "Invalid invitation image")
        model.releasePresentation(owner)
    }

    func testRetirementBetweenImageDecodeAndPresentationCannotClaimOrPrompt() async throws {
        let entered = expectation(description: "Image decode started")
        var reply: CheckedContinuation<MeshInvitePreview, Never>?
        var io = MeshPairingIO()
        io.decodeImage = { _ in await withCheckedContinuation { reply = $0; entered.fulfill() } }
        io.createIdentity = { XCTFail("A retired image cannot create authority"); throw CancellationError() }
        io.begin = { _ in XCTFail("A retired image cannot spend a code"); throw CancellationError() }
        io.authenticate = { _ in XCTFail("A retired image cannot prompt"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in throw CancellationError() }
        let owner = UUID(), store = LibraryStore(loadSession: { nil })
        XCTAssertTrue(model.claimPresentation(owner))
        let work = try XCTUnwrap(model.decodeImage(Data([1]), owner: owner, store: store))
        await fulfillment(of: [entered], timeout: 5)
        XCTAssertNil(model.decodeImage(Data([2]), owner: owner, store: store),
            "A second import cannot overlap the current owner")
        model.releasePresentation(owner)
        reply?.resume(returning: preview)
        reply = nil
        await work.value
        XCTAssertNil(model.pending)
        XCTAssertNil(model.preview)
        XCTAssertNil(model.presentationOwner)
    }

    func testAccountChangeDuringCodeDecodeCannotSpendTheInvitation() async throws {
        let entered = expectation(description: "Code decode started")
        var reply: CheckedContinuation<MeshInvitePreview, Never>?
        var io = MeshPairingIO()
        io.createIdentity = { XCTFail("A changed account cannot create authority"); throw CancellationError() }
        io.begin = { _ in XCTFail("A changed account cannot claim"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in
            await withCheckedContinuation { reply = $0; entered.fulfill() }
        }
        let owner = UUID(), store = LibraryStore(loadSession: { nil })
        XCTAssertTrue(model.claimPresentation(owner))
        let work = try XCTUnwrap(model.decode("original", owner: owner, store: store))
        await fulfillment(of: [entered], timeout: 5)
        store.explore()
        reply?.resume(returning: preview)
        reply = nil
        await work.value
        XCTAssertNil(model.pending)
        model.releasePresentation(owner)
    }

    #if !os(tvOS)
    func testConnectPromptsForEveryInvitationInputAndResumesWithoutAnotherClaim() async throws {
        for source in ["text", "camera", "image", "deepLink"] {
            let expected = preview
            let options = MeshPasskeyOptions(kind: "assertion", username: nil,
                rpId: "accounts.example", origin: "https://accounts.example", publicKey: .null)
            var saved: MeshPending?
            var identities = 0, claims = 0, prompts = 0
            var io = MeshPairingIO()
            io.preflight = {}
            io.validatePasskey = { _, _ in }
            io.decodeImage = { _ in expected }
            io.createIdentity = {
                identities += 1
                return MeshIdentity(deviceSeed: "fixture-device", deviceId: "fixture",
                    beginRequestId: "same-begin", finishRequestId: "same-finish")
            }
            io.load = { saved }
            io.save = { saved = $0 }
            io.clear = { saved = nil }
            io.begin = { fields in
                claims += 1
                XCTAssertEqual(fields["requestId"] as? String, "same-begin")
                return MeshBeginResponse(challengeId: "same-challenge", expiresAtUnixMs: 1,
                    passkey: .null,
                    deviceProofMessage: "same-proof", serverAddress: .null, apiOrigin: "https://accounts.example")
            }
            io.passkeyOptions = { fields in
                XCTAssertEqual(fields["challengeId"] as? String, "same-challenge")
                XCTAssertNil(fields["password"])
                return options
            }
            io.authenticate = { actual in
                prompts += 1
                XCTAssertEqual(actual, options)
                throw CancellationError()
            }
            let model = MeshPairingModel(io: io) { _ in expected }
            let owner = UUID(), store = LibraryStore()
            XCTAssertTrue(model.claimPresentation(owner))
            XCTAssertTrue(model.restore(owner: owner, reconnectTarget: nil, reconnectContext: nil))
            let decode: Task<Void, Never>?
            if source == "image" { decode = model.decodeImage(Data([1]), owner: owner, store: store) }
            else { decode = model.decode(source, owner: owner, linkAutomatically: true, store: store) }
            try await XCTUnwrap(decode).value
            XCTAssertEqual(prompts, 1, "A deliberate \(source) input continues the same native Connect flow")
            XCTAssertEqual(claims, 1)
            XCTAssertEqual(identities, 1)
            XCTAssertNil(saved?.code, "The spent invitation must not be reused")
            XCTAssertEqual(saved?.begin?.challengeId, "same-challenge")
            XCTAssertNil(model.problem, "Cancel is resumable, not an automatic retry")
            try await XCTUnwrap(model.resume(owner: owner)).value
            XCTAssertEqual(prompts, 1, "Restoring a screen must not reopen a canceled prompt")
            try await XCTUnwrap(model.resume(owner: owner, store: store)).value
            XCTAssertEqual(prompts, 2, "An explicit Resume reopens the same ceremony")
            XCTAssertEqual(claims, 1)
            XCTAssertEqual(identities, 1)
            model.releasePresentation(owner)
            let reopened = MeshPairingModel(io: io) { _ in expected }
            let nextOwner = UUID()
            XCTAssertTrue(reopened.claimPresentation(nextOwner))
            XCTAssertTrue(reopened.restore(owner: nextOwner, reconnectTarget: nil, reconnectContext: nil))
            try await XCTUnwrap(reopened.resume(owner: nextOwner)).value
            XCTAssertEqual(prompts, 2, "A recreated screen retains custody without prompting")
            XCTAssertEqual(reopened.pending?.identity.beginRequestId, "same-begin")
            reopened.releasePresentation(nextOwner)
        }
    }

    func testFailedDurableSaveNeverClaimsOrOpensSignIn() async throws {
        let expected = preview
        var io = MeshPairingIO()
        io.preflight = {}
        io.validatePasskey = { _, _ in }
        io.createIdentity = {
            MeshIdentity(deviceSeed: "fixture", deviceId: "fixture", beginRequestId: "begin", finishRequestId: "finish")
        }
        io.save = { _ in throw BluefinError.message("Protected storage unavailable") }
        io.begin = { _ in XCTFail("An unsaved request cannot claim an invitation"); throw CancellationError() }
        io.authenticate = { _ in XCTFail("An unsaved request cannot open sign-in"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.decode("fixture", owner: owner)).value
        try await XCTUnwrap(model.begin(store: LibraryStore(), owner: owner)).value
        XCTAssertNil(model.pending)
        XCTAssertEqual(model.problem, "Protected storage unavailable")
        model.releasePresentation(owner)
    }

    func testDismissedConnectKeepsClaimReceiptWithoutOpeningNativePrompt() async throws {
        let expected = preview, entered = expectation(description: "Begin sent")
        var receipt: CheckedContinuation<MeshBeginResponse, Never>?
        var saved: MeshPending?
        var io = MeshPairingIO()
        io.preflight = {}
        io.validatePasskey = { _, _ in }
        io.createIdentity = {
            MeshIdentity(deviceSeed: "fixture", deviceId: "fixture", beginRequestId: "same-begin", finishRequestId: "finish")
        }
        io.save = { saved = $0 }
        io.begin = { _ in await withCheckedContinuation { receipt = $0; entered.fulfill() } }
        io.authenticate = { _ in XCTFail("A dismissed screen cannot open authentication"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.decode("fixture", owner: owner)).value
        let work = try XCTUnwrap(model.begin(store: LibraryStore(), owner: owner))
        await fulfillment(of: [entered], timeout: 5)
        model.releasePresentation(owner)
        receipt?.resume(returning: MeshBeginResponse(challengeId: "claimed", expiresAtUnixMs: 1,
            passkey: .null, deviceProofMessage: "proof", serverAddress: .null, apiOrigin: "https://accounts.example"))
        receipt = nil
        await work.value
        XCTAssertEqual(saved?.begin?.challengeId, "claimed")
        XCTAssertNil(saved?.code)
        XCTAssertNil(model.presentationOwner)
    }
    #endif

    func testFirstPasskeyVerifiesAccountInAppAndRetriesExactFinishWithoutAnotherPrompt() async throws {
        let expected = preview
        var saved: MeshPending?
        var optionsRequests = 0, prompts = 0, preparations = 0, finishes = 0
        let credential: MeshJSON = .object(["id": .string("native-credential"), "type": .string("public-key")])
        let exact: MeshJSON = .object(["requestId": .string("same-finish"), "signature": .string("saved-signature")])
        var io = MeshPairingIO()
        io.preflight = {}
        io.validatePasskey = { _, _ in }
        io.createIdentity = { MeshIdentity(deviceSeed: "same-device", deviceId: "same-device",
            beginRequestId: "same-begin", finishRequestId: "same-finish") }
        io.save = { saved = $0 }
        io.begin = { _ in MeshBeginResponse(challengeId: "same-challenge", expiresAtUnixMs: 1,
            passkey: .null, deviceProofMessage: "same-proof", serverAddress: .null, apiOrigin: "https://accounts.example") }
        io.passkeyOptions = { fields in
            optionsRequests += 1
            XCTAssertEqual(fields["challengeId"] as? String, "same-challenge")
            let verified = fields["password"] as? String == "account-password"
            return MeshPasskeyOptions(kind: verified ? "registration" : "account_verification", username: "Current account",
                rpId: "accounts.example", origin: "https://accounts.example", publicKey: .null)
        }
        io.authenticate = { options in
            prompts += 1
            XCTAssertEqual(options.kind, "registration")
            return credential
        }
        io.prepareFinish = { fields in
            preparations += 1
            XCTAssertEqual(try MeshJSON.from(XCTUnwrap(fields["passkeyResponse"])), credential)
            return MeshPreparedFinish(request: exact)
        }
        io.finish = { fields in
            finishes += 1
            XCTAssertEqual(saved?.prepared?.request, exact, "Persist the signature before sending Finish")
            XCTAssertEqual(try MeshJSON.from(XCTUnwrap(fields["request"])), exact)
            throw BluefinError.message("Reply lost")
        }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID(), store = LibraryStore()
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.decode("fixture", owner: owner)).value
        try await XCTUnwrap(model.begin(store: store, owner: owner)).value
        XCTAssertEqual(model.passkeyOptions?.kind, "account_verification")
        XCTAssertEqual(prompts, 0)
        try await XCTUnwrap(model.verifyAccount(password: "account-password", store: store, owner: owner)).value
        XCTAssertEqual(prompts, 1)
        XCTAssertEqual(preparations, 1)
        XCTAssertEqual(finishes, 1)
        let journal = String(data: try JSONEncoder().encode(XCTUnwrap(saved)), encoding: .utf8)
        XCTAssertFalse(journal?.contains("account-password") ?? true, "Password must never enter protected retry state")
        try await XCTUnwrap(model.resume(owner: owner, store: store)).value
        XCTAssertEqual(finishes, 2)
        XCTAssertEqual(prompts, 1)
        XCTAssertEqual(preparations, 1)
        XCTAssertEqual(optionsRequests, 2, "Lost Finish resumes the exact request before asking for another passkey")
        model.releasePresentation(owner)
    }

    func testUnconfiguredNativeBuildNeverConsumesAnInvitation() async throws {
        let expected = preview
        var io = MeshPairingIO()
        io.needsDeviceApproval = { false }
        io.preflight = { throw BluefinError.message("This Bluefin build needs an update to use native passkeys.") }
        io.createIdentity = { XCTFail("Preflight must run before device identity creation"); throw CancellationError() }
        io.begin = { _ in XCTFail("Preflight must run before Begin"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.decode("fixture", owner: owner)).value
        try await XCTUnwrap(model.begin(store: LibraryStore(), owner: owner)).value
        XCTAssertNil(model.pending)
        XCTAssertEqual(model.preview?.code, expected.code)
        XCTAssertEqual(model.problem, "This Bluefin build needs an update to use native passkeys.")
        model.releasePresentation(owner)

        let request = deviceRequestPreview
        var requestCount = 0
        io.needsDeviceApproval = { true }
        io.preflight = { throw BluefinError.message("This Bluefin build needs an update to use native passkeys.") }
        io.installationIdentity = {
            MeshIdentity(deviceSeed: "installation-key", deviceId: "installation-device", beginRequestId: "begin", finishRequestId: "old")
        }
        io.createApprovalRequest = { identity, label in
            XCTAssertEqual(identity.deviceSeed, "installation-key")
            XCTAssertFalse(label.isEmpty)
            requestCount += 1
            return request
        }
        io.save = { _ in XCTFail("Showing a public request must not reserve the NAS invitation") }
        io.issueDeviceApproval = { _, _ in XCTFail("A request cannot approve itself"); throw CancellationError() }
        let fallback = MeshPairingModel(io: io) { _ in expected }
        let fallbackOwner = UUID(), store = LibraryStore(loadSession: { nil })
        XCTAssertTrue(fallback.claimPresentation(fallbackOwner))
        try await XCTUnwrap(fallback.decode("ordinary-nas-code", owner: fallbackOwner, store: store)).value
        XCTAssertEqual(requestCount, 1)
        XCTAssertEqual(fallback.deviceRequest?.code, request.code)
        XCTAssertNil(fallback.pending)
        XCTAssertNil(fallback.preview)
        XCTAssertNil(fallback.problem)
        fallback.releasePresentation(fallbackOwner)
        XCTAssertNil(fallback.deviceRequest, "A retired window cannot keep a request visible")
    }

    func testOtherWindowCannotCancelWorkOrClearTheOwnersPreview() async throws {
        let entered = expectation(description: "decoder entered")
        var continuation: CheckedContinuation<MeshInvitePreview, Error>?
        var cancelled = false
        let model = MeshPairingModel { _ in
            let value: MeshInvitePreview = try await withCheckedThrowingContinuation {
                continuation = $0; entered.fulfill()
            }
            cancelled = Task.isCancelled
            return value
        }
        let owner = UUID(), other = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        let work = try XCTUnwrap(model.decode("synthetic", owner: owner))
        await fulfillment(of: [entered], timeout: 5)
        XCTAssertFalse(model.claimPresentation(other))
        XCTAssertNil(model.decode("stale input", owner: other))
        model.releasePresentation(other)
        model.reportProblem("stale image failure", owner: other)
        XCTAssertTrue(model.busy)
        XCTAssertNil(model.problem)
        XCTAssertEqual(model.presentationOwner, owner)
        continuation?.resume(returning: preview)
        continuation = nil
        await work.value
        XCTAssertFalse(cancelled)
        XCTAssertFalse(model.busy)
        XCTAssertEqual(model.preview?.code, preview.code)
        model.releasePresentation(other)
        XCTAssertEqual(model.preview?.code, preview.code)
        XCTAssertTrue(model.ownsPresentation(owner))
        model.releasePresentation(owner)
        XCTAssertNil(model.preview)
        XCTAssertNil(model.presentationOwner)
    }

    func testDismissedOwnerRetainsTheSlotUntilItsPhysicalWorkReturns() async throws {
        let entered = expectation(description: "decoder entered")
        var continuation: CheckedContinuation<MeshInvitePreview, Error>?
        var cancelled = false
        let model = MeshPairingModel { _ in
            let value: MeshInvitePreview = try await withCheckedThrowingContinuation {
                continuation = $0; entered.fulfill()
            }
            cancelled = Task.isCancelled
            return value
        }
        let owner = UUID(), replacement = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        let work = try XCTUnwrap(model.decode("synthetic", owner: owner))
        await fulfillment(of: [entered], timeout: 5)
        model.releasePresentation(owner)
        XCTAssertTrue(model.busy)
        XCTAssertEqual(model.presentationOwner, owner)
        XCTAssertFalse(model.ownsPresentation(owner))
        XCTAssertFalse(model.claimPresentation(replacement))
        XCTAssertNil(model.decode("replacement input", owner: replacement))
        continuation?.resume(returning: preview)
        continuation = nil
        await work.value
        XCTAssertTrue(cancelled)
        XCTAssertFalse(model.busy)
        XCTAssertNil(model.preview, "A cancelled decoder must not publish its old input")
        XCTAssertNil(model.presentationOwner)
        XCTAssertTrue(model.claimPresentation(replacement))
        model.releasePresentation(owner)
        XCTAssertTrue(model.ownsPresentation(replacement), "A late dismissal cannot release the new owner")
        model.releasePresentation(replacement)
    }
}


@MainActor final class MeshFinishRecoveryTests: XCTestCase {
    @MainActor private final class Fixture {
        let originalID = String(repeating: "a", count: 64)
        let beginID = String(repeating: "b", count: 64)
        let challengeID = String(repeating: "c", count: 64)
        let owner = UUID()
        let store = LibraryStore()
        var saved: MeshPending?
        var reason: MeshFinishRejectionReason
        var needsPassword = false
        var optionPasswords: [String?] = []
        var prompts: [String] = []
        var sent: [MeshJSON] = []
        var preparedIDs: [String] = []
        var allocations = 0
        var validations = 0
        var activations = 0
        var failResetSave = false
        var failAllocation = false
        var failActivation = false
        var failClear = false
        var now: UInt64 = 100
        var finishResult: ((Int, MeshJSON) async throws -> MeshCompletion)?

        init(reason: MeshFinishRejectionReason = .credentialChanged) {
            self.reason = reason
            let identity = MeshIdentity(deviceSeed: "original-protected-seed", deviceId: "original-device",
                beginRequestId: beginID, finishRequestId: originalID)
            let begin = MeshBeginResponse(challengeId: challengeID, expiresAtUnixMs: 1_000_000,
                passkey: .null, deviceProofMessage: "original-proof", serverAddress: .null,
                apiOrigin: "https://accounts.example")
            saved = MeshPending(identity: identity, begin: begin,
                prepared: MeshPreparedFinish(request: .object([
                    "requestId": .string(originalID), "signature": .string("original-signature")])))
        }

        func rejection(_ request: MeshJSON, reason: MeshFinishRejectionReason? = nil) -> MeshCompletion {
            let requestId = request["requestId"].string ?? originalID
            // The native fingerprint validator is injected below. Rust tests
            // cover its canonical hashing; these tests cover adapter mutation order.
            return MeshCompletion(kind: "finish_rejected", requestId: requestId, requestHash: requestId,
                challengeId: challengeID, reason: reason ?? self.reason)
        }

        var issued: MeshCompletion {
            MeshCompletion(kind: "session", id: String(repeating: "9", count: 64),
                userId: "issued-user", username: "Current account")
        }

        lazy var model: MeshPairingModel = {
            var io = MeshPairingIO()
            io.preflight = {}
            io.validatePasskey = { _, _ in }
            io.load = { [unowned self] in saved }
            io.save = { [unowned self] value in
                if failResetSave && value.prepared == nil && value.completion == nil {
                    throw BluefinError.message("Reset could not be stored")
                }
                saved = value
            }
            io.clear = { [unowned self] in
                if failClear { throw BluefinError.message("Clear could not be stored") }
                saved = nil
            }
            io.nowMilliseconds = { [unowned self] in now }
            io.newFinishRequestId = { [unowned self] in
                allocations += 1
                if failAllocation { throw BluefinError.message("Fresh ID unavailable") }
                return String(repeating: "0", count: 63) + String(allocations, radix: 16)
            }
            io.validateFinishRejection = { [unowned self] prepared, result in
                validations += 1
                guard prepared.request["requestId"].string == result.requestId,
                      result.requestHash == result.requestId, result.challengeId == challengeID else {
                    throw BluefinError.message("Rejection fingerprint mismatch")
                }
            }
            io.passkeyOptions = { [unowned self] fields in
                XCTAssertNil(saved?.prepared, "Clear the rejected Finish durably before requesting Options")
                XCTAssertNotEqual(saved?.identity.finishRequestId, originalID)
                XCTAssertEqual(saved?.identity.deviceSeed, "original-protected-seed")
                XCTAssertEqual(saved?.identity.beginRequestId, beginID)
                XCTAssertEqual(fields["challengeId"] as? String, challengeID)
                let password = fields["password"] as? String
                optionPasswords.append(password)
                let kind = needsPassword && password != "new-password" ? "account_verification" :
                    reason == .accountChanged ? "registration" : "assertion"
                return MeshPasskeyOptions(kind: kind, username: "Current account", rpId: "accounts.example",
                    origin: "https://accounts.example", publicKey: .null)
            }
            io.authenticate = { [unowned self] options in
                prompts.append(options.kind)
                return .object(["id": .string("fresh-native-credential"), "type": .string("public-key")])
            }
            io.prepareFinish = { [unowned self] fields in
                let requestId = try XCTUnwrap(fields["requestId"] as? String)
                preparedIDs.append(requestId)
                XCTAssertEqual(fields["deviceSeed"] as? String, "original-protected-seed")
                XCTAssertEqual(fields["challengeId"] as? String, challengeID)
                return MeshPreparedFinish(request: .object(["requestId": .string(requestId),
                    "credential": try MeshJSON.from(XCTUnwrap(fields["passkeyResponse"]))]))
            }
            io.finish = { [unowned self] fields in
                let request = try MeshJSON.from(XCTUnwrap(fields["request"]))
                XCTAssertEqual(saved?.prepared?.request, request, "Every Finish is persisted before transmission")
                sent.append(request)
                if let finishResult { return try await finishResult(sent.count, request) }
                return sent.count == 1 ? rejection(request) : issued
            }
            io.acceptSession = { [unowned self] _, connection, _, _, _ in
                XCTAssertEqual(saved?.completion?.id, connection.sessionId, "Persist issued receipt before activation")
                if failActivation { throw BluefinError.message("Local activation interrupted") }
                activations += 1
            }
            return MeshPairingModel(io: io) { _ in throw BluefinError.message("A new invitation must not be consumed") }
        }()

        func attach() {
            XCTAssertTrue(model.claimPresentation(owner))
            XCTAssertTrue(model.restore(owner: owner, reconnectTarget: nil, reconnectContext: nil))
        }
        func resume() async throws {
            try await XCTUnwrap(model.resume(owner: owner, store: store)).value
        }
    }

    func testConcurrentFirstEnrollmentMovesToAnAssertionAndCompletesWithAFreshFinish() async throws {
        let fixture = Fixture()
        fixture.attach()
        defer { fixture.model.releasePresentation(fixture.owner) }
        try await fixture.resume()
        XCTAssertEqual(fixture.sent.count, 2)
        XCTAssertNotEqual(fixture.sent.first?["requestId"], fixture.sent.dropFirst().first?["requestId"])
        XCTAssertEqual(fixture.prompts, ["assertion"])
        XCTAssertEqual(fixture.optionPasswords.count, 1)
        XCTAssertNil(fixture.optionPasswords.first ?? nil)
        XCTAssertEqual(fixture.allocations, 1)
        XCTAssertEqual(fixture.validations, 1)
        XCTAssertEqual(fixture.activations, 1)
        XCTAssertNil(fixture.saved)
        XCTAssertNil(fixture.model.problem)
    }

    func testChangedPasswordPromptsInlineAndNeverReusesTheOldVerification() async throws {
        let fixture = Fixture(reason: .accountChanged)
        fixture.needsPassword = true
        fixture.attach()
        defer { fixture.model.releasePresentation(fixture.owner) }
        try await fixture.resume()
        XCTAssertEqual(fixture.model.passkeyOptions?.kind, "account_verification")
        XCTAssertTrue(fixture.prompts.isEmpty)
        XCTAssertNil(fixture.saved?.prepared)
        XCTAssertNotEqual(fixture.saved?.identity.finishRequestId, fixture.originalID)
        try await XCTUnwrap(fixture.model.verifyAccount(password: "new-password",
            store: fixture.store, owner: fixture.owner)).value
        XCTAssertEqual(fixture.prompts, ["registration"])
        XCTAssertEqual(fixture.optionPasswords.count, 2)
        XCTAssertNil(fixture.optionPasswords.first ?? nil)
        XCTAssertEqual(fixture.optionPasswords.dropFirst().first ?? nil, "new-password")
        XCTAssertEqual(fixture.activations, 1)
        XCTAssertNil(fixture.saved)
    }

    func testLostRejectionReplyReplaysTheExactOldFinishBeforeResetting() async throws {
        let fixture = Fixture()
        fixture.finishResult = { [unowned fixture] count, request in
            if count == 1 { throw BluefinError.message("Rejection acknowledgement lost") }
            return count == 2 ? fixture.rejection(request) : fixture.issued
        }
        fixture.attach()
        defer { fixture.model.releasePresentation(fixture.owner) }
        let original = try XCTUnwrap(fixture.saved?.prepared?.request)
        try await fixture.resume()
        XCTAssertEqual(fixture.saved?.prepared?.request, original)
        XCTAssertEqual(fixture.saved?.identity.finishRequestId, fixture.originalID)
        XCTAssertEqual(fixture.allocations, 0)
        XCTAssertTrue(fixture.prompts.isEmpty)
        try await fixture.resume()
        XCTAssertEqual(fixture.sent.count, 3)
        XCTAssertEqual(fixture.sent.first, fixture.sent.dropFirst().first)
        XCTAssertNotEqual(fixture.sent.dropFirst().first, fixture.sent.dropFirst(2).first)
        XCTAssertEqual(fixture.prompts, ["assertion"])
        XCTAssertEqual(fixture.activations, 1)
    }

    func testResetStorageOrAllocationFailureKeepsExactRecoveryEvidence() async throws {
        for allocationFailure in [false, true] {
            let fixture = Fixture()
            fixture.failAllocation = allocationFailure
            fixture.failResetSave = !allocationFailure
            fixture.attach()
            let original = try XCTUnwrap(fixture.saved?.prepared?.request)
            try await fixture.resume()
            XCTAssertEqual(fixture.saved?.prepared?.request, original)
            XCTAssertEqual(fixture.saved?.identity.finishRequestId, fixture.originalID)
            XCTAssertTrue(fixture.optionPasswords.isEmpty)
            XCTAssertTrue(fixture.prompts.isEmpty)
            XCTAssertNotNil(fixture.model.problem)
            fixture.model.releasePresentation(fixture.owner)
        }
    }

    func testUnboundOrMalformedRejectionsCannotClearTheSavedFinish() async throws {
        for field in ["request", "hash", "challenge", "reason", "issued"] {
            let fixture = Fixture()
            fixture.finishResult = { [unowned fixture] _, request in
                var result = fixture.rejection(request)
                switch field {
                case "request": result.requestId = String(repeating: "8", count: 64)
                case "hash": result.requestHash = String(repeating: "8", count: 64)
                case "challenge": result.challengeId = String(repeating: "8", count: 64)
                case "reason": result.reason = nil
                default: result.id = "already-issued"
                }
                return result
            }
            fixture.attach()
            let original = try XCTUnwrap(fixture.saved?.prepared?.request)
            try await fixture.resume()
            XCTAssertEqual(fixture.saved?.prepared?.request, original, field)
            XCTAssertEqual(fixture.saved?.identity.finishRequestId, fixture.originalID, field)
            XCTAssertEqual(fixture.allocations, 0, field)
            XCTAssertTrue(fixture.optionPasswords.isEmpty, field)
            fixture.model.releasePresentation(fixture.owner)
        }
    }

    func testGenericDenialAfterPossibleIssuanceStaysRecoverableForResumeAndCancel() async throws {
        for discard in [false, true] {
            let fixture = Fixture()
            fixture.finishResult = { _, _ in throw BluefinError.message("Existing issued receipt is currently denied") }
            fixture.attach()
            let original = try XCTUnwrap(fixture.saved?.prepared?.request)
            if discard { try await XCTUnwrap(fixture.model.discard(owner: fixture.owner)).value }
            else { try await fixture.resume() }
            XCTAssertEqual(fixture.saved?.prepared?.request, original)
            XCTAssertEqual(fixture.saved?.identity.finishRequestId, fixture.originalID)
            XCTAssertEqual(fixture.saved?.discardRequested == true, discard)
            XCTAssertEqual(fixture.allocations, 0)
            XCTAssertEqual(fixture.validations, 0)
            XCTAssertTrue(fixture.prompts.isEmpty)
            fixture.model.releasePresentation(fixture.owner)
        }
    }

    func testExplicitCancelClearsOnlyAfterAProvenNoGrantOutcome() async throws {
        let fixture = Fixture()
        fixture.attach()
        defer { fixture.model.releasePresentation(fixture.owner) }
        try await XCTUnwrap(fixture.model.discard(owner: fixture.owner)).value
        XCTAssertNil(fixture.saved)
        XCTAssertNil(fixture.model.pending)
        XCTAssertEqual(fixture.sent.count, 1)
        XCTAssertEqual(fixture.validations, 1)
        XCTAssertEqual(fixture.allocations, 0)
        XCTAssertTrue(fixture.optionPasswords.isEmpty)
        XCTAssertTrue(fixture.prompts.isEmpty)
    }

    func testUnavailableAccountAndExpiredRejectedClaimsRetireWithoutAnotherPrompt() async throws {
        for expired in [false, true] {
            let fixture = Fixture(reason: expired ? .credentialChanged : .accountUnavailable)
            if expired { fixture.now = 2_000_000 }
            fixture.attach()
            try await fixture.resume()
            XCTAssertNil(fixture.saved)
            XCTAssertNil(fixture.model.pending)
            XCTAssertEqual(fixture.validations, 1)
            XCTAssertEqual(fixture.allocations, 0)
            XCTAssertTrue(fixture.optionPasswords.isEmpty)
            XCTAssertTrue(fixture.prompts.isEmpty)
            XCTAssertTrue(fixture.model.problem?.contains(expired ? "expired" : "no longer permits") == true)
            fixture.model.releasePresentation(fixture.owner)
        }
    }

    func testRepeatedConcurrentChangeDoesNotCreateAnAutomaticPromptLoop() async throws {
        let fixture = Fixture()
        fixture.finishResult = { [unowned fixture] count, request in count <= 2 ? fixture.rejection(request) : fixture.issued }
        fixture.attach()
        defer { fixture.model.releasePresentation(fixture.owner) }
        try await fixture.resume()
        XCTAssertEqual(fixture.sent.count, 2)
        XCTAssertEqual(fixture.prompts, ["assertion"])
        XCTAssertEqual(fixture.allocations, 2)
        XCTAssertNil(fixture.saved?.prepared)
        XCTAssertTrue(fixture.model.problem?.contains("changed again") == true)
        try await fixture.resume()
        XCTAssertEqual(fixture.sent.count, 3)
        XCTAssertEqual(fixture.prompts, ["assertion", "assertion"])
        XCTAssertEqual(fixture.activations, 1)
    }

    func testIssuedReceiptRemainsDurableWhenLocalActivationFails() async throws {
        let fixture = Fixture()
        fixture.failActivation = true
        fixture.attach()
        defer { fixture.model.releasePresentation(fixture.owner) }
        try await fixture.resume()
        XCTAssertEqual(fixture.saved?.completion?.id, fixture.issued.id)
        XCTAssertNotNil(fixture.saved?.prepared)
        XCTAssertEqual(fixture.sent.count, 2)
        fixture.failActivation = false
        try await fixture.resume()
        XCTAssertEqual(fixture.sent.count, 2, "A known issued outcome is adopted without replacing its Finish")
        XCTAssertEqual(fixture.activations, 1)
        XCTAssertNil(fixture.saved)
    }

    func testDismissedRejectionCannotOpenAnotherNativePrompt() async throws {
        let fixture = Fixture()
        let entered = expectation(description: "Finish sent")
        var reply: CheckedContinuation<MeshCompletion, Never>?
        fixture.finishResult = { _, _ in
            await withCheckedContinuation { reply = $0; entered.fulfill() }
        }
        fixture.attach()
        let original = try XCTUnwrap(fixture.saved?.prepared?.request)
        let work = try XCTUnwrap(fixture.model.resume(owner: fixture.owner, store: fixture.store))
        await fulfillment(of: [entered], timeout: 5)
        fixture.model.releasePresentation(fixture.owner)
        reply?.resume(returning: fixture.rejection(original))
        reply = nil
        await work.value
        XCTAssertTrue(fixture.prompts.isEmpty)
        XCTAssertTrue(fixture.optionPasswords.isEmpty)
        XCTAssertNil(fixture.model.presentationOwner)
        XCTAssertEqual(fixture.saved?.identity.deviceSeed, "original-protected-seed")
        XCTAssertNil(fixture.saved?.prepared, "The proven reset may be committed, but dismissal prevents a new effect")
    }

    func testClaimExpiryAfterUndeliveredFinishAllowsResumeAndCancelWithoutAPrompt() async throws {
        for discard in [false, true] {
            let fixture = Fixture(reason: .claimExpired)
            fixture.finishResult = { [unowned fixture] count, request in
                if count == 1 { throw BluefinError.message("Finish delivery was interrupted") }
                return fixture.rejection(request)
            }
            fixture.attach()
            let original = try XCTUnwrap(fixture.saved?.prepared?.request)
            XCTAssertLessThan(fixture.now, try XCTUnwrap(fixture.saved?.begin?.expiresAtUnixMs),
                "The verified server outcome must be terminal even if the device clock is behind")
            try await fixture.resume()
            XCTAssertEqual(fixture.saved?.prepared?.request, original)
            XCTAssertEqual(fixture.validations, 0)
            if discard { try await XCTUnwrap(fixture.model.discard(owner: fixture.owner)).value }
            else { try await fixture.resume() }
            XCTAssertNil(fixture.saved)
            XCTAssertNil(fixture.model.pending)
            XCTAssertEqual(fixture.sent.count, 2)
            XCTAssertEqual(fixture.sent.first, fixture.sent.last)
            XCTAssertEqual(fixture.validations, 1)
            XCTAssertEqual(fixture.allocations, 0)
            XCTAssertTrue(fixture.prompts.isEmpty)
            XCTAssertTrue(fixture.optionPasswords.isEmpty)
            if discard { XCTAssertNil(fixture.model.problem) }
            else { XCTAssertTrue(fixture.model.problem?.contains("expired. Ask for a new code") == true) }
            fixture.model.releasePresentation(fixture.owner)
        }
    }

    func testLostClaimExpiryReplyAndFailedRetirementKeepTheOriginalFinish() async throws {
        let fixture = Fixture(reason: .claimExpired)
        fixture.failClear = true
        fixture.finishResult = { [unowned fixture] count, request in
            if count == 1 { throw BluefinError.message("Claim expiry acknowledgement lost") }
            return fixture.rejection(request)
        }
        fixture.attach()
        defer { fixture.model.releasePresentation(fixture.owner) }
        let original = try XCTUnwrap(fixture.saved?.prepared?.request)
        try await fixture.resume()
        XCTAssertEqual(fixture.saved?.prepared?.request, original)
        XCTAssertEqual(fixture.validations, 0)
        try await fixture.resume()
        XCTAssertEqual(fixture.saved?.prepared?.request, original)
        XCTAssertEqual(fixture.saved?.identity.finishRequestId, fixture.originalID)
        XCTAssertEqual(fixture.validations, 1)
        XCTAssertEqual(fixture.model.problem, "Clear could not be stored")
        fixture.failClear = false
        try await fixture.resume()
        XCTAssertEqual(fixture.sent.count, 3)
        XCTAssertTrue(fixture.sent.allSatisfy { $0 == original })
        XCTAssertEqual(fixture.validations, 2)
        XCTAssertNil(fixture.saved)
        XCTAssertEqual(fixture.allocations, 0)
        XCTAssertTrue(fixture.prompts.isEmpty)
        XCTAssertTrue(fixture.optionPasswords.isEmpty)
    }

    func testUnboundClaimExpiryCannotClearTheFinishOrOpenAnotherPrompt() async throws {
        for field in ["request", "hash", "challenge", "generic_used", "generic_expired"] {
            let fixture = Fixture(reason: .claimExpired)
            fixture.now = 2_000_000
            fixture.finishResult = { [unowned fixture] _, request in
                if field == "generic_used" { throw BluefinError.message("Used") }
                if field == "generic_expired" { throw BluefinError.message("Expired") }
                var result = fixture.rejection(request)
                switch field {
                case "request": result.requestId = String(repeating: "8", count: 64)
                case "hash": result.requestHash = String(repeating: "8", count: 64)
                default: result.challengeId = String(repeating: "8", count: 64)
                }
                return result
            }
            fixture.attach()
            let original = try XCTUnwrap(fixture.saved?.prepared?.request)
            try await fixture.resume()
            XCTAssertEqual(fixture.saved?.prepared?.request, original, field)
            XCTAssertEqual(fixture.saved?.identity.finishRequestId, fixture.originalID, field)
            XCTAssertNotNil(fixture.model.problem, field)
            XCTAssertEqual(fixture.allocations, 0, field)
            XCTAssertTrue(fixture.prompts.isEmpty, field)
            XCTAssertTrue(fixture.optionPasswords.isEmpty, field)
            fixture.model.releasePresentation(fixture.owner)
        }
    }

}
