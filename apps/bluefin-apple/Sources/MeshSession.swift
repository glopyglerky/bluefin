import Foundation
import Security
import Network
import CryptoKit
#if canImport(UIKit)
import UIKit
#endif

/// Codable JSON at the Rust/native boundary. No protocol decisions live here.
enum MeshJSON: Codable, Sendable, Equatable {
    case object([String: MeshJSON]), array([MeshJSON]), string(String)
    case integer(Int64), unsigned(UInt64), number(Double), bool(Bool), null
    init(from decoder: Decoder) throws {
        let value = try decoder.singleValueContainer()
        if value.decodeNil() { self = .null }
        else if let v = try? value.decode(Bool.self) { self = .bool(v) }
        else if let v = try? value.decode(Int64.self) { self = .integer(v) }
        else if let v = try? value.decode(UInt64.self) { self = .unsigned(v) }
        else if let v = try? value.decode(Double.self) { self = .number(v) }
        else if let v = try? value.decode(String.self) { self = .string(v) }
        else if let v = try? value.decode([String: MeshJSON].self) { self = .object(v) }
        else { self = .array(try value.decode([MeshJSON].self)) }
    }
    func encode(to encoder: Encoder) throws {
        var value = encoder.singleValueContainer()
        switch self {
        case .object(let v): try value.encode(v)
        case .array(let v): try value.encode(v)
        case .string(let v): try value.encode(v)
        case .integer(let v): try value.encode(v)
        case .unsigned(let v): try value.encode(v)
        case .number(let v): try value.encode(v)
        case .bool(let v): try value.encode(v)
        case .null: try value.encodeNil()
        }
    }
    subscript(_ key: String) -> MeshJSON {
        if case .object(let values) = self { return values[key] ?? .null }
        return .null
    }
    var string: String? { if case .string(let value) = self { return value }; return nil }
    var foundation: Any {
        switch self {
        case .object(let values): return values.mapValues(\.foundation)
        case .array(let values): return values.map(\.foundation)
        case .string(let value): return value
        case .integer(let value): return value
        case .unsigned(let value): return value
        case .number(let value): return value
        case .bool(let value): return value
        case .null: return NSNull()
        }
    }
    static func from(_ value: Any) throws -> MeshJSON {
        try JSONDecoder().decode(MeshJSON.self, from: JSONSerialization.data(withJSONObject: value, options: [.fragmentsAllowed]))
    }
}
struct MeshIdentity: Codable, Sendable {
    let deviceSeed: String
    let deviceId: String
    let beginRequestId: String
    let finishRequestId: String
}
struct MeshInvitePreview: Codable, Sendable {
    let code: String
    let link: String
    let expiresAtUnixMs: UInt64
    let intent: String
    let accountLinked: Bool
    let singleUse: Bool
    let service: String
    var recipientFingerprint: String?
    var deviceLabel: String?
    var automaticReturn: Bool?
    var requestHash: String?

    var expiration: Date { Date(timeIntervalSince1970: Double(expiresAtUnixMs) / 1_000) }
    var isDeviceRequest: Bool {
        ["bluefin/device-approval-request/1", "bluefin/device-approval-request/2"].contains(service) && intent == "device_request"
    }

    func requireDeviceRequest(now: Date = .now) throws -> String {
        guard isDeviceRequest, !accountLinked, !singleUse,
              let fingerprint = recipientFingerprint, MeshServerIdentity.valid(fingerprint),
              fingerprint != String(repeating: "0", count: 64),
              let label = deviceLabel, !label.isEmpty, label.utf8.count <= 128,
              label.trimmingCharacters(in: .whitespacesAndNewlines) == label,
              !label.unicodeScalars.contains(where: CharacterSet.controlCharacters.contains),
              expiration > now,
              expiration.timeIntervalSince(now) <= Double(BluefinConnectionCodeWindow.twoHours.rawValue) + 30 else {
            throw BluefinError.message("This device request is invalid or expired. Show a new code on the receiving device.")
        }
        if service == "bluefin/device-approval-request/2" {
            guard automaticReturn == true, let requestHash, MeshServerIdentity.valid(requestHash) else {
                throw BluefinError.message("This device request is missing its secure return address.")
            }
        }
        return label
    }
}
struct MeshApprovalReturnDelivery: Codable, Sendable, Equatable {
    let requestHash: String
    let deliveryId: String
    let approvalHash: String
    let code: String
    let recipientFingerprint: String
    let senderEndpointId: String
    let senderCertificateSha256: String

    func requireRequest(_ request: MeshInvitePreview) throws {
        guard request.automaticReturn == true, request.requestHash == requestHash,
              request.recipientFingerprint == recipientFingerprint,
              [requestHash, deliveryId, approvalHash, recipientFingerprint,
               senderEndpointId, senderCertificateSha256].allSatisfy(MeshServerIdentity.valid),
              !code.isEmpty, code.utf8.count <= 2_048 else {
            throw BluefinError.message("This approval does not match the receiving device request.")
        }
    }
}
struct MeshApprovalReturnStatus: Decodable, Sendable {
    let state: String
    let delivery: MeshApprovalReturnDelivery?

    func requireRequest(_ request: MeshInvitePreview) throws {
        guard ["waiting", "received", "persisted", "acknowledged", "expired", "cancelled"].contains(state),
              state != "waiting" || delivery == nil,
              !["received", "persisted", "acknowledged"].contains(state) || delivery != nil else {
            throw BluefinError.message("The device approval returned an invalid state.")
        }
        try delivery?.requireRequest(request)
    }
}
struct MeshApprovalReturnPrepared: Decodable, Sendable {
    let request: MeshInvitePreview
    let returnNonce: String
    let status: MeshApprovalReturnStatus
}
struct MeshApprovalDeliveryResult: Decodable, Sendable {
    let requestHash: String
    let deliveryId: String
    let approvalHash: String
    let state: String
}
struct MeshApprovalEnrollment: Codable, Sendable {
    let identity: MeshIdentity
    let deviceLabel: String
}
/// This small journal owns only the return handshake. It never grants an account.
/// The exact enrollment is also saved atomically in MeshPending before Persisted.
struct MeshApprovalReturnJournal: Codable, Sendable {
    let request: MeshInvitePreview
    let returnNonce: String
    var delivery: MeshApprovalReturnDelivery?
    var enrollment: MeshApprovalEnrollment?
    var completed: Bool?
    var cancelled: Bool?
}
struct MeshApprovalIssuer: Codable, Sendable {
    let server: String
    let userId: String
    let deviceId: String
    let meshSessionId: String?
    let companionGeneration: UUID?

    init(_ session: AccountSession) {
        server = session.server; userId = session.userId; deviceId = session.deviceId
        meshSessionId = session.meshSessionId; companionGeneration = session.companionGeneration
    }
    func matches(_ session: AccountSession) -> Bool {
        server == session.server && userId == session.userId && deviceId == session.deviceId &&
            meshSessionId == session.meshSessionId && companionGeneration == session.companionGeneration
    }
}
struct MeshApprovalDeliveryJournal: Codable, Sendable {
    let request: MeshInvitePreview
    let invitation: MeshIssuedInvite
    let deliveryId: String
    let installationDeviceId: String
    let issuer: MeshApprovalIssuer
    var approvalHash: String?
    var cancelled: Bool?
}
struct MeshBeginResponse: Codable, Sendable {
    let challengeId: String
    let expiresAtUnixMs: UInt64
    let passkey: MeshJSON
    let deviceProofMessage: String
    var serverAddress: MeshJSON
    let apiOrigin: String
}
struct MeshPreparedFinish: Codable, Sendable { let request: MeshJSON }
enum MeshFinishRejectionReason: String, Codable, Sendable, Equatable {
    case accountChanged = "account_changed"
    case credentialChanged = "credential_changed"
    case accountUnavailable = "account_unavailable"
    case claimExpired = "claim_expired"
}
struct MeshCompletion: Codable, Sendable {
    let kind: String
    var id: String?
    var userId: String?
    var username: String?
    var expiresAtUnixMs: UInt64?
    var handle: String?
    var state: String?
    var apiOrigin: String?
    var requestId: String?
    var requestHash: String?
    var challengeId: String?
    var reason: MeshFinishRejectionReason?
}
struct MeshDeviceApprovalResult: Codable, Sendable {
    let kind: String
    let session: MeshCompletion?
    let serverAddress: MeshJSON?
    var requestId: String?
    var requestHash: String?
    var invitationId: String?
    var deviceFingerprint: String?
}
struct MeshSignupStatus: Codable, Sendable {
    let state: String
    var session: MeshCompletion?
}
/// This tuple matches the shared Rust mesh server identity. Route hints and RP
/// domains never identify a NAS or an offline account namespace.
enum MeshServerIdentity {
    static func valid(_ identity: String) -> Bool {
        identity.utf8.count == 64 && identity.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) })
    }

    static func digest(_ address: MeshJSON) -> String? {
        func hex(_ value: MeshJSON) -> String? {
            guard case .array(let values) = value, values.count == 32 else { return nil }
            var bytes: [UInt8] = []
            for value in values {
                switch value {
                case .integer(let number):
                    guard let byte = UInt8(exactly: number) else { return nil }
                    bytes.append(byte)
                case .unsigned(let number):
                    guard let byte = UInt8(exactly: number) else { return nil }
                    bytes.append(byte)
                default: return nil
                }
            }
            return bytes.map { String(format: "%02x", $0) }.joined()
        }
        guard let endpoint = hex(address["endpoint_id"]),
              let certificate = hex(address["server_certificate_sha256"]),
              let service = address["service"].string, service == "bluefin/connect/1" else { return nil }
        let material = "bluefin-mesh-server-v1\n" + endpoint + "\n" + certificate + "\n" + service
        return SHA256.hash(data: Data(material.utf8)).map { String(format: "%02x", $0) }.joined()
    }
}

struct MeshSavedSession: Codable, Sendable {
    var serverAddress: MeshJSON
    let sessionId: String
    let deviceSeed: String
    let apiOrigin: String
    let deviceId: String
    let userId: String
    var serverIdentity: String? { MeshServerIdentity.digest(serverAddress) }
    var fields: [String: Any] {
        ["serverAddress": serverAddress.foundation, "sessionId": sessionId,
         "deviceSeed": deviceSeed, "apiOrigin": apiOrigin]
    }
}
/// Admission for the app's active account. Raw Keychain records remain available
/// to retirement bookkeeping, but a bearer record is never a native connection.
enum MeshAccountAdmission {
    static func restore(_ saved: AccountSession?,
                        hasPendingRevocation: (String) throws -> Bool = { try MeshRevocationVault.contains($0) },
                        admit: (MeshSavedSession) throws -> Void = { try RustBridge.admitMeshSession($0) },
                        loadConnection: (String) throws -> MeshSavedSession) throws -> AccountSession? {
        guard let saved else { return nil }
        guard let reference = saved.meshSessionId else { return nil }
        guard !reference.isEmpty, saved.token.isEmpty, !saved.allowHttp else {
            throw BluefinError.message("The saved connection is not a native Bluefin account. Reconnect with a code or QR image.")
        }
        guard try !hasPendingRevocation(reference) else {
            throw BluefinError.message("This device connection is being signed out.")
        }
        let connection = try loadConnection(reference)
        guard connection.serverIdentity != nil, MeshReconnectTarget.sameAccount(saved, as: connection) else {
            throw BluefinError.message("The saved device connection does not match this account.")
        }
        try admit(connection)
        return saved
    }
}

struct MeshReconnectTarget: Codable, Equatable {
    private let origin: String
    private let accountID: String
    private var issuedInvitationDigest: String?

    init?(session: AccountSession) {
        guard session.meshSessionId == nil else { return nil }
        self.init(origin: session.server, userId: session.userId)
    }

    private init?(origin: String, userId: String) {
        guard let normalizedOrigin = Self.httpsOrigin(origin),
              let accountID = Self.normalizedAccountID(userId) else { return nil }
        self.origin = normalizedOrigin
        self.accountID = accountID
    }

    /// Only a code returned by this currently authenticated legacy account may
    /// establish this binding. An arbitrary imported code cannot prove its issuer.
    func bindingIssuedInvitation(_ code: String) -> Self {
        var result = self
        result.issuedInvitationDigest = Self.invitationDigest(code)
        return result
    }

    var isBoundToIssuedInvitation: Bool { issuedInvitationDigest != nil }

    func acceptsInvitation(_ code: String) -> Bool {
        issuedInvitationDigest.map { $0 == Self.invitationDigest(code) } ?? false
    }

    func represents(_ session: AccountSession) -> Bool {
        guard let source = Self(session: session) else { return false }
        return origin == source.origin && accountID == source.accountID
    }

    static func sameSource(_ left: Self?, _ right: Self?) -> Bool {
        switch (left, right) {
        case (.none, .none): return true
        case (.some(let left), .some(let right)): return left.origin == right.origin && left.accountID == right.accountID
        default: return false
        }
    }

    static func sameAccount(_ session: AccountSession, as connection: MeshSavedSession) -> Bool {
        let sameUser = session.userId == connection.userId ||
            normalizedAccountID(session.userId).map { $0 == normalizedAccountID(connection.userId) } == true
        guard sameUser else { return false }
        if let reference = session.meshSessionId {
            guard reference == connection.sessionId, session.deviceId == connection.deviceId else { return false }
            if let identity = session.meshServerIdentity {
                return MeshServerIdentity.valid(identity) && identity == connection.serverIdentity
            }
            // Old protected sessions remain scoped to their exact grant and device.
            guard let original = httpsOrigin(session.server), let claimed = httpsOrigin(connection.apiOrigin) else { return false }
            return original == claimed
        }
        return Self(origin: session.server, userId: session.userId)?
            .matches(origin: connection.apiOrigin, userId: connection.userId) == true
    }

    func matches(origin: String, userId: String) -> Bool {
        matches(origin: origin) && Self.normalizedAccountID(userId) == accountID
    }

    func matches(origin: String) -> Bool {
        issuedInvitationDigest != nil || Self.httpsOrigin(origin) == self.origin
    }

    private static func invitationDigest(_ code: String) -> String {
        SHA256.hash(data: Data(code.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    private static func httpsOrigin(_ value: String) -> String? {
        guard let components = URLComponents(string: value),
              components.scheme?.lowercased() == "https",
              let host = components.host?.lowercased(), !host.isEmpty,
              components.user == nil, components.password == nil,
              components.query == nil, components.fragment == nil,
              components.path.isEmpty || components.path == "/" else { return nil }
        return "https://\(host):\(components.port ?? 443)"
    }

    private static func normalizedAccountID(_ value: String) -> String? {
        let hex = value.replacingOccurrences(of: "-", with: "").lowercased()
        guard hex.utf8.count == 32,
              hex.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }) else { return nil }
        return hex
    }
}

struct MeshPending: Codable {
    var identity: MeshIdentity
    var code: String?
    var accountName: String?
    var begin: MeshBeginResponse?
    var prepared: MeshPreparedFinish?
    var signupHandle: String?
    var completion: MeshCompletion?
    var discardRequested: Bool?
    var reconnectTarget: MeshReconnectTarget?
    var deviceApprovalLabel: String?
    var deviceApprovalAddress: MeshJSON?
    var enrollmentRejection: MeshDeviceApprovalResult?
    var approvalReturn: MeshApprovalReturnJournal?
}

/// Bluefin's installation identity is the primary Connect key. It is separate
/// from peer music sharing and stays in this app's device-only protected Keychain.
@MainActor enum MeshInstallationIdentity {
    private static var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "org.glopyglerky.bluefin.mesh.installation",
         kSecAttrAccount as String: "account-device", kSecAttrSynchronizable as String: false]
    }

    static var deviceLabel: String {
        #if canImport(UIKit)
        let name = UIDevice.current.name
        #else
        let name = "Bluefin device"
        #endif
        let clean = String(name.unicodeScalars.filter { !CharacterSet.controlCharacters.contains($0) })
            .trimmingCharacters(in: .whitespacesAndNewlines)
        var label = ""
        for character in clean {
            guard label.utf8.count + String(character).utf8.count <= 128 else { break }
            label.append(character)
        }
        return label.isEmpty ? "Bluefin device" : label
    }

    private static func load() throws -> MeshIdentity? {
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data, data.count <= 8_192 else {
            throw BluefinError.message("Unlock your device to read its Bluefin identity.")
        }
        return try JSONDecoder().decode(MeshIdentity.self, from: data)
    }

    static func get() async throws -> MeshIdentity {
        if let saved = try load() { return saved }
        let identity: MeshIdentity = try await RustBridge.call("meshIdentityCreate")
        try Task.checkCancellation()
        var request = query
        request[kSecValueData as String] = try JSONEncoder().encode(identity)
        request[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let status = SecItemAdd(request as CFDictionary, nil)
        if status == errSecSuccess { return identity }
        if status == errSecDuplicateItem, let saved = try load() { return saved }
        throw BluefinError.message("Your Bluefin device key could not be saved securely.")
    }
}
enum MeshPendingVault {
    private static var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "org.glopyglerky.bluefin.mesh.pending",
         kSecAttrAccount as String: "current", kSecAttrSynchronizable as String: false]
    }
    private static let maximumBytes = 256 * 1024
    static func load() throws -> MeshPending? {
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        if status == errSecInteractionNotAllowed {
            throw BluefinError.message("Unlock your device and retry the saved connection.")
        }
        guard status == errSecSuccess, let data = result as? Data, data.count <= maximumBytes else {
            throw BluefinError.message("Bluefin could not read the saved connection. Reopen Bluefin and retry.")
        }
        return try JSONDecoder().decode(MeshPending.self, from: data)
    }
    static func save(_ pending: MeshPending) throws {
        let data = try JSONEncoder().encode(pending)
        guard data.count <= maximumBytes else { throw BluefinError.message("The saved connection is too large.") }
        let status = SecItemUpdate(query as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if status == errSecItemNotFound {
            var request = query
            request[kSecValueData as String] = data
            request[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            guard SecItemAdd(request as CFDictionary, nil) == errSecSuccess else {
                throw BluefinError.message("Your connection could not be saved securely.")
            }
        } else if status != errSecSuccess { throw BluefinError.message("Your saved connection could not be updated.") }
    }
    static func clear() throws {
        let status = SecItemDelete(query as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw BluefinError.message("Your pending connection could not be removed.")
        }
    }
}

/// Receiver and sender journals are separate from both the installation key
/// and account enrollment. Clearing a request can never delete the device key.
enum MeshApprovalReturnVault {
    enum Slot: String { case receiver, sender }
    private static func query(_ slot: Slot) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "org.glopyglerky.bluefin.mesh.approval-return",
         kSecAttrAccount as String: slot.rawValue, kSecAttrSynchronizable as String: false]
    }
    static func load<T: Decodable>(_ slot: Slot, as type: T.Type = T.self) throws -> T? {
        var request = query(slot)
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data, data.count <= 65_536 else {
            throw BluefinError.message("Unlock this device to resume its Bluefin approval.")
        }
        return try JSONDecoder().decode(T.self, from: data)
    }
    static func save<T: Encodable>(_ value: T, in slot: Slot) throws {
        let data = try JSONEncoder().encode(value)
        guard data.count <= 65_536 else { throw BluefinError.message("The saved approval is too large.") }
        let status = SecItemUpdate(query(slot) as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if status == errSecItemNotFound {
            var request = query(slot)
            request[kSecValueData as String] = data
            request[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            guard SecItemAdd(request as CFDictionary, nil) == errSecSuccess else {
                throw BluefinError.message("Your Bluefin approval could not be saved securely.")
            }
        } else if status != errSecSuccess {
            throw BluefinError.message("Your saved Bluefin approval could not be updated.")
        }
    }
    static func clear(_ slot: Slot) throws {
        let status = SecItemDelete(query(slot) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw BluefinError.message("Your saved Bluefin approval could not be removed.")
        }
    }
}

enum MeshSessionVault {
    private static func query(_ reference: String) throws -> [String: Any] {
        guard reference.utf8.count == 64,
              reference.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }) else {
            throw BluefinError.message("The saved device connection is invalid.")
        }
        return [kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "org.glopyglerky.bluefin.mesh.device",
            kSecAttrAccount as String: reference,
            kSecAttrSynchronizable as String: false]
    }
    static func load(reference: String) throws -> MeshSavedSession {
        var request = try query(reference)
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        guard SecItemCopyMatching(request as CFDictionary, &result) == errSecSuccess,
              let data = result as? Data, data.count <= 65536 else {
            throw BluefinError.message("Unlock this device to use its saved Bluefin connection. If it was removed, connect again.")
        }
        let saved = try JSONDecoder().decode(MeshSavedSession.self, from: data)
        guard saved.sessionId == reference else { throw BluefinError.message("The saved device connection is invalid.") }
        return saved
    }
    static func save(_ saved: MeshSavedSession) throws {
        let data = try JSONEncoder().encode(saved)
        guard data.count <= 65536 else { throw BluefinError.message("The saved device connection is too large.") }
        let key = try query(saved.sessionId)
        let status = SecItemUpdate(key as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if status == errSecItemNotFound {
            var request = key
            request[kSecValueData as String] = data
            request[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            guard SecItemAdd(request as CFDictionary, nil) == errSecSuccess else {
                throw BluefinError.message("This device's connection could not be saved securely.")
            }
        } else if status != errSecSuccess {
            throw BluefinError.message("This device's connection could not be updated.")
        }
    }
    static func clear(reference: String) throws {
        let status = SecItemDelete(try query(reference) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw BluefinError.message("This device's connection could not be removed.")
        }
    }
}


struct MeshWarmConnectionResult: Decodable, Sendable {
    let connected: Bool
    let retryable: Bool
    let reason: String
}

/// Owns foreground recovery for one account lifetime. Rust retains the transport;
/// this adapter forwards Apple path events and cancels obsolete UI recovery.
@MainActor final class MeshConnectionRecovery {
    enum State: Equatable { case idle, connecting, ready, waitingForNetwork, retrying, refused }
    struct API {
        var networkChanged: @MainActor () async -> Void
        var warm: @MainActor (AccountSession) async throws -> MeshWarmConnectionResult
        var refresh: @MainActor (UUID) async -> Void
        var isCurrent: @MainActor (UUID) -> Bool
        var sleep: @MainActor (UInt64) async throws -> Void = { try await Task.sleep(nanoseconds: $0) }
        var stateChanged: @MainActor (State) -> Void = { _ in }
    }
    private let api: API
    private var monitor: NWPathMonitor?
    private var worker: Task<Void, Never>?
    private var notification: Task<Void, Never>?
    private var notificationPending = false
    private var lifetime = UUID()
    private var attempt = UUID()
    private var boundSession: AccountSession?
    private var context: UUID?
    private var foreground = true
    private var networkAvailable = true
    private(set) var state: State = .idle {
        didSet { if oldValue != state { api.stateChanged(state) } }
    }

    init(api: API) { self.api = api }

    func bind(_ session: AccountSession?, context: UUID, observeNetwork: Bool = true) {
        guard let session, session.meshSessionId != nil else { stop(); return }
        if self.context == context, boundSession == session { return }
        stop()
        self.context = context
        boundSession = session
        let generation = lifetime
        if observeNetwork {
            let monitor = NWPathMonitor()
            self.monitor = monitor
            monitor.pathUpdateHandler = { [weak self] path in
                let available = path.status == .satisfied
                Task { @MainActor [weak self] in
                    guard let self, self.lifetime == generation else { return }
                    self.pathChanged(available: available)
                }
            }
            monitor.start(queue: DispatchQueue(label: "bluefin.mesh.path"))
        }
        recover()
    }

    func setForeground(_ active: Bool) {
        foreground = active
        if active {
            notifyTransport()
            recover()
        } else {
            cancelWorker()
        }
    }

    /// Every path change matters, including Wi-Fi to cellular while both paths
    /// report "satisfied". Never compare only the Boolean availability.
    func pathChanged(available: Bool) {
        networkAvailable = available
        notifyTransport()
        if available { recover() }
        else {
            cancelWorker()
            if context != nil { state = .waitingForNetwork }
        }
    }

    func stop() {
        lifetime = UUID()
        cancelWorker()
        monitor?.cancel()
        monitor = nil
        notification?.cancel()
        notification = nil
        notificationPending = false
        boundSession = nil
        context = nil
        state = .idle
    }

    private func cancelWorker() {
        attempt = UUID()
        worker?.cancel()
        worker = nil
    }

    private func current(_ generation: UUID, _ attempt: UUID, _ context: UUID) -> Bool {
        !Task.isCancelled && lifetime == generation && self.attempt == attempt &&
        self.context == context && foreground && networkAvailable && api.isCurrent(context)
    }

    private func notifyTransport() {
        guard context != nil else { return }
        notificationPending = true
        guard notification == nil else { return }
        let generation = lifetime
        notification = Task { [weak self] in
            guard let self else { return }
            defer { if self.lifetime == generation { self.notification = nil } }
            while !Task.isCancelled, self.lifetime == generation, self.notificationPending {
                self.notificationPending = false
                await self.api.networkChanged()
            }
        }
    }

    private func recover() {
        guard foreground, networkAvailable, let context, let session = boundSession,
              api.isCurrent(context) else { return }
        // A newly usable path bypasses a previous backoff or stalled request.
        // Detached native work may finish later; attempt identity fences it.
        cancelWorker()
        let generation = lifetime
        let attempt = self.attempt
        worker = Task { [weak self] in
            guard let self else { return }
            var retryDelay: UInt64 = 250_000_000
            var needsRefresh = true
            defer {
                if self.lifetime == generation, self.attempt == attempt { self.worker = nil }
            }
            while self.current(generation, attempt, context) {
                if needsRefresh { self.state = .connecting }
                let result: MeshWarmConnectionResult
                do { result = try await self.api.warm(session) }
                catch is CancellationError { return }
                catch RustBridgeAdmissionError.busy {
                    result = .init(connected: false, retryable: true, reason: "busy")
                }
                catch {
                    // Secure-store/configuration failures are surfaced by ordinary
                    // requests. Only Rust's explicit retryable result is retried.
                    guard self.current(generation, attempt, context) else { return }
                    self.state = .refused
                    return
                }
                guard self.current(generation, attempt, context) else { return }
                if result.connected {
                    self.state = .ready
                    if needsRefresh {
                        // Do not drop this refresh because an older path still
                        // owns LibraryStore.loading. Its generation will expire.
                        await self.api.refresh(context)
                        guard self.current(generation, attempt, context) else { return }
                    }
                    needsRefresh = false
                    retryDelay = 250_000_000
                    do { try await self.api.sleep(15_000_000_000) } catch { return }
                } else if result.retryable {
                    self.state = .retrying
                    needsRefresh = true
                    let pause = UInt64(Double(retryDelay) * Double.random(in: 0.8...1.2))
                    do { try await self.api.sleep(pause) } catch { return }
                    retryDelay = min(retryDelay * 2, 8_000_000_000)
                } else {
                    self.state = .refused
                    return
                }
            }
        }
    }
}
