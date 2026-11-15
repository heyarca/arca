#if DEBUG && os(macOS)
import AppKit
import SwiftUI
import SwiftData
import ArcaVoiceKit

@MainActor
enum MacMemoryFixtures {
    private static let scenes: [String: (container: ModelContainer, engine: BrainEngine)] =
        Dictionary(uniqueKeysWithValues: ["", "-empty", "-error", "-long-ko", "-many"].map { ($0, makeScene(state: $0)) })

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
            longText: state == "-long-ko", extraCount: state == "-many" ? 138 : 0)
        if state == "-error" { engine.lastError = "Fictional error: connecting memories failed." }
        return (container, engine)
    }

    /// Seed only an isolated, in-memory render context. Persistent IDs survive the pane's load task.
    static func selected(context: ModelContext, longText: Bool = false, extraCount: Int = 0) -> BrainEngine {
        let engine = BrainEngine()
        let remembered = Calendar.current.startOfDay(for: .now).addingTimeInterval(12 * 3600)
        let selectedText = longText
            ? "가상의 아주 긴 회의 기억: 다음 분기 고객 인터뷰 결과와 제품 요구 사항을 금요일까지 검토하기로 했어요. 미나는 초안에 고객의 실제 요청과 구현 범위, 확인이 필요한 항목을 각각 정리하고 다음 회의에서 팀과 함께 검토할 예정이에요."
            : "Mina reviews the draft by Friday"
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
