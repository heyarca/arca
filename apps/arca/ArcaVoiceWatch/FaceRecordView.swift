import SwiftUI
import WatchKit

/// The phone and Mac's jelly companion, with quiet wrist-sized controls:
/// tap to talk, double-tap to record, hold to leave a voice memo.
struct FaceRecordView: View {
    @State private var recorder = WatchRecorder()
    @State private var talk = WatchLiveTalk.shared
    @State private var transfers = WatchTransferStatus.shared
    @AppStorage("watchHaptics") private var haptics = true

    /// Finger is down past the long-press threshold: a memo is being spoken.
    @State private var memoHolding = false

    /// Snapshot/preview hook: forces the listening face without recording.
    private let forceListening = ProcessInfo.processInfo.environment["ARCA_PREVIEW_LISTENING"] == "1"

    enum Mode: Equatable { case idle, talking, recording, memo }

    private var mode: Mode {
        if memoHolding { return .memo }
        if talk.isActive { return .talking }
        if recorder.isRecording || forceListening { return .recording }
        return .idle
    }

    private var speaking: Bool { mode == .talking && talk.phase == .speaking }
    private var companionSize: CGFloat { min(132, WKInterfaceDevice.current().screenBounds.width * 0.68) }

    var body: some View {
        ZStack {
            background

            VStack(spacing: 8) {
                WatchJellyCompanion(speaking: speaking,
                                    attentive: mode == .memo || mode == .talking,
                                    speakingLevel: talk.speakingLevel)
                    .frame(width: companionSize, height: companionSize)

                captionBlock
            }
        }
        .contentShape(Rectangle())
        // Double first: SwiftUI then waits for a second tap before declaring
        // a single one, so the two never both fire.
        .onTapGesture(count: 2) { doubleTap() }
        .onTapGesture { tap() }
        .onLongPressGesture(minimumDuration: 0.45, maximumDistance: 30) {
            beginMemo()
        } onPressingChanged: { pressing in
            if !pressing { endMemoIfHolding() }
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                NavigationLink {
                    WatchSettingsView()
                } label: {
                    Image(systemName: "gearshape")
                }
            }
        }
    }

    // MARK: - Gestures → modes

    private func tap() {
        switch mode {
        case .idle:
            haptic(.click)
            Task { await talk.start() }
        case .talking:
            talk.stop()
        case .recording:
            Task { await recorder.toggle() }
        case .memo:
            break
        }
        if case .failed = talk.phase { talk.dismissFailure() }
    }

    private func doubleTap() {
        switch mode {
        case .idle, .recording:
            haptic(.start)
            Task { await recorder.toggle() }
        case .talking, .memo:
            break
        }
    }

    private func beginMemo() {
        guard mode == .idle else { return }
        memoHolding = true
        haptic(.directionUp)
        Task { await recorder.start(kind: .memo) }
    }

    private func endMemoIfHolding() {
        guard memoHolding else { return }
        memoHolding = false
        // The recorder may still be spinning up if the hold was very short.
        Task {
            var waited = 0
            while !recorder.isRecording, waited < 10 {
                try? await Task.sleep(for: .milliseconds(50))
                waited += 1
            }
            recorder.stopAndSend()
        }
    }

    private func haptic(_ type: WKHapticType) {
        guard haptics else { return }
        WKInterfaceDevice.current().play(type)
    }

    // MARK: - Caption

    @ViewBuilder private var captionBlock: some View {
        VStack(spacing: 2) {
            switch mode {
            case .idle:
                Text(L("탭 대화 · 두 번 녹음 · 꾹 메모", "Tap talk · 2× record · hold memo"))
                    .font(.system(.caption2, design: .rounded, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .minimumScaleFactor(0.85)
                if case .failed(let message) = talk.phase {
                    Text(message).font(.caption2).foregroundStyle(.orange).lineLimit(3)
                        .multilineTextAlignment(.center)
                } else {
                    transferStatusLine
                }
            case .talking:
                switch talk.phase {
                case .connecting:
                    Text(L("연결하는 중", "Connecting"))
                        .font(.system(.footnote, design: .rounded, weight: .semibold))
                        .foregroundStyle(.secondary)
                case .speaking:
                    Text(talk.caption.isEmpty ? L("말하는 중", "Speaking") : talk.caption)
                        .font(.system(.caption2, design: .rounded, weight: .medium))
                        .foregroundStyle(.primary)
                        .lineLimit(2)
                        .multilineTextAlignment(.center)
                default:
                    EmptyView()
                }
                Text(L("탭해서 끝내기", "Tap to end"))
                    .font(.caption2).foregroundStyle(.tertiary)
            case .recording:
                HStack(spacing: 6) {
                    Circle().fill(.orange.opacity(0.7)).frame(width: 4, height: 4)
                    if let startedAt = recorder.startedAt {
                        Text(startedAt, style: .timer)
                            .font(.system(.caption2, design: .monospaced))
                            .foregroundStyle(.secondary)
                    }
                    Button {
                        Task { await recorder.toggle() }
                    } label: {
                        Image(systemName: "stop.fill")
                            .font(.system(size: 11, weight: .semibold))
                            .frame(width: 32, height: 28)
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(.primary)
                    .accessibilityLabel(L("녹음 끝내기", "Stop recording"))
                }
                .accessibilityElement(children: .contain)
                .accessibilityLabel(L("녹음 중", "Recording"))
            case .memo:
                Text(L("떼면 저장돼요", "Release to save"))
                    .font(.system(.caption2, design: .rounded, weight: .semibold))
                    .foregroundStyle(.orange)
                    .multilineTextAlignment(.center)
            }

            if let error = recorder.errorMessage, mode != .talking {
                Text(error)
                    .font(.caption2)
                    .foregroundStyle(.orange)
                    .lineLimit(2)
            }
        }
        .frame(maxWidth: .infinity)
    }

    /// Where the last recording is on its journey to the iPhone — the wrist
    /// shouldn't have to wonder whether a send actually happened.
    @ViewBuilder private var transferStatusLine: some View {
        if transfers.sending > 0 {
            Label(L("아이폰으로 보내는 중", "Sending to iPhone"), systemImage: "iphone.and.arrow.forward.outward")
                .font(.caption2)
                .foregroundStyle(.orange)
                .transition(.opacity)
        } else if transfers.awaitingSummary {
            Label(L("아이폰에 보냈어요. 곧 요약이 와요", "On your iPhone. Summary soon"), systemImage: "checkmark.circle")
                .font(.caption2)
                .foregroundStyle(.secondary)
                .transition(.opacity)
        } else if transfers.sendFailed {
            Label(L("보내지 못했어요. 아이폰 가까이서 다시 해 주세요", "Couldn't send. Try again near your iPhone"),
                  systemImage: "exclamationmark.triangle")
                .font(.caption2)
                .foregroundStyle(.orange)
                .transition(.opacity)
        }
    }

    private var background: some View {
        RadialGradient(colors: [Color(red: 0.10, green: 0.045, blue: 0.02), .black],
                       center: .center, startRadius: 10, endRadius: 150)
            .ignoresSafeArea()
    }
}

/// Raster body and two live eyes; always-on and Reduce Motion use a still frame.
private struct WatchJellyCompanion: View {
    let speaking: Bool
    let attentive: Bool
    let speakingLevel: Double
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.isLuminanceReduced) private var luminanceReduced
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var animated: Bool { scenePhase == .active && !luminanceReduced && !reduceMotion }

    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 15, paused: !animated)) { context in
            GeometryReader { geometry in
                let t = animated ? context.date.timeIntervalSinceReferenceDate : 0
                let size = min(geometry.size.width, geometry.size.height)
                let breath = animated ? sin(t * 2 * .pi / 3.4) : 0
                let glance = animated ? gaze(t) : CGPoint.zero
                let blink = animated ? eyelid(t) : 0
                let response = animated && speaking ? min(max(speakingLevel, 0), 1) * 0.035 : 0
                ZStack {
                    Image("PetBody").resizable().scaledToFit()
                    Canvas { context, _ in
                        // B+ / 1.3x selected by Min, matching ArcaPetFrame on phone and Mac.
                        let eyeSpread: CGFloat = -0.14
                        let eyeScale: CGFloat = 1.3
                        let boxWidth: CGFloat = (0.169 + 0.212) / 2
                        let boxHeight: CGFloat = (0.106 + 0.120) / 2
                        let eyes: [(CGFloat, CGFloat)] = [
                            (0.133 + 0.169 / 2 - boxWidth * eyeSpread, 0.566 + 0.106 / 2 + boxHeight * 0.18),
                            (0.482 + 0.212 / 2 + boxWidth * eyeSpread, 0.574 + 0.120 / 2 + boxHeight * 0.18)
                        ]
                        let cream = Color(red: 1, green: 0.97, blue: 0.9)
                        for (x, y) in eyes {
                            let center = CGPoint(x: x * size + glance.x * size * 0.025,
                                                 y: y * size + glance.y * size * 0.018)
                            let width = size * boxWidth * (size < 64 ? 0.58 : 0.46) * eyeScale
                            if speaking {
                                var arc = Path()
                                arc.move(to: CGPoint(x: center.x - width / 2, y: center.y + width * 0.25))
                                arc.addQuadCurve(to: CGPoint(x: center.x + width / 2, y: center.y + width * 0.25),
                                                 control: CGPoint(x: center.x, y: center.y - width * 0.8))
                                context.stroke(arc, with: .color(cream), style: StrokeStyle(lineWidth: size * 0.025, lineCap: .round))
                            } else {
                                let height = max(size * 0.012, width * (attentive ? 1.65 : 1.5) * (1 - blink))
                                let eye = CGRect(x: center.x - width / 2, y: center.y - height / 2,
                                                 width: width, height: height)
                                context.fill(Path(roundedRect: eye, cornerRadius: min(width, height) / 2), with: .color(cream))
                            }
                        }
                    }
                }
                .frame(width: size, height: size)
                .scaleEffect(x: 1 - breath * 0.006 + response,
                             y: 1 + breath * 0.016 + response,
                             anchor: UnitPoint(x: 0.5, y: 0.93))
                .rotationEffect(.degrees(Double(glance.x) * 3))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .accessibilityHidden(true)
    }

    private func eyelid(_ t: Double) -> Double {
        let phase = t.truncatingRemainder(dividingBy: 4.7)
        return max(0, 1 - abs(phase - 1.4) / 0.11)
    }

    private func gaze(_ t: Double) -> CGPoint {
        let slot = floor(t / 3.1)
        func target(_ step: Double) -> CGPoint {
            CGPoint(x: sin(step * 7.31) * 0.8, y: sin(step * 3.7) * 0.4)
        }
        let phase = min(1, (t - slot * 3.1) / 0.35)
        let eased = phase * phase * (3 - 2 * phase)
        let a = target(slot - 1), b = target(slot)
        return CGPoint(x: a.x + (b.x - a.x) * eased, y: a.y + (b.y - a.y) * eased)
    }
}

#Preview {
    NavigationStack { FaceRecordView() }
}
