import SwiftUI
import AppKit
import CoreText

extension Color {
  static var petOrnamentInk: Color { MaxTheme.ink }
}

/// Mirrors ArcaTheme.ember (0xFF7A2E). ArcaTheme.swift itself drags in half of ArcaVoice (PetMood, MarkdownBlockParser), so it is not compiled into this target.
/// Light first, spacious: white page, #F4F4F4 agent bubbles and cards, black primary buttons; the warmth comes from ember and the pet.
enum MaxTheme {
  static let ember = Color(.sRGB, red: 1.0, green: 0x7A / 255.0, blue: 0x2E / 255.0, opacity: 1)
  private static func dyn(_ dark: UInt32, _ light: UInt32) -> Color {
    Color(nsColor: NSColor(name: nil) { a in
      let h = a.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? dark : light
      return NSColor(srgbRed: CGFloat((h >> 16) & 255) / 255, green: CGFloat((h >> 8) & 255) / 255, blue: CGFloat(h & 255) / 255, alpha: 1)
    })
  }
  static let bg = dyn(0x141312, 0xFFFFFF)
  static let wash = dyn(0x1C1410, 0xFFF4EC)        // faint ember wash behind the pet / bottom of the page
  static let card = dyn(0x211F1D, 0xF4F4F4)        // agent bubbles, task cards
  static let panel = dyn(0x2B2826, 0xFFFFFF)       // white panel inside a card, input bar, tab bar
  static let userBubble = dyn(0x5A3420, 0xFFD6BD)  // soft ember tint
  static let userText = dyn(0xFFF1E8, 0x3A1E0E)
  static let ink = dyn(0xF3EFEA, 0x111111)         // black buttons
  static let onInk = dyn(0x111111, 0xFFFFFF)
  static let hairline = dyn(0x34312E, 0xEBEBEB)
  static let text = dyn(0xEDEAE6, 0x1C1C1C)
  static let muted = dyn(0x9A938C, 0x8A8A8A)
  static let faint = dyn(0x5E5954, 0xBDBDBD)
  static let emberText = dyn(0xFF9A5C, 0xE0611B)
  static let ok = dyn(0x5BC48A, 0x23A05E)
  static let bad = dyn(0xFF6B6B, 0xE0443E)
}

extension View {
  /// The one soft shadow used for floating chrome (input bar, tab bar, avatar).
  func floatShadow(_ strong: Bool = false) -> some View {
    shadow(color: .black.opacity(strong ? 0.10 : 0.06), radius: strong ? 18 : 12, y: strong ? 8 : 4)
  }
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
