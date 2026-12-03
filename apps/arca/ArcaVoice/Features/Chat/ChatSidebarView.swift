import SwiftUI
import ArcaVoiceKit

/// Arca's chat history: the user's name, search, projects that fold open
/// (count and last activity on the header), and recent chats not in any
/// project. The same view is the iPhone's left drawer and the Mac's list
/// column, so both read the one `ChatProjectsStore` the same way.
///
/// Light and quiet on purpose — one line per chat, a small icon and a
/// concrete title — so it reads as a history, not a dashboard.
struct ChatSidebarView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var store = ChatProjectsStore.shared
    let ownerName: String
    let selectedID: String?
    var desktop = false
    let onNew: () -> Void
    let onOpen: (String) -> Void
    var onDelete: ((String) -> Void)? = nil

    @State private var query = ""
    /// Debounced copy of `query` the list is actually filtered by.
    @State private var appliedQuery = ""
    @State private var searching = false
    @State private var collapsed: Set<String> = Self.loadCollapsed()
    @State private var editor: Editor?
    @State private var editorText = ""
    @State private var editorError: String?
    @FocusState private var searchFocused: Bool

    private enum Editor: Identifiable {
        case newProject(placing: String?)
        case renameProject(String)
        case renameChat(String)
        var id: String {
            switch self {
            case .newProject(let id): return "new-\(id ?? "")"
            case .renameProject(let id): return "rp-\(id)"
            case .renameChat(let id): return "rc-\(id)"
            }
        }
    }

    #if os(iOS)
    @State private var relayHosts: [String] = []
    #endif

    private var visible: ChatSidebarIndex { store.index.filtered(appliedQuery) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            if searching { searchField.padding(.horizontal, 16).padding(.bottom, 10) }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    #if os(iOS)
                    if appliedQuery.isEmpty { mainChatRow }
                    #endif
                    newChatRow
                    #if os(iOS)
                    PhoneRelayHosts(hosts: relayHosts)
                    #endif
                    let index = visible
                    if index.isEmpty && !appliedQuery.isEmpty {
                        Text(L("찾는 대화가 없어요", "No chats match"))
                            .arcaTypography(size: 14, lineHeight: 20)
                            .foregroundStyle(ArcaTheme.mute)
                            .padding(.horizontal, 20).padding(.top, 16)
                    }
                    if !index.projects.isEmpty {
                        sectionLabel(L("프로젝트", "Projects"), trailing: AnyView(newProjectButton))
                        ForEach(index.projects) { section in projectSection(section) }
                    } else if appliedQuery.isEmpty {
                        sectionLabel(L("프로젝트", "Projects"), trailing: AnyView(newProjectButton))
                    }
                    let threads = index.ungrouped.filter { !Self.isMain($0.id) }
                    if !threads.isEmpty {
                        sectionLabel(L("쓰레드", "Threads"))
                        ForEach(threads) { conversation in row(conversation, indented: false) }
                    }
                    if store.index.isEmpty {
                        Text(L("아직 대화가 없어요", "No conversations yet"))
                            .arcaTypography(size: 14, lineHeight: 20)
                            .foregroundStyle(ArcaTheme.mute)
                            .padding(.horizontal, 20).padding(.top, 12)
                    }
                }
                .padding(.bottom, 24)
            }
            .scrollDismissesKeyboard(.immediately)
            #if os(iOS)
            .task {
                guard !SidebarFixtureMode.isActive else { return }
                while !Task.isCancelled {
                    relayHosts = (try? await PhoneRelay.shared.hosts()) ?? []
                    try? await Task.sleep(for: .seconds(30))
                }
            }
            #endif
        }
        .foregroundStyle(ArcaTheme.ink)
        .task(id: query) {
            // Typing filters the prebuilt rows after a short pause, never
            // rescans the history.
            if !query.isEmpty { try? await Task.sleep(for: .milliseconds(120)) }
            guard !Task.isCancelled else { return }
            appliedQuery = query
        }
        .alert(editorTitle, isPresented: Binding(get: { editor != nil }, set: { if !$0 { editor = nil } })) {
            TextField(L("이름", "Name"), text: $editorText)
            Button(L("저장", "Save"), action: commitEditor)
            Button(L("취소", "Cancel"), role: .cancel) { editor = nil }
        } message: {
            if let editorError { Text(editorError) }
        }
    }

    // MARK: - Header

    private var header: some View {
        HStack(alignment: .center, spacing: 10) {
            Text(ownerName.isEmpty ? "Arca" : ownerName)
                .arcaTypography(size: desktop ? 22 : 28, lineHeight: desktop ? 28 : 34, weight: .bold,
                                tracking: desktop ? -0.35 : -0.5)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityAddTraits(.isHeader)
            roundButton(symbol: searching ? "xmark" : "magnifyingglass",
                        label: searching ? L("검색 닫기", "Close search") : L("대화 검색", "Search chats")) {
                withAnimation(motion) {
                    searching.toggle()
                    if !searching { query = ""; appliedQuery = "" }
                }
                searchFocused = searching
            }
        }
        .padding(.leading, 20).padding(.trailing, 14)
        .padding(.top, desktop ? 14 : 8).padding(.bottom, 14)
    }

    private var searchField: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").font(.system(size: 14, weight: .medium))
                .foregroundStyle(ArcaTheme.mute).accessibilityHidden(true)
            TextField(L("대화와 프로젝트 검색", "Search chats and projects"), text: $query)
                .textFieldStyle(.plain)
                .focused($searchFocused)
                .arcaTypography(size: 15, lineHeight: 20)
                #if os(iOS)
                .submitLabel(.search)
                #endif
        }
        .padding(.horizontal, 12).frame(height: 38)
        .background(ArcaTheme.surface, in: Capsule())
        .transition(.opacity)
    }

    private func roundButton(symbol: String, label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol).font(.system(size: desktop ? 14 : 17, weight: .medium))
                .frame(width: desktop ? 34 : 44, height: desktop ? 34 : 44)
                .arcaGlass(radius: desktop ? 17 : 22, desktop: desktop)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        #if os(macOS)
        .help(label)
        .arcaInteractiveCursor()
        #endif
    }

    private static func isMain(_ id: String) -> Bool {
        #if os(iOS)
        id == PhoneChatStorage.mainID
        #else
        false
        #endif
    }

    #if os(iOS)
    /// Pinned at the top: the one ongoing chat with Arca, apart from the per-project threads.
    private var mainChatRow: some View {
        let id = PhoneChatStorage.mainID
        let selected = selectedID == id || selectedID == nil
        let last = store.index.allConversations.first { $0.id == id }
        return Button { onOpen(id) } label: {
            HStack(spacing: 12) {
                ArcaPetFrame(size: 34, t: 0, mood: .idle, pose: PetPose(), showsShadow: false)
                    .frame(width: 40, height: 40)
                    .background(ArcaTheme.o1.opacity(0.12), in: Circle())
                VStack(alignment: .leading, spacing: 1) {
                    Text("Arca").arcaTypography(size: 17, lineHeight: 22, weight: .semibold)
                    Text(last?.preview.isEmpty == false ? last!.preview : L("메인 채팅", "Main chat"))
                        .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.mute).lineLimit(1)
                }
                Spacer(minLength: 0)
                if let last {
                    Text(Self.relative(last.lastAt)).arcaTypography(size: 12, lineHeight: 16)
                        .foregroundStyle(ArcaTheme.mute).fixedSize()
                }
            }
            .padding(.horizontal, 12).padding(.vertical, 10)
            .background(selected ? ArcaTheme.surface : .clear, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.arcaPress)
        .padding(.horizontal, 8).padding(.bottom, 6)
        .accessibilityLabel(L("메인 채팅", "Main chat"))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
    #endif

    private var newChatRow: some View {
        Button(action: onNew) {
            HStack(spacing: 12) {
                Image(systemName: "square.and.pencil").font(.system(size: 16, weight: .medium))
                    .frame(width: 22)
                Text(desktop ? L("새 대화", "New chat") : L("새 쓰레드", "New thread"))
                    .arcaTypography(size: desktop ? 15 : 17, lineHeight: 22, weight: .medium)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 14).frame(height: desktop ? 40 : 50)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: desktop ? 14 : 18, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.arcaPress)
        .padding(.horizontal, 12).padding(.bottom, 8)
        .accessibilityLabel(L("새 대화", "New chat"))
    }

    private var newProjectButton: some View {
        Button {
            edit(.newProject(placing: nil), text: "")
        } label: {
            Image(systemName: "plus").font(.system(size: 13, weight: .semibold))
                .frame(width: 28, height: 28).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(ArcaTheme.mute)
        .accessibilityLabel(L("새 프로젝트", "New project"))
    }

    private func sectionLabel(_ text: String, trailing: AnyView? = nil) -> some View {
        HStack {
            Text(text).arcaTypography(size: 13, lineHeight: 18, weight: .medium)
                .foregroundStyle(ArcaTheme.mute)
                .accessibilityAddTraits(.isHeader)
            Spacer()
            trailing
        }
        // Fixed height so the "+" on 프로젝트 doesn't push its first row lower
        // than 최근 대화's.
        .frame(minHeight: 28)
        .padding(.leading, 20).padding(.trailing, 12)
        .padding(.top, 18).padding(.bottom, 4)
    }

    // MARK: - Projects

    private func projectSection(_ section: ChatSidebarIndex.ProjectSection) -> some View {
        // A search keeps every match visible, folded or not.
        let open = !collapsed.contains(section.id) || !appliedQuery.isEmpty
        return VStack(alignment: .leading, spacing: 0) {
            Button {
                withAnimation(motion) { toggle(section.id) }
                haptic()
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 11, weight: .semibold))
                        .rotationEffect(.degrees(open ? 90 : 0))
                        .foregroundStyle(ArcaTheme.mute)
                        .frame(width: 14)
                    Image(systemName: "folder").font(.system(size: 14, weight: .medium))
                        .foregroundStyle(ArcaTheme.dim)
                        .frame(width: 18)
                    Text(section.name)
                        .arcaTypography(size: desktop ? 14 : 16, lineHeight: 21, weight: .semibold)
                        .lineLimit(1)
                    Spacer(minLength: 6)
                    Text(meta(section))
                        .arcaTypography(size: 12, lineHeight: 16)
                        .foregroundStyle(ArcaTheme.mute)
                        .lineLimit(1).fixedSize()
                }
                .padding(.leading, 16).padding(.trailing, 16)
                .frame(minHeight: desktop ? 34 : 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(section.name), \(meta(section))")
            .accessibilityValue(open ? L("펼침", "Expanded") : L("접힘", "Collapsed"))
            .accessibilityHint(L("두 번 탭하면 접거나 펼쳐요", "Double-tap to expand or collapse"))
            .contextMenu {
                Button(L("이름 바꾸기", "Rename")) { edit(.renameProject(section.id), text: section.name) }
            }
            if open {
                if section.conversations.isEmpty {
                    Text(L("아직 대화가 없어요", "No chats yet"))
                        .arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(ArcaTheme.mute)
                        .padding(.leading, Self.childIndent).padding(.vertical, 6)
                }
                ForEach(section.conversations) { conversation in row(conversation, indented: true) }
            }
        }
    }

    /// Where a project's chats start: their icon sits under the project
    /// name (16 + chevron 14 + 10 + folder 18 + 10), so the titles read as
    /// clearly inside it.
    private static let childIndent: CGFloat = 68

    private func meta(_ section: ChatSidebarIndex.ProjectSection) -> String {
        let count = L("\(section.count)개", "\(section.count)")
        guard section.count > 0 else { return count }
        return "\(count) · \(Self.relative(section.lastActivity))"
    }

    // MARK: - Rows

    private func row(_ conversation: ChatSidebarIndex.Conversation, indented: Bool) -> some View {
        let selected = conversation.id == selectedID
        return Button { onOpen(conversation.id) } label: {
            HStack(spacing: 10) {
                Image(systemName: Self.icon(for: conversation.id))
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(ArcaTheme.dim)
                    .frame(width: 16)
                Text(conversation.title)
                    .arcaTypography(size: desktop ? 14 : 16, lineHeight: 21, weight: selected ? .semibold : .regular)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(Self.relative(conversation.lastAt))
                    .arcaTypography(size: 12, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.mute).fixedSize()
            }
            .padding(.leading, indented ? Self.childIndent : 18).padding(.trailing, 16)
            .frame(minHeight: desktop ? 34 : 44)
            .background {
                if selected {
                    RoundedRectangle(cornerRadius: 12, style: .continuous).fill(ArcaTheme.surface)
                        .padding(.horizontal, 8)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(conversation.title)
        .accessibilityValue(Self.relative(conversation.lastAt))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .contextMenu { rowMenu(conversation) }
    }

    @ViewBuilder private func rowMenu(_ conversation: ChatSidebarIndex.Conversation) -> some View {
        Menu(L("프로젝트로 옮기기", "Move to project")) {
            ForEach(store.state.liveProjects) { project in
                Button(project.name) { store.place(conversation.id, in: project.id) }
                    .disabled(project.id == conversation.projectId)
            }
            Divider()
            Button(L("새 프로젝트…", "New project…")) { edit(.newProject(placing: conversation.id), text: "") }
        }
        if conversation.projectId != nil {
            Button(L("프로젝트에서 빼기", "Remove from project")) { store.place(conversation.id, in: nil) }
        }
        Button(L("이름 바꾸기", "Rename")) { edit(.renameChat(conversation.id), text: conversation.title) }
        ItemLinkCopyButton(kind: .thread, id: conversation.id)
        if let onDelete {
            Divider()
            Button(L("삭제", "Delete"), role: .destructive) { onDelete(conversation.id) }
        }
    }

    // MARK: - Editing

    private var editorTitle: String {
        switch editor {
        case .newProject: return L("새 프로젝트", "New project")
        case .renameProject: return L("프로젝트 이름 바꾸기", "Rename project")
        case .renameChat: return L("대화 이름 바꾸기", "Rename chat")
        case nil: return ""
        }
    }

    private func edit(_ next: Editor, text: String) {
        editorText = text
        editorError = nil
        editor = next
    }

    private func commitEditor() {
        guard let editor else { return }
        let error: ChatProjectError?
        switch editor {
        case .newProject(let placing): error = store.createProject(named: editorText, placing: placing)
        case .renameProject(let id): error = store.renameProject(id, to: editorText)
        case .renameChat(let id): store.renameChat(id, to: editorText); error = nil
        }
        self.editor = nil
        if let error {
            // Reopen with the reason; the name the user typed stays.
            editorError = Self.message(for: error)
            DispatchQueue.main.async { self.editor = editor }
        } else {
            haptic()
        }
    }

    static func message(for error: ChatProjectError) -> String {
        switch error {
        case .emptyName: return L("이름을 입력해 주세요", "Enter a name")
        case .duplicate: return L("같은 이름의 프로젝트가 이미 있어요", "A project with that name already exists")
        case .unknownProject: return L("프로젝트를 찾지 못했어요", "Couldn't find that project")
        }
    }

    // MARK: - Helpers

    private var motion: Animation? {
        reduceMotion ? nil : .spring(response: 0.32, dampingFraction: 0.86)
    }

    private func toggle(_ id: String) {
        if collapsed.contains(id) { collapsed.remove(id) } else { collapsed.insert(id) }
        UserDefaults.standard.set(Array(collapsed), forKey: "chatSidebarCollapsed")
    }

    private static func loadCollapsed() -> Set<String> {
        Set(UserDefaults.standard.stringArray(forKey: "chatSidebarCollapsed") ?? [])
    }

    private func haptic() {
        #if os(iOS)
        UISelectionFeedbackGenerator().selectionChanged()
        #endif
    }

    /// The kind of chat, by where it started.
    static func icon(for conversationId: String) -> String {
        if conversationId == ChatSession.voiceConversationId { return "waveform" }
        if conversationId.hasPrefix("meeting-") { return "person.2" }
        if conversationId.hasPrefix("share-") { return "square.and.arrow.down" }
        if conversationId.hasPrefix("window-") { return "macwindow" }
        return "bubble.left"
    }

    static func relative(_ date: Date, now: Date = .now, calendar: Calendar = .current) -> String {
        if calendar.isDate(date, inSameDayAs: now) { return date.formatted(date: .omitted, time: .shortened) }
        if let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: date),
                                              to: calendar.startOfDay(for: now)).day, days < 7 {
            return days == 1 ? L("어제", "Yesterday") : date.formatted(.dateTime.weekday(.wide))
        }
        return date.formatted(.dateTime.month(.abbreviated).day())
    }
}

/// "이 대화 제주항공 프로젝트에 넣을까요?" — under the first reply or two,
/// never again once the user picked anything. × in the corner leaves the chat
/// where it is.
struct ChatProjectSuggestionBar: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ScaledMetric(relativeTo: .body) private var chipHeight = 34.0
    var store = ChatProjectsStore.shared
    let conversationId: String
    let suggestion: ChatTopicMatcher.Suggestion
    @State private var picking = false
    @State private var naming = false
    @State private var newName = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Image(systemName: "folder.badge.plus").font(.system(size: 13, weight: .medium))
                    .foregroundStyle(ArcaTheme.o1).accessibilityHidden(true)
                question
                    .arcaTypography(size: 14, lineHeight: 19, weight: .medium)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.trailing, 26)
            // Three chips on one line when they fit; otherwise two lines,
            // then one per line at the largest text sizes.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 6) { addChip; otherChip; newChip }
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 6) { addChip; otherChip }
                    newChip
                }
                VStack(alignment: .leading, spacing: 6) { addChip; otherChip; newChip }
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(alignment: .topTrailing) { dismissButton }
        .accessibilityElement(children: .contain)
        .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
        .confirmationDialog(L("프로젝트 고르기", "Choose a project"), isPresented: $picking) {
            ForEach(store.state.liveProjects) { project in
                Button(project.name) { store.place(conversationId, in: project.id) }
            }
        }
        .alert(L("새 프로젝트", "New project"), isPresented: $naming) {
            TextField(L("프로젝트 이름", "Project name"), text: $newName)
            Button(L("만들기", "Create")) { store.createProject(named: newName, placing: conversationId) }
            Button(L("취소", "Cancel"), role: .cancel) {}
        }
    }

    /// The project name in bold instead of quotes.
    private var question: Text {
        let parts = ChatProjectPrompt.questionParts(for: suggestion, korean: ArcaLanguage.isKorean)
        return Text(parts.lead) + Text(parts.name).font(ArcaFont.font(14, weight: .bold)) + Text(parts.trail)
    }

    private var addChip: some View {
        chip(L("넣기", "Add"), primary: true) { store.accept(suggestion, for: conversationId) }
    }

    @ViewBuilder private var otherChip: some View {
        if !store.state.liveProjects.isEmpty {
            chip(L("다른 프로젝트", "Other project")) { picking = true }
        }
    }

    private var newChip: some View {
        chip(L("새로 만들기", "New project")) {
            if case .newProject(let name) = suggestion { newName = name } else { newName = "" }
            naming = true
        }
    }

    /// Same as the old "그냥 두기" chip: the chat stays where it is and the
    /// offer never comes back. 44 pt target around a small glyph.
    private var dismissButton: some View {
        Button {
            #if os(iOS)
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            #endif
            store.ignore(conversationId)
        } label: {
            Image(systemName: "xmark").font(.system(size: 12, weight: .semibold))
                .foregroundStyle(ArcaTheme.mute)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(.top, 2).padding(.trailing, 2)
        .accessibilityLabel(L("그냥 두기", "Leave it"))
        #if os(macOS)
        .help(L("그냥 두기", "Leave it"))
        .arcaInteractiveCursor()
        #endif
    }

    private func chip(_ title: String, primary: Bool = false, action: @escaping () -> Void) -> some View {
        Button {
            #if os(iOS)
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            #endif
            action()
        } label: {
            Text(title).arcaTypography(size: 14, lineHeight: 18, weight: .medium)
                .multilineTextAlignment(.leading)
                .padding(.horizontal, 13).frame(minHeight: chipHeight)
                .foregroundStyle(primary ? ArcaTheme.primaryGlyph : ArcaTheme.ink)
                .background(primary ? ArcaTheme.primaryButton : ArcaTheme.surface2, in: Capsule())
                .overlay { if !primary { Capsule().strokeBorder(ArcaTheme.line, lineWidth: 1) } }
        }
        .buttonStyle(.arcaPress)
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
    }
}
