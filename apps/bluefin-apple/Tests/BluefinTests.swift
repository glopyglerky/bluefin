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

    private var deviceConnectPreview: MeshInvitePreview {
        MeshInvitePreview(code: "synthetic-device-connect", link: "bluefin://synthetic",
            expiresAtUnixMs: UInt64(Date().addingTimeInterval(240).timeIntervalSince1970 * 1_000),
            intent: "device_connect", accountLinked: true, singleUse: true, service: "bluefin/connect/1")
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
            service: "bluefin/device-approval-request/2", recipientFingerprint: String(repeating: "a", count: 64),
            deviceLabel: "Living room TV", automaticReturn: true, requestHash: String(repeating: "b", count: 64))
    }

    /// These injected stores isolate each orchestration fixture; production uses
    /// the same separately protected receiver, sender and enrollment owners.
    private func isolatedIO() -> MeshPairingIO {
        var io = MeshPairingIO()
        var receiver: MeshApprovalReturnJournal?
        var sender: MeshApprovalDeliveryJournal?
        let request = deviceRequestPreview
        io.load = { nil }
        io.loadReturn = { receiver }
        io.saveReturn = { receiver = $0 }
        io.clearReturn = { receiver = nil }
        io.loadDelivery = { sender }
        io.saveDelivery = { sender = $0 }
        io.clearDelivery = { sender = nil }
        io.installationIdentity = {
            MeshIdentity(deviceSeed: "installation-key", deviceId: "installation-id",
                beginRequestId: "unused", finishRequestId: "old")
        }
        io.newFinishRequestId = { String(repeating: "e", count: 64) }
        io.prepareApprovalReturn = { _, _ in
            MeshApprovalReturnPrepared(request: request, returnNonce: String(repeating: "f", count: 64),
                status: MeshApprovalReturnStatus(state: "waiting", delivery: nil))
        }
        io.listenForApproval = { _, journal in
            MeshApprovalReturnStatus(state: journal.delivery == nil ? "waiting" : "persisted", delivery: journal.delivery)
        }
        io.approvalReturnStatus = { _ in MeshApprovalReturnStatus(state: "waiting", delivery: nil) }
        io.persistApprovalReturn = { _, delivery in MeshApprovalReturnStatus(state: "persisted", delivery: delivery) }
        io.cancelApprovalReturn = { _ in MeshApprovalReturnStatus(state: "cancelled", delivery: receiver?.delivery) }
        io.deliverApproval = { _, journal in
            MeshApprovalDeliveryResult(requestHash: try XCTUnwrap(journal.request.requestHash),
                deliveryId: journal.deliveryId, approvalHash: String(repeating: "d", count: 64), state: "pending")
        }
        io.waitForReturnUpdate = { _ in try await Task.sleep(nanoseconds: 60_000_000_000) }
        return io
    }

    private func returnedApproval(requestHash: String? = nil) -> MeshApprovalReturnDelivery {
        MeshApprovalReturnDelivery(requestHash: requestHash ?? String(repeating: "b", count: 64),
            deliveryId: String(repeating: "c", count: 64), approvalHash: String(repeating: "d", count: 64),
            code: deviceApprovalPreview.code, recipientFingerprint: String(repeating: "a", count: 64),
            senderEndpointId: String(repeating: "1", count: 64), senderCertificateSha256: String(repeating: "2", count: 64))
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

    func testIssuedInvitationAcceptsNativeOnlyAndLegacyWebLaunches() throws {
        let code = "MC1-FIXTURE"
        let native = "bluefin://connect/" + code
        let web = "https://accounts.example/#bluefin-connect=" + code
        var fields: [String: Any] = ["code": code, "link": native, "nativeLink": native,
            "expiresAtUnixMs": 1, "intent": "device_connect", "singleUse": true,
            "handle": String(repeating: "a", count: 64)]
        func decode(_ value: [String: Any]) throws -> MeshIssuedInvite {
            try JSONDecoder().decode(MeshIssuedInvite.self,
                from: JSONSerialization.data(withJSONObject: value))
        }
        let nativeOnly = try decode(fields)
        XCTAssertTrue(nativeOnly.hasValidLinks)
        XCTAssertNil(nativeOnly.webLink)
        XCTAssertTrue(try JSONDecoder().decode(MeshIssuedInvite.self,
            from: JSONEncoder().encode(nativeOnly)).hasValidLinks)
        fields["link"] = web; fields["webLink"] = web
        XCTAssertTrue(try decode(fields).hasValidLinks)
        fields.removeValue(forKey: "nativeLink"); fields.removeValue(forKey: "webLink")
        XCTAssertTrue(try decode(fields).hasValidLinks, "A saved older HTTPS invitation remains readable")
    }

    func testIssuedInvitationRejectsMismatchedNativeAndOptionalWebLinks() throws {
        let code = "MC1-FIXTURE"
        let native = "bluefin://connect/" + code
        let fields: [String: Any] = ["code": code, "link": native, "nativeLink": native,
            "expiresAtUnixMs": 1, "intent": "device_connect", "singleUse": true,
            "handle": String(repeating: "a", count: 64)]
        let invalid: [(String, String)] = [
            ("nativeLink", "bluefin://connect/another-code"),
            ("nativeLink", "https://accounts.example/#bluefin-connect=" + code),
            ("link", "bluefin://connect/" + code + "?replace=1"),
            ("link", "https://accounts.example/#bluefin-connect=another-code"),
            ("webLink", "http://accounts.example/#bluefin-connect=" + code),
            ("webLink", "https://user@accounts.example/#bluefin-connect=" + code),
            ("webLink", "https://accounts.example/?replace=1#bluefin-connect=" + code),
            ("webLink", "https://accounts.example/#bluefin-connect=another-code"),
            ("webLink", "bluefin://connect/" + code),
            ("code", code + "#replacement")]
        for (field, value) in invalid {
            var changed = fields; changed[field] = value
            let invitation = try JSONDecoder().decode(MeshIssuedInvite.self,
                from: JSONSerialization.data(withJSONObject: changed))
            XCTAssertFalse(invitation.hasValidLinks, "Invalid " + field + " was accepted")
        }
    }


    func testFreshPrimaryScannerEnrollsLibraryCodesWithTheBuiltInKey() async throws {
        for expected in [deviceConnectPreview, deviceApprovalPreview] {
            for imageInput in [false, true] {
                var saved: MeshPending?
                var sent = 0
                var io = isolatedIO()
                io.load = { saved }
                io.save = { saved = $0 }
                io.decodeImage = { _ in expected }
                io.preflight = { XCTFail("Scanning cannot open an OS credential ceremony") }
                io.prepareApprovalReturn = { _, _ in
                    XCTFail("Opening the scanner must not create an unsolicited approval listener")
                    throw CancellationError()
                }
                io.newFinishRequestId = { "scanner-enrollment" }
                io.deviceApproval = { fields in
                    XCTAssertEqual(saved?.code, expected.code, "The exact request must be durable before sending")
                    XCTAssertEqual(fields["deviceSeed"] as? String, "installation-key")
                    XCTAssertEqual(saved?.identity.finishRequestId, "scanner-enrollment")
                    sent += 1
                    throw BluefinError.message("Reply lost")
                }
                let store = LibraryStore(loadSession: { nil })
                let presentation = MeshPairingPresentation.scanner(in: store)
                let model = MeshPairingModel(io: io) { _ in expected }
                XCTAssertTrue(model.claimPresentation(presentation.id))
                XCTAssertTrue(model.restore(owner: presentation.id, reconnectTarget: presentation.target,
                    reconnectContext: presentation.context, peerOnly: presentation.peerOnly))
                if !presentation.peerOnly {
                    try await XCTUnwrap(model.resumeApprovalFlow(store: store, owner: presentation.id,
                        prepareIfMissing: presentation.automaticallyRequestApproval)).value
                }
                XCTAssertNil(model.deviceRequest)
                let work = imageInput ? model.decodeImage(Data([1]), owner: presentation.id, store: store) :
                    model.decode(expected.code, owner: presentation.id, linkAutomatically: true, store: store)
                try await XCTUnwrap(work).value
                XCTAssertEqual(sent, 1, "A fresh primary scanner must route a validated library capability to enrollment")
                XCTAssertEqual(saved?.code, expected.code)
                XCTAssertEqual(saved?.identity.deviceSeed, "installation-key")
                XCTAssertNil(store.session, "An interrupted reply cannot manufacture an account")
                model.releasePresentation(presentation.id)
            }
        }
    }

    func testPrimaryScannerCannotReplaceNativeOrQuarantinedLegacyAccounts() async throws {
        let legacy = AccountSession(server: "https://accounts.example", token: "legacy-fixture",
            userId: "existing-user", username: "Existing account", deviceId: "existing-device", allowHttp: false)
        for store in [try issuerStore(), LibraryStore(loadSession: { legacy })] {
            let originalContext = store.accountContext
            let originalSession = store.session
            let requiredReconnect = store.requiresNativeReconnect
            var io = isolatedIO()
            io.installationIdentity = { XCTFail("An account switch cannot allocate device authority"); throw CancellationError() }
            io.deviceApproval = { _ in XCTFail("A scanner cannot replace the existing account"); throw CancellationError() }
            io.save = { _ in XCTFail("A rejected account switch cannot replace protected retry state") }
            let invitation = deviceConnectPreview
            let peer = MeshInvitePreview(code: "synthetic-peer", link: "bluefin://synthetic",
                expiresAtUnixMs: invitation.expiresAtUnixMs, intent: "login",
                accountLinked: false, singleUse: true, service: "bluefin/device-link/2")
            let model = MeshPairingModel(io: io) { text in text == peer.code ? peer : invitation }
            let presentation = MeshPairingPresentation.scanner(in: store)
            XCTAssertTrue(model.claimPresentation(presentation.id))
            XCTAssertTrue(model.restore(owner: presentation.id, reconnectTarget: presentation.target,
                reconnectContext: presentation.context, peerOnly: presentation.peerOnly))
            try await XCTUnwrap(model.decode(invitation.code, owner: presentation.id,
                linkAutomatically: true, store: store)).value
            XCTAssertNil(model.pending)
            XCTAssertNil(model.preview)
            XCTAssertNotNil(model.problem)
            try await XCTUnwrap(model.decode(peer.code, owner: presentation.id, store: store)).value
            XCTAssertEqual(model.preview?.service, "bluefin/device-link/2", "Peer links stay available without retiring an account")
            XCTAssertNil(model.problem)
            XCTAssertEqual(store.accountContext, originalContext)
            XCTAssertEqual(store.session?.meshSessionId, originalSession?.meshSessionId)
            XCTAssertEqual(store.requiresNativeReconnect, requiredReconnect)
            model.releasePresentation(presentation.id)
        }
    }

    func testFreshPrimaryScannerCannotApproveItsOwnImportedRequest() async throws {
        let expected = deviceRequestPreview
        var io = isolatedIO()
        io.issueDeviceApproval = { _, _ in XCTFail("An unconnected scanner cannot issue library access"); throw CancellationError() }
        io.deviceApproval = { _ in XCTFail("A public request is not an enrollment capability"); throw CancellationError() }
        let store = LibraryStore(loadSession: { nil })
        let presentation = MeshPairingPresentation.scanner(in: store)
        let model = MeshPairingModel(io: io) { _ in expected }
        XCTAssertTrue(model.claimPresentation(presentation.id))
        XCTAssertTrue(model.restore(owner: presentation.id, reconnectTarget: presentation.target,
            reconnectContext: presentation.context, peerOnly: presentation.peerOnly))
        try await XCTUnwrap(model.decode(expected.code, owner: presentation.id,
            linkAutomatically: true, store: store)).value
        XCTAssertTrue(model.preview?.isDeviceRequest == true)
        XCTAssertEqual(model.problem, "Open this request on a Bluefin app already connected to your library.")
        XCTAssertNil(model.pending)
        XCTAssertNil(model.approvalInvitation)
        XCTAssertNil(store.session)
        model.releasePresentation(presentation.id)
    }

    func testScannerResumesSavedApprovalWithoutCreatingAnotherRequest() async throws {
        let expected = deviceRequestPreview
        let journal = MeshApprovalReturnJournal(request: expected, returnNonce: String(repeating: "f", count: 64))
        var io = isolatedIO()
        io.loadReturn = { journal }
        io.prepareApprovalReturn = { _, _ in XCTFail("A saved request must be resumed exactly"); throw CancellationError() }
        let store = LibraryStore(loadSession: { nil })
        let presentation = MeshPairingPresentation.scanner(in: store)
        let model = MeshPairingModel(io: io) { _ in throw CancellationError() }
        XCTAssertTrue(model.claimPresentation(presentation.id))
        XCTAssertTrue(model.restore(owner: presentation.id, reconnectTarget: presentation.target,
            reconnectContext: presentation.context, peerOnly: presentation.peerOnly))
        try await XCTUnwrap(model.resumeApprovalFlow(store: store, owner: presentation.id,
            prepareIfMissing: presentation.automaticallyRequestApproval)).value
        XCTAssertEqual(model.deviceRequest?.code, expected.code)
        XCTAssertEqual(model.approvalReturnState, "waiting")
        XCTAssertNil(model.problem)
        XCTAssertNil(model.pending)
        model.releasePresentation(presentation.id)
    }

    func testFreshConnectCreatesItsRequestWithoutConsumingAnInvitation() async throws {
        let expected = deviceRequestPreview
        var requests = 0
        var io = isolatedIO()
        io.load = { nil }
        io.preflight = { XCTFail("Showing a request does not start a passkey ceremony") }
        io.installationIdentity = {
            MeshIdentity(deviceSeed: "installation-key", deviceId: "installation-id",
                beginRequestId: "unused-begin", finishRequestId: "unused-finish")
        }
        io.prepareApprovalReturn = { identity, label in
            XCTAssertEqual(identity.deviceSeed, "installation-key")
            XCTAssertFalse(label.isEmpty)
            requests += 1
            return MeshApprovalReturnPrepared(request: expected, returnNonce: String(repeating: "e", count: 64),
                status: MeshApprovalReturnStatus(state: "waiting", delivery: nil))
        }
        io.begin = { _ in XCTFail("Opening Connect cannot spend an invitation"); throw CancellationError() }
        io.save = { _ in XCTFail("A public device request does not replace protected retry state") }
        io.issueDeviceApproval = { _, _ in XCTFail("A request cannot approve itself"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in
            XCTFail("Opening Connect does not require an imported code")
            throw CancellationError()
        }
        let owner = UUID(), store = LibraryStore(loadSession: { nil })
        XCTAssertTrue(model.claimPresentation(owner))
        XCTAssertTrue(model.restore(owner: owner, reconnectTarget: nil, reconnectContext: nil))
        try await XCTUnwrap(model.prepareDeviceRequest(store: store, owner: owner)).value
        XCTAssertEqual(requests, 1)
        XCTAssertEqual(model.deviceRequest?.code, expected.code)
        XCTAssertNil(model.pending)
        XCTAssertNil(model.preview)
        XCTAssertNil(model.problem)
        XCTAssertNil(store.session)
        model.releasePresentation(owner)
        XCTAssertNil(model.deviceRequest)
    }

    func testFreshRequestPreservesSavedConnectionsAndSignedInAccounts() throws {
        for state in ["pending", "signedIn", "peerOnly"] {
            let saved = MeshPending(identity: MeshIdentity(deviceSeed: "saved-key", deviceId: "saved-device",
                beginRequestId: "saved-begin", finishRequestId: "saved-finish"), code: "saved-invitation")
            var io = isolatedIO()
            io.load = { state == "pending" ? saved : nil }
            io.installationIdentity = { XCTFail("Existing connection context cannot create a fresh request"); throw CancellationError() }
            io.save = { _ in XCTFail("Opening Connect cannot overwrite saved work") }
            let model = MeshPairingModel(io: io) { _ in throw CancellationError() }
            let owner = UUID()
            let store = state == "signedIn" ? try issuerStore() : LibraryStore(loadSession: { nil })
            let context = store.accountContext
            XCTAssertTrue(model.claimPresentation(owner))
            XCTAssertTrue(model.restore(owner: owner, reconnectTarget: nil, reconnectContext: nil,
                peerOnly: state == "peerOnly"))
            XCTAssertNil(model.prepareDeviceRequest(store: store, owner: owner), state)
            XCTAssertNil(model.deviceRequest)
            XCTAssertEqual(model.pending?.code, state == "pending" ? saved.code : nil)
            XCTAssertEqual(model.pending?.identity.deviceSeed, state == "pending" ? "saved-key" : nil)
            XCTAssertEqual(store.accountContext, context)
            if state == "signedIn" { XCTAssertNotNil(store.session) }
            model.releasePresentation(owner)
        }
    }

    func testRetiredFreshConnectCannotPublishALateDeviceRequest() async throws {
        for change in ["dismiss", "account"] {
            let expected = deviceRequestPreview
            let entered = expectation(description: "Device request created for " + change)
            var reply: CheckedContinuation<MeshApprovalReturnPrepared, Never>?
            var io = isolatedIO()
            io.load = { nil }
            io.installationIdentity = {
                MeshIdentity(deviceSeed: "installation-key", deviceId: "installation-id",
                    beginRequestId: "unused-begin", finishRequestId: "unused-finish")
            }
            io.prepareApprovalReturn = { _, _ in
                await withCheckedContinuation { reply = $0; entered.fulfill() }
            }
            let model = MeshPairingModel(io: io) { _ in throw CancellationError() }
            let owner = UUID(), store = LibraryStore(loadSession: { nil })
            XCTAssertTrue(model.claimPresentation(owner))
            XCTAssertTrue(model.restore(owner: owner, reconnectTarget: nil, reconnectContext: nil))
            let work = try XCTUnwrap(model.prepareDeviceRequest(store: store, owner: owner))
            await fulfillment(of: [entered], timeout: 5)
            if change == "dismiss" {
                model.releasePresentation(owner)
            } else {
                let context = store.accountContext
                await store.signOut()
                XCTAssertNotEqual(store.accountContext, context)
            }
            reply?.resume(returning: MeshApprovalReturnPrepared(request: expected,
                returnNonce: String(repeating: "e", count: 64),
                status: MeshApprovalReturnStatus(state: "waiting", delivery: nil)))
            reply = nil
            await work.value
            XCTAssertNil(model.deviceRequest, change)
            XCTAssertNil(model.pending)
            model.releasePresentation(owner)
        }
    }

    func testApprovedDeviceImportsAutomaticallyAndReplaysTheExactSavedRequest() async throws {
        for source in ["text", "camera", "image", "deepLink"] {
            let expected = deviceApprovalPreview
            var saved: MeshPending?, sent: [MeshJSON] = []
            var keys = 0
            var io = isolatedIO()
            io.preflight = { XCTFail("Device approval does not open an Apple passkey ceremony") }
            io.begin = { _ in XCTFail("Device enrollment must not consume a legacy Begin"); throw CancellationError() }
            io.passkeyOptions = { _ in XCTFail("Device enrollment must not request OS credentials"); throw CancellationError() }
            io.authenticate = { _ in XCTFail("Device enrollment must not open OS authentication"); throw CancellationError() }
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
        var io = isolatedIO()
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
        var io = isolatedIO()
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
        var io = isolatedIO()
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
        var io = isolatedIO()
        io.load = { nil }
        io.issueDeviceApproval = { session, code in
            approvals += 1
            XCTAssertEqual(session.meshSessionId, store.session?.meshSessionId)
            XCTAssertEqual(code, expected.code)
            return MeshIssuedInvite(code: "approved", link: "bluefin://connect/approved",
                expiresAtUnixMs: UInt64(Date().addingTimeInterval(240).timeIntervalSince1970 * 1_000),
                intent: "device_approval", singleUse: true, handle: String(repeating: "c", count: 64),
                nativeLink: "bluefin://connect/approved")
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
        var io = isolatedIO()
        io.issueDeviceApproval = { _, _ in await withCheckedContinuation { reply = $0; entered.fulfill() } }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.decode("request", owner: owner, store: store)).value
        let issuerContext = store.accountContext
        let work = try XCTUnwrap(model.approveDevice(store: store, owner: owner))
        await fulfillment(of: [entered], timeout: 5)
        await store.signOut()
        XCTAssertNotEqual(store.accountContext, issuerContext, "The issuer account lifetime must actually retire")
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
        let expected = deviceConnectPreview
        var enrollments = 0, keys = 0
        var saved: MeshPending?
        var io = isolatedIO()
        io.preflight = { XCTFail("A built-in key does not preflight Apple credentials") }
        io.passkeyOptions = { _ in XCTFail("No OS credential options are needed"); throw CancellationError() }
        io.authenticate = { _ in XCTFail("No OS credential prompt is needed"); throw CancellationError() }
        io.decodeImage = { _ in expected }
        io.installationIdentity = {
            keys += 1
            return MeshIdentity(deviceSeed: "device", deviceId: "device",
                beginRequestId: "unused", finishRequestId: "old")
        }
        io.newFinishRequestId = { "saved-enrollment" }
        io.save = { saved = $0 }
        io.deviceApproval = { fields in
            enrollments += 1
            XCTAssertEqual(saved?.identity.finishRequestId, "saved-enrollment")
            XCTAssertEqual(fields["code"] as? String, expected.code)
            throw BluefinError.message("Reply lost")
        }
        let model = MeshPairingModel(io: io) { _ in expected }
        XCTAssertTrue(model.claimPresentation(owner))
        XCTAssertTrue(handoff.receive(.image(Data([1])), from: ticket))
        XCTAssertFalse(handoff.receive(.image(Data([2])), from: ticket))
        XCTAssertEqual(enrollments, 0)
        XCTAssertEqual(keys, 0, "The picker still owns presentation")
        let input = try XCTUnwrap(handoff.dismissed(ticket, presentation: owner, account: store.accountContext))
        guard case .image(let bytes) = input else { return XCTFail("The selected image changed") }
        try await XCTUnwrap(model.decodeImage(bytes, owner: owner, store: store)).value
        XCTAssertEqual(enrollments, 1)
        XCTAssertEqual(keys, 1)
        XCTAssertNil(handoff.dismissed(ticket, presentation: owner, account: store.accountContext))
        try await XCTUnwrap(model.decodeImage(bytes, owner: owner, store: store)).value
        XCTAssertEqual(enrollments, 1, "A pending enrollment cannot be replaced by another import")
        XCTAssertEqual(keys, 1)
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
        var io = isolatedIO()
        io.decodeImage = { _ in throw BluefinError.message("Invalid invitation image") }
        io.installationIdentity = { XCTFail("An invalid image cannot create authority"); throw CancellationError() }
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
        var io = isolatedIO()
        io.decodeImage = { _ in await withCheckedContinuation { reply = $0; entered.fulfill() } }
        io.installationIdentity = { XCTFail("A retired image cannot create authority"); throw CancellationError() }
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
        var io = isolatedIO()
        io.installationIdentity = { XCTFail("A changed account cannot create authority"); throw CancellationError() }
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

    func testConnectUsesTheBuiltInKeyForEveryInputAndReopensTheExactPendingRequest() async throws {
        for source in ["text", "camera", "image", "deepLink"] {
            let expected = deviceConnectPreview
            var saved: MeshPending?
            var identities = 0, allocations = 0
            var sent: [MeshJSON] = []
            var io = isolatedIO()
            io.preflight = { XCTFail("Connect cannot depend on an RP or OS credentials") }
            io.begin = { _ in XCTFail("A new device capability cannot be claimed as legacy login"); throw CancellationError() }
            io.passkeyOptions = { _ in XCTFail("Connect must not request Apple passkey options"); throw CancellationError() }
            io.authenticate = { _ in XCTFail("Connect must not open an Apple passkey prompt"); throw CancellationError() }
            io.decodeImage = { _ in expected }
            io.installationIdentity = {
                identities += 1
                return MeshIdentity(deviceSeed: "installation-key", deviceId: "installation-device",
                    beginRequestId: "unused-begin", finishRequestId: "old-finish")
            }
            io.newFinishRequestId = { allocations += 1; return "same-enrollment" }
            io.load = { saved }
            io.save = { saved = $0 }
            io.clear = { saved = nil }
            io.deviceApproval = { fields in
                XCTAssertEqual(saved?.code, expected.code)
                XCTAssertEqual(saved?.identity.finishRequestId, "same-enrollment", "Save before sending")
                sent.append(try MeshJSON.from(fields))
                throw BluefinError.message("Reply lost")
            }
            let model = MeshPairingModel(io: io) { _ in expected }
            let owner = UUID(), store = LibraryStore(loadSession: { nil })
            XCTAssertTrue(model.claimPresentation(owner))
            XCTAssertTrue(model.restore(owner: owner, reconnectTarget: nil, reconnectContext: nil))
            let decode = source == "image" ? model.decodeImage(Data([1]), owner: owner, store: store) :
                model.decode(source, owner: owner, linkAutomatically: true, store: store)
            try await XCTUnwrap(decode).value
            XCTAssertEqual(sent.count, 1, "A deliberate \(source) input continues the same native flow")
            XCTAssertEqual(identities, 1)
            XCTAssertEqual(allocations, 1)
            try await XCTUnwrap(model.resume(owner: owner)).value
            XCTAssertEqual(sent.count, 1, "Quiet restoration does not resubmit a network request")
            try await XCTUnwrap(model.resume(owner: owner, store: store)).value
            XCTAssertEqual(sent.count, 2)
            XCTAssertEqual(sent[0], sent[1])
            model.releasePresentation(owner)
            let reopened = MeshPairingModel(io: io) { _ in expected }
            let nextOwner = UUID()
            XCTAssertTrue(reopened.claimPresentation(nextOwner))
            XCTAssertTrue(reopened.restore(owner: nextOwner, reconnectTarget: nil, reconnectContext: nil))
            try await XCTUnwrap(reopened.resume(owner: nextOwner)).value
            XCTAssertEqual(sent.count, 2)
            try await XCTUnwrap(reopened.resume(owner: nextOwner, store: store)).value
            XCTAssertEqual(sent.count, 3)
            XCTAssertEqual(sent[0], sent[2], "Reopening retains the exact key, code, request and label")
            XCTAssertEqual(identities, 1)
            XCTAssertEqual(allocations, 1)
            reopened.releasePresentation(nextOwner)
        }
    }

    func testFailedDurableSaveNeverClaimsOrOpensSignIn() async throws {
        let expected = deviceConnectPreview
        var io = isolatedIO()
        io.preflight = { XCTFail("Connect does not preflight Apple credentials") }
        io.installationIdentity = {
            MeshIdentity(deviceSeed: "fixture", deviceId: "fixture", beginRequestId: "unused", finishRequestId: "old")
        }
        io.newFinishRequestId = { "new-request" }
        io.save = { _ in throw BluefinError.message("Protected storage unavailable") }
        io.deviceApproval = { _ in XCTFail("An unsaved request cannot consume an invitation"); throw CancellationError() }
        io.begin = { _ in XCTFail("An unsaved request cannot claim a legacy invitation"); throw CancellationError() }
        io.authenticate = { _ in XCTFail("An unsaved request cannot open sign-in"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.decode("fixture", owner: owner)).value
        try await XCTUnwrap(model.begin(store: LibraryStore(loadSession: { nil }), owner: owner)).value
        XCTAssertNil(model.pending)
        XCTAssertEqual(model.problem, "Protected storage unavailable")
        model.releasePresentation(owner)
    }

    func testDismissedConnectKeepsTheEnrollmentReceiptWithoutAdoptingIt() async throws {
        let expected = deviceConnectPreview, entered = expectation(description: "Enrollment sent")
        var receipt: CheckedContinuation<MeshDeviceApprovalResult, Never>?
        var saved: MeshPending?
        var io = isolatedIO()
        io.preflight = { XCTFail("Connect must not open an Apple credential flow") }
        io.installationIdentity = {
            MeshIdentity(deviceSeed: "fixture", deviceId: "fixture", beginRequestId: "unused", finishRequestId: "old")
        }
        io.newFinishRequestId = { "same-enrollment" }
        io.save = { saved = $0 }
        io.deviceApproval = { _ in await withCheckedContinuation { receipt = $0; entered.fulfill() } }
        io.acceptSession = { _, _, _, _, _ in XCTFail("A dismissed screen cannot adopt an account") }
        io.authenticate = { _ in XCTFail("A dismissed screen cannot open authentication"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.decode("fixture", owner: owner)).value
        let work = try XCTUnwrap(model.begin(store: LibraryStore(loadSession: { nil }), owner: owner))
        await fulfillment(of: [entered], timeout: 5)
        model.releasePresentation(owner)
        receipt?.resume(returning: MeshDeviceApprovalResult(kind: "session",
            session: MeshCompletion(kind: "session", id: "saved-receipt", userId: "account",
                apiOrigin: "https://accounts.example"),
            serverAddress: .object(["service": .string("bluefin/connect/1")])))
        receipt = nil
        await work.value
        XCTAssertEqual(saved?.completion?.id, "saved-receipt")
        XCTAssertEqual(saved?.identity.deviceSeed, "fixture")
        XCTAssertEqual(saved?.identity.finishRequestId, "same-enrollment")
        XCTAssertNotNil(saved?.deviceApprovalAddress)
        XCTAssertNil(saved?.code)
        XCTAssertNil(model.presentationOwner)
    }

    func testBuiltInKeyReceiptIsDurableBeforeActivationAndRetriesWithoutResending() async throws {
        let expected = deviceConnectPreview
        var saved: MeshPending?
        var enrollments = 0, activations = 0
        var io = isolatedIO()
        io.preflight = { XCTFail("No OS credential preflight is permitted") }
        io.passkeyOptions = { _ in XCTFail("No OS options are permitted"); throw CancellationError() }
        io.authenticate = { _ in XCTFail("No OS prompt is permitted"); throw CancellationError() }
        io.installationIdentity = { MeshIdentity(deviceSeed: "same-installation", deviceId: "same-device",
            beginRequestId: "unused", finishRequestId: "old") }
        io.newFinishRequestId = { "same-enrollment" }
        io.save = { saved = $0 }
        io.clear = { saved = nil }
        io.deviceApproval = { fields in
            enrollments += 1
            XCTAssertEqual(fields["requestId"] as? String, "same-enrollment")
            XCTAssertEqual(saved?.identity.finishRequestId, "same-enrollment")
            return MeshDeviceApprovalResult(kind: "session",
                session: MeshCompletion(kind: "session", id: "same-receipt", userId: "account",
                    apiOrigin: "https://accounts.example"),
                serverAddress: .object(["service": .string("bluefin/connect/1")]))
        }
        io.acceptSession = { _, connection, _, _, _ in
            activations += 1
            XCTAssertEqual(saved?.completion?.id, connection.sessionId, "Persist before activation")
            XCTAssertEqual(connection.deviceSeed, "same-installation")
            if activations == 1 { throw BluefinError.message("Activation interrupted") }
        }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID(), store = LibraryStore(loadSession: { nil })
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.decode("fixture", owner: owner, store: store)).value
        XCTAssertEqual(enrollments, 1)
        XCTAssertEqual(activations, 1)
        XCTAssertEqual(saved?.completion?.id, "same-receipt")
        XCTAssertNil(saved?.code)
        XCTAssertEqual(model.problem, "Activation interrupted")
        try await XCTUnwrap(model.resume(owner: owner, store: store)).value
        XCTAssertEqual(enrollments, 1, "A durable receipt is adopted without another network enrollment")
        XCTAssertEqual(activations, 2)
        XCTAssertNil(saved)
        XCTAssertNil(model.pending)
        model.releasePresentation(owner)
    }

    func testLegacyCodesRequireAFreshBuiltInCodeWithoutSpendingOrOpeningOSCredentials() async throws {
        for intent in ["login", "signup"] {
            let expected = MeshInvitePreview(code: "old-code", link: "bluefin://synthetic",
                expiresAtUnixMs: UInt64(Date().addingTimeInterval(240).timeIntervalSince1970 * 1_000),
                intent: intent, accountLinked: true, singleUse: true, service: "bluefin/connect/1")
            var io = isolatedIO()
            io.preflight = { XCTFail("A legacy code must not start OS credential preflight") }
            io.installationIdentity = { XCTFail("A legacy code cannot start a new enrollment"); throw CancellationError() }
            io.begin = { _ in XCTFail("A legacy code must not be consumed"); throw CancellationError() }
            io.deviceApproval = { _ in XCTFail("Legacy intent cannot be reinterpreted as device authority"); throw CancellationError() }
            io.passkeyOptions = { _ in XCTFail("No new OS ceremony"); throw CancellationError() }
            io.authenticate = { _ in XCTFail("No OS authentication"); throw CancellationError() }
            io.save = { _ in XCTFail("A rejected legacy code cannot replace a pending request") }
            let model = MeshPairingModel(io: io) { _ in expected }
            let owner = UUID()
            XCTAssertTrue(model.claimPresentation(owner))
            try await XCTUnwrap(model.decode("old", owner: owner, store: LibraryStore(loadSession: { nil }))).value
            XCTAssertNil(model.pending)
            XCTAssertEqual(model.preview?.code, expected.code)
            XCTAssertEqual(model.problem, "Create a new Bluefin Connect code on your NAS or connected Bluefin app. This older code requires a sign-in method that Bluefin Connect no longer opens.")
            model.releasePresentation(owner)
        }
    }

    func testAutomaticReturnCannotAcknowledgeBeforeTheEnrollmentIsDurable() async throws {
        let returned = returnedApproval(), expected = deviceApprovalPreview
        var receiver: MeshApprovalReturnJournal?
        var acknowledgements = 0
        var io = isolatedIO()
        io.saveReturn = { receiver = $0 }
        io.loadReturn = { receiver }
        io.approvalReturnStatus = { _ in MeshApprovalReturnStatus(state: "received", delivery: returned) }
        io.save = { _ in throw BluefinError.message("Enrollment journal unavailable") }
        io.persistApprovalReturn = { _, _ in
            acknowledgements += 1
            XCTFail("An unsaved enrollment cannot acknowledge persistence")
            throw CancellationError()
        }
        io.deviceApproval = { _ in XCTFail("An unsaved enrollment cannot reach the NAS"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID(), store = LibraryStore(loadSession: { nil })
        XCTAssertTrue(model.claimPresentation(owner))
        XCTAssertTrue(model.restore(owner: owner, reconnectTarget: nil, reconnectContext: nil))
        try await XCTUnwrap(model.prepareDeviceRequest(store: store, owner: owner)).value
        XCTAssertEqual(receiver?.request.code, model.deviceRequest?.code, "Save the request before displaying its QR")
        try await XCTUnwrap(model.pollApprovalReturn(store: store, owner: owner)).value
        XCTAssertEqual(acknowledgements, 0)
        XCTAssertNil(receiver?.delivery)
        XCTAssertNil(model.pending)
        XCTAssertEqual(model.problem, "Enrollment journal unavailable")
        model.releasePresentation(owner)
    }

    func testAutomaticReturnPersistsTheExactDeliveryAndResumesItsEnrollment() async throws {
        let returned = returnedApproval(), expected = deviceApprovalPreview
        var receiver: MeshApprovalReturnJournal?, saved: MeshPending?
        var sent: [MeshJSON] = []
        var acknowledgements = 0, allocations = 0
        var io = isolatedIO()
        io.saveReturn = { receiver = $0 }
        io.loadReturn = { receiver }
        io.save = { saved = $0 }
        io.load = { saved }
        io.newFinishRequestId = { allocations += 1; return "same-return-enrollment" }
        io.approvalReturnStatus = { _ in MeshApprovalReturnStatus(state: "received", delivery: returned) }
        io.persistApprovalReturn = { code, delivery in
            acknowledgements += 1
            XCTAssertEqual(code, receiver?.request.code)
            XCTAssertEqual(delivery, returned)
            XCTAssertEqual(saved?.approvalReturn?.delivery, returned)
            XCTAssertEqual(saved?.code, delivery.code)
            XCTAssertEqual(saved?.identity.finishRequestId, "same-return-enrollment")
            XCTAssertEqual(receiver?.enrollment?.identity.finishRequestId, "same-return-enrollment")
            return MeshApprovalReturnStatus(state: "persisted", delivery: delivery)
        }
        io.listenForApproval = { identity, journal in
            XCTAssertEqual(identity.deviceSeed, "installation-key")
            if let delivery = journal.delivery {
                XCTAssertEqual(delivery, returned)
                XCTAssertEqual(saved?.approvalReturn?.delivery, delivery, "Only durable delivery may restore persisted state")
            }
            return MeshApprovalReturnStatus(state: journal.delivery == nil ? "waiting" : "persisted",
                delivery: journal.delivery)
        }
        io.deviceApproval = { fields in
            sent.append(try MeshJSON.from(fields))
            throw BluefinError.message("NAS reply lost")
        }
        io.preflight = { XCTFail("Automatic return must not open OS credentials") }
        io.passkeyOptions = { _ in XCTFail("Automatic return must not request OS options"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in expected }
        let owner = UUID(), store = LibraryStore(loadSession: { nil })
        XCTAssertTrue(model.claimPresentation(owner))
        XCTAssertTrue(model.restore(owner: owner, reconnectTarget: nil, reconnectContext: nil))
        try await XCTUnwrap(model.prepareDeviceRequest(store: store, owner: owner)).value
        try await XCTUnwrap(model.pollApprovalReturn(store: store, owner: owner)).value
        XCTAssertEqual(sent.count, 1)
        XCTAssertEqual(acknowledgements, 1)
        XCTAssertEqual(saved?.approvalReturn?.delivery, returned)
        XCTAssertEqual(receiver?.delivery, returned)
        model.releasePresentation(owner)
        let reopened = MeshPairingModel(io: io) { _ in XCTFail("Recovery must not decode a new invitation"); throw CancellationError() }
        let next = UUID()
        XCTAssertTrue(reopened.claimPresentation(next))
        XCTAssertTrue(reopened.restore(owner: next, reconnectTarget: nil, reconnectContext: nil))
        try await XCTUnwrap(reopened.resume(owner: next, store: store)).value
        XCTAssertEqual(sent.count, 2)
        XCTAssertEqual(sent[0], sent[1], "Restart retains exact device key, capability, label and request ID")
        XCTAssertEqual(allocations, 1)
        reopened.releasePresentation(next)
    }

    func testReturnRejectsDifferentRequestsAndUnboundConnectionCapabilities() async throws {
        for mismatch in ["request", "intent"] {
            let returned = returnedApproval(requestHash: mismatch == "request" ? String(repeating: "9", count: 64) : nil)
            let decoded = mismatch == "intent" ? deviceConnectPreview : deviceApprovalPreview
            var io = isolatedIO()
            io.approvalReturnStatus = { _ in MeshApprovalReturnStatus(state: "received", delivery: returned) }
            io.save = { _ in XCTFail("An unbound return cannot reserve an enrollment") }
            io.persistApprovalReturn = { _, _ in XCTFail("An unbound return cannot be acknowledged"); throw CancellationError() }
            io.deviceApproval = { _ in XCTFail("An unbound return cannot enroll"); throw CancellationError() }
            let model = MeshPairingModel(io: io) { _ in decoded }
            let owner = UUID(), store = LibraryStore(loadSession: { nil })
            XCTAssertTrue(model.claimPresentation(owner))
            try await XCTUnwrap(model.prepareDeviceRequest(store: store, owner: owner)).value
            try await XCTUnwrap(model.pollApprovalReturn(store: store, owner: owner)).value
            XCTAssertNil(model.pending, mismatch)
            XCTAssertNotNil(model.problem, mismatch)
            model.releasePresentation(owner)
        }
    }

    func testIssuerPersistsDeliveryBeforeSendingAndRetriesTheSameApproval() async throws {
        let request = deviceRequestPreview, store = try issuerStore()
        var saved: MeshApprovalDeliveryJournal?
        var sent: [String] = []
        var io = isolatedIO()
        io.saveDelivery = { saved = $0 }
        io.loadDelivery = { saved }
        io.issueDeviceApproval = { _, code in
            XCTAssertEqual(code, request.code)
            return MeshIssuedInvite(code: "bound-approval", link: "https://accounts.example/#bluefin-connect=bound-approval",
                expiresAtUnixMs: UInt64(Date().addingTimeInterval(240).timeIntervalSince1970 * 1_000),
                intent: "device_approval", singleUse: true, handle: String(repeating: "c", count: 64))
        }
        io.deliverApproval = { identity, journal in
            XCTAssertEqual(saved?.deliveryId, journal.deliveryId, "Save before sending")
            XCTAssertEqual(saved?.invitation.code, journal.invitation.code)
            XCTAssertEqual(identity.deviceId, journal.installationDeviceId)
            sent.append(journal.request.code + "|" + journal.invitation.code + "|" + journal.deliveryId)
            return MeshApprovalDeliveryResult(requestHash: try XCTUnwrap(request.requestHash),
                deliveryId: journal.deliveryId, approvalHash: String(repeating: "d", count: 64), state: "pending")
        }
        let model = MeshPairingModel(io: io) { _ in request }
        let owner = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.decode("request", owner: owner, store: store)).value
        XCTAssertTrue(sent.isEmpty, "Import cannot approve itself")
        try await XCTUnwrap(model.approveDevice(store: store, owner: owner)).value
        XCTAssertEqual(sent.count, 1)
        try await XCTUnwrap(model.pollApprovalReturn(store: store, owner: owner)).value
        XCTAssertEqual(sent.count, 2)
        XCTAssertEqual(sent[0], sent[1])
        let context = store.accountContext
        await store.signOut()
        XCTAssertNotEqual(store.accountContext, context)
        try await XCTUnwrap(model.pollApprovalReturn(store: store, owner: owner)).value
        XCTAssertEqual(sent.count, 2, "A retired account cannot send its saved approval")
        XCTAssertNotNil(saved, "Unknown delivery remains recoverable instead of being called complete")
        model.releasePresentation(owner)
    }

    func testFailedSenderJournalCannotDeliverAnApprovedCapability() async throws {
        let request = deviceRequestPreview, store = try issuerStore()
        var io = isolatedIO()
        io.issueDeviceApproval = { _, _ in
            MeshIssuedInvite(code: "bound", link: "https://accounts.example/#bluefin-connect=bound",
                expiresAtUnixMs: UInt64(Date().addingTimeInterval(240).timeIntervalSince1970 * 1_000),
                intent: "device_approval", singleUse: true, handle: String(repeating: "c", count: 64))
        }
        io.saveDelivery = { _ in throw BluefinError.message("Delivery journal unavailable") }
        io.deliverApproval = { _, _ in XCTFail("An unjournaled capability cannot be sent"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in request }
        let owner = UUID()
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.decode("request", owner: owner, store: store)).value
        try await XCTUnwrap(model.approveDevice(store: store, owner: owner)).value
        XCTAssertNil(model.approvalInvitation)
        XCTAssertFalse(model.deliveryPending)
        XCTAssertEqual(model.problem, "Delivery journal unavailable")
        model.releasePresentation(owner)
    }

    func testExplicitRequestCancellationIsSavedAndKeepsTheInstallationKey() async throws {
        var receiver: MeshApprovalReturnJournal?
        var cancellations = 0, keys = 0
        var io = isolatedIO()
        let installation = MeshIdentity(deviceSeed: "persistent-key", deviceId: "persistent-device",
            beginRequestId: "unused", finishRequestId: "old")
        io.installationIdentity = { keys += 1; return installation }
        io.saveReturn = { receiver = $0 }
        io.loadReturn = { receiver }
        io.clearReturn = { receiver = nil }
        io.cancelApprovalReturn = { code in
            XCTAssertEqual(receiver?.request.code, code)
            XCTAssertEqual(receiver?.cancelled, true, "Fence enrollment durably before retiring its listener")
            cancellations += 1
            return MeshApprovalReturnStatus(state: "cancelled", delivery: nil)
        }
        let model = MeshPairingModel(io: io) { _ in throw CancellationError() }
        let owner = UUID(), store = LibraryStore(loadSession: { nil })
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.prepareDeviceRequest(store: store, owner: owner)).value
        try await XCTUnwrap(model.cancelApproval(owner: owner)).value
        XCTAssertEqual(cancellations, 1)
        XCTAssertNil(receiver)
        XCTAssertNil(model.pending)
        try await XCTUnwrap(model.prepareDeviceRequest(store: store, owner: owner)).value
        XCTAssertEqual(keys, 2, "The same protected identity is loaded for the new request")
        XCTAssertEqual(installation.deviceSeed, "persistent-key")
        XCTAssertNotNil(receiver)
        model.releasePresentation(owner)
    }

    func testExpiredReturnDoesNotBlockTheAutomaticExactNASEnrollmentRetry() async throws {
        let expected = deviceApprovalPreview, request = deviceRequestPreview
        let expired = MeshInvitePreview(code: request.code, link: request.link, expiresAtUnixMs: 1,
            intent: request.intent, accountLinked: false, singleUse: false, service: request.service,
            recipientFingerprint: request.recipientFingerprint, deviceLabel: request.deviceLabel,
            automaticReturn: true, requestHash: request.requestHash)
        let identity = MeshIdentity(deviceSeed: "installation-key", deviceId: "installation-id",
            beginRequestId: "unused", finishRequestId: "same-enrollment")
        let returned = MeshApprovalReturnJournal(request: expired, returnNonce: String(repeating: "f", count: 64),
            delivery: returnedApproval(), enrollment: MeshApprovalEnrollment(identity: identity, deviceLabel: "Bluefin TV"))
        var saved: MeshPending? = MeshPending(identity: identity, code: expected.code,
            deviceApprovalLabel: "Bluefin TV", approvalReturn: returned)
        let waiting = expectation(description: "Saved operation watcher is waiting")
        let retried = expectation(description: "Expired return does not stop automatic NAS retry")
        var wake: CheckedContinuation<Void, Never>?
        var sent: [MeshJSON] = [], delays: [UInt64] = []
        var io = isolatedIO()
        io.load = { saved }
        io.save = { saved = $0 }
        io.listenForApproval = { _, _ in XCTFail("An expired request cannot open a new listener"); throw CancellationError() }
        io.approvalReturnStatus = { _ in XCTFail("Saved NAS work precedes expired return status"); throw CancellationError() }
        io.waitForReturnUpdate = { delay in
            delays.append(delay)
            if delays.count == 1 { await withCheckedContinuation { wake = $0; waiting.fulfill() } }
            else { try await Task.sleep(nanoseconds: 60_000_000_000) }
        }
        io.deviceApproval = { fields in
            sent.append(try MeshJSON.from(fields))
            XCTAssertEqual(fields["code"] as? String, expected.code)
            XCTAssertEqual(fields["requestId"] as? String, "same-enrollment")
            if sent.count == 2 { retried.fulfill() }
            throw BluefinError.message("Receipt reply lost")
        }
        let model = MeshPairingModel(io: io) { _ in throw CancellationError() }
        let owner = UUID(), store = LibraryStore(loadSession: { nil })
        defer { wake?.resume(); model.releasePresentation(owner) }
        XCTAssertTrue(model.claimPresentation(owner))
        XCTAssertTrue(model.restore(owner: owner, reconnectTarget: nil, reconnectContext: nil))
        try await XCTUnwrap(model.resume(owner: owner, store: store)).value
        await fulfillment(of: [waiting], timeout: 5)
        XCTAssertEqual(sent.count, 1)
        wake?.resume(); wake = nil
        await fulfillment(of: [retried], timeout: 5)
        XCTAssertEqual(sent.count, 2)
        XCTAssertEqual(sent.first, sent.last)
        XCTAssertEqual(delays.first, 1)
        XCTAssertEqual(saved?.identity.finishRequestId, "same-enrollment")
    }

    func testVerifiedEnrollmentRejectionCannotResurrectAfterCleanupFails() async throws {
        let requestID = String(repeating: "e", count: 64)
        let identity = MeshIdentity(deviceSeed: "installation-key", deviceId: "installation-id",
            beginRequestId: "unused", finishRequestId: requestID)
        let returned = MeshApprovalReturnJournal(request: deviceRequestPreview,
            returnNonce: String(repeating: "f", count: 64), delivery: returnedApproval(),
            enrollment: MeshApprovalEnrollment(identity: identity, deviceLabel: "Bluefin TV"))
        var receiver: MeshApprovalReturnJournal? = returned
        var saved: MeshPending? = MeshPending(identity: identity, code: deviceApprovalPreview.code,
            deviceApprovalLabel: "Bluefin TV", approvalReturn: returned)
        let rejection = MeshDeviceApprovalResult(kind: "device_enroll_rejected", session: nil, serverAddress: nil,
            requestId: requestID, requestHash: String(repeating: "1", count: 64),
            invitationId: String(repeating: "2", count: 64), deviceFingerprint: String(repeating: "a", count: 64))
        var sends = 0, validations = 0, cleanups = 0
        var io = isolatedIO()
        io.load = { saved }; io.save = { saved = $0 }; io.clear = { saved = nil }
        io.loadReturn = { receiver }; io.saveReturn = { receiver = $0 }
        io.clearReturn = {
            cleanups += 1
            XCTAssertEqual(saved?.enrollmentRejection?.requestId, requestID, "Save terminal proof before cleanup")
            if cleanups == 1 { throw BluefinError.message("Protected cleanup unavailable") }
            receiver = nil
        }
        io.deviceApproval = { _ in sends += 1; return rejection }
        io.resolveDeviceApproval = { _ in XCTFail("A proven terminal operation cannot reach the NAS again"); throw CancellationError() }
        io.validateDeviceApprovalRejection = { fields, result in
            validations += 1
            XCTAssertEqual(fields["requestId"] as? String, result.requestId)
            XCTAssertEqual(fields["code"] as? String, returned.delivery?.code)
            XCTAssertEqual(fields["deviceSeed"] as? String, identity.deviceSeed)
        }
        io.cancelApprovalReturn = { _ in
            XCTAssertEqual(saved?.enrollmentRejection?.kind, "device_enroll_rejected")
            XCTAssertEqual(receiver?.cancelled, true)
            return MeshApprovalReturnStatus(state: "cancelled", delivery: returned.delivery)
        }
        let store = LibraryStore(loadSession: { nil }), owner = UUID()
        let first = MeshPairingModel(io: io) { _ in throw CancellationError() }
        XCTAssertTrue(first.claimPresentation(owner))
        XCTAssertTrue(first.restore(owner: owner, reconnectTarget: nil, reconnectContext: nil))
        try await XCTUnwrap(first.resume(owner: owner, store: store)).value
        XCTAssertEqual(first.problem, "Protected cleanup unavailable")
        XCTAssertEqual(saved?.enrollmentRejection?.requestId, requestID)
        XCTAssertEqual(receiver?.cancelled, true)
        first.releasePresentation(owner)
        let reopened = MeshPairingModel(io: io) { _ in throw CancellationError() }, next = UUID()
        defer { reopened.releasePresentation(next) }
        XCTAssertTrue(reopened.claimPresentation(next))
        XCTAssertTrue(reopened.restore(owner: next, reconnectTarget: nil, reconnectContext: nil))
        try await XCTUnwrap(reopened.resume(owner: next, store: store)).value
        try await XCTUnwrap(reopened.pollApprovalReturn(store: store, owner: next)).value
        XCTAssertEqual(sends, 1)
        XCTAssertEqual(validations, 2)
        XCTAssertNil(saved); XCTAssertNil(receiver); XCTAssertNil(reopened.pending)
        XCTAssertEqual(identity.deviceSeed, "installation-key")
    }

    func testUnverifiedEnrollmentRejectionsKeepTheExactSavedOperation() async throws {
        for scenario in ["generic", "wrongRequest", "wrongFingerprint"] {
            let identity = MeshIdentity(deviceSeed: "protected-key", deviceId: "protected-device",
                beginRequestId: "unused", finishRequestId: String(repeating: "e", count: 64))
            var saved: MeshPending? = MeshPending(identity: identity, code: deviceApprovalPreview.code,
                deviceApprovalLabel: "Bluefin TV")
            var io = isolatedIO()
            io.load = { saved }; io.save = { saved = $0 }
            io.clear = { XCTFail("An unverified outcome cannot clear pending work") }
            io.deviceApproval = { _ in
                MeshDeviceApprovalResult(kind: scenario == "generic" ? "unavailable" : "device_enroll_rejected",
                    session: nil, serverAddress: nil,
                    requestId: scenario == "wrongRequest" ? String(repeating: "d", count: 64) : identity.finishRequestId,
                    requestHash: String(repeating: "1", count: 64),
                    invitationId: String(repeating: "2", count: 64), deviceFingerprint: String(repeating: "3", count: 64))
            }
            io.validateDeviceApprovalRejection = { _, _ in
                XCTAssertEqual(scenario, "wrongFingerprint")
                throw BluefinError.message("Canonical device binding mismatch")
            }
            let model = MeshPairingModel(io: io) { _ in throw CancellationError() }, owner = UUID()
            XCTAssertTrue(model.claimPresentation(owner))
            XCTAssertTrue(model.restore(owner: owner, reconnectTarget: nil, reconnectContext: nil))
            try await XCTUnwrap(model.resume(owner: owner, store: LibraryStore(loadSession: { nil }))).value
            XCTAssertEqual(saved?.identity.finishRequestId, identity.finishRequestId, scenario)
            XCTAssertEqual(saved?.code, deviceApprovalPreview.code, scenario)
            XCTAssertNil(saved?.enrollmentRejection, scenario)
            XCTAssertNotNil(model.problem, scenario)
            model.releasePresentation(owner)
        }
    }

    func testCancelledReturnRestoresOnlyANonmintingEnrollmentResolution() async throws {
        let identity = MeshIdentity(deviceSeed: "installation-key", deviceId: "installation-id",
            beginRequestId: "unused", finishRequestId: String(repeating: "e", count: 64))
        let returned = MeshApprovalReturnJournal(request: deviceRequestPreview,
            returnNonce: String(repeating: "f", count: 64), delivery: returnedApproval(),
            enrollment: MeshApprovalEnrollment(identity: identity, deviceLabel: "Bluefin TV"), cancelled: true)
        var saved: MeshPending?
        var resolutions: [MeshJSON] = []
        var io = isolatedIO()
        io.load = { saved }; io.loadReturn = { returned }
        io.save = {
            XCTAssertEqual($0.discardRequested, true, "Restoration must atomically retain the cancellation fence")
            saved = $0
        }
        io.deviceApproval = { _ in XCTFail("Cancellation cannot mint a device grant"); throw CancellationError() }
        io.resolveDeviceApproval = { fields in
            XCTAssertEqual(saved?.discardRequested, true)
            resolutions.append(try MeshJSON.from(fields))
            throw BluefinError.message("NAS temporarily unreachable")
        }
        io.cancelApprovalReturn = { _ in MeshApprovalReturnStatus(state: "cancelled", delivery: returned.delivery) }
        io.newFinishRequestId = { XCTFail("Cancelled recovery retains its original operation"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in throw CancellationError() }, owner = UUID()
        let store = LibraryStore(loadSession: { nil })
        XCTAssertTrue(model.claimPresentation(owner))
        XCTAssertTrue(model.restore(owner: owner, reconnectTarget: nil, reconnectContext: nil))
        try await XCTUnwrap(model.resumeApprovalFlow(store: store, owner: owner)).value
        XCTAssertEqual(resolutions.count, 1)
        XCTAssertEqual(saved?.discardRequested, true)
        model.releasePresentation(owner)
        let reopened = MeshPairingModel(io: io) { _ in throw CancellationError() }, next = UUID()
        defer { reopened.releasePresentation(next) }
        XCTAssertTrue(reopened.claimPresentation(next))
        XCTAssertTrue(reopened.restore(owner: next, reconnectTarget: nil, reconnectContext: nil))
        try await XCTUnwrap(reopened.resume(owner: next, store: store)).value
        XCTAssertEqual(resolutions.count, 2)
        XCTAssertEqual(resolutions.first, resolutions.last)
        XCTAssertEqual(saved?.identity.deviceSeed, identity.deviceSeed)
        XCTAssertEqual(saved?.identity.finishRequestId, identity.finishRequestId)
    }

    func testAccountRetirementWhilePollingCannotJournalOrConsumeAReturnedGrant() async throws {
        let entered = expectation(description: "Return status pending")
        var response: CheckedContinuation<MeshApprovalReturnStatus, Never>?
        var io = isolatedIO()
        io.approvalReturnStatus = { _ in await withCheckedContinuation { response = $0; entered.fulfill() } }
        io.save = { _ in XCTFail("A retired context cannot reserve enrollment") }
        io.persistApprovalReturn = { _, _ in XCTFail("A retired context cannot acknowledge a new delivery"); throw CancellationError() }
        io.deviceApproval = { _ in XCTFail("A retired context cannot spend approval"); throw CancellationError() }
        let model = MeshPairingModel(io: io) { _ in self.deviceApprovalPreview }
        let owner = UUID(), store = LibraryStore(loadSession: { nil })
        XCTAssertTrue(model.claimPresentation(owner))
        try await XCTUnwrap(model.prepareDeviceRequest(store: store, owner: owner)).value
        let work = try XCTUnwrap(model.pollApprovalReturn(store: store, owner: owner))
        await fulfillment(of: [entered], timeout: 5)
        let original = store.accountContext
        await store.signOut()
        XCTAssertNotEqual(store.accountContext, original)
        response?.resume(returning: MeshApprovalReturnStatus(state: "received", delivery: returnedApproval()))
        response = nil
        await work.value
        XCTAssertNil(model.pending)
        model.releasePresentation(owner)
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
