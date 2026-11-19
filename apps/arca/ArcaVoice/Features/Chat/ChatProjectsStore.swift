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
    @ObservationIgnored private var naming: Set<String> = []
    /// Previews and simulator fixtures keep everything in memory.
    @ObservationIgnored private let fileURL: URL?
    @ObservationIgnored private let deviceId: String

    init(state: ChatProjectsState? = nil, persists: Bool = true) {
        let url = persists ? Self.fileURL(accountId: ArcaVoiceApp.activeAccountId) : nil
        fileURL = url
        deviceId = persists ? Self.persistentDeviceId : "fixture"
        self.state = state ?? url.map(Self.load(at:)) ?? ChatProjectsState()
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

    /// Refreshes when a row is edited in place as well as when rows are added.
    func refresh(from entries: [ChatLogEntry]) {
        let snapshot = entries.map(ChatSidebarLogSnapshot.init)
        guard historySnapshot != snapshot else { return }
        historySnapshot = snapshot
        sources = Self.sources(from: entries)
        var adopted = state
        for source in sources { adopted.adoptLegacy(conversationId: source.id, projectName: source.legacyProjectName) }
        if adopted != state { state = adopted; save() }
        rebuild()
    }

    static func sources(from entries: [ChatLogEntry]) -> [ChatSidebarIndex.Source] {
        Dictionary(grouping: entries, by: \.conversationId).compactMap { id, turns in
            let sorted = turns.sorted { $0.createdAt < $1.createdAt }
            guard let last = sorted.last else { return nil }
            let userTexts = sorted.filter { $0.roleRaw == "user" && !$0.text.isEmpty }.map(\.text)
            let lastText = sorted.last { !$0.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }?.text
                ?? (last.imageData != nil ? L("사진", "Photo") : "")
            return ChatSidebarIndex.Source(
                id: id, firstUserText: userTexts.first, userTexts: userTexts,
                lastText: String(MarkdownInlineParser.compact(lastText, allowsLinks: false).characters),
                lastAt: last.createdAt, turnCount: sorted.count,
                legacyProjectName: sorted.first { $0.projectName?.isEmpty == false }?.projectName)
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

    /// Called when a reply lands. Titles the chat (instantly offline, then by
    /// the fast model when there's a key) and works out what to suggest.
    /// Past the prompt window, a confident match is filed automatically —
    /// as an `.auto` decision any manual one replaces.
    func noteExchange(conversationId: String, userTexts: [String], replyText: String,
                      allowModel: Bool = true) {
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

        guard allowModel, userTexts.count <= ChatProjectPrompt.lastTurn, !naming.contains(conversationId),
              fileURL != nil, AccountStore.currentAccountId() == ArcaVoiceApp.activeAccountId,
              let key = ArcaCloud.anthropicKey, !key.isEmpty else { return }
        naming.insert(conversationId)
        let projects = state.liveProjects
        let transcript = "User: \(userTexts.joined(separator: "\nUser: "))\nArca: \(replyText.prefix(400))"
        Task { @MainActor [weak self] in
            defer { self?.naming.remove(conversationId) }
            guard let result = try? await ChatTopicNamer(apiKey: key)
                .name(conversation: transcript, projects: projects.map(\.name)),
                  let self else { return }
            let titleChanged = self.state.setTitle(conversationId, to: result.title, source: .auto, device: self.deviceId)
            // The model only overrides the matcher's guess, never a decision.
            if !self.state.hasManualPlacement(conversationId) {
                if let index = result.projectIndex, projects.indices.contains(index) {
                    self.suggestions[conversationId] = .existing(projectId: projects[index].id,
                                                                 name: projects[index].name, score: 1)
                } else if case .existing = self.suggestions[conversationId] {
                    // Matcher was confident enough; keep it.
                } else if let name = result.newProjectName {
                    self.suggestions[conversationId] = .newProject(name: name)
                }
            }
            if titleChanged { self.commit() }
        }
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
        role = entry.roleRaw
        text = entry.text
        createdAt = entry.createdAt
        project = entry.projectName
        hasImage = entry.imageData != nil
    }
}
