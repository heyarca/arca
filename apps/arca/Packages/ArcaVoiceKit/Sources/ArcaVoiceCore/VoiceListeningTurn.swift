/// A logical voice turn stays active while its one retry is pending.
/// Attempt tokens prevent cancelled callbacks or delayed starts from reviving a turn.
public struct VoiceListeningTurn {
    private var generation = 0
    private var didRetry = false
    public private(set) var activeAttempt: Int?

    public init() {}

    public mutating func start() -> Int? {
        guard activeAttempt == nil else { return nil }
        didRetry = false
        return nextAttempt()
    }

    public mutating func retry(_ attempt: Int) -> Int? {
        guard activeAttempt == attempt, !didRetry else { return nil }
        didRetry = true
        return nextAttempt()
    }

    public mutating func stop() {
        activeAttempt = nil
    }

    private mutating func nextAttempt() -> Int {
        generation += 1
        activeAttempt = generation
        return generation
    }
}
