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
        try? context.save()
        return (container, ids)
    }

    /// Inert simulator fixtures: restore messages without sending a turn or running a task.
    static func seedSimulator(_ chat: ChatSession, context: ModelContext) {
        let args = ProcessInfo.processInfo.arguments
        guard let index = args.firstIndex(of: "-arcaChatPreview"), args.indices.contains(index + 1) else { return }
        let mode = args[index + 1]
        guard ["empty", "short", "long", "markdown", "markdown-tables", "dated", "recording", "recording-missing"].contains(mode),
              chat.messages.isEmpty else { return }
        var entries: [ChatLogEntry] = []
        func entry(_ role: String, _ text: String, tasks: [UUID] = []) -> ChatLogEntry {
            ChatLogEntry(role: role, text: text, conversationId: chat.conversationId, taskUIDs: tasks)
        }
        if mode == "dated" {
            let earlier = entry("user", "What did we decide yesterday?")
            earlier.createdAt = Date().addingTimeInterval(-24 * 60 * 60)
            entries.append(earlier)
        }
        if mode == "long" || mode == "dated" {
            for number in 1...12 {
                let question = entry("user", "Question \(number): what did we decide?")
                let answer = entry("assistant", "Decision \(number) is ready to review. No message has been sent.")
                if mode == "dated" {
                    question.createdAt = Date().addingTimeInterval(-60 * 60)
                    answer.createdAt = question.createdAt
                }
                entries.append(contentsOf: [question, answer])
            }
        }
        if mode == "markdown" {
            entries.append(entry("user", "Show the summary and next steps"))
            entries.append(entry("assistant", "Here is [the source](https://example.com)."))
            entries.append(entry("assistant", markdownFixture))
        } else if mode == "markdown-tables", SidebarFixtureMode.isActive {
            entries.append(entry("user", "가상 캠핑 코스를 비교해 줘."))
            entries.append(entry("assistant", markdownTablesFixture))
        } else if mode != "empty", mode != "markdown-tables" {
            let task = TodoTask(title: "Follow-up email", actionKind: .send, source: "chat:preview")
            task.state = ProcessInfo.processInfo.arguments.contains("-arcaChatCompletedTask") ? .done : .needsUser
            task.resultMarkdown = "Please review the contract draft by Friday and send the recap."
            if mode == "recording" || mode == "recording-missing" {
                let session = RecordingSession(title: "Investor call", source: .voiceMemo,
                                               directoryName: "chat-recording-preview")
                session.state = .ready
                session.duration = ProcessInfo.processInfo.arguments.contains("-arcaChatShortRecording") ? 42 : 18 * 60 + 42
                if mode == "recording" {
                    let note = SessionNote()
                    note.decisionsJSON = try? JSONEncoder().encode(["Kim reviews the contract draft by Friday."])
                    session.note = note
                }
                context.insert(session)
                task.sourceRaw = "meeting:\(session.directoryName)"
            }
            context.insert(task)
            entries.append(entry("user", "Draft the follow-up"))
            entries.append(entry("assistant", "Done. Nothing is sent until you review it.", tasks: [task.uid]))
        }
        if ProcessInfo.processInfo.arguments.contains("-arcaChatPastDates") {
            entries = [0, -1, -400].map { days in
                let item = entry("assistant", "A dated preview turn.")
                item.createdAt = Calendar.current.date(byAdding: .day, value: days, to: Date())!
                return item
            }
        }
        chat.restore(from: entries)
        if args.contains("-arcaChatLongDraft") {
            chat.draftText = "Please include the decisions from our meeting and the next steps in the follow-up.\nAdd a clear deadline and leave the draft here for my review before sending anything.\nThis is a third line of a deliberately long draft."
        }
    }

    #if os(iOS)
    static func attachmentFixture() -> Data {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let image = UIGraphicsImageRenderer(size: CGSize(width: 2400, height: 1800), format: format).image { context in
            UIColor.systemOrange.setFill()
            context.fill(CGRect(x: 0, y: 0, width: 2400, height: 1800))
            UIColor.white.setFill()
            context.cgContext.fillEllipse(in: CGRect(x: 700, y: 400, width: 1000, height: 1000))
        }
        let data = ChatPhotoAttachment.jpeg(from: image.pngData()!)!
        let decoded = UIImage(data: data)!.cgImage!
        assert(decoded.width == 1600 && decoded.height == 1200)
        return data
    }
    #endif

    private static let markdownFixture = """
    ### Summary
    Two decisions are ready to review. Read [the source](https://example.com).

    ---
    **Next steps**
    - Review the draft
    - Confirm the timing

    1. Check the recipient
    2. Approve when ready

    ```swift
    let ready = true
    ```
    """

    private static let markdownTablesFixture = #"""
    가상의 두 캠핑 코스를 **이동과 준비물**로 비교했어요.

    | 코스 | 특징 |
    | :--- | :--- |
    | **솔숲 길** | 완만한 오솔길이라 처음 걷는 사람도 천천히 둘러보기 좋아요. |
    | 바람 언덕 | [코스 안내](https://camp.example.invalid) · 입구 `북쪽\|남쪽` |
    | 출발지 | 코스 | 시간 | 준비물 | 도착지 |
    | :--- | :--- | ---: | :---: | :--- |
    | 안내소 | 솔숲 길 | 35분 | 물 | 솔숲 쉼터 |
    | 주차장 | 바람 언덕 | 50분 | 모자 | 바람 전망대 |

    길이 젖었다면 **솔숲 길**을 추천해요.
    """#

    private static func user(_ text: String) -> ChatMessage {
        ChatMessage(role: .user, parts: [.text(text)])
    }

    private static func arca(_ text: String, tasks: [UUID] = []) -> ChatMessage {
        ChatMessage(role: .assistant, parts: [.text(text)] + tasks.map { .task($0) })
    }

    // MARK: - Crafted chat scenes

    /// The running-conversation scene from the `chat` frame, at 440x956.
    static func craftChat(_ ids: IDs) -> some View {
        CraftChatStage(messages: {
            ChatBubbleView(message: user("오늘 일정 알려줘"), compact: true, showFace: false)
            ChatBubbleView(message: arca("오늘 오후 2시에 투자사 미팅이 하나 있어요. 녹음할까요?"), compact: true, showFace: false)
            ChatBubbleView(message: user("응, 녹음해줘"), compact: true, showFace: false)
            CraftTimestamp("오늘 오후 2:22")
            ChatBubbleView(message: arca("저장했어요. 미팅에서 나온 내용이에요.", tasks: [ids.approval]), compact: true, showFace: false)
            ChatBubbleView(message: user("김대표님 후속 메일도 써줘"), compact: true, showFace: false)
            ChatBubbleView(message: arca("다 됐어요. 검토하기 전까지는 아무것도 보내지 않아요.", tasks: [ids.prax]), compact: true, showFace: false)
        }, bottomAnchored: true)
    }
    /// The empty conversation from the `chat-empty` frame, at 440x956.
    static var craftChatEmpty: some View {
        CraftChatStage {
            VStack(spacing: 14) {
                Spacer(minLength: 0)
                ChatEmptyPet()
                Text(L("무엇이든 물어보세요", "Ask anything"))
                    .arcaText(.title2)
                    .foregroundStyle(ArcaTheme.ink)
                VStack(spacing: 8) {
                    ForEach(ChatStarters.prompts, id: \.self) { prompt in
                        ChatStarterChip(prompt: prompt)
                            .frame(maxWidth: .infinity, alignment: .center)
                    }
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 16)
            .frame(maxWidth: .infinity)

        }
    }

    private struct CraftTimestamp: View {
        let text: String
        init(_ text: String) { self.text = text }
        var body: some View {
            Text(text).arcaTypography(size: 12, lineHeight: 18)
                .foregroundStyle(ArcaTheme.faint)
                .frame(maxWidth: .infinity, alignment: .center)
                .padding(.bottom, -3)
        }
    }

    /// The chat frame's fixed chrome — header, composer, tab bar — with the
    /// message column below the header. macOS-renderable mirror of the phone
    /// ChatTabView layout (ChatTabView itself is iOS-only). ImageRenderer
    /// can't draw scroll content, so the column is a plain VStack.
    private struct CraftChatStage<Messages: View>: View {
        @ViewBuilder var messages: Messages
        /// A conversation hugs the composer; the empty page centers its column.
        var bottomAnchored = false
        @State private var tab: ArcaPhoneTab = .chat
        @State private var draft = ""
        @FocusState private var focused: Bool

        var body: some View {
            ZStack(alignment: .top) {
                Color.clear.overlay(alignment: bottomAnchored ? .bottomLeading : .topLeading) {
                    VStack(alignment: .leading, spacing: 12) { messages }
                        .padding(.horizontal, 16)
                        .padding(.top, 159)
                        .padding(.bottom, 10)
                        .frame(maxWidth: .infinity, maxHeight: .infinity,
                               alignment: bottomAnchored ? .bottomLeading : .topLeading)
                }
                .clipped()
                ChatHeaderFade().frame(height: 176)
                header
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .safeAreaInset(edge: .bottom, spacing: 0) {
                VStack(spacing: 10) {
                    ChatComposer(text: $draft, focus: $focused, snapshot: true, onMic: {}, onSend: {})
                        .frame(maxWidth: .infinity)
                        .padding(.horizontal, 24)
                    ArcaFloatingTabBar(selection: $tab)
                        .padding(.horizontal, 20.5)
                }
                .padding(.bottom, 21)
            }
            .background(ArcaTheme.bg)
            .frame(width: 440, height: 956)
        }

        private var header: some View {
            ArcaFloatingHeader {
                ArcaHeaderRoundButton(label: "Conversations", action: {})
            } center: {
                ArcaHeaderIdentity(name: "Arca") { ArcaPetAvatar(size: 58) }
                    .allowsHitTesting(false)
            } trailing: {
                ArcaHeaderCapsuleButton(title: "New", action: {})
            }
            .padding(.horizontal, 16)
            .padding(.top, 68)
        }
    }

    // MARK: - Task scenes

    static func chat(_ ids: IDs) -> some View {
        CraftChatStage(messages: {
            ChatBubbleView(message: user("PRAX 합격 회신 메일 보내"), compact: true, showFace: false)
            ChatBubbleView(message: arca("바로 발송할게요!", tasks: [ids.prax]), compact: true, showFace: false)
            ChatBubbleView(message: user("메타아이앤씨도"), compact: true, showFace: false)
            ChatBubbleView(message: arca("이것도 같이 할게요!", tasks: [ids.meta]), compact: true, showFace: false)
            ChatBubbleView(message: user("그라놀라 요금제 알아봐"), compact: true, showFace: false)
            ChatBubbleView(message: arca("찾아놨어요.", tasks: [ids.research]), compact: true, showFace: false)
        }, bottomAnchored: true)
    }

    static func meeting(_ ids: IDs) -> some View {
        CraftChatStage {
            ChatBubbleView(message: ChatMessage(role: .assistant, parts:
                [.text("‘테스트 회의’ 회의에서 나온 일 4개 — 맡길까요?")] + ids.meeting.map { .task($0) }),
                compact: true, showFace: false)
        }
    }

    static func detail(_ ids: IDs) -> some View {
        TaskDetailView(taskID: ids.approval)
    }

    static var pets: some View {
        ZStack {
            ArcaBackground()
            VStack(spacing: 4) {
                ForEach(Array(petStates.enumerated()), id: \.offset) { _, state in
                    HStack(spacing: 20) {
                        ArcaPetFrame(size: 96, t: state.2, mood: state.0, pose: PetLife.pose(t: state.2, mood: state.0, tapAge: state.3, moodAge: state.4))
                        Text(state.1)
                            .arcaTypography(size: 15, lineHeight: 20)
                            .foregroundStyle(ArcaTheme.dim)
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

    #if os(macOS)
    private static let renderFixture = seeded()

    /// Writes one PNG per scene into `dir`.
    static func render(to dir: URL) {
        // `-arcaTodayOnly`: just the Today directions (Features/Today/TodayPreviews.swift).
        if TodayPreviews.isRequested { TodayPreviews.render(to: dir); return }
        LibraryPeopleDirectory.shared.setPreviewPeople([], photos: [:])
        NotchCraftPreviews.assertDashboardPresentationLifetime()
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        ArcaCraftPreviews.render(to: dir)
        LibraryCraftPreviews.renderAll(into: dir)
        ProfileCraftPreviews.renderAll(into: dir)
        MacProfilePreviews.render(to: dir)
        ActionsCraftPreviews.renderAll(into: dir)
        MacRegressionPreviews.render(to: dir)
        MacChatPreviews.render(to: dir)
        MacThisMacPreviews.render(to: dir)
        MacLibraryPreviews.render(to: dir)
        MacLibraryCardPreviews.render(to: dir)
        MacMeetingNamesPreviews.render(to: dir)
        NotchCraftPreviews.render(to: dir)
        MacActionsPreviews.render(to: dir)
        let (container, ids) = renderFixture
        let chatScenes: [(String, AnyView)] = [
            ("craft-chat", AnyView(craftChat(ids))),
            ("craft-chat-empty", AnyView(craftChatEmpty)),
            ("craft-markdown", AnyView(VStack {
                ChatBubbleView(message: arca(markdownFixture), compact: true, showFace: false)
                Spacer(minLength: 0)
            }.padding(16).frame(width: 440, height: 700).background(ArcaTheme.bg))),
        ]
        for (name, view) in chatScenes {
            for scheme in [ColorScheme.light, .dark] {
                let renderer = ImageRenderer(content: view
                    .modelContainer(container)
                    .environment(\.colorScheme, scheme))
                renderer.scale = 2
                guard let image = renderer.cgImage else { continue }
                let rep = NSBitmapImageRep(cgImage: image)
                try? rep.representation(using: .png, properties: [:])?
                    .write(to: dir.appendingPathComponent("\(name)-\(scheme == .light ? "light" : "dark").png"))
            }
        }
        let taskScenes: [(String, AnyView, CGFloat, CGFloat)] = [
            ("chat-running", AnyView(chat(ids)), 440, 956),
            ("task-detail", AnyView(TaskDetailView(taskID: ids.approval, scrolls: false)), 393, 760),
            ("meeting-proposals", AnyView(meeting(ids)), 440, 956),
            ("pet-states", AnyView(pets), 393, 860),
        ]
        for (name, view, width, height) in taskScenes {
            let renderer = ImageRenderer(content: view
                .modelContainer(container)
                .environment(\.colorScheme, .dark)
                .frame(width: width, height: height))
            renderer.scale = 2
            guard let image = renderer.cgImage else { continue }
            let rep = NSBitmapImageRep(cgImage: image)
            try? rep.representation(using: .png, properties: [:])?
                .write(to: dir.appendingPathComponent("\(name).png"))
        }
    }
    #endif
}

#Preview("craft chat · light") {
    let (container, ids) = ChatTaskPreviews.seeded()
    return ChatTaskPreviews.craftChat(ids).modelContainer(container)
        .environment(\.colorScheme, .light)
}

#Preview("craft chat empty · light") {
    ChatTaskPreviews.craftChatEmpty
        .environment(\.colorScheme, .light)
}

#Preview("chat · 2 running + 1 done") {
    let (container, ids) = ChatTaskPreviews.seeded()
    return ChatTaskPreviews.chat(ids).modelContainer(container)
}

#Preview("task detail") {
    let (container, ids) = ChatTaskPreviews.seeded()
    return ChatTaskPreviews.detail(ids).modelContainer(container).frame(width: 393, height: 760)
}

#Preview("meeting → proposals") {
    let (container, ids) = ChatTaskPreviews.seeded()
    return ChatTaskPreviews.meeting(ids).modelContainer(container)
}

#Preview("pet states") {
    ChatTaskPreviews.pets.frame(width: 393, height: 760)
}
#endif
