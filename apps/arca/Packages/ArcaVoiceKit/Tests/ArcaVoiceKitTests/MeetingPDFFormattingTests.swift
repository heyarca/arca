import ArcaVoiceKit
import Foundation
import PDFKit
import Testing

@MainActor
struct MeetingPDFFormattingTests {
    @Test func sharedFilePreservesMeetingStructure() throws {
        let session = RecordingSession(title: "법인 전환과 운영 회의", source: .macMeeting,
                                       directoryName: "pdf-formatting-fixture",
                                       createdAt: Date(timeIntervalSince1970: 1_795_000_000))
        session.duration = 1_980
        let note = SessionNote()
        note.summaryMarkdown = """
        팀은 법인명 전환 일정과 다음 스프린트의 업무 범위를 검토했습니다.
        기존 고객에게는 도메인 변경 일정을 먼저 안내하기로 했습니다.

        ## 법인명 전환과 도메인
        - 기존 도메인과 **새 도메인**을 전환 기간 동안 함께 운영합니다.
        - 안내 메일에 새 로그인 주소와 문의 창구를 담습니다.

        **회의 운영과 스프린트**
        다음 스프린트부터 회의 말미에 결정사항과 담당자를 확인합니다.
        """
        note.decisionsJSON = try JSONEncoder().encode(["기존 도메인 병행 운영", "다음 스프린트에 전환 점검"])
        note.actionItemsJSON = try JSONEncoder().encode([
            MeetingNotes.ActionItem(text: "도메인 안내문 초안 작성", assigneeName: "김하늘", dueText: "다음 금요일")
        ])
        session.note = note
        let file = try #require(MeetingNoteExport.pdfFile(for: session))
        defer { try? FileManager.default.removeItem(at: file.deletingLastPathComponent()) }
        let document = try #require(PDFDocument(url: file))
        let page = try #require(document.page(at: 0))
        let text = try #require(page.string)
        let styled = try #require(page.attributedString)
        let bounds = page.bounds(for: .mediaBox)
        #expect(abs(bounds.width - 595.28) < 0.1 && abs(bounds.height - 841.89) < 0.1)
        #expect(text.contains("Arca") && text.contains("법인 전환과 운영 회의"))
        #expect(text.contains("33m") || text.contains("33분"))
        #expect(text.contains("법인명 전환과 도메인") && text.contains("회의 운영과 스프린트"))
        #expect(text.filter { $0 == "•" }.count == 5)
        #expect(text.contains("도메인 안내문 초안 작성") && text.contains("김하늘") && text.contains("다음 금요일"))
        #expect(!text.contains("##") && !text.contains("**"))
        #expect(!text.contains("참석자:") && !text.contains("Attendees:"))
        let heading = (styled.string as NSString).range(of: "법인명 전환과 도메인")
        let body = (styled.string as NSString).range(of: "기존 도메인과")
        try #require(heading.location != NSNotFound && body.location != NSNotFound)
        let headingBox = try #require(page.selection(for: heading)?.bounds(for: page))
        let bodyBox = try #require(page.selection(for: body)?.bounds(for: page))
        #expect(headingBox.height > bodyBox.height)
        #expect(text.split(whereSeparator: \.isNewline).contains("1"))
    }
}
