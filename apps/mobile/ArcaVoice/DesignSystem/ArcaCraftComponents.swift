import ArcaVoiceKit
import SwiftUI

struct ArcaGlassStyle: ViewModifier {
    var radius: CGFloat = 26
    var floating = false
    var desktop = false
    var fill: Color = ArcaTheme.control
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        content.background {
            shape.fill(fill.opacity(desktop && scheme == .dark ? 0.92 : 0.9))
                .background(.ultraThinMaterial, in: shape)
                .overlay(shape.strokeBorder(
                    LinearGradient(colors: scheme == .light
                        ? [Color(hex: 0x101113).opacity(0.05), Color(hex: 0x101113).opacity(0.13)]
                        : desktop
                            ? [Color(hex: 0x6A6B6E).opacity(0.75), Color(hex: 0x5E5E60).opacity(0.55)]
                            : [Color(hex: 0x5E5E60), Color(hex: 0x656668)],
                        startPoint: .top, endPoint: .bottom), lineWidth: 1))
                .shadow(color: .black.opacity(desktop && scheme == .dark ? 0.20 : 0.05), radius: 2, y: 1)
                .shadow(color: .black.opacity(desktop && scheme == .dark ? (floating ? 0.32 : 0.24) : floating ? 0.08 : 0.06),
                        radius: floating ? 24 : 14, y: floating ? 8 : 4)
        }
    }
}

extension View {
    func arcaGlass(radius: CGFloat = 26, floating: Bool = false, fill: Color = ArcaTheme.control,
                   desktop: Bool = false) -> some View {
        modifier(ArcaGlassStyle(radius: radius, floating: floating, desktop: desktop, fill: fill))
    }
}

struct ArcaFloatingHeader<Leading: View, Center: View, Trailing: View>: View {
    var wingWidth: CGFloat = 74
    @ViewBuilder var leading: () -> Leading
    @ViewBuilder var center: () -> Center
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            ZStack(alignment: .topLeading) {
                Color.clear.frame(width: wingWidth, height: 0)
                leading()
            }
            .frame(width: wingWidth, alignment: .leading)
            Spacer(minLength: 0)
            center()
            Spacer(minLength: 0)
            ZStack(alignment: .topTrailing) {
                Color.clear.frame(width: wingWidth, height: 0)
                trailing()
            }
            .frame(width: wingWidth, alignment: .trailing)
        }
        .buttonStyle(.plain).foregroundStyle(ArcaTheme.ink)
        .frame(maxWidth: 408)
    }
}

struct ArcaHeaderTitlePill: View {
    var title: String
    var desktop = false

    var body: some View {
        Text(title).arcaTypography(size: 17, lineHeight: 22, weight: .medium, tracking: -0.17)
            .lineLimit(1).minimumScaleFactor(0.7)
            .padding(.horizontal, 16).frame(height: 42)
            .arcaGlass(radius: 21, desktop: desktop)
            .dynamicTypeSize(...DynamicTypeSize.xxLarge)
    }
}

struct ArcaHeaderRoundButton: View {
    var symbol: String? = nil
    var label: String
    var desktop = false
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            Group {
                if let symbol {
                    Image(systemName: symbol).font(.system(size: 20, weight: .medium))
                } else {
                    VStack(spacing: 4) {
                        Capsule().frame(width: 13, height: 2.1)
                        Capsule().frame(width: 13, height: 2.1)
                    }
                }
            }
            .frame(width: 43, height: 43).arcaGlass(radius: 21.5, desktop: desktop)
            .contentShape(.interaction, Rectangle())
        }
        .buttonStyle(.plain).foregroundStyle(ArcaTheme.ink).accessibilityLabel(label)
    }
}

/// An icon that stands on the page itself: no fill and no outline, 44 points to tap.
struct ArcaPlainIcon: View {
    var symbol: String

    var body: some View {
        Image(systemName: symbol).font(.system(size: 19, weight: .medium))
            .foregroundStyle(ArcaTheme.ink)
            .frame(width: 44, height: 44).contentShape(Rectangle())
    }
}

struct ArcaPlainIconButton: View {
    var symbol: String
    var label: String
    var action: () -> Void

    var body: some View {
        Button(action: action) { ArcaPlainIcon(symbol: symbol) }
            .buttonStyle(.arcaPress).accessibilityLabel(label)
    }
}

/// The top of a page for reading: the way back, at most two icons, and between
/// them what the page is once its own title has scrolled away.
struct ArcaReadingHeader<Center: View, Trailing: View>: View {
    var back: () -> Void
    @ViewBuilder var center: () -> Center
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        ZStack {
            center().padding(.horizontal, 92)
            HStack(spacing: 0) {
                ArcaPlainIconButton(symbol: "chevron.left", label: L("뒤로", "Back"), action: back)
                Spacer(minLength: 0)
                trailing()
            }
        }
        .foregroundStyle(ArcaTheme.ink)
        // The chevron itself, not its tap area, lines up with the text below.
        .padding(.horizontal, 4)
        .frame(maxWidth: ArcaReading.width + 2 * ArcaReading.margin).frame(minHeight: 44)
        .frame(maxWidth: .infinity)
        .background { ArcaSwipeBack().frame(width: 0, height: 0).accessibilityHidden(true) }
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
    }
}

/// UIKit turns off the swipe back from the edge together with its own bar. A
/// page with this header keeps it.
private struct ArcaSwipeBack: UIViewControllerRepresentable {
    func makeUIViewController(context: Context) -> Keeper { Keeper() }
    func updateUIViewController(_ keeper: Keeper, context: Context) {}

    final class Keeper: UIViewController, UIGestureRecognizerDelegate {
        private weak var swipe: UIGestureRecognizer?
        private weak var usual: (any UIGestureRecognizerDelegate)?

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            guard let edge = navigationController?.interactivePopGestureRecognizer, edge.delegate !== self else { return }
            swipe = edge
            usual = edge.delegate
            edge.delegate = self
        }

        override func viewWillDisappear(_ animated: Bool) {
            super.viewWillDisappear(animated)
            if swipe?.delegate === self { swipe?.delegate = usual }
        }

        /// At the bottom of the stack there is nothing to go back to, and trying hangs it.
        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard let navigationController else { return false }
            return navigationController.viewControllers.count > 1 && navigationController.transitionCoordinator == nil
        }
    }
}

/// The column every page for reading shares.
enum ArcaReading {
    static let margin: CGFloat = 20
    static let width: CGFloat = 400
}

/// The parts of one document as words, with a line under the one being read.
struct ArcaTextTabs<T: Hashable>: View {
    @Binding var selection: T
    let options: [(T, String)]
    @Namespace private var line
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: 24) {
            ForEach(options.indices, id: \.self) { index in
                let (value, title) = options[index]
                let isSelected = selection == value
                Button { withAnimation(reduceMotion ? nil : .smooth(duration: 0.25)) { selection = value } } label: {
                    Text(title).arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                        .foregroundStyle(isSelected ? ArcaTheme.ink : ArcaTheme.mute)
                        .frame(minHeight: 44)
                        .overlay(alignment: .bottom) {
                            if isSelected {
                                Rectangle().fill(ArcaTheme.ink).frame(height: 2).matchedGeometryEffect(id: "line", in: line)
                            }
                        }
                        .contentShape(.interaction, Rectangle().inset(by: -10))
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(isSelected ? .isSelected : [])
            }
            Spacer(minLength: 0)
        }
        .overlay(alignment: .bottom) { ArcaHairline() }
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
    }
}

/// The line between two rows. Space comes first; this is for where space is not enough.
struct ArcaHairline: View {
    var body: some View {
        Rectangle().fill(ArcaTheme.hairline).frame(height: 1).accessibilityHidden(true)
    }
}

/// A button with a word in it. `prominent` is for the one thing a page asks for.
struct ArcaWordButton: View {
    var title: String
    var prominent = false
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title).arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                .foregroundStyle(prominent ? ArcaTheme.primaryGlyph : ArcaTheme.ink)
                .padding(.horizontal, 16).frame(minHeight: 36)
                .background(prominent ? ArcaTheme.primaryButton : ArcaTheme.surface, in: Capsule())
                .contentShape(.interaction, Rectangle().inset(by: -4))
        }
        .buttonStyle(.arcaPress)
    }
}

/// Something the person can answer, open or approve. The outline is the only card there is.
struct ArcaOutlinedNotice<Content: View>: View {
    @ViewBuilder var content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 10, content: content)
            .padding(16).frame(maxWidth: .infinity, alignment: .leading)
            .overlay(RoundedRectangle(cornerRadius: ArcaRadius.md, style: .continuous).strokeBorder(ArcaTheme.line2))
    }
}

struct ArcaHeaderCapsuleButton: View {
    var title: String
    var desktop = false
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title).arcaTypography(size: 17, lineHeight: 22, weight: .medium, tracking: -0.17)
                .lineLimit(1).minimumScaleFactor(0.7)
                .frame(width: 74, height: 42).arcaGlass(radius: 21, desktop: desktop)
                .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        }
        .buttonStyle(.plain).foregroundStyle(ArcaTheme.ink)
    }
}

struct ArcaHeaderIdentity<Avatar: View>: View {
    var name: String
    var desktop: Bool = false
    @ViewBuilder var avatar: () -> Avatar

    var body: some View {
        VStack(spacing: -6) {
            avatar().frame(width: 58, height: 58).zIndex(1)
            Text(name).arcaTypography(size: 16.5, lineHeight: 22, weight: .medium, tracking: -0.165)
                .lineLimit(1).minimumScaleFactor(0.7)
                .frame(width: 66, height: 33).arcaGlass(radius: 16.5, desktop: desktop)
                .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        }
    }
}

struct ArcaTextBubble<Content: View>: View {
    var isUser = false
    var joinsPrevious = false
    var joinsNext = false
    @ViewBuilder var content: () -> Content

    var body: some View {
        content()
            .arcaTypography(size: 16, lineHeight: 20, tracking: -0.16)
            .foregroundStyle(isUser ? ArcaTheme.userInk : ArcaTheme.ink)
            .tint(ArcaTheme.link)
            .padding(.horizontal, 14).padding(.vertical, 11)
            .background(isUser ? ArcaTheme.userBubble : ArcaTheme.surface, in: shape)
            .frame(maxWidth: isUser ? 304 : 394, alignment: isUser ? .trailing : .leading)
    }

    private var shape: UnevenRoundedRectangle {
        UnevenRoundedRectangle(
            topLeadingRadius: !isUser && joinsPrevious ? ArcaRadius.joined : ArcaRadius.bubble,
            bottomLeadingRadius: !isUser && joinsNext ? ArcaRadius.joined : ArcaRadius.bubble,
            bottomTrailingRadius: isUser && joinsNext ? ArcaRadius.joined : ArcaRadius.bubble,
            topTrailingRadius: isUser && joinsPrevious ? ArcaRadius.joined : ArcaRadius.bubble, style: .continuous)
    }
}

struct ArcaInfoCard<Content: View>: View {
    var maxWidth: CGFloat = 394
    var bottomPadding: CGFloat = 18
    @ViewBuilder var content: () -> Content
    var body: some View {
        VStack(alignment: .leading, spacing: 12, content: content)
            .padding(.horizontal, 18).padding(.top, 21).padding(.bottom, bottomPadding)
            .frame(maxWidth: maxWidth, alignment: .leading)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
            .foregroundStyle(ArcaTheme.ink)
    }
}

struct ArcaInfoField: View {
    var label: String
    var value: String
    var valueIsMarkdown = false

    private var valueText: Text {
        if valueIsMarkdown { return Text(MarkdownInlineText.attributed(value, tint: ArcaTheme.link)) }
        return Text(value)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(label).arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.dim)
            valueText.arcaTypography(size: 15, lineHeight: 20, tracking: -0.15).foregroundStyle(ArcaTheme.ink)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct ArcaInfoFields<Content: View>: View {
    @ViewBuilder var content: () -> Content
    var body: some View {
        VStack(alignment: .leading, spacing: 9, content: content)
    }
}

struct ArcaInsetPill<Content: View>: View {
    @Environment(\.colorScheme) private var scheme
    @ViewBuilder var content: () -> Content
    var body: some View {
        content().arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
            .foregroundStyle(ArcaTheme.ink)
            .frame(maxWidth: .infinity, minHeight: 50)
            .background {
                Capsule().fill(ArcaTheme.surface2)
                    .overlay(Capsule().strokeBorder(Color(hex: 0x101113).opacity(scheme == .light ? 0.05 : 0), lineWidth: 1))
                    .shadow(color: .black.opacity(scheme == .light ? 0.04 : 0), radius: 2, y: 1)
            }
    }
}

struct ArcaActionCard<Action: View>: View {
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    var caption: String
    var symbol: String
    var symbolAsset: String? = nil
    var captionLineLimit: Int? = nil
    var captionInsets = EdgeInsets()
    var selected = false
    var trailingLabel: String? = nil
    var captionNote: String? = nil
    var captionNoteAccent = false
    var captionIsMarkdown = false
    @ViewBuilder var action: () -> Action

    private var captionText: Text {
        if captionIsMarkdown { return Text(MarkdownInlineText.attributed(caption, tint: ArcaTheme.link, allowsLinks: false)) }
        return Text(caption)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            VStack(alignment: .leading, spacing: 3) {
                Group {
                    if dynamicTypeSize.isAccessibilitySize, let trailingLabel {
                        HStack(alignment: .top, spacing: 7.33) {
                            if let symbolAsset {
                                Image(symbolAsset).resizable().renderingMode(.template).frame(width: 18, height: 18)
                            } else {
                                Image(systemName: symbol).font(.system(size: 18, weight: .medium))
                            }
                            VStack(alignment: .leading, spacing: 4) {
                                captionText
                                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                                    .fixedSize(horizontal: false, vertical: true)
                                Text(trailingLabel)
                                    .arcaTypography(size: 13, lineHeight: 16)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    } else {
                        HStack(spacing: 7.33) {
                            if let symbolAsset {
                                Image(symbolAsset).resizable().renderingMode(.template).frame(width: 18, height: 18)
                            } else {
                                Image(systemName: symbol).font(.system(size: 18, weight: .medium))
                            }
                            captionText.arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                                .lineLimit(captionLineLimit ?? (trailingLabel == nil ? nil : 1))
                                .layoutPriority(trailingLabel == nil ? 0 : 1)
                            if let trailingLabel {
                                Spacer(minLength: 4)
                                Text(trailingLabel)
                                    .arcaTypography(size: 13, lineHeight: 16)
                                    .lineLimit(1)
                                    .layoutPriority(1)
                                    .multilineTextAlignment(.trailing)
                            }
                        }
                    }
                }
                .foregroundStyle(ArcaTheme.mute)
                .frame(height: captionLineLimit == 1 ? 20 : nil)
                .padding(captionInsets)
                .frame(maxWidth: .infinity, alignment: .leading)
                if let captionNote {
                    Text(captionNote)
                        .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                        .foregroundStyle(captionNoteAccent ? ArcaTheme.o1 : ArcaTheme.mute)
                        .padding(.leading, 25.33)
                }
            }
            ArcaInsetPill(content: action)
                .lineLimit(1)
                .minimumScaleFactor(0.5)
        }
        .offset(x: selected ? 1.5 : 0, y: selected ? 1.5 : 0)
        .padding(.horizontal, 16).padding(.top, 20).padding(.bottom, 16)
        .frame(maxWidth: 342, minHeight: 126)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
        .overlay {
            if selected {
                RoundedRectangle(cornerRadius: 26, style: .continuous)
                    .strokeBorder(ArcaTheme.ink.opacity(0.85), lineWidth: 1.5)
                    .allowsHitTesting(false)
            }
        }
    }
}

struct ArcaListCard<Content: View>: View {
    @ViewBuilder var content: () -> Content
    var body: some View {
        VStack(spacing: 0, content: content)
            .frame(maxWidth: 394)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
    }
}

struct ArcaListRow<Content: View>: View {
    var height: CGFloat = 58
    var showsSeparator = true
    @ViewBuilder var content: () -> Content
    var body: some View {
        content().arcaTypography(size: 15, lineHeight: 20, tracking: -0.15).foregroundStyle(ArcaTheme.ink)
            .frame(maxWidth: .infinity, minHeight: height, alignment: .leading)
            .padding(.horizontal, 18)
            .overlay(alignment: .bottom) {
                if showsSeparator { Rectangle().fill(ArcaTheme.line).frame(height: 1).padding(.horizontal, 18) }
            }
    }
}

struct ArcaComposerShell<Content: View>: View {
    var desktop = false
    @ViewBuilder var content: () -> Content
    var body: some View {
        HStack(spacing: 11, content: content)
            .padding(.leading, 14).padding(.trailing, 7).padding(.vertical, 8)
            .frame(maxWidth: 392, minHeight: 52)
            .arcaGlass(radius: 26, floating: true, desktop: desktop)
    }
}

struct ArcaPrimaryRoundButton: View {
    var symbol: String
    var label: String
    var action: () -> Void
    var body: some View {
        Button(action: action) {
            Image(systemName: symbol).font(.system(size: 18, weight: .medium))
                .foregroundStyle(ArcaTheme.primaryGlyph)
                .frame(width: 36, height: 36).background(ArcaTheme.primaryButton, in: Circle())
        }
        .buttonStyle(.plain).accessibilityLabel(label)
    }
}

struct ArcaFloatingTabBar: View {
    @Binding var selection: ArcaPhoneTab
    var body: some View {
        GeometryReader { geometry in
            let selectedWidth = min(107, (geometry.size.width - 8) * 107 / 391)
            HStack(spacing: 0) {
                ForEach(ArcaPhoneTab.allCases) { tab in
                    Button {
                        withAnimation(.spring(response: 0.32, dampingFraction: 0.82)) { selection = tab }
                    } label: {
                        Group {
                            if tab == .chat {
                                // The Mac nav's chat glyph: the one Arca character.
                                Image("ArcaCurrentCharacter").resizable().scaledToFit()
                                    .frame(width: 30, height: 30)
                            } else if let asset = tab.asset {
                                Image(asset).resizable().renderingMode(.template).scaledToFit()
                                    .frame(width: 24, height: 24)
                            }
                        }
                        .frame(maxWidth: .infinity).frame(height: 54)
                        .contentShape(Rectangle())
                        .foregroundStyle(ArcaTheme.ink)
                        .background {
                            if selection == tab { Capsule().fill(ArcaTheme.selectedTab) }
                        }
                    }
                    .frame(width: selection == tab ? selectedWidth : (geometry.size.width - 8 - selectedWidth) / 3)
                    .accessibilityLabel(tab.title)
                    .accessibilityIdentifier(tab.accessibilityID)
                    .accessibilityAddTraits(selection == tab ? .isSelected : [])
                }
            }
            .padding(4).buttonStyle(.plain)
        }
        .sensoryFeedback(.selection, trigger: selection)
        .frame(maxWidth: 399).frame(height: 62)
        .arcaGlass(radius: 31, floating: true, fill: ArcaTheme.tabBar)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isTabBar)
    }
}
