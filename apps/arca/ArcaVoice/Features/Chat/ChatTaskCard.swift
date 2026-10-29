import SwiftUI
import SwiftData
import ArcaVoiceKit

/// A task ARCA took on from the chat, shown right in the conversation: title,
/// state, a live timer and what it's doing this second. Tap for the step log.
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
        return HStack(alignment: .center, spacing: 12) {
            ArcaFace(mood: chip.mood, size: 34, halo: false)
                .frame(width: 38, height: 38)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text(task.title)
                        .font(.system(.subheadline, design: .rounded, weight: .semibold))
                        .foregroundStyle(.white)
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    ElapsedLabel(steps: steps, live: task.state == .running)
                }
                HStack(spacing: 6) {
                    chip.label
                    Text(chip.line)
                        .font(.system(.caption, design: .rounded))
                        .foregroundStyle(.white.opacity(0.55))
                        .lineLimit(1)
                }
            }
            if task.state == .open {
                Button(L("맡기기", "Hand off")) { TaskEngine.shared.start(task) }
                    .font(.system(.caption, design: .rounded, weight: .bold))
                    .padding(.horizontal, 12).padding(.vertical, 7)
                    .background(ArcaFace.ember, in: Capsule())
                    .foregroundStyle(.black)
                    .buttonStyle(.arcaPress)
            } else {
                Image(systemName: "chevron.right")
                    .font(.caption.weight(.bold))
                    .foregroundStyle(.white.opacity(0.3))
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 10)
        .frame(maxWidth: 360, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 16)
                .fill(.white.opacity(0.06))
                .overlay(RoundedRectangle(cornerRadius: 16)
                    .strokeBorder(chip.tint.opacity(task.state == .running ? 0.55 : 0.22), lineWidth: 1))
                .shadow(color: chip.tint.opacity(task.state == .running ? 0.35 : 0), radius: 10))
    }
}

/// State chip, pet mood and the one-line "now" for a task.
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
        case .failed: return interrupted ? L("중단됨", "Stopped") : L("실패", "Failed")
        case .trashed: return L("삭제됨", "Deleted")
        }
    }

    var tint: Color {
        switch task.state {
        case .running, .tossed: return ArcaFace.ember
        case .done: return .green
        case .needsUser: return ArcaFace.emberSoft
        case .failed, .trashed: return .red
        case .open: return .white
        }
    }

    var mood: ArcaFace.Mood {
        switch task.state {
        case .running, .tossed: return .working
        case .done: return .happy
        case .needsUser: return .needsYou
        default: return .idle
        }
    }

    /// What the pet is doing right now (or the outcome, once settled).
    var line: String {
        if interrupted { return L("다시 실행할 수 있어요", "Tap to run again") }
        if task.state == .needsUser { return L("승인하면 보내요", "Approve to send") }
        if task.state == .open {
            return task.autonomyRationale.isEmpty ? L("맡길까요?", "Hand it to ARCA?") : task.autonomyRationale
        }
        return steps.last?.text ?? ""
    }

    var label: some View {
        Text(text)
            .font(.system(.caption2, design: .rounded, weight: .bold))
            .padding(.horizontal, 7).padding(.vertical, 3)
            .background(tint.opacity(0.18), in: Capsule())
            .foregroundStyle(tint)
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
        return Text(String(format: "%d:%02d", s / 60, s % 60))
            .font(.system(.caption, design: .monospaced, weight: .medium))
            .foregroundStyle(.white.opacity(live ? 0.85 : 0.45))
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
                    Image(systemName: "xmark").font(.system(size: 14, weight: .bold))
                        .foregroundStyle(.white.opacity(0.6))
                        .padding(10).background(.white.opacity(0.08), in: Circle())
                }
                .buttonStyle(.arcaPress)
            }
            .padding(.horizontal, 20).padding(.top, 16)

            ScrollIf(scrolls) {
                VStack(alignment: .leading, spacing: 22) {
                    VStack(alignment: .leading, spacing: 10) {
                        ArcaFace(mood: chip.mood, size: 72)
                            .frame(width: 84, height: 84)
                        Text(task.title)
                            .font(.system(.title2, design: .rounded, weight: .bold))
                            .foregroundStyle(.white)
                        HStack(spacing: 8) {
                            chip.label
                            ElapsedLabel(steps: steps, live: task.state == .running)
                        }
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
                                .font(.system(.caption, design: .rounded, weight: .bold))
                                .foregroundStyle(.white.opacity(0.45))
                            MarkdownText(result, font: .system(.callout, design: .rounded))
                                .foregroundStyle(.white.opacity(0.9))
                                .textSelection(.enabled)
                        }
                        .padding(16)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(.white.opacity(0.06), in: RoundedRectangle(cornerRadius: 16))
                    }
                }
                .padding(.horizontal, 24).padding(.vertical, 12)
            }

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
                .font(.system(.body, design: .rounded, weight: .bold))
                .frame(maxWidth: .infinity).padding(.vertical, 15)
                .background(ArcaFace.ember, in: RoundedRectangle(cornerRadius: 16))
                .foregroundStyle(.black)
        }
        .buttonStyle(.arcaPress)
    }

    private func secondary(_ title: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(.body, design: .rounded, weight: .semibold))
                .frame(maxWidth: .infinity).padding(.vertical, 15)
                .background(.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 16))
                .foregroundStyle(.white.opacity(0.8))
        }
        .buttonStyle(.arcaPress)
    }
}

private struct StepRow: View {
    let step: TaskStep
    let isLast: Bool
    let live: Bool

    private var symbol: String {
        switch step.kind {
        case .plan: return "flag.fill"
        case .step: return "circle.fill"
        case .draft: return "hand.raised.fill"
        case .done: return "checkmark.circle.fill"
        case .failed, .cancelled: return "xmark.circle.fill"
        case .interrupted: return "pause.circle.fill"
        }
    }

    private var tint: Color {
        switch step.kind {
        case .done: return .green
        case .failed, .cancelled, .interrupted: return .red.opacity(0.8)
        case .draft: return ArcaFace.emberSoft
        default: return ArcaFace.ember
        }
    }

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            VStack(spacing: 0) {
                Image(systemName: symbol)
                    .font(.system(size: step.kind == .step ? 7 : 13))
                    .foregroundStyle(tint)
                    .frame(width: 16, height: 18)
                    .symbolEffect(.pulse, isActive: isLast && live)
                if !isLast {
                    Rectangle().fill(.white.opacity(0.12)).frame(width: 1).frame(maxHeight: .infinity)
                }
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(step.text)
                    .font(.system(.callout, design: .rounded))
                    .foregroundStyle(.white.opacity(isLast ? 0.95 : 0.7))
                    .fixedSize(horizontal: false, vertical: true)
                Text(step.at, format: .dateTime.hour().minute().second())
                    .font(.system(.caption2, design: .monospaced))
                    .foregroundStyle(.white.opacity(0.35))
            }
            .padding(.bottom, 14)
        }
    }
}

/// The pet at the top of the chat: its mood is the chat's state — working
/// while tasks run, a hop when one lands, looking up when one needs you.
struct ChatPetHeader: View {
    var thinking: Bool
    var listening: Bool = false
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "needsUser" }) private var waiting: [TodoTask]
    @State private var celebrating = false

    private var engine: TaskEngine { TaskEngine.shared }

    /// Only chat tasks — a to-do from elsewhere shouldn't make the pet stare.
    private var waitingOnChat: Int { waiting.filter { $0.sourceRaw.hasPrefix("chat") }.count }

    private var mood: ArcaFace.Mood {
        if listening { return .listening }
        if celebrating { return .happy }
        if engine.runningCount > 0 { return .working }
        if waitingOnChat > 0 { return .needsYou }
        return thinking ? .thinking : .idle
    }

    private var status: String {
        if listening { return L("듣고 있어요", "Listening") }
        if engine.runningCount > 0 { return L("일하는 중 · \(engine.runningCount)개", "Working · \(engine.runningCount)") }
        if waitingOnChat > 0 { return L("확인해 줄 일 \(waitingOnChat)개", "\(waitingOnChat) waiting on you") }
        return thinking ? L("생각 중", "Thinking") : L("말 걸어 주세요", "Say anything")
    }

    var body: some View {
        HStack(spacing: 10) {
            ArcaFace(mood: mood, size: 40, halo: true)
                .frame(width: 46, height: 46)
            VStack(alignment: .leading, spacing: 1) {
                Text(HatchedCompanion.load()?.name ?? "ARCA")
                    .font(.system(.headline, design: .rounded, weight: .bold))
                    .foregroundStyle(.white)
                Text(status)
                    .font(.system(.caption, design: .rounded))
                    .foregroundStyle(.white.opacity(0.5))
            }
            Spacer()
        }
        .animation(.easeOut(duration: 0.25), value: status)
        .onChange(of: engine.lastFinishedAt) { _, _ in
            celebrating = true
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(2.4))
                celebrating = false
            }
        }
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
            RadialGradient(colors: [ArcaFace.ember.opacity(0.22), .clear],
                           center: UnitPoint(x: 0.5, y: 1.05), startRadius: 0, endRadius: 520)
            Grain()
                .opacity(0.09)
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
