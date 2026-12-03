import Combine
import Foundation
import Network
import Security
import SwiftUI
import UniformTypeIdentifiers

struct BluefinMeshGroup: Codable, Sendable, Equatable, Identifiable {
    let topic: String
    var name: String
    var peers: [String]
    var id: String { topic }
    var code: String { "BFG1-" + topic }
}

struct BluefinMeshAddress: Codable, Sendable, Equatable {
    let endpoint_id: [UInt8]
    let server_certificate_sha256: [UInt8]
    let service: String
    let relay_urls: [String]
    let direct_addresses: [String]
}

struct BluefinMeshRoute: Codable, Sendable, Equatable {
    let peer: BluefinDevicePeer
    let relay_urls: [String]
    let direct_addresses: [String]

    static var approvedRelays: [String] {
        Array(Set(Bundle.main.object(forInfoDictionaryKey: "BluefinMeshRelayAllowlist") as? [String] ?? [])).sorted()
    }

    init(peer: BluefinDevicePeer, address: BluefinMeshAddress? = nil) throws {
        self.peer = peer
        if let address {
            guard address.endpoint_id == peer.endpointID,
                  address.server_certificate_sha256 == peer.certificateSHA256,
                  address.service == "bluefin/device-link/2", address.relay_urls.count <= 2,
                  address.direct_addresses.count <= 4 else {
                throw BluefinError.message("The connection route does not match the confirmed device.")
            }
            relay_urls = address.relay_urls.filter { Self.approvedRelays.contains($0) }
            direct_addresses = address.direct_addresses
        } else {
            relay_urls = []
            direct_addresses = []
        }
    }
}

struct BluefinBlobShare: Codable, Sendable, Identifiable {
    let address: BluefinMeshAddress
    let grant_id: [UInt8]
    let hash: [UInt8]
    let size: UInt64
    let expires_ms: UInt64
    var id: String { Self.hex(grant_id) }
    func code() throws -> String { "BFB1-" + (try JSONEncoder().encode(self)).base64EncodedString() }
    static func hex(_ bytes: [UInt8]) -> String { bytes.map { String(format: "%02x", $0) }.joined() }
    static func decode(_ code: String) throws -> Self {
        let text = code.trimmingCharacters(in: .whitespacesAndNewlines)
        guard text.utf8.count <= 8192, text.hasPrefix("BFB1-"),
              let bytes = Data(base64Encoded: String(text.dropFirst(5))) else {
            throw BluefinError.message("Enter a Bluefin data sharing code.")
        }
        let value = try JSONDecoder().decode(Self.self, from: bytes)
        guard value.grant_id.count == 32, value.hash.count == 32,
              value.address.endpoint_id.count == 32, value.address.server_certificate_sha256.count == 32,
              value.address.service == "bluefin/blobs/1" else {
            throw BluefinError.message("This data sharing code is invalid.")
        }
        return value
    }
}

struct BluefinMeshStatus: Decodable, Sendable {
    struct Route: Decodable, Sendable { let peer: BluefinDevicePeer }
    struct Peer: Decodable, Sendable, Identifiable {
        let route: Route
        let phase: String
        let last_error: String?
        let observed_ms: UInt64
        var id: String { route.peer.id }
        var label: String {
            switch phase {
            case "connected": "Contact verified"
            case "connecting": "Connecting"
            case "retrying": "Waiting to reconnect"
            default: "Ready when needed"
            }
        }
    }
    struct Grant: Decodable, Sendable, Identifiable {
        let grant_id: [UInt8]
        let peer: BluefinDevicePeer
        let size: UInt64
        let expires_ms: UInt64
        let remaining_bytes: UInt64
        var id: String { BluefinBlobShare.hex(grant_id) }
    }
    let running: Bool
    let peers: [Peer]?
    let grants: [Grant]?
    let max_import_bytes: UInt64
    let max_blob_bytes: UInt64?
    let range_bytes: UInt64?
    let event_cursor: UInt64?
    let owned_blobs: Int?
    let cache_blobs: Int?
}

struct BluefinMeshEvents: Decodable, Sendable {
    struct Item: Decodable, Sendable, Identifiable {
        struct Event: Decodable, Sendable {
            struct Notice: Decodable, Sendable { let generation: UInt64; let change: String }
            let kind: String
            let notice: Notice?
        }
        let sequence: UInt64
        let event: Event
        var id: UInt64 { sequence }
        var label: String {
            switch event.kind {
            case "notice": "A linked device reported a \(event.notice?.change ?? "mesh") change."
            case "neighbor_up": "A group connection is available."
            case "neighbor_down": "A group connection is waiting to reconnect."
            case "lagged": "Current connection and sharing state was refreshed."
            default: "A saved connection changed."
            }
        }
    }
    let cursor: UInt64
    let refresh_required: Bool
    let events: [Item]
}

/// Owns the installation's services independently of the Connect presentation.
/// Saved pairing, notification membership and individual data grants stay separate.
@MainActor final class BluefinMeshProtocols: ObservableObject {
    static let shared = BluefinMeshProtocols()
    @Published private(set) var status: BluefinMeshStatus?
    @Published private(set) var problem: String?
    @Published private(set) var offers: [BluefinBlobShare] = []
    @Published private(set) var events: [BluefinMeshEvents.Item] = []
    @Published private(set) var paused = false
    @Published private(set) var refreshing = false
    private struct Configuration: Equatable, Sendable {
        let seed: String
        let peers: [BluefinDevicePeer]
        let routes: [BluefinMeshRoute]
        let groups: [BluefinMeshGroup]
        let paused: Bool
    }
    private var desired: Configuration?
    private var applied: Configuration?
    private var configuring: Task<Void, Never>?
    private var polling: Task<Void, Never>?
    private var monitor: NWPathMonitor?
    private var retiringPeers: Set<String> = []
    private var retiringGrants: Set<String> = []
    private var eventCursor: UInt64 = 0

    func configure(seed: String, peers: [BluefinDevicePeer], routes: [BluefinMeshRoute], groups: [BluefinMeshGroup], paused: Bool) {
        if paused || desired?.seed != seed {
            BluefinPeerNearby.shared.configure(announcement: nil, peers: [], enabled: false)
        }
        desired = Configuration(seed: seed, peers: peers, routes: routes, groups: groups, paused: paused)
        retiringPeers = retiringPeers.intersection(Set(peers.map(\.id)))
        guard configuring == nil, desired != applied else { return }
        configuring = Task {
            while let next = desired, next != applied {
                do {
                    if let previous = applied, previous.seed != next.seed {
                        let _: MeshJSON = try await RustBridge.call("meshProtocolsStop", fields: ["deviceSeed": previous.seed])
                        offers = []
                        events = []
                        eventCursor = 0
                    }
                    if next.paused {
                        let _: MeshJSON = try await RustBridge.call("meshProtocolsStop", fields: ["deviceSeed": next.seed])
                        status = nil
                        offers = []
                        events = []
                        eventCursor = 0
                        applied = next
                        self.paused = true
                        problem = nil
                        continue
                    }
                    let _: BluefinMeshStatus = try await RustBridge.call("meshProtocolsStart", fields: ["deviceSeed": next.seed])
                    let routes: [[String: Any]] = try next.peers.map { peer in
                        let route = try next.routes.first(where: { $0.peer == peer }) ?? BluefinMeshRoute(peer: peer)
                        return ["peer": ["endpoint_id": peer.endpointID, "certificate_sha256": peer.certificateSHA256],
                                "relay_urls": route.relay_urls.filter { BluefinMeshRoute.approvedRelays.contains($0) },
                                "direct_addresses": route.direct_addresses]
                    }
                    status = try await RustBridge.call("meshProtocolsPeers", fields: ["deviceSeed": next.seed, "peers": routes])
                    for old in applied?.groups ?? [] where !next.groups.contains(where: { $0.topic == old.topic }) {
                        let _: BluefinMeshStatus = try await RustBridge.call("meshProtocolsLeave", fields: ["deviceSeed": next.seed, "topic": old.topic])
                    }
                    for group in next.groups {
                        status = try await RustBridge.call("meshProtocolsJoin", fields: ["deviceSeed": next.seed,
                            "topic": group.topic, "peerEndpoints": group.peers])
                    }
                    applied = next
                    self.paused = false
                    problem = nil
                    watchNetwork()
                    await refreshNearby(next)
                } catch { problem = error.localizedDescription; break }
            }
            configuring = nil
        }
    }

    private func ready() async throws -> Configuration {
        await configuring?.value
        guard let applied, applied == desired, !applied.paused, status?.running == true else {
            throw BluefinError.message(problem ?? (desired?.paused == true
                ? "Resume data and notifications before starting a transfer."
                : "Open Bluefin Connect to start this installation’s mesh."))
        }
        return applied
    }

    private func refreshNearby(_ configuration: Configuration) async {
        let announcement: BluefinPeerAnnouncement? = try? await RustBridge.call("meshProtocolsLanAdvertise",
            fields: ["deviceSeed": configuration.seed])
        guard desired == configuration, applied == configuration, !configuration.paused else { return }
        BluefinPeerNearby.shared.configure(announcement: announcement, peers: configuration.peers, enabled: true)
    }

    func refresh() async {
        guard !refreshing else { return }
        refreshing = true
        defer { refreshing = false }
        await configuring?.value
        if applied?.paused == true { return }
        do {
            let configuration = try await ready()
            let batch: BluefinMeshEvents = try await RustBridge.call("meshProtocolsEvents", fields: ["deviceSeed": configuration.seed, "after": eventCursor])
            let current: BluefinMeshStatus = try await RustBridge.call("meshProtocolsStatus", fields: ["deviceSeed": configuration.seed])
            guard desired == configuration else { return }
            status = current
            if batch.refresh_required { events = [] }
            events = Array((events + batch.events).suffix(16))
            eventCursor = batch.cursor
            let active = Set((status?.grants ?? []).map(\.id))
            offers.removeAll { !active.contains($0.id) }
            problem = nil
            await refreshNearby(configuration)
        } catch { problem = error.localizedDescription }
    }

    func reconnect() async {
        if let desired, applied != desired { configure(seed: desired.seed, peers: desired.peers, routes: desired.routes, groups: desired.groups, paused: desired.paused) }
        if desired?.paused == true { return }
        do {
            let configuration = try await ready()
            let current: BluefinMeshStatus = try await RustBridge.call("meshProtocolsNetworkChanged", fields: ["deviceSeed": configuration.seed])
            guard desired == configuration else { return }
            status = current
            problem = nil
            await refreshNearby(configuration)
        } catch { problem = error.localizedDescription }
    }

    private func watchNetwork() {
        if monitor == nil {
            let monitor = NWPathMonitor()
            monitor.pathUpdateHandler = { path in
                guard path.status == .satisfied else { return }
                Task { @MainActor in await BluefinMeshProtocols.shared.reconnect() }
            }
            monitor.start(queue: DispatchQueue(label: "bluefin.mesh.protocols.path"))
            self.monitor = monitor
        }
        if polling == nil {
            polling = Task {
                while !Task.isCancelled {
                    try? await Task.sleep(nanoseconds: 5_000_000_000)
                    if !Task.isCancelled { await refresh() }
                }
            }
        }
    }

    func share(_ data: Data, with peer: BluefinDevicePeer) async throws -> BluefinBlobShare {
        let configuration = try await ready()
        guard configuration.peers.contains(peer), !retiringPeers.contains(peer.id),
              data.count <= Int(status?.max_import_bytes ?? 0) else {
            throw BluefinError.message("Choose a linked recipient and data within this installation’s transfer limit.")
        }
        struct Imported: Decodable, Sendable { let hash: String }
        let imported: Imported = try await RustBridge.call("meshProtocolsImport", fields: ["deviceSeed": configuration.seed, "data": data.base64EncodedString()])
        try Task.checkCancellation()
        guard desired == configuration, !retiringPeers.contains(peer.id) else { throw CancellationError() }
        let share: BluefinBlobShare = try await RustBridge.call("meshProtocolsGrant", fields: ["deviceSeed": configuration.seed,
            "peerEndpoint": peer.id, "hash": imported.hash,
            "expiresMs": UInt64(Date().timeIntervalSince1970 * 1000) + 600_000,
            "transferBudgetBytes": max(data.count * 4, 1)])
        if Task.isCancelled || desired != configuration || retiringPeers.contains(peer.id) {
            let _: MeshJSON = try await RustBridge.call("meshProtocolsRevoke", fields: ["deviceSeed": configuration.seed, "grantId": share.id])
            throw CancellationError()
        }
        offers.append(share)
        await refresh()
        return share
    }

    func revoke(_ grant: String) async throws {
        guard retiringGrants.insert(grant).inserted else { return }
        defer { retiringGrants.remove(grant) }
        let configuration = try await ready()
        let _: MeshJSON = try await RustBridge.call("meshProtocolsRevoke", fields: ["deviceSeed": configuration.seed, "grantId": grant])
        offers.removeAll { $0.id == grant }
        await refresh()
    }

    func revokePeer(_ peer: BluefinDevicePeer) async throws {
        retiringPeers.insert(peer.id)
        await configuring?.value
        guard let configuration = applied, !configuration.paused, status?.running == true else { return }
        status = try await RustBridge.call("meshProtocolsRevokePeer", fields: ["deviceSeed": configuration.seed, "peerEndpoint": peer.id])
        let active = Set((status?.grants ?? []).map(\.id))
        offers.removeAll { !active.contains($0.id) }
    }

    func receive(_ code: String) async throws -> Data {
        let configuration = try await ready()
        let share = try BluefinBlobShare.decode(code)
        let issuer = BluefinDevicePeer(endpointID: share.address.endpoint_id, certificateSHA256: share.address.server_certificate_sha256)
        guard configuration.peers.contains(issuer), !retiringPeers.contains(issuer.id),
              share.size <= (status?.max_blob_bytes ?? 0) else {
            throw BluefinError.message("This code needs its original linked device and a supported data size.")
        }
        let fields = try JSONSerialization.jsonObject(with: JSONEncoder().encode(share))
        struct Range: Decodable, Sendable { let data: Data; let bytes: UInt64; let offset: UInt64; let size: UInt64; let verified: Bool }
        var result = Data()
        var delivered = false
        defer { if !delivered { result.resetBytes(in: result.startIndex..<result.endIndex) } }
        repeat {
            try Task.checkCancellation()
            let range: Range = try await RustBridge.call("meshProtocolsFetch", fields: ["deviceSeed": configuration.seed,
                "share": fields, "offset": result.count])
            guard range.verified, range.bytes == UInt64(range.data.count), range.offset == UInt64(result.count),
                  range.size == share.size, range.bytes <= (status?.range_bytes ?? 16_384),
                  UInt64(result.count) + range.bytes <= share.size,
                  share.size == 0 || range.bytes > 0,
                  desired == configuration, !retiringPeers.contains(issuer.id) else {
                throw BluefinError.message("The transfer changed or its device was removed.")
            }
            result.append(range.data)
        } while UInt64(result.count) < share.size
        await refresh()
        try Task.checkCancellation()
        guard desired == configuration, !retiringPeers.contains(issuer.id) else { throw CancellationError() }
        delivered = true
        return result
    }

    func notify(_ group: BluefinMeshGroup) async throws {
        let configuration = try await ready()
        guard configuration.groups.contains(group) else { throw BluefinError.message("This notification group has changed.") }
        let _: MeshJSON = try await RustBridge.call("meshProtocolsNotify", fields: ["deviceSeed": configuration.seed,
            "topic": group.topic, "notice": ["generation": UInt64(Date().timeIntervalSince1970 * 1000), "change": "connections"]])
    }
}

struct BluefinMeshProtocolsView: View {
    @ObservedObject private var links = BluefinDeviceLinks.shared
    @ObservedObject private var mesh = BluefinMeshProtocols.shared
    @State private var groupName = "My devices"
    @State private var groupCode = ""
    @State private var groupPeers: Set<String> = []
    @State private var recipient = ""
    @State private var note = ""
    @State private var incoming = ""
    @State private var received: Data?
    @State private var working = false
    @State private var message: String?
    @State private var filePicker = false
    @State private var operationTask: Task<Void, Never>?
    #if !os(tvOS)
    @State private var exporting = false
    @State private var exportedFile: ReceivedFile?
    #endif
    private var maximumBytes: Int { Int(mesh.status?.max_import_bytes ?? 32_768) }

    var body: some View {
        BluefinForm {
            Section("Mesh connections") {
                Text(mesh.paused ? "Data transfers and group notifications are paused."
                     : mesh.status?.running == true ? "This installation can send and receive independently."
                     : "Starting this installation’s services…")
                ForEach(mesh.status?.peers ?? []) { peer in
                    VStack(alignment: .leading) {
                        Text("Bluefin · \(peer.id.prefix(8).uppercased())")
                        Text(peer.label).foregroundStyle(.secondary)
                        if peer.last_error != nil { Text("The saved connection is retained. Retry when the peer is reachable.").font(.footnote) }
                    }
                }
                Button("Reconnect saved devices") { perform { await mesh.reconnect() } }
                    .disabled(working || links.meshPaused)
                Button(links.meshPaused ? "Resume data and notifications" : "Pause data and notifications") {
                    perform { try links.setMeshPaused(!links.meshPaused); await mesh.refresh() }
                }.disabled(working)
                Text("Pausing stops current data grants and clears temporary transfer data. Saved devices and group choices are retained.")
                    .font(.footnote)
                if let owned = mesh.status?.owned_blobs, let cached = mesh.status?.cache_blobs {
                    Text("\(owned) imported items · \(cached) received items in temporary storage").font(.footnote)
                }
                if let problem = mesh.problem { Text(problem).font(.footnote) }
            }
            Section("Notification groups") {
                Text("Choose which linked devices exchange library and sharing change notices. Each file still requires its own sharing permission.")
                    .font(.footnote)
                ForEach(links.meshGroups) { group in
                    VStack(alignment: .leading, spacing: 8) {
                        Text(group.name).font(.headline)
                        Text("\(group.peers.count) linked devices")
                        codeView(group.code)
                        HStack {
                            Button("Check group") { perform { try await mesh.notify(group) } }.disabled(links.meshPaused)
                            Button("Leave group") { perform { try links.leaveMeshGroup(group) } }
                        }.disabled(working)
                    }
                }
                TextField("Group name", text: $groupName)
                TextField("Group code, or leave blank to create one", text: $groupCode)
                    .autocorrectionDisabled()
                ForEach(links.peers) { peer in
                    Toggle("Bluefin · \(peer.id.prefix(8).uppercased())", isOn: Binding(
                        get: { groupPeers.contains(peer.id) },
                        set: { if $0 { groupPeers.insert(peer.id) } else { groupPeers.remove(peer.id) } }
                    ))
                }
                Button(groupCode.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "Create notification group" : "Join or update group") {
                    perform {
                        try links.saveMeshGroup(name: groupName, code: groupCode, recipients: groupPeers)
                        groupCode = ""
                        groupPeers = []
                    }
                }.disabled(working || groupPeers.isEmpty || links.busy)
                if !mesh.events.isEmpty {
                    Text("Recent group activity").font(.headline)
                    ForEach(mesh.events.reversed()) { event in Text(event.label).font(.footnote) }
                    Text("Notices refresh current connection and sharing state. They do not grant access to a file.")
                        .font(.footnote)
                }
            }
            Section("Share data") {
                Text("Send a note or a small file to one linked device. The recipient verifies every chunk. This transfer allows up to \(maximumBytes / 1024) KiB; use Shared Songs for larger audio files.")
                    .font(.footnote)
                Picker("Recipient", selection: $recipient) {
                    Text("Choose a device").tag("")
                    ForEach(links.peers) { peer in Text("Bluefin · \(peer.id.prefix(8).uppercased())").tag(peer.id) }
                }
                TextField("Note to share", text: $note)
                Button("Share note") { perform { try await shareData(Data(note.utf8)) } }
                    .disabled(working || links.meshPaused || recipient.isEmpty || note.utf8.count > maximumBytes || note.isEmpty)
                #if !os(tvOS)
                Button("Choose a small file") { filePicker = true }.disabled(working || links.meshPaused || recipient.isEmpty)
                #endif
                ForEach(mesh.status?.grants ?? []) { grant in
                    VStack(alignment: .leading, spacing: 8) {
                        Text("\(grant.size) bytes → Bluefin \(grant.peer.id.prefix(8).uppercased())")
                        Text("Expires \(Date(timeIntervalSince1970: Double(grant.expires_ms) / 1000).formatted(date: .omitted, time: .shortened))")
                            .font(.footnote).foregroundStyle(.secondary)
                        if let offer = mesh.offers.first(where: { $0.id == grant.id }), let code = try? offer.code() { codeView(code) }
                        Button("Stop this share") { perform { try await mesh.revoke(grant.id) } }.disabled(working)
                    }
                }
            }
            Section("Receive shared data") {
                Text("Receive verified data up to \(Int(mesh.status?.max_blob_bytes ?? 4_194_304) / 1024 / 1024) MiB from a linked device.").font(.footnote)
                TextField("Bluefin data sharing code", text: $incoming).autocorrectionDisabled()
                Button("Receive or resume") {
                    perform {
                        received = try await mesh.receive(incoming)
                        message = "Received and verified \(received?.count ?? 0) bytes."
                    }
                }.disabled(working || links.meshPaused || incoming.isEmpty)
                if let received {
                    if let text = String(data: received, encoding: .utf8) { Text(text) }
                    else { Text("Verified binary data: \(received.count) bytes.") }
                    #if !os(tvOS)
                    Button("Export received data") {
                        exportedFile = ReceivedFile(data: received)
                        exporting = true
                    }
                    #endif
                    Button("Clear received preview") { self.received = nil }
                }
                Text("Received data stays separate from files you own and choose to share.").font(.footnote)
            }
            if let message { Section { Text(message) } }
            if working {
                ProgressView("Updating mesh…")
                Button("Cancel current operation") { operationTask?.cancel() }
            }
        }
        .navigationTitle("Mesh and sharing")
        .task { await links.startMesh(); await mesh.refresh() }
        .onChange(of: links.peers) { peers in groupPeers.formIntersection(Set(peers.map(\.id))) }
        .onChange(of: links.meshPaused) { paused in if paused { received = nil } }
        .onDisappear { operationTask?.cancel() }
        #if !os(tvOS)
        .fileImporter(isPresented: $filePicker, allowedContentTypes: [.data], allowsMultipleSelection: false) { result in
            perform {
                guard let url = try result.get().first, url.isFileURL else { return }
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                let file = try FileHandle(forReadingFrom: url)
                defer { try? file.close() }
                let bytes = try file.read(upToCount: maximumBytes + 1) ?? Data()
                guard bytes.count <= maximumBytes else { throw BluefinError.message("Choose a file no larger than \(maximumBytes / 1024) KiB.") }
                try await shareData(bytes)
            }
        }
        .fileExporter(isPresented: $exporting, document: exportedFile, contentType: .data,
                      defaultFilename: "Bluefin received data") { result in
            if case .failure(let error) = result { message = error.localizedDescription }
            exportedFile = nil
        }
        #endif
    }

    @ViewBuilder private func codeView(_ code: String) -> some View {
        Text(code).font(.system(.caption, design: .monospaced))
        #if !os(tvOS)
        if #available(iOS 16.0, macOS 13.0, *) { ShareLink("Share code", item: code) }
        #endif
    }

    private func shareData(_ bytes: Data) async throws {
        guard let peer = links.peers.first(where: { $0.id == recipient }) else { throw BluefinError.message("Choose a currently linked recipient.") }
        _ = try await mesh.share(bytes, with: peer)
        message = "Share the data code with the selected recipient. It expires in ten minutes."
    }

    private func perform(_ operation: @escaping @MainActor () async throws -> Void) {
        guard !working else { return }
        working = true
        message = nil
        operationTask = Task {
            defer { working = false; operationTask = nil }
            do { try await operation() }
            catch is CancellationError {}
            catch { message = error.localizedDescription }
        }
    }

    #if !os(tvOS)
    private struct ReceivedFile: FileDocument {
        static var readableContentTypes: [UTType] { [.data] }
        let data: Data
        init(data: Data) { self.data = data }
        init(configuration: ReadConfiguration) throws {
            guard let data = configuration.file.regularFileContents else { throw CocoaError(.fileReadCorruptFile) }
            self.data = data
        }
        func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
            FileWrapper(regularFileWithContents: data)
        }
    }
    #endif
}
