import Foundation

/// Whose final pass runs, and who is next.
///
/// One pass at a time handles audio: compaction, uploads, on-device
/// recognition. A pass with only its notes left steps aside, so the next
/// recording's upload overlaps it. At most two run at once.
///
/// A place belongs to the token it was given to, not to the code running under
/// it. Whoever notices that a pass is stuck can `finish` its token: the next
/// recording starts right away, and the stuck pass's own late `finish` does
/// nothing. When only the pass itself could give its place back, one that never
/// returned held up every other recording until the app was quit, and again
/// after every launch.
@MainActor
public final class FinalPassQueue {
    public enum Lane: Sendable { case audio, notes }

    public enum Priority: Sendable {
        /// Just recorded, or the user tapped it. First come, first served.
        case now
        /// Left over from before, newest first. The date is the recording's.
        case backlog(Date)
        /// Began before and never got anywhere (`UnfinishedPasses`). Last, so
        /// one recording that hangs or crashes can't stand in front of the rest.
        case suspect(Date)

        fileprivate var rank: (Int, TimeInterval) {
            switch self {
            case .now: (0, 0)
            case .backlog(let date): (1, -date.timeIntervalSince1970)
            case .suspect(let date): (2, -date.timeIntervalSince1970)
            }
        }
    }

    private struct Waiter {
        let id: String
        let token: UUID
        let lane: Lane
        var rank: (Int, TimeInterval)
        let resume: CheckedContinuation<Bool, Never>
    }

    private var running: [UUID: Lane] = [:]
    private var waiting: [Waiter] = []

    public init() {}

    /// Recording ids still in line, next one first.
    public var line: [String] { waiting.map(\.id) }

    public func isRunning(_ token: UUID) -> Bool { running[token] != nil }

    /// Waits for a place. False when the waiting task was cancelled; otherwise
    /// the place is held until `finish(token)`.
    public func acquire(_ id: String, token: UUID, lane: Lane, priority: Priority) async -> Bool {
        guard !Task.isCancelled else { return false }
        let granted = await withTaskCancellationHandler {
            await withCheckedContinuation { resume in
                let waiter = Waiter(id: id, token: token, lane: lane, rank: priority.rank, resume: resume)
                let index = waiting.firstIndex { $0.rank > waiter.rank } ?? waiting.endIndex
                waiting.insert(waiter, at: index)
                // Not right away: a launch lines up dozens at once, and the
                // place should go to the best of them, not to whichever the
                // store happened to list first.
                Task { self.startWaiting() }
            }
        } onCancel: {
            Task { @MainActor in self.leave(token) }
        }
        if granted, Task.isCancelled {
            finish(token)
            return false
        }
        return granted
    }

    /// The user is looking at this recording: it goes next.
    public func promote(_ id: String) {
        guard let index = waiting.firstIndex(where: { $0.id == id }) else { return }
        var waiter = waiting.remove(at: index)
        waiter.rank = Priority.now.rank
        waiting.insert(waiter, at: 0)
    }

    /// The transcript is stored and only the notes are left.
    public func transcribed(_ token: UUID) {
        guard running[token] == .audio else { return }
        running[token] = .notes
        startWaiting()
    }

    /// Gives the place back. Does nothing the second time.
    public func finish(_ token: UUID) {
        guard running.removeValue(forKey: token) != nil else { return }
        startWaiting()
    }

    private func leave(_ token: UUID) {
        guard let index = waiting.firstIndex(where: { $0.token == token }) else { return }
        waiting.remove(at: index).resume.resume(returning: false)
    }

    private func startWaiting() {
        while running.count < 2,
              let index = waiting.firstIndex(where: { $0.lane == .notes || !running.values.contains(.audio) }) {
            let next = waiting.remove(at: index)
            running[next.token] = next.lane
            next.resume.resume(returning: true)
        }
    }
}

/// Passes that began and were never heard from again, because the app was
/// killed or the pass hung. Kept across launches: people open the app for a
/// minute at a time, and a recording that is first in line every time and never
/// gets anywhere must not use up each of those minutes.
public struct UnfinishedPasses {
    static let key = "finalPassUnfinished"
    private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) { self.defaults = defaults }

    private var counts: [String: Int] {
        defaults.dictionary(forKey: Self.key) as? [String: Int] ?? [:]
    }

    public func began(_ id: String) {
        defaults.set(counts.merging([id: 1], uniquingKeysWith: +), forKey: Self.key)
    }

    /// It ended, whatever the outcome, or has progress that the next attempt
    /// won't have to repeat.
    public func clear(_ id: String) {
        guard counts[id] != nil else { return }
        defaults.set(counts.filter { $0.key != id }, forKey: Self.key)
    }

    /// Twice, not once: closing the app right after a recording is normal.
    public func isSuspect(_ id: String) -> Bool { counts[id, default: 0] >= 2 }
}
