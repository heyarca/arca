import Foundation

/// The month whose ARCA Cloud minutes are used up. They come back on the 1st,
/// Korean time.
public struct CloudMonthlyLimit {
    static let key = "cloudTranscriptionLimitMonth"
    private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) { self.defaults = defaults }

    private static func month(_ date: Date) -> String {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 9 * 3600)!
        let parts = calendar.dateComponents([.year, .month], from: date)
        return "\(parts.year ?? 0)-\(parts.month ?? 0)"
    }

    public func isReached(now: Date = .now) -> Bool {
        AccountDefaults.string(Self.key, defaults: defaults) == Self.month(now)
    }

    /// - Parameter asked: when the refused audio was sent, not when the answer
    ///   came. A refusal from the last minute of a month must not close the
    ///   next one, and one that comes later still must not open it again.
    public func reached(asked: Date, now: Date = .now) {
        guard !isReached(now: now) else { return }
        AccountDefaults.set(Self.month(asked), for: Self.key, defaults: defaults)
    }

    /// Ask again. If nothing has changed, the next answer closes the month again.
    public func lift() { AccountDefaults.set(nil as String?, for: Self.key, defaults: defaults) }
}
