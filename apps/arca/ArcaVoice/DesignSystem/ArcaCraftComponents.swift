import SwiftUI

struct ArcaGlassStyle: ViewModifier {
    var radius: CGFloat = 26
    var floating = false
    var fill: Color = ArcaTheme.control
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        content.background {
            shape.fill(fill.opacity(0.9))
                .background(.ultraThinMaterial, in: shape)
                .overlay(shape.strokeBorder(
                    LinearGradient(colors: scheme == .light
                        ? [Color(hex: 0x101113).opacity(0.05), Color(hex: 0x101113).opacity(0.13)]
                        : [Color(hex: 0x5E5E60), Color(hex: 0x656668)],
                        startPoint: .top, endPoint: .bottom), lineWidth: 1))
                .shadow(color: .black.opacity(0.05), radius: 2, y: 1)
                .shadow(color: .black.opacity(floating ? 0.08 : 0.06), radius: floating ? 24 : 14, y: floating ? 8 : 4)
        }
    }
}

extension View {
    func arcaGlass(radius: CGFloat = 26, floating: Bool = false, fill: Color = ArcaTheme.control) -> some View {
        modifier(ArcaGlassStyle(radius: radius, floating: floating, fill: fill))
    }
}

struct ArcaFloatingHeader<Avatar: View>: View {
    var name = "ARCA"
    var leadingSymbol: String? = nil
    var leadingLabel: String
    var trailingTitle: String
    var onLeading: () -> Void
    var onTrailing: () -> Void
    @ViewBuilder var avatar: () -> Avatar

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            Button(action: onLeading) {
                Group {
                    if let leadingSymbol {
                        Image(systemName: leadingSymbol).font(.system(size: 20, weight: .medium))
                    } else {
                        VStack(spacing: 4) {
                            Capsule().frame(width: 13, height: 2.1)
                            Capsule().frame(width: 13, height: 2.1)
                        }
                    }
                }
                .frame(width: 43, height: 43).arcaGlass(radius: 21.5)
            }
            .accessibilityLabel(leadingLabel)
            .frame(width: 74, alignment: .leading)
            Spacer(minLength: 0)
            VStack(spacing: -6) {
                avatar().frame(width: 58, height: 58).clipShape(Circle()).zIndex(1)
                Text(name).font(ArcaFont.font(16.5, weight: .medium)).tracking(-0.165)
                    .lineLimit(1).minimumScaleFactor(0.7)
                    .frame(width: 66, height: 33).arcaGlass(radius: 16.5)
            }
            Spacer(minLength: 0)
            Button(action: onTrailing) {
                Text(trailingTitle).font(ArcaFont.font(17, weight: .medium))
                    .lineLimit(1).minimumScaleFactor(0.7)
                    .frame(width: 74, height: 42).arcaGlass(radius: 21)
            }
        }
        .buttonStyle(.plain).foregroundStyle(ArcaTheme.ink)
        .frame(maxWidth: 408)
    }
}

struct ArcaTextBubble<Content: View>: View {
    var isUser = false
    var joinsPrevious = false
    var joinsNext = false
    @ViewBuilder var content: () -> Content

    var body: some View {
        content()
            .font(ArcaFont.font(16)).tracking(-0.16).lineSpacing(0)
            .foregroundStyle(isUser ? ArcaTheme.userInk : ArcaTheme.ink)
            .tint(ArcaTheme.link)
            .padding(.horizontal, 14).padding(.vertical, 11)
            .background(isUser ? ArcaTheme.userBubble : ArcaTheme.surface, in: shape)
            .frame(maxWidth: isUser ? 304 : 394, alignment: isUser ? .trailing : .leading)
    }

    private var shape: UnevenRoundedRectangle {
        UnevenRoundedRectangle(
            topLeadingRadius: !isUser && joinsPrevious ? 6 : 22,
            bottomLeadingRadius: !isUser && joinsNext ? 6 : 22,
            bottomTrailingRadius: isUser && joinsNext ? 6 : 22,
            topTrailingRadius: isUser && joinsPrevious ? 6 : 22, style: .continuous)
    }
}

struct ArcaInfoCard<Content: View>: View {
    @ViewBuilder var content: () -> Content
    var body: some View {
        VStack(alignment: .leading, spacing: 16, content: content)
            .padding(.horizontal, 18).padding(.top, 21).padding(.bottom, 18)
            .frame(maxWidth: 394, alignment: .leading)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
            .foregroundStyle(ArcaTheme.ink)
    }
}

struct ArcaInfoField: View {
    var label: String
    var value: String
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(label).font(ArcaFont.font(13)).foregroundStyle(ArcaTheme.dim)
            Text(value).font(ArcaFont.font(15)).tracking(-0.15).foregroundStyle(ArcaTheme.ink)
        }
        .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
    }
}

struct ArcaInsetPill<Content: View>: View {
    @ViewBuilder var content: () -> Content
    var body: some View {
        content().font(ArcaFont.font(15, weight: .medium)).tracking(-0.15)
            .foregroundStyle(ArcaTheme.ink)
            .frame(maxWidth: .infinity, minHeight: 50)
            .background(ArcaTheme.surface2, in: Capsule())
    }
}

struct ArcaActionCard<Action: View>: View {
    var caption: String
    var symbol: String
    @ViewBuilder var action: () -> Action
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Label(caption, systemImage: symbol)
                .font(ArcaFont.font(15)).foregroundStyle(ArcaTheme.mute)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            ArcaInsetPill(content: action)
        }
        .padding(.horizontal, 16).padding(.bottom, 16)
        .frame(maxWidth: 342).frame(height: 126)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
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
    var showsSeparator = true
    @ViewBuilder var content: () -> Content
    var body: some View {
        content().font(ArcaFont.font(15)).foregroundStyle(ArcaTheme.ink)
            .frame(maxWidth: .infinity, minHeight: 58, alignment: .leading)
            .padding(.horizontal, 18)
            .overlay(alignment: .bottom) {
                if showsSeparator { Rectangle().fill(ArcaTheme.line).frame(height: 1).padding(.horizontal, 18) }
            }
    }
}

struct ArcaComposerShell<Content: View>: View {
    @ViewBuilder var content: () -> Content
    var body: some View {
        HStack(spacing: 11, content: content)
            .padding(.leading, 14).padding(.trailing, 7)
            .frame(maxWidth: 392).frame(height: 52)
            .arcaGlass(radius: 26, floating: true)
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
                    Button { selection = tab } label: {
                        Group {
                            if tab == .chat {
                                ArcaPetFrame(size: 30, t: 0, mood: .idle, pose: PetPose(), showsShadow: false)
                            } else {
                                Image(tab.asset).resizable().renderingMode(.template).scaledToFit()
                                    .frame(width: 24, height: 24)
                            }
                        }
                        .frame(maxWidth: .infinity).frame(height: 54)
                        .foregroundStyle(selection == tab ? ArcaTheme.ink : ArcaTheme.mute)
                        .background {
                            if selection == tab { Capsule().fill(ArcaTheme.selectedTab) }
                        }
                    }
                    .frame(width: selection == tab ? selectedWidth : (geometry.size.width - 8 - selectedWidth) / 3)
                    .accessibilityLabel(tab.title)
                    .accessibilityAddTraits(selection == tab ? .isSelected : [])
                }
            }
            .padding(4).buttonStyle(.plain)
        }
        .frame(maxWidth: 399).frame(height: 62)
        .arcaGlass(radius: 31, floating: true, fill: ArcaTheme.tabBar)
    }
}
