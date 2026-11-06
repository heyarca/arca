import Foundation

/// One person from `/api/brain/people` (docs/ARCA-PEOPLE.md §4). The server
/// owns identity matching, consent and merge; this is a read model.
public struct BrainPerson: Codable, Sendable, Equatable, Identifiable, Hashable {
    public var id: String
    public var slug: String
    public var name: String
    public var company: String?
    public var role: String?
    public var emails: [String]
    public var phones: [String]
    public var recordingConsent: Bool?
    public var lastMetAt: Date?
    public var encounterCount: Int
    public var lastPlace: String?
    public var verified: Bool

    public init(id: String, slug: String, name: String, company: String? = nil, role: String? = nil,
                emails: [String] = [], phones: [String] = [], recordingConsent: Bool? = nil,
                lastMetAt: Date? = nil, encounterCount: Int = 0, lastPlace: String? = nil, verified: Bool = false) {
        self.id = id
        self.slug = slug
        self.name = name
        self.company = company
        self.role = role
        self.emails = emails
        self.phones = phones
        self.recordingConsent = recordingConsent
        self.lastMetAt = lastMetAt
        self.encounterCount = encounterCount
        self.lastPlace = lastPlace
        self.verified = verified
    }

    public var subtitle: String { [role, company].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ") }
}

/// What the server answers when a speaker is linked to a person.
public struct PersonLinkResult: Sendable, Equatable {
    public var person: BrainPerson
    public var created: Bool
}

/// Thin client for `/api/brain/people/*`. Same credentials and same "degrade
/// to nil" contract as `BrainClient`: nothing here may block a meeting.
public enum PeopleClient {
    public static var isAvailable: Bool { BrainClient.isAvailable }

    /// One page of the people this owner has met, most recent first, and the
    /// offset of the next page (nil on the last).
    public struct Page: Sendable, Equatable {
        public var people: [BrainPerson]
        public var nextOffset: Int?
    }

    public static func page(query: String? = nil, offset: Int = 0) async -> Page? {
        guard var request = BrainClient.request("people"),
              let url = request.url, var parts = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return nil }
        var items: [URLQueryItem] = []
        if let q = query?.trimmingCharacters(in: .whitespacesAndNewlines), !q.isEmpty { items.append(URLQueryItem(name: "q", value: q)) }
        if offset > 0 { items.append(URLQueryItem(name: "offset", value: String(offset))) }
        parts.queryItems = items.isEmpty ? nil : items
        request.url = parts.url
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              (response as? HTTPURLResponse)?.statusCode == 200,
              let reply = try? decoder.decode(PageReply.self, from: data) else { return nil }
        return Page(people: reply.people, nextOffset: reply.nextOffset)
    }

    struct PageReply: Decodable { let people: [BrainPerson]; let nextOffset: Int? }

    /// Everyone this owner has met, following every page. `limit` stops a
    /// very large CRM from being pulled whole into memory by accident.
    public static func list(query: String? = nil, limit: Int = 2_000) async -> [BrainPerson]? {
        var all: [BrainPerson] = []
        var offset = 0
        while all.count < limit {
            guard let page = await page(query: query, offset: offset) else { return all.isEmpty ? nil : all }
            all += page.people
            guard let next = page.nextOffset, next > offset else { break }
            offset = next
        }
        return Array(all.prefix(limit))
    }

    /// Links a meeting speaker to a person: finds them by email (or creates
    /// them), and records that they were in this meeting. `meetingRef` makes
    /// a repeat of the same assignment a no-op on the server.
    ///
    /// A failure (offline, server down) queues the link, and the next launch
    /// retries it — the local rename already happened, and the person and
    /// encounter must still reach ARCA eventually.
    public static func linkSpeaker(name: String, email: String?, meetingRef: String, meetingAt: Date) async -> PersonLinkResult? {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        let body = Self.linkSpeakerBody(name: trimmed, email: email, meetingRef: meetingRef, meetingAt: meetingAt)
        if let result = await send(body) {
            dequeue(body)
            return result
        }
        enqueue(body)
        return nil
    }

    /// Retries every queued speaker link once. Safe to call repeatedly: the
    /// server dedupes the encounter on meetingRef.
    public static func flushPendingSpeakerLinks() async {
        for body in pendingSpeakerLinks() where await send(body) != nil { dequeue(body) }
    }

    private static func send(_ body: LinkSpeakerBody) async -> PersonLinkResult? {
        guard var request = BrainClient.request("people", method: "POST"),
              let data = try? encoder.encode(body) else { return nil }
        request.httpBody = data
        guard let (raw, response) = try? await URLSession.shared.data(for: request),
              let status = (response as? HTTPURLResponse)?.statusCode else { return nil }
        // 4xx other than 408/429 will never succeed on retry: drop it.
        if (400..<500).contains(status), status != 408, status != 429 { dequeue(body); return nil }
        guard status == 200 || status == 201, let reply = try? decoder.decode(LinkReply.self, from: raw) else { return nil }
        return PersonLinkResult(person: reply.person, created: reply.created)
    }

    struct LinkReply: Decodable { let person: BrainPerson; let created: Bool }

    // MARK: - Retry queue (per ARCA account, like the brain event queue)

    static let pendingKey = "peoplePendingSpeakerLinks"
    static let maxPending = 200

    static func pendingSpeakerLinks(defaults: UserDefaults = .standard) -> [LinkSpeakerBody] {
        guard let text = AccountDefaults.string(pendingKey, defaults: defaults), let data = text.data(using: .utf8) else { return [] }
        return (try? decoder.decode([LinkSpeakerBody].self, from: data)) ?? []
    }

    static func enqueue(_ body: LinkSpeakerBody, defaults: UserDefaults = .standard) {
        var all = pendingSpeakerLinks(defaults: defaults).filter { $0.encounter.sourceRef != body.encounter.sourceRef || $0.emails != body.emails }
        all.append(body)
        save(Array(all.suffix(maxPending)), defaults: defaults)
    }

    static func dequeue(_ body: LinkSpeakerBody, defaults: UserDefaults = .standard) {
        let all = pendingSpeakerLinks(defaults: defaults)
        let rest = all.filter { $0 != body }
        if rest.count != all.count { save(rest, defaults: defaults) }
    }

    private static func save(_ all: [LinkSpeakerBody], defaults: UserDefaults) {
        let text = (try? encoder.encode(all)).flatMap { String(data: $0, encoding: .utf8) }
        AccountDefaults.set(all.isEmpty ? nil : text, for: pendingKey, defaults: defaults)
    }

    // MARK: - Pure request shapes (unit-tested)

    struct EncounterBody: Codable, Equatable {
        let at: Date
        let via: String
        let source: String
        let sourceRef: String
    }

    struct LinkSpeakerBody: Codable, Equatable {
        let name: String
        let emails: [String]?
        let encounter: EncounterBody
    }

    /// No consent is sent: a meeting recording never asked the person, so the
    /// server keeps "not asked" rather than inventing a yes.
    static func linkSpeakerBody(name: String, email: String?, meetingRef: String, meetingAt: Date) -> LinkSpeakerBody {
        let mail = email?.trimmingCharacters(in: .whitespacesAndNewlines)
        return LinkSpeakerBody(
            name: name,
            emails: (mail?.isEmpty ?? true) ? nil : [mail!],
            encounter: EncounterBody(at: meetingAt, via: "meeting", source: "meeting", sourceRef: "meeting:\(meetingRef)")
        )
    }

    static var decoder: JSONDecoder {
        let d = JSONDecoder()
        d.dateDecodingStrategy = .custom { decoder in
            let c = try decoder.singleValueContainer()
            let s = try c.decode(String.self)
            // Postgres timestamps come back with milliseconds; .iso8601 rejects them.
            let withFraction = ISO8601DateFormatter()
            withFraction.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
            if let date = withFraction.date(from: s) ?? ISO8601DateFormatter().date(from: s) { return date }
            throw DecodingError.dataCorruptedError(in: c, debugDescription: "bad date \(s)")
        }
        return d
    }

    static var encoder: JSONEncoder {
        let e = JSONEncoder()
        e.dateEncodingStrategy = .iso8601
        return e
    }
}

/// A meeting speaker the user named, with the email that identifies them.
public struct NamedSpeaker: Sendable, Equatable {
    public var name: String
    public var email: String

    public init(name: String, email: String) {
        self.name = name
        self.email = email
    }
}

extension PeopleClient {
    /// Which named speakers a remembered meeting fact is about: those whose
    /// full name, or a given-name token of two or more characters, appears in
    /// the fact. Facts are distilled from the meeting summary rather than from
    /// one speaker's lines, so tagging every participant would file each fact
    /// under everyone in the room. A fact that names nobody stays unlinked and
    /// consolidation files it as before.
    public static func refs(forFact text: String, speakers: [NamedSpeaker]) -> [BrainPersonRef] {
        let haystack = text.lowercased()
        var out: [BrainPersonRef] = []
        for speaker in speakers {
            let email = speaker.email.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            guard !email.isEmpty else { continue }
            let name = speaker.name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            guard !name.isEmpty else { continue }
            let tokens = name.split(whereSeparator: { $0 == " " }).map(String.init).filter { $0.count >= 2 }
            let mentioned = mentions(haystack, name) || tokens.contains { mentions(haystack, $0) }
            let ref = BrainPersonRef(email: email)
            if mentioned, !out.contains(ref) { out.append(ref) }
        }
        return out
    }

    /// `needle` appears as a whole word: not preceded by a letter or digit,
    /// and not followed by a Latin letter or digit ("Ann" must not match
    /// "annual"). A following Hangul syllable is allowed, because Korean
    /// attaches particles to names ("김철수가", "소라님").
    static func mentions(_ haystack: String, _ needle: String) -> Bool {
        var search = haystack.startIndex..<haystack.endIndex
        while let r = haystack.range(of: needle, range: search) {
            let before = r.lowerBound == haystack.startIndex ? nil : haystack[haystack.index(before: r.lowerBound)]
            let after = r.upperBound == haystack.endIndex ? nil : haystack[r.upperBound]
            let okBefore = before.map { !($0.isLetter || $0.isNumber) } ?? true
            let okAfter = after.map { c in !(c.isNumber || (c.isLetter && c.isASCII)) } ?? true
            if okBefore && okAfter { return true }
            search = r.upperBound..<haystack.endIndex
        }
        return false
    }
}
