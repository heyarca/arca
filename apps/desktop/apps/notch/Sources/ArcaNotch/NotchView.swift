import SwiftUI
import NotchCore

let ember = Color(red: 1, green: 0.376, blue: 0)
/// Text and glyphs on an ember fill: white is only 3:1 there.
let onEmber = Color(red: 0.063, green: 0.067, blue: 0.075)

/// Ember as small text: darker on the light surface, where the key color is only 3:1.
struct EmberTextKey: EnvironmentKey {
    static let defaultValue = ember
}
extension EnvironmentValues {
    var emberText: Color {
        get { self[EmberTextKey.self] }
        set { self[EmberTextKey.self] = newValue }
    }
}

/// Flat top that merges with the notch (or the top edge), rounded bottom corners.
private struct NotchShape: Shape {
    var radius: CGFloat
    var animatableData: CGFloat {
        get { radius }
        set { radius = newValue }
    }
    func path(in rect: CGRect) -> Path {
        let r = min(radius, rect.height / 2, rect.width / 2)
        var path = Path()
        path.move(to: CGPoint(x: rect.minX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.minY))
        path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY - r))
        path.addQuadCurve(to: CGPoint(x: rect.maxX - r, y: rect.maxY), control: CGPoint(x: rect.maxX, y: rect.maxY))
        path.addLine(to: CGPoint(x: rect.minX + r, y: rect.maxY))
        path.addQuadCurve(to: CGPoint(x: rect.minX, y: rect.maxY - r), control: CGPoint(x: rect.minX, y: rect.maxY))
        path.closeSubpath()
        return path
    }
}

struct OfferHeight: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
}

private struct PanelHeight: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
}

struct NotchView: View {
    @ObservedObject var model: NotchModel
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// On a notched display the surface is the notch's own black; elsewhere it follows light/dark.
    private var surface: Color { model.geometry.hasNotch || scheme == .dark ? .black : Color(white: 0.985) }
    private var ink: Color { model.geometry.hasNotch || scheme == .dark ? Color(white: 0.93) : Color(white: 0.1) }
    private var dim: Color { ink.opacity(0.55) }
    private var emberText: Color {
        model.geometry.hasNotch || scheme == .dark ? ember : Color(red: 0.722, green: 0.251, blue: 0.047)
    }

    var body: some View {
        let size = model.shapeSize
        VStack(spacing: 0) {
            ZStack(alignment: .top) {
                NotchShape(radius: model.expanded || model.dropping ? 20 : model.geometry.hasNotch ? 10 : 13)
                    .fill(surface)
                    .shadow(color: .black.opacity(model.geometry.hasNotch ? 0 : 0.18), radius: 6, y: 2)
                VStack(spacing: 0) {
                    band
                    switch model.surface {
                    case .drop:
                        dropWell.transition(.opacity)
                    case .prompt:
                        if let app = model.meetingPrompt {
                            meetingPrompt(app).transition(.opacity.animation(.easeOut(duration: 0.18).delay(reduceMotion ? 0 : 0.06)))
                        }
                    case .hold, .offer:
                        OfferView(model: model, ink: ink, dim: dim)
                            .transition(.opacity.animation(.easeOut(duration: 0.18).delay(reduceMotion ? 0 : 0.06)))
                    case .panel:
                        panel
                            .background(GeometryReader { Color.clear.preference(key: PanelHeight.self, value: $0.size.height) })
                            .transition(.opacity.animation(.easeOut(duration: 0.18).delay(reduceMotion ? 0 : 0.06)))
                    case .band:
                        EmptyView()
                    }
                }
            }
            .frame(width: size.width, height: size.height, alignment: .top)
            .clipped()
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .environment(\.emberText, emberText)
        .onPreferenceChange(PanelHeight.self) { height in
            if height > 0, abs(height - model.panelHeight) > 0.5 { model.panelHeight = height }
        }
        .onPreferenceChange(OfferHeight.self) { height in
            if height > 0, abs(height - model.offerHeight) > 0.5 { model.offerHeight = height }
        }
        .animation(reduceMotion ? .easeOut(duration: 0.12) : .spring(duration: 0.34, bounce: 0.22), value: size)
        .animation(reduceMotion ? .easeOut(duration: 0.12) : .spring(duration: 0.34, bounce: 0.22), value: model.expanded)
    }

    // MARK: Band: the character left of the notch, live details right of it.

    private var band: some View {
        HStack(spacing: 0) {
            Button { model.send(.toggleWindow) } label: {
                PetView(art: model.art, size: model.bandHeight - 6, mood: model.dropping ? .celebrate : model.snap.mood == .celebrate ? .idle : model.snap.mood,
                        look: model.look, pulse: model.pulse)
            }
            .buttonStyle(PressStyle())
            .accessibilityLabel(model.copy.toggleWindow)
            .padding(.trailing, model.geometry.hasNotch ? 6 : 0)
            .frame(width: model.leftFlank, alignment: model.geometry.hasNotch ? .trailing : .center)
            Color.clear.frame(width: model.geometry.notchWidth)
            Color.clear.frame(width: model.rightFlank)
                .overlay(alignment: model.geometry.hasNotch ? .leading : .center) { badge }
        }
        .frame(width: model.bandWidth, height: model.bandHeight)
    }

    @ViewBuilder private var badge: some View {
        let snap = model.snap
        if let capture = model.capture {
            HStack(spacing: 5) {
                Image(systemName: capture.waiting ? "pause.fill" : "mic.fill")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(ember)
                if model.snapshotting {
                    Image(systemName: "camera.fill")
                        .font(.system(size: 9, weight: .bold))
                        .foregroundStyle(ember)
                        .accessibilityLabel(model.copy.snapshotting)
                }
                Group {
                    if capture.starting {
                        WorkingDots(color: ink)
                    } else if let start = model.recordingStart {
                        Text(timerInterval: start...Date.distantFuture, countsDown: false)
                    } else {
                        Text(Duration.seconds(capture.elapsedMs / 1000), format: .time(pattern: .minuteSecond))
                    }
                }
                .font(.system(size: 12, weight: .medium).monospacedDigit())
                .foregroundStyle(ink)
            }
            .padding(.leading, model.geometry.hasNotch ? 6 : 0)
            .accessibilityElement(children: .combine)
            .accessibilityLabel(capture.starting ? model.copy.recordStarting : model.copy.recording)
        } else if snap.needs > 0 {
            Text("\(snap.needs)")
                .font(.system(size: 11, weight: .bold).monospacedDigit())
                .foregroundStyle(onEmber)
                .frame(minWidth: 17, minHeight: 17)
                .background(ember, in: Capsule())
                .padding(.leading, model.geometry.hasNotch ? 6 : 0)
                .accessibilityLabel(model.copy.needs(snap.needs))
        } else if snap.notesReady != nil {
            Image(systemName: "envelope.fill")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(ember)
                .padding(.leading, model.geometry.hasNotch ? 8 : 0)
                .accessibilityLabel(model.copy.approveToSend)
        } else if snap.notesWorking != nil {
            // Quiet: the meeting ended and its notes are being written.
            ZStack { WorkingDots(color: ink) }
                .padding(.leading, model.geometry.hasNotch ? 8 : 0)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(model.copy.notesWorking)
        } else if snap.busy > 0 {
            WorkingDots(color: ink).padding(.leading, model.geometry.hasNotch ? 8 : 0)
        } else if snap.done > 0 {
            Image(systemName: "checkmark")
                .font(.system(size: 10, weight: .bold))
                .foregroundStyle(ink.opacity(0.8))
                .padding(.leading, model.geometry.hasNotch ? 8 : 0)
                .accessibilityLabel(model.copy.status(.completed))
        }
    }

    // MARK: Open panel: Record and Talk, the main chat, workers, to-dos.

    private var panel: some View {
        let copy = model.copy
        let snap = model.snap
        return VStack(alignment: .leading, spacing: 12) {
            actions
            section(copy.mainChat) { mainChat }
            if !snap.runs.isEmpty {
                section(copy.workers) {
                    ForEach(snap.runs, id: \.id) { run in
                        Row(title: run.title?.isEmpty == false ? run.title! : copy.newChat,
                            detail: copy.status(run.status), dot: dotColor(run.status), ink: ink, dim: dim) {
                            model.send(.openThread(run.id))
                        }
                    }
                }
            }
            if !model.todos.isEmpty || snap.notesReady != nil || snap.notesWorking != nil {
                section(copy.todos) {
                    if let work = snap.notesWorking {
                        Row(title: copy.notesWorking, detail: copy.workingPhase(work.phase), dot: ink.opacity(0.7), ink: ink, dim: dim) {
                            model.send(.openMeeting(work.id))
                        }
                    }
                    if let notes = snap.notesReady {
                        Row(title: notes.title?.isEmpty == false ? notes.title! : copy.untitledMeeting,
                            detail: snap.canSendNotes ? copy.approveToSend : copy.notesReady, dot: ember, accent: true, ink: ink, dim: dim) {
                            model.send(.openMeeting(notes.id))
                        }
                    }
                    ForEach(model.todos, id: \.key) { item in
                        TodoRow(item: item, checked: model.checking.contains(item.key), copy: copy, ink: ink, dim: dim) {
                            model.poller?.toggleCheck(item)
                        } open: {
                            model.send(item.threadId.map { .openThread($0) } ?? .openActions)
                        }
                    }
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.top, 8)
        .padding(.bottom, 14)
        .frame(width: model.openWidth, alignment: .leading)
        .fixedSize(horizontal: false, vertical: true)
    }

    private var actions: some View {
        let copy = model.copy
        let capture = model.capture
        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Pill(ink: ink, active: capture != nil, label: capture.map { $0.starting ? copy.cancelRecording : copy.stopRecording } ?? copy.record) {
                    model.toggleRecording()
                } content: {
                    if capture?.starting == true {
                        Circle().fill(ember).frame(width: 7, height: 7)
                        Text(copy.recordStarting).font(.system(size: 12, weight: .semibold))
                        Image(systemName: "xmark").font(.system(size: 9, weight: .bold))
                    } else if let capture {
                        Circle().fill(ember).frame(width: 7, height: 7)
                        Group {
                            if let start = model.recordingStart {
                                Text(timerInterval: start...Date.distantFuture, countsDown: false)
                            } else {
                                Text(Duration.seconds(capture.elapsedMs / 1000), format: .time(pattern: .minuteSecond))
                            }
                        }
                        .font(.system(size: 12, weight: .semibold).monospacedDigit())
                        Image(systemName: "stop.fill").font(.system(size: 9, weight: .bold))
                    } else {
                        Image(systemName: "mic.fill").font(.system(size: 11, weight: .semibold))
                        Text(copy.record).font(.system(size: 12, weight: .semibold))
                    }
                }
                if capture?.starting == false {
                    Pill(ink: ink, active: false, label: copy.snapshot) {
                        model.meeting?.snapshotNow()
                    } content: {
                        Image(systemName: model.snapshotFlash == true ? "checkmark" : "camera").font(.system(size: 11, weight: .semibold))
                    }
                    .help(copy.snapshot + " (⌃⌥S)")
                }
                Pill(ink: ink, active: model.talking, label: copy.talk) {
                    model.send(model.talking ? .stopTalk : .startTalk)
                } content: {
                    Image(systemName: "waveform").font(.system(size: 11, weight: .semibold))
                    Text(copy.talk).font(.system(size: 12, weight: .semibold))
                }
                Spacer(minLength: 0)
            }
            // What the recording is missing; say so while the meeting runs.
            ForEach(capture?.hints ?? [], id: \.self) { hint in
                VStack(alignment: .leading, spacing: 3) {
                    Label(copy.hint(hint).what, systemImage: hint == .microphoneSilent ? "mic.slash.fill" : "mic.fill")
                        .font(.system(size: 11, weight: .medium)).foregroundStyle(ember)
                    Text(copy.hint(hint).help)
                        .font(.system(size: 11, weight: .medium)).foregroundStyle(dim)
                }
                .padding(.leading, 4)
                .accessibilityElement(children: .combine)
            }
            if let failure = model.recordFailure {
                Text(copy.recordFailed(failure)).font(.system(size: 11, weight: .medium)).foregroundStyle(ember)
                    .fixedSize(horizontal: false, vertical: true).padding(.leading, 4)
            }
            if capture != nil, model.snapshotting {
                Label(copy.snapshotting, systemImage: "camera.fill")
                    .font(.system(size: 11, weight: .medium)).foregroundStyle(dim).padding(.leading, 4)
            }
            if let flash = model.snapshotFlash {
                Text(flash ? copy.snapshotSaved : copy.snapshotFailed).font(.system(size: 11, weight: .medium))
                    .foregroundStyle(flash ? dim : emberText).padding(.leading, 4)
            }
            if capture != nil, model.snapshotNeedsPermission {
                VStack(alignment: .leading, spacing: 6) {
                    Text(copy.snapshotAsk).font(.system(size: 11, weight: .medium)).foregroundStyle(ink)
                        .fixedSize(horizontal: false, vertical: true)
                    HStack(spacing: 8) {
                        Pill(ink: ink, active: true, label: copy.snapshotAllow) { model.meeting?.allowSnapshots() } content: {
                            Text(copy.snapshotAllow).font(.system(size: 12, weight: .semibold))
                        }
                        Pill(ink: ink, active: false, label: copy.snapshotNo) { model.snapshotDeclined = true } content: {
                            Text(copy.snapshotNo).font(.system(size: 12, weight: .semibold))
                        }
                    }
                }
                .padding(.leading, 4)
                .padding(.top, 2)
            }
        }
    }

    @ViewBuilder private var mainChat: some View {
        let copy = model.copy
        if let main = model.snap.main {
            let line = main.lastLine?.isEmpty == false ? main.lastLine! : main.title?.isEmpty == false ? main.title! : copy.mainChat
            Row(title: line, detail: main.status.map(copy.status) ?? "", dot: main.status.map(dotColor), ink: ink, dim: dim) {
                model.send(.openThread(main.id))
            }
            MessageField(model: model, ink: ink, dim: dim)
        } else {
            Row(title: copy.noMain, detail: "", dot: nil, ink: dim, dim: dim) { model.send(.toggleWindow) }
        }
    }

    private func section<Content: View>(_ title: String, @ViewBuilder _ rows: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(dim)
                .padding(.horizontal, 8)
                .padding(.bottom, 2)
            rows()
        }
    }

    private func dotColor(_ status: ThreadStatus) -> Color {
        switch status {
        case .approval, .input, .plan, .completed: return ember
        case .failed: return Color(red: 0.94, green: 0.33, blue: 0.31)
        case .working, .connecting: return ink.opacity(0.7)
        }
    }

    /// "회의 중인 것 같아요. Arca가 들을까요?" under the band, with the two answers.
    private func meetingPrompt(_ app: String) -> some View {
        let copy = model.copy
        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                Image(systemName: "video.fill").font(.system(size: 11, weight: .semibold)).foregroundStyle(ember)
                Text(copy.meetingAsk).font(.system(size: 13, weight: .semibold)).foregroundStyle(ink).lineLimit(2)
                Spacer(minLength: 0)
                Text(app).font(.system(size: 11, weight: .medium)).foregroundStyle(dim).lineLimit(1)
            }
            HStack(spacing: 8) {
                Button { model.meeting?.answer(listen: true) } label: {
                    Text(copy.meetingListen).font(.system(size: 12, weight: .semibold)).foregroundStyle(onEmber)
                        .padding(.horizontal, 14).frame(height: 28).background(Capsule().fill(ember))
                }
                .buttonStyle(PressStyle())
                .keyboardShortcut(.defaultAction)
                Pill(ink: ink, active: false, label: copy.meetingSkip) { model.meeting?.answer(listen: false) } content: {
                    Text(copy.meetingSkip).font(.system(size: 12, weight: .semibold))
                }
                Spacer(minLength: 0)
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 8)
        .padding(.bottom, 14)
        .frame(width: model.shapeSize.width, alignment: .leading)
        .accessibilityElement(children: .contain)
    }

    private var dropWell: some View {
        RoundedRectangle(cornerRadius: 12)
            .strokeBorder(style: StrokeStyle(lineWidth: 1.5, dash: [5, 4]))
            .foregroundStyle(ink.opacity(0.45))
            .overlay(Text(model.copy.drop).font(.system(size: 12, weight: .medium)).foregroundStyle(dim))
            .padding(.horizontal, 12)
            .padding(.top, 6)
            .padding(.bottom, 10)
            .frame(height: 64)
    }
}

private struct Row: View {
    @Environment(\.emberText) private var emberText
    let title: String
    let detail: String
    let dot: Color?
    var accent = false
    let ink: Color
    let dim: Color
    let action: () -> Void
    @State private var hover = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Circle().fill(dot ?? .clear).frame(width: 6, height: 6)
                Text(title)
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(ink)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: 8)
                if !detail.isEmpty {
                    Text(detail)
                        .font(.system(size: 12, weight: accent ? .semibold : .regular))
                        .foregroundStyle(accent ? emberText : dim)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .frame(maxWidth: 170, alignment: .trailing)
                }
            }
            .padding(.horizontal, 8)
            .frame(height: 28)
            .background(RoundedRectangle(cornerRadius: 8).fill(ink.opacity(hover ? 0.09 : 0)))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
    }
}

/// A to-do: a check circle that marks it done, the rest of the row opens where it came from.
private struct TodoRow: View {
    @Environment(\.emberText) private var emberText
    let item: TodoItem
    let checked: Bool
    let copy: Copy
    let ink: Color
    let dim: Color
    let check: () -> Void
    let open: () -> Void
    @State private var hover = false

    var body: some View {
        HStack(spacing: 8) {
            Button(action: check) {
                Image(systemName: checked ? "checkmark.circle.fill" : "circle")
                    .font(.system(size: 13, weight: .regular))
                    .foregroundStyle(checked ? ember : dim)
                    .frame(width: 16, height: 28)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(checked ? copy.undo : copy.markDone)
            Button(action: open) {
                HStack(spacing: 8) {
                    Text(item.title)
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(checked ? dim : ink)
                        .strikethrough(checked, color: dim)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Spacer(minLength: 8)
                    if let due = item.overdue ? copy.overdue : item.dueDay.map(copy.due) {
                        Text(due)
                            .font(.system(size: 12, weight: item.overdue ? .semibold : .regular))
                            .foregroundStyle(item.overdue ? emberText : dim)
                            .lineLimit(1)
                    }
                }
                .frame(height: 28)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
        .padding(.leading, 3)
        .padding(.trailing, 8)
        .background(RoundedRectangle(cornerRadius: 8).fill(ink.opacity(hover ? 0.09 : 0)))
        .onHover { hover = $0 }
    }
}

/// One line to the main chat. Return sends; Escape folds the panel.
private struct MessageField: View {
    @Environment(\.emberText) private var emberText
    @ObservedObject var model: NotchModel
    let ink: Color
    let dim: Color
    @FocusState private var focused: Bool

    var body: some View {
        let ready = !model.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !model.sending
        HStack(spacing: 6) {
            TextField("", text: $model.draft, prompt: Text(model.copy.messagePlaceholder).foregroundStyle(dim))
                .textFieldStyle(.plain)
                .font(.system(size: 13))
                .foregroundStyle(ink)
                .focused($focused)
                .onSubmit { model.submit() }
                .onExitCommand { focused = false; model.typing = false; model.onEscape?() }
            if let sent = model.sent {
                Text(sent ? model.copy.sent : model.copy.sendFailed)
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(sent ? dim : emberText)
                    .transition(.opacity)
            }
            Button { model.submit() } label: {
                Image(systemName: "arrow.up")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(ready ? onEmber : dim)
                    .frame(width: 22, height: 22)
                    .background(Circle().fill(ready ? ember : ink.opacity(0.1)))
            }
            .buttonStyle(PressStyle())
            .disabled(!ready)
            .accessibilityLabel(model.copy.send)
        }
        .padding(.leading, 10)
        .padding(.trailing, 4)
        .frame(height: 30)
        .background(RoundedRectangle(cornerRadius: 9).fill(ink.opacity(0.07)))
        .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(ink.opacity(focused ? 0.22 : 0), lineWidth: 1))
        .padding(.horizontal, 2)
        .padding(.top, 4)
        .onChange(of: focused) { model.typing = focused }
        .onChange(of: model.typing) { if !model.typing { focused = false } }
    }
}

/// A small rounded button at the top of the panel.
struct Pill<Content: View>: View {
    let ink: Color
    let active: Bool
    let label: String
    let action: () -> Void
    @ViewBuilder let content: () -> Content
    @State private var hover = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) { content() }
                .foregroundStyle(ink)
                .padding(.horizontal, 11)
                .frame(height: 28)
                .background(Capsule().fill(ink.opacity(active ? 0.16 : hover ? 0.12 : 0.08)))
                .overlay(Capsule().strokeBorder(active ? ember.opacity(0.7) : .clear, lineWidth: 1))
                .contentShape(Capsule())
        }
        .buttonStyle(PressStyle())
        .onHover { hover = $0 }
        .accessibilityLabel(label)
    }
}

/// Three dots that step while a run works: two frames a second, not a display-rate animation.
struct WorkingDots: View {
    let color: Color
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        TimelineView(.periodic(from: .now, by: reduceMotion ? 3600 : 0.4)) { context in
            let step = reduceMotion ? -1 : Int(context.date.timeIntervalSinceReferenceDate / 0.4) % 3
            HStack(spacing: 3) {
                ForEach(0..<3, id: \.self) { i in
                    Circle().fill(color.opacity(i == step ? 1 : 0.4)).frame(width: 4, height: 4)
                }
            }
        }
        .accessibilityHidden(true)
    }
}

struct PressStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.9 : 1)
            .animation(.spring(duration: 0.2, bounce: 0.4), value: configuration.isPressed)
            .contentShape(Rectangle())
    }
}
