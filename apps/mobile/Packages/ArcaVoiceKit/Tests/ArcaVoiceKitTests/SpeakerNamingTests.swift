import Foundation
import Testing
@testable import ArcaVoiceCore
@testable import Store

@MainActor @Suite struct SpeakerNamingTests {
    private func meeting() throws -> RecordingSession {
        let session = RecordingSession(title: "화자 2와 장소 회의", source: .voiceMemo)
        session.segments = [
            StoredSegment(text: "하나", start: 0, end: 1, channel: .microphone, speakerKey: "화자 1"),
            StoredSegment(text: "둘", start: 1, end: 2, channel: .microphone, speakerKey: "화자 2"),
            StoredSegment(text: "셋", start: 2, end: 3, channel: .systemAudio, speakerKey: "voice-7"),
            StoredSegment(text: "넷", start: 3, end: 4, channel: .microphone, speakerKey: "화자 2"),
        ]
        session.segments[2].relaySpeakerName = "화자 2"
        let note = SessionNote(roughMarkdown: "화자 2 이름 물어보기")
        note.summaryMarkdown = "화자 2가 표를 맡아요. 화자 20은 없어요."
        note.enhancedMarkdown = "화자 2의 의견"
        note.relayTopics = [.init(title: "화자 2의 제안", body: "- 화자 2는 찬성")]
        note.decisionsJSON = try JSONEncoder().encode(["성수로 정함 — 근거: 화자 2의 조사 (결정: 화자 2)"])
        note.actionItemsJSON = try JSONEncoder().encode([
            MeetingNotes.ActionItem(text: "화자 2에게 표 보내기", assigneeName: "화자 1", todoTaskUID: "task-1"),
            MeetingNotes.ActionItem(text: "표 만들기", assigneeName: "화자 2", evidence: [1]),
        ])
        session.note = note
        return session
    }

    private func names(_ session: RecordingSession) -> [String] {
        session.segments.sorted { $0.start < $1.start }.map(session.speakerLabel(for:))
    }

    @Test func oneCorrectionReachesEveryPartOfTheMeeting() throws {
        let session = try meeting()
        session.rename(speaker: "화자 2", to: " 지훈 ")
        #expect(names(session) == ["화자 1", "지훈", "지훈", "지훈"])
        #expect(session.title == "지훈과 장소 회의")
        let note = try #require(session.note)
        #expect(note.summaryMarkdown == "지훈이 표를 맡아요. 화자 20은 없어요.")
        #expect(note.enhancedMarkdown == "지훈의 의견")
        #expect(note.relayTopics == [.init(title: "지훈의 제안", body: "- 지훈은 찬성")])
        #expect(note.roughMarkdown == "화자 2 이름 물어보기", "the user's own notes are not rewritten")
        let decisions = try JSONDecoder().decode([String].self, from: #require(note.decisionsJSON))
        #expect(decisions == ["성수로 정함 — 근거: 지훈의 조사 (결정: 지훈)"])
        let items = try JSONDecoder().decode([MeetingNotes.ActionItem].self, from: #require(note.actionItemsJSON))
        #expect(items == [
            MeetingNotes.ActionItem(text: "지훈에게 표 보내기", assigneeName: "화자 1", todoTaskUID: "task-1"),
            MeetingNotes.ActionItem(text: "표 만들기", assigneeName: "지훈", evidence: [1]),
        ])
    }

    @Test func aRelayedLineKeepsItsVoiceKey() throws {
        let session = try meeting()
        session.rename(speaker: "화자 2", to: "지훈")
        let relayed = try #require(session.segments.first { $0.text == "셋" })
        #expect(relayed.speakerKey == "voice-7")
        #expect(relayed.relaySpeakerName == "지훈")
    }

    @Test func movingOneLineLeavesTheOthersAndTheNotes() throws {
        let session = try meeting()
        let line = try #require(session.segments.first { $0.text == "넷" })
        session.assign([line], to: "서연")
        #expect(names(session) == ["화자 1", "화자 2", "화자 2", "서연"])
        #expect(session.note?.summaryMarkdown == "화자 2가 표를 맡아요. 화자 20은 없어요.")
    }

    @Test func correctingAWrongGuessDoesNotRenameTheOtherPerson() {
        let jihun = SpeakerRecord(name: "지훈", colorHex: "", email: "jihun@example.com")
        let second = SpeakerRecord(name: "화자 2", colorHex: "")
        let dana = SpeakerRecord(name: "Dana", colorHex: "")
        let known = [jihun, second, dana]
        func find(_ name: String, _ old: String, edits: Bool = false) -> SpeakerRecord? {
            SpeakerRecord.known(as: name, before: old, editsPerson: edits, in: known)
        }
        #expect(find("서연", "지훈") == nil)
        #expect(find("서연", "지훈", edits: true) === jihun)
        #expect(find("서연", "화자 2") === second)
        #expect(find("dana", "화자 2") === dana)
        #expect(find("Dana", "지훈", edits: true) === dana)
    }

    @Test func anEmptyOrUnchangedNameChangesNothing() throws {
        let session = try meeting()
        let before = session.note?.actionItemsJSON
        session.rename(speaker: "화자 2", to: "  ")
        session.rename(speaker: "화자 2", to: "화자 2")
        #expect(names(session) == ["화자 1", "화자 2", "화자 2", "화자 2"])
        #expect(session.note?.actionItemsJSON == before)
    }
}
