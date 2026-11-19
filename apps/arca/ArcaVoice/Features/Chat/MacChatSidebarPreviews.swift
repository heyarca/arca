#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import AppKit
import ArcaVoiceKit

/// The Mac chat column with projects, rendered from the real
/// `CompanionHomeView` over an in-memory store and an in-memory projects
/// file. Runs from `-arcaRenderChatSidebar <dir>` before keys load or the
/// relay starts — no account, network or disk state involved.
@MainActor
enum MacChatSidebarPreviews {
    private static let container: ModelContainer = {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
                             SpeakerRecord.self, SessionNote.self, TodoTask.self, TaskStep.self,
                             ChatLogEntry.self, MemoryFact.self, ReplyProposal.self, ActionProposal.self])
        return try! ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
    }()

    private static let rows: [(String, String, String, Double, String?)] = [
        ("air-1", "제주항공 무료취소 문의해줘", "무료취소는 출발 24시간 전까지 가능해요. 예약번호를 알려주시면 바로 확인할게요.", -3_600, "제주항공"),
        ("air-2", "제주항공 링크 요청 재통화 부탁해", "상담원에게 링크를 문자로 다시 보내달라고 요청했어요.", -86_400, "제주항공"),
        ("hosp", "나사렛국제병원 예약 문의", "다음 주 화요일 오전 10시가 비어 있어요.", -172_800, "병원"),
        ("deck", "투자사 미팅 자료 정리해줘", "슬라이드 세 장을 줄이자는 피드백을 반영했어요.", -777_600, "투자 준비"),
        ("sk", "SK텔링크 00700 국제전화 환불 재요청", "환불 접수 번호를 받아 두었어요. 3영업일 안에 처리된대요.", -14_400, nil),
        ("plan", "내일 일정 정리해줘", "오전 두 건, 오후 리뷰 하나예요.", -30_000, nil),
    ]

    static func render(to directory: URL) {
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let context = container.mainContext
        for (id, ask, reply, offset, _) in rows {
            let at = Date.now.addingTimeInterval(offset)
            context.insert(ChatLogEntry(role: "user", text: ask, conversationId: id, createdAt: at.addingTimeInterval(-30)))
            context.insert(ChatLogEntry(role: "assistant", text: reply, conversationId: id, createdAt: at))
        }
        let suggestAsk = "제주항공 수하물 추가 요금 알려줘"
        let suggestReply = "국내선은 15kg 초과 시 kg당 2,000원이에요. 사전 구매하면 더 싸요."
        context.insert(ChatLogEntry(role: "user", text: suggestAsk, conversationId: "suggest", createdAt: .now.addingTimeInterval(-20)))
        context.insert(ChatLogEntry(role: "assistant", text: suggestReply, conversationId: "suggest", createdAt: .now))
        try? context.save()

        // The shared store, swapped for an in-memory one so nothing is written.
        let store = ChatProjectsStore(persists: false)
        ChatProjectsStore.override = store
        defer { ChatProjectsStore.override = nil }
        let all = (try? context.fetch(FetchDescriptor<ChatLogEntry>(sortBy: [SortDescriptor(\.createdAt)]))) ?? []
        for (id, _, _, _, project) in rows {
            guard let project else { continue }
            store.createProject(named: project, placing: id)
        }
        store.refresh(from: all)
        store.noteExchange(conversationId: "suggest", userTexts: [suggestAsk], replyText: suggestReply, allowModel: false)

        func chat(_ id: String) -> ChatSession {
            let session = ChatSession(conversationId: id, isFixture: true)
            session.restore(from: all.filter { $0.conversationId == id })
            return session
        }
        let shots: [(String, ChatSession)] = [
            ("mac-01-sidebar-continued", chat("air-1")),
            ("mac-02-suggestion-prompt", chat("suggest")),
        ]
        for (name, session) in shots {
            for scheme in [ColorScheme.light] {
                MacWindowPreviews.capture(
                    HStack(spacing: 0) {
                        MacChatList(entries: all, store: store, ownerName: "Arca",
                                    selectedID: session.conversationId, onNew: {}, onOpen: { _ in }, onDelete: { _ in })
                        CompanionChatThread(chat: session, onBack: {})
                    }
                    .allowsHitTesting(false)
                    .modelContainer(container),
                    size: NSSize(width: 1440, height: 900), scheme: scheme,
                    to: directory.appendingPathComponent("\(name).png"))
            }
        }
    }
}
#endif
