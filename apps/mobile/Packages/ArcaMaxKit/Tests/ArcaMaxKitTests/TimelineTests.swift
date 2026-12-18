import XCTest
@testable import ArcaMaxKit

final class TimelineTests: XCTestCase {
  func ev(_ id: Int, _ kind: String, _ payload: [String: JSONValue], project: String? = nil) -> MaxEvent {
    MaxEvent(id: id, kind: kind, actor: "x", projectId: project, payload: payload, refs: [], clientId: nil, createdAt: "")
  }
  func testAckRouteAndWorkerFold() {
    var t = Timeline()
    t.apply(ev(1, "user_msg", ["text": .string("반지 빌드")]))
    t.apply(ev(2, "ack", ["forId": .number(1)]))
    t.apply(ev(3, "route", ["forId": .number(1), "projectId": .string("ring")], project: "ring"))
    t.apply(ev(4, "worker_started", ["workerId": .string("w1"), "model": .string("sonnet")], project: "ring"))
    t.apply(ev(5, "worker_step", ["workerId": .string("w1"), "step": .object(["kind": .string("tool"), "name": .string("Edit"), "summary": .string("README.md")])], project: "ring"))
    t.apply(ev(6, "worker_done", ["workerId": .string("w1"), "ok": .bool(true), "text": .string("끝")], project: "ring"))
    XCTAssertEqual(t.items.count, 2)
    guard case let .user(_, text, acked, project) = t.items[0] else { return XCTFail() }
    XCTAssertEqual(text, "반지 빌드"); XCTAssertTrue(acked); XCTAssertEqual(project, "ring")
    guard case let .worker(_, _, _, steps, done, ok, summary) = t.items[1] else { return XCTFail() }
    XCTAssertEqual(steps, ["Edit README.md"]); XCTAssertTrue(done); XCTAssertEqual(ok, true); XCTAssertEqual(summary, "끝")
  }
  func testDuplicateEventIgnored() {
    var t = Timeline()
    t.apply(ev(1, "user_msg", ["text": .string("a")])); t.apply(ev(1, "user_msg", ["text": .string("a")]))
    XCTAssertEqual(t.items.count, 1)
  }
}

final class RelayDateTests: XCTestCase {
  func testParsesFractionalSeconds() {
    XCTAssertNotNil(parseRelayDate("2026-11-06T18:52:44.398Z"))
    XCTAssertNotNil(parseRelayDate("2026-11-06T18:52:44Z"))
  }
}
