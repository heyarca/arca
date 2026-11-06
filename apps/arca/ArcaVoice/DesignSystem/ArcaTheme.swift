import SwiftUI

// ARCA design tokens — v5 taste (2026-10-23).
//
// One rule carries the whole look: the night (background) is warm black with a
// burnt-orange glow and film grain; anything you READ sits on a solid surface
// above the grain — a night card for lists, a paper sheet for documents
// (wiki pages, meeting notes). Grain never touches text.
//
// Every name that existed before this file (ArcaTheme.recording/idle/pixel/
// spiritNight/speakerColors, ArcaSpacing, ArcaRadius, ArcaPressStyle,
// PixelEyes, PixelBlob) is kept, so existing call sites compile unchanged and
// simply pick up the warmer values.
//
// UNBUILT: written on a machine without Xcode. Compile and look before shipping.

// MARK: - Color

enum ArcaTheme {
    // Night
    static let bg        = Color(hex: 0x0B0706)
    static let surface   = Color(hex: 0x16100D)
    static let surface2  = Color(hex: 0x1F1713)
    static let surface3  = Color(hex: 0x2C211B)
    static let line      = Color(hex: 0xFFD6BE, opacity: 0.11)
    static let line2     = Color(hex: 0xFFD6BE, opacity: 0.20)
    static let ink       = Color(hex: 0xFFF6EF)
    static let dim       = Color(hex: 0xD2C6BE)
    static let mute      = Color(hex: 0xB8AAA0)   // ≥7:1 on surface
    static let faint     = Color(hex: 0x908279)   // ≥4.5:1 on bg (was 3.6)

    // Ember
    static let o1        = Color(hex: 0xFF914E)   // eyebrows, small orange text
    static let ember     = Color(hex: 0xFF7A2E)   // the one accent
    static let emberDeep = Color(hex: 0xFF6000)   // glow core, button bottom
    static let rec       = Color(hex: 0xFF4A1C)   // live recording only

    // Paper — the clean reading surface
    static let paper     = Color(hex: 0xFDFAF6)
    static let pInk      = Color(hex: 0x17151A)
    static let pDim      = Color(hex: 0x46414C)
    static let pMute     = Color(hex: 0x7B7580)
    static let pLine     = Color(hex: 0xEBE4DD)
    static let pTint     = Color(hex: 0xF5EEE7)
    static let pAccent   = Color(hex: 0xD9480F)   // darker ember: AA on paper
    static let pAccentBg = Color(hex: 0xFFE6D5)

    // Kept names, warmer values.
    static let recording = rec
    static let idle = ember
    /// ARCA's face color on the pixel robot (SpiritFace). Unchanged — the face is its own thing.
    static let pixel = Color(red: 0.32, green: 0.91, blue: 0.90)
    /// The backdrop every tab paints. Was a cold navy-black; now the v5 warm black.
    static let spiritNight = bg

    /// Speaker palette — tuned to sit on both night and paper.
    static let speakerColors: [Color] = [
        Color(hex: 0xFF6000), Color(hex: 0x3B6FD8), Color(hex: 0x2A9D6F), Color(hex: 0x8A5CD0),
        Color(hex: 0xD6457A), Color(hex: 0x1C93A8), Color(hex: 0xB7791F), Color(hex: 0x5B6B8C),
    ]
}

extension Color {
    init(hex: UInt32, opacity: Double = 1) {
        self.init(.sRGB,
                  red: Double((hex >> 16) & 0xFF) / 255,
                  green: Double((hex >> 8) & 0xFF) / 255,
                  blue: Double(hex & 0xFF) / 255,
                  opacity: opacity)
    }
}

// MARK: - Spacing / radius

/// Multiples of 4. Reach for these before writing a raw number.
enum ArcaSpacing {
    static let xs: CGFloat = 4
    static let sm: CGFloat = 8
    static let md: CGFloat = 12
    static let lg: CGFloat = 16
    static let xl: CGFloat = 20
    static let xxl: CGFloat = 24
    static let xxxl: CGFloat = 32
    /// Screen side margin.
    static let gutter: CGFloat = 20
}

/// sm = chips/fields, md = rows, lg = cards, xl = paper sheet top.
enum ArcaRadius {
    static let sm: CGFloat = 10
    static let md: CGFloat = 14
    static let lg: CGFloat = 20
    static let xl: CGFloat = 28
}

// MARK: - Type

/// System font (SF Pro + Apple SD Gothic Neo for Hangul). Tight negative
/// tracking is what makes it read like the deck; line spacing is what makes
/// Korean breathe. Mockups use Pretendard, which is metrically close.
enum ArcaType: CaseIterable {
    case display, title1, title2, headline, body, sub, caption, eyebrow, document

    var size: CGFloat {
        switch self {
        case .display: 32
        case .title1: 26
        case .title2: 20
        case .headline: 16
        case .body: 15
        case .sub: 14
        case .caption, .eyebrow: 12.5
        case .document: 15.5
        }
    }
    var weight: Font.Weight {
        switch self {
        case .display, .title1, .title2: .bold
        case .headline, .eyebrow: .semibold
        case .body, .sub, .caption, .document: .regular
        }
    }
    /// Tracking in points (CSS em × size).
    var tracking: CGFloat {
        switch self {
        case .display: -1.4
        case .title1: -1.0
        case .title2: -0.6
        case .headline: -0.35
        case .body, .document: -0.25
        case .sub: -0.15
        case .caption: 0
        case .eyebrow: 0.75
        }
    }
    var lineSpacing: CGFloat {
        switch self {
        case .display, .title1, .caption, .eyebrow: 2
        case .title2, .headline: 3
        case .sub: 4
        case .body: 6
        case .document: 8
        }
    }
    var font: Font { .system(size: size, weight: weight) }
}

extension View {
    /// `.arcaText(.display)` — font, tracking and line spacing in one go.
    func arcaText(_ style: ArcaType) -> some View {
        font(style.font).tracking(style.tracking).lineSpacing(style.lineSpacing)
    }
}

// MARK: - Background: glow + vignette + grain

/// The night. Paint it once per screen behind everything:
/// `.arcaBackground(glow: .init(x: 0.5, y: 0.3))`.
struct ArcaBackground: View {
    /// Where the ember sits (unit point of the screen).
    var glow: UnitPoint = .init(x: 0.5, y: 0.3)
    /// 0…1. Home/onboarding ~0.6–0.8, lists ~0.4, recording ~0.85.
    var intensity: Double = 0.5
    var grain: Double = 0.3

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        // Alive but quiet: the ember drifts and the grain flows at 20 fps —
        // slow enough that more frames would be invisible. Reduce Motion and
        // a backgrounded app get the still version.
        TimelineView(.animation(minimumInterval: 1 / 20, paused: reduceMotion || scenePhase != .active)) { ctx in
            layers(t: reduceMotion ? 0 : ctx.date.timeIntervalSinceReferenceDate)
        }
        .ignoresSafeArea()
        // Paint inside the pane it backs. The glow is a RadialGradient scaled
        // 1.6x horizontally; without this clip it bled over the neighbouring
        // list column (the note pane is drawn after it, so it landed on top).
        .clipped()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func layers(t: Double) -> some View {
        GeometryReader { geo in
            let r = max(geo.size.width, geo.size.height)
            // Two slow Lissajous paths, periods ~40–70 s, a few % of the screen.
            let c = UnitPoint(x: glow.x + 0.045 * sin(t / 9.1), y: glow.y + 0.03 * sin(t / 11.3 + 1))
            let c2 = UnitPoint(x: glow.x - 0.18 + 0.08 * sin(t / 13.7 + 2), y: glow.y + 0.28 + 0.06 * cos(t / 10.9))
            let swell = 1 + 0.06 * sin(t / 6.7)
            ZStack {
                ArcaTheme.bg
                RadialGradient(colors: [ArcaTheme.emberDeep.opacity(intensity),
                                        ArcaTheme.emberDeep.opacity(intensity * 0.25),
                                        .clear],
                               center: c, startRadius: 0, endRadius: r * 0.42 * swell)
                    .scaleEffect(x: 1.6, y: 1, anchor: c)
                // A second, dimmer blob wandering lower down.
                RadialGradient(colors: [Color(hex: 0xC2410C).opacity(intensity * 0.35), .clear],
                               center: c2, startRadius: 0, endRadius: r * 0.3)
                RadialGradient(colors: [Color(hex: 0xFFAA6E).opacity(intensity * 0.55), .clear],
                               center: c, startRadius: 0, endRadius: r * 0.16 * swell)
                RadialGradient(colors: [.clear, .black.opacity(0.55)],
                               center: .center, startRadius: r * 0.35, endRadius: r * 0.75)
                GrainOverlay(opacity: grain, drift: t)
            }
        }
    }
}

/// Film grain, tiled from the 512px "ArcaGrain" asset (the deck's grain.png).
/// Only ever used inside `ArcaBackground` — never over a readable surface.
/// `drift` (seconds) slides the tile diagonally, ~10 pt/s, wrapping every tile.
struct GrainOverlay: View {
    var opacity: Double = 0.3
    var drift: Double = 0
    var body: some View {
        let tile: CGFloat = 512
        let dx = CGFloat((drift * 9).truncatingRemainder(dividingBy: Double(tile)))
        let dy = CGFloat((drift * 6).truncatingRemainder(dividingBy: Double(tile)))
        GeometryReader { geo in
            Image("ArcaGrain")
                .resizable(resizingMode: .tile)
                .frame(width: geo.size.width + tile, height: geo.size.height + tile)
                .offset(x: -dx, y: -dy)
        }
        .clipped()
        .opacity(opacity)
        .allowsHitTesting(false)
    }
}

extension View {
    func arcaBackground(glow: UnitPoint = .init(x: 0.5, y: 0.3), intensity: Double = 0.5, grain: Double = 0.3) -> some View {
        background { ArcaBackground(glow: glow, intensity: intensity, grain: grain) }
    }
}

// MARK: - Surfaces

extension View {
    /// Solid night card — lists, transcript, delegation card. No grain shows through.
    func arcaCard(radius: CGFloat = ArcaRadius.lg) -> some View {
        background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: radius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: radius, style: .continuous).strokeBorder(ArcaTheme.line))
    }

    /// The paper sheet a document sits on. Rounded top only; runs to the bottom edge.
    /// One paper sheet over the night: light scheme AND paper ink.
    ///
    /// The light scheme alone is not enough. The Mac shell sets
    /// `.foregroundStyle(.white)` on its whole tree, and an inherited concrete
    /// color beats the scheme, so every `Text` without its own style — the
    /// header date, "Participants", the transcript — rendered white on
    /// paper (invisible). The sheet now re-declares the paper ink and tint,
    /// so it reads the same wherever it is placed.
    func arcaPaperSheet() -> some View {
        foregroundStyle(ArcaTheme.pInk, ArcaTheme.pMute, ArcaTheme.pMute.opacity(0.7))
            .tint(ArcaTheme.pAccent)
            .background(ArcaTheme.paper,
                        in: UnevenRoundedRectangle(topLeadingRadius: ArcaRadius.xl - 2,
                                                   topTrailingRadius: ArcaRadius.xl - 2,
                                                   style: .continuous))
            .environment(\.colorScheme, .light)
    }
}

// MARK: - Buttons & chips

struct ArcaPrimaryButtonStyle: ButtonStyle {
    var height: CGFloat = 54
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 16.5, weight: .semibold)).tracking(-0.3)
            .foregroundStyle(.white)
            .frame(maxWidth: .infinity, minHeight: height)
            .background(LinearGradient(colors: [Color(hex: 0xFF8238), ArcaTheme.emberDeep],
                                       startPoint: .top, endPoint: .bottom),
                        in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .scaleEffect(configuration.isPressed ? 0.98 : 1)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

struct ArcaSecondaryButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 15, weight: .semibold)).tracking(-0.3)
            .foregroundStyle(ArcaTheme.ink)
            .frame(maxWidth: .infinity, minHeight: 48)
            .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: ArcaRadius.md, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: ArcaRadius.md, style: .continuous).strokeBorder(ArcaTheme.line2))
            .scaleEffect(configuration.isPressed ? 0.98 : 1)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

extension ButtonStyle where Self == ArcaPrimaryButtonStyle {
    static var arcaPrimary: ArcaPrimaryButtonStyle { ArcaPrimaryButtonStyle() }
}
extension ButtonStyle where Self == ArcaSecondaryButtonStyle {
    static var arcaSecondary: ArcaSecondaryButtonStyle { ArcaSecondaryButtonStyle() }
}

/// Capsule chip on night: "● 오늘 컨디션 82 · 좋음 ›".
struct ArcaChip: View {
    let text: String
    var dot: Color? = nil
    var chevron = false
    var body: some View {
        HStack(spacing: 7) {
            if let dot { Circle().fill(dot).frame(width: 7, height: 7) }
            Text(text).monospacedDigit()
            if chevron { Image(systemName: "chevron.right").font(.system(size: 10, weight: .bold)) }
        }
        .font(.system(size: 13.5, weight: .semibold)).tracking(-0.2)
        .foregroundStyle(ArcaTheme.dim)
        .padding(.horizontal, 13).frame(height: 32)
        .background(ArcaTheme.surface, in: Capsule())
        .overlay(Capsule().strokeBorder(ArcaTheme.line2))
    }
}

/// Two-segment switch on night (라이브러리: 회의록 | 위키).
struct ArcaSegmented<T: Hashable>: View {
    @Binding var selection: T
    let options: [(T, String)]
    var body: some View {
        HStack(spacing: 0) {
            ForEach(options.indices, id: \.self) { i in
                let (value, title) = options[i]
                Button { withAnimation(.easeOut(duration: 0.16)) { selection = value } } label: {
                    Text(title)
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(selection == value ? ArcaTheme.ink : ArcaTheme.mute)
                        .frame(maxWidth: .infinity, minHeight: 32)
                        .background(selection == value ? ArcaTheme.surface3 : .clear,
                                    in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                }
                .buttonStyle(.plain)
            }
        }
        .padding(3)
        .arcaCard(radius: 12)
    }
}

/// The one-strong-line headline: plain part + ember part. "민에 대해 / ARCA가 쓴 책."
struct ArcaHeadline: View {
    let plain: String
    let ember: String
    var style: ArcaType = .display
    var body: some View {
        (Text(plain).foregroundStyle(ArcaTheme.ink) + Text(ember).foregroundStyle(ArcaTheme.ember))
            .arcaText(style)
    }
}

// MARK: - Wiki / document components (on paper)

/// Section rule: "결정 ────────". Small accent caps + hairline.
struct WikiRule: View {
    let title: String
    var body: some View {
        HStack(spacing: 10) {
            Text(title).font(.system(size: 12.5, weight: .bold)).tracking(0.75).foregroundStyle(ArcaTheme.pAccent)
            Rectangle().fill(ArcaTheme.pLine).frame(height: 1)
        }
        .padding(.top, 26).padding(.bottom, 10)
        .accessibilityAddTraits(.isHeader)
    }
}

/// Where a sentence came from: "10/22 킥오프". DESIGN.md principle 1.
struct SourceTag: View {
    let text: String
    var body: some View {
        Text(text)
            .font(.system(size: 11.5, weight: .semibold))
            .foregroundStyle(ArcaTheme.pMute)
            .padding(.horizontal, 7).padding(.vertical, 1)
            .background(ArcaTheme.pTint, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
    }
}

struct TLDRBlock: View {
    let text: String
    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            Text("TL;DR").font(.system(size: 12, weight: .heavy)).tracking(1.1).foregroundStyle(ArcaTheme.pAccent)
            Text(LocalizedStringKey(text))
                .font(.system(size: 15.5, weight: .medium)).tracking(-0.35).lineSpacing(6)
                .foregroundStyle(ArcaTheme.pInk)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16).padding(.vertical, 14)
        .background(ArcaTheme.pTint, in: RoundedRectangle(cornerRadius: ArcaRadius.md, style: .continuous))
    }
}

struct PersonChip: View {
    let name: String
    let color: Color
    var body: some View {
        HStack(spacing: 6) {
            Text(String(name.suffix(name.count > 2 ? 2 : 1).prefix(1)))
                .font(.system(size: 10.5, weight: .bold)).foregroundStyle(.white)
                .frame(width: 22, height: 22).background(color, in: Circle())
            Text(name).font(.system(size: 13, weight: .semibold)).foregroundStyle(ArcaTheme.pInk)
        }
        .padding(.leading, 4).padding(.trailing, 11).frame(height: 30)
        .background(.white, in: Capsule())
        .overlay(Capsule().strokeBorder(ArcaTheme.pLine))
    }
}

/// Renders ARCA's markdown (meeting summary, wiki) as a document on paper.
/// Reuses `MarkdownBlockParser`; only the styling is new.
/// `##` → WikiRule, `###` / bold-only line → section title, bullets → soft dots.
struct WikiDocument: View {
    let markdown: String
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(Array(MarkdownBlockParser.parse(markdown).enumerated()), id: \.offset) { _, block in
                switch block {
                case .heading(let level, let text) where level <= 2:
                    WikiRule(title: text)
                case .heading(_, let text):
                    Text(inline(text)).font(.system(size: 17, weight: .bold)).tracking(-0.45)
                        .foregroundStyle(ArcaTheme.pInk).padding(.top, 14)
                case .paragraph(let text):
                    Text(inline(text)).arcaText(.document).foregroundStyle(ArcaTheme.pDim)
                case .bullets(let items):
                    VStack(alignment: .leading, spacing: 2) {
                        ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                            HStack(alignment: .firstTextBaseline, spacing: 10) {
                                Circle().fill(Color(hex: 0xCBBFB5)).frame(width: 5, height: 5).offset(y: -3)
                                Text(inline(item)).arcaText(.document).foregroundStyle(ArcaTheme.pDim)
                            }
                        }
                    }
                case .numbered(let items):
                    NumberedList(items: items)
                case .quote(let text):
                    Text(inline(text)).arcaText(.document).foregroundStyle(ArcaTheme.pInk)
                        .padding(.leading, 12)
                        .overlay(alignment: .leading) { Rectangle().fill(ArcaTheme.pAccent).frame(width: 2) }
                case .code(_, let code):
                    Text(code).font(.system(.footnote, design: .monospaced)).foregroundStyle(ArcaTheme.pDim)
                        .padding(12).frame(maxWidth: .infinity, alignment: .leading)
                        .background(ArcaTheme.pTint, in: RoundedRectangle(cornerRadius: ArcaRadius.sm))
                case .divider:
                    Rectangle().fill(ArcaTheme.pLine).frame(height: 1).padding(.vertical, 8)
                }
            }
        }
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// Bold runs go full ink so they read as emphasis on the dimmer body color.
    private func inline(_ text: String) -> AttributedString {
        var s = (try? AttributedString(markdown: text, options: .init(
            interpretedSyntax: .inlineOnlyPreservingWhitespace,
            failurePolicy: .returnPartiallyParsedIfPossible))) ?? AttributedString(text)
        let bold = s.runs.filter { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true }.map(\.range)
        for range in bold { s[range].foregroundColor = ArcaTheme.pInk }
        return s
    }
}

/// Decisions: dark numbered squares.
struct NumberedList: View {
    let items: [String]
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(items.enumerated()), id: \.offset) { i, item in
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Text("\(i + 1)").font(.system(size: 12, weight: .bold)).foregroundStyle(.white)
                        .frame(width: 18, height: 18)
                        .background(ArcaTheme.pInk, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    Text(LocalizedStringKey(item)).arcaText(.document).foregroundStyle(ArcaTheme.pDim)
                }
            }
        }
    }
}

/// "이 문단을 만든 기록" row: date + title + chevron, white on paper.
struct BacklinkRow: View {
    let date: Date
    let title: String
    var body: some View {
        HStack(spacing: 10) {
            Text(date, format: .dateTime.month(.defaultDigits).day())
                .font(.system(size: 12, weight: .semibold)).monospacedDigit()
                .foregroundStyle(ArcaTheme.pMute).frame(width: 42, alignment: .leading)
            Text(title).font(.system(size: 14.5, weight: .semibold)).tracking(-0.3)
                .foregroundStyle(ArcaTheme.pInk).lineLimit(1)
            Spacer(minLength: 4)
            Image(systemName: "chevron.right").font(.system(size: 12, weight: .semibold)).foregroundStyle(Color(hex: 0xB3AAB0))
        }
        .padding(.horizontal, 14).padding(.vertical, 12)
        .background(.white, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(ArcaTheme.pLine))
    }
}

// MARK: - Character

/// The rendered mascot, used with restraint: home hero, onboarding, recording,
/// empty states, the small avatar beside ARCA's chat replies. Nowhere else.
/// ARCA's one character: the red glass render (arca-labs-profile-v2/assets/brand,
/// pose-35 cut-out + its round pfp). Always aspect-fit at the image's own ratio
/// (548×640 and 1:1) — only the width is ever set, never both sides.
/// The one character on every screen: ARCA the jelly pet (see ArcaPet.swift).
/// Kept as an enum so every older call site picked up the living pet at once.
enum ArcaMascot {
    case full

    /// A living, decorative pet (breathes, blinks, glances). Square, never stretched.
    func image(width: CGFloat, mood: PetMood = .idle) -> some View {
        ArcaPet(size: width, mood: mood)
    }
}

/// ARCA's round avatar beside her words (chat, toasts, headers).
struct ArcaAvatarView: View {
    var size: CGFloat = 30
    var body: some View { ArcaPetAvatar(size: size) }
}

/// A real brand logo (simple-icons SVG, Assets "Brand-<slug>") on its brand tile.
/// Falls back to nothing: every slug used in code has an asset.
struct BrandMark: View {
    let slug: String
    var tile: Color
    var glyph: Color = .white
    var size: CGFloat = 32

    var body: some View {
        Image("Brand-\(slug)")
            .resizable().renderingMode(.template).scaledToFit()
            .foregroundStyle(glyph)
            .padding(size * 0.22)
            .frame(width: size, height: size)
            .background(tile, in: RoundedRectangle(cornerRadius: size * 0.28, style: .continuous))
            .accessibilityHidden(true)
    }

    /// Meeting apps the detector names ("Zoom", "Google Meet") → their logo.
    static func meetingApp(_ name: String, size: CGFloat = 16) -> BrandMark? {
        switch name {
        case "Zoom": BrandMark(slug: "zoom", tile: Color(hex: 0x0B5CFF), size: size)
        case "Google Meet": BrandMark(slug: "googlemeet", tile: Color(hex: 0x00897B), size: size)
        case "Slack": BrandMark(slug: "slack", tile: Color(hex: 0x4A154B), size: size)
        default: nil
        }
    }
}

/// Toss-style page: one job, one message, one button.
/// Big bold headline (left), one short sub line, the page's single control in
/// the middle, and a full-width primary button pinned to the bottom. A quiet
/// text button under it is the only allowed second way out ("나중에 할게요").
struct OneJobPage<Content: View>: View {
    let title: String
    var sub: String = ""
    let cta: String
    var ctaDisabled = false
    let action: () -> Void
    var secondary: (title: String, action: () -> Void)? = nil
    @ViewBuilder var content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 10) {
                Text(title)
                    .arcaText(.title1)
                    .foregroundStyle(ArcaTheme.ink)
                    .fixedSize(horizontal: false, vertical: true)
                if !sub.isEmpty {
                    Text(sub)
                        .arcaText(.body)
                        .foregroundStyle(ArcaTheme.mute)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.top, 24)
            content()
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            VStack(spacing: 6) {
                Button(cta, action: action)
                    .buttonStyle(.arcaPrimary)
                    .disabled(ctaDisabled)
                    .opacity(ctaDisabled ? 0.45 : 1)
                if let secondary {
                    Button(secondary.title, action: secondary.action)
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(ArcaTheme.mute)
                        .frame(maxWidth: .infinity, minHeight: 44)
                }
            }
            .padding(.bottom, 12)
        }
        .padding(.horizontal, ArcaSpacing.gutter)
    }
}

extension OneJobPage where Content == EmptyView {
    init(title: String, sub: String = "", cta: String, ctaDisabled: Bool = false,
         action: @escaping () -> Void, secondary: (title: String, action: () -> Void)? = nil) {
        self.init(title: title, sub: sub, cta: cta, ctaDisabled: ctaDisabled, action: action,
                  secondary: secondary, content: { EmptyView() })
    }
}

// MARK: - Kept as-is

/// Press feedback for any custom-content button (scale 0.97, 120ms ease-out).
struct ArcaPressStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.97 : 1)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

extension ButtonStyle where Self == ArcaPressStyle {
    static var arcaPress: ArcaPressStyle { ArcaPressStyle() }
}

/// ARCA's digital eyes on the pixel-robot face (SpiritFace). Unchanged.
enum PixelEyes {
    static var round: some View {
        PixelBlob(pattern: PixelBlob.roundEye)
            .fill(ArcaTheme.pixel)
            .shadow(color: ArcaTheme.pixel.opacity(0.75), radius: 1.5)
    }

    static var happy: some View {
        PixelBlob(pattern: PixelBlob.happyEye)
            .fill(ArcaTheme.pixel)
            .shadow(color: ArcaTheme.pixel.opacity(0.75), radius: 1.5)
    }
}

struct PixelBlob: Shape {
    let pattern: [[Bool]]

    static let roundEye: [[Bool]] = [
        [false, true, true, false],
        [true, true, true, true],
        [true, true, true, true],
        [false, true, true, false],
    ]

    static let happyEye: [[Bool]] = [
        [false, true, true, false],
        [true, false, false, true],
        [true, false, false, true],
        [false, false, false, false],
    ]

    func path(in rect: CGRect) -> Path {
        var path = Path()
        let rows = pattern.count
        let cols = pattern.first?.count ?? 0
        guard rows > 0, cols > 0 else { return path }
        let cellW = rect.width / CGFloat(cols)
        let cellH = rect.height / CGFloat(rows)
        for (r, row) in pattern.enumerated() {
            for (c, on) in row.enumerated() where on {
                path.addRect(CGRect(
                    x: rect.minX + CGFloat(c) * cellW,
                    y: rect.minY + CGFloat(r) * cellH,
                    width: cellW + 0.4,
                    height: cellH + 0.4))
            }
        }
        return path
    }
}
