import SwiftUI
import SwiftData
import ArcaVoiceKit
#if os(macOS)
import AppKit
#endif
#if os(iOS)
import PhotosUI
#endif

/// A task ARCA took on from the chat, drawn as the action card: caption row
/// (glyph + title) and one inset pill that carries the state and the action.
/// Tap the card for the step log.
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
            let chip = TaskChip(task: task, steps: steps)
            Button { showDetail = true } label: { card(task, chip) }
                .buttonStyle(.arcaPress)
                .sheet(isPresented: $showDetail) {
                    TaskDetailView(taskID: taskID)
                    #if os(macOS)
                        .frame(minWidth: 460, minHeight: 560)
                    #endif
                }
        }
    }

    private func card(_ task: TodoTask, _ chip: TaskChip) -> some View {
        ArcaActionCard(caption: task.title, symbol: ChatTaskCard.symbol(for: task.actionKind)) {
            pill(task, chip)
        }
    }

    private static func symbol(for kind: TaskActionKind) -> String {
        switch kind {
        case .send: return "envelope"
        case .draft: return "square.and.pencil"
        case .research: return "magnifyingglass"
        case .broad: return "sparkles"
        case .manual: return "hand.raised"
        }
    }

    /// The inset pill: muted status run, then the medium action run. States
    /// that only have a status show it alone.
    @ViewBuilder
    private func pill(_ task: TodoTask, _ chip: TaskChip) -> some View {
        switch task.state {
        case .open:
            pillButton(chip.text, action: L("맡기기", "Hand off")) { TaskEngine.shared.start(task) }
        case .failed:
            pillButton(chip.text, action: L("다시 실행", "Run again")) { TaskEngine.shared.start(task) }
        case .running:
            HStack(spacing: 0) {
                Text(chip.text).fontWeight(.regular).foregroundStyle(ArcaTheme.mute)
                Text(" · ").foregroundStyle(ArcaTheme.mute)
                ElapsedLabel(steps: steps, live: true)
            }
        default:
            pillRuns(chip.text, chip.pillAction)
        }
    }

    private func pillButton(_ status: String, action: String, run: @escaping () -> Void) -> some View {
        Button(action: run) { pillRuns(status, action) }
            .buttonStyle(.plain)
            .accessibilityLabel("\(status) · \(action)")
    }

    private func pillRuns(_ status: String, _ action: String?) -> some View {
        HStack(spacing: 0) {
            Text(status).fontWeight(.regular).foregroundStyle(ArcaTheme.mute)
            if let action {
                Text(" · ").foregroundStyle(ArcaTheme.mute)
                Text(action).foregroundStyle(ArcaTheme.ink)
            }
        }
    }
}

extension TaskChip {
    /// The action run for states whose only move is opening the detail.
    var pillAction: String? {
        switch task.state {
        case .running: return nil
        case .tossed: return L("진행 중", "working")
        case .needsUser: return L("검토하기", "Review")
        case .done: return L("결과 보기", "See result")
        case .trashed: return nil
        default: return nil
        }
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
        case .failed: return interrupted ? L("중단됨", "Stopped") : L("실패", "Failed")
        case .trashed: return L("삭제됨", "Deleted")
        }
    }

    var dot: Color {
        switch task.state {
        case .running, .tossed, .needsUser: return ArcaTheme.ember
        case .done: return ArcaTheme.mute
        default: return ArcaTheme.faint
        }
    }

    var live: Bool { task.state == .running || task.state == .tossed }

    var mood: PetMood {
        switch task.state {
        case .running, .tossed: return .working
        case .done: return .done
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
        return Text(String(format: "%d:%02d", s / 60, s % 60))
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
            ArcaBackground()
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
                        .foregroundStyle(ArcaTheme.dim)
                        .frame(width: 36, height: 36)
                        .background(ArcaTheme.surface, in: Circle())
                }
                .buttonStyle(.arcaPress)
                .accessibilityLabel(L("닫기", "Close"))
            }
            .padding(.horizontal, 16).padding(.top, 12)

            ScrollIf(scrolls) {
                VStack(alignment: .leading, spacing: 28) {
                    VStack(alignment: .leading, spacing: 8) {
                        ArcaPet(size: 44, mood: chip.mood)
                        Text(task.title)
                            .arcaText(.title2)
                            .foregroundStyle(ArcaTheme.ink)
                            .fixedSize(horizontal: false, vertical: true)
                        HStack(spacing: 8) {
                            StateDot(color: chip.dot, live: chip.live)
                            Text(chip.text)
                                .arcaTypography(size: 13, lineHeight: 16)
                                .foregroundStyle(ArcaTheme.dim)
                            ElapsedLabel(steps: steps, live: task.state == .running)
                                .arcaTypography(size: 13, lineHeight: 16)
                                .foregroundStyle(ArcaTheme.dim)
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
                                .arcaTypography(size: 13, lineHeight: 16)
                                .foregroundStyle(ArcaTheme.dim)
                            MarkdownText(result, font: ArcaFont.font(16), tint: ArcaTheme.link)
                                .foregroundStyle(ArcaTheme.ink)
                                .tint(ArcaTheme.link)
                                .textSelection(.enabled)
                        }
                        .padding(18)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
                    }
                }
                .padding(.horizontal, 20).padding(.vertical, 16)
            }

            actions(task)
                .padding(.horizontal, 20).padding(.vertical, 16)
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
                .frame(maxWidth: .infinity).padding(.vertical, 15)
                .background(ArcaTheme.ink, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
                .foregroundStyle(ArcaTheme.bg)
        }
        .buttonStyle(.arcaPress)
    }

    private func secondary(_ title: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .frame(maxWidth: .infinity).padding(.vertical, 15)
                .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
                .foregroundStyle(ArcaTheme.ink)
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
        case .draft: return ArcaTheme.ember
        case .failed, .cancelled, .interrupted: return ArcaTheme.o1
        default: return isLast ? ArcaTheme.ink : ArcaTheme.faint
        }
    }

    var body: some View {
        HStack(alignment: .top, spacing: 16) {
            VStack(spacing: 0) {
                StateDot(color: color, live: isLast && live)
                    .frame(height: 20)
                if !isLast {
                    Rectangle().fill(ArcaTheme.line).frame(width: 1).frame(maxHeight: .infinity)
                }
            }
            HStack(alignment: .firstTextBaseline) {
                Text(step.text)
                    .arcaTypography(size: 16, lineHeight: 20)
                    .foregroundStyle(isLast ? ArcaTheme.ink : ArcaTheme.dim)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 8)
                Text(step.at, format: .dateTime.hour().minute())
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.faint)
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

/// The pet line at the top of the Mac chat window: the living pet and its
/// name. The phone chat uses the floating header identity instead.
struct ChatPetHeader: View {
    var thinking: Bool
    var listening: Bool = false
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "needsUser" }) private var waiting: [TodoTask]
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "running" || $0.stateRaw == "tossed" }) private var active: [TodoTask]
    @State private var celebrating = false

    private var engine: TaskEngine { TaskEngine.shared }

    /// Only chat tasks — a to-do from elsewhere shouldn't make the pet stare.
    private var waitingOnChat: Bool { waiting.contains { $0.sourceRaw.hasPrefix("chat") } }

    private var working: Bool { engine.runningCount > 0 || !active.isEmpty }

    private var mood: PetMood {
        if listening { return .listening }
        if celebrating { return .done }
        if working { return .working }
        if waitingOnChat { return .needsYou }
        return thinking ? .thinking : .idle
    }

    var body: some View {
        HStack(spacing: 8) {
            ArcaPet(size: 32, mood: mood, onTap: {})
            Text(HatchedCompanion.load()?.name ?? "ARCA")
                .arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                .foregroundStyle(ArcaTheme.ink)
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

/// The chat composer in the Crafted shape: a 392x52 glass capsule — plus,
/// the field, mic, and one 36 pt primary button. The primary button sends
/// when there is a draft and starts a voice turn when there is not.
struct ChatComposer: View {
    @Binding var text: String
    var listening = false
    var focus: FocusState<Bool>.Binding
    /// Static snapshots only (ImageRenderer can't draw a TextField).
    var snapshot = false
    var onMic: () -> Void = {}
    var onSend: () -> Void = {}
    /// Picking an image starts an image conversation (the plus button).
    var onImage: ((Data) -> Void)? = nil
    #if os(iOS)
    @State private var photoItem: PhotosPickerItem?
    #endif

    var body: some View {
        ArcaComposerShell {
            plus
            field
            Button(action: onMic) {
                Image(systemName: listening ? "waveform" : "mic")
                    .font(.system(size: 17, weight: .medium))
                    .foregroundStyle(listening ? ArcaTheme.o1 : ArcaTheme.ink)
                    .symbolEffect(.pulse, isActive: listening)
                    .frame(width: 22, height: 22)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L("말하기", "Talk"))
            ArcaPrimaryRoundButton(
                symbol: text.isEmpty ? "waveform" : "arrow.up",
                label: text.isEmpty ? L("아카에게 말하기", "Talk to ARCA") : L("보내기", "Send"),
                action: onSend)
        }
    }

    @ViewBuilder private var plus: some View {
        #if os(iOS)
        if snapshot {
            Image(systemName: "plus").font(.system(size: 18, weight: .medium))
                .foregroundStyle(ArcaTheme.ink).frame(width: 24, height: 24)
        } else {
            PhotosPicker(selection: $photoItem, matching: .images) {
                Image(systemName: "plus").font(.system(size: 18, weight: .medium))
                    .foregroundStyle(ArcaTheme.ink).frame(width: 24, height: 24)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L("사진 보내기", "Send a photo"))
            .onChange(of: photoItem) { _, item in
                guard let item else { return }
                photoItem = nil
                Task {
                    guard let data = try? await item.loadTransferable(type: Data.self),
                          let ui = UIImage(data: data),
                          let jpeg = ui.jpegData(compressionQuality: 0.85) else { return }
                    onImage?(jpeg)
                }
            }
        }
        #else
        Image(systemName: "plus").font(.system(size: 18, weight: .medium))
            .foregroundStyle(ArcaTheme.ink).frame(width: 24, height: 24)
        #endif
    }

    @ViewBuilder private var field: some View {
        if snapshot {
            Text(L("아카에게 말하기", "Talk to ARCA"))
                .arcaTypography(size: 16, lineHeight: 20)
                .foregroundStyle(ArcaTheme.placeholder)
                .frame(maxWidth: .infinity, alignment: .leading)
        } else {
            TextField("", text: $text,
                      prompt: Text(L("아카에게 말하기", "Talk to ARCA")).foregroundStyle(ArcaTheme.placeholder),
                      axis: .vertical)
                .textFieldStyle(.plain)
                .arcaTypography(size: 16, lineHeight: 20)
                .foregroundStyle(ArcaTheme.ink)
                .lineLimit(1...4)
                .focused(focus)
                .onSubmit(onSend)
        }
    }
}

/// Warm black, a burnt-orange glow low on the screen — the Mac chat window's
/// room. The phone chat uses the neutral adaptive background.
struct ArcaChatBackdrop: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var drift = false

    static let warmBlack = Color(red: 0.055, green: 0.043, blue: 0.035)

    var body: some View {
        ZStack {
            Self.warmBlack
            RadialGradient(colors: [ArcaTheme.ember.opacity(0.16), .clear],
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

/// The three starter prompts in the chat's empty state.
enum ChatStarters {
    static let prompts = [
        L("오늘 뭐 했는지 정리해줘", "Sum up what I did today"),
        L("이번 주 할 일 중 급한 것부터 알려줘", "What's most urgent this week?"),
        L("최근 회의에서 결정된 것들 알려줘", "What was decided in recent meetings?"),
    ]
}

/// The pet in the chat's empty state: a warm glow, a ground shadow, and the
/// living pet — tap it to talk.
struct ChatEmptyPet: View {
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ZStack {
            Ellipse()
                .fill(RadialGradient(colors: scheme == .light
                    ? [Color(hex: 0xFFDDC2), Color(hex: 0xFFF6EE).opacity(0), .clear]
                    : [ArcaTheme.ember.opacity(0.22), Color.clear],
                    center: .center, startRadius: 0, endRadius: 90))
                .frame(width: 180, height: 180)
            ArcaPetFrame(size: 176, t: 0, mood: .idle, pose: PetPose(), showsShadow: false)
            Ellipse()
                .fill(RadialGradient(colors: [.black.opacity(scheme == .light ? 0.14 : 0.4), .clear],
                                     center: .center, startRadius: 0, endRadius: 54))
                .frame(width: 108, height: 13)
                .offset(y: 84)
        }
        .frame(width: 240, height: 196)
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
