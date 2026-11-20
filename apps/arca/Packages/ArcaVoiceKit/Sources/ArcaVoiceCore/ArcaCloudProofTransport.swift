import Foundation

/// Requests that carry reusable device/account proof must stay inside a
/// first-party, in-process foreground session that refuses all redirects.
public enum ArcaCloudProofTransport {
    enum Scope: String {
        case device = "/api/arca/device"
        case enroll = "/api/arca/cloud/enroll"
        case messages = "/api/arca/cloud/messages"
        case transcribe = "/api/arca/transcribe"
    }

    private static let session = foregroundSession(resourceTimeout: 300)
    #if os(macOS)
    private static let transcriptionSession = foregroundSession(resourceTimeout: 120)
    #endif

    private static func foregroundSession(resourceTimeout: TimeInterval) -> URLSession {
        let config = URLSessionConfiguration.ephemeral
        config.waitsForConnectivity = false
        config.timeoutIntervalForResource = resourceTimeout
        config.httpShouldSetCookies = false
        return URLSession(configuration: config, delegate: ConnectTransport.NoRedirects(), delegateQueue: nil)
    }

    static func matches(_ request: URLRequest, scope: Scope) -> Bool {
        guard request.httpMethod == "POST", let url = request.url,
              let parts = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return false }
        return parts.scheme == "https" && parts.host?.lowercased() == "arca-the-zone-bio.vercel.app"
            && (parts.port == nil || parts.port == 443)
            && parts.user == nil && parts.password == nil && parts.query == nil && parts.fragment == nil
            && parts.percentEncodedPath == scope.rawValue
    }

    static func authorized(_ request: URLRequest, scope: Scope, proof: String?) throws -> URLRequest? {
        guard let proof else { return nil }
        guard scope == .enroll, matches(request, scope: scope) else { return nil }
        guard ArcaCloudAccount.isWellFormed(proof) else { throw URLError(.userAuthenticationRequired) }
        var request = request
        request.setValue("Bearer \(proof)", forHTTPHeaderField: "Authorization")
        return request
    }

    static func mintDevice(_ request: URLRequest) async throws -> (Data, URLResponse) {
        guard matches(request, scope: .device) else { throw URLError(.unsupportedURL) }
        return try await session.data(for: request)
    }

    static func enroll(_ request: URLRequest, body: Data, proof: String) async throws -> (Data, URLResponse) {
        guard let request = try authorized(request, scope: .enroll, proof: proof) else { throw URLError(.unsupportedURL) }
        return try await session.upload(for: request, from: body)
    }

    static func providerRequest(_ original: URLRequest, scope: Scope) -> URLRequest? {
        guard scope == .messages || scope == .transcribe, matches(original, scope: scope) else { return nil }
        var request = original
        request.setValue(nil, forHTTPHeaderField: "Authorization")
        request.setValue(nil, forHTTPHeaderField: "x-arca-device")
        return request
    }

    public static func uploadMessage(_ request: URLRequest, body: Data) async throws -> (Data, URLResponse)? {
        guard let request = providerRequest(request, scope: .messages) else { return nil }
        return try await session.upload(for: request, from: body)
    }

    public static func streamMessage(_ request: URLRequest) async throws -> (URLSession.AsyncBytes, URLResponse)? {
        guard let request = providerRequest(request, scope: .messages) else { return nil }
        return try await session.bytes(for: request)
    }

    #if os(macOS)
    public static func uploadTranscription(_ request: URLRequest, bodyFile: URL) async throws -> (Data, URLResponse)? {
        guard let request = providerRequest(request, scope: .transcribe) else { return nil }
        return try await transcriptionSession.upload(for: request, fromFile: bodyFile)
    }
    #endif
}
