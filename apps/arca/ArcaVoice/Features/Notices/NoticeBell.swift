#if os(iOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

/// Announcements from us (a static JSON on heyarca.app, see `NoticeFeed`),
/// cached so the sheet isn't empty offline.
@Observable @MainActor
final class NoticeCenter {
    static let shared = NoticeCenter()
    static let lastSeenKey = "arca.notices.lastSeen"
    private static let cacheKey = "arca.notices.feed"
    private static let shortcutDateKey = "arca.notices.shortcutCreatedAt"

    private(set) var announcements: [ArcaNotice] = []
    private var fetchedAt: Date?

    private init() {
        guard !SidebarFixtureMode.isActive else { return }
        if let data = UserDefaults.standard.data(forKey: Self.cacheKey) {
            announcements = NoticeFeed.decode(data)
        }
        if UserDefaults.standard.double(forKey: Self.shortcutDateKey) == 0 {
            UserDefaults.standard.set(Date.now.timeIntervalSince1970, forKey: Self.shortcutDateKey)
        }
    }

    /// The first notice, created once: when this build first showed the bell.
    var shortcutNotice: ArcaNotice {
        let created = SidebarFixtureMode.isActive ? Date.now.timeIntervalSince1970
            : UserDefaults.standard.double(forKey: Self.shortcutDateKey)
        return ArcaNotice(id: "shortcut", kind: .shortcut,
                          title: L("동작 버튼으로 녹음하기", "Record with the Action Button"),
                          body: L("길게 누르면 녹음을 시작하고, 다시 길게 누르면 저장해요.",
                                  "Press and hold to start recording. Press and hold again to stop and save."),
                          date: Date(timeIntervalSince1970: created))
    }

    /// At most every 10 minutes; a failed fetch keeps the cached list.
    func refresh() async {
        guard !SidebarFixtureMode.isActive else { return }
        if let fetchedAt, Date.now.timeIntervalSince(fetchedAt) < 600 { return }
        fetchedAt = .now
        var request = URLRequest(url: NoticeFeed.url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 10)
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              (response as? HTTPURLResponse)?.statusCode == 200 else { return }
        UserDefaults.standard.set(data, forKey: Self.cacheKey)
        announcements = NoticeFeed.decode(data)
    }
}

/// Where tapping a row goes.
enum NoticeTarget {
    case shortcut, task(UUID), replies, session(RecordingSession), url(URL), none
}

struct NoticeRow: Identifiable {
    let notice: ArcaNotice
    let target: NoticeTarget
    var id: String { notice.id }
}

/// Top-right bell on the main tabs: an ember dot while anything is unread,
/// tap for the 알림 sheet.
struct NoticeBellButton: View {
    /// Home has no bar: draw the bell in its own glass circle.
    var floating = false
    @State private var center = NoticeCenter.shared
    @State private var open = false
    @AppStorage(NoticeCenter.lastSeenKey) private var lastSeen: Double = 0
    @AppStorage(ActionButtonSetup.doneKey) private var shortcutDone = false

    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "needsUser" },
           sort: \TodoTask.updatedAt, order: .reverse) private var waiting: [TodoTask]
    @Query(Self.recentDone) private var done: [TodoTask]
    @Query(filter: #Predicate<ReplyProposal> { $0.stateRaw == "proposed" },
           sort: \ReplyProposal.createdAt, order: .reverse) private var replies: [ReplyProposal]
    @Query(Self.recentSessions) private var sessions: [RecordingSession]

    private static var recentDone: FetchDescriptor<TodoTask> {
        var d = FetchDescriptor<TodoTask>(predicate: #Predicate { $0.stateRaw == "done" },
                                          sortBy: [SortDescriptor(\.updatedAt, order: .reverse)])
        d.fetchLimit = 30
        return d
    }

    private static var recentSessions: FetchDescriptor<RecordingSession> {
        var d = FetchDescriptor<RecordingSession>(predicate: #Predicate { $0.stateRaw == "ready" },
                                                  sortBy: [SortDescriptor(\.createdAt, order: .reverse)])
        d.fetchLimit = 10
        return d
    }

    /// What the app already tracks, as notices: asks waiting on you, voice and
    /// chat tasks ARCA finished this week, replies to approve, fresh notes.
    private var rows: [NoticeRow] {
        let week = Date.now.addingTimeInterval(-7 * 86_400)
        var out: [NoticeRow] = [NoticeRow(notice: center.shortcutNotice, target: .shortcut)]
        out += center.announcements.map { NoticeRow(notice: $0, target: $0.url.map(NoticeTarget.url) ?? .none) }
        out += waiting.prefix(10).map {
            NoticeRow(notice: ArcaNotice(id: "task:\($0.uid)", kind: .needsYou, title: $0.title,
                                         body: L("확인이 필요해요. 눌러서 보고 정해 주세요.", "Needs you. Tap to decide."),
                                         date: $0.updatedAt), target: .task($0.uid))
        }
        out += done.filter { $0.sourceRaw.hasPrefix("chat") && $0.updatedAt > week }.map {
            NoticeRow(notice: ArcaNotice(id: "task:\($0.uid)", kind: .done, title: $0.title,
                                         body: L("맡기신 일을 끝냈어요.", "Done."), date: $0.updatedAt),
                      target: .task($0.uid))
        }
        if let newest = replies.first {
            out.append(NoticeRow(notice: ArcaNotice(
                id: "replies", kind: .needsYou,
                title: L("보낼 답장 \(replies.count)건", replies.count == 1 ? "1 reply to approve" : "\(replies.count) replies to approve"),
                body: newest.question ?? L("보내기 전에 확인해 주세요.", "Check them before they go out."),
                date: newest.createdAt), target: .replies))
        }
        out += sessions.filter { $0.createdAt > week }.prefix(5).map {
            NoticeRow(notice: ArcaNotice(id: "session:\($0.directoryName)", kind: .notes,
                                         title: L("회의록이 준비됐어요", "Your notes are ready"),
                                         body: $0.title, date: $0.updatedAt), target: .session($0))
        }
        let order = NoticeFeed.merge(out.map(\.notice))
        let byID = Dictionary(out.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        return order.compactMap { byID[$0.id] }
    }

    private var unread: Bool {
        NoticeFeed.hasUnread(rows.map(\.notice), lastSeen: Date(timeIntervalSince1970: lastSeen),
                             shortcutDone: shortcutDone)
    }

    private var bell: some View {
        Image(systemName: "bell")
            .overlay(alignment: .topTrailing) {
                if unread {
                    Circle().fill(ArcaTheme.emberDeep)
                        .frame(width: 9, height: 9)
                        .overlay(Circle().stroke(ArcaTheme.bg, lineWidth: 1.5))
                        .offset(x: 2, y: -1)
                }
            }
    }

    var body: some View {
        Button { open = true } label: {
            if floating {
                bell.font(.system(size: 17, weight: .medium))
                    .foregroundStyle(ArcaTheme.ink)
                    .frame(width: 44, height: 44)
                    .glassEffect(.regular.interactive(), in: Circle())
                    .contentShape(Rectangle())
            } else {
                bell
            }
        }
        .accessibilityLabel(L("알림", "Notifications"))
        .accessibilityValue(unread ? L("새 알림 있음", "New") : "")
        .accessibilityIdentifier("notices-button")
        .sheet(isPresented: $open) {
            NoticeSheet(rows: rows, seenAtOpen: Date(timeIntervalSince1970: lastSeen))
                .onAppear { if !SidebarFixtureMode.isActive { lastSeen = Date.now.timeIntervalSince1970 } }
                .task { await center.refresh() }
        }
    }
}

/// The 알림 sheet. Nonblocking rows on the night: kind icon, one bold line,
/// one quiet line, time, and an ember dot while unread.
struct NoticeSheet: View {
    let rows: [NoticeRow]
    let seenAtOpen: Date
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @AppStorage(ActionButtonSetup.doneKey) private var shortcutDone = false
    @State private var showShortcut = false
    @State private var openTask: UUID?
    @State private var path: [RecordingSession] = []

    var body: some View {
        NavigationStack(path: $path) {
            ScrollView {
                VStack(spacing: 10) {
                    ForEach(rows) { row in
                        Button { tap(row) } label: { card(row.notice) }
                            .buttonStyle(.arcaPress)
                            .accessibilityIdentifier("notice-\(row.id)")
                    }
                }
                .padding(.horizontal, 16).padding(.top, 8).padding(.bottom, 32)
            }
            .scrollContentBackground(.hidden)
            .background { ArcaBackground() }
            .navigationTitle(L("알림", "Notifications"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbarBackground(.hidden, for: .navigationBar)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(L("닫기", "Close")) { dismiss() }
                }
            }
            .navigationDestination(for: RecordingSession.self) { SessionDetailView(session: $0) }
        }
        .sheet(isPresented: $showShortcut) { ActionButtonSheet() }
        .sheet(item: Binding(get: { openTask.map(TaskRef.init) }, set: { openTask = $0?.id })) {
            TaskDetailView(taskID: $0.id)
        }
        .presentationBackground(ArcaTheme.bg)
        .preferredColorScheme(.dark)
    }

    private struct TaskRef: Identifiable { let id: UUID }

    private func tap(_ row: NoticeRow) {
        switch row.target {
        case .shortcut: showShortcut = true
        case .task(let id): openTask = id
        case .session(let session): path.append(session)
        case .url(let url): openURL(url)
        case .replies:
            dismiss()
            AppServices.shared.pendingRoute = "tasks"
        case .none: break
        }
    }

    private func isUnread(_ n: ArcaNotice) -> Bool {
        NoticeFeed.isUnread(n, lastSeen: seenAtOpen, shortcutDone: shortcutDone)
    }

    private func card(_ n: ArcaNotice) -> some View {
        HStack(alignment: .top, spacing: 12) {
            icon(n.kind)
            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(eyebrow(n.kind)).font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(n.kind == .needsYou || n.kind == .shortcut ? ArcaTheme.o1 : ChatInk.secondary)
                    Spacer(minLength: 4)
                    Text(n.date, format: .relative(presentation: .named))
                        .font(.system(size: 12)).foregroundStyle(ChatInk.secondary)
                    if isUnread(n) {
                        Circle().fill(ArcaTheme.emberDeep).frame(width: 7, height: 7)
                    }
                }
                Text(n.title).font(ChatType.body.weight(.semibold)).foregroundStyle(ChatInk.primary)
                    .lineLimit(2).multilineTextAlignment(.leading)
                if !n.body.isEmpty {
                    Text(n.body).font(ChatType.small).foregroundStyle(ChatInk.secondary)
                        .lineLimit(3).multilineTextAlignment(.leading)
                }
                if n.kind == .shortcut, !shortcutDone {
                    Text(L("지금 설정하기", "Set up now"))
                        .font(ChatType.small.weight(.semibold))
                        .padding(.horizontal, 14).padding(.vertical, 7)
                        .background(ChatInk.accent, in: Capsule())
                        .foregroundStyle(ChatInk.onAccent)
                        .padding(.top, 4)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .tracking(-0.3)
        .padding(14)
        .background(isUnread(n) ? ArcaTheme.surface2 : ArcaTheme.surface,
                    in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous)
            .strokeBorder(isUnread(n) ? ArcaTheme.line2 : ArcaTheme.line))
        .contentShape(Rectangle())
    }

    private func icon(_ kind: ArcaNotice.Kind) -> some View {
        Image(systemName: symbol(kind))
            .font(.system(size: 15, weight: .semibold))
            .foregroundStyle(ArcaTheme.o1)
            .frame(width: 36, height: 36)
            .background(ArcaTheme.ember.opacity(0.16), in: RoundedRectangle(cornerRadius: 11, style: .continuous))
    }

    private func symbol(_ kind: ArcaNotice.Kind) -> String {
        switch kind {
        case .shortcut: "button.programmable"
        case .needsYou: "hand.raised.fill"
        case .done: "checkmark"
        case .notes: "doc.text.fill"
        case .announcement: "megaphone.fill"
        }
    }

    private func eyebrow(_ kind: ArcaNotice.Kind) -> String {
        switch kind {
        case .announcement: L("Arca 소식", "From Arca")
        case .shortcut: L("시작하기", "Get started")
        case .needsYou: L("확인 필요", "Needs you")
        case .done: L("완료", "Done")
        case .notes: L("회의록", "Notes")
        }
    }
}
#endif
