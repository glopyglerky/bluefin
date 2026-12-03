import Combine
import Foundation

/// The server's installation owns these peers, scopes and temporary sources.
/// No device key or account credential is part of its presentation snapshot.
struct ConnectedLibraryDeviceSnapshot: Decodable, Sendable {
    struct Group: Decodable, Sendable, Identifiable {
        let topic: String; let code: String; let label: String; let peers: [String]
        var id: String { topic }
    }
    struct Imported: Decodable, Sendable, Identifiable {
        let hash: String; let label: String; let bytes: UInt64
        var id: String { hash }
    }
    struct Share: Decodable, Sendable, Identifiable {
        let grant: String; let code: String; let label: String; let peer: String
        let bytes: UInt64; let expires_ms: UInt64
        var id: String { grant }
    }
    struct Received: Decodable, Sendable {
        let hash: String; let sender: String; let bytes: UInt64; let data: String
        func decoded() throws -> Data {
            guard bytes <= 4_194_304, data.utf8.count == ((Int(bytes) + 2) / 3) * 4,
                  let result = Data(base64Encoded: data), result.count == Int(bytes),
                  result.base64EncodedString() == data else { throw ConnectedLibraryDeviceSnapshot.invalid() }
            return result
        }
    }
    struct Status: Decodable, Sendable {
        let peers: [BluefinMeshStatus.Peer]
        let max_blob_bytes: UInt64
        let owned_blobs: UInt64
        let cache_blobs: UInt64
    }
    struct Protocols: Decodable, Sendable {
        let running: Bool; let starting: Bool; let paused: Bool
        let receiving: Bool; let received_bytes: UInt64; let error: String
        let status: Status?; let groups: [Group]; let imports: [Imported]
        let shares: [Share]; let received: Received?; let max_import_bytes: UInt64
        let refresh_required: Bool; let events: [BluefinMeshEvents.Item]
    }
    let peers: [BluefinDevicePeer]
    let state: String
    let code: String?
    let expiresAtUnixMs: UInt64?
    let error: String?
    let issuing: Bool
    let pendingPhase: String?
    let canCancelPending: Bool
    let protocols: Protocols

    static func hash(_ text: String) -> Bool {
        text.utf8.count == 64 && text.utf8.allSatisfy { (48...57).contains($0) || (97...102).contains($0) }
    }
    private static func label(_ text: String) -> Bool { !text.isEmpty && text.utf8.count <= 160 }
    fileprivate static func invalid() -> BluefinError { .message("The connected library returned an invalid device state.") }
    func validated() throws -> Self {
        let saved = Set(peers.map(\.id))
        guard ["unlinked", "linked", "linking", "reconnecting", "expired", "waiting"].contains(state),
              peers.count <= 64, saved.count == peers.count,
              peers.allSatisfy({ $0.endpointID.count == 32 && $0.certificateSHA256.count == 32 && $0.endpointID.contains(where: { $0 != 0 }) && $0.certificateSHA256.contains(where: { $0 != 0 }) }),
              error == nil || error!.utf8.count <= 4096,
              pendingPhase == nil || ["preparing", "confirming", "acknowledging"].contains(pendingPhase!),
              pendingPhase == nil || expiresAtUnixMs != nil,
              !canCancelPending || pendingPhase == "preparing" else { throw Self.invalid() }
        if let code {
            guard state == "waiting", issuing, expiresAtUnixMs != nil, code.hasPrefix("MC1-"), code.utf8.count <= 3072,
                  code.utf8.allSatisfy({ (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) || $0 == 45 }) else { throw Self.invalid() }
        }
        let p = protocols
        guard p.max_import_bytes == 32_768, p.received_bytes <= 4_194_304, p.error.utf8.count <= 4096,
              p.groups.count <= 32, Set(p.groups.map(\.topic)).count == p.groups.count,
              p.groups.allSatisfy({ Self.hash($0.topic) && $0.code == "BFG1-" + $0.topic && Self.label($0.label) && $0.peers.count <= 64 && Set($0.peers).count == $0.peers.count && Set($0.peers).isSubset(of: saved) }),
              p.imports.count <= 128, Set(p.imports.map(\.hash)).count == p.imports.count,
              p.imports.allSatisfy({ Self.hash($0.hash) && Self.label($0.label) && $0.bytes > 0 && $0.bytes <= 32_768 }),
              p.shares.count <= 1024, Set(p.shares.map(\.grant)).count == p.shares.count,
              p.shares.allSatisfy({ Self.hash($0.grant) && saved.contains($0.peer) && Self.label($0.label) && $0.bytes <= 4_194_304 && $0.code.hasPrefix("BFB1-") && $0.code.utf8.count <= 8192 }),
              p.events.count <= 256 else { throw Self.invalid() }
        if let status = p.status {
            guard status.max_blob_bytes == 4_194_304, status.owned_blobs <= 128, status.cache_blobs <= 128,
                  status.peers.count <= 64,
                  status.peers.allSatisfy({ observed in peers.contains(observed.route.peer) && ["idle", "connecting", "connected", "retrying"].contains(observed.phase) && (observed.last_error?.utf8.count ?? 0) <= 4096 }) else { throw Self.invalid() }
        }
        if let received = p.received {
            guard Self.hash(received.hash), saved.contains(received.sender) else { throw Self.invalid() }
            _ = try received.decoded()
        }
        return self
    }
}

@MainActor final class ConnectedLibraryDevice: ObservableObject {
    typealias Request = @MainActor (AccountSession, MeshJSON) async throws -> ConnectedLibraryDeviceSnapshot
    @Published private(set) var snapshot: ConnectedLibraryDeviceSnapshot?
    @Published private(set) var busy = false
    @Published private(set) var problem: String?
    private(set) var ownerID: UUID?
    private var session: AccountSession?
    private var current: (@MainActor () -> Bool)?
    private let request: Request

    init(request: @escaping Request = { session, body in
        try await RustBridge.call("connectedLibraryDevice", session: session, fields: ["request": body.foundation])
    }) { self.request = request }

    func attach(_ store: LibraryStore) {
        guard !store.preview, !store.signingOut, let session = store.session else {
            retire()
            problem = "Connect this library through Bluefin Connect before managing its device."
            return
        }
        let context = store.accountContext
        attach(session: session) { [weak store] in
            guard let store else { return false }
            return !store.preview && !store.signingOut && store.accountContext == context && store.session == session
        }
    }
    func attach(session: AccountSession, current: @escaping @MainActor () -> Bool) {
        retire()
        guard session.meshSessionId != nil, session.token.isEmpty, !session.allowHttp, current() else {
            problem = "Connect this library through Bluefin Connect before managing its device."
            return
        }
        self.session = session; self.current = current; ownerID = UUID()
    }
    func retire() {
        ownerID = nil; current = nil; session = nil
        snapshot = nil; busy = false; problem = nil
    }
    func isCurrent(_ owner: UUID?) -> Bool {
        guard let owner, owner == ownerID, session != nil else { return false }
        return current?() == true
    }
    func message(_ text: String) { if isCurrent(ownerID) { problem = String(text.prefix(4096)) } }

    func send(_ action: String, fields: [String: MeshJSON] = [:], owner: UUID? = nil) async {
        let captured = owner ?? ownerID
        guard !busy, isCurrent(captured), let session else { return }
        busy = true; problem = nil
        defer { if isCurrent(captured) { busy = false } }
        var fields = fields; fields["action"] = .string(action)
        do {
            try Task.checkCancellation()
            let response = try await request(session, .object(fields)).validated()
            try Task.checkCancellation()
            guard isCurrent(captured) else { return }
            snapshot = response
        } catch is CancellationError {} catch {
            guard isCurrent(captured) else { return }
            problem = String(error.localizedDescription.prefix(4096))
            // An interrupted mutation can already be committed. Recover status
            // once; never replay the mutation or mint a second claim.
            if action != "status", !Task.isCancelled,
               let recovered = try? await request(session, .object(["action": .string("status")])).validated(),
               isCurrent(captured) { snapshot = recovered }
        }
    }
    func protocolCommand(_ action: String, fields: [String: MeshJSON] = [:], owner: UUID? = nil) async {
        var command = fields; command["action"] = .string(action)
        await send("protocols", fields: ["command": .object(command)], owner: owner)
    }
    func importData(_ data: Data, label: String, owner: UUID) async {
        guard isCurrent(owner) else { return }
        guard !data.isEmpty, data.count <= 32_768, !label.isEmpty, label.utf8.count <= 160 else {
            message("Choose a nonempty file up to 32 KiB with a name no longer than 160 UTF-8 bytes."); return
        }
        await protocolCommand("import", fields: ["label": .string(label), "data": .string(data.base64EncodedString())], owner: owner)
    }
}
