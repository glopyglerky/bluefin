import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

private struct MeshIssuedInvite: Decodable, Sendable {
    let code: String
    let link: String
    let pngBase64: String?
    let expiresAtUnixMs: UInt64
    let intent: String
    let singleUse: Bool
    let handle: String
}
private struct MeshInviteState: Decodable, Sendable {
    let state: String
    let expiresAtUnixMs: UInt64
}
struct MeshConnectionsView: View {
    @EnvironmentObject private var store: LibraryStore
    @ObservedObject private var revocations = MeshRevocationQueue.shared
    @State private var invitation: MeshIssuedInvite?
    @State private var busy = false
    @State private var problem: String?
    @State private var forgetConfirmation = false
    @State private var passkeySetup: PasskeyEnrollmentTarget?
    @State private var verifiedPasskey: PasskeyEnrollmentTarget?
    private var identity: String { TrailersAccount.identity(store.session) }

    var body: some View {
        Form {
            Section("This device") {
                Text(connectionStatus)
                    .accessibilityIdentifier("meshConnectionStatus")
                if let session = store.session, let target = MeshReconnectTarget(session: session) {
                    Button("Set up or verify passkey") {
                        guard let enrollment = PasskeyEnrollmentTarget(session: session, context: store.accountContext) else { return }
                        problem = nil; verifiedPasskey = nil
                        passkeySetup = enrollment
                    }.disabled(busy || store.signingOut)
                    Button("Connect this device through Iroh") { Task { await connectThisDevice(target) } }
                        .disabled(busy || store.signingOut)
                    Button("Use an invitation") { store.openMeshPairing() }
                        .disabled(busy || store.signingOut)
                    Text("Set up a passkey for this account, then approve the connection to use your library away from home. If you already have a passkey, connect this device directly.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
                Text("Your device's private connection key stays in this device's protected storage.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
            Section("Connect another device to your account") {
                Text("Use this invitation on a device you own. Your account passkey is still required.")
                Button(invitation == nil ? "Create one-use invitation" : "Create a new invitation") {
                    Task { await create() }
                }.disabled(busy || store.preview)
                if let invitation {
                    BluefinQrCode(text: invitation.link,
                        expiresAt: Date(timeIntervalSince1970: Double(invitation.expiresAtUnixMs) / 1000))
                    Text("Expires \(Date(timeIntervalSince1970: Double(invitation.expiresAtUnixMs) / 1000), style: .relative)")
                        .font(.footnote)
                    #if !os(tvOS)
                    Button("Copy invitation link") {
                        UIPasteboard.general.setItems([[UIPasteboard.typeAutomatic: invitation.link]],
                            options: [.localOnly: true, .expirationDate: Date(timeIntervalSince1970: Double(invitation.expiresAtUnixMs) / 1000)])
                    }
                    #endif
                    Button("Hide invitation") { self.invitation = nil }
                    Text("Every copy is the same invitation. Once claimed, no copy can connect another device.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
                Text("Sharing a library with another person requires a separate grant to that person's own account.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
            if revocations.count > 0 || revocations.problem != nil {
                Section("Pending sign-out confirmation") {
                    Text("\(revocations.count) sign-out requests await confirmation.")
                    if let issue = revocations.problem { Text(issue).font(.footnote).foregroundStyle(.secondary) }
                    Button("Retry remote sign-out") { Task { await revocations.retry() } }.disabled(revocations.busy)
                    Button("Erase pending local credentials", role: .destructive) { forgetConfirmation = true }.disabled(revocations.busy)
                }
            }
            if busy { ProgressView("Creating invitation") }
            if let problem { Text(problem).foregroundStyle(.secondary) }
        }
        .navigationTitle("Connections")
        .task(id: invitation?.handle) { await observe() }
        .onChange(of: identity) { _ in invitation = nil; problem = nil }
        .onChange(of: store.accountContext) { _ in passkeySetup = nil; verifiedPasskey = nil }
        .sheet(item: $passkeySetup, onDismiss: continueAfterPasskey) { enrollment in
            PasskeySignInView(server: enrollment.session.server, enrollment: enrollment) {
                verifiedPasskey = enrollment
            }.environmentObject(store)
        }
        .onDisappear { invitation = nil }
        .confirmationDialog("Erase pending sign-out credentials?", isPresented: $forgetConfirmation, titleVisibility: .visible) {
            Button("Erase local credentials", role: .destructive) {
                do { try revocations.forget() } catch { problem = error.localizedDescription }
            }
        } message: {
            Text("This erases the protected credentials needed to retry remote sign-out. It does not confirm that the server revoked those connections.")
        }
    }

    private var connectionStatus: String {
        guard store.session?.meshSessionId != nil else { return "Signed in through the server address" }
        switch store.meshConnectionState {
        case .ready: return "Connected through Iroh"
        case .connecting: return "Connecting through Iroh"
        case .retrying: return "Reconnecting through Iroh"
        case .waitingForNetwork: return "Waiting for an internet connection"
        case .refused: return "The saved connection needs attention"
        case .idle: return "Iroh connection saved on this device"
        }
    }

    @MainActor private func continueAfterPasskey() {
        guard let enrollment = verifiedPasskey else { return }
        verifiedPasskey = nil
        guard enrollment.isCurrent(session: store.session, context: store.accountContext, signingOut: store.signingOut) else { return }
        Task { await connectThisDevice(enrollment.reconnectTarget) }
    }

    @MainActor private func connectThisDevice(_ target: MeshReconnectTarget) async {
        guard !busy, !store.signingOut, let session = store.session,
              MeshReconnectTarget(session: session) == target else { return }
        let context = store.accountContext
        busy = true; problem = nil
        defer { busy = false }
        do {
            let code: String?
            if try MeshPendingVault.load() != nil {
                code = nil
            } else {
                let issued: MeshIssuedInvite = try await RustBridge.call("meshAccountInvite", session: session)
                guard issued.singleUse, issued.intent == "login" else {
                    throw BluefinError.message("The server returned an invalid invitation.")
                }
                code = issued.code
            }
            try Task.checkCancellation()
            guard context == store.accountContext, !store.signingOut else { return }
            store.openMeshPairing(code: code)
        } catch is CancellationError {} catch {
            if context == store.accountContext { problem = error.localizedDescription }
        }
    }

    @MainActor private func create() async {
        guard !busy, let session = store.session else { return }
        let account = identity
        busy = true; problem = nil; invitation = nil
        defer { busy = false }
        do {
            let value: MeshIssuedInvite = try await RustBridge.call("meshAccountInvite", session: session)
            try Task.checkCancellation()
            guard account == identity, value.singleUse, value.intent == "login" else {
                throw BluefinError.message("The server returned an invalid invitation.")
            }
            invitation = value
        } catch is CancellationError {} catch { if account == identity { problem = error.localizedDescription } }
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
                    invitation = nil
                    problem = status.state == "used" ? "This invitation was claimed. Create a new invitation for another device." : "This invitation is no longer valid."
                    return
                }
            }
        } catch is CancellationError {} catch {
            if account == identity, invitation?.handle == saved.handle {
                // If current authority cannot be checked, stop displaying the capability.
                invitation = nil
                problem = "The invitation status could not be confirmed. Reconnect before creating another."
            }
        }
    }
}
