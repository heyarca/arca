import SwiftUI
import ArcaVoiceKit

/// How the pet holds the prop.
enum TodayHold: Sendable, Equatable {
    /// Against its belly, below the face.
    case chest
    /// Raised above its head with both paws, like a trophy.
    case overhead
    /// A big prop in front; the pet peeks over the top edge, paws on it.
    case peek
}

/// Today's pose for the pet.
enum TodayPetPose: Sendable, Equatable {
    /// Holding the prop up, breathing, blinking.
    case offering
    /// Waiting on the approval path: a slight squash, eyes narrowed.
    case working
    /// The source reported a problem: a small droop, no bounce.
    case worried
    /// Verified all done: happy hop.
    case celebrating
    /// Offline or not linked: sleepy, lids half down.
    case resting
}

/// The real app pet (`PetBody` sprite, the matte orange jelly with soft nub
/// horns) with Today's eyes: plain warm-white shapes of equal size, a `>` on
/// the left and a round pill on the right, 1.5x taller than wide. No pupils.
///
/// Motion is a pure function of time like `ArcaPetFrame`, so renders and the
/// running app show the same frames. Reduce Motion shows a still pose.
struct TodayPet: View {
    var size: CGFloat = 220
    var pose: TodayPetPose = .offering
    var object: TodayObject?
    var stamp: String?
    var hold: TodayHold = .chest
    /// Freezes time for renders.
    var still = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Group {
            if still || reduceMotion {
                frame(t: 1.3)
            } else {
                TimelineView(.animation(minimumInterval: 1 / 30)) { ctx in
                    frame(t: ctx.date.timeIntervalSinceReferenceDate)
                }
            }
        }
        .frame(width: size, height: size * 1.12)
        .accessibilityElement()
        .accessibilityLabel("Arca")
    }

    private func frame(t: Double) -> some View {
        let m = TodayPetMotion(t: t, pose: pose, still: still || reduceMotion)
        let s = size
        return ZStack {
            // Tight contact shadow plus a faint orange spill, both blurred so they never read as a ring.
            Ellipse().fill(TodayStyle.orange.opacity(0.22))
                .frame(width: s * 0.8, height: s * 0.1).blur(radius: s * 0.05)
                .offset(y: s * 0.47)
            Ellipse().fill(.black.opacity(0.55))
                .frame(width: s * 0.72 * (1 - m.lift * 0.5), height: s * 0.06).blur(radius: s * 0.022)
                .offset(y: s * 0.455)

            ZStack {
                TodayJelly(size: s)
                eyes(m).frame(width: s, height: s)
            }
            .scaleEffect(x: m.sx, y: m.sy, anchor: UnitPoint(x: 0.5, y: 0.93))
            .offset(y: -m.lift * s * 0.2)

            if let object {
                held(object, m, s)
            }
            if m.happy { sparkles(t: t, s) }
        }
        // Tilt the whole figure, prop and paws included, so nothing detaches.
        .rotationEffect(.degrees(m.tilt), anchor: UnitPoint(x: 0.5, y: 0.9))
        .frame(width: s, height: s * 1.12)
    }

    @ViewBuilder private func held(_ object: TodayObject, _ m: TodayPetMotion, _ s: CGFloat) -> some View {
        let rise = -m.lift * s * 0.2 - m.propRaise * s
        // Tall props (paper, a calendar page) sit lower so they never cover the eyes.
        let tall: CGFloat = object == .documents || object == .calendar ? 1 : 0
        switch hold {
        case .chest:
            ZStack {
                TodayProp(object: object, size: s * (0.5 - tall * 0.08), stamp: stamp)
                // Paws hug the prop's sides, overlapping its edges like a grip.
                paw(s * 0.14).offset(x: -s * (0.17 - tall * 0.02), y: s * 0.02)
                paw(s * 0.14).offset(x: s * (0.17 - tall * 0.02), y: s * 0.02)
            }
            .rotationEffect(.degrees(m.propTilt - 4))
            // Pressed to the belly, below the eyes, above the feet.
            .offset(x: s * 0.04, y: s * (0.27 + tall * 0.13) + rise)
        case .overhead:
            ZStack {
                TodayProp(object: object, size: s * 0.56, stamp: stamp)
                paw(s * 0.13).offset(x: -s * 0.2, y: s * 0.12)
                paw(s * 0.13).offset(x: s * 0.2, y: s * 0.12)
            }
            .rotationEffect(.degrees(m.propTilt * 1.6))
            .offset(x: s * 0.02, y: -s * 0.5 + rise * 1.6)
        case .peek:
            ZStack {
                TodayProp(object: object, size: s * (0.95 - tall * 0.12), stamp: stamp)
                    .rotation3DEffect(.degrees(14), axis: (x: 1, y: 0, z: 0), perspective: 0.5)
                paw(s * 0.15).offset(x: -s * 0.26, y: -s * (0.2 + tall * 0.1))
                paw(s * 0.15).offset(x: s * 0.24, y: -s * (0.2 + tall * 0.1))
            }
            .rotationEffect(.degrees(m.propTilt * 0.5))
            .offset(y: s * (0.42 + tall * 0.14) + rise * 0.3)
        }
    }

    /// Verified all done: a few warm-white four-point sparkles pop around the pet.
    private func sparkles(t: Double, _ s: CGFloat) -> some View {
        let spots: [(CGFloat, CGFloat, CGFloat, Double)] = [(-0.42, -0.32, 0.075, 0), (0.45, -0.4, 0.05, 0.6)]
        return ZStack {
            ForEach(0..<spots.count, id: \.self) { i in
                let (x, y, r, phase) = spots[i]
                let k = still || reduceMotion ? 1 : 0.6 + 0.4 * sin(t * 3 + phase * 4)
                TodaySparkle()
                    .fill(TodayStyle.paper)
                    .frame(width: s * r * 2, height: s * r * 2)
                    .shadow(color: TodayStyle.paper.opacity(0.6), radius: s * 0.02)
                    .scaleEffect(k)
                    .offset(x: s * x, y: s * y)
            }
        }
    }

    private func paw(_ d: CGFloat) -> some View {
        Ellipse()
            .fill(RadialGradient(colors: [Color(red: 0.98, green: 0.55, blue: 0.3), Color(red: 0.86, green: 0.36, blue: 0.14),
                                          Color(red: 0.6, green: 0.22, blue: 0.08)],
                                 center: UnitPoint(x: 0.38, y: 0.3), startRadius: 0, endRadius: d * 0.62))
            .frame(width: d, height: d * 0.86)
            .shadow(color: .black.opacity(0.3), radius: d * 0.1, y: d * 0.06)
    }

    /// Eye sockets from `PetSprite.body`, the same ones the app pet uses.
    private func eyes(_ m: TodayPetMotion) -> some View {
        Canvas { ctx, size in
            let s = size.width
            let boxes = PetSprite.body.eyes
            let w = (boxes.l.width + boxes.r.width) / 2 * s * 0.62
            let h = w * 1.5
            let white = Color(red: 1, green: 0.97, blue: 0.92)
            let halo = Color(red: 1, green: 0.86, blue: 0.62).opacity(0.75)
            var glow = ctx
            glow.addFilter(.blur(radius: w * 0.22))
            for (box, side) in [(boxes.l, -1.0), (boxes.r, 1.0)] {
                // Higher and closer than the app sockets: the face must clear the held prop.
                let cx = box.midX * s + side * box.width * s * 0.02 + m.look * w * 0.25
                let cy = box.midY * s - box.height * s * 0.55
                // Same two shapes, same size, in every state. Mood lives in the body, not the eyes.
                let eh = max(h * (1 - m.lid), w * 0.22)
                let ecy = cy + m.gazeDown * h * 0.18
                if side < 0 {
                    // `>`: a chevron in the same box as the pill.
                    var p = Path()
                    let half = eh / 2, cw = w * 0.36
                    p.move(to: CGPoint(x: cx - cw, y: ecy - half * 0.72))
                    p.addLine(to: CGPoint(x: cx + cw, y: ecy))
                    p.addLine(to: CGPoint(x: cx - cw, y: ecy + half * 0.72))
                    let st = StrokeStyle(lineWidth: w * 0.36, lineCap: .round, lineJoin: .round)
                    glow.stroke(p, with: .color(halo), style: st)
                    ctx.stroke(p, with: .color(white), style: st)
                } else {
                    let r = CGRect(x: cx - w / 2, y: ecy - eh / 2, width: w, height: eh)
                    let pill = Path(roundedRect: r, cornerRadius: min(w, eh) / 2)
                    glow.fill(pill, with: .color(halo))
                    ctx.fill(pill, with: .color(white))
                }
            }
        }
    }
}

/// Body language at one instant. Pure function of time and pose.
struct TodayPetMotion {
    var sx: CGFloat = 1
    var sy: CGFloat = 1
    var lift: CGFloat = 0
    var tilt: Double = 0
    var lid: Double = 0
    var look: CGFloat = 0
    var happy = false
    /// Eyes drift down a little when worried (whole shapes move, never deform).
    var gazeDown: CGFloat = 0
    var propTilt: Double = 0
    var propRaise: CGFloat = 0

    init(t: Double, pose: TodayPetPose, still: Bool) {
        if still {
            happy = pose == .celebrating
            gazeDown = pose == .worried ? 1 : 0
            lift = pose == .celebrating ? 0.35 : 0
            sy = pose == .celebrating ? 1.04 : pose == .worried ? 0.97 : 1
            sx = pose == .celebrating ? 0.97 : pose == .worried ? 1.02 : 1
            lid = pose == .resting ? 0.5 : 0
            tilt = pose == .worried ? -5 : 0
            look = pose == .working ? 0.6 : 0
            propTilt = pose == .worried ? -6 : 0
            return
        }
        let breath = sin(t * 2 * .pi / 3.4)
        let blink = PetLife.blink(t)
        switch pose {
        case .offering:
            sx = 1 - breath * 0.012; sy = 1 + breath * 0.02
            lid = blink
            look = CGFloat(PetLife.glance(t).x) * 0.5
            propTilt = sin(t * 1.3) * 2.2
            propRaise = CGFloat(max(0, breath)) * 0.012
        case .working:
            let pulse = sin(t * 2 * .pi / 0.9)
            sx = 1 + pulse * 0.02; sy = 1 - pulse * 0.025
            lid = max(0.3, blink); look = 0.6
            propTilt = pulse * 1.5
        case .worried:
            sx = 1.02 - breath * 0.008; sy = 0.97 + breath * 0.012
            lid = blink; tilt = -5; sy = 0.96; sx = 1.02
            gazeDown = 1
            propTilt = -6
        case .celebrating:
            let hop = PetLife.hop(t.truncatingRemainder(dividingBy: 1.6), duration: 0.7)
            lift = CGFloat(hop.height)
            sx = 1 + CGFloat(hop.squash) * 0.14; sy = 1 - CGFloat(hop.squash) * 0.14
            happy = true
            tilt = sin(t * 3) * 3
        case .resting:
            sx = 1 - breath * 0.02; sy = 1 + breath * 0.03
            lid = 0.55 + max(0, blink) * 0.45
        }
    }
}

/// The app's `PetBody` sprite made to read as translucent jelly: light enters
/// from the top left, glows through the middle, and leaves a warm rim. The
/// horn tips are softened with a blur mask so they read as nubs.
struct TodayJelly: View {
    let size: CGFloat
    private var sprite: some View { Image("PetBody").resizable().interpolation(.high).scaledToFit().frame(width: size, height: size) }

    var body: some View {
        let s = size
        ZStack {
            sprite
            // Sub-surface glow: warm light from inside the body.
            sprite.colorMultiply(Color(red: 1, green: 0.78, blue: 0.5)).blendMode(.screen).opacity(0.55)
                .mask(RadialGradient(colors: [.white, .white.opacity(0.4), .clear], center: UnitPoint(x: 0.47, y: 0.55),
                                     startRadius: 0, endRadius: s * 0.4))
            // Rim light where the jelly is thin.
            sprite.colorMultiply(Color(red: 1, green: 0.62, blue: 0.36)).blendMode(.screen).opacity(0.5)
                .mask(RadialGradient(colors: [.clear, .clear, .white], center: UnitPoint(x: 0.48, y: 0.55),
                                     startRadius: 0, endRadius: s * 0.47))
            // A soft specular, like the approved v2 render.
            Ellipse().fill(.white.opacity(0.42)).frame(width: s * 0.2, height: s * 0.1)
                .rotationEffect(.degrees(-24)).blur(radius: s * 0.018)
                .offset(x: -s * 0.15, y: -s * 0.2)
            Ellipse().fill(.white.opacity(0.3)).frame(width: s * 0.06, height: s * 0.035)
                .blur(radius: s * 0.006).offset(x: s * 0.2, y: -s * 0.12)
        }
        // Soft nub horns: the sprite's cones are cut at their base with a round
        // cap. The cut line (13% from the top) sits above the head, so nothing
        // crosses the body. Measured on PetBody: head top ≈ 14–16%, horn tips ≈ 7–8%.
        .mask {
            Canvas { ctx, size in
                let w = size.width
                ctx.fill(Path(CGRect(x: 0, y: w * 0.128, width: w, height: w)), with: .color(.white))
                for cx in [0.29, 0.645] {
                    ctx.fill(Path(ellipseIn: CGRect(x: w * (cx - 0.06), y: w * 0.095, width: w * 0.12, height: w * 0.11)),
                             with: .color(.white))
                }
            }
            .blur(radius: s * 0.004)
        }
        .frame(width: s, height: s)
    }
}

struct TodaySparkle: Shape {
    func path(in r: CGRect) -> Path {
        var p = Path()
        let c = CGPoint(x: r.midX, y: r.midY), a = r.width / 2, b = r.width * 0.12
        p.move(to: CGPoint(x: c.x, y: c.y - a))
        p.addQuadCurve(to: CGPoint(x: c.x + a, y: c.y), control: CGPoint(x: c.x + b, y: c.y - b))
        p.addQuadCurve(to: CGPoint(x: c.x, y: c.y + a), control: CGPoint(x: c.x + b, y: c.y + b))
        p.addQuadCurve(to: CGPoint(x: c.x - a, y: c.y), control: CGPoint(x: c.x - b, y: c.y + b))
        p.addQuadCurve(to: CGPoint(x: c.x, y: c.y - a), control: CGPoint(x: c.x - b, y: c.y - b))
        return p
    }
}
