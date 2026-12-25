import ArcaVoiceCore
import Foundation
import Synchronization
import Testing
@testable import Intelligence

/// The notes of the free engine. The model is small, so what counts is what is
/// left of its answers once they were held against the talk.
@Suite struct OnDeviceSummarizerTests {
    private struct Model: NoteModel {
        var onFacts: @Sendable (String) throws -> PageFacts = { _ in PageFacts(topic: "", facts: [], decisions: []) }
        var onTasks: @Sendable (String) throws -> [PageTask] = { _ in [] }
        var onTitle: @Sendable (String) throws -> String = { _ in "봄 팝업 회의" }
        func facts(in text: String, korean: Bool) async throws -> PageFacts { try onFacts(text) }
        func tasks(in text: String, korean: Bool) async throws -> [PageTask] { try onTasks(text) }
        func title(of points: String, korean: Bool) async throws -> String { try onTitle(points) }
    }

    private func lines(_ said: (String, String)...) -> [OnDeviceSummarizer.Line] {
        said.enumerated().map { .init(who: $1.0, text: $1.1, start: Double($0) * 10) }
    }

    private func checked(_ lines: [OnDeviceSummarizer.Line], facts: [CitedLine] = [], decisions: [CitedLine] = [],
                         tasks: [PageTask] = []) -> OnDeviceSummarizer.Page {
        OnDeviceSummarizer.checked(PageFacts(topic: "팝업", facts: facts, decisions: decisions), tasks,
                                   on: lines.indices, of: lines, limits: .init(pages: 1))
    }

    private func talk(_ said: [(String, String)]) -> AttributedTranscript {
        AttributedTranscript(turns: said.enumerated().map {
            SpeakerTurn(speakerKey: $1.0, text: $1.1, start: Double($0) * 10, end: Double($0) * 10 + 9, channel: .microphone)
        })
    }

    // MARK: What is kept

    @Test func aCopiedSentenceIsShownAsItWasSaid() {
        let rent = lines(("지우", "안녕하세요, 시작할까요?"),
                         ("하늘", "네, 임대료는 월 300만 원에서 350만 원으로 올랐어요. 주차는 두 대까지 돼요."))
        let copy = [CitedLine(line: 2, text: "임대료는 월 300만 원에서 350만 원으로 올랐다.")]
        #expect(checked(rent, facts: copy).points == ["하늘: 임대료는 월 300만 원에서 350만 원으로 올랐어요."])
        // One voice: its name in front of every point would say nothing.
        let alone = rent.map { OnDeviceSummarizer.Line(who: "하늘", text: $0.text, start: $0.start) }
        #expect(checked(alone, facts: copy).points == ["임대료는 월 300만 원에서 350만 원으로 올랐어요."])
        // One line off still finds the sentence.
        #expect(checked(rent, facts: [CitedLine(line: 1, text: copy[0].text)]).points.first?.hasPrefix("하늘:") == true)
    }

    @Test func aNumberNobodySaidIsDropped() {
        let rent = lines(("지우", "임대료가 얼마였죠?"), ("하늘", "성수점 임대료는 월 300만 원이에요."))
        #expect(checked(rent, facts: [CitedLine(line: 2, text: "성수점 임대료는 월 400만 원이다.")]).points.isEmpty)
        #expect(checked(rent, facts: [CitedLine(line: 9, text: "성수점 임대료는 월 300만 원이다.")]).points.isEmpty)
        #expect(checked(rent, facts: [CitedLine(line: 1, text: "임대료가 얼마였죠?")]).points.isEmpty, "a question is no fact")
    }

    @Test func aDecisionNeedsSomebodyToSettleIt() {
        // The model is often a line off, so a decision is also looked for in the
        // lines next to the one it names.
        let poster = lines(("지우", "포스터는 색을 하나만 쓰는 게 낫지 않을까요?"), ("하늘", "그럼 포스터는 한 가지 색으로 하죠."),
                           ("지우", "그쪽이 멀리서도 잘 보이긴 해요."), ("하늘", "네, 인쇄소에도 그렇게 말해 둘게요."),
                           ("지우", "현수막 수량도 오늘 안에 같이 정하죠."))
        let page = checked(poster, decisions: [CitedLine(line: 1, text: "포스터는 한 가지 색으로 하기로 했다."),
                                               CitedLine(line: 5, text: "현수막 수량도 오늘 안에 같이 정하죠.")])
        #expect(page.decisions == ["하늘: 그럼 포스터는 한 가지 색으로 하죠."])
        // It opens a question. Worth a point, but nothing is settled.
        #expect(page.points == ["지우: 현수막 수량도 오늘 안에 같이 정하죠."])
    }

    @Test func whatTheModelMissesIsFoundByItsWords() {
        let talk = lines(("화자 1", "안녕하세요, 저는 한빛의 박서연입니다."), ("화자 2", "계약서는 어제 메일로 보냈어요."),
                         ("화자 1", "좋네요, 감사합니다."), ("화자 2", "간판은 아직 못 끝냈어요. 다음 주에나 될 것 같아요."))
        let points = checked(talk).points
        #expect(points.count == 3)
        #expect(points.first?.contains("박서연입니다") == true)
        #expect(points.contains("화자 2: 계약서는 어제 메일로 보냈어요."))
        #expect(points.last?.contains("아직 못 끝냈어요") == true)
    }

    @Test func whatIfsAndTheExamplesStayOut() {
        let talk = lines(("지우", "만약 백 명이 오면 자리가 모자라겠죠."), ("하늘", "도면은 A안으로 보냈고 창고 열쇠는 관리실에 있어요."))
        #expect(checked(talk, facts: [CitedLine(line: 1, text: "만약 백 명이 오면 자리가 모자라겠죠.")]).points
            .allSatisfy { !$0.contains("백 명") })
        // The letters the question explains itself with, handed back as an answer.
        #expect(checked(talk, facts: [CitedLine(line: 2, text: "도면은 ㄱ안으로 보냈고 창고 열쇠는 관리실에 있다.")]).points
            .allSatisfy { !$0.contains("ㄱ") })
        let office = lines(("Ada", "The plan is ready and we go with option A on Monday."), ("Ben", "Good, option A it is."))
        #expect(!checked(office, facts: [CitedLine(line: 1, text: "The plan is ready with option A on Monday.")]).points.isEmpty)
        #expect(checked(office, facts: [CitedLine(line: 1, text: "The plan is ready with option C on Monday.")]).points.isEmpty)
    }

    // MARK: To-dos

    @Test func aTaskBelongsToWhoeverPromisesIt() {
        let talk = lines(("지우", "시안 두 개를 볼 수 있을까요?"), ("하늘", "네, 제가 금요일까지 시안 두 개 보내드릴게요."),
                         ("지우", "주차는 누가 물어보죠?"), ("하늘", "글쎄요."))
        let page = checked(talk, tasks: [PageTask(line: 1, what: "시안 두 개 보내기", due: ""),
                                         PageTask(line: 2, what: "시안 두 개 보내기", due: "내일"),
                                         PageTask(line: 3, what: "주차 물어보기", due: "")])
        #expect(page.tasks.map(\.text) == ["시안 두 개 보내기"], "one promise is one task, and nobody took the other")
        #expect(page.tasks.first?.assigneeName == "하늘")
        #expect(page.tasks.first?.dueText == "금요일까지", "as it was said, not as the model has it")
        #expect(page.tasks.first?.evidence == [10])
    }

    // MARK: Pages

    @Test func aLongTalkIsReadInPagesAndSaysEverythingOnce() async throws {
        let said = (0..<120).map { ("화자 \($0 % 3 + 1)", "\($0)번 상자는 창고 \($0 % 7)번 칸에 넣어 두면 되고 열쇠는 관리실에 있어요.") }
        let pages = Mutex<[String]>([])
        let model = Model(onFacts: { text in
            pages.withLock { $0.append(text) }
            let first = text.split(separator: "\n")[0], line = Int(first.split(separator: " ")[0])!
            return PageFacts(topic: "창고 \(line)", facts: [CitedLine(line: line, text: String(first.split(separator: ": ")[1]))],
                             decisions: [])
        })
        let notes = try await OnDeviceSummarizer(model: model, pauses: []).summarize(talk(said), userNotes: nil, style: .meetingSummary)
        let read = pages.withLock { $0 }
        #expect((4...12).contains(read.count))
        #expect(read.flatMap { $0.split(separator: "\n") }.count == 120, "no line is skipped or read twice")
        #expect(notes.summaryMarkdown.components(separatedBy: "번 상자는").count - 1 == read.count)
        #expect(notes.title == "봄 팝업 회의")
    }

    @Test func aPageThatIsTooLongIsReadInHalves() async throws {
        let said = [("지우", "입장권은 이만 원이고 학생은 만 원만 받아요."), ("하늘", "좋아요, 무대는 동쪽 문 옆에 두기로 해요."),
                    ("지우", "물은 천 병을 주문했어요."), ("하늘", "비가 오면 실내 체육관을 쓰면 돼요.")]
        let model = Model(onFacts: { text in
            let page = text.split(separator: "\n")
            if page.count > 1 { throw NoteModelError.tooLong }
            let line = Int(page[0].split(separator: " ")[0])!
            return PageFacts(topic: "행사", facts: [CitedLine(line: line, text: said[line - 1].1)], decisions: [])
        })
        let notes = try await OnDeviceSummarizer(model: model, pauses: []).summarize(talk(said), userNotes: nil, style: .meetingSummary)
        for (_, line) in said { #expect(notes.summaryMarkdown.contains(line.replacingOccurrences(of: "좋아요, ", with: ""))) }
    }

    // MARK: Failures

    @Test func aRefusedAnswerCostsOnlyItself() async throws {
        let said = [("지우", "제가 내일까지 견적서 보낼게요."), ("하늘", "계약서는 어제 메일로 보냈어요.")]
        let model = Model(onFacts: { _ in throw NoteModelError.refused },
                          onTasks: { _ in [PageTask(line: 1, what: "견적서 보내기", due: "내일까지")] },
                          onTitle: { _ in throw NoteModelError.refused })
        let notes = try await OnDeviceSummarizer(model: model, pauses: []).summarize(talk(said), userNotes: nil, style: .meetingSummary)
        #expect(notes.actionItems.map(\.text) == ["견적서 보내기"])
        #expect(notes.summaryMarkdown.contains("계약서는 어제 메일로 보냈어요."))
        #expect(notes.title == "나눈 이야기", "without a title from the model the first heading stands in")
        let silent = Model(onFacts: { _ in throw NoteModelError.refused }, onTasks: { _ in throw NoteModelError.refused })
        await #expect(throws: NoteModelError.refused) {
            try await OnDeviceSummarizer(model: silent, pauses: []).summarize(talk(said), userNotes: nil, style: .meetingSummary)
        }
    }

    @Test func aBusyModelIsAskedAgain() async throws {
        let said = [("지우", "입장권은 이만 원이고 학생은 만 원만 받아요."), ("하늘", "네.")]
        let asked = Mutex(0)
        let model = Model(onFacts: { _ in
            guard asked.withLock({ $0 += 1; return $0 }) > 2 else { throw NoteModelError.notNow }
            return PageFacts(topic: "입장권", facts: [CitedLine(line: 1, text: said[0].1)], decisions: [])
        })
        let patient = OnDeviceSummarizer(model: model, pauses: [.zero, .zero])
        let notes = try await patient.summarize(talk(said), userNotes: nil, style: .meetingSummary)
        #expect(notes.summaryMarkdown.contains("입장권은 이만 원이고"))
        // Still away: the notes are owed, not written with a hole in them.
        let away = Model(onFacts: { _ in throw NoteModelError.notNow })
        await #expect(throws: NoteModelError.notNow) {
            try await OnDeviceSummarizer(model: away, pauses: [.zero]).summarize(talk(said), userNotes: nil, style: .meetingSummary)
        }
    }

    /// A note without a word counts as one that is still to be written, and the
    /// app would go on trying.
    @Test func aTalkWithNothingInItSaysHowItBegan() async throws {
        let said = [("지우", "아, 네."), ("하늘", "그러게요."), ("지우", "날씨가 참 좋네요.")]
        let notes = try await OnDeviceSummarizer(model: Model(), pauses: []).summarize(talk(said), userNotes: nil, style: .meetingSummary)
        #expect(notes.summaryMarkdown.contains("아, 네. 그러게요. 날씨가 참 좋네요."))
        #expect(notes.decisions.isEmpty && notes.actionItems.isEmpty)
        #expect(OnDeviceSummarizer.opening(lines(("지우", String(repeating: "가나다 ", count: 90)))).count <= 160)
    }
}
