#if os(iOS)
import SwiftUI

/// Follows the microphone without its jitter: up at once when somebody speaks,
/// down slowly afterwards. The level arrives ten times a second, the screen
/// draws sixty times.
@MainActor
final class ListeningMotion {
    private(set) var level = 0.0
    /// The same, slower: the outer rings and the ears trail behind the voice.
    private(set) var trail = 0.0
    private(set) var phase = 0.0
    private var last: Date?

    func advance(to now: Date, level target: Double) {
        let step = min(0.1, max(0, last.map(now.timeIntervalSince) ?? 0))
        last = now
        level = Self.follow(level, target, step: step, rise: 0.09, fall: 0.38)
        trail = Self.follow(trail, target, step: step, rise: 0.28, fall: 0.9)
        phase += step * (0.7 + 1.5 * level)
    }

    static func follow(_ value: Double, _ target: Double, step: Double, rise: Double, fall: Double) -> Double {
        let target = min(1, max(0, target))
        return value + (target - value) * (1 - exp(-step / (target > value ? rise : fall)))
    }
}

/// The one Arca, listening: it perks up its ears and leans in when somebody
/// speaks, blinks, and settles in the pauses. When no sound is coming in it
/// closes its eyes, so a dead microphone never looks like listening.
struct ArcaListeningCharacter: View {
    var size: CGFloat = 104
    var level: Double
    var isListening = true

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @State private var motion = ListeningMotion()

    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 60, paused: reduceMotion || scenePhase != .active)) { context in
            let _ = motion.advance(to: context.date, level: isListening ? level : 0)
            let time = reduceMotion ? 0 : context.date.timeIntervalSinceReferenceDate
            figure(time: time, level: reduceMotion ? 0 : motion.level, trail: reduceMotion ? 0 : motion.trail)
        }
        .frame(width: size, height: size)
        .animation(reduceMotion ? nil : .smooth(duration: 0.5), value: isListening)
        .accessibilityHidden(true)
    }

    /// Room for the ears to grow into.
    private var inset: CGFloat { size * 0.08 }

    private func figure(time: Double, level: Double, trail: Double) -> some View {
        let breath = sin(time * 1.7)
        // It leans to one side for a while, then to the other.
        let lean = sin(time * 0.43) * (1.2 + 3.2 * trail)
        return ZStack {
            Image("ArcaCharacterFace").resizable().scaledToFit()
            eyes(time: time, level: level)
        }
        .frame(width: size, height: size)
        .padding(inset)
        .distortionEffect(ShaderLibrary.arcaPerk(.float2(size, size), .float(inset), .float(isListening ? 0.15 + 0.85 * trail : 0),
                                                 .float(Self.twitch(at: time))),
                          maxSampleOffset: CGSize(width: inset, height: inset))
        .padding(-inset)
        .scaleEffect(x: 1 - 0.018 * level + 0.006 * breath, y: 1 + 0.035 * level + 0.012 * breath, anchor: .bottom)
        .rotationEffect(.degrees(isListening ? lean : 0), anchor: .bottom)
        .background { rings(level: level, trail: trail) }
    }

    /// Two eyes on the face, drawn so they can blink: open while it listens,
    /// two flat lines while it doesn't.
    private func eyes(time: Double, level: Double) -> some View {
        let open = isListening ? max(0.09, (1 - Self.blink(at: time)) * (0.94 + 0.12 * level)) : 0.09
        let look = isListening ? sin(time * 0.43) * 0.008 : 0
        return ForEach([0.395, 0.673], id: \.self) { x in
            Capsule().fill(.white)
                .frame(width: size * 0.1, height: size * 0.178 * open)
                .position(x: size * (x + look), y: size * 0.503)
        }
    }

    private func rings(level: Double, trail: Double) -> some View {
        ZStack {
            Circle().fill(ArcaTheme.ember.opacity(0.05)).scaleEffect(1.02 + 0.62 * trail)
            Circle().fill(ArcaTheme.ember.opacity(0.07)).scaleEffect(0.94 + 0.38 * (trail + level) / 2)
            Circle().fill(ArcaTheme.ember.opacity(0.09)).scaleEffect(0.86 + 0.2 * level)
        }
        .opacity(isListening ? 1 : 0)
    }

    /// 1 with the eyes shut. Every 3.7 seconds, and twice in a row now and then.
    static func blink(at time: Double) -> Double {
        let beat = time.truncatingRemainder(dividingBy: 3.7)
        let again = Int(time / 3.7) % 3 == 0 ? pulse(beat, at: 0.42, width: 0.16) : 0
        return max(pulse(beat, at: 0.12, width: 0.18), again)
    }

    /// One ear turns to a sound for a moment.
    static func twitch(at time: Double) -> Double {
        let beat = time.truncatingRemainder(dividingBy: 6.1)
        return pulse(beat, at: 2.2, width: 0.3) - 0.6 * pulse(beat, at: 2.45, width: 0.3)
    }

    private static func pulse(_ time: Double, at center: Double, width: Double) -> Double {
        let distance = abs(time - center) / (width / 2)
        return distance < 1 ? (1 + cos(distance * .pi)) / 2 : 0
    }
}

/// The voice as one calm line instead of a row of bars.
struct ArcaVoiceWave: View {
    var level: Double
    var isListening = true

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @State private var motion = ListeningMotion()

    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 60, paused: reduceMotion || scenePhase != .active)) { context in
            let _ = motion.advance(to: context.date, level: isListening ? level : 0)
            // Without motion the height still says that sound is coming in.
            let (height, phase) = reduceMotion ? (isListening ? level : 0, 0.0) : (motion.level, motion.phase)
            Canvas { canvas, size in
                for (speed, share, opacity) in [(1.0, 0.55, 0.28), (1.45, 0.75, 0.45), (1.9, 1.0, 1.0)] {
                    let line = Self.line(in: size, phase: phase * speed * 2.4, height: height * share, turns: 1.4 + speed * 0.5)
                    canvas.stroke(line, with: .color((isListening ? ArcaTheme.ember : ArcaTheme.mute).opacity(opacity)),
                                  style: StrokeStyle(lineWidth: opacity == 1 ? 2.5 : 2, lineCap: .round, lineJoin: .round))
                }
            }
        }
    }

    private static func line(in size: CGSize, phase: Double, height: Double, turns: Double) -> Path {
        Path { path in
            let inset = 1.5, width = Double(size.width) - 2 * inset, middle = Double(size.height) / 2
            for step in 0...48 {
                let x = Double(step) / 48
                let calm = pow(sin(x * .pi), 1.6)
                let y = middle + sin(x * turns * 2 * .pi - phase) * calm * (1 + (middle - 3) * height)
                let point = CGPoint(x: inset + x * width, y: y)
                step == 0 ? path.move(to: point) : path.addLine(to: point)
            }
        }
    }
}
#endif
