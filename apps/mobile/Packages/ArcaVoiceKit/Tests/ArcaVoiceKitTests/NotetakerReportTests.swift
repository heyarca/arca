import Testing
@testable import ArcaVoiceCore
@testable import Intelligence

@Suite struct NotetakerReportTests {
    @Test func readsBackWhatTheSummarizerComposed() {
        let topics = [
            MeetingNotes.Topic(title: "팝업 장소 · 성수", timeRange: "00:03:12–00:21:40",
                               keyPoints: ["1안은 임대료가 낮아요", "2안은 유동 인구가 많아요"],
                               quotes: ["주말 하루만 봐도 차이가 커요"]),
            MeetingNotes.Topic(title: "시간 없는 주제", keyPoints: ["한 가지"]),
            MeetingNotes.Topic(title: "제목만 있는 주제", timeRange: "21:40"),
        ]
        let decisions = [
            MeetingNotes.Decision(decision: "성수로 정함", rationale: "유동 인구", decidedBy: "서연"),
            MeetingNotes.Decision(decision: "로고는 그대로"),
        ]
        let summary = MeetingNotes.composeSummaryMarkdown(
            overview: "장소를 정했어요.\n\n- 예산은 다음 주", topics: topics, openQuestions: ["주차는 되나요?"])
        let report = NotetakerReport(summary: summary, decisions: decisions.map(\.line))
        #expect(report.gist == "장소를 정했어요.\n\n- 예산은 다음 주")
        #expect(report.topics == topics)
        #expect(report.decisions == decisions)
        #expect(report.openQuestions == ["주차는 되나요?"])
        #expect(NotetakerReport.seconds(report.topics[0].timeRange) == 192)
    }

    @Test func readsTheOlderLayoutInBothLanguages() {
        let korean = NotetakerReport(summary: "한 줄 요약.\n\n**가격**\n- 올려요\n\n**미해결 질문**\n- 언제?")
        #expect(korean.gist == "한 줄 요약.")
        #expect(korean.topics == [MeetingNotes.Topic(title: "가격", keyPoints: ["올려요"])])
        #expect(korean.openQuestions == ["언제?"])
        let english = NotetakerReport(summary: "Short.\n\n**Open questions**\n- When?")
        #expect(english.topics.isEmpty)
        #expect(english.openQuestions == ["When?"])
    }

    @Test func keepsEveryLineOfTextItDoesNotKnow() {
        let summary = """
        첫 문단이에요.
        ## 주제별 상세
        제목 없이 쓴 줄
        # 다른 제목
        그냥 문장
        1. 번호 목록
        * 별표 목록
        **굵은 말** 뒤에 글이 이어져요
        > 인용
        ### Open Questions
        줄표 없는 질문
        #해시태그
        """
        let report = NotetakerReport(summary: summary)
        let shown = ([report.gist] + report.topics.flatMap { [$0.title] + $0.keyPoints + $0.quotes }
                     + report.openQuestions).joined(separator: "\n")
        for text in ["첫 문단이에요.", "제목 없이 쓴 줄", "다른 제목", "그냥 문장", "1. 번호 목록", "별표 목록",
                     "**굵은 말** 뒤에 글이 이어져요", "인용", "줄표 없는 질문", "#해시태그"] {
            #expect(shown.contains(text), "\(text) disappeared")
        }
        #expect(NotetakerReport(summary: "").isEmpty)
    }

    @Test(arguments: ["그냥 결정", "가격 인상 — 근거: 원가 (결정: 김 대표 (재무))", "빈 이유 — 근거: ", "이름 없음 (결정: )",
                      "괄호만 (참고)", "A (결정: B) 이후", "이유만 — 근거: 둘 — 근거: 셋"])
    func aDecisionLineSurvivesTheRoundTrip(line: String) {
        #expect(MeetingNotes.Decision(line: line).line == line)
    }

    @Test func timeRangesThatAreNotTimesStayInTheTitle() {
        let report = NotetakerReport(summary: "**10:30 회의 · 준비**\n- 하나\n\n**초반 · 인사**\n- 둘")
        #expect(report.topics.map(\.title) == ["10:30 회의 · 준비", "초반 · 인사"])
        #expect(NotetakerReport.seconds("1:02:03 – 1:05:00") == 3723)
        #expect(NotetakerReport.seconds("약 3분") == nil)
        #expect(NotetakerReport.seconds("12") == nil)
    }

    @Test(arguments: [
        ("화자 2가 자료를 보내요.", "지훈", "지훈이 자료를 보내요."),
        ("화자 2가 자료를 보내요.", "서연 매니저", "서연 매니저가 자료를 보내요."),
        ("화자 2는 화자 2의 표를 화자 2로 옮겨요", "지훈", "지훈은 지훈의 표를 지훈으로 옮겨요"),
        ("화자 2로", "하늘", "하늘로"),
        ("화자 2와 화자 20, 화자 21이", "지수", "지수와 화자 20, 화자 21이"),
        ("화자2님께 확인 (화자 2)", "지수", "지수님께 확인 (지수)"),
        ("화자 2가격", "지수", "지수가격"),
        ("화자 2가 말했고", "Kim", "Kim가 말했고"),
        ("화자 2(지훈)가 화자 2 (지훈)에게, 화자 2(민수)", "지훈", "지훈이 지훈에게, 지훈(민수)"),
        ("지훈(화자 2)는 지훈 (화자 2)의 표를, 김지훈(화자 2)", "지훈", "지훈은 지훈의 표를, 김지훈(지훈)"),
        ("화자 2(A+B)와 A+B(화자 2)", "A+B", "A+B와 A+B"),
    ])
    func aNumberedLabelBecomesTheNameInProse(text: String, name: String, expected: String) {
        #expect(SpeakerLabel.rename("화자 2", to: name, in: text) == expected)
    }

    @Test func proseKeepsRealNamesAndUnrelatedWords() {
        #expect(SpeakerLabel.rename("민", to: "지수", in: "국민 은행, 민이 확인") == "국민 은행, 민이 확인")
        #expect(SpeakerLabel.rename("Speaker 1", to: "Dana", in: "speaker 1 asked Speaker 12; Loudspeaker 1")
                == "Dana asked Speaker 12; Loudspeaker 1")
        #expect(SpeakerLabel.rename("화자 2", to: "", in: "화자 2가") == "화자 2가")
        #expect(SpeakerLabel.rename("화자 2", to: "$1\\", in: "화자 2의 말") == "$1\\의 말")
    }

    @Test func theDecidingNameChangesEvenWhenItIsAPlainName() {
        #expect(SpeakerLabel.rename("민", to: "지수", inDecision: "국민 은행으로 — 근거: 수수료 (결정: 민)")
                == "국민 은행으로 — 근거: 수수료 (결정: 지수)")
        #expect(SpeakerLabel.rename("화자 3", to: "하린", inDecision: "화자 3이 맡음 (결정: 화자 3, 서연)")
                == "하린이 맡음 (결정: 하린, 서연)")
    }

    @Test func onlyUnnamedVoicesAskForAName() {
        for label in ["화자 1", "Speaker 12", "상대", "Other", "guest b"] { #expect(SpeakerLabel.needsName(label)) }
        for label in ["나", "Me", "서연", "Speakerphone"] { #expect(!SpeakerLabel.needsName(label)) }
    }
}
