import SwiftUI
import ArcaVoiceKit
import CoreText

/// Today's own palette and type. Warm black, one orange, warm white.
/// Orange is reserved for the primary action and for problems.
enum TodayStyle {
    static let night = Color(red: 0x17 / 255, green: 0x13 / 255, blue: 0x10 / 255)
    static let orange = Color(red: 0xE8 / 255, green: 0x57 / 255, blue: 0x2A / 255)
    static let paper = Color(red: 0xFF / 255, green: 0xF8 / 255, blue: 0xF1 / 255)
    static let mute = paper.opacity(0.62)
    static let faint = paper.opacity(0.10)
    /// Warm white on orange is under 3:1, so the button label is warm black.
    static let onOrange = night

    static let fontNames = ["SatoshiToday-Bold", "SatoshiToday-Black", "PretendardToday-SemiBold", "PretendardToday-ExtraBold"]

    /// The fonts ship as plain bundle resources (Info.plist and project.yml
    /// belong to other work), so both platforms register them per process.
    private static let registration: Void = {
        for name in fontNames {
            if let url = Bundle.main.url(forResource: name, withExtension: "ttf") {
                CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
            }
        }
    }()

    /// Latin in Satoshi, Hangul in Pretendard via a cascade list.
    static func font(_ size: CGFloat, heavy: Bool = false) -> Font {
        _ = registration
        let latin = heavy ? "SatoshiToday-Black" : "SatoshiToday-Bold"
        let hangul = heavy ? "PretendardToday-ExtraBold" : "PretendardToday-SemiBold"
        let cascade = [CTFontDescriptorCreateWithNameAndSize(hangul as CFString, size)] as CFArray
        let attrs: [CFString: Any] = [kCTFontNameAttribute: latin, kCTFontCascadeListAttribute: cascade]
        let descriptor = CTFontDescriptorCreateWithAttributes(attrs as CFDictionary)
        return Font(CTFontCreateWithFontDescriptor(descriptor, size, nil))
    }

    /// True when all four faces resolved (checked by the render harness).
    static var fontsLoaded: Bool {
        _ = registration
        return fontNames.allSatisfy { name in
            (CTFontCopyPostScriptName(CTFontCreateWithName(name as CFString, 12, nil)) as String) == name
        }
    }
}

/// Warm black with a slow orange glow and drifting film grain.
/// Reduce Motion freezes it on one frame.
struct TodayBackdrop: View {
    /// Glow anchor in unit space: where the object sits.
    var focus = UnitPoint(x: 0.5, y: 0.42)
    var glow: Double = 1
    var frozen = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Group {
            if reduceMotion || frozen {
                canvas(t: 0)
            } else {
                TimelineView(.animation(minimumInterval: 1 / 15)) { ctx in
                    canvas(t: ctx.date.timeIntervalSinceReferenceDate)
                }
            }
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func canvas(t: Double) -> some View {
        Canvas { ctx, size in
            ctx.fill(Path(CGRect(origin: .zero, size: size)), with: .color(TodayStyle.night))
            let r = min(max(size.width, size.height) * 0.62, 760)
            let drift = CGPoint(x: sin(t * 0.11) * size.width * 0.04, y: cos(t * 0.083) * size.height * 0.025)
            let c = CGPoint(x: size.width * focus.x + drift.x, y: size.height * focus.y + drift.y)
            ctx.fill(Path(CGRect(origin: .zero, size: size)),
                     with: .radialGradient(Gradient(stops: [
                        .init(color: TodayStyle.orange.opacity(0.26 * glow), location: 0),
                        .init(color: TodayStyle.orange.opacity(0.08 * glow), location: 0.42),
                        .init(color: TodayStyle.orange.opacity(0), location: 1)]),
                                           center: c, startRadius: 0, endRadius: r))
            // Grain: a fixed scatter that slides a few points. It drifts, never flickers.
            let shift = CGFloat(Int(t * 4) % 9)
            var rng = TodayRandom(seed: 7)
            var specks = Path()
            let count = min(Int(size.width * size.height / 40), 30_000)
            for _ in 0..<count {
                let x = (CGFloat(rng.next()) * size.width + shift * 3).truncatingRemainder(dividingBy: size.width)
                let y = (CGFloat(rng.next()) * size.height + shift * 2).truncatingRemainder(dividingBy: size.height)
                specks.addRect(CGRect(x: x, y: y, width: 1, height: 1))
            }
            ctx.fill(specks, with: .color(TodayStyle.paper.opacity(0.05)))
            ctx.fill(Path(CGRect(origin: .zero, size: size)), with: .radialGradient(
                Gradient(colors: [.clear, .black.opacity(0.38)]),
                center: CGPoint(x: size.width / 2, y: size.height * 0.45),
                startRadius: min(size.width, size.height) * 0.42, endRadius: max(size.width, size.height) * 0.8))
        }
    }
}

struct TodayRandom {
    private var state: UInt64
    init(seed: UInt64) { state = (seed &* 0x9E37_79B9_7F4A_7C15) | 1 }
    mutating func next() -> Double {
        state ^= state << 13; state ^= state >> 7; state ^= state << 17
        return Double(state % 1_000_000) / 1_000_000
    }
}

/// The one primary action. Full width, 60pt, orange, warm black label.
struct TodayButtonStyle: ButtonStyle {
    var busy = false
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(TodayStyle.font(18, heavy: true))
            .foregroundStyle(TodayStyle.onOrange)
            .frame(maxWidth: .infinity, minHeight: 60)
            .background {
                RoundedRectangle(cornerRadius: 22, style: .continuous).fill(TodayStyle.orange)
                    .overlay {
                        RoundedRectangle(cornerRadius: 22, style: .continuous)
                            .fill(LinearGradient(colors: [.white.opacity(0.20), .clear], startPoint: .top, endPoint: .center))
                    }
                    .shadow(color: TodayStyle.orange.opacity(0.4), radius: configuration.isPressed ? 8 : 20, y: 8)
            }
            .opacity(busy ? 0.72 : 1)
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.spring(duration: 0.18), value: configuration.isPressed)
    }
}

/// The quiet secondary action. 44pt target, no fill.
struct TodayQuietButtonStyle: ButtonStyle {
    var leading = false
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(TodayStyle.font(16))
            .foregroundStyle(TodayStyle.paper.opacity(0.78))
            .frame(minWidth: 88, minHeight: 48, alignment: leading ? .leading : .center)
            .contentShape(Rectangle())
            .opacity(configuration.isPressed ? 0.5 : 1)
    }
}
