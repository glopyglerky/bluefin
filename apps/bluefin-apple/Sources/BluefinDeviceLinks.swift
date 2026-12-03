import Combine
import CryptoKit
import Foundation
import Security

struct BluefinStorageOffer: Codable, Sendable, Identifiable {
    let address: MeshJSON
    let grantId: [UInt8]
    let generation: UInt64

    enum CodingKeys: String, CodingKey {
        case address, generation
        case grantId = "grant_id"
    }

    var id: [UInt8] { grantId }

    func code() throws -> String {
        "BFS1-" + (try JSONEncoder().encode(self)).base64EncodedString()
    }

    static func decode(_ raw: String, from peer: BluefinDevicePeer) throws -> Self {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard text.utf8.count <= 4096, text.hasPrefix("BFS1-"),
              let bytes = Data(base64Encoded: String(text.dropFirst(5))),
              let offer = try? JSONDecoder().decode(Self.self, from: bytes),
              offer.grantId.count == 32, offer.generation > 0,
              offer.address["service"].string == "bluefin/peer-storage/1",
              offer.address["server_certificate_sha256"] ==
                  .array(peer.certificateSHA256.map { .integer(Int64($0)) })
        else { throw BluefinError.message("Enter a storage code from this linked device.") }
        return offer
    }
}

struct BluefinStorageBackup: Codable, Sendable {
    struct Block: Codable, Sendable {
        let alias: [UInt8]
        let ciphertext: Data
    }

    struct Record: Codable {
        let name: String
        let aliases: [[UInt8]]

        func validate(excluding recordAlias: [UInt8]) throws {
            guard !name.isEmpty, name.utf8.count <= 255, !name.contains("/"),
                  !name.contains("\0"), name != ".", name != "..",
                  (1...BluefinStorageBackup.maximumBlocks).contains(aliases.count),
                  Set(aliases).count == aliases.count,
                  aliases.allSatisfy({ $0.count == 32 && $0.contains(where: { $0 != 0 }) && $0 != recordAlias })
            else { throw BluefinError.message("The peer backup manifest is damaged.") }
        }
    }

    static let maximumFileKiB = 1015
    static let maximumFileBytes = maximumFileKiB * 1024
    static let maximumBlockBytes = 32 * 1024
    static let maximumBlocks = 32
    static let maximumRecordBytes = 8 * 1024
    let name: String
    let blocks: [Block]
    var uploaded = false
    var record: Block? = nil
}

@MainActor final class BluefinDeviceLinks: ObservableObject {
    static let shared = BluefinDeviceLinks()

    private typealias PendingClaim = BluefinDeviceClaim

    private struct Profile: Codable {
        let seed: String
        var peers: [BluefinDevicePeer]
        var issueRequestId: String? = nil
        var savedIssuePeer: BluefinDevicePeer? = nil
        var pendingClaim: PendingClaim? = nil
        var meshGroups: [BluefinMeshGroup]? = nil
        var meshRoutes: [BluefinMeshRoute]? = nil
        var meshPaused: Bool? = nil
    }

    private struct Status: Decodable, Sendable {
        let state: String
        let peer: BluefinDevicePeer?
        let invitation: MeshIssuedInvite?
        let replaceable: Bool?
        let peerAddress: BluefinMeshAddress?
    }

    @Published private(set) var invitation: MeshIssuedInvite?
    @Published private(set) var peers: [BluefinDevicePeer] = []
    @Published private(set) var meshGroups: [BluefinMeshGroup] = []
    @Published private(set) var meshPaused = false
    @Published private(set) var musicShares: [BluefinMusicShare] = []
    @Published private(set) var sharingPeers: Set<String> = []
    @Published private(set) var revokingMusic: Set<String> = []
    @Published private(set) var problem: String?
    @Published private(set) var busy = false
    @Published private(set) var canResumeClaim = false
    @Published private(set) var canCancelClaim = false

    var linkStatus: String {
        if busy { return "Updating device link…" }
        if invitation != nil { return "Waiting for the other device to use your code" }
        if canResumeClaim { return "Link unfinished. Resume to keep connecting." }
        if peers.isEmpty { return "No devices linked" }
        return peers.count == 1 ? "1 device linked" : "\(peers.count) devices linked"
    }

    private var observation: Task<Void, Never>?
    private var observationID: UUID?
    private var shareExpiry: [String: Task<Void, Never>] = [:]
    private var openingMusicPeers: Set<String> = []
    private var retiringPeers: Set<String> = []
    private struct IncomingMusic {
        let handle: String
        let peer: BluefinDevicePeer
        weak var library: DeviceMusicLibrary?
    }
    private var incomingMusic: [String: IncomingMusic] = [:]
    private var profile: Profile?
    private var profileRevision = UUID()
    private var creatingIdentity: Task<MeshIdentity, Error>?
    private var reportedPublicIdentity = false
    private let service = "org.glopyglerky.bluefin.device-links"
    private let maximumPeers = 64

    var sharingMusic: Bool { !sharingPeers.isEmpty || !revokingMusic.isEmpty }

    func musicShares(for peer: BluefinDevicePeer) -> [BluefinMusicShare] {
        musicShares.filter { $0.recipient == peer }
    }

    func changingMusic(for peer: BluefinDevicePeer) -> Bool {
        sharingPeers.contains(peer.id) || musicShares(for: peer).contains { revokingMusic.contains($0.id) }
    }

    func load() {
        guard profile == nil else {
            if !busy, observation == nil, let profile, let issue = profile.issueRequestId {
                startObserving(issue, seed: profile.seed)
            }
            return
        }
        do {
            guard let value = try readProfile() else { return }
            publish(value)
            if !busy, let issue = value.issueRequestId { startObserving(issue, seed: value.seed) }
            if value.pendingClaim?.isComplete == true {
                Task { try? await resumeClaim() }
            }
        } catch {
            problem = error.localizedDescription
        }
    }

    /// This optional diagnostic uses the normal saved-profile loader. It does
    /// not publish the profile, resume its journal, or create a missing key.
    func reportPublicIdentityIfRequested() async {
        let arguments = ProcessInfo.processInfo.arguments
        guard !reportedPublicIdentity, arguments.contains(BluefinPublicPeerDiagnostic.launchArgument) else { return }
        reportedPublicIdentity = true
        do {
            let build = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "unknown"
            let record = try await BluefinPublicPeerDiagnostic.record(arguments: arguments, build: build) {
                guard let existing = try self.profile ?? self.readProfile() else { return nil }
                return try await RustBridge.call("meshDeviceLinkPublicIdentity",
                    fields: ["deviceSeed": existing.seed], as: BluefinPublicPeerIdentity.self)
            }
            if let record { try FileHandle.standardOutput.write(contentsOf: record) }
        } catch {
            // A diagnostic failure must not change onboarding or disclose a
            // protected profile through error output.
            return
        }
    }

    func startMesh() async {
        do { _ = try await identity() }
        catch { problem = error.localizedDescription }
    }

    func refreshNearbyRoute(peer: BluefinDevicePeer, fields: [String: Any]) async throws {
        guard let saved = profile, saved.meshPaused != true, saved.peers.contains(peer),
              !retiringPeers.contains(peer.id) else { throw claimFailure("unavailable") }
        let revision = profileRevision
        let previous = (saved.meshRoutes ?? []).first(where: { $0.peer == peer })
        var request = fields
        request["deviceSeed"] = saved.seed
        // No global busy admission spans this bounded, untrusted network probe.
        let address: BluefinMeshAddress = try await RustBridge.call("meshProtocolsLanProbeDarwin", fields: request)
        try Task.checkCancellation()
        guard profileRevision == revision, var current = profile, current.seed == saved.seed,
              current.meshPaused != true, current.peers.contains(peer), !retiringPeers.contains(peer.id),
              address.relay_urls.allSatisfy({ previous?.relay_urls.contains($0) == true }) else {
            throw claimFailure("unavailable")
        }
        let route = try BluefinMeshRoute(peer: peer, address: address)
        if route != previous {
            try rememberRoute(address, peer: peer, in: &current)
            try writeProfile(current)
        }
    }

    func setMeshPaused(_ paused: Bool) throws {
        guard var current = profile else { throw claimFailure("unavailable") }
        current.meshPaused = paused
        try writeProfile(current)
    }

    func saveMeshGroup(name: String, code: String, recipients: Set<String>) throws {
        guard var current = profile, !busy, !recipients.isEmpty,
              recipients.isSubset(of: Set(current.peers.map(\.id))) else {
            throw BluefinError.message("Choose the linked devices allowed to exchange notifications.")
        }
        let supplied = code.trimmingCharacters(in: .whitespacesAndNewlines)
        let topic: String
        if supplied.isEmpty {
            var bytes = [UInt8](repeating: 0, count: 32)
            guard SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes) == errSecSuccess else {
                throw BluefinError.message("A group code could not be created.")
            }
            topic = BluefinBlobShare.hex(bytes)
        } else {
            guard supplied.hasPrefix("BFG1-") else { throw BluefinError.message("Enter a Bluefin notification group code.") }
            topic = String(supplied.dropFirst(5))
        }
        guard topic.utf8.count == 64, topic.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }),
              topic != String(repeating: "0", count: 64) else { throw BluefinError.message("This group code is invalid.") }
        let label = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !label.isEmpty, label.utf8.count <= 160 else { throw BluefinError.message("Give this group a name of up to 160 bytes.") }
        var groups = current.meshGroups ?? []
        let group = BluefinMeshGroup(topic: topic, name: label, peers: recipients.sorted())
        if let index = groups.firstIndex(where: { $0.topic == topic }) { groups[index] = group }
        else {
            guard groups.count < 32 else { throw BluefinError.message("Remove an old notification group first.") }
            groups.append(group)
        }
        current.meshGroups = groups
        try writeProfile(current)
    }

    func leaveMeshGroup(_ group: BluefinMeshGroup) throws {
        guard var current = profile else { return }
        current.meshGroups = (current.meshGroups ?? []).filter { $0.topic != group.topic }
        try writeProfile(current)
    }

    func showCode() async {
        guard !busy, invitation == nil else { return }
        problem = nil
        busy = true
        defer { busy = false }
        do {
            var current = try await identity()
            guard current.peers.count < maximumPeers else {
                throw BluefinError.message("Remove an old linked device before adding another one.")
            }
            guard current.pendingClaim?.isComplete != false else {
                throw BluefinError.message("Finish the saved device link first.")
            }
            if let existing = current.issueRequestId {
                if observation == nil { startObserving(existing, seed: current.seed) }
                return
            }
            let request = Self.newRequest()
            current.issueRequestId = request
            current.savedIssuePeer = nil
            try writeProfile(current)
            let status: Status = try await RustBridge.call("meshDeviceLinkIssue",
                fields: ["deviceSeed": current.seed, "requestId": request,
                         "lifetimeSeconds": BluefinConnectionCodeWindow.selected.rawValue])
            try await updateIssue(status, requestId: request, seed: current.seed)
            if profile?.issueRequestId == request { startObserving(request, seed: current.seed) }
        } catch is CancellationError {} catch {
            problem = error.localizedDescription
            if observation == nil, let profile, let request = profile.issueRequestId {
                startObserving(request, seed: profile.seed)
            }
        }
    }

    private static func newRequest() -> String {
        UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
    }

    func closeCode() async throws {
        guard !busy else { throw BluefinError.message("Wait for the connection to finish changing.") }
        busy = true
        defer { busy = false }
        try await retireIssuedCode()
    }

    private func retireIssuedCode() async throws {
        guard let current = profile, let request = current.issueRequestId else { return }
        let status: Status = try await RustBridge.call("meshDeviceLinkRetire", fields: [
            "deviceSeed": current.seed, "requestId": request])
        try await updateIssue(status, requestId: request, seed: current.seed)
        guard profile?.issueRequestId == nil else {
            throw BluefinError.message("The other device is finishing this link. Try again when it has connected.")
        }
        observation?.cancel()
        invitation = nil
    }

    func receive(_ code: String) async throws {
        guard !busy else {
            throw BluefinError.message("Finish the active device link first.")
        }
        busy = true
        defer { busy = false }
        _ = try await identity()
        guard invitation?.code != code else {
            throw BluefinError.message("Use the code displayed on your other Bluefin device.")
        }
        problem = nil
        try await retireIssuedCode()
        guard var current = profile else { throw claimFailure("unavailable") }
        if let pending = current.pendingClaim, pending.code != code {
            if pending.isComplete {
                try await finishClaim(pending, seed: current.seed)
                guard let refreshed = profile, refreshed.pendingClaim == nil else {
                    throw BluefinError.message("Wait for the previous link to finish.")
                }
                current = refreshed
            } else {
                throw BluefinError.message("Resume the saved link or clear it before using another code.")
            }
        }
        if current.pendingClaim == nil {
            guard current.peers.count < maximumPeers else {
                throw BluefinError.message("Remove an old linked device before adding another one.")
            }
            current.pendingClaim = PendingClaim(requestId: Self.newRequest(), code: code, phase: .preparing)
            try writeProfile(current)
        }
        guard let pending = current.pendingClaim else { return }
        try await finishClaim(pending, seed: current.seed)
    }

    func resumeClaim() async throws {
        guard let code = profile?.pendingClaim?.code else { return }
        try await receive(code)
    }

    func clearIncompleteClaim() throws {
        guard !busy, var current = profile, current.pendingClaim?.isComplete == false else { return }
        guard PendingClaim.cancel(&current.pendingClaim) else {
            throw BluefinError.message("Confirmation may have reached the other device. Resume this device link to recover its result.")
        }
        try writeProfile(current)
        problem = nil
    }

    private func finishClaim(_ saved: PendingClaim, seed: String) async throws {
        let fields = ["deviceSeed": seed, "requestId": saved.requestId, "code": saved.code]
        var claim = saved
        if case .preparing = claim.phase {
            let result: Status = try await RustBridge.call("meshDeviceLinkClaimPrepare", fields: fields)
            guard result.state == "prepared", let peer = result.peer else { throw claimFailure(result.state) }
            try validatePeer(peer)
            claim.phase = .confirming(peer)
            try saveClaim(claim)
        }
        if case let .confirming(peer) = claim.phase {
            for attempt in 0..<6 {
                let result: Status = try await RustBridge.call("meshDeviceLinkClaimConfirm", fields: fields)
                if result.state == "confirmed" {
                    guard result.peer == peer else { throw claimFailure("unavailable") }
                    claim.phase = .acknowledging(peer)
                    // The peer and final recipient acknowledgment advance in
                    // the same Keychain item, before the listener is released.
                    try remember(peer, pending: claim, address: result.peerAddress)
                    break
                }
                guard result.state == "pending", attempt < 5 else { throw claimFailure(result.state) }
                try await Task.sleep(nanoseconds: 1_000_000_000)
            }
        }
        if case .acknowledging = claim.phase {
            do {
                let result: Status = try await RustBridge.call("meshDeviceLinkClaimAcknowledge", fields: fields)
                if ["confirmed", "expired", "unavailable"].contains(result.state) {
                    try saveClaim(nil)
                }
            } catch {
                // Both devices have saved the peer. Keep the acknowledgment
                // request so startup or another resume can release the host.
            }
        }
    }

    private func saveClaim(_ claim: PendingClaim?) throws {
        guard var current = profile else { throw claimFailure("unavailable") }
        current.pendingClaim = claim
        try writeProfile(current)
    }

    private func claimFailure(_ state: String) -> BluefinError {
        switch state {
        case "expired": .message("The code expired. Clear this saved request before scanning a new one.")
        case "pending": .message("The other device is still finishing the link. Resume to try again.")
        default: .message("Could not finish the device link. Resume to try again.")
        }
    }

    private func startObserving(_ request: String, seed: String) {
        let token = UUID()
        observationID = token
        observation?.cancel()
        observation = Task {
            defer {
                if observationID == token {
                    observation = nil
                    observationID = nil
                }
            }
            do {
                while profile?.issueRequestId == request {
                    let status: Status = try await RustBridge.call("meshDeviceLinkStatus",
                        fields: ["deviceSeed": seed, "requestId": request])
                    try Task.checkCancellation()
                    try await updateIssue(status, requestId: request, seed: seed)
                    if profile?.issueRequestId != request { return }
                    try await Task.sleep(nanoseconds: 1_000_000_000)
                }
            } catch is CancellationError {} catch {
                if profile?.issueRequestId == request {
                    invitation = nil
                    problem = error.localizedDescription
                }
            }
        }
    }

    func forget(_ peer: BluefinDevicePeer) async throws {
        guard !changingMusic(for: peer), !openingMusicPeers.contains(peer.id), !busy else {
            throw BluefinError.message("Wait for this device's connection to finish changing.")
        }
        busy = true
        retiringPeers.insert(peer.id)
        defer { busy = false; retiringPeers.remove(peer.id) }
        try await BluefinMeshProtocols.shared.revokePeer(peer)
        for share in musicShares(for: peer) {
            try await stopSharingMusic(grantID: share.offer.share.grantID)
        }
        for incoming in incomingMusic.values.filter({ $0.peer == peer }) {
            if let teardown = incoming.library?.stopSharedMusic(incoming.handle) {
                try await teardown.value
            } else {
                try await closeSharedMusic(incoming.handle)
            }
        }
        guard let current = profile else { return }
        let _: EmptyValue = try await RustBridge.call("peerMediaRevokePeer", fields: [
            "deviceSeed": current.seed,
            "peer": try JSONSerialization.jsonObject(with: JSONEncoder().encode(peer))
        ])
        if let root = try Self.storageDirectory(create: false) {
            let _: EmptyValue = try await RustBridge.call("peerStorageRevokePeer",
                fields: try Self.storageFields(peer, seed: current.seed, root: root))
        }
        guard var latest = profile, latest.seed == current.seed else {
            throw BluefinError.message("The linked-device profile changed. Try again.")
        }
        latest.peers.removeAll { $0 == peer }
        latest.meshRoutes = latest.meshRoutes?.filter { $0.peer != peer }
        latest.meshGroups = latest.meshGroups?.map { group in
            var next = group
            next.peers.removeAll { $0 == peer.id }
            return next
        }
        try writeProfile(latest)
    }

    func storageOffers(for peer: BluefinDevicePeer, granting bytes: Int? = nil) async throws -> [BluefinStorageOffer] {
        struct Issued: Decodable, Sendable { let offer: BluefinStorageOffer }
        struct Offers: Decodable, Sendable { let offers: [BluefinStorageOffer] }
        guard !busy else { throw BluefinError.message("Wait for the connection to finish changing.") }
        busy = true
        defer { busy = false }
        let current = try await identity()
        guard current.peers.contains(peer), let root = try Self.storageDirectory(create: true) else {
            throw BluefinError.message("Link this device before sharing storage.")
        }
        var fields = try Self.storageFields(peer, seed: current.seed, root: root)
        if let bytes {
            fields["quotaBytes"] = bytes
            let result: Issued = try await RustBridge.call("peerStorageIssue", fields: fields)
            return [result.offer]
        }
        let result: Offers = try await RustBridge.call("peerStorageOffers", fields: fields)
        return result.offers
    }

    func revokeStorage(for peer: BluefinDevicePeer) async throws {
        guard !busy else { throw BluefinError.message("Wait for the connection to finish changing.") }
        busy = true
        defer { busy = false }
        guard let current = profile, current.peers.contains(peer),
              let root = try Self.storageDirectory(create: false) else { return }
        let _: EmptyValue = try await RustBridge.call("peerStorageRevokePeer",
            fields: try Self.storageFields(peer, seed: current.seed, root: root))
    }

    func pauseStorage() async throws {
        let _: EmptyValue = try await RustBridge.call("peerStorageStop")
    }

    func storageBackup(for peer: BluefinDevicePeer) throws -> BluefinStorageBackup? {
        guard let root = try Self.storageDirectory(create: false) else { return nil }
        let url = Self.backupURL(in: root, for: peer)
        guard FileManager.default.fileExists(atPath: url.path) else { return nil }
        let data = try Self.readBounded(url, limit: 1500 * 1024)
        let backup = try JSONDecoder().decode(BluefinStorageBackup.self, from: data)
        guard (1...BluefinStorageBackup.maximumBlocks).contains(backup.blocks.count),
              backup.blocks.allSatisfy({ $0.alias.count == 32
                  && (29...BluefinStorageBackup.maximumBlockBytes).contains($0.ciphertext.count) })
        else { throw BluefinError.message("The saved backup is damaged.") }
        return backup
    }

    func selectStorageBackup(_ url: URL, for peer: BluefinDevicePeer) async throws -> BluefinStorageBackup {
        guard !busy else { throw BluefinError.message("Wait for the connection to finish changing.") }
        busy = true
        defer { busy = false }
        let current = try await identity()
        guard current.peers.contains(peer), let root = try Self.storageDirectory(create: true),
              try storageBackup(for: peer) == nil else {
            throw BluefinError.message("Remove the local backup before selecting another file.")
        }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let data = try Self.readBounded(url, limit: BluefinStorageBackup.maximumFileBytes)
        guard !data.isEmpty else { throw BluefinError.message("Choose a file with content.") }
        let name = url.lastPathComponent
        guard name.utf8.count <= 255 else { throw BluefinError.message("Choose a shorter filename.") }
        let key = Self.storageKey(current.seed)
        let blockBytes = BluefinStorageBackup.maximumBlockBytes - 28
        let blocks = try stride(from: 0, to: data.count, by: blockBytes).map { start in
            let alias = try Self.storageAlias()
            let end = min(start + blockBytes, data.count)
            let encrypted = try AES.GCM.seal(data[start..<end], using: key, authenticating: Data(alias))
            guard let ciphertext = encrypted.combined else {
                throw BluefinError.message("Could not encrypt the selected file.")
            }
            return BluefinStorageBackup.Block(alias: alias, ciphertext: ciphertext)
        }
        let backup = BluefinStorageBackup(name: name, blocks: blocks)
        try JSONEncoder().encode(backup).write(to: Self.backupURL(in: root, for: peer), options: .atomic)
        return backup
    }

    private static func storageAlias() throws -> [UInt8] {
        var alias = [UInt8](repeating: 0, count: 32)
        let entropy = alias.withUnsafeMutableBytes { buffer in
            guard let address = buffer.baseAddress else { return errSecParam }
            return SecRandomCopyBytes(kSecRandomDefault, buffer.count, address)
        }
        guard entropy == errSecSuccess else { throw BluefinError.message("Secure randomness is unavailable.") }
        return alias
    }

    func uploadBackup(for peer: BluefinDevicePeer, code: String) async throws {
        guard !busy else { throw BluefinError.message("Wait for the connection to finish changing.") }
        busy = true
        defer { busy = false }
        let current = try await identity()
        guard current.peers.contains(peer), let root = try Self.storageDirectory(create: false),
              var backup = try storageBackup(for: peer) else {
            throw BluefinError.message("Select a file before using linked storage.")
        }
        let offer = try BluefinStorageOffer.decode(code, from: peer)
        let fields = try Self.storageFields(peer, seed: current.seed, root: root, offer: offer)
        let recordAlias = Self.storageRecordAlias(offer, peer: peer, seed: current.seed)
        let url = Self.backupURL(in: root, for: peer)
        if backup.record?.alias != recordAlias {
            let record = BluefinStorageBackup.Record(name: backup.name, aliases: backup.blocks.map(\.alias))
            try record.validate(excluding: recordAlias)
            let box = try AES.GCM.seal(JSONEncoder().encode(record), using: Self.storageKey(current.seed),
                                       authenticating: Data(recordAlias))
            guard let bytes = box.combined, bytes.count <= BluefinStorageBackup.maximumRecordBytes else {
                throw BluefinError.message("The peer backup manifest is too large.")
            }
            backup.record = .init(alias: recordAlias, ciphertext: bytes)
            backup.uploaded = false
            try JSONEncoder().encode(backup).write(to: url, options: .atomic)
        }
        guard let record = backup.record else { throw BluefinError.message("The backup manifest is unavailable.") }
        if let existing = try? await Self.exchangeStorage(fields, alias: record.alias),
           existing != record.ciphertext {
            throw BluefinError.message("This code already holds a different backup. Ask the peer to grant storage again.")
        }
        try Task.checkCancellation()
        for block in backup.blocks {
            try Task.checkCancellation()
            _ = try await Self.exchangeStorage(fields, alias: block.alias, put: block.ciphertext)
        }
        try Task.checkCancellation()
        // Publish the recoverable manifest only after the peer acknowledges every block.
        _ = try await Self.exchangeStorage(fields, alias: record.alias, put: record.ciphertext)
        backup.uploaded = true
        try JSONEncoder().encode(backup).write(to: url, options: .atomic)
    }

    func restorePeerBackup(for peer: BluefinDevicePeer, code: String) async throws -> (name: String, data: Data) {
        guard !busy else { throw BluefinError.message("Wait for the connection to finish changing.") }
        busy = true
        defer { busy = false }
        let current = try await identity()
        guard current.peers.contains(peer), let root = try Self.storageDirectory(create: true) else {
            throw BluefinError.message("Link this device before restoring a peer backup.")
        }
        let offer = try BluefinStorageOffer.decode(code, from: peer)
        let fields = try Self.storageFields(peer, seed: current.seed, root: root, offer: offer)
        let recordAlias = Self.storageRecordAlias(offer, peer: peer, seed: current.seed)
        let key = Self.storageKey(current.seed)
        let bytes = try await Self.exchangeStorage(fields, alias: recordAlias)
        guard bytes.count <= BluefinStorageBackup.maximumRecordBytes else {
            throw BluefinError.message("The peer backup manifest is too large.")
        }
        let record = try JSONDecoder().decode(BluefinStorageBackup.Record.self,
            from: Self.openBackup(bytes, key: key, alias: recordAlias))
        try record.validate(excluding: recordAlias)
        var plaintext = Data()
        for alias in record.aliases {
            let ciphertext = try await Self.exchangeStorage(fields, alias: alias)
            plaintext.append(try Self.openBackup(ciphertext, key: key, alias: alias))
            guard plaintext.count <= BluefinStorageBackup.maximumFileBytes else {
                throw BluefinError.message("The peer backup exceeds the file size limit.")
            }
        }
        return (record.name, plaintext)
    }

    private static func storageFields(_ peer: BluefinDevicePeer, seed: String, root: URL,
                                      offer: BluefinStorageOffer) throws -> [String: Any] {
        var fields = try storageFields(peer, seed: seed, root: root)
        fields["offer"] = try JSONSerialization.jsonObject(with: JSONEncoder().encode(offer))
        return fields
    }

    private static func exchangeStorage(_ fields: [String: Any], alias: [UInt8], put: Data? = nil) async throws -> Data {
        struct Result: Decodable, Sendable { let ciphertext: Data }
        var request = fields
        request["alias"] = alias
        request["action"] = put == nil ? "get" : "put"
        request["ciphertext"] = put?.base64EncodedString()
        let reply: Result = try await RustBridge.call("peerStorageExchange", fields: request)
        return reply.ciphertext
    }

    private static func storageRecordAlias(_ offer: BluefinStorageOffer, peer: BluefinDevicePeer, seed: String) -> [UInt8] {
        let key = HKDF<SHA256>.deriveKey(inputKeyMaterial: SymmetricKey(data: Data(seed.utf8)),
            info: Data("bluefin/peer-backup/manifest-alias/v1".utf8), outputByteCount: 32)
        var material = Data(peer.certificateSHA256)
        material.append(contentsOf: offer.grantId)
        withUnsafeBytes(of: offer.generation.bigEndian) { material.append(contentsOf: $0) }
        return Array(HMAC<SHA256>.authenticationCode(for: material, using: key))
    }

    func exportLocalBackup(for peer: BluefinDevicePeer) throws -> Data {
        guard let current = profile, let backup = try storageBackup(for: peer) else {
            throw BluefinError.message("The local copy is unavailable.")
        }
        let key = Self.storageKey(current.seed)
        return try backup.blocks.reduce(into: Data()) { data, block in
            data.append(try Self.openBackup(block.ciphertext, key: key, alias: block.alias))
        }
    }

    func removeLocalBackup(for peer: BluefinDevicePeer) throws {
        guard !busy, let root = try Self.storageDirectory(create: false) else { return }
        try FileManager.default.removeItem(at: Self.backupURL(in: root, for: peer))
    }

    private static func storageDirectory(create: Bool) throws -> URL? {
        let files = FileManager.default
        #if os(tvOS)
        let directoryKind: FileManager.SearchPathDirectory = .cachesDirectory
        #else
        let directoryKind: FileManager.SearchPathDirectory = .applicationSupportDirectory
        #endif
        let base = try files.url(for: directoryKind, in: .userDomainMask,
                                 appropriateFor: nil, create: create)
        let directory = base.appendingPathComponent("LinkedDeviceStorage", isDirectory: true)
        if create {
            try files.createDirectory(at: directory, withIntermediateDirectories: false,
                                      attributes: [.posixPermissions: 0o700])
        } else if !files.fileExists(atPath: directory.path) { return nil }
        return directory
    }

    private static func storageFields(_ peer: BluefinDevicePeer, seed: String, root: URL) throws -> [String: Any] {
        ["storageRoot": root.path, "deviceSeed": seed,
         "peer": try JSONSerialization.jsonObject(with: JSONEncoder().encode(peer))]
    }

    private static func storageKey(_ seed: String) -> SymmetricKey {
        HKDF<SHA256>.deriveKey(inputKeyMaterial: SymmetricKey(data: Data(seed.utf8)),
                               info: Data("bluefin/local-backup/aes-gcm/v1".utf8), outputByteCount: 32)
    }

    private static func openBackup(_ ciphertext: Data, key: SymmetricKey, alias: [UInt8]) throws -> Data {
        try AES.GCM.open(AES.GCM.SealedBox(combined: ciphertext),
                         using: key, authenticating: Data(alias))
    }

    private static func backupURL(in root: URL, for peer: BluefinDevicePeer) -> URL {
        root.appendingPathComponent("backup-" + peer.id + ".json")
    }

    private static func readBounded(_ url: URL, limit: Int) throws -> Data {
        guard try url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true else {
            throw BluefinError.message("Choose a regular file.")
        }
        let handle = try FileHandle(forReadingFrom: url)
        defer { try? handle.close() }
        let data = try handle.read(upToCount: limit + 1) ?? Data()
        guard data.count <= limit else { throw BluefinError.message("The file is too large for linked storage.") }
        return data
    }

    func shareMusic(_ track: DeviceMusicTrack, to peer: BluefinDevicePeer, from library: DeviceMusicLibrary) async throws {
        guard !sharingPeers.contains(peer.id), !retiringPeers.contains(peer.id) else {
            throw BluefinError.message("Wait for sharing with this device to finish changing.")
        }
        sharingPeers.insert(peer.id)
        defer { sharingPeers.remove(peer.id) }
        let current = try await identity()
        guard current.peers.contains(peer) else {
            throw BluefinError.message("Link this device before sharing a song with it.")
        }
        var fields = try library.sharingFields(for: track)
        fields["deviceSeed"] = current.seed
        fields["recipient"] = try JSONSerialization.jsonObject(with: JSONEncoder().encode(peer))
        fields["durationSeconds"] = 600
        let offer: BluefinMusicOffer = try await RustBridge.call("peerMediaShare", fields: fields)
        do {
            guard profile?.seed == current.seed, peers.contains(peer), !retiringPeers.contains(peer.id) else {
                throw BluefinError.message("This device was removed before sharing finished.")
            }
            let code = try offer.code()
            let active = BluefinMusicShare(offer: offer, recipient: peer, code: code,
                                          expiresAt: .now.addingTimeInterval(600))
            musicShares.append(active)
            let grant = offer.share.grantID
            shareExpiry[active.id] = Task { [weak self] in
                do {
                    try await Task.sleep(nanoseconds: 600_000_000_000)
                    try await self?.stopSharingMusic(grantID: grant)
                } catch is CancellationError {} catch {
                    self?.problem = error.localizedDescription
                }
            }
        } catch {
            let _: EmptyValue = try await RustBridge.call("peerMediaRevoke", fields: [
                "deviceSeed": current.seed, "grantId": offer.share.grantID
            ])
            throw error
        }
    }

    func stopSharingMusic(grantID: [UInt8]) async throws {
        guard let active = musicShares.first(where: { $0.offer.share.grantID == grantID }),
              !revokingMusic.contains(active.id) else { return }
        revokingMusic.insert(active.id)
        defer { revokingMusic.remove(active.id) }
        var fields: [String: Any] = ["grantId": grantID]
        if let seed = profile?.seed { fields["deviceSeed"] = seed }
        let _: EmptyValue = try await RustBridge.call("peerMediaRevoke",
            fields: fields)
        musicShares.removeAll { $0.id == active.id }
        shareExpiry.removeValue(forKey: active.id)?.cancel()
    }

    func openSharedMusic(_ offer: BluefinMusicOffer, library: DeviceMusicLibrary) async throws -> String {
        let current = try await identity()
        guard let peer = current.peers.first(where: { offer.share.matches($0) }) else {
            throw BluefinError.message("Link the device that offered this song first.")
        }
        guard !openingMusicPeers.contains(peer.id), !retiringPeers.contains(peer.id) else {
            throw BluefinError.message("Wait for this device's shared song to finish opening.")
        }
        openingMusicPeers.insert(peer.id)
        defer { openingMusicPeers.remove(peer.id) }
        let share = try JSONSerialization.jsonObject(with: JSONEncoder().encode(offer.share))
        let opened: BluefinMusicReader = try await RustBridge.call("peerMediaOpen",
            fields: ["deviceSeed": current.seed, "share": share])
        guard profile?.seed == current.seed, peers.contains(peer), !retiringPeers.contains(peer.id) else {
            let _: EmptyValue = try await RustBridge.call("peerMediaClose", fields: ["handle": opened.handle])
            throw BluefinError.message("This device was removed before the song opened.")
        }
        incomingMusic[opened.handle] = IncomingMusic(handle: opened.handle, peer: peer, library: library)
        return opened.handle
    }

    func canPlaySharedMusic(_ handle: String) -> Bool {
        guard let incoming = incomingMusic[handle] else { return false }
        return !retiringPeers.contains(incoming.peer.id) && peers.contains(incoming.peer)
    }

    func closeSharedMusic(_ handle: String) async throws {
        let _: EmptyValue = try await RustBridge.call("peerMediaClose", fields: ["handle": handle])
        incomingMusic.removeValue(forKey: handle)
    }

    private func updateIssue(_ status: Status, requestId: String, seed: String) async throws {
        guard profile?.issueRequestId == requestId else { return }
        let fields: [String: Any] = ["deviceSeed": seed, "requestId": requestId]
        switch status.state {
        case "issued":
            guard let issued = status.invitation, issued.singleUse, issued.intent == "deviceLink",
                  issued.link == "bluefin://connect/" + issued.code else { throw claimFailure("unavailable") }
            invitation = issued.expiration > .now ? issued : nil
            return
        case "used", "expired", "retired":
            // Seal and consume the authoritative result. A first confirmation
            // might have won since the preceding status call.
            let sealed: Status = try await RustBridge.call("meshDeviceLinkRetire", fields: fields)
            invitation = nil
            if sealed.state == "used" {
                guard let peer = sealed.peer else { throw claimFailure("unavailable") }
                try remember(peer, issueRequestId: requestId, address: sealed.peerAddress)
                var saved = fields
                saved["savedPeer"] = try JSONSerialization.jsonObject(with: JSONEncoder().encode(peer))
                let finished: Status = try await RustBridge.call("meshDeviceLinkRetire", fields: saved)
                guard finished.replaceable == true else { return }
            } else if sealed.state == "unavailable" {
                problem = "The connection code is no longer active. Tap the logo for a new code."
            } else if status.state == "expired" {
                problem = "The code expired. Share a new device code to try again."
            }
        case "unavailable", "busy":
            invitation = nil
            problem = status.state == "busy"
                ? "Finish the active connection first."
                : "The connection code is no longer active. Tap the logo for a new code."
        default:
            throw claimFailure("unavailable")
        }
        if var current = profile, current.issueRequestId == requestId {
            current.issueRequestId = nil
            current.savedIssuePeer = nil
            try writeProfile(current)
        }
    }

    private func identity() async throws -> Profile {
        if let existing = try profile ?? readProfile() {
            publish(existing)
            return existing
        }
        let task = creatingIdentity ?? Task { () throws -> MeshIdentity in
            try await RustBridge.call("meshIdentityCreate")
        }
        creatingIdentity = task
        defer { creatingIdentity = nil }
        let value = try await task.value
        if let profile { return profile }
        let current = Profile(seed: value.deviceSeed, peers: [])
        try writeProfile(current)
        return current
    }

    private func validatePeer(_ peer: BluefinDevicePeer) throws {
        guard peer.endpointID.count == 32, peer.certificateSHA256.count == 32,
              peer.endpointID.contains(where: { $0 != 0 }), peer.certificateSHA256.contains(where: { $0 != 0 }) else {
            throw claimFailure("unavailable")
        }
    }

    private func remember(_ peer: BluefinDevicePeer, pending: PendingClaim? = nil,
                          issueRequestId: String? = nil, address: BluefinMeshAddress? = nil) throws {
        try validatePeer(peer)
        guard var current = profile else { throw claimFailure("unavailable") }
        if let issueRequestId {
            guard current.issueRequestId == issueRequestId else { throw claimFailure("unavailable") }
            if let saved = current.savedIssuePeer {
                guard saved == peer else { throw claimFailure("unavailable") }
                if current.peers.contains(peer), let address {
                    try rememberRoute(address, peer: peer, in: &current)
                    try writeProfile(current)
                }
                return
            }
            // Polling can acknowledge this saved receipt after Remove Device.
            // It must never add that peer back to the visible list.
            current.savedIssuePeer = peer
        }
        if !current.peers.contains(peer) {
            guard !current.peers.contains(where: { $0.id == peer.id }),
                  current.peers.count < maximumPeers else {
                throw BluefinError.message("Remove an old linked device before adding this one.")
            }
            current.peers.append(peer)
        }
        if let address { try rememberRoute(address, peer: peer, in: &current) }
        if let pending { current.pendingClaim = pending }
        try writeProfile(current)
    }

    private func rememberRoute(_ address: BluefinMeshAddress, peer: BluefinDevicePeer, in profile: inout Profile) throws {
        let route = try BluefinMeshRoute(peer: peer, address: address)
        var routes = (profile.meshRoutes ?? []).filter { $0.peer != peer }
        routes.append(route)
        profile.meshRoutes = routes
    }

    private var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service, kSecAttrAccount as String: "current",
         kSecAttrSynchronizable as String: false]
    }

    private func readProfile() throws -> Profile? {
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var value: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &value)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = value as? Data, data.count <= 256 * 1024 else {
            throw BluefinError.message("Unlock your device to open Bluefin Connect.")
        }
        let decoded = try JSONDecoder().decode(Profile.self, from: data)
        try validateGroups(decoded)
        return decoded
    }

    private func writeProfile(_ current: Profile) throws {
        try validateGroups(current)
        let data = try JSONEncoder().encode(current)
        guard data.count <= 256 * 1024 else { throw BluefinError.message("The saved device settings exceed this installation’s limit.") }
        var status = SecItemUpdate(query as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if status == errSecItemNotFound {
            var request = query
            request[kSecValueData as String] = data
            request[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            status = SecItemAdd(request as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw BluefinError.message("Bluefin could not save the device link.") }
        publish(current)
    }

    private func publish(_ current: Profile) {
        profileRevision = UUID()
        profile = current
        peers = current.peers
        meshGroups = current.meshGroups ?? []
        meshPaused = current.meshPaused ?? false
        canResumeClaim = current.pendingClaim?.isComplete == false
        canCancelClaim = current.pendingClaim?.canCancel == true
        BluefinMeshProtocols.shared.configure(seed: current.seed, peers: current.peers,
            routes: current.meshRoutes ?? [], groups: meshGroups, paused: meshPaused)
    }

    private func validateGroups(_ profile: Profile) throws {
        let groups = profile.meshGroups ?? []
        let linked = Set(profile.peers.map(\.id))
        let routes = profile.meshRoutes ?? []
        guard profile.peers.count <= maximumPeers, linked.count == profile.peers.count else {
            throw BluefinError.message("The saved device identities are invalid.")
        }
        for peer in profile.peers { try validatePeer(peer) }
        guard routes.count <= maximumPeers, Set(routes.map { $0.peer.id }).count == routes.count,
              routes.allSatisfy({ route in
                  profile.peers.contains(route.peer) && route.relay_urls.count <= 2 &&
                  route.direct_addresses.count <= 4 &&
                  Set(route.relay_urls).count == route.relay_urls.count &&
                  Set(route.direct_addresses).count == route.direct_addresses.count &&
                  route.relay_urls.allSatisfy { !$0.isEmpty && $0.utf8.count <= 2048 } &&
                  route.direct_addresses.allSatisfy { !$0.isEmpty && $0.utf8.count <= 96 }
              }) else { throw BluefinError.message("The saved device routes are invalid.") }
        guard groups.count <= 32, Set(groups.map(\.topic)).count == groups.count,
              groups.allSatisfy({ group in
                  group.topic.utf8.count == 64 && group.topic != String(repeating: "0", count: 64) &&
                  group.topic.utf8.allSatisfy { (48...57).contains($0) || (97...102).contains($0) } &&
                  !group.name.isEmpty && group.name.utf8.count <= 160 && group.peers.count <= 64 &&
                  Set(group.peers).count == group.peers.count && Set(group.peers).isSubset(of: linked)
              }) else { throw BluefinError.message("The saved notification groups are invalid. Their permissions have not been restored.") }
    }
}
