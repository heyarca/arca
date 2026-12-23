import Foundation
import Network
import SwiftData
import ArcaVoiceKit
import UIKit

/// Keeps re-offering un-transcribed recordings to the cloud pass until it lands.
///
/// Live transcription runs on-device, so a recording made on a plane is already
/// complete and readable the moment it stops — only the diarized pass and the
/// notes need a network. That makes being offline a *delay*, not a failure, and
/// the delay has to end by itself: waiting for the next cold launch leaves a
/// day of meetings un-summarized for as long as the user never quits ARCA.
///
/// Retries on launch, when connectivity or credentials change, and on a timer.
@MainActor
final class PassRetryScheduler {
    static let shared = PassRetryScheduler()

    private enum SweepTrigger {
        case recoveryEvent
        case heartbeat
    }

    private var container: ModelContainer?
    private var ownerName: () -> String = { "Me" }
    private var languageHints: () -> [String] = { [] }
    private var monitor: NWPathMonitor?
    /// Starts pessimistic so the first satisfied path counts as "came back" and
    /// sweeps whatever the last offline stretch left behind.
    private var isOnline = false
    private var lastRetrySweep: Date = .distantPast
    private var lastRecoverySweep: Date = .distantPast

    /// Throttle repeated work when Wi-Fi flaps, except for forced sweeps.
    private let minimumInterval: TimeInterval = 30

    func start(container: ModelContainer,
               ownerName: @escaping () -> String,
               languageHints: @escaping () -> [String]) {
        guard monitor == nil else { return }
        self.container = container
        self.ownerName = ownerName
        self.languageHints = languageHints

        // Launch sweep also reclaims sessions stranded in `.processing` by a
        // previous run that was killed mid-upload.
        sweep(trigger: .recoveryEvent, resetStuckPasses: true, force: true)
        startHeartbeat()

        let monitor = NWPathMonitor()
        monitor.pathUpdateHandler = { [weak self] path in
            let satisfied = path.status == .satisfied
            Task { @MainActor in
                guard let self else { return }
                let cameBack = satisfied && !self.isOnline
                self.isOnline = satisfied
                guard cameBack else { return }
                self.sweep(trigger: .recoveryEvent)
            }
        }
        monitor.start(queue: DispatchQueue(label: "com.thezone.arca.passretry"))
        self.monitor = monitor
    }

    /// Whether the phone itself says there is no network. Looked up each time: a
    /// pass that starts with the app is ahead of the monitor's first answer.
    static func isOffline() async -> Bool {
        for await path in NWPathMonitor() { return path.status == .unsatisfied }
        return false
    }

    /// Called after Settings saves a key: the recordings that failed for "no
    /// key" are now fixable, and making the user wait for a relaunch to find
    /// that out is the kind of thing that makes a key feel like it didn't work.
    func keysChanged() {
        sweep(trigger: .recoveryEvent, force: true)
    }

    func appBecameActive() {
        guard let context = container?.mainContext else { return }
        discoverLeftoverRecordingsIfDue(context: context, now: .now)
    }

    /// While the app is open, a recording that's still owed a transcript gets
    /// re-offered every minute (subject to each session's own backoff), and a
    /// pass that stalled mid-upload is replaced. Before this, a pass that
    /// stopped moving while the app sat open waited for the user to leave and
    /// come back.
    private var heartbeat: Task<Void, Never>?

    private func startHeartbeat() {
        guard heartbeat == nil else { return }
        heartbeat = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(60))
                guard let self else { return }
                guard UIApplication.shared.applicationState == .active else { continue }
                self.sweep(trigger: .heartbeat)
            }
        }
    }

    private func sweep(trigger: SweepTrigger, resetStuckPasses: Bool = false, force: Bool = false) {
        guard let context = container?.mainContext else { return }
        let now = Date.now
        let retryDue = force || now.timeIntervalSince(lastRetrySweep) >= minimumInterval
        if retryDue {
            lastRetrySweep = now
            FinalPassRunner.retryPending(
                context: context,
                ownerName: ownerName(),
                languageHints: languageHints(),
                resetStuckPasses: resetStuckPasses)
        }
        if trigger == .recoveryEvent {
            discoverLeftoverRecordingsIfDue(context: context, now: now, force: force)
        }
    }

    private func discoverLeftoverRecordingsIfDue(context: ModelContext, now: Date, force: Bool = false) {
        // Retry-only work must not delay recovery on the next activation or network change.
        guard AccountStore.currentAccountId() == ArcaVoiceApp.activeAccountId,
              force || now.timeIntervalSince(lastRecoverySweep) >= minimumInterval else { return }
        lastRecoverySweep = now
        FinalPassRunner.compactLeftoverRecordings(context: context)
    }
}
