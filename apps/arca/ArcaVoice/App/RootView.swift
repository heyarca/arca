import SwiftUI
import SwiftData
import ArcaVoiceKit

struct RootView: View {
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    #endif
    @State private var services = AppServices.shared
    #if os(iOS)
    @AppStorage("onboarded") private var onboarded = false
    @State private var selectedTab: ArcaPhoneTab = .chat
    @State private var contextItem: SharedInbox.Item?
    #endif
    @Environment(\.modelContext) private var modelContext
    @Environment(\.scenePhase) private var scenePhase

    private var coordinator: RecordingCoordinator { services.coordinator }

    var body: some View {
        #if os(iOS)
        GeometryReader { geometry in
            TabView(selection: $selectedTab) {
                Tab(value: ArcaPhoneTab.chat) {
                    ChatTabView().analyticsScreen("채팅")
                        .toolbar(.hidden, for: .tabBar)
                        .safeAreaInset(edge: .bottom, spacing: 0) {
                            Color.clear.frame(height: max(0, 83 - geometry.safeAreaInsets.bottom))
                        }
                } label: { Label(L("채팅", "Chat"), image: "TabChat") }
                Tab(value: ArcaPhoneTab.library) {
                    LibraryTabView().analyticsScreen("라이브러리")
                        .toolbar(.hidden, for: .tabBar)
                        .safeAreaInset(edge: .bottom, spacing: 0) {
                            Color.clear.frame(height: max(0, 83 - geometry.safeAreaInsets.bottom))
                        }
                } label: { Label(L("라이브러리", "Library"), image: "TabLibrary") }
                Tab(value: ArcaPhoneTab.actions) {
                    TaskListView().analyticsScreen("할 일")
                        .toolbar(.hidden, for: .tabBar)
                        .safeAreaInset(edge: .bottom, spacing: 0) {
                            Color.clear.frame(height: max(0, 83 - geometry.safeAreaInsets.bottom))
                        }
                } label: { Label(L("액션", "Actions"), image: "TabTasks") }
                Tab(value: ArcaPhoneTab.profile) {
                    ProfileTabView().analyticsScreen("프로필")
                        .toolbar(.hidden, for: .tabBar)
                        .safeAreaInset(edge: .bottom, spacing: 0) {
                            Color.clear.frame(height: max(0, 83 - geometry.safeAreaInsets.bottom))
                        }
                } label: { Label(L("프로필", "Profile"), image: "TabProfile") }
            }
            .overlay(alignment: .bottom) {
                GeometryReader { _ in
                    ArcaFloatingTabBar(selection: $selectedTab)
                        .padding(.horizontal, 21).padding(.bottom, 21)
                        .frame(maxWidth: .infinity)
                        .background(ArcaTheme.bg)
                        .frame(maxHeight: .infinity, alignment: .bottom)
                }
                .ignoresSafeArea(.all, edges: .bottom)
            }
        }
        .background(ArcaTheme.bg).tint(ArcaTheme.o1)
        .fullScreenCover(isPresented: Binding(get: { !onboarded }, set: { _ in })) {
            OnboardingView { onboarded = true }
        }
        .task {
            #if DEBUG
            // `-arcaStartTab chat|tasks|library|profile` — Simulator screenshots.
            if let tab = UserDefaults.standard.string(forKey: "arcaStartTab") {
                try? await Task.sleep(for: .seconds(2))
                selectedTab = ["chat": .chat, "tasks": .actions, "actions": .actions,
                               "profile": .profile, "library": .library, "home": .chat][tab] ?? .chat
            }
            #endif
            RecordingActivityController.shared.startCompanion()
            presentPendingContextIfNeeded()
            await RelaySync.shared.syncNow()
            await AmbientOps.shared.harvest(context: modelContext)
            await VitalsEngine.shared.refresh()
            await services.participantPrep.refreshDetectedMeeting()
        }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active {
                RecordingActivityController.shared.startCompanion()
                presentPendingContextIfNeeded()
                Task {
                    await RelaySync.shared.syncNow()
                    await AmbientOps.shared.harvest(context: modelContext)
                    await VitalsEngine.shared.refresh()
                    await services.participantPrep.refreshDetectedMeeting()
                }
            }
            #if os(iOS)
            if phase == .background {
                BackgroundRefresh.flushOnBackground()
                BackgroundRefresh.schedule()
            }
            #endif
        }
        // Shared capture → straight into the context flow, kip!-style.
        .sheet(item: $contextItem) { item in
            ContextView(item: item) { chatItem in
                contextItem = nil
                // Hand the whole thread to the chat tab — image, analysis,
                // results — so "Open full chat" continues, not restarts.
                var payload: [String: Any] = [
                    "conversationId": "share-\(chatItem.id.uuidString)",
                ]
                if let text = chatItem.text { payload["text"] = text }
                if chatItem.kind == .image, let url = SharedInbox.imageURL(for: chatItem),
                   let data = try? Data(contentsOf: url) {
                    payload["imageData"] = data
                }
                SharedInbox.remove(chatItem)
                selectedTab = .chat
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(350))
                    NotificationCenter.default.post(name: .arcaChatWithShare, object: nil,
                                                    userInfo: payload)
                }
            } onDone: {
                if let item = contextItem { SharedInbox.remove(item) }
                contextItem = nil
            }
        }
        .onOpenURL { url in
            services.pendingRoute = url.host ?? url.lastPathComponent
        }
        .onChange(of: services.pendingRoute) { _, route in
            guard let route else { return }
            services.pendingRoute = nil
            switch route {
            case "talk":
                selectedTab = .chat
                services.voiceTurnRequested = true
            case "record":
                selectedTab = .library
                if coordinator.phase == .idle { services.startRecording() }
            case "stop":
                services.stopRecording()
            case "chat", "home":
                selectedTab = .chat
            case "context":
                // The share extension just deep-linked us open — present the
                // shared item's action sheet immediately.
                presentPendingContextIfNeeded()
            case "linked":
                // Web onboarding finished and sent us back. Re-ask the backend
                // who this device belongs to now, so 설정 shows 연결됨 without
                // the user having to go looking for it.
                NotificationCenter.default.post(name: .arcaCloudLinked, object: nil)
            default:
                break
            }
        }
        #else
        MacOnboardingGate { CompanionHomeView() }
            .onReceive(NotificationCenter.default.publisher(for: .arcaOpenChatWindow)) { _ in
                openWindow(id: "arca-chat")
                NSApp.activate(ignoringOtherApps: true)
            }
            // arca://record|stop (arca-test:// on the test app) — lets
            // Shortcuts/Raycast and the ARCA Test verification harness drive
            // the core loop without touching the UI.
            .onOpenURL { url in
                switch url.host ?? url.lastPathComponent {
                case "record":
                    if coordinator.phase == .idle { services.startRecording() }
                case "stop":
                    services.stopRecording()
                case "linked":
                    // Web onboarding finished and sent us back — see the iOS
                    // branch above.
                    NotificationCenter.default.post(name: .arcaCloudLinked, object: nil)
                case "browse":
                    // arca://browse?task=... — open ARCA's browser and, with a
                    // task, hand it to the browser agent (Shortcuts/Raycast/harness).
                    BrowserAgentWindow.present()
                    let task = URLComponents(url: url, resolvingAgainstBaseURL: false)?
                        .queryItems?.first { $0.name == "task" }?.value ?? ""
                    if !task.isEmpty {
                        Task { for await _ in BrowserAgent.shared.run(task: task) {} }
                    }
                default:
                    break
                }
            }
        #endif
    }

    #if os(iOS)
    /// The share extension raises a flag in the App Group; the next activation
    /// jumps straight into the context flow for the newest shared item.
    private func presentPendingContextIfNeeded() {
        let group = UserDefaults(suiteName: SharedInbox.appGroupID)
        guard group?.bool(forKey: "pendingContext") == true,
              let latest = SharedInbox.pending().last else { return }
        group?.set(false, forKey: "pendingContext")
        contextItem = latest
    }
    #endif

}

#Preview {
    RootView()
        .modelContainer(for: RecordingSession.self, inMemory: true)
}
