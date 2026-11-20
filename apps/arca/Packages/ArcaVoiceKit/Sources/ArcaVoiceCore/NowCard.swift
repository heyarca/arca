import Darwin
import Foundation

/// The "Now" card: the one thing that matters most right now, ranked on the
/// owner's Mac mini and served by `GET /api/arca/now`.
///
/// Same split as `VitalsSnapshotStore`: the app (foreground + BGAppRefresh)
/// writes the latest card into the shared App Group, and the widget reads it.
/// The widget may also fetch on its own timeline, using the device token the
/// app mirrors into the App Group, so it stays fresh without opening the app.
public struct NowCard: Codable, Equatable, Sendable {
    public struct Item: Codable, Equatable, Sendable {
        public let title: String
        public let subtitle: String
        public let kind: String
        public let dueAt: Date?

        public init(title: String, subtitle: String, kind: String, dueAt: Date?) {
            self.title = title
            self.subtitle = subtitle
            self.kind = kind
            self.dueAt = dueAt
        }

        enum CodingKeys: String, CodingKey {
            case title, subtitle, kind
            case dueAt = "due_at"
        }
    }

    public let title: String
    public let subtitle: String
    /// flight | deadline | approval | reply | plan | calm
    public let kind: String
    public let dueAt: Date?
    public let deeplink: String?
    public let updatedAt: Date
    public let next: [Item]

    public init(title: String, subtitle: String, kind: String, dueAt: Date?, deeplink: String?,
                updatedAt: Date, next: [Item]) {
        self.title = title
        self.subtitle = subtitle
        self.kind = kind
        self.dueAt = dueAt
        self.deeplink = deeplink
        self.updatedAt = updatedAt
        self.next = next
    }

    enum CodingKeys: String, CodingKey {
        case title, subtitle, kind, deeplink, next
        case dueAt = "due_at"
        case updatedAt = "updated_at"
    }

    /// Server timestamps are ISO-8601 with an offset and sometimes fractional
    /// seconds; accept both.
    public static func decoder() -> JSONDecoder {
        let d = JSONDecoder()
        d.dateDecodingStrategy = .custom { decoder in
            let c = try decoder.singleValueContainer()
            let s = try c.decode(String.self)
            let plain = ISO8601DateFormatter()
            let frac = ISO8601DateFormatter()
            frac.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
            if let date = plain.date(from: s) ?? frac.date(from: s) { return date }
            throw DecodingError.dataCorruptedError(in: c, debugDescription: "bad date \(s)")
        }
        return d
    }

    public static func decode(_ data: Data) -> NowCard? {
        try? decoder().decode(NowCard.self, from: data)
    }
}

/// App-group state used by the app and its widget. A credential change, logout,
/// or access denial revokes the cache and any in-flight response from its generation.
public struct NowCardStore: Sendable {
    public static let widgetKind = "ArcaNowWidget"

    public static var shared: Self? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: SharedInbox.appGroupID)
            .map(Self.init(directory:))
    }

    private let directory: URL

    init(directory: URL) { self.directory = directory }

    struct Authorization: Codable, Equatable, Sendable {
        let token: String
        let generation: UUID
    }

    private struct State: Codable {
        var authorization: Authorization
        var card: NowCard?
        var denied = false
    }

    private var stateURL: URL { directory.appendingPathComponent("now-state-v1.json") }

    private func read() -> State? {
        guard let data = try? Data(contentsOf: stateURL) else { return nil }
        return try? JSONDecoder().decode(State.self, from: data)
    }

    private func write(_ state: State) throws {
        let data = try JSONEncoder().encode(state)
        #if os(iOS)
        try data.write(to: stateURL, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        #else
        try data.write(to: stateURL, options: .atomic)
        #endif
    }

    /// App and widget can finish requests at the same time. Updating the
    /// authorization and its cached card must be one transaction across processes.
    private func withLock<T>(_ body: () throws -> T) -> T? {
        let path = directory.appendingPathComponent("now-state.lock").path
        let fd = open(path, O_CREAT | O_RDWR, 0o600)
        guard fd >= 0 else { return nil }
        defer { close(fd) }
        guard flock(fd, LOCK_EX) == 0 else { return nil }
        return try? body()
    }

    /// Publishes an already-stored identity. A nil clears the widget on sign-out.
    /// `reset` also invalidates the previous card when a token is relinked.
    @discardableResult
    public func publishToken(_ token: String?, reset: Bool = false) -> Bool {
        withLock {
            // Old caches have no established principal. Never import them.
            for file in ["now-card.json", "now-device-token"] {
                try? FileManager.default.removeItem(at: directory.appendingPathComponent(file))
            }
            let previous = read()
            guard previous?.authorization.token != token || reset else { return false }
            try? FileManager.default.removeItem(at: stateURL)
            if let token {
                try write(State(authorization: Authorization(token: token, generation: UUID())))
            }
            return true
        } ?? false
    }

    public func withdrawToken(ifMatching token: String) -> Bool {
        withLock {
            guard read()?.authorization.token == token else { return false }
            try FileManager.default.removeItem(at: stateURL)
            return true
        } ?? false
    }

    public func presentation() -> (card: NowCard?, notLinked: Bool) {
        guard let state = read() else { return (nil, true) }
        return (state.card, state.denied)
    }

    func authorization() -> Authorization? { read()?.authorization }

    /// Returns whether the rendered timeline should change. Network faults
    /// do not clear a valid card; a checked authorization denial always does.
    @discardableResult
    func apply(status: Int, data: Data, for requested: Authorization) -> Bool {
        withLock {
            guard var state = read(), state.authorization == requested else { return false }
            switch status {
            case 401, 403, 404:
                let denied = status != 404
                let changed = state.card != nil || state.denied != denied
                // Bump the generation even on a repeated denial so a success
                // already in flight cannot repopulate the revoked cache.
                state = State(authorization: Authorization(token: requested.token, generation: UUID()), denied: denied)
                do { try write(state) }
                catch {
                    // If the new state cannot be saved, don't keep denied content.
                    try FileManager.default.removeItem(at: stateURL)
                    return true
                }
                return changed
            case 200:
                guard let card = NowCard.decode(data), state.card != card || state.denied else { return false }
                state.card = card
                state.denied = false
                try write(state)
                return true
            default:
                return false
            }
        } ?? false
    }

    /// Fetches only for the identity already published by the app. Never enrolls.
    @discardableResult
    public func refresh(timeout: TimeInterval = 12) async -> Bool {
        guard let requested = authorization() else { return false }
        var request = URLRequest(url: ArcaConfig.cloudEndpoint("api/arca/now"))
        request.setValue(requested.token, forHTTPHeaderField: "x-arca-device")
        request.cachePolicy = .reloadIgnoringLocalCacheData
        request.timeoutInterval = timeout
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              let http = response as? HTTPURLResponse else { return false }
        return apply(status: http.statusCode, data: data, for: requested)
    }
}
