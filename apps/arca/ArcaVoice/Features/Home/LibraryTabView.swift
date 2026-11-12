#if os(iOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct LibraryTabView: View {
    @State private var services = AppServices.shared
    @State private var selectedSession: RecordingSession?
    @State private var showSettings = false
    @State private var showRecorder = false
    @State private var showHome = false
    @State private var inbox = SharedInboxProcessor()
    @Environment(\.modelContext) private var modelContext
    @Environment(\.scenePhase) private var scenePhase

    private var coordinator: RecordingCoordinator { services.coordinator }

    var body: some View {
        NavigationSplitView {
            LibraryRoot(selection: $selectedSession)
                .safeAreaInset(edge: .top, spacing: 0) {
                    Button { showHome = true } label: {
                        HStack(spacing: 14) {
                            ArcaPet(size: 64, mood: .idle)
                            VStack(alignment: .leading, spacing: 4) {
                                Text(L("ARCA와 녹음하기", "Record with ARCA")).arcaText(.headline)
                                Text(L("말하거나 녹음을 시작하세요", "Talk or start a recording"))
                                    .arcaText(.caption).foregroundStyle(ArcaTheme.mute)
                            }
                            Spacer()
                            Image(systemName: "chevron.right")
                        }
                        .foregroundStyle(ArcaTheme.ink).padding(.horizontal, 18)
                        .background(ArcaTheme.bg)
                    }
                    .buttonStyle(.plain)
                }
                .navigationTitle(L("라이브러리", "Library"))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem {
                        Button {
                            showSettings = true
                        } label: {
                            Label(L("설정", "Settings"), systemImage: "gearshape")
                        }
                    }
                    ToolbarItem(placement: .primaryAction) {
                        Button {
                            selectedSession = nil
                            showRecorder = true
                        } label: {
                            Label(L("새 녹음", "New Recording"), systemImage: "mic.badge.plus")
                        }
                        .keyboardShortcut("n", modifiers: .command)
                    }
                }
        } detail: {
            if showRecorder || coordinator.phase != .idle {
                RecordView { saved in
                    showRecorder = false
                    selectedSession = saved
                }
            } else if let selectedSession {
                SessionDetailView(session: selectedSession)
            } else {
                ContentUnavailableView(
                    L("녹음을 고르거나 새로 시작하세요", "Pick a recording or start a new one"),
                    systemImage: "waveform.badge.mic",
                    description: Text(L("⌘N을 누르면 바로 녹음이 시작돼요.", "Press ⌘N to start recording right away."))
                )
            }
        }
        .environment(coordinator)
        .sheet(isPresented: $showHome) {
            HomeView().analyticsScreen("홈").arcaLegacyDark()
        }
        .onChange(of: services.pendingRoute) { _, route in
            if route == "talk" || route == "chat" || route == "home" { showHome = false }
        }
        .sheet(isPresented: $showSettings) {
            NavigationStack {
                SettingsView()
            }
        }
        .onChange(of: services.sessionToOpen) { _, session in
            // Ambient surfaces (notch/island) ask us to show a session.
            if let session {
                showRecorder = false
                selectedSession = session
                services.sessionToOpen = nil
            }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { inbox.refresh() }
        }
        .task { inbox.refresh() }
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
