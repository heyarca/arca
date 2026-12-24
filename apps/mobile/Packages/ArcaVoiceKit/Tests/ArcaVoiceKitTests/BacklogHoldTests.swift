import Foundation
import Testing
@testable import ArcaVoiceCore

@Suite struct BacklogHoldTests {
    private let launch = Date(timeIntervalSince1970: 1_800_000_000)
    private var old: Date { launch.addingTimeInterval(-86_400) }

    private func withHold(_ body: (BacklogHold, UserDefaults) throws -> Void) rethrows {
        let suite = "arca-hold-\(UUID().uuidString)"
        defer { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        let defaults = UserDefaults(suiteName: suite)!
        try body(BacklogHold(defaults: defaults), defaults)
    }

    @Test func nothingGoesBeforeTheDecision() {
        withHold { hold, _ in
            #expect(hold.holds("a", createdAt: old))
            #expect(!hold.isHolding)
        }
    }

    @Test func hoursOfOldRecordingsWaitAndNewOnesDoNot() {
        withHold { hold, defaults in
            hold.decide(owedSeconds: 28 * 3600, now: launch)
            // The next launch reads the same answer.
            let next = BacklogHold(defaults: defaults)
            #expect(next.isHolding)
            #expect(next.holds("a", createdAt: old))
            #expect(!next.holds("b", createdAt: launch.addingTimeInterval(60)))
        }
    }

    @Test func aFewMinutesGoWithoutAsking() {
        withHold { hold, _ in
            hold.decide(owedSeconds: BacklogHold.allowance, now: launch)
            #expect(hold.isDecided && !hold.isHolding)
            #expect(!hold.holds("a", createdAt: old))
        }
    }

    /// A backlog that grows later, offline for a week for one, was recorded
    /// under this version and follows its rules.
    @Test func itIsDecidedOnce() {
        withHold { hold, _ in
            hold.decide(owedSeconds: 0, now: launch)
            hold.decide(owedSeconds: 28 * 3600, now: launch.addingTimeInterval(600))
            #expect(!hold.isHolding)
        }
        withHold { hold, _ in
            hold.decide(owedSeconds: 28 * 3600, now: launch)
            hold.decide(owedSeconds: 0, now: launch.addingTimeInterval(600))
            #expect(hold.holds("a", createdAt: old))
        }
    }

    @Test func askingForOneLetsOnlyThatOneThrough() {
        withHold { hold, _ in
            hold.decide(owedSeconds: 28 * 3600, now: launch)
            hold.allow("a")
            hold.allow("c")
            #expect(!hold.holds("a", createdAt: old))
            #expect(!hold.holds("c", createdAt: old))
            #expect(hold.holds("b", createdAt: old))
        }
    }

    @Test func yesReleasesAllOfThem() {
        withHold { hold, _ in
            hold.decide(owedSeconds: 28 * 3600, now: launch)
            hold.release()
            #expect(!hold.holds("a", createdAt: old))
            hold.decide(owedSeconds: 28 * 3600, now: launch)
            #expect(!hold.isHolding)
        }
    }
}
