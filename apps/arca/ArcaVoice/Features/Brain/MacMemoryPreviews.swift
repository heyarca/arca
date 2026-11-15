#if DEBUG && os(macOS)
import AppKit
import SwiftUI
import SwiftData
import ArcaVoiceKit

@MainActor
enum MacMemoryFixtures {
    private static let scenes: [String: (container: ModelContainer, engine: BrainEngine)] =
        Dictionary(uniqueKeysWithValues: ["", "-empty", "-error", "-long-ko", "-many", "-markdown", "-plain", "-code"].map { ($0, makeScene(state: $0)) })

    static func make(state: String = "") -> (container: ModelContainer, engine: BrainEngine) {
        scenes[state]!
    }

    private static let narrowScenes: [String: (container: ModelContainer, engine: BrainEngine)] =
        Dictionary(uniqueKeysWithValues: ["-empty", "-error", "-long-ko"].map { ($0, makeScene(state: $0)) })

    static func renderNarrow(to directory: URL) {
        for scheme in [ColorScheme.light, .dark] {
            let appearance = scheme == .light ? "light" : "dark"
            for state in ["-empty", "-error", "-long-ko"] {
                let memory = narrowScenes[state]!
                MacWindowPreviews.capture(
                    MacMemoryPane.preview(search: .constant(""), engine: memory.engine)
                        .modelContainer(memory.container),
                    size: NSSize(width: 680, height: 680), scheme: scheme,
                    to: directory.appendingPathComponent("mac-memory\(state)-narrow-\(appearance).png"))
            }
        }
    }

    /// Retain each isolated in-memory store for the entire render process.
    private static func makeScene(state: String) -> (container: ModelContainer, engine: BrainEngine) {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
                             SpeakerRecord.self, SessionNote.self, MemoryFact.self, TodoTask.self,
                             TaskStep.self, ChatLogEntry.self, ReplyProposal.self, ActionProposal.self])
        let container = try! ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
        container.mainContext.autosaveEnabled = false
        let engine = state == "-empty" ? BrainEngine() : selected(context: container.mainContext,
            longText: state == "-long-ko", extraCount: state == "-many" ? 138 : 0,
            content: detailContent(state: state))
        if state == "-error" { engine.lastError = "Fictional error: connecting memories failed." }
        return (container, engine)
    }

    private static func detailContent(state: String) -> String? {
        switch state {
        case "-markdown":
            return """
            # 가상 워크숍 기록

            미나는 도서관 워크숍의 초안을 정리했어요. **확인한 내용.**은 팀 문서에 남기고, **"검토 필요"**는 다음 회의에서 확인하기로 했어요.

            ## 준비한 자료
            - **참가 안내:** 접근 방법과 준비물을 정리했어요.
            - *진행 순서*는 `workshop-plan.md`에 있어요.
            - 도서 목록과 진행 시간을 팀원에게 공유했어요.
            - [x] 초안 검토를 마쳤어요.
            - [ ] 배포 방법은 아직 확인하지 않았어요.

            > 이 기록은 화면 검토를 위한 가상의 예시예요.

            ## 다음 검토
            1. 안내 문서의 표현을 확인해요.
            2. 참가자의 질문을 모아요.
            3. 수정한 내용을 다시 공유해요.

            ### 아직 확인하지 않은 내용
            장소의 사용 시간과 자료 배포 방법은 아직 확정하지 않았어요. 담당자가 확인한 뒤 문서에 추가할 예정이에요.

            ## 후속 기록
            첫 검토에서는 안내 순서를 먼저 확인했어요. 두 번째 검토에서는 질문 목록과 참고 자료를 나란히 보며 빠진 내용을 찾기로 했어요.

            - 읽기 어려운 문장은 짧게 나눠요.
            - 변경 이유는 별도 기록으로 남겨요.
            - 최종 문서에는 확인한 내용만 넣어요.

            마지막 문단까지 스크롤하면 기억한 날짜, 종류와 출처를 확인할 수 있어요.
            """
        case "-plain":
            return "A fictional library workshop: Mina reviews the reading list on Friday. The room and handout format are still undecided."
        case "-code":
            return #"""
            ## 가상의 코드 메모
            본문 안의 `**표시.**은`은 코드 그대로 남아요.

            ```swift
            let label = "**예시.**은"
            let formula = #"\(a_b * c\)"#
            print(label, formula)
            ```

            \*\*이스케이프한 표시.\*\*는 글자로 남아요.
            """#
        default: return nil
        }
    }

    /// Seed only an isolated, in-memory render context. Persistent IDs survive the pane's load task.
    static func selected(context: ModelContext, longText: Bool = false, extraCount: Int = 0,
                         content: String? = nil) -> BrainEngine {
        let engine = BrainEngine()
        let remembered = Calendar.current.startOfDay(for: .now).addingTimeInterval(12 * 3600)
        let selectedText = content ?? (longText
            ? "가상의 아주 긴 회의 기억: 다음 분기 고객 인터뷰 결과와 제품 요구 사항을 금요일까지 검토하기로 했어요. 미나는 초안에 고객의 실제 요청과 구현 범위, 확인이 필요한 항목을 각각 정리하고 다음 회의에서 팀과 함께 검토할 예정이에요."
            : "Mina reviews the draft by Friday")
        let samples: [(String, BrainEngine.NodeKind, CGPoint)] = [
            ("Lighthouse release", .project, CGPoint(x: 580, y: 300)),
            ("Mina prefers email", .user, CGPoint(x: 380, y: 200)),
            ("Release planning", .session, CGPoint(x: 640, y: 190)),
            (selectedText, .insight, CGPoint(x: 420, y: 430)),
            ("Release draft checklist", .fact, CGPoint(x: 740, y: 470)),
            ("Northstar studio", .fact, CGPoint(x: 250, y: 330)),
            ("Annual plan first", .preference, CGPoint(x: 900, y: 400)),
            ("Draft design review", .session, CGPoint(x: 520, y: 100)),
            ("Oslo workshop", .fact, CGPoint(x: 600, y: 520)),
            ("Jules works remotely", .user, CGPoint(x: 180, y: 180)),
            ("Usage report", .fact, CGPoint(x: 1000, y: 300)),
            ("Room 2C", .fact, CGPoint(x: 130, y: 470))
        ]
        var positionedFacts: [(MemoryFact, CGPoint)] = []
        var positionedSessions: [(RecordingSession, CGPoint)] = []
        var selectedFact: MemoryFact?
        for (index, sample) in samples.enumerated() {
            let date = remembered.addingTimeInterval(-Double(index))
            if sample.1 == .session {
                let session = RecordingSession(title: sample.0, source: .macMeeting,
                    directoryName: "memory-preview-\(index)", createdAt: date)
                session.state = .ready
                let note = SessionNote()
                note.summaryMarkdown = "Mina reviews the Lighthouse release draft by Friday."
                session.note = note
                context.insert(session)
                positionedSessions.append((session, sample.2))
            } else {
                let fact = MemoryFact(text: sample.0, kind: sample.1.rawValue, source: "chat", createdAt: date)
                context.insert(fact)
                positionedFacts.append((fact, sample.2))
                if index == 3 { selectedFact = fact }
            }
        }
        for index in 0..<extraCount {
            let fact = MemoryFact(text: "Fictional workshop memory \(index)", kind: "fact", source: "manual",
                createdAt: remembered.addingTimeInterval(-Double(index + samples.count)))
            context.insert(fact)
        }
        try! context.save()
        engine.load(context: context)
        let positions = Dictionary(uniqueKeysWithValues:
            positionedFacts.map { ("fact-\(String(describing: $0.0.persistentModelID))", $0.1) }
            + positionedSessions.map { ("session-\(String(describing: $0.0.persistentModelID))", $0.1) })
        for _ in 0..<320 { engine.tick(size: CGSize(width: 1160, height: 640)) }
        if extraCount == 0 {
            for index in engine.nodes.indices {
                if let position = positions[engine.nodes[index].id] { engine.nodes[index].position = position }
                engine.nodes[index].velocity = .zero
                engine.nodes[index].seeded = true
            }
        }
        if let selectedFact { engine.selectedNode = "fact-\(String(describing: selectedFact.persistentModelID))" }
        return engine
    }
}
#endif
