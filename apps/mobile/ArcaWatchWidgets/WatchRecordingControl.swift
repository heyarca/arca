import AppIntents
import Foundation

enum WatchRecordingStatus {
    static let widgetKind = "ArcaWatchRecording"
    static let controlKind = "ArcaWatchRecordingControl"
    static let url = URL(string: "arca-watch://record")!

    static var startedAt: Date? {
        get { defaults?.object(forKey: "watchRecordingStartedAt") as? Date }
        set { defaults?.set(newValue, forKey: "watchRecordingStartedAt") }
    }

    private static var defaults: UserDefaults? {
        UserDefaults(suiteName: "group.com.thezone.arca.voice")
    }
}

struct ToggleWatchRecording: AppIntent {
    static let title: LocalizedStringResource = "Start or Stop Arca Recording"
    static let supportedModes: IntentModes = .foreground(.immediate)

    private struct RecordingUnavailable: LocalizedError {
        var errorDescription: String? { String(localized: "Could not change recording state.") }
    }

    @MainActor
    func perform() async throws -> IntentResultContainer<Never, Never, Never, Never> {
        #if ARCA_WATCH_APP
        let recorder = WatchRecorder.shared
        let wasRecording = recorder.isRecording
        await recorder.toggle()
        guard recorder.isRecording != wasRecording else { throw RecordingUnavailable() }
        return .result()
        #else
        throw RecordingUnavailable()
        #endif
    }
}
