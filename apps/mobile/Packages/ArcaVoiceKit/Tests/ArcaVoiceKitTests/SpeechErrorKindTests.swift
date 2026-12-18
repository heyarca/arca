import Foundation
import Testing
@testable import Transcribe

@Suite struct SpeechErrorKindTests {
    @Test func noSpeechAndCancelAreSilent() {
        #expect(SpeechErrorKind.classify(domain: "kAFAssistantErrorDomain", code: 1110) == .silent)
        #expect(SpeechErrorKind.classify(domain: "kAFAssistantErrorDomain", code: 216) == .silent)
        #expect(SpeechErrorKind.classify(domain: "kAFAssistantErrorDomain", code: 209) == .silent)
        #expect(SpeechErrorKind.classify(domain: "kLSRErrorDomain", code: 301) == .silent)
    }

    @Test func serviceHiccupsRetry() {
        for code in [1100, 1101, 1107, 203, 1700] {
            #expect(SpeechErrorKind.classify(domain: "kAFAssistantErrorDomain", code: code) == .transient)
        }
        #expect(SpeechErrorKind.classify(domain: "SFSpeechErrorDomain", code: 1) == .transient)
    }

    @Test func onlyDictationOffIsPermission() {
        #expect(SpeechErrorKind.classify(domain: "kLSRErrorDomain", code: 201) == .permission)
        #expect(SpeechErrorKind.classify(domain: "kLSRErrorDomain", code: 102) == .onDeviceUnavailable)
        #expect(SpeechErrorKind.classify(domain: "kAFAssistantErrorDomain", code: 4) == .other)
        #expect(SpeechErrorKind.classify(domain: NSURLErrorDomain, code: 1110) == .other)
    }

    @Test func readsNSErrorDomainAndCode() {
        let error = NSError(domain: "kAFAssistantErrorDomain", code: 1110)
        #expect(SpeechErrorKind.classify(error) == .silent)
    }
}
