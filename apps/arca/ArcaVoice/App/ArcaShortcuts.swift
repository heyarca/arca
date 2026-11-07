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

/// "Talk to ARCA" — wire it to the Action Button or Back Tap via Shortcuts.
struct TalkToARCAIntent: AppIntent {
    static let title: LocalizedStringResource = "Talk to ARCA"
    static let description = IntentDescription("Start a voice conversation with ARCA.")
    static let openAppWhenRun = true

    @MainActor
    func perform() async throws -> some IntentResult {
        AppServices.shared.pendingRoute = "talk"
        return .result()
    }
}

/// "Record with ARCA" — one press starts a transcribed session.
struct RecordWithARCAIntent: AppIntent {
    static let title: LocalizedStringResource = "Record with ARCA"
    static let description = IntentDescription("Start an ARCA recording session.")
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
            intent: TalkToARCAIntent(),
            phrases: ["Talk to \(.applicationName)"],
            shortTitle: "Talk",
            systemImageName: "waveform.and.mic")
        AppShortcut(
            intent: RecordWithARCAIntent(),
            phrases: ["Record with \(.applicationName)"],
            shortTitle: "Record",
            systemImageName: "mic.fill")
    }
}
#endif
