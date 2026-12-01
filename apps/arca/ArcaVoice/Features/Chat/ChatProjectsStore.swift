import Foundation
import Observation
import ArcaVoiceKit

/// The chat sidebar's projects, placements and titles on this device: one
/// JSON file per account, read once at launch and written on every change,
/// so it works offline and survives relaunch. The relay merges it with the
/// other devices' copy (`RelaySync.syncChatProjects`); the merge rules live in
/// `ChatProjectsState`.
///
/// The chat rows themselves are never touched here — a project is a decision
/// about a conversation, not part of it.
@MainActor
@Observable
final class ChatProjectsStore {
    static var shared: ChatProjectsStore {
        #if DEBUG
        if let override { return override }
        #endif
        return live
    }
    private static let live = ChatProjectsStore()
    #if DEBUG
    /// Rendered previews swap in an in-memory store.
    static var override: ChatProjectsStore?
    #endif

    private(set) var state: ChatProjectsState
    /// The sidebar rows, rebuilt when the history or `state` changes.
    private(set) var index = ChatSidebarIndex()
    /// Suggestions computed for the open chats, by conversation id.
    private(set) var suggestions: [String: ChatTopicMatcher.Suggestion] = [:]

    @ObservationIgnored private var sources: [ChatSidebarIndex.Source] = []
    @ObservationIgnored private var historySnapshot: [ChatSidebarLogSnapshot]?
    /// Previews and simulator fixtures keep everything in memory.
    @ObservationIgnored private let fileURL: URL?
    @ObservationIgnored private let deviceId: String

    convenience init(state: ChatProjectsState? = nil, persists: Bool = true) {
        self.init(state: state,
                  fileURL: persists ? Self.fileURL(accountId: ArcaVoiceApp.activeAccountId) : nil,
                  deviceId: persists ? Self.persistentDeviceId : "fixture")
    }

    init(state: ChatProjectsState? = nil, fileURL: URL?, deviceId: String) {
        self.fileURL = fileURL
        self.deviceId = deviceId
        self.state = state ?? fileURL.map(Self.load(at:)) ?? ChatProjectsState()
    }

    // MARK: - Device identity

    /// Stable per install, so two iPhones on one account still order their
    /// edits deterministically.
    private static var persistentDeviceId: String {
        let key = "chatProjectsDeviceId"
        if let id = UserDefaults.standard.string(forKey: key) { return id }
        let id = "\(VitalsDevice.current)-\(UUID().uuidString.prefix(8).lowercased())"
        UserDefaults.standard.set(id, forKey: key)
        return id
    }

    // MARK: - History → index

    func refresh(from entries: [ChatLogEntry]) {
        refresh(fromSnapshot: entries.map(ChatSidebarLogSnapshot.init))
    }

    /// Refreshes when a row is edited in place as well as when rows are added.
    func refresh(fromSnapshot snapshot: [ChatSidebarLogSnapshot]) {
        guard historySnapshot != snapshot else { return }
        historySnapshot = snapshot
        sources = Self.sources(from: snapshot)
        var adopted = state
        for source in sources { adopted.adoptLegacy(conversationId: source.id, projectName: source.legacyProjectName) }
        if adopted != state { state = adopted; save() }
        rebuild()
    }

    private static func sources(from snapshot: [ChatSidebarLogSnapshot]) -> [ChatSidebarIndex.Source] {
        Dictionary(grouping: snapshot, by: \.conversationID).compactMap { id, turns in
            let sorted = turns.sorted { $0.createdAt < $1.createdAt }
            guard let last = sorted.last else { return nil }
            let userTexts = sorted.filter { $0.role == "user" && !$0.text.isEmpty }.map(\.text)
            let lastText = sorted.last { !$0.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }?.text
                ?? (last.hasImage ? L("사진", "Photo") : "")
            return ChatSidebarIndex.Source(
                id: id, firstUserText: userTexts.first, userTexts: userTexts,
                lastText: String(MarkdownInlineParser.compact(lastText, allowsLinks: false).characters),
                lastAt: last.createdAt, turnCount: sorted.count,
                legacyProjectName: sorted.first { $0.project?.isEmpty == false }?.project)
        }
    }

    private func rebuild() {
        index = ChatSidebarIndex(sources: sources, state: state, untitled: L("제목 없는 대화", "Untitled chat"))
    }

    func title(for conversationId: String) -> String? {
        index.allConversations.first { $0.id == conversationId }?.title
    }

    // MARK: - Edits (all manual)

    @discardableResult
    func createProject(named name: String, placing conversationId: String? = nil) -> ChatProjectError? {
        do {
            let project = try state.createProject(named: name, device: deviceId)
            if let conversationId {
                state.place(conversationId, in: project.id, source: .manual, device: deviceId)
            }
        } catch let error as ChatProjectError {
            // The same name already exists: put the chat there instead of failing.
            if case .duplicate(let existing) = error, let conversationId {
                state.place(conversationId, in: existing, source: .manual, device: deviceId)
                commit()
                return nil
            }
            return error
        } catch {
            return nil
        }
        commit()
        return nil
    }

    @discardableResult
    func renameProject(_ id: String, to name: String) -> ChatProjectError? {
        do {
            try state.renameProject(id, to: name, device: deviceId)
        } catch let error as ChatProjectError {
            return error
        } catch {
            return nil
        }
        commit()
        return nil
    }

    func place(_ conversationId: String, in projectId: String?) {
        state.place(conversationId, in: projectId, source: .manual, device: deviceId)
        commit()
    }

    func ignore(_ conversationId: String) {
        state.ignore(conversationId, device: deviceId)
        commit()
    }

    func renameChat(_ conversationId: String, to title: String) {
        guard state.setTitle(conversationId, to: title, source: .manual, device: deviceId) else { return }
        commit()
    }

    /// Accepts the inline suggestion as offered.
    func accept(_ suggestion: ChatTopicMatcher.Suggestion, for conversationId: String) {
        switch suggestion {
        case .existing(let projectId, _, _): place(conversationId, in: projectId)
        case .newProject(let name): createProject(named: name, placing: conversationId)
        }
    }

    func shouldOffer(_ conversationId: String, userTurns: Int, hasReply: Bool) -> Bool {
        suggestions[conversationId] != nil
            && ChatProjectPrompt.shouldOffer(conversationId: conversationId, userTurns: userTurns,
                                             hasReply: hasReply, state: state, dismissed: [])
    }

    // MARK: - After an exchange

    /// Titles and matches the exchange on-device. Project names and prior chat
    /// content are never sent to a provider for sidebar metadata.
    /// Past the prompt window, a confident local match is filed automatically.
    func noteExchange(conversationId: String, userTexts: [String], replyText: String) {
        guard let first = userTexts.first else { return }
        let previous = state
        let offline = ChatTitleMaker.title(firstUserText: first)
        if let offline, state.titles[conversationId] == nil {
            state.setTitle(conversationId, to: offline, source: .auto, device: deviceId)
        }
        let text = (userTexts + [replyText]).joined(separator: "\n")
        let title = state.titles[conversationId]?.title ?? offline
        let suggestion = ChatTopicMatcher.suggest(text: text, title: title, projects: profiles(excluding: conversationId))
        suggestions[conversationId] = suggestion

        if userTexts.count > ChatProjectPrompt.lastTurn, state.placements[conversationId] == nil,
           case .existing(let projectId, _, let score) = suggestion,
           score >= ChatTopicMatcher.autoPlaceThreshold {
            state.place(conversationId, in: projectId, source: .auto, device: deviceId)
        }
        if state != previous { commit() }

    }

    private func profiles(excluding conversationId: String) -> [ChatTopicMatcher.ProjectProfile] {
        let titles = Dictionary(index.allConversations.map { ($0.id, $0.title) }) { first, _ in first }
        var members: [String: [String]] = [:]
        for (id, placement) in state.placements where id != conversationId && !placement.ignored {
            guard let project = state.resolve(placement.projectId) else { continue }
            if let title = titles[id] { members[project.id, default: []].append(title) }
        }
        return state.liveProjects.map {
            ChatTopicMatcher.ProjectProfile(id: $0.id, name: $0.name, memberTexts: members[$0.id] ?? [])
        }
    }

    // MARK: - Relay

    private(set) var projectSyncConsent: ChatProjectSyncConsent? = ChatProjectsStore.loadConsent()

    private static var consentKey: String {
        AccountDefaults.key("chatProjectSyncConsent", accountId: ArcaVoiceApp.activeAccountId)
    }

    private static func loadConsent() -> ChatProjectSyncConsent? {
        guard !SidebarFixtureMode.isActive, let data = UserDefaults.standard.data(forKey: consentKey) else { return nil }
        return try? JSONDecoder().decode(ChatProjectSyncConsent.self, from: data)
    }

    var relayRepository: String? {
        guard fileURL != nil, AccountStore.currentAccountId() == ArcaVoiceApp.activeAccountId else { return nil }
        return GitHubRelay(accountId: ArcaVoiceApp.activeAccountId)?.repositoryScope
    }

    func allowsRelay(to repository: String) -> Bool {
        projectSyncConsent?.allows(repository: repository) == true && relayRepository == repository
    }

    func setProjectSync(_ enabled: Bool) {
        guard let repository = relayRepository else { return }
        let change = ChatProjectSyncConsent(repository: repository, enabled: enabled)
        guard let data = try? JSONEncoder().encode(change) else { return }
        UserDefaults.standard.set(data, forKey: Self.consentKey)
        projectSyncConsent = change
        DebugTrace.log("privacy: chat project sync \(enabled ? "enabled" : "disabled")")
        if enabled { RelaySync.shared.scheduleSync(after: 0) }
    }

    /// Honor the older wire's group label without rewriting chat rows in the
    /// user's database. The sidecar's existing manual decisions still win.
    func adoptLegacyGroup(conversationId: String, projectName: String?) {
        var adopted = state
        adopted.adoptLegacy(conversationId: conversationId, projectName: projectName)
        guard adopted != state else { return }
        state = adopted
        save()
        rebuild()
    }

    /// Folds the other devices' copy in. Returns true when ours changed.
    @discardableResult
    func absorb(_ remote: ChatProjectsState) -> Bool {
        let merged = state.merged(with: remote)
        guard merged != state else { return false }
        state = merged
        save()
        rebuild()
        return true
    }

    // MARK: - Disk

    private func commit() {
        save()
        rebuild()
        if fileURL != nil { RelaySync.shared.scheduleSync() }
    }

    private func save() {
        guard let fileURL else { return }
        do {
            try FileManager.default.createDirectory(at: fileURL.deletingLastPathComponent(),
                                                    withIntermediateDirectories: true)
            try state.encoded().write(to: fileURL, options: .atomic)
        } catch {
            NSLog("[ARCA chat projects] write failed: %@", "\(error)")
        }
    }

    private static func load(at fileURL: URL) -> ChatProjectsState {
        guard let data = try? Data(contentsOf: fileURL) else { return ChatProjectsState() }
        do {
            return try ChatProjectsState.decoded(from: data)
        } catch {
            // Keep the unreadable file for a human; start fresh beside it.
            let aside = fileURL.deletingPathExtension().appendingPathExtension("unreadable-\(Int(Date().timeIntervalSince1970)).json")
            try? FileManager.default.copyItem(at: fileURL, to: aside)
            NSLog("[ARCA chat projects] unreadable file kept at %@", aside.path)
            return ChatProjectsState()
        }
    }

    private static func fileURL(accountId: String) -> URL {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        let base = support.appendingPathComponent(ArcaEdition.dataFolderName, isDirectory: true)
        guard !AccountStore.isDefault(accountId) else { return base.appendingPathComponent("chat-projects.json") }
        return base.appendingPathComponent("accounts", isDirectory: true)
            .appendingPathComponent(accountId, isDirectory: true)
            .appendingPathComponent("chat-projects.json")
    }
}

struct ChatSidebarLogSnapshot: Equatable {
    let conversationID: String
    let role: String
    let text: String
    let createdAt: Date
    let project: String?
    let hasImage: Bool

    init(_ entry: ChatLogEntry) {
        conversationID = entry.conversationId
        role = PhoneChatStorage.isUserRole(entry.roleRaw) ? "user" : entry.roleRaw
        text = entry.text
        createdAt = entry.createdAt
        project = entry.projectName
        hasImage = entry.imageData != nil
    }
}
