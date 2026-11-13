import SwiftUI
import SwiftData
import ArcaVoiceKit
#if os(macOS)
import AppKit
#endif

/// One message in any ARCA chat surface, drawn with the shared Crafted
/// components: user and assistant text as 22 pt bubbles, assistant replies
/// with markdown, and task cards as action cards. Works on both schemes —
/// the Mac chat window resolves the same tokens dark.
struct ChatBubbleView: View {
    let message: ChatMessage
    var compact = false
    var showFace = true
    var showsMacPlan = false
    var onSaveNote: ((String) -> Void)? = nil

    @State private var thoughtsExpanded = false
    @State private var cardDestination: ChatCardDestination?

    private var isUser: Bool { message.role == .user }
    private var thoughts: [String] { message.parts.filter { $0.kind == .thought }.compactMap(\.text) }
    private var tools: [ChatMessage.Part] { message.parts.filter { $0.kind == .tool } }
    private var texts: [String] { message.parts.filter { $0.kind == .text }.compactMap(\.text).filter { !$0.trimmingCharacters(in: .whitespaces).isEmpty } }
    private var images: [Data] { message.parts.filter { $0.kind == .image }.compactMap(\.imageData) }
    private var taskIDs: [UUID] { message.parts.compactMap(\.taskID) }
    private var stillThinking: Bool { message.isPending && texts.isEmpty }

    var body: some View {
        bubble.analyticsPrivate()
            .sheet(item: $cardDestination) { destination in
                switch destination {
                case .task(let id, let route):
                    ChatTaskDestinationView(taskID: id, route: route)
                        #if os(macOS)
                        .frame(minWidth: 460, minHeight: 560)
                        #endif
                #if os(iOS)
                case .recording(let directory):
                    NavigationStack { ChatRecordingDestination(directoryName: directory) }
                #endif
                }
            }
    }

    @ViewBuilder private var bubble: some View {
        VStack(alignment: isUser ? .trailing : .leading, spacing: 0) {
            HStack(alignment: .top, spacing: 8) {
                if isUser { Spacer(minLength: 46) }
                if !isUser, showFace {
                    ArcaAvatarView(size: 30)
                }
                parts
                if !isUser { Spacer(minLength: 6) }
            }
            if !taskIDs.isEmpty {
                ChatLinkedCards(taskIDs: taskIDs, isUser: isUser, topPadding: texts.isEmpty ? 0 : 4, showsMacPlan: showsMacPlan) {
                    cardDestination = $0
                }
            }
        }
        .padding(.horizontal, compact ? 0 : 28)
        .animation(.easeOut(duration: 0.2), value: message.parts.count)
    }

    /// Part stack: images, then the streaming extras, then the text group
    /// (2 pt gaps, joined corners), then task cards (4 pt below the text).
    @ViewBuilder private var parts: some View {
        VStack(alignment: isUser ? .trailing : .leading, spacing: 6) {
            ForEach(Array(images.enumerated()), id: \.offset) { _, data in
                imageView(data)
            }
            if !isUser, !thoughts.isEmpty {
                ThoughtCloud(text: thoughts.joined(), live: stillThinking, expanded: $thoughtsExpanded)
            }
            if !isUser, !tools.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(tools.enumerated()), id: \.offset) { _, tool in
                        ToolStepPill(part: tool)
                    }
                }
            }
            if !texts.isEmpty {
                VStack(alignment: isUser ? .trailing : .leading, spacing: 2) {
                    ForEach(Array(texts.enumerated()), id: \.offset) { index, text in
                        textBubble(text,
                                   joinsPrevious: index > 0,
                                   joinsNext: index < texts.count - 1 || !taskIDs.isEmpty)
                    }
                }
            }
            if stillThinking, thoughts.isEmpty, tools.isEmpty {
                HStack(spacing: 6) {
                    DotLoader(size: 14, color: ArcaTheme.ember)
                    Text(L("생각 중…", "Thinking…"))
                        .arcaTypography(size: 13, lineHeight: 16)
                        .foregroundStyle(ArcaTheme.mute)
                }
                .padding(.leading, 4)
            }
        }
    }

    private func textBubble(_ text: String, joinsPrevious: Bool, joinsNext: Bool) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            ArcaTextBubble(isUser: isUser, joinsPrevious: joinsPrevious, joinsNext: joinsNext) {
                if isUser {
                    Text(text).textSelection(.enabled)
                } else {
                    replyText(text)
                }
            }
            if !isUser, !message.isPending, let onSaveNote, text.count > 120 {
                Button {
                    onSaveNote(text)
                } label: {
                    Label(L("노트로 저장", "Save as note"), systemImage: "doc.badge.plus")
                        .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                        .foregroundStyle(ArcaTheme.o1)
                }
                .buttonStyle(.plain)
                .padding(.leading, 2)
            }
        }
    }

    /// A plain reply is one natural-width Text with inline markdown; a
    /// block-markdown reply (bullets, headings, code) goes through the full
    /// block renderer inside the bubble.
    @ViewBuilder private func replyText(_ text: String) -> some View {
        let blocks = MarkdownBlockParser.parse(text)
        if blocks.count == 1, case .paragraph(let paragraph) = blocks[0] {
            Text(ChatBubbleView.inlineMarkdown(paragraph))
                .textSelection(.enabled)
        } else {
            MarkdownText(text, font: ArcaFont.font(16), tint: ArcaTheme.link)
                .textSelection(.enabled)
        }
    }

    private static func inlineMarkdown(_ text: String) -> AttributedString {
        var attributed = (try? AttributedString(
            markdown: text,
            options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace,
                           failurePolicy: .returnPartiallyParsedIfPossible)
        )) ?? AttributedString(text)
        for run in attributed.runs where run.link != nil {
            attributed[run.range].foregroundColor = ArcaTheme.link
            attributed[run.range].underlineStyle = .single
        }
        return attributed
    }

    @ViewBuilder
    private func imageView(_ data: Data) -> some View {
        #if os(macOS)
        if let image = NSImage(data: data) {
            Image(nsImage: image).resizable().scaledToFit()
                .frame(maxWidth: 260, maxHeight: 180)
                .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        }
        #else
        if let image = UIImage(data: data) {
            Image(uiImage: image).resizable().scaledToFit()
                .frame(maxWidth: 260, maxHeight: 180)
                .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        }
        #endif
    }
}

/// ARCA's thinking, drawn as a thought cloud. Streams while live, then folds
/// into a one-line summary you can expand.
private struct ThoughtCloud: View {
    let text: String
    let live: Bool
    @Binding var expanded: Bool
    @State private var pulse = false

    private static let accent = ArcaFace.zoneViolet

    private var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                withAnimation(.spring(duration: 0.3)) { expanded.toggle() }
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: "cloud.fill")
                        .foregroundStyle(Self.accent.opacity(pulse ? 1 : 0.6))
                    Text(live ? L("생각하는 중…", "Thinking…") : L("생각 과정 \(expanded ? "접기" : "보기")", expanded ? "Hide thinking" : "Show thinking"))
                        .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                        .foregroundStyle(ArcaTheme.dim)
                    if !live {
                        Image(systemName: expanded ? "chevron.up" : "chevron.down")
                            .font(.system(size: 10, weight: .bold)).foregroundStyle(ArcaTheme.mute)
                    }
                }
            }
            .buttonStyle(.plain)

            if expanded && !live {
                Text(trimmed)
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.mute)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: 460, alignment: .leading)
                    .transition(.opacity)
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 10)
        .background(
            ZStack(alignment: .bottomLeading) {
                RoundedRectangle(cornerRadius: 18, style: .continuous).fill(ArcaTheme.surface)
                RoundedRectangle(cornerRadius: 18, style: .continuous)
                    .strokeBorder(Self.accent.opacity(0.35), style: StrokeStyle(lineWidth: 1, dash: [4, 4]))
                Circle().fill(Self.accent.opacity(0.18)).frame(width: 10, height: 10).offset(x: -4, y: 8)
                Circle().fill(Self.accent.opacity(0.14)).frame(width: 6, height: 6).offset(x: -10, y: 14)
            }
        )
        .onAppear {
            if live { withAnimation(.easeInOut(duration: 0.9).repeatForever(autoreverses: true)) { pulse = true } }
        }
        .onChange(of: live) { _, isLive in
            if !isLive { withAnimation(.easeOut(duration: 0.3)) { pulse = false } }
        }
    }
}

/// One tool step: what ARCA did, and whether it landed.
private struct ToolStepPill: View {
    let part: ChatMessage.Part

    private var symbol: String {
        switch part.toolName {
        case "search_memory": return "brain.head.profile"
        case "list_meetings", "read_meeting": return "waveform"
        case "create_todo": return "checklist"
        case "save_note": return "doc.badge.plus"
        case "open_url": return "safari"
        case "run_browser_task": return "globe"
        case "web_search": return "magnifyingglass"
        default: return "wrench"
        }
    }

    var body: some View {
        HStack(spacing: 7) {
            Group {
                switch part.toolStatus {
                case .running: ProgressView().controlSize(.mini)
                case .done: Image(systemName: "checkmark.circle.fill").foregroundStyle(ArcaTheme.mute)
                case .failed: Image(systemName: "xmark.circle.fill").foregroundStyle(ArcaTheme.o1)
                case .none: Image(systemName: symbol)
                }
            }
            .frame(width: 14)
            Image(systemName: symbol).foregroundStyle(ArcaTheme.mute)
            Text(part.text ?? part.toolName ?? "")
                .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                .foregroundStyle(ArcaTheme.dim)
                .lineLimit(1)
        }
        .padding(.horizontal, 10).padding(.vertical, 6)
        .background(ArcaTheme.surface, in: Capsule())
    }
}

/// Only live task models take space; the message owns their sheet presentation.
private struct ChatLinkedCards: View {
    @Query private var tasks: [TodoTask]
    let taskIDs: [UUID]
    let isUser: Bool
    let topPadding: CGFloat
    let showsMacPlan: Bool
    let onOpen: (ChatCardDestination) -> Void

    init(taskIDs: [UUID], isUser: Bool, topPadding: CGFloat, showsMacPlan: Bool = false, onOpen: @escaping (ChatCardDestination) -> Void) {
        self.taskIDs = taskIDs
        self.isUser = isUser
        self.topPadding = topPadding
        self.showsMacPlan = showsMacPlan
        self.onOpen = onOpen
        _tasks = Query(filter: #Predicate<TodoTask> { taskIDs.contains($0.uid) })
    }

    private struct Link: Identifiable {
        let id: String
        let nextStep: String?
    }

    private var links: [Link] {
        var seen = Set<String>()
        return taskIDs.compactMap { id in
            guard let task = tasks.first(where: { $0.uid == id }),
                  task.sourceRaw.hasPrefix("meeting:") else { return nil }
            let directory = String(task.sourceRaw.dropFirst("meeting:".count))
            guard !directory.isEmpty, !task.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  seen.insert(directory).inserted else { return nil }
            return Link(id: directory, nextStep: [.done, .trashed].contains(task.state) ? nil : task.title)
        }
    }

    @ViewBuilder var body: some View {
        if !tasks.isEmpty {
            VStack(alignment: isUser ? .trailing : .leading, spacing: 4) {
                #if os(iOS)
                if !isUser {
                    ForEach(links) { link in
                        ChatRecordingCard(directoryName: link.id, nextStep: link.nextStep) {
                            onOpen(.recording(link.id))
                        }
                    }
                }
                #endif
                ForEach(taskIDs.filter { id in tasks.contains { $0.uid == id } }, id: \.self) { id in
                    #if os(macOS)
                    if showsMacPlan, let task = tasks.first(where: { $0.uid == id }), task.state == .running,
                       let json = task.planJSON, let data = json.data(using: .utf8),
                       let plan = try? JSONDecoder().decode([PlanStep].self, from: data), !plan.isEmpty {
                        MacChatPlanCard(task: task, steps: plan) { onOpen(.task(id, .detail)) }
                    } else {
                        ChatTaskCard(taskID: id) { onOpen(.task(id, $0)) }
                    }
                    #else
                    ChatTaskCard(taskID: id) { onOpen(.task(id, $0)) }
                    #endif
                }
            }
            .padding(.top, topPadding)
        }
    }
}

#if os(iOS)
private struct ChatRecordingCard: View {
    @Query private var recordings: [RecordingSession]
    let nextStep: String?
    let onOpen: () -> Void

    init(directoryName: String, nextStep: String?, onOpen: @escaping () -> Void) {
        self.nextStep = nextStep
        self.onOpen = onOpen
        _recordings = Query(filter: #Predicate<RecordingSession> { $0.directoryName == directoryName })
    }

    var body: some View {
        Group {
            if let session = recordings.first,
               !session.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
               session.duration > 0,
               let data = session.note?.decisionsJSON,
               let decisions = try? JSONDecoder().decode([String].self, from: data),
               let decision = decisions.first,
               !decision.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                ArcaInfoCard {
                    VStack(alignment: .leading, spacing: 5) {
                        Label(session.title, systemImage: "waveform")
                            .arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                            .foregroundStyle(ArcaTheme.ink)
                        Text(metadata(session))
                            .arcaTypography(size: 13, lineHeight: 16)
                            .foregroundStyle(ArcaTheme.dim)
                    }
                    ArcaInfoFields {
                        ArcaInfoField(label: L("결정한 내용", "Decided"), value: decision)
                        if let nextStep {
                            ArcaInfoField(label: L("다음 할 일", "Your next step"), value: nextStep)
                        }
                    }
                    Button(action: onOpen) {
                        Text(L("녹음 열기", "Open recording"))
                            .underline()
                            .arcaTypography(size: 15, lineHeight: 20)
                            .foregroundStyle(ArcaTheme.link)
                    }
                    .buttonStyle(.plain)
                }
                #if DEBUG && targetEnvironment(simulator)
                .onAppear {
                    if ProcessInfo.processInfo.arguments.contains("-arcaChatOpenRecording") {
                        onOpen()
                    }
                }
                #endif
            }
        }
    }

    private func metadata(_ session: RecordingSession) -> String {
        let locale = ArcaLanguageResolver.formatterLocale
        let when = ChatTimestamp.label(session.createdAt)
        let wholeSeconds = Int(session.duration)
        let units: Set<Duration.UnitsFormatStyle.Unit> = wholeSeconds >= 60 ? [.minutes] : [.seconds]
        let duration = Duration.seconds(wholeSeconds >= 60 ? wholeSeconds / 60 * 60 : wholeSeconds)
            .formatted(.units(allowed: units, width: .abbreviated).locale(locale))
        return "\(when) · \(duration)"
    }
}


private struct ChatRecordingDestination: View {
    let directoryName: String
    #if DEBUG && targetEnvironment(simulator)
    @Environment(\.modelContext) private var context
    #endif

    var body: some View {
        RecordingDestination(directory: directoryName) { ChatUnavailableView() }
        #if DEBUG && targetEnvironment(simulator)
        .task {
            if ProcessInfo.processInfo.arguments.contains("-arcaChatDeleteRecording") {
                let directory = directoryName
                let query = FetchDescriptor<RecordingSession>(predicate: #Predicate { $0.directoryName == directory })
                if let session = try? context.fetch(query).first {
                    context.delete(session)
                    try? context.save()
                }
            }
        }
        #endif
    }
}
#endif
