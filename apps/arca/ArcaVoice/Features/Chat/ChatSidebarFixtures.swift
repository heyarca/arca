#if DEBUG
import Foundation
import SwiftData
import ArcaVoiceKit

/// Inert sidebar fixtures for screenshots: rows and projects written once,
/// no request sent. Only runs with `-arcaSidebarFixture` on a debug build.
@MainActor
enum ChatSidebarFixtures {
    /// Home and the chat tab both ask for the fixture on launch; a second
    /// reset would wipe the projects the suggestion was matched against.
    private static var seededThisLaunch = false

    static func seed(context: ModelContext) {
        guard !seededThisLaunch else { return }
        seededThisLaunch = true
        // Each UI test starts from the same fixture: only rows this file wrote
        // are removed, and only on a debug build launched with the flag.
        if ProcessInfo.processInfo.arguments.contains("-arcaSidebarFixture") {
            let fixtures = (try? context.fetch(FetchDescriptor<ChatLogEntry>(
                predicate: #Predicate { $0.conversationId.starts(with: "sidebar-fixture") }))) ?? []
            for entry in fixtures { context.delete(entry) }
            try? context.save()
            ChatProjectsStore.shared.resetForFixtures()
        }
        let marker = "sidebar-fixture-air-1"
        let existing = (try? context.fetchCount(FetchDescriptor<ChatLogEntry>(
            predicate: #Predicate { $0.conversationId == marker }))) ?? 0
        guard existing == 0 else { return }
        let korean = ArcaLanguage.isKorean
        let koreanRows: [(String, String, String, Double)] = [
            ("sidebar-fixture-air-1", "제주항공 무료취소 문의해줘", "무료취소는 출발 24시간 전까지 가능해요. 예약번호를 알려주시면 바로 확인할게요.", -3_600),
            ("sidebar-fixture-air-2", "제주항공 링크 요청 재통화 부탁해", "상담원에게 링크를 문자로 다시 보내달라고 요청했어요.", -86_400),
            ("sidebar-fixture-hosp", "나사렛국제병원 예약 문의", "다음 주 화요일 오전 10시가 비어 있어요.", -172_800),
            ("sidebar-fixture-sk", "SK텔링크 00700 국제전화 환불 재요청", "환불 접수 번호를 받아 두었어요. 3영업일 안에 처리된대요.", -14_400),
            ("sidebar-fixture-deck", "투자사 미팅 자료 정리해줘", "슬라이드 세 장을 줄이자는 피드백을 반영했어요.", -777_600),
        ]
        let englishRows: [(String, String, String, Double)] = [
            ("sidebar-fixture-air-1", "Ask Jeju Air about free cancellation", "Free cancellation runs until 24 hours before departure.", -3_600),
            ("sidebar-fixture-air-2", "Call Jeju Air back about the link", "I asked them to text the link again.", -86_400),
            ("sidebar-fixture-hosp", "Book Nazareth hospital appointment", "Tuesday 10 AM next week is open.", -172_800),
            ("sidebar-fixture-sk", "SK Telink 00700 refund follow-up", "Refund ticket filed; three business days.", -14_400),
            ("sidebar-fixture-deck", "Prepare the investor meeting deck", "Folded in the feedback to cut three slides.", -777_600),
        ]
        let rows = korean ? koreanRows : englishRows
        for (id, ask, reply, offset) in rows {
            let at = Date.now.addingTimeInterval(offset)
            context.insert(ChatLogEntry(role: "user", text: ask, conversationId: id, createdAt: at.addingTimeInterval(-30)))
            context.insert(ChatLogEntry(role: "assistant", text: reply, conversationId: id, createdAt: at))
        }
        try? context.save()

        let store = ChatProjectsStore.shared
        let airName = korean ? "제주항공" : "Jeju Air"
        store.createProject(named: airName, placing: "sidebar-fixture-air-1")
        if let air = store.state.existingProject(named: airName) {
            store.place("sidebar-fixture-air-2", in: air.id)
        }
        store.createProject(named: korean ? "투자 준비" : "Fundraising", placing: "sidebar-fixture-deck")
        store.createProject(named: korean ? "병원" : "Health", placing: "sidebar-fixture-hosp")
    }

    /// A chat one exchange in, so the inline project prompt shows.
    static let suggestionConversationId = "sidebar-fixture-suggest"

    static func seedSuggestion(context: ModelContext) -> [ChatLogEntry] {
        let id = suggestionConversationId
        let existing = (try? context.fetch(FetchDescriptor<ChatLogEntry>(
            predicate: #Predicate { $0.conversationId == id }, sortBy: [SortDescriptor(\.createdAt)]))) ?? []
        let korean = ArcaLanguage.isKorean
        let ask = korean ? "제주항공 수하물 추가 요금 알려줘" : "What does Jeju Air charge for extra baggage?"
        let reply = korean ? "국내선은 15kg 초과 시 kg당 2,000원이에요. 사전 구매하면 더 싸요."
            : "Domestic flights charge per kg over 15 kg; buying ahead is cheaper."
        if !existing.isEmpty {
            // Match again against the projects as they are now.
            ChatProjectsStore.shared.noteExchange(conversationId: id, userTexts: [ask], replyText: reply, allowModel: false)
            return existing
        }
        let user = ChatLogEntry(role: "user", text: ask, conversationId: id, createdAt: .now.addingTimeInterval(-20))
        let assistant = ChatLogEntry(role: "assistant", text: reply, conversationId: id, createdAt: .now)
        context.insert(user)
        context.insert(assistant)
        try? context.save()
        ChatProjectsStore.shared.noteExchange(conversationId: id, userTexts: [ask], replyText: reply, allowModel: false)
        return [user, assistant]
    }
}
#endif
