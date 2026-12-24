#if DEBUG && targetEnvironment(simulator)
import ArcaVoiceKit
import Foundation
import SwiftData

/// An invented meeting for `-arcaLibraryPreview notetaker`. Nobody in it is real.
@MainActor
enum NotetakerPreviews {
    static let memo = L("성수 임대료 다시 확인\n포스터는 한 가지 색으로\n주차 문의하기", "Check the Seongsu rent again\nOne-colour poster\nAsk about parking")

    static func seed(in context: ModelContext) throws -> RecordingSession {
        let directoryName = "notetaker-preview"
        let existing = FetchDescriptor<RecordingSession>(predicate: #Predicate { $0.directoryName == directoryName })
        if let session = try context.fetch(existing).first { return session }

        let session = RecordingSession(title: L("봄 팝업 장소 정하기", "Choosing the spring pop-up space"),
                                       source: .voiceMemo, directoryName: directoryName,
                                       createdAt: Date(timeIntervalSince1970: 1_797_940_800))
        session.state = .ready
        session.duration = 42 * 60 + 8
        let (hana, ravi, juno) = (L("하나", "Hana"), L("라비", "Ravi"), L("주노", "Juno"))
        let (third, fourth) = (L("화자 3", "Speaker 3"), L("화자 4", "Speaker 4"))
        session.participants = [MeetingParticipant(name: hana), MeetingParticipant(name: juno, email: "juno@example.com")]
        let lines: [(String, Double, Double, String)] = [
            (hana, 4, 13, L("오늘은 팝업 장소를 정하고, 포스터까지 이야기하면 끝이에요.", "Today we pick the pop-up space, talk about the poster, and that's it.")),
            (ravi, 14, 29, L("후보는 성수랑 연남 두 곳이에요. 성수가 임대료는 높은데 주말에 지나가는 사람이 훨씬 많아요.", "There are two options, Seongsu and Yeonnam. Seongsu costs more, but far more people walk past on weekends.")),
            (third, 31, 43, L("제가 토요일에 두 곳 다 서 있어 봤는데, 하루만 봐도 차이가 커요.", "I stood at both on Saturday. One day was enough to see the difference.")),
            (hana, 45, 52, L("그럼 성수로 해요. 임대료는 라비가 한 번 더 확인해 주세요.", "Let's take Seongsu then. Ravi, please check the rent once more.")),
            (ravi, 53, 60, L("네, 월요일까지 계약 조건이랑 같이 정리할게요.", "Sure. I'll have it with the contract terms by Monday.")),
            (fourth, 1_214, 1_227, L("포스터는 색을 하나만 쓰면 좋겠어요. 멀리서도 바로 보이거든요.", "I'd use a single colour for the poster. You can see it from far away.")),
            (hana, 1_229, 1_236, L("좋아요. 시안 두 개만 먼저 볼 수 있을까요?", "I like that. Could we see two drafts first?")),
            (fourth, 1_237, 1_244, L("수요일에 두 개 보내 드릴게요.", "I'll send two on Wednesday.")),
            (third, 2_302, 2_311, L("그런데 주차는 되나요? 짐이 꽤 많아요.", "Is there parking, though? We have a lot to carry.")),
            (hana, 2_313, 2_320, L("그건 아직 모르겠어요. 건물에 물어봐야 해요.", "I don't know yet. We have to ask the building.")),
        ]
        session.segments = lines.map {
            StoredSegment(text: $0.3, start: $0.1, end: $0.2, channel: .microphone, speakerKey: $0.0, isFinal: true)
        }
        let note = SessionNote(roughMarkdown: memo)
        note.summaryMarkdown = MeetingNotes.composeSummaryMarkdown(
            overview: L("봄 팝업은 성수에서 열기로 했어요. 포스터는 한 가지 색으로 가고, 시안은 수요일에 봐요.",
                        "The spring pop-up will be in Seongsu. The poster uses one colour, with drafts on Wednesday."),
            topics: [
                .init(title: L("장소: 성수와 연남 비교", "Space: Seongsu or Yeonnam"), timeRange: "00:14–01:00",
                      keyPoints: [L("성수는 임대료가 높지만 주말에 지나가는 사람이 훨씬 많아요.", "Seongsu costs more, but far more people walk past on weekends."),
                                  L("\(third)이 토요일에 두 곳을 직접 비교했어요.", "\(third) compared both in person on Saturday.")],
                      quotes: [L("하루만 봐도 차이가 커요.", "One day was enough to see the difference.")]),
                .init(title: L("포스터", "Poster"), timeRange: "20:14–20:44",
                      keyPoints: [L("멀리서도 보이도록 색을 하나만 써요.", "A single colour, so it reads from far away."),
                                  L("\(fourth)가 시안 두 개를 먼저 보내요.", "\(fourth) sends two drafts first.")]),
            ],
            openQuestions: [L("건물에 주차할 수 있나요?", "Does the building have parking?")])
        note.decisionsJSON = try JSONEncoder().encode([
            MeetingNotes.Decision(decision: L("팝업은 성수에서 열어요.", "The pop-up will be in Seongsu."),
                                  rationale: L("주말에 지나가는 사람이 연남보다 훨씬 많아요.", "Far more people walk past there on weekends."), decidedBy: hana).line,
            MeetingNotes.Decision(decision: L("포스터에는 색을 하나만 써요.", "The poster uses one colour."), decidedBy: fourth).line,
        ])
        note.actionItemsJSON = try JSONEncoder().encode([
            MeetingNotes.ActionItem(text: L("성수 임대료와 계약 조건 정리", "Write up the Seongsu rent and contract terms"), assigneeName: ravi, dueDay: "2026-12-28"),
            MeetingNotes.ActionItem(text: L("포스터 시안 두 개 보내기", "Send two poster drafts"), assigneeName: fourth, dueDay: "2026-12-23"),
            MeetingNotes.ActionItem(text: L("건물에 주차 문의", "Ask the building about parking"), needsOwner: true),
        ])
        session.note = note
        context.insert(session)
        context.insert(SpeakerRecord(name: L("소피", "Sophie"), colorHex: ""))
        try context.save()
        return session
    }
}
#endif
