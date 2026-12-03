import Foundation
import Combine

struct BluefinPeerAnnouncement: Decodable, Sendable, Equatable {
    struct Entry: Decodable, Sendable, Equatable {
        let key: String
        let value: [UInt8]
        init(from decoder: Decoder) throws {
            var values = try decoder.unkeyedContainer()
            key = try values.decode(String.self)
            value = try values.decode([UInt8].self)
            guard values.isAtEnd else { throw BluefinError.message("Invalid nearby metadata.") }
        }
    }
    let name: String
    let port: UInt16
    let serviceType: String
    let txt: [Entry]
    func attributes() throws -> [String: Data] {
        guard serviceType == "_bluefin-mesh._udp.", port > 0, name.utf8.count <= 96, txt.count == 5,
              Set(txt.map(\.key)) == Set(["v", "alpn", "eid", "pin", "name"]),
              txt.allSatisfy({ $0.key.utf8.count + $0.value.count <= 255 }) else {
            throw BluefinError.message("Invalid nearby metadata.")
        }
        let values = Dictionary(uniqueKeysWithValues: txt.map { ($0.key, Data($0.value)) })
        guard values["alpn"] == Data("bluefin/gossip/1".utf8), values["v"] == Data("1".utf8),
              values["name"] == Data(name.utf8) else { throw BluefinError.message("Invalid nearby service.") }
        return values
    }
}

/// App-owned Bonjour resources publish only public identity metadata. Each
/// candidate must prove the saved endpoint and PQ certificate on its direct path.
@MainActor final class BluefinPeerNearby: NSObject, NetServiceBrowserDelegate, NetServiceDelegate {
    static let shared = BluefinPeerNearby()
    private struct Candidate {
        let peer: BluefinDevicePeer
        let fields: [String: Any]
        let fingerprint: Data
    }
    private var foreground = false
    private var enabled = false
    private var peers: [BluefinDevicePeer] = []
    private var announcement: BluefinPeerAnnouncement?
    private var published: BluefinPeerAnnouncement?
    private var publisher: NetService?
    private var browser: NetServiceBrowser?
    private var services: [String: NetService] = [:]
    private var pending: [String: Candidate] = [:]
    private var queue: [String] = []
    private var tasks: [String: Task<Void, Never>] = [:]
    private var observed: [String: (Data, TimeInterval)] = [:]
    private var polling: Task<Void, Never>?
    private var generation = UUID()

    func setForeground(_ value: Bool) { foreground = value; update() }
    func configure(announcement: BluefinPeerAnnouncement?, peers: [BluefinDevicePeer], enabled: Bool) {
        self.announcement = announcement; self.peers = peers; self.enabled = enabled
        update()
    }
    private func update() {
        guard foreground && enabled else { stop(); return }
        if publisher == nil || published != announcement {
            publisher?.stop(); publisher?.delegate = nil; publisher = nil; published = nil
            if let announcement, let attributes = try? announcement.attributes() {
                let service = NetService(domain: "local.", type: announcement.serviceType,
                    name: announcement.name, port: Int32(announcement.port))
                service.includesPeerToPeer = false; service.delegate = self
                if service.setTXTRecord(NetService.data(fromTXTRecord: attributes)) {
                    publisher = service; published = announcement; service.publish()
                }
            }
        }
        if browser == nil {
            let value = NetServiceBrowser(); value.delegate = self; value.includesPeerToPeer = false
            browser = value; value.searchForServices(ofType: "_bluefin-mesh._udp.", inDomain: "local.")
        }
        if polling == nil {
            polling = Task {
                while !Task.isCancelled {
                    try? await Task.sleep(nanoseconds: 20_000_000_000)
                    guard !Task.isCancelled, foreground, enabled else { return }
                    for service in services.values { service.resolve(withTimeout: 6) }
                }
            }
        }
        for key in queue where pending[key].map({ !peers.contains($0.peer) }) == true { pending[key] = nil }
        queue.removeAll { pending[$0] == nil }
        pump()
    }
    private func stop() {
        generation = UUID()
        polling?.cancel(); polling = nil
        publisher?.stop(); publisher?.delegate = nil; publisher = nil; published = nil
        browser?.stop(); browser?.delegate = nil; browser = nil
        for service in services.values { service.stopMonitoring(); service.stop(); service.delegate = nil }
        services.removeAll(); pending.removeAll(); queue.removeAll(); observed.removeAll()
        for task in tasks.values { task.cancel() }; tasks.removeAll()
    }
    private func key(_ service: NetService) -> String { service.domain + "/" + service.type + "/" + service.name }
    func netServiceBrowser(_ browser: NetServiceBrowser, didFind service: NetService, moreComing: Bool) {
        guard self.browser === browser, services.count < 64 else { return }
        let key = key(service); guard services[key] == nil else { return }
        services[key] = service; service.delegate = self; service.includesPeerToPeer = false
        service.resolve(withTimeout: 6); service.startMonitoring()
    }
    func netServiceBrowser(_ browser: NetServiceBrowser, didRemove service: NetService, moreComing: Bool) {
        guard self.browser === browser else { return }
        let key = key(service)
        if let old = services.removeValue(forKey: key) { old.stopMonitoring(); old.stop(); old.delegate = nil }
        pending[key] = nil; queue.removeAll { $0 == key }; observed[key] = nil
        tasks.removeValue(forKey: key)?.cancel()
    }
    func netServiceBrowser(_ browser: NetServiceBrowser, didNotSearch errorDict: [String: NSNumber]) {
        guard self.browser === browser else { return }
        browser.stop(); browser.delegate = nil; self.browser = nil
    }
    func netService(_ sender: NetService, didNotPublish errorDict: [String: NSNumber]) {
        guard publisher === sender else { return }
        sender.stop(); sender.delegate = nil; publisher = nil; published = nil
    }
    func netService(_ sender: NetService, didUpdateTXTRecord data: Data) {
        guard services[key(sender)] === sender else { return }
        sender.resolve(withTimeout: 6)
    }
    func netServiceDidResolveAddress(_ sender: NetService) {
        let key = key(sender)
        guard foreground, enabled, services[key] === sender, let txt = sender.txtRecordData(), txt.count <= 1024 else { return }
        let values = NetService.dictionary(fromTXTRecord: txt)
        guard Set(values.keys) == Set(["v", "alpn", "eid", "pin", "name"]),
              values.allSatisfy({ $0.key.utf8.count + $0.value.count <= 255 }),
              values["v"] == Data("1".utf8), values["alpn"] == Data("bluefin/gossip/1".utf8),
              let endpoint = values["eid"].flatMap({ String(data: $0, encoding: .utf8) }),
              let pin = values["pin"].flatMap({ String(data: $0, encoding: .utf8) }),
              let peer = peers.first(where: { $0.id == endpoint && BluefinBlobShare.hex($0.certificateSHA256) == pin }) else { return }
        let addresses = sender.addresses ?? []
        guard !addresses.isEmpty, addresses.count <= 32, addresses.allSatisfy({ $0.count <= 128 }) else { return }
        let fields: [String: Any] = ["txt": values.sorted(by: { $0.key < $1.key }).map { [$0.key, Array($0.value)] as [Any] },
            "addresses": addresses.map { Array($0) }]
        guard let fingerprint = try? JSONSerialization.data(withJSONObject: fields, options: [.sortedKeys]) else { return }
        if let previous = observed[key], previous.0 == fingerprint, ProcessInfo.processInfo.systemUptime - previous.1 < 60 { return }
        pending[key] = Candidate(peer: peer, fields: fields, fingerprint: fingerprint)
        if !queue.contains(key) { queue.append(key) }
        pump()
    }
    private func pump() {
        guard foreground, enabled else { return }
        while tasks.count < 2, let index = queue.firstIndex(where: { tasks[$0] == nil }) {
            let key = queue.remove(at: index)
            guard let candidate = pending.removeValue(forKey: key), peers.contains(candidate.peer) else { continue }
            let epoch = generation
            observed[key] = (candidate.fingerprint, ProcessInfo.processInfo.systemUptime)
            tasks[key] = Task {
                defer { if generation == epoch { tasks[key] = nil; pump() } }
                do {
                    try await BluefinDeviceLinks.shared.refreshNearbyRoute(peer: candidate.peer, fields: candidate.fields)
                    try Task.checkCancellation()
                } catch { /* Discovery input cannot create a user-visible authorization error. */ }
            }
        }
    }
}

struct MeshNearbyServer: Decodable, Identifiable, Sendable {
    let name: String
    let endpointId: String
    let txt: MeshJSON
    let addresses: MeshJSON
    let trusted: Bool
    var id: String { endpointId }
    var refreshFields: [String: Any] {
        ["txt": txt.foundation, "addresses": addresses.foundation]
    }
}

/// Bonjour supplies route hints. The Rust matcher requires the saved endpoint,
/// service and certificate pin before a sighting can update a paired connection.
@MainActor final class MeshNearbyBrowser: NSObject, ObservableObject, NetServiceBrowserDelegate, NetServiceDelegate {
    @Published private(set) var servers: [MeshNearbyServer] = []
    @Published private(set) var problem: String?
    @Published private(set) var revision = UUID()
    private var browser: NetServiceBrowser?
    private var services: [String: NetService] = [:]
    private var decoded: [String: MeshNearbyServer] = [:]
    private var tasks: [String: Task<Void, Never>] = [:]
    private var generation = UUID()

    private var foreground = true
    private var paired = false
    private var pairingViews = Set<UUID>()

    func updateContext(foreground: Bool, paired: Bool) {
        self.foreground = foreground
        self.paired = paired
        updateBrowsing()
    }

    func setPairingVisible(_ visible: Bool, id: UUID) {
        if visible { pairingViews.insert(id) } else { pairingViews.remove(id) }
        updateBrowsing()
    }

    private func updateBrowsing() {
        if foreground && (paired || !pairingViews.isEmpty) { start() }
        else if browser != nil { stop() }
    }

    private func start() {
        guard browser == nil else { return }
        generation = UUID(); problem = nil
        let browser = NetServiceBrowser()
        browser.delegate = self
        browser.includesPeerToPeer = false
        self.browser = browser
        browser.searchForServices(ofType: "_bluefin-mesh._udp.", inDomain: "local.")
    }
    private func stop() {
        generation = UUID()
        browser?.stop(); browser?.delegate = nil; browser = nil
        for service in services.values { service.stop(); service.delegate = nil }
        services.removeAll()
        for task in tasks.values { task.cancel() }
        tasks.removeAll(); decoded.removeAll(); servers = []
    }
    private func key(_ service: NetService) -> String {
        service.domain + "/" + service.type + "/" + service.name
    }
    func netServiceBrowser(_ browser: NetServiceBrowser, didFind service: NetService, moreComing: Bool) {
        guard self.browser === browser, services.count < 32 else { return }
        let key = key(service)
        guard services[key] == nil else { return }
        services[key] = service
        service.includesPeerToPeer = false
        service.delegate = self
        service.resolve(withTimeout: 6)
    }
    func netServiceBrowser(_ browser: NetServiceBrowser, didRemove service: NetService, moreComing: Bool) {
        let key = key(service)
        services.removeValue(forKey: key)?.stop()
        tasks.removeValue(forKey: key)?.cancel()
        decoded.removeValue(forKey: key)
        publish()
    }
    func netServiceBrowser(_ browser: NetServiceBrowser, didNotSearch errorDict: [String: NSNumber]) {
        guard self.browser === browser else { return }
        problem = "Nearby discovery is unavailable. Check local network permission, or use an invitation."
    }
    func netServiceDidResolveAddress(_ sender: NetService) {
        let key = key(sender)
        guard services[key] === sender, let txt = sender.txtRecordData(), txt.count <= 4096 else { return }
        let values = NetService.dictionary(fromTXTRecord: txt)
        guard values.count <= 16, values.allSatisfy({ $0.key.utf8.count <= 64 && $0.value.count <= 1024 }) else { return }
        let addresses = sender.addresses ?? []
        guard addresses.count <= 32, addresses.allSatisfy({ $0.count <= 128 }) else { return }
        let fields: [String: Any] = [
            "txt": values.sorted(by: { $0.key < $1.key }).map { [$0.key, Array($0.value)] as [Any] },
            "addresses": addresses.map { Array($0) }]
        let epoch = generation
        tasks[key]?.cancel()
        tasks[key] = Task {
            defer { if generation == epoch { tasks[key] = nil } }
            do {
                let server: MeshNearbyServer = try await RustBridge.call("meshLanDecode", fields: fields)
                try Task.checkCancellation()
                guard generation == epoch, services[key] === sender else { return }
                decoded[key] = server
                publish()
            } catch { /* An untrusted or malformed advertisement is not an app error. */ }
        }
    }
    func netService(_ sender: NetService, didNotResolve errorDict: [String: NSNumber]) {
        let key = key(sender)
        tasks.removeValue(forKey: key)?.cancel()
        decoded.removeValue(forKey: key)
        publish()
    }
    private func publish() {
        revision = UUID()
        // Conflicting advertisements for an endpoint cannot choose a route.
        let groups = Dictionary(grouping: decoded.values, by: \.endpointId)
        servers = groups.values.compactMap { values in
            guard let first = values.first,
                  values.allSatisfy({ $0.txt == first.txt && $0.addresses == first.addresses }) else { return nil }
            return first
        }.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    func refresh(_ session: AccountSession?) async {
        guard let session, let reference = session.meshSessionId else { return }
        let epoch = generation
        for observation in servers {
            do {
                var saved = try MeshSessionVault.load(reference: reference)
                var fields = observation.refreshFields
                fields["serverAddress"] = saved.serverAddress.foundation
                let address: MeshJSON = try await RustBridge.call("meshLanRefresh", fields: fields)
                try Task.checkCancellation()
                guard epoch == generation,
                      try SessionVault.loadChecked()?.meshSessionId == reference else { return }
                // Never overwrite a newer route update or a logout.
                let current = try MeshSessionVault.load(reference: reference)
                guard current.serverAddress == saved.serverAddress else { continue }
                saved.serverAddress = address
                try MeshSessionVault.save(saved)
                return
            } catch { continue }
        }
    }
}
