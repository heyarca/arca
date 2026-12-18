import XCTest
@testable import ArcaMaxKit

final class DerivedTests: XCTestCase {
  func ev(_ id: Int, _ kind: String, _ payload: [String: JSONValue], project: String? = nil, at: String = "") -> MaxEvent {
    MaxEvent(id: id, kind: kind, actor: "x", projectId: project, payload: payload, refs: [], clientId: nil, createdAt: at)
  }
  func testStepLabels() {
    XCTAssertEqual(StepLabel.human("Edit README.md"), "파일 수정 중 · README.md")
    XCTAssertEqual(StepLabel.human("Read /Users/a/ring/bom/BOM.md"), "파일 읽는 중 · BOM.md")
    XCTAssertEqual(StepLabel.human("Bash git ls-files | grep bom"), "폴더 둘러보는 중")
    XCTAssertEqual(StepLabel.human("Bash cat bom/totals.json; echo"), "파일 읽는 중")
    XCTAssertEqual(StepLabel.human("Bash cd /x && FOO=1 git commit -qm hi"), "커밋하는 중")
    XCTAssertEqual(StepLabel.human("Bash ./weird-tool --flag"), "명령 실행 중")
    XCTAssertEqual(StepLabel.human("Bash"), "명령 실행 중")
    XCTAssertEqual(StepLabel.human("init"), "시작하는 중")
    XCTAssertEqual(StepLabel.human("Grep TODO"), "찾는 중 · TODO")
    XCTAssertEqual(StepLabel.human("mcp__aside__exec open"), "도구 쓰는 중")
    XCTAssertEqual(StepLabel.human("BOM 총액은 두 가지 기준으로 나옵니다."), "답 정리 중")
  }
  func testClock() {
    XCTAssertEqual(clock(0), "0:00"); XCTAssertEqual(clock(75), "1:15"); XCTAssertEqual(clock(3725), "1:02:05"); XCTAssertEqual(clock(-3), "0:00")
  }
  func testProjectsInboxAndTimes() {
    var t = Timeline()
    t.apply(ev(1, "user_msg", ["text": .string("BOM 총액")]))
    t.apply(ev(2, "route", ["forId": .number(1), "projectId": .string("ring")], project: "ring"))
    t.apply(ev(3, "worker_started", ["workerId": .string("w1"), "model": .string("sonnet")], project: "ring", at: "2026-11-07T03:30:18.953Z"))
    t.apply(ev(4, "user_msg", ["text": .string("오늘 결재")]))
    t.apply(ev(5, "route", ["forId": .number(4), "projectId": .string("core")], project: "core"))
    let now = parseRelayDate("2026-11-07T03:30:22.953Z")!
    XCTAssertEqual(t.projects(at: now).map(\.id), ["ring", "core"])
    XCTAssertEqual(t.projects(at: now)[0], ProjectSummary(id: "ring", messages: 1, workers: 1, running: 1))
    XCTAssertTrue(t.inbox.isEmpty)
    t.apply(ev(6, "worker_done", ["workerId": .string("w1"), "ok": .bool(true), "text": .string("$62.59\n자세히")], project: "ring", at: "2026-11-07T03:30:31.311Z"))
    t.apply(ev(7, "artifact", ["path": .string("/x/bom/BOM.md")], project: "ring"))
    XCTAssertEqual(t.projects(at: now)[0].running, 0)
    XCTAssertEqual(t.inbox.map(\.title), ["BOM.md", "ring"])
    XCTAssertEqual(t.inbox[1].detail, "$62.59")
    let d = t.workerEnd["w1"]!.timeIntervalSince(t.workerStart["w1"]!)
    XCTAssertEqual(d, 12.358, accuracy: 0.01)
  }

  func testStaleWorkersCountTheSameInChatAndProjects() {
    var t = Timeline()
    let start = parseRelayDate("2026-11-07T03:30:18.953Z")!
    t.apply(ev(1, "worker_started", ["workerId": .string("known")], project: "test", at: "2026-11-07T03:30:18.953Z"))
    t.apply(ev(2, "worker_started", ["workerId": .string("unknown")], project: "test"))
    for (elapsed, running) in [(1799.0, 1), (1800.0, 0)] {
      let now = start.addingTimeInterval(elapsed)
      XCTAssertEqual(t.runningCount(at: now), running)
      XCTAssertEqual(t.projects(at: now).first?.running, running)
      XCTAssertEqual(t.projects(at: now).first?.workers, 2)
    }
  }

  func testEventIntegerConversionRejectsNonIntegersAndOutOfRangeValues() {
    XCTAssertEqual(JSONValue.number(12).int, 12)
    for value in [12.5, Double(Int.max), -Double.greatestFiniteMagnitude, .infinity, .nan] {
      XCTAssertNil(JSONValue.number(value).int)
    }
  }
}
