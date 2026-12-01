import Foundation

private final class FreeLibraryRedirectPolicy: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
                    completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}

/// An ephemeral, bounded request for an asset already resolved by the portable planner.
@MainActor final class FreeLibraryResourceRequest {
    private let session: URLSession

    init() {
        let settings = URLSessionConfiguration.ephemeral
        settings.urlCache = nil; settings.httpCookieStorage = nil
        settings.urlCredentialStorage = nil; settings.httpShouldSetCookies = false
        settings.requestCachePolicy = .reloadIgnoringLocalCacheData
        settings.timeoutIntervalForRequest = 30; settings.timeoutIntervalForResource = 120
        session = URLSession(configuration: settings, delegate: FreeLibraryRedirectPolicy(), delegateQueue: nil)
    }

    func load(_ plan: FreeLibraryPlan, allowedTypes: Set<String>, maximumBytes: Int) async throws -> Data {
        let mime = (plan.mimeType ?? "").lowercased()
        guard allowedTypes.contains(mime), let url = FreeLibraryItem.webURL(plan.streamUrl) else {
            throw BluefinError.message("This format opens at its original source.")
        }
        try Task.checkCancellation()
        var request = URLRequest(url: url)
        request.setValue(mime, forHTTPHeaderField: "Accept")
        request.setValue("Bluefin/1.0", forHTTPHeaderField: "User-Agent")
        let (bytes, response) = try await session.bytes(for: request)
        guard let response = response as? HTTPURLResponse, response.statusCode == 200,
              response.expectedContentLength <= maximumBytes else {
            throw BluefinError.message("The source did not return a supported file within the in-app size limit.")
        }
        let receivedType = (response.mimeType ?? "").lowercased()
        guard receivedType == mime || receivedType == "application/octet-stream" else {
            throw BluefinError.message("The source returned a different file format.")
        }
        var data = Data()
        data.reserveCapacity(min(maximumBytes, max(0, Int(response.expectedContentLength))))
        for try await byte in bytes {
            guard data.count < maximumBytes else {
                throw BluefinError.message("This file is too large to open in Bluefin. Open its original source.")
            }
            data.append(byte)
            if data.count % 16_384 == 0 { try Task.checkCancellation() }
        }
        try Task.checkCancellation()
        return data
    }

    func cancel() { session.invalidateAndCancel() }
}
