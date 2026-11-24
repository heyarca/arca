import Foundation
import Testing
@testable import ArcaVoiceCore

struct LibraryDurationTests {
    private static let cases: [(seconds: Double, en: String, ko: String)] = [
        (0, "0 min", "0분"), (12, "<1 min", "1분 미만"), (59.4, "<1 min", "1분 미만"),
        (60, "1 min", "1분"), (420, "7 min", "7분"), (1100, "18 min", "18분"),
        (3580, "1 h", "1시간"), (4320, "1 h 12 min", "1시간 12분"), (7500, "2 h 5 min", "2시간 5분"),
    ]

    @Test func formatsMinutesHoursAndUnderAMinute() {
        for item in Self.cases {
            #expect(LibraryDuration.short(item.seconds, korean: false) == item.en, "\(item.seconds)s")
            #expect(LibraryDuration.short(item.seconds, korean: true) == item.ko, "\(item.seconds)s")
        }
    }

    @Test func rejectsBadInput() {
        #expect(LibraryDuration.short(-5, korean: false) == "0 min")
        #expect(LibraryDuration.short(.nan, korean: false) == "0 min")
    }
}
