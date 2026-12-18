#if os(iOS)
import AppIntents
import ArcaVoiceKit
import Foundation

extension Notification.Name {
    /// Fallback only: posted when an island button runs somewhere the app's
    /// handler isn't installed. Carries `"command": "start" | "stop"`.
    public static let arcaRecordingCommand = Notification.Name("arca.recordingCommand")
}

/// What an intent asks the app to do.
enum ArcaIntentCommand: Sendable {
    case start, stop
    /// Action Button / Control / Back Tap: start when idle, stop when recording.
    case toggle
    /// One spoken turn without opening the app: listen, answer, speak.
    case talk
}

/// The app installs `handler` at launch. LiveActivityIntents run inside the
/// app's process (iOS launches it in the background if needed), so `perform`
/// can await the real work: the process stays alive until the microphone is
/// released and the Live Activity has ended, instead of firing a notification
/// and returning while the stop was still in flight.
///
/// The handler returns false when it cannot complete the command. Each
/// intent decides how to surface that failure.
///
/// The type compiles in the widget extension too, without app code.
@MainActor
enum RecordingIntentBridge {
    static var handler: ((_ command: ArcaIntentCommand) async -> Bool)?

    @discardableResult
    static func run(_ command: ArcaIntentCommand) async -> Bool {
        if let handler { return await handler(command) }
        switch command {
        case .stop:
            NotificationCenter.default.post(name: .arcaRecordingCommand, object: nil,
                                            userInfo: ["command": "stop"])
            return true
        case .start, .toggle, .talk:
            return false
        }
    }
}

/// The island's stop button. Only ever stops — it used to be a toggle, so a
/// second tap on a stop button whose face hadn't caught up yet *started* a
/// new recording. With nothing recording it clears the stuck activity.
struct ArcaStopRecordingIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Stop Arca recording"
    static let description = IntentDescription("Stop the Arca recording in progress.")
    static let openAppWhenRun = false

    @MainActor
    func perform() async throws -> some IntentResult {
        await RecordingIntentBridge.run(.stop)
        return .result()
    }
}

/// The island's record button. Ignored while a recording is starting, running,
/// or was stopped a moment ago (a repeated tap on the same spot).
struct ArcaStartRecordingIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Start Arca recording"
    static let description = IntentDescription("Start an Arca recording.")
    static let supportedModes: IntentModes = [.background, .foreground(.dynamic)]

    @MainActor
    func perform() async throws -> some IntentResult {
        if await RecordingIntentBridge.run(.start) { return .result() }
        try await continueInForeground(IntentDialog("Open Arca to start recording."), alwaysConfirm: false)
        await RecordingIntentBridge.run(.start)
        return .result()
    }
}

/// "Arca Record" — the Action Button, Back Tap (via Shortcuts) and the
/// Control. Starts a recording without opening the app, or stops the one
/// running. An AudioRecordingIntent may open the microphone from the
/// background as long as a Live Activity shows it; the recording face is
/// that activity. Report a failed start without changing which app is visible.
struct ArcaRecordIntent: AudioRecordingIntent, LiveActivityIntent {
    static let title: LocalizedStringResource = "Arca Record"
    static let description = IntentDescription("Start recording with Arca without opening the app. Press again to stop.")
    static let supportedModes: IntentModes = .background

    @MainActor
    func perform() async throws -> some IntentResult {
        guard await RecordingIntentBridge.run(.toggle) else {
            throw RecordingUnavailable()
        }
        return .result()
    }

    private struct RecordingUnavailable: LocalizedError {
        var errorDescription: String? {
            L("녹음을 시작하지 못했어요. 마이크 권한을 확인한 뒤 다시 눌러 주세요.",
              "Recording couldn't start. Check microphone access and try again.")
        }
    }
}

/// "Talk to Arca" from the island, the Control and Shortcuts: listens with the
/// app's own speech recognizer, answers through the normal chat, speaks the
/// reply and shows it in the island — the app stays closed. Falls back to the
/// app's voice turn when iOS won't open the microphone in the background.
struct ArcaTalkIntent: AudioRecordingIntent, LiveActivityIntent {
    static let title: LocalizedStringResource = "Talk to Arca"
    static let description = IntentDescription("Say something to Arca and hear the answer without opening the app.")
    static let supportedModes: IntentModes = [.background, .foreground(.dynamic)]

    @MainActor
    func perform() async throws -> some IntentResult {
        if await RecordingIntentBridge.run(.talk) { return .result() }
        try await continueInForeground(IntentDialog("Open Arca to talk."), alwaysConfirm: false)
        await RecordingIntentBridge.run(.talk)
        return .result()
    }
}
#endif
