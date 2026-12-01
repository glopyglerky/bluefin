import Foundation
import Combine
import Security
import Network

struct MeshRevocation: Codable, Sendable {
    // Optional fields keep the existing mesh-only Keychain records readable.
    // Exactly one credential is present; neither is available to ordinary requests.
    let connection: MeshSavedSession?
    let serverSession: AccountSession?
    let requestId: String

    init(connection: MeshSavedSession, requestId: String) {
        self.connection = connection; serverSession = nil; self.requestId = requestId
    }
    init(serverSession: AccountSession, requestId: String = UUID().uuidString) {
        connection = nil; self.serverSession = serverSession; self.requestId = requestId
    }
    var valid: Bool {
        guard !requestId.isEmpty else { return false }
        if let connection { return serverSession == nil && !connection.sessionId.isEmpty }
        guard let serverSession else { return false }
        return serverSession.meshSessionId == nil && !serverSession.server.isEmpty &&
            !serverSession.token.isEmpty && !serverSession.userId.isEmpty && !serverSession.deviceId.isEmpty
    }
    static func sameServerCredential(_ left: AccountSession, _ right: AccountSession) -> Bool {
        guard left.meshSessionId == nil, right.meshSessionId == nil, left.token == right.token else { return false }
        if left.server == right.server { return true }
        // Credential authority is the origin, including for existing local HTTP
        // and base-path sessions. Keep the original request destination unchanged.
        func origin(_ endpoint: String) -> String? {
            guard let value = URLComponents(string: endpoint),
                  let scheme = value.scheme?.lowercased(), scheme == "https" || scheme == "http",
                  let host = value.host?.lowercased(), !host.isEmpty else { return nil }
            return "\(scheme)://\(host):\(value.port ?? (scheme == "https" ? 443 : 80))"
        }
        guard let leftOrigin = origin(left.server) else { return false }
        return leftOrigin == origin(right.server)
    }
    func sameTarget(as other: MeshRevocation) -> Bool {
        if let connection { return connection.sessionId == other.connection?.sessionId }
        guard let session = serverSession, let otherSession = other.serverSession else { return false }
        return Self.sameServerCredential(session, otherSession)
    }
    func sameRequest(as other: MeshRevocation) -> Bool {
        requestId == other.requestId && sameTarget(as: other)
    }
}
private struct MeshRequestIdentity: Decodable, Sendable { let requestId: String }

/// This store is read only by sign-out reconciliation. Ordinary API requests
/// cannot recover a device identity from a pending revocation.
enum MeshRevocationVault {
    private static var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "org.glopyglerky.bluefin.mesh.revocations",
         kSecAttrAccount as String: "pending", kSecAttrSynchronizable as String: false]
    }
    static func load() throws -> [MeshRevocation] {
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &result)
        if status == errSecItemNotFound { return [] }
        guard status == errSecSuccess, let data = result as? Data, data.count <= 1024 * 1024 else {
            throw BluefinError.message("Unlock this device to reconcile its saved sign-out requests.")
        }
        let values = try JSONDecoder().decode([MeshRevocation].self, from: data)
        try validate(values)
        return values
    }
    static func contains(_ reference: String) throws -> Bool {
        try load().contains { $0.connection?.sessionId == reference }
    }
    static func save(_ values: [MeshRevocation]) throws {
        guard values.count <= 16 else { throw BluefinError.message("Reconnect to finish earlier sign-out requests before adding another.") }
        try validate(values)
        let data = try JSONEncoder().encode(values)
        guard data.count <= 1024 * 1024 else { throw BluefinError.message("The saved sign-out requests are too large.") }
        let status = SecItemUpdate(query as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if status == errSecItemNotFound {
            var request = query
            request[kSecValueData as String] = data
            request[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            guard SecItemAdd(request as CFDictionary, nil) == errSecSuccess else {
                throw BluefinError.message("The sign-out request could not be saved securely.")
            }
        } else if status != errSecSuccess {
            throw BluefinError.message("The sign-out request could not be saved securely.")
        }
    }
    private static func validate(_ values: [MeshRevocation]) throws {
        guard values.count <= 16, values.allSatisfy(\.valid),
              values.enumerated().allSatisfy({ index, value in
                  !values.prefix(index).contains(where: { $0.sameTarget(as: value) })
              }) else { throw BluefinError.message("The saved sign-out requests are invalid.") }
    }
}

@MainActor struct MeshRevocationAPI {
    var load: @MainActor () throws -> [MeshRevocation]
    var save: @MainActor ([MeshRevocation]) throws -> Void
    var activeSession: @MainActor () throws -> AccountSession?
    var saveSession: @MainActor (AccountSession) throws -> Void
    var requestID: @MainActor () async throws -> String
    var revokeMesh: @MainActor (MeshSavedSession, String) async throws -> Void
    var retireServer: @MainActor (AccountSession) async throws -> Void

    static let live = MeshRevocationAPI(
        load: { try MeshRevocationVault.load() }, save: { try MeshRevocationVault.save($0) },
        activeSession: { try SessionVault.loadChecked() }, saveSession: { try SessionVault.save($0) },
        requestID: {
            let id: MeshRequestIdentity = try await RustBridge.call("meshRequestIdCreate")
            return id.requestId
        },
        revokeMesh: { connection, requestID in
            let _: EmptyValue = try await RustBridge.call("meshRevoke", fields: [
                "mesh": connection.fields, "requestId": requestID])
        },
        retireServer: { _ in
            // No HTTP fallback may spend this retained cleanup authority. A future
            // authenticated PQ migration must settle it; failure keeps the row.
            throw BluefinError.message("The old server session is retained for trusted mesh cleanup. Remote sign-out is unconfirmed.")
        })
}

@MainActor final class MeshRevocationQueue: ObservableObject {
    static let shared = MeshRevocationQueue()
    @Published private(set) var count = 0
    @Published private(set) var busy = false
    @Published private(set) var problem: String?

    private let api: MeshRevocationAPI
    private var connectivity: NWPathMonitor?
    private var retryRequested = false

    init(api: MeshRevocationAPI? = nil) { self.api = api ?? .live }

    func watchConnectivity() {
        guard connectivity == nil else { return }
        let monitor = NWPathMonitor()
        monitor.pathUpdateHandler = { [weak self] path in
            guard path.status == .satisfied else { return }
            Task { @MainActor [weak self] in await self?.retry() }
        }
        connectivity = monitor
        monitor.start(queue: DispatchQueue(label: "org.glopyglerky.bluefin.signout-connectivity"))
    }

    func prepare(_ session: AccountSession) async throws {
        if let reference = session.meshSessionId {
            if try api.load().contains(where: { $0.connection?.sessionId == reference }) { return }
            let connection = try MeshSessionVault.load(reference: reference)
            try await prepareConnection(connection)
        } else {
            try preserveServerSession(session)
        }
    }

    func prepareConnection(_ connection: MeshSavedSession) async throws {
        let reference = connection.sessionId
        if try api.load().contains(where: { $0.connection?.sessionId == reference }) { return }
        let requestID = try await api.requestID()
        var values = try api.load()
        if values.contains(where: { $0.connection?.sessionId == reference }) { return }
        values.append(MeshRevocation(connection: connection, requestId: requestID))
        try api.save(values)
        count = values.count
    }

    /// There is no suspension between protecting the old credential and saving
    /// its replacement. A failed second write leaves an intent that retry holds
    /// while the checked active vault still contains the old credential.
    func saveReplacement(_ replacement: AccountSession, replacing previous: AccountSession,
                         verifiedBy connection: MeshSavedSession, reconnectTarget: MeshReconnectTarget) throws {
        guard reconnectTarget.isBoundToIssuedInvitation, reconnectTarget.represents(previous),
              reconnectTarget.matches(origin: connection.apiOrigin, userId: connection.userId),
              let serverIdentity = connection.serverIdentity, replacement.meshServerIdentity == serverIdentity,
              replacement.meshSessionId == connection.sessionId, replacement.token.isEmpty, !replacement.allowHttp,
              replacement.server == previous.server, replacement.userId == previous.userId,
              replacement.deviceId == connection.deviceId else {
            throw BluefinError.message("The replacement connection does not match the signed-in account.")
        }
        try preserveServerSession(previous)
        try api.saveSession(replacement)
    }

    /// The pending check and active-session write share this actor turn. A login
    /// cannot reactivate a credential while its remote retirement is suspended.
    func saveLogin(_ session: AccountSession) throws {
        guard MeshRevocation(serverSession: session).valid else {
            throw BluefinError.message("This sign-in did not include a server credential.")
        }
        let requests = try api.load()
        count = requests.count
        guard !requests.contains(where: { request in
            request.serverSession.map { MeshRevocation.sameServerCredential($0, session) } == true
        }) else {
            throw BluefinError.message("This session is awaiting remote sign-out. Sign in again to get a new session.")
        }
        try api.saveSession(session)
    }

    private func preserveServerSession(_ session: AccountSession) throws {
        let request = MeshRevocation(serverSession: session)
        guard request.valid, let active = try api.activeSession(),
              MeshRevocation.sameServerCredential(session, active),
              active.userId == session.userId, active.deviceId == session.deviceId,
              active.companionGeneration == session.companionGeneration else {
            throw BluefinError.message("The signed-in session changed before its sign-out request could be saved.")
        }
        var values = try api.load()
        if !values.contains(where: { $0.sameTarget(as: request) }) {
            values.append(request)
            try api.save(values)
        }
        count = values.count
    }

    func retry() async {
        if busy { retryRequested = true; return }
        busy = true
        defer { busy = false }
        repeat {
            retryRequested = false
            problem = nil
            do {
                let values = try api.load()
                count = values.count
                for request in values {
                    do {
                        // An earlier completion must not send a superseded intent.
                        guard try api.load().contains(where: { $0.sameRequest(as: request) }) else { continue }
                        if let session = request.serverSession {
                            // A failed replacement/clear must not log out the still-active
                            // HTTPS credential. A locked vault is unknown, never signed out.
                            if let active = try api.activeSession(),
                               MeshRevocation.sameServerCredential(session, active) {
                                problem = "A saved sign-out request is waiting for its active session to be replaced or signed out."
                                continue
                            }
                            try await api.retireServer(session)
                        } else if let connection = request.connection {
                            try await api.revokeMesh(connection, request.requestId)
                        } else {
                            throw BluefinError.message("The saved sign-out request is invalid.")
                        }
                        var current = try api.load()
                        current.removeAll { $0.sameRequest(as: request) }
                        try api.save(current)
                        count = current.count
                    } catch {
                        problem = "Remote sign-out is unconfirmed. Its protected credential is saved for the next connection."
                    }
                }
                count = try api.load().count
            } catch { problem = error.localizedDescription }
        } while retryRequested
    }

    /// Explicitly abandons remote reconciliation. This cannot claim the server
    /// revoked the session; it destroys the only locally retained cleanup key.
    func forget() throws {
        guard !busy else { throw BluefinError.message("Wait for the current sign-out check to finish.") }
        try api.save([])
        count = 0
        problem = "Local sign-out records were erased. Remote revocation was not confirmed."
    }
}
