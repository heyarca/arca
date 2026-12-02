import Foundation

/// A shareable pointer to one existing Arca item.
///
/// The link carries only the kind and the id, never a title or content, so a
/// link pasted into Slack or mail leaks nothing. Whoever opens it still needs
/// the item in their own signed-in store; anything else reads 찾을 수 없어요.
///
///     https://link.heyarca.app/t/<kind>/<id>   (universal link)
///     arca://t/<kind>/<id>                     (custom-scheme fallback)
public struct ItemLink: Hashable, Sendable {
    public enum Kind: String, CaseIterable, Sendable {
        /// A chat conversation (`ChatLogEntry.conversationId`).
        case thread
        /// A to-do (`TodoTask.uid`).
        case task
        /// Something waiting for the owner's yes (`ReplyProposal.uid` / `ActionProposal.uid`).
        case approval
        /// A meeting note (`RecordingSession.directoryName`).
        case note
    }

    public static let host = "link.heyarca.app"
    /// The app's own schemes (release, beta, test builds).
    public static let schemes: Set<String> = ["arca", "arca-beta", "arca-test"]
    static let marker = "t"
    static let maxIDLength = 128

    public let kind: Kind
    public let id: String

    /// nil when the id isn't one a link may carry.
    public init?(kind: Kind, id: String) {
        guard Self.isValidID(id) else { return nil }
        self.kind = kind
        self.id = id
    }

    /// Ids are opaque: UUIDs, `window-2026-12-02`, `iphone-local-<uuid>`… Only
    /// URL-safe characters, so building never needs escaping and parsing never
    /// sees `/`, `..` or whitespace.
    public static func isValidID(_ id: String) -> Bool {
        guard !id.isEmpty, id.count <= maxIDLength, id != ".", id != ".." else { return false }
        return id.unicodeScalars.allSatisfy { scalar in
            switch scalar {
            case "a"..."z", "A"..."Z", "0"..."9", "-", "_", ".": return true
            default: return false
            }
        }
    }

    public var universalURL: URL {
        URL(string: "https://\(Self.host)/\(Self.marker)/\(kind.rawValue)/\(id)")!
    }

    public func appURL(scheme: String = "arca") -> URL {
        URL(string: "\(scheme)://\(Self.marker)/\(kind.rawValue)/\(id)")!
    }

    /// Parses either form. Anything else — pairing links, `arca://record`,
    /// other hosts, extra path segments, empty or unsafe ids — is nil, so the
    /// existing URL handlers keep seeing every URL they handled before.
    public init?(url: URL) {
        guard let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
              let scheme = components.scheme?.lowercased(),
              let host = components.host?.lowercased() else { return nil }
        // percentEncodedPath keeps `%2F` from turning into an extra segment.
        let segments = components.percentEncodedPath
            .split(separator: "/", omittingEmptySubsequences: false).dropFirst().map { $0 }
        if scheme == "https", host == Self.host {
            guard components.port == nil, components.user == nil,
                  segments.count == 3, segments[0] == Self.marker else { return nil }
            self.init(kindRaw: segments[1], id: segments[2])
        } else if Self.schemes.contains(scheme), host == Self.marker {
            guard segments.count == 2 else { return nil }
            self.init(kindRaw: segments[0], id: segments[1])
        } else {
            return nil
        }
    }

    private init?(kindRaw: Substring, id: Substring) {
        guard let kind = Kind(rawValue: String(kindRaw)) else { return nil }
        self.init(kind: kind, id: String(id))
    }
}

/// Holds one opened link until the app can show it: a cold launch delivers the
/// URL before onboarding/sign-in is done, and that link must survive it.
/// The newest link wins; a link is handed out exactly once.
public struct ItemLinkQueue: Sendable {
    public private(set) var pending: ItemLink?
    public init() {}

    public mutating func enqueue(_ link: ItemLink) { pending = link }

    /// The link to show now, or nil while not ready (it stays queued).
    public mutating func take(ready: Bool) -> ItemLink? {
        guard ready, let link = pending else { return nil }
        pending = nil
        return link
    }
}
