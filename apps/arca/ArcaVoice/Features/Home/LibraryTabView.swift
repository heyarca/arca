#if os(iOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct LibraryTabView: View {
    let isSelected: Bool

    @State private var services = AppServices.shared
    @State private var selectedSession: RecordingSession?
    @State private var showRecorder = false
    @State private var searchText = ""
    @State private var isSearching = false
    @FocusState private var searchFocused: Bool
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @State private var inbox = SharedInboxProcessor()
    @Environment(\.modelContext) private var modelContext
    @Environment(\.scenePhase) private var scenePhase

    @AppStorage(EngineFactory.engineDefaultsKey) private var configuredEngine = ""
    @State private var warningRefresh: WarningRefresh?

    private struct WarningRefresh {
        let hasFinalPassKey: Bool
        let revision: Int
    }

    private var warningInputs: LibraryRecordingWarnings.Inputs? {
        guard let warningRefresh else { return nil }
        return .init(
            engine: EngineFactory.resolveTranscriptionEngine(configuredEngine, hasFinalPassKey: warningRefresh.hasFinalPassKey),
            hasFinalPassKey: warningRefresh.hasFinalPassKey,
            revision: warningRefresh.revision)
    }

    private func refreshWarnings() {
        // Resolving cloud availability reads the Keychain; never do it from the search body.
        warningRefresh = WarningRefresh(hasFinalPassKey: EngineFactory.hasFinalPassKey,
                                         revision: (warningRefresh?.revision ?? 0) + 1)
    }

    private var coordinator: RecordingCoordinator { services.coordinator }

    var body: some View {
        Group {
            if horizontalSizeClass == .regular {
                NavigationSplitView {
                    libraryList
                        .navigationSplitViewColumnWidth(min: 320, ideal: 360, max: 440)
                } detail: {
                    if showRecorder {
                        recorder
                    } else if let selectedSession {
                        SessionDetailView(session: selectedSession, onClose: { self.selectedSession = nil })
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
                            SessionDetailView(session: session)
                        }
                }
            }
        }
        .environment(coordinator)
        #if DEBUG
        .task {
            switch UserDefaults.standard.string(forKey: "arcaLibraryPreview") {
            #if targetEnvironment(simulator)
            case "warnings-search":
                SessionListView.seedWarningsPreview(in: modelContext)
                searchText = UserDefaults.standard.string(forKey: "arcaLibrarySearch") ?? "unmatched fixture query"
                isSearching = true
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
        .onChange(of: isSelected, initial: true) { _, selected in
            if selected { refreshWarnings() }
        }
        .onReceive(NotificationCenter.default.publisher(for: .arcaCloudLinked)) { _ in
            if isSelected { refreshWarnings() }
        }
        .onChange(of: scenePhase) { _, phase in
            if isSelected, phase == .active { refreshWarnings() }
            #if DEBUG && targetEnvironment(simulator)
            if phase == .background && warningFixtureMode == "remove-audio",
               let silent = try? SessionListView.warningPreviewRecord(silent: true, in: modelContext),
               let asset = silent.audioAssets.first {
                try? FileManager.default.removeItem(at: SessionPaths.resolve(relativePath: asset.relativePath))
            }
            #endif
            if !SidebarFixtureMode.isActive, phase == .active { inbox.refresh() }
        }
        .task { if !SidebarFixtureMode.isActive { inbox.refresh() } }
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
            set: { selectedSession = $0; showRecorder = false }), searchText: searchText, isSearching: isSearching, warningInputs: warningInputs)
            .analyticsScreen("홈")
            .safeAreaInset(edge: .top, spacing: 0) {
                VStack(spacing: 8) {
                    ArcaFloatingHeader {
                        ArcaHeaderRoundButton(symbol: "magnifyingglass", label: L("녹음 검색", "Search recordings")) {
                            isSearching.toggle()
                            if !isSearching { searchText = ""; searchFocused = false }
                        }
                    } center: {
                        ArcaHeaderTitlePill(title: L("라이브러리", "Library"))
                    } trailing: {
                        ArcaHeaderRoundButton(symbol: "mic", label: L("새 녹음", "New Recording")) {
                            selectedSession = nil
                            showRecorder = true
                        }
                        .keyboardShortcut("n", modifiers: .command)
                    }
                    if isSearching {
                        HStack(spacing: 8) {
                            Image(systemName: "magnifyingglass").foregroundStyle(ArcaTheme.mute)
                            TextField(L("제목과 요약 검색", "Search titles and summaries"), text: $searchText)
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
                .padding(.horizontal, 16).padding(.bottom, 4)
                .background(ArcaTheme.bg)
            }
            .toolbar(.hidden, for: .navigationBar)
    }

    #if DEBUG && targetEnvironment(simulator)
    private var warningFixtureMode: String? {
        guard SidebarFixtureMode.isActive,
              UserDefaults.standard.string(forKey: "arcaLibraryPreview") == "warnings-search" else { return nil }
        return UserDefaults.standard.string(forKey: "arcaLibraryWarningFixture")
    }
    #endif

    private var recorder: some View {
        RecordView(onClose: horizontalSizeClass == .regular ? { showRecorder = false } : nil) { saved in
            showRecorder = false
            selectedSession = saved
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
        HStack(spacing: 12) {
            Image(systemName: "sparkles")
                .font(.title3)
                .foregroundStyle(.green)
            Text(label)
                .font(.subheadline.weight(.medium))
                .lineLimit(2)
            Spacer()
            if isWorking {
                ProgressView()
            } else {
                Button(L("나중에 할게요", "Later"), action: onDismiss)
                    .buttonStyle(.bordered)
                Button(L("정리하기", "Organize"), action: onGenerate)
                    .buttonStyle(.borderedProminent)
            }
        }
        .padding(14)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16))
        .shadow(radius: 10, y: 3)
    }
}
#endif
