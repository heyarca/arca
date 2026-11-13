import SwiftUI
#if os(iOS)
import PhotosUI
import ImageIO
#endif
import SwiftData
import ArcaVoiceKit

/// A task ARCA took on from the chat, drawn as the action card: caption row
/// (glyph + title) and one inset pill that carries the state and the action.
/// Tap the card for the step log.
struct ChatTaskCard: View {
    let taskID: UUID
    @Query private var tasks: [TodoTask]
    @Query private var steps: [TaskStep]
    let onOpen: (ChatTaskDestination) -> Void

    init(taskID: UUID, onOpen: @escaping (ChatTaskDestination) -> Void) {
        self.taskID = taskID
        self.onOpen = onOpen
        _tasks = Query(filter: #Predicate<TodoTask> { $0.uid == taskID })
        _steps = Query(filter: #Predicate<TaskStep> { $0.taskUID == taskID }, sort: \TaskStep.at)
    }

    var body: some View {
        Group {
            if let task = tasks.first {
                let chip = TaskChip(task: task, steps: steps)
                #if os(iOS)
                if task.state == .needsUser {
                    card(task, chip)
                        .contentShape(RoundedRectangle(cornerRadius: 26))
                        .onTapGesture { onOpen(.detail) }
                        .accessibilityRepresentation {
                            Button(L("작업 상세 보기: \(task.title)", "View task details: \(task.title)")) { onOpen(.detail) }
                            Button(L("초안 검토: \(task.title)", "Review draft: \(task.title)")) { onOpen(.review) }
                        }
                } else {
                    Button { onOpen(.detail) } label: { card(task, chip) }
                        .buttonStyle(.arcaPress)
                        .accessibilityLabel(L("작업 상세 보기: \(task.title)", "View task details: \(task.title)"))
                }
                #else
                Button { onOpen(.detail) } label: { card(task, chip) }
                    .buttonStyle(.arcaPress)
                #endif
            }
        }
        #if DEBUG && targetEnvironment(simulator)
        .onAppear {
            if ProcessInfo.processInfo.arguments.contains("-arcaChatOpenReview") {
                onOpen(.review)
            } else if ProcessInfo.processInfo.arguments.contains("-arcaChatOpenDetail") {
                onOpen(.detail)
            }
        }
        #endif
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
        case .needsUser:
            #if os(iOS)
            Button { onOpen(.review) } label: {
                pillRuns(ChatDraftLabels.status, ChatDraftLabels.review)
                    .frame(maxWidth: .infinity, minHeight: 50)
                    .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L("초안 검토: \(task.title)", "Review draft: \(task.title)"))
            #else
            pillRuns(ChatDraftLabels.status, ChatDraftLabels.review)
            #endif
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

enum ChatDraftLabels {
    static var status: String { L("초안", "Draft") }
    static var review: String { L("검토하기", "Review") }
    static var reviewEmail: String { L("메일 검토", "Review email") }
}

enum ChatTaskDestination: String {
    case detail, review
}

enum ChatCardDestination: Identifiable {
    case task(UUID, ChatTaskDestination)
    #if os(iOS)
    case recording(String)
    #endif

    var id: String {
        switch self {
        case .task(let id, let route): return "task-\(id)-\(route.rawValue)"
        #if os(iOS)
        case .recording(let directory): return "recording-\(directory)"
        #endif
        }
    }
}

struct ChatTaskDestinationView: View {
    let taskID: UUID
    let route: ChatTaskDestination
    @Query private var tasks: [TodoTask]
    @Environment(\.dismiss) private var dismiss
    @Environment(\.modelContext) private var context

    init(taskID: UUID, route: ChatTaskDestination) {
        self.taskID = taskID
        self.route = route
        _tasks = Query(filter: #Predicate<TodoTask> { $0.uid == taskID })
    }

    var body: some View {
        Group {
            if let task = tasks.first {
                #if os(iOS)
                if route == .review {
                    NavigationStack {
                        ActionsReviewScreen(subject: .task(task)) { _ in dismiss() }
                    }
                } else {
                    TaskDetailView(taskID: taskID)
                }
                #else
                TaskDetailView(taskID: taskID)
                #endif
            } else {
                ChatUnavailableView()
            }
        }
        #if DEBUG && targetEnvironment(simulator)
        .task {
            if ProcessInfo.processInfo.arguments.contains("-arcaChatDeleteTask"), let task = tasks.first {
                context.delete(task)
                try? context.save()
            }
        }
        #endif
    }
}

struct ChatUnavailableView: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 16) {
            Text(L("더 이상 사용할 수 없는 항목이에요.", "This item is no longer available."))
                .arcaTypography(size: 15, lineHeight: 20)
                .foregroundStyle(ArcaTheme.mute)
            Button(L("닫기", "Close")) { dismiss() }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(ArcaBackground())
    }
}

extension TaskChip {
    /// The action run for states whose only move is opening the detail.
    var pillAction: String? {
        switch task.state {
        case .needsUser: return L("검토하기", "Review")
        case .done: return L("결과 보기", "See result")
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
                .arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                .frame(maxWidth: .infinity).padding(.vertical, 15)
                .background(ArcaTheme.ink, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
                .foregroundStyle(ArcaTheme.bg)
        }
        .buttonStyle(.arcaPress)
    }

    private func secondary(_ title: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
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

/// The chat composer in the Crafted shape: a 392x52 glass capsule with
/// the field, mic, and one 36 pt primary button. The primary button sends
/// when there is a draft and starts a voice turn when there is not.
struct ChatComposer: View {
    #if os(iOS)
    @State private var selectedPhoto: PhotosPickerItem?
    @State private var photoLoadFailed = false
    #endif
    @Binding var text: String
    var listening = false
    var focus: FocusState<Bool>.Binding
    /// Static snapshots only (ImageRenderer can't draw a TextField).
    var snapshot = false
    var attachment: Data? = nil
    var onMic: () -> Void = {}
    var onSend: () -> Void = {}
    var onImage: (Data) -> Void = { _ in }
    var onRemoveImage: () -> Void = {}
    var body: some View {
        ArcaComposerShell {
            #if os(iOS)
            PhotosPicker(selection: $selectedPhoto, matching: .images) {
                Image(systemName: "plus")
                    .font(.system(size: 20, weight: .regular))
                    .foregroundStyle(ArcaTheme.ink)
                    .frame(width: 22, height: 22)
                    .padding(11)
                    .contentShape(Rectangle())
                    .padding(-11)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L("사진 첨부", "Attach photo"))
            #endif
            VStack(alignment: .leading, spacing: 8) {
                #if os(iOS)
                if let attachment, let image = UIImage(data: attachment) {
                    HStack(alignment: .top, spacing: 4) {
                        Image(uiImage: image).resizable().scaledToFill()
                            .frame(width: 64, height: 64)
                            .clipShape(RoundedRectangle(cornerRadius: 12))
                            .accessibilityLabel(L("첨부한 사진", "Attached photo"))
                        Button(action: onRemoveImage) {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 20))
                                .foregroundStyle(ArcaTheme.dim)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(L("첨부한 사진 삭제", "Remove attached photo"))
                        Spacer(minLength: 0)
                    }
                }
                #endif
                field
            }
            Button(action: onMic) {
                Image(systemName: listening ? "waveform" : "mic")
                    .font(.system(size: 17, weight: .medium))
                    .foregroundStyle(listening ? ArcaTheme.o1 : ArcaTheme.ink)
                    .symbolEffect(.pulse, isActive: listening)
                    .frame(width: 22, height: 22)
                    .padding(11)
                    .contentShape(Rectangle())
                    .padding(-11)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L("말하기", "Talk"))
            ArcaPrimaryRoundButton(
                symbol: text.isEmpty && attachment == nil && !listening ? "waveform" : "arrow.up",
                label: text.isEmpty && attachment == nil && !listening ? L("아카에게 말하기", "Talk to ARCA") : L("보내기", "Send"),
                action: listening ? onMic : onSend)
        }
        #if os(iOS)
        .task(id: selectedPhoto) {
            guard let photo = selectedPhoto else { return }
            do {
                guard let data = try await photo.loadTransferable(type: Data.self),
                      let jpeg = ChatPhotoAttachment.jpeg(from: data) else {
                    photoLoadFailed = true
                    return
                }
                try Task.checkCancellation()
                onImage(jpeg)
            } catch is CancellationError {
                return
            } catch {
                photoLoadFailed = true
            }
            selectedPhoto = nil
        }
        .alert(L("사진을 열 수 없어요", "Couldn't open photo"), isPresented: $photoLoadFailed) {
            Button(L("확인", "OK"), role: .cancel) { selectedPhoto = nil }
        } message: {
            Text(L("다른 사진을 선택해 주세요.", "Choose another photo."))
        }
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
                .lineLimit(1...5)
                .focused(focus)
                .onSubmit(onSend)
        }
    }
}

#if os(iOS)
enum ChatPhotoAttachment {
    /// Decode directly to bounded pixels, independent of the device's screen scale.
    static func jpeg(from data: Data) -> Data? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let image = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: 1600,
              ] as CFDictionary) else { return nil }
        return UIImage(cgImage: image).jpegData(compressionQuality: 0.7)
    }
}
#endif

enum ChatTimestamp {
    static func label(_ date: Date) -> String {
        let calendar = Calendar.current
        let locale = ArcaLanguageResolver.formatterLocale
        let time = date.formatted(.dateTime.hour().minute().locale(locale))
        if calendar.isDateInToday(date) { return L("오늘", "Today") + " " + time }
        if calendar.isDateInYesterday(date) { return L("어제", "Yesterday") + " " + time }
        if calendar.component(.year, from: date) != calendar.component(.year, from: Date()) {
            return date.formatted(.dateTime.year().month().day().hour().minute().locale(locale))
        }
        return date.formatted(.dateTime.month().day().hour().minute().locale(locale))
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
    static var prompts: [String] { [
        L("오늘 뭐 했는지 정리해줘", "Sum up what I did today"),
        L("이번 주 할 일 중 급한 것부터 알려줘", "What's most urgent this week?"),
        recentMeetings,
    ] }

    private static var recentMeetings: String {
        #if os(iOS)
        L("최근 회의에서 결정된 것들 알려줘", "What did we decide in recent meetings?")
        #else
        L("최근 회의에서 결정된 것들 알려줘", "What was decided in recent meetings?")
        #endif
    }
}

/// The pet in the chat's empty state: warm light behind a living pet.
struct ChatEmptyPet: View {
    var onTap: (() -> Void)? = nil

    var body: some View {
        ZStack {
            Ellipse()
                .fill(Color(hex: 0xFF8A3D).opacity(0.22))
                .frame(width: 180, height: 180)
                .blur(radius: 44)
                .allowsHitTesting(false)
            ArcaPet(size: 176, mood: .idle, onTap: onTap)
        }
        .frame(width: 240, height: 196)
    }
}

/// Prompt chips hug short text and wrap at larger accessibility sizes.
struct ChatStarterChip: View {
    let prompt: String

    var body: some View {
        Text(prompt)
            .arcaTypography(size: 16, lineHeight: 20, tracking: -0.16)
            .foregroundStyle(ArcaTheme.ink)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 14)
            .padding(.vertical, 11)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
    }
}

/// One masked material layer keeps scrolling content out of the status bar.
struct ChatHeaderFade: View {
    private var mask: LinearGradient {
        LinearGradient(stops: [
            .init(color: .white.opacity(0.98), location: 0),
            .init(color: .white.opacity(0.95), location: 0.45),
            .init(color: .white.opacity(0.82), location: 0.70),
            .init(color: .white.opacity(0.40), location: 0.88),
            .init(color: .clear, location: 1),
        ], startPoint: .top, endPoint: .bottom)
    }

    var body: some View {
        ZStack {
            Rectangle().fill(.ultraThinMaterial).mask(mask)
            ArcaTheme.bg.mask(mask)
        }
        .allowsHitTesting(false)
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

#if os(iOS) || os(macOS)
/// Owns task observation and animation so neither can invalidate the message list.
struct ChatHeaderPetAvatar: View {
    var thinking: Bool
    var listening: Bool

    var body: some View {
        #if DEBUG && targetEnvironment(simulator)
        if let fixture = ChatHeaderPetFixture.launchMood {
            ChatHeaderPetFrame(mood: fixture, snapshot: true)
        } else {
            liveAvatar
        }
        #else
        liveAvatar
        #endif
    }

    private var liveAvatar: some View {
        ChatHeaderLivePet(thinking: thinking, listening: listening)
    }
}

private struct ChatHeaderLivePet: View {
    let thinking: Bool
    let listening: Bool
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "needsUser" }) private var waiting: [TodoTask]
    @Query(filter: #Predicate<TodoTask> { $0.stateRaw == "running" || $0.stateRaw == "tossed" }) private var active: [TodoTask]
    @State private var celebrationAt: Date?

    private var engine: TaskEngine { TaskEngine.shared }

    private var mood: PetMood {
        if listening { return .listening }
        if celebrationAt != nil { return .done }
        if engine.runningCount > 0 || !active.isEmpty { return .working }
        if waiting.contains(where: { $0.sourceRaw.hasPrefix("chat") }) { return .needsYou }
        return thinking ? .thinking : .idle
    }

    var body: some View {
        ChatHeaderPetFrame(mood: mood)
            .onChange(of: engine.lastFinishedAt) { _, _ in
                celebrationAt = .now
            }
            .task(id: celebrationAt) {
                guard celebrationAt != nil else { return }
                do {
                    try await Task.sleep(for: .seconds(2.4))
                    celebrationAt = nil
                } catch {
                    // A newer completion or disappearance cancels this celebration.
                }
            }
    }
}

private struct ChatHeaderPetFrame: View {
    let mood: PetMood
    var snapshot = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @State private var moodAt = Date.now

    var body: some View {
        Group {
            if snapshot || reduceMotion {
                frame(t: snapshot ? 0.3 : 0, moodAge: snapshot ? 0.3 : .infinity, still: reduceMotion)
            } else {
                TimelineView(.animation(minimumInterval: 1 / 30, paused: scenePhase != .active)) { timeline in
                    frame(t: timeline.date.timeIntervalSinceReferenceDate,
                          moodAge: timeline.date.timeIntervalSince(moodAt))
                }
            }
        }
        .onChange(of: mood) { _, _ in moodAt = .now }
    }

    private func frame(t: Double, moodAge: Double, still: Bool = false) -> some View {
        var pose = PetLife.pose(t: t, mood: mood, moodAge: moodAge)
        if still {
            pose.lid = 0
            pose.height = 0
            pose.squash = 0
            pose.breath = 0
        }
        return ArcaPetAvatar(size: 58, mood: mood, t: t, pose: pose)
    }
}

#if DEBUG && targetEnvironment(simulator)
/// Fixed header-only scenes; never starts voice capture, chat, or a task.
private enum ChatHeaderPetFixture {
    static var launchMood: PetMood? {
        let args = ProcessInfo.processInfo.arguments
        guard let index = args.firstIndex(of: "-arcaChatPetState"), args.indices.contains(index + 1) else { return nil }
        switch args[index + 1] {
        case "idle": return .idle
        case "listening": return .listening
        case "thinking": return .thinking
        case "working": return .working
        case "done": return .done
        case "needsYou": return .needsYou
        default: return nil
        }
    }
}
#endif
#endif
