import SwiftUI
import CoreText

/// iOS loads UIAppFonts; macOS also registers fonts for standalone image rendering.
enum ArcaFont {

    private static func name(for weight: Font.Weight) -> String {
        let suffix = weight == .bold ? "Bold" : weight == .semibold ? "SemiBold" : weight == .medium ? "Medium" : "Regular"
        return "PlusJakartaSans-\(suffix)"
    }

    static func font(_ size: CGFloat, weight: Font.Weight = .regular) -> Font {
        return .custom(name(for: weight), size: size)
    }

    static func lineHeight(_ size: CGFloat, weight: Font.Weight = .regular) -> CGFloat {
        let font = CTFontCreateWithName(name(for: weight) as CFString, size, nil)
        return ceil(CTFontGetAscent(font)) + ceil(CTFontGetDescent(font)) + ceil(CTFontGetLeading(font))
    }
}

private struct ArcaTypography: ViewModifier {
    var size: CGFloat
    var lineHeight: CGFloat
    var weight: Font.Weight
    var tracking: CGFloat
    @ScaledMetric(relativeTo: .body) private var scale = 1.0

    func body(content: Content) -> some View {
        let extra = (lineHeight - ArcaFont.lineHeight(size, weight: weight)) * scale
        content.font(ArcaFont.font(size, weight: weight)).tracking(tracking * scale)
            .lineSpacing(max(0, extra))
            .padding(.vertical, extra / 2)
    }
}

extension View {
    /// Adjusts the bundled font's native line box, scaled with Dynamic Type.
    /// SwiftUI clamps negative line spacing; multiline text may exceed a tighter target.
    func arcaTypography(size: CGFloat, lineHeight: CGFloat, weight: Font.Weight = .regular,
                        tracking: CGFloat = 0) -> some View {
        modifier(ArcaTypography(size: size, lineHeight: lineHeight, weight: weight, tracking: tracking))
    }
}
