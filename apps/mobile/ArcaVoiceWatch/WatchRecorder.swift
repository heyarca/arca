import AVFoundation
import Foundation
import WatchKit
import WidgetKit

@MainActor
@Observable
final class WatchRecorder {
    static let shared = WatchRecorder()

    private(set) var isStarting = false
    private(set) var startedAt: Date?
    var isRecording: Bool { startedAt != nil }
    var errorMessage: String?

    private var capture: WatchSegmentCapture?
    private var interruptionObserver: NSObjectProtocol?

    func toggle() async {
        if isRecording {
            await stopAndSend()?.value
        } else {
            await start()
        }
    }

    func start() async {
        guard !isRecording, !isStarting, !WatchLiveTalk.shared.isActive else { return }
        isStarting = true
        defer { isStarting = false }
        errorMessage = nil

        guard await AVAudioApplication.requestRecordPermission() else {
            errorMessage = L("설정에서 마이크 접근을 허용해 주세요.", "Allow microphone access in Settings.")
            return
        }

        let session = AVAudioSession.sharedInstance()
        do {
            try session.setCategory(.playAndRecord, mode: .default)
            try session.setActive(true)
            let started = Date.now
            let capture = try WatchSegmentCapture(startedAt: started) { [weak self] in
                Task { @MainActor in self?.stopAndSend(interrupted: true) }
            }
            self.capture = capture
            self.startedAt = started
            interruptionObserver = NotificationCenter.default.addObserver(
                forName: AVAudioSession.interruptionNotification, object: session, queue: .main
            ) { [weak self] notification in
                guard notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
                        == AVAudioSession.InterruptionType.began.rawValue else { return }
                Task { @MainActor in self?.stopAndSend(interrupted: true) }
            }
            publishStatus()
            haptic(.start)
        } catch {
            try? session.setActive(false, options: .notifyOthersOnDeactivation)
            errorMessage = error.localizedDescription
        }
    }

    @discardableResult
    func stopAndSend(interrupted: Bool = false) -> Task<Void, Never>? {
        guard let capture else { return nil }
        self.capture = nil
        startedAt = nil
        if let interruptionObserver {
            NotificationCenter.default.removeObserver(interruptionObserver)
            self.interruptionObserver = nil
        }
        capture.stop()
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        publishStatus()
        if interrupted {
            errorMessage = L("녹음이 중단됐어요.", "Recording was interrupted.")
        }
        haptic(interrupted ? .notification : .stop)
        let folder = capture.folder
        return Task {
            do {
                let recording = try await Task.detached(priority: .userInitiated) {
                    try WatchRecordingStore.finishSegments(in: folder)
                }.value
                if let recording {
                    WatchSync.shared.send(file: recording.file, duration: recording.duration, createdAt: recording.startedAt)
                }
            } catch {
                errorMessage = L("녹음을 정리하지 못했어요. 다음에 앱을 열 때 다시 시도합니다.",
                                 "Couldn’t finish the recording. Arca will retry when you reopen the app.")
                NSLog("[ArcaVoice] watch: recording finalize failed: %@", error.localizedDescription)
            }
        }
    }

    private func haptic(_ type: WKHapticType) {
        let enabled = UserDefaults.standard.object(forKey: "watchHaptics") as? Bool ?? true
        if enabled { WKInterfaceDevice.current().play(type) }
    }

    func refreshStatus() {
        guard WatchRecordingStatus.startedAt != startedAt else { return }
        publishStatus()
    }

    private func publishStatus() {
        WatchRecordingStatus.startedAt = startedAt
        WidgetCenter.shared.reloadTimelines(ofKind: WatchRecordingStatus.widgetKind)
        ControlCenter.shared.reloadControls(ofKind: WatchRecordingStatus.controlKind)
    }
}
