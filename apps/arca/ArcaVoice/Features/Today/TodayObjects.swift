import SwiftUI
import ArcaVoiceKit

/// The hero objects, in the reference demo's material: soft white cards with a
/// diffuse shadow, pastel blocks, ink text. Real labels render on them (times,
/// document names), so they are drawn, not images. Size from the spec: about
/// 188 × 158 pt for a calendar, 188 × 115 pt for the folder.
struct TodayHero: View {
    enum Kind: Equatable {
        /// Three proposed times: day + date + a green time pill each.
        case times([(day: String, date: String, time: String)])
        /// One day with two overlapping blocks; the fixed one carries the accent dot.
        case clash(day: String, rows: [String], a: String, b: String, bSub: String)
        /// A folder with papers sticking out, each labelled.
        case folder([String])
        /// An envelope with the recipient on it.
        case envelope(String)
        /// One day page (a single proposed event).
        case day(weekday: String, date: String, time: String)

        static func == (l: Kind, r: Kind) -> Bool { String(describing: l) == String(describing: r) }
    }

    let kind: Kind
    var scale: CGFloat = 1

    var body: some View {
        Group {
            switch kind {
            case .times(let t): times(t)
            case .clash(let d, let rows, let a, let b, let sub): clash(d, rows, a, b, sub)
            case .folder(let names): folder(names)
            case .envelope(let to): envelope(to)
            case .day(let w, let d, let t): dayPage(w, d, t)
            }
        }
        .scaleEffect(scale)
        .accessibilityHidden(true)
    }

    // MARK: Material

    static let ink = Color(red: 0x23 / 255, green: 0x27 / 255, blue: 0x28 / 255)
    static let muted = Color(red: 0x70 / 255, green: 0x74 / 255, blue: 0x75 / 255)
    static let green = Color(red: 0.86, green: 0.91, blue: 0.78)
    static let lilac = Color(red: 0.84, green: 0.79, blue: 0.93)
    static let lime = Color(red: 0.88, green: 0.93, blue: 0.75)
    static let folderTan = Color(red: 0.94, green: 0.69, blue: 0.40)

    private func card<C: View>(_ w: CGFloat, _ h: CGFloat, radius: CGFloat = 24, @ViewBuilder _ content: () -> C) -> some View {
        content()
            .frame(width: w, height: h)
            .background(RoundedRectangle(cornerRadius: radius, style: .continuous).fill(.white))
            .compositingGroup()
            // Diffuse floating shadow, as measured on the reference object.
            .shadow(color: .black.opacity(0.10), radius: 26, y: 16)
            .shadow(color: .black.opacity(0.04), radius: 3, y: 1)
    }

    private func rings(_ w: CGFloat) -> some View {
        HStack(spacing: w * 0.3) {
            ForEach(0..<2, id: \.self) { _ in
                Capsule().fill(Self.ink).frame(width: 6, height: 22)
            }
        }
    }

    // MARK: Objects

    private func times(_ t: [(day: String, date: String, time: String)]) -> some View {
        ZStack(alignment: .top) {
            card(188, 146) {
                VStack(spacing: 9) {
                    HStack {
                        Text(L("이번 주", "This week")).font(TodayStyle.font(13)).foregroundStyle(Self.muted)
                        Spacer()
                        Text(L("30분", "30 min")).font(TodayStyle.font(13)).foregroundStyle(Self.muted)
                    }
                    HStack(spacing: 0) {
                        ForEach(Array(t.prefix(3).enumerated()), id: \.offset) { _, s in
                            VStack(spacing: 2) {
                                Text(s.day).font(TodayStyle.font(12)).foregroundStyle(Self.muted)
                                Text(s.date).font(TodayStyle.font(26)).foregroundStyle(Self.ink)
                                Text(s.time).font(TodayStyle.font(12)).foregroundStyle(Self.ink)
                                    .padding(.horizontal, 7).padding(.vertical, 4)
                                    .background(Capsule().fill(Self.green))
                            }
                            .frame(maxWidth: .infinity)
                        }
                    }
                }
                .padding(.horizontal, 14).padding(.top, 12).padding(.bottom, 12)
            }
            .padding(.top, 12)
            rings(188)
        }
        .frame(width: 188, height: 158)
    }

    private func clash(_ day: String, _ rows: [String], _ a: String, _ b: String, _ bSub: String) -> some View {
        // Measured (t = 6.00 s): card 188 × 192 pt; day label centre 24 pt from the top; hour
        // labels 16 pt in, centres at 55 / 94 / 133 / 172 pt; blocks 56 pt in, 116 pt wide,
        // the movable one at 75 pt (32 pt tall), the fixed one over it at 99 pt (39 pt tall).
        card(188, 192) {
            ZStack(alignment: .topLeading) {
                Text(day).font(TodayStyle.font(13)).foregroundStyle(Self.muted).offset(x: 16, y: 16)
                ForEach(Array(rows.prefix(4).enumerated()), id: \.offset) { i, r in
                    Text(r).font(TodayStyle.font(11)).foregroundStyle(Self.muted)
                        .offset(x: 16, y: 48 + CGFloat(i) * 39)
                }
                Text(a).font(TodayStyle.font(12, medium: true)).foregroundStyle(Self.ink).lineLimit(1)
                    .padding(.horizontal, 10).padding(.top, 6)
                    .frame(width: 116, height: 32, alignment: .topLeading)
                    .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(Self.lime))
                    .offset(x: 56, y: 75)
                VStack(alignment: .leading, spacing: 1) {
                    HStack {
                        Text(b).font(TodayStyle.font(12, medium: true)).foregroundStyle(Self.ink).lineLimit(1)
                        Spacer(minLength: 0)
                        // The one Arca orange accent: the event that can't move.
                        Circle().fill(TodayStyle.orange).frame(width: 6, height: 6)
                    }
                    Text(bSub).font(TodayStyle.font(10)).foregroundStyle(Self.muted).lineLimit(1)
                }
                .padding(.horizontal, 10)
                .frame(width: 116, height: 39, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(Self.lilac))
                .shadow(color: .black.opacity(0.07), radius: 4, y: 2)
                .offset(x: 56, y: 99)
            }
            .frame(width: 188, height: 192, alignment: .topLeading)
        }
        .frame(width: 188, height: 192)
    }

    /// The documents folder: darker back flaps rising at both sides, three named
    /// papers, and a soft front pocket whose top edge feathers into the papers.
    private func folder(_ names: [String]) -> some View {
        // Measured (t = 20.00 s, 4x): 188 pt wide, 160 pt from paper tops to the pocket bottom;
        // pocket ≈ 88 pt tall, radius ≈ 26 pt; the darker back shows ≈ 30 pt above it at both
        // shoulders; three papers ≈ 50 pt wide fanned −8°, 0°, +8°, rising ≈ 62 pt above the pocket
        // and dissolving into it through a soft ≈ 20 pt fade.
        let back = Color(red: 0.91, green: 0.53, blue: 0.16)
        let front = Color(red: 0.93, green: 0.68, blue: 0.40)
        return ZStack(alignment: .bottom) {
            // Back: only the two shoulders show above the pocket.
            HStack(spacing: 0) {
                UnevenRoundedRectangle(topLeadingRadius: 22, bottomLeadingRadius: 24, bottomTrailingRadius: 0, topTrailingRadius: 8, style: .continuous)
                    .fill(back).frame(width: 46, height: 110)
                Spacer(minLength: 0)
                UnevenRoundedRectangle(topLeadingRadius: 8, bottomLeadingRadius: 0, bottomTrailingRadius: 24, topTrailingRadius: 22, style: .continuous)
                    .fill(back).frame(width: 46, height: 110)
            }
            .frame(width: 186).offset(y: -2)
            HStack(alignment: .bottom, spacing: -4) {
                ForEach(Array(names.prefix(3).enumerated()), id: \.offset) { i, n in
                    VStack(alignment: .leading, spacing: 6) {
                        Text(n).font(TodayStyle.font(11, medium: true)).foregroundStyle(Self.ink).lineLimit(1)
                            .minimumScaleFactor(0.6)
                        ForEach(0..<4, id: \.self) { k in
                            Capsule().fill(Self.ink.opacity(0.13)).frame(width: k == 3 ? 20 : 36, height: 2)
                        }
                    }
                    .padding(.horizontal, 7).padding(.top, 9)
                    .frame(width: 54, height: i == 1 ? 116 : 104, alignment: .topLeading)
                    .background(RoundedRectangle(cornerRadius: 3).fill(.white))
                    .shadow(color: .black.opacity(0.05), radius: 2, y: 1)
                    .rotationEffect(.degrees(Double(i - 1) * 9), anchor: .bottom)
                }
            }
            .offset(y: -40)
            RoundedRectangle(cornerRadius: 26, style: .continuous).fill(front)
                .frame(width: 188, height: 88)
                // The papers dissolve into the pocket (the reference's soft front edge).
                .overlay(alignment: .top) {
                    Rectangle().fill(front).frame(width: 176, height: 34).offset(y: -20).blur(radius: 10)
                }
                .shadow(color: Color(red: 0.6, green: 0.35, blue: 0.1).opacity(0.12), radius: 18, y: 10)
        }
        .frame(width: 188, height: 170)
    }

    private func envelope(_ to: String) -> some View {
        card(188, 124, radius: 16) {
            ZStack {
                EnvelopeV().stroke(Self.ink.opacity(0.10), lineWidth: 1.5).padding(.horizontal, 2)
                VStack(alignment: .leading, spacing: 6) {
                    Spacer()
                    Text(to).font(TodayStyle.font(13, medium: true)).foregroundStyle(Self.ink).lineLimit(1)
                    Capsule().fill(Self.ink.opacity(0.12)).frame(width: 90, height: 3)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(14)
                RoundedRectangle(cornerRadius: 4).fill(Self.lilac)
                    .frame(width: 26, height: 30)
                    .overlay(RoundedRectangle(cornerRadius: 3).strokeBorder(.white, style: StrokeStyle(lineWidth: 1.5, dash: [2, 2])).padding(3))
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topTrailing)
                    .padding(12)
            }
        }
        .rotationEffect(.degrees(-3))
        .frame(width: 188, height: 140)
    }

    private func dayPage(_ weekday: String, _ date: String, _ time: String) -> some View {
        ZStack(alignment: .top) {
            card(150, 146) {
                VStack(spacing: 4) {
                    Text(weekday).font(TodayStyle.font(13)).foregroundStyle(Self.muted)
                    Text(date).font(TodayStyle.font(44)).foregroundStyle(Self.ink)
                    Text(time).font(TodayStyle.font(12, medium: true)).foregroundStyle(Self.ink)
                        .padding(.horizontal, 10).padding(.vertical, 3)
                        .background(Capsule().fill(Self.green))
                }
                .padding(.top, 10)
            }
            .padding(.top, 12)
            rings(150)
        }
        .frame(width: 188, height: 158)
    }
}

private struct EnvelopeV: Shape {
    func path(in r: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: r.minX + 6, y: r.minY + 6))
        p.addLine(to: CGPoint(x: r.midX, y: r.midY * 0.95))
        p.addLine(to: CGPoint(x: r.maxX - 6, y: r.minY + 6))
        return p
    }
}

/// The small done marker that collects at the top: a white disc with the
/// task's glyph (grey) and a black check badge overlapping its top right.
/// Measured (icons-spec.md): disc 44 pt, glyph ≈ 15 pt, badge with a
/// thin white check (16 pt + 1.5 pt white ring), badge centre ≈ (+15, −15) from the disc centre.
struct TodayDoneIcon: View {
    let chip: TodayChip
    var body: some View {
        ZStack {
            Circle().fill(.white).frame(width: 44, height: 44)
                .shadow(color: .black.opacity(0.05), radius: 5, y: 2)
            TodayGlyph(kind: chip.glyph, size: 16, color: Color(red: 0x2A / 255, green: 0x2B / 255, blue: 0x2D / 255))
            Circle().fill(.black).frame(width: 16, height: 16)
                .overlay(Image(systemName: "checkmark").font(.system(size: 8, weight: .medium)).foregroundStyle(.white))
                .padding(1.5).background(Circle().fill(.white))
                .offset(x: 15, y: -15)
        }
        .frame(width: 44, height: 44)
        .accessibilityElement()
        .accessibilityLabel(L("\(chip.word) 끝남", "\(chip.word) done"))
    }
}

/// Today's small icons, matched to the reference demo (`today-view/reference/icons-spec.md`).
/// The demo's glyphs are filled and two-tone, never outlines. SF Symbols cover
/// clock, person, doc, envelope (`.fill`); the calendar (dark header over a
/// half-tone page), the calendar with an X notch and the paper tray have no SF
/// equivalent with that split, so they are drawn.
struct TodayGlyph: View {
    enum Kind: Equatable {
        case calendar, calendarX, tray
        /// The demo's "read summary" glyph: a white page with a spine strip on its left.
        case book
        /// Two-tone clock: mid-grey face, dark hands (the demo's row icon).
        case clock
        case symbol(String)
    }

    let kind: Kind
    var size: CGFloat = 17
    /// nil = inherit the surrounding foreground (chip, button).
    var color: Color?
    /// One tone, no half-ink page (the reference's clash glyph on black).
    var solid = false

    var body: some View {
        Group {
            switch kind {
            case .calendar: calendar(cut: false)
            case .calendarX: calendar(cut: true)
            case .tray: tray
            case .book: book
            case .clock: clock
            case .symbol(let name): Image(systemName: name).font(.system(size: size * 0.82, weight: .medium))
            }
        }
        .modifier(Tint(color: color))
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    private struct Tint: ViewModifier {
        let color: Color?
        func body(content: Content) -> some View {
            if let color { content.foregroundStyle(color) } else { content }
        }
    }

    /// Rounded body; the header band in full ink, the page under it at half ink;
    /// two ring tabs above. With `cut`, an X sits in a knocked-out notch, bottom right.
    private func calendar(cut: Bool) -> some View {
        let s = size
        // Measured at 4x: body 0.94 × 0.72 of the box, header ≈ 36% of the body,
        // rings 0.1 wide rising 0.16 above it, corner ≈ 0.2. Page at 40% ink.
        let w = s * 0.92, h = s * 0.7, r = s * 0.2
        return ZStack(alignment: .topLeading) {
            ZStack(alignment: .top) {
                RoundedRectangle(cornerRadius: r, style: .continuous).opacity(solid ? 1 : 0.36)
                UnevenRoundedRectangle(topLeadingRadius: r, topTrailingRadius: r, style: .continuous)
                    .frame(height: h * 0.4)
                HStack(spacing: w * 0.4) {
                    ForEach(0..<2, id: \.self) { _ in Capsule().frame(width: s * 0.11, height: s * 0.26) }
                }
                .offset(y: -s * 0.19)
            }
            .frame(width: w, height: h)
            .offset(x: (s - w) / 2, y: s * 0.22)
            if cut {
                // Bold small X over the bottom-right corner, in a tight knock-out.
                Circle().frame(width: s * 0.44, height: s * 0.44)
                    .offset(x: s * 0.64, y: s * 0.64).blendMode(.destinationOut)
                TodayXMark().stroke(style: StrokeStyle(lineWidth: s * 0.11, lineCap: .round))
                    .frame(width: s * 0.24, height: s * 0.24)
                    .offset(x: s * 0.74, y: s * 0.74)
            }
        }
        .frame(width: s, height: s, alignment: .topLeading)
        .compositingGroup()
    }

    /// The demo's tray: a page with a dark block and a rule, a page edge behind it on the left.
    private var tray: some View {
        let s = size
        return ZStack(alignment: .topLeading) {
            UnevenRoundedRectangle(topLeadingRadius: s * 0.06, bottomLeadingRadius: s * 0.08, style: .continuous).opacity(0.28)
                .frame(width: s * 0.24, height: s * 0.62).offset(x: s * 0.02, y: s * 0.27)
            RoundedRectangle(cornerRadius: s * 0.1).opacity(0.5)
                .frame(width: s * 0.74, height: s * 0.8).offset(x: s * 0.22, y: s * 0.1)
            RoundedRectangle(cornerRadius: s * 0.05)
                .frame(width: s * 0.46, height: s * 0.3).offset(x: s * 0.36, y: s * 0.24)
            Capsule().frame(width: s * 0.46, height: s * 0.09).offset(x: s * 0.36, y: s * 0.64)
        }
        .frame(width: s, height: s, alignment: .topLeading)
    }

    private var book: some View {
        let s = size
        return ZStack(alignment: .topLeading) {
            // Spine strip curving into the page at the bottom, then the page (rounder bottom corners).
            UnevenRoundedRectangle(topLeadingRadius: s * 0.04, bottomLeadingRadius: s * 0.14, bottomTrailingRadius: 0, topTrailingRadius: 0, style: .continuous)
                .frame(width: s * 0.14, height: s * 0.7).offset(x: s * 0.06, y: s * 0.2)
            UnevenRoundedRectangle(topLeadingRadius: s * 0.06, bottomLeadingRadius: s * 0.12, bottomTrailingRadius: s * 0.12, topTrailingRadius: s * 0.08, style: .continuous)
                .frame(width: s * 0.68, height: s * 0.82).offset(x: s * 0.26, y: s * 0.08)
        }
        .frame(width: s, height: s, alignment: .topLeading)
    }

    private var clock: some View {
        let s = size
        return ZStack {
            Circle().opacity(0.36)
            Capsule().frame(width: s * 0.075, height: s * 0.36).offset(y: -s * 0.14)
            Capsule().frame(width: s * 0.075, height: s * 0.26)
                .offset(y: -s * 0.1).rotationEffect(.degrees(125))
        }
        .frame(width: s * 0.96, height: s * 0.96)
    }

    /// `TodayDetail` / `TodayFact` SF Symbol names mapped to the demo's filled look.
    static func kind(for symbol: String) -> Kind {
        switch symbol {
        case "calendar": return .calendar
        case "clock": return .clock
        case "calendar.badge.exclamationmark": return .calendarX
        case "doc.text", "doc.plaintext", "tray": return .tray
        case "paperclip": return .symbol("paperclip")
        // Only names known to have a `.fill` variant; anything else renders as given.
        case "person", "person.2", "envelope", "lock", "doc", "banknote", "clock.arrow.circlepath": return .symbol(symbol + ".fill")
        default: return .symbol(symbol)
        }
    }
}

/// Thin X for the glyph notch and the sheet close button (close button: measured 11 pt, ≈ 2 pt stroke).
struct TodayXMark: Shape {
    func path(in r: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: r.minX, y: r.minY)); p.addLine(to: CGPoint(x: r.maxX, y: r.maxY))
        p.move(to: CGPoint(x: r.maxX, y: r.minY)); p.addLine(to: CGPoint(x: r.minX, y: r.maxY))
        return p
    }
}

extension TodayChip {
    var glyph: TodayGlyph.Kind {
        switch self {
        case .invite: return .calendar
        case .clash: return .calendarX
        case .claim, .summary: return .tray
        case .reply: return .symbol("envelope.fill")
        }
    }

    var symbol: String {
        switch self {
        case .invite: return "calendar"
        case .clash: return "calendar.badge.exclamationmark"
        case .claim: return "doc.text"
        case .reply: return "envelope"
        case .summary: return "doc.plaintext"
        }
    }
}
