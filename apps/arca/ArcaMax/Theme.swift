import SwiftUI
import AppKit
import CoreText

/// Mirrors ArcaTheme.ember (0xFF7A2E). ArcaTheme.swift itself drags in half of ArcaVoice (PetMood, MarkdownBlockParser), so it is not compiled into this target.
enum MaxTheme {
  static let ember = Color(.sRGB, red: 1.0, green: 0x7A / 255.0, blue: 0x2E / 255.0, opacity: 1)
  private static func dyn(_ dark: UInt32, _ light: UInt32) -> Color {
    Color(nsColor: NSColor(name: nil) { a in
      let h = a.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? dark : light
      return NSColor(srgbRed: CGFloat((h >> 16) & 255) / 255, green: CGFloat((h >> 8) & 255) / 255, blue: CGFloat(h & 255) / 255, alpha: 1)
    })
  }
  static let bg = dyn(0x0E0D0C, 0xFAF8F5)         // warm near-black / warm paper
  static let surface = dyn(0x1A1816, 0xFFFFFF)    // cards, input
  static let bubble = dyn(0x242120, 0xEFEBE5)     // user bubbles
  static let hairline = Color.primary.opacity(0.08)
  static let text = dyn(0xEDE9E4, 0x1B1917)
  static let muted = dyn(0x8E877F, 0x7A746D)
  static let ok = dyn(0x5BC48A, 0x2E9E63)
}

enum MaxFont {
  static func register() {
    for u in Bundle.main.urls(forResourcesWithExtension: "otf", subdirectory: nil) ?? [] {
      CTFontManagerRegisterFontsForURL(u as CFURL, .process, nil)
    }
  }
  static func body(_ size: CGFloat = 15, _ w: Weight = .regular) -> Font { .custom(w.rawValue, size: size) }
  enum Weight: String { case regular = "Pretendard-Regular", medium = "Pretendard-Medium", semibold = "Pretendard-SemiBold" }
}

/// spring entrance: opacity + 6pt slide
struct SlideIn: ViewModifier {
  let on: Bool
  func body(content: Content) -> some View { content.opacity(on ? 0 : 1).offset(y: on ? 6 : 0) }
}
extension AnyTransition {
  static var slideIn: AnyTransition { .modifier(active: SlideIn(on: true), identity: SlideIn(on: false)) }
}

/// Shimmering text for the "생각 중" state; static under Reduce Motion.
struct Shimmer: View {
  let text: String
  @Environment(\.accessibilityReduceMotion) private var reduce
  var body: some View {
    TimelineView(.animation(paused: reduce)) { ctx in
      let p = reduce ? 0.5 : ctx.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1.6) / 1.6
      Text(text).font(MaxFont.body(15, .medium)).foregroundStyle(MaxTheme.muted)
        .overlay {
          GeometryReader { g in
            LinearGradient(colors: [.clear, MaxTheme.text.opacity(0.9), .clear], startPoint: .leading, endPoint: .trailing)
              .frame(width: g.size.width * 0.6).offset(x: (p * 1.8 - 0.6) * g.size.width)
          }.mask(Text(text).font(MaxFont.body(15, .medium)))
        }
    }
  }
}
