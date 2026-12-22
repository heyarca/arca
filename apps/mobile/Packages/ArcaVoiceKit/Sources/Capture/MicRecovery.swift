import Foundation
import ArcaVoiceCore

/// Keeps sound coming from the microphone for as long as a recording runs.
///
/// An engine that says it is running proves nothing: it can run for an hour
/// without delivering a sample while the screen counts on. So this keeps asking
/// whether sound still arrives, and starts the engine again when it doesn't.
///
/// A route change can't be answered with a start. Starting claims the session,
/// which is itself a route change, so every start called for the next one until
/// the user pressed stop, and only pieces of the recording were left. It just
/// makes the next look come sooner. And whatever asks for them, starts get
/// rarer until one of them brings sound that lasts.
///
/// It reports that a recording is interrupted. That it goes on is for the sound
/// to say (`soundArrived`), not for an engine that started.
///
/// There is no audio code in here, so tests can run an hour of it on a clock of
/// their own. Not thread-safe: call it where `after` runs its work.
final class MicRecovery: @unchecked Sendable {
    typealias After = (TimeInterval, @escaping @Sendable () -> Void) -> Void

    private enum Step {
        /// Not recording, or given up.
        case none
        /// See whether sound has arrived since.
        case look(since: Int)
        /// The same, but the engine was just started or the route just changed.
        /// More route changes neither put this off nor bring it forward.
        case decide(since: Int)
        case start
    }

    static let lookInterval: TimeInterval = 2
    static let routeSettle: TimeInterval = 0.6
    /// How long a started engine has for its first sound. A Bluetooth
    /// microphone can need seconds, and another start puts it back to zero, so
    /// later starts get up to four times as long.
    static let firstSoundGrace: TimeInterval = 4
    /// Several notices about one physical event become one start.
    static let debounce: TimeInterval = 0.3
    static let maxDelay: TimeInterval = 5
    /// iOS often doesn't say when a call has ended, so a start is tried without
    /// waiting for that. Until then iOS refuses it, which harms nobody.
    static let interruptionPause: TimeInterval = 1
    /// About 4.5 minutes of refused starts before this capture is declared dead.
    /// `ContinuousCapture` then opens a fresh one into the same recording, so
    /// this ends a part, never the recording.
    static let maxTries = 56

    private let after: After
    private let engineRunning: () -> Bool
    private let buffersArrived: () -> Int
    private let startEngine: () throws -> Void
    private let report: (CaptureHealth) -> Void

    /// Between `begin()` and `stop()`. Nothing is started outside of that.
    private(set) var active = false
    private var step = Step.none
    private var stepID = 0
    /// Starts since sound last kept coming.
    private var tries = 0

    /// `buffersArrived` counts what the microphone delivers, saved or not:
    /// a full disk must not look like a dead microphone.
    init(after: @escaping After, engineRunning: @escaping () -> Bool, buffersArrived: @escaping () -> Int,
         startEngine: @escaping () throws -> Void, report: @escaping (CaptureHealth) -> Void) {
        self.after = after
        self.engineRunning = engineRunning
        self.buffersArrived = buffersArrived
        self.startEngine = startEngine
        self.report = report
    }

    // MARK: - What happens to a recording

    /// The engine was started for a new recording.
    func begin() {
        active = true
        waitForFirstSound()
    }

    func stop() {
        active = false
        plan(.none)
    }

    /// Sound arrives, and `health` is what to tell the user about it: it can be
    /// nothing but zeros, or fail to be saved.
    func soundArrived(_ health: CaptureHealth) {
        switch step {
        case .look: break
        case .decide: keepLooking()
        // A buffer that was already on its way doesn't call off a start.
        case .none, .start: return
        }
        report(health)
    }

    func routeChanged(_ what: String) {
        guard case .look = step else { return }
        CaptureTrace.log("mic: route changed (\(what)) — looking for sound")
        plan(.decide(since: buffersArrived()), in: Self.routeSettle)
    }

    /// The engine stopped itself or was thrown away.
    func engineLost(reason: String) {
        guard active else { return }
        startSoon(.interrupted(reason: reason))
    }

    /// A call, Siri or another app took the microphone.
    func interruptionBegan() {
        guard active else { return }
        report(.interrupted(reason: L("통화나 Siri가 마이크를 쓰고 있어요. 끝나면 이어서 녹음해요.",
                                      "A call or Siri is using the microphone. Recording continues when it ends.")))
        if case .start = step { return }
        plan(.start, in: Self.interruptionPause)
    }

    func interruptionEnded() {
        // A start may have come through before this notice did.
        guard active, !engineRunning() else { return }
        startNow()
    }

    /// Coming back to the app is the one moment iOS always lets a recording
    /// reclaim the microphone, and the user is looking at one that should run.
    func appBecameActive() {
        guard active, !engineRunning() || startsBringNoSound else { return }
        CaptureTrace.log("mic: app became active without sound")
        startNow()
    }

    /// Now is a good moment, so no waiting.
    func startNow() {
        guard active else { return }
        tries = 0
        start()
    }

    // MARK: - What to do about it

    /// One thing is planned at a time. Planning the next drops it.
    private func plan(_ next: Step, in delay: TimeInterval = 0) {
        step = next
        stepID += 1
        if case .none = next { return }
        let id = stepID
        after(delay) { [weak self] in self?.carryOut(id) }
    }

    private func carryOut(_ id: Int) {
        guard id == stepID else { return }
        switch step {
        case .none: break
        case .start: start()
        case .look(let before):
            guard hasSound(since: before) else { return noSound() }
            tries = 0
            keepLooking()
        case .decide(let before):
            guard hasSound(since: before) else { return noSound() }
            keepLooking()
        }
    }

    private func hasSound(since before: Int) -> Bool {
        engineRunning() && buffersArrived() > before
    }

    private func keepLooking() {
        plan(.look(since: buffersArrived()), in: Self.lookInterval)
    }

    private func noSound() {
        CaptureTrace.log("mic: no sound arrives (engine running: \(engineRunning()), starts so far: \(tries))")
        startSoon(tries > 1 ? MicCapture.deadInputHealth : .interrupted(reason: L(
            "마이크에서 소리가 오지 않아서 다시 연결하고 있어요.",
            "No sound is coming from the microphone. Reconnecting it.")))
    }

    private var startsBringNoSound: Bool {
        if case .decide = step { tries > 1 } else { false }
    }

    private var delay: TimeInterval { min(Self.maxDelay, Self.debounce * pow(2, Double(tries))) }

    private func startSoon(_ health: CaptureHealth) {
        if case .start = step { return }
        report(health)
        plan(.start, in: delay)
    }

    private func start() {
        // Whatever else was planned was waiting for this.
        plan(.none)
        tries += 1
        do {
            try startEngine()
            CaptureTrace.log("mic: engine started again (try \(tries)), same file, waiting for sound")
            waitForFirstSound()
        } catch {
            guard tries < Self.maxTries else {
                CaptureTrace.log("mic: gave up after \(tries) starts — \(error)")
                report(.stopped(reason: L("마이크를 다시 열지 못했어요 (\(error.localizedDescription))",
                                          "Couldn't reopen the microphone (\(error.localizedDescription))")))
                return
            }
            CaptureTrace.log("mic: start \(tries) failed (\(error)), next in \(delay)s")
            plan(.start, in: delay)
        }
    }

    private func waitForFirstSound() {
        let doublings = min(max(tries - 1, 0), 2)
        plan(.decide(since: buffersArrived()), in: Self.firstSoundGrace * pow(2, Double(doublings)))
    }
}
