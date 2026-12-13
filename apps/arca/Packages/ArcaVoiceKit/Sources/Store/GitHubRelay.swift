import Foundation
import ArcaVoiceCore

/// The arca-brain relay: a private GitHub repo used as a tiny cross-device
/// datastore. Devices push/pull `tasks.json` via the contents API — no server
/// of our own, durable, versioned, and browsable as a repo.
public struct GitHubRelay: Sendable {
    let token: String
    let repo: String
    let apiBase: URL
    let session: URLSession
    #if os(macOS)
    private let accountId: String?
    #endif

    /// Where relays built from stored settings send requests. Only the DEBUG
    /// sync fixture points this at the in-memory mock server.
    nonisolated(unsafe) public static var transport: (api: URL, session: URLSession)?

    /// nil when the device has no relay token/repo configured.
    public init?(accountId: String = AccountStore.currentAccountId()) {
        // Old call sites use this as the capability for full task/chat/vitals
        // relay. GitHub setup grants recordings sync only.
        let store = SyncConnectionStore()
        guard let connection = store.connection(accountId: accountId), connection.permitsLegacyRelay,
              SyncPairing.isRepositoryName(connection.repo),
              let token = store.token(accountId: accountId), connection.status(hasToken: true).canTransfer
        else { return nil }
        self.init(token: token, repo: connection.repo,
                  apiBase: Self.transport?.api ?? URL(string: "https://api.github.com")!,
                  session: Self.transport?.session ?? .shared, accountId: accountId)
    }

    public init(token: String, repo: String, apiBase: URL = URL(string: "https://api.github.com")!,
                session: URLSession = .shared, accountId: String? = nil) {
        self.token = token
        self.repo = repo
        self.apiBase = apiBase
        self.session = session
        #if os(macOS)
        self.accountId = accountId
        #endif
    }

    /// GitHub owner/repository names are case-insensitive.
    public var repositoryScope: String { repo.lowercased() }

    public struct Remote<T: Codable & Sendable>: Sendable {
        public var value: T?
        /// Blob SHA required to update the file (nil = file doesn't exist yet).
        public var sha: String?
    }

    public enum RelayError: Error, LocalizedError {
        case api(Int, String)
        case conflict

        public var errorDescription: String? {
            switch self {
            case .api(let status, let message): return "Relay failed (HTTP \(status)): \(String(message.prefix(120)))"
            case .conflict: return "Relay conflict — retrying"
            }
        }
    }

    private func request(_ path: String, method: String = "GET") -> URLRequest {
        var r = URLRequest(url: URL(string: "\(apiBase.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/")))/repos/\(repo)/contents/\(path)")!)
        r.httpMethod = method
        // GitHub answers with `Cache-Control: max-age=60`; a cached GET hands
        // back the sha from before our own last push, and the next push then
        // 409s against ourselves ("Relay conflict — retrying" every minute).
        r.cachePolicy = .reloadIgnoringLocalCacheData
        r.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        r.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        r.setValue("2022-11-28", forHTTPHeaderField: "X-GitHub-Api-Version")
        return r
    }

    private static func decoder() -> JSONDecoder {
        let d = JSONDecoder()
        d.dateDecodingStrategy = .iso8601
        return d
    }

    private static func encoder() -> JSONEncoder {
        let e = JSONEncoder()
        e.dateEncodingStrategy = .iso8601
        e.outputFormatting = [.prettyPrinted, .sortedKeys]
        return e
    }

    /// Lists a directory: (filename, blob sha) pairs; empty when absent.
    public func listDirectory(path: String) async throws -> [(name: String, sha: String)] {
        try await listDirectoryEntries(path: path).map { ($0.name, $0.sha) }
    }

    struct DirectoryEntry: Sendable {
        let name: String
        let sha: String
        let size: Int?
    }

    func listDirectoryEntries(path: String) async throws -> [DirectoryEntry] {
        let (data, response) = try await data(for: request(path))
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        if status == 404 { return [] }
        guard (200..<300).contains(status),
              let items = try JSONSerialization.jsonObject(with: data) as? [[String: Any]]
        else {
            throw RelayError.api(status, String(data: data, encoding: .utf8) ?? "")
        }
        return items.compactMap { item in
            guard let name = item["name"] as? String,
                  let sha = item["sha"] as? String else { return nil }
            return DirectoryEntry(name: name, sha: sha, size: item["size"] as? Int)
        }
    }

    /// Fetches and decodes a JSON file from the repo (value nil on 404).
    public func pull<T: Codable & Sendable>(_ type: T.Type, path: String) async throws -> Remote<T> {
        let remote = try await pullRawWithSha(path: path)
        guard let blob = remote.data else { return Remote(value: nil, sha: remote.sha) }
        let value = try Self.decoder().decode(T.self, from: blob)
        return Remote(value: value, sha: remote.sha)
    }

    /// A file's bytes and blob sha, undecoded (both nil on 404) — for files
    /// with their own encoding rules, like `chat-projects.json`.
    public func pullRawWithSha(path: String) async throws -> (data: Data?, sha: String?) {
        let (data, response) = try await data(for: request(path))
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        if status == 404 { return (nil, nil) }
        guard (200..<300).contains(status) else {
            throw RelayError.api(status, String(data: data, encoding: .utf8) ?? "")
        }
        guard let json = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let sha = json["sha"] as? String
        else { throw RelayError.api(status, "unexpected contents payload") }
        let blob: Data
        if let b64 = (json["content"] as? String)?.replacingOccurrences(of: "\n", with: ""),
           !b64.isEmpty, let inline = Data(base64Encoded: b64) {
            blob = inline
        } else if let raw = try await pullRaw(path: path) {
            // Over 1 MiB the contents API answers `encoding: "none"` with an
            // empty body. Throwing here used to abort the whole sync, so one
            // fat tasks.json stopped every recording from leaving the phone.
            blob = raw
        } else {
            throw RelayError.api(status, "unexpected contents payload")
        }
        return (blob, sha)
    }

    /// Fetches a file's raw bytes (nil on 404). Uses the raw media type so
    /// blobs over the 1MB inline-JSON limit (audio) still come through.
    public func pullRaw(path: String) async throws -> Data? {
        var r = request(path)
        r.setValue("application/vnd.github.raw+json", forHTTPHeaderField: "Accept")
        let (data, response) = try await data(for: r)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        if status == 404 { return nil }
        guard (200..<300).contains(status) else {
            throw RelayError.api(status, String(data: data, encoding: .utf8) ?? "")
        }
        return data
    }

    /// Writes raw bytes (audio, images) to the repo. Same sha/conflict
    /// semantics as `push`. GitHub caps contents-API files at 100MB.
    @discardableResult
    public func pushRaw(_ blob: Data, path: String, sha: String?,
                        message: String) async throws -> String {
        var body: [String: Any] = [
            "message": message,
            "content": blob.base64EncodedString(),
        ]
        if let sha { body["sha"] = sha }
        var r = request(path, method: "PUT")
        r.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let payload = try JSONSerialization.data(withJSONObject: body)
        let (data, response) = try await send(r, body: payload)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        if status == 409 || status == 422 { throw RelayError.conflict }
        guard (200..<300).contains(status) else {
            throw RelayError.api(status, String(data: data, encoding: .utf8) ?? "")
        }
        guard let json = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let content = json["content"] as? [String: Any],
              let newSha = content["sha"] as? String
        else { throw RelayError.api(status, "no sha in response") }
        return newSha
    }

    /// Encodes and writes a JSON file. Pass the sha from the last pull; a stale
    /// sha means another device wrote first → RelayError.conflict (re-pull,
    /// re-merge, retry).
    @discardableResult
    public func push<T: Codable & Sendable>(_ value: T, path: String, sha: String?,
                                            message: String) async throws -> String {
        let blob = try Self.encoder().encode(value)
        var body: [String: Any] = [
            "message": message,
            "content": blob.base64EncodedString(),
        ]
        if let sha { body["sha"] = sha }
        var r = request(path, method: "PUT")
        r.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let payload = try JSONSerialization.data(withJSONObject: body)
        let (data, response) = try await send(r, body: payload)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        if status == 409 || status == 422 { throw RelayError.conflict }
        guard (200..<300).contains(status) else {
            throw RelayError.api(status, String(data: data, encoding: .utf8) ?? "")
        }
        guard let json = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let content = json["content"] as? [String: Any],
              let newSha = content["sha"] as? String
        else { throw RelayError.api(status, "no sha in response") }
        return newSha
    }

    private func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        #if os(macOS)
        if let accountId {
            return try await MacHandoffRelayPause.shared.whileActive(account: accountId) {
                try await session.data(for: request)
            }
        }
        #endif
        return try await session.data(for: request)
    }

    /// Large bodies go through uploadBody (curl on macOS); an injected
    /// session gets the body inline so a URLProtocol can read it.
    private func send(_ request: URLRequest, body: Data) async throws -> (Data, URLResponse) {
        #if os(macOS)
        if let accountId {
            return try await MacHandoffRelayPause.shared.whileActive(account: accountId) {
                try await upload(request, body: body)
            }
        }
        #endif
        return try await upload(request, body: body)
    }

    private func upload(_ request: URLRequest, body: Data) async throws -> (Data, URLResponse) {
        guard session !== URLSession.shared else { return try await uploadBody(session, for: request, body: body) }
        var request = request
        request.httpBody = body
        return try await session.data(for: request)
    }
}
