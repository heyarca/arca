#if DEBUG
import SwiftUI
import SwiftData
import ArcaVoiceKit

/// Seeded scenes for the chat-task previews, and the PNGs in
/// docs/chat-tasks (`ARCA -arcaRenderPickleDocs <dir>`, Debug macOS build).
@MainActor
enum ChatTaskPreviews {
    struct IDs {
        var prax = UUID(), meta = UUID(), research = UUID(), approval = UUID()
        var meeting: [UUID] = []
        var handoff: [UUID] = []
    }

    static func seeded() -> (ModelContainer, IDs) {
        let schema = Schema([TodoTask.self, TaskStep.self, ChatLogEntry.self])
        let container = try! ModelContainer(
            for: schema, configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
        let context = container.mainContext
        let now = Date.now
        func add(_ title: String, _ kind: TaskActionKind, _ state: TaskState,
                 _ lines: [(TimeInterval, String, TaskStepKind)], result: String? = nil,
                 why: String = "") -> UUID {
            let task = TodoTask(title: title, actionKind: kind, autonomyRationale: why, source: "chat:preview")
            task.state = state
            task.resultMarkdown = result
            context.insert(task)
            for (ago, text, kind) in lines {
                context.insert(TaskStep(taskUID: task.uid, text: text, kind: kind, at: now.addingTimeInterval(-ago)))
            }
            return task.uid
        }
        var ids = IDs()
        ids.prax = add("PRAX 합격 회신 메일", .send, .running, [
            (10, "시작", .plan), (9, "요청 읽기: PRAX 합격 회신 메일 보내", .step), (4, "초안 쓰는 중", .step)])
        ids.meta = add("메타아이앤씨 회신", .send, .running, [
            (3, "시작", .plan), (2, "요청 읽기: 메타아이앤씨도", .step)])
        ids.research = add("Granola 요금제 조사", .research, .done, [
            (130, "시작", .plan), (128, "요청 읽기: 그라놀라 요금제 알아봐", .step), (110, "찾아보는 중", .step),
            (52, "결과 확인", .step), (51, "완료", .done)],
            result: "**Granola는 개인 $18/월, 팀 $14/인.**\n- 무료: 회의 25개\n- 엔터프라이즈 별도\n\n출처: granola.ai/pricing")
        ids.approval = add("김대표님 후속 메일", .send, .needsUser, [
            (300, "시작", .plan), (290, "요청 읽기: 오늘 논의한 내용으로 김대표님께 후속 메일", .step),
            (250, "초안 쓰는 중", .step), (200, "결과 확인", .step), (199, "확인 필요 — 승인하면 보내요", .draft)],
            result: "받는 사람: kim@example.com\n\n대표님, 오늘 시간 내주셔서 감사합니다. 말씀하신 계약서 초안은 금요일까지 검토해 회신드리겠습니다.\n\n박민성 드림")
        ids.meeting = [
            add("투자사 미팅 자료 준비", .draft, .open, [], why: "자료 초안까지 할 수 있어요"),
            add("경쟁사 요금제 정리", .research, .open, [], why: "찾아서 정리해 둘게요"),
            add("김대표님 후속 메일", .send, .open, [], why: "초안 쓰고 승인 받을게요"),
            add("계약서 검토 일정 잡기", .send, .open, [], why: "일정 제안 초안까지"),
        ]
        func handoff(_ title: String, _ state: TaskState, _ lines: [(TimeInterval, String, TaskStepKind)],
                     result: String?) -> UUID {
            let task = TodoTask(title: title, actionKind: .broad, source: "meeting:preview")
            task.handToMacMini()
            task.state = state
            task.resultMarkdown = result
            context.insert(task)
            for (ago, text, kind) in lines {
                context.insert(TaskStep(taskUID: task.uid, text: text, kind: kind, at: now.addingTimeInterval(-ago)))
            }
            return task.uid
        }
        ids.handoff = [
            add("반지 경쟁사 정리해서 공유", .research, .open, [], why: "찾아서 정리해 둘게요"),
            handoff("투자 미팅 IR 자료 최신본으로 업데이트", .open, [(4, "Mac mini ARCA에게 보냈어요", .plan)],
                    result: "▸ Mac mini ARCA에게 보냈어요"),
            handoff("골든웰드 견적 비교표 만들기", .running,
                    [(95, "Mac mini ARCA에게 보냈어요", .plan), (80, "Mac mini ARCA가 시작했어요", .step)],
                    result: "▸ Mac mini ARCA가 시작했어"),
            handoff("킹스크로스 정산 메일 초안", .needsUser,
                    [(400, "Mac mini ARCA에게 보냈어요", .plan), (390, "Mac mini ARCA가 시작했어요", .step),
                     (200, "확인이 필요해요", .draft)],
                    result: "**ARCA 픽업** (11/07 20:30 KST)\n\n초안 써뒀어, 보내면 돼.\n- 받는 사람: 킹스크로스 담당자\n- 70병 2,910,000원, 11/15까지"),
            handoff("Arca Ring RFQ 회신 정리", .done,
                    [(900, "Mac mini ARCA에게 보냈어요", .plan), (880, "Mac mini ARCA가 시작했어요", .step),
                     (610, "끝났어요", .done)],
                    result: "**ARCA 픽업** (11/07 20:12 KST)\n\n회신 3곳 정리해서 rfq-compare.md에 저장했어.\n- 최저 MOQ 500개, 샘플 2주"),
        ]
        try? context.save()
        return (container, ids)
    }

    private static func user(_ text: String) -> ChatMessage {
        ChatMessage(role: .user, parts: [.text(text)])
    }

    private static func arca(_ text: String, _ task: UUID) -> ChatMessage {
        ChatMessage(role: .assistant, parts: [.text(text), .task(task)])
    }

    static func chat(_ ids: IDs) -> some View {
        Stage {
            ChatBubbleView(message: user("PRAX 합격 회신 메일 보내"), compact: true)
            ChatBubbleView(message: arca("바로 발송할게요!", ids.prax), compact: true, showFace: false)
            ChatBubbleView(message: user("메타아이앤씨도"), compact: true)
            ChatBubbleView(message: arca("이것도 같이 할게요!", ids.meta), compact: true, showFace: false)
            ChatBubbleView(message: user("그라놀라 요금제 알아봐"), compact: true)
            ChatBubbleView(message: arca("찾아놨어요.", ids.research), compact: true, showFace: false)
        }
    }

    static func meeting(_ ids: IDs) -> some View {
        Stage {
            ChatBubbleView(message: ChatMessage(role: .assistant, parts:
                [.text("‘테스트 회의’ 회의에서 나온 일 4개 — 맡길까요?")] + ids.meeting.map { .task($0) }),
                compact: true, showFace: false)
        }
    }

    static func handoffs(_ ids: IDs) -> some View {
        Stage {
            ChatBubbleView(message: ChatMessage(role: .assistant, parts:
                [.text("회의에서 나온 일이에요. ARCA한테 시키면 Mac mini가 해요.")] + ids.handoff.map { .task($0) }),
                compact: true, showFace: false)
        }
    }

    static func detail(_ ids: IDs) -> some View {
        TaskDetailView(taskID: ids.approval)
    }

    static var pets: some View {
        ZStack {
            ArcaChatBackdrop()
            VStack(spacing: 4) {
                ForEach(Array(petStates.enumerated()), id: \.offset) { _, state in
                    HStack(spacing: 20) {
                        ArcaPetFrame(size: 96, t: state.2, mood: state.0, pose: PetLife.pose(t: state.2, mood: state.0, tapAge: state.3, moodAge: state.4))
                        Text(state.1)
                            .font(ChatType.body)
                            .foregroundStyle(ChatInk.secondary)
                        Spacer()
                    }
                }
            }
            .padding(32)
        }
    }

    /// mood, label, and a moment (t, tap age, mood age) that shows the state best.
    static let petStates: [(PetMood, String, Double, Double, Double)] = [
        (.idle, "idle · 쉬는 중", 0, .infinity, .infinity),
        (.listening, "listening · 듣는 중", 1, .infinity, .infinity),
        (.working, "working · 일하는 중", 0.1, .infinity, .infinity),
        (.done, "done · 끝냈어요", 1, .infinity, 0.3),
        (.needsYou, "needs you · 확인해 주세요", 0.43, .infinity, .infinity),
        (.sleeping, "sleeping · 자는 중", 1, .infinity, .infinity),
        (.idle, "tap · 꾹", 0.05, 0.03, .infinity),
    ]

    private struct Stage<Content: View>: View {
        @ViewBuilder var content: Content
        @State private var draft = ""
        @FocusState private var focused: Bool
        var body: some View {
            ZStack(alignment: .top) {
                ArcaChatBackdrop()
                VStack(alignment: .leading, spacing: 16) {
                    ChatPetHeader(thinking: false)
                    content
                    Spacer(minLength: 0)
                    ChatComposer(text: $draft, focus: $focused, snapshot: true, onMic: {}, onSend: {})
                }
                .padding(16)
            }
        }
    }

    #if os(macOS)
    /// Writes one PNG per scene into `dir`.
    static func render(to dir: URL) {
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let (container, ids) = seeded()
        let scenes: [(String, AnyView, CGFloat)] = [
            ("chat-running", AnyView(chat(ids)), 720),
            ("task-detail", AnyView(TaskDetailView(taskID: ids.approval, scrolls: false)), 760),
            ("meeting-proposals", AnyView(meeting(ids)), 560),
            ("pet-states", AnyView(pets), 860),
            ("handoff-cards", AnyView(handoffs(ids)), 640),
            ("handoff-detail-needs", AnyView(TaskDetailView(taskID: ids.handoff[3], scrolls: false)), 760),
            ("handoff-detail-done", AnyView(TaskDetailView(taskID: ids.handoff[4], scrolls: false)), 760),
        ]
        for (name, view, height) in scenes {
            let renderer = ImageRenderer(content: view
                .modelContainer(container)
                .environment(\.colorScheme, .dark)
                .frame(width: 393, height: height))
            renderer.scale = 2
            guard let image = renderer.cgImage else { continue }
            let rep = NSBitmapImageRep(cgImage: image)
            try? rep.representation(using: .png, properties: [:])?
                .write(to: dir.appendingPathComponent("\(name).png"))
        }
    }
    #endif
}

#Preview("chat · 2 running + 1 done") {
    let (container, ids) = ChatTaskPreviews.seeded()
    return ChatTaskPreviews.chat(ids).modelContainer(container).frame(width: 393, height: 720)
}

#Preview("task detail") {
    let (container, ids) = ChatTaskPreviews.seeded()
    return ChatTaskPreviews.detail(ids).modelContainer(container).frame(width: 393, height: 760)
}

#Preview("meeting → proposals") {
    let (container, ids) = ChatTaskPreviews.seeded()
    return ChatTaskPreviews.meeting(ids).modelContainer(container).frame(width: 393, height: 560)
}

#Preview("pet states") {
    ChatTaskPreviews.pets.frame(width: 393, height: 760)
}
#endif
