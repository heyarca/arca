import SwiftUI
import NotchCore

// The same Arca as the app (apps/desktop/src/components/ArcaPet.tsx): the body art without its
// face, with the `>|` eyes drawn live so they can blink, glance and smile. Paths are the app's
// SVG paths in its 100×100 box.

private enum EyeShape { case open, happy }

private struct Eye: Shape {
    let left: Bool
    let shape: EyeShape
    func path(in rect: CGRect) -> Path {
        let s = rect.width / 100
        func p(_ x: Double, _ y: Double) -> CGPoint { CGPoint(x: rect.minX + x * s, y: rect.minY + y * s) }
        var path = Path()
        switch (shape, left) {
        case (.open, true):
            path.move(to: p(34, 44))
            path.addCurve(to: p(43.5, 49.5), control1: p(37, 45.5), control2: p(41, 47.5))
            path.addCurve(to: p(35, 56.5), control1: p(45, 51), control2: p(39, 53.5))
        case (.open, false):
            path.move(to: p(67.3, 46.6))
            path.addLine(to: p(67.3, 54.2))
        case (.happy, _):
            let dx = left ? 0.0 : 29
            path.move(to: p(32 + dx, 51))
            path.addCurve(to: p(38.5 + dx, 46.5), control1: p(34 + dx, 48), control2: p(36 + dx, 46.5))
            path.addCurve(to: p(45 + dx, 51), control1: p(41 + dx, 46.5), control2: p(43 + dx, 48))
        }
        return path
    }
}

/// A hop: crouch, lift, land. Values are fractions of the size.
private struct Hop {
    var y: CGFloat = 0
    var sx: CGFloat = 1
    var sy: CGFloat = 1
}

struct PetView: View {
    let art: NSImage?
    let size: CGFloat
    let mood: Mood
    var look: CGPoint = .zero
    /// Each change plays one hop.
    var pulse = 0

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var blinking = false
    @State private var hops = 0

    private var happy: Bool { mood == .celebrate }

    var body: some View {
        let anchor = UnitPoint(x: 0.5, y: 0.93)
        ZStack {
            if let art {
                Image(nsImage: art).resizable().interpolation(.high).aspectRatio(contentMode: .fit)
            } else {
                Circle().fill(Color(red: 0.91, green: 0.34, blue: 0.16)).padding(size * 0.12) // only if the art file is missing
            }
            eyes
            if happy {
                HStack(spacing: size * 0.29) {
                    Ellipse().fill(Color(red: 1, green: 0.55, blue: 0.62).opacity(0.7))
                    Ellipse().fill(Color(red: 1, green: 0.55, blue: 0.62).opacity(0.7))
                }
                .frame(width: size * 0.52, height: size * 0.07)
                .blur(radius: size * 0.02)
                .offset(y: size * 0.08)
            }
        }
        .frame(width: size, height: size)
        .rotationEffect(.degrees(mood == .thinking ? -6 : 0), anchor: anchor)
        .keyframeAnimator(initialValue: Hop(), trigger: hops) { content, hop in
            content
                .scaleEffect(x: hop.sx, y: hop.sy, anchor: anchor)
                .offset(y: hop.y * size)
        } keyframes: { _ in
            KeyframeTrack(\.y) {
                CubicKeyframe(0, duration: 0.1)
                CubicKeyframe(-0.16, duration: 0.2)
                CubicKeyframe(0, duration: 0.18)
                CubicKeyframe(0, duration: 0.14)
            }
            KeyframeTrack(\.sx) {
                CubicKeyframe(1.09, duration: 0.1)
                CubicKeyframe(0.95, duration: 0.2)
                CubicKeyframe(1.08, duration: 0.18)
                CubicKeyframe(1, duration: 0.14)
            }
            KeyframeTrack(\.sy) {
                CubicKeyframe(0.88, duration: 0.1)
                CubicKeyframe(1.08, duration: 0.2)
                CubicKeyframe(0.91, duration: 0.18)
                CubicKeyframe(1, duration: 0.14)
            }
        }
        .animation(reduceMotion ? nil : .spring(duration: 0.3, bounce: 0.3), value: mood)
        .onChange(of: pulse) { if !reduceMotion { hops += 1 } }
        // Timers, not a frame clock: between a blink and the next hop nothing redraws.
        .task(id: mood) { await life() }
        .accessibilityHidden(true)
    }

    private var eyes: some View {
        let s = size / 100
        let wide: CGFloat = mood == .needsYou ? 1.14 : 1
        let up: CGFloat = mood == .thinking ? -3 : mood == .listening ? -1.5 : 0
        let shape: EyeShape = happy ? .happy : .open
        return ZStack {
            Eye(left: true, shape: shape)
                .stroke(Color(white: 0.98), style: StrokeStyle(lineWidth: (happy ? 3.6 : 5.5) * s, lineCap: .round, lineJoin: .round))
            Eye(left: false, shape: shape)
                .stroke(Color(white: 0.98), style: StrokeStyle(lineWidth: (happy ? 3.6 : 10) * s, lineCap: .round))
        }
        .scaleEffect(x: wide, y: blinking && !happy ? 0.08 : wide, anchor: UnitPoint(x: 0.51, y: 0.5))
        .offset(x: look.x * 3.5 * s, y: (look.y * 2.6 + up) * s)
        .animation(.easeOut(duration: 0.22), value: look)
        .animation(.easeInOut(duration: 0.07), value: blinking)
    }

    /// Blinks every 2–6 s; a needy Arca hops every few seconds, an idle one now and then.
    private func life() async {
        var nextHop = Date().addingTimeInterval(mood == .needsYou ? 1.5 : .random(in: 20...60))
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(.random(in: 2...6)))
            if Task.isCancelled { return }
            if !happy {
                let double = Double.random(in: 0...1) < 0.18
                blinking = true
                try? await Task.sleep(for: .milliseconds(90))
                blinking = false
                if double {
                    try? await Task.sleep(for: .milliseconds(140))
                    blinking = true
                    try? await Task.sleep(for: .milliseconds(90))
                    blinking = false
                }
            }
            if !reduceMotion, (mood == .idle || mood == .needsYou), Date() >= nextHop {
                hops += 1
                nextHop = Date().addingTimeInterval(mood == .needsYou ? .random(in: 3.5...5) : .random(in: 20...60))
            }
        }
    }
}
