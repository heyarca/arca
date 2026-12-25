import Foundation

/// A transcript after somebody compared it with what a second engine heard.
public struct WordCheck: Sendable {
    public var turns: [SpeakerTurn]
    public var changed = 0
    public var added = 0
    public var dropped = 0
    /// Why a stretch stayed as it was, one entry each.
    public var failures: [String] = []

    public init(turns: [SpeakerTurn]) { self.turns = turns }
}

/// Settles the words where two engines heard different things.
public protocol WordChecker: Sendable {
    /// - Parameter turns: one channel's lines in start order.
    /// - Parameter terms: names and words that may be said in it.
    /// - Parameter mayAdd: whether speech that `turns` lacks was missed. It
    ///   wasn't where lines were taken out on purpose.
    func check(_ turns: [SpeakerTurn], against hearings: [SecondHearing], terms: [String],
               mayAdd: Bool) async throws -> WordCheck
}
