import Foundation

/// What the chat sidebar draws, built once per change to the history or the
/// projects file — never per keystroke. Search filters the prebuilt rows by a
/// folded haystack, so typing costs a substring check per conversation rather
/// than a pass over every stored turn.
public struct ChatSidebarIndex: Sendable, Equatable {
    /// One conversation, reduced to what a row needs.
    public struct Conversation: Sendable, Equatable, Identifiable {
        public var id: String
        public var title: String
        public var preview: String
        public var lastAt: Date
        public var turnCount: Int
        public var projectId: String?
        public var ignored: Bool
        /// Folded title + preview + every user turn, for search.
        var haystack: String

        public init(id: String, title: String, preview: String, lastAt: Date, turnCount: Int,
                    projectId: String? = nil, ignored: Bool = false, searchText: String = "") {
            self.id = id
            self.title = title
            self.preview = preview
            self.lastAt = lastAt
            self.turnCount = turnCount
            self.projectId = projectId
            self.ignored = ignored
            self.haystack = ChatSidebarIndex.fold([title, preview, searchText].joined(separator: "\n"))
        }
    }

    public struct ProjectSection: Sendable, Equatable, Identifiable {
        public var id: String
        public var name: String
        public var conversations: [Conversation]
        public var count: Int { conversations.count }
        public var lastActivity: Date { conversations.first?.lastAt ?? .distantPast }
    }

    /// The raw material, one per conversation: the caller groups rows once.
    public struct Source: Sendable {
        public var id: String
        public var firstUserText: String?
        public var userTexts: [String]
        public var lastText: String
        public var lastAt: Date
        public var turnCount: Int
        public var legacyProjectName: String?

        public init(id: String, firstUserText: String?, userTexts: [String], lastText: String,
                    lastAt: Date, turnCount: Int, legacyProjectName: String? = nil) {
            self.id = id
            self.firstUserText = firstUserText
            self.userTexts = userTexts
            self.lastText = lastText
            self.lastAt = lastAt
            self.turnCount = turnCount
            self.legacyProjectName = legacyProjectName
        }
    }

    public private(set) var projects: [ProjectSection]
    public private(set) var ungrouped: [Conversation]

    public init(projects: [ProjectSection] = [], ungrouped: [Conversation] = []) {
        self.projects = projects
        self.ungrouped = ungrouped
    }

    public init(sources: [Source], state: ChatProjectsState, untitled: String) {
        var byProject: [String: [Conversation]] = [:]
        var loose: [Conversation] = []
        for source in sources {
            let title = state.titles[source.id]?.title
                ?? ChatTitleMaker.title(firstUserText: source.firstUserText, fallback: source.lastText)
                ?? untitled
            let project = state.project(for: source.id)
            let row = Conversation(
                id: source.id, title: title,
                preview: Self.previewLine(source.lastText),
                lastAt: source.lastAt, turnCount: source.turnCount,
                projectId: project?.id, ignored: state.isIgnored(source.id),
                searchText: source.userTexts.joined(separator: "\n"))
            if let project { byProject[project.id, default: []].append(row) } else { loose.append(row) }
        }
        let newestFirst: (Conversation, Conversation) -> Bool = { ($0.lastAt, $0.id) > ($1.lastAt, $1.id) }
        // Every live project shows, even an empty one the user just made.
        projects = state.liveProjects.map { project in
            ProjectSection(id: project.id, name: project.name,
                           conversations: (byProject[project.id] ?? []).sorted(by: newestFirst))
        }
        .sorted { ($0.lastActivity, $1.name) > ($1.lastActivity, $0.name) }
        ungrouped = loose.sorted(by: newestFirst)
    }

    /// Rows matching `query` (every word must appear), same shape. Projects
    /// whose name matches keep all their chats.
    public func filtered(_ query: String) -> ChatSidebarIndex {
        let words = Self.fold(query).split(whereSeparator: \.isWhitespace).map(String.init)
        guard !words.isEmpty else { return self }
        let matches = { (row: Conversation) in words.allSatisfy { row.haystack.contains($0) } }
        let sections = projects.compactMap { section -> ProjectSection? in
            let name = Self.fold(section.name)
            if words.allSatisfy({ name.contains($0) }) { return section }
            let kept = section.conversations.filter(matches)
            guard !kept.isEmpty else { return nil }
            var copy = section
            copy.conversations = kept
            return copy
        }
        return ChatSidebarIndex(projects: sections, ungrouped: ungrouped.filter(matches))
    }

    public var isEmpty: Bool { projects.isEmpty && ungrouped.isEmpty }

    public var allConversations: [Conversation] {
        projects.flatMap(\.conversations) + ungrouped
    }

    static func fold(_ text: String) -> String {
        text.folding(options: [.caseInsensitive, .widthInsensitive, .diacriticInsensitive],
                     locale: Locale(identifier: "en_US_POSIX"))
    }

    static func previewLine(_ text: String) -> String {
        let collapsed = text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        return CompanionHomeLogic.clipped(collapsed, maxCharacters: 80)
    }
}

/// When to offer "이 대화 <project> 프로젝트에 넣을까요?" — the first one or two
/// exchanges, once, and never after the user decided anything.
public enum ChatProjectPrompt {
    /// Asked after this many user turns, and not past `lastTurn`.
    public static let firstTurn = 1
    public static let lastTurn = 2

    public static func shouldOffer(conversationId: String, userTurns: Int, hasReply: Bool,
                                   state: ChatProjectsState, dismissed: Set<String>) -> Bool {
        guard hasReply, (firstTurn...lastTurn).contains(userTurns) else { return false }
        guard !dismissed.contains(conversationId) else { return false }
        if state.hasManualPlacement(conversationId) { return false }
        return true
    }

    /// The question, in the app's language.
    public static func question(for suggestion: ChatTopicMatcher.Suggestion, korean: Bool) -> String {
        let parts = questionParts(for: suggestion, korean: korean)
        return parts.lead + parts.name + parts.trail
    }

    /// The question split around the project name, so the name can be set
    /// bold instead of quoted.
    public static func questionParts(for suggestion: ChatTopicMatcher.Suggestion,
                                     korean: Bool) -> (lead: String, name: String, trail: String) {
        switch suggestion {
        case .existing(_, let name, _):
            return korean ? ("이 대화 ", name, " 프로젝트에 넣을까요?") : ("Add this chat to the ", name, " project?")
        case .newProject(let name):
            return korean ? ("이 대화로 ", name, " 프로젝트를 만들까요?") : ("Start a ", name, " project with this chat?")
        }
    }
}
