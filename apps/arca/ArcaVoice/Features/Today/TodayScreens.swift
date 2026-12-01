import SwiftUI
import ArcaVoiceKit

/// What one Today screen shows. Built from `TodayFlow` + `TodayLoad`, so the
/// three layout directions render identical content.
struct TodayFace: Equatable {
    enum Kind: Equatable { case card, done, empty, offline, notLinked, loading }
    var kind: Kind
    var title: String
    var button: String?
    var object: TodayObject?
    var stamp: String?
    var pose: TodayPetPose
    /// Shown only when the source reported a problem. Orange.
    var problem: String?
    var busy = false
    /// Cards still waiting after this one; only decides whether "later" shows.
    var remaining = 0

    static func make(flow: TodayFlow, load: TodayLoad) -> TodayFace {
        if let item = flow.current {
            var face = TodayFace(kind: .card, title: item.title, button: item.buttonTitle, object: item.object,
                                 stamp: item.object == .calendar ? item.dueAt.map(dayStamp) : item.stamp, pose: .offering)
            face.remaining = flow.remaining - 1
            switch flow.phase {
            case .working: face.busy = true; face.pose = .working
            case .failed(let reason):
                // The problem becomes the one message; the button becomes the fix.
                face.title = reason; face.problem = reason; face.pose = .worried
                // The one action becomes the fix, never a blind retry of the failed send.
                face.button = TodayText.fixRoute(for: reason) != nil ? L("연결 설정 열기", "Open connections") : L("다시 해 볼게요", "Try again")
            default: break
            }
            return face
        }
        if case .allDone(let handled, _) = flow.phase, handled > 0 {
            return TodayFace(kind: .done, title: L("오늘 일은 다 끝냈어요", "Today is all done"), pose: .celebrating)
        }
        switch load {
        case .loading:
            return TodayFace(kind: .loading, title: L("살펴보는 중이에요", "Looking around"), pose: .working)
        case .offline:
            return TodayFace(kind: .offline, title: L("연결이 끊겼어요", "Can't reach Arca"),
                             button: L("다시 시도", "Try again"), pose: .resting)
        case .notLinked:
            return TodayFace(kind: .notLinked, title: L("연결이 필요해요", "Link this device"),
                             button: L("설정 열기", "Open settings"), pose: .resting)
        case .ready, .clear:
            return TodayFace(kind: .empty, title: L("지금은 없어요", "Nothing right now"), pose: .resting)
        }
    }

    private static func dayStamp(_ d: Date) -> String {
        String(Calendar(identifier: .gregorian).component(.day, from: d))
    }

    /// Visible words on the screen, excluding the button. The script check reads this.
    var visibleWords: Int { TodayText.words(title) + 1 /* "Arca" */ }
}

enum TodayDirection: String, CaseIterable, Identifiable {
    /// Pet center stage, holding the object up to you.
    case hold
    /// The object rests large and tilted; the pet leans in from the side.
    case desk
    /// Big headline on top, the object floats as the hero, pet small beside it.
    case stage
    var id: String { rawValue }
}

/// One screen. `compact` = iPhone; otherwise the Mac layout (message column
/// plus object stage, not a stretched phone).
struct TodayScreen: View {
    let face: TodayFace
    var direction: TodayDirection = .hold
    var compact = true
    var still = false
    var onPrimary: () -> Void = {}
    var onLater: (() -> Void)?

    var body: some View {
        GeometryReader { geo in
            ZStack {
                TodayBackdrop(focus: glowFocus, glow: face.kind == .done ? 1.35 : face.problem != nil ? 0.7 : 1, frozen: still)
                if compact { phone(geo.size) } else { mac(geo.size) }
            }
        }
        .environment(\.colorScheme, .dark)
    }

    private var glowFocus: UnitPoint {
        if !compact { return UnitPoint(x: 0.68, y: 0.5) }
        switch direction {
        case .hold: return UnitPoint(x: 0.5, y: 0.4)
        case .desk: return UnitPoint(x: 0.5, y: 0.6)
        case .stage: return UnitPoint(x: 0.45, y: 0.62)
        }
    }

    // MARK: Pieces

    private func title(_ size: CGFloat, align: TextAlignment = .leading) -> some View {
        Text(face.title)
            .font(TodayStyle.font(size, heavy: true))
            .tracking(-size * 0.02)
            .foregroundStyle(face.problem == nil ? TodayStyle.paper : TodayStyle.orange)
            .multilineTextAlignment(align)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityAddTraits(.isHeader)
            .accessibilityIdentifier("today.title")
    }

    private var brand: some View {
        Text("Arca").font(TodayStyle.font(17, heavy: true)).foregroundStyle(TodayStyle.paper.opacity(0.85))
    }

    @ViewBuilder private func actions(maxWidth: CGFloat = .infinity, align: HorizontalAlignment = .center) -> some View {
        VStack(alignment: align, spacing: 4) {
            if let button = face.button {
                Button(action: onPrimary) {
                    HStack(spacing: 10) {
                        if face.busy { ProgressView().controlSize(.small).tint(TodayStyle.onOrange) }
                        Text(face.busy ? L("확인하는 중", "Checking") : button)
                    }
                }
                .buttonStyle(TodayButtonStyle(busy: face.busy))
                .disabled(face.busy)
                .accessibilityIdentifier("today.primary")
            }
            if let onLater, face.kind == .card, face.remaining > 0 {
                Button(L("나중에", "Later"), action: onLater)
                    .buttonStyle(TodayQuietButtonStyle(leading: align == .leading))
                    .disabled(face.busy)
                    .accessibilityIdentifier("today.later")
            }
        }
        .frame(maxWidth: maxWidth)
    }

    private var heldObject: TodayObject? { face.kind == .card ? face.object : nil }

    // MARK: Phone 390×844

    @ViewBuilder private func phone(_ size: CGSize) -> some View {
        let petMax = min(size.width * 0.8, 320)
        VStack(alignment: direction == .desk ? .center : .leading, spacing: 0) {
            HStack { brand; Spacer() }.frame(height: 44)
            switch direction {
            case .hold:
                Spacer(minLength: 8)
                TodayPet(size: petMax, pose: face.pose, object: heldObject, stamp: face.stamp, still: still)
                    .frame(maxWidth: .infinity)
                Spacer(minLength: 20)
                title(38)
            case .desk:
                Spacer(minLength: 8)
                title(36, align: .center).frame(maxWidth: .infinity)
                Spacer(minLength: 12)
                TodayPet(size: heldObject == nil ? petMax : petMax * 0.82, pose: face.pose, object: heldObject,
                         stamp: face.stamp, hold: .peek, still: still)
                    .padding(.bottom, heldObject == nil ? 0 : petMax * 0.32)
                    .frame(maxWidth: .infinity)
            case .stage:
                title(48).padding(.top, 20)
                Spacer(minLength: 0)
                TodayPet(size: heldObject == nil ? petMax : petMax * 0.86, pose: face.pose, object: heldObject,
                         stamp: face.stamp, hold: .overhead, still: still)
                    .padding(.top, heldObject == nil ? 0 : petMax * 0.4)
                    .frame(maxWidth: .infinity)
            }
            Spacer(minLength: 24)
            actions()
        }
        .padding(.horizontal, 24).padding(.top, 8).padding(.bottom, 12)
    }

    // MARK: Mac 1280×800: message column plus object stage

    /// One composition: the message column and the pet share a centre line,
    /// with equal outer margins. The CTA is capped to the headline measure.
    private func mac(_ size: CGSize) -> some View {
        let margin: CGFloat = 96
        let textW: CGFloat = 420
        let pet = min(size.height * 0.72, size.width - margin * 2 - textW - 40)
        return ZStack(alignment: .topLeading) {
            HStack { brand; Spacer() }.frame(height: 44).padding(.horizontal, margin).padding(.top, 24)
            HStack(alignment: .center, spacing: 40) {
                VStack(alignment: .leading, spacing: 0) {
                    title(direction == .stage ? 64 : 58)
                    actions(maxWidth: 340, align: .leading).padding(.top, 36)
                }
                .frame(width: textW, alignment: .leading)
                Spacer(minLength: 0)
                Group {
                    switch direction {
                    case .hold:
                        TodayPet(size: pet * 0.86, pose: face.pose, object: heldObject, stamp: face.stamp, still: still)
                    case .desk:
                        TodayPet(size: heldObject == nil ? pet * 0.86 : pet * 0.7, pose: face.pose, object: heldObject,
                                 stamp: face.stamp, hold: .peek, still: still)
                            .padding(.bottom, heldObject == nil ? 0 : pet * 0.26)
                    case .stage:
                        TodayPet(size: heldObject == nil ? pet * 0.86 : pet * 0.64, pose: face.pose, object: heldObject,
                                 stamp: face.stamp, hold: .overhead, still: still)
                            .padding(.top, heldObject == nil ? 0 : pet * 0.36)
                    }
                }
                .frame(width: pet, height: pet)
            }
            .padding(.horizontal, margin)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}
