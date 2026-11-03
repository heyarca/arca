import Foundation
import Testing
@testable import Store

@Suite struct TodayDigestTests {
    let now = Date(timeIntervalSince1970: 1_793_000_000)

    @Test func onlyTodayInOrderWithMergedFacts() {
        let cal = Calendar(identifier: .gregorian)
        let yesterday = now.addingTimeInterval(-86_400)
        let d = TodayDigest(entries: [
            .init(title: "오후 회의", createdAt: now, summaryMarkdown: "## 요약\n- **출시일**을 11월로 미뤘어요",
                  decisions: ["출시 11월"], actionItems: ["QA 일정 잡기 (@민)"], participants: ["민", "지수"]),
            .init(title: "아침 회의", createdAt: now.addingTimeInterval(-3_600), summaryMarkdown: nil,
                  decisions: ["출시 11월"], actionItems: [], participants: ["지수"]),
            .init(title: "어제", createdAt: yesterday, summaryMarkdown: "x", decisions: ["old"], actionItems: [], participants: []),
        ], now: now, owner: "민", calendar: cal)
        #expect(d.meetings.map(\.title) == ["아침 회의", "오후 회의"])
        #expect(d.meetings[0].line == nil)
        #expect(d.meetings[1].line == "출시일을 11월로 미뤘어요")
        #expect(d.decisions == ["출시 11월"])
        #expect(d.tasks == ["QA 일정 잡기 (@민)"])
        #expect(d.people == ["지수"])
    }

    @Test func emptyDay() {
        #expect(TodayDigest(entries: [], now: now).isEmpty)
    }
}
