import Foundation
import Testing
@testable import Capture

@Suite struct RouteChangeCheckTests {
    /// A phone's microphone on a clock that only moves when told to. As on the
    /// phone, rebuilding it takes a moment, cuts the sound off, and is reported
    /// as one more route change.
    private final class Phone: @unchecked Sendable {
        private(set) var now: TimeInterval = 0
        private var due: [(at: TimeInterval, work: @Sendable () -> Void)] = []
        private var soundFrom: TimeInterval? = 0
        private var heard: TimeInterval = 0
        private(set) var rebuilds = 0
        /// Seconds between starting the engine and the first sound.
        var startup: TimeInterval = 0.1

        lazy var check: RouteChangeCheck = RouteChangeCheck(
            after: { [unowned self] delay, work in due.append((now + delay, work)) },
            framesWritten: { [unowned self] in Int64(seconds * 16_000) },
            engineRunning: { [unowned self] in soundFrom != nil },
            rebuild: { [unowned self] in
                rebuilds += 1
                cutOff()
                due.append((now + 0.3, { [unowned self] in
                    soundFrom = now + startup
                    check.routeChanged()
                }))
            })

        /// Seconds of sound in the file.
        var seconds: TimeInterval { heard + max(0, now - (soundFrom ?? now)) }

        func cutOff() {
            heard = seconds
            soundFrom = nil
        }

        func run(for duration: TimeInterval) {
            let end = now + duration
            while let next = due.indices.min(by: { due[$0].at < due[$1].at }), due[next].at <= end {
                let event = due.remove(at: next)
                now = max(now, event.at)
                event.work()
            }
            now = end
        }
    }

    @Test func aRouteChangeThatLeavesTheSoundAloneIsLeftAlone() {
        let phone = Phone()
        for _ in 0..<10 {
            phone.check.routeChanged()
            phone.run(for: 60)
        }
        #expect(phone.rebuilds == 0)
        #expect(phone.seconds == 600)
    }

    /// The loop itself: an hour of talk used to end up as a few minutes.
    @Test func aRebuildDoesNotCallForTheNextOne() {
        let phone = Phone()
        phone.run(for: 1)
        phone.cutOff()
        phone.check.routeChanged()
        phone.run(for: 60 * 60)
        #expect(phone.rebuilds == 1)
        #expect(phone.seconds > 60 * 60 - 2)
    }

    @Test func aSlowBluetoothMicrophoneIsNotRebuiltForever() {
        let phone = Phone()
        phone.startup = 3
        phone.cutOff()
        phone.check.routeChanged()
        phone.run(for: 600)
        #expect(phone.rebuilds <= 4)
        #expect(phone.seconds > 580)

        // Sound came back, so the next loss is noticed as fast as the first.
        phone.cutOff()
        let rebuilds = phone.rebuilds
        phone.check.routeChanged()
        phone.run(for: 0.7)
        #expect(phone.rebuilds == rebuilds + 1)
    }

    @Test func aStreamOfChangesCannotPutOffTheRescue() {
        let phone = Phone()
        phone.cutOff()
        for _ in 0..<5 {
            phone.check.routeChanged()
            phone.run(for: 0.2)
        }
        #expect(phone.rebuilds == 1)
    }
}
