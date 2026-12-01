import SwiftUI
import CoreGraphics
import AuthenticationServices
import UniformTypeIdentifiers
#if canImport(UIKit)
import UIKit
#endif

private struct MeshFinishOperationID: Decodable, Sendable { let requestId: String }

/// Boundary effects are injectable so resumed invitations can be checked without
/// changing an account or opening a system authentication sheet.
@MainActor struct MeshPairingIO {
    var decodeImage: @MainActor (Data) async throws -> MeshInvitePreview = { try await RustBridge.decodeMeshImage($0) }
    var createIdentity: @MainActor () async throws -> MeshIdentity = { try await RustBridge.call("meshIdentityCreate") }
    var installationIdentity: @MainActor () async throws -> MeshIdentity = { try await MeshInstallationIdentity.get() }
    var deviceApproval: @MainActor ([String: Any]) async throws -> MeshDeviceApprovalResult = {
        try await RustBridge.call("meshDeviceEnroll", fields: $0)
    }
    var issueDeviceApproval: @MainActor (AccountSession, String) async throws -> MeshIssuedInvite = {
        try await RustBridge.call("meshAccountInvite", session: $0, fields: ["deviceRequest": $1])
    }
    var needsDeviceApproval: @MainActor () -> Bool = {
        (Bundle.main.object(forInfoDictionaryKey: "BluefinPasskeyRelyingPartyID") as? String ?? "").isEmpty
    }
    var createApprovalRequest: @MainActor (MeshIdentity, String) async throws -> MeshInvitePreview = { identity, label in
        try await RustBridge.call("meshApprovalRequestCreate", fields: [
            "deviceSeed": identity.deviceSeed, "deviceLabel": label])
    }
    var begin: @MainActor ([String: Any]) async throws -> MeshBeginResponse = { try await RustBridge.call("meshBegin", fields: $0) }
    var preflight: @MainActor () throws -> Void = { try MeshNativePasskey.checkAvailability() }
    var passkeyOptions: @MainActor ([String: Any]) async throws -> MeshPasskeyOptions = {
        try await RustBridge.call("meshPasskeyOptions", fields: $0)
    }
    var validatePasskey: @MainActor (MeshPasskeyOptions, MeshJSON) throws -> Void = {
        try MeshNativePasskey.validateProfile($0, serverAddress: $1)
    }
    var prepareFinish: @MainActor ([String: Any]) async throws -> MeshPreparedFinish = {
        try await RustBridge.call("meshFinishPrepare", fields: $0)
    }
    var finish: @MainActor ([String: Any]) async throws -> MeshCompletion = {
        try await RustBridge.call("meshFinish", fields: $0)
    }
    var validateFinishRejection: @MainActor (MeshPreparedFinish, MeshCompletion) async throws -> Void = { prepared, result in
        let encoded = try JSONSerialization.jsonObject(with: JSONEncoder().encode(result))
        let _: MeshCompletion = try await RustBridge.call("meshFinishRejectionValidate", fields: [
            "request": prepared.request.foundation, "result": encoded])
    }
    var newFinishRequestId: @MainActor () async throws -> String = {
        let value: MeshFinishOperationID = try await RustBridge.call("meshRequestIdCreate")
        return value.requestId
    }
    var nowMilliseconds: @MainActor () -> UInt64 = { UInt64(Date().timeIntervalSince1970 * 1_000) }
    var acceptSession: @MainActor (LibraryStore, MeshSavedSession, String, MeshReconnectTarget?, UUID?) async throws -> Void = {
        store, connection, username, target, context in
        try await store.acceptMeshSession(connection, username: username, reconnectTarget: target, reconnectContext: context)
    }
    var load: @MainActor () throws -> MeshPending? = { try MeshPendingVault.load() }
    var save: @MainActor (MeshPending) throws -> Void = { try MeshPendingVault.save($0) }
    var clear: @MainActor () throws -> Void = { try MeshPendingVault.clear() }
    var authenticate: (@MainActor (MeshPasskeyOptions) async throws -> MeshJSON)? = nil
}

/// A picker result has no authority to start a connection until that exact
/// presentation has dismissed. Selection, dismissal and retirement share one
/// main-actor owner; stale results cannot dismiss or authenticate a later picker.
@MainActor final class MeshInputHandoff: ObservableObject {
    struct Owner: Equatable {
        let selection = UUID()
        let presentation: UUID
        let account: UUID
    }
    enum Input: Equatable { case code(String), image(Data) }
    private var owner: Owner?
    private var input: Input?

    func begin(presentation: UUID, account: UUID) -> Owner {
        let next = Owner(presentation: presentation, account: account)
        owner = next; input = nil
        return next
    }
    func owns(_ candidate: Owner) -> Bool { owner == candidate }
    func receive(_ value: Input, from candidate: Owner) -> Bool {
        guard owns(candidate), input == nil else { return false }
        input = value
        return true
    }
    func dismissed(_ candidate: Owner, presentation: UUID, account: UUID) -> Input? {
        guard owns(candidate) else { return nil }
        defer { owner = nil; input = nil }
        guard candidate.presentation == presentation, candidate.account == account else { return nil }
        return input
    }
    func retire(_ presentation: UUID) {
        guard owner?.presentation == presentation else { return }
        owner = nil; input = nil
    }
}

/// Presentation state only. Rust validates the invitation, target, passkey
/// continuation, and device proof. Every network effect has saved retry data.
@MainActor final class MeshPairingModel: ObservableObject {
    // All windows and invitation entry points share the one protected pending
    // slot. A dismissed view cannot release ownership while its FFI is running.
    static let shared = MeshPairingModel { text in
        let preview: MeshInvitePreview = try await RustBridge.call("meshInviteDecode", fields: ["code": text])
        return preview
    }
    private let decodeInvitation: @MainActor (String) async throws -> MeshInvitePreview
    private let io: MeshPairingIO
    init(io: MeshPairingIO? = nil, decodeInvitation: @escaping @MainActor (String) async throws -> MeshInvitePreview) {
        self.io = io ?? MeshPairingIO()
        self.decodeInvitation = decodeInvitation
    }

    @Published private(set) var pending: MeshPending?
    @Published private(set) var preview: MeshInvitePreview?
    @Published private(set) var deviceLinked = false
    @Published private(set) var passkeyOptions: MeshPasskeyOptions?
    @Published private(set) var approvalInvitation: MeshIssuedInvite?
    @Published private(set) var approvedDeviceLabel: String?
    @Published private(set) var deviceRequest: MeshInvitePreview?
    @Published private(set) var busy = false
    @Published private(set) var problem: String?
    @Published private(set) var presentationOwner: UUID?
    private var presentationAttached = false
    private var peerOnly = false
    private var reconnectTarget: MeshReconnectTarget?
    private var reconnectContext: UUID?
    private var accountContext: UUID?
    private var approvalContext: UUID?
    private var work: Task<Void, Never>?
    private let passkey = MeshNativePasskey()

    func bindPresentationWindow(_ window: UIWindow?, owner: UUID) {
        guard ownsPresentation(owner) else { return }
        passkey.usePresentationWindow(window)
    }

    func ownsPresentation(_ owner: UUID) -> Bool {
        presentationOwner == owner && presentationAttached
    }

    func claimPresentation(_ owner: UUID) -> Bool {
        if ownsPresentation(owner) { return true }
        guard presentationOwner == nil, !busy else { return false }
        presentationAttached = true
        presentationOwner = owner
        return true
    }

    func reportProblem(_ message: String, owner: UUID) {
        guard ownsPresentation(owner) else { return }
        problem = message
    }

    func restore(owner: UUID, reconnectTarget: MeshReconnectTarget?, reconnectContext: UUID?, peerOnly: Bool = false) -> Bool {
        guard ownsPresentation(owner), !busy else { return false }
        do {
            self.peerOnly = peerOnly
            pending = nil
            passkeyOptions = nil
            if !peerOnly { pending = try self.io.load() }
            if let pending, !MeshReconnectTarget.sameSource(pending.reconnectTarget, reconnectTarget) {
                throw BluefinError.message("Resume your saved connection from the screen where you started it.")
            }
            self.reconnectTarget = pending?.reconnectTarget ?? reconnectTarget
            self.reconnectContext = reconnectContext
            problem = nil
            return true
        } catch {
            reportProblem(error.localizedDescription, owner: owner)
            return false
        }
    }

    /// Preview-only decoding is retained for protocol/presentation callers. The
    /// shipped UI supplies its account owner and continues in this same task.
    @discardableResult
    func decode(_ text: String, owner: UUID, linkAutomatically: Bool = false,
                store: LibraryStore? = nil) -> Task<Void, Never>? {
        let context = store?.accountContext
        return start(owner: owner) {
            let value = try await self.decodeInvitation(text)
            try await self.receiveDecoded(value, linkAutomatically: linkAutomatically,
                store: store, owner: owner, context: context)
        }
    }

    @discardableResult
    func decodeImage(_ bytes: Data, owner: UUID, store: LibraryStore? = nil) -> Task<Void, Never>? {
        let context = store?.accountContext
        return start(owner: owner) {
            let value = try await self.io.decodeImage(bytes)
            try await self.receiveDecoded(value, linkAutomatically: true,
                store: store, owner: owner, context: context)
        }
    }

    private func receiveDecoded(_ value: MeshInvitePreview, linkAutomatically: Bool,
                                store: LibraryStore?, owner: UUID, context: UUID?) async throws {
        try Task.checkCancellation()
        guard ownsPresentation(owner), pending == nil else {
            throw BluefinError.message("Resume or discard the saved connection before using another code.")
        }
        try checkInvitation(value)
        deviceLinked = false
        deviceRequest = nil
        preview = value
        approvalInvitation = nil
        approvedDeviceLabel = nil
        if value.isDeviceRequest {
            _ = try value.requireDeviceRequest()
            if let store, let context {
                guard store.accountContext == context, !store.signingOut, !store.preview,
                      store.session != nil else {
                    throw BluefinError.message("Open this request on a Bluefin app already connected to your library.")
                }
                approvalContext = context
            }
            // An imported request never authorizes itself. The signed-in issuer
            // must explicitly approve it in this exact presentation and account.
            return
        }
        if value.service == "bluefin/device-link/2" {
            if linkAutomatically { try await linkDevice(value) }
        } else if let store, let context {
            // Signup needs a name; that input remains part of the same Connect sheet.
            if value.intent == "signup" { return }
            try await beginDecoded(value, accountName: "", store: store, owner: owner, context: context)
        }
    }

    func chooseAnotherCode(owner: UUID) {
        guard ownsPresentation(owner), !busy, pending == nil else { return }
        preview = nil
        approvalInvitation = nil
        approvedDeviceLabel = nil
        approvalContext = nil
        deviceRequest = nil
        problem = nil
    }

    @discardableResult
    func refreshDeviceRequest(store: LibraryStore, owner: UUID) -> Task<Void, Never>? {
        guard deviceRequest != nil else { return nil }
        let context = store.accountContext
        return start(owner: owner) {
            try await self.showDeviceRequest(store: store, owner: owner, context: context)
        }
    }

    private func showDeviceRequest(store: LibraryStore, owner: UUID, context: UUID) async throws {
        guard ownsPresentation(owner), pending == nil, reconnectTarget == nil, !peerOnly else {
            throw CancellationError()
        }
        try store.requireNativeConnectionEntry(context: context)
        let identity = try await io.installationIdentity()
        try Task.checkCancellation()
        guard ownsPresentation(owner), store.accountContext == context, !store.signingOut else {
            throw CancellationError()
        }
        let request = try await io.createApprovalRequest(identity, MeshInstallationIdentity.deviceLabel)
        _ = try request.requireDeviceRequest()
        try Task.checkCancellation()
        guard ownsPresentation(owner), store.accountContext == context, !store.signingOut else {
            throw CancellationError()
        }
        // Showing a request makes no claim and grants no session. A connected
        // issuer still has to approve this device explicitly.
        deviceRequest = request
        preview = nil
    }

    @discardableResult
    func approveDevice(store: LibraryStore, owner: UUID) -> Task<Void, Never>? {
        guard let request = preview, request.isDeviceRequest else { return nil }
        let context = store.accountContext
        return start(owner: owner) {
            let label = try request.requireDeviceRequest()
            guard self.ownsPresentation(owner), self.pending == nil,
                  self.approvalContext == context, store.accountContext == context,
                  !store.signingOut, !store.preview, let session = store.session else {
                throw CancellationError()
            }
            let issued = try await self.io.issueDeviceApproval(session, request.code)
            try Task.checkCancellation()
            guard self.ownsPresentation(owner), self.approvalContext == context,
                  store.accountContext == context, !store.signingOut else { throw CancellationError() }
            guard issued.singleUse, issued.intent == "device_approval",
                  issued.expiration > .now, issued.expiration.timeIntervalSinceNow <= 300,
                  issued.expiresAtUnixMs <= request.expiresAtUnixMs,
                  !issued.code.isEmpty, issued.code.utf8.count <= 2_048,
                  MeshServerIdentity.valid(issued.handle),
                  let link = URLComponents(string: issued.link), link.scheme == "https",
                  link.host != nil, link.user == nil, link.password == nil, link.query == nil,
                  link.percentEncodedFragment == "bluefin-connect=" + issued.code else {
                throw BluefinError.message("The server returned an invalid device approval.")
            }
            self.approvalInvitation = issued
            self.approvedDeviceLabel = label
            self.preview = nil
        }
    }

    func expireDeviceApproval(owner: UUID) async {
        guard let issued = approvalInvitation else { return }
        do {
            let remaining = min(300, max(0, issued.expiration.timeIntervalSinceNow))
            try await Task.sleep(nanoseconds: UInt64(remaining * 1_000_000_000))
            guard ownsPresentation(owner), approvalInvitation?.handle == issued.handle else { return }
            approvalInvitation = nil; approvedDeviceLabel = nil
            problem = "This approval code expired. Scan a new request from the receiving device."
        } catch {}
    }

    @discardableResult
    func begin(accountName: String = "", store: LibraryStore, owner: UUID) -> Task<Void, Never>? {
        guard ownsPresentation(owner), let preview, pending == nil else { return nil }
        let context = store.accountContext
        return start(owner: owner) {
            try await self.beginDecoded(preview, accountName: accountName, store: store,
                owner: owner, context: context)
        }
    }

    private func beginDecoded(_ preview: MeshInvitePreview, accountName: String,
                              store: LibraryStore, owner: UUID, context: UUID) async throws {
        try Task.checkCancellation()
        guard ownsPresentation(owner), pending == nil, store.accountContext == context, !store.signingOut else {
            throw CancellationError()
        }
        if preview.service == "bluefin/device-link/2" {
            try await linkDevice(preview)
            return
        }
        guard !preview.isDeviceRequest else {
            throw BluefinError.message("Approve this device from your connected library.")
        }
        if let target = reconnectTarget {
            guard reconnectContext == context, let session = store.session,
                  target.represents(session), target.acceptsInvitation(preview.code) else {
                throw BluefinError.message("Choose Connect this device from your signed-in library.")
            }
        } else {
            try store.requireNativeConnectionEntry(context: context)
        }
        accountContext = context
        if preview.intent == "device_approval" {
            try await prepareDeviceApproval(preview, store: store, owner: owner, context: context)
            return
        }
        let name = accountName.trimmingCharacters(in: .whitespacesAndNewlines)
        if reconnectTarget != nil, preview.intent != "login" {
            throw BluefinError.message("Use an invitation for your existing account.")
        }
        do {
            try io.preflight()
        } catch {
            guard preview.intent == "login", reconnectTarget == nil, io.needsDeviceApproval() else { throw error }
            try await showDeviceRequest(store: store, owner: owner, context: context)
            return
        }
        let identity = try await io.createIdentity()
        try Task.checkCancellation()
        guard ownsPresentation(owner), store.accountContext == context, !store.signingOut else {
            throw CancellationError()
        }
        if reconnectTarget == nil { try store.requireNativeConnectionEntry(context: context) }
        let saved = MeshPending(identity: identity, code: preview.code,
            accountName: name.isEmpty ? nil : name, reconnectTarget: reconnectTarget)
        try io.save(saved)
        pending = saved
        try await obtainChallenge()
        try await authenticatePrepared(store: store, owner: owner)
    }

    private func prepareDeviceApproval(_ preview: MeshInvitePreview, store: LibraryStore,
                                       owner: UUID, context: UUID) async throws {
        let installation = try await io.installationIdentity()
        let requestID = try await io.newFinishRequestId()
        try Task.checkCancellation()
        guard ownsPresentation(owner), store.accountContext == context, !store.signingOut else {
            throw CancellationError()
        }
        if reconnectTarget == nil { try store.requireNativeConnectionEntry(context: context) }
        let identity = MeshIdentity(deviceSeed: installation.deviceSeed, deviceId: installation.deviceId,
            beginRequestId: installation.beginRequestId, finishRequestId: requestID)
        let saved = MeshPending(identity: identity, code: preview.code,
            reconnectTarget: reconnectTarget, deviceApprovalLabel: deviceLabel)
        try io.save(saved)
        pending = saved
        try await finishDeviceApproval(store: store, owner: owner)
    }

    private func checkInvitation(_ value: MeshInvitePreview) throws {
        if peerOnly && value.service != "bluefin/device-link/2" && !value.isDeviceRequest {
            throw BluefinError.message("Use a Bluefin device link. To change accounts, sign out first.")
        }
    }

    private func linkDevice(_ preview: MeshInvitePreview) async throws {
        try await BluefinDeviceLinks.shared.receive(preview.code)
        self.preview = nil
        deviceLinked = true
    }

    @discardableResult
    func resume(owner: UUID, store: LibraryStore? = nil) -> Task<Void, Never>? {
        let context = store?.accountContext
        return start(owner: owner) {
            if let context {
                if let bound = self.accountContext, bound != context { throw CancellationError() }
                self.accountContext = context
            }
            if self.pending?.discardRequested == true { try await self.discardSavedRequest(); return }
            if let store { try self.checkAccountContext(store: store, owner: owner) }
            if self.pending?.deviceApprovalLabel != nil {
                guard let store else { return }
                try await self.finishDeviceApproval(store: store, owner: owner)
                return
            }
            if let store, self.pending?.prepared != nil || self.pending?.completion != nil || self.pending?.signupHandle != nil {
                try await self.finish(store: store, owner: owner)
                return
            }
            if self.pending?.begin == nil { try self.io.preflight(); try await self.obtainChallenge() }
            else { try await self.preparePasskey() }
            // Restoration is quiet. Connect and explicit Resume own the native prompt.
            if let store { try await self.authenticatePrepared(store: store, owner: owner) }
        }
    }

    private func settleDeviceApproval() async throws -> MeshPending? {
        guard var saved = pending, let label = saved.deviceApprovalLabel else { throw CancellationError() }
        if saved.completion != nil { return saved }
        guard let code = saved.code else {
            throw BluefinError.message("Your protected device approval could not be restored.")
        }
        let result = try await io.deviceApproval([
            "code": code, "deviceSeed": saved.identity.deviceSeed,
            "requestId": saved.identity.finishRequestId, "deviceLabel": label])
        if result.kind == "unavailable" {
            try io.clear()
            pending = nil; preview = nil
            problem = "This approval is unavailable. Show a new request code on this device."
            return nil
        }
        guard result.kind == "session", let completion = result.session,
              completion.kind == "session", let address = result.serverAddress else {
            throw BluefinError.message("The server returned an incomplete device approval.")
        }
        saved.completion = completion
        saved.deviceApprovalAddress = address
        saved.code = nil
        try io.save(saved)
        pending = saved
        return saved
    }

    private func finishDeviceApproval(store: LibraryStore, owner: UUID) async throws {
        try checkAccountContext(store: store, owner: owner)
        if pending?.reconnectTarget == nil, store.session != nil || store.preview {
            throw BluefinError.message("Sign out before resuming a connection to another library.")
        }
        let context = store.accountContext
        guard let saved = try await settleDeviceApproval(), let completion = saved.completion else { return }
        guard store.accountContext == context else { throw CancellationError() }
        try checkAccountContext(store: store, owner: owner)
        try await complete(completion, saved: saved, store: store, owner: owner)
    }

    private func obtainChallenge() async throws {
        guard var saved = pending, let code = saved.code else {
            throw BluefinError.message("Paste or scan a new connection invitation.")
        }
        guard saved.reconnectTarget?.acceptsInvitation(code) != false else {
            throw BluefinError.message("The saved invitation does not match your signed-in account.")
        }
        var fields: [String: Any] = [
            "code": code, "deviceSeed": saved.identity.deviceSeed,
            "requestId": saved.identity.beginRequestId, "deviceLabel": deviceLabel]
        if let name = saved.accountName { fields["accountName"] = name }
        let begin = try await io.begin(fields)
        saved.begin = begin
        // Begin has spent the invitation. Its secret is no longer needed.
        saved.code = nil
        try self.io.save(saved)
        pending = saved
        preview = nil
        try Task.checkCancellation()
        try await preparePasskey()
    }

    private var deviceLabel: String {
        #if os(tvOS)
        "Bluefin Apple TV"
        #elseif targetEnvironment(macCatalyst)
        "Bluefin Mac"
        #elseif os(visionOS)
        "Bluefin Vision"
        #else
        "Bluefin Apple"
        #endif
    }

    private func preparePasskey(password: String? = nil) async throws {
        guard let saved = pending, let begin = saved.begin,
              saved.signupHandle == nil, saved.completion == nil, saved.prepared == nil,
              saved.discardRequested != true else { return }
        try io.preflight()
        if let target = saved.reconnectTarget {
            guard target.isBoundToIssuedInvitation, target.matches(origin: begin.apiOrigin) else {
                throw BluefinError.message("Use Connect this device from your signed-in account. Cancel this saved attempt before starting another.")
            }
        }
        var fields: [String: Any] = ["deviceSeed": saved.identity.deviceSeed,
            "serverAddress": begin.serverAddress.foundation, "challengeId": begin.challengeId]
        if let password { fields["password"] = password }
        let options = try await io.passkeyOptions(fields)
        try Task.checkCancellation()
        try io.validatePasskey(options, begin.serverAddress)
        passkeyOptions = options
    }

    @discardableResult
    func verifyAccount(password: String, store: LibraryStore, owner: UUID) -> Task<Void, Never>? {
        guard passkeyOptions?.kind == "account_verification", !password.isEmpty,
              password.utf8.count <= 512 else { return nil }
        return start(owner: owner) {
            try self.checkAccountContext(store: store, owner: owner)
            // The password exists only during this mesh request, never in the journal.
            try await self.preparePasskey(password: password)
            try await self.authenticatePrepared(store: store, owner: owner)
        }
    }

    private func checkAccountContext(store: LibraryStore, owner: UUID) throws {
        try Task.checkCancellation()
        guard ownsPresentation(owner), !store.signingOut,
              accountContext == nil || accountContext == store.accountContext else { throw CancellationError() }
        if pending?.reconnectTarget == nil {
            try store.requireNativeConnectionEntry(context: store.accountContext)
        }
        if let target = pending?.reconnectTarget {
            guard target.isBoundToIssuedInvitation else {
                throw BluefinError.message("Use Connect this device from your signed-in account. Cancel this saved attempt before starting another.")
            }
            guard reconnectContext == store.accountContext, let session = store.session,
                  target.represents(session) else { throw CancellationError() }
        }
    }

    private func authenticatePrepared(store: LibraryStore, owner: UUID, allowPasskeyRecovery: Bool = true) async throws {
        try checkAccountContext(store: store, owner: owner)
        if pending?.prepared != nil {
            try await finish(store: store, owner: owner, allowPasskeyRecovery: allowPasskeyRecovery); return
        }
        guard let options = passkeyOptions, let begin = pending?.begin else {
            throw BluefinError.message("Resume the saved connection first.")
        }
        if options.kind == "account_verification" { return }
        let credential: MeshJSON
        if let authenticate = io.authenticate { credential = try await authenticate(options) }
        else { credential = try await passkey.authenticate(options, serverAddress: begin.serverAddress) }
        try checkAccountContext(store: store, owner: owner)
        try await finish(store: store, owner: owner, credential: credential, allowPasskeyRecovery: allowPasskeyRecovery)
    }

    /// Retain the original device key and exact Finish while recovering a lost reply.
    func finishAfterApproval(store: LibraryStore, owner: UUID) {
        start(owner: owner) {
            if self.pending?.deviceApprovalLabel != nil {
                try await self.finishDeviceApproval(store: store, owner: owner)
            } else {
                try await self.finish(store: store, owner: owner)
            }
        }
    }

    private func finish(store: LibraryStore, owner: UUID, credential: MeshJSON? = nil,
                        allowPasskeyRecovery: Bool = true) async throws {
        guard var saved = pending, let begin = saved.begin else {
            throw BluefinError.message("Resume the saved connection first.")
        }
        guard saved.discardRequested != true else {
            try await discardSavedRequest(); return
        }
        if let completion = saved.completion {
            try await complete(completion, saved: saved, store: store, owner: owner)
            return
        }
        if let handle = saved.signupHandle {
            let status: MeshSignupStatus = try await RustBridge.call("meshStatus", fields: [
                "deviceSeed": saved.identity.deviceSeed,
                "serverAddress": begin.serverAddress.foundation, "handle": handle])
            guard let completion = status.session else {
                problem = status.state == "pending"
                    ? "Your request is waiting for approval. Check again after the administrator approves it."
                    : "This signup request is no longer available."
                return
            }
            try await complete(completion, saved: saved, store: store, owner: owner)
            return
        }
        if saved.prepared == nil {
            guard let credential else {
                throw BluefinError.message("Resume your connection to confirm your Bluefin passkey.")
            }
            let prepared = try await io.prepareFinish([
                "deviceSeed": saved.identity.deviceSeed, "requestId": saved.identity.finishRequestId,
                "challengeId": begin.challengeId, "deviceProofMessage": begin.deviceProofMessage,
                "passkeyResponse": credential.foundation])
            try Task.checkCancellation()
            saved.prepared = prepared
            // Persist the exact signature before sending. A retry must not re-sign.
            try self.io.save(saved)
            pending = saved
        }
        guard let prepared = saved.prepared else { throw CancellationError() }
        let completion = try await io.finish([
            "deviceSeed": saved.identity.deviceSeed, "serverAddress": begin.serverAddress.foundation,
            "request": prepared.request.foundation])
        if completion.kind == "finish_rejected" {
            guard try await recoverRejectedFinish(completion, saved: saved) else { return }
            try checkAccountContext(store: store, owner: owner)
            try await preparePasskey()
            if allowPasskeyRecovery {
                try await authenticatePrepared(store: store, owner: owner, allowPasskeyRecovery: false)
            } else {
                problem = "Your account changed again while connecting. Resume the connection to confirm it."
            }
            return
        }
        if completion.kind == "signup", let handle = completion.handle {
            saved.signupHandle = handle
            saved.prepared = nil
            try self.io.save(saved)
            pending = saved
            passkeyOptions = nil
            try Task.checkCancellation()
            problem = "Your request is waiting for administrator approval."
            return
        }
        try await complete(completion, saved: saved, store: store, owner: owner)
    }

    /// A durable, exact-request no-grant acknowledgement is the only authority
    /// to retire a sent Finish. Generic failures keep its exact bytes for replay.
    private func recoverRejectedFinish(_ result: MeshCompletion, saved: MeshPending) async throws -> Bool {
        guard result.kind == "finish_rejected", let prepared = saved.prepared, let begin = saved.begin,
              saved.completion == nil, saved.signupHandle == nil,
              result.id == nil, result.handle == nil, result.userId == nil,
              result.requestId == saved.identity.finishRequestId,
              result.challengeId == begin.challengeId,
              let hash = result.requestHash, MeshServerIdentity.valid(hash),
              let reason = result.reason, stillOwnsPreparedFinish(saved) else {
            throw BluefinError.message("The connection outcome is unconfirmed. Retry this saved request.")
        }
        // Shared Rust parses the exact typed request and checks its canonical
        // fingerprint, request ID and challenge again at this mutation boundary.
        try await io.validateFinishRejection(prepared, result)
        guard stillOwnsPreparedFinish(saved) else { throw CancellationError() }
        let expired = begin.expiresAtUnixMs <= io.nowMilliseconds()
        if saved.discardRequested == true || expired || reason == .accountUnavailable || reason == .claimExpired {
            try io.clear()
            pending = nil; preview = nil; passkeyOptions = nil
            if saved.discardRequested == true { problem = nil }
            else if reason == .accountUnavailable {
                problem = "This account no longer permits this connection. Ask your Bluefin administrator for help."
            } else { problem = "This connection code expired. Ask for a new code." }
            return false
        }

        let requestId = try await io.newFinishRequestId()
        guard MeshServerIdentity.valid(requestId), requestId != saved.identity.finishRequestId,
              requestId != saved.identity.beginRequestId, stillOwnsPreparedFinish(saved) else {
            throw BluefinError.message("The connection could not prepare a fresh request. Resume to try again.")
        }
        var next = saved
        next.identity = MeshIdentity(deviceSeed: saved.identity.deviceSeed, deviceId: saved.identity.deviceId,
            beginRequestId: saved.identity.beginRequestId, finishRequestId: requestId)
        next.prepared = nil
        // This commit precedes another Options request or native prompt. Failure
        // leaves the rejected operation intact so its durable outcome can replay.
        try io.save(next)
        pending = next
        passkeyOptions = nil
        try Task.checkCancellation()
        return true
    }

    private func stillOwnsPreparedFinish(_ saved: MeshPending) -> Bool {
        guard let current = pending else { return false }
        return current.identity.deviceSeed == saved.identity.deviceSeed &&
            current.identity.deviceId == saved.identity.deviceId &&
            current.identity.beginRequestId == saved.identity.beginRequestId &&
            current.identity.finishRequestId == saved.identity.finishRequestId &&
            current.begin?.challengeId == saved.begin?.challengeId &&
            current.begin?.serverAddress == saved.begin?.serverAddress &&
            current.prepared?.request == saved.prepared?.request &&
            current.discardRequested == saved.discardRequested &&
            current.reconnectTarget == saved.reconnectTarget &&
            current.completion == nil && current.signupHandle == nil
    }

    private func complete(_ completion: MeshCompletion, saved: MeshPending, store: LibraryStore, owner: UUID) async throws {
        guard completion.kind == "session", let id = completion.id,
              let userId = completion.userId,
              let address = saved.begin?.serverAddress ?? saved.deviceApprovalAddress,
              let origin = saved.begin?.apiOrigin ?? completion.apiOrigin else {
            throw BluefinError.message("The server returned an incomplete connection.")
        }
        var settled = saved
        settled.completion = completion
        try self.io.save(settled)
        pending = settled
        try checkAccountContext(store: store, owner: owner)
        let connection = MeshSavedSession(serverAddress: address, sessionId: id,
            deviceSeed: saved.identity.deviceSeed, apiOrigin: origin,
            deviceId: saved.identity.deviceId, userId: userId)
        try await io.acceptSession(store, connection, completion.username ?? "Your account",
            saved.reconnectTarget, reconnectContext)
        try self.io.clear()
        pending = nil; preview = nil; passkeyOptions = nil
    }

    @discardableResult
    func discard(owner: UUID) -> Task<Void, Never>? {
        start(owner: owner) { try await self.discardSavedRequest() }
    }

    /// A sent Finish may have committed even when its reply was lost. Preserve
    /// the exact operation and key until reconciliation can retain a revocation.
    private func discardSavedRequest() async throws {
        guard var saved = pending else { return }
        saved.discardRequested = true
        try self.io.save(saved)
        pending = saved
        passkeyOptions = nil
        if saved.completion == nil, let begin = saved.begin {
            if let prepared = saved.prepared, saved.signupHandle == nil {
                let result = try await io.finish([
                    "deviceSeed": saved.identity.deviceSeed,
                    "serverAddress": begin.serverAddress.foundation, "request": prepared.request.foundation])
                if result.kind == "finish_rejected" {
                    _ = try await recoverRejectedFinish(result, saved: saved)
                    return
                }
                if result.kind == "signup", let handle = result.handle {
                    saved.signupHandle = handle
                    // Retain the exact Finish as recovery evidence as well.
                } else if result.kind == "session" {
                    saved.completion = result
                } else { throw BluefinError.message("The connection outcome is unconfirmed. Retry this saved request.") }
                try self.io.save(saved)
                pending = saved
                try Task.checkCancellation()
            }
            if saved.completion == nil, let handle = saved.signupHandle {
                let status: MeshSignupStatus = try await RustBridge.call("meshStatus", fields: [
                    "deviceSeed": saved.identity.deviceSeed,
                    "serverAddress": begin.serverAddress.foundation, "handle": handle])
                if let completion = status.session {
                    saved.completion = completion
                    try self.io.save(saved)
                    pending = saved
                    try Task.checkCancellation()
                } else if status.state != "denied" {
                    throw BluefinError.message("This request may still be approved. Its protected cleanup key is retained. Ask the administrator to deny it, or check again to finish disconnecting.")
                }
            }
        }
        if saved.deviceApprovalLabel != nil {
            guard let settled = try await settleDeviceApproval() else { return }
            saved = settled
        }
        if let result = saved.completion {
            guard result.kind == "session", let id = result.id, let user = result.userId,
                  let address = saved.begin?.serverAddress ?? saved.deviceApprovalAddress,
                  let origin = saved.begin?.apiOrigin ?? result.apiOrigin else {
                throw BluefinError.message("The connection outcome is unconfirmed. Retry this saved request.")
            }
            let connection = MeshSavedSession(serverAddress: address, sessionId: id,
                deviceSeed: saved.identity.deviceSeed, apiOrigin: origin,
                deviceId: saved.identity.deviceId, userId: user)
            try await MeshRevocationQueue.shared.prepareConnection(connection)
            try MeshSessionVault.clear(reference: id)
        }
        try self.io.clear()
        pending = nil; preview = nil; passkeyOptions = nil; problem = nil
        Task { await MeshRevocationQueue.shared.retry() }
    }

    @discardableResult
    private func start(owner: UUID, _ operation: @escaping @MainActor () async throws -> Void) -> Task<Void, Never>? {
        guard ownsPresentation(owner), !busy else { return nil }
        busy = true; problem = nil
        work = Task {
            defer {
                busy = false; work = nil
                if !presentationAttached {
                    accountContext = nil
                    approvalContext = nil; approvalInvitation = nil; approvedDeviceLabel = nil; deviceRequest = nil
                    preview = nil; passkeyOptions = nil; problem = nil; deviceLinked = false
                    presentationOwner = nil
                }
            }
            do { try Task.checkCancellation(); try await operation() }
            catch is CancellationError {}
            catch { if ownsPresentation(owner) { problem = error.localizedDescription } }
        }
        return work
    }

    func releasePresentation(_ owner: UUID) {
        guard ownsPresentation(owner) else { return }
        presentationAttached = false
        work?.cancel()
        // Only the presenting window may clear input or cancel its native sheet.
        // Resumable device state stays in the protected pending slot.
        preview = nil; passkeyOptions = nil; problem = nil; deviceLinked = false
        approvalContext = nil; approvalInvitation = nil; approvedDeviceLabel = nil; deviceRequest = nil
        passkey.cancel()
        passkey.usePresentationWindow(nil)
        // Cancellation cannot release an in-flight FFI operation. Its completion
        // returns the claim; a second window must wait before touching saved state.
        if !busy { presentationOwner = nil; accountContext = nil }
    }
}

struct MeshPairingPresentation: Identifiable {
    let id = UUID()
    var code: String?
    var target: MeshReconnectTarget? = nil
    var context: UUID? = nil
    var peerOnly = false
}

struct MeshPairingView: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var model = MeshPairingModel.shared
    @EnvironmentObject private var nearby: MeshNearbyBrowser
    @State private var code = ""
    @State private var password = ""
    @State private var accountName = ""
    @State private var importing = false
    @State private var camera = false
    @State private var photos = false
    @State private var selectedNearby: MeshNearbyServer?
    @StateObject private var inputHandoff = MeshInputHandoff()
    @State private var inputOwner: MeshInputHandoff.Owner?
    @State private var presentationID = UUID()
    @State private var visible = false
    @State private var restored = false
    var initialCode: String? = nil
    var reconnectTarget: MeshReconnectTarget? = nil
    var reconnectContext: UUID? = nil
    var peerOnly = false

    var body: some View {
        BluefinNavigation {
            Form {
                if !model.ownsPresentation(presentationID) {
                    Section {
                        Text("A connection is open in another Bluefin window. Finish or close it to continue here.")
                    }
                } else if store.requiresNativeReconnect {
                    Section("Reconnect your library") {
                        Text("Your saved connection uses an older sign-in method. Disconnect it on this device, then use a Bluefin code or QR image.")
                        Text("Its remote sign-out stays unconfirmed. The new code chooses the library to connect.")
                            .font(.footnote).foregroundStyle(.secondary)
                        Button("Reconnect saved library") {
                            Task {
                                if await store.prepareNativeReconnect() { claimPresentation() }
                            }
                        }.disabled(store.signingOut || model.busy)
                    }
                } else if restored {
                    if let request = model.deviceRequest {
                        Section("Approve this device") {
                            Text("Show this request in Bluefin Connect on your NAS or a device already connected to your library.")
                            BluefinQrCode(text: request.link, expiresAt: request.expiration,
                                compactControls: true, maximumArtworkWidth: 420, connectionCode: request.code)
                                .accessibilityIdentifier("bluefinInlineDeviceRequest")
                            Text("Approve the device there, then scan or enter its approval code below. Your Bluefin device key is saved automatically on this device.")
                                .font(.footnote).foregroundStyle(.secondary)
                            Button("Refresh request code") {
                                model.refreshDeviceRequest(store: store, owner: presentationID)
                            }.disabled(model.busy)
                        }
                    }
                    if let issued = model.approvalInvitation {
                        Section("Finish connecting the device") {
                            Text("Scan or enter this approval code on \(model.approvedDeviceLabel ?? "the receiving device").")
                            BluefinQrCode(text: issued.link, expiresAt: issued.expiration,
                                compactControls: true, maximumArtworkWidth: 420, connectionCode: issued.code)
                                .accessibilityIdentifier("bluefinDeviceApprovalCode")
                            Text("This code works only for the device you approved.")
                                .font(.footnote).foregroundStyle(.secondary)
                            Button("Connect another device") { model.chooseAnotherCode(owner: presentationID) }
                        }
                    } else if let pending = model.pending {
                        Section("Connect your account") {
                            Text("This invitation is reserved for this device. You can resume without using the invitation again.")
                            if pending.discardRequested == true {
                                Button("Finish discarding connection") { model.discard(owner: presentationID) }.disabled(model.busy)
                                Text("The protected request is retained until its server outcome can be checked.")
                                    .font(.footnote).foregroundStyle(.secondary)
                            } else if pending.begin == nil {
                                Button("Resume connection") { model.resume(owner: presentationID, store: store) }.disabled(model.busy)
                            } else if pending.completion != nil {
                                Button("Open connected library") { model.finishAfterApproval(store: store, owner: presentationID) }.disabled(model.busy)
                            } else if pending.signupHandle != nil {
                                Button("Check approval") { model.finishAfterApproval(store: store, owner: presentationID) }.disabled(model.busy)
                            } else {
                                if model.passkeyOptions?.kind == "account_verification" {
                                    Text("Confirm your existing account to create its Bluefin passkey.")
                                    Text("If you do not know this account’s password, use account recovery or ask your Bluefin administrator before continuing. Your existing passkeys are kept.")
                                        .font(.footnote).foregroundStyle(.secondary)
                                    if let username = model.passkeyOptions?.username { Text(username).font(.headline) }
                                    SecureField("Account password", text: $password)
                                        .textContentType(.password)
                                        .accessibilityIdentifier("meshAccountPassword")
                                    Button("Continue") {
                                        let submitted = password
                                        password = ""
                                        model.verifyAccount(password: submitted, store: store, owner: presentationID)
                                    }.disabled(model.busy || password.isEmpty || password.utf8.count > 512)
                                } else {
                                    Text("Your device confirms or creates your Bluefin passkey here.")
                                        .font(.footnote).foregroundStyle(.secondary)
                                    Button("Resume connection") { model.resume(owner: presentationID, store: store) }.disabled(model.busy)
                                }
                            }
                            if pending.discardRequested != true {
                                Button("Cancel connection") { model.discard(owner: presentationID) }.disabled(model.busy)
                            }
                            Text("Discarding does not make the old invitation reusable.").font(.footnote).foregroundStyle(.secondary)
                        }
                    } else if let preview = model.preview {
                        Section(preview.isDeviceRequest ? "Approve device" : "Ready to connect") {
                            if preview.isDeviceRequest {
                                Text(preview.deviceLabel ?? "Bluefin device").font(.headline)
                                Text("Allow this device to connect to your Bluefin library?")
                                Button("Approve device") { model.approveDevice(store: store, owner: presentationID) }
                                    .disabled(model.busy || store.session == nil || store.signingOut)
                                    .accessibilityIdentifier("bluefinApproveDevice")
                            } else {
                                Text(preview.service == "bluefin/device-link/2"
                                 ? "Link this device to Bluefin"
                                 : preview.intent == "signup" ? "Request your own account" : "Connect to your existing account")
                            if preview.intent == "signup" {
                                TextField("Account name", text: $accountName).bluefinAddressInput()
                                    .accessibilityIdentifier("meshAccountName")
                            }
                            Button(preview.intent == "signup" ? "Continue" : "Connect") {
                                code = ""
                                model.begin(accountName: accountName, store: store, owner: presentationID)
                            }
                                .disabled(model.busy || (preview.intent == "signup" && accountName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty))
                                .accessibilityIdentifier("meshBegin")
                            }
                            Button("Use another code") {
                                code = ""
                                model.chooseAnotherCode(owner: presentationID)
                            }.disabled(model.busy)
                        }
                    } else {
                        Section("Scan or enter a code") {
                            if reconnectTarget != nil {
                                Text("Use Connect this device in Bluefin Connect to keep this signed-in library. Sign out first to connect a different account.")
                            }
                            Text(store.session == nil
                                 ? "Show your device request in Bluefin Connect. Approve it on your server or a connected device, then scan or enter the approval code here."
                                 : "Show Bluefin Connect on the device you want to add, then scan or enter its request code here.")
                            #if os(iOS) && !targetEnvironment(macCatalyst)
                            Button("Scan QR code") { if beginImageSelection() { camera = true } }.disabled(model.busy || inputOwner != nil)
                            Button("Choose photo or screenshot") { if beginImageSelection() { photos = true } }.disabled(model.busy || inputOwner != nil)
                            #endif
                            TextField("Connection code", text: $code).bluefinAddressInput()
                                .accessibilityIdentifier("meshConnectionCode")
                                .disabled(model.busy || inputOwner != nil)
                            Button("Connect") {
                                model.decode(code, owner: presentationID, linkAutomatically: true, store: store)
                            }
                            .disabled(model.busy || inputOwner != nil || code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            .accessibilityIdentifier("meshSubmitCode")
                            #if !os(tvOS)
                            Button("Paste code") {
                                if let value = UIPasteboard.general.string { code = value; model.decode(value, owner: presentationID, linkAutomatically: true, store: store) }
                            }.disabled(model.busy || inputOwner != nil)
                            Button("Open QR image") { if beginImageSelection() { importing = true } }.disabled(model.busy || inputOwner != nil)
                            #endif
                        }
                        if reconnectTarget == nil, !nearby.servers.isEmpty {
                            Section("Nearby Bluefin installations") {
                                ForEach(nearby.servers) { server in
                                    Button { selectedNearby = server } label: {
                                        HStack {
                                            Label(server.name, systemImage: "network")
                                            Spacer()
                                            Image(systemName: "chevron.right")
                                        }
                                    }
                                    .disabled(model.busy)
                                    .accessibilityHint("Show ways to connect to this installation")
                                }
                                Text("Choose an installation to see how to connect.")
                                    .font(.footnote).foregroundStyle(.secondary)
                            }
                        }
                    }
                } else {
                    Section {
                        Button("Retry saved connection") { claimPresentation() }.disabled(model.busy)
                            .accessibilityIdentifier("meshRetrySavedConnection")
                        if model.pending != nil {
                            Button("Discard saved request") {
                                model.discard(owner: presentationID)
                            }.disabled(model.busy)
                        }
                    }
                    .listRowBackground(BluefinStyle.background)
                }
                if model.ownsPresentation(presentationID), model.deviceLinked {
                    Label("Device linked", systemImage: "checkmark.circle")
                        .accessibilityIdentifier("bluefinDeviceLinked")
                }
                if model.ownsPresentation(presentationID), model.busy { ProgressView("Connecting securely") }
                if model.ownsPresentation(presentationID), let problem = model.problem {
                    Text(problem).foregroundStyle(BluefinStyle.secondaryText)
                        .accessibilityIdentifier("meshPairingError")
                        .listRowBackground(BluefinStyle.background)
                }
            }
            .bluefinScreenSurface()
            .tint(BluefinStyle.accent)
            .navigationTitle("Bluefin Connect")
            .toolbar { ToolbarItem(placement: .primaryAction) { Button("Done") { close() } } }
        }
        .background(MeshPairingWindow { model.bindPresentationWindow($0, owner: presentationID) }
            .frame(width: 0, height: 0))
        .task {
            nearby.setPairingVisible(true, id: presentationID)
            visible = true
            claimPresentation()
        }
        .task(id: model.approvalInvitation?.handle) { await model.expireDeviceApproval(owner: presentationID) }
        .onChange(of: store.accountContext) { _ in close() }
        .onChange(of: model.presentationOwner) { if $0 == nil { claimPresentation() } }
        .onChange(of: model.busy) { if !$0, !restored, model.pending == nil { claimPresentation() } }
        .onChange(of: store.signedIn) { if $0 { close() } }
        .onChange(of: store.session?.meshSessionId) { if $0 != nil, reconnectTarget != nil { close() } }
        .sheet(item: $selectedNearby) { server in
            BluefinNavigation {
                Form {
                    Section {
                        Label(server.name, systemImage: "network").font(.headline)
                        Text("Open Bluefin Connect on this installation and scan or enter its one-use code here.")
                        Text("A nearby name is a discovery hint. The connection code verifies which installation you connect to.")
                            .font(.footnote).foregroundStyle(.secondary)
                    }
                    Section {
                        Button("Use a connection code") { selectedNearby = nil }
                    }
                }
                .bluefinScreenSurface()
                .navigationTitle("Connect to " + server.name)
                .toolbar { ToolbarItem(placement: .primaryAction) { Button("Done") { selectedNearby = nil } } }
            }
        }
        .onDisappear {
            nearby.setPairingVisible(false, id: presentationID)
            visible = false; code = ""; password = ""; accountName = ""
            inputHandoff.retire(presentationID)
            model.releasePresentation(presentationID)
        }
        #if !os(tvOS)
        .sheet(isPresented: $importing, onDismiss: { [owner = inputOwner] in consumeSelectedInput(owner) }) {
            if let owner = inputOwner {
                MeshDocumentPicker { result in
                    guard ownsInput(owner) else { return }
                    switch result {
                    case .success(let bytes): _ = inputHandoff.receive(.image(bytes), from: owner)
                    case .failure(let error):
                        if !(error is CancellationError) { model.reportProblem(error.localizedDescription, owner: presentationID) }
                    }
                    importing = false
                }
            }
        }
        #endif
        #if os(iOS) && !targetEnvironment(macCatalyst)
        .sheet(isPresented: $camera, onDismiss: { [owner = inputOwner] in consumeSelectedInput(owner) }) {
            if let owner = inputOwner {
                MeshCameraScanner { value in
                    guard ownsInput(owner) else { return }
                    _ = inputHandoff.receive(.code(value), from: owner)
                    camera = false
                } failure: { message in
                    guard ownsInput(owner) else { return }
                    model.reportProblem(message, owner: presentationID)
                    camera = false
                }
            }
        }
        .sheet(isPresented: $photos, onDismiss: { [owner = inputOwner] in consumeSelectedInput(owner) }) {
            if let owner = inputOwner {
                MeshPhotoPicker { result in
                    guard ownsInput(owner) else { return }
                    switch result {
                    case .success(let bytes): _ = inputHandoff.receive(.image(bytes), from: owner)
                    case .failure(let error):
                        if !(error is CancellationError) { model.reportProblem(error.localizedDescription, owner: presentationID) }
                    }
                    photos = false
                }
            }
        }
        #endif
    }

    private func beginImageSelection() -> Bool {
        guard inputOwner == nil, !model.busy, visible, model.ownsPresentation(presentationID) else { return false }
        inputOwner = inputHandoff.begin(presentation: presentationID, account: store.accountContext)
        return true
    }

    private func ownsInput(_ owner: MeshInputHandoff.Owner) -> Bool {
        visible && model.ownsPresentation(presentationID) && owner.presentation == presentationID &&
            owner.account == store.accountContext && inputHandoff.owns(owner)
    }

    private func consumeSelectedInput(_ capturedOwner: MeshInputHandoff.Owner?) {
        guard !camera, !photos, !importing, let owner = capturedOwner, inputOwner == owner else { return }
        inputOwner = nil
        let selected = inputHandoff.dismissed(owner, presentation: presentationID, account: store.accountContext)
        guard visible, model.ownsPresentation(presentationID), let selected else { return }
        // SwiftUI calls onDismiss after the picker presentation has ended. No
        // time-based delay and no nested task can race another native sheet.
        switch selected {
        case .code(let value):
            code = value
            model.decode(value, owner: presentationID, linkAutomatically: true, store: store)
        case .image(let bytes):
            model.decodeImage(bytes, owner: presentationID, store: store)
        }
    }

    private func claimPresentation() {
        guard visible, model.claimPresentation(presentationID) else { return }
        restored = model.restore(owner: presentationID, reconnectTarget: reconnectTarget,
            reconnectContext: reconnectContext, peerOnly: peerOnly)
        guard restored, !store.requiresNativeReconnect else { return }
        if model.pending != nil { model.resume(owner: presentationID) }
        else if let initialCode {
            code = initialCode
            model.decode(initialCode, owner: presentationID, linkAutomatically: true, store: store)
        }
    }

    private func close() {
        visible = false; code = ""; password = ""; accountName = ""
        inputHandoff.retire(presentationID)
        model.releasePresentation(presentationID)
        dismiss()
    }
}

enum MeshImageInput {
    static let maximumBytes = 8 * 1024 * 1024
    static func read(_ url: URL) throws -> Data {
        let values = try url.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey])
        guard values.isRegularFile == true, let size = values.fileSize, size > 0, size <= maximumBytes else {
            throw BluefinError.message("Choose a PNG or JPEG image smaller than 8 MiB.")
        }
        let bytes = try Data(contentsOf: url, options: .mappedIfSafe)
        guard !bytes.isEmpty, bytes.count <= maximumBytes else {
            throw BluefinError.message("Choose a PNG or JPEG image smaller than 8 MiB.")
        }
        return bytes
    }
}
