#if os(iOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct LibraryTabView: View {
    /// On a phone: one recording or note is open instead of the list.
    @Binding var isReading: Bool
    @State private var services = AppServices.shared
    @State private var selectedSession: RecordingSession?
    @State private var showRecorder = false
    @AppStorage("memoryPane") private var pane: MemoryPane = .meetings
    @AppStorage(RecordingPage.settingKey) private var usesNotetaker = true
    @State private var openNote: String?
    @State private var notes = NoteCenter.shared
    @State private var searchText = ""
    @State private var isSearching = false
    @State private var titleIsGone = false
    @FocusState private var searchFocused: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @State private var inbox = SharedInboxProcessor()
    @Environment(\.modelContext) private var modelContext
    @Environment(\.scenePhase) private var scenePhase

    private var coordinator: RecordingCoordinator { services.coordinator }

    private var coversList: Bool {
        horizontalSizeClass != .regular && (showRecorder || selectedSession != nil || openNote != nil)
    }

    var body: some View {
        Group {
            if horizontalSizeClass == .regular {
                NavigationSplitView {
                    libraryList
                        .navigationSplitViewColumnWidth(min: 320, ideal: 360, max: 440)
                } detail: {
                    if showRecorder {
                        recorder
                    } else if let openNote {
                        NavigationStack {
                            NoteEditorScreen(id: openNote, onClose: { self.openNote = nil })
                        }
                        .id(openNote)
                    } else if let selectedSession {
                        RecordingPage(session: selectedSession, onClose: { self.selectedSession = nil })
                            .id(selectedSession.persistentModelID)
                    } else {
                        VStack(spacing: 12) {
                            Image(systemName: "waveform")
                                .font(.system(size: 40))
                                .foregroundStyle(ArcaTheme.mute)
                                .accessibilityHidden(true)
                            Text(L("녹음을 선택해 주세요", "Select a recording"))
                                .arcaText(.title2)
                            Text(L("회의록을 읽거나 새 녹음을 시작하세요.", "Read your notes or start a new recording."))
                                .arcaText(.body)
                                .multilineTextAlignment(.center)
                        }
                        .padding(24)
                            .foregroundStyle(ArcaTheme.ink)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                            .background(ArcaTheme.bg)
                            .toolbar(.hidden, for: .navigationBar)
                    }
                }
                .navigationSplitViewStyle(.balanced)
            } else {
                NavigationStack {
                    libraryList
                        .navigationDestination(isPresented: $showRecorder) { recorder }
                        .navigationDestination(item: $selectedSession) { session in
                            // One that takes another's place starts afresh, with its own notes.
                            RecordingPage(session: session).id(session.persistentModelID)
                        }
                        .navigationDestination(item: $openNote) { id in
                            NoteEditorScreen(id: id)
                        }
                }
            }
        }
        .environment(coordinator)
        .onChange(of: coversList, initial: true) { _, covers in isReading = covers }
        #if DEBUG
        .task {
            let preview = UserDefaults.standard.string(forKey: "arcaLibraryPreview")
            switch preview {
            #if targetEnvironment(simulator)
            case "warnings", "warnings-search":
                SessionListView.seedWarningsPreview(in: modelContext)
                if preview == "warnings-search" {
                    searchText = UserDefaults.standard.string(forKey: "arcaLibrarySearch") ?? "unmatched fixture query"
                    isSearching = true
                }
            case "recording-no-input" where SidebarFixtureMode.isActive:
                coordinator.prepareInertRecordingPreview(health: MicOnlyCaptureEngine.silentInputPreviewHealth)
            #endif
            #if targetEnvironment(simulator)
            case "transcript-seek" where SidebarFixtureMode.isActive:
                do { selectedSession = try LibraryCraftPreviews.seedTranscriptSeek(in: modelContext) }
                catch { print("Library transcript seek fixture failed: \(error)") }
            #endif
            #if targetEnvironment(simulator)
            case "notetaker":
                do { selectedSession = try NotetakerPreviews.seed(in: modelContext) }
                catch { print("Notetaker fixture failed: \(error)") }
            case "notetaker-live":
                coordinator.prepareInertRecordingPreview()
                coordinator.roughNotes = NotetakerPreviews.memo
            case "recording-row":
                coordinator.prepareInertRecordingPreview(of: LibraryCraftPreviews.seed(in: modelContext).directoryName)
            #endif
            case "notes": selectedSession = LibraryCraftPreviews.seed(in: modelContext)
            case "recording": coordinator.prepareInertRecordingPreview()
            case "recording-meeting":
                services.participantPrep.prepareInertPreview()
                coordinator.prepareInertRecordingPreview()
            case "list", "search":
                _ = LibraryCraftPreviews.seed(in: modelContext)
                if let query = UserDefaults.standard.string(forKey: "arcaLibrarySearch") {
                    searchText = query
                    isSearching = true
                }
            case "draft", "draft-list", "draft-owner":
                let session = LibraryCraftPreviews.seedDraft(in: modelContext,
                    assignee: UserDefaults.standard.string(forKey: "arcaLibraryPreview") == "draft-owner" ? "Me" : "Juniper")
                if UserDefaults.standard.string(forKey: "arcaLibraryPreview") != "draft-list" {
                    selectedSession = session
                }
            #if targetEnvironment(simulator)
            case "backlog" where SidebarFixtureMode.isActive:
                let session = LibraryCraftPreviews.seed(in: modelContext)
                do {
                    try LibraryCraftPreviews.addAudio(to: session, deleted: false)
                    session.segments = []
                    session.qualityPassPending = true
                    try modelContext.save()
                } catch { print("Library backlog fixture failed: \(error)") }
            #endif
            case "audio", "deleted", "recoverable":
                let session = LibraryCraftPreviews.seed(in: modelContext)
                do {
                    try LibraryCraftPreviews.addAudio(to: session,
                        deleted: UserDefaults.standard.string(forKey: "arcaLibraryPreview") == "deleted")
                    if UserDefaults.standard.string(forKey: "arcaLibraryPreview") == "recoverable" {
                        session.segments = []
                    } else {
                        selectedSession = session
                    }
                } catch { print("Library audio fixture failed: \(error)") }
            default: break
            }
        }
        #endif
        .onChange(of: coordinator.phase, initial: true) { _, phase in
            if phase != .idle {
                selectedSession = nil
                showRecorder = true
            }
        }
        .onChange(of: services.sessionToOpen, initial: true) { _, session in
            // Ambient surfaces (notch/island) ask us to show a session.
            if let session {
                showRecorder = false
                selectedSession = session
                services.sessionToOpen = nil
            }
        }
        #if DEBUG && targetEnvironment(simulator)
        .onChange(of: selectedSession?.persistentModelID) { _, selectedID in
            if selectedID != nil, warningFixtureMode == "engine" { removeSilentFixtureAudio() }
        }
        #endif
        .onChange(of: scenePhase) { _, phase in
            #if DEBUG && targetEnvironment(simulator)
            if phase == .background, warningFixtureMode == "remove-audio" { removeSilentFixtureAudio() }
            #endif
            if !SidebarFixtureMode.isActive, phase == .active { inbox.refresh() }
        }
        .task { if !SidebarFixtureMode.isActive { inbox.refresh() } }
        // Quick action, shortcut, restore or "새 메모": open that note here.
        .onChange(of: notes.pendingOpen, initial: true) { _, id in
            guard let id else { return }
            notes.pendingOpen = nil
            pane = .notes
            selectedSession = nil
            showRecorder = false
            openNote = id
        }
        .onChange(of: openNote) { _, id in if id == nil { PhoneLastSpot.update { $0.note = nil } } }
        .safeAreaInset(edge: .bottom) {
            if let item = inbox.offering {
                SharedOfferBanner(
                    item: item,
                    isWorking: inbox.isWorking,
                    onGenerate: {
                        Task {
                            if let saved = await inbox.generate(modelContext: modelContext) {
                                selectedSession = saved
                            }
                        }
                    },
                    onDismiss: { inbox.dismissCurrent() }
                )
                .padding(.horizontal)
                .padding(.bottom, 8)
            }
        }
    }

    private var libraryList: some View {
        HomeView(selection: Binding(
            get: { selectedSession },
            set: { selectedSession = $0; showRecorder = false; openNote = nil }), pane: $pane,
            searchText: searchText, isSearching: isSearching,
            openNote: { id in selectedSession = nil; showRecorder = false; openNote = id },
            onTitlePassed: { passed in withAnimation(reduceMotion ? nil : .smooth(duration: 0.2)) { titleIsGone = passed } })
            .analyticsScreen("홈")
            .safeAreaInset(edge: .top, spacing: 0) {
                VStack(spacing: 4) {
                    ZStack {
                        Text(L("메모리", "Memory")).arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                            .opacity(titleIsGone || isSearching ? 1 : 0)
                            .accessibilityHidden(true)
                        HStack(spacing: 4) {
                            ArcaPlainIconButton(symbol: "magnifyingglass", label: pane == .notes ? L("메모 검색", "Search notes") : L("녹음 검색", "Search recordings")) {
                                isSearching.toggle()
                                if !isSearching { searchText = ""; searchFocused = false }
                            }
                            Spacer(minLength: 0)
                            if pane == .notes {
                                ArcaPlainIconButton(symbol: "square.and.pencil", label: L("새 메모", "New note")) { notes.newNote() }
                                    .keyboardShortcut("n", modifiers: .command)
                            } else {
                                ArcaPrimaryRoundButton(symbol: "mic", label: L("새 녹음", "New Recording")) {
                                    selectedSession = nil
                                    showRecorder = true
                                }
                                .frame(width: 44, height: 44)
                                .keyboardShortcut("n", modifiers: .command)
                            }
                        }
                        // The icons themselves, not their tap areas, line up with the text below.
                        .padding(.leading, -12).padding(.trailing, pane == .notes ? -12 : -4)
                    }
                    .foregroundStyle(ArcaTheme.ink)
                    .frame(minHeight: 44)
                    .dynamicTypeSize(...DynamicTypeSize.xxLarge)
                    if isSearching {
                        HStack(spacing: 8) {
                            Image(systemName: "magnifyingglass").foregroundStyle(ArcaTheme.mute)
                            TextField(pane == .notes ? L("메모 검색", "Search notes") : L("제목과 요약 검색", "Search titles and summaries"), text: $searchText)
                                .focused($searchFocused)
                                .task { searchFocused = true }
                                .textInputAutocapitalization(.never)
                                .autocorrectionDisabled()
                                .submitLabel(.search)
                                .accessibilityLabel(L("녹음 검색", "Search recordings"))
                            if !searchText.isEmpty {
                                Button { searchText = "" } label: {
                                    Image(systemName: "xmark.circle.fill")
                                }
                                .accessibilityLabel(L("검색어 지우기", "Clear search"))
                            }
                        }
                        .arcaText(.body)
                        .padding(12)
                        .background(ArcaTheme.surface, in: Capsule())
                    }
                    #if DEBUG && targetEnvironment(simulator)
                    if warningFixtureMode == "rebuild" {
                        Button(L("테스트 복구 완료", "Finish test rebuild")) {
                            if let recovery = try? SessionListView.warningPreviewRecord(silent: false, in: modelContext) {
                                FinalPassRunner.finishWarningFixtureRebuild(recovery)
                            }
                        }
                        .accessibilityIdentifier("fixture-finish-warning-rebuild")
                    }
                    #endif
                }
                .frame(maxWidth: ArcaReading.width)
                .padding(.horizontal, ArcaReading.margin).padding(.bottom, 4)
                .frame(maxWidth: .infinity)
                .background(ArcaTheme.bg.ignoresSafeArea(edges: .top))
                .overlay(alignment: .bottom) {
                    // Rows slide under a soft edge instead of a hard cut. The
                    // page's own title stands right below, so not before it has gone.
                    LinearGradient(colors: [ArcaTheme.bg, ArcaTheme.bg.opacity(0)], startPoint: .top, endPoint: .bottom)
                        .frame(height: 12).offset(y: 12)
                        .opacity(titleIsGone || isSearching ? 1 : 0)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
            }
            .toolbar(.hidden, for: .navigationBar)
    }

    #if DEBUG && targetEnvironment(simulator)
    private func removeSilentFixtureAudio() {
        guard let silent = try? SessionListView.warningPreviewRecord(silent: true, in: modelContext),
              let asset = silent.audioAssets.first else { return }
        try? FileManager.default.removeItem(at: SessionPaths.resolve(relativePath: asset.relativePath))
    }

    private var warningFixtureMode: String? {
        guard SidebarFixtureMode.isActive,
              UserDefaults.standard.string(forKey: "arcaLibraryPreview") == "warnings-search" else { return nil }
        return UserDefaults.standard.string(forKey: "arcaLibraryWarningFixture")
    }
    #endif

    @ViewBuilder private var recorder: some View {
        let close = horizontalSizeClass == .regular ? { showRecorder = false } : nil
        let open: (RecordingSession) -> Void = { saved in
            showRecorder = false
            selectedSession = saved
        }
        if usesNotetaker, coordinator.phase != .idle {
            NotetakerLivePage(onClose: close, onSaved: open)
        } else {
            RecordView(onClose: close, onSaved: open)
        }
    }

}

private struct SharedOfferBanner: View {
    let item: SharedInbox.Item
    let isWorking: Bool
    let onGenerate: () -> Void
    let onDismiss: () -> Void

    private var label: String {
        switch item.kind {
        case .image: return L("공유한 이미지를 읽고 할 일로 정리할까요?", "Read the shared image and turn it into tasks?")
        case .url: return L("공유한 링크를 할 일로 정리할까요?", "Turn the shared link into tasks?")
        case .text: return L("공유한 내용을 할 일로 정리할까요?", "Turn what you shared into tasks?")
        }
    }

    var body: some View {
        ArcaOutlinedNotice {
            Text(label).arcaTypography(size: 15, lineHeight: 22).foregroundStyle(ArcaTheme.dim)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                ArcaWordButton(title: isWorking ? L("정리하는 중", "Organizing") : L("정리하기", "Organize"),
                               prominent: true, action: onGenerate)
                if !isWorking { ArcaWordButton(title: L("나중에", "Later"), action: onDismiss) }
            }
            .disabled(isWorking)
        }
        .background(ArcaTheme.bg, in: RoundedRectangle(cornerRadius: ArcaRadius.md, style: .continuous))
    }
}
#endif
