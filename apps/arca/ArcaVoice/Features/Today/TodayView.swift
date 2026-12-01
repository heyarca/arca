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
        TodayScreen(face: model.face, direction: .hold, compact: compact,
                    onPrimary: { Task { await model.primary(context: context, open: onOpen) } },
                    onLater: { withAnimation(.spring(duration: 0.35)) { model.later() } })
            .animation(.spring(duration: 0.45, bounce: 0.25), value: model.face.title)
            .overlay(alignment: .topTrailing) {
                if let onClose {
                    Button(action: onClose) {
                        Image(systemName: "xmark").font(.system(size: 15, weight: .bold))
                            .foregroundStyle(TodayStyle.mute)
                            .frame(width: 44, height: 44)
                            .contentShape(Circle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L("닫기", "Close"))
                    .accessibilityIdentifier("today.close")
                    .padding(.trailing, 16).padding(.top, 8)
                }
            }
            .onAppear { rebuild() }
            .onChange(of: tasks.map(\.uid)) { rebuild() }
            .onChange(of: replies.map(\.uid)) { rebuild() }
            .onChange(of: proposals.map(\.uid)) { rebuild() }
            .task {
                #if DEBUG
                if TodayFixture.isActive { TodayFixture.configure(model); return }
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

    static let items: [TodayItem] = TodayQueue.build(TodayInputs(
        replies: [.init(id: UUID(), author: "Sample Partner", question: nil, failed: false)],
        tasks: [.init(id: UUID(), title: "Sample invoice payment", isSend: true, dueAt: nil, macMini: false)],
        proposals: [.init(id: UUID(), isCalendar: true, question: "", summary: "Lunch with a friend")],
        now: [.init(title: "Grant application due Thursday", kind: "plan", dueAt: nil, deeplink: "arca://tasks")]))

    @MainActor static func configure(_ model: TodayModel) {
        var failed = false
        model.runner = TodayRunner { item, _, _ in
            DebugTrace.log("today-fixture: tap \(item.id)")
            try? await Task.sleep(for: .milliseconds(700))
            if failFirst, !failed { failed = true; return .failed(L("Gmail 연결이 필요해요", "Connect Gmail first")) }
            if case .open = item.action { return .handedOff }   // fixture never navigates away
            return .verified
        }
        model.seed(items)
    }
}
#endif
