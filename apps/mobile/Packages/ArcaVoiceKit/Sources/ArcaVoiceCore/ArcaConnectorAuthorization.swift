import Foundation

/// Sends connector requests without leaking cloud account credentials to a provider or redirect.
public enum ArcaConnectorAuthorization {
    private static let session = URLSession(configuration: .ephemeral, delegate: ConnectTransport.NoRedirects(), delegateQueue: nil)

    public static func data(for request: URLRequest, body: Data? = nil) async throws -> (Data, URLResponse) {
        let request = try authorize(request, device: ArcaCloudAccount.storedToken, invite: ArcaCloud.inviteToken)
        if let body { return try await session.upload(for: request, from: body) }
        return try await session.data(for: request)
    }

    static func authorize(_ original: URLRequest, device: String?, invite: String?) throws -> URLRequest {
        guard let url = original.url, let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
              parts.scheme == "https", parts.user == nil, parts.password == nil, parts.fragment == nil,
              parts.port == nil || parts.port == 443 else { throw URLError(.unsupportedURL) }
        var request = original
        request.setValue(nil, forHTTPHeaderField: "authorization")
        request.setValue(nil, forHTTPHeaderField: "x-arca-device")
        request.setValue(nil, forHTTPHeaderField: "x-arca-token")
        let path = parts.percentEncodedPath
        let sentKey = original.value(forHTTPHeaderField: "x-api-key")
        switch parts.host?.lowercased() {
        case "arca-the-zone-bio.vercel.app" where isOperation(path, prefix: "/api/arca/cloud/composio/"):
            request.setValue(device, forHTTPHeaderField: "x-arca-device")
            // A locally configured provider key is not an ARCA invite.
            request.setValue(sentKey == invite ? invite : nil, forHTTPHeaderField: "x-api-key")
        case "backend.composio.dev" where isOperation(path, prefix: "/api/v3/"):
            if sentKey == invite { request.setValue(nil, forHTTPHeaderField: "x-api-key") }
        default:
            // Do not send credentials to a user-selected base URL or unrelated ARCA route.
            throw URLError(.unsupportedURL)
        }
        return request
    }

    private static func isOperation(_ path: String, prefix: String) -> Bool {
        guard path.hasPrefix(prefix) else { return false }
        let operation = path.dropFirst(prefix.count)
        switch operation {
        case "connected_accounts", "auth_configs", "connected_accounts/link", "files/upload/request": return true
        default:
            let toolPrefix = "tools/execute/"
            guard operation.hasPrefix(toolPrefix) else { return false }
            let slug = operation.dropFirst(toolPrefix.count)
            return !slug.isEmpty && slug.utf8.allSatisfy { (65...90).contains($0) || (48...57).contains($0) || $0 == 95 }
        }
    }
}
