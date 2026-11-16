#if os(macOS)
import SwiftUI
import ArcaVoiceKit

/// Presents native Section content without replacing its controls or bindings.
struct MacSettingsPage<Content: View>: View {
    @ViewBuilder var content: () -> Content

    var body: some View {
        ScrollView {
            VStack(spacing: 18) {
                ForEach(sections: content()) { section in
                    MacSettingsCard(section: section)
                }
            }
            .frame(maxWidth: 760)
            .padding(18)
            .frame(maxWidth: .infinity)
        }
        .background(ArcaTheme.bg)
        .foregroundStyle(ArcaTheme.ink)
        .tint(ArcaTheme.ember)
        .font(ArcaFont.font(15))
        .buttonStyle(MacSettingsButtonStyle())
        .toggleStyle(.switch)
        .pickerStyle(.menu)
        .menuStyle(.button)
        .controlSize(.regular)
    }
}

struct MacSettingsCard: View {
    let section: SectionConfiguration

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if !section.header.isEmpty {
                section.header
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                    .accessibilityAddTraits(.isHeader)
            }
            VStack(alignment: .leading, spacing: 0) {
                ForEach(section.content) { row in
                    if row.id != section.content.first?.id {
                        Rectangle().fill(ArcaTheme.line).frame(height: 1)
                            .accessibilityHidden(true)
                    }
                    MacSettingsRow { row }
                }
            }
            if !section.footer.isEmpty {
                section.footer
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.dim)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(18)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
        .foregroundStyle(ArcaTheme.ink)
    }
}

struct MacSettingsRow<Content: View>: View {
    @ViewBuilder var content: () -> Content

    var body: some View {
        content()
            .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .padding(.vertical, 4)
    }
}

struct MacSettingsButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
            .foregroundStyle(isEnabled ? ArcaTheme.ink : ArcaTheme.mute)
            .padding(.horizontal, 14)
            .frame(minHeight: 44)
            .background(ArcaTheme.surface2, in: Capsule())
            .overlay(Capsule().strokeBorder(ArcaTheme.line))
            .opacity(configuration.isPressed ? 0.75 : 1)
            .arcaInteractiveCursor()
    }
}

extension View {
    func macSettingsPicker(_ title: String, value: String) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
            Menu {
                self.pickerStyle(.inline).labelsHidden()
            } label: {
                HStack(spacing: 8) {
                    Text(value).fixedSize(horizontal: false, vertical: true)
                    Image(systemName: "chevron.down")
                        .font(.system(size: 12, weight: .semibold))
                        .accessibilityHidden(true)
                }
            }
            .menuStyle(.button).buttonStyle(MacSettingsButtonStyle()).menuIndicator(.hidden)
            .accessibilityLabel(title)
            .accessibilityValue(value)
        }
    }

    func macSettingsField(_ title: String) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title)
                .arcaTypography(size: 13, lineHeight: 18)
                .foregroundStyle(ArcaTheme.dim)
                .fixedSize(horizontal: false, vertical: true)
            self.textFieldStyle(.plain)
                .font(ArcaFont.font(15))
                .padding(.horizontal, 12)
                .frame(minHeight: 44)
                .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 10))
                .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(ArcaTheme.line))
        }
    }
}

struct MacSettingsNavigationLabel: View {
    let title: String
    let symbol: String

    var body: some View {
        HStack(spacing: 10) {
            Label(title, systemImage: symbol)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            Image(systemName: "chevron.right")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(ArcaTheme.dim)
                .accessibilityHidden(true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }
}

struct MacSettingsAccountSummary: View {
    let name: String
    let isDefault: Bool
    let email: String?
    let notice: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) { identity }
                VStack(alignment: .leading, spacing: 6) { identity }
            }
            if let email, !email.isEmpty {
                Text(email).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            }
            if let notice {
                Text(notice).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
            }
        }
    }

    @ViewBuilder private var identity: some View {
        Text(name).arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
        if isDefault {
            Text(L("기본 계정", "Default account"))
                .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                .padding(.horizontal, 8).padding(.vertical, 4)
                .background(ArcaTheme.surface2, in: Capsule())
        }
    }
}
#endif
