#if os(iOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

struct LibraryTabView: View {
    @State private var services = AppServices.shared
    @State private var selectedSession: RecordingSession?
    @State private var showSettings = false
    @State private var showRecorder = false
    @State private var inbox = SharedInboxProcessor()
    @Environment(\.modelContext) private var modelContext
    @Environment(\.scenePhase) private var scenePhase

    private var coordinator: RecordingCoordinator { services.coordinator }

    var body: some View {
        NavigationStack {
            HomeView(selection: $selectedSession)
                .safeAreaInset(edge: .top, spacing: 0) {
                    ArcaFloatingHeader {
                        Menu {
                            Button(L("설정", "Settings"), systemImage: "gearshape") { showSettings = true }
                        } label: {
                            Image(systemName: "ellipsis")
                                .frame(width: 43, height: 43)
                                .arcaGlass(radius: 22)
                        }
                        .foregroundStyle(ArcaTheme.ink)
                        .accessibilityLabel(L("더 보기", "More"))
                    } center: {
                        ArcaHeaderTitlePill(title: L("라이브러리", "Library"))
                    } trailing: {
                        ArcaHeaderRoundButton(symbol: "mic", label: L("새 녹음", "New Recording")) {
                            selectedSession = nil
                            showRecorder = true
                        }
                        .keyboardShortcut("n", modifiers: .command)
                    }
                    .padding(.horizontal, 16).padding(.bottom, 4)
                    .background(ArcaTheme.bg)
                }
                .toolbar(.hidden, for: .navigationBar)
                .navigationDestination(isPresented: $showRecorder) {
                    RecordView { saved in
                        showRecorder = false
                        selectedSession = saved
                    }
                }
                .navigationDestination(item: $selectedSession) { session in
                    SessionDetailView(session: session)
                }
        }
        .environment(coordinator)
        #if DEBUG
        .task {
            if UserDefaults.standard.string(forKey: "arcaLibraryPreview") == "notes" {
                selectedSession = LibraryCraftPreviews.seed(in: modelContext)
            }
        }
        #endif
        .onChange(of: coordinator.phase, initial: true) { _, phase in
            if phase != .idle {
                selectedSession = nil
                showRecorder = true
            }
        }
        .sheet(isPresented: $showSettings) {
            NavigationStack {
                SettingsView().arcaLegacyDark()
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
