import SwiftUI
import UniformTypeIdentifiers
#if canImport(UIKit)
import UIKit
#endif

struct MeshIssuedInvite: Decodable, Sendable {
    let code: String
    let link: String
    let expiresAtUnixMs: UInt64
    let intent: String
    let singleUse: Bool
    let handle: String

    var expiration: Date {
        Date(timeIntervalSince1970: Double(expiresAtUnixMs) / 1000)
    }
}
private struct MeshInviteState: Decodable, Sendable {
    let state: String
    let expiresAtUnixMs: UInt64
}

enum MeshInviteFailure: Equatable {
    case passkey, server, unavailable, signIn, retry

    init(_ error: Error) {
        let message = error.localizedDescription
        func hasStatus(_ code: Int) -> Bool {
            message == "Server returned HTTP \(code)" ||
            message == "The server refused this request (HTTP \(code))."
        }
        if message == "Add a passkey before creating a connection code." { self = .passkey }
        else if hasStatus(404) || hasStatus(501) { self = .server }
        else if hasStatus(503) { self = .unavailable }
        else if hasStatus(401) || hasStatus(403) { self = .signIn }
        else { self = .retry }
    }

    var message: String {
        switch self {
        case .passkey: "Update Bluefin on this server to create a code with native passkey setup."
        case .server: "This library connection can’t create a Bluefin Connect code."
        case .unavailable: "This server’s Bluefin Connect service is unavailable."
        case .signIn: "This account can’t create a code. Check your library connection."
        case .retry: "The code couldn’t be created. Tap the logo to try again."
        }
    }
}

struct MeshConnectionsView: View {
    @EnvironmentObject private var store: LibraryStore
    @ObservedObject private var deviceLinks = BluefinDeviceLinks.shared
    @ObservedObject private var revocations = MeshRevocationQueue.shared
    @State private var invitation: MeshIssuedInvite?
    @State private var deviceRequest: MeshInvitePreview?
    @State private var busy = false
    @State private var problem: String?
    @State private var inviteFailure: MeshInviteFailure?
    @State private var inviteRequest: UUID?
    @State private var forgetConfirmation = false
    @State private var pairing: MeshPairingPresentation?
    @State private var approvalFingerprint = ""
    @State private var thisDeviceFingerprint: String?
    #if os(iOS) && !targetEnvironment(macCatalyst)
    @ObservedObject private var watch = WatchCompanion.shared
    #endif
    @State private var removal: BluefinDevicePeer?
    @State private var updatingShare = false
    @State private var discardClaim = false
    private var identity: String { TrailersAccount.identity(store.session) }

    var body: some View {
        BluefinForm {
            Section {
                Button("Scan or enter a code", action: receiveInvitation)
                    .disabled(busy || deviceLinks.busy || store.signingOut || store.preview)
                    .accessibilityIdentifier("bluefinConnectReceive")
                inviteControl
                if deviceLinks.canResumeClaim {
                    Button("Resume device link") {
                        changeSharing { try await deviceLinks.resumeClaim() }
                    }
                    .disabled(updatingShare || deviceLinks.busy)
                    .listRowBackground(BluefinStyle.background)
                    Button("Clear saved link request") { discardClaim = true }
                        .disabled(updatingShare || deviceLinks.busy)
                        .listRowBackground(BluefinStyle.background)
                }
                NavigationLink(destination: BluefinReceiveMusicView(library: store.deviceMusic).bluefinBackNavigation()) {
                    Label("Open shared song", systemImage: "music.note")
                }
                .accessibilityIdentifier("bluefinConnectOpenSharedSong")
            }
            Section("This device") {
                Text(connectionStatus)
                    .accessibilityIdentifier("meshConnectionStatus")
                if store.session == nil {
                    if let fingerprint = thisDeviceFingerprint {
                        Text(fingerprint)
                            .font(.system(.footnote, design: .monospaced))
                            .accessibilityIdentifier("bluefinDeviceFingerprint")
                            .accessibilityLabel("Device fingerprint")
                        #if !os(tvOS)
                        if #available(iOS 16.0, macOS 13.0, *) {
                            ShareLink(item: fingerprint) {
                                Label("Share device fingerprint", systemImage: "square.and.arrow.up")
                            }
                        } else {
                            Button("Copy device fingerprint") {
                                UIPasteboard.general.setItems(
                                    [["public.utf8-plain-text": fingerprint]],
                                    options: [.localOnly: true]
                                )
                            }
                        }
                        #endif
                    } else {
                        Button("Get device fingerprint") {
                            Task { await showDeviceFingerprint() }
                        }.disabled(busy || store.preview)
                    }
                }
                if let session = store.session, let target = MeshReconnectTarget(session: session) {
                    Button("Connect this device") { Task { await connectThisDevice(target) } }
                        .disabled(busy || store.signingOut)
                }
                if store.session != nil, visibleInvitation == nil {
                    Button("Share a device link", action: showDeviceCode)
                        .disabled(busy || deviceLinks.busy || store.signingOut)
                }
                if store.session != nil {
                    Button("Share library sign-in code") { inviteRequest = UUID() }
                        .disabled(busy || store.signingOut)
                } else {
                    Button("Share a device link", action: showDeviceCode)
                        .disabled(busy || deviceLinks.busy || store.preview || store.signingOut)
                }
            }
            if store.session != nil {
                Section("Approve another device") {
                    TextField("Receiving device fingerprint", text: $approvalFingerprint)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("bluefinApprovalFingerprint")
                    Button("Create approval code") {
                        let fingerprint = normalizedApprovalFingerprint
                        Task { await create(fingerprint: fingerprint) }
                    }
                    .disabled(busy || store.preview || store.signingOut || normalizedApprovalFingerprint == nil)
                }
            }
            #if os(iOS) && !targetEnvironment(macCatalyst)
            if let problem = watch.cleanupProblem {
                Section("Apple Watch") { Text(problem).font(.footnote) }
            }
            #endif
            if !deviceLinks.peers.isEmpty {
                Section("Linked devices") {
                    ForEach(deviceLinks.peers) { peer in
                        HStack {
                            #if !os(tvOS)
                            NavigationLink(destination: BluefinShareMusicView(peer: peer, library: store.deviceMusic)
                                .bluefinBackNavigation()) {
                                Label("Bluefin · \(peer.id.prefix(8).uppercased())", systemImage: "link")
                            }
                            #else
                            Label("Bluefin · \(peer.id.prefix(8).uppercased())", systemImage: "link")
                            #endif
                            Spacer()
                            Button("Remove") { removal = peer }
                                .buttonStyle(.bordered)
                                .disabled(updatingShare || deviceLinks.sharingMusic)
                        }
                        NavigationLink(destination: BluefinPeerStorageView(peer: peer).bluefinBackNavigation()) {
                            Label("Storage with Bluefin \(peer.id.prefix(8).uppercased())", systemImage: "externaldrive")
                        }
                    }
                }
            }
            if let share = deviceLinks.musicShare {
                Section("Shared song") {
                    Text(share.offer.item.title)
                    Text("Bluefin · \(share.recipient.id.prefix(8).uppercased())")
                        .foregroundStyle(.secondary)
                    Button("Stop sharing") {
                        changeSharing { try await deviceLinks.stopSharingMusic() }
                    }.disabled(updatingShare || deviceLinks.sharingMusic)
                    .accessibilityIdentifier("bluefinConnectStopSharing")
                }
            }
            if revocations.count > 0 || revocations.problem != nil {
                Section("Pending sign-out confirmation") {
                    Text("\(revocations.count) sign-out requests await confirmation.")
                    if let issue = revocations.problem { Text(issue).font(.footnote).foregroundStyle(.secondary) }
                    Button("Retry remote sign-out") { Task { await revocations.retry() } }.disabled(revocations.busy)
                    Button("Erase pending local credentials") { forgetConfirmation = true }.disabled(revocations.busy)
                }
            }
        }
        .tint(BluefinStyle.accent)
        .navigationTitle("Bluefin Connect")
        .task {
            deviceLinks.load()
            if store.session == nil { await showDeviceRequest() }
        }
        .task(id: inviteRequest) {
            if inviteRequest != nil { await create() }
        }
        .task(id: invitation?.handle) { await observe() }
        .task(id: invitation?.expiration) { await expire() }
        .task(id: deviceRequest?.expiresAtUnixMs) { await expireDeviceRequest() }
        .onChange(of: store.accountContext) { _ in
            clearInvitation()
            deviceRequest = nil
            inviteRequest = nil
            problem = nil
            inviteFailure = nil
            approvalFingerprint = ""
            thisDeviceFingerprint = nil
        }
        .sheet(item: $pairing) { request in
            MeshPairingView(initialCode: request.code, reconnectTarget: request.target,
                            reconnectContext: request.context, peerOnly: request.peerOnly)
                .environmentObject(store)
        }
        .onDisappear {
            clearInvitation()
            deviceRequest = nil
            inviteRequest = nil
        }
        .alert("Remove this device?", isPresented: Binding(
            get: { removal != nil }, set: { if !$0 { removal = nil } }
        )) {
            Button("Remove device") {
                guard let peer = removal else { return }
                removal = nil
                changeSharing { try await deviceLinks.forget(peer) }
            }
            Button("Cancel", role: .cancel) { removal = nil }
        }
        .confirmationDialog("Erase pending sign-out credentials?", isPresented: $forgetConfirmation, titleVisibility: .visible) {
            Button("Erase local credentials") {
                do { try revocations.forget() } catch { problem = error.localizedDescription }
            }
        } message: {
            Text("This erases the protected credentials needed to retry remote sign-out. It does not confirm that the server revoked those connections.")
        }
        .alert("Clear saved link request?", isPresented: $discardClaim) {
            Button("Clear request") {
                changeSharing { try deviceLinks.clearIncompleteClaim() }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("You’ll need a new code to try linking again.")
        }
    }

    private var artworkWidth: CGFloat {
        #if os(tvOS)
        520
        #else
        420
        #endif
    }

    private var visibleInvitation: MeshIssuedInvite? { invitation ?? deviceLinks.invitation }

    private var shareTitle: String {
        store.session == nil ? "Connect this device" : "Connect another device"
    }

    private func showDeviceCode() {
        deviceRequest = nil
        problem = nil
        inviteFailure = nil
        Task { await deviceLinks.showCode() }
    }

    private func changeSharing(_ operation: @escaping @MainActor () async throws -> Void) {
        guard !updatingShare else { return }
        updatingShare = true
        problem = nil
        Task {
            defer { updatingShare = false }
            do { try await operation() }
            catch { problem = error.localizedDescription }
        }
    }

    private var inviteControl: some View {
        VStack(spacing: 14) {
            if let request = deviceRequest {
                Text("Scan this request on a Bluefin app already connected to your library, or open it on your server.")
                    .font(.callout).multilineTextAlignment(.center)
                BluefinQrCode(text: request.link, expiresAt: request.expiration,
                    compactControls: true, maximumArtworkWidth: artworkWidth, connectionCode: request.code)
                    .accessibilityIdentifier("bluefinDeviceRequestCode")
                Text(request.deviceLabel ?? "This device").font(.headline)
                Text("Your Bluefin device key is created and saved automatically on this device.")
                    .font(.footnote).foregroundStyle(.secondary)
            } else if let invitation = visibleInvitation {
                BluefinQrCode(text: invitation.link, expiresAt: invitation.expiration,
                              compactControls: true, maximumArtworkWidth: artworkWidth,
                              connectionCode: invitation.code)
                    .accessibilityIdentifier("bluefinConnectQRCode")
                if invitation.intent == "login" || invitation.intent == "device_approval" {
                    Button("Hide code") { clearInvitation() }.buttonStyle(.bordered)
                }
            } else {
                Button {
                    if store.session == nil { Task { await showDeviceRequest() } }
                    else { receiveInvitation() }
                } label: {
                    VStack(spacing: 12) {
                        BluefinMark().frame(maxWidth: artworkWidth)
                        if deviceLinks.busy || busy { ProgressView("Creating code") }
                        else { Text(shareTitle).font(.headline) }
                    }
                }
                .buttonStyle(.plain)
                .disabled(busy || deviceLinks.busy || store.preview || store.signingOut)
                .accessibilityLabel(shareTitle)
                .accessibilityIdentifier("bluefinConnectShowCode")
            }

            if let message = inviteFailure?.message ?? problem ?? deviceLinks.problem {
                Text(message).font(.callout).multilineTextAlignment(.center)
                    .foregroundStyle(BluefinStyle.secondaryText)
                    .accessibilityIdentifier("bluefinConnectCodeStatus")
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 12)
    }

    @MainActor private func showDeviceRequest() async {
        guard !busy, !store.preview, !store.signingOut, store.session == nil else { return }
        let context = store.accountContext
        busy = true; problem = nil
        defer { busy = false }
        do {
            let identity = try await MeshInstallationIdentity.get()
            try Task.checkCancellation()
            guard store.accountContext == context, !store.signingOut, store.session == nil else { return }
            let request: MeshInvitePreview = try await RustBridge.call("meshApprovalRequestCreate", fields: [
                "deviceSeed": identity.deviceSeed, "deviceLabel": MeshInstallationIdentity.deviceLabel])
            _ = try request.requireDeviceRequest()
            try Task.checkCancellation()
            guard store.accountContext == context, !store.signingOut, store.session == nil else { return }
            deviceRequest = request
        } catch is CancellationError {} catch {
            if store.accountContext == context { problem = error.localizedDescription }
        }
    }

    @MainActor private func expireDeviceRequest() async {
        guard let request = deviceRequest else { return }
        do {
            let remaining = min(300, max(0, request.expiration.timeIntervalSinceNow))
            try await Task.sleep(nanoseconds: UInt64(remaining * 1_000_000_000))
            guard deviceRequest?.code == request.code else { return }
            deviceRequest = nil
            problem = "This request expired. Tap Connect this device for a new code."
        } catch {}
    }

    private func receiveInvitation() {
        inviteFailure = nil
        problem = nil
        if let session = store.session {
            if let target = MeshReconnectTarget(session: session) {
                pairing = MeshPairingPresentation(code: nil, target: target, context: store.accountContext)
            } else {
                pairing = MeshPairingPresentation(code: nil, peerOnly: true)
            }
        } else {
            pairing = MeshPairingPresentation(code: nil)
        }
    }

    private var connectionStatus: String {
        guard let session = store.session else { return "No library connected" }
        guard session.meshSessionId != nil else { return "Library connected" }
        switch store.meshConnectionState {
        case .ready: return "Device connected"
        case .connecting: return "Connecting"
        case .retrying: return "Reconnecting"
        case .waitingForNetwork: return "Waiting for an internet connection"
        case .refused: return "The saved connection needs attention"
        case .idle: return "Connection saved on this device"
        }
    }

    private var normalizedApprovalFingerprint: String? {
        let value = approvalFingerprint.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return MeshServerIdentity.valid(value) ? value : nil
    }

    @MainActor private func showDeviceFingerprint() async {
        guard !busy, store.session == nil else { return }
        let context = store.accountContext
        busy = true; problem = nil
        defer { busy = false }
        do {
            let identity = try await MeshInstallationIdentity.get()
            guard store.accountContext == context else { return }
            thisDeviceFingerprint = String(identity.deviceId.dropFirst("mesh-".count))
        } catch is CancellationError {} catch {
            if store.accountContext == context { problem = error.localizedDescription }
        }
    }

    @MainActor private func connectThisDevice(_ target: MeshReconnectTarget) async {
        guard !busy, !store.signingOut, let session = store.session,
              target.represents(session) else { return }
        let context = store.accountContext
        busy = true; problem = nil
        inviteFailure = nil
        defer { busy = false }
        do {
            let code: String?
            var boundTarget = target
            if try MeshPendingVault.load() != nil {
                code = nil
            } else {
                let identity = try await MeshInstallationIdentity.get()
                try Task.checkCancellation()
                guard context == store.accountContext, !store.signingOut else { return }
                let fingerprint = String(identity.deviceId.dropFirst("mesh-".count))
                let issued: MeshIssuedInvite = try await RustBridge.call("meshAccountInvite", session: session,
                    fields: ["deviceFingerprint": fingerprint])
                guard issued.singleUse, issued.intent == "device_approval" else {
                    throw BluefinError.message("The server returned an invalid invitation.")
                }
                code = issued.code
                boundTarget = target.bindingIssuedInvitation(issued.code)
            }
            try Task.checkCancellation()
            guard context == store.accountContext, !store.signingOut else { return }
            pairing = MeshPairingPresentation(code: code, target: boundTarget, context: context)
        } catch is CancellationError {} catch {
            guard context == store.accountContext, !Task.isCancelled, !store.signingOut else { return }
            let failure = MeshInviteFailure(error)
            problem = failure == .passkey ? failure.message : error.localizedDescription
        }
    }

    private func clearInvitation() {
        invitation = nil
    }

    @MainActor private func create(fingerprint: String? = nil) async {
        guard !busy, !store.preview, !store.signingOut, let session = store.session else { return }
        let context = store.accountContext
        busy = true; problem = nil
        inviteFailure = nil
        clearInvitation()
        defer { busy = false }
        do {
            let fields = fingerprint.map { ["deviceFingerprint": $0] } ?? [:]
            let value: MeshIssuedInvite = try await RustBridge.call("meshAccountInvite", session: session, fields: fields)
            try Task.checkCancellation()
            guard context == store.accountContext, !store.signingOut else { return }
            guard value.singleUse, value.intent == (fingerprint == nil ? "login" : "device_approval"),
                  value.expiration > .now, value.expiration.timeIntervalSinceNow <= 3_600,
                  value.handle.utf8.count == 64, value.handle.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }),
                  let link = URLComponents(string: value.link), link.scheme == "https",
                  link.host != nil, link.user == nil, link.password == nil, link.query == nil,
                  link.percentEncodedFragment == "bluefin-connect=" + value.code else {
                throw BluefinError.message("The server returned an invalid invitation.")
            }
            invitation = value
        } catch is CancellationError {} catch {
            guard context == store.accountContext, !Task.isCancelled, !store.signingOut else { return }
            inviteFailure = MeshInviteFailure(error)
        }
    }

    @MainActor private func expire() async {
        guard let saved = invitation else { return }
        do {
            let remaining = min(3_600, max(0, saved.expiration.timeIntervalSinceNow))
            try await Task.sleep(nanoseconds: UInt64(remaining * 1_000_000_000))
            guard invitation?.handle == saved.handle else { return }
            clearInvitation()
            problem = "Code expired. Tap the logo for a new code."
        } catch {}
    }

    @MainActor private func observe() async {
        guard let saved = invitation, let session = store.session else { return }
        let account = identity
        do {
            while invitation?.handle == saved.handle, account == identity {
                try await Task.sleep(nanoseconds: 2_000_000_000)
                let status: MeshInviteState = try await RustBridge.call("meshAccountInviteStatus", session: session,
                    fields: ["handle": saved.handle])
                try Task.checkCancellation()
                guard account == identity, invitation?.handle == saved.handle else { return }
                if status.state != "issued" {
                    clearInvitation()
                    problem = status.state == "used" ? "Code used." : "This code has expired."
                    return
                }
            }
        } catch is CancellationError {} catch {
            if account == identity, invitation?.handle == saved.handle {
                // If current authority cannot be checked, stop displaying the capability.
                clearInvitation()
                problem = "The invitation status could not be confirmed. Reconnect before creating another."
            }
        }
    }
}

private struct BluefinPeerStorageView: View {
    let peer: BluefinDevicePeer
    @ObservedObject private var links = BluefinDeviceLinks.shared
    @State private var offers: [BluefinStorageOffer] = []
    @State private var allowingStorage = false
    @State private var revokingStorage = false
    @State private var message: String?
    @State private var updating = false

    #if !os(tvOS)
    @State private var code = ""
    @State private var backup: BluefinStorageBackup?
    @State private var importing = false
    @State private var exporting = false
    @State private var removing = false
    @State private var exportedFile: BackupFile?
    #endif

    var body: some View {
        BluefinForm {
            Section("Offer this device’s storage") {
                #if os(tvOS)
                Text("Apple TV may clear these copies to free space. Keep an original on another device.")
                    .foregroundStyle(.secondary)
                #endif
                Button("Grant 1 MiB for seven days") { allowingStorage = true }
                Button("Resume and show storage codes") {
                    update { offers = try await links.storageOffers(for: peer) }
                }
                ForEach(offers) { offer in
                    if let text = try? offer.code() {
                        BluefinQrCode(text: text, maximumArtworkWidth: 260)
                        #if !os(tvOS)
                        Button("Copy storage code") {
                            UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: text]], options: [.localOnly: true])
                        }
                        #endif
                    }
                }
                Button("Pause storage hosting") {
                    update { try await links.pauseStorage(); offers = [] }
                }
                Button("Revoke this device’s storage") { revokingStorage = true }
            }.disabled(updating || links.busy)
            #if !os(tvOS)
            Section("Use this peer’s storage") {
                TextEditor(text: $code)
                    .frame(minHeight: 70)
                    .accessibilityLabel("Storage code")
                Button("Paste storage code") {
                    if let text = UIPasteboard.general.string, text.utf8.count <= 4096 { code = text }
                }
                Button("Restore and export peer backup") {
                    update {
                        let restored = try await links.restorePeerBackup(for: peer, code: code)
                        exportedFile = BackupFile(name: restored.name, data: restored.data)
                        exporting = true
                    }
                }.disabled(code.isEmpty)
                if let backup {
                    Text(backup.name).lineLimit(1)
                    if backup.uploaded { Text("Upload confirmed").foregroundStyle(.secondary) }
                    Button(backup.uploaded ? "Upload again" : "Upload encrypted file") {
                        update {
                            try await links.uploadBackup(for: peer, code: code)
                            self.backup = try links.storageBackup(for: peer)
                        }
                    }.disabled(code.isEmpty)
                    Button("Export offline copy") {
                        update {
                            exportedFile = BackupFile(name: backup.name, data: try links.exportLocalBackup(for: peer))
                            exporting = true
                        }
                    }
                    Button("Remove local backup record") { removing = true }
                } else {
                    Button("Choose a file up to \(BluefinStorageBackup.maximumFileKiB) KiB") { importing = true }
                }
            }.disabled(updating || links.busy)
            #endif
            if updating { ProgressView() }
            if let message { Text(message).foregroundStyle(.secondary) }
        }
        .navigationTitle("Linked storage")
        .confirmationDialog("Share storage with this device?", isPresented: $allowingStorage) {
            Button("Grant storage") {
                update { offers = try await links.storageOffers(for: peer, granting: 1024 * 1024) }
            }
        } message: {
            Text("Allow this linked device to store encrypted files for seven days. It keeps its own decryption key.")
        }
        .confirmationDialog("Revoke storage for this device?", isPresented: $revokingStorage) {
            Button("Revoke storage", role: .destructive) {
                update { try await links.revokeStorage(for: peer); offers = [] }
            }
        } message: {
            Text("This removes its remote copies from this device.")
        }
        #if !os(tvOS)
        .task {
            do { backup = try links.storageBackup(for: peer) }
            catch { message = error.localizedDescription }
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.item]) { result in
            update { backup = try await links.selectStorageBackup(result.get(), for: peer) }
        }
        .fileExporter(isPresented: $exporting, document: exportedFile, contentType: .data,
                      defaultFilename: exportedFile?.name ?? "Bluefin backup") { result in
            if case .failure(let error) = result { message = error.localizedDescription }
            exportedFile = nil
        }
        .confirmationDialog("Remove this local backup record?", isPresented: $removing) {
            Button("Remove local record", role: .destructive) {
                update { try links.removeLocalBackup(for: peer); backup = nil }
            }
        } message: {
            Text("The peer’s copy remains until its storage grant is revoked or expires. Export your file first if you want to keep it.")
        }
        #endif
    }

    private func update(_ action: @escaping @MainActor () async throws -> Void) {
        guard !updating else { return }
        updating = true
        message = nil
        Task {
            defer { updating = false }
            do { try await action() }
            catch { message = error.localizedDescription }
        }
    }

    #if !os(tvOS)
    private struct BackupFile: FileDocument {
        static var readableContentTypes: [UTType] { [.data] }
        let name: String
        let data: Data
        init(name: String, data: Data) {
            self.name = name
            self.data = data
        }
        init(configuration: ReadConfiguration) throws {
            guard let contents = configuration.file.regularFileContents else {
                throw CocoaError(.fileReadCorruptFile)
            }
            name = configuration.file.preferredFilename ?? "Bluefin backup"
            data = contents
        }
        func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
            FileWrapper(regularFileWithContents: data)
        }
    }
    #endif
}
