import UserNotifications
import SwiftUI
import SwiftData
import ArcaVoiceKit
import UIKit

@main
struct ArcaVoiceApp: App {
    // The database stays tied to this account until relaunch, even after a
    // different account is selected in Settings.
    nonisolated static let activeAccountId = AccountStore.currentAccountId()
    let container: ModelContainer
    @State private var ringInvocation: RingProfile.Invocation?
    @State private var language = ArcaLanguage.shared
    @UIApplicationDelegateAdaptor(ArcaAppDelegate.self) private var appDelegate

    init() {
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
        PhoneWatchSync.shared.configure(container: container)
        BackgroundRefresh.register()
        AppServices.shared.configure(container: container)
    }

    @ViewBuilder
    private var root: some View {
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
    }

    var body: some Scene {
        WindowGroup {
            root
                // Copy is resolved at render time, so switching language has to
                // rebuild the tree. Keyed on a counter that only changes when the
                // user actually picks a different language — never on launch.
                .id(language.generation)
                #if DEBUG && targetEnvironment(simulator)
                .preferredColorScheme(SidebarFixtureMode.isActive && UserDefaults.standard.string(forKey: "AppleInterfaceStyle") == "Dark" ? .dark : nil)
                #endif
                .tint(ArcaTheme.emberDeep)
                // Relative times, dates and pickers follow ARCA's language, not
                // the phone's — a Korean ARCA on an English iPhone said "13 sec".
                .environment(\.locale, Locale(identifier: ArcaLanguage.isKorean ? "ko_KR" : "en_US"))
        }
        .modelContainer(container)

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
        #if DEBUG && targetEnvironment(simulator)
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

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
                                            willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        let info = notification.request.content.userInfo
        if info["kind"] as? String == "promise", let account = info["account"] as? String {
            await PhoneMemory.shared.notification(account: account, tapped: false)
        }
        return []
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                             withCompletionHandler completion: @escaping () -> Void) {
        let info = response.notification.request.content.userInfo
        if info["kind"] as? String == "promise", let account = info["account"] as? String {
            Task { @MainActor in PhoneMemory.shared.notification(account: account, tapped: true) }
        } else if let host = info["host"] as? String, let thread = info["thread"] as? String, let account = info["account"] as? String {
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
