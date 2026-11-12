import SwiftUI
import CoreText

/// Registered for both the app and standalone macOS image rendering.
enum ArcaFont {
    private static let registration: Void = {
        for weight in ["Regular", "Medium", "SemiBold", "Bold"] {
            if let url = Bundle.main.url(forResource: "PlusJakartaSans-\(weight)", withExtension: "ttf") {
                CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
            }
        }
    }()

    static func font(_ size: CGFloat, weight: Font.Weight = .regular) -> Font {
        _ = registration
        let name = weight == .bold ? "Bold" : weight == .semibold ? "SemiBold" : weight == .medium ? "Medium" : "Regular"
        return .custom("PlusJakartaSans-\(name)", size: size)
    }
}
