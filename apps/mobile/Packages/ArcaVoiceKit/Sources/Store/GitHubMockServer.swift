#if DEBUG
import Foundation

/// An in-memory stand-in for the parts of GitHub the sync uses: the device
/// flow, `/user`, installations, `repos/{owner}/{name}`, `user/repos`, and the
/// contents API. Two "devices" share it by using sessions from the same
/// server, which is how the two-device tests and the simulator fixture run
/// without a real GitHub account. Tokens here are opaque fixture strings.
public final class GitHubMockServer: @unchecked Sendable {
    public struct Repo: Sendable {
        public var fullName: String
        public var isPrivate: Bool
        public var visibility: String?
        /// Tokens with write access; any other granted token reads only.
        public var writers: Set<String>
        public var files: [String: Data] = [:]
        public init(fullName: String, isPrivate: Bool, writers: Set<String>) {
            self.fullName = fullName
            self.isPrivate = isPrivate
            self.visibility = isPrivate ? "private" : "public"
            self.writers = writers
        }
    }

    public static let host = "github.mock.arca.invalid"
    public static var api: URL { URL(string: "https://\(host)/api")! }
    public static var web: URL { URL(string: "https://\(host)/web")! }

    private let lock = NSLock()
    private var repos: [String: Repo] = [:]
    private var tokens: [String: String] = [:]          // token → login
    private var grants: [String: Set<String>] = [:]     // token → repos it may see
    private var approvedDevice: [String: String] = [:]  // device_code → token
    private var deniedDevice: Set<String> = []
    private var issuedDevice: [String: Date] = [:]      // device_code → issued at
    private var autoApprove: (token: String, after: TimeInterval)?
    private var createAllowed = true
    private var pageSizeLimit = 100
    private var offline = false
    private var counter = 0
    private var log: [(method: String, path: String, token: String?)] = []

    public init() {}

    // MARK: Fixture setup

    public func addUser(login: String, token: String) {
        locked { tokens[token] = login; grants[token] = grants[token] ?? [] }
    }

    public func addRepo(_ repo: Repo, grantedTo granted: [String]) {
        locked {
            repos[repo.fullName.lowercased()] = repo
            for token in granted { grants[token, default: []].insert(repo.fullName.lowercased()) }
        }
    }

    public func revoke(token: String) { locked { tokens[token] = nil; grants[token] = nil } }
    public func setOffline(_ value: Bool) { locked { offline = value } }
    public func setCreateAllowed(_ value: Bool) { locked { createAllowed = value } }
    public func setPageSizeLimit(_ value: Int) { locked { pageSizeLimit = max(value, 1) } }

    /// The device flow's "approved on github.com" moment.
    public func approveDevice(code: String, token: String) { locked { approvedDevice[code] = token } }
    public func denyDevice(code: String) { locked { _ = deniedDevice.insert(code) } }

    /// Every device code is approved for `token` once it is `after` seconds
    /// old — a stand-in for the person approving on github.com.
    public func autoApproveDevices(token: String, after: TimeInterval) {
        locked { autoApprove = (token, after) }
    }

    public func file(_ repo: String, _ path: String) -> Data? {
        locked { repos[repo.lowercased()]?.files[path] }
    }

    public func paths(_ repo: String) -> [String] {
        locked { repos[repo.lowercased()].map { $0.files.keys.sorted() } ?? [] }
    }

    public func removeFile(_ repo: String, _ path: String) {
        locked { _ = repos[repo.lowercased()]?.files.removeValue(forKey: path) }
    }

    public func setFile(_ repo: String, _ path: String, _ data: Data) {
        locked { repos[repo.lowercased()]?.files[path] = data }
    }

    /// Tokens seen on API requests, in order.
    public var tokensSeen: [String?] { locked { log.map(\.token) } }

    // MARK: Sessions

    private static let registry = NSLock()
    nonisolated(unsafe) private static var servers: [String: GitHubMockServer] = [:]

    /// A URLSession whose requests are answered by this server.
    public func session() -> URLSession {
        let id = UUID().uuidString
        Self.registry.lock(); Self.servers[id] = self; Self.registry.unlock()
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [GitHubMockProtocol.self]
        configuration.httpAdditionalHeaders = ["X-Arca-Mock": id]
        return URLSession(configuration: configuration)
    }

    static func server(for request: URLRequest) -> GitHubMockServer? {
        guard let id = request.value(forHTTPHeaderField: "X-Arca-Mock") else { return nil }
        registry.lock(); defer { registry.unlock() }
        return servers[id]
    }

    private func locked<T>(_ body: () -> T) -> T {
        lock.lock(); defer { lock.unlock() }
        return body()
    }

    // MARK: Routing

    func respond(to request: URLRequest, body: Data?, headers: inout [String: String]) -> (Int, Data)? {
        lock.lock(); defer { lock.unlock() }
        if offline { return nil }
        guard let url = request.url else { return (400, Data()) }
        let method = request.httpMethod ?? "GET"
        let bearer = request.value(forHTTPHeaderField: "Authorization")
            .map { $0.replacingOccurrences(of: "Bearer ", with: "") }
        // percentEncodedPath keeps "%2F" style escapes intact for contents paths.
        let path = URLComponents(url: url, resolvingAgainstBaseURL: false)?.percentEncodedPath ?? url.path
        if path.hasPrefix("/web/") { return web(path: path, body: body) }
        log.append((method, path, bearer))
        guard path.hasPrefix("/api/") else { return (404, json(["message": "Not Found"])) }
        let route = String(path.dropFirst("/api/".count))

        guard let token = bearer, let login = tokens[token] else {
            return (401, json(["message": "Bad credentials"]))
        }
        let visible = grants[token] ?? []

        if route == "user", method == "GET" { return (200, json(["login": login])) }
        if route.hasPrefix("user/installations") {
            let byOwner = Dictionary(grouping: visible) { $0.split(separator: "/").first ?? "" }
            let owners = byOwner.keys.sorted()
            if route == "user/installations" {
                let list = owners.indices.map { ["id": $0 + 1] }
                return page(list, key: "installations", url: url, headers: &headers)
            }
            let parts = route.split(separator: "/")
            if parts.count == 4, parts[3] == "repositories", let id = Int(parts[2]), id > 0, id <= owners.count {
                let list = (byOwner[owners[id - 1]] ?? []).sorted()
                    .compactMap { repos[$0] }.map { repoJSON($0, token: token) }
                return page(list, key: "repositories", url: url, headers: &headers)
            }
        }
        if route == "user/repos", method == "POST" {
            guard createAllowed else { return (403, json(["message": "Forbidden"])) }
            let fields = (body.flatMap { try? JSONSerialization.jsonObject(with: $0) } as? [String: Any]) ?? [:]
            let name = fields["name"] as? String ?? ""
            let fullName = "\(login)/\(name)"
            guard SyncPairing.isRepositoryName(fullName) else {
                return creationValidation(code: "invalid", message: "name is invalid")
            }
            guard repos[fullName.lowercased()] == nil else {
                return creationValidation(code: "custom", message: "name already exists on this account")
            }
            let repo = Repo(fullName: fullName, isPrivate: (fields["private"] as? Bool) ?? false, writers: [token])
            repos[fullName.lowercased()] = repo
            // Creating the repo is not permission to add it to a selected-repo installation.
            return (201, json(repoJSON(repo, token: token)))
        }

        let parts = route.split(separator: "/", maxSplits: 4, omittingEmptySubsequences: false).map(String.init)
        guard parts.count >= 3, parts[0] == "repos" else { return (404, json(["message": "Not Found"])) }
        let key = "\(parts[1])/\(parts[2])".lowercased()
        guard visible.contains(key), var repo = repos[key] else { return (404, json(["message": "Not Found"])) }
        if parts.count == 3 { return (200, json(repoJSON(repo, token: token))) }
        guard parts.count == 5, parts[3] == "contents" else { return (404, json(["message": "Not Found"])) }
        let filePath = parts[4].removingPercentEncoding ?? parts[4]
        let raw = request.value(forHTTPHeaderField: "Accept")?.contains("raw") == true

        switch method {
        case "GET":
            if let data = repo.files[filePath] {
                if raw { return (200, data) }
                return (200, json(["sha": sha(data), "content": data.base64EncodedString(), "encoding": "base64"]))
            }
            let prefix = filePath + "/"
            let children = repo.files.keys.filter { $0.hasPrefix(prefix) }
                .map { String($0.dropFirst(prefix.count)) }.filter { !$0.contains("/") }.sorted()
            guard !children.isEmpty else { return (404, json(["message": "Not Found"])) }
            return (200, json(children.map { name in
                let bytes = repo.files[prefix + name]!
                return ["name": name, "sha": sha(bytes), "size": bytes.count]
            }))
        case "PUT":
            guard repo.writers.contains(token) else { return (403, json(["message": "Resource not accessible"])) }
            let fields = (body.flatMap { try? JSONSerialization.jsonObject(with: $0) } as? [String: Any]) ?? [:]
            guard let b64 = fields["content"] as? String, let data = Data(base64Encoded: b64) else {
                return (422, json([:]))
            }
            if let existing = repo.files[filePath], fields["sha"] as? String != sha(existing) {
                return (409, json(["message": "sha mismatch"]))
            }
            repo.files[filePath] = data
            repos[key] = repo
            return (200, json(["content": ["sha": sha(data)]]))
        default:
            return (405, Data())
        }
    }

    private func web(path: String, body: Data?) -> (Int, Data) {
        var fields: [String: String] = [:]
        for pair in (String(data: body ?? Data(), encoding: .utf8) ?? "").split(separator: "&") {
            let kv = pair.split(separator: "=", maxSplits: 1).map { String($0).removingPercentEncoding ?? String($0) }
            if kv.count == 2 { fields[kv[0]] = kv[1] }
        }
        if path == "/web/login/device/code" {
            counter += 1
            issuedDevice["mock-device-\(counter)"] = Date()
            return (200, json(["device_code": "mock-device-\(counter)", "user_code": "ARCA-\(4200 + counter)",
                               "verification_uri": "https://github.com/login/device",
                               "interval": 1, "expires_in": 900]))
        }
        if path == "/web/login/oauth/access_token" {
            let code = fields["device_code"] ?? ""
            if deniedDevice.contains(code) { return (200, json(["error": "access_denied"])) }
            if let token = approvedDevice[code] { return (200, json(["access_token": token, "token_type": "bearer"])) }
            if let auto = autoApprove, let issued = issuedDevice[code], Date().timeIntervalSince(issued) >= auto.after {
                return (200, json(["access_token": auto.token, "token_type": "bearer"]))
            }
            return (200, json(["error": "authorization_pending"]))
        }
        return (404, Data())
    }

    private func page(_ items: [[String: Any]], key: String, url: URL,
                      headers: inout [String: String]) -> (Int, Data) {
        var components = URLComponents(url: url, resolvingAgainstBaseURL: false)!
        let query = components.queryItems ?? []
        let page = Int(query.first { $0.name == "page" }?.value ?? "") ?? 1
        let perPage = Int(query.first { $0.name == "per_page" }?.value ?? "") ?? 30
        let limit = max(1, min(pageSizeLimit, perPage))
        let last = max(1, (items.count + limit - 1) / limit)
        guard (1...last).contains(page) else { return (200, json([key: []])) }
        func link(to page: Int, rel: String) -> String {
            components.queryItems = query.filter { $0.name != "page" } + [.init(name: "page", value: String(page))]
            return "<\(components.url!.absoluteString)>; rel=\"\(rel)\""
        }
        if page < last {
            headers["Link"] = [link(to: last, rel: "last"), link(to: page + 1, rel: "next")].joined(separator: ", ")
        } else if page > 1 {
            headers["Link"] = link(to: page - 1, rel: "prev")
        }
        return (200, json(["total_count": items.count, key: Array(items.dropFirst((page - 1) * limit).prefix(limit))]))
    }

    private func creationValidation(code: String, message: String) -> (Int, Data) {
        (422, json(["message": "Repository creation failed.",
                    "errors": [["resource": "Repository", "field": "name", "code": code, "message": message]]]))
    }

    private func repoJSON(_ repo: Repo, token: String) -> [String: Any] {
        var result: [String: Any] = ["full_name": repo.fullName, "private": repo.isPrivate,
                                    "permissions": ["pull": true, "push": repo.writers.contains(token), "admin": false]]
        result["visibility"] = repo.visibility
        return result
    }

    private func sha(_ data: Data) -> String {
        var hash: UInt64 = 1469598103934665603
        for byte in data { hash = (hash ^ UInt64(byte)) &* 1099511628211 }
        return String(format: "%016llx", hash)
    }

    private func json(_ value: Any) -> Data {
        (try? JSONSerialization.data(withJSONObject: value)) ?? Data()
    }
}

final class GitHubMockProtocol: URLProtocol {
    override class func canInit(with request: URLRequest) -> Bool {
        request.url?.host == GitHubMockServer.host
    }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        guard let server = GitHubMockServer.server(for: request) else {
            client?.urlProtocol(self, didFailWithError: URLError(.cannotFindHost)); return
        }
        var body = request.httpBody
        if body == nil, let stream = request.httpBodyStream {
            stream.open(); defer { stream.close() }
            var data = Data()
            let buffer = UnsafeMutablePointer<UInt8>.allocate(capacity: 65_536)
            defer { buffer.deallocate() }
            while stream.hasBytesAvailable {
                let count = stream.read(buffer, maxLength: 65_536)
                guard count > 0 else { break }
                data.append(buffer, count: count)
            }
            body = data
        }
        var headers = ["Content-Type": "application/json"]
        guard let (status, data) = server.respond(to: request, body: body, headers: &headers) else {
            client?.urlProtocol(self, didFailWithError: URLError(.notConnectedToInternet)); return
        }
        let response = HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: "HTTP/1.1",
                                       headerFields: headers)!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: data)
        client?.urlProtocolDidFinishLoading(self)
    }

    override func stopLoading() {}
}
#endif
