import Foundation
import SwiftUI
import CryptoKit

struct OfflineRecord: Decodable, Identifiable {
    var itemId: String
    var state: String
    var bytes: UInt64
    var totalBytes: UInt64?
    var localUrl: String?
    var item: MediaItem?
    var error: String?
    var id: String { itemId }
    var progress: Double? {
        guard let totalBytes, totalBytes > 0 else { return nil }
        return min(1, Double(bytes) / Double(totalBytes))
    }
}

private struct OfflinePage: Decodable { var Items: [OfflineRecord] }

@MainActor final class OfflineLibrary: ObservableObject {
    @Published private(set) var records: [OfflineRecord] = []
    @Published private(set) var loading = false
    @Published var failure: String?
    private var account: String?
    private var monitor: Task<Void, Never>?
    private var monitorID: UUID?
    private var generation = UUID()
    private var connectionContext: UUID?
    private var transport: AccountSession?
    private let readDownloads: (AccountSession) async throws -> [OfflineRecord]

    init(readDownloads: ((AccountSession) async throws -> [OfflineRecord])? = nil) {
        self.readDownloads = readDownloads ?? { session in
            let page: OfflinePage = try await RustBridge.call("downloads", session: session,
                fields: ["cacheRoot": try OfflineLibrary.root().path])
            return page.Items
        }
    }

    static func identity(_ session: AccountSession) -> String {
        let material: String
        if let reference = session.meshSessionId {
            if let identity = session.meshServerIdentity, MeshServerIdentity.valid(identity) {
                material = "bluefin-mesh-account-v2\u{0}" + identity + "\u{0}" + session.userId
            } else {
                // Preserve old files without treating a shared RP as a NAS identity.
                material = "bluefin-mesh-unbound-v1\u{0}" + session.server + "\u{0}" +
                    session.userId + "\u{0}" + reference + "\u{0}" + session.deviceId
            }
        } else { material = session.server + "\u{0}" + session.userId }
        return SHA256.hash(data: Data(material.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    private static func root() throws -> URL {
        #if os(tvOS)
        let directory: FileManager.SearchPathDirectory = .cachesDirectory
        #else
        let directory: FileManager.SearchPathDirectory = .applicationSupportDirectory
        #endif
        guard let base = FileManager.default.urls(for: directory, in: .userDomainMask).first else {
            throw BluefinError.message("Local storage is unavailable.")
        }
        let folder = base.appendingPathComponent("Bluefin/Downloads", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        #if os(iOS)
        try FileManager.default.setAttributes([.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication], ofItemAtPath: folder.path)
        #endif
        var protected = folder
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try protected.setResourceValues(values)
        return folder.resolvingSymlinksInPath()
    }

    private func stopMonitoring() {
        monitorID = nil
        monitor?.cancel(); monitor = nil
    }

    private func isConnected(_ session: AccountSession) -> Bool {
        guard let transport else { return false }
        return account == Self.identity(session) && transport.deviceId == session.deviceId &&
            transport.meshSessionId == session.meshSessionId && transport.token == session.token &&
            transport.allowHttp == session.allowHttp
    }

    func disconnect() {
        generation = UUID()
        stopMonitoring()
        account = nil; connectionContext = nil; transport = nil
        records = []; failure = nil; loading = false
    }

    func connect(_ session: AccountSession?, context: UUID) async {
        guard !Task.isCancelled else { return }
        guard let session else { disconnect(); return }
        // The cache key survives a route change; its observers and credentials do not.
        if connectionContext != context || !isConnected(session) {
            generation = UUID()
            stopMonitoring()
            account = Self.identity(session)
            connectionContext = context
            transport = session
            records = []; failure = nil; loading = false
            // The connection owns observation even if the initiating view disappears
            // before its first native read completes.
            startMonitoring(session)
        }
        await refresh(session)
    }

    private func startMonitoring(_ session: AccountSession) {
        guard monitor == nil else { return }
        let current = generation
        let observer = UUID()
        monitorID = observer
        // Rust retains and joins the native writer. This task only observes it,
        // including a download already running when the account route changes.
        monitor = Task { [weak self] in
            defer {
                if let self, self.monitorID == observer {
                    self.monitorID = nil; self.monitor = nil
                }
            }
            while !Task.isCancelled {
                do { try await Task.sleep(nanoseconds: 1_000_000_000) } catch { return }
                guard let self, self.generation == current, self.monitorID == observer,
                      self.isConnected(session) else { return }
                // A refresh started before downloadStart may still be in flight.
                // Wait for our own current read before deciding the writer is done.
                if self.loading { continue }
                await self.refresh(session)
                guard self.generation == current, self.monitorID == observer,
                      self.isConnected(session) else { return }
                if self.failure == nil, !self.records.contains(where: { $0.state == "downloading" }) { return }
            }
        }
    }

    func refresh(_ session: AccountSession) async {
        guard isConnected(session), !loading, !Task.isCancelled else { return }
        let current = generation
        loading = true
        defer { if generation == current { loading = false } }
        do {
            let items = try await readDownloads(session)
            try Task.checkCancellation()
            guard generation == current, isConnected(session) else { return }
            records = items
            failure = nil
            if records.contains(where: { $0.state == "downloading" }) { startMonitoring(session) }
        } catch is CancellationError {} catch { if generation == current { failure = error.localizedDescription } }
    }

    func download(_ item: MediaItem, session: AccountSession) async {
        guard isConnected(session), !Task.isCancelled else { return }
        guard item.Type == "Audio" else { failure = "Only music can be downloaded here."; return }
        let current = generation
        do {
            let started: OfflineRecord = try await RustBridge.call("downloadStart", session: session, fields: ["cacheRoot": try Self.root().path, "itemId": item.Id])
            guard generation == current, isConnected(session) else { return }
            if started.state == "downloading" { startMonitoring(session) }
            await refresh(session)
            guard generation == current, isConnected(session) else { return }
            startMonitoring(session)
        } catch { if generation == current { failure = error.localizedDescription } }
    }

    func remove(_ record: OfflineRecord, session: AccountSession) async {
        guard isConnected(session), !Task.isCancelled else { return }
        let current = generation
        do {
            let _: EmptyValue = try await RustBridge.call("downloadRemove", session: session, fields: ["cacheRoot": try Self.root().path, "itemId": record.itemId])
            if generation == current { await refresh(session) }
        } catch { if generation == current { failure = error.localizedDescription } }
    }

    func cancel(_ record: OfflineRecord, session: AccountSession) async {
        guard isConnected(session), !Task.isCancelled else { return }
        let current = generation
        do {
            let _: EmptyValue = try await RustBridge.call("downloadCancel", session: session, fields: ["cacheRoot": try Self.root().path, "itemId": record.itemId])
            if generation == current { await refresh(session) }
        } catch { if generation == current { failure = error.localizedDescription } }
    }

    func localURL(for item: MediaItem, session: AccountSession) -> URL? {
        guard account == Self.identity(session),
              let record = records.first(where: { $0.itemId == item.Id && $0.state == "completed" }),
              let value = record.localUrl, let url = URL(string: value), url.isFileURL,
              let base = try? Self.root().resolvingSymlinksInPath(),
              url.resolvingSymlinksInPath().path.hasPrefix(base.path + "/") else { return nil }
        return url
    }
}

private struct DownloadStatusDetails: Identifiable, Equatable {
    let id = UUID()
    let status: LocalAssistanceDownloadStatus
    let progressPercent: UInt8?
    let context: UUID
}

struct DownloadsView: View {
    @EnvironmentObject private var store: LibraryStore
    @ObservedObject var offline: OfflineLibrary
    @State private var statusDetails: DownloadStatusDetails?
    var body: some View {
        Group {
            if offline.records.isEmpty && !offline.loading {
                EmptyLibrary(title: "Your library, wherever you go", message: "Download songs from an album or track menu to listen without a connection.", symbol: "arrow.down.circle")
            } else {
                List {
                    Section {
                        ForEach(offline.records) { record in
                            HStack(spacing: 14) {
                                if let item = record.item {
                                    Button { Task { await store.playMusic([item]) } } label: { MusicRow(item: item) }
                                        .buttonStyle(.plain).disabled(record.state != "completed")
                                } else { Label("Music download", systemImage: "music.note") }
                                Spacer(minLength: 8)
                                VStack(alignment: .trailing, spacing: 5) {
                                    if record.state == "downloading" {
                                        if let progress = record.progress { ProgressView(value: progress).frame(width: 64) }
                                        else { ProgressView() }
                                        Text(ByteCountFormatter.string(fromByteCount: Int64(clamping: record.bytes), countStyle: .file)).font(.caption).foregroundStyle(.secondary)
                                    } else {
                                        Image(systemName: record.state == "completed" ? "checkmark.circle.fill" : "exclamationmark.circle").foregroundColor(record.state == "completed" ? .accentColor : .secondary)
                                    }
                                }
                                #if os(tvOS)
                                downloadAction(record)
                                #else
                                Menu {
                                    downloadAction(record)
                                    if let status = LocalAssistanceDownloadStatus(rawValue: record.state) {
                                        Button("Download status") {
                                            let percent = status == .downloading ? record.progress.map { UInt8(($0 * 100).rounded(.down)) } : nil
                                            statusDetails = DownloadStatusDetails(status: status, progressPercent: percent, context: store.accountContext)
                                        }
                                    }
                                } label: { Image(systemName: "ellipsis").frame(minWidth: 44, minHeight: 44) }
                                    .accessibilityLabel("Download options")
                                #endif
                            }
                            if let error = record.error { Text(error).font(.footnote).foregroundStyle(.secondary) }
                        }
                    } footer: {
                        #if os(tvOS)
                        Text("Apple TV stores music in its cache. tvOS can remove cached files when it needs space.")
                        #else
                        Text("Downloads stay on this device and are excluded from backups. You can remove them at any time.")
                        #endif
                    }
                }
            }
        }.navigationTitle("Downloads")
        .bluefinRefresh { if let session = store.session { await offline.refresh(session) } }
        .sheet(item: $statusDetails) { details in
            if details.context == store.accountContext {
                VStack(alignment: .leading, spacing: 14) {
                    Text(details.status.title).font(.title2.bold())
                    if let percent = details.progressPercent {
                        Text("\(percent)% received when opened")
                    }
                    LocalAssistanceExplanation(observation: details, context: details.context, actionTitle: "Explain download status") { snapshot in
                        LocalAssistanceInput.download(status: snapshot.status, progressPercent: snapshot.progressPercent)
                    }
                    Button("Done") { statusDetails = nil }
                }.padding(24)
            }
        }
        .onChange(of: store.accountContext) { _ in statusDetails = nil }
        .alert("Downloads", isPresented: Binding(get: { offline.failure != nil }, set: { if !$0 { offline.failure = nil } })) {
            Button("OK") { offline.failure = nil }
        } message: { Text(offline.failure ?? "") }
    }
    private func downloadAction(_ record: OfflineRecord) -> some View {
        Button(record.state == "downloading" ? "Cancel download" : "Remove download") {
            guard let session = store.session else { return }
            Task {
                if record.state == "downloading" { await offline.cancel(record, session: session) }
                else { await offline.remove(record, session: session) }
            }
        }
    }
}
