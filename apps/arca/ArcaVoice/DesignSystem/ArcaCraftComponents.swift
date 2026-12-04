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
                    #if os(macOS)
                    Image(systemName: symbol).font(.system(
                        size: desktop ? Self.desktopSize(for: symbol) : 20,
                        weight: .medium))
                    #else
                    Image(systemName: symbol).font(.system(size: 20, weight: .medium))
                    #endif
                } else {
                    VStack(spacing: 4) {
                        Capsule().frame(width: 13, height: 2.1)
                        Capsule().frame(width: 13, height: 2.1)
                    }
                }
            }
            .frame(width: 43, height: 43).arcaGlass(radius: 21.5, desktop: desktop)
            #if os(iOS)
            .contentShape(.interaction, Rectangle())
            #endif
        }
        .buttonStyle(.plain).foregroundStyle(ArcaTheme.ink).accessibilityLabel(label)
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
    }
    #if os(macOS)

    private static func desktopSize(for symbol: String) -> CGFloat {
        switch symbol {
        case "chevron.left", "chevron.right": 14
        case "magnifyingglass": 17.5
        case "globe": 18.5
        case "bubble": 17.75
        default: 20
        }
    }
    #endif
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
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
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
    #if os(macOS)
    var symbolSize: CGFloat = 18
    #endif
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
                                    #if os(macOS)
                                    .accessibilityHidden(true)
                                    #endif
                            } else {
                                #if os(macOS)
                                Image(systemName: symbol).font(.system(size: symbolSize, weight: .medium))
                                #else
                                Image(systemName: symbol).font(.system(size: 18, weight: .medium))
                                #endif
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
                                    #if os(macOS)
                                    .accessibilityHidden(true)
                                    #endif
                            } else {
                                #if os(macOS)
                                Image(systemName: symbol).font(.system(size: symbolSize, weight: .medium))
                                    .frame(width: symbolSize == 18 ? nil : 18)
                                #else
                                Image(systemName: symbol).font(.system(size: 18, weight: .medium))
                                #endif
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

#if os(macOS)
/// The warm light behind the companion on new chat and in the recorder, drawn as a
/// radial falloff because layer blur on this shape does not reach the Mac window.
struct ArcaCompanionGlow: View {
    private static let stops: [(location: CGFloat, opacity: Double)] = [
        (0, 0.22), (0.38, 0.215), (0.46, 0.204), (0.54, 0.181), (0.62, 0.145),
        (0.69, 0.101), (0.77, 0.058), (0.85, 0.028), (0.92, 0.01), (1, 0),
    ]

    var body: some View {
        RadialGradient(stops: Self.stops.map { Gradient.Stop(color: Color(hex: 0xFF8A3D).opacity($0.opacity), location: $0.location) },
                       center: .center, startRadius: 0, endRadius: 130)
            .frame(width: 260, height: 260)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}

/// The trailing chevron of a navigating row: the 16 pt line glyph of the Mac frames.
struct ArcaRowChevron: View {
    var body: some View {
        Image(systemName: "chevron.right")
            .font(.system(size: 11, weight: .bold))
            .foregroundStyle(Color.adaptive(light: 0xA3A7B0, dark: 0x6B6E76))
            .frame(width: 16, height: 16)
            .accessibilityHidden(true)
    }
}

#endif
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
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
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
