import XCTest

final class PhoneThreadSectionsTests: XCTestCase {
    private func row(_ id: String, _ project: String? = nil, _ title: String? = nil, _ at: String? = nil) -> RelayThread {
        RelayThread(id: id, title: id, projectId: project, projectTitle: title, updatedAt: at)
    }

    func testProjectsByNameThenOtherChatsLastNewestFirst() {
        let sections = PhoneThreadSections.group([
            row("loose-old", nil, nil, "2026-12-01T08:00:00.000Z"),
            row("b-old", "pb", "Beta", "2026-12-01T09:00:00.000Z"),
            // a project id without a title is no project: one "other" section
            row("orphan", "gone", nil, "2026-12-01T11:00:00Z"),
            row("a-new", "pa", "Alpha", "2026-12-01T10:00:00.000Z"),
            row("b-new", "pb", "Beta", "2026-12-01T12:00:00.000Z"),
            row("blank", "pc", "  ", "2026-12-01T07:00:00.000Z"),
        ])
        XCTAssertEqual(sections.map(\.title), ["Alpha", "Beta", nil])
        XCTAssertEqual(sections.map { $0.threads.map(\.id) }, [["a-new"], ["b-new", "b-old"], ["orphan", "loose-old", "blank"]])
    }

    func testKeepsTheMacOrderWhenUpdatedAtIsMissing() {
        let sections = PhoneThreadSections.group([row("one", "p", "P"), row("two", "p", "P"), row("three", "p", "P", "2026-12-01T10:00:00Z")])
        XCTAssertEqual(sections[0].threads.map(\.id), ["three", "one", "two"])
        XCTAssertEqual(PhoneThreadSections.group([]), [])
    }

    func testOlderMacsPayloadWithoutUpdatedAtStillDecodes() throws {
        let json = #"{"id":"t","title":"Chat","projectId":"p","projectTitle":"P","updatedAt":"2026-12-01T10:00:00Z","future":1}"#
        XCTAssertEqual(try JSONDecoder().decode(RelayThread.self, from: Data(json.utf8)).updatedAt, "2026-12-01T10:00:00Z")
        XCTAssertNil(try JSONDecoder().decode(RelayThread.self, from: Data(#"{"id":"t","title":"Chat"}"#.utf8)).updatedAt)
    }
}
