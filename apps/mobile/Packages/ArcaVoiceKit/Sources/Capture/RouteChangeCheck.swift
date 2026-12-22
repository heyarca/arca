import Foundation

/// Whether a route change cut the microphone off, or only changed the route.
///
/// Every change used to be answered by claiming the session again and
/// rebuilding the engine. Claiming the session is itself a route change, so
/// each rebuild called for the next one until the user pressed stop, and
/// almost no sound reached the file. What counts is whether sound still
/// arrives.
///
/// Not thread-safe: call it where `after` runs its work.
final class RouteChangeCheck: @unchecked Sendable {
    typealias After = (TimeInterval, @escaping @Sendable () -> Void) -> Void

    private let settle: TimeInterval
    private let after: After
    private let framesWritten: () -> Int64
    private let engineRunning: () -> Bool
    private let rebuild: () -> Void
    private var waiting = false
    private var fruitlessRebuilds = 0

    init(settle: TimeInterval = 0.6, after: @escaping After, framesWritten: @escaping () -> Int64,
         engineRunning: @escaping () -> Bool, rebuild: @escaping () -> Void) {
        self.settle = settle
        self.after = after
        self.framesWritten = framesWritten
        self.engineRunning = engineRunning
        self.rebuild = rebuild
    }

    func routeChanged() {
        // The first change of a burst sets the time. If each one put it off, a
        // steady stream of them would leave a dead microphone dead.
        guard !waiting else { return }
        waiting = true
        let before = framesWritten()
        // Longer after each rebuild that brought no sound: a Bluetooth
        // microphone can need seconds, and another rebuild starts it over.
        after(settle * pow(2, Double(min(fruitlessRebuilds, 4)))) { [self] in
            waiting = false
            if engineRunning(), framesWritten() > before {
                fruitlessRebuilds = 0
            } else {
                fruitlessRebuilds += 1
                rebuild()
            }
        }
    }
}
