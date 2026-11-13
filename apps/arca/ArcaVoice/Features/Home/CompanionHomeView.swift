#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

/// Section titles and symbols now come from `ArcaSection`, shared with the
/// iPhone, so the two apps can't drift into calling the same thing by different
/// names again.
typealias CompanionHomeMode = ArcaSection

enum MacShellMetrics {
    static let sidebarWidth: CGFloat = 232
    static let inspectorWidth: CGFloat = 374
    static let separator = ArcaTheme.ink.opacity(0.07)
    static let toolbarButtonSize: CGFloat = 36
    /// Bell + 8-point gap + inspector toggle + trailing inset. Bell is temporary.
    static let toolbarReservedWidth: CGFloat = 96
}

enum CompanionHomeViewModel {
    static func ownerDisplayName(_ raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !["Me", "나", "You"].contains(trimmed) else { return "" }
        return trimmed.hasSuffix("님") ? trimmed : "\(trimmed)님"
    }

    static func greeting(ownerName: String, date: Date = .now) -> String {
        let hour = Calendar.current.component(.hour, from: date)
        let timeWord: String
        switch hour {
        case 5..<11: timeWord = L("좋은 아침이에요", "Good morning")
        case 11..<17: timeWord = L("좋은 오후예요", "Good afternoon")
        case 17..<22: timeWord = L("좋은 저녁이에요", "Good evening")
        default: timeWord = L("편안한 밤이에요", "Good night")
        }
        let name = ownerDisplayName(ownerName)
        return name.isEmpty ? timeWord : "\(timeWord), \(name)"
    }

    static func earliestDate(sessions: [RecordingSession],
                             facts: [MemoryFact],
                             chatEntries: [ChatLogEntry]) -> Date? {
        (sessions.map(\.createdAt) + facts.map(\.createdAt) + chatEntries.map(\.createdAt)).min()
    }

    static func fallbackRemark(dayCount: Int, memoryCount: Int) -> String {
        let variants = [
            L("함께한 지 D+\(dayCount)일이에요. 기억 \(memoryCount)개를 모았어요.",
              "Day D+\(dayCount) together. I've saved \(memoryCount) memories."),
            L("D+\(dayCount)일째, 기억 \(memoryCount)개를 간직하고 있어요.",
              "Day D+\(dayCount). I'm keeping \(memoryCount) memories."),
            L("처음 만난 날부터 기억이 \(memoryCount)개 쌓였어요.",
              "\(memoryCount) memories since the day we met."),
        ]
        return variants[abs(dayCount + memoryCount) % variants.count]
    }
}

struct CompanionHomeView: View {
    @Environment(\.colorScheme) private var colorScheme
    @State private var services = AppServices.shared
    @Environment(\.modelContext) private var modelContext
    @Query(sort: \RecordingSession.createdAt, order: .reverse) private var sessions: [RecordingSession]
    @Query(sort: \MemoryFact.createdAt, order: .reverse) private var facts: [MemoryFact]
    @Query(sort: \ChatLogEntry.createdAt, order: .forward) private var chatLog: [ChatLogEntry]
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw != "done" && $0.stateRaw != "failed" && $0.stateRaw != "trashed" })
    private var openTasks: [TodoTask]
    @Query(filter: #Predicate<ActionProposal> { $0.stateRaw == "proposed" || $0.stateRaw == "failed" })
    private var pendingActions: [ActionProposal]
    @Query(filter: #Predicate<ReplyProposal> { $0.stateRaw == "proposed" })
    private var pendingReplies: [ReplyProposal]

    @State private var mode: CompanionHomeMode = .home
    @State private var activeConversationId: String?
    @State private var chat = ChatSession()
    @State private var selectedSession: RecordingSession?
    @State private var showRecorder = false
    @State private var pasteMessageRequest = 0
    @State private var showRightRail = false
    @State private var memorySearch = ""
    @State private var remark = MemoryRemarkProvider()
    @State private var projectDialogConversationId: String?
    @State private var newProjectName = ""
    /// The post-hatch walk-through, shown once per account until skipped or finished.
    @State private var showTour = AccountDefaults.bool(MacOnboarding.onboardedKey) == true
        && AccountDefaults.bool(CompanionTour.doneKey) != true
    @State private var tourFocus: ArcaSection?
    @State private var sidebarFrames: [ArcaSection: CGRect] = [:]

    init(initialSection: ArcaSection = .home, selectedSession: RecordingSession? = nil,
         showingRecorder: Bool = false, showingRightRail: Bool = false) {
        _mode = State(initialValue: initialSection)
        _selectedSession = State(initialValue: selectedSession)
        _showRecorder = State(initialValue: showingRecorder)
        _showRightRail = State(initialValue: showingRightRail)
    }

    private var coordinator: RecordingCoordinator { services.coordinator }
    private var ownerName: String { CompanionHomeViewModel.ownerDisplayName(services.ownerName) }

    static let minWindowWidth: CGFloat = 900
    static let railDockWidth: CGFloat = 1428
    static let sidebarCollapseWidth: CGFloat = 1053

    /// Starts high so a wide window never flashes the floating rail on launch.
    @State private var shellWidth: CGFloat = 10_000
    private var railDocked: Bool { shellWidth >= Self.railDockWidth }
    private var compactSidebar: Bool { shellWidth < Self.sidebarCollapseWidth }

    /// A single overlay instance keeps the in-progress draft when the inspector
    /// changes between a reserved docked column and a narrow-window drawer.
    private var todoRail: some View {
        CompanionTodoRail()
            .frame(width: MacShellMetrics.inspectorWidth)
            .frame(maxHeight: .infinity)
            .background(ArcaTheme.bg.ignoresSafeArea())
            .arcaLegacyDark()
            .overlay(alignment: .leading) {
                // A Divider outside a stack draws horizontally, across
                // the middle of the drawer; this is the vertical edge.
                Rectangle()
                    .fill(railDocked ? Color.clear : MacShellMetrics.separator)
                    .frame(width: 1)
            }
            .shadow(color: railDocked ? .clear : .black.opacity(0.5), radius: 18, x: -6)
            .transition(.move(edge: .trailing).combined(with: .opacity))
    }

    var body: some View {
        HStack(spacing: 0) {
            sidebar
                .frame(width: compactSidebar ? 76 : MacShellMetrics.sidebarWidth)
            centerPane
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            if showRightRail && railDocked {
                // The rail itself lives in the trailing overlay — one
                // instance, so its draft survives crossing the breakpoint.
                // Docked, only its column is reserved here.
                Group {
                    Rectangle().fill(MacShellMetrics.separator).frame(width: 1)
                    Color.clear
                        .frame(width: MacShellMetrics.inspectorWidth)
                }
                .transition(.move(edge: .trailing).combined(with: .opacity))
            }
        }
        .padding(1)
        .frame(minWidth: Self.minWindowWidth, minHeight: 700)
        .ignoresSafeArea(.container, edges: .top)
        .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { shellWidth = $0 }
        .overlay(alignment: .trailing) {
            // One rail instance for both layouts — docked it sits in the
            // reserved trailing column; narrow it floats as a drawer over
            // the page. Drawer styling lives in todoRail above and only
            // switches on when the window is undocked.
            if showRightRail {
                todoRail
            }
        }
        .background(ArcaBackground())
        .clipShape(RoundedRectangle(cornerRadius: 26, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 26, style: .continuous)
            .strokeBorder(ArcaTheme.ink.opacity(colorScheme == .light ? 0.10 : 0.14)))
        .background(MacWindowChrome())
        .foregroundStyle(ArcaTheme.ink)
        .overlay(alignment: .topTrailing) {
            shellToolbar.padding(.top, 16).padding(.trailing, 16)
        }
        // Recording failures were invisible on the Mac — same silent-death
        // class the iPhone home had. Now they land as a dismissible banner.
        .overlay(alignment: .top) {
            if let error = services.coordinator.errorMessage {
                HStack(spacing: 10) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(.orange)
                    Text(error)
                        .font(.callout)
                        .lineLimit(2)
                    Spacer()
                    if error.localizedCaseInsensitiveContains("마이크") || error.localizedCaseInsensitiveContains("microphone") {
                        Button {
                            MacPermissionCoach.shared.begin(.microphone)
                        } label: {
                            Text(L("설정 열기", "Open Settings"))
                                .font(.caption.weight(.bold))
                                .padding(.horizontal, 10).padding(.vertical, 5)
                                .background(.orange, in: Capsule())
                                .foregroundStyle(.black)
                        }
                        .buttonStyle(.arcaPress)
                    }
                    Button {
                        services.coordinator.errorMessage = nil
                    } label: {
                        Image(systemName: "xmark")
                            .font(.caption.weight(.bold))
                            .foregroundStyle(ArcaTheme.dim)
                    }
                    .buttonStyle(.arcaPress)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
                .overlay(RoundedRectangle(cornerRadius: 26).strokeBorder(ArcaTheme.o1.opacity(0.5)))
                .padding(.top, 12)
                .padding(.horizontal, 20)
                .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .animation(.spring(duration: 0.35), value: services.coordinator.errorMessage != nil)
        .overlay(alignment: .topTrailing) {
            ProposalToast()
                .padding(.top, 12)
                .padding(.trailing, 20)
        }
        #if DEBUG
        // `-arcaSnapshotDir <dir>`: walk the main sections and write every
        // window to PNG from inside the app — works with the screen locked,
        // where `screencapture -l` can't read windows.
        .task {
            guard let dir = UserDefaults.standard.string(forKey: "arcaSnapshotDir") else { return }
            for section in [ArcaSection.home, .chat, .tasks, .library, .memory] {
                mode = section
                try? await Task.sleep(for: .seconds(3))
                for (i, window) in NSApp.windows.enumerated() where window.isVisible {
                    guard let view = window.contentView,
                          let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { continue }
                    view.cacheDisplay(in: view.bounds, to: rep)
                    try? rep.representation(using: .png, properties: [:])?
                        .write(to: URL(fileURLWithPath: dir).appendingPathComponent("mac-\(section.rawValue)-w\(i).png"))
                }
            }
        }
        #endif
        .onPreferenceChange(SidebarFramesKey.self) { frames in
            sidebarFrames.merge(frames) { _, new in new }
            TourDirector.shared.refreshPlacement()
        }
        .onAppear {
            guard showTour, !TourDirector.shared.isActive else { return }
            // The guide is the floating ARCA; make sure it is on screen.
            if !(UserDefaults.standard.object(forKey: FloatingCompanionController.enabledKey) as? Bool ?? true) {
                services.setFloatingCompanion(enabled: true)
            }
            let name = HatchedCompanion.load()?.name ?? "ARCA"
            TourDirector.shared.start(
                steps: CompanionTour.steps(companionName: name),
                anchorFor: { section in
                    guard let section, let rect = sidebarFrames[section.macPlace] else { return nil }
                    return Self.screenRect(from: rect)
                },
                onFocus: { section in
                    withAnimation(.spring(duration: 0.3)) {
                        tourFocus = section
                        if let section { mode = section }
                    }
                    if section == nil { showTour = false }
                },
                onRecord: { startNewRecording() })
        }
        .focusedSceneValue(\.macShellCommand, handle)
        .onAppear { StorageJanitor.shared.runIfDue(context: modelContext) }
        .alert(L("새 프로젝트", "New project"), isPresented: Binding(
            get: { projectDialogConversationId != nil },
            set: { if !$0 { projectDialogConversationId = nil } }
        )) {
            TextField(L("프로젝트 이름", "Project name"), text: $newProjectName)
            Button(L("지정하기", "Assign")) {
                if let id = projectDialogConversationId {
                    assignProject(newProjectName, to: id)
                }
                projectDialogConversationId = nil
                newProjectName = ""
            }
            Button(L("취소", "Cancel"), role: .cancel) {
                projectDialogConversationId = nil
                newProjectName = ""
            }
        }
        .onAppear {
            remark.load(ownerName: ownerName, facts: facts, sessions: sessions, chatEntries: chatLog)
            #if DEBUG
            // `-openLatestSession`: land on the newest note, for scripted
            // screenshots of the note page (before/after on UI fixes).
            let args = ProcessInfo.processInfo.arguments
            if args.contains("-seedAuditMeeting") { Self.seedAuditMeeting(into: modelContext) }
            if args.contains("-openRightRail") { showRightRail = true }
            if args.contains("-openLatestSession"), let latest = sessions.first {
                selectedSession = latest
                mode = .library
            }
            // `-openSection tasks` etc.: any tab, for layout audits.
            if let i = args.firstIndex(of: "-openSection"), i + 1 < args.count,
               let section = ArcaSection(rawValue: args[i + 1]) {
                mode = section
            }
            #endif
        }
        .onChange(of: facts.count) {
            remark.load(ownerName: ownerName, facts: facts, sessions: sessions, chatEntries: chatLog)
        }
        .onChange(of: services.sessionToOpen) { _, session in
            guard let session else { return }
            showRecorder = false
            selectedSession = session
            mode = .library
            activeConversationId = nil
            services.sessionToOpen = nil
        }
        .environment(coordinator)
        .onDisappear { chat.endConversation() }
    }

    private var shellToolbar: some View {
        HStack(spacing: 8) {
            NotificationBell(pasteMessageRequest: pasteMessageRequest)
                .frame(width: 36, height: 36).arcaGlass(radius: 18, desktop: true)
            Button {
                withAnimation(.spring(duration: 0.25)) { showRightRail.toggle() }
            } label: {
                Image("MacInspector").renderingMode(.template).resizable().scaledToFit()
                    .frame(width: 20, height: 20)
                    .frame(width: 36, height: 36).arcaGlass(radius: 18, desktop: true)
            }
            .buttonStyle(.plain)
            .help(L("확인할 일 보기", "Toggle Needs you"))
            .accessibilityLabel(L("확인할 일 보기", "Toggle Needs you"))
        }
        .foregroundStyle(ArcaTheme.ink)
    }

    private func handle(_ command: MacShellCommand) {
        switch command {
        case .record: startNewRecording()
        case .newChat:
            endActiveConversation()
            mode = .home
        case .settings:
            mode = .settings
        case .inspector:
            withAnimation(.spring(duration: 0.25)) { showRightRail.toggle() }
        case .refreshInbox:
            Task { await AmbientOps.shared.harvest(context: modelContext, force: true) }
        case .pasteMessage:
            pasteMessageRequest += 1
        }
    }

    /// 원탭 녹음: 누르는 즉시 녹음이 시작되고 라이브 전사 화면으로 간다.
    /// 중간 "Tap to start recording" 화면을 거치지 않는다.
    private func startNewRecording() {
        selectedSession = nil
        activeConversationId = nil
        showRecorder = true
        mode = .library
        if coordinator.phase == .idle {
            services.startRecording()
        }
    }

    private var needsUserCount: Int {
        openTasks.filter(TodoTriage.needsHuman).count + pendingActions.count + pendingReplies.count
    }

    private var sidebar: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(spacing: compactSidebar ? 4 : 2) {
                ForEach(ArcaSection.macPrimary) { sidebarButton(mode: $0) }
            }
            if compactSidebar {
                Rectangle().fill(ArcaTheme.ink.opacity(0.10)).frame(width: 24, height: 1)
                    .frame(maxWidth: .infinity).padding(.vertical, 4)
            } else {
                Text(L("이 Mac에서", "On this Mac"))
                    .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                    .foregroundStyle(ArcaTheme.mute)
                    .padding(.top, 16).padding(.horizontal, 12).padding(.bottom, 6)
            }
            VStack(spacing: compactSidebar ? 4 : 2) {
                ForEach(ArcaSection.macLocal) { sidebarButton(mode: $0) }
            }
            Spacer(minLength: 16)
            VStack(spacing: compactSidebar ? 4 : 8) {
                sidebarRecordButton
                if !compactSidebar {
                    MacSidebarDevicePresence(peers: DevicePresence.shared.peers,
                                             syncError: RelaySync.shared.lastError)
                }
                AccountChip(compact: compactSidebar)
            }
            .frame(maxWidth: .infinity)
        }
        .padding(.top, 50).padding(.horizontal, 8).padding(.bottom, compactSidebar ? 10 : 8)
        .padding(1)
        .arcaGlass(radius: 18, floating: true, desktop: true)
        .padding(.leading, 8).padding(.vertical, 8)
    }

    private var sidebarRecordButton: some View {
        Button(action: startNewRecording) {
            HStack(spacing: 8) {
                if coordinator.phase == .idle {
                    Image("MacRecordMic").renderingMode(.template).resizable().scaledToFit()
                        .frame(width: 18, height: 18)
                } else {
                    Image(systemName: "waveform").font(.system(size: 18, weight: .medium))
                }
                if !compactSidebar {
                Text(coordinator.phase == .idle ? L("녹음", "Record") : L("녹음 중 · 열기", "Recording · Open"))
                    .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text("⌘N")
                    .arcaTypography(size: 11, lineHeight: 14, weight: .semibold)
                    .padding(.horizontal, 6).padding(.vertical, 2)
                    .background(.white.opacity(0.24), in: RoundedRectangle(cornerRadius: 6))
                }
            }
            .padding(.leading, compactSidebar ? 0 : 14).padding(.trailing, compactSidebar ? 0 : 10)
            .frame(width: compactSidebar ? 44 : nil, height: 44)
            .foregroundStyle(.white)
            .background(coordinator.phase == .idle ? ArcaTheme.ember : ArcaTheme.rec, in: Capsule())
        }
        .buttonStyle(.plain)
        .keyboardShortcut("n", modifiers: .command)
        .help(coordinator.phase == .idle ? L("녹음 · ⌘N", "Record · ⌘N") : L("녹음 중 · 열기", "Recording · Open"))
        .accessibilityLabel(coordinator.phase == .idle ? L("녹음", "Record") : L("녹음 중 · 열기", "Recording · Open"))
    }

    private func sidebarButton(mode item: CompanionHomeMode) -> some View {
        Button {
            withAnimation(.spring(duration: 0.18)) {
                mode = item
                if item != .chat { activeConversationId = nil }
            }
        } label: {
            HStack(spacing: 9) {
                sidebarGlyph(item).frame(width: 26, height: 26)
                if !compactSidebar {
                Text(item.macTitle)
                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                    .lineLimit(1)
                Spacer(minLength: 0)
                if item == .tasks && needsUserCount > 0 {
                    Text("\(needsUserCount)")
                        .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                        .padding(.horizontal, 7).padding(.vertical, 1)
                        .foregroundStyle(.white).background(ArcaTheme.ember, in: Capsule())
                }
                }
            }
            .padding(.leading, compactSidebar ? 0 : 9).padding(.trailing, compactSidebar ? 0 : 12)
            .frame(width: compactSidebar ? 44 : nil, height: compactSidebar ? 44 : 40)
            .background(mode.macPlace == item ? ArcaTheme.surface3 : .clear, in: Capsule())
            .foregroundStyle(ArcaTheme.ink)
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .background(GeometryReader { geo in
            Color.clear.preference(key: SidebarFramesKey.self, value: [item: geo.frame(in: .global)])
        })
        .overlay {
            if tourFocus?.macPlace == item {
                Capsule().strokeBorder(ArcaTheme.ember, lineWidth: 2)
                    .shadow(color: ArcaTheme.ember.opacity(0.7), radius: 8)
                    .allowsHitTesting(false)
            }
        }
        .frame(maxWidth: .infinity)
        .contextMenu {
            if item == .chat {
                Button(L("새 채팅", "New chat")) { handle(.newChat) }
                Button(L("채팅 창 열기", "Open chat window")) {
                    NotificationCenter.default.post(name: .arcaOpenChatWindow, object: nil)
                }
            } else if item == .library {
                Button(L("녹음", "Recordings")) { mode = .library }
                Button(L("위키", "Wiki")) { mode = .wiki }
            } else if item == .profile {
                Button(L("설정", "Settings")) { handle(.settings) }
                if !ArcaEdition.isBeta {
                    Button(L("스킬", "Skills")) { mode = .skills }
                    Button(L("상점", "Shop")) { mode = .shop }
                }
            }
        }
        .help(item.macTitle)
        .accessibilityLabel(item.macTitle)
        .accessibilityValue(item == .tasks && needsUserCount > 0 ? "\(needsUserCount)" : "")
    }

    @ViewBuilder
    private func sidebarGlyph(_ item: ArcaSection) -> some View {
        switch item {
        case .chat:
            ArcaPetFrame(size: 26, t: 0, mood: .idle, pose: PetLife.pose(t: 0, mood: .idle))
        case .library, .tasks, .profile:
            Image(item == .library ? "TabLibrary" : item == .tasks ? "TabTasks" : "TabProfile")
                .renderingMode(.template).resizable().scaledToFit().frame(width: 20, height: 20)
        case .day, .memory, .condition:
            Image(item == .day ? "MacSidebarDay" : item == .memory ? "MacSidebarMemory" : "MacSidebarCondition")
                .renderingMode(.template).resizable().scaledToFit().frame(width: 20, height: 20)
        default:
            Image(systemName: item.symbol).font(.system(size: 20, weight: .medium))
        }
    }

    private var chatList: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                ForEach(projectGroups, id: \.name) { group in
                    VStack(alignment: .leading, spacing: 5) {
                        Text(group.name)
                            .font(.caption.weight(.bold))
                            .foregroundStyle(.white.opacity(0.55))
                            .padding(.horizontal, 16)
                        ForEach(group.conversations) { conversation in
                            conversationButton(conversation)
                        }
                    }
                }
            }
            .padding(.bottom, 12)
        }
    }

    private func conversationButton(_ conversation: ConversationSummary) -> some View {
        Button {
            openConversation(conversation.id)
        } label: {
            VStack(alignment: .leading, spacing: 3) {
                Text(conversation.title)
                    .font(.system(.callout, weight: .semibold))
                    .lineLimit(1)
                Text(L("\(conversation.count)턴 · \(conversation.lastAt.formatted(date: .omitted, time: .shortened))",
                       "\(conversation.count) turns · \(conversation.lastAt.formatted(date: .omitted, time: .shortened))"))
                    .font(.caption)
                    .foregroundStyle(.white.opacity(0.55))
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(activeConversationId == conversation.id ? ArcaTheme.surface3 : ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 11))
        }
        .buttonStyle(.arcaPress)
        .contextMenu {
            Menu(L("프로젝트 지정", "Assign project")) {
                ForEach(projectNames, id: \.self) { project in
                    Button(project) { assignProject(project, to: conversation.id) }
                }
                Divider()
                Button(L("새 프로젝트", "New project")) {
                    newProjectName = ""
                    projectDialogConversationId = conversation.id
                }
            }
            Button(L("삭제", "Delete"), role: .destructive) {
                deleteConversation(conversation.id)
            }
        }
        .padding(.horizontal, 10)
    }

    @ViewBuilder
    private var centerPane: some View {
        switch mode {
        case .home:
            homeHero
        case .chat:
            chatPane
        case .condition:
            VitalsView().background(ArcaTheme.bg).arcaLegacyDark()
        case .tasks:
            CompanionTodoRail()
                .padding(.horizontal, 24)
                .frame(maxWidth: 760)
                .background(ArcaTheme.bg).arcaLegacyDark()
        case .memory:
            memoryPane.padding(.top, 52).background(ArcaTheme.bg).arcaLegacyDark()
        case .day:
            DayLogView { session in
                selectedSession = session
                showRecorder = false
                mode = .library
            }
            .padding(.top, 52).background(ArcaTheme.bg).arcaLegacyDark()
        case .wiki:
            UserWikiView(ownerName: ownerName, facts: facts, sessions: sessions)
                .padding(.top, 52)
        case .library:
            CompanionLibraryView(selectedSession: $selectedSession, showRecorder: $showRecorder)
        case .skills:
            SkillsView { prompt in
                // "Try it" drops the sample request into a fresh chat and sends it.
                startEmptyChat()
                chat.draftText = prompt
                chat.send()
            }
            .padding(.top, 52).background(ArcaTheme.bg).arcaLegacyDark()
        case .shop:
            ShopView().padding(.top, 52).background(ArcaTheme.bg).arcaLegacyDark()
        case .profile:
            ProfileTabView()
        case .settings:
            NavigationStack { SettingsView(embedded: true) }
        }
    }

    private var homeHero: some View {
        VStack(spacing: 20) {
            Spacer(minLength: 24)
            // iOS 홈과 동일한 문법: ARCA를 누르면 바로 녹음.
            Button {
                if coordinator.phase == .idle {
                    startNewRecording()
                } else {
                    showRecorder = true
                    mode = .library
                }
            } label: {
                ArcaPet(size: 210, mood: coordinator.phase == .idle ? .idle : .listening,
                        level: coordinator.micLevel)
            }
            .buttonStyle(.arcaPress)
            .help(L("ARCA를 누르면 바로 녹음해요", "Tap ARCA to start recording"))

            VStack(spacing: 8) {
                Text(CompanionHomeViewModel.greeting(ownerName: services.ownerName))
                    .arcaText(.title1)
                    .foregroundStyle(ArcaTheme.ink)
                Text(remark.text.isEmpty
                     ? L("오늘 기억도 잘 간직하고 있어요.", "I'm keeping today's memories safe.")
                     : remark.text)
                    .arcaText(.body)
                    .foregroundStyle(ArcaTheme.mute)
                    .lineLimit(3)
                    .fixedSize(horizontal: false, vertical: true)
            }
            // Straight on the night, like the iPhone home — no box.
            .multilineTextAlignment(.center)
            .frame(maxWidth: 560)

            recordCTA
            Spacer(minLength: 24)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(.horizontal, 24)
    }

    /// 채팅: 왼쪽에 대화 목록, 오른쪽에 대화 하나. 아이폰 채팅 탭과 같은 자리.
    private var chatPane: some View {
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Text(L("채팅", "Chats"))
                        .font(.system(.title3, weight: .bold))
                    Spacer()
                    Button {
                        startEmptyChat()
                    } label: {
                        Label(L("새 채팅", "New chat"), systemImage: "plus")
                            .labelStyle(.titleAndIcon)
                            .font(.system(.callout, weight: .semibold))
                    }
                    .buttonStyle(.arcaPress)
                    .foregroundStyle(ArcaTheme.ember)
                }
                .padding(.horizontal, 16)
                .padding(.top, 18)
                chatList
            }
            // 280 when there is room; down to 200 as the window narrows, so
            // the thread keeps at least ~330 pt (at a flat 280 it got ~80).
            .frame(minWidth: 200, idealWidth: 280, maxWidth: 280)
            .layoutPriority(0)
            .background(ArcaTheme.bg)
            Divider().overlay(ArcaTheme.line)
            if activeConversationId != nil {
                CompanionChatThread(chat: chat, onBack: endActiveConversation)
            } else {
                VStack(spacing: 16) {
                    Spacer()
                    ArcaEmptyState(
                        title: L("궁금한 걸 물어보세요", "Ask me anything"),
                        message: L("회의와 할 일, ARCA가 기억한 것으로 답해요.",
                                   "Meetings, to-dos, how you're doing today. I answer from what ARCA remembers."))
                        .frame(maxHeight: 360)
                    Spacer()
                    CompanionDraftComposer(placeholder: L("ARCA에게 말 걸기", "Talk to ARCA")) { text in
                        startNewConversation(text: text)
                    }
                    .padding(.horizontal, 34)
                    .padding(.bottom, 22)
                }
                .frame(minWidth: 300, maxWidth: .infinity, maxHeight: .infinity)
                .layoutPriority(1)
            }
        }
    }

    /// 홈 정중앙의 녹음 시작 버튼 — 핵심 기능은 첫 화면에서 한 번에.
    private var recordCTA: some View {
        Button {
            if coordinator.phase == .idle {
                startNewRecording()
            } else {
                showRecorder = true
                mode = .library
            }
        } label: {
            Label(coordinator.phase == .idle
                    ? L("녹음하기", "Record")
                    : L("녹음 중 · 화면 열기", "Recording · Open"),
                  systemImage: coordinator.phase == .idle ? "mic.fill" : "waveform")
                .font(.system(size: 16.5, weight: .semibold)).tracking(-0.3)
                .padding(.horizontal, 28)
                .padding(.vertical, 14)
                .background(
                    LinearGradient(colors: coordinator.phase == .idle
                                   ? [Color(hex: 0xFF8238), ArcaTheme.emberDeep]
                                   : [ArcaTheme.rec, ArcaTheme.rec],
                                   startPoint: .top, endPoint: .bottom),
                    in: Capsule()
                )
                .foregroundStyle(.white)
        }
        .buttonStyle(.arcaPress)
    }

    private var memoryPane: some View {
        VStack(spacing: 12) {
            TextField(L("기억 검색", "Search memories"), text: $memorySearch)
                .textFieldStyle(.plain)
                .font(.system(.callout))
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 12))
                .padding(.horizontal, 20)
                .padding(.top, 18)
            BrainView(searchQuery: memorySearch)
        }
    }

    private var projectGroups: [(name: String, conversations: [ConversationSummary])] {
        let summaries = conversations
        let ungrouped = L("일반", "General")
        let grouped = Dictionary(grouping: summaries) { $0.projectName ?? ungrouped }
        return grouped.keys.sorted { lhs, rhs in
            if lhs == ungrouped { return false }
            if rhs == ungrouped { return true }
            return lhs.localizedCompare(rhs) == .orderedAscending
        }.map { key in
            (key, grouped[key]?.sorted { $0.lastAt > $1.lastAt } ?? [])
        }
    }

    private var conversations: [ConversationSummary] {
        Dictionary(grouping: chatLog) { $0.conversationId }.compactMap { id, entries in
            guard let last = entries.max(by: { $0.createdAt < $1.createdAt }) else { return nil }
            let firstUser = entries.first(where: { $0.roleRaw == "user" && !$0.text.isEmpty })?.text
            return ConversationSummary(
                id: id,
                title: CompanionHomeLogic.conversationTitle(firstUserText: firstUser, fallbackText: last.text, maxCharacters: 28),
                lastAt: last.createdAt,
                count: entries.count,
                projectName: entries.first(where: { $0.projectName?.isEmpty == false })?.projectName
            )
        }
        .sorted { $0.lastAt > $1.lastAt }
    }

    private var projectNames: [String] {
        let names = Set(chatLog.compactMap { entry -> String? in
            guard let project = entry.projectName?.trimmingCharacters(in: .whitespacesAndNewlines), !project.isEmpty else { return nil }
            return project
        })
        return names.sorted()
    }

    private func startEmptyChat() {
        chat.endConversation()
        chat = ChatSession()
        activeConversationId = chat.conversationId
        mode = .chat
    }

    private func startNewConversation(text: String) {
        chat.endConversation()
        let next = ChatSession()
        chat = next
        activeConversationId = next.conversationId
        mode = .chat
        next.draftText = text
        next.send()
    }

    private func openConversation(_ id: String) {
        chat.endConversation()
        let next = ChatSession(conversationId: id)
        next.restore(from: chatLog.filter { $0.conversationId == id })
        chat = next
        activeConversationId = id
        mode = .chat
    }

    private func endActiveConversation() {
        chat.endConversation()
        activeConversationId = nil
        chat = ChatSession()
    }

    private func assignProject(_ name: String, to conversationId: String) {
        let project = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !project.isEmpty else { return }
        for entry in chatLog where entry.conversationId == conversationId {
            entry.projectName = project
        }
        try? modelContext.save()
    }

    private func deleteConversation(_ conversationId: String) {
        for entry in chatLog where entry.conversationId == conversationId {
            modelContext.delete(entry)
        }
        try? modelContext.save()
        if activeConversationId == conversationId { endActiveConversation() }
    }
}

/// Sidebar item frames in the window's SwiftUI global space, for the tour.
private struct SidebarFramesKey: PreferenceKey {
    static let defaultValue: [ArcaSection: CGRect] = [:]
    static func reduce(value: inout [ArcaSection: CGRect], nextValue: () -> [ArcaSection: CGRect]) {
        value.merge(nextValue()) { _, new in new }
    }
}

extension CompanionHomeView {
    /// SwiftUI global (top-left, window content) → AppKit screen (bottom-left).
    static func screenRect(from rect: CGRect) -> CGRect? {
        guard let window = NSApp.windows.first(where: { $0.isVisible && $0.styleMask.contains(.titled) && $0.title != "ARCA 채팅" && $0.title != "ARCA Chat" }),
              let content = window.contentView else { return nil }
        let contentOriginOnScreen = window.convertToScreen(content.frame).origin
        let x = contentOriginOnScreen.x + rect.minX
        let y = contentOriginOnScreen.y + (content.frame.height - rect.maxY)
        return CGRect(x: x, y: y, width: rect.width, height: rect.height)
    }
}

private struct MacSidebarDevicePresence: View {
    let peers: [DeviceHeartbeat]
    let syncError: String?
    @State private var showingDetails = false

    var body: some View {
        Button { showingDetails.toggle() } label: {
            HStack(spacing: 7) {
                Circle().fill(syncError == nil ? ConnectorPalette.green : ArcaTheme.o1)
                    .frame(width: 6, height: 6)
                (Text(L("이 Mac", "This Mac")).foregroundStyle(ArcaTheme.ink)
                 + Text(peerSummary).foregroundStyle(ArcaTheme.mute))
                    .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .padding(.leading, 14).padding(.trailing, 12).frame(height: 22)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(L("기기 및 동기화 상태", "Devices and sync status"))
        .popover(isPresented: $showingDetails) {
            DevicePresenceBar().padding(16).frame(width: 340)
                .background(ArcaTheme.bg).arcaLegacyDark()
        }
    }

    private var peerSummary: String {
        guard let peer = peers.first else { return "" }
        return " · \(peer.displayName) \(DevicePresenceBar.relativeLabel(peer.lastSeenAt, abbreviated: true))"
    }
}

private struct MacWindowChrome: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { ChromeView() }
    func updateNSView(_ nsView: NSView, context: Context) {}

    private final class ChromeView: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            window?.titlebarAppearsTransparent = true
            window?.titleVisibility = .hidden
            window?.backgroundColor = .clear
            window?.isOpaque = false
            if let window, window.styleMask.contains(.titled), window.toolbar == nil {
                window.toolbar = NSToolbar(identifier: "arca-window-chrome")
                window.toolbarStyle = .unified
                window.toolbar?.showsBaselineSeparator = false
            }
        }
    }
}

private struct ConversationSummary: Identifiable {
    let id: String
    let title: String
    let lastAt: Date
    let count: Int
    let projectName: String?
}

private struct CompanionChatThread: View {
    @Bindable var chat: ChatSession
    let onBack: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Button(action: onBack) {
                    Label(L("홈으로", "Back home"), systemImage: "chevron.left")
                        .font(.system(.callout, weight: .semibold))
                }
                .buttonStyle(.arcaPress)
                Spacer()
            }
            .padding(.horizontal, 22)
            .padding(.vertical, 14)

            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(spacing: 12) {
                        ForEach(chat.messages) { message in
                            ChatBubbleView(message: message, onSaveNote: { text in saveAsNote(text) })
                                .id(message.id)
                        }
                    }
                    .padding(.vertical, 12)
                }
                .onChange(of: chat.messages.last?.id) { _, id in
                    guard let id else { return }
                    withAnimation(.easeOut(duration: 0.2)) { proxy.scrollTo(id, anchor: .bottom) }
                }
                // Keep the live turn in view as thoughts and text stream in.
                .onChange(of: chat.messages.last?.parts.count) { _, _ in
                    guard let id = chat.messages.last?.id else { return }
                    proxy.scrollTo(id, anchor: .bottom)
                }
            }

            CompanionChatInput(text: $chat.draftText) {
                chat.send()
            }
            .padding(.horizontal, 24)
            .padding(.vertical, 18)
        }
    }

    /// The artifact path: a long answer becomes a markdown note in the vault
    /// (or ~/Documents/ARCA) and is revealed in Finder.
    private func saveAsNote(_ text: String) {
        let title = text.split(separator: "\n").first.map { String($0.trimmingCharacters(in: CharacterSet(charactersIn: "# *"))).prefix(60) } ?? "ARCA note"
        if let url = try? ChatToolbox.saveNote(title: String(title), markdown: text) {
            NSWorkspace.shared.activateFileViewerSelecting([url])
        }
    }
}

private struct CompanionChatInput: View {
    @Binding var text: String
    let onSend: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            TextField(L("메시지를 입력하세요", "Type a message"), text: $text, axis: .vertical)
                .textFieldStyle(.plain)
                .font(.system(.body))
                .lineLimit(1...4)
                .padding(.horizontal, 14)
                .padding(.vertical, 11)
                .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 16))
                .onSubmit(send)
            Button(action: send) {
                Image(systemName: "arrow.up.circle.fill")
                    .font(.system(size: 28, weight: .bold))
                    .foregroundStyle(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? .white.opacity(0.25) : ArcaTheme.ember)
            }
            .buttonStyle(.arcaPress)
            .keyboardShortcut(.return, modifiers: .command)
            .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
    }

    private func send() {
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        onSend()
    }
}

private struct CompanionDraftComposer: View {
    let placeholder: String
    let onSend: (String) -> Void
    @State private var draft = ""

    var body: some View {
        HStack(spacing: 10) {
            TextField(placeholder, text: $draft, axis: .vertical)
                .textFieldStyle(.plain)
                .font(.system(.body))
                .lineLimit(1...4)
                .padding(.horizontal, 16)
                .padding(.vertical, 13)
                .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 18))
                .onSubmit(send)
            Button(action: send) {
                Label(L("보내기", "Send"), systemImage: "arrow.up.circle.fill")
                    .labelStyle(.iconOnly)
                    .font(.system(size: 30, weight: .bold))
                    .foregroundStyle(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? .white.opacity(0.24) : ArcaTheme.ember)
            }
            .buttonStyle(.arcaPress)
            .keyboardShortcut(.return, modifiers: .command)
            .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
    }

    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        draft = ""
        onSend(text)
    }
}

private struct CompanionLibraryView: View {
    @State private var services = AppServices.shared
    @Binding var selectedSession: RecordingSession?
    @Binding var showRecorder: Bool

    private var coordinator: RecordingCoordinator { services.coordinator }

    var body: some View {
        // 다크 3분할 안에 NavigationSplitView를 중첩하면 사이드바가 겹쳐
        // 깨져 보인다 — 평평한 2컬럼으로 렌더링한다.
        HStack(spacing: 0) {
            SessionListView(selection: $selectedSession)
                .scrollContentBackground(.hidden)
                .frame(width: 300)
            Divider()
            Group {
                // A recording in progress no longer locks the pane: pick another
                // note and its transcript opens, with a pill to jump back to the
                // live recorder. The recorder shows when nothing else is chosen.
                if showRecorder || (coordinator.phase != .idle && selectedSession == nil) {
                    RecordView { saved in
                        showRecorder = false
                        selectedSession = saved
                    }
                } else if let selectedSession {
                    SessionDetailView(session: selectedSession)
                        .overlay(alignment: .top) {
                            if coordinator.phase != .idle {
                                Button {
                                    self.selectedSession = nil
                                    showRecorder = true
                                } label: {
                                    HStack(spacing: 8) {
                                        Circle().fill(ArcaTheme.recording).frame(width: 8, height: 8)
                                        Text(L("녹음 중이에요 · 녹음 화면 보기", "Recording · Back to live view"))
                                            .font(.caption.weight(.semibold))
                                    }
                                    .padding(.horizontal, 12).padding(.vertical, 7)
                                    .background(.black.opacity(0.75), in: Capsule())
                                    .overlay(Capsule().strokeBorder(ArcaTheme.recording.opacity(0.5)))
                                }
                                .buttonStyle(.arcaPress)
                                .padding(.top, 10)
                            }
                        }
                } else {
                    ContentUnavailableView(
                        L("녹음을 고르거나 새로 녹음하세요", "Pick a recording or start a new one"),
                        systemImage: "waveform.badge.mic",
                        description: Text(L("⌘N을 누르면 바로 녹음해요.",
                                            "Press ⌘N to start recording."))
                    )
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        // 세션을 클릭하면 녹음 대기 화면이 아니라 그 세션의 전사가 보여야 한다.
        .onChange(of: selectedSession) { _, newValue in
            if newValue != nil { showRecorder = false }
        }
    }
}
#endif


#if DEBUG && os(macOS)
extension CompanionHomeView {
    /// A finished meeting with every section the note page can show, so
    /// layout audits exercise summary, decisions, to-dos, participants and a
    /// multi-speaker transcript instead of an empty page. Idempotent.
    @MainActor static func seedAuditMeeting(into context: ModelContext) {
        let marker = "audit-meeting-seed"
        let existing = (try? context.fetch(FetchDescriptor<RecordingSession>())) ?? []
        guard !existing.contains(where: { $0.directoryName == marker }) else { return }
        let session = RecordingSession(title: "Seed round pricing review — Voyager × ARCA",
                                       source: .macMeeting, directoryName: marker,
                                       createdAt: Date().addingTimeInterval(60 * 60))
        session.meetingApp = "Zoom"
        session.duration = 47 * 60 + 12
        session.state = .ready
        session.participants = [
            MeetingParticipant(name: "Sora Lee", email: "sora.lee@voyager.vc", origin: .calendar),
            MeetingParticipant(name: "김철수", email: "chulsoo.kim@toss.im", origin: .calendar),
            MeetingParticipant(name: "Alexandria Montgomery-Richardson", email: "a.montgomery-richardson@example-long-domain.com", origin: .typed),
        ]
        let lines: [(String, String)] = [
            ("Me", "Thanks for making time. I want to walk through the pricing model and what we need from this round."),
            ("Sora Lee", "Happy to. Before the numbers, can you remind me how usage-based pricing interacts with the enterprise tier you mentioned last time?"),
            ("김철수", "저희 쪽에서는 연간 계약이 먼저고, 사용량 과금은 그 다음 단계로 생각하고 있어요. 그래서 첫 분기 매출 예측이 달라집니다."),
            ("Me", "Right — so the plan is annual contracts first, then metered usage on top once the integration is live."),
            ("Alexandria Montgomery-Richardson", "One concern on our side is the onboarding cost per seat, which is not obviously covered by the numbers in the deck you shared on Monday."),
        ]
        for (i, line) in lines.enumerated() {
            session.segments.append(StoredSegment(text: line.1, start: Double(i) * 18, end: Double(i) * 18 + 15,
                                                  channel: line.0 == "Me" ? .microphone : .systemAudio,
                                                  speakerKey: line.0, isFinal: true))
        }
        let note = SessionNote(roughMarkdown: "- ask about enterprise tier\n- onboarding cost per seat?")
        note.summaryMarkdown = """
        The team agreed to price annual contracts first and add metered usage after the integration ships, which moves the first-quarter revenue forecast. Onboarding cost per seat is the open risk on the investor side.

        ## Pricing
        - Annual contracts lead; usage-based pricing is layered on after launch.
        - Enterprise tier discount applies only to multi-year commitments.

        ## Risks
        - Per-seat onboarding cost is not covered by the shared deck.
        """
        note.decisionsJSON = try? JSONEncoder().encode([
            "Lead with annual contracts; add metered usage after the integration is live.",
            "Share a revised deck with per-seat onboarding cost before Friday's follow-up call with the whole partnership.",
        ])
        note.actionItemsJSON = try? JSONEncoder().encode([
            MeetingNotes.ActionItem(text: "Send the revised deck including per-seat onboarding cost", assigneeName: "Me", dueText: "Fri"),
            MeetingNotes.ActionItem(text: "연간 계약 초안 검토 후 법무팀에 전달", assigneeName: "김철수", dueText: "다음 주 화요일"),
            MeetingNotes.ActionItem(text: "Intro to two enterprise design partners in the Voyager portfolio", assigneeName: "Sora Lee"),
        ])
        session.note = note
        context.insert(session)
        try? context.save()
    }
}
#endif

#if DEBUG && os(macOS)
@MainActor
enum MacWindowPreviews {
    static func render(to directory: URL) {
        let schema = Schema([
            RecordingSession.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self,
            SessionNote.self, TodoTask.self, TaskStep.self, ChatLogEntry.self, MemoryFact.self,
            ReplyProposal.self, ActionProposal.self
        ])
        let container = try! ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
        let session = LibraryCraftPreviews.seed(in: container.mainContext)
        session.title = "Fictional Juniper project — 다음 분기 제품 계획과 고객 인터뷰 결과 검토"
        let task = TodoTask(title: "Review Rowan’s fictional recap", actionKind: .send, source: "preview")
        task.state = .needsUser
        task.resultMarkdown = "Fictional fixture. Nothing has been sent."
        container.mainContext.insert(task)
        try? container.mainContext.save()

        let scenes: [(String, ArcaSection, RecordingSession?, Bool)] = [
            ("chat", .chat, nil, false), ("chat-new", .home, nil, false),
            ("note", .library, session, false), ("record", .library, nil, true),
            ("actions", .tasks, nil, false), ("profile", .profile, nil, false),
            ("shell-profile-settings", .settings, nil, false), ("day", .day, nil, false),
            ("memory", .memory, nil, false), ("shell-condition", .condition, nil, false),
            ("shell-wiki", .wiki, nil, false), ("shell-skills", .skills, nil, false),
            ("shell-shop", .shop, nil, false), ("shell-library-empty", .library, nil, false),
            ("compact", .chat, nil, false), ("shell-inspector", .chat, nil, false),
            ("shell-compact-inspector", .chat, nil, false)
        ]
        for scheme in [ColorScheme.light, .dark] {
            let peer = DeviceHeartbeat(device: "iphone", lastSeenAt: .now.addingTimeInterval(-120),
                                       appVersion: "Fixture", systemVersion: "Fixture")
            let longPeer = DeviceHeartbeat(device: "Fictional Juniper studio workstation", lastSeenAt: .now.addingTimeInterval(-120),
                                           appVersion: "Fixture", systemVersion: "Fixture")
            capture(VStack(spacing: 20) {
                MacSidebarDevicePresence(peers: [peer], syncError: nil)
                MacSidebarDevicePresence(peers: [longPeer], syncError: nil)
                MacSidebarDevicePresence(peers: [peer], syncError: "Fictional sync error")
            }.frame(width: 206).padding(24).background(ArcaTheme.bg),
                    size: NSSize(width: 254, height: 154), scheme: scheme,
                    to: directory.appendingPathComponent("mac-shell-device-fixtures-\(scheme == .light ? "light" : "dark").png"))
            for (key, section, selected, recorder) in scenes {
                let size = key.contains("compact") ? NSSize(width: 900, height: 700) : NSSize(width: 1440, height: 900)
                capture(CompanionHomeView(initialSection: section, selectedSession: selected,
                                          showingRecorder: recorder, showingRightRail: key.contains("inspector"))
                    .modelContainer(container), size: size, scheme: scheme,
                    to: directory.appendingPathComponent("mac-\(key)-\(scheme == .light ? "light" : "dark").png"))
            }
            let empty = try! ModelContainer(for: schema,
                configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
            for section in [ArcaSection.chat, .library, .tasks] {
                capture(CompanionHomeView(initialSection: section).modelContainer(empty),
                        size: NSSize(width: 1440, height: 900), scheme: scheme,
                        to: directory.appendingPathComponent("mac-shell-empty-\(section.rawValue)-\(scheme == .light ? "light" : "dark").png"))
            }
            capture(NavigationStack { SettingsView() }.modelContainer(container),
                    size: NSSize(width: 1440, height: 900), scheme: scheme,
                    to: directory.appendingPathComponent("mac-shell-settings-\(scheme == .light ? "light" : "dark").png"))
            capture(ChatWindowView().modelContainer(container),
                    size: NSSize(width: 520, height: 680), scheme: scheme,
                    to: directory.appendingPathComponent("mac-chatwin-\(scheme == .light ? "light" : "dark").png"))
        }
    }

    /// A never-visible AppKit host also draws TextField, ScrollView and split-view content.
    static func capture<V: View>(_ view: V, size: NSSize, scheme: ColorScheme, to url: URL) {
        let appearance = NSAppearance(named: scheme == .light ? .aqua : .darkAqua)!
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.appearance = appearance
        let host = NSHostingView(rootView: view.environment(\.colorScheme, scheme)
            .frame(width: size.width, height: size.height))
        window.contentView = host
        host.frame = NSRect(origin: .zero, size: size)
        window.setFrameOrigin(NSPoint(x: -10_000, y: -10_000))
        window.orderBack(nil)
        appearance.performAsCurrentDrawingAppearance {
            host.layoutSubtreeIfNeeded()
            window.displayIfNeeded()
            RunLoop.main.run(mode: .default, before: Date())
            host.layoutSubtreeIfNeeded()
            window.displayIfNeeded()
            CATransaction.flush()
            guard let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil,
                pixelsWide: Int(size.width * 2), pixelsHigh: Int(size.height * 2), bitsPerSample: 8,
                samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { return }
            bitmap.size = size
            host.cacheDisplay(in: host.bounds, to: bitmap)
            try? bitmap.representation(using: .png, properties: [:])?.write(to: url)
        }
        window.close()
    }
}
#endif
