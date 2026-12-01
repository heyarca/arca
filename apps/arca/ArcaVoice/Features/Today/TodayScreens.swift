import SwiftUI
import ArcaVoiceKit

/// What one Today screen shows. Built from `TodayFlow` + `TodayLoad`.
struct TodayFace: Equatable {
    enum Kind: Equatable { case card, done, empty, offline, notLinked, loading }
    var kind: Kind
    var title: String
    var button: String?
    var object: TodayObject?
    var pose: TodayPetPose
    /// Set only when the source reported a problem. The title already says it.
    var problem: String?
    var busy = false
    /// Cards still waiting after this one; only decides whether "later" shows.
    var remaining = 0
    /// Decision facts for the Mac panel (recipient, attachment, amount, deadline).
    var facts: [TodayFact] = []

    static func make(flow: TodayFlow, load: TodayLoad) -> TodayFace {
        if let item = flow.current {
            var face = TodayFace(kind: .card, title: item.title, button: item.buttonTitle, object: item.object,
                                 pose: .offering, facts: item.facts)
            face.remaining = flow.remaining - 1
            switch flow.phase {
            case .working:
                face.busy = true; face.pose = .working
            case .failed(let reason):
                // The problem becomes the one message; the button becomes the fix,
                // never a blind retry of the failed send.
                face.title = reason; face.problem = reason; face.pose = .worried
                face.button = TodayText.fixRoute(for: reason) != nil ? L("연결 설정 열기", "Open connections") : L("다시 해 볼게요", "Try again")
            default:
                break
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

    /// Visible words on the phone screen, excluding the button: the title plus "Arca".
    var visibleWords: Int { TodayText.words(title) + 1 }
    /// The Mac panel also shows the fact labels and values.
    var visibleWordsMac: Int { visibleWords + facts.reduce(0) { $0 + TodayText.words($1.label) + TodayText.words($1.value) } }
}

/// One Today screen. `compact` = iPhone full screen. Otherwise the Mac panel,
/// which sits inside the Actions pane (sidebar and toolbar stay visible).
struct TodayScreen: View {
    let face: TodayFace
    var compact = true
    var still = false
    var onPrimary: () -> Void = {}
    var onLater: (() -> Void)?
    var onClose: (() -> Void)?

    var body: some View {
        Group {
            if compact { phone } else { mac }
        }
        .environment(\.colorScheme, .dark)
    }

    // MARK: Pieces

    private func title(_ size: CGFloat, align: TextAlignment = .leading) -> some View {
        Text(face.title)
            .font(TodayStyle.font(size, heavy: true))
            .tracking(-size * 0.02)
            .foregroundStyle(face.problem == nil ? TodayStyle.paper : TodayStyle.orange)
            .multilineTextAlignment(align)
            .lineLimit(3)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityAddTraits(.isHeader)
            .accessibilityIdentifier("today.title")
    }

    private var brand: some View {
        Text("Arca").font(TodayStyle.font(17, heavy: true)).foregroundStyle(TodayStyle.paper.opacity(0.85))
    }

    private var showsLater: Bool { onLater != nil && face.kind == .card && face.remaining > 0 }

    @ViewBuilder private var primary: some View {
        if let button = face.button {
            Button(action: onPrimary) {
                HStack(spacing: 10) {
                    if face.busy { ProgressView().controlSize(.small).tint(TodayStyle.onOrange) }
                    Text(face.busy ? L("확인하는 중", "Checking") : button)
                }
            }
            .buttonStyle(TodayButtonStyle(busy: face.busy))
            .disabled(face.busy)
            .keyboardShortcut(.defaultAction)
            .accessibilityIdentifier("today.primary")
        }
    }

    @ViewBuilder private func later(leading: Bool) -> some View {
        if showsLater, let onLater {
            Button(L("나중에", "Later"), action: onLater)
                .buttonStyle(TodayQuietButtonStyle(leading: leading))
                .disabled(face.busy)
                .keyboardShortcut(.cancelAction)
                .accessibilityIdentifier("today.later")
        }
    }

    private func closeButton(_ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: "xmark").font(.system(size: 15, weight: .bold))
                .foregroundStyle(TodayStyle.mute)
                .frame(width: 44, height: 44)
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(L("닫기", "Close"))
        .accessibilityIdentifier("today.close")
    }

    // MARK: Phone 390×844

    /// The hero (pet with its object) and the one line form a single group
    /// that sits just above the CTA; empty space goes to the top only.
    private var phone: some View {
        GeometryReader { geo in
            let pet = min(geo.size.width - 40, 370)
            ZStack {
                TodayBackdrop(focus: UnitPoint(x: 0.5, y: 0.5),
                              glow: face.kind == .done ? 1.3 : face.problem != nil ? 0.6 : 1, frozen: still)
                VStack(alignment: .center, spacing: 0) {
                    HStack {
                        brand
                        Spacer()
                        if let onClose { closeButton(onClose).padding(.trailing, -10) }
                    }
                    .frame(height: 44)
                    Spacer(minLength: 0)
                    // One group: the hero and its line, centred in the space above the CTA.
                    VStack(alignment: .center, spacing: 4) {
                        TodayPet(size: pet, pose: face.pose, object: face.kind == .card ? face.object : nil, still: still)
                        title(34, align: .center).frame(maxWidth: .infinity)
                    }
                    Spacer(minLength: 24).frame(maxHeight: 56)
                    primary
                    later(leading: false).frame(maxWidth: .infinity).padding(.top, 4)
                    if !showsLater { Color.clear.frame(height: 52) }
                }
                .padding(.horizontal, 24).padding(.top, 8).padding(.bottom, 20)
                .frame(width: geo.size.width)
            }
        }
    }

    // MARK: Mac panel inside the Actions pane

    /// A Mac surface inside the Tasks pane: no card-in-card. The pane itself
    /// is the canvas; the pet stands on the left of a centred row, the message,
    /// facts and actions on the right. Return = primary, Esc = later; the
    /// close button only leaves Today (it never skips a card).
    private var mac: some View {
        GeometryReader { geo in
            let w = min(geo.size.width - 96, 920)
            let pet = min(w * 0.42, geo.size.height * 0.6, 380)
            ZStack {
                TodayBackdrop(focus: UnitPoint(x: 0.36, y: 0.5),
                              glow: face.kind == .done ? 1.25 : face.problem != nil ? 0.6 : 1, frozen: still)
                HStack(alignment: .center, spacing: 48) {
                    TodayPet(size: pet, pose: face.pose, object: face.kind == .card ? face.object : nil, still: still)
                    VStack(alignment: .leading, spacing: 0) {
                        title(40)
                        if !face.facts.isEmpty && face.problem == nil {
                            factsList.padding(.top, 22)
                        }
                        HStack(spacing: 16) {
                            primary.frame(width: 260)
                            later(leading: true)
                        }
                        .padding(.top, 30)
                        if face.button != nil {
                            Text(showsLater ? L("Return 승인 · Esc 나중에", "Return to approve · Esc for later")
                                            : L("Return 승인", "Return to approve"))
                                .font(TodayStyle.font(12)).foregroundStyle(TodayStyle.paper.opacity(0.45))
                                .padding(.top, 10)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(width: w)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                if let onClose {
                    closeButton(onClose)
                        .keyboardShortcut("w", modifiers: .command)
                        .help(L("할 일 목록으로", "Back to the task list"))
                        .padding(12)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
                }
            }
        }
    }

    private var factsList: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(face.facts.enumerated()), id: \.offset) { _, fact in
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    Text(fact.label).font(TodayStyle.font(13)).foregroundStyle(TodayStyle.paper.opacity(0.5))
                        .frame(width: 72, alignment: .leading)
                    Text(fact.value).font(TodayStyle.font(15)).foregroundStyle(TodayStyle.paper.opacity(0.9))
                        .lineLimit(1).truncationMode(.middle)
                        .textSelection(.enabled)
                }
                .accessibilityElement(children: .combine)
            }
        }
        .accessibilityIdentifier("today.facts")
    }
}
