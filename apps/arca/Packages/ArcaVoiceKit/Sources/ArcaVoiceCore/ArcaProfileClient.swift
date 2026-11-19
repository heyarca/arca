import Foundation

/// The user's name, photo, one-liner and company, kept on ARCA Cloud
/// (`app/api/arca/profile`). Authenticated with the install's device token, so
/// it works with an existing linked account or an explicitly created device
/// identity. Visiting or editing a profile never creates that identity.
///
/// Fails soft like the rest of `ArcaCloudAccount`: offline or an undeployed
/// route is `nil`, and the UI keeps what the user typed.
public enum ArcaProfileClient {
    public struct Profile: Equatable, Sendable {
        public var displayName: String
        public var headline: String
        public var company: String
        public var avatarUrl: String
        /// Carried through untouched: the server's PUT replaces the row
        /// wholesale, so dropping these would erase them.
        var companyUrl: String?
        var sourcesJSON: Data?

        public init(displayName: String = "", headline: String = "", company: String = "", avatarUrl: String = "") {
            self.displayName = displayName
            self.headline = headline
            self.company = company
            self.avatarUrl = avatarUrl
        }
    }

    /// nil when the cloud can't be reached. A user with no profile yet is an
    /// empty `Profile`, not nil.
    public static func fetch() async -> Profile? {
        guard let token = ArcaCloudAccount.storedToken,
              let (data, status) = await send("GET", body: nil, token: token), status == 200 else { return nil }
        return decode(data)
    }

    public static func save(_ profile: Profile) async -> Profile? {
        let sources = profile.sourcesJSON.flatMap { try? JSONSerialization.jsonObject(with: $0) } ?? [Any]()
        let body: [String: Any] = [
            "displayName": nonEmpty(profile.displayName) ?? NSNull(),
            "headline": nonEmpty(profile.headline) ?? NSNull(),
            "company": nonEmpty(profile.company) ?? NSNull(),
            "companyUrl": profile.companyUrl ?? NSNull(),
            "avatarUrl": nonEmpty(profile.avatarUrl) ?? NSNull(),
            "sources": sources,
        ]
        guard let payload = try? JSONSerialization.data(withJSONObject: body),
              let token = ArcaCloudAccount.storedToken,
              let (data, status) = await send("PUT", body: payload, token: token), status == 200 else { return nil }
        return decode(data)
    }

    // MARK: - Wire

    private static func send(_ method: String, body: Data?, token: String) async -> (Data, Int)? {
        var request = URLRequest(url: ArcaConfig.cloudEndpoint("api/arca/profile"))
        request.httpMethod = method
        request.timeoutInterval = 15
        request.setValue(token, forHTTPHeaderField: "x-arca-device")
        if let body {
            request.httpBody = body
            request.setValue("application/json", forHTTPHeaderField: "content-type")
        }
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              let status = (response as? HTTPURLResponse)?.statusCode,
              token == ArcaCloudAccount.storedToken else { return nil }
        return (data, status)
    }

    /// Reads `{profile: {...} | null}`, the shape of both GET and PUT.
    static func decode(_ data: Data) -> Profile? {
        guard let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return nil }
        guard let row = root["profile"] as? [String: Any] else { return Profile() }
        var profile = Profile(displayName: row["displayName"] as? String ?? "",
                              headline: row["headline"] as? String ?? "",
                              company: row["company"] as? String ?? "",
                              avatarUrl: row["avatarUrl"] as? String ?? "")
        profile.companyUrl = row["companyUrl"] as? String
        profile.sourcesJSON = row["sources"].flatMap { try? JSONSerialization.data(withJSONObject: $0) }
        return profile
    }

    private static func nonEmpty(_ s: String) -> String? {
        let t = s.trimmingCharacters(in: .whitespacesAndNewlines)
        return t.isEmpty ? nil : t
    }
}
