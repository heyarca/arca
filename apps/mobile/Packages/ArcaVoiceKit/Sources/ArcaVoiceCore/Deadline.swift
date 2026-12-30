import Foundation
import Synchronization

public struct DeadlineExceeded: Error, LocalizedError {
    public init() {}
    public var errorDescription: String? {
        L("너무 오래 걸려서 멈췄어요.", "It took too long, so I stopped waiting.")
    }
}

/// Runs `work` and stops waiting for it after `seconds`, even if it never
/// notices that it was cancelled. A task group can't do that: it waits for
/// every child, so one that hangs takes its time limit down with it.
///
/// Counted while the app is running. An hour suspended in a pocket is not an
/// hour of work.
public func withDeadline<T: Sendable>(seconds: Int,
                                      _ work: @escaping @Sendable () async throws -> T) async throws -> T {
    try await withDeadline(seconds: seconds) { _ in try await work() }
}

/// The same for work that may have to stand in line first: calling `restart`
/// gives it the whole time again, so waiting doesn't count as working.
public func withDeadline<T: Sendable>(
    seconds: Int,
    _ work: @escaping @Sendable (_ restart: @escaping @Sendable () -> Void) async throws -> T
) async throws -> T {
    let (answers, answer) = AsyncStream.makeStream(of: Result<T, any Error>.self,
                                                   bufferingPolicy: .bufferingOldest(1))
    let clock = Countdown(seconds)
    let running = Task {
        do {
            answer.yield(.success(try await work { clock.restart() }))
        } catch {
            answer.yield(.failure(error))
        }
    }
    let ticking = Task {
        while clock.isRunning {
            try await Task.sleep(for: .seconds(1))
            clock.tick()
        }
        answer.yield(.failure(DeadlineExceeded()))
    }
    defer {
        running.cancel()
        ticking.cancel()
    }
    // Ends without an answer only when the caller itself is cancelled.
    for await first in answers { return try first.get() }
    throw CancellationError()
}

private final class Countdown: Sendable {
    private let seconds: Int
    private let left: Mutex<Int>

    init(_ seconds: Int) {
        self.seconds = seconds
        left = Mutex(seconds)
    }

    var isRunning: Bool { left.withLock { $0 > 0 } }
    func tick() { left.withLock { $0 -= 1 } }
    /// One more, because the second under way is nearly over.
    func restart() { left.withLock { $0 = seconds + 1 } }
}
