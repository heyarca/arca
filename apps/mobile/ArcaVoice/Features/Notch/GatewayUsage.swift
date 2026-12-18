#if os(macOS)
import Foundation
import ArcaVoiceKit

/// Usage of the accounts the local LLM gateway is actually pooling.
///
/// The gateway runs on this Mac at `127.0.0.1:8787`. `/api/routing` says which
/// accounts are in each provider's pool and in what order; `/api/usage` has the
/// rate-limit windows. The dashboard only uses the two local read endpoints.
enum GatewayUsage {
    enum Provider: String, CaseIterable, Sendable {
        case openai, anthropic

        var name: String { self == .openai ? "GPT" : "Claude" }
    }

    struct Window: Equatable, Sendable {
        /// 0...1, or nil when the gateway hasn't seen a figure for this window.
        let util: Double?
        let reset: Date?
        let didReset: Bool
    }

    enum Freshness: String, Sendable { case fresh, stale, unknown, missing }

    struct Account: Identifiable, Equatable, Sendable {
        let id: String
        let provider: Provider
        let label: String
        let freshness: Freshness
        let fiveHour: Window?
        let sevenDay: Window?
        let needsReauth: Bool
        let refreshFailed: Bool

        var isDimmed: Bool { freshness != .fresh }
    }

    enum Snapshot: Equatable, Sendable {
        case loading
        case offline
        case accounts([Account], updatedAt: Date)

        var statusText: String? {
            switch self {
            case .loading: L("게이트웨이 확인 중", "Checking gateway")
            case .offline: L("게이트웨이 꺼짐", "Gateway offline")
            case .accounts(let accounts, _) where accounts.isEmpty:
                L("풀에 등록된 계정 없음", "No pooled accounts")
            case .accounts: nil
            }
        }
    }

    // MARK: Wire format

    struct UsageResponse: Decodable, Sendable {
        let openai: [UsageRow]
        let anthropic: [UsageRow]

        enum CodingKeys: String, CodingKey { case openai, anthropic }

        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            let gpt = try c.decodeIfPresent([UsageRow].self, forKey: .openai)
            let claude = try c.decodeIfPresent([UsageRow].self, forKey: .anthropic)
            guard gpt != nil || claude != nil else {
                throw DecodingError.dataCorrupted(.init(codingPath: c.codingPath,
                                                        debugDescription: "No gateway usage pools"))
            }
            openai = gpt ?? []
            anthropic = claude ?? []
        }

        func rows(_ provider: Provider) -> [UsageRow] { provider == .openai ? openai : anthropic }
    }

    struct UsageRow: Decodable, Sendable {
        /// Older gateway responses may not include an ID.
        let id: String?
        let label: String
        let status: String?
        let fiveHour: WireWindow?
        let sevenDay: WireWindow?
        let refreshFailed: Bool

        enum CodingKeys: String, CodingKey {
            case id, label, status
            case fiveHour = "five_hour", sevenDay = "seven_day", refreshError = "refresh_error"
        }

        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            id = try c.decodeIfPresent(String.self, forKey: .id)
            label = try c.decode(String.self, forKey: .label)
            status = try c.decodeIfPresent(String.self, forKey: .status)
            fiveHour = try c.decodeIfPresent(WireWindow.self, forKey: .fiveHour)
            sevenDay = try c.decodeIfPresent(WireWindow.self, forKey: .sevenDay)
            // Error text is diagnostic data, not dashboard copy.
            refreshFailed = try c.decodeIfPresent(String.self, forKey: .refreshError).map { !$0.isEmpty } ?? false
        }
    }

    struct WireWindow: Decodable, Sendable {
        let util: Double?
        let reset: Double?
    }

    struct RoutingResponse: Decodable, Sendable {
        let settings: [String: Pool]
        let accounts: [RoutingAccount]

        /// `settings` mixes the pools with scalars like `version`.
        enum Pool: Decodable, Sendable {
            case ids([String]), other
            init(from decoder: Decoder) throws {
                self = (try? .ids(decoder.singleValueContainer().decode([String].self))) ?? .other
            }
        }

        func pool(_ provider: Provider) -> [String] {
            if case .ids(let ids) = settings[provider.rawValue] { return ids }
            return []
        }
    }

    struct RoutingAccount: Decodable, Sendable {
        let id: String
        let provider: String
        let label: String
        let auth: Auth?

        struct Auth: Decodable, Sendable { let status: String? }
    }

    // MARK: Matching

    /// Pooled accounts in routing order. Include unpooled accounts when testing
    /// uniqueness: they can also contribute rows to `/api/usage`.
    static func accounts(usage: UsageResponse, routing: RoutingResponse, now: Date) -> [Account] {
        Provider.allCases.flatMap { provider -> [Account] in
            let known = Dictionary(grouping: routing.accounts.filter { $0.provider == provider.rawValue }, by: \.id)
            let matched = match(rows: usage.rows(provider), to: known, provider: provider)
            return routing.pool(provider).compactMap { id in
                guard let routes = known[id], routes.count == 1, let account = routes.first else { return nil }
                let row = matched[id]
                return Account(
                    id: id, provider: provider, label: account.label,
                    freshness: row.map { Freshness(rawValue: $0.status ?? "") ?? .unknown } ?? .missing,
                    fiveHour: row?.fiveHour.map { window($0, now: now) },
                    sevenDay: row?.sevenDay.map { window($0, now: now) },
                    needsReauth: account.auth?.status == "reauth_required",
                    refreshFailed: row?.refreshFailed ?? false)
            }
        }
    }

    /// A window whose reset already passed says nothing about now.
    private static func window(_ wire: WireWindow, now: Date) -> Window {
        let reset = wire.reset.map { Date(timeIntervalSince1970: $0) }
        if let reset, reset <= now { return Window(util: nil, reset: nil, didReset: true) }
        let util = wire.util.flatMap { (0...1).contains($0) ? $0 : nil }
        return Window(util: util, reset: reset, didReset: false)
    }

    private static func match(rows: [UsageRow], to accounts: [String: [RoutingAccount]],
                              provider: Provider) -> [String: UsageRow] {
        let identified = Dictionary(grouping: rows.filter { $0.id != nil }, by: \.id)
        let rowsByLabel = Dictionary(grouping: rows) { matchLabel($0.label, provider: provider) }
        let routesByLabel = Dictionary(grouping: accounts.values.flatMap { $0 }) { matchLabel($0.label, provider: provider) }
        var result: [String: UsageRow] = [:]
        for (id, routes) in accounts where routes.count == 1 {
            if let candidates = identified[id] {
                if candidates.count == 1 { result[id] = candidates.first }
                continue
            }
            guard let route = routes.first else { continue }
            let label = matchLabel(route.label, provider: provider)
            if !label.isEmpty, routesByLabel[label]?.count == 1,
               let candidates = rowsByLabel[label], candidates.count == 1,
               let row = candidates.first, row.id == nil {
                result[id] = row
            }
        }
        return result
    }

    /// Match the whole label, ignoring only its note and a trailing provider
    /// name (e.g. "Cedar Codex" and "Cedar GPT"). Renames require a stable ID.
    private static func matchLabel(_ label: String, provider: Provider) -> String {
        var words = shortLabel(label).lowercased().split(whereSeparator: \.isWhitespace)
        let providerNames = provider == .openai ? ["gpt", "codex", "openai"] : ["claude", "anthropic"]
        if let last = words.last, providerNames.contains(String(last)) { words.removeLast() }
        return words.joined(separator: " ")
    }

    /// Drop the optional operator note for compact chips.
    static func shortLabel(_ label: String) -> String {
        (label.components(separatedBy: " · ").first ?? label).trimmingCharacters(in: .whitespacesAndNewlines)
    }

    // MARK: Summaries

    /// The pooled account with the most headroom: usable before needing
    /// re-login, fresh before stale, a known figure before an unknown one.
    static func roomiest(_ accounts: [Account]) -> Account? {
        accounts.min { rank($0) < rank($1) }
    }

    private static func rank(_ a: Account) -> (Int, Int, Double) {
        let used = [a.fiveHour?.util, a.sevenDay?.util].compactMap { $0 }.max()
        return (a.needsReauth ? 1 : 0, a.freshness == .fresh ? 0 : 1, used ?? 2)
    }

    static func percent(_ util: Double) -> String { "\(Int((util * 100).rounded()))%" }

    /// "2일 7시간" / "2d 7h"; nil once the reset has passed.
    static func remaining(until reset: Date?, now: Date) -> String? {
        guard let reset else { return nil }
        let seconds = reset.timeIntervalSince(now)
        guard seconds > 0 else { return nil }
        if seconds < 60 { return L("1분 미만", "<1m") }
        guard let minutes = Int(exactly: (seconds / 60).rounded(.towardZero)) else { return nil }
        let days = minutes / 1440, hours = minutes % 1440 / 60
        if days > 0 { return hours > 0 ? L("\(days)일 \(hours)시간", "\(days)d \(hours)h") : L("\(days)일", "\(days)d") }
        if hours > 0 { return L("\(hours)시간", "\(hours)h") }
        return L("\(minutes)분", "\(minutes)m")
    }

    /// "7일 25% · 5시간 8%" — the 5-hour figure only when the gateway has one.
    static func usageLine(_ account: Account) -> String {
        var parts: [String] = []
        if let util = account.sevenDay?.util { parts.append(L("7일 ", "7d ") + percent(util)) }
        if let util = account.fiveHour?.util { parts.append(L("5시간 ", "5h ") + percent(util)) }
        if !parts.isEmpty { return parts.joined(separator: " · ") }
        let windows = [account.fiveHour, account.sevenDay].compactMap { $0 }
        if !windows.isEmpty, windows.allSatisfy(\.didReset) {
            return L("리셋 후 기록 없음", "No use since reset")
        }
        return L("사용량 모름", "No usage yet")
    }

    /// When the 7-day window (or failing that the 5-hour one) next resets.
    static func resetLine(_ account: Account, now: Date) -> String? {
        let reset = account.sevenDay?.reset ?? account.fiveHour?.reset
        return remaining(until: reset, now: now).map { L("리셋까지 \($0)", "resets in \($0)") }
    }

    // MARK: Fetch

    static let baseURL = URL(string: "http://127.0.0.1:8787")!

    private final class NoRedirects: NSObject, URLSessionTaskDelegate {
        func urlSession(_ session: URLSession, task: URLSessionTask,
                        willPerformHTTPRedirection response: HTTPURLResponse,
                        newRequest request: URLRequest) async -> URLRequest? { nil }
    }

    /// Both endpoints within 2 s, or `.offline`. Never falls back to local
    /// estimates: a wrong number is worse than none.
    static func load(baseURL: URL = baseURL) async -> Snapshot {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 2
        config.timeoutIntervalForResource = 2
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        config.urlCache = nil
        config.httpShouldSetCookies = false
        config.urlCredentialStorage = nil
        let session = URLSession(configuration: config, delegate: NoRedirects(), delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        @Sendable func get<T: Decodable & Sendable>(_ path: String) async throws -> T {
            let (data, response) = try await session.data(from: baseURL.appendingPathComponent(path))
            guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw URLError(.badServerResponse) }
            return try JSONDecoder().decode(T.self, from: data)
        }
        do {
            async let usage: UsageResponse = get("api/usage")
            async let routing: RoutingResponse = get("api/routing")
            let (u, r) = try await (usage, routing)
            let at = Date.now
            return .accounts(accounts(usage: u, routing: r, now: at), updatedAt: at)
        } catch {
            return .offline
        }
    }
}
#endif
