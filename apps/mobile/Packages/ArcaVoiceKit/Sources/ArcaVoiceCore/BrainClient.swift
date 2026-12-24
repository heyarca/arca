import Foundation

/// Who a remembered sentence is about (docs/ARCA-PEOPLE.md §6 step 3). The
/// server resolves it to one person; an unknown ref is reported, never guessed.
public struct BrainPersonRef: Codable, Sendable, Equatable, Hashable {
    public var id: String?
    public var handle: String?
    public var email: String?
    public var phone: String?

    public init(id: String? = nil, handle: String? = nil, email: String? = nil, phone: String? = nil) {
        self.id = id
        self.handle = handle
        self.email = email
        self.phone = phone
    }
}

/// One remembered sentence on its way to ARCA Brain (`/api/brain/remember`).
public struct BrainEntry: Codable, Sendable, Equatable {
    public var text: String
    public var kind: String
    public var source: String
    public var sourceRef: String?
    public var createdAt: Date
    /// Omitted from the JSON when empty, so existing callers send exactly
    /// what they sent before people existed.
    public var people: [BrainPersonRef]?

    public init(text: String, kind: String = "fact", source: String = "chat",
                sourceRef: String? = nil, createdAt: Date = .now, people: [BrainPersonRef]? = nil) {
        self.text = text
        self.kind = kind
        self.source = source
        self.sourceRef = sourceRef
        self.createdAt = createdAt
        self.people = (people?.isEmpty ?? true) ? nil : people
    }
}

/// What `/api/brain/context` returns: the three always-injected views, the
/// not-yet-consolidated buffer, and the page index. Rendered into the chat
/// system prompt by `promptBlock()`.
public struct BrainContext: Codable, Sendable, Equatable {
    public struct Views: Codable, Sendable, Equatable {
        public var essentials: String
        public var threads: String
        public var recent: String
        public init(essentials: String = "", threads: String = "", recent: String = "") {
            self.essentials = essentials
            self.threads = threads
            self.recent = recent
        }
    }
    public struct BufferItem: Codable, Sendable, Equatable {
        public var text: String
        public var source: String
        public var createdAt: Date
        public init(text: String, source: String, createdAt: Date) {
            self.text = text
            self.source = source
            self.createdAt = createdAt
        }
    }
    public struct PageCard: Codable, Sendable, Equatable {
        public var slug: String
        public var title: String
        public var summary: String
        public init(slug: String, title: String, summary: String) {
            self.slug = slug
            self.title = title
            self.summary = summary
        }
    }

    public var views: Views
    public var buffer: [BufferItem]
    public var pages: [PageCard]
    public var updatedAt: Date?

    public init(views: Views = Views(), buffer: [BufferItem] = [], pages: [PageCard] = [], updatedAt: Date? = nil) {
        self.views = views
        self.buffer = buffer
        self.pages = pages
        self.updatedAt = updatedAt
    }

    public var isEmpty: Bool {
        views.essentials.isEmpty && views.threads.isEmpty && views.recent.isEmpty
            && buffer.isEmpty && pages.isEmpty
    }

    /// The system-prompt block. Sections with nothing in them are omitted so a
    /// fresh account doesn't get five empty headers. Sized for a prompt, not a
    /// dump: buffer and page index are capped, page bodies are never inlined —
    /// the model reads a page on demand through `search_memory`.
    public func promptBlock(maxBuffer: Int = 40, maxPages: Int = 60) -> String {
        guard !isEmpty else { return "" }
        var sections: [String] = []
        if !views.essentials.isEmpty { sections.append("## Essentials\n\(views.essentials)") }
        if !views.threads.isEmpty { sections.append("## Threads\n\(views.threads)") }
        if !views.recent.isEmpty { sections.append("## Recent\n\(views.recent)") }
        if !buffer.isEmpty {
            let lines = buffer.prefix(maxBuffer).map { "- [\(Self.stamp($0.createdAt)) · \($0.source)] \($0.text)" }
            sections.append("## 아직 정리 안 된 최근 기억\n" + lines.joined(separator: "\n"))
        }
        if !pages.isEmpty {
            let lines = pages.prefix(maxPages).map { "- \($0.slug) — \($0.summary)" }
            sections.append("## 기억 페이지 (필요하면 search_memory로 본문을 읽는다)\n" + lines.joined(separator: "\n"))
        }
        return """

        Long-term memory (ARCA Brain) — what you already know about the user. \
        Use it naturally; never recite it:
        \(sections.joined(separator: "\n\n"))
        """
    }

    /// Names worth spelling right in a transcript: titles of the people,
    /// object and topic pages (`people/…`, `objects/…`, unprefixed). Event
    /// (`arcs/`) and rule (`procs/`) pages are titled with sentences, not names.
    public var glossary: [String] {
        let named = pages.filter { !$0.slug.hasPrefix("arcs/") && !$0.slug.hasPrefix("procs/") }
        let people = named.filter { $0.slug.hasPrefix("people/") }
        let rest = named.filter { !$0.slug.hasPrefix("people/") }
        return (people + rest).map { $0.title.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
    }

    static func stamp(_ date: Date) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "yyyy-MM-dd HH:mm"
        return f.string(from: date)
    }
}

/// ARCA Brain: the memory that lives on the server so every device — and a
/// device that is switched off — shares one set of memories. The client is
/// thin on purpose: append sentences, fetch the rendered context, cache it.
/// Every failure degrades to "no brain context this turn"; nothing here may
/// block or break a chat.
public enum BrainClient {
    /// `…/api/arca/cloud` → `…/api/brain`.
    public static var baseURL: URL {
        ArcaCloud.baseURL.deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("brain")
    }
    static let cacheKey = "brainContextCache"
    private static let timeout: TimeInterval = 20

    /// Either credential opens Brain: the invite code (the same grant the cloud
    /// proxies check, `lib/cloud.ts`) or this install's device token
    /// (`lib/arca/device.ts`). Neither one, no server memory — local facts
    /// still work.
    public static var isAvailable: Bool {
        ArcaCloud.inviteToken != nil || ArcaCloudAccount.storedToken != nil
    }

    static var decoder: JSONDecoder {
        let d = JSONDecoder()
        d.dateDecodingStrategy = .iso8601
        return d
    }
    static var encoder: JSONEncoder {
        let e = JSONEncoder()
        e.dateEncodingStrategy = .iso8601
        return e
    }

    static func request(_ path: String, method: String = "GET") -> URLRequest? {
        // Both when both exist: an invited tester on a device that has also
        // minted an identity is one user, and the server picks whichever
        // credential the route understands. `storedToken` deliberately reads
        // what is already in the Keychain — minting is a network round trip and
        // has no business on the path that writes a memory.
        let invite = ArcaCloud.inviteToken
        let device = ArcaCloudAccount.storedToken
        guard invite != nil || device != nil else { return nil }
        var request = URLRequest(url: baseURL.appendingPathComponent(path))
        request.httpMethod = method
        if let invite { request.setValue(invite, forHTTPHeaderField: "x-arca-token") }
        if let device { request.setValue(device, forHTTPHeaderField: "x-arca-device") }
        request.setValue("application/json", forHTTPHeaderField: "content-type")
        request.timeoutInterval = timeout
        return request
    }

    /// Appends entries to the server buffer. Returns how many the server kept
    /// (nil when Brain is unavailable or the call failed).
    @discardableResult
    public static func remember(_ entries: [BrainEntry]) async -> Int? {
        let kept = entries.filter { !$0.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        guard !kept.isEmpty, var request = request("remember", method: "POST") else { return nil }
        struct Body: Encodable { let entries: [BrainEntry] }
        struct Reply: Decodable { let inserted: Int }
        guard let body = try? encoder.encode(Body(entries: Array(kept.prefix(50)))) else { return nil }
        request.httpBody = body
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              (response as? HTTPURLResponse)?.statusCode == 200,
              let reply = try? decoder.decode(Reply.self, from: data) else { return nil }
        return reply.inserted
    }

    static func clearContext() {
        AccountDefaults.set(UUID().uuidString, for: "brainContextGeneration")
        AccountDefaults.set(nil, for: cacheKey)
    }

    /// Fetches the current context and caches it for `cachedContext`.
    @discardableResult
    public static func refreshContext() async -> BrainContext? {
        let account = AccountDefaults.key(cacheKey)
        let generation = AccountDefaults.string("brainContextGeneration")
        guard let request = request("context") else { return nil }
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              (response as? HTTPURLResponse)?.statusCode == 200,
              let context = try? decoder.decode(BrainContext.self, from: data),
              account == AccountDefaults.key(cacheKey),
              generation == AccountDefaults.string("brainContextGeneration") else { return nil }
        if let raw = try? encoder.encode(context), let text = String(data: raw, encoding: .utf8) {
            AccountDefaults.set(text, for: cacheKey)
        }
        return context
    }

    public struct Page: Codable, Sendable, Equatable {
        public var slug: String
        public var title: String
        public var summary: String
        public var body: String
    }

    /// One memory page's full text (`people/kim-cs`, a project slug, …). nil offline or missing.
    public static func page(_ slug: String) async -> Page? {
        guard let request = request("pages/" + slug) else { return nil }
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              (response as? HTTPURLResponse)?.statusCode == 200 else { return nil }
        return try? decoder.decode(Page.self, from: data)
    }

    /// The last fetched context, or nil. Reading never touches the network.
    public static var cachedContext: BrainContext? {
        guard isAvailable, let text = AccountDefaults.string(cacheKey),
              let data = text.data(using: .utf8) else { return nil }
        return try? decoder.decode(BrainContext.self, from: data)
    }

    /// Asks the server to consolidate this owner's buffer now (settings "정리하기").
    public static func consolidateNow() async -> Bool {
        guard let request = request("consolidate", method: "POST") else { return false }
        guard let (_, response) = try? await URLSession.shared.data(for: request) else { return false }
        return (response as? HTTPURLResponse)?.statusCode == 200
    }

    // MARK: - Traction events (POST /api/brain/events)

    static let eventQueueKey = "brainEventQueue"

    struct EventBody: Encodable {
        struct E: Encodable {
            let kind: String
            /// Only on failures, so success events encode exactly as before.
            var ok: Bool?
            var error: String?
        }
        let events: [E]
    }

    /// Closed categories only; errors must never carry provider text or local paths.
    public enum EventFailure: String, Codable, Sendable {
        case transcriptionFailed = "transcription_failed"
    }

    struct QueuedEvent: Codable, Equatable, Sendable {
        let kind: String
        let failure: EventFailure?

        init(kind: String, failure: EventFailure? = nil) {
            self.kind = kind
            self.failure = failure
        }

        init(from decoder: Decoder) throws {
            if let kind = try? decoder.singleValueContainer().decode(String.self) {
                self.init(kind: kind)
                return
            }
            let keyed = try decoder.container(keyedBy: CodingKeys.self)
            let kind = try keyed.decode(String.self, forKey: .kind)
            // Old builds queued a free-form diagnostic under `error`. Preserve
            // the failure count without persisting or forwarding the diagnostic.
            let hadLegacyError = try keyed.contains(.error) && !keyed.decodeNil(forKey: .error)
            self.init(kind: kind, failure: (try? keyed.decode(EventFailure.self, forKey: .failure))
                ?? (hadLegacyError ? .transcriptionFailed : nil))
        }

        func encode(to encoder: Encoder) throws {
            if let failure {
                var keyed = encoder.container(keyedBy: CodingKeys.self)
                try keyed.encode(kind, forKey: .kind)
                try keyed.encode(failure, forKey: .failure)
            } else {
                var single = encoder.singleValueContainer()
                try single.encode(kind)
            }
        }

        private enum CodingKeys: String, CodingKey { case kind, failure, error }
    }

    /// Pure: the request body for a batch of event kinds (the server stamps `at`).
    static func eventsPayload(_ kinds: [String]) -> Data? {
        eventsPayload(events: kinds.map { QueuedEvent(kind: $0) })
    }

    static func eventsPayload(events: [QueuedEvent]) -> Data? {
        guard !events.isEmpty else { return nil }
        return try? encoder.encode(EventBody(events: events.map {
            .init(kind: $0.kind, ok: $0.failure == nil ? nil : false, error: $0.failure?.rawValue)
        }))
    }

    actor EventOutbox {
        private let defaults: UserDefaults
        private var inFlight: [String: Int] = [:]

        init(suiteName: String? = nil) {
            defaults = suiteName.flatMap(UserDefaults.init(suiteName:)) ?? .standard
        }

        func append(_ event: QueuedEvent, key: String) {
            let queue = load(key)
            let pinned = inFlight[key, default: 0]
            let unsent = Array(queue.dropFirst(pinned)) + [event]
            save(Array(queue.prefix(pinned)) + unsent.suffix(500 - pinned), key: key)
        }

        private func load(_ key: String) -> [QueuedEvent] {
            guard let text = defaults.string(forKey: key) else { return [] }
            return (try? decoder.decode([QueuedEvent].self, from: Data(text.utf8))) ?? []
        }

        private func save(_ events: [QueuedEvent], key: String) {
            if let data = try? encoder.encode(events) {
                defaults.set(String(decoding: data, as: UTF8.self), forKey: key)
            }
        }

        func flush(key: String, using send: @Sendable ([QueuedEvent]) async -> Int?) async -> Int? {
            guard inFlight[key] == nil else { return nil }
            defer { inFlight[key] = nil }
            var accepted: Int?
            while !Task.isCancelled {
                let batch = Array(load(key).prefix(100))
                guard !batch.isEmpty else { break }
                inFlight[key] = batch.count
                guard let count = await send(batch) else { break }
                save(Array(load(key).dropFirst(batch.count)), key: key)
                accepted = (accepted ?? 0) + count
            }
            return accepted
        }
    }

    private static let outbox = EventOutbox()

    /// Records one traction event (`app_open`, `proposal_approved`, `loop_closed`, …).
    /// Never blocks and never throws: the kind is queued in AccountDefaults so an
    /// offline day still counts, and a flush is attempted in the background. No
    /// credential, no server memory, no event — same rule as `remember`.
    /// Mirrors every event to the app's product analytics (set at launch).
    nonisolated(unsafe) public static var onTrack: (@Sendable (String) -> Void)?

    public static func track(_ kind: String) {
        queue(QueuedEvent(kind: kind))
    }

    public static func trackFailure(_ kind: String, failure: EventFailure) {
        queue(QueuedEvent(kind: kind, failure: failure))
    }

    private static func queue(_ event: QueuedEvent) {
        onTrack?(event.kind)
        let key = AccountDefaults.key(eventQueueKey)
        guard let request = request("events", method: "POST"), key == AccountDefaults.key(eventQueueKey) else { return }
        Task.detached(priority: .utility) {
            await outbox.append(event, key: key)
            await flushEvents(key: key, request: request)
        }
    }

    /// One flush per account. A successful response drops only the sent prefix;
    /// a failed response leaves that batch for a later attempt.
    @discardableResult
    public static func flushEvents() async -> Int? {
        let key = AccountDefaults.key(eventQueueKey)
        guard let request = request("events", method: "POST"), key == AccountDefaults.key(eventQueueKey) else { return nil }
        return await flushEvents(key: key, request: request)
    }

    @discardableResult
    private static func flushEvents(key: String, request: URLRequest) async -> Int? {
        await outbox.flush(key: key) { batch in
            guard key == AccountDefaults.key(eventQueueKey), let body = eventsPayload(events: batch) else { return nil }
            var request = request
            request.httpBody = body
            struct Reply: Decodable { let accepted: Int }
            guard let (data, response) = try? await URLSession.shared.data(for: request),
                  (response as? HTTPURLResponse)?.statusCode == 200,
                  let reply = try? decoder.decode(Reply.self, from: data),
                  (0...batch.count).contains(reply.accepted) else { return nil }
            return reply.accepted
        }
    }
}
