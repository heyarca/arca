import Foundation
import Testing
@testable import TodayCore

// Synthetic fixtures only. No real names, addresses or amounts.
private let replyID = UUID(), taskID = UUID(), proposalID = UUID()

private func inputs(now: [TodayInputs.Now] = []) -> TodayInputs {
    TodayInputs(
        replies: [.init(id: replyID, author: "Test Person <test@example.com>", question: nil, failed: false)],
        tasks: [.init(id: taskID, title: "Sample invoice approval — internal notes (11/20)", isSend: true, dueAt: nil, macMini: false),
                .init(id: UUID(), title: "Mac mini job", isSend: true, dueAt: nil, macMini: true)],
        proposals: [.init(id: proposalID, isCalendar: true, question: "Add it?", summary: "Sample lunch meeting")],
        now: now)
}

struct TodayQueueTests {
    @Test func ordersApprovalsAndSkipsMacMiniHandoffs() {
        let items = TodayQueue.build(inputs())
        #expect(items.map(\.source) == [.reply(replyID), .task(taskID), .proposal(proposalID)])
        #expect(items.allSatisfy { $0.action == .approve })
        #expect(!items.contains { $0.title.contains("Mac mini") })
    }

    @Test func titlesStayWithinSixWords() {
        let long = TodayInputs.Now(title: "one two three four five six seven eight", kind: "plan", dueAt: nil, deeplink: nil)
        let items = TodayQueue.build(inputs(now: [long]))
        for item in items { #expect(TodayText.words(item.title) <= TodayText.maxTitleWords, "\(item.title)") }
        #expect(items[1].title == "Sample invoice approval 준비됐어요")
        #expect(items[0].title == "Test Person님 답장 준비됐어요")
    }

    @Test func picksDimensionalObjectsByMeaning() {
        let items = TodayQueue.build(inputs())
        #expect(items[0].object == .letter)
        #expect(items[1].object == .card)       // "invoice" beats the send kind
        #expect(items[2].object == .calendar)
    }

    @Test func nowCardsAreReadOnlyAndUrgentOnesLead() {
        let now = [TodayInputs.Now(title: "Flight to Sample City", kind: "flight", dueAt: nil, deeplink: "arca://chat"),
                   TodayInputs.Now(title: "Calm", kind: "calm", dueAt: nil, deeplink: nil),
                   TodayInputs.Now(title: "Some plan item", kind: "plan", dueAt: nil, deeplink: "https://evil.example/x")]
        let items = TodayQueue.build(inputs(now: now))
        #expect(items.first?.source == .now(index: 0))
        #expect(!items.contains { $0.title == "Calm" })
        let plan = items.first { $0.title == "Some plan item" }
        #expect(plan?.action == .open("tasks"))  // unknown hosts never become routes
        #expect(items.filter { if case .now = $0.source { true } else { false } }.allSatisfy { !$0.needsApproval })
    }

    @Test func failuresThatNameAConnectionPointToSettings() {
        #expect(TodayText.fixRoute(for: "Gmail 연결이 필요해요") == "settings")
        #expect(TodayText.fixRoute(for: "Gmail이 끊겨서 못 보냈어요") == "settings")
        #expect(TodayText.fixRoute(for: "보낸 걸 확인 못 했어요") == nil)
    }

    @Test func nowCardDuplicatingALocalReplyIsDropped() {
        let now = [TodayInputs.Now(title: "Test Person님 답장", kind: "reply", dueAt: nil, deeplink: nil)]
        let items = TodayQueue.build(inputs(now: now))
        #expect(items.filter { if case .now = $0.source { true } else { false } }.isEmpty)
    }

    @Test func capsTheQueue() {
        var many = inputs()
        many.replies = (0..<9).map { .init(id: UUID(), author: "P\($0)", question: nil, failed: false) }
        #expect(TodayQueue.build(many).count == TodayQueue.limit)
    }
}

struct TodayFlowTests {
    private var items: [TodayItem] { TodayQueue.build(inputs()) }

    @Test func nothingIsApprovedWithoutATap() {
        let flow = TodayFlow(items: items)
        #expect(flow.phase == .showing)
        #expect(flow.handled.isEmpty)
        #expect(flow.current?.source == .reply(replyID))
    }

    @Test func doubleTapCannotApproveTwice() {
        var flow = TodayFlow(items: items)
        #expect(flow.tap() != nil)
        #expect(flow.tap() == nil)      // still working: a second tap is ignored
        #expect(flow.phase == .working)
    }

    @Test func failureIsNeverCountedAsDone() {
        var flow = TodayFlow(items: items)
        _ = flow.tap()
        flow.finish(.failed("Gmail not connected"))
        #expect(flow.phase == .failed("Gmail not connected"))
        #expect(flow.handled.isEmpty)
        #expect(flow.current?.source == .reply(replyID))   // same card stays
        #expect(flow.tap()?.source == .reply(replyID))     // retry needs a new tap
    }

    @Test func finishWithoutTapIsIgnored() {
        var flow = TodayFlow(items: items)
        flow.finish(.verified)
        #expect(flow.handled.isEmpty)
        #expect(flow.phase == .showing)
    }

    @Test func allDoneCountsOnlyConfirmedCards() {
        var flow = TodayFlow(items: items)
        for _ in 0..<(items.count - 1) { _ = flow.tap(); flow.finish(.verified) }
        #expect(flow.phase == .showing)
        _ = flow.tap()
        flow.finish(.handedOff)
        #expect(flow.phase == .allDone(handled: items.count - 1, handedOff: 1))
        #expect(flow.current == nil)
        #expect(flow.tap() == nil)
    }

    @Test func laterMovesCardBackWithoutCompleting() {
        var flow = TodayFlow(items: items)
        flow.later()
        #expect(flow.current?.source == .task(taskID))
        #expect(flow.handled.isEmpty)
        #expect(flow.items.last?.source == .reply(replyID))
    }

    @Test func choosingAnOptionOnlyRewritesTheButton() {
        var item = TodayQueue.build(inputs())[0]
        item.options = [.init(id: "a", small: "수", big: "2:30", action: "수 2:30으로 보내기")]
        var flow = TodayFlow(items: [item])
        #expect(flow.buttonTitle == item.buttonTitle)
        flow.choose("a")
        #expect(flow.buttonTitle == "수 2:30으로 보내기")
        #expect(flow.phase == .showing)          // choosing never runs anything
        #expect(flow.handled.isEmpty)
        flow.choose("nope")                       // unknown ids are ignored
        #expect(flow.buttonTitle == "수 2:30으로 보내기")
        _ = flow.tap(); flow.finish(.verified)
        #expect(flow.buttonTitle == nil)
    }

    @Test func leadsAreShortAndActionFirst() {
        #expect(TodayText.first("Sample 청구 발송 [메모]") == "Sample 청구부터 보내요")
        #expect(TodayText.words(TodayText.lead("하나 둘 셋 넷 다섯 여섯 일곱")) == 6)
        #expect(TodayText.chip(for: "Sample 청구 발송", send: true) == .claim)
    }

    @Test func refreshKeepsConfirmedCardsAndDoneIcons() {
        var flow = TodayFlow(items: items)
        _ = flow.tap(); flow.finish(.verified)
        let extra = TodayItem(id: "new", source: .task(UUID()), title: "New", buttonTitle: "Go",
                              action: .approve, object: .documents, rank: 1)
        let next = flow.replacingRemaining(with: [extra])
        #expect(next.handled == flow.handled)
        #expect(next.current?.id == "new")
        #expect(next.items.first?.id == flow.items.first?.id)    // confirmed card kept for its done icon
        let empty = flow.replacingRemaining(with: [])
        #expect(empty.phase == .allDone(handled: 1, handedOff: 0))
    }

    @Test func unconfirmedDeliveryIsNeverRetried() {
        var flow = TodayFlow(items: items)
        _ = flow.tap()
        flow.finish(.unconfirmed("Check whether it went out"))
        #expect(flow.tap() == nil)                // no resend from Today
        #expect(flow.handled.isEmpty)
        flow.handOffCurrent()                     // the user opens it to check
        #expect(flow.handedOff.count == 1)
        #expect(flow.handled.isEmpty)
    }

    @Test func laterSurvivesARefresh() {
        var flow = TodayFlow(items: items)
        let first = flow.current!.id
        flow.later()
        let refreshed = flow.replacingRemaining(with: items)
        #expect(refreshed.items.last?.id == first)
        #expect(refreshed.current?.id != first)
    }

    @Test func emptyQueueStartsDoneWithZeroHandled() {
        #expect(TodayFlow(items: []).phase == .allDone(handled: 0, handedOff: 0))
    }
}

struct TodayFactsTests {
    @Test func factsOnlyWhenPlainlyPresent() {
        let items = TodayQueue.build(TodayInputs(
            replies: [.init(id: UUID(), author: "A", question: nil, failed: false, to: "a@example.com", attachment: "form.pdf")],
            tasks: [.init(id: UUID(), title: "Pay sample bill", isSend: true, dueAt: nil, macMini: false,
                          draft: "To: b@example.com\nTotal ₩42,000 due")]))
        #expect(items[0].facts.map(\.kind) == [.to, .attachment])
        #expect(items[0].facts.first?.value == "a@example.com")
        #expect(items[1].facts.map(\.kind) == [.to, .amount])
        #expect(items[1].facts.last?.value == "₩42,000")
        #expect(TodayFacts.amount(in: "no money here 2026") == nil)
        #expect(TodayFacts.email(in: nil) == nil)
    }
}

struct TodayLoadTests {
    @Test func neverShowsAFakeEmptyDay() {
        #expect(TodayLoad.resolve(local: 0, now: .unreachable) == .offline)
        #expect(TodayLoad.resolve(local: 0, now: .notLinked) == .notLinked)
        #expect(TodayLoad.resolve(local: 0, now: .loading) == .loading)
        #expect(TodayLoad.resolve(local: 0, now: .calm) == .clear)
        #expect(TodayLoad.resolve(local: 0, now: .cards(2)) == .ready)
        #expect(TodayLoad.resolve(local: 1, now: .unreachable) == .ready)
    }
}
