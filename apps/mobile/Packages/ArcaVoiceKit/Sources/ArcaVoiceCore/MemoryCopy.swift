import CryptoKit
import Foundation
import Observation

/// A read-only projection of the Mac ledger plus the phone's durable answer queue.
@MainActor @Observable
public final class MemoryCopy {
    public struct Status: Codable {
        public let on: Bool
        public let epoch: String?
        public let records: Int
        public let updatedAt: Date?
    }

    public struct Read: Decodable {
        public let at: Date
        public let who, why: String
        public let count: Int
    }

    public struct Promise: Identifiable {
        public let id, action: String
        public let from, to, quote, title: String?
        public let due, recorded, wake: Date?
        public let day: String?
        public let mine: Bool
        fileprivate let revision: Int
        fileprivate let epoch: String

        fileprivate let snoozed: Bool

        /// The Mac meant to bring it up and has not, or its date is near. Most promises have no date.
        public func dueNow(_ now: Date) -> Bool {
            if let wake, wake <= now { return true }
            guard !snoozed, let due else { return false }
            return (-7 * 86400 ... 86400).contains(due.timeIntervalSince(now))
        }
    }

    public enum Action: String, Codable { case done, snooze, drop }
    struct Answer: Codable {
        let id, promiseId, epoch: String
        let action: Action
        let until: Int64?
        let sendAfter: Date
        let revision: Int
    }

    struct Record: Codable {
        struct Body: Codable {
            struct Due: Codable {
                let day, timezone: String?
                let at: Date?
                var date: Date? {
                    if let at { return at }
                    guard let day, let timezone, let zone = TimeZone(identifier: timezone) else { return nil }
                    let formatter = DateFormatter()
                    formatter.locale = Locale(identifier: "en_US_POSIX")
                    formatter.timeZone = zone
                    formatter.dateFormat = "yyyy-MM-dd"
                    guard let start = formatter.date(from: day) else { return nil }
                    // A date without a time is due when that day ends, as on the Mac.
                    var calendar = Calendar(identifier: .gregorian)
                    calendar.timeZone = zone
                    return calendar.date(byAdding: .day, value: 1, to: start)
                }
            }
            struct Source: Codable { let title: String; let at: Date }
            let name, action, status, promisor, beneficiary, quote: String?
            let due: Due?
            let source: Source?
        }
        let id, kind: String
        let revision: Int
        let wakeAt: Date?
        let body: Body?
    }

    struct Page: Decodable { let change: Int; let more: Bool; let records: [Record] }
    private struct Cache: Codable {
        let owner, fingerprint: String
        var status: Status?
        var change = 0
        var people: [String: String] = [:]
        var promises: [String: Record] = [:]
        var pending: [Answer] = []
        var accepted: [String: Int] = [:]
    }

    private struct Failure: Error, Decodable { let error: String }
    private var cache: Cache?
    private var identity: Identity?
    private var generation = 0
    private var lastRefresh = Date.distantPast
    public private(set) var refreshing = false
    private var again = false
    public private(set) var unavailable = false
    public var owner: String? { cache?.owner }
    public var status: Status? { cache?.status }
    public var undoIDs: [String] { cache?.pending.filter { $0.sendAfter > now() }.map(\.id) ?? [] }

    public typealias Identity = (local: String, token: String)
    private let current: () -> Identity?
    private let transport: (URLRequest) async throws -> (Data, Int)
    private let directory: URL
    private let now: () -> Date

    public init(directory: URL = URL.applicationSupportDirectory.appending(path: "MemoryCopy"),
                current: @escaping () -> Identity? = {
                    guard let token = ArcaCloudAccount.storedToken else { return nil }
                    return (AccountStore.currentAccountId(), token)
                }, now: @escaping () -> Date = Date.init,
                transport: @escaping (URLRequest) async throws -> (Data, Int) = { request in
                    let (data, response) = try await URLSession.shared.data(for: request)
                    return (data, (response as? HTTPURLResponse)?.statusCode ?? 0)
                }) {
        self.current = current
        self.directory = directory
        self.transport = transport
        self.now = now
    }

    private static func digest(_ text: String) -> String {
        SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
    }
    private var file: URL? {
        identity.map { directory.appending(path: Self.digest($0.local) + ".json") }
    }

    private func save() throws {
        guard let file, let cache else { throw CancellationError() }
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        var folder = directory
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try folder.setResourceValues(values)
        var options: Data.WritingOptions = .atomic
        #if os(iOS)
        options.insert(.completeFileProtectionUntilFirstUserAuthentication)
        #endif
        try JSONEncoder().encode(cache).write(to: file, options: options)
        var saved = file
        try saved.setResourceValues(values)
    }

    public func reset() {
        if let file { try? FileManager.default.removeItem(at: file) }
        cache = nil
        scheduled = nil
        identity = nil
        generation += 1
        lastRefresh = .distantPast
        refreshing = false
        again = false
        unavailable = false
    }

    private func check(_ version: Int) throws {
        guard version == generation else { throw CancellationError() }
        guard let identity, let live = current(), live == identity else {
            reset()
            throw CancellationError()
        }
    }

    static var decoder: JSONDecoder {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .custom { d in
            let value = try d.singleValueContainer()
            if let ms = try? value.decode(Int64.self) { return Date(timeIntervalSince1970: Double(ms) / 1000) }
            let iso = try value.decode(String.self)
            if let date = try? Date(iso, strategy: .iso8601.time(includingFractionalSeconds: true)) { return date }
            return try Date(iso, strategy: .iso8601)
        }
        return decoder
    }

    private func request(_ path: String, query: [URLQueryItem] = [], method: String = "GET",
                         body: Data? = nil) async throws -> Data {
        let version = generation
        try check(version)
        let lookup = path == "api/arca/me"
        guard lookup || owner != nil else { throw CancellationError() }
        var url = ArcaConfig.cloudEndpoint(lookup ? path : "api/memory" + path)
        if !query.isEmpty { url.append(queryItems: query) }
        var req = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 20)
        req.httpShouldHandleCookies = false
        req.httpMethod = method
        req.setValue(identity?.token, forHTTPHeaderField: "x-arca-device")
        if !lookup { req.setValue(owner, forHTTPHeaderField: "x-arca-expected-owner") }
        if let body {
            req.httpBody = body
            req.setValue("application/json", forHTTPHeaderField: "content-type")
        }
        let (data, code): (Data, Int)
        do { (data, code) = try await transport(req) }
        catch { try check(version); throw error }
        try check(version)
        if code == 401 || code == 403 { reset(); throw CancellationError() }
        guard code == 200 else {
            let failure = try Self.decoder.decode(Failure.self, from: data)
            if ["epoch", "off"].contains(failure.error) { reset() }
            throw failure
        }
        return data
    }

    public func refresh(force: Bool = false) async {
        guard let live = current() else { reset(); return }
        if let identity, identity != live { reset() }
        if refreshing { again = again || force; return }
        guard force || now().timeIntervalSince(lastRefresh) >= 60 else { return }
        identity = live
        // Restore the protected copy even when the phone restarts without a connection.
        if cache == nil, let file, let bytes = try? Data(contentsOf: file) {
            if let stored = try? JSONDecoder().decode(Cache.self, from: bytes),
               stored.fingerprint == Self.digest(live.token) {
                cache = stored
            } else { try? FileManager.default.removeItem(at: file) }
        }
        let version = generation
        refreshing = true
        repeat {
            again = false
            lastRefresh = now()
            do {
                try await update(live)
                unavailable = false
            } catch {
                guard version == generation else { return }
                unavailable = true
            }
        } while again && generation == version
        if version == generation { refreshing = false }
    }

    private func update(_ live: Identity) async throws {
        struct Link: Decodable { let linked: Bool; let userId: String? }
        let link = try Self.decoder.decode(Link.self, from: await request("api/arca/me"))
        guard link.linked, let account = link.userId else { reset(); return }
        if owner != account {
            if let file { try? FileManager.default.removeItem(at: file) }
            cache = Cache(owner: account, fingerprint: Self.digest(live.token))
        }
        let status = try Self.decoder.decode(Status.self, from: await request(""))
        if !status.on || status.epoch != cache?.status?.epoch {
            if let file { try? FileManager.default.removeItem(at: file) }
            cache = Cache(owner: account, fingerprint: Self.digest(live.token))
        }
        cache?.status = status
        guard status.on, let epoch = status.epoch else { return }
        try await sendPending()
        if let first = cache?.pending.first { schedule(first) }
        while let after = cache?.change {
            try Task.checkCancellation()
            let bytes = try await request("/records", query: [
                .init(name: "epoch", value: epoch), .init(name: "after", value: String(after))
            ])
            let page = try Self.decoder.decode(Page.self, from: bytes)
            guard page.change >= after, !page.more || page.change > after else { throw Failure(error: "page") }
            for record in page.records {
                if record.kind == "person" { cache?.people[record.id] = record.body?.name }
                if record.kind == "promise" {
                    cache?.promises[record.id] = record.body == nil ? nil : record
                    if cache?.accepted[record.id] != record.revision { cache?.accepted[record.id] = nil }
                }
            }
            cache?.change = page.change
            if !page.more { break }
        }
        try save()
    }

    public func promises(openItems: [String], all: Bool = false, at time: Date = .now) -> [Promise] {
        guard let cache, let epoch = cache.status?.epoch else { return [] }
        func normalized(_ text: String) -> String {
            text.split(whereSeparator: \.isWhitespace).joined(separator: " ").lowercased()
        }
        let listed = Set(openItems.map(normalized))
        let pending = Set(cache.pending.map(\.promiseId))
        func me(_ id: String) -> Bool { id == "me" }
        let rows = cache.promises.values.compactMap { record -> Promise? in
            guard let body = record.body, let action = body.action, let from = body.promisor,
                  body.status == "open" || body.status == "snoozed",
                  cache.accepted[record.id] != record.revision, !pending.contains(record.id),
                  !listed.contains(normalized(action)) else { return nil }
            let result = Promise(id: record.id, action: action, from: cache.people[from],
                                 to: body.beneficiary.flatMap { me($0) ? nil : cache.people[$0] },
                                 quote: body.quote, title: body.source?.title, due: body.due?.date,
                                 recorded: body.source?.at, wake: record.wakeAt, day: body.due?.day,
                                 mine: me(from), revision: record.revision, epoch: epoch,
                                 snoozed: body.status == "snoozed")
            return all || result.dueNow(time) ? result : nil
        }.sorted { ($0.due ?? .distantFuture, $0.id) < ($1.due ?? .distantFuture, $1.id) }
        return all ? rows : Array(rows.prefix(5))
    }

    @discardableResult
    public func answer(_ item: Promise, _ action: Action, calendar: Calendar = .current) throws -> String {
        try check(generation)
        guard let epoch = status?.epoch, item.epoch == epoch, cache?.promises[item.id]?.revision == item.revision,
              cache?.accepted[item.id] == nil, cache?.pending.contains(where: { $0.promiseId == item.id }) == false
        else { throw CancellationError() }
        let date = now()
        let tomorrow = calendar.date(byAdding: .day, value: 1, to: date)!
        let morning = calendar.date(bySettingHour: 9, minute: 0, second: 0, of: tomorrow)!
        let answer = Answer(id: UUID().uuidString, promiseId: item.id, epoch: epoch, action: action,
                            until: action == .snooze ? Int64(morning.timeIntervalSince1970 * 1000) : nil,
                            sendAfter: date.addingTimeInterval(5), revision: item.revision)
        cache?.pending.append(answer)
        do { try save() } catch { cache?.pending.removeLast(); throw error }
        schedule(answer)
        return answer.id
    }

    private var scheduled: String?
    private func schedule(_ answer: Answer) {
        guard scheduled != answer.id, let first = cache?.pending.first, first.id == answer.id else { return }
        scheduled = answer.id
        let delay = max(0, answer.sendAfter.timeIntervalSince(now()))
        Task { [weak self] in
            try await Task.sleep(for: .seconds(delay))
            guard let self, self.scheduled == answer.id else { return }
            self.scheduled = nil
            if self.cache?.pending.first?.id == answer.id { await self.refresh(force: true) }
        }
    }

    public func undo(_ id: String) throws {
        guard let index = cache?.pending.firstIndex(where: { $0.id == id && $0.sendAfter > now() }),
              let answer = cache?.pending.remove(at: index) else { return }
        do { try save() } catch { cache?.pending.insert(answer, at: index); throw error }
        if let first = cache?.pending.first { schedule(first) }
    }

    private func sendPending() async throws {
        while let answer = cache?.pending.first, answer.sendAfter <= now() {
            var body: [String: Any] = ["id": answer.id, "epoch": answer.epoch,
                                       "promiseId": answer.promiseId, "action": answer.action.rawValue]
            if let until = answer.until { body["until"] = until }
            do {
                let data = try await request("/answers", method: "POST", body: JSONSerialization.data(withJSONObject: body))
                guard try JSONDecoder().decode([String: String].self, from: data)["id"] == answer.id else {
                    throw Failure(error: "answer")
                }
                cache?.accepted[answer.promiseId] = answer.revision
            } catch let failure as Failure where ["closed", "promise", "conflict", "invalid"].contains(failure.error) {
                // The server refused this answer. Show the current row until the next page replaces it.
            }
            cache?.pending.removeFirst()
            try save()
        }
    }

    public func export() async throws -> Data {
        try await request("/export", query: [.init(name: "format", value: "md")])
    }

    public func reads() async throws -> [Read] {
        struct History: Decodable { let reads: [Read] }
        return try Self.decoder.decode(History.self, from: await request("/reads")).reads
    }

    public func erase(everything: Bool) async throws {
        let body = try JSONEncoder().encode(["confirm": everything ? "delete" : "copy"])
        _ = try await request("", method: "DELETE", body: body)
        if everything { BrainClient.clearContext() }
        let account = owner
        let fingerprint = cache?.fingerprint
        reset()
        if let account, let fingerprint {
            identity = current()
            cache = Cache(owner: account, fingerprint: fingerprint,
                          status: Status(on: false, epoch: nil, records: 0, updatedAt: nil))
        }
    }
}
