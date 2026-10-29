import SwiftUI
import SwiftData
import ArcaVoiceKit

/// A task ARCA took on from the chat, shown right in the conversation: title,
/// then state and a live timer. Tap for the step log.
struct ChatTaskCard: View {
    let taskID: UUID
    @Query private var tasks: [TodoTask]
    @Query private var steps: [TaskStep]
    @State private var showDetail = false

    init(taskID: UUID) {
        self.taskID = taskID
        _tasks = Query(filter: #Predicate<TodoTask> { $0.uid == taskID })
        _steps = Query(filter: #Predicate<TaskStep> { $0.taskUID == taskID }, sort: \TaskStep.at)
    }

    var body: some View {
        if let task = tasks.first {
            Button { showDetail = true } label: { card(task) }
                .buttonStyle(.arcaPress)
                .sheet(isPresented: $showDetail) {
                    TaskDetailView(taskID: taskID)
                    #if os(macOS)
                        .frame(minWidth: 460, minHeight: 560)
                    #endif
                }
        }
    }

    private func card(_ task: TodoTask) -> some View {
        let chip = TaskChip(task: task, steps: steps)
        return HStack(spacing: 16) {
            VStack(alignment: .leading, spacing: 4) {
                Text(task.title)
                    .font(ChatType.body.weight(.semibold))
                    .foregroundStyle(ChatInk.primary)
                    .lineLimit(1)
                HStack(spacing: 8) {
                    StateDot(color: chip.dot, live: chip.live)
                    HStack(spacing: 4) {
                        Text(chip.text)
                        if task.state != .open {
                            ElapsedLabel(steps: steps, live: task.state == .running)
                        }
                    }
                }
                .font(ChatType.small)
                .foregroundStyle(ChatInk.secondary)
            }
            Spacer(minLength: 0)
            if task.state == .open {
                Button(L("맡기기", "Hand off")) { TaskEngine.shared.start(task) }
                    .font(ChatType.small.weight(.semibold))
                    .padding(.horizontal, 16).padding(.vertical, 8)
                    .background(ChatInk.accent, in: Capsule())
                    .foregroundStyle(ChatInk.onAccent)
                    .buttonStyle(.arcaPress)
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(ChatInk.surface, in: RoundedRectangle(cornerRadius: 14))
        .tracking(-0.3)
    }
}

/// State word, dot color and pet mood for a task.
struct TaskChip {
    let task: TodoTask
    let steps: [TaskStep]

    private var interrupted: Bool { task.state == .failed && steps.last?.kind == .interrupted }

    var text: String {
        switch task.state {
        case .open: return L("제안", "Proposed")
        case .running: return L("진행 중", "Working")
        case .tossed: return L("Mac에서", "On your Mac")
        case .done: return L("완료", "Done")
        case .needsUser: return L("확인 필요", "Needs you")
        case .failed: return interrupted ? L("중단됨 · 다시 실행", "Stopped · run again") : L("실패", "Failed")
        case .trashed: return L("삭제됨", "Deleted")
        }
    }

    /// One accent only: orange means ARCA is on it (pulsing) or needs you
    /// (solid); done is a muted gray, so the active cards are what you see.
    var dot: Color {
        switch task.state {
        case .running, .tossed, .needsUser: return ChatInk.accent
        case .done: return ChatInk.muted
        default: return ChatInk.tertiary
        }
    }

    var live: Bool { task.state == .running || task.state == .tossed }

    var mood: ArcaFace.Mood {
        switch task.state {
        case .running, .tossed: return .working
        case .done: return .happy
        case .needsUser: return .needsYou
        default: return .idle
        }
    }
}

/// "0:10" — counts while the task runs, freezes when it lands.
struct ElapsedLabel: View {
    let steps: [TaskStep]
    let live: Bool

    private var start: Date? { steps.last(where: { $0.kind == .plan })?.at }

    var body: some View {
        if let start {
            if live {
                TimelineView(.periodic(from: .now, by: 1)) { context in
                    text(context.date.timeIntervalSince(start))
                }
            } else {
                text((steps.last?.at ?? start).timeIntervalSince(start))
            }
        }
    }

    private func text(_ seconds: TimeInterval) -> some View {
        let s = max(0, Int(seconds))
        return Text("· " + String(format: "%d:%02d", s / 60, s % 60))
            .monospacedDigit()
    }
}

/// One task, all the way down: every step with its time, the final report,
/// and the buttons that need the user (승인 · 취소 · 다시 실행).
struct TaskDetailView: View {
    let taskID: UUID
    /// Off only for static snapshots (ImageRenderer can't draw scroll content).
    var scrolls = true
    @Query private var tasks: [TodoTask]
    @Query private var steps: [TaskStep]
    @Environment(\.dismiss) private var dismiss

    init(taskID: UUID, scrolls: Bool = true) {
        self.taskID = taskID
        self.scrolls = scrolls
        _tasks = Query(filter: #Predicate<TodoTask> { $0.uid == taskID })
        _steps = Query(filter: #Predicate<TaskStep> { $0.taskUID == taskID }, sort: \TaskStep.at)
    }

    var body: some View {
        ZStack {
            ArcaChatBackdrop()
            if let task = tasks.first {
                content(task)
            }
        }
    }

    private func content(_ task: TodoTask) -> some View {
        let chip = TaskChip(task: task, steps: steps)
        return VStack(spacing: 0) {
            HStack {
                Spacer()
                Button { dismiss() } label: {
                    Image(systemName: "xmark").font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(ChatInk.secondary)
                        .padding(8)
                }
                .buttonStyle(.arcaPress)
            }
            .padding(.horizontal, 20).padding(.top, 16)

            ScrollIf(scrolls) {
                VStack(alignment: .leading, spacing: 32) {
                    VStack(alignment: .leading, spacing: 8) {
                        ArcaFace(mood: chip.mood, size: 32, halo: false)
                            .frame(width: 40, height: 40)
                        Text(task.title)
                            .font(ChatType.title)
                            .foregroundStyle(ChatInk.primary)
                        HStack(spacing: 8) {
                            StateDot(color: chip.dot, live: chip.live)
                            HStack(spacing: 4) {
                                Text(chip.text)
                                ElapsedLabel(steps: steps, live: task.state == .running)
                            }
                        }
                        .font(ChatType.small)
                        .foregroundStyle(ChatInk.secondary)
                    }

                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(steps) { step in
                            StepRow(step: step, isLast: step.id == steps.last?.id,
                                    live: task.state == .running)
                        }
                    }

                    if let result = task.resultMarkdown, !result.isEmpty, task.state != .running {
                        VStack(alignment: .leading, spacing: 8) {
                            Text(task.state == .needsUser ? L("보낼 내용", "Draft to send") : L("결과", "Report"))
                                .font(ChatType.small)
                                .foregroundStyle(ChatInk.secondary)
                            MarkdownText(result, font: ChatType.body, tint: ChatInk.accent)
                                .foregroundStyle(ChatInk.primary)
                                .tint(ChatInk.accent)
                                .textSelection(.enabled)
                        }
                        .padding(16)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(ChatInk.surface, in: RoundedRectangle(cornerRadius: 16))
                    }
                }
                .padding(.horizontal, 24).padding(.vertical, 16)
            }
            .tracking(-0.3)

            actions(task)
                .padding(.horizontal, 24).padding(.vertical, 16)
        }
    }

    @ViewBuilder
    private func actions(_ task: TodoTask) -> some View {
        switch task.state {
        case .needsUser:
            HStack(spacing: 10) {
                secondary(L("취소", "Cancel")) { TaskEngine.shared.cancel(task) }
                primary(L("승인하고 보내기", "Approve & send")) { TaskEngine.shared.approve(task) }
            }
        case .running:
            secondary(L("멈추기", "Stop")) { TaskEngine.shared.cancel(task) }
        case .failed:
            primary(L("다시 실행", "Run again")) { TaskEngine.shared.start(task) }
        case .open:
            primary(L("맡기기", "Hand off")) { TaskEngine.shared.start(task) }
        default:
            EmptyView()
        }
    }

    private func primary(_ title: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(ChatType.body.weight(.semibold))
                .frame(maxWidth: .infinity).padding(.vertical, 16)
                .background(ChatInk.accent, in: RoundedRectangle(cornerRadius: 16))
                .foregroundStyle(ChatInk.onAccent)
        }
        .buttonStyle(.arcaPress)
    }

    private func secondary(_ title: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(ChatType.body.weight(.semibold))
                .frame(maxWidth: .infinity).padding(.vertical, 16)
                .background(ChatInk.surface, in: RoundedRectangle(cornerRadius: 16))
                .foregroundStyle(ChatInk.primary)
        }
        .buttonStyle(.arcaPress)
    }
}

private struct StepRow: View {
    let step: TaskStep
    let isLast: Bool
    let live: Bool

    private var color: Color {
        switch step.kind {
        case .draft: return ChatInk.accent
        case .failed, .cancelled, .interrupted: return ChatInk.tertiary
        default: return isLast ? ChatInk.primary : ChatInk.tertiary
        }
    }

    var body: some View {
        HStack(alignment: .top, spacing: 16) {
            VStack(spacing: 0) {
                StateDot(color: color, live: isLast && live)
                    .frame(height: 20)
                if !isLast {
                    Rectangle().fill(ChatInk.hairline).frame(width: 1).frame(maxHeight: .infinity)
                }
            }
            HStack(alignment: .firstTextBaseline) {
                Text(step.text)
                    .font(ChatType.body)
                    .foregroundStyle(isLast ? ChatInk.primary : ChatInk.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 8)
                Text(step.at, format: .dateTime.hour().minute())
                    .font(ChatType.small)
                    .foregroundStyle(ChatInk.tertiary)
                    .monospacedDigit()
            }
            .padding(.bottom, 16)
        }
    }
}

/// Small status dot; a slow 1.6s pulse (opacity 1 ↔ 0.55) while live.
struct StateDot: View {
    let color: Color
    var live = false
    @State private var on = false
    var body: some View {
        Circle().fill(color).frame(width: 8, height: 8)
            .opacity(live && !on ? 0.55 : 1)
            .onAppear {
                guard live else { return }
                withAnimation(.easeInOut(duration: 1.6).repeatForever(autoreverses: true)) { on = true }
            }
    }
}

/// v1.1 palette: warm black, off-white, one gray, one orange.
enum ChatInk {
    static let accent = Color(red: 1.0, green: 0.376, blue: 0.0)          // #ff6000
    static let onAccent = Color(red: 0.055, green: 0.043, blue: 0.035)
    static let primary = Color(red: 0.96, green: 0.94, blue: 0.91)       // off-white
    static let secondary = Color(red: 0.659, green: 0.62, blue: 0.592)   // #A89E97, readable on cards
    static let muted = Color(red: 0.42, green: 0.39, blue: 0.365)        // #6B635D, finished
    static let tertiary = primary.opacity(0.28)
    static let surface = primary.opacity(0.06)
    static let hairline = primary.opacity(0.08)
}

/// Two sizes, two weights per screen.
enum ChatType {
    static let body = Font.system(size: 15)
    static let small = Font.system(size: 13)
    static let title = Font.system(size: 22, weight: .semibold)
}

/// The pet at the top of the chat: small, and its mood is the chat's state —
/// working while tasks run, a hop when one lands, looking up when one needs you.
struct ChatPetHeader: View {
    var thinking: Bool
    var listening: Bool = false
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "needsUser" }) private var waiting: [TodoTask]
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "running" || $0.stateRaw == "tossed" }) private var active: [TodoTask]
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var celebrating = false
    @State private var bobUp = false

    private var engine: TaskEngine { TaskEngine.shared }

    /// Only chat tasks — a to-do from elsewhere shouldn't make the pet stare.
    private var waitingOnChat: Bool { waiting.contains { $0.sourceRaw.hasPrefix("chat") } }

    private var working: Bool { engine.runningCount > 0 || !active.isEmpty }

    private var mood: ArcaFace.Mood {
        if listening { return .listening }
        if celebrating { return .happy }
        if working { return .working }
        if waitingOnChat { return .needsYou }
        return thinking ? .thinking : .idle
    }

    var body: some View {
        HStack(spacing: 8) {
            ArcaFace(mood: mood, size: 30, halo: false)
                .frame(width: 32, height: 32)
                // Tiny bob while anything runs; still when idle.
                .offset(y: working && bobUp ? -2 : 0)
                .animation(working && !reduceMotion
                           ? .easeInOut(duration: 0.45).repeatForever(autoreverses: true) : .default,
                           value: bobUp)
                .onAppear { bobUp = working && !reduceMotion }
                .onChange(of: working) { _, now in bobUp = now && !reduceMotion }
            Text(HatchedCompanion.load()?.name ?? "ARCA")
                .font(ChatType.body.weight(.semibold))
                .foregroundStyle(ChatInk.primary)
            Spacer()
        }
        .onChange(of: engine.lastFinishedAt) { _, _ in
            celebrating = true
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(2.4))
                celebrating = false
            }
        }
    }
}

/// The chat's input bar: mic, "아카에게 말하기", send. Stays live while tasks
/// run — you keep talking, ARCA keeps working.
struct ChatComposer: View {
    @Binding var text: String
    var listening = false
    var focus: FocusState<Bool>.Binding
    /// Static snapshots only (ImageRenderer can't draw a TextField).
    var snapshot = false
    var onMic: () -> Void
    var onSend: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Button(action: onMic) {
                Image(systemName: listening ? "waveform" : "mic.fill")
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(listening ? ChatInk.onAccent : ChatInk.primary)
                    .frame(width: 40, height: 40)
                    .background(listening ? ChatInk.accent : ChatInk.surface, in: Circle())
                    .symbolEffect(.pulse, isActive: listening)
            }
            .buttonStyle(.arcaPress)
            .accessibilityLabel(L("말하기", "Talk"))
            if snapshot {
                Text(L("아카에게 말하기", "Talk to ARCA"))
                    .font(ChatType.body)
                    .foregroundStyle(ChatInk.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
            TextField("", text: $text,
                      prompt: Text(L("아카에게 말하기", "Talk to ARCA")).foregroundStyle(ChatInk.secondary),
                      axis: .vertical)
                .textFieldStyle(.plain)
                .font(ChatType.body)
                .foregroundStyle(ChatInk.primary)
                .lineLimit(1...4)
                .focused(focus)
                .onSubmit(onSend)
            }
            Button(action: onSend) {
                Image(systemName: "arrow.up")
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(text.isEmpty ? ChatInk.secondary : ChatInk.onAccent)
                    .frame(width: 32, height: 32)
                    .background(text.isEmpty ? ChatInk.surface : ChatInk.accent, in: Circle())
            }
            .buttonStyle(.arcaPress)
            .disabled(text.isEmpty)
            .accessibilityLabel(L("보내기", "Send"))
        }
        .padding(.leading, 4).padding(.trailing, 8).padding(.vertical, 4)
        .background(ChatInk.surface, in: Capsule())
        .tracking(-0.3)
    }
}

/// Warm black, a burnt-orange glow low on the screen, and film grain that
/// drifts slowly — the chat's room.
struct ArcaChatBackdrop: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var drift = false

    static let warmBlack = Color(red: 0.055, green: 0.043, blue: 0.035)

    var body: some View {
        ZStack {
            Self.warmBlack
            RadialGradient(colors: [ChatInk.accent.opacity(0.16), .clear],
                           center: UnitPoint(x: 0.5, y: 1.05), startRadius: 0, endRadius: 520)
            Grain()
                .opacity(0.06)
                .offset(x: drift ? -24 : 0, y: drift ? -36 : 0)
                .drawingGroup()
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
        .onAppear {
            guard !reduceMotion else { return }
            withAnimation(.linear(duration: 28).repeatForever(autoreverses: true)) { drift = true }
        }
    }

    /// Fixed-seed specks, drawn once; the motion is the layer drifting.
    private struct Grain: View {
        var body: some View {
            Canvas { context, size in
                var seed: UInt64 = 0x9E3779B97F4A7C15
                func next() -> CGFloat {
                    seed = seed &* 6364136223846793005 &+ 1442695040888963407
                    return CGFloat(seed >> 40) / CGFloat(1 << 24)
                }
                for _ in 0..<Int(size.width * size.height / 90) {
                    let rect = CGRect(x: next() * size.width, y: next() * size.height, width: 1.2, height: 1.2)
                    context.fill(Path(rect), with: .color(.white.opacity(Double(next()))))
                }
            }
            .padding(-60)
        }
    }
}

private struct ScrollIf<Content: View>: View {
    let enabled: Bool
    @ViewBuilder var content: Content
    init(_ enabled: Bool, @ViewBuilder content: () -> Content) {
        self.enabled = enabled
        self.content = content()
    }
    var body: some View {
        if enabled { ScrollView { content } } else { content; Spacer(minLength: 0) }
    }
}
