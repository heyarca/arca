import XCTest
@testable import NotchCore

// The panel's main chat, workers and to-dos, and the messages the hub added to the pipe.
final class HubTests: XCTestCase {
    private let now = parseDate("2026-12-04T12:00:00Z")!
    private let main = String(repeating: "a", count: 64)

    private func rows(_ json: String) -> [ThreadRow] { decodeThreads(Data(json.utf8))! }

    func testMainChatShowsItsLastLineAndLeavesTheWorkers() {
        let threads = rows("""
        [{"id":"\(main)","title":"Main","status":"running","lastLine":"wussup let's make a new one"},
         {"id":"w1","status":"running","lastActivity":"2026-12-04T11:59:00Z"},
         {"id":"w2","pendingRuntimeRequest":{"kind":"user_input"}}]
        """)
        let snap = snapshot(threads: threads, mainId: main, capture: nil, notes: nil, share: nil, now: now)
        XCTAssertEqual(snap.main, MainChat(id: main, title: "Main", lastLine: "wussup let's make a new one", status: .working))
        XCTAssertEqual(snap.runs.map(\.id), ["w2", "w1"], "needs-you first, and the main chat is not a worker")
        // The main chat still counts toward the face.
        XCTAssertEqual(snap.busy, 2)
        // No main chat chosen, or not in the list: no row.
        XCTAssertNil(snapshot(threads: threads, capture: nil, notes: nil, share: nil, now: now).main)
        XCTAssertNil(snapshot(threads: threads, mainId: String(repeating: "b", count: 64), capture: nil, notes: nil, share: nil, now: now).main)
    }

    func testAtMostFiveWorkers() {
        let threads = rows("[" + (0..<9).map { #"{"id":"w\#($0)","status":"running","lastActivity":"2026-12-04T11:5\#($0):00Z"}"# }.joined(separator: ",") + "]")
        let snap = snapshot(threads: threads, capture: nil, notes: nil, share: nil, now: now)
        XCTAssertEqual(snap.runs.map(\.id), ["w8", "w7", "w6", "w5", "w4"])
        XCTAssertEqual(snap.busy, 9)
    }

    func testTodosOrderOverdueThenDueThenNewestAndStopAtFive() throws {
        let asks = try JSONDecoder().decode([AskRow].self, from: Data("""
        [{"id":"a1","threadId":"t1","messageId":"m","action":"Send the deck","doneWhen":"","quote":"","state":"open","evidence":null,"reason":null,"dueLocalDate":null,"createdAt":5,"overdue":false},
         {"id":"a2","threadId":"t2","messageId":"m","action":"Book the room","doneWhen":"","quote":"","state":"deferred","evidence":null,"reason":"later","dueLocalDate":"2026-12-06","createdAt":1,"overdue":false},
         {"id":"a3","threadId":"t3","messageId":"m","action":"Old news","doneWhen":"","quote":"","state":"kept","evidence":null,"reason":null,"dueLocalDate":null,"createdAt":9,"overdue":false},
         {"id":"a4","threadId":"t4","messageId":"m","action":"Pay the invoice","doneWhen":"","quote":"","state":"open","evidence":null,"reason":null,"dueLocalDate":"2026-12-01","createdAt":2,"overdue":true}]
        """.utf8))
        let index = try JSONDecoder().decode(PromiseIndex.self, from: Data("""
        {"ownerId":"me","entries":[],"memoryCount":0,"decisions":[],"promises":[
         {"id":"p1","promisorId":"me","beneficiaryId":"jun","projectIds":[],"action":"Share notes with Jun","status":"open","dueAt":null,"dueLocalDate":"2026-12-04","dueTimezone":null,"source":{"threadId":null,"occurredAt":3}},
         {"id":"p2","promisorId":"jun","beneficiaryId":"me","projectIds":[],"action":"Jun's promise","status":"open","dueAt":null,"dueLocalDate":null,"dueTimezone":null,"source":null},
         {"id":"p3","promisorId":"me","beneficiaryId":"me","projectIds":[],"action":"Done already","status":"done","dueAt":null,"dueLocalDate":null,"dueTimezone":null,"source":null},
         {"id":"p4","promisorId":"me","beneficiaryId":"me","projectIds":[],"action":"Call the bank","status":"open","dueAt":\(now.timeIntervalSince1970 * 1000 - 60_000),"dueLocalDate":null,"dueTimezone":null,"source":{"threadId":"t9","occurredAt":4}},
         {"id":"p5","promisorId":"me","beneficiaryId":"me","projectIds":[],"action":"Water plants","status":"open","dueAt":null,"dueLocalDate":null,"dueTimezone":null,"source":null}]}
        """.utf8))
        let list = todos(asks: asks, index: index, now: now)
        XCTAssertEqual(list.map(\.title), ["Pay the invoice", "Call the bank", "Share notes with Jun", "Book the room", "Send the deck"])
        XCTAssertEqual(list.count, maxTodos)
        XCTAssertEqual(list[1].threadId, "t9")
        XCTAssertTrue(list[1].overdue, "a due instant in the past is overdue")
        XCTAssertNil(list[2].threadId, "a promise from a meeting opens Actions")
        // A row checked off here leaves at once, and the next one moves up.
        XCTAssertEqual(todos(asks: asks, index: index, done: ["ask:a4"], now: now).map(\.id), ["p4", "p1", "a2", "a1", "p5"])
        XCTAssertEqual(todos(asks: [], index: nil, now: now), [])
    }

    func testMainMessageBodyMatchesTheComposer() throws {
        let id = "0f8fad5b-d9cb-469f-a165-70867728950e"
        let idle = try XCTUnwrap(mainMessageBody(text: "  hi Arca \n", messageId: id, busy: false))
        XCTAssertEqual(String(decoding: idle, as: UTF8.self), #"{"messageId":"0f8fad5b-d9cb-469f-a165-70867728950e","selection":{"captain":true},"text":"hi Arca"}"#)
        let queued = try XCTUnwrap(mainMessageBody(text: "next", messageId: id, busy: true))
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: queued) as? [String: Any])
        XCTAssertEqual((object["dispatchMode"] as? [String: String])?["type"], "queue_after_active")
        XCTAssertNil(mainMessageBody(text: "   ", messageId: id, busy: false))
        XCTAssertNil(mainMessageBody(text: String(repeating: "x", count: 9000), messageId: id, busy: false))
    }

    func testInboundHubMessages() {
        XCTAssertEqual(readInbound(#"{"type":"main","id":"\#(main)"}"#), .main(main))
        XCTAssertEqual(readInbound(#"{"type":"main","id":"import:codex:abc-1"}"#), .main("import:codex:abc-1"))
        XCTAssertEqual(readInbound(#"{"type":"main","id":null}"#), .main(nil))
        XCTAssertNil(readInbound(#"{"type":"main","id":"../etc"}"#))
        XCTAssertNil(readInbound(#"{"type":"main","id":7}"#))
        XCTAssertEqual(readInbound(#"{"type":"talk","phase":"listening"}"#), .talk(.listening))
        XCTAssertEqual(readInbound(#"{"type":"talk","phase":"idle"}"#), .talk(.idle))
        XCTAssertNil(readInbound(#"{"type":"talk","phase":"singing"}"#))
        XCTAssertEqual(readInbound(#"{"type":"record-answered","refusal":"microphoneBusy"}"#), .recordAnswered(.microphoneBusy))
        XCTAssertEqual(readInbound(#"{"type":"record-answered","refusal":null}"#), .recordAnswered(nil))
        // A recording that already runs, or a start that was taken back, is nothing to complain about.
        XCTAssertEqual(readInbound(#"{"type":"record-answered","refusal":"alreadyRecording"}"#), .recordAnswered(nil))
        XCTAssertEqual(readInbound(#"{"type":"snapshot","path":"/tmp/t.png","talk":true}"#), .snapshot(path: "/tmp/t.png", expanded: false, talk: true))
        XCTAssertTrue(TalkPhase.speaking.live)
        XCTAssertFalse(TalkPhase.error.live)
    }

    func testOutboundHubLines() {
        XCTAssertEqual(Outbound.record(start: true).line, #"{"action":"start","type":"record"}"#)
        XCTAssertEqual(Outbound.record(start: false).line, #"{"action":"stop","type":"record"}"#)
        XCTAssertEqual(Outbound.startTalk.line, #"{"type":"start-talk"}"#)
        XCTAssertEqual(Outbound.stopTalk.line, #"{"type":"stop-talk"}"#)
        XCTAssertEqual(Outbound.openActions.line, #"{"type":"open-actions"}"#)
    }

    func testHubCopy() {
        let ko = Copy(korean: true), en = Copy(korean: false)
        XCTAssertEqual(ko.mainChat, "메인 채팅")
        XCTAssertEqual(en.talkPhase(.listening), "Listening")
        let failures: [RecordFailure] = [.microphoneDenied, .microphoneMissing, .microphoneBusy, .startFailed]
        for copy in [ko, en] { XCTAssertEqual(Set(failures.map(copy.recordFailed)).count, failures.count) }
        XCTAssertEqual(ko.hint(.microphoneSilent).what, "마이크에서 소리가 들어오지 않아요")
        XCTAssertEqual(en.hint(.microphoneSilent).help, "Unmute it, or open your MacBook if it is closed")
        XCTAssertEqual(en.hint(.microphoneOnly).what, "Recording the microphone only")
        XCTAssertEqual(ko.due("2026-12-05"), "12/5")
        XCTAssertEqual(en.due("2026-12-05"), "Dec 5")
        XCTAssertTrue(validThreadId(main))
        XCTAssertFalse(validThreadId("import:grok:abc"))
    }
}
