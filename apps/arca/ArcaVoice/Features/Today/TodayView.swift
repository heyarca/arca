import SwiftUI
import SwiftData
import ArcaVoiceKit

/// The live Today screen. Reads the existing stores, refreshes the Mac mini
/// Now card, and shows one card at a time. Nothing runs until a tap.
struct TodayView: View {
    var compact = true
    /// Routes an `open` card (chat, tasks, settings) to the host shell.
    var onOpen: (String) -> Void = { _ in }
    var onClose: (() -> Void)?

    @Environment(\.modelContext) private var context
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "needsUser" }) private var tasks: [TodoTask]
    @Query(filter: #Predicate<ReplyProposal> { $0.stateRaw == "proposed" || $0.stateRaw == "failed" })
    private var replies: [ReplyProposal]
    @Query(filter: #Predicate<ActionProposal> { $0.stateRaw == "proposed" }) private var proposals: [ActionProposal]
    @State private var model = TodayModel()
    /// See `TodayScreen.returnArmed`. Phone has no Return key concern.
    @State private var returnArmed = false

    var body: some View {
        TodayScreen(face: model.face, compact: compact, sheetOpen: compact && model.sheetOpen,
                    onPrimary: { primary() },
                    onOpenSheet: { withAnimation(reduceMotion ? .easeOut(duration: 0.2) : TodayStyle.sheetRise) { model.openSheet() } },
                    onCloseSheet: { withAnimation(reduceMotion ? .easeOut(duration: 0.2) : TodayStyle.sheetDrop) { model.closeSheet() } },
                    onChoose: { id in withAnimation(.easeOut(duration: 0.15)) { model.choose(id) } },
                    onLater: { withAnimation(reduceMotion ? .easeOut(duration: 0.2) : TodayStyle.slide) { model.later() } },
                    onClose: onClose, returnArmed: compact || returnArmed)
            .simultaneousGesture(TapGesture().onEnded { returnArmed = true })
            .onChange(of: model.flow.chosen) { if model.flow.chosen != nil { returnArmed = true } }
            .onAppear { rebuild() }
            .onChange(of: tasks.map(\.uid)) { rebuild() }
            .onChange(of: replies.map(\.uid)) { rebuild() }
            .onChange(of: proposals.map(\.uid)) { rebuild() }
            .task {
                #if DEBUG
                if TodayFixture.isActive {
                    TodayFixture.configure(model)
                    await TodayFixture.play(model, context: context, open: onOpen)
                    return
                }
                #endif
                await model.refreshNow()
            }
    }

    private func primary() {
        Task {
            await model.primary(context: context, open: onOpen)
        }
    }

    private func rebuild() {
        #if DEBUG
        if TodayFixture.isActive { return }
        #endif
        model.rebuild(tasks: tasks, replies: replies, proposals: proposals)
    }
}

#if DEBUG
/// `-arcaTodayFixture`: a sanitized, network-free Today for simulator and
/// Mac runtime proof. Taps go through a fake runner that records them, so a
/// screenshot run can never send anything.
///
/// `-arcaTodayScript a,b,c`: steps to play, 2 s apart, through the same
/// methods a tap calls: `sheet`, `pick0`…`pick2`, `go` (primary), `later`.
enum TodayFixture {
    static var isActive: Bool { ProcessInfo.processInfo.arguments.contains("-arcaTodayFixture") }
    /// `-arcaTodayFixtureFail`: the first approval fails, to prove the card
    /// stays and all-done never shows early.
    static var failFirst: Bool { ProcessInfo.processInfo.arguments.contains("-arcaTodayFixtureFail") }
    static var script: [String] {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: "-arcaTodayScript"), args.indices.contains(i + 1) else { return [] }
        return args[i + 1].split(separator: ",").map(String.init)
    }

    /// Four cards shaped like Min's real day (names and numbers sanitized).
    static var items: [TodayItem] {
        let cal = Calendar(identifier: .gregorian)
        func at(_ d: Int, _ h: Int, _ m: Int = 0) -> String {
            let date = cal.date(from: DateComponents(year: 2026, month: 12, day: d, hour: h, minute: m))!
            return ISO8601DateFormatter().string(from: date)
        }
        var invite = TodayItem(
            id: "fixture:invite", source: .proposal(UUID()), title: L("미팅 시간 보내요", "Send a meeting time"),
            buttonTitle: L("미팅 시간 고르기", "Pick a meeting time"), action: .approve, object: .calendar, rank: 1, dueAt: nil)
        invite.chip = .invite
        invite.lead = L("투자사 미팅 시간부터 보내요", "Start with the investor call")
        invite.caption = L("Sample Capital 파트너", "Partner at Sample Capital")
        invite.sub = L("이번 주 30분 원해요", "Wants 30 minutes this week")
        invite.options = TodayFacts.slots([at(1, 10), at(2, 14, 30), at(3, 16)])
        invite.preferred = invite.options.dropFirst().first?.id
        invite.facts = [.init(kind: .to, value: "partner@example.com")]
        invite.details = [.init(symbol: "clock", text: L("30분", "30 min")), .init(symbol: "calendar", text: L("빈 시간 3개", "3 free times")),
                          .init(symbol: "person", text: L("나와 파트너", "You and the partner"))]

        var claim = TodayItem(
            id: "fixture:claim", source: .task(UUID()), title: L("보험 청구 보내요", "Send the insurance claim"),
            buttonTitle: L("청구서 보내기", "Send the claim"), action: .approve, object: .documents, rank: 2, dueAt: nil)
        claim.chip = .claim
        claim.lead = L("보험 청구부터 보내요", "Send the insurance claim first")
        claim.caption = L("여행자보험 청구", "Travel insurance claim")
        claim.sub = L("서류 6개 준비됐어요", "6 documents ready")
        claim.labels = [L("청구서", "Claim form"), L("영수증", "Receipts"), L("진단서", "Report")]
        claim.facts = [.init(kind: .amount, value: "$1,240.00"), .init(kind: .to, value: "claims@example.com"),
                       .init(kind: .due, value: L("12월 16일 (수)", "Wed, Dec 16"))]
        claim.details = [.init(symbol: "paperclip", text: L("서류 6개", "6 documents")), .init(symbol: "person", text: "claims@example.com"),
                         .init(symbol: "clock", text: L("12월 16일까지", "By Dec 16"))]

        var reply = TodayItem(
            id: "fixture:reply", source: .reply(UUID()), title: L("기사님 답장", "Reply to the driver"),
            buttonTitle: L("답장 보내기", "Send reply"), action: .approve, object: .letter, rank: 3, dueAt: nil)
        reply.chip = .reply
        reply.lead = L("기사님 답장이 남았어요", "One reply left")
        reply.caption = L("Sample Driver님", "Sample Driver")
        reply.sub = L("한 가지만 물어볼게요", "Only one question")
        reply.labels = [L("Sample Driver님", "Sample Driver")]
        reply.facts = [.init(kind: .to, value: "driver@example.com")]
        reply.details = [.init(symbol: "envelope", text: L("초안 1통", "1 draft")), .init(symbol: "person", text: "driver@example.com")]

        var clash = TodayItem(
            id: "fixture:clash", source: .proposal(UUID()), title: L("목요일 일정 겹침", "Thursday clash"),
            buttonTitle: L("겹침 풀기", "Fix the clash"), action: .approve, object: .calendar, rank: 4, dueAt: nil)
        clash.chip = .clash
        clash.lead = L("목요일 일정이 겹쳐요", "Thursday has a clash")
        clash.caption = L("디자인 리뷰와 진료", "Design review and a checkup")
        clash.sub = L("3:00부터 3:30까지 겹쳐요", "Overlap from 3:00 to 3:30")
        clash.labels = [L("목요일", "Thursday"), L("디자인 리뷰", "Design review"), L("병원 진료", "Checkup"), "3:00–4:00"]
        clash.details = [.init(symbol: "calendar.badge.exclamationmark", text: L("30분 겹쳐요", "30 min overlap")),
                         .init(symbol: "lock", text: L("진료는 못 옮겨요", "The checkup is fixed")),
                         .init(symbol: "person.2", text: L("4명", "4 people"))]
        clash.options = [
            .init(id: "move0", small: L("목 12월 3일", "Thu Dec 3"), big: "4:00",
                  action: L("리뷰를 목 4:00로 옮기기", "Move review to Thu 4:00")),
            .init(id: "move1", small: L("금 12월 4일", "Fri Dec 4"), big: "10:00",
                  action: L("리뷰를 금 10:00로 옮기기", "Move review to Fri 10:00"))]
        clash.preferred = "move1"
        return [invite, clash, claim, reply]
    }

    @MainActor static func configure(_ model: TodayModel) {
        var failed = false
        model.runner = TodayRunner { item, _, _ in
            DebugTrace.log("today-fixture: tap \(item.id) option=\(item.options.first?.id ?? "-")")
            print("today-fixture: tap", item.id, "option", item.options.first?.id ?? "-")
            try? await Task.sleep(for: .milliseconds(600))
            if failFirst, !failed { failed = true; return .failed(L("Gmail이 끊겨서 못 보냈어요", "Gmail is disconnected, not sent")) }
            if case .open = item.action { return .handedOff }   // the fixture never navigates away
            return .verified
        }
        model.seed(items)
    }

    @MainActor static func play(_ model: TodayModel, context: ModelContext, open: @escaping (String) -> Void) async {
        for step in script {
            try? await Task.sleep(for: .seconds(2))
            switch step {
            case "sheet": withAnimation(TodayStyle.sheetRise) { model.openSheet() }
            case "close": withAnimation(TodayStyle.sheetDrop) { model.closeSheet() }
            case "later": withAnimation(TodayStyle.slide) { model.later() }
            case "go": await model.primary(context: context, open: open)
            case let s where s.hasPrefix("pick"):
                if let n = Int(s.dropFirst(4)), let o = model.flow.current?.options, o.indices.contains(n) {
                    withAnimation(.easeOut(duration: 0.15)) { model.choose(o[n].id) }
                }
            default: break
            }
        }
    }
}
#endif
