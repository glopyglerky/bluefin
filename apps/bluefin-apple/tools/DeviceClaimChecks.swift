import Foundation

@main struct DeviceClaimChecks {
    enum Failure: Error { case check(String) }

    static func require(_ condition: Bool, _ message: String) throws {
        if !condition { throw Failure.check(message) }
    }

    static func bytes(_ claim: BluefinDeviceClaim?) throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        return try encoder.encode(claim)
    }

    // This is the saved journal format used before the claim type was extracted.
    // All fields are synthetic; no protected profile or invitation is read.
    static func legacy(_ phase: String) throws -> Data {
        let peer: [String: Any] = [
            "endpoint_id": Array(repeating: 7, count: 32),
            "certificate_sha256": Array(repeating: 9, count: 32),
        ]
        let value: [String: Any] = [
            "requestId": "same-request-before-lost-confirm-reply",
            "code": "synthetic-original-code",
            "phase": [phase: phase == "preparing" ? [:] : ["_0": peer]],
        ]
        return try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])
    }

    static func run() throws {
        for phase in ["preparing", "confirming", "acknowledging"] {
            let saved = try legacy(phase)
            let claim = try JSONDecoder().decode(BluefinDeviceClaim.self, from: saved)
            try require(try bytes(claim) == saved, "Legacy journal changed for " + phase)
        }
        print("PASS: all three legacy journal encodings are unchanged")

        var preparing: BluefinDeviceClaim? = try JSONDecoder().decode(
            BluefinDeviceClaim.self, from: legacy("preparing"))
        try require(BluefinDeviceClaim.cancel(&preparing), "A request before Confirm could not be cancelled")
        try require(preparing == nil, "Safe cancellation retained the request")
        try require(!BluefinDeviceClaim.cancel(&preparing), "An absent request was reported cancelled")
        print("PASS: safe pre-confirmation cancellation and absent request")

        // Confirm was sent after this journal was saved, then its reply was lost.
        // Reloading and explicitly cancelling must retain the exact recovery input.
        var uncertain: BluefinDeviceClaim? = try JSONDecoder().decode(
            BluefinDeviceClaim.self, from: legacy("confirming"))
        let before = try bytes(uncertain)
        try require(!BluefinDeviceClaim.cancel(&uncertain), "Explicit clear discarded an uncertain Confirm")
        try require(try bytes(uncertain) == before, "Uncertain request, code, phase or peer pins changed")
        try require(uncertain?.requestId == "same-request-before-lost-confirm-reply" &&
                    uncertain?.code == "synthetic-original-code" && uncertain?.isComplete == false,
                    "The original request cannot be resumed")
        print("PASS: explicit cancellation preserves the exact uncertain Confirm journal")

        var acknowledged: BluefinDeviceClaim? = try JSONDecoder().decode(
            BluefinDeviceClaim.self, from: legacy("acknowledging"))
        let acknowledgedBefore = try bytes(acknowledged)
        try require(!BluefinDeviceClaim.cancel(&acknowledged), "Confirmed peer acknowledgement was cancelled")
        try require(try bytes(acknowledged) == acknowledgedBefore && acknowledged?.isComplete == true,
                    "Saved confirmed peer acknowledgement changed")
        print("PASS: a confirmed peer keeps its pending acknowledgement")
    }

    static func main() {
        do {
            try run()
            print("Device claim cancellation checks passed")
        } catch {
            FileHandle.standardError.write(Data("Device claim check failed: \(error)\n".utf8))
            exit(1)
        }
    }
}
