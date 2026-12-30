import ArcaVoiceCore
import Foundation
import Testing
@testable import Capture

@Suite struct MicRecoveryTests {
    /// A phone that is recording, on a clock that only moves when told to. As on
    /// a real one, starting the engine cuts the sound off, takes a moment to
    /// bring it back, and is reported as one more route change.
    private final class Phone: @unchecked Sendable {
        private struct Refused: Error {}

        private(set) var now: TimeInterval = 0
        private var due: [(at: TimeInterval, work: @Sendable () -> Void)] = []

        /// Seconds between starting the engine and the first sound.
        var startup: TimeInterval = 0.1
        /// Starts that bring an engine which runs and delivers nothing.
        var silentStarts = 0
        /// iOS refuses the microphone, as during a call.
        var refuses = false

        private(set) var starts = 0
        private(set) var attempts = 0
        private var engine = 0
        private var engineRuns = true
        private var soundFrom: TimeInterval?
        private var heard: TimeInterval = 0
        /// A buffer from before a cut, delivered after it.
        private var late = 0

        /// What the screen says. A recording starts out as "recording".
        private(set) var shown = CaptureHealth.capturing
        /// Seconds the screen said "recording" without any sound.
        private(set) var wronglyShown: TimeInterval = 0

        private(set) lazy var recovery = MicRecovery(
            after: { [unowned self] delay, work in due.append((now + delay, work)) },
            engineRunning: { [unowned self] in engineRuns },
            buffersArrived: { [unowned self] in Int(seconds * 10 + 0.001) + late },
            startEngine: { [unowned self] in try start() },
            report: { [unowned self] in shown = $0 })

        init(silentAtFirst: Bool = false) {
            recovery.begin()
            if !silentAtFirst { deliver(after: startup) }
        }

        /// Seconds of sound that reached the file.
        var seconds: TimeInterval { heard + max(0, now - (soundFrom ?? now)) }
        var hasSound: Bool { soundFrom.map { $0 <= now } ?? false }

        /// The engine still says it runs, but nothing comes any more.
        func losesSound() {
            heard = seconds
            soundFrom = nil
        }

        func engineStops() {
            losesSound()
            engineRuns = false
        }

        func lateBuffer() { late += 1 }

        private func start() throws {
            attempts += 1
            if refuses { throw Refused() }
            starts += 1
            losesSound()
            engineRuns = true
            after(0.3) { $0.recovery.routeChanged("categoryChange") }
            if silentStarts > 0 { silentStarts -= 1 } else { deliver(after: startup) }
        }

        private func deliver(after delay: TimeInterval) {
            engine += 1
            let id = engine
            soundFrom = now + delay
            after(delay + 0.1) { if $0.engine == id, $0.hasSound { $0.recovery.soundArrived(.capturing) } }
        }

        func after(_ delay: TimeInterval, _ work: @escaping @Sendable (Phone) -> Void) {
            due.append((now + delay, { [unowned self] in work(self) }))
        }

        func run(for duration: TimeInterval) {
            let end = now + duration
            while let next = due.indices.min(by: { due[$0].at < due[$1].at }), due[next].at <= end {
                let event = due.remove(at: next)
                pass(until: event.at)
                event.work()
            }
            pass(until: end)
        }

        private func pass(until time: TimeInterval) {
            guard time > now else { return }
            if shown == .capturing { wronglyShown += soundFrom.map { min(max($0 - now, 0), time - now) } ?? time - now }
            now = time
        }
    }

    @Test func routeChangesThatLeaveTheSoundAloneAreLeftAlone() {
        let phone = Phone()
        for _ in 0..<10 {
            phone.recovery.routeChanged("override")
            phone.run(for: 60)
        }
        for _ in 0..<300 {
            phone.recovery.routeChanged("override")
            phone.run(for: 0.2)
        }
        phone.run(for: 60 * 60)
        #expect(phone.attempts == 0)
        #expect(phone.seconds > 60 * 71 - 1)
        #expect(phone.shown == .capturing)
    }

    /// The loop itself: an hour of talk used to end up as a few minutes.
    @Test func aStartDoesNotCallForTheNextOne() {
        let phone = Phone()
        phone.run(for: 1)
        phone.losesSound()
        phone.recovery.routeChanged("oldDeviceUnavailable")
        phone.run(for: 60 * 60)
        #expect(phone.attempts == 1)
        #expect(phone.seconds > 60 * 60 - 2)
        #expect(phone.shown == .capturing)
    }

    /// The second change of a burst takes the microphone away, or the last
    /// buffer turns up after the notice. Either way sound has arrived since the
    /// route changed, and none comes after it.
    @Test(arguments: [true, false]) func aMicrophoneThatDiesUnderTheLookIsNoticed(byASecondChange: Bool) {
        let phone = Phone()
        phone.run(for: 10)
        if byASecondChange {
            phone.recovery.routeChanged("newDeviceAvailable")
            phone.run(for: 0.3)
            phone.losesSound()
            phone.recovery.routeChanged("routeConfigurationChange")
        } else {
            phone.losesSound()
            phone.recovery.routeChanged("newDeviceAvailable")
            phone.lateBuffer()
        }
        phone.run(for: 60 * 60)
        #expect(phone.attempts == 1)
        #expect(phone.seconds > 60 * 60 + 10 - 4)
    }

    @Test func soundThatStopsWithoutAnyNoticeIsNoticed() {
        let phone = Phone()
        phone.run(for: 10)
        phone.losesSound()
        phone.run(for: 60)
        #expect(phone.attempts == 1)
        #expect(phone.seconds > 70 - 5)
        #expect(phone.shown == .capturing)
    }

    @Test func anEngineThatNeverDeliversIsReplaced() {
        let phone = Phone(silentAtFirst: true)
        phone.run(for: 60)
        #expect(phone.attempts == 1)
        #expect(phone.seconds > 60 - 5)
    }

    /// "Recording" used to come back with every start, for as long as the
    /// microphone stayed dead, and each one put off the notification.
    @Test func recordingIsShownWhenSoundArrivesNotWhenTheEngineStarts() {
        let phone = Phone()
        phone.run(for: 10)
        phone.silentStarts = 4
        phone.losesSound()
        phone.recovery.routeChanged("newDeviceAvailable")
        phone.run(for: 40)
        #expect(phone.starts == 4)
        #expect(phone.wronglyShown < 1)
        #expect(phone.shown == MicCapture.deadInputHealth)

        phone.run(for: 30)
        #expect(phone.starts == 5)
        #expect(phone.shown == .capturing)
        #expect(phone.wronglyShown < 1)
    }

    /// A headset announces itself with several notices, and its microphone can
    /// need seconds. Another start would put it back to zero.
    @Test func connectingBluetoothTakesOneStart() {
        let phone = Phone()
        phone.run(for: 10)
        phone.startup = 3
        phone.recovery.routeChanged("newDeviceAvailable")
        phone.engineStops()
        phone.recovery.engineLost(reason: "format")
        phone.run(for: 0.2)
        phone.recovery.routeChanged("routeConfigurationChange")
        phone.run(for: 60)
        #expect(phone.attempts == 1)
        #expect(phone.seconds > 70 - 4)
    }

    @Test func aMicrophoneSlowerThanTheFirstWaitGetsLongerTheNextTime() {
        let phone = Phone()
        phone.run(for: 10)
        phone.startup = 6
        phone.losesSound()
        phone.recovery.routeChanged("newDeviceAvailable")
        phone.run(for: 60)
        #expect(phone.attempts == 2)
        #expect(phone.shown == .capturing)

        // It works now, so the next loss is dealt with as fast as the first.
        phone.startup = 0.1
        phone.losesSound()
        phone.recovery.routeChanged("oldDeviceUnavailable")
        phone.run(for: 1.2)
        #expect(phone.attempts == 3)
        #expect(phone.hasSound)
    }

    @Test func aStreamOfChangesCannotPutOffTheRescue() {
        let phone = Phone()
        phone.run(for: 10)
        phone.losesSound()
        for _ in 0..<6 {
            phone.recovery.routeChanged("override")
            phone.run(for: 0.2)
        }
        #expect(phone.attempts == 1)
    }

    /// An engine that iOS stops again right after every start.
    @Test func startsThatDoNotHoldGetRarer() {
        let phone = Phone()
        phone.run(for: 10)
        for _ in 0..<6000 {
            if phone.hasSound {
                phone.engineStops()
                phone.recovery.engineLost(reason: "format")
            }
            phone.run(for: 0.1)
        }
        #expect(phone.attempts < 130)
        #expect(phone.attempts > 60)
    }

    /// iOS says when a call begins, and often not when it has ended.
    @Test(arguments: [true, false]) func aCallEndsWithOneStart(andIOSSaysSo: Bool) {
        let phone = Phone()
        phone.run(for: 10)
        phone.refuses = true
        phone.engineStops()
        phone.recovery.interruptionBegan()
        phone.recovery.routeChanged("categoryChange")
        phone.run(for: 60)
        #expect(phone.starts == 0)
        #expect(phone.attempts < 20)
        #expect(phone.shown != .capturing)

        phone.refuses = false
        if andIOSSaysSo { phone.recovery.interruptionEnded() }
        phone.run(for: 5.5)
        #expect(phone.hasSound)
        #expect(phone.shown == .capturing)
        // Nothing that was planned during the call is left over.
        phone.run(for: 60)
        phone.recovery.interruptionEnded()
        phone.run(for: 60)
        #expect(phone.starts == 1)
    }

    /// `ContinuousCapture` opens a new part when this one is declared dead.
    @Test func givesUpAfterMinutesOfRefusedStarts() {
        let phone = Phone()
        phone.run(for: 10)
        phone.refuses = true
        phone.engineStops()
        phone.recovery.interruptionBegan()
        phone.run(for: 4 * 60)
        guard case .interrupted = phone.shown else { Issue.record("gave up too early"); return }
        phone.run(for: 60)
        guard case .stopped = phone.shown else { Issue.record("still trying"); return }
        let attempts = phone.attempts
        phone.recovery.routeChanged("override")
        phone.run(for: 60 * 60)
        #expect(phone.attempts == attempts)

        // Unless the user comes back before it has been closed.
        phone.refuses = false
        phone.recovery.appBecameActive()
        phone.run(for: 1)
        #expect(phone.hasSound)
    }

    @Test func openingTheAppStartsOnlyWhatDoesNotWork() {
        let phone = Phone()
        phone.run(for: 10)
        phone.recovery.appBecameActive()
        phone.run(for: 10)
        #expect(phone.attempts == 0)

        // Just started, and still waiting for its first sound: that is no
        // reason to start it over.
        phone.startup = 2
        phone.losesSound()
        phone.run(for: 3)
        #expect(phone.attempts == 1)
        phone.recovery.appBecameActive()
        phone.run(for: 10)
        #expect(phone.attempts == 1)

        phone.engineStops()
        phone.recovery.appBecameActive()
        #expect(phone.attempts == 2)
    }

    /// The disk refuses it, but sound arrives. Starting over can't help, and
    /// used to be what a full disk looked like: a dead microphone.
    @Test func aFullDiskStartsNothing() {
        let full = CaptureHealth.interrupted(reason: "full")
        let phone = Phone()
        phone.run(for: 10)
        phone.recovery.soundArrived(full)
        for _ in 0..<60 {
            phone.recovery.routeChanged("override")
            phone.run(for: 10)
        }
        #expect(phone.attempts == 0)
        #expect(phone.shown == full)
        phone.recovery.soundArrived(.capturing)
        #expect(phone.shown == .capturing)
    }

    /// A buffer that was already on its way says nothing about the engine that
    /// is about to replace the one it came from.
    @Test func aLateBufferDoesNotCallOffAStart() {
        let phone = Phone()
        phone.run(for: 10)
        phone.engineStops()
        phone.recovery.engineLost(reason: "format")
        phone.recovery.soundArrived(.capturing)
        #expect(phone.shown == .interrupted(reason: "format"))
        phone.run(for: 1)
        #expect(phone.attempts == 1)
    }

    @Test func nothingStartsAfterTheUserStops() {
        let phone = Phone()
        phone.run(for: 10)
        phone.engineStops()
        phone.recovery.engineLost(reason: "format")
        phone.recovery.stop()
        phone.recovery.engineLost(reason: "format")
        phone.recovery.routeChanged("override")
        phone.recovery.interruptionBegan()
        phone.recovery.interruptionEnded()
        phone.recovery.appBecameActive()
        phone.run(for: 60)
        #expect(phone.attempts == 0)
    }
}

@Suite struct SoundWatchTests {
    /// Tenths of a second, as the audio thread delivers them.
    private func hear(_ watch: SoundWatch, _ peak: Float, for seconds: Double, saved: Bool = true)
        -> [(after: Double, news: SoundWatch.News)] {
        (0..<Int((seconds * 10).rounded())).compactMap { i in
            watch.hear(peak: peak, seconds: 0.1, saved: saved).map { (Double(i + 1) / 10, $0) }
        }
    }

    @Test func theFirstSoundIsNewsAndTheRestIsNot() {
        let watch = SoundWatch()
        #expect(hear(watch, 0.2, for: 60).map(\.news) == [.sound])
        #expect(hear(watch, 0, for: 3).isEmpty)
        #expect(hear(watch, 0.2, for: 60).isEmpty)
    }

    /// The warning used to stay for the rest of the recording once the zeros
    /// had lasted twelve seconds.
    @Test func soundAfterALongRunOfZerosIsNewsAgain() throws {
        let watch = SoundWatch()
        _ = hear(watch, 0.2, for: 1)
        let zeros = hear(watch, 0, for: 20)
        #expect(zeros.map(\.news) == [.zeros])
        #expect(abs(try #require(zeros.first).after - SoundWatch.silenceGrace) < 0.2)
        #expect(hear(watch, 0.2, for: 1).map(\.news) == [.sound])
        #expect(hear(watch, 0, for: 20).map(\.news) == [.zeros])
    }

    @Test func zerosFromTheStartAreNotCalledSound() {
        #expect(hear(SoundWatch(), 0, for: 5).isEmpty)
        #expect(hear(SoundWatch(), 0, for: 20).map(\.news) == [.zeros])
    }

    @Test func aFullDiskIsNewsUntilItTakesSoundAgain() {
        let watch = SoundWatch()
        _ = hear(watch, 0.2, for: 1)
        #expect(hear(watch, 0.2, for: 30, saved: false).map(\.news) == [.notSaved])
        #expect(hear(watch, 0.2, for: 30).map(\.news) == [.sound])
    }
}
