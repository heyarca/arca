import Foundation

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
    let (answers, answer) = AsyncStream.makeStream(of: Result<T, any Error>.self,
                                                   bufferingPolicy: .bufferingOldest(1))
    let running = Task {
        do { answer.yield(.success(try await work())) } catch { answer.yield(.failure(error)) }
    }
    let clock = Task {
        for _ in 0..<seconds { try await Task.sleep(for: .seconds(1)) }
        answer.yield(.failure(DeadlineExceeded()))
    }
    defer {
        running.cancel()
        clock.cancel()
    }
    // Ends without an answer only when the caller itself is cancelled.
    for await first in answers { return try first.get() }
    throw CancellationError()
}
