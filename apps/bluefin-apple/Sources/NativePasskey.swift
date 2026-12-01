import AuthenticationServices
import Foundation
import CryptoKit
import UIKit

/// Public ceremony data comes from the pinned mesh peer. Passwords never enter this value.
struct MeshPasskeyOptions: Decodable, Sendable, Equatable {
    let kind: String
    var username: String?
    let rpId: String
    let origin: String
    let publicKey: MeshJSON
    var accountBindingId: String? = nil
    var expectedUserHandle: String? = nil
}

/// Validate the distribution identity before asking the OS to use its passkeys.
struct MeshNativePasskeyRequest: Sendable {
    let kind: String
    let relyingParty: String
    let challenge: Data
    let userID: Data?
    let name: String?
    let displayName: String?
    let allowedCredentials: [Data]
    let expectedUserHandle: Data

    init(_ options: MeshPasskeyOptions, relyingParty: String, serverAddress: MeshJSON) throws {
        try Self.validateProfile(options, relyingParty: relyingParty)
        expectedUserHandle = try Self.userHandle(options, serverAddress: serverAddress)
        kind = options.kind
        self.relyingParty = relyingParty
        let key = options.publicKey
        challenge = try Self.decode(key["challenge"].string, maximum: 1024)
        guard challenge.count >= 16 else { throw Self.invalid() }
        switch kind {
        case "assertion":
            guard key["rpId"].string == relyingParty,
                  key["userVerification"].string == "required" else { throw Self.invalid() }
            allowedCredentials = try Self.credentials(key["allowCredentials"])
            userID = nil; name = nil; displayName = nil
        case "registration":
            guard key["rp"]["id"].string == relyingParty,
                  key["authenticatorSelection"]["userVerification"].string == "required",
                  case .array(let algorithms) = key["pubKeyCredParams"],
                  algorithms.contains(where: { $0["type"].string == "public-key" && $0["alg"] == .integer(-7) }),
                  let username = key["user"]["name"].string, !username.isEmpty,
                  username.utf8.count <= 512 else { throw Self.invalid() }
            // Native Apple registration is per user handle. The server requests
            // assertion instead when an existing credential needs verification.
            guard try Self.credentials(key["excludeCredentials"]).isEmpty else {
                throw BluefinError.message("Use your existing Bluefin passkey to connect.")
            }
            let requestedUser = try Self.decode(key["user"]["id"].string, maximum: 64)
            guard requestedUser == expectedUserHandle else {
                throw BluefinError.message("This passkey request belongs to a different Bluefin library.")
            }
            userID = requestedUser
            name = username
            displayName = key["user"]["displayName"].string
            allowedCredentials = []
        default:
            throw Self.invalid()
        }
    }

    static func validateRelyingParty(_ relyingParty: String) throws {
        let labels = relyingParty.split(separator: ".", omittingEmptySubsequences: false)
        guard !relyingParty.isEmpty, relyingParty == relyingParty.lowercased(),
              relyingParty.utf8.count <= 253, labels.count >= 2,
              labels.last?.utf8.contains(where: { (97...122).contains($0) }) == true,
              labels.allSatisfy({ label in
                  !label.isEmpty && label.utf8.count <= 63 && label.first != "-" && label.last != "-" &&
                      label.utf8.allSatisfy({ (97...122).contains($0) || (48...57).contains($0) || $0 == 45 })
              }) else {
            throw BluefinError.message("This Bluefin build needs an update to use native passkeys.")
        }
    }

    static func validateProfile(_ options: MeshPasskeyOptions, relyingParty: String) throws {
        try validateRelyingParty(relyingParty)
        guard options.rpId == relyingParty, options.origin == "https://" + relyingParty else {
            throw BluefinError.message("This connection does not use this app’s Bluefin passkey identity. Update Bluefin on both devices.")
        }
    }

    static func userHandle(_ options: MeshPasskeyOptions, serverAddress: MeshJSON) throws -> Data {
        guard let server = MeshServerIdentity.digest(serverAddress),
              let binding = options.accountBindingId, binding.utf8.count == 32,
              binding.utf8.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }),
              binding.contains(where: { $0 != "0" }) else {
            throw BluefinError.message("The server returned an incomplete Bluefin account binding. Update Bluefin on both devices.")
        }
        let material = "bluefin-native-passkey-user-v1\n" + server + "\n" + binding
        let expected = Data(SHA256.hash(data: Data(material.utf8)).prefix(16))
        if let supplied = options.expectedUserHandle {
            guard supplied == encode(expected) else {
                throw BluefinError.message("This passkey request belongs to a different Bluefin library.")
            }
        }
        return expected
    }

    static func validateAssertionUserHandle(_ actual: Data, expected: Data) throws {
        guard expected.count == 16, !actual.isEmpty, actual == expected else {
            throw BluefinError.message("That passkey belongs to a different Bluefin library. Choose the passkey for this connection.")
        }
    }

    private static func credentials(_ value: MeshJSON) throws -> [Data] {
        if value == .null { return [] }
        guard case .array(let credentials) = value, credentials.count <= 64 else { throw invalid() }
        return try credentials.map {
            guard $0["type"].string == "public-key" else { throw invalid() }
            return try decode($0["id"].string, maximum: 1024)
        }
    }

    static func decode(_ encoded: String?, maximum: Int) throws -> Data {
        guard let encoded, !encoded.isEmpty, encoded.utf8.count <= (maximum * 4 + 2) / 3,
              encoded.utf8.allSatisfy({ (65...90).contains($0) || (97...122).contains($0) ||
                  (48...57).contains($0) || $0 == 45 || $0 == 95 }) else { throw invalid() }
        let normalized = encoded.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        let padded = normalized + String(repeating: "=", count: (4 - normalized.count % 4) % 4)
        guard let bytes = Data(base64Encoded: padded), !bytes.isEmpty, bytes.count <= maximum,
              encode(bytes) == encoded else { throw invalid() }
        return bytes
    }

    static func encode(_ bytes: Data) -> String {
        bytes.base64EncodedString().replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
    }

    private static func invalid() -> BluefinError {
        .message("The server returned an invalid Bluefin passkey request. Resume the connection to try again.")
    }
}

/// AuthenticationServices presents the system passkey sheet inside Bluefin.
/// The credential returns directly to the signed mesh Finish; no browser or URL is opened.
@MainActor final class MeshNativePasskey: NSObject, ASAuthorizationControllerDelegate,
    ASAuthorizationControllerPresentationContextProviding {
    private var controller: ASAuthorizationController?
    private var completion: CheckedContinuation<MeshJSON, Error>?
    private var generation: UUID?
    private var cancellationRequested = false
    private var expectedUserHandle: Data?
    private var expectedKind: String?
    private weak var presentationWindow: UIWindow?
    private var activeAnchor: UIWindow?

    func usePresentationWindow(_ window: UIWindow?) { presentationWindow = window }

    private static var relyingParty: String {
        Bundle.main.object(forInfoDictionaryKey: "BluefinPasskeyRelyingPartyID") as? String ?? ""
    }

    static func checkAvailability() throws {
        try MeshNativePasskeyRequest.validateRelyingParty(relyingParty)
        guard #available(iOS 16, tvOS 16, macCatalyst 16, *) else {
            throw BluefinError.message("Update your device software to use Bluefin passkeys in the app.")
        }
    }

    static func validateProfile(_ options: MeshPasskeyOptions, serverAddress: MeshJSON) throws {
        try MeshNativePasskeyRequest.validateProfile(options, relyingParty: relyingParty)
        _ = try MeshNativePasskeyRequest.userHandle(options, serverAddress: serverAddress)
    }

    func authenticate(_ options: MeshPasskeyOptions, serverAddress: MeshJSON) async throws -> MeshJSON {
        try Self.checkAvailability()
        let request = try MeshNativePasskeyRequest(options, relyingParty: Self.relyingParty, serverAddress: serverAddress)
        guard #available(iOS 16, tvOS 16, macCatalyst 16, *) else {
            throw BluefinError.message("Update your device software to use Bluefin passkeys in the app.")
        }
        guard completion == nil else { throw BluefinError.message("A Bluefin passkey request is already open.") }
        guard let anchor = presentationWindow, !anchor.isHidden,
              anchor.windowScene?.activationState == .foregroundActive else {
            throw BluefinError.message("Open this Bluefin connection screen to continue with your passkey.")
        }
        try Task.checkCancellation()
        let current = UUID()
        return try await withTaskCancellationHandler(operation: {
            try await withCheckedThrowingContinuation { continuation in
                guard !Task.isCancelled else { continuation.resume(throwing: CancellationError()); return }
                generation = current
                activeAnchor = anchor
                cancellationRequested = false
                completion = continuation
                expectedUserHandle = request.expectedUserHandle
                expectedKind = request.kind
                do {
                    let provider = ASAuthorizationPlatformPublicKeyCredentialProvider(relyingPartyIdentifier: request.relyingParty)
                    let authorization: ASAuthorizationRequest
                    if request.kind == "registration" {
                        guard let userID = request.userID, let name = request.name else {
                            throw BluefinError.message("The Bluefin account is missing from this passkey request.")
                        }
                        let registration = provider.createCredentialRegistrationRequest(
                            challenge: request.challenge, name: name, userID: userID)
                        registration.displayName = request.displayName
                        registration.userVerificationPreference = .required
                        #if !os(tvOS)
                        registration.attestationPreference = .none
                        #endif
                        authorization = registration
                    } else {
                        let assertion = provider.createCredentialAssertionRequest(challenge: request.challenge)
                        assertion.userVerificationPreference = .required
                        assertion.allowedCredentials = request.allowedCredentials.map {
                            ASAuthorizationPlatformPublicKeyCredentialDescriptor(credentialID: $0)
                        }
                        authorization = assertion
                    }
                    let presented = ASAuthorizationController(authorizationRequests: [authorization])
                    presented.delegate = self
                    presented.presentationContextProvider = self
                    controller = presented
                    presented.performRequests()
                } catch { settle(current, .failure(error)) }
            }
        }, onCancel: { Task { @MainActor [weak self] in self?.cancel(current) } })
    }

    func authorizationController(controller: ASAuthorizationController, didCompleteWithAuthorization authorization: ASAuthorization) {
        guard self.controller === controller, let current = generation else { return }
        if cancellationRequested { settle(current, .failure(CancellationError())); return }
        guard #available(iOS 16, tvOS 16, macCatalyst 16, *) else {
            settle(current, .failure(CancellationError())); return
        }
        do {
            let id: Data
            let response: [String: MeshJSON]
            if let credential = authorization.credential as? ASAuthorizationPlatformPublicKeyCredentialRegistration {
                guard expectedKind == "registration" else { throw CancellationError() }
                guard let attestation = credential.rawAttestationObject, !attestation.isEmpty else {
                    throw BluefinError.message("The system did not return a complete Bluefin passkey.")
                }
                id = credential.credentialID
                response = ["clientDataJSON": .string(MeshNativePasskeyRequest.encode(credential.rawClientDataJSON)),
                    "attestationObject": .string(MeshNativePasskeyRequest.encode(attestation))]
            } else if let credential = authorization.credential as? ASAuthorizationPlatformPublicKeyCredentialAssertion {
                guard expectedKind == "assertion", let expectedUserHandle else { throw CancellationError() }
                try MeshNativePasskeyRequest.validateAssertionUserHandle(credential.userID, expected: expectedUserHandle)
                id = credential.credentialID
                response = ["clientDataJSON": .string(MeshNativePasskeyRequest.encode(credential.rawClientDataJSON)),
                    "authenticatorData": .string(MeshNativePasskeyRequest.encode(credential.rawAuthenticatorData)),
                    "signature": .string(MeshNativePasskeyRequest.encode(credential.signature)),
                    "userHandle": credential.userID.isEmpty ? .null : .string(MeshNativePasskeyRequest.encode(credential.userID))]
            } else { throw BluefinError.message("Choose a Bluefin passkey to finish connecting.") }
            let encodedID = MeshNativePasskeyRequest.encode(id)
            let value: MeshJSON = .object(["id": .string(encodedID), "rawId": .string(encodedID),
                "type": .string("public-key"), "response": .object(response),
                "clientExtensionResults": .object([:])])
            guard !id.isEmpty, id.count <= 1024, try JSONEncoder().encode(value).count <= 48 * 1024 else {
                throw BluefinError.message("The system returned an invalid Bluefin passkey response.")
            }
            settle(current, .success(value))
        } catch { settle(current, .failure(error)) }
    }

    func authorizationController(controller: ASAuthorizationController, didCompleteWithError error: Error) {
        guard self.controller === controller, let current = generation else { return }
        if cancellationRequested || (error as? ASAuthorizationError)?.code == .canceled {
            settle(current, .failure(CancellationError()))
        } else {
            settle(current, .failure(BluefinError.message("Your Bluefin passkey could not be used. Check that passkeys are enabled on this device, then resume the connection.")))
        }
    }

    private func settle(_ current: UUID, _ result: Result<MeshJSON, Error>) {
        guard generation == current else { return }
        let waiting = completion
        generation = nil; completion = nil; controller = nil; activeAnchor = nil
        cancellationRequested = false; expectedUserHandle = nil; expectedKind = nil
        waiting?.resume(with: result)
    }

    func cancel(_ expected: UUID? = nil) {
        guard let current = generation, expected == nil || expected == current else { return }
        cancellationRequested = true
        // Earlier tvOS versions keep ownership until their native sheet closes.
        if #available(iOS 16, tvOS 18, macCatalyst 16, *) { controller?.cancel() }
    }

    func presentationAnchor(for controller: ASAuthorizationController) -> ASPresentationAnchor {
        activeAnchor ?? ASPresentationAnchor()
    }
}
