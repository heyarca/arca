import Foundation
import XCTest
import ArcaVoiceKit

final class PhoneWorkStepsTests: XCTestCase {
    // A relay snapshot message as the Mac sends it: unknown keys must not break decoding.
    private let message = Data("""
    {"id":"a","role":"assistant","text":"Done","workSteps":{"count":33,"steps":[
      {"type":"file_search","detail":"src/x.ts"},
      {"type":"command_execution","detail":"pnpm test"},
      {"type":"todo_list","detail":""},
      {"type":"brand_new","detail":"x"}]},"somethingNew":true}
    """.utf8)

    private struct Message: Decodable { let id: String; let workSteps: PhoneWorkSteps? }

    func testDecodesTheRelayPayloadAndCapsTheList() throws {
        ArcaLanguageResolver.apply(.korean)
        let work = try XCTUnwrap(JSONDecoder().decode(Message.self, from: message).workSteps)
        XCTAssertEqual(work.title, "작업 33단계")
        XCTAssertEqual(work.hidden, 29)
        XCTAssertEqual(work.hiddenLabel, "외 29개")
        XCTAssertEqual(work.steps.map(\.line), ["파일 검색 src/x.ts", "명령 실행 pnpm test", "할 일 정리", "x"])
    }

    func testCopyFollowsTheSystemLanguage() throws {
        let one = PhoneWorkSteps(count: 1, steps: [.init(type: "command_execution", detail: "ls")])
        ArcaLanguageResolver.apply(.english)
        XCTAssertEqual(one.title, "1 step")
        XCTAssertNil(one.hiddenLabel)
        XCTAssertEqual(one.steps[0].line, "Ran command ls")
        XCTAssertEqual(PhoneWorkSteps(count: 31, steps: []).hiddenLabel, "+31 more")
    }

    func testOlderMacsSendNoWorkSteps() throws {
        let old = Data(#"{"id":"a","role":"assistant","text":"Hi"}"#.utf8)
        XCTAssertNil(try JSONDecoder().decode(Message.self, from: old).workSteps)
    }
}
