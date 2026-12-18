import Foundation

/// Local opt-in and its last change, kept in the active account's preferences.
/// Changing repositories never transfers authorization to the new destination.
public struct ChatProjectSyncConsent: Codable, Sendable {
    public let repository: String
    public let enabled: Bool
    public let changedAt: Date

    public init(repository: String, enabled: Bool, changedAt: Date = .now) {
        self.repository = repository
        self.enabled = enabled
        self.changedAt = changedAt
    }

    public func allows(repository: String) -> Bool { enabled && self.repository == repository }
}

/// Projects, placements and titles for the chat history — the part of the
/// sidebar that is a decision rather than a turn.
///
/// Kept beside `ChatLogEntry`, not inside it: the rows hold the user's real
/// history and a new column would mean a SwiftData migration on that store.
/// This is one small JSON document per account, merged field by field across
/// devices through its own relay file.
///
/// Merge rules, the same on every device so two devices that saw the same
/// records end up identical:
///
/// - A manual decision (assign, ignore, rename, a title the user typed)
///   always beats an automatic one, whatever their clocks say.
/// - Between two decisions of the same kind, the later one wins; a tie goes to
///   the larger device id, so the result never depends on sync order.
/// - Nothing is removed. Two projects created with the same name on two
///   devices collapse into the older one through `mergedInto`, and placements
///   that point at the younger one follow the alias.
public struct ChatProjectsState: Codable, Sendable, Equatable {
    public var projects: [String: ChatProject]
    public var placements: [String: ChatPlacement]
    public var titles: [String: ChatTitleRecord]

    public init(projects: [String: ChatProject] = [:],
                placements: [String: ChatPlacement] = [:],
                titles: [String: ChatTitleRecord] = [:]) {
        self.projects = projects
        self.placements = placements
        self.titles = titles
    }

    // Every field optional on the way in, so a file written by a newer build
    // with more fields (or an older one with fewer) still opens.
    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        projects = try container.decodeIfPresent([String: ChatProject].self, forKey: .projects) ?? [:]
        placements = try container.decodeIfPresent([String: ChatPlacement].self, forKey: .placements) ?? [:]
        titles = try container.decodeIfPresent([String: ChatTitleRecord].self, forKey: .titles) ?? [:]
    }
}

/// Who made a decision. Raw values are on the wire; only ever add cases.
public enum ChatDecisionSource: String, Codable, Sendable, Comparable {
    case auto
    case manual

    var rank: Int { self == .manual ? 1 : 0 }
    public static func < (a: Self, b: Self) -> Bool { a.rank < b.rank }
}

public struct ChatProject: Codable, Sendable, Equatable, Identifiable {
    public var id: String
    public var name: String
    public var createdAt: Date
    /// Clock for `name`.
    public var updatedAt: Date
    public var editedBy: String
    /// Set when this project turned out to duplicate another; it stays on
    /// disk so a placement written against it on an old device still lands.
    public var mergedInto: String?

    public init(id: String, name: String, createdAt: Date, updatedAt: Date,
                editedBy: String, mergedInto: String? = nil) {
        self.id = id
        self.name = name
        self.createdAt = createdAt
        self.updatedAt = updatedAt
        self.editedBy = editedBy
        self.mergedInto = mergedInto
    }
}

/// Where one conversation sits. `projectId == nil && !ignored` is the user
/// taking it out of a project on purpose; `ignored` is "그냥 두기".
public struct ChatPlacement: Codable, Sendable, Equatable {
    public var projectId: String?
    public var ignored: Bool
    public var source: ChatDecisionSource
    public var updatedAt: Date
    public var editedBy: String

    public init(projectId: String?, ignored: Bool = false, source: ChatDecisionSource,
                updatedAt: Date, editedBy: String) {
        self.projectId = projectId
        self.ignored = ignored
        self.source = source
        self.updatedAt = updatedAt
        self.editedBy = editedBy
    }
}

extension ChatPlacement {
    var tieKey: String { "\(ignored ? 1 : 0)|\(projectId ?? "")" }
}

public struct ChatTitleRecord: Codable, Sendable, Equatable {
    public var title: String
    public var source: ChatDecisionSource
    public var updatedAt: Date
    public var editedBy: String

    public init(title: String, source: ChatDecisionSource, updatedAt: Date, editedBy: String) {
        self.title = title
        self.source = source
        self.updatedAt = updatedAt
        self.editedBy = editedBy
    }
}

public enum ChatProjectError: Error, Equatable, Sendable {
    case emptyName
    /// Another live project already has this name (compared case- and
    /// width-insensitively); carries its id so the caller can offer it.
    case duplicate(existingId: String)
    case unknownProject
}

extension ChatProjectsState {
    /// Projects the user can see: not merged away, sorted by name.
    public var liveProjects: [ChatProject] {
        projects.values.filter { $0.mergedInto == nil }.sorted {
            switch $0.name.localizedStandardCompare($1.name) {
            case .orderedAscending: return true
            case .orderedDescending: return false
            case .orderedSame: return $0.id < $1.id
            }
        }
    }

    /// Follows `mergedInto` to the live project (cycle-safe).
    public func resolve(_ projectId: String?) -> ChatProject? {
        var current = projectId
        var seen = Set<String>()
        while let id = current, let project = projects[id], seen.insert(id).inserted {
            guard let next = project.mergedInto else { return project }
            current = next
        }
        return nil
    }

    public func project(for conversationId: String) -> ChatProject? {
        guard let placement = placements[conversationId], !placement.ignored else { return nil }
        return resolve(placement.projectId)
    }

    public func isIgnored(_ conversationId: String) -> Bool {
        placements[conversationId]?.ignored == true
    }

    /// True once the user said anything about where this chat goes — the
    /// suggestion never comes back after that.
    public func hasManualPlacement(_ conversationId: String) -> Bool {
        placements[conversationId]?.source == .manual
    }

    public func existingProject(named name: String) -> ChatProject? {
        let key = Self.nameKey(name)
        return liveProjects.first { Self.nameKey($0.name) == key }
    }

    // MARK: - Edits

    @discardableResult
    public mutating func createProject(named raw: String, id: String = UUID().uuidString,
                                       now: Date = .now, device: String) throws -> ChatProject {
        let name = Self.cleanName(raw)
        guard !name.isEmpty else { throw ChatProjectError.emptyName }
        if let existing = existingProject(named: name) {
            throw ChatProjectError.duplicate(existingId: existing.id)
        }
        let project = ChatProject(id: id, name: name, createdAt: now, updatedAt: now, editedBy: device)
        projects[id] = project
        return project
    }

    public mutating func renameProject(_ id: String, to raw: String,
                                       now: Date = .now, device: String) throws {
        guard let live = resolve(id) else { throw ChatProjectError.unknownProject }
        let name = Self.cleanName(raw)
        guard !name.isEmpty else { throw ChatProjectError.emptyName }
        if let existing = existingProject(named: name), existing.id != live.id {
            throw ChatProjectError.duplicate(existingId: existing.id)
        }
        projects[live.id]?.name = name
        projects[live.id]?.updatedAt = now
        projects[live.id]?.editedBy = device
    }

    /// Puts a chat in a project (or, with nil, takes it out). An automatic
    /// placement never replaces a manual one; returns false when it didn't.
    @discardableResult
    public mutating func place(_ conversationId: String, in projectId: String?,
                               source: ChatDecisionSource, now: Date = .now, device: String) -> Bool {
        let target = projectId.flatMap { resolve($0)?.id }
        if projectId != nil && target == nil { return false }
        let next = ChatPlacement(projectId: target, source: source, updatedAt: now, editedBy: device)
        if let current = placements[conversationId], current.source > source { return false }
        placements[conversationId] = next
        return true
    }

    /// "그냥 두기": stays ungrouped and is never suggested again.
    public mutating func ignore(_ conversationId: String, now: Date = .now, device: String) {
        placements[conversationId] = ChatPlacement(projectId: nil, ignored: true, source: .manual,
                                                   updatedAt: now, editedBy: device)
    }

    @discardableResult
    public mutating func setTitle(_ conversationId: String, to raw: String, source: ChatDecisionSource,
                                  now: Date = .now, device: String) -> Bool {
        let title = Self.cleanName(raw)
        guard !title.isEmpty else { return false }
        if let current = titles[conversationId], current.source > source { return false }
        titles[conversationId] = ChatTitleRecord(title: title, source: source, updatedAt: now, editedBy: device)
        return true
    }

    /// Projects named on the rows by builds before this file existed
    /// (`ChatLogEntry.projectName`). Ids are derived from the name, so two
    /// devices adopting the same old name agree without talking, and the
    /// placement is dated at the epoch so any real decision since wins.
    public mutating func adoptLegacy(conversationId: String, projectName: String?) {
        guard let projectName else { return }
        let name = Self.cleanName(projectName)
        guard !name.isEmpty, placements[conversationId] == nil else { return }
        let id = "legacy:" + Self.nameKey(name)
        if projects[id] == nil {
            projects[id] = ChatProject(id: id, name: name, createdAt: .init(timeIntervalSince1970: 0),
                                       updatedAt: .init(timeIntervalSince1970: 0), editedBy: "legacy")
        }
        placements[conversationId] = ChatPlacement(
            projectId: id, source: .manual, updatedAt: .init(timeIntervalSince1970: 0), editedBy: "legacy")
        collapseDuplicates()
        if let live = resolve(id)?.id, live != id {
            placements[conversationId]?.projectId = live
        }
    }

    // MARK: - Merge

    /// Field-by-field union of two states. Commutative and idempotent, so
    /// devices converge whatever order their syncs land in.
    public func merged(with other: ChatProjectsState) -> ChatProjectsState {
        var result = self
        for (id, theirs) in other.projects {
            guard let mine = result.projects[id] else { result.projects[id] = theirs; continue }
            var winner = Self.newer(mine, theirs) ? mine : theirs
            winner.createdAt = min(mine.createdAt, theirs.createdAt)
            // Once aliased, stays aliased; two different targets resolve the
            // same way on every device.
            winner.mergedInto = [mine.mergedInto, theirs.mergedInto].compactMap { $0 }.min()
            result.projects[id] = winner
        }
        for (id, theirs) in other.placements {
            guard let mine = result.placements[id] else { result.placements[id] = theirs; continue }
            if Self.wins(theirs.source, theirs.updatedAt, theirs.editedBy, theirs.tieKey,
                         over: mine.source, mine.updatedAt, mine.editedBy, mine.tieKey) {
                result.placements[id] = theirs
            }
        }
        for (id, theirs) in other.titles {
            guard let mine = result.titles[id] else { result.titles[id] = theirs; continue }
            if Self.wins(theirs.source, theirs.updatedAt, theirs.editedBy, theirs.title,
                         over: mine.source, mine.updatedAt, mine.editedBy, mine.title) {
                result.titles[id] = theirs
            }
        }
        result.collapseDuplicates()
        return result
    }

    /// Two live projects with the same name — created offline on two
    /// devices, or one renamed into the other's name before they synced —
    /// become one: the oldest (then smallest id) stays, the rest alias to it.
    public mutating func collapseDuplicates() {
        let groups = Dictionary(grouping: projects.values.filter { $0.mergedInto == nil }) { Self.nameKey($0.name) }
        for (_, group) in groups where group.count > 1 {
            let keeper = group.min { ($0.createdAt, $0.id) < ($1.createdAt, $1.id) }!
            for project in group where project.id != keeper.id {
                projects[project.id]?.mergedInto = keeper.id
            }
        }
    }

    /// Does not backfill metadata from never-shared history. Existing remote
    /// values are preserved; legacy groups stay local unless they are needed to
    /// resolve a shared placement or the user explicitly edited the project.
    public func relayProjection(conversationIDs: Set<String>, preserving remote: Self) -> Self {
        let eligiblePlacements = placements.filter { conversationIDs.contains($0.key) }
        var projectIDs = Set(projects.values.filter { $0.editedBy != "legacy" }.map(\.id))
        projectIDs.formUnion(remote.projects.keys)
        var pending = Array(projectIDs) + eligiblePlacements.values.compactMap(\.projectId)
        var visited = Set<String>()
        while let id = pending.popLast() {
            guard visited.insert(id).inserted else { continue }
            projectIDs.insert(id)
            if let target = projects[id]?.mergedInto { pending.append(target) }
        }
        let outgoing = Self(projects: projects.filter { projectIDs.contains($0.key) },
                            placements: eligiblePlacements,
                            titles: titles.filter { conversationIDs.contains($0.key) })
        return remote.merged(with: outgoing)
    }

    /// Stable bytes for change detection (sorted keys, millisecond timestamps).
    public func encoded() throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        encoder.dateEncodingStrategy = .millisecondsSince1970
        return try encoder.encode(self)
    }

    public static func decoded(from data: Data) throws -> ChatProjectsState {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .millisecondsSince1970
        return try decoder.decode(ChatProjectsState.self, from: data)
    }

    // MARK: - Helpers

    /// Last tiebreak is the content itself, so even two edits stamped with
    /// the same millisecond by the same device pick the same winner everywhere.
    static func newer(_ a: ChatProject, _ b: ChatProject) -> Bool {
        (a.updatedAt, a.editedBy, a.name) >= (b.updatedAt, b.editedBy, b.name)
    }

    static func wins(_ source: ChatDecisionSource, _ at: Date, _ by: String, _ tie: String,
                     over otherSource: ChatDecisionSource, _ otherAt: Date, _ otherBy: String,
                     _ otherTie: String) -> Bool {
        if source != otherSource { return source > otherSource }
        return (at, by, tie) > (otherAt, otherBy, otherTie)
    }

    public static func cleanName(_ raw: String) -> String {
        raw.split(whereSeparator: \.isNewline).first.map(String.init)?
            .split(whereSeparator: \.isWhitespace).joined(separator: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .prefix(60).description ?? ""
    }

    /// "Design", "design " and "ｄｅｓｉｇｎ" are the same project.
    public static func nameKey(_ name: String) -> String {
        cleanName(name).folding(options: [.caseInsensitive, .widthInsensitive, .diacriticInsensitive],
                                locale: Locale(identifier: "en_US_POSIX"))
    }
}

// MARK: - Titles

/// Compact, task-like titles from the user's own words — the offline path,
/// and the fallback when the model call fails. Stays in the user's language
/// because it never translates, only trims.
public enum ChatTitleMaker {
    public static let maxCharacters = 28

    private static let leadingFillers = [
        "혹시", "그럼", "그러면", "아카야", "아카", "arca야", "arca,", "hey arca", "hi arca", "arca",
        "please", "can you", "could you", "would you", "i want to", "i need to", "help me",
    ]
    private static let trailingFillers = [
        "해 주실 수 있나요", "해주실 수 있나요", "해 주세요", "해주세요", "해 줄래", "해줄래", "해 줘", "해줘",
        "알려 주세요", "알려주세요", "알려 줘", "알려줘", "부탁해", "please", "for me",
    ]

    public static func title(firstUserText: String?, fallback: String? = nil) -> String? {
        let source = [firstUserText, fallback].compactMap { $0 }
            .map(firstSentence).first { !$0.isEmpty }
        guard var text = source else { return nil }
        var changed = true
        while changed {
            changed = false
            let lower = text.lowercased()
            for filler in leadingFillers where lower.hasPrefix(filler + " ") || lower == filler {
                text = String(text.dropFirst(filler.count)).trimmingCharacters(in: .whitespacesAndNewlines.union(.punctuationCharacters))
                changed = true
                break
            }
        }
        text = text.trimmingCharacters(in: CharacterSet(charactersIn: "?!.。？！ ~"))
        for filler in trailingFillers where text.lowercased().hasSuffix(filler) && text.count > filler.count + 1 {
            text = String(text.dropLast(filler.count)).trimmingCharacters(in: .whitespaces)
            break
        }
        text = text.trimmingCharacters(in: CharacterSet(charactersIn: "?!.,。？！ ~"))
        guard !text.isEmpty else { return nil }
        if let first = text.first, first.isLowercase, first.isASCII {
            text = first.uppercased() + text.dropFirst()
        }
        return CompanionHomeLogic.clipped(text, maxCharacters: maxCharacters)
    }

    private static func firstSentence(_ raw: String) -> String {
        let line = raw.split(whereSeparator: \.isNewline).first.map(String.init) ?? raw
        let collapsed = line.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        // Cut at a sentence end that leaves enough to read as a title.
        if let range = collapsed.range(of: #"[.?!。？！](\s|$)"#, options: .regularExpression),
           collapsed.distance(from: collapsed.startIndex, to: range.lowerBound) >= 6 {
            return String(collapsed[..<range.upperBound])
        }
        return collapsed
    }
}

// MARK: - Similarity

/// The cheap half of grouping: bag-of-features cosine between a chat and each
/// project's name plus its chats' titles. Latin text is split into words;
/// Hangul into character bigrams, which survive particles ("제주항공에" vs
/// "제주항공") where whole words don't. No network, microseconds per chat.
public enum ChatTopicMatcher {
    public typealias Features = [String: Double]

    /// At or above this, a suggestion names an existing project.
    public static let existingThreshold = 0.34
    /// At or above this, a chat with no word from the user is filed by itself.
    public static let autoPlaceThreshold = 0.62

    public enum Suggestion: Equatable, Sendable {
        case existing(projectId: String, name: String, score: Double)
        case newProject(name: String)
    }

    public struct ProjectProfile: Sendable {
        public var id: String
        public var name: String
        public var features: Features

        public init(id: String, name: String, memberTexts: [String]) {
            self.id = id
            self.name = name
            var features = ChatTopicMatcher.features(name)
            for key in features.keys { features[key]! *= 2 }
            for text in memberTexts {
                for (key, value) in ChatTopicMatcher.features(text) { features[key, default: 0] += value }
            }
            self.features = features
        }
    }

    private static let stopwords: Set<String> = [
        "the", "and", "for", "with", "can", "you", "what", "how", "about", "this", "that", "please",
        "help", "me", "my", "is", "are", "to", "of", "in", "on", "it", "do", "an", "a", "i",
        "does", "did", "which", "when", "where", "why", "who", "whom", "will", "would", "should",
        "could", "much", "many", "any", "some", "there", "their", "your", "our", "we", "they",
        "tell", "know", "need", "want", "get", "make", "find", "look", "up", "out", "at", "by",
        "from", "or", "be", "was", "were", "has", "have", "had", "if", "so", "just", "also",
        "해줘", "해주세요", "알려줘", "어떻게", "뭐야", "그리고", "이거", "그거", "좀", "오늘", "내일",
    ]

    public static func features(_ text: String) -> Features {
        var bag: Features = [:]
        let lowered = text.lowercased()
        for token in lowered.split(whereSeparator: { !$0.isLetter && !$0.isNumber }).map(String.init) {
            guard !stopwords.contains(token) else { continue }
            if token.unicodeScalars.contains(where: isHangul) {
                let chars = Array(token)
                if chars.count == 1 { continue }
                for index in 0..<(chars.count - 1) {
                    bag["k:" + String(chars[index...index + 1]), default: 0] += 1
                }
            } else if token.count >= 2 {
                bag["w:" + token, default: 0] += 1
            }
        }
        return bag
    }

    public static func cosine(_ a: Features, _ b: Features) -> Double {
        guard !a.isEmpty, !b.isEmpty else { return 0 }
        let (small, large) = a.count <= b.count ? (a, b) : (b, a)
        var dot = 0.0
        for (key, value) in small { if let other = large[key] { dot += value * other } }
        guard dot > 0 else { return 0 }
        let norm = { (bag: Features) in bag.values.reduce(0) { $0 + $1 * $1 }.squareRoot() }
        return dot / (norm(a) * norm(b))
    }

    /// Best existing project above the threshold, else a new one named
    /// after the chat. Nil when the chat has nothing to go on.
    public static func suggest(text: String, title: String?, projects: [ProjectProfile],
                               threshold: Double = existingThreshold) -> Suggestion? {
        let chat = features([title ?? "", title ?? "", text].joined(separator: " "))
        guard !chat.isEmpty else { return nil }
        let best = projects.map { ($0, cosine(chat, $0.features)) }
            .max { ($0.1, $1.0.id) < ($1.1, $0.0.id) }
        if let best, best.1 >= threshold {
            return .existing(projectId: best.0.id, name: best.0.name, score: best.1)
        }
        guard let name = projectName(from: title ?? text) else { return nil }
        return .newProject(name: name)
    }

    /// A short project name from a chat title: its first one or two words
    /// that carry meaning ("제주항공 무료취소 문의" → "제주항공 무료취소").
    public static func projectName(from title: String) -> String? {
        let words = ChatProjectsState.cleanName(title)
            .split(whereSeparator: \.isWhitespace).map(String.init)
            .map { $0.trimmingCharacters(in: .punctuationCharacters) }
            .filter { $0.count >= 2 && !stopwords.contains($0.lowercased()) }
        guard let first = words.first else { return nil }
        let name = words.count > 1 && (first + " " + words[1]).count <= 14 ? first + " " + words[1] : first
        return CompanionHomeLogic.clipped(name, maxCharacters: 16)
    }

    private static func isHangul(_ scalar: Unicode.Scalar) -> Bool {
        (0xAC00...0xD7A3).contains(scalar.value) || (0x3131...0x318E).contains(scalar.value)
    }
}
