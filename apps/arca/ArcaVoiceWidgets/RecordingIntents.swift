#if os(iOS)
import AppIntents
import Foundation

extension Notification.Name {
    /// Fallback only: posted when an island button runs somewhere the app's
    /// handler isn't installed. Carries `"command": "start" | "stop"`.
    public static let arcaRecordingCommand = Notification.Name("arca.recordingCommand")
}

/// The app installs `handler` at launch. LiveActivityIntents run inside the
/// app's process (iOS launches it in the background if needed), so `perform`
/// can await the real stop: the process stays alive until the microphone is
/// released and the Live Activity has ended, instead of firing a notification
/// and returning while the stop was still in flight.
///
/// The type compiles in the widget extension too, without app code.
@MainActor
enum RecordingIntentBridge {
    static var handler: ((_ stop: Bool) async -> Void)?

    static func run(stop: Bool) async {
        if let handler {
            await handler(stop)
        } else {
            NotificationCenter.default.post(name: .arcaRecordingCommand, object: nil,
                                            userInfo: ["command": stop ? "stop" : "start"])
        }
    }
}

/// The island's stop button. Only ever stops — it used to be a toggle, so a
/// second tap on a stop button whose face hadn't caught up yet *started* a
/// new recording. With nothing recording it clears the stuck activity.
struct ArcaStopRecordingIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Stop ARCA recording"
    static let description = IntentDescription("Stop the ARCA recording in progress.")
    static let openAppWhenRun = false

    @MainActor
    func perform() async throws -> some IntentResult {
        await RecordingIntentBridge.run(stop: true)
        return .result()
    }
}

/// The island's record button. Ignored while a recording is starting, running,
/// or was stopped a moment ago (a repeated tap on the same spot).
struct ArcaStartRecordingIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Start ARCA recording"
    static let description = IntentDescription("Start an ARCA recording.")
    static let openAppWhenRun = false

    @MainActor
    func perform() async throws -> some IntentResult {
        await RecordingIntentBridge.run(stop: false)
        return .result()
    }
}
#endif
