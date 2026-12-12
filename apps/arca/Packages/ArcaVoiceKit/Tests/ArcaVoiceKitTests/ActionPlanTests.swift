import Foundation
import Testing
@testable import Store

@Suite struct ActionPlanTests {
    let seoul = TimeZone(identifier: "Asia/Seoul")!
    /// 2026-10-24 13:30 KST — when Min sent the Hanmi screenshot.
    var reference: Date { ISO8601DateFormatter().date(from: "2026-10-24T13:30:00+09:00")! }

    // MARK: Date resolution

    @Test func koreanDateWithMeridiemResolvesInSeoul() {
        let date = PlanDate.resolve("11월 2일(월) 오전 10시", timeZone: seoul, reference: reference)
        #expect(date == ISO8601DateFormatter().date(from: "2026-11-02T10:00:00+09:00"))
    }

    @Test func koreanAfternoonHalfAndSlashForms() {
        let half = PlanDate.resolve("11/2 오후 3시 반", timeZone: seoul, reference: reference)
        #expect(half == ISO8601DateFormatter().date(from: "2026-11-02T15:30:00+09:00"))
        let colon = PlanDate.resolve("11월 2일 14:05", timeZone: seoul, reference: reference)
        #expect(colon == ISO8601DateFormatter().date(from: "2026-11-02T14:05:00+09:00"))
    }

    @Test func dateWithoutTimeIsAllDayAndCanonical() {
        #expect(PlanDate.canonical("11월 2일(월)", timeZone: seoul, reference: reference) == "2026-11-02")
        #expect(PlanDate.canonical("11월 2일(월) 오전 10시", timeZone: seoul, reference: reference) == "2026-11-02T10:00")
        #expect(PlanDate.canonical("2026-11-02T10:00:00", timeZone: seoul) == "2026-11-02T10:00")
    }

    @Test func pastMonthRollsToNextYear() {
        let date = PlanDate.resolve("1월 5일 오전 9시", timeZone: seoul, reference: reference)
        #expect(date == ISO8601DateFormatter().date(from: "2027-01-05T09:00:00+09:00"))
    }

    @Test func nightTwelveIsMidnightNotNoon() {
        let reference = ISO8601DateFormatter().date(from: "2026-12-01T09:00:00+09:00")!
        #expect(PlanDate.canonical("12월 12일 밤 12시", timeZone: seoul, reference: reference) == "2026-12-13T00:00")
        #expect(PlanDate.canonical("12월 12일 낮 12시", timeZone: seoul, reference: reference) == "2026-12-12T12:00")
        #expect(PlanDate.canonical("12월 12일 오후 12시", timeZone: seoul, reference: reference) == "2026-12-12T12:00")
        #expect(PlanDate.canonical("12월 12일 오전 12시", timeZone: seoul, reference: reference) == "2026-12-12T00:00")
        #expect(PlanDate.canonical("12월 12일 밤 12시 30분", timeZone: seoul, reference: reference) == "2026-12-13T00:30")
        #expect(PlanDate.canonical("12월 12일 밤 0시", timeZone: seoul, reference: reference) == "2026-12-12T12:00",
                "밤 0시 keeps main's behaviour; only the stated 12 is midnight")
        #expect(PlanDate.canonical("12월 12일 밤 11시", timeZone: seoul, reference: reference) == "2026-12-12T23:00")
        #expect(PlanDate.canonical("12월 31일 밤 12시", timeZone: seoul, reference: reference) == "2027-01-01T00:00")
        #expect(PlanDate.canonical("12월 12일 24시", timeZone: seoul, reference: reference) == "2026-12-13T00:00")
        #expect(PlanDate.canonical("12월 12일 저녁 7시", timeZone: seoul, reference: reference) == "2026-12-12T19:00")
    }

    @Test func impossibleDayIsNoDateNotAnotherDay() {
        let reference = ISO8601DateFormatter().date(from: "2026-12-01T09:00:00+09:00")!
        #expect(PlanDate.resolve("11월 31일 오전 10시", timeZone: seoul, reference: self.reference) == nil)
        #expect(PlanDate.resolve("2월 30일", timeZone: seoul, reference: reference) == nil)
        #expect(PlanDate.resolve("12월 8일 오전 10시 75분", timeZone: seoul, reference: reference) == nil)
        #expect(PlanDate.resolve("12월 8일 25시 75분", timeZone: seoul, reference: reference) == nil)
        #expect(PlanDate.resolve("12월 8일 25시", timeZone: seoul, reference: reference) == nil)
        #expect(PlanDate.resolve("2028년 2월 29일", timeZone: seoul, reference: reference) != nil)
        // Rolled-forward year decides validity: Feb 29 seen in Apr 2027 -> 2028 (leap).
        let april2027 = ISO8601DateFormatter().date(from: "2027-04-10T09:00:00+09:00")!
        #expect(PlanDate.canonical("2월 29일", timeZone: seoul, reference: april2027) == "2028-02-29")
        let march2026 = ISO8601DateFormatter().date(from: "2026-03-10T09:00:00+09:00")!
        #expect(PlanDate.resolve("2월 29일", timeZone: seoul, reference: march2026) == nil, "2026 is not a leap year")
        #expect(PlanDate.resolve("12월 31일", timeZone: seoul, reference: reference) != nil)
        let steps = ActionPlan.parse([["kind": "calendar", "title": "방문", "start": "2월 30일 오후 2시"]],
                                     wantsReply: false, timeZone: seoul, reference: reference)
        #expect(steps.first?.status == .skipped, "an impossible day is never put on the calendar")
    }

    @Test func dawnAndMorningKeepTheStatedTimeOnThatDay() {
        #expect(PlanDate.canonical("11월 2일 새벽 1시", timeZone: seoul, reference: reference) == "2026-11-02T01:00")
        #expect(PlanDate.canonical("11월 2일 새벽 5시 30분", timeZone: seoul, reference: reference) == "2026-11-02T05:30")
        #expect(PlanDate.canonical("11월 2일 새벽 12시", timeZone: seoul, reference: reference) == "2026-11-02T00:00")
        #expect(PlanDate.canonical("11/2 새벽6시 반", timeZone: seoul, reference: reference) == "2026-11-02T06:30")
        #expect(PlanDate.canonical("11월 2일 아침 8시", timeZone: seoul, reference: reference) == "2026-11-02T08:00")
        #expect(PlanDate.canonical("11월 2일(월) 아침 9시 반", timeZone: seoul, reference: reference) == "2026-11-02T09:30")
        #expect(PlanDate.canonical("11월 2일 아침 11시 59분", timeZone: seoul, reference: reference) == "2026-11-02T11:59")
        #expect(PlanDate.canonical("1월 5일 아침 7시", timeZone: seoul, reference: reference) == "2027-01-05T07:00")
    }

    @Test func dawnOrMorningHourOutsideItsRangeKeepsOnlyTheDay() {
        // "새벽 9시" / "아침 3시" / "아침 12시" are ambiguous: the day stays, no guessed time.
        #expect(PlanDate.canonical("11월 2일 새벽 9시", timeZone: seoul, reference: reference) == "2026-11-02")
        #expect(PlanDate.canonical("11월 2일 새벽 7시", timeZone: seoul, reference: reference) == "2026-11-02")
        #expect(PlanDate.canonical("11월 2일 아침 3시", timeZone: seoul, reference: reference) == "2026-11-02")
        #expect(PlanDate.canonical("11월 2일 아침 12시", timeZone: seoul, reference: reference) == "2026-11-02")
        #expect(PlanDate.canonical("11월 2일 새벽", timeZone: seoul, reference: reference) == "2026-11-02")
        #expect(PlanDate.canonical("11월 2일 아침 11시 60분", timeZone: seoul, reference: reference) == "2026-11-02")
        #expect(PlanDate.canonical("11월 2일 새벽 5시 75분", timeZone: seoul, reference: reference) == "2026-11-02")
        #expect(PlanDate.canonical("11월 2일 아침 11시 100분", timeZone: seoul, reference: reference) == "2026-11-02")
        #expect(PlanDate.canonical("11월 2일 새벽 3시 205분", timeZone: seoul, reference: reference) == "2026-11-02")
        #expect(PlanDate.canonical("11월 2일 새벽 123시", timeZone: seoul, reference: reference) == "2026-11-02")
    }

    @Test func dawnAndMorningRangeEdges() {
        #expect(PlanDate.canonical("11월 2일 새벽 6시", timeZone: seoul, reference: reference) == "2026-11-02T06:00")
        #expect(PlanDate.canonical("11월 2일 새벽 0시", timeZone: seoul, reference: reference) == "2026-11-02T00:00")
        #expect(PlanDate.canonical("11월 2일 아침 5시", timeZone: seoul, reference: reference) == "2026-11-02T05:00")
        #expect(PlanDate.canonical("11월 2일 아침 4시", timeZone: seoul, reference: reference) == "2026-11-02")
    }

    @Test func morningTimeDecidesTheYearRolloverLikeOtherTimes() {
        // A timed date is rolled by its instant, so "아침 10시" matches "오전 10시".
        let dec1 = ISO8601DateFormatter().date(from: "2026-12-01T09:00:00+09:00")!
        #expect(PlanDate.canonical("10월 31일 아침 10시", timeZone: seoul, reference: dec1) == "2026-10-31T10:00")
        #expect(PlanDate.canonical("10월 31일 오전 10시", timeZone: seoul, reference: dec1) == "2026-10-31T10:00")
        #expect(PlanDate.canonical("10월 31일", timeZone: seoul, reference: dec1) == "2027-10-31")
    }

    @Test func dawnCalendarStepIsPlannedAtTheStatedTime() {
        let steps = ActionPlan.parse([["kind": "calendar", "title": "공항 픽업", "start": "11월 3일 새벽 4시 반"]],
                                     wantsReply: false, timeZone: seoul, reference: reference)
        #expect(steps.map(\.kind) == [.calendar])
        #expect(steps.first?.status == .planned)
        #expect(steps.first?.start == "2026-11-03T04:30")
        #expect(steps.first?.isAllDay == false)
    }

    @Test func displayIsTossShort() {
        let date = ISO8601DateFormatter().date(from: "2026-11-02T10:00:00+09:00")!
        #expect(PlanDate.display(date, allDay: false, timeZone: seoul) == "11월 2일(월) 오전 10시")
        #expect(PlanDate.display(date, allDay: true, weekday: false, timeZone: seoul) == "11월 2일")
    }

    // MARK: Plan parsing

    @Test func parsesHanmiPlanInDisplayOrder() {
        let raw: [[String: Any]] = [
            ["kind": "followup", "title": "한미은행 회신 확인", "due": "2026-10-28"],
            ["kind": "calendar", "title": "한미은행 서울사무소 방문", "start": "2026-11-02T10:00",
             "durationMinutes": 60, "location": "한미은행 서울사무소", "notes": "담당 김기용 사무소장"],
            ["kind": "todo", "title": "방문 준비물 챙기기", "items": ["신분증", "휴대폰"]],
            ["kind": "reply", "title": "ignored — reply comes from wantsReply"],
            ["kind": "weather", "title": "unknown kind is dropped"],
        ]
        let steps = ActionPlan.parse(raw, wantsReply: true, timeZone: seoul, reference: reference)
        #expect(steps.map(\.kind) == [.calendar, .todo, .reply, .followup])
        #expect(steps.allSatisfy { $0.status == .planned })
        #expect(steps[0].location == "한미은행 서울사무소")
        #expect(steps[1].items == ["신분증", "휴대폰"])
    }

    @Test func calendarWithoutTimeIsSkippedNotInvented() {
        let steps = ActionPlan.parse([["kind": "calendar", "title": "방문", "start": "다음에"]],
                                     wantsReply: false, timeZone: seoul, reference: reference)
        #expect(steps.count == 1)
        #expect(steps[0].status == .skipped)
        #expect(steps[0].label().contains("넣지 않았어요"))
    }

    @Test func followupWithoutDateIsDroppedAndDuplicatesKeepFirst() {
        let steps = ActionPlan.parse([
            ["kind": "followup", "title": "확인"],
            ["kind": "todo", "title": "A"],
            ["kind": "todo", "title": "B"],
        ], wantsReply: false)
        #expect(steps.map(\.title) == ["A"])
    }

    @Test func encodeDecodeRoundTrip() {
        var step = PlanStep(kind: .calendar, title: "방문", start: "2026-11-02T10:00")
        step.begin()
        step.finish(ref: "EVT1", link: "calshow:1")
        let json = ActionPlan.encode([step, PlanStep(kind: .reply)])
        #expect(ActionPlan.decode(json) == [step, PlanStep(kind: .reply)])
        #expect(ActionPlan.decode(nil).isEmpty)
        #expect(ActionPlan.decode("garbage").isEmpty)
    }

    // MARK: Dedupe

    @Test func dedupeKeyIsThreadAndKind() {
        let a = ActionPlan.dedupeKey(source: "gmail", thread: "18f2a", body: "x", kind: .calendar)
        let b = ActionPlan.dedupeKey(source: "gmail", thread: "18f2a", body: "different body", kind: .calendar)
        let c = ActionPlan.dedupeKey(source: "gmail", thread: "18f2a", body: "x", kind: .todo)
        #expect(a == "gmail:18f2a:calendar")
        #expect(a == b)
        #expect(a != c)
        // No thread id: a stable hash of the body, same across launches.
        let h1 = ActionPlan.dedupeKey(source: "slack", thread: "", body: "11월 2일 방문", kind: .calendar)
        let h2 = ActionPlan.dedupeKey(source: "slack", thread: "", body: "11월 2일 방문", kind: .calendar)
        #expect(h1 == h2)
        #expect(h1.hasPrefix("slack:h"))
    }

    @Test func calendarDedupeMatchesSameDayNearbySimilar() {
        let start = ISO8601DateFormatter().date(from: "2026-11-02T10:00:00+09:00")!
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = seoul
        let existing = PlanCalendarEntry(id: "E1", title: "한미은행 방문",
                                         start: start.addingTimeInterval(3600))
        let far = PlanCalendarEntry(id: "E2", title: "한미은행 방문", start: start.addingTimeInterval(3 * 3600))
        let other = PlanCalendarEntry(id: "E3", title: "치과", start: start)
        #expect(CalendarDedupe.match(in: [far, other, existing], title: "한미은행 서울사무소 방문",
                                     start: start, location: nil, calendar: cal)?.id == "E1")
        #expect(CalendarDedupe.match(in: [far, other], title: "한미은행 서울사무소 방문",
                                     start: start, location: nil, calendar: cal) == nil)
        let byPlace = PlanCalendarEntry(id: "E4", title: "은행", start: start, location: "한미은행 서울사무소")
        #expect(CalendarDedupe.match(in: [byPlace], title: "계좌 개설", start: start,
                                     location: "한미은행 서울사무소", calendar: cal)?.id == "E4")
    }

    // MARK: Done only after success

    @Test func checkmarkOnlyAfterFinish() {
        var step = PlanStep(kind: .calendar, title: "방문", start: "2026-11-02T10:00")
        #expect(!step.label().contains("등록해뒀어요"))
        // A finish without begin is ignored — nothing ran.
        step.finish(ref: "X")
        #expect(step.status == .planned)
        let claimed = step.begin()
        #expect(claimed)
        let claimedTwice = step.begin()
        #expect(!claimedTwice, "a running step can't be claimed twice")
        #expect(step.label().contains("넣고 있어요"))
        step.fail("HTTP 500")
        #expect(step.status == .failed)
        #expect(step.label() == "캘린더 등록을 못 했어요")
        #expect(step.actionLabel() == "다시 시도")
        let retried = step.begin()
        #expect(retried, "failed steps can be retried")
        step.finish(ref: "EVT")
        #expect(step.status == .done)
        #expect(step.label().hasPrefix("캘린더에 "))
        #expect(step.label().hasSuffix("일정을 등록해뒀어요"))
        let rerun = step.begin()
        #expect(!rerun, "done steps never re-run")
        step.fail("late error")
        #expect(step.status == .done, "a late failure can't un-do a success")
    }

    @Test func needsConnectionNeverClaimsDone() {
        var step = PlanStep(kind: .calendar, title: "방문", start: "2026-11-02T10:00")
        step.begin()
        step.needConnection()
        #expect(step.label() == "캘린더를 연결하면 일정도 바로 넣어둘게요")
        #expect(step.actionLabel() == "연결하기")
    }

    @Test func todoAndFollowupLabels() {
        var todo = PlanStep(kind: .todo, title: "준비물", items: ["신분증", "휴대폰"])
        todo.begin(); todo.finish(ref: "T")
        #expect(todo.label() == "신분증·휴대폰 챙기기를 할 일에 넣어뒀어요")
        let follow = PlanStep(kind: .followup, title: "회신 확인", due: "2026-10-28")
        #expect(follow.label() == "회신이 없으면 10월 28일에 다시 알려드릴게요")
        #expect(PlanStep(kind: .reply).label() == "답장은 보내기를 누르면 보낼게요")
    }

    @Test func sentSummaryListsOnlyDoneSteps() {
        var cal = PlanStep(kind: .calendar, title: "방문", start: "2026-11-02T10:00")
        cal.begin(); cal.finish(ref: "E")
        var todo = PlanStep(kind: .todo, title: "준비물")
        todo.begin(); todo.fail("x")
        #expect(ActionPlan.sentSummary([todo, cal]) == "답장 보냈어요 · 캘린더 등록 완료")
    }
}
