#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit
import Observation
import CoreText

@MainActor
enum MacChatPreviews {
    private static let container: ModelContainer = {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self,
                             SessionNote.self, TodoTask.self, TaskStep.self, ChatLogEntry.self, MemoryFact.self,
                             ReplyProposal.self, ActionProposal.self])
        return try! ModelContainer(for: schema, configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
    }()

    static func entries(_ state: String = "figma") -> [ChatLogEntry] {
        if state == "empty" { return [] }
        let rows: [(String, String, String?, TimeInterval)] = state == "long-ko" ? [
            ("아주 긴 대화 제목도 한 줄 안에서 읽을 수 있어야 해요", "회의에서 정한 내용을 정리했고 다음 주에 검토할 문서와 담당자도 확인했어요. 긴 미리보기는 한 줄에서 잘립니다.", "프로젝트 계획", 0),
            ("A very long conversation title that should truncate without moving the date", "A very long preview line that must remain a single line rather than making this card taller than its neighbours.", nil, -86400)
        ] : [
            ("Follow-up to Kim", "I drafted it from what you promised at 14:32.", "Seed round", 0),
            ("Pricing options", "Annual first, then metered usage after the integration.", "Seed round", -86400 * 2),
            ("Deck v3 feedback", "Three slides to shorten before Friday.", "Seed round", -86400 * 8),
            ("Plan my week", "Two calls, one review, and the Helsinki trip.", nil, -86400),
            ("Helsinki trip", "Flights are held until Thursday.", nil, -86400 * 10)
        ]
        let chosen = state == "one" ? Array(rows.prefix(1)) : rows
        var result = chosen.enumerated().flatMap { index, row in
            [ChatLogEntry(role: "user", text: row.0, conversationId: "chat-\(index)", projectName: row.2, createdAt: Date.now.addingTimeInterval(row.3 - 60)),
             ChatLogEntry(role: "assistant", text: row.1, conversationId: "chat-\(index)", projectName: row.2, createdAt: Date.now.addingTimeInterval(row.3))]
        }
        if state == "many" {
            result += (1...18).map { ChatLogEntry(role: "user", text: "Project discussion \($0)", conversationId: "many-\($0)", projectName: "Project \($0)") }
        }
        return result
    }

    static func list(_ state: String) -> some View {
        MacChatList(entries: entries(state), selectedID: "chat-0",
                    onNew: {}, onOpen: { _ in }, onAssign: { _, _ in }, onNewProject: { _ in }, onDelete: { _ in })
    }

    static func verifyListModel() {
        let now = Date.now
        let sample = [
            ChatLogEntry(role: "user", text: "A real first request", conversationId: "a", createdAt: now.addingTimeInterval(-60)),
            ChatLogEntry(role: "assistant", text: "**Latest**\nmessage", conversationId: "a", createdAt: now),
            ChatLogEntry(role: "user", text: "", conversationId: "photo", imageData: Data([1]), createdAt: now),
            ChatLogEntry(role: "assistant", text: "", conversationId: "task", taskUIDs: [UUID()], createdAt: now)
        ]
        let rows = MacConversationSummary.summaries(sample)
        precondition(rows.count == 3)
        let first = rows.first { $0.id == "a" }!
        precondition(first.title == "A real first request")
        precondition(first.preview == "Latest message")
        precondition(first.count == 2)
        precondition(first.timeLabel(now: now) == now.formatted(date: .omitted, time: .shortened))
        precondition(rows.first { $0.id == "photo" }!.preview == L("사진", "Photo"))
        precondition(rows.first { $0.id == "task" }!.preview == L("작업", "Task"))
        precondition(MacConversationSummary.summaries([]).isEmpty)
    }

    @MainActor private final class SummaryProbe {
        let entries: [ChatLogEntry]
        var recomputations = 0
        var seconds: Double = 0

        init(count: Int, turns: Int) {
            let start = Date.now
            entries = (0..<count).flatMap { index in
                (0..<turns).map { turn in
                    ChatLogEntry(role: turn.isMultiple(of: 2) ? "user" : "assistant",
                                 text: turn == 0 ? "Conversation \(index)" : "The **latest message** has a [source](https://example.invalid) and a clear next step.",
                                 conversationId: "probe-\(index)", createdAt: start.addingTimeInterval(Double(turn)))
                }
            }
        }

        func recompute() {
            let start = ProcessInfo.processInfo.systemUptime
            _ = MacConversationSummary.summaries(entries)
            seconds += ProcessInfo.processInfo.systemUptime - start
            recomputations += 1
        }
    }

    static func measureSummaryInvalidation(to directory: URL) {
        var lines = ["Observation probe: 30 live ChatSession message mutations; persisted ChatLogEntry rows unchanged."]
        for (count, turns) in [(100, 12), (300, 14)] {
            for before in [true, false] {
                let probe = SummaryProbe(count: count, turns: turns)
                let chat = ChatSession()
                for _ in 0..<30 {
                    withObservationTracking {
                        if before {
                            _ = chat.messages.isEmpty
                            _ = MacConversationSummary.summaries(probe.entries)
                        } else {
                            _ = probe.entries.map(ChatSidebarLogSnapshot.init)
                        }
                    } onChange: {
                        MainActor.assumeIsolated { probe.recompute() }
                    }
                    chat.appendPreviewMessage()
                }
                precondition(probe.recomputations == (before ? 30 : 0))
                lines.append("\(before ? "before" : "after") conversations=\(count) entries=\(probe.entries.count) mutations=30 summary-recomputations=\(probe.recomputations) summary-ms-per-mutation=\(String(format: "%.3f", probe.seconds * 1000 / 30))")
            }
        }
        for (count, turns) in [(100, 12), (300, 14)] {
            let probe = SummaryProbe(count: count, turns: turns)
            for _ in 0..<30 { probe.recompute() }
            lines.append("resize-before conversations=\(count) entries=\(probe.entries.count) updates=30 summary-recomputations=\(probe.recomputations) ms-per-update=\(String(format: "%.3f", probe.seconds * 1000 / 30))")
            let previous = probe.entries.map(ChatSidebarLogSnapshot.init)
            let start = ProcessInfo.processInfo.systemUptime
            var reparses = 0
            for _ in 0..<30 {
                let current = probe.entries.map(ChatSidebarLogSnapshot.init)
                if current != previous {
                    _ = MacConversationSummary.summaries(probe.entries)
                    reparses += 1
                }
            }
            let elapsed = ProcessInfo.processInfo.systemUptime - start
            precondition(reparses == 0)
            lines.append("resize-after conversations=\(count) entries=\(probe.entries.count) updates=30 summary-recomputations=\(reparses) snapshot-ms-per-update=\(String(format: "%.3f", elapsed * 1000 / 30))")
        }
        try? lines.joined(separator: "\n").write(to: directory.appendingPathComponent("mac-chat-streaming-probe.txt"), atomically: true, encoding: .utf8)
    }

    static func render(to dir: URL) {
        verifyListModel()
        measureSummaryInvalidation(to: dir)
        try? "PASS: conversation grouping, first-user title, latest plain preview, turn count, today label, photo/task labels, empty list\n".write(
            to: dir.appendingPathComponent("mac-chat-model-checks.txt"), atomically: true, encoding: .utf8)
        let container = Self.container
        let draft = TodoTask(title: "Email to Kim", actionKind: .send, source: "chat:preview")
        draft.state = .needsUser
        draft.resultMarkdown = "Fictional draft. Nothing has been sent."
        let booking = TodoTask(title: "Booking a room for Friday", actionKind: .broad, source: "chat:preview")
        booking.state = .running
        var check = PlanStep(kind: .calendar, title: "Checked Friday on your calendar", notes: "10:00–11:00 is free")
        check.begin(); check.finish(ref: "fixture")
        var room = PlanStep(kind: .todo, title: "Holding Room 4B", notes: "Waiting for the booking page")
        room.begin()
        booking.planJSON = String(data: try! JSONEncoder().encode([check, room, PlanStep(kind: .reply, title: "Invite Kim", notes: "After the room is confirmed")]), encoding: .utf8)
        let done = TodoTask(title: "Saved the meeting recap", actionKind: .draft, source: "chat:preview")
        done.state = .done
        done.resultMarkdown = "Fictional recap saved."
        [draft, booking, done].forEach { container.mainContext.insert($0) }
        container.mainContext.insert(TaskStep(taskUID: booking.uid, text: "Checked Friday on your calendar", kind: .step))
        container.mainContext.insert(TaskStep(taskUID: booking.uid, text: "Holding Room 4B", kind: .step))
        let entries = entries()
        entries.forEach { container.mainContext.insert($0) }
        let threadEntries = [
            ChatLogEntry(role: "user", text: "Send Kim the recap and the deck from today’s call.", conversationId: "chat-0"),
            ChatLogEntry(role: "assistant", text: "I drafted it from what you promised at 14:32.", conversationId: "chat-0", taskUIDs: [draft.uid]),
            ChatLogEntry(role: "user", text: "Also book a room for Friday’s follow-up.", conversationId: "chat-0"),
            ChatLogEntry(role: "assistant", text: "On it. I’ll ask before I confirm.", conversationId: "chat-0", taskUIDs: [booking.uid])
        ]
        let chat = ChatSession(conversationId: "chat-0")
        chat.restore(from: threadEntries)
        let windowChat = ChatSession(conversationId: "window-preview")
        windowChat.restore(from: Array(threadEntries.prefix(2)))
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            MacWindowPreviews.capture(HStack(spacing: 0) {
                list("figma")
                Rectangle().fill(ArcaTheme.line).frame(width: 1)
                CompanionChatThread(chat: chat, onBack: {})
                Rectangle().fill(ArcaTheme.line).frame(width: 1)
                CompanionTodoRail(onHide: {}).frame(width: 374)
            }.modelContainer(container), size: NSSize(width: 1208, height: 900), scheme: scheme,
                to: dir.appendingPathComponent("mac-chat-pane-\(suffix).png"))
            MacWindowPreviews.capture(CompanionHomeView.chatPreview(chat, showsInspector: true).modelContainer(container),
                size: NSSize(width: 1440, height: 900), scheme: scheme,
                to: dir.appendingPathComponent("mac-chat-\(suffix).png"))
            MacWindowPreviews.capture(CompanionHomeView.preview(initialSection: .chat).modelContainer(container),
                size: NSSize(width: 1440, height: 900), scheme: scheme,
                to: dir.appendingPathComponent("mac-chat-new-\(suffix).png"))
            MacWindowPreviews.capture(ChatWindowView.preview(windowChat).modelContainer(container),
                size: NSSize(width: 520, height: 680), scheme: scheme,
                to: dir.appendingPathComponent("mac-chatwin-\(suffix).png"))
        }
        for size in [NSSize(width: 900, height: 700), NSSize(width: 1100, height: 800)] {
            for scheme in [ColorScheme.light, .dark] {
                MacWindowPreviews.capture(CompanionHomeView.chatPreview(windowChat, showsInspector: false).modelContainer(container),
                    size: size, scheme: scheme,
                    to: dir.appendingPathComponent("mac-chat-compact-\(Int(size.width))-\(scheme == .light ? "light" : "dark").png"))
            }
        }
        for scheme in [ColorScheme.light, .dark] {
            MacWindowPreviews.capture(CompanionHomeView.chatPreview(windowChat, showsInspector: true).modelContainer(container),
                size: NSSize(width: 900, height: 700), scheme: scheme,
                to: dir.appendingPathComponent("mac-chat-compact-drawer-\(scheme == .light ? "light" : "dark").png"))
        }
        for scheme in [ColorScheme.light, .dark] {
            MacWindowPreviews.capture(MacOnboardingGate { Color.clear }.modelContainer(container),
                size: NSSize(width: 1440, height: 900), scheme: scheme,
                to: dir.appendingPathComponent("mac-onboarding-gate-\(scheme == .light ? "light" : "dark").png"))
            MacWindowPreviews.capture(MacPasteMessageView(pasted: .constant("")).modelContainer(container),
                size: NSSize(width: 460, height: 480), scheme: scheme,
                to: dir.appendingPathComponent("mac-chat-paste-\(scheme == .light ? "light" : "dark").png"))
        }
        let reply = ReplyProposal(source: "gmail", channel: "rowan@example.invalid", author: "Rowan",
                                  original: "Fictional request for a recap.", draft: "Fictional draft — nothing has been sent.")
        reply.subject = "Project recap"
        container.mainContext.insert(reply)
        for scheme in [ColorScheme.light, .dark] {
            MacWindowPreviews.capture(VStack {
                ReplyApprovalRow(proposal: reply, adaptiveStyle: true)
                Spacer(minLength: 0)
            }.padding(20).background(ArcaTheme.bg).modelContainer(container),
                size: NSSize(width: 460, height: 640), scheme: scheme,
                to: dir.appendingPathComponent("mac-chat-reply-\(scheme == .light ? "light" : "dark").png"))
        }
        MacWindowPreviews.capture(VStack {
            ReplyApprovalRow(proposal: reply)
            Spacer(minLength: 0)
        }.padding(20).background(ArcaTheme.bg).modelContainer(container),
            size: NSSize(width: 460, height: 640), scheme: .dark,
            to: dir.appendingPathComponent("mac-chat-reply-notch-default-dark.png"))
        let proposal = ActionProposal(kind: "task", source: "paste", sender: "Rowan", subject: "Fictional document review",
                                      summary: "A document is ready to review.", question: "Add a review task?", payloadJSON: "{}")
        container.mainContext.insert(proposal)
        for scheme in [ColorScheme.light, .dark] {
            MacWindowPreviews.capture(VStack(spacing: 24) {
                ProposalCard(proposal: proposal)
                ProposalToast()
                Spacer(minLength: 0)
            }.padding(20).background(ArcaTheme.bg).modelContainer(container),
                size: NSSize(width: 460, height: 700), scheme: scheme,
                to: dir.appendingPathComponent("mac-chat-proposal-contrast-\(scheme == .light ? "light" : "dark").png"))
            MacWindowPreviews.capture(CompanionTodoRail().modelContainer(container),
                size: NSSize(width: 374, height: 900), scheme: scheme,
                to: dir.appendingPathComponent("mac-chat-approvals-\(scheme == .light ? "light" : "dark").png"))
        }
        let failedProposal = ActionProposal(kind: "task", source: "paste", sender: "Rowan", subject: "Fictional failed request",
                                            summary: "This request could not finish.", question: "Try again?", payloadJSON: "{}")
        failedProposal.stateRaw = "failed"
        failedProposal.note = "Fictional failure. No request was sent."
        let failedTask = TodoTask(title: "Fictional failed task", source: "preview")
        failedTask.state = .failed
        failedTask.resultMarkdown = "Fictional failure. Try again when the connection is ready."
        let failedReply = ReplyProposal(source: "gmail", channel: "rowan@example.invalid", author: "Rowan", original: "Fictional message", draft: "Fictional draft")
        failedReply.stateRaw = "failed"
        for scheme in [ColorScheme.light, .dark] {
            MacWindowPreviews.capture(VStack(spacing: 20) {
                ProposalCard(proposal: failedProposal)
                TodoTaskRow(task: failedTask, level: .readOnly, adaptiveStyle: true)
                ReplyApprovalRow(proposal: failedReply, adaptiveStyle: true)
                Spacer(minLength: 0)
            }.padding(20).background(ArcaTheme.bg).modelContainer(container),
                size: NSSize(width: 460, height: 900), scheme: scheme,
                to: dir.appendingPathComponent("mac-chat-warnings-\(scheme == .light ? "light" : "dark").png"))
        }
        for state in ["figma", "empty", "one", "long-ko", "many"] {
            for scheme in [ColorScheme.light, .dark] {
                MacWindowPreviews.capture(list(state), size: NSSize(width: 300, height: 900), scheme: scheme,
                    to: dir.appendingPathComponent("mac-chat-list-\(state)-\(scheme == .light ? "light" : "dark").png"))
            }
        }
        renderSidebarRecordingStates(to: dir)
        renderRecordingErrorBanners(chat: chat, to: dir)
        MacOnboardingCoachPreviews.render(to: dir)
        renderMarkdownCallers(to: dir)
        MacShellRestPreviews.render(to: dir)
    }

    private static func renderMarkdownCallers(to directory: URL) {
        let mixed = #"""
        ## **Shared** notes
        The **"핵심"**은 [source](https://example.invalid) and `file_name`.
        > Keep the **quote** readable.
        - [x] Check the source
        4. Preserve numbering
        ```swift
        let value = "**literal**"
        // [source](https://example.invalid)
        ```
        """#
        let plain = "A short **reply**.\nSecond authored line."
        let streaming = "Checking **unfinished [source](https://example.invalid"
        precondition(String(MarkdownInlineParser.parse(plain).characters) == "A short reply.\nSecond authored line.")
        precondition(MarkdownBlockParser.parse(mixed).contains {
            if case .code(_, let source) = $0 { return source == "let value = \"**literal**\"\n// [source](https://example.invalid)" }
            return false
        })
        let chapter = WikiChapter(number: 1, title: "**Research** [notes](https://example.invalid)", body: mixed)
        precondition(WikiChapter(number: 2, title: "Sections", body: "### Third\n#### Fourth\n**Bold only**").sections == ["Third", "Bold only"])
        let task = TodoTask(title: "literal_task_*name*", source: "preview")
        task.state = .done
        container.mainContext.insert(task)
        container.mainContext.insert(TaskStep(taskUID: task.uid, text: "Reading the ask: Review_*draft*.md", kind: .step))
        container.mainContext.insert(TaskStep(taskUID: task.uid, text: "error_code_*literal*", kind: .failed))
        let plan = [PlanStep(kind: .todo, title: "Meet *Design* about notes_v2_final.md", notes: "Keep [source](https://example.invalid) in context")]
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            MacWindowPreviews.capture(HStack(alignment: .top, spacing: 20) {
                ForEach([360.0, 520.0], id: \.self) { width in
                    VStack(alignment: .leading, spacing: 16) {
                        Text("Sent user / assistant · \(Int(width))pt").arcaTypography(size: 13, lineHeight: 18)
                        ChatBubbleView(message: ChatMessage(role: .user, parts: [.text(mixed)]), compact: true, showFace: false)
                        ChatBubbleView(message: ChatMessage(role: .assistant, parts: [.text(mixed)]), compact: true, showFace: false)
                        Spacer(minLength: 0)
                    }.frame(width: width)
                }
            }.padding(20).foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg).modelContainer(container),
                size: NSSize(width: 940, height: 1240), scheme: scheme,
                to: directory.appendingPathComponent("mac-md-chat-mixed-\(suffix).png"))
            MacWindowPreviews.capture(HStack(alignment: .top, spacing: 20) {
                ForEach([360.0, 520.0], id: \.self) { width in
                    VStack(alignment: .leading, spacing: 16) {
                        Text("Plain / streaming / thinking · \(Int(width))pt").arcaTypography(size: 13, lineHeight: 18)
                        ChatBubbleView(message: ChatMessage(role: .user, parts: [.text("Short.")]), compact: true, showFace: false)
                        ChatBubbleView(message: ChatMessage(role: .assistant, parts: [.text(plain)]), compact: true, showFace: false)
                        ChatBubbleView(message: ChatMessage(role: .assistant, parts: [.text(streaming)], isPending: true), compact: true, showFace: false)
                        ChatBubbleView(message: ChatMessage(role: .assistant, parts: [.text("```swift\nlet marker = \"**raw**\"" )], isPending: true), compact: true, showFace: false)
                        ChatBubbleView(message: ChatMessage(role: .assistant, parts: [.tool("web_search", summary: "Searched query_*raw* for Review_*draft*.md", status: .done)]), compact: true, showFace: false)
                        ThoughtCloud(text: "Considering **the evidence**.\n\n> Keep [source](https://example.invalid).", live: false, expanded: .constant(true))
                        Spacer(minLength: 0)
                    }.frame(width: width)
                }
            }.padding(20).foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg).modelContainer(container),
                size: NSSize(width: 940, height: 950), scheme: scheme,
                to: directory.appendingPathComponent("mac-md-chat-streaming-\(suffix).png"))
            MacWindowPreviews.capture(HStack(alignment: .top, spacing: 20) {
                WikiChapterPage(chapter: chapter, meta: "Synthetic chapter").frame(width: 400)
                VStack(spacing: 20) {
                    MacChatPlanCard(task: task, steps: plan, onOpen: {})
                    TaskDetailView(taskID: task.uid, scrolls: false)
                }.frame(width: 400)
            }.padding(20).foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg).modelContainer(container),
                size: NSSize(width: 860, height: 1120), scheme: scheme,
                to: directory.appendingPathComponent("mac-md-wiki-plan-\(suffix).png"))
        }
        try? "PASS: actual chat paragraph newline preservation; fenced payload remains literal; sent-user/assistant mixed, plain, partial streaming, thought, tool, Wiki page and plan/timeline fixtures\n".write(
            to: directory.appendingPathComponent("mac-md-chat-wiki-checks.txt"), atomically: true, encoding: .utf8)
    }

    private static func renderRecordingErrorBanners(chat: ChatSession, to directory: URL) {
        let coordinator = AppServices.shared.coordinator
        let previousError = coordinator.errorMessage
        defer { coordinator.errorMessage = previousError }
        coordinator.errorMessage = "Turn on Arca in System Settings › Privacy & Security › Microphone to record."
        for size in [NSSize(width: 1440, height: 900), NSSize(width: 900, height: 700)] {
            for scheme in [ColorScheme.light, .dark] {
                MacWindowPreviews.capture(
                    CompanionHomeView.chatPreview(chat, showsInspector: false).modelContainer(container),
                    size: size, scheme: scheme,
                    to: directory.appendingPathComponent("mac-chat-recording-error-\(Int(size.width))-\(scheme == .light ? "light" : "dark").png"))
            }
        }
    }

    private static func renderSidebarRecordingStates(to directory: URL) {
        let language = ArcaLanguage.shared
        let previousLanguage = language.choice
        defer { language.set(previousLanguage) }
        var measurements: [String] = []
        let availableWidth: CGFloat = 206 - 16 - 8 - 9 - 9 - 28 - 8
        for choice in [ArcaLanguage.Choice.english, .korean] {
            language.set(choice)
            _ = ArcaFont.font(15, weight: .semibold)
            let saving = L("마무리하는 중이에요", "Finishing up")
            let font = CTFontCreateWithName("PlusJakartaSans-SemiBold" as CFString, 15, nil)
            let attributes: [NSAttributedString.Key: Any] = [
                NSAttributedString.Key(kCTFontAttributeName as String): font,
                NSAttributedString.Key(kCTKernAttributeName as String): -0.15
            ]
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: saving, attributes: attributes))
            let width = CTLineGetTypographicBounds(line, nil, nil, nil)
            measurements.append("\(choice.rawValue): \(saving); CoreText width=\(String(format: "%.3f", width))pt; available=\(availableWidth)pt")
            let states: [(String, Date?, Bool, Bool)] = [
                ("recording", .now.addingTimeInterval(-1_122), true, false),
                ("paused", .now.addingTimeInterval(-1_122), false, false),
                ("stopping", nil, true, true)
            ]
            for scheme in [ColorScheme.light, .dark] {
                let scene = VStack(alignment: .leading, spacing: 16) {
                    Text("\(choice == .english ? "English" : "한국어") · full 206pt / rail 44pt")
                        .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                        .frame(height: 20)
                    ForEach(states.indices, id: \.self) { index in
                        let state = states[index]
                        HStack(spacing: 16) {
                            Text(state.0).arcaTypography(size: 13, lineHeight: 18)
                                .foregroundStyle(ArcaTheme.mute)
                                .frame(width: 90, alignment: .leading)
                            MacSidebarRecordingControl(startedAt: state.1, isCapturing: state.2,
                                isStopping: state.3, compact: false, onOpen: {}, onStop: {})
                                .frame(width: 206)
                            MacSidebarRecordingControl(startedAt: state.1, isCapturing: state.2,
                                isStopping: state.3, compact: true, onOpen: {}, onStop: {})
                        }
                    }
                }
                .padding(20).foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg)
                let variant = choice == .english ? "" : "-korean"
                MacWindowPreviews.capture(scene, size: NSSize(width: 412, height: 240), scheme: scheme,
                    to: directory.appendingPathComponent("mac-record-sidebar-states\(variant)-\(scheme == .light ? "light" : "dark").png"))
            }
        }
        try? measurements.joined(separator: "\n").write(
            to: directory.appendingPathComponent("mac-record-sidebar-states-text-width.txt"), atomically: true, encoding: .utf8)
    }
}
#endif
