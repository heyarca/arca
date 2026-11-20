import Foundation
import Testing
import ArcaVoiceKit

/// "ARCA한테 시키기" relay contract: the Mac mini pickup takes open `arca:*`
/// tasks, and a non-empty rationale keeps the Mac app's agent off them.
@Suite struct MacMiniHandoffTests {
    @Test func handToMacMiniMarksSourceStateAndRationale() {
        let task = TodoTask(title: "견적서 정리", source: "meeting:ABC")
        task.state = .open
        #expect(!task.isMacMiniHandoff)

        task.handToMacMini()
        #expect(task.sourceRaw == "arca:meeting:ABC")
        #expect(task.state == .open)
        #expect(!task.autonomyRationale.isEmpty)
        #expect(task.isMacMiniHandoff)
        #expect(task.isHandoffInFlight)

        // Idempotent: no double prefix.
        task.handToMacMini()
        #expect(task.sourceRaw == "arca:meeting:ABC")
    }

    @Test func inFlightEndsWhenTheMacMiniLandsIt() {
        let task = TodoTask(title: "t", source: "arca:test")
        for state in [TaskState.open, .running, .tossed] {
            task.state = state
            #expect(task.isHandoffInFlight)
        }
        for state in [TaskState.done, .needsUser, .failed, .trashed] {
            task.state = state
            #expect(!task.isHandoffInFlight)
        }
    }

    /// Every Mac mini writeback must outrank the phone's `open`/`running`, or
    /// the relay merge would put the card back to "보냄".
    @Test func macMiniStatesOutrankThePhonesCopy() {
        #expect(TodoTask.rank(of: .running) > TodoTask.rank(of: .open))
        for landed in [TaskState.done, .needsUser, .failed] {
            #expect(TodoTask.rank(of: landed) > TodoTask.rank(of: .running))
        }
    }

    @Test func wireRoundTripKeepsTheContract() throws {
        let task = TodoTask(title: "t", source: "meeting:X")
        task.handToMacMini()
        let encoder = JSONEncoder(); encoder.dateEncodingStrategy = .iso8601
        let decoder = JSONDecoder(); decoder.dateDecodingStrategy = .iso8601
        let wire = try decoder.decode(TaskWire.self, from: encoder.encode(TaskWire(task)))
        #expect(wire.sourceRaw == "arca:meeting:X")
        #expect(wire.stateRaw == "open")
        #expect(!wire.autonomyRationale.isEmpty)
    }
}
