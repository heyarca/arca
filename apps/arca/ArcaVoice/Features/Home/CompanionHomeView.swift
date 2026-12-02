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
              "Day \(dayCount) together. I've saved \(memoryCount) memories."),
            L("D+\(dayCount)일째, 기억 \(memoryCount)개를 간직하고 있어요.",
              "Day \(dayCount) together. I'm keeping \(memoryCount) memories."),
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
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw != "done" && $0.stateRaw != "trashed" })
    private var tasks: [TodoTask]
    @Query(filter: #Predicate<ActionProposal> { $0.stateRaw == "proposed" || $0.stateRaw == "failed" })
    private var actionProposals: [ActionProposal]
    @Query(filter: #Predicate<ReplyProposal> { $0.stateRaw == "proposed" || $0.stateRaw == "failed" })
    private var replies: [ReplyProposal]
    @AppStorage("autonomyLevel") private var autonomyRaw = AutonomyLevel.readOnly.rawValue

    @State private var mode: CompanionHomeMode = .home
    @State private var activeConversationId: String?
    @State private var chat = ChatSession()
    @State private var selectedSession: RecordingSession?
    @State private var showRecorder = false
    @State private var showPasteMessage = false
    @State private var pastedMessage = ""
    @State private var showRightRail = false
    @State private var memorySearch = ""
    @State private var remark = MemoryRemarkProvider()
    @State private var projectDialogConversationId: String?
    @State private var newProjectName = ""
    /// The post-hatch walk-through, shown once per account until skipped or finished.
    @State private var showTour = !SidebarFixtureMode.isActive && AccountDefaults.bool(MacOnboarding.onboardedKey) == true
        && AccountDefaults.bool(CompanionTour.doneKey) != true
    @State private var tourFocus: ArcaSection?
    @State private var sidebarFrames: [ArcaSection: CGRect] = [:]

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
        CompanionTodoRail(onHide: {
            withAnimation(.spring(duration: 0.25)) { showRightRail = false }
        })
            .frame(width: MacShellMetrics.inspectorWidth)
            .frame(maxHeight: .infinity)
            .background(ArcaTheme.bg.ignoresSafeArea())
            .overlay(alignment: .leading) {
                // A Divider outside a stack draws horizontally, across
                // the middle of the drawer; this is the vertical edge.
                Rectangle()
                    .fill(railDocked ? Color.clear : MacShellMetrics.separator)
                    .frame(width: 1)
            }
            .compositingGroup()
            .shadow(color: railDocked ? .clear : .black.opacity(0.5), radius: 18, x: -6)
            .transition(.move(edge: .trailing).combined(with: .opacity))
    }

    var body: some View {
        HStack(spacing: 0) {
            sidebar
                .frame(width: compactSidebar ? 76 : MacShellMetrics.sidebarWidth)
                .zIndex(1)
            centerPane
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            if showRightRail && mode != .tasks && railDocked {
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
        .frame(minWidth: Self.minWindowWidth, minHeight: 648)
        .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { shellWidth = $0 }
        .overlay(alignment: .trailing) {
            // One rail instance for both layouts — docked it sits in the
            // reserved trailing column; narrow it floats as a drawer over
            // the page. Drawer styling lives in todoRail above and only
            // switches on when the window is undocked.
            if showRightRail && mode != .tasks {
                todoRail
            }
        }
        .background(ArcaBackground())
        .clipShape(RoundedRectangle(cornerRadius: 26, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 26, style: .continuous)
            .strokeBorder(ArcaTheme.ink.opacity(colorScheme == .light ? 0.10 : 0.14)))
        .background(MacWindowChrome())
        .toolbar {
            ToolbarItem(placement: .principal) { Color.clear.frame(width: 1, height: 1) }.hidden()
        }
        .foregroundStyle(ArcaTheme.ink)
        // Recording failures were invisible on the Mac — same silent-death
        // class the iPhone home had. Now they land as a dismissible banner.
        .overlay(alignment: .top) {
            if let error = services.coordinator.errorMessage {
                MacRecordingErrorBanner(
                    message: error,
                    onOpenSettings: error.localizedCaseInsensitiveContains("마이크") || error.localizedCaseInsensitiveContains("microphone")
                        ? { MacPermissionCoach.shared.begin(.microphone) } : nil,
                    onDismiss: { services.coordinator.errorMessage = nil })
                .padding(.top, 12)
                .padding(.leading, 100).padding(.trailing, 20)
                .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .animation(.spring(duration: 0.35), value: services.coordinator.errorMessage != nil)
        .overlay(alignment: .topTrailing) {
            ProposalToast()
                .padding(.top, 120)
                .padding(.trailing, 20)
        }
        #if DEBUG
        // `-arcaSnapshotDir <dir>`: walk Mac places, window sizes and presentations.
        .task {
            guard let dir = UserDefaults.standard.string(forKey: "arcaSnapshotDir") else { return }
            let app = NSApplication.shared
            let chatTitles: Set<String> = ["Arca Chat", "Arca 채팅"]
            let browserTitles: Set<String> = ["Arca Browser", "Arca 브라우저"]
            let auxiliaryTitles = chatTitles.union(browserTitles)
            guard let mainWindow = app.windows.first(where: {
                $0.isVisible && $0.styleMask.contains(.titled) && $0.sheetParent == nil
                    && !auxiliaryTitles.contains($0.title)
            }) else { return }
            let originalAppearance = app.appearance.map {
                $0.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? MacAppearance.dark : .light
            } ?? .system
            let oppositeAppearance: MacAppearance = mainWindow.effectiveAppearance
                .bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? .light : .dark
            let defaultSize = NSSize(width: 1440, height: 900)
            let narrowSize = NSSize(width: 900, height: 700)
            let fullSidebarSize = NSSize(width: 1053, height: 800)
            var openedTitles: Set<String> = []
            @MainActor func resizeMain(to size: NSSize) {
                var frame = mainWindow.frame
                frame.size = size
                mainWindow.setFrame(frame, display: true)
            }
            @MainActor func closeWindows(titled titles: Set<String>) {
                for window in app.windows where window !== mainWindow && titles.contains(window.title) {
                    window.performClose(nil)
                }
            }
            defer {
                originalAppearance.apply()
                showPasteMessage = false
                closeWindows(titled: openedTitles)
                resizeMain(to: defaultSize)
            }
            enum SnapshotAction {
                case place(ArcaSection, NSSize?, Bool)
                case paste, flippedPaste, chatWindow, browserWindow
            }
            let steps: [(name: String, action: SnapshotAction)] = [
                ("chat", .place(.chat, nil, false)), ("actions", .place(.tasks, nil, false)),
                ("library", .place(.library, nil, false)), ("wiki", .place(.wiki, nil, false)),
                ("day", .place(.day, nil, false)), ("memory", .place(.memory, nil, false)),
                ("condition", .place(.condition, nil, false)), ("profile", .place(.profile, nil, false)),
                ("settings", .place(.settings, nil, false)), ("skills", .place(.skills, nil, false)),
                ("shop", .place(.shop, nil, false)), ("chat-inspector", .place(.chat, nil, true)),
                ("narrow-chat", .place(.chat, narrowSize, false)),
                ("narrow-day", .place(.day, narrowSize, false)),
                ("narrow-memory", .place(.memory, narrowSize, false)),
                ("narrow-condition", .place(.condition, narrowSize, false)),
                ("narrow-profile", .place(.profile, narrowSize, false)),
                ("w1053-day", .place(.day, fullSidebarSize, false)),
                ("w1053-profile", .place(.profile, fullSidebarSize, false)),
                ("w1428-chat-inspector", .place(.chat, NSSize(width: 1428, height: 900), true)),
                ("w1427-chat-inspector", .place(.chat, NSSize(width: 1427, height: 900), true)),
                ("paste-sheet", .paste), ("paste-sheet-flipped", .flippedPaste),
                ("chat-window", .chatWindow), ("browser-window", .browserWindow)
            ]
            let requestedSteps = UserDefaults.standard.string(forKey: "arcaSnapshotSteps")
                .map { Set($0.split(separator: ",").map(String.init)) }
            for step in steps where requestedSteps?.contains(step.name) ?? true {
                switch step.action {
                case .place(let section, let size, let inspector):
                    if step.name == "chat" { endActiveConversation() }
                    if let size { resizeMain(to: size) }
                    if section == .library {
                        selectedSession = nil
                        showRecorder = false
                    }
                    showRightRail = inspector
                    navigate(to: section)
                case .paste:
                    resizeMain(to: defaultSize)
                    showRightRail = false
                    navigate(to: .chat)
                    handle(.pasteMessage)
                case .flippedPaste:
                    oppositeAppearance.apply()
                case .chatWindow:
                    openedTitles.formUnion(chatTitles)
                    NotificationCenter.default.post(name: .arcaOpenChatWindow, object: nil)
                case .browserWindow:
                    openedTitles.formUnion(browserTitles)
                    BrowserAgentWindow.present()
                }
                do { try await Task.sleep(for: .seconds(3)) } catch { return }
                for (i, window) in app.windows.enumerated() where window.isVisible {
                    guard let view = window.contentView,
                          let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { continue }
                    view.cacheDisplay(in: view.bounds, to: rep)
                    try? rep.converting(to: .sRGB, renderingIntent: .default)?.representation(using: .png, properties: [:])?
                        .write(to: URL(fileURLWithPath: dir).appendingPathComponent("mac-\(step.name)-w\(i).png"))
                }
                let hitTestTitles: Set<String>
                switch step.action {
                case .chatWindow: hitTestTitles = chatTitles
                case .browserWindow: hitTestTitles = browserTitles
                default: hitTestTitles = []
                }
                if !hitTestTitles.isEmpty {
                    var lines: [String] = []
                    for window in app.windows where window.isVisible && hitTestTitles.contains(window.title) {
                        guard let frameView = window.contentView?.superview else { continue }
                        let width = window.frame.width
                        let height = window.frame.height
                        lines.append("window=\(window.title) size=\(window.frame.size) titlebarHeight=\(height - window.contentLayoutRect.height)")
                        for (name, kind) in [("close", NSWindow.ButtonType.closeButton),
                                             ("minimize", .miniaturizeButton), ("zoom", .zoomButton)] {
                            if let button = window.standardWindowButton(kind) {
                                let rect = button.convert(button.bounds, to: nil)
                                let topLeft = NSRect(x: rect.minX, y: height - rect.maxY, width: rect.width, height: rect.height)
                                lines.append("control=\(name) topLeftFrame=\(topLeft)")
                            }
                        }
                        let points: [(String, NSPoint)]
                        if browserTitles.contains(window.title) {
                            let page = BrowserAgent.shared.webView
                            let rect = page.convert(page.bounds, to: nil)
                            let pageRect = NSRect(x: rect.minX, y: height - rect.maxY, width: rect.width, height: rect.height)
                            lines.append("browserFrameSize=\(window.frame.size) pageRect=\(pageRect)")
                            lines.append("appActive=\(app.isActive) frontmost=\(NSWorkspace.shared.frontmostApplication?.bundleIdentifier ?? "none")")
                            let minimum = window.delegate?.windowWillResize?(window, to: NSSize(width: 900, height: 500))
                            lines.append("delegate900x500=\(minimum.map { String(describing: $0) } ?? "unimplemented")")
                            let border = MacBrowserGeometry.windowBorder
                            let leftEdge = border + MacBrowserGeometry.pageInset
                            let pageRight = width - border - MacBrowserGeometry.panelWidth - MacBrowserGeometry.dividerWidth
                            let centerY = border + MacBrowserGeometry.toolbarTop + MacBrowserGeometry.toolbarRowHeight / 2
                            let startFont = NSFont(name: "PlusJakartaSans-SemiBold", size: 13) ?? .systemFont(ofSize: 13, weight: .semibold)
                            let startWidth = (L("시작하기", "Start") as NSString).size(withAttributes: [.font: startFont]).width + 28
                            points = [
                                ("Back", NSPoint(x: leftEdge + 64 + 8 + 21.5, y: centerY)),
                                ("Forward", NSPoint(x: leftEdge + 64 + 8 + 43 + 8 + 21.5, y: centerY)),
                                ("address", NSPoint(x: (leftEdge + 174 + pageRight) / 2, y: centerY)),
                                ("reload", NSPoint(x: pageRight - 14 - 7.5, y: centerY)),
                                ("Start", NSPoint(x: width - border - 16 - startWidth / 2, y: centerY)),
                                ("emptyheader", NSPoint(x: leftEdge + 32, y: centerY))
                            ]
                        } else {
                            // ChatWindowView padding1; MacChatHeader padding16/14, buttons74/43, gap8.
                            points = [("New", NSPoint(x: width - 1 - 16 - 37, y: 1 + 14 + 21.5)),
                                      ("globe", NSPoint(x: width - 1 - 16 - 74 - 8 - 21.5, y: 1 + 14 + 21.5)),
                                      ("emptyheader", NSPoint(x: 130, y: 1 + 14 + 21.5))]
                        }
                        for (name, point) in points {
                            let windowPoint = NSPoint(x: point.x, y: height - point.y)
                            let hitPoint = frameView.superview?.convert(windowPoint, from: nil) ?? windowPoint
                            let hit = frameView.hitTest(hitPoint)
                            let hitClass = hit.map { NSStringFromClass(type(of: $0)) } ?? "nil"
                            lines.append("point=\(name) topLeft=\(point) hit=\(hitClass) mouseDownCanMoveWindow=\(hit?.mouseDownCanMoveWindow.description ?? "nil")")
                        }
                    }
                    try? lines.joined(separator: "\n").write(to: URL(fileURLWithPath: dir)
                        .appendingPathComponent("mac-\(step.name)-hittest.txt"), atomically: true, encoding: .utf8)
                }
                switch step.action {
                case .flippedPaste:
                    originalAppearance.apply()
                    showPasteMessage = false
                case .chatWindow:
                    closeWindows(titled: chatTitles)
                    openedTitles.subtract(chatTitles)
                case .browserWindow:
                    closeWindows(titled: browserTitles)
                    openedTitles.subtract(browserTitles)
                default: break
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
            let name = HatchedCompanion.load()?.name ?? "Arca"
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
        .focusedSceneValue(\.macInspectorEnabled, mode != .tasks)
        .onAppear {
            if !SidebarFixtureMode.isActive { StorageJanitor.shared.runIfDue(context: modelContext) }
        }
        .sheet(isPresented: $showPasteMessage) {
            MacPasteMessageView(pasted: $pastedMessage)
        }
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
            if !SidebarFixtureMode.isActive {
                remark.load(ownerName: ownerName, facts: facts, sessions: sessions, chatEntries: chatLog)
            }
            #if DEBUG
            // `-openLatestSession`: land on the newest note, for scripted
            // screenshots of the note page (before/after on UI fixes).
            let args = ProcessInfo.processInfo.arguments
            if args.contains("-seedAuditMeeting") { Self.seedAuditMeeting(into: modelContext) }
            if args.contains("-openRightRail") { showRightRail = true }
            if args.contains("-arcaSidebarFixture") {
                ChatSidebarFixtures.seed(context: modelContext)
                navigate(to: .chat)
            }
            if args.contains("-arcaSidebarSuggest") {
                let entries = ChatSidebarFixtures.seedSuggestion(context: modelContext)
                let next = ChatSession(conversationId: ChatSidebarFixtures.suggestionConversationId)
                next.restore(from: entries)
                chat = next
                activeConversationId = next.conversationId
                navigate(to: .chat)
            }
            if let i = args.firstIndex(of: "-arcaOpenConversation"), args.indices.contains(i + 1) {
                navigate(to: .chat)
                let id = args[i + 1]
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(400))
                    openConversation(id)
                }
            }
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
            guard !SidebarFixtureMode.isActive else { return }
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
        // An item link (ItemLinks.swift) for a thread or note opens in place.
        .onReceive(NotificationCenter.default.publisher(for: .arcaOpenItemLink)) { note in
            guard let id = note.userInfo?["id"] as? String else { return }
            if note.userInfo?["kind"] as? String == "note" {
                services.sessionToOpen = sessions.first { $0.directoryName == id }
            } else {
                openConversation(id)
            }
        }
        .environment(coordinator)
        .onDisappear { chat.endConversation() }
        .ignoresSafeArea(.container, edges: .top)
    }

    private func openInspector() {
        withAnimation(.spring(duration: 0.25)) { showRightRail = true }
    }

    private func navigate(to section: CompanionHomeMode) {
        guard mode != section else { return }
        if mode.macPlace != section.macPlace {
            _ = NSApplication.shared.keyWindow?.makeFirstResponder(nil)
        }
        mode = section
    }

    private func handle(_ command: MacShellCommand) {
        switch command {
        case .record: startNewRecording()
        case .newChat:
            endActiveConversation()
            navigate(to: .chat)
        case .settings:
            navigate(to: .settings)
        case .inspector:
            guard mode != .tasks else { return }
            withAnimation(.spring(duration: 0.25)) { showRightRail.toggle() }
        case .refreshInbox:
            showPasteMessage = true
            Task { await AmbientOps.shared.harvest(context: modelContext, force: true) }
        case .pasteMessage:
            showPasteMessage = true
        }
    }

    /// 원탭 녹음: 누르는 즉시 녹음이 시작되고 라이브 전사 화면으로 간다.
    /// 중간 "Tap to start recording" 화면을 거치지 않는다.
    private func startNewRecording() {
        selectedSession = nil
        activeConversationId = nil
        showRecorder = true
        navigate(to: .library)
        if coordinator.phase == .idle {
            services.startRecording()
        }
    }

    private var needsUserCount: Int {
        TodoTriage.needsYou(tasks: tasks, replies: replies, proposals: actionProposals,
                            level: AutonomyLevel(rawValue: autonomyRaw) ?? .readOnly).count
    }

    private var sidebar: some View {
        let actionCount = needsUserCount
        return VStack(alignment: .leading, spacing: 0) {
            VStack(spacing: compactSidebar ? 4 : 2) {
                ForEach(ArcaSection.macPrimary) { sidebarButton(mode: $0, actionCount: actionCount) }
            }
            if compactSidebar {
                Rectangle().fill(ArcaTheme.ink.opacity(0.10)).frame(width: 24, height: 1)
                    .frame(maxWidth: .infinity).padding(.vertical, 4)
            } else {
                Text(L("이 Mac에서", "On this Mac"))
                    .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                    .frame(height: 16)
                    .foregroundStyle(ArcaTheme.mute)
                    .padding(.top, 16).padding(.horizontal, 12).padding(.bottom, 6)
            }
            VStack(spacing: compactSidebar ? 4 : 2) {
                ForEach(ArcaSection.macLocal) { sidebarButton(mode: $0, actionCount: actionCount) }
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

    @ViewBuilder private var sidebarRecordButton: some View {
        if coordinator.phase == .idle {
            Button(action: startNewRecording) {
                HStack(spacing: 8) {
                    Image("MacRecordMic").renderingMode(.template).resizable().scaledToFit()
                        .frame(width: 18, height: 18)
                    if !compactSidebar {
                        Text(L("녹음", "Record"))
                            .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                            .lineLimit(1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        Text("⌘N")
                            .arcaTypography(size: 11, lineHeight: 14, weight: .semibold)
                            .frame(height: 14)
                            .padding(.horizontal, 6).padding(.vertical, 2)
                            .background(.white.opacity(0.24), in: RoundedRectangle(cornerRadius: 6))
                    }
                }
                .padding(.leading, compactSidebar ? 0 : 14).padding(.trailing, compactSidebar ? 0 : 10)
                .frame(width: compactSidebar ? 44 : nil, height: 44)
                .foregroundStyle(.white)
                .background(ArcaTheme.ember, in: Capsule())
            }
            .buttonStyle(.plain)
            .arcaInteractiveCursor()
            .keyboardShortcut("n", modifiers: .command)
            .help(L("녹음 · ⌘N", "Record · ⌘N"))
            .accessibilityLabel(L("녹음", "Record"))
        } else {
            MacSidebarRecordingControl(startedAt: coordinator.startedAt,
                                       isCapturing: coordinator.captureHealth == .capturing,
                                       isStopping: coordinator.phase == .stopping,
                                       compact: compactSidebar, onOpen: { startNewRecording() },
                                       onStop: { services.stopRecording() })
        }
    }

    private func sidebarButton(mode item: CompanionHomeMode, actionCount: Int) -> some View {
        Button {
            withAnimation(.spring(duration: 0.18)) {
                navigate(to: item)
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
                    if item == .tasks && actionCount > 0 {
                        Text("\(actionCount)")
                            .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                            .frame(height: 16)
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
        .arcaInteractiveCursor()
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
                Button(L("녹음", "Recordings")) { navigate(to: .library) }
                Button(L("위키", "Wiki")) { navigate(to: .wiki) }
            } else if item == .profile {
                Button(L("설정", "Settings")) { handle(.settings) }
                if !ArcaEdition.isBeta {
                    Button(L("스킬", "Skills")) { navigate(to: .skills) }
                    Button(L("상점", "Shop")) { navigate(to: .shop) }
                }
            }
        }
        .help(item.macTitle)
        .accessibilityLabel(item.macTitle)
        .accessibilityValue(item == .tasks && actionCount > 0 ? "\(actionCount)" : "")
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

    @ViewBuilder
    private var centerPane: some View {
        switch mode {
        case .home, .chat:
            chatPane
        case .condition:
            VitalsView().background(ArcaTheme.bg)
        case .tasks:
            MacActionsPane(onCommand: handle) { directory in
                guard let session = sessions.first(where: { $0.directoryName == directory }) else { return }
                selectedSession = session
                showRecorder = false
                navigate(to: .library)
            }
        case .memory:
            memoryPane.background(ArcaTheme.bg)
        case .day:
            DayLogView { session in
                selectedSession = session
                showRecorder = false
                navigate(to: .library)
            }
            .background(ArcaTheme.bg)
        case .wiki, .library:
            CompanionLibraryView(selectedSession: $selectedSession, showRecorder: $showRecorder, mode: $mode)
        case .profile, .settings, .skills, .shop:
            MacProfileView(onNavigate: { navigate(to: $0) }, onTry: { prompt in
                // "Try it" drops the sample request into a fresh chat and sends it.
                startEmptyChat()
                chat.draftText = prompt
                chat.send()
            }, destination: mode)
        }
    }

    private var newChatGreeting: some View {
        VStack(spacing: 18) {
            Button {
                if coordinator.phase == .idle {
                    startNewRecording()
                } else {
                    showRecorder = true
                    navigate(to: .library)
                }
            } label: {
                ZStack {
                    ArcaCompanionGlow()
                    ArcaPet(size: 176, mood: coordinator.phase == .idle ? .idle : .listening,
                            level: coordinator.micLevel)
                }
                .frame(width: 240, height: 196)
            }
            .buttonStyle(.arcaPress)
            .help(L("Arca를 누르면 바로 녹음해요", "Tap Arca to start recording"))
            .contextMenu { recordCTA }
            VStack(spacing: 6) {
                Text(CompanionHomeViewModel.greeting(ownerName: services.ownerName))
                    .arcaTypography(size: 26, lineHeight: 32, weight: .bold, tracking: -0.624)
                    .foregroundStyle(ArcaTheme.ink)
                Self.generatedRemark(remark.text)
            }
            .multilineTextAlignment(.center).frame(maxWidth: 560)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) { starterPrompts }
                VStack(spacing: 8) { starterPrompts }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(.horizontal, 24)
    }

    private static func generatedRemark(_ source: String) -> some View {
        MarkdownInlineText(source.isEmpty
             ? L("오늘 기억도 잘 간직하고 있어요.", "I'm keeping today's memories safe.")
             : source)
            .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
            .foregroundStyle(ArcaTheme.mute)
            .lineLimit(3)
            .fixedSize(horizontal: false, vertical: true)
    }

    #if DEBUG
    static func previewMarkdownRemark(_ source: String) -> some View {
        generatedRemark(source)
    }
    #endif

    @ViewBuilder private var starterPrompts: some View {
        ForEach([L("내가 약속한 일은?", "What did I promise?"),
                 L("오늘 통화 요약해 줘", "Summarize today’s calls"),
                 L("내일 계획 세워 줘", "Plan tomorrow")], id: \.self) { prompt in
            Button { startNewConversation(text: prompt) } label: {
                Text(prompt).arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                    .padding(.horizontal, 16).frame(height: 40)
                    .background(ArcaTheme.surface, in: Capsule())
            }
            .buttonStyle(.plain).foregroundStyle(ArcaTheme.ink)
            .arcaInteractiveCursor()
        }
    }

    /// 채팅: 왼쪽에 대화 목록, 오른쪽에 대화 하나. 아이폰 채팅 탭과 같은 자리.
    private var chatPane: some View {
        HStack(spacing: 0) {
            MacChatList(entries: chatLog,
                        selectedID: activeConversationId,
                        onNew: startEmptyChat, onOpen: openConversation,
                        onAssign: assignProject,
                        onNewProject: { id in
                            newProjectName = ""
                            projectDialogConversationId = id
                        }, onDelete: deleteConversation)
            Rectangle().fill(ArcaTheme.line).frame(width: 1)
            MacChatDetail(chat: chat, hasSelection: activeConversationId != nil, compact: compactSidebar,
                          onShowInspector: showRightRail ? nil : { openInspector() },
                          onBack: endActiveConversation) {
                VStack(spacing: 0) {
                    MacChatHeader(thinking: false, showsIdentity: false, compact: compactSidebar,
                                  onShowInspector: showRightRail ? nil : { openInspector() },
                                  onNew: startEmptyChat)
                    newChatGreeting
                    CompanionDraftComposer(placeholder: L("Arca에게 말 걸기", "Talk to Arca"), onSend: { text in
                        startNewConversation(text: text)
                    }, onSendImage: { text, image in
                        startNewConversation(text: text, image: image)
                    })
                    .id(chat.conversationId)
                    .frame(maxWidth: 680)
                    .padding(.horizontal, 24).padding(.top, 8).padding(.bottom, 20)
                }
                .frame(minWidth: 300, maxWidth: .infinity, maxHeight: .infinity)
                .layoutPriority(1)
            }
        }
    }

    private var recordCTA: some View {
        Button {
            if coordinator.phase == .idle {
                startNewRecording()
            } else {
                showRecorder = true
                navigate(to: .library)
            }
        } label: {
            Label(coordinator.phase == .idle
                    ? L("녹음하기", "Record")
                    : L("녹음 중 · 화면 열기", "Recording · Open"),
                  systemImage: coordinator.phase == .idle ? "mic.fill" : "waveform")
        }
    }

    private var memoryPane: some View {
        MacMemoryPane(search: $memorySearch)
    }

    private func startEmptyChat() {
        chat.endConversation()
        chat = ChatSession()
        activeConversationId = chat.conversationId
        navigate(to: .chat)
    }

    private func startNewConversation(text: String, image: Data? = nil) {
        chat.endConversation()
        let next = ChatSession()
        chat = next
        activeConversationId = next.conversationId
        navigate(to: .chat)
        next.draftText = text
        if let image { next.send(image: image) } else { next.send() }
    }

    private func openConversation(_ id: String) {
        chat.endConversation()
        let next = ChatSession(conversationId: id)
        next.restore(from: chatLog.filter { $0.conversationId == id })
        chat = next
        activeConversationId = id
        navigate(to: .chat)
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
        guard let window = NSApp.windows.first(where: { $0.isVisible && $0.styleMask.contains(.titled) && $0.title != "Arca 채팅" && $0.title != "Arca Chat" }),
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
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 7) {
                    Circle().fill(syncError == nil ? ArcaTheme.live : ArcaTheme.o1)
                        .frame(width: 6, height: 6)
                    (Text(L("이 Mac", "This Mac")).foregroundStyle(ArcaTheme.ink)
                     + Text(peerSummary).foregroundStyle(ArcaTheme.mute))
                        .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                }
                .padding(.leading, 14).padding(.trailing, 12).frame(height: 22)
                if let syncError {
                    Text(L("기기끼리 동기화하지 못하고 있어요. (\(syncError))",
                           "Devices aren't syncing. (\(syncError))"))
                        .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                        .foregroundStyle(ArcaTheme.o1)
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.leading, 14).padding(.trailing, 12)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .arcaInteractiveCursor()
        .help(L("기기 및 동기화 상태", "Devices and sync status"))
        .popover(isPresented: $showingDetails) {
            MacProfileDevicesCard(showsSyncDetails: true).padding(16).frame(width: 374)
                .background(ArcaTheme.bg)
                .onExitCommand { showingDetails = false }
        }
    }

    private var peerSummary: String {
        guard let peer = peers.first else { return "" }
        return " · \(peer.displayName) \(DevicePresenceBar.relativeLabel(peer.lastSeenAt, unitsStyle: .short))"
    }
}

struct MacRecordingErrorBanner: View {
    let message: String
    var onOpenSettings: (() -> Void)?
    let onDismiss: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(ArcaTheme.o1)
            Text(message)
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .foregroundStyle(ArcaTheme.ink)
                .lineLimit(2)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let onOpenSettings {
                Button(action: onOpenSettings) {
                    Text(L("설정 열기", "Open Settings"))
                        .arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
                        .lineLimit(1)
                        .padding(.horizontal, 14).frame(height: 32)
                        .background(ArcaTheme.primaryButton, in: Capsule())
                        .foregroundStyle(ArcaTheme.primaryGlyph)
                }
                .buttonStyle(.arcaPress)
                .fixedSize()
            }
            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 12, weight: .bold))
                    .foregroundStyle(ArcaTheme.dim)
                    .frame(width: 28, height: 28)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.arcaPress)
            .accessibilityLabel(L("닫기", "Close"))
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
        .overlay(RoundedRectangle(cornerRadius: 26).strokeBorder(ArcaTheme.o1.opacity(0.5)))
    }
}

struct MacWindowChrome: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { ChromeView() }
    func updateNSView(_ nsView: NSView, context: Context) {}

    private final class ChromeView: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            window?.titlebarAppearsTransparent = true
            window?.titleVisibility = .hidden
            window?.backgroundColor = .clear
            window?.isOpaque = false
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
        let session = RecordingSession(title: "Seed round pricing review — Voyager × Arca",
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
    private static let schema = Schema([
        RecordingSession.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self,
        SessionNote.self, TodoTask.self, TaskStep.self, ChatLogEntry.self, MemoryFact.self,
        ReplyProposal.self, ActionProposal.self
    ])
    private static let container = try! ModelContainer(for: schema,
        configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
    private static let emptyContainers = [ColorScheme.light, .dark].map { _ in
        try! ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
    }

    static func render(to directory: URL) {
        let session = LibraryCraftPreviews.seed(in: container.mainContext)
        session.title = "Fictional Juniper project — 다음 분기 제품 계획과 고객 인터뷰 결과 검토"
        let task = TodoTask(title: "Review Rowan’s fictional recap", actionKind: .send, source: "preview")
        task.state = .needsUser
        task.resultMarkdown = "Fictional fixture. Nothing has been sent."
        container.mainContext.insert(task)
        try? container.mainContext.save()

        let scenes: [(String, ArcaSection, RecordingSession?, Bool)] = [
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
            capture(VStack {
                MacProfileDevicesCard(showsSyncDetails: true).padding(16)
                Spacer(minLength: 0)
            }.frame(width: 374).background(ArcaTheme.bg),
                    size: NSSize(width: 374, height: 360), scheme: scheme,
                    to: directory.appendingPathComponent("mac-sidebar-devices-\(scheme == .light ? "light" : "dark").png"))
            capture(VStack(spacing: 16) {
                MacSidebarRecordingControl(startedAt: .now.addingTimeInterval(-1_122), isCapturing: false,
                                           isStopping: false, onOpen: {}, onStop: {}).frame(width: 206)
                MacSidebarRecordingControl(startedAt: .now.addingTimeInterval(-1_122), isCapturing: true,
                                           isStopping: false, compact: true, onOpen: {}, onStop: {})
            }.padding(20).background(ArcaTheme.bg),
                    size: NSSize(width: 246, height: 144), scheme: scheme,
                    to: directory.appendingPathComponent("mac-record-sidebar-paused-compact-\(scheme == .light ? "light" : "dark").png"))
            for (key, section, selected, recorder) in scenes {
                let size = key.contains("compact") ? NSSize(width: 900, height: 700) : NSSize(width: 1440, height: 900)
                capture(CompanionHomeView.preview(initialSection: section, selectedSession: selected,
                                          showingRecorder: recorder, showingRightRail: key.contains("inspector"))
                    .modelContainer(container), size: size, scheme: scheme,
                    to: directory.appendingPathComponent("mac-\(key)-\(scheme == .light ? "light" : "dark").png"))
            }
            let empty = emptyContainers[scheme == .light ? 0 : 1]
            for section in [ArcaSection.chat, .library, .tasks] {
                capture(CompanionHomeView.preview(initialSection: section).modelContainer(empty),
                        size: NSSize(width: 1440, height: 900), scheme: scheme,
                        to: directory.appendingPathComponent("mac-shell-empty-\(section.rawValue)-\(scheme == .light ? "light" : "dark").png"))
            }
            capture(NavigationStack { SettingsView() }.modelContainer(container),
                    size: NSSize(width: 1440, height: 900), scheme: scheme,
                    to: directory.appendingPathComponent("mac-shell-settings-\(scheme == .light ? "light" : "dark").png"))

        }
    }

    /// Drain deferred native control updates before sampling the offscreen view.
    private static func settleLayout(in window: NSWindow, host: NSView, scene: String) {
        func geometry(of view: NSView) -> [CGRect] {
            [view.frame, view.bounds] + view.subviews.flatMap { geometry(of: $0) }
        }
        let deadline = CACurrentMediaTime() + 0.25
        var previous: [CGRect] = []
        var stableTurns = 0
        var turns = 0
        repeat {
            host.layoutSubtreeIfNeeded()
            window.displayIfNeeded()
            CATransaction.flush()
            let result = CFRunLoopRunInMode(.defaultMode, max(0, min(1.0 / 60, deadline - CACurrentMediaTime())), true)
            host.layoutSubtreeIfNeeded()
            window.displayIfNeeded()
            CATransaction.flush()
            let current = geometry(of: host)
            stableTurns = result != .handledSource && current == previous ? stableTurns + 1 : 0
            previous = current
            turns += 1
        } while stableTurns < 2 && CACurrentMediaTime() < deadline
        print("[PreviewLayout] \(scene): turns=\(turns) settled=\(stableTurns == 2)")
    }

    /// A never-visible AppKit host also draws TextField, ScrollView and split-view content.
    static func capture<V: View>(_ view: V, size: NSSize, scheme: ColorScheme,
                                 settleNativeLayout: Bool = false, to url: URL) {
        autoreleasepool {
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
                if settleNativeLayout {
                    settleLayout(in: window, host: host, scene: url.lastPathComponent)
                } else {
                    host.layoutSubtreeIfNeeded()
                    window.displayIfNeeded()
                    RunLoop.main.run(mode: .default, before: Date())
                    host.layoutSubtreeIfNeeded()
                    window.displayIfNeeded()
                    CATransaction.flush()
                }
                guard let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil,
                    pixelsWide: Int(size.width * 2), pixelsHigh: Int(size.height * 2), bitsPerSample: 8,
                    samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { return }
                bitmap.size = size
                host.cacheDisplay(in: host.bounds, to: bitmap)
                try? bitmap.representation(using: .png, properties: [:])?.write(to: url)
            }
            window.contentView = nil
            window.close()
        }
    }
}
#endif

#if DEBUG && os(macOS)
extension CompanionHomeView {
    static func preview(initialSection: ArcaSection = .home, selectedSession: RecordingSession? = nil,
                        showingRecorder: Bool = false, showingRightRail: Bool = false) -> CompanionHomeView {
        var view = CompanionHomeView()
        view._mode = State(initialValue: initialSection)
        view._selectedSession = State(initialValue: selectedSession)
        view._showRecorder = State(initialValue: showingRecorder)
        view._showRightRail = State(initialValue: showingRightRail)
        return view
    }

    static func chatPreview(_ chat: ChatSession, showsInspector: Bool) -> CompanionHomeView {
        var view = CompanionHomeView.preview(initialSection: .chat, showingRightRail: showsInspector)
        view._chat = State(initialValue: chat)
        view._activeConversationId = State(initialValue: chat.conversationId)
        return view
    }
}
#endif
