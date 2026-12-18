import Foundation

/// Pure rules for the recording lifecycle that the app layer (coordinator,
/// Live Activity controller, island buttons) follows. Kept free of ActivityKit
/// and AVFoundation so they run under `swift test` on the Mac.
///
/// Why these exist: on 11-05 a stop on the island was a *toggle*. The island
/// kept showing "recording" for a beat after the stop, Min tapped again, and
/// that tap *started* a new recording. Taps that landed while a start was
/// still awaiting the mic all passed the `phase == .idle` check, so two
/// captures opened at once; the coordinator kept only the last one, and the
/// other kept the microphone open with nothing left that could stop it.
public enum RecordingControl {
    /// What the coordinator is doing, including the window where a start is
    /// awaiting the mic (the coordinator's `phase` is still `.idle` there).
    public enum Phase: Sendable, Equatable {
        case idle, starting, recording, stopping
    }

    /// Where a request came from. A stop button is never a start button.
    public enum Command: Sendable, Equatable {
        case start
        case stop
        /// The home face / notch tap: start when idle, stop when recording.
        case toggle
    }

    public enum Decision: Sendable, Equatable {
        case start
        case stop
        /// A stop arrived while the mic was still opening: finish opening,
        /// then close it straight away — the user said stop.
        case stopAfterStart
        /// Nothing is recording. Clear anything that still claims otherwise
        /// (a stuck Live Activity) and do nothing else.
        case cleanUpOnly
        case ignore
    }

    /// A tap within this long after a stop is the same gesture repeating,
    /// not a request for a new recording.
    public static let restartCooldown: TimeInterval = 2

    public static func decide(_ command: Command, phase: Phase,
                              lastStopAt: Date?, now: Date = .now) -> Decision {
        let coolingDown = lastStopAt.map { now.timeIntervalSince($0) < restartCooldown } ?? false
        switch (command, phase) {
        case (.stop, .idle): return .cleanUpOnly
        case (.stop, .starting): return .stopAfterStart
        case (.stop, .recording): return .stop
        case (.stop, .stopping): return .ignore
        case (.start, .idle), (.toggle, .idle): return coolingDown ? .ignore : .start
        case (.toggle, .recording): return .stop
        // A second tap while the mic opens must not open a second capture.
        case (.start, _), (.toggle, _): return .ignore
        }
    }
}

/// What the Live Activity controller should do with the activities iOS still
/// knows about, given whether a recording is really running.
public enum LiveActivityPlanner {
    public struct Snapshot: Sendable, Equatable {
        public var id: String
        /// `.active` or `.stale`. Ended/dismissed activities can't be updated
        /// any more — an update to one is silently dropped, which is how an
        /// ended activity kept a counting timer on the Lock Screen.
        public var isAlive: Bool
        public var isRecording: Bool

        public init(id: String, isAlive: Bool, isRecording: Bool) {
            self.id = id
            self.isAlive = isAlive
            self.isRecording = isRecording
        }
    }

    public struct Plan: Sendable, Equatable {
        /// The one activity to keep updating, if any.
        public var keep: String?
        /// End these with `.immediate` so they leave the Lock Screen now.
        public var end: [String]
        /// Nothing suitable is left: request a fresh one (foreground only).
        public var needsRequest: Bool { keep == nil }

        public init(keep: String?, end: [String]) {
            self.keep = keep
            self.end = end
        }
    }

    /// - Parameter activities: newest first is not required; order is kept.
    /// - Parameter actuallyRecording: the coordinator's truth, never the island's.
    public static func reconcile(_ activities: [Snapshot], actuallyRecording: Bool) -> Plan {
        let alive = activities.filter(\.isAlive)
        let keeper: Snapshot?
        if actuallyRecording {
            keeper = alive.first(where: \.isRecording) ?? alive.first
        } else {
            // A "recording" face with nothing recording is exactly the bug —
            // never keep one; only a resting companion survives.
            keeper = alive.first { !$0.isRecording }
        }
        let end = activities.filter { $0.id != keeper?.id }.map(\.id)
        return Plan(keep: keeper?.id, end: end)
    }

    /// How long a recording face may stay up without a fresh word from the
    /// app. The app re-ups it every `recordingHeartbeat` while it records, so
    /// if the app dies, the island turns into "확인이 필요해요" instead of
    /// counting forever.
    public static let recordingStaleAfter: TimeInterval = 15 * 60
    public static let recordingHeartbeat: TimeInterval = 5 * 60
    /// The companion face; iOS caps an activity at ~8h anyway.
    public static let companionStaleAfter: TimeInterval = 8 * 3600

    public static func staleDate(recording: Bool, now: Date = .now) -> Date {
        now.addingTimeInterval(recording ? recordingStaleAfter : companionStaleAfter)
    }
}
