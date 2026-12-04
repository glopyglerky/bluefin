import Foundation
import Security
import ImageIO

enum BluefinQrAppearance: String, CaseIterable, Hashable, Sendable {
    case light, dark
}

/// Native vector artwork, plus the unchanged Rust PNG for callers and image export.
struct BluefinQrImage {
    let image: CGImage
    let png: Data
    let vector: BluefinQrDrawing
}

enum RustBridge {
    private static let cleanupOperations: Set<String> = ["releasePlayback", "stopPlaybackProxy", "downloadCancel", "freeLibraryCancel", "meshDeviceLinkRetire", "meshApprovalReturnCancel", "cancelKaraokePreparation", "meshCloseResources", "meshSuspendResources", "meshLocalSignOut", "meshRevoke", "retirePreviousServerSession", "peerMediaClose", "peerMediaRevoke", "peerMediaRevokePeer", "peerStorageStop", "peerStorageRevokePeer", "meshProtocolsRevoke", "meshProtocolsRevokePeer", "meshProtocolsLeave", "meshProtocolsStop", "meshProtocolsNetworkChanged"]

    private enum MeshOwnerOperation: String {
        case admit = "meshSessionAdmit", capture = "meshSessionOwner"
    }

    /// Called only by checked active restoration or adoption, never as request recovery.
    /// The stamp is process-local and is not written into the protected credential.
    static func admitMeshSession(_ connection: MeshSavedSession) throws {
        guard try !MeshRevocationVault.contains(connection.sessionId) else {
            throw BluefinError.message("This device connection is being signed out.")
        }
        let relays = Bundle.main.object(forInfoDictionaryKey: "BluefinMeshRelayAllowlist") as? [String] ?? []
        let fields = MeshRelayRoutes.applyingApprovedFallback(to: ["mesh": connection.fields,
            "relayAllowlist": relays], approvedRelays: relays)
        _ = try meshOwner(.admit, fields: fields)
    }

    private static func meshOwner(_ operation: MeshOwnerOperation, fields: [String: Any]) throws -> String {
        let request: [String: Any] = ["operation": operation.rawValue,
            "mesh": fields["mesh"] ?? NSNull(), "relayAllowlist": fields["relayAllowlist"] ?? []]
        let data = try JSONSerialization.data(withJSONObject: request)
        guard data.count <= 65_536, let json = String(data: data, encoding: .utf8) else {
            throw BluefinError.message("The saved connection owner is invalid.")
        }
        // This exact local operation only validates protected fields and captures
        // an existing owner. It cannot start an endpoint or wait for network work.
        return try json.withCString { input in
            guard let output = bluefin_call(input) else {
                throw BluefinError.message("The saved connection owner is unavailable.")
            }
            defer { bluefin_free(output) }
            let response = Data(String(cString: output).utf8)
            guard let envelope = try JSONSerialization.jsonObject(with: response) as? [String: Any] else {
                throw BluefinError.message("The saved connection owner is invalid.")
            }
            guard envelope["ok"] as? Bool == true else {
                throw BluefinError.message(envelope["error"] as? String ?? "The saved connection owner is retired.")
            }
            guard let value = envelope["value"] as? [String: Any], let owner = value["owner"] as? String,
                  owner.utf8.count == 64,
                  owner.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }) else {
                throw BluefinError.message("The saved connection owner is invalid.")
            }
            return owner
        }
    }

    enum Admission: Sendable {
        case ordinary(UUID), warm(UUID), local
        func release() async {
            switch self {
            case .ordinary(let id): await CoreAdmission.shared.release(id)
            case .warm(let id): await MeshWarmAdmission.shared.release(id)
            case .local: break
            }
        }
    }

    static func acquireAdmission(for operation: String) async throws -> Admission {
        if operation == "meshWarmConnection" {
            return .warm(try await MeshWarmAdmission.shared.acquire())
        }
        if cleanupOperations.contains(operation) || operation == "meshNetworkChanged" { return .local }
        return .ordinary(try await CoreAdmission.shared.acquire(artwork: operation == "meshImage"))
    }

    /// Rust owns protocol validation, device profiles, playback planning, and API requests.
    /// A detached task keeps synchronous FFI off the main actor.
    static func call<T: Decodable & Sendable>(_ operation: String, session: AccountSession? = nil, fields: [String: Any] = [:], as type: T.Type = T.self) async throws -> T {
        let cleanup = cleanupOperations.contains(operation)
        guard MeshOwnerOperation(rawValue: operation) == nil else {
            throw BluefinError.message("Account ownership is established only while restoring or adopting a checked connection.")
        }
        if !cleanup { try Task.checkCancellation() }
        var request = fields
        request["operation"] = operation
        let approvedRelays = Bundle.main.object(forInfoDictionaryKey: "BluefinMeshRelayAllowlist") as? [String] ?? []
        switch operation {
        case "connectedLibraryDevice":
            guard let session, session.meshSessionId != nil, session.token.isEmpty, !session.allowHttp else {
                throw BluefinError.message("Connect this library through Bluefin Connect before managing its device.")
            }
            request["relayAllowlist"] = approvedRelays
        case "meshProtocolsStart":
            guard session == nil else { throw BluefinError.message("Device mesh services cannot use an account connection.") }
            request["relayAllowlist"] = approvedRelays
        case "meshProtocolsPeers", "meshProtocolsJoin", "meshProtocolsLeave", "meshProtocolsStatus",
             "meshProtocolsEvents", "meshProtocolsNotify", "meshProtocolsImport", "meshProtocolsGrant",
             "meshProtocolsFetch", "meshProtocolsRevoke", "meshProtocolsRevokePeer", "meshProtocolsNetworkChanged", "meshProtocolsStop",
             "meshProtocolsLanAdvertise", "meshProtocolsLanProbe", "meshProtocolsLanProbeDarwin":
            guard session == nil else { throw BluefinError.message("Device mesh services cannot use an account connection.") }
        case "localAssistPrepare", "localAssistComplete", "localAssistCancel":
            guard session == nil else {
                throw BluefinError.message("Local assistance cannot use an account connection.")
            }
        case "publicSportsDirectory", "publicSportsCompetitionInfo", "publicSportsCompetition",
             "publicSportsEventContests", "publicSportsContest":
            guard session == nil else {
                throw BluefinError.message("Public sports cannot use an account connection.")
            }
        case "publicSportsFollowedForeground":
            guard session == nil else {
                throw BluefinError.message("Foreground scores use public Sports data.")
            }
        case "publicLiveGuide", "publicLiveDirectoryBrowse", "publicLiveDirectoryPlan":
            guard session == nil else {
                throw BluefinError.message("Public channels cannot use an account connection.")
            }
        case "bluefinQr":
            guard session == nil else {
                throw BluefinError.message("Local QR images cannot use an account connection.")
            }
        case "youtubePublicPrepare", "youtubePublicEligibility", "youtubePublicSourcePrepare", "youtubePublicBrowse":
            guard session == nil else {
                throw BluefinError.message("Public YouTube cannot use a private account connection.")
            }
        default:
            request["relayAllowlist"] = approvedRelays
        }
        if let session {
            request["server"] = session.server
            request["token"] = session.token
            request["userId"] = session.userId
            request["deviceId"] = session.deviceId
            request["allowLocalHttp"] = session.allowHttp
            if let reference = session.meshSessionId {
                if !cleanup, try MeshRevocationVault.contains(reference) {
                    throw BluefinError.message("This device connection is being signed out.")
                }
                let mesh = try MeshSessionVault.load(reference: reference)
                guard mesh.sessionId == reference, mesh.deviceId == session.deviceId,
                      MeshReconnectTarget.sameAccount(session, as: mesh) else {
                    throw BluefinError.message("The saved device connection does not match this account.")
                }
                request["mesh"] = mesh.fields
                request.removeValue(forKey: "token")
            }
            if session.meshSessionId == nil, operation == "playback", let pin = session.irohPeerId, let address = session.irohPeerAddress {
                request["iroh"] = ["peerId": pin, "peerAddress": address]
            }
        }
        request = MeshRelayRoutes.applyingApprovedFallback(to: request, approvedRelays: approvedRelays)
        if let allowHttp = request.removeValue(forKey: "allowHttp") { request["allowLocalHttp"] = allowHttp }
        if request["mesh"] is [String: Any], !["releasePlayback", "meshRevoke", "stopPlaybackProxy",
            "downloadCancel", "downloadRemove", "meshCloseResources", "meshSuspendResources", "meshLocalSignOut"].contains(operation) {
            request["meshOwner"] = try meshOwner(.capture, fields: request)
        }
        let data = try JSONSerialization.data(withJSONObject: request)
        // Capture the immutable process owner before the first admission await.
        // A queued call keeps that stamp after sign-out; it cannot re-admit its key.
        // Three ordinary calls leave room for one bounded health probe.
        let admission = try await acquireAdmission(for: operation)
        defer { Task { await admission.release() } }
        if !cleanup { try Task.checkCancellation() }
        let (response, decoded) = try await Task.detached(priority: .userInitiated) { () -> (Data, Result<T, Error>) in
            guard let json = String(data: data, encoding: .utf8) else { throw BluefinError.message("The request could not be encoded.") }
            return try json.withCString { input in
                let deadline = Date().addingTimeInterval(60)
                while true {
                func invoke() throws -> [String: Any] {
                guard let output = bluefin_call(input) else { throw BluefinError.message("The media engine did not return a response.") }
                defer { bluefin_free(output) }
                let bytes = Data(String(cString: output).utf8)
                guard let envelope = try JSONSerialization.jsonObject(with: bytes) as? [String: Any] else { throw BluefinError.message("The media engine returned an invalid response.") }
                return envelope
                }
                let envelope = try invoke()
                if operation == "releasePlayback", envelope["error"] as? String == "Client busy", Date() < deadline {
                    Thread.sleep(forTimeInterval: 0.05)
                    continue
                }
                guard envelope["ok"] as? Bool == true else {
                    if envelope["error"] as? String == "Client busy" { throw RustBridgeAdmissionError.busy }
                    throw BluefinError.message(envelope["error"] as? String ?? "The request failed.")
                }
                let response = try JSONSerialization.data(withJSONObject: envelope["value"] ?? NSNull(), options: [.fragmentsAllowed])
                return (response, Result { try JSONDecoder().decode(T.self, from: response) })
                }
            }
        }.value
        // Pairing/retirement receipts and local-assistance tickets reach their caller
        // after cancellation so it can persist or release the exact result.
        if Task.isCancelled && !cleanupOperations.contains(operation) && !["meshBegin", "meshDeviceEnroll", "meshFinish", "meshStatus", "meshDeviceLinkIssue", "meshDeviceLinkClaimPrepare", "meshDeviceLinkClaimConfirm", "meshDeviceLinkClaimAcknowledge", "localAssistPrepare", "peerMediaOpen", "peerMediaShare", "meshProtocolsStart", "meshProtocolsImport", "meshProtocolsGrant"].contains(operation) {
            if operation == "playback" { try await cleanupPlaybackResponse(response, session: session) }
            throw CancellationError()
        }
        do { return try decoded.get() }
        catch {
            if operation == "playback" { try await cleanupPlaybackResponse(response, session: session) }
            throw BluefinError.message("The server returned an unexpected response.")
        }
    }

    private struct QrImage: Decodable, Sendable {
        let pngBase64: String
        let vector: BluefinQrVector
    }

    /// Render an already-issued connection payload through the shared Rust brand.
    /// No server request, account session, or image upload is involved.
    @MainActor static func qrImage(for url: URL, appearance: BluefinQrAppearance = .light) async throws -> CGImage {
        try await qrImage(for: url.absoluteString, appearance: appearance)
    }

    @MainActor static func qrImage(for text: String, appearance: BluefinQrAppearance) async throws -> CGImage {
        (try await qrPresentation(for: text, appearance: appearance)).image
    }

    @MainActor static func qrPresentation(for text: String, appearance: BluefinQrAppearance) async throws -> BluefinQrImage {
        let response: QrImage = try await call("bluefinQr", fields: ["text": text, "appearance": appearance.rawValue])
        try Task.checkCancellation()
        guard response.pngBase64.count <= 1_400_000,
              let data = Data(base64Encoded: response.pngBase64),
              !data.isEmpty, data.count <= 1024 * 1024,
              let source = CGImageSourceCreateWithData(data as CFData, nil),
              CGImageSourceGetCount(source) == 1,
              CGImageSourceGetType(source) as String? == "public.png",
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = properties[kCGImagePropertyPixelWidth] as? Int,
              let height = properties[kCGImagePropertyPixelHeight] as? Int,
              width > 0, height > 0, width <= 4096, height <= 4096,
              width * height <= 8 * 1024 * 1024,
              let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else {
            throw BluefinError.message("The connection image could not be displayed.")
        }
        return BluefinQrImage(image: image, png: data, vector: try BluefinQrDrawing(response.vector))
    }

    static func notify(_ operation: String, session: AccountSession, fields: [String: Any] = [:]) async throws {
        let _: EmptyValue = try await call(operation, session: session, fields: fields)
    }
    static func cleanupPlaybackPlan(_ plan: PlaybackPlan, session: AccountSession) async throws {
        var failure: Error?
        if let proxy = plan.proxyId {
            do { let _: EmptyValue = try await call("stopPlaybackProxy", fields: ["proxyId": proxy]) }
            catch { failure = error }
        }
        do { try await notify("releasePlayback", session: session, fields: PlaybackCleanup.fields(plan)) }
        catch { failure = failure ?? error }
        if let failure { throw failure }
    }
    private static func cleanupPlaybackResponse(_ data: Data, session: AccountSession?) async throws {
        guard let value = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
        var failure: Error?
        if let proxy = value["proxyId"] as? String {
            do { let _: EmptyValue = try await call("stopPlaybackProxy", fields: ["proxyId": proxy]) }
            catch { failure = error }
        }
        if let session, let playSession = value["playSessionId"] as? String {
            var fields: [String: Any] = ["playSessionId": playSession, "playMethod": value["playMethod"] as? String ?? "DirectPlay"]
            if let live = (value["source"] as? [String: Any])?["LiveStreamId"] as? String { fields["liveStreamId"] = live }
            do { try await notify("releasePlayback", session: session, fields: fields) }
            catch { failure = failure ?? error }
        }
        if let failure { throw failure }
    }
}

/// Only local admission pressure has this type. Identity, Keychain and server
/// refusals keep their original errors and cannot become automatic retries.
enum RustBridgeAdmissionError: LocalizedError, Sendable {
    case busy
    var errorDescription: String? { "The secure connection is busy. Try again in a moment." }
}

/// A stalled ordinary request must not occupy foreground recovery's capacity.
/// Keep the actual native call admitted until it returns, including cancellation.
actor MeshWarmAdmission {
    static let shared = MeshWarmAdmission()
    private struct Waiter {
        let id: UUID
        let continuation: CheckedContinuation<UUID, Error>
    }
    private var active: UUID?
    private var pending: Waiter?

    func acquire() async throws -> UUID {
        let id = UUID()
        return try await withTaskCancellationHandler(operation: {
            try await withCheckedThrowingContinuation { continuation in
                if Task.isCancelled { continuation.resume(throwing: CancellationError()); return }
                if active == nil {
                    active = id
                    continuation.resume(returning: id)
                } else if pending == nil {
                    pending = Waiter(id: id, continuation: continuation)
                } else {
                    continuation.resume(throwing: RustBridgeAdmissionError.busy)
                }
            }
        }, onCancel: { Task { await self.cancel(id) } })
    }
    private func cancel(_ id: UUID) {
        guard let waiter = pending, waiter.id == id else { return }
        pending = nil
        waiter.continuation.resume(throwing: CancellationError())
    }
    func release(_ id: UUID) {
        guard active == id else { return }
        active = nil
        if let waiter = pending {
            pending = nil
            active = waiter.id
            waiter.continuation.resume(returning: waiter.id)
        }
    }
}

struct EmptyValue: Decodable { init(from decoder: Decoder) throws {} }

enum SessionVault {
    private static let service = "org.glopyglerky.bluefin.session"
    static func load() -> AccountSession? { try? loadNativeChecked() }
    static func loadNativeChecked() throws -> AccountSession? {
        try MeshAccountAdmission.restore(loadChecked()) { try MeshSessionVault.load(reference: $0) }
    }
    /// Raw custody is used by sign-out reconciliation, never active restoration.
    static func loadChecked() throws -> AccountSession? {
        var query = baseQuery
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else { throw BluefinError.message("Saved sign-in is unavailable. Unlock and retry.") }
        return try JSONDecoder().decode(AccountSession.self, from: data)
    }
    static func save(_ session: AccountSession) throws {
        let data = try JSONEncoder().encode(session)
        let update = [kSecValueData as String: data]
        let status = SecItemUpdate(baseQuery as CFDictionary, update as CFDictionary)
        if status == errSecItemNotFound {
            var query = baseQuery
            query[kSecValueData as String] = data
            query[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            guard SecItemAdd(query as CFDictionary, nil) == errSecSuccess else { throw BluefinError.message("Your sign-in could not be saved in Keychain.") }
        } else if status != errSecSuccess { throw BluefinError.message("Keychain could not update your sign-in.") }
    }
    static func clear() throws {
        let status = SecItemDelete(baseQuery as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw BluefinError.message("Your saved sign-in could not be removed. Try signing out again.")
        }
    }
    private static var baseQuery: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: "current"]
    }
}

extension RustBridge {
    static func decodeMeshImage(_ bytes: Data) async throws -> MeshInvitePreview {
        guard !bytes.isEmpty, bytes.count <= MeshImageInput.maximumBytes else {
            throw BluefinError.message("Choose a PNG or JPEG image smaller than 8 MiB.")
        }
        let permit = try await CoreAdmission.shared.acquire()
        defer { Task { await CoreAdmission.shared.release(permit) } }
        try Task.checkCancellation()
        let value = try await Task.detached(priority: .userInitiated) {
            try bytes.withUnsafeBytes { buffer -> MeshInvitePreview in
                guard let pointer = buffer.baseAddress?.assumingMemoryBound(to: UInt8.self),
                      let output = bluefin_decode_qr_image(pointer, buffer.count) else {
                    throw BluefinError.message("The connection image could not be read.")
                }
                defer { bluefin_free(output) }
                let response = Data(String(cString: output).utf8)
                guard let envelope = try JSONSerialization.jsonObject(with: response) as? [String: Any],
                      envelope["ok"] as? Bool == true, let value = envelope["value"] else {
                    throw BluefinError.message("Choose an image containing exactly one valid Bluefin invitation.")
                }
                return try JSONDecoder().decode(MeshInvitePreview.self,
                    from: JSONSerialization.data(withJSONObject: value))
            }
        }.value
        try Task.checkCancellation()
        return value
    }
}
