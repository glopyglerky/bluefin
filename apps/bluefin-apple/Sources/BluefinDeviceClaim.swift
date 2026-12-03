import Foundation

struct BluefinDevicePeer: Codable, Sendable, Equatable, Identifiable {
    let endpointID: [UInt8]
    let certificateSHA256: [UInt8]

    enum CodingKeys: String, CodingKey {
        case endpointID = "endpoint_id"
        case certificateSHA256 = "certificate_sha256"
    }

    var id: String { endpointID.map { String(format: "%02x", $0) }.joined() }
}

struct BluefinDeviceClaim: Codable {
    enum Phase: Codable {
        case preparing
        case confirming(BluefinDevicePeer)
        case acknowledging(BluefinDevicePeer)
    }

    let requestId: String
    let code: String
    var phase: Phase

    var isComplete: Bool {
        if case .acknowledging = phase { return true }
        return false
    }

    var canCancel: Bool {
        if case .preparing = phase { return true }
        return false
    }

    /// Confirm may have reached the peer even when its reply was lost. Keep the
    /// journal until the existing recovery flow resolves that exact request.
    static func cancel(_ claim: inout Self?) -> Bool {
        guard claim?.canCancel == true else { return false }
        claim = nil
        return true
    }
}
