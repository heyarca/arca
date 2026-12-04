#if os(iOS)
import AppIntents
import Foundation

extension Notification.Name {
    /// Chat tab listens: drop into a live voice turn.
    static let arcaOpenTalk = Notification.Name("arca.openTalk")
    /// Chat tab listens: continue a shared item's conversation in full chat.
    /// userInfo: conversationId (String), text (String?), imageData (Data?).
    static let arcaChatWithShare = Notification.Name("arca.chatWithShare")
}

/// "Open Arca and talk" — the in-app voice turn. Kept (type name included)
/// so shortcuts people already built keep working; the no-open entry is
/// `ArcaTalkIntent`.
struct TalkToARCAIntent: AppIntent {
    static let title: LocalizedStringResource = "Open Arca and talk"
    static let description = IntentDescription("Open Arca and start a voice conversation.")
    static let openAppWhenRun = true

    @MainActor
    func perform() async throws -> some IntentResult {
        AppServices.shared.pendingRoute = "talk"
        return .result()
    }
}

/// "Open Arca and record" — kept for existing shortcuts; the no-open
/// Action Button entry is `ArcaRecordIntent`.
struct RecordWithARCAIntent: AppIntent {
    static let title: LocalizedStringResource = "Open Arca and record"
    static let description = IntentDescription("Open Arca and start a recording.")
    static let openAppWhenRun = true

    @MainActor
    func perform() async throws -> some IntentResult {
        AppServices.shared.pendingRoute = "record"
        return .result()
    }
}

/// "Arca에게 말하기" — the Action Button / Siri / Shortcuts entry. Runs
/// without opening the app, from the lock screen too: the system's on-device
/// dictation turns speech into the text parameter (no audio leaves the
/// phone), the normal chat path answers into the "arca-voice" conversation,
/// and the start of the reply is spoken back.
struct AskArcaIntent: AppIntent {
    static let title: LocalizedStringResource = "Arca에게 말하기"
    static let description = IntentDescription("앱을 열지 않고 Arca에게 말하고, 대답을 바로 들어요.")
    static let openAppWhenRun = false

    @Parameter(title: "할 말", requestValueDialog: IntentDialog("무엇을 할까요?"))
    var text: String

    @MainActor
    func perform() async throws -> some IntentResult & ProvidesDialog {
        let reply = await ChatSession.askByVoice(text)
        return .result(dialog: "\(reply)")
    }
}

/// "새 메모": opens straight into a blank note with the keyboard up. Also the Home Screen
/// quick action (`UIApplicationShortcutItems` in project.yml).
struct NewNoteIntent: AppIntent {
    static let title: LocalizedStringResource = "새 메모"
    static let description = IntentDescription("Arca에서 빈 메모를 바로 열어요.")
    static let openAppWhenRun = true

    @MainActor
    func perform() async throws -> some IntentResult {
        AppServices.shared.pendingRoute = "newnote"
        return .result()
    }
}

struct ArcaShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: AskArcaIntent(),
            phrases: [
                "\(.applicationName)에게 말하기",
                "\(.applicationName)한테 물어봐",
                "\(.applicationName)에게 물어봐",
                "Ask \(.applicationName)",
            ],
            shortTitle: "Arca에게 말하기",
            systemImageName: "bubble.left.and.text.bubble.right.fill")
        AppShortcut(
            intent: ArcaRecordIntent(),
            phrases: ["Record with \(.applicationName)", "\(.applicationName) 녹음"],
            shortTitle: "Arca Record",
            systemImageName: "mic.fill")
        AppShortcut(
            intent: ArcaTalkIntent(),
            phrases: ["Talk to \(.applicationName)", "\(.applicationName)와 대화"],
            shortTitle: "Talk to Arca",
            systemImageName: "bubble.left.fill")
        AppShortcut(
            intent: NewNoteIntent(),
            phrases: ["\(.applicationName) 새 메모", "\(.applicationName)에 메모", "New note in \(.applicationName)"],
            shortTitle: "새 메모",
            systemImageName: "square.and.pencil")
    }
}
#endif
