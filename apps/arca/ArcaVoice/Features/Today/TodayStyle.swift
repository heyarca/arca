import SwiftUI
import ArcaVoiceKit
import CoreText
#if os(iOS)
import UIKit
#endif

/// Today's palette and type, measured from the reference demo
/// (`today-view/reference/ui-spec.md`). Pale grey-blue page, black ink,
/// black pill button, white sheets. Arca orange is one small accent only.
/// `Theme.dark` keeps the Arca warm-black look for the one comparison shot.
enum TodayStyle {
    struct Theme: Equatable {
        var page: Color
        var ink: Color
        var muted: Color
        var faint: Color
        var button: Color
        var onButton: Color
        var sheet: Color
        var pill: Color
        var selected: Color

        static let light = Theme(
            page: Color(red: 0xEE / 255, green: 0xF2 / 255, blue: 0xF3 / 255),
            ink: Color(red: 0x0B / 255, green: 0x0F / 255, blue: 0x10 / 255),
            muted: Color(red: 0x70 / 255, green: 0x74 / 255, blue: 0x75 / 255),
            faint: Color(red: 0x9A / 255, green: 0x9E / 255, blue: 0x9F / 255),
            button: Color(red: 0x0B / 255, green: 0x0F / 255, blue: 0x10 / 255),
            onButton: .white,
            sheet: .white,
            pill: Color(red: 0xEE / 255, green: 0xF0 / 255, blue: 0xF1 / 255),
            selected: Color(red: 0xE7 / 255, green: 0xE7 / 255, blue: 0xE7 / 255))

        static let dark = Theme(
            page: night, ink: paper, muted: paper.opacity(0.62), faint: paper.opacity(0.45),
            button: orange, onButton: night,
            sheet: Color(red: 0.13, green: 0.105, blue: 0.09), pill: paper.opacity(0.08), selected: paper.opacity(0.12))
    }

    static let night = Color(red: 0x17 / 255, green: 0x13 / 255, blue: 0x10 / 255)
    static let orange = Color(red: 0xE8 / 255, green: 0x57 / 255, blue: 0x2A / 255)
    static let paper = Color(red: 0xFF / 255, green: 0xF8 / 255, blue: 0xF1 / 255)

    static let fontNames = ["SatoshiToday-Regular", "SatoshiToday-Medium", "PretendardToday-Regular", "PretendardToday-Medium"]

    /// The fonts ship as plain bundle resources (Info.plist and project.yml
    /// belong to other work), so both platforms register them per process.
    private static let registration: Void = {
        for name in fontNames {
            if let url = Bundle.main.url(forResource: name, withExtension: "ttf") {
                CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
            }
        }
    }()

    /// Latin in Satoshi, Hangul in Pretendard via a cascade list. The
    /// reference type is regular weight for headlines, medium for labels.
    static func font(_ size: CGFloat, medium: Bool = false) -> Font {
        _ = registration
        #if os(iOS)
        // Follow Dynamic Type: the measured sizes are the default (Large) size.
        let size = UIFontMetrics.default.scaledValue(for: size)
        #endif
        let latin = medium ? "SatoshiToday-Medium" : "SatoshiToday-Regular"
        let hangul = medium ? "PretendardToday-Medium" : "PretendardToday-Regular"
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

    /// Measured motion (ui-spec.md §Motion).
    static let sheetRise = Animation.spring(response: 0.42, dampingFraction: 0.9)
    static let sheetDrop = Animation.easeIn(duration: 0.18)
    static let slide = Animation.spring(response: 0.7, dampingFraction: 0.86)
}

/// Black pill primary button: 54 pt, full capsule (measured 53.4 pt).
struct TodayButtonStyle: ButtonStyle {
    var theme: TodayStyle.Theme = .light
    var busy = false
    /// 54 on the page; the sheet's button is taller (measured 56.7 pt).
    var height: CGFloat = 54
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(TodayStyle.font(17, medium: true))
            .foregroundStyle(theme.onButton)
            .frame(maxWidth: .infinity, minHeight: height)
            .background(Capsule().fill(theme.button))
            .opacity(busy ? 0.6 : configuration.isPressed ? 0.85 : 1)
            .scaleEffect(configuration.isPressed ? 0.98 : 1)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

/// The quiet secondary action. 44 pt target, no fill.
struct TodayQuietButtonStyle: ButtonStyle {
    var theme: TodayStyle.Theme = .light
    var leading = false
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(TodayStyle.font(15))
            .foregroundStyle(theme.muted)
            .frame(minWidth: 88, minHeight: 44, alignment: leading ? .leading : .center)
            .contentShape(Rectangle())
            .opacity(configuration.isPressed ? 0.5 : 1)
    }
}

/// Light grey circle close button (44 pt, measured).
struct TodayCloseButton: View {
    var theme: TodayStyle.Theme = .light
    var label = L("닫기", "Close")
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            // Measured: 10–11 pt X, ≈ 2 pt round-capped stroke, near-black, centred in a 44 pt disc.
            TodayXMark().stroke(theme.ink, style: StrokeStyle(lineWidth: 2, lineCap: .round))
                .frame(width: 10, height: 10)
                .frame(width: 44, height: 44)
                .background(Circle().fill(theme.pill))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }
}
