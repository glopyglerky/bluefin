import Foundation

/// Public fields derived by the native core from an existing standalone profile.
struct BluefinPublicPeerIdentity: Decodable, Sendable {
    let endpointID: [UInt8]
    let certificateSHA256: [UInt8]

    enum CodingKeys: String, CodingKey {
        case endpointID = "endpoint_id"
        case certificateSHA256 = "certificate_sha256"
    }
}

enum BluefinPublicPeerDiagnostic {
    static let launchArgument = "--bluefin-public-peer-identity"

    private struct Record: Encodable {
        let schema = "bluefin/public-peer-identity/v1"
        let build: String
        let endpoint_id: String
        let certificate_sha256: String
    }

    enum Failure: Error { case invalidIdentity }

    /// The loader runs only on an explicitly requested launch. An absent saved
    /// identity produces no record; this path never creates a replacement.
    @MainActor static func record(arguments: [String], build: String,
                                  identity: () async throws -> BluefinPublicPeerIdentity?) async throws -> Data? {
        guard arguments.contains(launchArgument), let identity = try await identity() else { return nil }
        guard identity.endpointID.count == 32, identity.certificateSHA256.count == 32,
              identity.endpointID.contains(where: { $0 != 0 }),
              identity.certificateSHA256.contains(where: { $0 != 0 }) else {
            throw Failure.invalidIdentity
        }
        let value = Record(build: build,
                           endpoint_id: identity.endpointID.map { String(format: "%02x", $0) }.joined(),
                           certificate_sha256: identity.certificateSHA256.map { String(format: "%02x", $0) }.joined())
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        var data = try encoder.encode(value)
        data.append(0x0a)
        return data
    }
}
