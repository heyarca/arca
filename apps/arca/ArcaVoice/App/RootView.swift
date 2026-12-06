import SwiftUI
import SwiftData
import ArcaVoiceKit
#if os(iOS)
import Photos
import UIKit
import os
#endif

struct RootView: View {
    #if os(macOS)
    @Environment(\.openWindow) private var openWindow
    #endif
    @State private var services = AppServices.shared
    #if os(iOS)
    @AppStorage("onboarded") private var onboarded = false
    @State private var phoneRelay = PhoneRelay.shared
    @State private var iPhoneChatDraft: String?
    @AppStorage(AccountStore.currentAccountIdKey) private var relayAccount = "default"
    /// Cold launch reopens the tab left last; the first launch is Chat (PhoneLastSpot).
    @State private var selectedTab: ArcaPhoneTab = PhoneLaunch.restoreTab()
    @State private var macLink = PhoneMacLink.shared
    @State private var showWorld = false
    @State private var showSettings = false
    @State private var contextItem: SharedInbox.Item?
    @State private var readingShot = false
    @State private var toasts: [ArcaToast] = []
    #endif
    @Environment(\.modelContext) private var modelContext
    @Environment(\.scenePhase) private var scenePhase

    private var coordinator: RecordingCoordinator { services.coordinator }

    var body: some View {
        #if os(iOS)
        GeometryReader { geometry in
            TabView(selection: $selectedTab) {
                Tab(value: ArcaPhoneTab.chat) {
                    ChatTabView(fallbackDraft: $iPhoneChatDraft, onWorld: { showWorld = true },
                                onSettings: { showSettings = true }).analyticsScreen("채팅")
                        .toolbar(.hidden, for: .tabBar)
                        .padding(.bottom, max(0, 83 - geometry.safeAreaInsets.bottom))
                } label: { Label(L("채팅", "Chat"), image: "TabChat") }
                Tab(value: ArcaPhoneTab.memory) {
                    LibraryTabView().analyticsScreen("라이브러리")
                        .toolbar(.hidden, for: .tabBar)
                        .padding(.bottom, max(0, 83 - geometry.safeAreaInsets.bottom))
                } label: { Label(ArcaPhoneTab.memory.title, image: "TabMemory") }
                Tab(value: ArcaPhoneTab.actions) {
                    TaskListView().analyticsScreen("할 일")
                        .toolbar(.hidden, for: .tabBar)
                        .padding(.bottom, max(0, 83 - geometry.safeAreaInsets.bottom))
                } label: { Label(ArcaPhoneTab.actions.title, image: "TabActions") }
                Tab(value: ArcaPhoneTab.connect) {
                    ProfileTabView(mode: .connect).analyticsScreen("연결")
                        .toolbar(.hidden, for: .tabBar)
                        .padding(.bottom, max(0, 83 - geometry.safeAreaInsets.bottom))
                } label: { Label(ArcaPhoneTab.connect.title, image: "TabConnect") }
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
            .overlayPreferenceValue(ChatComposerBoundsKey.self) { composerBounds in
                ArcaToastStack(toasts: $toasts)
                    .padding(.horizontal, 16)
                    .padding(.bottom, toastBottomPadding(in: geometry, composerBounds: composerBounds))
                    .frame(maxHeight: .infinity, alignment: .bottom)
            }
        }
        .background(ArcaTheme.bg).tint(ArcaTheme.o1)
        .environment(\.isReadingScreenshot, readingShot)
        // World sits under the drawer's nav like on the Mac; its prompts go to the open chat.
        .sheet(isPresented: $showWorld) {
            NavigationStack {
                SkillsView { prompt in
                    showWorld = false
                    selectedTab = .chat
                    iPhoneChatDraft = prompt
                }
                .navigationTitle(L("월드", "World"))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .cancellationAction) { Button(L("닫기", "Close")) { showWorld = false } } }
            }
        }
        // Settings opens from the drawer's profile row (the Mac's bottom-left account row).
        .fullScreenCover(isPresented: $showSettings) {
            ProfileTabView(mode: .settings, onClose: { showSettings = false })
        }
        .task(id: relayAccount) {
            if !SidebarFixtureMode.isActive { await phoneRelay.refresh() }
        }
        .onChange(of: relayAccount) { _, _ in macLink.reset(); macLink.start() }
        .onChange(of: selectedTab) { _, tab in PhoneLastSpot.update { $0.tab = tab.rawValue } }
        // A tapped notification opens that Mac thread in Chat.
        .onChange(of: phoneRelay.destination) { _, route in
            guard let route, let thread = route.thread else { return }
            phoneRelay.destination = nil
            selectedTab = .chat
            macLink.open(macLink.threads.first { $0.id == thread } ?? RelayThread(id: thread, title: route.title ?? L("맥 대화", "Mac chat")))
        }
        // First launch lands on the Mac's main chat; later the Mac thread left open, unless the
        // phone's own chat was. Offline, the last thread shows under the "not connected" banner.
        .task(id: onboarded) {
            guard onboarded, !SidebarFixtureMode.isActive else { return }
            macLink.start()
            let opensMac = PhoneLaunch.opensMac
            await macLink.refresh()
            guard opensMac, macLink.isLinked, !macLink.showsMac, phoneRelay.destination == nil, !phoneRelay.hasPendingRoute else { return }
            macLink.openDefault()
        }
        .fullScreenCover(isPresented: Binding(get: { !SidebarFixtureMode.isActive && !onboarded }, set: { _ in })) {
            OnboardingView { onboarded = true }
        }
        .task {
            #if DEBUG
            if ProcessInfo.processInfo.arguments.contains("-arcaOpenSettings") {
                try? await Task.sleep(for: .seconds(1))
                showSettings = true
            }
            // `-arcaStartTab chat|tasks|library|profile` — Simulator screenshots.
            if let tab = UserDefaults.standard.string(forKey: "arcaStartTab") {
                try? await Task.sleep(for: .seconds(2))
                openPhonePlace(tab)
            }
            #endif
            #if DEBUG && targetEnvironment(simulator)
            if UserDefaults.standard.bool(forKey: "arcaScreenshotOfferPreview") {
                // Offer-only fixture: Read dismisses it without accessing Photos.
                showScreenshotOffer(onRead: {})
            }
            #endif
            guard !SidebarFixtureMode.isActive else { return }
            RecordingActivityController.shared.startCompanion()
            presentPendingContextIfNeeded()
            Task {
                await VitalsEngine.shared.refresh()
                await services.participantPrep.refreshDetectedMeeting()
            }
            await RelaySync.shared.syncNow()
            await AmbientOps.shared.harvest(context: modelContext)
        }
        .task(id: scenePhase) {
            guard !SidebarFixtureMode.isActive else { return }
            guard scenePhase == .active else { if scenePhase == .background { macLink.stop() }; return }
            if onboarded { macLink.start() }
            NoteCenter.shared.scheduleSync()
            await NowCardSync.refresh()
        }
        .onReceive(NotificationCenter.default.publisher(for: .arcaCloudLinked)) { _ in
            if !SidebarFixtureMode.isActive {
                Task { await phoneRelay.refresh(); await macLink.refresh(); await NowCardSync.refresh(reset: true) }
            }
        }
        .onReceive(NotificationCenter.default.publisher(
            for: UIApplication.userDidTakeScreenshotNotification)) { _ in
            guard !SidebarFixtureMode.isActive, coordinator.phase == .idle, !readingShot else { return }
            showScreenshotOffer(onRead: { readLatestScreenshot() })
        }
        .onChange(of: scenePhase) { _, phase in
            guard !SidebarFixtureMode.isActive else { return }
            if phase == .active {
                RecordingActivityController.shared.startCompanion()
                presentPendingContextIfNeeded()
                Task {
                    await VitalsEngine.shared.refresh()
                    await services.participantPrep.refreshDetectedMeeting()
                }
                Task {
                    await RelaySync.shared.syncNow()
                    await AmbientOps.shared.harvest(context: modelContext)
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
            if SyncCenter.shared.handlePairing(url) { return }
            if ItemLinkRouter.shared.open(url) { return }
            services.pendingRoute = url.host ?? url.lastPathComponent
        }
        .onContinueUserActivity(NSUserActivityTypeBrowsingWeb) { activity in
            if let url = activity.webpageURL { _ = ItemLinkRouter.shared.open(url) }
        }
        .itemLinkHost()
        .syncSetupPresenter()
        .onChange(of: services.pendingRoute, initial: true) { _, route in
            guard let route else { return }
            services.pendingRoute = nil
            if SidebarFixtureMode.isActive, ["talk", "record", "stop", "context", "linked"].contains(route) { return }
            switch route {
            case "talk":
                selectedTab = .chat
                services.voiceTurnRequested = true
            case "record":
                selectedTab = .memory
                if coordinator.phase == .idle { services.startRecording() }
            case "stop":
                services.stopRecording()
            case "chat":
                selectedTab = .chat
            case "newnote":
                selectedTab = .memory
                NoteCenter.shared.newNote()
            case "home", "library", "memory", "tasks", "actions", "profile", "settings", "insights", "connect", "world":
                openPhonePlace(route)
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
        Group {
            if SidebarFixtureMode.isActive { CompanionHomeView() }
            else { MacOnboardingGate { CompanionHomeView() } }
        }
            .onReceive(NotificationCenter.default.publisher(for: .arcaOpenChatWindow)) { _ in
                openWindow(id: "arca-chat")
                NSApp.activate(ignoringOtherApps: true)
            }
            // arca://record|stop (arca-test:// on the test app) — lets
            // Shortcuts/Raycast and the ARCA Test verification harness drive
            // the core loop without touching the UI.
            .syncSetupPresenter()
            .onContinueUserActivity(NSUserActivityTypeBrowsingWeb) { activity in
                if let url = activity.webpageURL { _ = ItemLinkRouter.shared.open(url) }
            }
            .itemLinkHost()
            .onOpenURL { url in
                if SyncCenter.shared.handlePairing(url) { return }
                if ItemLinkRouter.shared.open(url) { return }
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
    // MARK: - Screenshot flow

    /// The four tabs, World (from the drawer) and Settings (from the profile row).
    private func openPhonePlace(_ route: String) {
        switch PhoneRoute.resolve(route) {
        case .tab(let tab):
            selectedTab = ArcaPhoneTab(rawValue: tab.rawValue) ?? .chat
        case .world:
            selectedTab = .chat
            showWorld = true
        case .settings:
            showSettings = true
        }
    }

    private func toastBottomPadding(in geometry: GeometryProxy,
                                    composerBounds: Anchor<CGRect>?) -> CGFloat {
        if selectedTab == .chat, let composerBounds {
            return max(0, geometry.size.height - geometry[composerBounds].minY) + 12
        }
        return max(0, 83 - geometry.safeAreaInsets.bottom) + 12
    }

    private func showScreenshotOffer(onRead: @escaping () -> Void) {
        let offer = ArcaToast(text: L("방금 찍은 스크린샷을 읽을까요?", "Read the screenshot you just took?"),
                             actionTitle: L("읽기", "Read"), action: onRead)
        toasts.append(offer)
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(12))
            toasts.removeAll { $0.id == offer.id }
        }
    }

    /// Grabs the newest screenshot from Photos and runs the vision pipeline —
    /// same magic as the Mac notch, one tap instead of zero.
    private func readLatestScreenshot() {
        readingShot = true
        RecordingActivityController.shared.note(
            L("스크린샷을 읽는 중이에요", "Reading your screenshot"), for: 45)
        Task { @MainActor in
            defer { readingShot = false }
            let status = await PHPhotoLibrary.requestAuthorization(for: .readWrite)
            guard status == .authorized || status == .limited else {
                showShotResult(L("설정에서 사진 접근을 허용하면 스크린샷을 읽을 수 있어요.",
                                 "Allow Photos access in Settings to read screenshots."),
                               failed: true)
                return
            }
            guard let key = ArcaCloud.anthropicKey, !key.isEmpty else {
                showShotResult(L("설정에서 Anthropic 키를 넣으면 스크린샷을 읽을 수 있어요.",
                                 "Add your Anthropic key in Settings to read screenshots."),
                               failed: true)
                return
            }
            let options = PHFetchOptions()
            options.sortDescriptors = [NSSortDescriptor(key: "creationDate", ascending: false)]
            options.fetchLimit = 1
            options.predicate = NSPredicate(
                format: "(mediaSubtype & %d) != 0",
                PHAssetMediaSubtype.photoScreenshot.rawValue)
            guard let asset = PHAsset.fetchAssets(with: .image, options: options).firstObject else {
                showShotResult(L("사진에서 스크린샷을 찾지 못했어요.",
                                 "Couldn't find a screenshot in Photos."),
                               failed: true)
                return
            }
            let image = await Self.loadFullQualityImage(for: asset)
            guard let jpeg = image?.jpegData(compressionQuality: 0.7) else {
                showShotResult(L("스크린샷을 불러오지 못했어요. iCloud 연결을 확인해 주세요.",
                                 "Couldn't load the screenshot. Check your iCloud connection."),
                               failed: true)
                return
            }
            do {
                let plan = try await ClaudeVisionPlanner(apiKey: key)
                    .plan(imageData: jpeg, mediaType: "image/jpeg")
                let record = RecordingSession(title: "📸 \(plan.title)", source: .screenshot)
                record.state = .ready
                let note = SessionNote()
                note.summaryMarkdown = plan.insightMarkdown
                note.actionItemsJSON = try? JSONEncoder().encode(plan.actionItems)
                record.note = note
                modelContext.insert(record)
                try? modelContext.save()
                showShotResult(plan.offerLine, failed: false)
            } catch {
                showShotResult(String(UserFacingError.message(for: error).prefix(140)), failed: true)
            }
        }
    }

    private func showShotResult(_ text: String, failed: Bool) {
        UINotificationFeedbackGenerator().notificationOccurred(failed ? .warning : .success)
        toasts.append(ArcaToast(text: text, failed: failed))
        RecordingActivityController.shared.note(
            failed ? L("스크린샷을 읽지 못했어요", "Couldn't read that screenshot") : text, for: 15)
    }

    /// Fetches the full-quality image, resuming exactly once no matter what
    /// Photos delivers — degraded frame, iCloud error, cancellation, or
    /// nothing at all (a 20s timeout backstops the continuation).
    private static func loadFullQualityImage(for asset: PHAsset) async -> UIImage? {
        await withCheckedContinuation { continuation in
            let resumed = OSAllocatedUnfairLock(initialState: false)
            @Sendable func finish(_ image: UIImage?) {
                let first = resumed.withLock { done -> Bool in
                    if done { return false }
                    done = true
                    return true
                }
                if first { continuation.resume(returning: image) }
            }
            let req = PHImageRequestOptions()
            req.deliveryMode = .highQualityFormat
            req.isNetworkAccessAllowed = true
            PHImageManager.default().requestImage(
                for: asset, targetSize: CGSize(width: 1600, height: 1600),
                contentMode: .aspectFit, options: req
            ) { image, info in
                let degraded = (info?[PHImageResultIsDegradedKey] as? Bool) ?? false
                let failed = info?[PHImageErrorKey] != nil
                    || ((info?[PHImageCancelledKey] as? Bool) ?? false)
                if failed {
                    finish(nil)
                } else if !degraded {
                    finish(image)
                }
            }
            Task {
                try? await Task.sleep(for: .seconds(20))
                finish(nil)
            }
        }
    }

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

#if os(iOS)
struct ChatComposerBoundsKey: PreferenceKey {
    static var defaultValue: Anchor<CGRect>? { nil }

    static func reduce(value: inout Anchor<CGRect>?, nextValue: () -> Anchor<CGRect>?) {
        value = nextValue() ?? value
    }
}

private struct ReadingScreenshotKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var isReadingScreenshot: Bool {
        get { self[ReadingScreenshotKey.self] }
        set { self[ReadingScreenshotKey.self] = newValue }
    }
}
#endif

#Preview {
    RootView()
        .modelContainer(for: RecordingSession.self, inMemory: true)
}
