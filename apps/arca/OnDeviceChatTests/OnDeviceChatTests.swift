import FoundationModels
import XCTest

final class OnDeviceChatTests: XCTestCase {
    func testRoutingRequiresAnOnlineRelayHost() {
        XCTAssertEqual(PhoneChatRoute(connectedHost: "mac-1", onlineHosts: ["mac-1"]), .mac("mac-1"))
        XCTAssertEqual(PhoneChatRoute(connectedHost: nil, onlineHosts: ["mac-1"]), .iPhone)
        XCTAssertEqual(PhoneChatRoute(connectedHost: "mac-1", onlineHosts: ["mac-2"]), .iPhone)
        XCTAssertEqual(PhoneChatRoute(connectedHost: "mac-1", onlineHosts: []), .iPhone)
    }

    func testExistingIPhoneChatAndImageSendsDoNotLookUpAMac() {
        XCTAssertFalse(PhoneChatRoute.shouldLookUpMac(isOnDeviceConversation: true, hasImage: false))
        XCTAssertFalse(PhoneChatRoute.shouldLookUpMac(isOnDeviceConversation: false, hasImage: true))
        XCTAssertTrue(PhoneChatRoute.shouldLookUpMac(isOnDeviceConversation: false, hasImage: false))
    }

    @MainActor
    func testCloudKeyUsesCloudWithoutEnrollment() async {
        let model = await PhoneChatRoute.model(allowsCloud: true, hasModelKey: { true }) {
            XCTFail("An existing model key should skip enrollment")
        }
        XCTAssertEqual(model, .cloud)
    }

    @MainActor
    func testPhotoInAnUnlinkedPhoneChatUsesCloud() async {
        XCTAssertFalse(PhoneChatRoute.usesMacThread(isShowingMac: false, hasImage: true))
        XCTAssertFalse(PhoneChatRoute.usesMacThread(isShowingMac: true, hasImage: true))
        XCTAssertTrue(PhoneChatRoute.usesMacThread(isShowingMac: true, hasImage: false))
        let model = await PhoneChatRoute.model(allowsCloud: true, hasModelKey: { true }) {
            XCTFail("An existing model key should skip enrollment")
        }
        XCTAssertEqual(model, .cloud)
    }

    @MainActor
    func testFirstSendEnrollsThenUsesCloud() async {
        var hasGrant = false
        let model = await PhoneChatRoute.model(allowsCloud: true, hasModelKey: { hasGrant }) {
            hasGrant = true
        }
        XCTAssertEqual(model, .cloud)
    }

    @MainActor
    func testFailedEnrollmentUsesOnDevice() async {
        var attempted = false
        let model = await PhoneChatRoute.model(allowsCloud: true, hasModelKey: { false }) {
            attempted = true
        }
        XCTAssertTrue(attempted)
        XCTAssertEqual(model, .onDevice)
    }

    @MainActor
    func testLinkedMacKeepsPhoneRepliesOnDevice() async {
        let model = await PhoneChatRoute.model(allowsCloud: false, hasModelKey: { true }) {
            XCTFail("A linked Mac should keep the existing route")
        }
        XCTAssertEqual(model, .onDevice)
    }

    func testOnlyNetworkErrorsFallBackToOnDevice() {
        XCTAssertTrue(PhoneChatRoute.canFallBack(after: URLError(.notConnectedToInternet)))
        XCTAssertTrue(PhoneChatRoute.canFallBack(after: URLError(.networkConnectionLost)))
        XCTAssertTrue(PhoneChatRoute.canFallBack(after: URLError(.timedOut)))
        XCTAssertFalse(PhoneChatRoute.canFallBack(after: URLError(.cancelled)))
        XCTAssertFalse(PhoneChatRoute.canFallBack(after: NSError(domain: "Provider", code: 429)))
    }

    @MainActor
    func testAvailabilityProvidesTheNextStepInBothLanguages() {
        let model = StubModel()
        let chat = OnDeviceChat(model: model)
        XCTAssertNil(chat.unavailableMessage(korean: true))
        XCTAssertNil(chat.unavailableMessage(korean: false))

        let cases: [(SystemLanguageModel.Availability.UnavailableReason, String, String)] = [
            (.deviceNotEligible, "Mac을 연결", "Connect your Mac"),
            (.appleIntelligenceNotEnabled, "Apple Intelligence를 켜", "Turn on Apple Intelligence"),
            (.modelNotReady, "다운로드가 끝나면", "when the download finishes"),
        ]
        for (reason, koreanStep, englishStep) in cases {
            model.availability = .unavailable(reason)
            XCTAssertTrue(chat.unavailableMessage(korean: true)?.contains(koreanStep) == true)
            XCTAssertTrue(chat.unavailableMessage(korean: false)?.contains(englishStep) == true)
        }
    }

    @MainActor
    func testStreamingDeliversCumulativeSnapshots() async throws {
        let chat = OnDeviceChat(model: StubModel())
        var received: [String] = []
        try await chat.stream("Say hello", history: []) { received.append($0) }
        XCTAssertEqual(received, ["Hello", "Hello there."])
    }

    @MainActor
    func testMacWorkRequestsStayLocal() {
        XCTAssertTrue(OnDeviceChat.requiresMac("Run the tests and commit the changes"))
        XCTAssertTrue(OnDeviceChat.requiresMac("이 코드 수정하고 테스트 실행해 줘"))
        XCTAssertTrue(OnDeviceChat.requiresMac("Commit it"))
        XCTAssertFalse(OnDeviceChat.requiresMac("How can I run the tests?"))
        XCTAssertFalse(OnDeviceChat.requiresMac("파스타 레시피 추천해 줘"))
        XCTAssertTrue(PhoneChatStorage.isLocal(PhoneChatStorage.makeID()))
        XCTAssertFalse(PhoneChatStorage.isLocal("legacy"))
        XCTAssertTrue(PhoneChatStorage.isUserRole(PhoneChatStorage.queuedRole))
    }

    @MainActor
    func testRealFrameworkStreamsWhenAvailable() async throws {
        let chat = OnDeviceChat()
        switch SystemLanguageModel.default.availability {
        case .available:
            XCTAssertNil(chat.unavailableMessage(korean: false))
            var reply = ""
            try await chat.stream("Reply with a short greeting in English.", history: []) { reply = $0 }
            XCTAssertFalse(reply.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        case .unavailable(let reason):
            XCTAssertNotNil(chat.unavailableMessage(korean: false), String(describing: reason))
        }
        print("FoundationModels availability: \(SystemLanguageModel.default.availability)")
    }
}

@MainActor
final class OnDeviceMemoryBlockTests: XCTestCase {
    func testMemoryBlockKeepsBrainFirstAndFitsBudget() {
        let block = OnDeviceChat.memoryBlock(facts: (0..<200).map { "사실 \($0) 락인커피" },
                                             brain: "## Essentials\n민성은 Arca를 만든다", bytes: 600)
        XCTAssertTrue(block.hasPrefix("## Essentials"))
        XCTAssertTrue(block.contains("- 사실 0"))
        XCTAssertLessThanOrEqual(block.utf8.count, 600)
        XCTAssertEqual(OnDeviceChat.memoryBlock(facts: [], brain: "  "), "")
    }
}

@MainActor
private final class StubModel: OnDeviceChatModel {
    var availability: SystemLanguageModel.Availability = .available

    func stream(_ text: String, history: [OnDeviceChat.Turn], memory: String, update: (String) -> Void) async throws {
        update("Hello")
        update("Hello there.")
    }
}
