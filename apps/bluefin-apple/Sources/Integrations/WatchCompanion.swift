#if (os(iOS) && !targetEnvironment(macCatalyst)) || os(watchOS)
import Foundation
import Combine
import WatchConnectivity

struct WatchCompanionPermit {
    let generation: UUID
    let pairing: UUID
    let expires: Date
    func accepts(generation: UUID, pairing: UUID, now: Date) -> Bool {
        self.generation == generation && self.pairing == pairing && now < expires
    }
}
/// Watch NAS Connect has no qualified native credential/PQ adapter yet. The
/// shipping boundary admits neither an old bearer grant nor a companion relay.
/// Existing pairing receipts stay in their original vault for future trusted
/// cleanup; an account change never acknowledges their remote revocation.
@MainActor final class WatchCompanion: NSObject, ObservableObject, WCSessionDelegate {
    static let shared = WatchCompanion()
    @Published private(set) var cleanupProblem: String?
    @Published private(set) var retainedCleanupCount = 0
    var remoteGeneration: String? { nil }
    var changed: (() -> Void)?
    #if os(iOS)
    private let owners: PhonePairingLedger
    private var changingAccount = false

    init(owners: PhonePairingLedger? = nil) {
        self.owners = owners ?? PhonePairingLedger(read: PhonePairingVault.load, write: PhonePairingVault.save)
        super.init()
    }

    func beginAccountChange() async throws {
        guard !changingAccount else { throw CancellationError() }
        changingAccount = true
        do { try observeRetainedCleanup() }
        catch { changingAccount = false; throw error }
    }

    func endAccountChange() {
        changingAccount = false
        publish()
    }

    private func observeRetainedCleanup() throws {
        // Read only: neither the old generation nor its proof is reassigned to a
        // new phone account, and no failed/unknown remote effect removes a row.
        retainedCleanupCount = try owners.read().count
        cleanupProblem = retainedCleanupCount == 0 ? nil :
            "Previous Apple Watch connections are retained for cleanup. Their remote sign-out is unconfirmed."
    }
    #endif

    func start() { publish() }

    func ask(_ message: [String: Any]) async throws -> [String: Any] {
        throw WatchFailure.message(WatchNativeConnect.unavailable)
    }

    func publish() {
        #if os(iOS)
        do { try observeRetainedCleanup() }
        catch { cleanupProblem = "Unlock this device to inspect its retained Apple Watch cleanup records." }
        #endif
        // No WatchConnectivity transport is activated, and no credential or
        // replacement-account generation is published to a legacy Watch app.
    }

    /// Also fences any delayed delegate request already queued on the main actor.
    /// This refusal is independent of current vault contents and survives restart.
    func respond(_ message: [String: Any]) async throws -> [String: Any] {
        throw WatchFailure.message(WatchNativeConnect.unavailable)
    }

    nonisolated func session(_ session: WCSession, activationDidCompleteWith activationState: WCSessionActivationState, error: Error?) {}
    nonisolated func session(_ session: WCSession, didReceiveApplicationContext applicationContext: [String: Any]) {}
    nonisolated func session(_ session: WCSession, didReceiveMessage message: [String: Any], replyHandler: @escaping ([String: Any]) -> Void) {
        replyHandler(["error": WatchNativeConnect.unavailable])
    }
    #if os(iOS)
    nonisolated func sessionDidBecomeInactive(_ session: WCSession) {}
    nonisolated func sessionDidDeactivate(_ session: WCSession) {}
    #endif
}
struct WatchChallenge: Decodable {
    var Code: String; var Secret: String; var Authenticated: Bool
    var AppName: String; var DeviceName: String
}
#endif
