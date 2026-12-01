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

/// The Today pet: generated poses of one base character (`TodayArt.xcassets`,
/// made from the app pet as identity reference; see `art/` in the project
/// folder). Translucent orange jelly, soft nub horns, eyes only: a `>` on the
/// left and a 1.5x pill on the right, the same geometry in every pose.
///
/// Each task type has its own composite so the paws actually hold the object.
/// Life on top of the still art is a pure function of time: breathing squash,
/// a slow blink, a glow pulse and, when done, a hop. Reduce Motion is still.
struct TodayPet: View {
    var size: CGFloat = 220
    var pose: TodayPetPose = .offering
    var object: TodayObject?
    /// Kept for call sites; the art carries its own object detail.
    var stamp: String?
    var hold: TodayHold = .chest
    /// Freezes time for renders.
    var still = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Group {
            if still || reduceMotion {
                frame(t: 1.3, still: true)
            } else {
                TimelineView(.animation(minimumInterval: 1 / 30)) { ctx in
                    frame(t: ctx.date.timeIntervalSinceReferenceDate, still: false)
                }
            }
        }
        .frame(width: size, height: size)
        .accessibilityElement()
        .accessibilityLabel("Arca")
    }

    /// The art for this pose and object.
    var artName: String {
        let held: String? = switch object {
        case .letter: "Letter"
        case .card: "Card"
        case .calendar: "Calendar"
        case .documents: "Claim"
        case nil: nil
        }
        switch pose {
        // A failed card keeps its object, held a little lower: the pet is sorry, the task is still there.
        case .worried: return held.map { "TodayPetWorry\($0)" } ?? "TodayPetConcerned"
        case .celebrating: return "TodayPetDone"
        case .resting: return "TodayPetOffline"
        case .offering, .working: return held.map { "TodayPet\($0)" } ?? "TodayPetDone"
        }
    }

    private func frame(t: Double, still: Bool) -> some View {
        let m = TodayPetMotion(t: t, pose: pose, still: still)
        let s = size
        // Feet sit at 86% of the art square.
        let feet: CGFloat = 0.86
        return ZStack {
            // Contact shadow under the feet plus a faint orange spill from the jelly.
            Ellipse().fill(TodayStyle.orange.opacity(0.2 * m.glow))
                .frame(width: s * 0.78, height: s * 0.1).blur(radius: s * 0.05)
                .offset(y: s * (feet - 0.5) + s * 0.02)
            Ellipse().fill(.black.opacity(0.5))
                .frame(width: s * 0.62 * (1 - m.lift * 0.45), height: s * 0.05).blur(radius: s * 0.02)
                .offset(y: s * (feet - 0.5) + s * 0.01)

            ZStack {
                Image(artName).resizable().interpolation(.high).scaledToFit()
                    .frame(width: s, height: s)
                    // Glow pulse: the jelly brightens from inside.
                    .overlay {
                        Image(artName).resizable().interpolation(.high).scaledToFit().frame(width: s, height: s)
                            .blendMode(.screen).opacity(max(0, m.glow - 1) * 0.9)
                    }
                if m.lid > 0.02 { lids(m.lid, s) }
            }
            .scaleEffect(x: m.sx, y: m.sy, anchor: UnitPoint(x: 0.5, y: feet))
            .rotationEffect(.degrees(m.tilt), anchor: UnitPoint(x: 0.5, y: feet))
            .offset(y: -m.lift * s * 0.16)

        }
        .frame(width: s, height: s)
    }

    /// A blink: soft jelly-coloured lids sweep down over the two eyes only.
    /// The eye shapes themselves never change.
    private func lids(_ k: Double, _ s: CGFloat) -> some View {
        let top: CGFloat = 0.37, bottom: CGFloat = 0.53
        let h = (bottom - top) * CGFloat(k)
        return ZStack(alignment: .top) {
            ForEach([0.335, 0.555], id: \.self) { cx in
                RoundedRectangle(cornerRadius: s * 0.03)
                    .fill(LinearGradient(colors: [Color(red: 0.98, green: 0.45, blue: 0.13), Color(red: 1, green: 0.55, blue: 0.18)],
                                         startPoint: .top, endPoint: .bottom))
                    .frame(width: s * 0.17, height: max(1, s * h))
                    .position(x: s * cx, y: s * (top + h / 2))
                    .blur(radius: s * 0.004)
            }
        }
        .frame(width: s, height: s)
        .allowsHitTesting(false)
    }
}

/// Body language at one instant. Pure function of time and pose. The art
/// already carries each pose, so motion stays small: breathe, blink, glow.
struct TodayPetMotion {
    var sx: CGFloat = 1
    var sy: CGFloat = 1
    var lift: CGFloat = 0
    var tilt: Double = 0
    /// 0 open … 1 shut. Never used on art whose eyes are already closed.
    var lid: Double = 0
    var happy = false
    /// 1 = the art's own glow; above 1 brightens it from inside.
    var glow: Double = 1

    init(t: Double, pose: TodayPetPose, still: Bool) {
        happy = pose == .celebrating
        if still { return }
        let breath = sin(t * 2 * .pi / 3.4)
        switch pose {
        case .offering:
            sx = 1 - breath * 0.012; sy = 1 + breath * 0.02
            lid = PetLife.blink(t)
            glow = 1 + max(0, breath) * 0.06
        case .working:
            let pulse = sin(t * 2 * .pi / 0.9)
            sx = 1 + pulse * 0.018; sy = 1 - pulse * 0.022
            glow = 1 + (pulse + 1) * 0.08
        case .worried:
            // A slow, low sigh; the concerned art already droops.
            sx = 1 - breath * 0.006; sy = 1 + breath * 0.01
            lid = PetLife.blink(t * 0.7)
        case .celebrating:
            let hop = PetLife.hop(t.truncatingRemainder(dividingBy: 1.8), duration: 0.7)
            lift = CGFloat(hop.height)
            sx = 1 + CGFloat(hop.squash) * 0.12; sy = 1 - CGFloat(hop.squash) * 0.12
            glow = 1.04 + max(0, breath) * 0.04
        case .resting:
            sx = 1 - breath * 0.02; sy = 1 + breath * 0.03
        }
    }
}
