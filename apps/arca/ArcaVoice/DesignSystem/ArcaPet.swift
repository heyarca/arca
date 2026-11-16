import SwiftUI
#if os(iOS)
import CoreMotion
import UIKit
#endif

// ARCA the pet: the orange jelly creature (Min's arca-creature v2_A, re-generated
// eyeless in four poses) with eyes drawn live on top, so it can breathe, blink,
// glance, follow a finger, hop and change mood without a sprite per expression.
//
// Everything visible is a pure function of time (`PetLife`) plus a few event
// timestamps (last tap, mood change). No timers, no animation state to drift —
// and the preview harness renders the exact same frames the phone shows.
// Plain SwiftUI only (no ArcaTheme) so the harness can compile this file alone.

enum PetMood: Equatable, Sendable {
    case idle, listening, thinking, working, done, sleeping, excited, needsYou

    /// The old pixel face's states, for surfaces that still think in them.
    init(_ face: ArcaFace.Mood) {
        switch face {
        case .idle: self = .idle
        case .listening: self = .listening
        case .thinking: self = .thinking
        case .working: self = .working
        case .happy: self = .done
        case .zone: self = .sleeping
        case .needsYou: self = .needsYou
        }
    }
}

enum PetSprite: String, CaseIterable, Sendable {
    case body = "PetBody", hop = "PetHop", squish = "PetSquish", sleepy = "PetSleepy"

    /// Eye boxes as fractions of the 640px square sprite (measured on the art).
    var eyes: (l: CGRect, r: CGRect) {
        switch self {
        case .body:   return (CGRect(x: 0.133, y: 0.566, width: 0.169, height: 0.106),
                              CGRect(x: 0.482, y: 0.574, width: 0.212, height: 0.120))
        case .hop:    return (CGRect(x: 0.268, y: 0.520, width: 0.140, height: 0.094),
                              CGRect(x: 0.530, y: 0.526, width: 0.170, height: 0.104))
        case .squish: return (CGRect(x: 0.165, y: 0.560, width: 0.172, height: 0.098),
                              CGRect(x: 0.500, y: 0.566, width: 0.210, height: 0.110))
        case .sleepy: return (CGRect(x: 0.200, y: 0.585, width: 0.170, height: 0.085),
                              CGRect(x: 0.530, y: 0.590, width: 0.205, height: 0.095))
        }
    }

    /// Where the feet touch the ground, as a fraction of the sprite height.
    /// Each pose is shifted so its feet land on the body's baseline.
    var feet: CGFloat {
        switch self {
        case .body: return 0.930
        case .hop: return 0.895
        case .squish: return 0.877
        case .sleepy: return 0.852
        }
    }

    /// Asset lookup; the preview harness swaps in files from disk.
    nonisolated(unsafe) static var image: (PetSprite) -> Image = { Image($0.rawValue) }
}

/// The pet's body language at one instant.
struct PetPose: Equatable {
    var sprite: PetSprite = .body
    /// 0 on the ground … 1 top of a hop.
    var height: Double = 0
    /// >0 squashed (wider, shorter), <0 stretched.
    var squash: Double = 0
    /// Breathing, -1…1.
    var breath: Double = 0
    /// 0 open … 1 shut.
    var lid: Double = 0
    var happyEyes = false
    var closedEyes = false
    /// Pupil direction, -1…1 each axis.
    var look: CGPoint = .zero
    var pupil: Double = 1
    var tilt: Double = 0
    /// Feet lift, 0…1, per diagonal pair: outer feet (left + right) / front foot.
    var feetA: Double = 0
    var feetB: Double = 0
    /// Tail swing in degrees.
    var tail: Double = 0
    /// Horns perked up, 0…1.
    var perk: Double = 0
    /// Leaning toward the viewer (needs-you hop), 0…1.
    var forward: Double = 0
    /// Being petted: giggling, 0…1. Drives the wiggle, blush and hearts.
    var giggle: Double = 0

    /// Parts only move on the base body sprite; the other poses are one piece.
    var movesParts: Bool { sprite == .body && (feetA > 0.01 || feetB > 0.01 || abs(tail) > 0.3) }
}

/// Deterministic life: blinks, glances and hops scheduled by hashing time slots.
enum PetLife {
    static func rand(_ k: Int, _ salt: Int = 0) -> Double {
        let x = sin(Double(k &* 7919 &+ salt &* 104729) * 12.9898) * 43758.5453
        return x - x.rounded(.down)
    }

    static func smooth(_ x: Double) -> Double {
        let c = min(max(x, 0), 1)
        return c * c * (3 - 2 * c)
    }

    /// 0 open … 1 shut. A blink every ~3–6 s, now and then a double.
    static func blink(_ t: Double) -> Double {
        let slot = 4.5
        let k = Int((t / slot).rounded(.down))
        let local = t - Double(k) * slot
        let at = 0.4 + rand(k, 1) * 1.5
        var c = max(0, 1 - abs(local - at) / 0.075)
        if rand(k, 2) > 0.78 { c = max(c, 1 - abs(local - at - 0.24) / 0.075) }
        return c
    }

    /// Where idle eyes wander: a new target every ~2.6 s, eased in.
    static func glance(_ t: Double) -> CGPoint {
        let slot = 2.6
        let k = Int((t / slot).rounded(.down))
        func target(_ k: Int) -> CGPoint {
            rand(k, 3) < 0.35 ? .zero : CGPoint(x: rand(k, 4) * 2 - 1, y: (rand(k, 5) * 2 - 1) * 0.6)
        }
        let p = smooth((t - Double(k) * slot) / 0.22)
        let a = target(k - 1), b = target(k)
        return CGPoint(x: a.x + (b.x - a.x) * p, y: a.y + (b.y - a.y) * p)
    }

    /// A tail wag now and then: a damped swing every few seconds.
    static func wag(_ t: Double) -> Double {
        let slot = 3.4
        let k = Int((t / slot).rounded(.down))
        guard rand(k, 9) > 0.3 else { return 0 }
        let u = t - Double(k) * slot - rand(k, 10) * 1.6
        guard u >= 0, u < 1.1 else { return 0 }
        return sin(u * 18) * exp(-u * 3) * 14
    }

    /// One hop: anticipation squash → airborne stretch → landing squash.
    static func hop(_ u: Double, duration d: Double = 0.62) -> (height: Double, squash: Double) {
        guard u >= 0, u < d else { return (0, 0) }
        let crouch = d * 0.19, air = d * 0.65
        if u < crouch { return (0, sin(u / crouch * .pi) * 0.55) }
        if u < crouch + air {
            let v = (u - crouch) / air
            let h = sin(v * .pi)
            return (h, -0.35 * (1 - h) - 0.12)
        }
        return (0, sin((u - crouch - air) / (d - crouch - air) * .pi) * 0.7)
    }

    /// Phase inside the current hop, if one is due. Idle pets hop now and then;
    /// an excited pet bounces on the spot; "done" gives a little bounce.
    static func hopPhase(_ t: Double, mood: PetMood) -> Double? {
        switch mood {
        case .excited:
            return t.truncatingRemainder(dividingBy: 0.95)
        case .done:
            return t.truncatingRemainder(dividingBy: 2.2)
        case .needsYou:
            return t.truncatingRemainder(dividingBy: 1.15)
        case .idle:
            let slot = 6.5
            let k = Int((t / slot).rounded(.down))
            guard rand(k, 6) > 0.4 else { return nil }
            let u = t - Double(k) * slot - (1 + rand(k, 7) * 4)
            if u < 0 { return nil }
            // Sometimes two hops in a row.
            if rand(k, 8) > 0.7, u >= 0.7 { return u - 0.7 }
            return u
        default:
            return nil
        }
    }

    /// The pose at time `t`. `tapAge`/`moodAge` are seconds since the last tap
    /// and since the mood last changed.
    static func pose(t: Double, mood: PetMood, tapAge: Double = .infinity,
                     moodAge: Double = .infinity, finger: CGPoint? = nil, tilt: CGPoint = .zero,
                     petAge: Double = .infinity) -> PetPose {
        var p = PetPose()
        let period: Double = mood == .sleeping ? 5.2 : mood == .listening ? 2.8 : mood == .excited ? 1.6 : 2.4
        p.breath = sin(t * 2 * .pi / period)
        p.tail = wag(t)

        if mood == .done, moodAge < 0.75 {
            // The moment it lands: one big happy hop.
            let h = hop(moodAge, duration: 0.75)
            p.height = h.height
            p.squash = h.squash
        } else if let u = hopPhase(t, mood: mood) {
            let h = hop(u, duration: mood == .excited ? 0.7 : mood == .done ? 0.55 : mood == .needsYou ? 0.6 : 0.62)
            p.height = h.height * (mood == .done ? 0.55 : mood == .needsYou ? 0.5 : 1)
            p.squash = h.squash
        }

        // Jelly wobble after a poke: a damped spring.
        if tapAge < 1.2 {
            p.squash += exp(-tapAge * 6) * cos(tapAge * 24) * 0.85
            p.happyEyes = tapAge < 1.0
        }
        // A mood change lands with a small boing too.
        if moodAge < 0.8 { p.squash += exp(-moodAge * 7) * cos(moodAge * 20) * 0.45 }

        var look = finger ?? glance(t)
        look.x += tilt.x * 0.5
        look.y += tilt.y * 0.5
        p.lid = blink(t)

        switch mood {
        case .idle:
            break
        case .listening:
            p.pupil = 1
            look = finger ?? CGPoint(x: look.x * 0.25, y: -0.1)
            p.lid = min(p.lid, 0.6)
            p.perk = 0.2 + 0.05 * sin(t * 2)
            p.tilt = sin(t * 1.2) * 1.5
        case .thinking:
            let k = (t * 0.5).truncatingRemainder(dividingBy: 1)
            look = CGPoint(x: k < 0.5 ? 0.75 : -0.6, y: -0.85)
            p.tilt = sin(t * 1.3) * 4
        case .working:
            // Focus reads from the downward glance and a light squint in
            // drawEye — not from half-closed lids, which shrank to dots.
            look = CGPoint(x: sin(t * 2.2) * 0.8, y: 0.55)
            // Trotting in place: diagonal pairs alternate, the body bobs on each step.
            let step = sin(t * 2 * .pi * 2.4)
            p.feetA = max(0, step)
            p.feetB = max(0, -step)
            p.height = abs(step) * 0.05
            p.tail = sin(t * 2 * .pi * 2.4) * 9
        case .done:
            p.happyEyes = true
            if p.height > 0.25 { p.sprite = .hop }
        case .sleeping:
            p.sprite = .sleepy
            p.closedEyes = true
            p.squash += 0.05
        case .excited:
            p.pupil = 1.1
            look = CGPoint(x: look.x * 0.3, y: -0.2)
            if p.height > 0.2 { p.sprite = .hop }
        case .needsYou:
            // Bouncing toward you, eyes wide, until you look.
            p.pupil = 1.18
            look = finger ?? CGPoint(x: 0, y: 0.1)
            p.lid = min(p.lid, 0.5)
            p.forward = p.height
            p.perk = 0.6
            if p.height > 0.3 { p.sprite = .hop }
        }
        // Petted (stroked side to side): giggles. Eyes go ^^, the jelly
        // shakes with laughter, ears perk, feet patter, tail wags hard.
        // Fades out over ~1.4 s after the last stroke.
        if mood != .sleeping, petAge < 1.4 {
            let g = 1 - smooth(petAge / 1.4)
            p.giggle = g
            p.happyEyes = true
            p.closedEyes = false
            p.tilt += sin(t * 2 * .pi * 4.2) * 7 * g
            p.squash += sin(t * 2 * .pi * 6.5) * 0.22 * g
            p.height = max(p.height, abs(sin(t * 2 * .pi * 2.1)) * 0.07 * g)
            p.perk = max(p.perk, g)
            let step = sin(t * 2 * .pi * 5)
            p.feetA = max(p.feetA, max(0, step) * g)
            p.feetB = max(p.feetB, max(0, -step) * g)
            p.tail = sin(t * 2 * .pi * 3.4) * 18 * g
            look = .zero
        }
        if p.happyEyes || p.closedEyes { p.lid = 0 }
        p.look = CGPoint(x: max(-1, min(1, look.x)), y: max(-1, min(1, look.y)))
        if mood != .sleeping, mood != .excited, mood != .needsYou, p.squash > 0.5, tapAge < 0.4 { p.sprite = .squish }
        return p
    }
}

/// One rendered frame. Pure: same inputs, same pixels.
struct ArcaPetFrame: View {
    /// How far each glyph eye sits outward from the art's socket, as a fraction
    /// of the eye box width. 0.12 was the old wide set; -0.14 (B+, Min 11/3) sits closer.
    nonisolated(unsafe) static var eyeSpread: Double = -0.14
    /// Glyph eye size multiplier (1 = the original bead; 1.3 chosen by Min 11/3).
    nonisolated(unsafe) static var eyeScale: Double = 1.3

    let size: CGFloat
    let t: Double
    let mood: PetMood
    let pose: PetPose
    /// 0…1 live mic level — listening rings swell with it.
    var level: Double = 0
    var showsShadow = true
    var ornamentInk: Color? = nil

    var body: some View {
        let s = size
        let breathAmp = mood == .sleeping ? 0.035 : 0.022
        let sx = 1 + pose.squash * 0.14 - pose.breath * breathAmp * 0.6
        // Perked (listening, needs-you): stands a little taller, ears up.
        let sy = 1 - pose.squash * 0.14 + pose.breath * breathAmp + pose.perk * 0.035
        let lift = pose.height * s * 0.24
        let baseline = PetSprite.body.feet

        ZStack {
            if showsShadow {
                Ellipse()
                    .fill(RadialGradient(colors: [.black.opacity(0.55), .black.opacity(0)],
                                         center: .center, startRadius: 0, endRadius: s * 0.32))
                    .frame(width: s * 0.78 * (1 - pose.height * 0.4) * sx, height: s * 0.12)
                    .opacity(1 - pose.height * 0.55)
                    .offset(y: s * (baseline - 0.5))
            }

            ZStack {
                sprite(s)
                    .offset(y: (baseline - pose.sprite.feet) * s)
                eyes(s)
                    .offset(y: (baseline - pose.sprite.feet) * s)
                if pose.giggle > 0.01 {
                    blush(s)
                        .offset(y: (baseline - pose.sprite.feet) * s)
                }
            }
            .frame(width: s, height: s)
            .scaleEffect(x: sx, y: sy, anchor: UnitPoint(x: 0.5, y: baseline))
            .rotationEffect(.degrees(pose.tilt), anchor: UnitPoint(x: 0.5, y: baseline))
            .scaleEffect(1 + pose.forward * 0.08, anchor: UnitPoint(x: 0.5, y: baseline))
            .offset(y: -lift)

            if pose.giggle > 0.01 { hearts(s) }
            if mood == .thinking { thinkingDots(s) }
            if mood == .working { sparks(s) }
            if mood == .sleeping { zzz(s) }
        }
        .frame(width: s, height: s)
        .accessibilityHidden(true)
    }

    @ViewBuilder private func sprite(_ s: CGFloat) -> some View {
        if pose.movesParts {
            PetBodyParts(pose: pose).frame(width: s, height: s)
        } else {
            PetSprite.image(pose.sprite)
                .resizable()
                .interpolation(.high)
                .scaledToFit()
        }
    }

    private func eyes(_ s: CGFloat) -> some View {
        Canvas { ctx, _ in
            let boxes = pose.sprite.eyes
            // The art's sockets differ by ~25% (3/4 view); the glyph eyes are
            // one size, centered on each socket, so they read as a pair.
            let w = (boxes.l.width + boxes.r.width) / 2 * s
            let h = (boxes.l.height + boxes.r.height) / 2 * s
            for (f, side) in [(boxes.l, -1.0), (boxes.r, 1.0)] {
                let r = CGRect(x: f.midX * s - w / 2, y: f.midY * s - h / 2, width: w, height: h)
                // Min's B+ eyes: closer together, slightly lower than the art's sockets.
                drawEye(&ctx, r.offsetBy(dx: side * r.width * Self.eyeSpread, dy: r.height * 0.18), side: side)
            }
        }
        .frame(width: s, height: s)
    }

    /// Plain warm-white glyph eyes (the arca-eyes look): no pupils, all expression
    /// comes from shape. A soft glow makes them read as lit from inside the jelly.
    private func drawEye(_ ctx: inout GraphicsContext, _ r: CGRect, side: Double) {
        let white = Color(red: 1, green: 0.97, blue: 0.9)
        var glow = ctx
        glow.addFilter(.blur(radius: r.height * 0.16))
        func paint(_ path: Path, stroke: CGFloat? = nil) {
            if let lw = stroke {
                let st = StrokeStyle(lineWidth: lw, lineCap: .round)
                glow.stroke(path, with: .color(Color(red: 1, green: 0.85, blue: 0.6).opacity(0.7)), style: st)
                ctx.stroke(path, with: .color(white), style: st)
            } else {
                glow.fill(path, with: .color(Color(red: 1, green: 0.85, blue: 0.6).opacity(0.7)))
                ctx.fill(path, with: .color(white))
            }
        }

        if pose.happyEyes {
            var arc = Path()
            arc.move(to: CGPoint(x: r.midX - r.width * 0.28, y: r.midY + r.height * 0.3))
            arc.addQuadCurve(to: CGPoint(x: r.midX + r.width * 0.28, y: r.midY + r.height * 0.3),
                             control: CGPoint(x: r.midX, y: r.midY - r.height * 0.75))
            paint(arc, stroke: r.height * 0.24)
            return
        }
        if pose.closedEyes {
            // Asleep: heavy lids — a shallow downward curve whose outer end
            // droops lower than the inner one. A deep symmetric ‿ read as a smile.
            let inner = CGPoint(x: r.midX - side * r.width * 0.27, y: r.midY + r.height * 0.02)
            let outer = CGPoint(x: r.midX + side * r.width * 0.27, y: r.midY + r.height * 0.2)
            var arc = Path()
            arc.move(to: inner)
            arc.addQuadCurve(to: outer, control: CGPoint(x: r.midX, y: r.midY + r.height * 0.26))
            paint(arc, stroke: r.height * 0.15)
            return
        }
        if pose.lid > 0.85 {
            // The bottom of a blink: a flat line.
            var line = Path()
            line.move(to: CGPoint(x: r.midX - r.width * 0.26, y: r.midY))
            line.addLine(to: CGPoint(x: r.midX + r.width * 0.26, y: r.midY))
            paint(line, stroke: r.height * 0.18)
            return
        }

        let bright = pose.pupil > 1                    // listening / excited: taller, brighter
        let w = r.width * 0.58 * Self.eyeScale
        var h = w * (bright ? 1.75 : 1.5)
        if mood == .thinking { h *= 0.86 }             // slight squint, still a pill
        if mood == .working { h *= 0.9 }
        h = max(h, w * 1.15)                           // never a dot outside a blink
        h *= 1 - pose.lid                              // blink squashes to a line
        // Gaze moves the whole shape; feet stay put.
        let c = CGPoint(x: r.midX + pose.look.x * r.width * 0.26, y: r.midY + pose.look.y * r.height * 0.24)
        // A soft capsule; squashes cleanly into the blink line.
        let e = CGRect(x: c.x - w / 2, y: c.y - h / 2, width: w, height: h)
        let pill = Path(roundedRect: e, cornerRadius: min(w, h) / 2)
        if bright { glow.fill(pill, with: .color(.white.opacity(0.5))) }
        paint(pill)

        if mood == .excited, side > 0 {
            // A twinkle beside the eye.
            let k = 0.6 + 0.4 * sin(t * 9)
            let sc = CGPoint(x: e.maxX + w * 0.55, y: e.minY - h * 0.05), a = w * 0.45 * k, b = w * 0.08 * k
            var star = Path()
            star.move(to: CGPoint(x: sc.x, y: sc.y - a))
            star.addQuadCurve(to: CGPoint(x: sc.x + a, y: sc.y), control: CGPoint(x: sc.x + b, y: sc.y - b))
            star.addQuadCurve(to: CGPoint(x: sc.x, y: sc.y + a), control: CGPoint(x: sc.x + b, y: sc.y + b))
            star.addQuadCurve(to: CGPoint(x: sc.x - a, y: sc.y), control: CGPoint(x: sc.x - b, y: sc.y + b))
            star.addQuadCurve(to: CGPoint(x: sc.x, y: sc.y - a), control: CGPoint(x: sc.x - b, y: sc.y - b))
            paint(star)
        }
    }

    /// Soft pink cheeks under each eye while giggling.
    private func blush(_ s: CGFloat) -> some View {
        Canvas { ctx, _ in
            let boxes = pose.sprite.eyes
            var soft = ctx
            soft.addFilter(.blur(radius: s * 0.018))
            for (f, side) in [(boxes.l, -1.0), (boxes.r, 1.0)] {
                let c = CGPoint(x: (f.midX + side * f.width * (Self.eyeSpread + 0.22)) * s, y: (f.maxY + f.height * 0.5) * s)
                let r = CGRect(x: c.x - s * 0.055, y: c.y - s * 0.022, width: s * 0.11, height: s * 0.044)
                soft.fill(Path(ellipseIn: r), with: .color(Color(red: 1, green: 0.45, blue: 0.5).opacity(0.55 * pose.giggle)))
            }
        }
        .frame(width: s, height: s)
        .allowsHitTesting(false)
    }

    /// Little hearts popping up and drifting away while it giggles.
    private func hearts(_ s: CGFloat) -> some View {
        ZStack {
            ForEach(0..<4, id: \.self) { i in
                let p = (t / 1.1 + Double(i) / 4).truncatingRemainder(dividingBy: 1)
                let side: CGFloat = i % 2 == 0 ? 1 : -1
                Image(systemName: "heart.fill")
                    .font(.system(size: s * (0.06 + 0.02 * Double(i % 2)), weight: .bold))
                    .foregroundStyle(Color(red: 1, green: 0.55, blue: 0.5))
                    .opacity(sin(p * .pi) * pose.giggle)
                    .scaleEffect(0.5 + p * 0.7)
                    .rotationEffect(.degrees(Double(side) * (10 + p * 15)))
                    .offset(x: side * s * (0.26 + 0.06 * CGFloat(i / 2)) + sin(p * 9) * s * 0.02,
                            y: -s * (0.2 + p * 0.28))
            }
        }
        .allowsHitTesting(false)
    }

    private func thinkingDots(_ s: CGFloat) -> some View {
        HStack(spacing: s * 0.035) {
            ForEach(0..<3, id: \.self) { i in
                let b = max(0, sin((t * 4 - Double(i) * 0.7)))
                Circle()
                    #if os(iOS)
                    .fill((ornamentInk ?? ArcaTheme.ink).opacity(0.55 + b * 0.45))
                    #else
                    .fill(.white.opacity(0.55 + b * 0.45))
                    #endif
                    .frame(width: s * 0.045, height: s * 0.045)
                    .offset(y: -b * s * 0.03)
            }
        }
        .offset(x: s * 0.32, y: -s * 0.42)
    }

    private func sparks(_ s: CGFloat) -> some View {
        ZStack {
            ForEach(0..<3, id: \.self) { i in
                let p = (t / 1.4 + Double(i) / 3).truncatingRemainder(dividingBy: 1)
                Image(systemName: "sparkle")
                    .font(.system(size: s * 0.07, weight: .bold))
                    .foregroundStyle(Color(red: 1, green: 0.8, blue: 0.55).opacity(sin(p * .pi)))
                    .scaleEffect(0.6 + p * 0.6)
                    .offset(x: s * (0.3 + 0.1 * Double(i)) * (i == 1 ? -1 : 1), y: -s * (0.3 + p * 0.12))
            }
        }
    }

    private func zzz(_ s: CGFloat) -> some View {
        ZStack {
            ForEach(0..<3, id: \.self) { i in
                let p = (t / 3.6 + Double(i) / 3).truncatingRemainder(dividingBy: 1)
                Text("z")
                    .font(.system(size: s * (0.07 + p * 0.06), weight: .heavy, design: .rounded))
                    #if os(iOS)
                    .foregroundStyle((ornamentInk ?? ArcaTheme.ink).opacity(sin(p * .pi) * 0.8))
                    #else
                    .foregroundStyle(.white.opacity(sin(p * .pi) * 0.8))
                    #endif
                    .offset(x: s * (0.28 + p * 0.12 + sin(p * 6) * 0.02), y: -s * (0.12 + p * 0.3))
            }
        }
    }
}

/// The base body sprite cut into parts — feet and tail — each redrawn with its
/// own transform. The body is cut hard a feather's width past each seam and the
/// part fades in over that strip on top, so at rest the pieces add back up to
/// the original pixels and a moved part blends into the jelly. Measured on the
/// 640px art.
private struct PetBodyParts: View {
    let pose: PetPose

    private static let feetTop = 0.80, feather = 0.035
    private static let tailRect = CGRect(x: 0.865, y: 0.46, width: 0.135, height: 0.26)
    private static let tailRoot = CGPoint(x: 0.88, y: 0.60)

    var body: some View {
        Canvas { ctx, size in
            let s = size.width, f = Self.feather
            let img = ctx.resolve(PetSprite.image(.body).interpolation(.high))
            let full = CGRect(x: 0, y: 0, width: s, height: s)
            let tail = Self.tailRect.applying(CGAffineTransform(scaleX: s, y: s))
            let feetY = Self.feetTop * s

            ctx.drawLayer { l in
                l.draw(img, in: full)
                l.blendMode = .destinationOut
                l.fill(Path(CGRect(x: 0, y: feetY + f * s, width: s, height: s)), with: .color(.black))
                l.fill(Path(tail.offsetBy(dx: f * s, dy: 0)), with: .color(.black))
            }
            // Tail: swings around its root.
            ctx.drawLayer { l in
                let root = CGPoint(x: Self.tailRoot.x * s, y: Self.tailRoot.y * s)
                l.translateBy(x: root.x, y: root.y)
                l.rotate(by: .degrees(-pose.tail))
                l.translateBy(x: -root.x, y: -root.y)
                l.clip(to: Path(tail))
                l.draw(img, in: full)
                l.blendMode = .destinationIn
                l.fill(Path(full), with: .linearGradient(Gradient(colors: [.clear, .white]),
                    startPoint: CGPoint(x: tail.minX, y: 0), endPoint: CGPoint(x: tail.minX + f * s, y: 0)))
            }
            // Feet: the outer pair and the front foot step alternately. Columns
            // split in the gaps between feet.
            let columns: [(ClosedRange<Double>, Double)] = [(0...0.29, pose.feetA), (0.29...0.71, pose.feetB), (0.71...1, pose.feetA)]
            for (cols, lift) in columns {
                ctx.drawLayer { l in
                    l.translateBy(x: 0, y: -lift * s * 0.045)
                    l.clip(to: Path(CGRect(x: cols.lowerBound * s, y: feetY,
                                           width: (cols.upperBound - cols.lowerBound) * s, height: s)))
                    l.draw(img, in: full)
                    l.blendMode = .destinationIn
                    l.fill(Path(full), with: .linearGradient(Gradient(colors: [.clear, .white]),
                        startPoint: CGPoint(x: 0, y: feetY), endPoint: CGPoint(x: 0, y: feetY + f * s)))
                }
            }
        }
    }
}

/// The live pet: breathes, blinks, glances, hops, follows your finger and the
/// phone's tilt, squishes when poked. Pass `onTap`/`onLongPress` to make it a
/// button (home); leave them nil for a decorative pet (empty states, chat).
struct ArcaPet: View {
    var size: CGFloat = 168
    var mood: PetMood = .idle
    var level: Double = 0
    /// Small or static spots (avatars, lists) skip the clock entirely.
    var animated = true
    /// Desktop panels remain visible while another app owns focus.
    var desktopCompanion = false
    var onTap: (() -> Void)?
    var onLongPress: (() -> Void)?

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @State private var tapAt: Date?
    @State private var moodAt = Date.distantPast
    @State private var finger: CGPoint?
    @State private var pettedAt: Date?
    @State private var stroke = PetStroke()
    #if os(iOS)
    @State private var tilt = PetTilt()
    #endif

    private var interactive: Bool { onTap != nil || onLongPress != nil }

    var body: some View {
        Group {
            if animated && !reduceMotion {
                TimelineView(.animation(minimumInterval: frameInterval, paused: !desktopCompanion && scenePhase != .active)) { ctx in
                    frame(at: ctx.date)
                }
            } else {
                // Reduce Motion / static: a still pet with the right expression.
                frame(at: .distantPast, still: true)
            }
        }
        .frame(width: size, height: size)
        .contentShape(Circle().scale(0.8))
        .modifier(PetGestures(enabled: interactive, size: size,
                              onTap: poke, onLongPress: hold, finger: $finger,
                              onStroke: { x in if stroke.feed(x: x, at: .now, minTravel: size * 0.1) { pettedAt = .now } }))
        #if os(macOS)
        .onContinuousHover { phase in
            switch phase {
            case .active(let location):
                // Stroking side to side over any pet makes it giggle.
                if stroke.feed(x: location.x, at: .now, minTravel: size * 0.1) { pettedAt = .now }
                guard desktopCompanion else { return }
                finger = CGPoint(x: max(-1, min(1, (location.x - size / 2) / (size / 2))),
                                 y: max(-1, min(1, (location.y - size / 2) / (size / 2))))
            case .ended:
                stroke = PetStroke()
                finger = nil
            }
        }
        #endif
        .onChange(of: mood) { _, _ in moodAt = .now }
        #if os(iOS)
        .onAppear { if animated && interactive && !reduceMotion { tilt.start() } }
        .onDisappear { tilt.stop() }
        #endif
    }

    /// 30 fps resting, 60 while something is moving fast, 15 asleep.
    private var frameInterval: Double {
        if desktopCompanion { return 1 / 24 }
        if mood == .sleeping { return 1 / 15 }
        if mood == .listening || mood == .excited || mood == .working || mood == .needsYou || finger != nil { return 1 / 60 }
        if let tapAt, Date.now.timeIntervalSince(tapAt) < 1.2 { return 1 / 60 }
        if let pettedAt, Date.now.timeIntervalSince(pettedAt) < 1.4 { return 1 / 60 }
        return 1 / 30
    }

    private func frame(at date: Date, still: Bool = false) -> some View {
        let t = still ? 0 : date.timeIntervalSinceReferenceDate
        var tiltPoint = CGPoint.zero
        #if os(iOS)
        tiltPoint = tilt.point
        #endif
        var pose = PetLife.pose(t: t, mood: mood,
                                tapAge: tapAt.map { date.timeIntervalSince($0) } ?? .infinity,
                                moodAge: date.timeIntervalSince(moodAt),
                                finger: finger, tilt: tiltPoint,
                                petAge: pettedAt.map { date.timeIntervalSince($0) } ?? .infinity)
        if desktopCompanion && !still && mood == .idle {
            // Head tilt remains legible at menu-bar size; keep hops inside the band.
            pose.tilt += pose.look.x * 7 + sin(t * 1.7) * 2
            pose.height *= 0.25
        }
        if still { pose.lid = 0; pose.height = 0; pose.squash = mood == .sleeping ? 0.05 : 0; pose.breath = 0 }
        return ArcaPetFrame(size: size, t: t, mood: mood, pose: pose, level: level)
    }

    private func poke() {
        tapAt = .now
        #if os(iOS)
        UIImpactFeedbackGenerator(style: .soft).impactOccurred(intensity: 0.9)
        #endif
        onTap?()
    }

    private func hold() {
        #if os(iOS)
        UIImpactFeedbackGenerator(style: .heavy).impactOccurred()
        #endif
        onLongPress?()
    }
}

/// Detects petting: the pointer (or a finger) sweeping side to side over the
/// pet. Three direction changes, each after real travel, within 0.9 s = a pet.
struct PetStroke: Equatable {
    private var lastX: CGFloat?
    private var dir = 0
    private var anchorX: CGFloat = 0
    private var turns: [Date] = []

    /// Feed a pointer x; returns true while the movement counts as petting.
    mutating func feed(x: CGFloat, at now: Date, minTravel: CGFloat) -> Bool {
        defer { lastX = x }
        guard let lastX, abs(x - lastX) > 0.5 else { return false }
        let d = x > lastX ? 1 : -1
        if dir == 0 { dir = d; anchorX = lastX; return false }
        if d != dir {
            if abs(lastX - anchorX) >= minTravel { turns.append(now) }
            dir = d
            anchorX = lastX
        }
        turns.removeAll { now.timeIntervalSince($0) > 0.9 }
        return turns.count >= 3
    }
}

/// Tap / long-press / finger-follow, attached only to interactive pets.
private struct PetGestures: ViewModifier {
    let enabled: Bool
    let size: CGFloat
    let onTap: () -> Void
    let onLongPress: () -> Void
    @Binding var finger: CGPoint?
    var onStroke: (CGFloat) -> Void = { _ in }

    func body(content: Content) -> some View {
        if enabled {
            content
                // Hold decided first — two separate modifiers raced and the
                // hold was lost about half the time.
                .gesture(LongPressGesture(minimumDuration: 0.45)
                    .onEnded { _ in onLongPress() }
                    .exclusively(before: TapGesture().onEnded { onTap() }))
                // Eyes follow a finger dragged across the pet; the drag needs
                // 8pt of travel so a plain tap still reaches the tap gesture.
                .simultaneousGesture(DragGesture(minimumDistance: 8)
                    .onChanged { v in
                        onStroke(v.location.x)
                        finger = CGPoint(x: max(-1, min(1, (v.location.x - size / 2) / (size / 2))),
                                         y: max(-1, min(1, (v.location.y - size / 2) / (size / 2))))
                    }
                    .onEnded { _ in finger = nil })
                #if os(macOS)
                .arcaInteractiveCursor()
                #endif
        } else {
            content
        }
    }
}

#if os(iOS)
/// Device tilt → eye parallax. 20 Hz gravity, only while an interactive pet
/// is on screen.
@MainActor @Observable
final class PetTilt {
    var point: CGPoint = .zero
    @ObservationIgnored private let motion = CMMotionManager()

    func start() {
        guard motion.isDeviceMotionAvailable, !motion.isDeviceMotionActive else { return }
        motion.deviceMotionUpdateInterval = 1 / 20
        motion.startDeviceMotionUpdates(to: .main) { [weak self] data, _ in
            guard let self, let g = data?.gravity else { return }
            // Phone held upright reads gravity.y ≈ -0.75; centre on that.
            let p = CGPoint(x: max(-1, min(1, g.x * 2)), y: max(-1, min(1, (g.y + 0.75) * 2)))
            if abs(p.x - self.point.x) > 0.02 || abs(p.y - self.point.y) > 0.02 { self.point = p }
        }
    }

    func stop() { motion.stopDeviceMotionUpdates() }
}
#endif

/// The small round avatar beside ARCA's words. Static unless a caller supplies a pose.
struct ArcaPetAvatar: View {
    var size: CGFloat = 30
    var mood: PetMood = .idle
    var t: Double = 0
    var pose = PetPose()

    var body: some View {
        ArcaPetFrame(size: size * 0.8, t: t, mood: mood, pose: pose, showsShadow: false,
                     ornamentInk: Color(hex: 0x101113))
            .offset(y: size * 0.03)
            .frame(width: size, height: size)
            .background(LinearGradient(colors: [Color(red: 1, green: 246.0 / 255, blue: 238.0 / 255),
                                                        Color(red: 1, green: 221.0 / 255, blue: 194.0 / 255)],
                                       startPoint: .top, endPoint: .bottom), in: Circle())
            .overlay(Circle().strokeBorder(Color(red: 16.0 / 255, green: 17.0 / 255, blue: 19.0 / 255).opacity(0.07), lineWidth: 1))
            .shadow(color: Color(red: 16.0 / 255, green: 17.0 / 255, blue: 19.0 / 255).opacity(0.1), radius: 10, y: 3)
            .accessibilityHidden(true)
    }
}
