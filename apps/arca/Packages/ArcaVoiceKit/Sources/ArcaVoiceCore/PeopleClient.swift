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
    public var bio: String?
    public var links: [String]?
    public var socials: [String: String]?
    public var photoUrl: String?
    public var avatar: Int?
    public var firstMetAt: Date?

    public init(id: String, slug: String, name: String, company: String? = nil, role: String? = nil,
                emails: [String] = [], phones: [String] = [], recordingConsent: Bool? = nil,
                lastMetAt: Date? = nil, encounterCount: Int = 0, lastPlace: String? = nil, verified: Bool = false,
                bio: String? = nil, links: [String]? = nil, socials: [String: String]? = nil,
                photoUrl: String? = nil, avatar: Int? = nil, firstMetAt: Date? = nil) {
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
        self.bio = bio
        self.links = links
        self.socials = socials
        self.photoUrl = photoUrl
        self.avatar = avatar
        self.firstMetAt = firstMetAt
    }

    /// A vCard 3.0 export that does not access the system Contacts database.
    public var vCardData: Data {
        // Apple Quick Look needs a nonempty structured-name component to display the name.
        // Keep the full display name in the given-name slot without inferring or splitting it.
        let escapedName = Self.vCardEscape(name)
        var lines = ["BEGIN:VCARD", "VERSION:3.0", "N:;\(escapedName);;;", "FN:\(escapedName)"]
        if let company, !company.isEmpty { lines.append("ORG:\(Self.vCardEscape(company))") }
        if let role, !role.isEmpty { lines.append("TITLE:\(Self.vCardEscape(role))") }
        lines += emails.map { "EMAIL:\(Self.vCardEscape($0))" }
        lines += phones.map { "TEL:\(Self.vCardEscape($0))" }
        lines.append("END:VCARD")
        return Data((lines.map(Self.vCardFold).joined(separator: "\r\n") + "\r\n").utf8)
    }

    private static func vCardEscape(_ value: String) -> String {
        value.replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
            .replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: ";", with: "\\;")
            .replacingOccurrences(of: ",", with: "\\,")
            .replacingOccurrences(of: "\n", with: "\\n")
    }

    private static func vCardFold(_ line: String) -> String {
        var folded = ""
        var octets = 0
        for scalar in line.unicodeScalars {
            let text = String(scalar)
            let count = text.utf8.count
            if octets + count > 75 {
                folded += "\r\n "
                octets = 1
            }
            folded += text
            octets += count
        }
        return folded
    }

    public var subtitle: String { [role, company].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ") }
}

/// Read-only response from `/api/brain/people/:id`; no profile mutations are exposed.
public struct BrainPersonDetail: Decodable, Sendable, Equatable {
    public var person: BrainPerson
    public var identities: [BrainPersonIdentity]
    public var encounters: [BrainPersonEncounter]
    public var page: BrainPersonPage?
    public var entries: [BrainPersonEntry]
    public var commitments: BrainPersonCommitments
    public var suggestions: [BrainPersonSuggestion]

    public init(person: BrainPerson, identities: [BrainPersonIdentity] = [], encounters: [BrainPersonEncounter] = [],
                page: BrainPersonPage? = nil, entries: [BrainPersonEntry] = [],
                commitments: BrainPersonCommitments = .init(), suggestions: [BrainPersonSuggestion] = []) {
        self.person = person
        self.identities = identities
        self.encounters = encounters
        self.page = page
        self.entries = entries
        self.commitments = commitments
        self.suggestions = suggestions
    }
}

public struct BrainPersonIdentity: Decodable, Sendable, Equatable, Hashable {
    public var kind: String
    public var value: String

    public init(kind: String, value: String) {
        self.kind = kind
        self.value = value
    }
}

public struct BrainPersonEncounter: Decodable, Sendable, Equatable, Identifiable {
    public var id: String
    public var at: Date
    public var place: String?
    public var placeLabel: String?
    public var lat: Double?
    public var lng: Double?
    public var via: String
    public var source: String
    public var sourceRef: String?
    public var recordingConsent: Bool?
    public var note: String?

    public init(id: String, at: Date, place: String? = nil, placeLabel: String? = nil,
                lat: Double? = nil, lng: Double? = nil, via: String, source: String,
                sourceRef: String? = nil, recordingConsent: Bool? = nil, note: String? = nil) {
        self.id = id
        self.at = at
        self.place = place
        self.placeLabel = placeLabel
        self.lat = lat
        self.lng = lng
        self.via = via
        self.source = source
        self.sourceRef = sourceRef
        self.recordingConsent = recordingConsent
        self.note = note
    }
}

public struct BrainPersonPage: Decodable, Sendable, Equatable {
    public var slug: String
    public var title: String
    public var summary: String
    public var body: String
    public var edges: [String]
    public var updatedAt: Date

    public init(slug: String, title: String, summary: String, body: String, edges: [String] = [], updatedAt: Date) {
        self.slug = slug
        self.title = title
        self.summary = summary
        self.body = body
        self.edges = edges
        self.updatedAt = updatedAt
    }
}

public struct BrainPersonEntry: Decodable, Sendable, Equatable, Identifiable {
    public var id: String
    public var text: String
    public var kind: String
    public var source: String
    public var createdAt: Date

    public init(id: String, text: String, kind: String, source: String, createdAt: Date) {
        self.id = id
        self.text = text
        self.kind = kind
        self.source = source
        self.createdAt = createdAt
    }
}

public struct BrainPersonCommitment: Decodable, Sendable, Equatable, Identifiable {
    public var id: String
    public var title: String
    public var status: String
    /// Server-owned text, such as "next Friday"; not necessarily an ISO date.
    public var due: String?
    public var counterpart: String?
    public var createdAt: Date

    public init(id: String, title: String, status: String, due: String? = nil,
                counterpart: String? = nil, createdAt: Date) {
        self.id = id
        self.title = title
        self.status = status
        self.due = due
        self.counterpart = counterpart
        self.createdAt = createdAt
    }
}

public struct BrainPersonCommitments: Decodable, Sendable, Equatable {
    public var open: [BrainPersonCommitment]
    public var proposed: [BrainPersonCommitment]
    public var closed: [BrainPersonCommitment]

    public init(open: [BrainPersonCommitment] = [], proposed: [BrainPersonCommitment] = [], closed: [BrainPersonCommitment] = []) {
        self.open = open
        self.proposed = proposed
        self.closed = closed
    }
}

public struct BrainPersonSuggestion: Decodable, Sendable, Equatable, Identifiable {
    public var personId: String
    public var name: String
    public var slug: String
    public var company: String?
    public var reason: String
    public var id: String { personId }

    public init(personId: String, name: String, slug: String, company: String? = nil, reason: String) {
        self.personId = personId
        self.name = name
        self.slug = slug
        self.company = company
        self.reason = reason
    }
}

/// A pairing already established by ARCA Connect, not proof of relay ownership.
public struct ConnectHandle: Decodable, Sendable, Equatable, Identifiable {
    public var handle: String
    public var relayOwnerId: String
    public var linkedAt: Date
    public var id: String { relayOwnerId }

    public init(handle: String, relayOwnerId: String, linkedAt: Date) {
        self.handle = handle
        self.relayOwnerId = relayOwnerId
        self.linkedAt = linkedAt
    }

    public var ringURL: URL? { URL(string: "https://hi.heyarca.app")?.appendingPathComponent(handle) }
    public var shareURL: URL? {
        guard let url = URL(string: "https://ring.heyarca.app/c")?.appendingPathComponent(handle),
              var parts = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return nil }
        parts.queryItems = [URLQueryItem(name: "via", value: "link")]
        return parts.url
    }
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

    /// Profile, encounters, memory and commitment buckets for a live or merged person ID.
    public static func detail(id: String) async -> BrainPersonDetail? {
        guard UUID(uuidString: id) != nil,
              let request = BrainClient.request("people/\(id)"),
              let (data, response) = try? await URLSession.shared.data(for: request),
              (response as? HTTPURLResponse)?.statusCode == 200 else { return nil }
        return try? decoder.decode(BrainPersonDetail.self, from: data)
    }

    /// Existing pairings only. An empty list means this account has not linked Connect.
    public static func connectHandles() async -> [ConnectHandle]? {
        guard let request = BrainClient.request("people/connect-handle"),
              let (data, response) = try? await URLSession.shared.data(for: request),
              (response as? HTTPURLResponse)?.statusCode == 200 else { return nil }
        return (try? decoder.decode(ConnectHandlesReply.self, from: data))?.handles
    }

    struct ConnectHandlesReply: Decodable { let handles: [ConnectHandle] }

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
