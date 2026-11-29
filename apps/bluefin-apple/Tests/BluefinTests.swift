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


final class MeshReconnectTargetTests: XCTestCase {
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
}

/// These fixtures hold the same task used by the real decoder/FFI. They exercise
/// presentation ownership without opening a browser or changing saved accounts.
@MainActor final class MeshPairingPresentationTests: XCTestCase {
    private var preview: MeshInvitePreview {
        MeshInvitePreview(code: "synthetic-local-invitation", link: "bluefin://synthetic",
            expiresAtUnixMs: 1, intent: "login", accountLinked: true, singleUse: true,
            service: "bluefin/connect/1")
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
