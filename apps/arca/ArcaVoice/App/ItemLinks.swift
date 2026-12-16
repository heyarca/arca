import SwiftUI
import SwiftData
import ArcaVoiceKit

/// Opens `https://link.heyarca.app/t/<kind>/<id>` and `arca://t/<kind>/<id>`.
///
/// RootView hands every URL here *after* the pairing handler, so pairing links
/// behave exactly as before. A link that arrives before onboarding/sign-in is
/// done stays queued and opens once the app is ready; an id that isn't in the
/// signed-in account's store (deleted, other account, never synced) shows
/// 찾을 수 없어요 instead of guessing.
@MainActor @Observable
final class ItemLinkRouter {
    static let shared = ItemLinkRouter()
    private(set) var queue = ItemLinkQueue()

    /// true when `url` was an item link (queued); false leaves it to the
    /// existing handlers.
    func open(_ url: URL) -> Bool {
        guard let link = ItemLink(url: url) else { return false }
        DebugTrace.log("itemlink: queued \(link.kind.rawValue)")
        queue.enqueue(link)
        return true
    }

    func take() -> ItemLink? { queue.take(ready: Self.isReady) }

    /// The app's own sign-in gate: the iPhone onboarding (Google/Apple sign-in)
    /// or the Mac hatch onboarding. Data is per signed-in account store.
    static var isReady: Bool {
        UserDefaults.standard.bool(forKey: "onboarded")
    }

    static func link(_ kind: ItemLink.Kind, _ id: String) -> URL? {
        ItemLink(kind: kind, id: id)?.universalURL
    }
}

extension Notification.Name {
    /// macOS: CompanionHomeView opens a thread or note in place (userInfo kind/id).
    static let arcaOpenItemLink = Notification.Name("arca.openItemLink")
}

/// What a link resolved to in the current account's store.
enum ItemLinkTarget: Identifiable {
    case task(TodoTask)
    case reply(ReplyProposal)
    case action(ActionProposal)
    case note(RecordingSession)
    case missing

    var id: String {
        switch self {
        case .task(let t): "task-\(t.uid)"
        case .reply(let p): "reply-\(p.uid)"
        case .action(let p): "action-\(p.uid)"
        case .note(let s): "note-\(s.directoryName)"
        case .missing: "missing"
        }
    }

    /// nil = an existing chat thread (opened by the chat surface, not a sheet).
    @MainActor
    static func resolve(_ link: ItemLink, in context: ModelContext) -> ItemLinkTarget? {
        let id = link.id
        switch link.kind {
        case .thread:
            var probe = FetchDescriptor<ChatLogEntry>(predicate: #Predicate { $0.conversationId == id })
            probe.fetchLimit = 1
            return ((try? context.fetchCount(probe)) ?? 0) > 0 ? nil : .missing
        case .task:
            guard let uid = UUID(uuidString: id) else { return .missing }
            let trashed = TaskState.trashed.rawValue
            let found = try? context.fetch(FetchDescriptor<TodoTask>(
                predicate: #Predicate { $0.uid == uid && $0.stateRaw != trashed })).first
            return found.map(ItemLinkTarget.task) ?? .missing
        case .approval:
            guard let uid = UUID(uuidString: id) else { return .missing }
            if let reply = try? context.fetch(FetchDescriptor<ReplyProposal>(
                predicate: #Predicate { $0.uid == uid })).first { return .reply(reply) }
            if let action = try? context.fetch(FetchDescriptor<ActionProposal>(
                predicate: #Predicate { $0.uid == uid })).first { return .action(action) }
            return .missing
        case .note:
            let found = try? context.fetch(FetchDescriptor<RecordingSession>(
                predicate: #Predicate { $0.directoryName == id })).first
            return found.map(ItemLinkTarget.note) ?? .missing
        }
    }
}

/// Attached once to RootView. Drains the queue whenever the app may be ready.
struct ItemLinkHost: ViewModifier {
    @Environment(\.modelContext) private var context
    @Environment(\.scenePhase) private var scenePhase
    @State private var router = ItemLinkRouter.shared
    @State private var target: ItemLinkTarget?

    func body(content: Content) -> some View {
        content
            .onChange(of: router.queue.pending, initial: true) { drain() }
            .onChange(of: scenePhase) { drain() }
            // Onboarding/sign-in finishing flips a defaults flag; a queued link opens then.
            .onReceive(NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification)) { _ in
                if router.queue.pending != nil { drain() }
            }
            .sheet(item: $target) { ItemLinkSheet(target: $0) }
    }

    private func drain() {
        guard scenePhase != .background, let link = router.take() else { return }
        let resolved = ItemLinkTarget.resolve(link, in: context)
        DebugTrace.log("itemlink: open \(link.kind.rawValue) -> \(resolved?.id ?? "thread")")
        target = nil
        guard let resolved else { openThread(link.id); return }
        Task { @MainActor in
            // Let a just-dismissed sheet finish before presenting the next.
            try? await Task.sleep(for: .milliseconds(150))
            target = resolved
        }
    }

    private func openThread(_ id: String) {
        AppServices.shared.pendingRoute = "chat"
        Task { @MainActor in
            // Same hand-off the share flow uses; ChatTabView restores the thread.
            try? await Task.sleep(for: .milliseconds(350))
            NotificationCenter.default.post(name: .arcaChatWithShare, object: nil,
                                            userInfo: ["conversationId": id])
        }
    }


}

extension View {
    func itemLinkHost() -> some View { modifier(ItemLinkHost()) }
}

private struct ItemLinkSheet: View {
    let target: ItemLinkTarget
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        content
    }

    @ViewBuilder private var content: some View {
        switch target {
        case .task(let task):
            ActionsTaskSheet(task: task) { _ in dismiss() }
        case .reply(let proposal):
            NavigationStack { ActionsReviewScreen(subject: .proposal(proposal), onSent: { _ in dismiss() }) }
        case .action(let proposal):
            ItemLinkActionSummary(proposal: proposal)
        case .note(let session):
            NavigationStack { SessionDetailView(session: session, onClose: { dismiss() }) }
        case .missing:
            ItemLinkMissingView()
        }
    }
}

/// Action proposals have no iPhone screen of their own yet; show what it asks.
private struct ItemLinkActionSummary: View {
    let proposal: ActionProposal
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(proposal.question).arcaTypography(size: 17, lineHeight: 24, weight: .semibold)
                .foregroundStyle(ArcaTheme.ink)
            Text(proposal.summary).arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.mute)
            Spacer()
        }
        .padding(24).frame(maxWidth: .infinity, alignment: .leading)
        .background(ArcaBackground())
    }
}

struct ItemLinkMissingView: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 14) {
            Image(systemName: "questionmark.folder").font(.system(size: 34, weight: .medium))
                .foregroundStyle(ArcaTheme.mute)
            Text(L("찾을 수 없어요", "Can't find it"))
                .arcaTypography(size: 20, lineHeight: 26, weight: .semibold).foregroundStyle(ArcaTheme.ink)
            Text(L("삭제됐거나 이 계정의 항목이 아니에요.", "It was deleted or belongs to another account."))
                .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.mute)
                .multilineTextAlignment(.center)
            Button(L("닫기", "Close")) { dismiss() }.buttonStyle(.arcaPrimary).frame(maxWidth: 240).padding(.top, 8)
        }
        .padding(32).frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(ArcaBackground())
        .accessibilityElement(children: .contain)
    }
}

/// "링크 복사" for any context menu. Copies the id-only universal link.
struct ItemLinkCopyButton: View {
    let kind: ItemLink.Kind
    let id: String

    var body: some View {
        if let url = ItemLinkRouter.link(kind, id) {
            Button { ArcaClipboard.copy(url.absoluteString) } label: {
                Label(L("링크 복사", "Copy link"), systemImage: "link")
            }
        }
    }
}
