import SwiftUI
import ArcaVoiceKit

/// Small dimensional props the pet holds up: a letter, a payment card, a
/// calendar page, a document stack. Built from filled, lit shapes (never
/// outline icons) so they read as objects at a glance.
struct TodayProp: View {
    let object: TodayObject
    var size: CGFloat = 120
    /// Text printed on the prop (a day number, an ink stamp). One short word.
    var stamp: String?

    var body: some View {
        Group {
            switch object {
            case .letter: letter
            case .card: card
            case .calendar: calendar
            case .documents: documents
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    private var s: CGFloat { size }

    /// Warm white paper with a soft top light and a contact shadow.
    private func paper(_ w: CGFloat, _ h: CGFloat, radius: CGFloat) -> some View {
        RoundedRectangle(cornerRadius: radius, style: .continuous)
            .fill(LinearGradient(colors: [TodayStyle.paper, Color(red: 0.95, green: 0.89, blue: 0.82)],
                                 startPoint: .top, endPoint: .bottom))
            .overlay {
                RoundedRectangle(cornerRadius: radius, style: .continuous)
                    .strokeBorder(LinearGradient(colors: [.white.opacity(0.9), .white.opacity(0)], startPoint: .top, endPoint: .center),
                                  lineWidth: max(1, s * 0.012))
            }
            .frame(width: w, height: h)
            .shadow(color: .black.opacity(0.35), radius: s * 0.05, y: s * 0.04)
    }

    private var letter: some View {
        ZStack {
            paper(s * 0.86, s * 0.58, radius: s * 0.07)
            EnvelopeFlap()
                .fill(LinearGradient(colors: [Color(red: 0.93, green: 0.85, blue: 0.77), Color(red: 0.85, green: 0.75, blue: 0.66)],
                                     startPoint: .top, endPoint: .bottom))
                .frame(width: s * 0.86, height: s * 0.36)
                .offset(y: -s * 0.11)
                .shadow(color: .black.opacity(0.12), radius: s * 0.015, y: s * 0.012)
            Circle().fill(LinearGradient(colors: [Color(red: 0.55, green: 0.42, blue: 0.33), Color(red: 0.36, green: 0.27, blue: 0.2)],
                                         startPoint: .top, endPoint: .bottom))
                .frame(width: s * 0.15, height: s * 0.15)
                .overlay(Circle().strokeBorder(.white.opacity(0.25), lineWidth: max(1, s * 0.01)).padding(s * 0.02))
                .shadow(color: .black.opacity(0.3), radius: s * 0.02, y: s * 0.015)
                .offset(y: s * 0.05)
            // Postage stamp corner.
            RoundedRectangle(cornerRadius: s * 0.012)
                .fill(LinearGradient(colors: [Color(red: 0.62, green: 0.48, blue: 0.38), Color(red: 0.45, green: 0.33, blue: 0.25)],
                                     startPoint: .top, endPoint: .bottom))
                .frame(width: s * 0.12, height: s * 0.14)
                .overlay(RoundedRectangle(cornerRadius: s * 0.008).strokeBorder(.white.opacity(0.7), style: StrokeStyle(lineWidth: max(1, s * 0.008), dash: [2, 2])).padding(s * 0.01))
                .offset(x: s * 0.3, y: -s * 0.16)
            if let stamp { inkStamp(stamp).offset(x: -s * 0.22, y: s * 0.18) }
        }
        .rotationEffect(.degrees(-6))
    }

    private var card: some View {
        ZStack(alignment: .topLeading) {
            RoundedRectangle(cornerRadius: s * 0.08, style: .continuous)
                .fill(LinearGradient(colors: [Color(red: 0.98, green: 0.93, blue: 0.86), Color(red: 0.84, green: 0.76, blue: 0.68)],
                                     startPoint: .topLeading, endPoint: .bottomTrailing))
                .overlay {
                    RoundedRectangle(cornerRadius: s * 0.08, style: .continuous)
                        .strokeBorder(LinearGradient(colors: [.white.opacity(0.9), .white.opacity(0.1)], startPoint: .top, endPoint: .bottom),
                                      lineWidth: max(1, s * 0.012))
                }
                .overlay {
                    LinearGradient(colors: [.clear, .white.opacity(0.12), .clear], startPoint: .topLeading, endPoint: .bottomTrailing)
                        .clipShape(RoundedRectangle(cornerRadius: s * 0.08, style: .continuous))
                }
                .frame(width: s * 0.9, height: s * 0.58)
                .shadow(color: .black.opacity(0.45), radius: s * 0.05, y: s * 0.04)
            RoundedRectangle(cornerRadius: s * 0.025, style: .continuous)
                .fill(LinearGradient(colors: [Color(red: 1, green: 0.84, blue: 0.56), Color(red: 0.82, green: 0.58, blue: 0.3)],
                                     startPoint: .topLeading, endPoint: .bottomTrailing))
                .frame(width: s * 0.16, height: s * 0.12)
                .offset(x: s * 0.1, y: s * 0.13)
            HStack(spacing: s * 0.03) {
                ForEach(0..<4, id: \.self) { _ in
                    Capsule().fill(TodayStyle.night.opacity(0.28)).frame(width: s * 0.13, height: s * 0.04)
                }
            }
            .offset(x: s * 0.1, y: s * 0.38)
            if let stamp { inkStamp(stamp).offset(x: s * 0.5, y: s * 0.1) }
        }
        .frame(width: s * 0.9, height: s * 0.58)
        .rotationEffect(.degrees(-8))
    }

    private var calendar: some View {
        ZStack(alignment: .top) {
            paper(s * 0.7, s * 0.72, radius: s * 0.09).offset(x: s * 0.04, y: s * 0.03).opacity(0.7)
            paper(s * 0.7, s * 0.72, radius: s * 0.09)
            UnevenRoundedRectangle(topLeadingRadius: s * 0.09, topTrailingRadius: s * 0.09, style: .continuous)
                .fill(LinearGradient(colors: [Color(red: 0.42, green: 0.33, blue: 0.27), Color(red: 0.27, green: 0.21, blue: 0.17)],
                                     startPoint: .top, endPoint: .bottom))
                .frame(width: s * 0.7, height: s * 0.2)
            HStack(spacing: s * 0.24) {
                ForEach(0..<2, id: \.self) { _ in
                    Capsule().fill(LinearGradient(colors: [Color(white: 0.95), Color(white: 0.55)], startPoint: .top, endPoint: .bottom))
                        .frame(width: s * 0.05, height: s * 0.13)
                        .shadow(color: .black.opacity(0.3), radius: 1, y: 1)
                }
            }
            .offset(y: -s * 0.06)
            Text(stamp ?? "1")
                .font(TodayStyle.font(s * 0.34, heavy: true))
                .foregroundStyle(TodayStyle.night)
                .offset(y: s * 0.25)
        }
        .frame(width: s * 0.7, height: s * 0.72)
        .rotationEffect(.degrees(5))
    }

    private var documents: some View {
        ZStack {
            ForEach(0..<3, id: \.self) { i in
                let k = CGFloat(2 - i)
                paper(s * 0.62, s * 0.78, radius: s * 0.05)
                    .rotationEffect(.degrees(Double(k) * 7 - 4))
                    .offset(x: k * s * 0.035, y: -k * s * 0.02)
                    .brightness(-Double(k) * 0.05)
            }
            VStack(alignment: .leading, spacing: s * 0.05) {
                Capsule().fill(TodayStyle.night.opacity(0.75)).frame(width: s * 0.36, height: s * 0.05)
                ForEach(0..<3, id: \.self) { i in
                    Capsule().fill(TodayStyle.night.opacity(0.18)).frame(width: s * (i == 2 ? 0.26 : 0.42), height: s * 0.035)
                }
            }
            .rotationEffect(.degrees(-4))
            .offset(y: -s * 0.08)
            Capsule()
                .fill(LinearGradient(colors: [Color(white: 0.92), Color(white: 0.6)], startPoint: .top, endPoint: .bottom))
                .frame(width: s * 0.07, height: s * 0.22)
                .offset(x: s * 0.2, y: -s * 0.34)
                .rotationEffect(.degrees(-4))
            if let stamp { inkStamp(stamp).offset(x: s * 0.06, y: s * 0.2) }
        }
    }

    /// A tilted rubber-stamp mark in warm brown ink: the prop's one joke.
    private func inkStamp(_ text: String) -> some View {
        Text(text)
            .font(TodayStyle.font(s * 0.1, heavy: true))
            .foregroundStyle(Color(red: 0.55, green: 0.3, blue: 0.2).opacity(0.85))
            .padding(.horizontal, s * 0.035).padding(.vertical, s * 0.012)
            .overlay(RoundedRectangle(cornerRadius: s * 0.02).strokeBorder(Color(red: 0.55, green: 0.3, blue: 0.2).opacity(0.85),
                                                                         lineWidth: max(1.5, s * 0.014)))
            .rotationEffect(.degrees(-12))
            .lineLimit(1)
    }
}

private struct EnvelopeFlap: Shape {
    func path(in r: CGRect) -> Path {
        var p = Path()
        let k = r.width * 0.08
        p.move(to: CGPoint(x: r.minX + k * 0.4, y: r.minY))
        p.addLine(to: CGPoint(x: r.maxX - k * 0.4, y: r.minY))
        p.addQuadCurve(to: CGPoint(x: r.midX, y: r.maxY), control: CGPoint(x: r.maxX - k, y: r.maxY * 0.55))
        p.addQuadCurve(to: CGPoint(x: r.minX + k * 0.4, y: r.minY), control: CGPoint(x: r.minX + k, y: r.maxY * 0.55))
        p.closeSubpath()
        return p
    }
}
