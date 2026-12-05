import SwiftUI
import ArcaVoiceKit
#if os(iOS)
import UIKit
#elseif os(macOS)
import AppKit
#endif

extension Color {
    static var petOrnamentInk: Color { ArcaTheme.ink }
}

// Adaptive colors for light and dark appearances.
enum ArcaTheme {
    static let bg = Color.adaptive(light: 0xFFFFFF, dark: 0x101113)
    static let surface = Color.adaptive(light: 0xF1F2F5, dark: 0x25272D)
    static let surface2 = Color.adaptive(light: 0xFFFFFF, dark: 0x1B1D21)
    static let surface3 = Color.adaptive(light: 0xE8E9ED, dark: 0x353536)
    #if os(macOS)
    static let line = Color.adaptive(light: 0x101113, dark: 0xF4F5F7).opacity(0.07)
    #else
    static let line = Color.adaptive(light: 0x101113, dark: 0x5E5E60, lightOpacity: 0.07)
    #endif
    static let line2 = Color.adaptive(light: 0x101113, dark: 0x656668).opacity(0.18)
    static let ink = Color.adaptive(light: 0x101113, dark: 0xF4F5F7)
    static let dim = Color.adaptive(light: 0x4A4E57, dark: 0xB7BAC3)
    static let mute = Color.adaptive(light: 0x5F636C, dark: 0x8D8E92)
    static let faint = Color.adaptive(light: 0x5F636C, dark: 0x9195A1)
    static let link = Color.adaptive(light: 0x2A5FC4, dark: 0x82A8F8)
    static let userBubble = Color(hex: 0xFDB487)
    static let userInk = Color(hex: 0x101113)
    static let control = Color.adaptive(light: 0xFFFFFF, dark: 0x131414)
    static let tabBar = Color.adaptive(light: 0xFFFFFF, dark: 0x141415)
    static let selectedTab = surface3
    static let primaryButton = ink
    static let primaryGlyph = bg
    // The reference placeholder fails contrast; muted text remains readable.
    static let placeholder = mute
    static let o1 = Color.adaptive(light: 0xB8400C, dark: 0xFF914E)
    static let ember = Color.adaptive(light: 0xE8590C, dark: 0xFF7A2E)
    static let emberDeep = Color.adaptive(light: 0xE8590C, dark: 0xFF6000)
    static let rec = Color(hex: 0xFF4A1C)
    static let live = Color.adaptive(light: 0x23A55A, dark: 0x4CD98A)
    #if os(macOS)
    static let progressTrack = Color.adaptive(light: 0xDADCE2, dark: 0x3C3E45)
    #endif

    // Paper — the clean reading surface
    static let paper     = Color(hex: 0xFDFAF6)
    static let pInk      = Color(hex: 0x17151A)
    static let pDim      = Color(hex: 0x46414C)
    static let pMute     = Color(hex: 0x7B7580)
    static let pLine     = Color(hex: 0xEBE4DD)
    static let pTint     = Color(hex: 0xF5EEE7)
    static let pAccent   = Color(hex: 0xD9480F)   // darker ember: AA on paper

    static let recording = rec
    static let idle = ember
    /// ARCA's face color on the pixel robot (SpiritFace). Unchanged — the face is its own thing.
    static let pixel = Color(red: 0.32, green: 0.91, blue: 0.90)
    /// Shared adaptive screen background.
    static let spiritNight = bg

    /// Speaker palette — tuned to sit on both night and paper.
    static let speakerColors: [Color] = [
        Color(hex: 0xFF6000), Color(hex: 0x3B6FD8), Color(hex: 0x2A9D6F), Color(hex: 0x8A5CD0),
        Color(hex: 0xD6457A), Color(hex: 0x1C93A8), Color(hex: 0xB7791F), Color(hex: 0x5B6B8C),
    ]
}

extension Color {
    static func adaptive(light: UInt32, dark: UInt32, lightOpacity: Double = 1) -> Color {
        #if os(iOS)
        Color(uiColor: UIColor { traits in
            let value = traits.userInterfaceStyle == .dark ? dark : light
            return UIColor(red: Double((value >> 16) & 255) / 255,
                           green: Double((value >> 8) & 255) / 255,
                           blue: Double(value & 255) / 255,
                           alpha: traits.userInterfaceStyle == .dark ? 1 : lightOpacity)
        })
        #else
        Color(nsColor: NSColor(name: nil) { appearance in
            let value = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? dark : light
            return NSColor(srgbRed: Double((value >> 16) & 255) / 255,
                           green: Double((value >> 8) & 255) / 255,
                           blue: Double(value & 255) / 255,
                           alpha: appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? 1 : lightOpacity)
        })
        #endif
    }

    init(hex: UInt32, opacity: Double = 1) {
        self.init(.sRGB,
                  red: Double((hex >> 16) & 0xFF) / 255,
                  green: Double((hex >> 8) & 0xFF) / 255,
                  blue: Double(hex & 0xFF) / 255,
                  opacity: opacity)
    }
}

// Compatibility tokens for mac-sync surfaces not redesigned in PR #13.
enum ChatInk {
    static let primary = ArcaTheme.ink
    static let secondary = ArcaTheme.dim
    static let tertiary = ArcaTheme.mute
    static let muted = ArcaTheme.faint
    static let accent = ArcaTheme.ember
    static let onAccent = Color.black
}

enum ChatType {
    static let body = ArcaFont.font(16)
    static let small = ArcaFont.font(13)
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
    static let gutter: CGFloat = 16
}

/// sm = chips/fields, md = rows, lg = cards, xl = paper sheet top.
enum ArcaRadius {
    static let sm: CGFloat = 10
    static let md: CGFloat = 14
    static let lg: CGFloat = 26
    static let xl: CGFloat = 30
    static let bubble: CGFloat = 22
    static let joined: CGFloat = 6
}

// MARK: - Type

/// Plus Jakarta Sans for Latin; Core Text supplies system Hangul fallback.
enum ArcaType: CaseIterable {
    case display, title1, title2, headline, body, sub, caption, eyebrow, document

    var size: CGFloat {
        switch self {
        case .display: 32
        case .title1: 26
        case .title2: 20
        case .headline, .body, .document: 16
        case .sub: 15
        case .caption, .eyebrow: 13
        }
    }
    var weight: Font.Weight {
        switch self {
        case .display, .title1, .title2: .bold
        case .headline, .eyebrow: .semibold
        default: .regular
        }
    }
    var tracking: CGFloat {
        switch self {
        case .title2: -size * 0.016
        case .title1, .display: -size * 0.024
        case .caption, .eyebrow: 0
        default: -size * 0.01
        }
    }
    var lineHeight: CGFloat {
        switch self {
        case .display: 40
        case .title1: 32
        case .title2: 26
        case .headline, .body, .sub: 20
        case .caption, .eyebrow: 16
        case .document: 28
        }
    }
    var font: Font { ArcaFont.font(size, weight: weight) }
}

extension View {
    /// `.arcaText(.display)` — font, tracking and line spacing in one go.
    func arcaText(_ style: ArcaType) -> some View {
        arcaTypography(size: style.size, lineHeight: style.lineHeight,
                       weight: style.weight, tracking: style.tracking)
    }
}

// MARK: - Background

/// Neutral adaptive screen background.
struct ArcaBackground: View {
    var body: some View {
        ArcaTheme.bg.ignoresSafeArea().allowsHitTesting(false).accessibilityHidden(true)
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
            #if os(macOS)
            .arcaInteractiveCursor()
            #endif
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
            #if os(macOS)
            .arcaInteractiveCursor()
            #endif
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

/// Glass segmented control, 408 × 44 at the reference width.
struct ArcaSegmented<T: Hashable>: View {
    @Binding var selection: T
    let options: [(T, String)]
    var body: some View {
        HStack(spacing: 0) {
            ForEach(options.indices, id: \.self) { i in
                let (value, title) = options[i]
                Button { withAnimation(.easeOut(duration: 0.16)) { selection = value } } label: {
                    Text(title).arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                        .foregroundStyle(selection == value ? ArcaTheme.ink : ArcaTheme.mute)
                        .frame(maxWidth: .infinity).frame(height: 36)
                        .contentShape(Capsule())
                        .background(selection == value ? ArcaTheme.selectedTab : .clear, in: Capsule())
                }
                .buttonStyle(.plain)
            }
        }
        .padding(4).frame(maxWidth: 408).frame(height: 44).arcaGlass(radius: 22)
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
    let title: AttributedString

    init(title: String) { self.title = AttributedString(title) }
    init(markdown: String) {
        self.title = MarkdownInlineText.attributed(markdown, tint: ArcaTheme.pAccent)
    }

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
    private let blocks: [MarkdownBlockParser.Block]

    init(markdown: String) { blocks = MarkdownBlockParser.parse(markdown) }

    private init(blocks: [MarkdownBlockParser.Block]) { self.blocks = blocks }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                switch block {
                case .heading(let level, let text) where level <= 2:
                    WikiRule(markdown: text)
                case .heading(_, let text):
                    Text(inline(text)).font(.system(size: 17, weight: .bold)).tracking(-0.45)
                        .foregroundStyle(ArcaTheme.pInk).padding(.top, 14)
                case .paragraph(let text):
                    Text(inline(text)).arcaText(.document).foregroundStyle(ArcaTheme.pDim)
                case .bullets(let items):
                    VStack(alignment: .leading, spacing: 2) {
                        ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                            HStack(alignment: .firstTextBaseline, spacing: 10) {
                                if let task = MarkdownInlineParser.taskListItem(item) {
                                    MarkdownTaskCheckbox(checked: task.checked)
                                    Text(inline(task.text)).arcaText(.document).foregroundStyle(ArcaTheme.pDim)
                                } else {
                                    Circle().fill(Color(hex: 0xCBBFB5)).frame(width: 5, height: 5).offset(y: -3)
                                    Text(inline(item)).arcaText(.document).foregroundStyle(ArcaTheme.pDim)
                                }
                            }
                        }
                    }
                case .numbered(let start, let items):
                    NumberedList(items: items, start: start)
                case .structuredList:
                    MarkdownListRows(rows: block.listRows, font: .system(size: 12), markerColor: ArcaTheme.pDim) { row in
                        VStack(alignment: .leading, spacing: 4) {
                            if let text = row.text {
                                Text(inline(text)).arcaText(.document).foregroundStyle(ArcaTheme.pDim)
                            }
                            if !row.body.isEmpty { AnyView(WikiDocument(blocks: row.body)) }
                        }
                    }
                case .literal(let text):
                    Text(text).arcaText(.document).foregroundStyle(ArcaTheme.pDim)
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
                case .table(let table):
                    MarkdownTable(table: table, tint: ArcaTheme.pAccent,
                                  headerSurface: ArcaTheme.pTint, rule: ArcaTheme.pLine)
                        .arcaText(.document)
                        .foregroundStyle(ArcaTheme.pInk)
                }
            }
        }
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// Bold runs go full ink so they read as emphasis on the dimmer body color.
    private func inline(_ text: String) -> AttributedString {
        var s = MarkdownInlineText.styled(MarkdownInlineParser.parse(text), tint: ArcaTheme.pAccent)
        let bold = s.runs.filter { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true }.map(\.range)
        for range in bold { s[range].foregroundColor = ArcaTheme.pInk }
        return s
    }
}

/// Decisions: dark numbered squares.
struct NumberedList: View {
    let items: [String]
    var start: Int = 1
    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(items.enumerated()), id: \.offset) { i, item in
                let task = MarkdownInlineParser.taskListItem(item)
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Text("\(start + i)").font(.system(size: 12, weight: .bold)).foregroundStyle(.white)
                        .frame(width: 18, height: 18)
                        .background(ArcaTheme.pInk, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    if let task {
                        MarkdownTaskCheckbox(checked: task.checked)
                    }
                    MarkdownInlineText(task?.text ?? item, tint: ArcaTheme.pAccent).arcaText(.document).foregroundStyle(ArcaTheme.pDim)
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
    /// iPhone: the Mac app's character art, so both screens show one Arca.
    @ViewBuilder
    func image(width: CGFloat, mood: PetMood = .idle) -> some View {
        #if os(iOS)
        Image("ArcaCurrentCharacter").resizable().scaledToFit()
            .frame(width: width, height: width).accessibilityHidden(true)
        #else
        ArcaPet(size: width, mood: mood)
        #endif
    }
}

/// ARCA's round avatar beside her words (chat, toasts, headers).
struct ArcaAvatarView: View {
    var size: CGFloat = 30
    var body: some View {
        #if os(iOS)
        Image("ArcaCurrentCharacter").resizable().scaledToFit()
            .frame(width: size * 0.86, height: size * 0.86)
            .frame(width: size, height: size)
            .accessibilityHidden(true)
        #else
        ArcaPetAvatar(size: size)
        #endif
    }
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
            #if os(macOS)
            .arcaInteractiveCursor()
            #endif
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
