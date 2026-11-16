import Foundation

/// Any JSON value, kept verbatim. The card's `avatar` and `socials` are not
/// edited in ARCA, but `PUT /profile` replaces the whole card, so they must go
/// back exactly as the relay sent them.
public enum ConnectJSON: Codable, Sendable, Equatable {
    case null
    case bool(Bool)
    case int(Int)
    case double(Double)
    case string(String)
    case array([ConnectJSON])
    case object([String: ConnectJSON])

    public init(from decoder: Decoder) throws {
        let c = try decoder.singleValueContainer()
        if c.decodeNil() { self = .null }
        else if let v = try? c.decode(Bool.self) { self = .bool(v) }
        else if let v = try? c.decode(Int.self) { self = .int(v) }
        else if let v = try? c.decode(Double.self) { self = .double(v) }
        else if let v = try? c.decode(String.self) { self = .string(v) }
        else if let v = try? c.decode([ConnectJSON].self) { self = .array(v) }
        else { self = .object(try c.decode([String: ConnectJSON].self)) }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.singleValueContainer()
        switch self {
        case .null: try c.encodeNil()
        case .bool(let v): try c.encode(v)
        case .int(let v): try c.encode(v)
        case .double(let v): try c.encode(v)
        case .string(let v): try c.encode(v)
        case .array(let v): try c.encode(v)
        case .object(let v): try c.encode(v)
        }
    }
}

/// The public card a relay owner publishes (`PUT /profile` on the ARCA Connect
/// relay). Limits are the relay's `validateCard`; lengths count UTF-16 units
/// like JavaScript's `String.length`.
public struct ConnectCard: Codable, Sendable, Equatable {
    public var name: String
    public var role: String
    public var company: String
    public var bio: String
    public var links: [String]
    public var avatar: ConnectJSON
    public var socials: ConnectJSON

    public init(name: String = "", role: String = "", company: String = "", bio: String = "",
                links: [String] = [], avatar: ConnectJSON = .null, socials: ConnectJSON = .null) {
        self.name = name
        self.role = role
        self.company = company
        self.bio = bio
        self.links = links
        self.avatar = avatar
        self.socials = socials
    }

    enum CodingKeys: String, CodingKey { case name, role, company, bio, links, avatar, socials }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? ""
        role = try c.decodeIfPresent(String.self, forKey: .role) ?? ""
        company = try c.decodeIfPresent(String.self, forKey: .company) ?? ""
        bio = try c.decodeIfPresent(String.self, forKey: .bio) ?? ""
        links = try c.decodeIfPresent([String].self, forKey: .links) ?? []
        avatar = try c.decodeIfPresent(ConnectJSON.self, forKey: .avatar) ?? .null
        socials = try c.decodeIfPresent(ConnectJSON.self, forKey: .socials) ?? .null
    }

    public static let nameLimit = 40
    public static let roleLimit = 80
    public static let companyLimit = 80
    public static let bioLimit = 120
    public static let linkLimit = 3
    public static let linkLengthLimit = 200
    /// The relay's link rule (`server/src/index.js` validateCard).
    static let linkPattern = try! NSRegularExpression(pattern: #"^https://[^\s/@:]+\.[^\s/@:]+(/\S*)?$"#)

    /// What is sent: text trimmed like the relay trims it, empty link rows dropped.
    public var normalized: ConnectCard {
        var card = self
        let trim = { (s: String) in s.trimmingCharacters(in: .whitespacesAndNewlines) }
        card.name = trim(name)
        card.role = trim(role)
        card.company = trim(company)
        card.bio = trim(bio)
        card.links = links.map(trim).filter { !$0.isEmpty }
        return card
    }

    /// Every rule the normalized card breaks; empty means the relay accepts it.
    public var problems: [ConnectCardProblem] {
        let card = normalized
        var out: [ConnectCardProblem] = []
        if card.name.isEmpty { out.append(.nameMissing) }
        if card.name.utf16.count > Self.nameLimit { out.append(.tooLong(.name)) }
        if card.role.utf16.count > Self.roleLimit { out.append(.tooLong(.role)) }
        if card.company.utf16.count > Self.companyLimit { out.append(.tooLong(.company)) }
        if card.bio.utf16.count > Self.bioLimit { out.append(.tooLong(.bio)) }
        if card.links.count > Self.linkLimit { out.append(.tooManyLinks) }
        for (index, link) in card.links.enumerated() {
            if link.utf16.count > Self.linkLengthLimit { out.append(.linkTooLong(index)) }
            else if !link.lowercased().hasPrefix("https://") { out.append(.linkNotHTTPS(index)) }
            else if Self.linkPattern.firstMatch(in: link, range: NSRange(link.startIndex..., in: link)) == nil {
                out.append(.linkInvalid(index))
            }
        }
        return out
    }
}

public enum ConnectCardField: String, Sendable, Equatable { case name, role, company, bio }

public enum ConnectCardProblem: Sendable, Equatable {
    case nameMissing
    case tooLong(ConnectCardField)
    case tooManyLinks
    case linkNotHTTPS(Int)
    case linkTooLong(Int)
    case linkInvalid(Int)
}

/// The relay's handle and photo rules.
public enum ConnectRules {
    public static let handlePattern = try! NSRegularExpression(pattern: "^[a-z0-9][a-z0-9_-]{0,31}$")
    public static let maxPhotoBytes = 150 * 1024

    public static func isValidHandle(_ handle: String) -> Bool {
        handlePattern.firstMatch(in: handle, range: NSRange(handle.startIndex..., in: handle)) != nil
    }

    /// JPEG magic bytes and the relay's size limit.
    public static func isAcceptablePhoto(_ data: Data) -> Bool {
        data.count <= maxPhotoBytes && data.count > 3 && data.prefix(3) == Data([0xFF, 0xD8, 0xFF])
    }
}

/// One card the signed-in account owns on the relay (`GET /owners/mine`).
public struct ConnectOwnerCard: Codable, Sendable, Equatable, Identifiable {
    public var ownerId: String
    public var handle: String
    public var card: ConnectCard?
    public var photoUrl: String?
    public var id: String { ownerId }

    public init(ownerId: String, handle: String, card: ConnectCard? = nil, photoUrl: String? = nil) {
        self.ownerId = ownerId
        self.handle = handle
        self.card = card
        self.photoUrl = photoUrl
    }

    private var link: ConnectHandle { ConnectHandle(handle: handle, relayOwnerId: ownerId, linkedAt: .distantPast) }
    /// The public web card the ring opens.
    public var ringURL: URL? { link.ringURL }
    public var shareURL: URL? { link.shareURL }
}

/// What the Profile card shows once the account and the relay have answered.
public enum ConnectOverview: Sendable, Equatable {
    case notSignedIn
    case create
    /// No card bound to the account yet, but ARCA lists pairings made by an
    /// older ARCA Connect build; they appear once Connect claims them.
    case olderPairing([ConnectHandle])
    case cards([ConnectOwnerCard])
}

/// Relay and ARCA server answers the app distinguishes.
public enum ConnectError: Error, Sendable, Equatable {
    case signInRequired
    case handleTaken
    case badHandle
    case badCard
    case badLinks
    case badPhoto
    case photoTooLarge
    case tooManyCards
    case notYourCard
    /// The relay renames only with the card's owner token, which only the device that created it holds.
    case renameNeedsOwnerToken
    case badProof
    /// 503 (proof key or relay key not configured) or 502 (the server could not reach the relay).
    case unavailable
    case rateLimited
    case network
    case unexpected(status: Int, code: String?)

    public enum Origin: Sendable { case server, relay }

    /// Maps a non-success answer by its `{"error": code}` first, then its status.
    public static func from(status: Int, data: Data, origin: Origin) -> ConnectError {
        struct Body: Decodable { let error: String? }
        let code = (try? JSONDecoder().decode(Body.self, from: data))?.error
        switch code {
        case "sign_in_required": return .signInRequired
        case "handle_taken": return .handleTaken
        case "bad_handle": return .badHandle
        case "bad_card", "bad_socials": return .badCard
        case "bad_links": return .badLinks
        case "bad_photo": return .badPhoto
        case "too_large": return .photoTooLarge
        case "too_many_cards": return .tooManyCards
        case "not_your_card": return .notYourCard
        case "rename_needs_owner_token": return .renameNeedsOwnerToken
        case "bad_proof": return .badProof
        case "slow_down": return .rateLimited
        default: break
        }
        switch status {
        case 401 where origin == .server: return .signInRequired
        case 413: return .photoTooLarge
        case 429: return .rateLimited
        case 502, 503, 504: return .unavailable
        default: return .unexpected(status: status, code: code)
        }
    }

    /// The Profile card's "cannot reach" state rather than a message next to a field.
    public var isUnreachable: Bool {
        switch self {
        case .unavailable, .network, .rateLimited, .unexpected: true
        default: false
        }
    }
}
