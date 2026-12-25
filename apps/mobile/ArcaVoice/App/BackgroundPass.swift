import ArcaVoiceKit
import BackgroundTasks

/// Lets a pass that runs on this phone go on after the user locks it. iOS
/// grants that only to work the user started, from an app in front. It shows
/// the progress on the lock screen, where the user can also end it.
///
/// Cloud passes don't need it: iOS finishes their uploads by itself.
@MainActor
final class BackgroundPass {
    static let shared = BackgroundPass()
    /// Info.plist permits `<prefix>*`. iOS ends the app if it registers the
    /// same name twice, so every request gets its own.
    private static let prefix = "com.thezone.arca.voice.finalpass."

    /// How far each running pass is, 0 to 1.
    private var passes: [UUID: Double] = [:]
    /// Passes that ended while `task` was still busy with others.
    private var ended = 0
    private var task: BGContinuedProcessingTask?

    func begin(_ pass: UUID) {
        guard passes[pass] == nil else { return }
        passes[pass] = 0
        guard task == nil else { return }
        let name = Self.prefix + pass.uuidString
        let registered = BGTaskScheduler.shared.register(forTaskWithIdentifier: name, using: .main) { task in
            guard let task = task as? BGContinuedProcessingTask else { return task.setTaskCompleted(success: false) }
            nonisolated(unsafe) let granted = task
            MainActor.assumeIsolated { BackgroundPass.shared.started(granted) }
        }
        let request = BGContinuedProcessingTaskRequest(
            identifier: name, title: L("녹음을 받아 적고 있어요", "Transcribing your recording"),
            subtitle: L("이 iPhone에서 처리해요", "On this iPhone"))
        // Now or not at all: by the time a queue gets to it, the pass may be over.
        request.strategy = .fail
        do {
            guard registered else { throw BGTaskScheduler.Error(.notPermitted) }
            try BGTaskScheduler.shared.submit(request)
        } catch {
            DebugTrace.log("final pass: iOS won't keep it running in the background — \(error.localizedDescription)")
        }
    }

    private func started(_ granted: BGContinuedProcessingTask) {
        // The pass was quicker than iOS, or another request got there first.
        guard !passes.isEmpty, task == nil else { return granted.setTaskCompleted(success: true) }
        task = granted
        ended = 0
        granted.progress.totalUnitCount = 1_000
        // The user ended it, or iOS needs the phone. The recording stays owed,
        // and the pass goes on when the app is opened again.
        granted.expirationHandler = {
            Task { @MainActor in
                DebugTrace.log("final pass: its time in the background is over")
                BackgroundPass.shared.finish(success: false)
            }
        }
        show()
    }

    /// Part of the audio that has been listened to. The rest of the pass gets
    /// the last fifth.
    func heard(_ part: Double, by pass: UUID) { move(pass, to: 0.8 * part) }

    /// A stage with nothing to count. iOS ends work that stops moving.
    func alive(_ pass: UUID) {
        guard let now = passes[pass] else { return }
        move(pass, to: now + (0.99 - now) * 0.01)
    }

    func end(_ pass: UUID) {
        guard passes.removeValue(forKey: pass) != nil else { return }
        ended += 1
        if passes.isEmpty { finish(success: true) } else { show() }
    }

    private func move(_ pass: UUID, to value: Double) {
        guard let now = passes[pass], value > now else { return }
        passes[pass] = value
        show()
    }

    private func show() {
        guard let progress = task?.progress else { return }
        let part = (Double(ended) + passes.values.reduce(0, +)) / Double(ended + passes.count)
        // Another recording that joins must not turn the bar back.
        progress.completedUnitCount = max(progress.completedUnitCount, Int64(part * 1_000))
    }

    private func finish(success: Bool) {
        guard let task else { return }
        self.task = nil
        if success { task.progress.completedUnitCount = task.progress.totalUnitCount }
        task.setTaskCompleted(success: success)
    }
}
