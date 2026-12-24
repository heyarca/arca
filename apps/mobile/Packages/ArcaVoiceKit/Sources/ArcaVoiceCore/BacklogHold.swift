import Foundation

/// Old recordings that still owe a cloud transcript wait for the user's yes.
/// Someone who opens this version with hours of them never asked for all that
/// audio to be uploaded and billed at once.
///
/// Decided once per account, on the first launch. Recordings made after that
/// go on their own.
public struct BacklogHold {
    /// Up to this much owed audio goes without asking.
    public static let allowance: TimeInterval = 30 * 60

    static let stateKey = "cloudBacklogHold"
    static let beforeKey = "cloudBacklogHoldBefore"
    static let allowedKey = "cloudBacklogHoldAllowed"
    private static let released = "released"
    private static let held = "held"

    private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) { self.defaults = defaults }

    private var state: String? { AccountDefaults.string(Self.stateKey, defaults: defaults) }

    public var isDecided: Bool { state != nil }
    public var isHolding: Bool { state == Self.held }

    public func decide(owedSeconds: TimeInterval, now: Date = .now) {
        guard !isDecided else { return }
        guard owedSeconds > Self.allowance else { return release() }
        // Rounded up: a recording made this very second belongs to the backlog.
        AccountDefaults.set(Int(now.timeIntervalSince1970.rounded(.up)), for: Self.beforeKey, defaults: defaults)
        AccountDefaults.set(Self.held, for: Self.stateKey, defaults: defaults)
    }

    /// Whether nothing may upload this recording on its own. Until the
    /// decision is made, that is every recording.
    public func holds(_ recording: String, createdAt: Date) -> Bool {
        guard isDecided else { return true }
        guard isHolding, let before = AccountDefaults.int(Self.beforeKey, defaults: defaults) else { return false }
        return createdAt.timeIntervalSince1970 < Double(before) && !allowed.contains(recording)
    }

    /// The user asked for this one. A retry after a failed upload is part of that.
    public func allow(_ recording: String) {
        guard isHolding, !allowed.contains(recording) else { return }
        AccountDefaults.set((allowed + [recording]).joined(separator: "\n"), for: Self.allowedKey, defaults: defaults)
    }

    /// The user said yes to all of them.
    public func release() {
        AccountDefaults.set(Self.released, for: Self.stateKey, defaults: defaults)
        AccountDefaults.set(nil as String?, for: Self.allowedKey, defaults: defaults)
    }

    private var allowed: [String] {
        AccountDefaults.string(Self.allowedKey, defaults: defaults)?.components(separatedBy: "\n") ?? []
    }
}
