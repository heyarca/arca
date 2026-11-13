#if os(macOS)
import SwiftUI
import ArcaVoiceKit

/// The first minutes after hatching: the floating ARCA flies to each place in
/// the app and explains it in a speech bubble, then asks for a first 30-second
/// recording so the whole loop happens once with a guide present. Skippable;
/// shown once per account.
enum CompanionTour {
    static let doneKey = "companionTourDone"

    static func steps(companionName: String) -> [TourDirector.Step] {
        [
            .init(section: nil,
                  title: L("안녕하세요, 저는 \(companionName)이에요", "Hi, I'm \(companionName)"),
                  body: L("1분이면 다 둘러볼 수 있어요. 언제든 건너뛰어도 돼요.", "This takes one minute. You can skip anytime."),
                  cta: nil),
            .init(section: .home,
                  title: L("새 채팅", "New chat"),
                  body: L("저를 누르거나 사이드바의 녹음 버튼을 누르면 바로 녹음해요.",
                          "Tap me or the sidebar Record button to start recording."),
                  cta: nil),
            .init(section: .memory,
                  title: L("메모리", "Memory"),
                  body: L("회의와 대화에서 배운 것이 여기 모여요. 하나를 누르면 전체 내용과 연결된 생각을 볼 수 있어요.",
                          "What I learn from meetings and chats lives here. Tap one to see the full text and related ideas."),
                  cta: nil),
            .init(section: .day,
                  title: L("하루", "Day"),
                  body: L("화면 기록을 켜면 5분마다 화면을 보고 저녁에 하루 리포트를 써요.",
                          "Turn on Screen Recording and I'll check in every 5 minutes, then write a report in the evening."),
                  cta: nil),
            .init(section: .wiki,
                  title: L("라이브러리 · 위키", "Library · Wiki"),
                  body: L("기억이 쌓이면 여기서 한 번에 정리해요. ~/Documents/ARCA에 마크다운 파일로도 남아요.",
                          "As memory grows, I organize it here. It's also saved as markdown in ~/Documents/ARCA."),
                  cta: nil),
            .init(section: .library,
                  title: L("라이브러리", "Library"),
                  body: L("모든 녹음의 받아쓰기와 요약이 여기 있어요. 회의록을 복사하거나 보내고, 그 회의로 저와 대화할 수 있어요.",
                          "Every recording's transcript and summary is here. Copy or send notes, or chat with me about a meeting."),
                  cta: nil),
            .init(section: .library,
                  title: L("첫 녹음을 해볼게요", "Let's make your first recording"),
                  body: L("오늘 할 일이나 방금 한 회의를 30초만 말해주세요. 멈추면 요약, 결정, 할 일로 정리해요.",
                          "Talk for 30 seconds about today's plan or your last meeting. When you stop, I'll write up the summary, decisions, and to-dos."),
                  cta: L("녹음하기", "Record")),
        ]
    }
}
#endif
