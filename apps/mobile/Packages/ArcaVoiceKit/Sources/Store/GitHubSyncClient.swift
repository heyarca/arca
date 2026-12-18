import Foundation
import ArcaVoiceCore

/// The few GitHub calls the sync setup needs, on an injectable URLSession so
/// tests and the DEBUG fixture run against `GitHubMockServer` instead.
///
/// Authorization uses the OAuth device flow of a GitHub App. A GitHub App
/// user token can only reach repositories the user installed the app on, so
/// "only the selected repository" is enforced by GitHub, not by trust in us.
/// The app's client ID is public; no client secret or owner token ships.
public struct GitHubSyncClient: Sendable {
    public struct Endpoints: Sendable {
        public var api: URL
        public var web: URL
        public init(api: URL = URL(string: "https://api.github.com")!,
                    web: URL = URL(string: "https://github.com")!) {
            self.api = api
            self.web = web
        }
    }

    public struct DeviceCode: Equatable, Sendable {
        public var deviceCode: String
        public var userCode: String
        public var verificationURL: URL
        public var interval: Int
        public var expiresAt: Date
    }

    public enum TokenPoll: Equatable, Sendable {
        case pending
        case slowDown(Int)
        case token(String)
    }

    public struct Repository: Equatable, Identifiable, Sendable {
        public var fullName: String
        public var isPrivate: Bool
        public var canPush: Bool
        public var id: String { fullName.lowercased() }
        public init(fullName: String, isPrivate: Bool, canPush: Bool) {
            self.fullName = fullName
            self.isPrivate = isPrivate
            self.canPush = canPush
        }
    }

    public let clientID: String?
    public let endpoints: Endpoints
    let session: URLSession

    public init(clientID: String?, endpoints: Endpoints = Endpoints(), session: URLSession = .shared) {
        self.clientID = clientID
        self.endpoints = endpoints
        self.session = session
    }

    // MARK: Device flow

    public func startDeviceFlow() async throws -> DeviceCode {
        guard let clientID, !clientID.isEmpty else { throw GitHubSyncError.notAvailableInThisBuild }
        let json = try await form(endpoints.web.appendingPathComponent("login/device/code"),
                                  ["client_id": clientID])
        guard let deviceCode = json["device_code"] as? String,
              let userCode = json["user_code"] as? String,
              let uri = (json["verification_uri"] as? String).flatMap(URL.init(string:))
        else { throw GitHubSyncError.server(0) }
        let interval = json["interval"] as? Int ?? 5
        let expires = json["expires_in"] as? Int ?? 900
        return DeviceCode(deviceCode: deviceCode, userCode: userCode, verificationURL: uri,
                          interval: interval, expiresAt: Date().addingTimeInterval(TimeInterval(expires)))
    }

    public func pollToken(_ code: DeviceCode) async throws -> TokenPoll {
        guard let clientID, !clientID.isEmpty else { throw GitHubSyncError.notAvailableInThisBuild }
        let json = try await form(endpoints.web.appendingPathComponent("login/oauth/access_token"), [
            "client_id": clientID,
            "device_code": code.deviceCode,
            "grant_type": "urn:ietf:params:oauth:grant-type:device_code",
        ])
        if let token = json["access_token"] as? String, !token.isEmpty { return .token(token) }
        switch json["error"] as? String {
        case "authorization_pending": return .pending
        case "slow_down": return .slowDown(json["interval"] as? Int ?? code.interval + 5)
        case "access_denied": throw GitHubSyncError.deviceFlowDenied
        case "expired_token": throw GitHubSyncError.deviceFlowExpired
        default: throw GitHubSyncError.server(0)
        }
    }

    // MARK: Repositories

    public func login(token: String) async throws -> String {
        let json = try object(try await call("user", token: token))
        guard let login = json["login"] as? String else { throw GitHubSyncError.server(0) }
        return login
    }

    /// Repositories this token can reach: for a GitHub App, exactly the ones
    /// the user installed it on.
    public func repositories(token: String) async throws -> [Repository] {
        let installations = try await paginatedItems("user/installations", key: "installations", token: token)
        var result: [String: Repository] = [:]
        for id in Set(installations.compactMap { $0["id"] as? Int }).sorted() {
            let repos = try await paginatedItems("user/installations/\(id)/repositories",
                                                key: "repositories", token: token)
            for json in repos {
                if let repo = Self.repository(json) { result[repo.id] = repo }
            }
        }
        return result.values.sorted { $0.id < $1.id }
    }

    public func repository(_ fullName: String, token: String) async throws -> Repository {
        guard SyncPairing.isRepositoryName(fullName) else { throw GitHubSyncError.notFound }
        let json = try object(try await call("repos/\(fullName)", token: token))
        guard let repo = Self.repository(json) else { throw GitHubSyncError.server(0) }
        guard repo.id == fullName.lowercased() else { throw GitHubSyncError.notFound }
        return repo
    }

    /// Creates a private repository for the signed-in user. Never retries as
    /// public, changes an existing repository, or changes the app installation.
    /// The result describes creation, not access through the app installation;
    /// `verify` must still succeed before the app can connect.
    public func createPrivateRepository(named name: String, token: String) async throws -> Repository {
        let body = try JSONSerialization.data(withJSONObject: [
            "name": name, "private": true, "auto_init": true,
            "description": "Arca sync: meeting notes, and recordings you choose to send",
        ])
        let (data, response) = try await call("user/repos", method: "POST", token: token, body: body)
        let status = response.statusCode
        switch status {
        case 200, 201:
            guard let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let repo = Self.repository(json) else { throw GitHubSyncError.server(status) }
            guard repo.isPrivate else { throw GitHubSyncError.publicRepository }
            return repo
        case 422:
            throw Self.isDuplicateName(data) ? GitHubSyncError.nameTaken : .server(status)
        case 403, 404: throw GitHubSyncError.creationNotAllowed
        default: throw GitHubSyncError.from(status: status) ?? .server(status)
        }
    }

    private static func isDuplicateName(_ data: Data) -> Bool {
        guard let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let errors = json["errors"] as? [[String: Any]] else { return false }
        return errors.contains { error in
            guard error["resource"] as? String == "Repository", error["field"] as? String == "name" else {
                return false
            }
            switch error["code"] as? String {
            case "already_exists": return true
            case "custom":
                let message = error["message"] as? String
                return message == "name already exists on this account" || message == "name already exists"
            default: return false
            }
        }
    }

    /// Checks a repository and proves read/write with a small synthetic file —
    /// never a real meeting. Returns what to store; throws when Arca must not
    /// sync there.
    public func verify(_ fullName: String, token: String, deviceName: String,
                       now: Date = .now,
                       isCurrent: @Sendable () async -> Bool = { true }) async throws -> SyncConnection {
        func requireCurrent() async throws {
            try Task.checkCancellation()
            guard await isCurrent() else { throw CancellationError() }
            try Task.checkCancellation()
        }

        try await requireCurrent()
        let repo = try await repository(fullName, token: token)
        try await requireCurrent()
        guard repo.isPrivate else { throw GitHubSyncError.publicRepository }
        guard repo.canPush else { throw GitHubSyncError.readOnly }
        let relay = GitHubRelay(token: token, repo: repo.fullName, apiBase: endpoints.api, session: session)
        let nonce = UUID().uuidString
        let marker = ConnectionMarker(nonce: nonce, device: deviceName, writtenAt: now)
        let path = ".arca/connection-test/\(Self.safeFileName(deviceName)).json"
        do {
            let existing = try await relay.pullRawWithSha(path: path)
            // Setup can change accounts or repositories while those reads are in flight.
            try await requireCurrent()
            try await relay.push(marker, path: path, sha: existing.sha, message: "Arca connection test")
            try await requireCurrent()
            let readBack = try await relay.pull(ConnectionMarker.self, path: path)
            guard readBack.value?.nonce == nonce else { throw GitHubSyncError.markerMismatch }
        } catch let error as CancellationError {
            throw error
        } catch let error as GitHubSyncError {
            throw error
        } catch {
            let mapped = AudioTransfer.mapped(error)
            throw mapped == .forbidden ? GitHubSyncError.readOnly : mapped
        }
        return SyncConnection(repo: repo.fullName, access: .readWrite, isPrivate: true, verifiedAt: now)
    }

    struct ConnectionMarker: Codable, Sendable {
        var nonce: String
        var device: String
        var writtenAt: Date
    }

    static func safeFileName(_ value: String) -> String {
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-_"))
        let cleaned = String(String.UnicodeScalarView(value.unicodeScalars.map {
            $0.isASCII && allowed.contains($0) ? $0 : "-"
        }))
        return cleaned.isEmpty ? "device" : String(cleaned.prefix(60))
    }

    static func repository(_ json: [String: Any]) -> Repository? {
        guard let name = json["full_name"] as? String, SyncPairing.isRepositoryName(name) else { return nil }
        // Both fields are present in GitHub's repository response. Unknown,
        // inconsistent or internal visibility cannot authorize a write.
        let isPrivate = json["private"] as? Bool == true && json["visibility"] as? String == "private"
        let permissions = json["permissions"] as? [String: Any]
        let canPush = (permissions?["push"] as? Bool) == true || (permissions?["admin"] as? Bool) == true
        return Repository(fullName: name, isPrivate: isPrivate, canPush: canPush)
    }

    // MARK: Transport

    private func paginatedItems(_ path: String, key: String, token: String) async throws -> [[String: Any]] {
        let first = try apiURL("\(path)?per_page=100")
        var current: URL? = first
        var visited: Set<URL> = []
        var items: [[String: Any]] = []
        while let url = current {
            guard visited.insert(url).inserted else { throw GitHubSyncError.server(0) }
            let result = try await call(url, token: token)
            let page = try object(result)
            guard let batch = page[key] as? [[String: Any]] else { throw GitHubSyncError.server(result.1.statusCode) }
            items.append(contentsOf: batch)
            current = try Self.nextPage(result.1.value(forHTTPHeaderField: "Link"), from: url, first: first)
        }
        return items
    }

    static func nextPage(_ link: String?, from current: URL, first: URL) throws -> URL? {
        // GitHub REST emits comma-separated <URL>; rel="..." links.
        guard let next = link?.firstMatch(of: #/(?:^|,)\s*<([^>]+)>\s*;\s*rel\s*=\s*"next"(?=\s*[,;]|\s*$)/#)?.1
        else { return nil }
        guard let url = URL(string: String(next), relativeTo: current)?.absoluteURL,
              let target = URLComponents(url: url, resolvingAgainstBaseURL: false),
              let base = URLComponents(url: first, resolvingAgainstBaseURL: false),
              target.scheme?.lowercased() == base.scheme?.lowercased(),
              target.host?.lowercased() == base.host?.lowercased(), target.port == base.port,
              target.user == nil, target.password == nil, target.fragment == nil,
              target.percentEncodedPath == base.percentEncodedPath else {
            throw GitHubSyncError.server(0)
        }
        return url
    }

    private func apiURL(_ path: String) throws -> URL {
        guard let url = URL(string: endpoints.api.absoluteString.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
                            + "/" + path) else { throw GitHubSyncError.notFound }
        return url
    }

    private func call(_ path: String, method: String = "GET", token: String,
                      body: Data? = nil) async throws -> (Data, HTTPURLResponse) {
        try await call(apiURL(path), method: method, token: token, body: body)
    }

    private func call(_ url: URL, method: String = "GET", token: String,
                      body: Data? = nil) async throws -> (Data, HTTPURLResponse) {
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.cachePolicy = .reloadIgnoringLocalCacheData
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        request.setValue("2022-11-28", forHTTPHeaderField: "X-GitHub-Api-Version")
        if let body {
            request.httpBody = body
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        do {
            let (data, response) = try await session.data(for: request, delegate: Self.noRedirects)
            guard let response = response as? HTTPURLResponse else { throw GitHubSyncError.server(0) }
            return (data, response)
        } catch {
            throw GitHubSyncError.classify(error)
        }
    }

    private static let noRedirects = NoRedirects()

    private final class NoRedirects: NSObject, URLSessionTaskDelegate {
        func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                        newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void) {
            // Don't let a redirect bypass the authenticated endpoint checks.
            completionHandler(nil)
        }
    }

    private func object(_ result: (Data, HTTPURLResponse)) throws -> [String: Any] {
        let status = result.1.statusCode
        if let error = GitHubSyncError.from(status: status) { throw error }
        guard let json = try? JSONSerialization.jsonObject(with: result.0) as? [String: Any] else {
            throw GitHubSyncError.server(status)
        }
        return json
    }

    private func form(_ url: URL, _ fields: [String: String]) async throws -> [String: Any] {
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
        var components = URLComponents()
        components.queryItems = fields.sorted { $0.key < $1.key }.map { URLQueryItem(name: $0.key, value: $0.value) }
        request.httpBody = Data((components.percentEncodedQuery ?? "").utf8)
        let data: Data
        let status: Int
        do {
            let (body, response) = try await session.data(for: request)
            data = body
            status = (response as? HTTPURLResponse)?.statusCode ?? 0
        } catch {
            throw GitHubSyncError.classify(error)
        }
        guard (200..<300).contains(status),
              let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { throw GitHubSyncError.from(status: status) ?? .server(status) }
        return json
    }
}

/// Explicit, per-recording audio transfer through the sync repository.
/// Success means every listed file is on disk and nonempty — not that a
/// listing or an upload request returned 2xx.
public struct AudioTransfer: Sendable {
    /// GitHub's contents API rejects files over 100 MB; leave headroom.
    public static let maxBytes = 90 * 1024 * 1024

    let relay: GitHubRelay
    let maxBytes: Int

    public init(relay: GitHubRelay, maxBytes: Int = AudioTransfer.maxBytes) {
        self.relay = relay
        self.maxBytes = maxBytes
    }

    static func directory(_ uid: String) -> String { "audio/\(uid)" }

    /// Whether the recording is ready to download. One listing, no file reads.
    public func remoteHasAudio(uid: String) async throws -> Bool {
        let entries = try await listedEntries(uid: uid)
        // A listed empty blob would make the whole download fail. Only treat
        // a size as evidence when GitHub reports it.
        return !entries.isEmpty && !entries.contains { $0.size == 0 }
    }

    /// Uploads every file. Checks presence and size of all files before sending.
    public func upload(uid: String, files: [URL], title: String,
                       progress: @Sendable (Int, Int) async -> Void = { _, _ in },
                       isCurrent: @Sendable () async -> Bool = { true }) async throws {
        guard SyncRecordingID.isValid(uid), !files.isEmpty else { throw GitHubSyncError.missingFile }
        try AudioDownloadTransaction.validate(names: files.map(\.lastPathComponent))
        for file in files {
            let values = try? file.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey, .isSymbolicLinkKey])
            guard values?.isRegularFile == true, values?.isSymbolicLink == false,
                  let bytes = values?.fileSize, bytes > 0 else { throw GitHubSyncError.missingFile }
            guard bytes <= maxBytes else { throw GitHubSyncError.tooLarge }
        }
        do {
            guard !Task.isCancelled, await isCurrent() else { throw CancellationError() }
            let existing = try await relay.listDirectory(path: Self.directory(uid))
            for (index, file) in files.enumerated() {
                guard !Task.isCancelled, await isCurrent() else { throw CancellationError() }
                await progress(index + 1, files.count)
                let data = try Data(contentsOf: file)
                guard !data.isEmpty else { throw GitHubSyncError.missingFile }
                guard data.count <= maxBytes else { throw GitHubSyncError.tooLarge }
                let sha = existing.first { $0.name == file.lastPathComponent }?.sha
                guard !Task.isCancelled, await isCurrent() else { throw CancellationError() }
                try await relay.pushRaw(data, path: "\(Self.directory(uid))/\(file.lastPathComponent)",
                                        sha: sha, message: "audio for \(title)")
            }
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            throw Self.mapped(error)
        }
    }

    /// Stage every missing file, leaving the caller to commit with its local metadata.
    public func stageDownload(uid: String, into directory: URL,
                              isCurrent: @Sendable () async -> Bool = { true }) async throws -> AudioDownloadTransaction {
        guard !Task.isCancelled, await isCurrent() else { throw CancellationError() }
        let names = try await listedEntries(uid: uid).map(\.name)
        guard !Task.isCancelled, await isCurrent() else { throw CancellationError() }
        return try await AudioDownloadTransaction.stage(names: names, into: directory) { name in
            guard !Task.isCancelled, await isCurrent() else { throw CancellationError() }
            let data: Data?
            do { data = try await relay.pullRaw(path: "\(Self.directory(uid))/\(name)") }
            catch { throw Self.mapped(error) }
            if let data, data.count > maxBytes { throw GitHubSyncError.tooLarge }
            return data
        }
    }

    /// Files-only clients use the same download transaction as the app.
    public func download(uid: String, into directory: URL) async throws -> [String] {
        let staged = try await stageDownload(uid: uid, into: directory)
        var names: [String] = []
        try staged.install { names = $0 }
        return names
    }

    private func listedEntries(uid: String) async throws -> [GitHubRelay.DirectoryEntry] {
        guard SyncRecordingID.isValid(uid) else { throw GitHubSyncError.missingFile }
        let entries: [GitHubRelay.DirectoryEntry]
        do { entries = try await relay.listDirectoryEntries(path: Self.directory(uid)) }
        catch { throw Self.mapped(error) }
        try AudioDownloadTransaction.validate(names: entries.map(\.name))
        return entries
    }

    static func mapped(_ error: Error) -> GitHubSyncError {
        if let relayError = error as? GitHubRelay.RelayError {
            switch relayError {
            case .api(let status, _): return GitHubSyncError.from(status: status) ?? .server(status)
            case .conflict: return .server(409)
            }
        }
        return GitHubSyncError.classify(error)
    }
}
