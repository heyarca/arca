import Foundation
import XCTest
import ArcaVoiceKit

final class PhoneChangedFilesTests: XCTestCase {
    // A relay snapshot message as the Mac sends it: unknown keys must not break decoding.
    private let message = Data("""
    {"id":"a","role":"assistant","text":"Done","changedFiles":{"count":53,"files":[
      {"path":"src/lib/relay.rs","additions":12,"deletions":3},
      {"path":"README.md","additions":0,"deletions":7}]},"somethingNew":true}
    """.utf8)

    private struct Message: Decodable { let id: String; let changedFiles: PhoneChangedFiles? }

    func testDecodesTheRelayPayloadAndRendersRows() throws {
        ArcaLanguageResolver.apply(.english)
        let changed = try XCTUnwrap(JSONDecoder().decode(Message.self, from: message).changedFiles)
        XCTAssertEqual(changed.count, 53)
        XCTAssertEqual(changed.title, "53 files changed")
        XCTAssertEqual(changed.hidden, 51)
        XCTAssertEqual(changed.hiddenLabel, "and 51 more")
        let first = changed.files[0]
        XCTAssertEqual([first.name, first.folder, first.added, first.removed], ["relay.rs", "src/lib", "+12", "\u{2212}3"])
        XCTAssertEqual(changed.files[1].folder, "")
    }

    func testCopyFollowsTheSystemLanguage() throws {
        let one = PhoneChangedFiles(count: 1, files: [.init(path: "a.rs", additions: 1, deletions: 0)])
        ArcaLanguageResolver.apply(.korean)
        XCTAssertEqual(one.title, "바뀐 파일 1개")
        XCTAssertNil(one.hiddenLabel)
        ArcaLanguageResolver.apply(.english)
        XCTAssertEqual(one.title, "1 file changed")
    }

    func testOlderMacsSendNoChangedFiles() throws {
        let old = Data(#"{"id":"a","role":"assistant","text":"Hi"}"#.utf8)
        XCTAssertNil(try JSONDecoder().decode(Message.self, from: old).changedFiles)
    }
}
