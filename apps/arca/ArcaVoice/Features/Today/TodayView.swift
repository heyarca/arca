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
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "needsUser" }) private var tasks: [TodoTask]
    @Query(filter: #Predicate<ReplyProposal> { $0.stateRaw == "proposed" || $0.stateRaw == "failed" })
    private var replies: [ReplyProposal]
    @Query(filter: #Predicate<ActionProposal> { $0.stateRaw == "proposed" }) private var proposals: [ActionProposal]
    @State private var model = TodayModel()

    var body: some View {
        TodayScreen(face: model.face, compact: compact,
                    onPrimary: { Task { await model.primary(context: context, open: onOpen) } },
                    onLater: { withAnimation(.spring(duration: 0.35)) { model.later() } },
                    onClose: onClose)
            .animation(.spring(duration: 0.45, bounce: 0.25), value: model.face.title)
            .onAppear { rebuild() }
            .onChange(of: tasks.map(\.uid)) { rebuild() }
            .onChange(of: replies.map(\.uid)) { rebuild() }
            .onChange(of: proposals.map(\.uid)) { rebuild() }
            .task {
                #if DEBUG
                if TodayFixture.isActive {
                    TodayFixture.configure(model)
                    // `-arcaTodayAutoTap N`: press the primary button N times through the
                    // same path a tap takes, for screenshot runs that cannot tap.
                    for _ in 0..<TodayFixture.autoTaps {
                        try? await Task.sleep(for: .seconds(2))
                        await model.primary(context: context, open: onOpen)
                    }
                    return
                }
                #endif
                await model.refreshNow()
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
enum TodayFixture {
    static var isActive: Bool { ProcessInfo.processInfo.arguments.contains("-arcaTodayFixture") }
    /// `-arcaTodayFixtureFail` makes the first approval fail, to prove the
    /// card stays and all-done never shows early.
    static var failFirst: Bool { ProcessInfo.processInfo.arguments.contains("-arcaTodayFixtureFail") }
    static var autoTaps: Int {
        let args = ProcessInfo.processInfo.arguments
        guard let i = args.firstIndex(of: "-arcaTodayAutoTap"), args.indices.contains(i + 1) else { return 0 }
        return min(Int(args[i + 1]) ?? 0, 10)
    }

    static let items: [TodayItem] = TodayQueue.build(TodayInputs(
        replies: [.init(id: UUID(), author: "Sample Partner", question: nil, failed: false,
                        to: "partner@example.com", attachment: "sample-form.pdf")],
        tasks: [.init(id: UUID(), title: "Sample invoice payment", isSend: true, dueAt: nil, macMini: false,
                      draft: "To: billing@example.com\nTotal $25.00")],
        proposals: [.init(id: UUID(), isCalendar: true, question: "", summary: "Lunch with a friend",
                          start: Calendar(identifier: .gregorian).date(from: DateComponents(year: 2026, month: 12, day: 2, hour: 12)))],
        now: [.init(title: "Grant application due Thursday", kind: "plan", dueAt: nil, deeplink: "arca://tasks")]))

    @MainActor static func configure(_ model: TodayModel) {
        var failed = false
        model.runner = TodayRunner { item, _, _ in
            DebugTrace.log("today-fixture: tap \(item.id)")
            print("today-fixture: tap", item.id)
            try? await Task.sleep(for: .milliseconds(700))
            if failFirst, !failed { failed = true; return .failed(L("Gmail이 끊겨서 못 보냈어요", "Gmail is disconnected, not sent")) }
            if case .open = item.action { return .handedOff }   // fixture never navigates away
            return .verified
        }
        model.seed(items)
    }
}
#endif
