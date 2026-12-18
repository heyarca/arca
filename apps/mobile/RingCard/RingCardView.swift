import SwiftUI

struct RingCardView: View {
    let code: String?
    @Environment(\.openURL) private var openURL
    @Environment(\.colorScheme) private var scheme
    @Environment(\.locale) private var locale

    private let profile = RingProfile.min
    private let orange = Color(red: 232/255, green: 87/255, blue: 42/255)
    private var korean: Bool { locale.language.languageCode?.identifier == "ko" }
    private var message: String { profile.greeting(code: code, korean: korean) }

    private func type(_ size: CGFloat, latin: Bool = false) -> Font {
        Font.custom(korean && !latin ? "PretendardToday-Medium" : "SatoshiToday-Medium", size: size, relativeTo: .body)
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 16) {
                    Image("Portrait").resizable().scaledToFill()
                        .frame(width: 86, height: 86).clipShape(.rect(cornerRadius: 20))
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(profile.name).font(type(30, latin: true).bold()).tracking(-1.3)
                            .accessibilityAddTraits(.isHeader)
                        Text(profile.role).font(type(16, latin: true)).foregroundStyle(.secondary)
                    }
                }
                Button { openURL(profile.vcard) } label: {
                    Text(korean ? "연락처 저장" : "Save contact").font(type(16).bold())
                        .frame(maxWidth: .infinity, minHeight: 46)
                        .background(orange, in: .rect(cornerRadius: 12))
                        .foregroundStyle(Color(red: 33/255, green: 16/255, blue: 8/255))
                }
                .padding(.top, 16).padding(.bottom, 22)
                Divider()
                Text(korean ? "어디로 연락할까요?" : "Where should we talk?")
                    .font(type(24).bold()).tracking(-0.7).accessibilityAddTraits(.isHeader)
                    .padding(.top, 18)
                Text(message).font(type(15)).foregroundStyle(.secondary)
                    .textSelection(.enabled).padding(.leading, 12)
                    .overlay(alignment: .leading) { Rectangle().fill(orange).frame(width: 2) }
                    .padding(.top, 11).padding(.bottom, 16)
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(profile.channels(message: message, korean: korean), id: \.icon) { channel in
                        let small = channel.icon == "x"
                        Button { openURL(channel.url) } label: {
                            HStack(spacing: small ? 7 : 14) {
                                Image(channel.icon).resizable().scaledToFit()
                                    .frame(width: small ? 14 : 22, height: small ? 14 : 22)
                                    .accessibilityHidden(true)
                                Text(channel.label).font(type(small ? 14 : 16))
                                if !small { Spacer() }
                                Image(systemName: "chevron.right").font(.caption)
                                    .foregroundStyle(.secondary).accessibilityHidden(true)
                            }
                            .padding(.horizontal, small ? 12 : 16)
                            .frame(minHeight: small ? 44 : 50)
                            .overlay {
                                if !small { RoundedRectangle(cornerRadius: 12).strokeBorder(.primary.opacity(0.17)) }
                            }
                            .contentShape(Rectangle())
                        }
                    }
                }
            }
            .buttonStyle(RingPressStyle())
            .padding(.horizontal, 24).padding(.vertical, 20)
            .frame(maxWidth: 440).frame(maxWidth: .infinity)
        }
        .background(scheme == .dark ? Color(red: 24/255, green: 23/255, blue: 21/255) : Color.white)
    }
}

private struct RingPressStyle: ButtonStyle {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1)
            .animation(reduceMotion ? nil : .spring(duration: 0.3, bounce: 0.24), value: configuration.isPressed)
    }
}
