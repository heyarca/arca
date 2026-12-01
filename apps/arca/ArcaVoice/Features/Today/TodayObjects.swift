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

    private func card<C: View>(_ w: CGFloat, _ h: CGFloat, radius: CGFloat = 18, @ViewBuilder _ content: () -> C) -> some View {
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
                VStack(spacing: 6) {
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
                                Text(s.time).font(TodayStyle.font(12, medium: true)).foregroundStyle(Self.ink)
                                    .padding(.horizontal, 8).padding(.vertical, 3)
                                    .background(Capsule().fill(Self.green))
                            }
                            .frame(maxWidth: .infinity)
                        }
                    }
                }
                .padding(.horizontal, 14).padding(.top, 20).padding(.bottom, 12)
            }
            .padding(.top, 12)
            rings(188)
        }
        .frame(width: 188, height: 158)
    }

    private func clash(_ day: String, _ rows: [String], _ a: String, _ b: String, _ bSub: String) -> some View {
        card(196, 178) {
            VStack(alignment: .leading, spacing: 0) {
                Text(day).font(TodayStyle.font(13)).foregroundStyle(Self.muted).padding(.bottom, 8)
                ZStack(alignment: .topLeading) {
                    VStack(alignment: .leading, spacing: 18) {
                        ForEach(rows, id: \.self) { r in Text(r).font(TodayStyle.font(11)).foregroundStyle(Self.muted) }
                    }
                    VStack(alignment: .leading, spacing: -6) {
                        Text(a).font(TodayStyle.font(12, medium: true)).foregroundStyle(Self.ink).lineLimit(1)
                            .padding(.horizontal, 9).padding(.vertical, 6)
                            .frame(width: 106, alignment: .leading)
                            .background(RoundedRectangle(cornerRadius: 9).fill(Self.lime))
                        VStack(alignment: .leading, spacing: 1) {
                            HStack {
                                Text(b).font(TodayStyle.font(12, medium: true)).foregroundStyle(Self.ink).lineLimit(1)
                                Spacer(minLength: 0)
                                // The one Arca orange accent: the event that can't move.
                                Circle().fill(TodayStyle.orange).frame(width: 6, height: 6)
                            }
                            Text(bSub).font(TodayStyle.font(10)).foregroundStyle(Self.muted).lineLimit(1)
                        }
                        .padding(.horizontal, 9).padding(.vertical, 6)
                        .frame(width: 106, alignment: .leading)
                        .background(RoundedRectangle(cornerRadius: 9).fill(Self.lilac))
                        .shadow(color: .black.opacity(0.06), radius: 4, y: 2)
                    }
                    .offset(x: 44, y: 22)
                }
                Spacer(minLength: 0)
            }
            .padding(14)
        }
        .rotationEffect(.degrees(-2))
        .frame(width: 200, height: 186)
    }

    /// The documents folder: darker back flaps rising at both sides, three named
    /// papers, and a soft front pocket whose top edge feathers into the papers.
    private func folder(_ names: [String]) -> some View {
        let back = Color(red: 0.91, green: 0.55, blue: 0.22)
        return ZStack(alignment: .bottom) {
            HStack {
                UnevenRoundedRectangle(topLeadingRadius: 16, bottomLeadingRadius: 8, bottomTrailingRadius: 0, topTrailingRadius: 6, style: .continuous)
                    .fill(back).frame(width: 40, height: 92)
                Spacer()
                UnevenRoundedRectangle(topLeadingRadius: 6, bottomLeadingRadius: 0, bottomTrailingRadius: 8, topTrailingRadius: 16, style: .continuous)
                    .fill(back).frame(width: 40, height: 92)
            }
            .frame(width: 188)
            .offset(y: -28)
            HStack(spacing: -10) {
                ForEach(Array(names.prefix(3).enumerated()), id: \.offset) { i, n in
                    VStack(alignment: .leading, spacing: 5) {
                        Text(n).font(TodayStyle.font(11, medium: true)).foregroundStyle(Self.ink).lineLimit(1)
                            .minimumScaleFactor(0.7)
                        ForEach(0..<4, id: \.self) { k in
                            Capsule().fill(Self.ink.opacity(0.12)).frame(width: k == 3 ? 24 : 40, height: 2.5)
                        }
                    }
                    .padding(8)
                    .frame(width: 60, height: 104, alignment: .topLeading)
                    .background(RoundedRectangle(cornerRadius: 3).fill(.white))
                    .shadow(color: .black.opacity(0.07), radius: 3, y: 1)
                    .rotationEffect(.degrees(Double(i - 1) * 7))
                    .offset(y: i == 1 ? -8 : 0)
                }
            }
            .offset(y: -36)
            RoundedRectangle(cornerRadius: 22, style: .continuous)
                .fill(LinearGradient(colors: [Color(red: 0.96, green: 0.73, blue: 0.45), Color(red: 0.93, green: 0.66, blue: 0.38)],
                                     startPoint: .top, endPoint: .bottom))
                .frame(width: 188, height: 84)
                // Feathered top edge, like the reference's soft pocket.
                .overlay(alignment: .top) {
                    LinearGradient(colors: [Color(red: 0.96, green: 0.73, blue: 0.45).opacity(0), Color(red: 0.96, green: 0.73, blue: 0.45)],
                                   startPoint: .top, endPoint: .bottom)
                        .frame(height: 16).offset(y: -12).blur(radius: 3)
                }
                .shadow(color: Color(red: 0.6, green: 0.35, blue: 0.1).opacity(0.18), radius: 20, y: 12)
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
/// task's icon and a black check badge.
struct TodayDoneIcon: View {
    let chip: TodayChip
    var body: some View {
        ZStack(alignment: .topTrailing) {
            Circle().fill(.white).frame(width: 44, height: 44)
                .shadow(color: .black.opacity(0.06), radius: 6, y: 2)
                .overlay(Image(systemName: chip.symbol).font(.system(size: 15, weight: .medium)).foregroundStyle(TodayHero.ink))
            Circle().fill(TodayHero.ink).frame(width: 16, height: 16)
                .overlay(Image(systemName: "checkmark").font(.system(size: 8, weight: .heavy)).foregroundStyle(.white))
                .overlay(Circle().strokeBorder(.white, lineWidth: 1.5))
                .offset(x: 3, y: -3)
        }
        .accessibilityElement()
        .accessibilityLabel(L("\(chip.word) 끝남", "\(chip.word) done"))
    }
}

extension TodayChip {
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
