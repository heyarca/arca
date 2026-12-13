#if os(iOS)
import UserNotifications
#endif
import SwiftUI
import SwiftData
import ArcaVoiceKit
#if os(iOS)
import UIKit
#endif

@main
struct ArcaVoiceApp: App {
    // The database stays tied to this account until relaunch, even after a
    // different account is selected in Settings.
    nonisolated static let activeAccountId = AccountStore.currentAccountId()
    let container: ModelContainer
    #if os(iOS)
    @State private var ringInvocation: RingProfile.Invocation?
    #endif
    @State private var language = ArcaLanguage.shared
    #if os(macOS)
    @AppStorage(MacAppearance.defaultsKey) private var appearance: MacAppearance = .system
    #endif
    #if os(iOS)
    @UIApplicationDelegateAdaptor(ArcaAppDelegate.self) private var appDelegate
    #endif

    init() {
        #if DEBUG && os(macOS)
        // `-arcaRenderPickleDocs <dir>`: render the chat-task previews to PNG and quit.
        let args = ProcessInfo.processInfo.arguments
        if let flag = args.firstIndex(of: "-arcaRenderPickleDocs"), args.indices.contains(flag + 1) {
            MainActor.assumeIsolated { ChatTaskPreviews.render(to: URL(fileURLWithPath: args[flag + 1])) }
            exit(0)
        }
        // `-arcaRenderSyncSetup <dir>`: the GitHub sync setup against the mock, then quit.
        if let flag = args.firstIndex(of: "-arcaRenderSyncSetup"), args.indices.contains(flag + 1) {
            MainActor.assumeIsolated { MacSyncPreviews.render(to: URL(fileURLWithPath: args[flag + 1])) }
            exit(0)
        }
        // `-arcaRenderSpeakers <fixture.json> <dir>`: meeting speaker before/after, then quit.
        if let flag = args.firstIndex(of: "-arcaRenderSpeakers"), args.indices.contains(flag + 2) {
            MainActor.assumeIsolated {
                MacSpeakerPreviews.render(fixture: URL(fileURLWithPath: args[flag + 1]),
                                          to: URL(fileURLWithPath: args[flag + 2]))
            }
            exit(0)
        }
        // `-arcaRenderChatSidebar <dir>`: the Mac chat column with projects, then quit.
        if let flag = args.firstIndex(of: "-arcaRenderChatSidebar"), args.indices.contains(flag + 1) {
            URLProtocol.registerClass(SidebarFixtureURLProtocol.self)
            MainActor.assumeIsolated { MacChatSidebarPreviews.render(to: URL(fileURLWithPath: args[flag + 1])) }
            exit(0)
        }
        #endif
        #if DEBUG
        if SidebarFixtureMode.isActive {
            URLProtocol.registerClass(SidebarFixtureURLProtocol.self)
            container = try! Self.makeFixtureContainer()
            MainActor.assumeIsolated {
                #if os(iOS) && targetEnvironment(simulator)
                if UserDefaults.standard.string(forKey: "arcaLibraryWarningFixture") == "engine" {
                    UserDefaults.standard.removeObject(forKey: EngineFactory.engineDefaultsKey)
                }
                if SidebarFixtureURLProtocol.assertNoRequests {
                    // Exercise the disk-backed save path with a fake invite
                    // supplied by XCTest, without using the live sidecar.
                    precondition(ArcaCloud.inviteToken != nil, "Missing sidebar test credential")
                    let scratch = FileManager.default.temporaryDirectory
                        .appendingPathComponent("arca-sidebar-fixture-\(UUID())", isDirectory: true)
                    ChatProjectsStore.override = ChatProjectsStore(
                        fileURL: scratch.appendingPathComponent("chat-projects.json"), deviceId: "fixture")
                    return
                }
                #endif
                ChatProjectsStore.override = ChatProjectsStore(persists: false)
            }
            return
        }
        #endif
        do {
            container = try Self.makeContainer()
        } catch {
            NSLog("[ArcaVoice] persistent store failed, falling back to in-memory store: %@", "\(error)")
            AppServices.shared.startupNotice = L("저장된 데이터를 열지 못해서 임시 공간으로 실행했어요. 앱을 다시 켜주세요.", "Couldn't open your saved data, so Arca is using temporary storage. Restart the app.")
            do {
                let schema = Schema([
                    RecordingSession.self,
                    AudioAsset.self,
                    StoredSegment.self,
                    SpeakerRecord.self,
                    SessionNote.self,
                    TodoTask.self,
                    TaskStep.self,
                    ChatLogEntry.self,
                    MemoryFact.self,
                    ReplyProposal.self,
                    ActionProposal.self,
                ])
                container = try ModelContainer(
                    for: schema,
                    configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true)
                )
            } catch {
                preconditionFailure("SwiftData in-memory fallback failed: \(error)")
            }
        }

        // Personal build: keys ship in the bundle so every device just works.
        ArcaConfig.importBundledKeysIfNeeded()
        // Subscribe before anything else can crash. Diagnostics from the
        // previous run arrive shortly after this — MetricKit never reports at
        // crash time, only on a later launch.
        CrashDiagnosticsReporter.start()
        CaptureTrace.sink = { DebugTrace.log("capture: \($0)") }
        #if os(macOS)
        appearance.apply()
        // The ~/.arca staging file still wins on the Mac (rotate keys there).
        ArcaConfig.importVoiceKeysIntoKeychainIfNeeded()
        #endif
        #if os(iOS)
        PhoneWatchSync.shared.configure(container: container)
        BackgroundRefresh.register()
        #endif
        AppServices.shared.configure(container: container)
    }

    @ViewBuilder
    private var root: some View {
        #if os(iOS)
        // A sheet, not a root swap: the user's screen (and anything running in
        // it) stays mounted underneath while Min's card is shown.
        RootView()
            .sheet(item: $ringInvocation) { invocation in
                NavigationStack {
                    RingCardView(code: invocation.code)
                        .toolbar {
                            ToolbarItem(placement: .confirmationAction) {
                                Button(L("닫기", "Close")) { ringInvocation = nil }
                            }
                        }
                }
            }
            .onContinueUserActivity(NSUserActivityTypeBrowsingWeb) { activity in
                guard let url = activity.webpageURL else { return }
                if let invocation = RingProfile.min.invocation(url) {
                    ringInvocation = invocation
                } else {
                    _ = ItemLinkRouter.shared.open(url)
                }
            }
        #else
        RootView().onChange(of: appearance) { _, value in value.apply() }
        #endif
    }

    var body: some Scene {
        WindowGroup {
            root
                // Copy is resolved at render time, so switching language has to
                // rebuild the tree. Keyed on a counter that only changes when the
                // user actually picks a different language — never on launch.
                .id(language.generation)
                .tint(ArcaTheme.emberDeep)
                // Relative times, dates and pickers follow ARCA's language, not
                // the phone's — a Korean ARCA on an English iPhone said "13 sec".
                .environment(\.locale, Locale(identifier: ArcaLanguage.isKorean ? "ko_KR" : "en_US"))
        }
        .modelContainer(container)
        #if os(macOS)
        .windowStyle(.hiddenTitleBar)
        .windowToolbarStyle(.unified(showsTitle: false))
        .defaultSize(width: 1440, height: 900)
        .commands { MacShellCommands() }
        #endif

        #if os(macOS)
        // The chat in its own window — opened from the floating ARCA.
        Window(L("Arca 채팅", "Arca Chat"), id: "arca-chat") {
            ChatWindowView()
                .id(language.generation)
        }
        .modelContainer(container)
        .windowStyle(.hiddenTitleBar)
        .windowToolbarStyle(.unified(showsTitle: false))
        .defaultSize(width: 520, height: 680)
        .keyboardShortcut("j", modifiers: [.command, .shift])
        #endif
    }

    #if DEBUG
    private static func makeFixtureContainer() throws -> ModelContainer {
        let schema = Schema([
            RecordingSession.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self, SessionNote.self,
            TodoTask.self, TaskStep.self, ChatLogEntry.self, MemoryFact.self, ReplyProposal.self, ActionProposal.self,
        ])
        let container = try ModelContainer(for: schema, configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
        if SyncFixture.scenario != nil {
            MainActor.assumeIsolated { SyncFixture.seedLibrary(in: container.mainContext) }
        }
        #if os(iOS) && targetEnvironment(simulator)
        if ProcessInfo.processInfo.arguments.contains("-arcaFixtureLargeLibrary") {
            try MainActor.assumeIsolated {
                for index in 0..<2_000 {
                    let record = RecordingSession(title: "Fixture recording #\(index)#", source: .imported,
                                                  createdAt: Date(timeIntervalSince1970: Double(index)))
                    record.state = .ready
                    container.mainContext.insert(record)
                }
                try container.mainContext.save()
            }
        }
        // `-arcaFixtureShareMeeting [-arcaFixtureShareSent]`: a finished meeting
        // with attendees, opened at its "승인하고 보내기" card. Nothing is sent.
        if ProcessInfo.processInfo.arguments.contains("-arcaFixtureShareMeeting") {
            try MainActor.assumeIsolated {
                AccountDefaults.set("me@thezonebio.com", for: "summaryEmailRecipient")
                let record = RecordingSession(title: "주간 제품 회의", source: .voiceMemo,
                                              directoryName: "fixture-share-meeting")
                record.state = .ready
                record.duration = 1_860
                record.participants = [MeetingParticipant(name: "김지민", email: "jimin@example.com"),
                                       MeetingParticipant(name: "이도윤", email: "doyun@example.com")]
                record.segments = [StoredSegment(text: "이번 주 안에 베타 피드백을 정리해서 공유할게요.", start: 0, end: 4,
                                                 channel: .microphone, isFinal: true)]
                let note = SessionNote()
                note.summaryMarkdown = "베타 피드백을 정리하고 다음 주 화요일까지 온보딩 개선안을 확정하기로 했어요.\n- 회의록 자동 발송은 승인 후에만 나가요\n- 탭바는 네 개로 돌아가요"
                note.actionItemsJSON = try JSONEncoder().encode([
                    MeetingNotes.ActionItem(text: "베타 피드백 정리해서 공유", assigneeName: "김지민"),
                    MeetingNotes.ActionItem(text: "온보딩 개선안 초안", assigneeName: "이도윤"),
                ])
                if ProcessInfo.processInfo.arguments.contains("-arcaFixtureShareSent") {
                    note.sharedAt = .now
                    note.sharedTo = "me@thezonebio.com, jimin@example.com, doyun@example.com"
                    note.sharedSlackChannel = "#product"
                }
                record.note = note
                container.mainContext.insert(record)
                try container.mainContext.save()
                Task { @MainActor in
                    try? await Task.sleep(for: .seconds(3))
                    AppServices.shared.sessionToOpen = record
                }
            }
        }
        if ProcessInfo.processInfo.arguments.contains("-arcaFixtureSyncedRecording") {
            try MainActor.assumeIsolated {
                let source = RecordingSession(title: "Fictional synced audio meeting", source: .macMeeting)
                source.state = .ready
                source.duration = 60
                source.segments = [StoredSegment(text: "A fictional meeting transcript.", start: 0, end: 3,
                                                 channel: .microphone, isFinal: true)]
                source.audioAssets = [AudioAsset(channel: .microphone,
                    relativePath: "\(source.directoryName)/synthetic.caf", duration: source.duration)]
                let outgoing = SessionWire.forFinishedSession(source)!
                let incoming = try JSONDecoder().decode(SessionWire.self, from: JSONEncoder().encode(outgoing))
                let received = RecordingSession(title: "", source: .voiceMemo, directoryName: incoming.uid)
                container.mainContext.insert(received)
                incoming.apply(to: received, context: container.mainContext)
                try container.mainContext.save()
            }
        }
        if ProcessInfo.processInfo.arguments.contains("-arcaFixtureZeroByteRecording") {
            try MainActor.assumeIsolated {
                let recording = RecordingSession(title: "Fictional incomplete audio meeting", source: .macMeeting)
                recording.state = .ready
                recording.duration = 60
                recording.segments = [StoredSegment(text: "A fictional meeting transcript.", start: 0, end: 3,
                                                    channel: .microphone, isFinal: true)]
                let filename = "empty-fixture.caf"
                let directory = SessionPaths.directory(for: recording.directoryName)
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                try Data().write(to: directory.appendingPathComponent(filename))
                recording.audioAssets = [AudioAsset(channel: .microphone,
                    relativePath: "\(recording.directoryName)/\(filename)", duration: recording.duration)]
                container.mainContext.insert(recording)
                try container.mainContext.save()
            }
        }
        if ProcessInfo.processInfo.arguments.contains("-arcaFixtureReplyNotice") {
            try MainActor.assumeIsolated {
                let reply = ReplyProposal(source: "gmail", channel: "juniper@example.invalid", author: "Juniper",
                    original: "Fictional follow-up", draft: "This fixture never sends a message.")
                reply.subject = "Fictional follow-up"
                container.mainContext.insert(reply)
                try container.mainContext.save()
            }
        }
        #endif
        return container
    }
    #endif

    private static func makeContainer() throws -> ModelContainer {
        let accountId = activeAccountId
        if AccountStore.isDefault(accountId) {
            #if ARCA_TEST_BUILD || ARCA_BETA
            // 테스트/베타 앱은 본편의 default.store를 절대 공유하지 않는다 —
            // 자기만의 스토어 파일에 격리.
            let schema = Schema([
                RecordingSession.self,
                AudioAsset.self,
                StoredSegment.self,
                SpeakerRecord.self,
                SessionNote.self,
                TodoTask.self,
                TaskStep.self,
                ChatLogEntry.self,
                MemoryFact.self,
                ReplyProposal.self,
                    ActionProposal.self,
            ])
            let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            let url = base
                .appendingPathComponent(ArcaEdition.dataFolderName, isDirectory: true)
                .appendingPathComponent(ArcaEdition.isBeta ? "arca-beta.store" : "arca-test.store")
            try FileManager.default.createDirectory(
                at: url.deletingLastPathComponent(),
                withIntermediateDirectories: true
            )
            return try ModelContainer(
                for: schema,
                configurations: ModelConfiguration(schema: schema, url: url)
            )
            #else
            return try ModelContainer(for:
                RecordingSession.self,
                AudioAsset.self,
                StoredSegment.self,
                SpeakerRecord.self,
                SessionNote.self,
                TodoTask.self,
                TaskStep.self,
                ChatLogEntry.self,
                MemoryFact.self,
                ReplyProposal.self,
                ActionProposal.self
            )
            #endif
        }

        let schema = Schema([
            RecordingSession.self,
            AudioAsset.self,
            StoredSegment.self,
            SpeakerRecord.self,
            SessionNote.self,
            TodoTask.self,
            TaskStep.self,
            ChatLogEntry.self,
            MemoryFact.self,
            ReplyProposal.self,
                    ActionProposal.self,
        ])
        let url = accountStoreURL(accountId: accountId)
        try FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(),
            withIntermediateDirectories: true
        )
        return try ModelContainer(
            for: schema,
            configurations: ModelConfiguration(schema: schema, url: url)
        )
    }

    private static func accountStoreURL(accountId: String) -> URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return base
            .appendingPathComponent("ArcaVoice", isDirectory: true)
            .appendingPathComponent("accounts", isDirectory: true)
            .appendingPathComponent(accountId, isDirectory: true)
            .appendingPathComponent("arca.store")
    }
}

/// The sidebar render/simulator path is an in-memory launch, not a setting
/// that can change a production build's behavior.
enum SidebarFixtureMode {
    static let isActive: Bool = {
        #if DEBUG && os(macOS)
        let flags = ["-arcaRenderChatSidebar", "-arcaSidebarFixture", "-arcaSidebarSuggest", "-arcaSyncFixture", "-arcaRenderSyncSetup"]
        #elseif DEBUG && targetEnvironment(simulator)
        let flags = ["-arcaUITestFixture", "-arcaSidebarFixture", "-arcaSidebarSuggest", "-arcaSyncFixture"]
        #else
        let flags: [String] = []
        #endif
        return ProcessInfo.processInfo.arguments.contains { flags.contains($0) }
    }()
}

#if DEBUG
/// Fail closed for shared URLSession calls if a preview view accidentally
/// reaches a live HTTP client. Background services are not configured at all.
private final class SidebarFixtureURLProtocol: URLProtocol {
    static let assertNoRequests = ProcessInfo.processInfo.arguments.contains("-arcaAssertNoSidebarHTTP")

    override class func canInit(with request: URLRequest) -> Bool {
        request.url?.scheme == "http" || request.url?.scheme == "https"
    }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        precondition(!Self.assertNoRequests, "The isolated sidebar exchange attempted an HTTP request")
        client?.urlProtocol(self, didFailWithError: URLError(.notConnectedToInternet))
    }
    override func stopLoading() {}
}
#endif

#if os(iOS)
/// Exists for exactly one reason SwiftUI cannot express: a background
/// `URLSession` reports completions it finished while the app was suspended (or
/// after iOS relaunched the app to deliver them) through a UIApplicationDelegate
/// callback. Without this, transcription uploads that finished in the background
/// would never be acknowledged and iOS would stop granting the app background
/// time for them.
final class ArcaAppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        return true
    }

    /// Home Screen quick actions arrive through the scene, cold launch or not.
    func application(_ application: UIApplication, configurationForConnecting session: UISceneSession,
                     options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        if let item = options.shortcutItem { QuickActionSceneDelegate.route(item) }
        let config = UISceneConfiguration(name: nil, sessionRole: session.role)
        config.delegateClass = QuickActionSceneDelegate.self
        return config
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        PhoneRelay.shared.receivedToken(deviceToken)
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                             withCompletionHandler completion: @escaping () -> Void) {
        let info = response.notification.request.content.userInfo
        if let host = info["host"] as? String, let thread = info["thread"] as? String, let account = info["account"] as? String {
            Task { @MainActor in PhoneRelay.shared.tapped(host: host, thread: thread, account: account) }
        } else if let uid = info["sessionUID"] as? String {
            // "회의록이 준비됐어요" → that meeting, where the approve card is.
            Task { @MainActor in
                if let url = ItemLinkRouter.link(.note, uid) { _ = ItemLinkRouter.shared.open(url) }
            }
        }
        completion()
    }

    func application(_ application: UIApplication,
                     handleEventsForBackgroundURLSession identifier: String,
                     completionHandler: @escaping () -> Void) {
        guard !SidebarFixtureMode.isActive, identifier == BackgroundUploader.sessionIdentifier else {
            completionHandler()
            return
        }
        // Recreating the session with the same identifier is what lets iOS hand
        // its finished tasks over.
        BackgroundUploader.prepareForBackgroundLaunch()
        // UIKit hands this over as a plain closure; the uploader calls it back on
        // the main queue, which is where UIKit requires it.
        nonisolated(unsafe) let completion = completionHandler
        BackgroundUploader.shared.setLaunchCompletionHandler { completion() }
        // A launch triggered this way is the natural moment to finish anything
        // that was interrupted: the pass whose upload just landed is stranded in
        // `.processing`, and the audio is still on disk.
        Task { @MainActor in
            AppServices.shared.recoverOrphanedRecordings()
            AppServices.shared.retryFailedFinalPasses()
        }
    }
}
#endif

#if os(iOS)
final class QuickActionSceneDelegate: NSObject, UIWindowSceneDelegate {
    static func route(_ item: UIApplicationShortcutItem) {
        guard item.type == "com.thezone.arca.newnote" else { return }
        MainActor.assumeIsolated { AppServices.shared.pendingRoute = "newnote" }
    }

    func windowScene(_ windowScene: UIWindowScene, performActionFor shortcutItem: UIApplicationShortcutItem,
                     completionHandler: @escaping (Bool) -> Void) {
        Self.route(shortcutItem)
        completionHandler(shortcutItem.type == "com.thezone.arca.newnote")
    }
}
#endif

#if os(macOS)
enum MacAppearance: String, CaseIterable, Identifiable {
    case system, light, dark
    static let defaultsKey = "macAppearance"
    var id: String { rawValue }

    var title: String {
        switch self {
        case .system: L("시스템", "System")
        case .light: L("라이트", "Light")
        case .dark: L("다크", "Dark")
        }
    }

    @MainActor
    func apply() {
        switch self {
        case .system: NSApplication.shared.appearance = nil
        case .light: NSApplication.shared.appearance = NSAppearance(named: .aqua)
        case .dark: NSApplication.shared.appearance = NSAppearance(named: .darkAqua)
        }
    }
}
#endif

#if os(macOS)
enum MacShellCommand { case record, newChat, settings, refreshInbox, pasteMessage, inspector }

private struct MacShellCommandKey: FocusedValueKey {
    typealias Value = (MacShellCommand) -> Void
}

private struct MacInspectorEnabledKey: FocusedValueKey {
    typealias Value = Bool
}

extension FocusedValues {
    var macInspectorEnabled: Bool? {
        get { self[MacInspectorEnabledKey.self] }
        set { self[MacInspectorEnabledKey.self] = newValue }
    }

    var macShellCommand: ((MacShellCommand) -> Void)? {
        get { self[MacShellCommandKey.self] }
        set { self[MacShellCommandKey.self] = newValue }
    }
}

@MainActor
struct MacShellCommands: Commands {
    @State private var handoff = MacHandoffCommands.shared
    @State private var relay = RelaySync.shared
    @FocusedValue(\.macShellCommand) private var perform
    @FocusedValue(\.macInspectorEnabled) private var inspectorEnabled

    var body: some Commands {
        CommandGroup(before: .newItem) {
            if let perform {
                Button(L("새 녹음", "New recording")) { perform(.record) }
                    .keyboardShortcut("n", modifiers: .command)
            } else {
                Button(L("새 녹음", "New recording")) {}.disabled(true)
            }
            Button(L("새 채팅", "New chat")) { perform?(.newChat) }.disabled(perform == nil)
            Divider()
            Button(relay.handoffPaused
                   ? L("GitHub 동기화 다시 시작", "Resume GitHub Relay")
                   : L("GitHub 동기화 일시 정지", "Pause GitHub Relay")) {
                handoff.togglePause()
            }
            .disabled(handoff.running || SidebarFixtureMode.isActive)
            Button(L("로컬 아카이브 내보내기…", "Export Local Archive…")) { handoff.export() }
                .disabled(!relay.handoffPaused || handoff.running || SidebarFixtureMode.isActive)
            Button(L("아카이브를 오프라인 복사본으로 복원…", "Restore Archive to Offline Copy…")) { handoff.restore() }
                .disabled(handoff.running || SidebarFixtureMode.isActive)
        }
        CommandGroup(replacing: .appSettings) {
            Button(L("설정…", "Settings…")) { perform?(.settings) }
                .keyboardShortcut(",", modifiers: .command).disabled(perform == nil)
        }
        CommandMenu(L("액션", "Actions")) {
            Button(L("메일 다시 읽기", "Re-read inbox")) { perform?(.refreshInbox) }.disabled(perform == nil)
            Button(L("메일이나 메시지 붙여넣기…", "Paste a mail or message…")) { perform?(.pasteMessage) }.disabled(perform == nil)
            Divider()
            Button(L("확인할 일 보기", "Toggle Needs you")) { perform?(.inspector) }
                .disabled(perform == nil || inspectorEnabled != true)
        }
    }
}

/// File panels only choose input and new destinations. No operation registers
/// an account, changes sync consent, or opens any restored content.
@MainActor @Observable
private final class MacHandoffCommands {
    static let shared = MacHandoffCommands()
    private(set) var running = false

    func togglePause() {
        let relay = RelaySync.shared
        guard ArcaVoiceApp.activeAccountId == AccountStore.currentAccountId() else {
            show(L("계정 변경을 적용하려면 Arca를 다시 열어 주세요.", "Restart Arca to use the selected account."))
            return
        }
        guard SyncCenter.shared.busy == .none, !MeetingShareSend.handoffShareInProgress else {
            show(L("현재 GitHub 설정이나 회의 공유가 끝날 때까지 기다려 주세요.",
                   "Wait for GitHub setup or the current meeting share to finish."))
            return
        }
        if relay.handoffPaused {
            let alert = NSAlert()
            alert.messageText = L("GitHub 동기화를 다시 시작할까요?", "Resume GitHub Relay?")
            alert.informativeText = L("이 Mac에서 기존 계정의 GitHub 동기화가 다시 시작돼요.",
                                      "This Mac will resume GitHub sync for the current account.")
            alert.addButton(withTitle: L("다시 시작", "Resume"))
            alert.addButton(withTitle: L("취소", "Cancel"))
            guard alert.runModal() == .alertFirstButtonReturn else { return }
            relay.setHandoffPaused(false)
        } else {
            relay.setHandoffPaused(true)
            guard relay.handoffPaused else { return }
            show(L("이 계정의 GitHub 동기화를 일시 정지했어요.", "GitHub Relay is paused for this account."),
                 detail: L("진행 중인 GitHub 요청이 종료된 뒤 내보내기를 시작해요. 동기화는 직접 다시 시작해 주세요.",
                           "Export waits for current relay requests. Sync stays paused until you explicitly resume it."))
        }
    }

    func export() {
        guard let account = activeAccount(), let container = AppServices.shared.container,
              !container.configurations.contains(where: \.isStoredInMemoryOnly),
              RelaySync.shared.handoffPaused, AppServices.shared.coordinator.phase == .idle else {
            showFailure(MacHandoffArchive.Failure.sourceUnavailable)
            return
        }
        guard let destination = newFolder(title: L("로컬 아카이브 내보내기", "Export Local Archive"),
                                          proposedName: "Arca Archive") else { return }
        running = true
        Task { @MainActor in
            defer { running = false }
            do {
                await MacHandoffRelayPause.shared.waitForIdle(account: account.id)
                guard activeAccount()?.id == account.id, RelaySync.shared.handoffPaused,
                      AppServices.shared.coordinator.phase == .idle else { throw MacHandoffArchive.Failure.sourceUnavailable }
                try container.mainContext.save()
                try MacHandoffArchive.export(context: container.mainContext, account: account,
                    sessions: SessionPaths.sessionsRoot, attachmentVault: DocumentVault.folderURL,
                    projects: ChatProjectsStore.shared.state, to: destination)
                show(L("로컬 아카이브를 내보냈어요.", "Local archive exported."), detail: destination.path)
            } catch { showFailure(error) }
        }
    }

    func restore() {
        let panel = NSOpenPanel()
        panel.title = L("Arca 아카이브 선택", "Choose an Arca Archive")
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.resolvesAliases = false
        guard panel.runModal() == .OK, let archive = panel.url,
              let destination = newFolder(title: L("새 오프라인 복사본 위치", "Save a New Offline Copy"),
                  proposedName: "Arca Offline Copy \(UUID().uuidString.prefix(8))") else { return }
        let parent = destination.deletingLastPathComponent().resolvingSymlinksInPath().path
        let accountStorage = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)
        let protected = accountStorage + [ArcaConfig.arcaDirectory]
        guard !protected.contains(where: { url in
            let path = url.resolvingSymlinksInPath().path
            return parent == path || parent.hasPrefix(path + "/")
        }) else {
            show(L("Arca 데이터 폴더 밖의 위치를 선택해 주세요.", "Choose a location outside Arca’s account storage."))
            return
        }
        running = true
        Task { @MainActor in
            defer { running = false }
            do {
                try await Task.detached { try MacHandoffArchive.restore(from: archive, to: destination) }.value
                show(L("새 오프라인 복사본을 만들었어요.", "A new offline copy was created."), detail: destination.path)
            } catch { showFailure(error) }
        }
    }

    private func activeAccount() -> MacHandoffArchive.Account? {
        let account = AccountStore.current()
        guard account.id == ArcaVoiceApp.activeAccountId else { return nil }
        return .init(id: account.id, name: account.displayName, email: account.email)
    }

    private func newFolder(title: String, proposedName: String) -> URL? {
        let panel = NSSavePanel()
        panel.title = title
        panel.nameFieldStringValue = proposedName
        panel.prompt = L("폴더 만들기", "Create Folder")
        panel.message = L("기존 폴더는 바꾸지 않아요. 동기화되지 않는 개인 위치에 새 폴더를 만들어 주세요.",
                          "Choose a private, unsynced location for a new folder. Existing folders are not replaced.")
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK else { return nil }
        return panel.url
    }

    private func showFailure(_ error: Error) {
        let detail = (error as? MacHandoffArchive.Failure)?.errorDescription
            ?? L("선택한 폴더와 아카이브가 읽기 가능한지 확인해 주세요.", "Check the selected folders and archive, then try again.")
        show(L("아카이브 작업을 완료하지 못했어요.", "The archive operation could not finish."), detail: detail)
    }

    private func show(_ title: String, detail: String = "") {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = detail
        alert.runModal()
    }
}
#endif
