import SwiftUI
import CoreGraphics
import UniformTypeIdentifiers
#if canImport(UIKit)
import UIKit
#endif

private struct MeshFinishOperationID: Decodable, Sendable { let requestId: String }

private let freshBuiltInConnectCode = "Create a new Bluefin Connect code on your NAS or connected Bluefin app. This older code requires a sign-in method that Bluefin Connect no longer opens."

/// Boundary effects are injectable so resumed invitations can be checked without
/// changing an account or opening a system authentication sheet.
@MainActor struct MeshPairingIO {
    var decodeImage: @MainActor (Data) async throws -> MeshInvitePreview = { try await RustBridge.decodeMeshImage($0) }
    var installationIdentity: @MainActor () async throws -> MeshIdentity = { try await MeshInstallationIdentity.get() }
    var deviceApproval: @MainActor ([String: Any]) async throws -> MeshDeviceApprovalResult = {
        try await RustBridge.call("meshDeviceEnroll", fields: $0)
    }
    var resolveDeviceApproval: @MainActor ([String: Any]) async throws -> MeshDeviceApprovalResult = {
        try await RustBridge.call("meshDeviceEnrollResolve", fields: $0)
    }
    var validateDeviceApprovalRejection: @MainActor ([String: Any], MeshDeviceApprovalResult) async throws -> Void = { fields, result in
        var input = fields
        input["rejection"] = try JSONSerialization.jsonObject(with: JSONEncoder().encode(result))
        let _: MeshDeviceApprovalResult = try await RustBridge.call("meshDeviceEnrollRejectionValidate", fields: input)
    }
    var issueDeviceApproval: @MainActor (AccountSession, String) async throws -> MeshIssuedInvite = {
        try await RustBridge.call("meshAccountInvite", session: $0, fields: ["deviceRequest": $1])
    }
    var prepareApprovalReturn: @MainActor (MeshIdentity, String) async throws -> MeshApprovalReturnPrepared = { identity, label in
        try await RustBridge.call("meshApprovalReturnPrepare", fields: [
            "deviceSeed": identity.deviceSeed, "deviceLabel": label,
            "lifetimeSeconds": BluefinConnectionCodeWindow.selected.rawValue])
    }
    var listenForApproval: @MainActor (MeshIdentity, MeshApprovalReturnJournal) async throws -> MeshApprovalReturnStatus = { identity, journal in
        var fields: [String: Any] = ["deviceSeed": identity.deviceSeed, "code": journal.request.code,
            "returnNonce": journal.returnNonce]
        if let delivery = journal.delivery {
            fields["savedDelivery"] = try JSONSerialization.jsonObject(with: JSONEncoder().encode(delivery))
        }
        return try await RustBridge.call("meshApprovalReturnListen", fields: fields)
    }
    var approvalReturnStatus: @MainActor (String) async throws -> MeshApprovalReturnStatus = {
        try await RustBridge.call("meshApprovalReturnStatus", fields: ["code": $0])
    }
    var persistApprovalReturn: @MainActor (String, MeshApprovalReturnDelivery) async throws -> MeshApprovalReturnStatus = { code, delivery in
        try await RustBridge.call("meshApprovalReturnPersisted", fields: ["code": code,
            "delivery": try JSONSerialization.jsonObject(with: JSONEncoder().encode(delivery))])
    }
    var cancelApprovalReturn: @MainActor (String) async throws -> MeshApprovalReturnStatus = {
        try await RustBridge.call("meshApprovalReturnCancel", fields: ["code": $0])
    }
    var deliverApproval: @MainActor (MeshIdentity, MeshApprovalDeliveryJournal) async throws -> MeshApprovalDeliveryResult = { identity, journal in
        try await RustBridge.call("meshApprovalReturnDeliver", fields: ["deviceSeed": identity.deviceSeed,
            "requestCode": journal.request.code, "code": journal.invitation.code, "deliveryId": journal.deliveryId])
    }
    var loadReturn: @MainActor () throws -> MeshApprovalReturnJournal? = { try MeshApprovalReturnVault.load(.receiver) }
    var saveReturn: @MainActor (MeshApprovalReturnJournal) throws -> Void = { try MeshApprovalReturnVault.save($0, in: .receiver) }
    var clearReturn: @MainActor () throws -> Void = { try MeshApprovalReturnVault.clear(.receiver) }
    var loadDelivery: @MainActor () throws -> MeshApprovalDeliveryJournal? = { try MeshApprovalReturnVault.load(.sender) }
    var saveDelivery: @MainActor (MeshApprovalDeliveryJournal) throws -> Void = { try MeshApprovalReturnVault.save($0, in: .sender) }
    var clearDelivery: @MainActor () throws -> Void = { try MeshApprovalReturnVault.clear(.sender) }
    var waitForReturnUpdate: @MainActor (UInt64) async throws -> Void = {
        try await Task.sleep(nanoseconds: $0 * 1_000_000_000)
    }
    var begin: @MainActor ([String: Any]) async throws -> MeshBeginResponse = { try await RustBridge.call("meshBegin", fields: $0) }
    // Exact legacy Finish recovery remains injectable, but production never
    // starts another OS credential ceremony or consumes an old login/signup code.
    var preflight: @MainActor () throws -> Void = { throw BluefinError.message(freshBuiltInConnectCode) }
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
    @Published private(set) var approvalReturnState: String?
    @Published private(set) var deliveryPending = false
    private var returnJournal: MeshApprovalReturnJournal?
    private var deliveryJournal: MeshApprovalDeliveryJournal?
    private var approvalWatch: Task<Void, Never>?
    private var approvalWatchID: UUID?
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
            if peerOnly {
                returnJournal = nil
                deliveryJournal = nil
            } else {
                pending = try io.load()
                returnJournal = try (pending?.approvalReturn ?? io.loadReturn())
                deliveryJournal = try io.loadDelivery()
            }
            deliveryPending = deliveryJournal != nil
            approvalInvitation = deliveryJournal?.invitation
            approvedDeviceLabel = deliveryJournal?.request.deviceLabel
            approvalReturnState = nil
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
        if deliveryJournal != nil {
            throw BluefinError.message("Finish or cancel the saved device approval before using another code.")
        }
        if returnJournal != nil { try await cancelWaitingReturn() }
        try Task.checkCancellation()
        guard ownsPresentation(owner), pending == nil,
              context == nil || store?.accountContext == context else { throw CancellationError() }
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
            try await beginDecoded(value, accountName: "", store: store, owner: owner, context: context)
        }
    }

    func chooseAnotherCode(owner: UUID) {
        guard ownsPresentation(owner), !busy, pending == nil else { return }
        if returnJournal != nil || deliveryJournal != nil {
            problem = "Cancel the saved request before using another code."
            return
        }
        preview = nil
        approvalInvitation = nil
        approvedDeviceLabel = nil
        approvalContext = nil
        deviceRequest = nil
        problem = nil
    }

    @discardableResult
    func prepareDeviceRequest(store: LibraryStore, owner: UUID) -> Task<Void, Never>? {
        guard pending == nil, preview == nil, approvalInvitation == nil, deliveryJournal == nil,
              reconnectTarget == nil, !peerOnly, store.session == nil, !store.preview,
              !store.requiresNativeReconnect, !store.signingOut else { return nil }
        let context = store.accountContext
        return start(owner: owner) {
            try await self.showDeviceRequest(store: store, owner: owner, context: context)
        }
    }

    @discardableResult
    func refreshDeviceRequest(store: LibraryStore, owner: UUID) -> Task<Void, Never>? {
        guard deviceRequest != nil else { return nil }
        let context = store.accountContext
        return start(owner: owner) {
            try await self.cancelWaitingReturn()
            try await self.showDeviceRequest(store: store, owner: owner, context: context)
        }
    }

    private func showDeviceRequest(store: LibraryStore, owner: UUID, context: UUID) async throws {
        guard ownsPresentation(owner), pending == nil, deliveryJournal == nil,
              reconnectTarget == nil, !peerOnly else {
            throw CancellationError()
        }
        try store.requireNativeConnectionEntry(context: context)
        let identity = try await io.installationIdentity()
        try Task.checkCancellation()
        guard ownsPresentation(owner), store.accountContext == context, !store.signingOut else {
            throw CancellationError()
        }
        if let journal = returnJournal, journal.cancelled != true,
           journal.request.expiration > .now {
            let status = try await io.listenForApproval(identity, journal)
            try status.requireRequest(journal.request)
            try Task.checkCancellation()
            guard ownsPresentation(owner), store.accountContext == context, !store.signingOut else {
                throw CancellationError()
            }
            deviceRequest = journal.request
            approvalReturnState = status.state
            preview = nil
            startApprovalWatch(store: store, owner: owner, context: context)
            return
        }
        if returnJournal != nil { try await cancelWaitingReturn() }
        let prepared = try await io.prepareApprovalReturn(identity, MeshInstallationIdentity.deviceLabel)
        let request = prepared.request
        _ = try request.requireDeviceRequest()
        guard request.automaticReturn == true, request.service == "bluefin/device-approval-request/2",
              MeshServerIdentity.valid(prepared.returnNonce), prepared.status.state == "waiting",
              prepared.status.delivery == nil else {
            throw BluefinError.message("The device request did not prepare a secure approval return.")
        }
        var journal = MeshApprovalReturnJournal(request: request, returnNonce: prepared.returnNonce)
        if Task.isCancelled || !ownsPresentation(owner) || store.accountContext != context || store.signingOut {
            // The public listener was never shown. Retain cancellation before
            // retiring it, without touching a pending enrollment or device key.
            journal.cancelled = true
            try io.saveReturn(journal)
            returnJournal = journal
            let cancelled = try await io.cancelApprovalReturn(request.code)
            guard cancelled.state == "cancelled" else { throw CancellationError() }
            try io.clearReturn(); returnJournal = nil
            throw CancellationError()
        }
        try io.saveReturn(journal)
        returnJournal = journal
        // The canonical request and return nonce are durable before the QR is visible.
        deviceRequest = request
        approvalReturnState = "waiting"
        preview = nil
        startApprovalWatch(store: store, owner: owner, context: context)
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
            guard request.automaticReturn == true, request.service == "bluefin/device-approval-request/2" else {
                throw BluefinError.message("Show a new device request on the receiving Bluefin app to connect automatically.")
            }
            guard self.deliveryJournal == nil else {
                throw BluefinError.message("Resume or cancel the saved device approval first.")
            }
            let installation = try await self.io.installationIdentity()
            let deliveryID = try await self.io.newFinishRequestId()
            guard MeshServerIdentity.valid(deliveryID) else {
                throw BluefinError.message("The device approval could not allocate a retry identity.")
            }
            try Task.checkCancellation()
            guard self.ownsPresentation(owner), self.approvalContext == context,
                  store.accountContext == context, !store.signingOut else { throw CancellationError() }
            let issued = try await self.io.issueDeviceApproval(session, request.code)
            try Task.checkCancellation()
            guard self.ownsPresentation(owner), self.approvalContext == context,
                  store.accountContext == context, !store.signingOut else { throw CancellationError() }
            guard issued.singleUse, issued.intent == "device_approval",
                  issued.expiration > .now,
                  issued.expiration.timeIntervalSinceNow <= Double(BluefinConnectionCodeWindow.twoHours.rawValue),
                  issued.expiresAtUnixMs <= request.expiresAtUnixMs,
                  !issued.code.isEmpty, issued.code.utf8.count <= 2_048,
                  MeshServerIdentity.valid(issued.handle),
                  issued.hasValidLinks else {
                throw BluefinError.message("The server returned an invalid device approval.")
            }
            let journal = MeshApprovalDeliveryJournal(request: request, invitation: issued,
                deliveryId: deliveryID, installationDeviceId: installation.deviceId,
                issuer: MeshApprovalIssuer(session))
            try self.io.saveDelivery(journal)
            self.deliveryJournal = journal
            self.deliveryPending = true
            self.approvalInvitation = issued
            self.approvedDeviceLabel = label
            self.approvalReturnState = "sending"
            self.preview = nil
            self.startApprovalWatch(store: store, owner: owner, context: context)
            try await self.deliverSavedApproval(store: store, owner: owner, context: context)
        }
    }

    /// A displayed request and a delivered capability have different durability
    /// boundaries. Only the saved enrollment below may acknowledge persistence.
    private func publishSavedReturn(_ journal: MeshApprovalReturnJournal) async throws {
        guard journal.cancelled != true, let delivery = journal.delivery, let enrollment = journal.enrollment,
              let saved = pending, saved.discardRequested != true,
              saved.approvalReturn?.delivery == delivery,
              saved.identity.deviceSeed == enrollment.identity.deviceSeed,
              saved.identity.finishRequestId == enrollment.identity.finishRequestId,
              saved.deviceApprovalLabel == enrollment.deviceLabel,
              saved.code == delivery.code || saved.completion != nil else {
            throw BluefinError.message("Save the exact device connection before acknowledging its approval.")
        }
        let status = try await io.persistApprovalReturn(journal.request.code, delivery)
        try status.requireRequest(journal.request)
        guard status.delivery == delivery, ["persisted", "acknowledged"].contains(status.state) else {
            throw BluefinError.message("The saved device approval could not be confirmed.")
        }
        approvalReturnState = status.state
    }

    private func restoreSavedReturn(_ journal: MeshApprovalReturnJournal) async throws {
        guard journal.cancelled != true,
              journal.delivery == nil || journal.enrollment != nil else {
            throw BluefinError.message("The protected approval journal is incomplete.")
        }
        // Expiry forbids a new listener, but it cannot discard or block the
        // separately durable NAS enrollment/receipt retry.
        if journal.request.expiration <= .now {
            approvalReturnState = "expired"
            return
        }
        let identity = try await io.installationIdentity()
        if let enrollment = journal.enrollment {
            guard identity.deviceSeed == enrollment.identity.deviceSeed,
                  identity.deviceId == enrollment.identity.deviceId else {
                throw BluefinError.message("The saved approval belongs to a different Bluefin installation key.")
            }
        }
        let status = try await io.listenForApproval(identity, journal)
        try status.requireRequest(journal.request)
        if let delivery = journal.delivery {
            guard status.delivery == delivery, ["persisted", "acknowledged", "expired"].contains(status.state) else {
                throw BluefinError.message("The resumed approval differs from its protected receipt.")
            }
        }
        approvalReturnState = status.state
    }

    private func restoreEnrollment(_ journal: MeshApprovalReturnJournal, forCancellation: Bool = false) throws {
        guard pending == nil, journal.cancelled != true || forCancellation, journal.completed != true,
              let delivery = journal.delivery, let enrollment = journal.enrollment else {
            throw BluefinError.message("The protected approval cannot replace an existing connection.")
        }
        try delivery.requireRequest(journal.request)
        let saved = MeshPending(identity: enrollment.identity, code: delivery.code,
            discardRequested: forCancellation ? true : nil,
            deviceApprovalLabel: enrollment.deviceLabel, approvalReturn: journal)
        try io.save(saved)
        pending = saved
    }

    @discardableResult
    func resumeApprovalFlow(store: LibraryStore, owner: UUID, prepareIfMissing: Bool = true) -> Task<Void, Never>? {
        let context = store.accountContext
        return start(owner: owner) {
            guard self.ownsPresentation(owner), store.accountContext == context, !store.signingOut else {
                throw CancellationError()
            }
            if let delivery = self.deliveryJournal {
                guard let session = store.session, delivery.issuer.matches(session), !store.preview else {
                    throw BluefinError.message("Resume this approval from the Bluefin account that issued it, or cancel its delivery.")
                }
                self.approvalInvitation = delivery.invitation
                self.approvedDeviceLabel = delivery.request.deviceLabel
                self.deliveryPending = true
                self.startApprovalWatch(store: store, owner: owner, context: context)
                try await self.deliverSavedApproval(store: store, owner: owner, context: context)
                return
            }
            if self.pending?.deviceApprovalLabel != nil {
                if let bound = self.accountContext, bound != context { throw CancellationError() }
                self.accountContext = context
                self.startApprovalWatch(store: store, owner: owner, context: context)
                if self.pending?.discardRequested == true { try await self.discardSavedRequest() }
                else { try await self.finishDeviceApproval(store: store, owner: owner) }
                return
            }
            if let returned = self.returnJournal {
                if returned.cancelled == true {
                    if self.pending == nil, returned.enrollment != nil, returned.completed != true {
                        try self.restoreEnrollment(returned, forCancellation: true)
                    }
                    if self.pending != nil { try await self.discardSavedRequest() }
                    else { try await self.cancelWaitingReturn() }
                    return
                }
                if returned.request.expiration <= .now, returned.enrollment == nil || returned.completed == true {
                    try await self.cancelWaitingReturn()
                } else {
                    try await self.restoreSavedReturn(returned)
                    try Task.checkCancellation()
                    guard self.ownsPresentation(owner), store.accountContext == context, !store.signingOut else {
                        throw CancellationError()
                    }
                    self.startApprovalWatch(store: store, owner: owner, context: context)
                    if returned.completed != true {
                        try store.requireNativeConnectionEntry(context: context)
                        self.accountContext = context
                        self.deviceRequest = returned.request
                        if returned.enrollment != nil, self.pending == nil { try self.restoreEnrollment(returned) }
                        if self.pending?.approvalReturn != nil {
                            try await self.finishDeviceApproval(store: store, owner: owner)
                        }
                    }
                    return
                }
            }
            if prepareIfMissing, self.pending == nil, self.preview == nil, self.reconnectTarget == nil, !self.peerOnly,
               store.session == nil, !store.preview, !store.requiresNativeReconnect {
                try await self.showDeviceRequest(store: store, owner: owner, context: context)
            }
        }
    }

    @discardableResult
    func pollApprovalReturn(store: LibraryStore, owner: UUID) -> Task<Void, Never>? {
        let context = store.accountContext
        return start(owner: owner) {
            guard self.ownsPresentation(owner), !store.signingOut, store.accountContext == context else {
                throw CancellationError()
            }
            if self.deliveryJournal != nil {
                try await self.deliverSavedApproval(store: store, owner: owner, context: context)
                return
            }
            // A durable NAS operation outlives its temporary approval listener.
            // Reconcile it first, including a lost receipt after BR2 expiry.
            if let saved = self.pending, saved.deviceApprovalLabel != nil {
                if saved.discardRequested == true { try await self.discardSavedRequest(); return }
                try self.checkAccountContext(store: store, owner: owner)
                self.approvalReturnState = "recovering"
                if let returned = saved.approvalReturn {
                    self.returnJournal = returned
                    do {
                        try self.io.saveReturn(returned)
                        try await self.restoreSavedReturn(returned)
                    } catch is CancellationError { throw CancellationError() }
                    catch {
                        // MeshPending already durably owns the exact operation.
                        // A return-listener failure must not suppress its NAS retry.
                        self.approvalReturnState = "recovering"
                    }
                }
                try await self.finishDeviceApproval(store: store, owner: owner)
                return
            }
            guard let returned = self.returnJournal, returned.cancelled != true else { return }
            let status: MeshApprovalReturnStatus
            do {
                status = try await self.io.approvalReturnStatus(returned.request.code)
            } catch {
                try Task.checkCancellation()
                guard self.ownsPresentation(owner), store.accountContext == context, !store.signingOut else {
                    throw CancellationError()
                }
                if returned.request.expiration <= .now {
                    self.approvalReturnState = "expired"
                    throw error
                }
                // Background resource retirement closes only transport. Reopen
                // the exact protected request, never create a new invitation.
                let identity = try await self.io.installationIdentity()
                try Task.checkCancellation()
                guard self.ownsPresentation(owner), store.accountContext == context, !store.signingOut else {
                    throw CancellationError()
                }
                if let enrollment = returned.enrollment {
                    guard identity.deviceSeed == enrollment.identity.deviceSeed,
                          identity.deviceId == enrollment.identity.deviceId else {
                        throw BluefinError.message("The saved approval belongs to another installation key.")
                    }
                }
                status = try await self.io.listenForApproval(identity, returned)
            }
            try status.requireRequest(returned.request)
            try Task.checkCancellation()
            guard self.ownsPresentation(owner), store.accountContext == context, !store.signingOut else {
                throw CancellationError()
            }
            self.approvalReturnState = status.state
            if returned.completed == true {
                if ["acknowledged", "expired"].contains(status.state) {
                    try await self.cancelWaitingReturn()
                    self.approvalReturnState = "connected"
                }
                return
            }
            if status.state == "expired" {
                self.deviceRequest = nil
                self.problem = "The device request expired. Create a new request to continue."
                return
            }
            guard ["received", "persisted", "acknowledged"].contains(status.state),
                  let delivery = status.delivery else { return }
            try store.requireNativeConnectionEntry(context: context)
            let preview = try await self.decodeInvitation(delivery.code)
            try Task.checkCancellation()
            guard self.ownsPresentation(owner), store.accountContext == context, !store.signingOut else {
                throw CancellationError()
            }
            guard preview.intent == "device_approval", preview.service == "bluefin/connect/1",
                  preview.singleUse, preview.accountLinked, preview.code == delivery.code else {
                throw BluefinError.message("The returned code is not a device-bound Bluefin approval.")
            }
            var durable = returned
            durable.delivery = delivery
            self.accountContext = context
            if durable.enrollment != nil {
                try self.restoreEnrollment(durable)
                try await self.publishSavedReturn(durable)
                try await self.finishDeviceApproval(store: store, owner: owner)
            } else {
                try await self.prepareDeviceApproval(preview, store: store, owner: owner,
                    context: context, approvalReturn: durable)
            }
        }
    }

    private func deliverSavedApproval(store: LibraryStore, owner: UUID, context: UUID) async throws {
        guard var journal = deliveryJournal, journal.cancelled != true,
              ownsPresentation(owner), approvalContext == nil || approvalContext == context,
              store.accountContext == context, !store.signingOut, !store.preview,
              let session = store.session, journal.issuer.matches(session) else { throw CancellationError() }
        guard journal.request.expiration > .now, journal.invitation.expiration > .now else {
            approvalReturnState = "expired"
            throw BluefinError.message("This approval expired. Scan a new request from the receiving device.")
        }
        let identity = try await io.installationIdentity()
        try Task.checkCancellation()
        guard ownsPresentation(owner), store.accountContext == context, !store.signingOut,
              identity.deviceId == journal.installationDeviceId,
              let current = store.session, journal.issuer.matches(current) else { throw CancellationError() }
        let result = try await io.deliverApproval(identity, journal)
        try Task.checkCancellation()
        guard ownsPresentation(owner), store.accountContext == context, !store.signingOut,
              deliveryJournal?.deliveryId == journal.deliveryId,
              let currentAfterDelivery = store.session,
              journal.issuer.matches(currentAfterDelivery) else { throw CancellationError() }
        guard result.requestHash == journal.request.requestHash, result.deliveryId == journal.deliveryId,
              MeshServerIdentity.valid(result.approvalHash),
              journal.approvalHash == nil || journal.approvalHash == result.approvalHash,
              ["pending", "persisted", "acknowledged"].contains(result.state) else {
            throw BluefinError.message("The approval delivery does not match its saved request.")
        }
        journal.approvalHash = result.approvalHash
        try io.saveDelivery(journal)
        deliveryJournal = journal
        approvalReturnState = result.state
        if result.state == "acknowledged" {
            try io.clearDelivery()
            deliveryJournal = nil
            deliveryPending = false
        }
    }

    private func startApprovalWatch(store: LibraryStore, owner: UUID, context: UUID) {
        guard approvalWatch == nil else { return }
        let watchID = UUID()
        approvalWatchID = watchID
        approvalWatch = Task { [weak self, weak store] in
            guard let self, let store else { return }
            defer {
                if self.approvalWatchID == watchID {
                    self.approvalWatch = nil; self.approvalWatchID = nil
                }
            }
            var retry = 0
            let delays: [UInt64] = [1, 2, 4, 8, 15, 30]
            do {
                while self.ownsPresentation(owner), store.accountContext == context, !store.signingOut,
                      self.returnJournal != nil || self.deliveryJournal != nil || self.pending?.deviceApprovalLabel != nil {
                    try await self.io.waitForReturnUpdate(delays[retry])
                    try Task.checkCancellation()
                    guard self.ownsPresentation(owner), store.accountContext == context, !store.signingOut else { return }
                    if self.busy { continue }
                    if self.pending?.deviceApprovalLabel == nil,
                       ["expired", "cancelled", "connected"].contains(self.approvalReturnState ?? "") { return }
                    if let work = self.pollApprovalReturn(store: store, owner: owner) {
                        await work.value
                        retry = self.problem == nil ? 0 : min(retry + 1, delays.count - 1)
                    }
                }
            } catch is CancellationError {} catch {
                if self.ownsPresentation(owner) { self.problem = error.localizedDescription }
            }
        }
    }

    private func cancelWaitingReturn() async throws {
        guard var journal = returnJournal else { return }
        guard pending?.approvalReturn == nil,
              journal.enrollment == nil || journal.completed == true else {
            throw BluefinError.message("Resume or cancel the saved connection before replacing its approval request.")
        }
        journal.cancelled = true
        try io.saveReturn(journal)
        returnJournal = journal
        let status = try await io.cancelApprovalReturn(journal.request.code)
        try status.requireRequest(journal.request)
        guard status.state == "cancelled" else {
            throw BluefinError.message("The saved request could not be cancelled. Retry to finish.")
        }
        try io.clearReturn()
        returnJournal = nil; deviceRequest = nil
        approvalReturnState = "cancelled"
    }

    @discardableResult
    func cancelApproval(owner: UUID) -> Task<Void, Never>? {
        start(owner: owner) {
            if var delivery = self.deliveryJournal {
                delivery.cancelled = true
                try self.io.saveDelivery(delivery)
                self.deliveryJournal = delivery
                try self.io.clearDelivery()
                self.deliveryJournal = nil; self.deliveryPending = false
                self.approvalInvitation = nil; self.approvedDeviceLabel = nil
            }
            if self.pending?.approvalReturn != nil {
                try await self.discardSavedRequest()
            } else {
                if let journal = self.returnJournal, journal.enrollment != nil, journal.completed != true {
                    try self.restoreEnrollment(journal, forCancellation: true)
                    try await self.discardSavedRequest()
                } else {
                    try await self.cancelWaitingReturn()
                }
            }
            self.approvalReturnState = nil
            self.problem = nil
        }
    }

    func expireDeviceApproval(owner: UUID) async {
        guard let issued = approvalInvitation else { return }
        do {
            let remaining = max(0, issued.expiration.timeIntervalSinceNow)
            try await Task.sleep(nanoseconds: UInt64(remaining * 1_000_000_000))
            guard ownsPresentation(owner), approvalInvitation?.handle == issued.handle else { return }
            approvalReturnState = "expired"
            problem = "This approval expired. Scan a new request from the receiving device."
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
        guard preview.service == "bluefin/connect/1", preview.accountLinked, preview.singleUse,
              preview.intent == "device_connect" || preview.intent == "device_approval" else {
            throw BluefinError.message(freshBuiltInConnectCode)
        }
        try await prepareDeviceApproval(preview, store: store, owner: owner, context: context)
    }

    private func prepareDeviceApproval(_ preview: MeshInvitePreview, store: LibraryStore,
                                       owner: UUID, context: UUID,
                                       approvalReturn: MeshApprovalReturnJournal? = nil) async throws {
        let installation = try await io.installationIdentity()
        let requestID = try await io.newFinishRequestId()
        try Task.checkCancellation()
        guard ownsPresentation(owner), store.accountContext == context, !store.signingOut else {
            throw CancellationError()
        }
        if reconnectTarget == nil { try store.requireNativeConnectionEntry(context: context) }
        let identity = MeshIdentity(deviceSeed: installation.deviceSeed, deviceId: installation.deviceId,
            beginRequestId: installation.beginRequestId, finishRequestId: requestID)
        var returned = approvalReturn
        returned?.enrollment = MeshApprovalEnrollment(identity: identity, deviceLabel: deviceLabel)
        let saved = MeshPending(identity: identity, code: preview.code,
            reconnectTarget: reconnectTarget, deviceApprovalLabel: deviceLabel, approvalReturn: returned)
        try io.save(saved)
        pending = saved
        deviceRequest = nil
        startApprovalWatch(store: store, owner: owner, context: context)
        if let returned {
            try io.saveReturn(returned)
            returnJournal = returned
            try await publishSavedReturn(returned)
        }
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
                self.startApprovalWatch(store: store, owner: owner, context: store.accountContext)
                if let returned = self.pending?.approvalReturn {
                    self.returnJournal = returned
                    do {
                        try self.io.saveReturn(returned)
                        try await self.restoreSavedReturn(returned)
                    } catch is CancellationError { throw CancellationError() }
                    catch { self.approvalReturnState = "recovering" }
                }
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

    private func enrollmentFields(_ saved: MeshPending) throws -> [String: Any] {
        guard let code = saved.code, let label = saved.deviceApprovalLabel else {
            throw BluefinError.message("Your protected device connection could not be restored.")
        }
        return ["code": code, "deviceSeed": saved.identity.deviceSeed,
            "requestId": saved.identity.finishRequestId, "deviceLabel": label]
    }

    private func stillOwnsDeviceEnrollment(_ saved: MeshPending) -> Bool {
        guard let current = pending else { return false }
        return current.identity.deviceSeed == saved.identity.deviceSeed &&
            current.identity.deviceId == saved.identity.deviceId &&
            current.identity.finishRequestId == saved.identity.finishRequestId &&
            current.code == saved.code && current.deviceApprovalLabel == saved.deviceApprovalLabel &&
            current.discardRequested == saved.discardRequested &&
            current.reconnectTarget == saved.reconnectTarget &&
            current.approvalReturn?.request.code == saved.approvalReturn?.request.code &&
            current.approvalReturn?.returnNonce == saved.approvalReturn?.returnNonce &&
            current.approvalReturn?.delivery == saved.approvalReturn?.delivery &&
            current.completion == nil
    }

    private func retireRejectedDeviceApproval(_ result: MeshDeviceApprovalResult, saved: MeshPending) async throws {
        guard result.kind == "device_enroll_rejected", result.session == nil, result.serverAddress == nil,
              result.requestId == saved.identity.finishRequestId,
              [result.requestHash, result.invitationId, result.deviceFingerprint].allSatisfy({
                  $0.map(MeshServerIdentity.valid) == true
              }), stillOwnsDeviceEnrollment(saved) else {
            throw BluefinError.message("The connection outcome is unconfirmed. Resume the saved request.")
        }
        try await io.validateDeviceApprovalRejection(try enrollmentFields(saved), result)
        guard stillOwnsDeviceEnrollment(saved) else { throw CancellationError() }
        var retired = saved
        retired.enrollmentRejection = result
        retired.approvalReturn?.cancelled = true
        // Save the authoritative terminal outcome before any fallible cleanup.
        // A retry of cleanup can never resend or reconstruct this enrollment.
        try io.save(retired)
        pending = retired
        if let returned = retired.approvalReturn {
            try io.saveReturn(returned)
            returnJournal = returned
            let cancelled = try await io.cancelApprovalReturn(returned.request.code)
            try cancelled.requireRequest(returned.request)
            guard cancelled.state == "cancelled", stillOwnsDeviceEnrollment(retired) else {
                throw BluefinError.message("The retired approval still needs local cleanup. Resume to finish.")
            }
            try io.clearReturn()
            returnJournal = nil
        }
        try io.clear()
        pending = nil; preview = nil; deviceRequest = nil
        approvalReturnState = "cancelled"
        problem = saved.discardRequested == true ? nil :
            "This connection code is unavailable. Create a new code on your NAS or connected Bluefin app."
    }

    private func settleDeviceApproval() async throws -> MeshPending? {
        guard var saved = pending, saved.deviceApprovalLabel != nil else { throw CancellationError() }
        if saved.completion != nil { return saved }
        if let rejected = saved.enrollmentRejection {
            try await retireRejectedDeviceApproval(rejected, saved: saved)
            return nil
        }
        let fields = try enrollmentFields(saved)
        let result: MeshDeviceApprovalResult
        if saved.discardRequested == true { result = try await io.resolveDeviceApproval(fields) }
        else { result = try await io.deviceApproval(fields) }
        if result.kind == "device_enroll_rejected" {
            try await retireRejectedDeviceApproval(result, saved: saved)
            return nil
        }
        guard result.kind == "session", let completion = result.session,
              completion.kind == "session", let address = result.serverAddress,
              stillOwnsDeviceEnrollment(saved) else {
            throw BluefinError.message("The server returned an incomplete device connection.")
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
        guard let options = passkeyOptions, pending?.begin != nil else {
            throw BluefinError.message("Resume the saved connection first.")
        }
        if options.kind == "account_verification" { return }
        let credential: MeshJSON
        if let authenticate = io.authenticate { credential = try await authenticate(options) }
        else { throw BluefinError.message(freshBuiltInConnectCode) }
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
                throw BluefinError.message(freshBuiltInConnectCode)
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
        if var returned = saved.approvalReturn {
            returned.completed = true
            try io.saveReturn(returned)
            returnJournal = returned
        }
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
        if var returned = saved.approvalReturn {
            returned.cancelled = true
            try io.saveReturn(returned)
            returnJournal = returned
            let cancelled = try await io.cancelApprovalReturn(returned.request.code)
            guard cancelled.state == "cancelled" else {
                throw BluefinError.message("The approval listener could not be retired. Retry cancellation.")
            }
        }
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
        if saved.approvalReturn != nil { try io.clearReturn(); returnJournal = nil }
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
                    approvalReturnState = nil; deliveryPending = false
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
        approvalWatch?.cancel(); approvalWatch = nil; approvalWatchID = nil
        work?.cancel()
        // Only the presenting window may clear its input.
        // Resumable device state stays in the protected pending slot.
        preview = nil; passkeyOptions = nil; problem = nil; deviceLinked = false
        approvalContext = nil; approvalInvitation = nil; approvedDeviceLabel = nil; deviceRequest = nil
        approvalReturnState = nil; deliveryPending = false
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
    var automaticallyRequestApproval = true

    @MainActor static func scanner(in store: LibraryStore) -> Self {
        // Fresh devices can receive either a peer link or library access.
        // An existing or quarantined account still requires explicit retirement.
        Self(code: nil, peerOnly: store.session != nil || store.requiresNativeReconnect,
            automaticallyRequestApproval: false)
    }
}

struct MeshPairingView: View {
    @EnvironmentObject private var store: LibraryStore
    @Environment(\.dismiss) private var dismiss
    @ObservedObject private var model = MeshPairingModel.shared
    @EnvironmentObject private var nearby: MeshNearbyBrowser
    @State private var code = ""
    @State private var importing = false
    @State private var camera = false
    @State private var photos = false
    @State private var selectedNearby: MeshNearbyServer?
    @StateObject private var inputHandoff = MeshInputHandoff()
    @State private var inputOwner: MeshInputHandoff.Owner?
    @State private var presentationID = UUID()
    @State private var visible = false
    @State private var restored = false
    @State private var linkedHere = false
    var initialCode: String? = nil
    var reconnectTarget: MeshReconnectTarget? = nil
    var reconnectContext: UUID? = nil
    var peerOnly = false
    var automaticallyRequestApproval = true
    var embedded = false
    var returnToConnect: (() -> Void)? = nil
    var finishConnect: (() -> Void)? = nil

    var body: some View {
        Group {
            if embedded { pairingContent }
            else { BluefinNavigation { pairingContent } }
        }
        .task {
            nearby.setPairingVisible(true, id: presentationID)
            visible = true
            claimPresentation()
        }
        .task(id: model.approvalInvitation?.handle) { await model.expireDeviceApproval(owner: presentationID) }
        .onChange(of: model.deviceLinked) { connected in
            if connected, visible, model.ownsPresentation(presentationID) { linkedHere = true }
        }
        .onChange(of: store.accountContext) { _ in close() }
        .onChange(of: model.presentationOwner) { if $0 == nil { claimPresentation() } }
        .onChange(of: model.busy) { if !$0, !restored, model.pending == nil { claimPresentation() } }
        .onChange(of: store.signedIn) { if $0 { close() } }
        .onChange(of: store.session?.meshSessionId) { if $0 != nil, reconnectTarget != nil { close() } }
        .onDisappear {
            nearby.setPairingVisible(false, id: presentationID)
            visible = false; code = ""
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

    private var pairingContent: some View {
        Form {
            if !model.ownsPresentation(presentationID) {
                Section {
                    Text("A connection is open in another Bluefin window. Finish or close it to continue here.")
                }
            } else if !peerOnly, store.requiresNativeReconnect {
                Section("Reconnect your library") {
                    Text("Reconnect this device with a new Bluefin code.")
                    Text("The previous connection will be removed from this device. Remote sign-out still needs confirmation.")
                        .font(.footnote).foregroundStyle(.secondary)
                    Button("Reconnect saved library") {
                        Task {
                            if await store.prepareNativeReconnect() { claimPresentation() }
                        }
                    }.disabled(store.signingOut || model.busy)
                }
            } else if restored {
                if let request = model.deviceRequest {
                    Section("Connect this device") {
                        Text("Scan this code with Bluefin on a device already connected to your library.")
                        BluefinQrCode(text: request.link, expiresAt: request.expiration,
                            compactControls: true, maximumArtworkWidth: 420, connectionCode: request.code)
                            .accessibilityIdentifier("bluefinInlineDeviceRequest")
                        Text("Approve access there. This device connects automatically.")
                            .font(.footnote).foregroundStyle(.secondary)
                        if model.approvalReturnState == "waiting" { Text("Waiting for approval").foregroundStyle(.secondary) }
                        Button("Refresh code") {
                            model.refreshDeviceRequest(store: store, owner: presentationID)
                        }.disabled(model.busy)
                        Button("Use another code") { model.cancelApproval(owner: presentationID) }.disabled(model.busy)
                    }
                }
                if model.approvalInvitation != nil {
                    Section(model.deliveryPending ? "Connecting the device" : "Approval delivered") {
                        Text(model.approvedDeviceLabel ?? "Bluefin device").font(.headline)
                        Text(model.deliveryPending
                             ? "Bluefin is sending the approval directly. Keep both apps open while the device connects."
                             : "The receiving device saved its approval and can finish connecting.")
                            .font(.footnote).foregroundStyle(.secondary)
                        if model.deliveryPending {
                            Button("Resume delivery") { model.resumeApprovalFlow(store: store, owner: presentationID) }
                                .disabled(model.busy)
                            Button("Cancel delivery") { model.cancelApproval(owner: presentationID) }.disabled(model.busy)
                        } else {
                            Button("Connect another device") { model.chooseAnotherCode(owner: presentationID) }
                        }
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
                            Text("This saved connection uses an older sign-in method. Resume an already-sent request, or cancel it and create a new Bluefin Connect code.")
                                .font(.footnote).foregroundStyle(.secondary)
                            Button("Resume connection") { model.resume(owner: presentationID, store: store) }.disabled(model.busy)
                        }
                        if pending.discardRequested != true {
                            Button("Cancel connection") { model.discard(owner: presentationID) }.disabled(model.busy)
                        }
                        Text("Discarding does not make the old invitation reusable.").font(.footnote).foregroundStyle(.secondary)
                    }
                } else if linkedHere {
                    Section {
                        Label("Device connected", systemImage: "checkmark.circle.fill")
                            .font(.title2.bold()).accessibilityIdentifier("bluefinDeviceLinked")
                        Text("Choose what to share in Devices & sharing.").foregroundStyle(.secondary)
                        Button("Done") { close() }.buttonStyle(.borderedProminent)
                        Button("Connect another device") {
                            linkedHere = false
                            code = ""
                            model.chooseAnotherCode(owner: presentationID)
                        }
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
                                 : "Connect this device to your library")
                            Button("Connect") {
                                code = ""
                                model.begin(store: store, owner: presentationID)
                            }
                            .disabled(model.busy)
                            .accessibilityIdentifier("meshBegin")
                        }
                        Button("Use another code") {
                            code = ""
                            model.chooseAnotherCode(owner: presentationID)
                        }.disabled(model.busy)
                    }
                } else if model.deviceRequest == nil {
                    Section {
                        if reconnectTarget != nil {
                            Text("Reconnect the current library. To use a different account, sign out first.")
                        } else {
                            Text("On the other device, open Bluefin Connect and choose Show my code.")
                                .foregroundStyle(.secondary)
                        }
                        #if os(iOS) && !targetEnvironment(macCatalyst)
                        Button {
                            if beginImageSelection() { camera = true }
                        } label: {
                            Label("Scan QR code", systemImage: "qrcode.viewfinder")
                                .frame(maxWidth: .infinity, minHeight: 44)
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(model.busy || inputOwner != nil)
                        #endif
                    }
                    Section("Enter code") {
                        TextField("Connection code", text: $code).bluefinAddressInput()
                            .accessibilityIdentifier("meshConnectionCode")
                            .disabled(model.busy || inputOwner != nil)
                        Button("Connect") {
                            model.decode(code, owner: presentationID, linkAutomatically: true, store: store)
                        }
                        .disabled(model.busy || inputOwner != nil || code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        .accessibilityIdentifier("meshSubmitCode")
                    }
                    #if !os(tvOS)
                    Section {
                        DisclosureGroup("Photo, screenshot or copied code") {
                            #if os(iOS) && !targetEnvironment(macCatalyst)
                            Button("Choose photo or screenshot") { if beginImageSelection() { photos = true } }
                                .disabled(model.busy || inputOwner != nil)
                            #endif
                            Button("Paste code") {
                                if let value = UIPasteboard.general.string {
                                    code = value
                                    model.decode(value, owner: presentationID, linkAutomatically: true, store: store)
                                }
                            }.disabled(model.busy || inputOwner != nil)
                            Button("Open QR image") { if beginImageSelection() { importing = true } }
                                .disabled(model.busy || inputOwner != nil)
                        }
                    }
                    #endif
                    if store.session == nil, reconnectTarget == nil, !peerOnly {
                        Section {
                            Button("Ask another device for library access") {
                                model.prepareDeviceRequest(store: store, owner: presentationID)
                            }.disabled(model.busy || inputOwner != nil)
                                .accessibilityIdentifier("bluefinShowDeviceRequest")
                        }
                    }
                    if !peerOnly, reconnectTarget == nil, !nearby.servers.isEmpty {
                        Section("Nearby devices") {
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
                            if let selectedNearby {
                                Text("On \(selectedNearby.name), open Bluefin Connect and choose Show my code. Enter or scan that code here.")
                                    .font(.footnote).foregroundStyle(.secondary)
                            }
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
        #if os(tvOS)
        .frame(maxWidth: 1040).frame(maxWidth: .infinity)
        .background(BluefinBackground())
        #endif
        .bluefinConnectControls(back: returnToConnect == nil ? nil : goBack, done: close)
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
        guard restored, peerOnly || !store.requiresNativeReconnect else { return }
        if model.pending?.deviceApprovalLabel != nil { model.resume(owner: presentationID, store: store) }
        else if model.pending != nil { model.resume(owner: presentationID) }
        else if let initialCode {
            code = initialCode
            model.decode(initialCode, owner: presentationID, linkAutomatically: true, store: store)
        } else if !peerOnly {
            model.resumeApprovalFlow(store: store, owner: presentationID,
                prepareIfMissing: automaticallyRequestApproval)
        }
    }

    private func retirePresentation() {
        visible = false; code = ""
        inputHandoff.retire(presentationID)
        model.releasePresentation(presentationID)
    }

    private func goBack() {
        retirePresentation()
        if let returnToConnect { returnToConnect() } else { dismiss() }
    }

    private func close() {
        retirePresentation()
        if let finishConnect { finishConnect() } else { dismiss() }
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
