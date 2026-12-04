import SwiftUI
import NotchCore

private let ember = Color(red: 0.91, green: 0.34, blue: 0.16)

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

    var body: some View {
        let size = model.shapeSize
        VStack(spacing: 0) {
            ZStack(alignment: .top) {
                NotchShape(radius: model.expanded || model.dropping ? 20 : model.geometry.hasNotch ? 10 : 13)
                    .fill(surface)
                    .shadow(color: .black.opacity(model.geometry.hasNotch ? 0 : 0.18), radius: 6, y: 2)
                VStack(spacing: 0) {
                    band
                    if model.dropping {
                        dropWell.transition(.opacity)
                    } else if model.expanded {
                        panel
                            .background(GeometryReader { Color.clear.preference(key: PanelHeight.self, value: $0.size.height) })
                            .transition(.opacity.animation(.easeOut(duration: 0.18).delay(reduceMotion ? 0 : 0.06)))
                    }
                }
            }
            .frame(width: size.width, height: size.height, alignment: .top)
            .clipped()
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .onPreferenceChange(PanelHeight.self) { height in
            if height > 0, abs(height - model.panelHeight) > 0.5 { model.panelHeight = height }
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
            .frame(width: model.leftFlank, alignment: model.geometry.hasNotch ? .trailing : .center)
            Color.clear.frame(width: model.geometry.notchWidth)
            badge
                .frame(width: model.rightFlank, alignment: model.geometry.hasNotch ? .leading : .center)
        }
        .frame(width: model.bandWidth, height: model.bandHeight)
    }

    @ViewBuilder private var badge: some View {
        let snap = model.snap
        if let capture = snap.capture {
            HStack(spacing: 5) {
                Image(systemName: capture.phase == "paused" ? "pause.fill" : "mic.fill")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(ember)
                Group {
                    if let start = model.recordingStart {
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
            .accessibilityLabel(model.copy.recording)
        } else if snap.needs > 0 {
            Text("\(snap.needs)")
                .font(.system(size: 11, weight: .bold).monospacedDigit())
                .foregroundStyle(.white)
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

    // MARK: Open panel

    private var panel: some View {
        let copy = model.copy
        let snap = model.snap
        let notes = Array(model.recent.prefix(3))
        let promises = Array((model.index?.promises ?? []).prefix(3))
        return VStack(alignment: .leading, spacing: 12) {
            if snap.runs.isEmpty && notes.isEmpty && promises.isEmpty && snap.capture == nil {
                HStack(spacing: 10) {
                    PetView(art: model.art, size: 30, mood: .idle)
                    Text(copy.quiet).font(.system(size: 13, weight: .medium)).foregroundStyle(dim)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            if !snap.runs.isEmpty {
                section(copy.now) {
                    ForEach(snap.runs, id: \.id) { run in
                        Row(title: run.title?.isEmpty == false ? run.title! : copy.newChat,
                            detail: copy.status(run.status), dot: dotColor(run.status), ink: ink, dim: dim) {
                            model.send(.openThread(run.id))
                        }
                    }
                }
            }
            if !notes.isEmpty {
                section(copy.notes) {
                    ForEach(notes, id: \.id) { meeting in
                        let ready = snap.notesReady?.id == meeting.id
                        Row(title: meeting.title?.isEmpty == false ? meeting.title! : copy.untitledMeeting,
                            detail: ready ? (snap.canSendNotes ? copy.approveToSend : copy.notesReady) : meeting.tldr ?? "",
                            dot: ready ? ember : nil, accent: ready, ink: ink, dim: dim) {
                            model.send(.openMeeting(meeting.id))
                        }
                    }
                }
            }
            if !promises.isEmpty {
                section(copy.promises) {
                    ForEach(Array(promises.enumerated()), id: \.offset) { _, item in
                        Row(title: item.promise.what, detail: [item.promise.who, item.promise.due].compactMap { $0 }.joined(separator: " · "),
                            dot: nil, ink: ink, dim: dim) {
                            model.send(.openMeeting(item.id))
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
        case .approval, .input, .plan: return ember
        case .failed: return Color(red: 0.94, green: 0.33, blue: 0.31)
        case .working, .connecting: return ink.opacity(0.7)
        case .completed: return Color(red: 0.3, green: 0.78, blue: 0.47)
        }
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
                Text(detail)
                    .font(.system(size: 12, weight: accent ? .semibold : .regular))
                    .foregroundStyle(accent ? ember : dim)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .frame(maxWidth: 170, alignment: .trailing)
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

/// Three dots that step while a run works: two frames a second, not a display-rate animation.
private struct WorkingDots: View {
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

private struct PressStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.9 : 1)
            .animation(.spring(duration: 0.2, bounce: 0.4), value: configuration.isPressed)
            .contentShape(Rectangle())
    }
}
