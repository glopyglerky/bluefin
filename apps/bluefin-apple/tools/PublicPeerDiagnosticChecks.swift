import Foundation

@main struct PublicPeerDiagnosticChecks {
    enum CheckFailure: Error { case unexpected(String) }

    static func require(_ condition: Bool, _ message: String) throws {
        if !condition { throw CheckFailure.unexpected(message) }
    }

    @MainActor static func main() async throws {
        var calls = 0
        let absentFlag = try await BluefinPublicPeerDiagnostic.record(arguments: [], build: "69") {
            calls += 1
            return BluefinPublicPeerIdentity(endpointID: [1], certificateSHA256: [2])
        }
        try require(absentFlag == nil && calls == 0, "Normal launch read a diagnostic identity")

        let missing = try await BluefinPublicPeerDiagnostic.record(
            arguments: [BluefinPublicPeerDiagnostic.launchArgument], build: "69") {
                calls += 1
                return nil
            }
        try require(missing == nil && calls == 1, "Missing saved identity produced a record")

        let endpoint = Array(UInt8(0)...UInt8(31))
        let certificate = Array(UInt8(32)...UInt8(63))
        let record = try await BluefinPublicPeerDiagnostic.record(
            arguments: [BluefinPublicPeerDiagnostic.launchArgument], build: "69") {
                calls += 1
                return BluefinPublicPeerIdentity(endpointID: endpoint, certificateSHA256: certificate)
            }
        guard let record, let fields = try JSONSerialization.jsonObject(with: record) as? [String: String] else {
            throw CheckFailure.unexpected("Valid public identity did not encode")
        }
        try require(calls == 2, "Diagnostic repeated its identity lookup")
        try require(Set(fields.keys) == ["schema", "build", "endpoint_id", "certificate_sha256"],
                    "Diagnostic exposed an unexpected field")
        try require(fields["schema"] == "bluefin/public-peer-identity/v1" && fields["build"] == "69",
                    "Diagnostic metadata was not bound")
        try require(fields["endpoint_id"] == "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f" &&
                    fields["certificate_sha256"] == "202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f",
                    "Public identity bytes changed")
        try require(record.last == 0x0a && record.filter({ $0 == 0x0a }).count == 1,
                    "Diagnostic is not one complete console record")

        for invalid in [
            BluefinPublicPeerIdentity(endpointID: Array(repeating: 1, count: 31), certificateSHA256: certificate),
            BluefinPublicPeerIdentity(endpointID: endpoint, certificateSHA256: Array(repeating: 0, count: 32))
        ] {
            do {
                _ = try await BluefinPublicPeerDiagnostic.record(
                    arguments: [BluefinPublicPeerDiagnostic.launchArgument], build: "69") { invalid }
                throw CheckFailure.unexpected("Malformed public identity was emitted")
            } catch BluefinPublicPeerDiagnostic.Failure.invalidIdentity { }
        }
        enum SavedProfileFailure: Error { case locked }
        do {
            _ = try await BluefinPublicPeerDiagnostic.record(
                arguments: [BluefinPublicPeerDiagnostic.launchArgument], build: "69") { throw SavedProfileFailure.locked }
            throw CheckFailure.unexpected("Protected loader error was ignored")
        } catch SavedProfileFailure.locked { }
        print("Public peer diagnostic checks passed: opt-in, absent profile, exact public fields, malformed identity, loader failure")
    }
}
