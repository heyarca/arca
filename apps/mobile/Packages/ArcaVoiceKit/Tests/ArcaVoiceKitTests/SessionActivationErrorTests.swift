import Foundation
import Testing
@testable import Capture
import ArcaVoiceCore

/// Build 29 showed iOS's raw "Session activation failed" in the record alert.
/// Every refusal must map to a Korean, actionable sentence instead.
@Suite struct SessionActivationErrorTests {
    @Test func callOrPriorityMeansCall() {
        let byCode = CaptureError.sessionUnavailable(code: CaptureError.insufficientPriority, inCall: false)
        let byObserver = CaptureError.sessionUnavailable(code: CaptureError.cannotInterruptOthers, inCall: true)
        for error in [byCode, byObserver] {
            let text = L("통화 중에는 녹음을 시작할 수 없어요. 통화를 마치고 다시 눌러주세요.",
                         "Can't record during a call. Tap again after the call ends.")
            #expect(error.errorDescription == text)
        }
    }

    @Test func busyAndOtherNeverLeakEnglishFrameworkText() {
        for code in [CaptureError.sessionBusy, CaptureError.cannotInterruptOthers, -50] {
            let text = CaptureError.sessionUnavailable(code: code, inCall: false).errorDescription ?? ""
            #expect(!text.isEmpty)
            #expect(!text.contains("Session activation failed"))
        }
    }

    @Test func fourCharCodesMatchAppleConstants() {
        func fourCC(_ s: String) -> Int { Int(s.utf8.reduce(UInt32(0)) { $0 << 8 | UInt32($1) }) }
        #expect(CaptureError.insufficientPriority == fourCC("!pri"))
        #expect(CaptureError.cannotInterruptOthers == fourCC("!int"))
        #expect(CaptureError.sessionBusy == fourCC("!act"))
    }
}
