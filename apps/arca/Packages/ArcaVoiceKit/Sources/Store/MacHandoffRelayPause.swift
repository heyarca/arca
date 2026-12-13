#if os(macOS)
import ArcaVoiceCore
import Foundation
import os

/// Account-scoped, persisted pause. Request tracking needs the same lock as
/// pause so nothing can begin after the pause becomes visible to the app.
public final class MacHandoffRelayPause: Sendable {
    public static let shared = MacHandoffRelayPause()

    private struct State {
        var active: [String: Int] = [:]
        var waiting: [String: [CheckedContinuation<Void, Never>]] = [:]
    }

    private let state = OSAllocatedUnfairLock(initialState: State())
    // Foundation does not mark UserDefaults Sendable. Access stays under state’s lock.
    nonisolated(unsafe) private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) { self.defaults = defaults }

    private func key(_ account: String) -> String {
        AccountDefaults.key("macHandoffRelayPaused", accountId: account)
    }

    public func isPaused(account: String) -> Bool {
        state.withLock { _ in defaults.bool(forKey: key(account)) }
    }

    public func setPaused(_ paused: Bool, account: String) {
        state.withLock { _ in defaults.set(paused, forKey: key(account)) }
    }

    /// Existing requests may complete. Pause first, then wait before taking a snapshot.
    public func waitForIdle(account: String) async {
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            let resume = state.withLock { state in
                guard state.active[account, default: 0] > 0 else { return true }
                state.waiting[account, default: []].append(continuation)
                return false
            }
            if resume { continuation.resume() }
        }
    }

    func whileActive<T: Sendable>(account: String, operation: @Sendable () async throws -> T) async throws -> T {
        try state.withLock { state in
            guard !defaults.bool(forKey: key(account)) else { throw CancellationError() }
            state.active[account, default: 0] += 1
        }
        defer {
            let waiters: [CheckedContinuation<Void, Never>] = state.withLock { state in
                let remaining = state.active[account, default: 1] - 1
                if remaining > 0 {
                    state.active[account] = remaining
                    return []
                }
                state.active[account] = nil
                return state.waiting.removeValue(forKey: account) ?? []
            }
            waiters.forEach { $0.resume() }
        }
        return try await operation()
    }
}
#endif
