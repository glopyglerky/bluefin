import SwiftUI
import UniformTypeIdentifiers
#if canImport(UIKit)
import UIKit
#endif

enum BluefinConnectionCodeWindow: Int, CaseIterable {
    case fifteenMinutes = 900
    case thirtyMinutes = 1_800
    case oneHour = 3_600
    case twoHours = 7_200

    static let storageKey = "bluefinConnectCodeWindow"
    static var selected: Self {
        Self(rawValue: UserDefaults.standard.integer(forKey: storageKey)) ?? .thirtyMinutes
    }

    var title: String {
        switch self {
        case .fifteenMinutes: "15 minutes"
        case .thirtyMinutes: "30 minutes"
        case .oneHour: "1 hour"
        case .twoHours: "2 hours"
        }
    }
}

struct MeshIssuedInvite: Codable, Sendable {
    let code: String
    let link: String
    let expiresAtUnixMs: UInt64
    let intent: String
    let singleUse: Bool
    let handle: String
    var nativeLink: String?
    var webLink: String?

    /// A published web launch is optional. Every native route binds this exact code.
    var hasValidLinks: Bool {
        let canonical = "bluefin://connect/" + code
        guard !code.isEmpty, code.utf8.count <= 2_048, link.utf8.count <= 4_096,
              let native = URLComponents(string: canonical), native.scheme == "bluefin",
              native.host == "connect", native.percentEncodedPath == "/" + code,
              native.user == nil, native.password == nil, native.port == nil,
              native.query == nil, native.fragment == nil,
              nativeLink == nil || nativeLink == canonical else { return false }
        func validWeb(_ value: String) -> Bool {
            guard value.utf8.count <= 4_096, let web = URLComponents(string: value),
                  web.scheme == "https", let host = web.host, !host.isEmpty,
                  web.user == nil, web.password == nil, web.query == nil,
                  web.percentEncodedFragment == "bluefin-connect=" + code else { return false }
            return true
        }
        if let webLink { return validWeb(webLink) && link == webLink }
        return link == canonical || validWeb(link)
    }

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
        case .passkey: "Update Bluefin on this server to create a code for Bluefin’s built-in device key."
        case .server: "This library connection can’t create a Bluefin Connect code."
        case .unavailable: "This server’s Bluefin Connect service is unavailable."
        case .signIn: "This account can’t create a code. Check your library connection."
        case .retry: "The code couldn’t be created. Tap the logo to try again."
        }
    }
}

struct MeshConnectionsView: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var deviceLinks = BluefinDeviceLinks.shared
    @ObservedObject private var revocations = MeshRevocationQueue.shared
    @AppStorage(BluefinConnectionCodeWindow.storageKey)
    private var codeWindow: BluefinConnectionCodeWindow = .thirtyMinutes
    @State private var invitation: MeshIssuedInvite?
    @State private var busy = false
    @State private var problem: String?
    @State private var inviteFailure: MeshInviteFailure?
    @State private var inviteRequest: UUID?
    @State private var forgetConfirmation = false
    @State private var pairing: MeshPairingPresentation?
    #if os(iOS) && !targetEnvironment(macCatalyst)
    @ObservedObject private var watch = WatchCompanion.shared
    #endif
    @State private var removal: BluefinDevicePeer?
    @State private var updatingShare = false
    @State private var discardClaim = false
    @State private var managing = false
    private var identity: String { TrailersAccount.identity(store.session) }

    var body: some View {
        // Keep invitation tasks and cleanup on one stable container as steps change.
        VStack(spacing: 0) {
            if let request = pairing {
                MeshPairingView(initialCode: request.code, reconnectTarget: request.target,
                    reconnectContext: request.context, peerOnly: request.peerOnly,
                    automaticallyRequestApproval: request.automaticallyRequestApproval,
                    embedded: true, returnToConnect: { pairing = nil },
                    finishConnect: { pairing = nil; dismiss() })
                    .id(request.id)
            } else if managing {
                management
                    .navigationTitle("Devices & sharing")
                    .bluefinConnectControls(back: { managing = false }, done: { dismiss() })
            } else {
                landing
                    #if !os(tvOS)
                    .navigationTitle("Bluefin Connect")
                    #endif
                    .bluefinConnectControls(done: { dismiss() })
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .tint(BluefinStyle.accent)
        .task {
            deviceLinks.load()
        }
        .task(id: inviteRequest) {
            if inviteRequest != nil { await create() }
        }
        .task(id: invitation?.handle) { await observe() }
        .task(id: invitation?.expiration) { await expire() }
        .onChange(of: store.accountContext) { _ in
            clearInvitation()
            inviteRequest = nil
            managing = false
            problem = nil
            inviteFailure = nil
        }
        .onDisappear {
            clearInvitation()
            inviteRequest = nil
        }
    }

    private var landing: some View {
        ScrollView {
            #if os(tvOS)
            VStack(alignment: .leading, spacing: BluefinTVLayout.sectionSpacing) {
                Text("Bluefin Connect")
                    .font(.largeTitle.weight(.semibold))
                    .accessibilityAddTraits(.isHeader)
                HStack(alignment: .top, spacing: 56) {
                    inviteControl.frame(maxWidth: 480, maxHeight: .infinity, alignment: .top)
                        .focusSection()
                    connectActions.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                        .focusSection()
                }
                .fixedSize(horizontal: false, vertical: true)
                .focusSection()
            }
            .frame(maxWidth: 1360).frame(maxWidth: .infinity)
            .padding(.horizontal, BluefinTVLayout.contentInset).padding(.vertical, 32)
            .focusSection()
            #else
            VStack(spacing: 28) {
                inviteControl
                connectActions
            }
            .frame(maxWidth: 520).frame(maxWidth: .infinity)
            .padding(.horizontal, 24).padding(.top, 20).padding(.bottom, 32)
            #endif
        }
        .bluefinScreenSurface()
    }

    private var connectActions: some View {
        VStack(alignment: .leading, spacing: 20) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Connect your devices")
                    .font(.title2.bold()).accessibilityAddTraits(.isHeader)
                Text("Scan a Bluefin code on your other device. You choose what to share after connecting.")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Button {
                problem = nil
                pairing = .scanner(in: store)
            } label: {
                #if os(tvOS)
                Label("Enter a code", systemImage: "number")
                #else
                Label("Scan or enter code", systemImage: "qrcode.viewfinder")
                    .frame(maxWidth: .infinity, minHeight: 44)
                #endif
            }
            .bluefinActionStyle(primary: true)
            .disabled(busy || deviceLinks.busy || store.signingOut || store.preview)
            .accessibilityIdentifier("bluefinConnectReceive")

            if store.requiresNativeReconnect {
                Button("Reconnect saved library") {
                    pairing = MeshPairingPresentation(code: nil)
                }
                .bluefinActionStyle().disabled(busy || store.signingOut)
                .accessibilityIdentifier("bluefinReconnectSavedLibrary")
            }
            if deviceLinks.canResumeClaim {
                Button("Resume connection") {
                    changeSharing { try await deviceLinks.resumeClaim() }
                }
                .bluefinActionStyle().disabled(updatingShare || deviceLinks.busy)
            }
            Text(connectionStatus).font(.callout).foregroundStyle(.secondary)
                .accessibilityIdentifier("meshConnectionStatus")
            Button { managing = true } label: {
                HStack {
                    Label("Devices & sharing", systemImage: "slider.horizontal.3")
                    Spacer()
                    if !deviceLinks.peers.isEmpty { Text("\(deviceLinks.peers.count)").foregroundStyle(.secondary) }
                    Image(systemName: "chevron.right").font(.callout.weight(.semibold))
                }.frame(minHeight: 44)
            }
            .bluefinActionStyle()
            .accessibilityIdentifier("bluefinConnectManage")
        }
    }

    private var management: some View {
        BluefinForm {
            Section("Device links") {
                Text(deviceLinks.linkStatus)
                    .accessibilityIdentifier("bluefinDeviceLinkStatus")
                #if os(tvOS)
                VStack(alignment: .leading, spacing: 12) {
                    Text("Codes expire after").font(.headline)
                    HStack(spacing: 10) {
                        ForEach(BluefinConnectionCodeWindow.allCases, id: \.self) { window in
                            Button(window.title) { codeWindow = window }
                                .bluefinTVChoice(selected: codeWindow == window)
                        }
                    }
                }
                .accessibilityIdentifier("bluefinConnectCodeDuration")
                #else
                Picker("Codes expire after", selection: $codeWindow) {
                    ForEach(BluefinConnectionCodeWindow.allCases, id: \.self) { window in
                        Text(window.title).tag(window)
                    }
                }
                .accessibilityIdentifier("bluefinConnectCodeDuration")
                #endif
                if deviceLinks.canResumeClaim {
                    Button("Resume device link") {
                        changeSharing { try await deviceLinks.resumeClaim() }
                    }.disabled(updatingShare || deviceLinks.busy)
                    if deviceLinks.canCancelClaim {
                        Button("Cancel link request") { discardClaim = true }
                            .disabled(updatingShare || deviceLinks.busy)
                    } else {
                        Text("Confirmation may have reached the other device. Resume this device link to recover its result.")
                    }
                }
                NavigationLink(destination: BluefinReceiveMusicView(library: store.deviceMusic).bluefinBackNavigation()) {
                    Label("Open a shared song", systemImage: "music.note")
                }.accessibilityIdentifier("bluefinConnectOpenSharedSong")
                NavigationLink(destination: BluefinMeshProtocolsView().bluefinBackNavigation()) {
                    Label("Sharing settings", systemImage: "network")
                }.accessibilityIdentifier("bluefinConnectMeshSharing")
                if store.session?.meshSessionId != nil, !store.preview, !store.signingOut {
                    NavigationLink(destination: ConnectedLibraryDeviceView().bluefinBackNavigation()) {
                        Label("Library device settings", systemImage: "externaldrive.connected.to.line.below")
                    }.accessibilityIdentifier("bluefinConnectedLibraryDevice")
                }
            }
            Section("Library access") {
                Text(connectionStatus)
                    .accessibilityIdentifier("meshConnectionStatus")
                Button("Use a library code or request") { managing = false; receiveInvitation() }
                    .disabled(busy || store.signingOut || store.preview)
                if let session = store.session, let target = MeshReconnectTarget(session: session) {
                    Button("Reconnect this library") { managing = false; Task { await connectThisDevice(target) } }
                        .disabled(busy || store.signingOut)
                }
                if store.session != nil {
                    Button("Share library access") { managing = false; inviteRequest = UUID() }
                        .disabled(busy || store.signingOut)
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
                                .disabled(updatingShare || deviceLinks.changingMusic(for: peer))
                        }
                        NavigationLink(destination: BluefinPeerStorageView(peer: peer).bluefinBackNavigation()) {
                            Label("Storage with Bluefin \(peer.id.prefix(8).uppercased())", systemImage: "externaldrive")
                        }
                    }
                }
            }
            if !deviceLinks.musicShares.isEmpty {
                Section("Shared songs") {
                    ForEach(deviceLinks.musicShares) { share in
                        Text(share.offer.item.title)
                        Text("Bluefin · \(share.recipient.id.prefix(8).uppercased())")
                            .foregroundStyle(.secondary)
                        Button("Stop sharing") {
                            changeSharing { try await deviceLinks.stopSharingMusic(grantID: share.offer.share.grantID) }
                        }.disabled(deviceLinks.revokingMusic.contains(share.id))
                        .accessibilityIdentifier("bluefinConnectStopSharing")
                    }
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
            if let problem {
                Section { Text(problem).foregroundStyle(.secondary) }
            }
        }
        .tint(BluefinStyle.accent)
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
        .alert("Cancel link request?", isPresented: $discardClaim) {
            Button("Cancel request") {
                changeSharing { try deviceLinks.clearIncompleteClaim() }
            }
            Button("Keep request", role: .cancel) {}
        } message: {
            Text("This removes the saved request before confirmation has been sent.")
        }
    }

    private var artworkWidth: CGFloat {
        #if os(tvOS)
        420
        #else
        420
        #endif
    }

    private var visibleInvitation: MeshIssuedInvite? { invitation ?? deviceLinks.invitation }

    private func showDeviceCode() {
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
            BluefinQrCode(text: visibleInvitation.map { "bluefin://connect/\($0.code)" },
                          expiresAt: visibleInvitation?.expiration,
                          compactControls: true, maximumArtworkWidth: artworkWidth,
                          connectionCode: visibleInvitation?.code,
                          showCode: showDeviceCode,
                          preparingCode: busy || deviceLinks.busy,
                          showCodeDisabled: store.preview || store.signingOut)
                .accessibilityIdentifier(visibleInvitation == nil ? "bluefinConnectArtwork" : "bluefinConnectQRCode")
            if let invitation = visibleInvitation {
                if invitation.intent == "device_connect" || invitation.intent == "device_approval" {
                    Button("Hide code") { clearInvitation() }.bluefinActionStyle()
                } else if invitation.intent == "deviceLink" {
                    Text("Keep Bluefin open until the other device connects.")
                        .font(.footnote).foregroundStyle(.secondary)
                    Button("Close device code") { changeSharing { try await deviceLinks.closeCode() } }
                        .disabled(updatingShare || deviceLinks.busy)
                        .bluefinActionStyle()
                }
            }

            if let message = inviteFailure?.message ?? problem ?? deviceLinks.problem {
                Text(message).font(.callout).multilineTextAlignment(.center)
                    .foregroundStyle(BluefinStyle.secondaryText)
                    .accessibilityIdentifier("bluefinConnectCodeStatus")
            }
        }
        .frame(maxWidth: .infinity, alignment: .top)
        .padding(.vertical, 12)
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
        case .ready: return "Library connected"
        case .connecting: return "Connecting to the library"
        case .retrying: return "Reconnecting to the library"
        case .waitingForNetwork: return "Waiting for an internet connection"
        case .refused: return "The saved connection needs attention"
        case .idle: return "Library connection saved on this device"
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

    @MainActor private func create() async {
        guard !busy, !store.preview, !store.signingOut, let session = store.session else { return }
        let context = store.accountContext
        busy = true; problem = nil
        inviteFailure = nil
        clearInvitation()
        defer { busy = false }
        do {
            _ = try await MeshInstallationIdentity.get()
            try Task.checkCancellation()
            guard context == store.accountContext, !store.signingOut else { return }
            let value: MeshIssuedInvite = try await RustBridge.call("meshAccountInvite", session: session,
                fields: ["lifetimeSeconds": codeWindow.rawValue])
            try Task.checkCancellation()
            guard context == store.accountContext, !store.signingOut else { return }
            guard value.singleUse, value.intent == "device_connect",
                  value.expiration > .now,
                  value.expiration.timeIntervalSinceNow <= Double(BluefinConnectionCodeWindow.twoHours.rawValue),
                  value.handle.utf8.count == 64, value.handle.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }),
                  value.hasValidLinks else {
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
            let remaining = max(0, saved.expiration.timeIntervalSinceNow)
            try await Task.sleep(nanoseconds: UInt64(remaining * 1_000_000_000))
            guard invitation?.handle == saved.handle else { return }
            clearInvitation()
            problem = "Code expired. Choose Show my code to try again."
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
