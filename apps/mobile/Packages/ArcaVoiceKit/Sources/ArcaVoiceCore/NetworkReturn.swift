import Foundation

/// Turns a stream of network path updates into "the network just came back".
/// The first update only records the starting state, so a phone that is
/// already online never cuts a backoff short by merely being online.
public struct NetworkReturn: Sendable {
    private var satisfied: Bool?
    public init() {}

    public mutating func update(satisfied now: Bool) -> Bool {
        defer { satisfied = now }
        return now && satisfied == false
    }
}
