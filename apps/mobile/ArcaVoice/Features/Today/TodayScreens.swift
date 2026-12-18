import SwiftUI
import ArcaVoiceKit

/// What one Today screen shows. Built from `TodayFlow` + `TodayLoad`.
struct TodayFace: Equatable {
    enum Kind: Equatable { case card, done, empty, offline, notLinked, loading }
    var kind: Kind
    /// Small header ("오늘 할 일" / "다 끝났어요").
    var header: String
    /// The one big line: what to do now, or the problem.
    var lead: String
    var chip: TodayChip?
    var hero: TodayHero.Kind?
    var object: TodayObject?
    var caption = ""
    var sub = ""
    var button: String?
    var pose: TodayPetPose = .offering
    /// Set only when the source reported a problem; `lead` already says it.
    var problem: String?
    var busy = false
    var position = 0
    var total = 0
    /// Chips of the cards already confirmed, collecting at the top.
    var done: [TodayChip] = []
    var facts: [TodayFact] = []
    var options: [TodayOption] = []
    var chosen: String?
    var itemTitle = ""
    var details: [TodayDetail] = []
    /// Chips of the cards still waiting after this one (grey discs in the chip row).
    var upcoming: [TodayChip] = []
    /// The next card's hero, peeking in from the right edge like the reference carousel.
    var nextHero: TodayHero.Kind?

    var showsLater: Bool { kind == .card && total - position > 1 }
    /// The sheet's title pill: the default button label (the action), like the reference.
    var sheetTitle = ""

    static func make(flow: TodayFlow, load: TodayLoad) -> TodayFace {
        let done = flow.items.filter { flow.handled.contains($0.id) }.map(\.chip)
        if let item = flow.current {
            var face = TodayFace(kind: .card, header: L("오늘 할 일", "Today's work"), lead: item.lead.isEmpty ? item.title : item.lead,
                                 chip: item.chip, hero: hero(for: item), object: item.object,
                                 caption: item.caption.isEmpty ? item.title : item.caption, sub: item.sub,
                                 button: flow.buttonTitle, position: flow.index, total: flow.items.count,
                                 done: done, facts: item.facts, options: item.options, chosen: flow.chosen,
                                 itemTitle: item.title, details: item.details)
            face.sheetTitle = item.options.isEmpty ? face.caption : item.buttonTitle
            let later = flow.items.dropFirst(flow.index + 1)
            face.upcoming = later.map(\.chip)
            face.nextHero = later.first.map(hero(for:))
            switch flow.phase {
            case .working:
                face.busy = true; face.pose = .working
            case .failed(let reason):
                // The problem becomes the one line; the button becomes the fix.
                face.lead = reason; face.problem = reason; face.pose = .worried
                face.button = TodayText.fixRoute(for: reason) != nil ? L("연결 설정 열기", "Open connections") : L("다시 해 볼게요", "Try again")
            case .unconfirmed(let reason):
                // Delivery unknown: the only action is to go and check. No resend.
                face.lead = reason; face.problem = reason; face.pose = .worried
                face.button = L("보낸 내역 확인하기", "Check what went out")
            default:
                break
            }
            return face
        }
        if case .allDone(let handled, let handedOff) = flow.phase, handled == 0, handedOff > 0 {
            // Only opened elsewhere: nothing was confirmed here, so never claim the day is clear.
            return TodayFace(kind: .empty, header: L("오늘 할 일", "Today's work"),
                             lead: L("\(handedOff)개는 열어 뒀어요", "\(handedOff) opened elsewhere"),
                             caption: L("거기서 마저 끝내 주세요", "Finish them where they opened"), pose: .resting)
        }
        if case .allDone(let handled, _) = flow.phase, handled > 0, load == .offline || load == .notLinked {
            // Local cards are done but the Mac mini didn't answer: don't claim a clear day.
            return TodayFace(kind: .offline, header: L("\(handled)개 처리했어요", "\(handled) handled"),
                             lead: L("Mac mini 확인이 남았어요", "Your Mac mini didn't answer"),
                             caption: L("연결되면 다시 볼게요", "I will check once it's back"),
                             button: L("다시 시도", "Try again"), pose: .resting, done: done)
        }
        if case .allDone(let handled, _) = flow.phase, handled > 0 {
            return TodayFace(kind: .done, header: L("다 끝났어요", "All done"),
                             lead: L("\(handled)개 처리했어요", "\(handled) things handled"),
                             hero: .folder(flow.items.filter { flow.handled.contains($0.id) }.map { TodayText.paperName($0) }),
                             caption: L("지금은 할 게 없어요", "Nothing else needs you"),
                             sub: L("저녁에 다시 볼게요", "I will look again this evening"),
                             button: L("오늘 요약 보기", "Read today's summary"), pose: .celebrating, done: done)
        }
        switch load {
        case .loading:
            return TodayFace(kind: .loading, header: L("오늘 할 일", "Today's work"), lead: L("살펴보는 중이에요", "Looking around"), pose: .working)
        case .offline:
            return TodayFace(kind: .offline, header: L("오늘 할 일", "Today's work"), lead: L("연결이 끊겼어요", "Can't reach Arca"),
                             caption: L("Mac mini에 닿지 않아요", "Your Mac mini is out of reach"), sub: "",
                             button: L("다시 시도", "Try again"), pose: .resting)
        case .notLinked:
            return TodayFace(kind: .notLinked, header: L("오늘 할 일", "Today's work"), lead: L("연결이 필요해요", "Link this device"),
                             button: L("설정 열기", "Open settings"), pose: .resting)
        case .ready, .clear:
            return TodayFace(kind: .empty, header: L("오늘 할 일", "Today's work"), lead: L("지금은 할 게 없어요", "Nothing right now"),
                             caption: L("저녁에 다시 볼게요", "I will look again this evening"), pose: .resting)
        }
    }

    /// The drawn hero for an item, with its real labels.
    static func hero(for item: TodayItem) -> TodayHero.Kind {
        switch item.chip {
        case .invite where item.options.count >= 2:
            return .times(item.options.prefix(3).map { o in
                o.parts.count == 3 ? (day: o.parts[0], date: o.parts[1], time: o.parts[2]) : (day: o.small, date: "", time: o.big)
            })
        case .clash:
            let l = item.labels
            return .clash(day: l.first ?? "", rows: [L("오후 2시", "2 PM"), L("3시", "3 PM"), L("4시", "4 PM"), L("5시", "5 PM")],
                          a: l.count > 1 ? l[1] : "", b: l.count > 2 ? l[2] : "", bSub: l.count > 3 ? l[3] : "")
        case .claim, .summary:
            return .folder(item.labels.isEmpty ? [item.caption] : item.labels)
        case .reply:
            return .envelope(item.labels.first ?? item.caption)
        case .invite:
            let d = item.dueAt ?? .now
            let cal = Calendar(identifier: .gregorian)
            let f = DateFormatter(); f.locale = Locale(identifier: L("ko_KR", "en_US")); f.setLocalizedDateFormatFromTemplate("EEE")
            let t = DateFormatter(); t.locale = Locale(identifier: L("ko_KR", "en_US")); t.setLocalizedDateFormatFromTemplate("jm")
            return .day(weekday: f.string(from: d), date: String(cal.component(.day, from: d)), time: t.string(from: d))
        }
    }

    /// Visible words on the phone screen, excluding the button and chip.
    var visibleWords: Int { [header, lead, caption, sub].reduce(0) { $0 + TodayText.words($1) } }
}

/// One Today screen. `compact` = iPhone. Otherwise the Mac layout inside the
/// Actions pane: object stage on the left, the decision sheet docked right.
struct TodayScreen: View {
    let face: TodayFace
    var compact = true
    var theme: TodayStyle.Theme = .light
    var still = false
    /// The sheet: options (or the facts) for the current card.
    var sheetOpen = false
    var onPrimary: () -> Void = {}
    var onOpenSheet: () -> Void = {}
    var onCloseSheet: () -> Void = {}
    var onChoose: (String) -> Void = { _ in }
    var onLater: (() -> Void)?
    var onClose: (() -> Void)?
    /// Mac: Return is armed only after the user has interacted with Today (a click,
    /// an option, or Tab). An auto-opened panel never acts on a stray Return.
    var returnArmed = true
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Group {
            if compact { phone } else { mac }
        }
        .environment(\.colorScheme, theme == .dark ? .dark : .light)
    }

    /// The button opens the sheet first when the card has something to show in
    /// it; the sheet's own button then runs the action.
    private var hasSheet: Bool { face.kind == .card && face.problem == nil && !face.options.isEmpty }
    /// Facts-only cards (summary/claim): tapping the object opens the detail card,
    /// which has no button of its own; the page button runs the action.
    /// Phone only: the Mac always shows the facts docked on the right.
    private var hasDetail: Bool { compact && face.kind == .card && face.problem == nil && face.options.isEmpty && !face.facts.isEmpty }

    // MARK: Shared pieces

    private var headerBlock: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(face.header).font(TodayStyle.font(28)).foregroundStyle(theme.ink)
                .accessibilityAddTraits(.isHeader)
            Text(face.lead).font(TodayStyle.font(28))
                .foregroundStyle(face.problem == nil ? theme.muted : TodayStyle.orange)
                .lineLimit(2).minimumScaleFactor(0.8)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier("today.title")
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// Done icons collect on the left; the current card's chip follows them.
    private var chipRow: some View {
        HStack(spacing: 8) {
            // Done icons collect on the left; while a task is open they shrink and tuck behind its chip.
            // Measured: full-size 44 pt discs, ≈ 5 pt apart, the chip right after them.
            HStack(spacing: 5) {
                // ponytail: shows the last 3 while a card is open; a '+N' marker if days run longer.
                ForEach(Array((face.kind == .card ? face.done.suffix(3) : face.done.suffix(6)).enumerated()), id: \.offset) { _, c in
                    TodayDoneIcon(chip: c)
                }
            }
            .padding(.trailing, face.done.isEmpty ? 0 : -3)
            .zIndex(0)
            if let chip = face.chip {
                HStack(spacing: 8) {
                    TodayGlyph(kind: chip.glyph, size: 18, solid: chip == .clash)
                    Text(chip.word).font(TodayStyle.font(15, medium: true))
                    // The one Arca orange accent on this screen (measured 8 pt dot).
                    Circle().fill(TodayStyle.orange).frame(width: 8, height: 8)
                }
                .foregroundStyle(theme == .dark ? TodayStyle.night : .white)
                .padding(.leading, 14).padding(.trailing, 18).frame(height: 43)
                .background(Capsule().fill(theme == .dark ? TodayStyle.paper : theme.ink))
                .accessibilityElement(children: .combine)
                .layoutPriority(1)
                .zIndex(1)
            }
            ForEach(Array(face.upcoming.prefix(2).enumerated()), id: \.offset) { _, c in
                Circle().fill(theme.ink.opacity(0.05)).frame(width: 44, height: 44)
                    .overlay(TodayGlyph(kind: c.glyph, size: 17, color: theme.ink.opacity(0.32)))
                    .accessibilityHidden(true)
            }
            Spacer(minLength: 0)
            if face.kind == .card, face.total > 1 {
                Text(L("\(face.position + 1)/\(face.total)", "\(face.position + 1) of \(face.total)"))
                    .font(TodayStyle.font(13)).foregroundStyle(theme.faint)
            }
        }
        .frame(height: 47)
    }

    /// The object, with the pet small and peeking from behind its top-right corner.
    private func heroStage(scale: CGFloat) -> some View {
        ZStack {
            TodayPet(size: 50, pose: face.pose, object: nil, still: still)
                .zIndex(0)
                // Peeks from behind the top-right edge: the lower body is hidden by the object, so it sits on it.
                .offset(x: 62, y: face.hero == nil ? 0 : face.chip == .clash ? -104 : face.kind == .done || face.chip == .claim ? -84 : -76)
                .opacity(sheetOpen ? 0.25 : 1)
            if let hero = face.hero {
                TodayHero(kind: hero)
                    .zIndex(1)
                    .id(face.itemTitle + face.caption)
                    .transition(reduceMotion ? .opacity : .asymmetric(insertion: .move(edge: .trailing).combined(with: .opacity),
                                                                      removal: .move(edge: .leading).combined(with: .opacity)))
            }
        }
        .frame(width: 188, height: 180)
        .scaleEffect(scale)
        .frame(width: 188 * scale + 60, height: 180 * scale)
    }

    private var captionBlock: some View {
        VStack(spacing: 6) {
            if !face.caption.isEmpty {
                Text(face.caption).font(TodayStyle.font(19)).foregroundStyle(theme.ink).lineLimit(2).minimumScaleFactor(0.8)
            }
            if !face.sub.isEmpty {
                Text(face.sub).font(TodayStyle.font(14)).foregroundStyle(theme.faint).lineLimit(1)
            }
            if !face.details.isEmpty {
                VStack(alignment: .leading, spacing: 13) {
                    ForEach(Array(face.details.prefix(3).enumerated()), id: \.offset) { _, d in
                        HStack(spacing: 8) {
                            TodayGlyph(kind: TodayGlyph.kind(for: d.symbol), size: 14)
                            Text(d.text).font(TodayStyle.font(13)).lineLimit(1)
                        }
                        .foregroundStyle(theme.faint)
                    }
                }
                .padding(.top, 14)
            }
        }
        .multilineTextAlignment(.center)
    }

    @ViewBuilder private var primaryButton: some View {
        if let button = face.button {
            // Cards with options or facts show them first; the action runs on the next tap.
            Button(action: (hasSheet || hasDetail) && !sheetOpen ? onOpenSheet : onPrimary) {
                HStack(spacing: 7) {
                    if face.busy {
                        ProgressView().controlSize(.small).tint(theme.onButton)
                    } else if let chip = face.chip, face.problem == nil {
                        TodayGlyph(kind: chip.glyph, size: 18, solid: chip == .clash)
                    } else if face.kind == .done {
                        TodayGlyph(kind: .book, size: 18)
                    }
                    Text(face.busy ? L("확인하는 중", "Checking") : button).lineLimit(2).minimumScaleFactor(0.8)
                }
            }
            .buttonStyle(TodayButtonStyle(theme: theme, busy: face.busy))
            .disabled(face.busy)
            .keyboardShortcut(sheetOpen || !returnArmed ? nil : .defaultAction)
            .accessibilityIdentifier("today.primary")
            .accessibilityHint(face.kind == .done ? L("할 일 목록을 열어요", "Opens your task list") : "")
        }
    }

    @ViewBuilder private func laterButton(leading: Bool) -> some View {
        if face.showsLater, let onLater {
            Button(L("나중에", "Later"), action: onLater)
                .buttonStyle(TodayQuietButtonStyle(theme: theme, leading: leading))
                .disabled(face.busy)
                .keyboardShortcut(sheetOpen ? nil : .cancelAction)
                .accessibilityIdentifier("today.later")
        }
    }

    // MARK: The sheet (phone: rises from the bottom; Mac: docked right)

    private var sheetContent: some View {
        VStack(spacing: 0) {
            HStack {
                HStack(spacing: 8) {
                    if let chip = face.chip {
                        TodayGlyph(kind: face.options.isEmpty ? .symbol("doc.fill") : chip.glyph, size: 19,
                                   color: face.options.isEmpty ? theme.faint : theme.ink)
                    }
                    Text(face.sheetTitle).font(TodayStyle.font(15)).lineLimit(1)
                }
                .foregroundStyle(theme.ink)
                .padding(.leading, 16).padding(.trailing, 18).frame(height: 46)
                .background(Capsule().fill(theme.pill))
                Spacer()
                if compact {
                    TodayCloseButton(theme: theme, action: onCloseSheet).keyboardShortcut(.cancelAction)
                }
            }
            .padding(.bottom, 14)
            if face.options.isEmpty {
                factsDetail
            } else {
                VStack(spacing: 0) {
                    ForEach(face.options) { o in
                        Button { onChoose(o.id) } label: {
                            VStack(spacing: 2) {
                                Text(o.small).font(TodayStyle.font(13)).foregroundStyle(theme.muted)
                                Text(o.big).font(TodayStyle.font(18)).foregroundStyle(theme.ink)
                            }
                            .frame(maxWidth: .infinity, minHeight: 79)
                            .padding(.vertical, 5)
                            .background {
                                if face.chosen == o.id {
                                    RoundedRectangle(cornerRadius: 24, style: .continuous).fill(theme.selected)
                                        .padding(.vertical, 5)
                                }
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(face.chosen == o.id ? .isSelected : [])
                        .accessibilityIdentifier("today.option.\(o.id)")
                    }
                }
            }
            // The summary card has no button of its own (as in the reference); its
            // action stays on the page button below it.
            if let button = face.button, !face.options.isEmpty {
                Spacer(minLength: 18).frame(maxHeight: 26)
                Button(action: onPrimary) {
                    Text(face.busy ? L("확인하는 중", "Checking") : button).lineLimit(1).minimumScaleFactor(0.8)
                }
                .buttonStyle(TodayButtonStyle(theme: theme, busy: face.busy, height: 57))
                .disabled(face.busy || (!face.options.isEmpty && face.chosen == nil))
                .keyboardShortcut(returnArmed ? .defaultAction : nil)
                .accessibilityIdentifier("today.sheet.primary")
            }
        }
        .padding(16)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(compact ? .isModal : [])
        .background(RoundedRectangle(cornerRadius: 30, style: .continuous).fill(theme.sheet))
        .compositingGroup()
        .shadow(color: .black.opacity(0.10), radius: 34, y: 14)
        .shadow(color: .black.opacity(0.05), radius: 4, y: 1)
    }

    /// The summary detail: the key number on a tinted panel, then rows.
    private var factsDetail: some View {
        VStack(spacing: 12) {
            if let key = face.facts.first {
                VStack(alignment: .leading, spacing: 6) {
                    Text(key.label).font(TodayStyle.font(13)).foregroundStyle(theme.muted)
                    Text(key.value).font(TodayStyle.font(26)).foregroundStyle(theme.ink).lineLimit(1).minimumScaleFactor(0.6)
                        .textSelection(.enabled)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(18)
                .background(RoundedRectangle(cornerRadius: 20, style: .continuous).fill(theme.page))
            }
            ForEach(Array(face.facts.dropFirst().prefix(2).enumerated()), id: \.offset) { _, f in
                HStack(spacing: 12) {
                    Circle().fill(theme.sheet).frame(width: 35, height: 35)
                        .shadow(color: .black.opacity(0.04), radius: 3, y: 1)
                        .overlay(TodayGlyph(kind: TodayGlyph.kind(for: f.symbol), size: 19, color: theme.ink.opacity(0.85)))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(f.value).font(TodayStyle.font(15)).foregroundStyle(theme.ink).lineLimit(1).truncationMode(.middle)
                            .textSelection(.enabled)
                        Text(f.label).font(TodayStyle.font(12)).foregroundStyle(theme.muted)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 14).frame(minHeight: 72)   // measured row ≈ 72 pt
                .background(RoundedRectangle(cornerRadius: 20, style: .continuous).fill(theme.page))
                .accessibilityElement(children: .combine)
            }
        }
        .accessibilityIdentifier("today.facts")
    }

    // MARK: Phone

    private var phone: some View {
        ZStack(alignment: .bottom) {
            theme.page.ignoresSafeArea()
            VStack(alignment: .leading, spacing: 0) {
                HStack {
                    // The pet's face stands in for the reference's avatar.
                    Image(TodayPet.avatarName).resizable().scaledToFit().frame(width: 34, height: 34)
                        .background(Circle().fill(.white)).clipShape(Circle())
                        .accessibilityLabel("Arca")
                    Spacer()
                    // "Later" sits where the reference has its menu, so the button keeps the measured bottom gap.
                    if face.showsLater { laterButton(leading: false) }
                    if let onClose { TodayCloseButton(theme: theme, label: L("할 일 목록으로", "Back to tasks"), action: onClose) }
                }
                .frame(height: 44)
                headerBlock.padding(.top, 16)
                chipRow.padding(.top, 13)
                Spacer(minLength: 12).frame(maxHeight: face.kind == .done ? 94 : face.chip == .clash ? 64 : 76)
                Group {
                    if hasDetail {
                        Button(action: onOpenSheet) { heroStage(scale: 1).contentShape(Rectangle()) }
                            .buttonStyle(.plain)
                            .accessibilityLabel(L("자세히 보기", "Show details"))
                    } else {
                        heroStage(scale: 1)
                    }
                }
                .frame(maxWidth: .infinity)
                    .overlay(alignment: .trailing) {
                        if let next = face.nextHero, face.kind == .card {
                            // The next card waits at the right edge, mostly off screen.
                            TodayHero(kind: next).scaleEffect(0.62).opacity(0.22).saturation(0.5)
                                .blur(radius: 4)
                                .rotationEffect(.degrees(10))
                                .offset(x: 120, y: 12)
                                .allowsHitTesting(false)
                                .accessibilityHidden(true)
                        }
                    }
                captionBlock.frame(maxWidth: .infinity).padding(.top, 26)
                Spacer(minLength: 20)
                // Measured: button bottom 47 pt above the screen edge. With the detail card open
                // the live copy is drawn above the dim (below), so this one only holds the space.
                primaryButton.opacity(sheetOpen && face.options.isEmpty ? 0 : 1)
                    .accessibilityHidden(sheetOpen)
            }
            .padding(.horizontal, 24).padding(.top, still ? 58 : 4).padding(.bottom, still ? 47 : 13)
            .clipped()
            .blur(radius: sheetOpen && !reduceMotion ? 5 : 0)
            .disabled(sheetOpen)
            .accessibilityHidden(sheetOpen)
            .overlay {
                if sheetOpen {
                    Color.black.opacity(0.07).ignoresSafeArea().onTapGesture(perform: onCloseSheet)
                        .accessibilityHidden(true)
                }
            }
            if sheetOpen && face.options.isEmpty {
                // Summary detail: a floating card mid-screen (measured: top 302 pt, 344 × 366 pt).
                // The action lives inside the card, so nothing competes with the key number.
                VStack(spacing: 0) {
                    Color.clear.frame(height: still ? 300 : 246)
                    sheetContent.padding(.horizontal, 24)
                    Spacer(minLength: 0)
                }
                .transition(reduceMotion ? .opacity : .scale(scale: 0.96).combined(with: .opacity))
                // The card has no button of its own (as in the reference). The page button stays
                // live above the dim: the first tap showed these facts, this one runs the action.
                primaryButton
                    .padding(.horizontal, 24).padding(.bottom, still ? 47 : 13)
            } else if sheetOpen {
                sheetContent
                    .padding(.horizontal, 9).padding(.bottom, still ? 34 : 24)
                    .transition(reduceMotion ? .opacity : .move(edge: .bottom))
            }
        }
    }

    // MARK: Mac

    /// Inside the Tasks pane: done icons and the chip in the toolbar row, the
    /// object stage on the left, the decision sheet docked on the right (always
    /// open on Mac). Return = primary, Esc = later.
    private var mac: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                chipRow
                if let onClose { TodayCloseButton(theme: theme, label: L("할 일 목록으로", "Back to tasks"), action: onClose) }
            }
            .padding(.horizontal, 28).padding(.vertical, 10)
            Rectangle().fill(theme.ink.opacity(0.06)).frame(height: 1)
            HStack(spacing: 0) {
                VStack(alignment: .leading, spacing: 0) {
                    headerBlock
                    Spacer(minLength: 20)
                    heroStage(scale: 1.35).frame(maxWidth: .infinity)
                    captionBlock.frame(maxWidth: .infinity).padding(.top, 24)
                    if face.kind != .card, face.button != nil {
                        primaryButton.frame(maxWidth: 360).frame(maxWidth: .infinity).padding(.top, 28)
                    }
                    Spacer(minLength: 20)
                }
                .padding(.horizontal, 44).padding(.vertical, 36)
                .frame(maxWidth: .infinity)
                if face.kind == .card {
                    VStack(spacing: 10) {
                        if face.problem == nil {
                            sheetContent
                            if face.options.isEmpty { primaryButton }
                        } else {
                            primaryButton
                        }
                        if face.showsLater {
                            HStack {
                                laterButton(leading: true)
                                Spacer()
                                Text(L("Return 보내기 · Esc 나중에", "Return to send · Esc for later"))
                                    .font(TodayStyle.font(12)).foregroundStyle(theme.faint)
                            }
                            .padding(.horizontal, 6)
                        }
                    }
                    .frame(width: 380)
                    .padding(.trailing, 28).padding(.vertical, 28)
                }
            }
        }
        .background(theme.page)
    }
}

extension TodayFact {
    var symbol: String {
        switch kind {
        case .to: return "person"
        case .attachment: return "paperclip"
        case .amount: return "banknote"
        case .due: return "clock"
        case .when: return "calendar"
        }
    }
}

extension TodayText {
    /// The name printed on a finished card's paper in the all-done folder.
    static func paperName(_ item: TodayItem) -> String {
        item.chip == .claim ? (item.labels.first ?? item.chip.word) : item.chip.word
    }
}
