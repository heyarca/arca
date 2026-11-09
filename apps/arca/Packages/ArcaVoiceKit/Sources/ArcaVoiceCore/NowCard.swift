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

public enum NowCardStore {
    public static let widgetKind = "ArcaNowWidget"
    private static let cardFile = "now-card.json"
    private static let tokenFile = "now-device-token"

    private static func url(_ name: String) -> URL? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: SharedInbox.appGroupID)?
            .appendingPathComponent(name)
    }

    public static func write(_ card: NowCard) {
        guard let url = url(cardFile) else { return }
        let e = JSONEncoder()
        e.dateEncodingStrategy = .iso8601
        guard let data = try? e.encode(card) else { return }
        try? data.write(to: url, options: .atomic)
    }

    public static func read() -> NowCard? {
        guard let url = url(cardFile), let data = try? Data(contentsOf: url) else { return nil }
        return NowCard.decode(data)
    }

    /// The app's ARCA Cloud device token, mirrored for the widget extension
    /// (which has no Keychain group). The App Group container is private to
    /// this app and its own extensions.
    public static func publishToken(_ token: String) {
        guard let url = url(tokenFile), let data = token.data(using: .utf8) else { return }
        if (try? String(contentsOf: url, encoding: .utf8)) == token { return }
        #if os(iOS)
        try? data.write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        #else
        try? data.write(to: url, options: .atomic)
        #endif
    }

    public static func storedToken() -> String? {
        guard let url = url(tokenFile),
              let raw = try? String(contentsOf: url, encoding: .utf8) else { return nil }
        let s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !s.isEmpty else { return nil }
        return s
    }

    public enum FetchResult: Sendable {
        case card(NowCard)
        /// 401/403: this device isn't linked to the owner account.
        case notAllowed
        case unavailable
    }

    /// `GET /api/arca/now` with the device token. Writes the card on success.
    public static func fetch(token: String? = nil, timeout: TimeInterval = 12) async -> FetchResult {
        guard let token = token ?? storedToken() else { return .notAllowed }
        var request = URLRequest(url: ArcaConfig.cloudEndpoint("api/arca/now"))
        request.setValue(token, forHTTPHeaderField: "x-arca-device")
        request.cachePolicy = .reloadIgnoringLocalCacheData
        request.timeoutInterval = timeout
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              let http = response as? HTTPURLResponse else { return .unavailable }
        if http.statusCode == 401 || http.statusCode == 403 { return .notAllowed }
        guard http.statusCode == 200, let card = NowCard.decode(data) else { return .unavailable }
        write(card)
        return .card(card)
    }
}
