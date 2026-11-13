import SwiftUI
import ArcaVoiceKit

/// The shop: coats for the companion, bought with coins that only real work
/// earns. The earn table is on the page so it never feels arbitrary.
struct ShopView: View {
    @State private var progress = CompanionProgress.shared
    @State private var wearing = ArcaSkins.current.id
    @State private var shortFor: String?

    private let columns = [GridItem(.adaptive(minimum: 170), spacing: 14)]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HStack(spacing: 16) {
                    ArcaFace(mood: .happy, size: 90, halo: true, interactive: true)
                    VStack(alignment: .leading, spacing: 6) {
                        Text(L("상점", "Shop"))
                            #if os(macOS)
                            .font(ArcaFont.font(22, weight: .semibold))
                            .tracking(-0.352)
                            #else
                            .font(.system(.title2, design: .rounded, weight: .bold))
                            #endif
                        Text(L("회의를 요약하고, 리포트를 받고, 할 일을 끝내면 코인이 생겨요.",
                               "Earn coins by summarizing meetings, getting reports and finishing to-dos."))
                            #if os(macOS)
                            .font(ArcaFont.font(13)).foregroundStyle(ArcaTheme.dim)
                            #else
                            .font(.callout).foregroundStyle(.white.opacity(0.6))
                            #endif
                        LevelStrip(progress: progress)
                    }
                    Spacer()
                }

                #if os(macOS)
                Text(L("코트", "Coats")).font(ArcaFont.font(15, weight: .semibold))
                #else
                Text(L("코트", "Coats")).font(.system(.headline, design: .rounded, weight: .bold))
                #endif
                LazyVGrid(columns: columns, spacing: 14) {
                    ForEach(ArcaSkins.all) { skin in
                        let price = SkinPricing.price(for: skin.id)
                        let owned = progress.owns(skinId: skin.id)
                        ShopSkinCard(skin: skin, price: price, owned: owned, wearing: wearing == skin.id,
                                     short: shortFor == skin.id) {
                            if owned {
                                withAnimation(.spring(duration: 0.35, bounce: 0.4)) {
                                    ArcaSkins.select(skin); wearing = skin.id
                                }
                            } else if progress.buySkin(skin.id, price: price) {
                                withAnimation(.spring(duration: 0.35, bounce: 0.4)) {
                                    ArcaSkins.select(skin); wearing = skin.id
                                }
                            } else {
                                withAnimation { shortFor = skin.id }
                                Task { @MainActor in
                                    try? await Task.sleep(for: .seconds(1.6))
                                    withAnimation { shortFor = nil }
                                }
                            }
                        }
                    }
                }

                #if os(macOS)
                Text(L("코인 버는 법", "How coins are earned")).font(ArcaFont.font(15, weight: .semibold))
                #else
                Text(L("코인 버는 법", "How coins are earned")).font(.system(.headline, design: .rounded, weight: .bold))
                #endif
                VStack(spacing: 6) {
                    ForEach(CompanionProgress.Event.allCases.filter { $0.coins > 0 }, id: \.self) { event in
                        HStack {
                            #if os(macOS)
                            Text(event.label).font(ArcaFont.font(13))
                            #else
                            Text(event.label).font(.callout)
                            #endif
                            Spacer()
                            #if os(macOS)
                            Text("+\(event.xp) XP").font(ArcaFont.font(12).monospacedDigit()).foregroundStyle(ArcaTheme.mute)
                            #else
                            Text("+\(event.xp) XP").font(.caption.monospacedDigit()).foregroundStyle(.white.opacity(0.5))
                            #endif
                            Label("+\(event.coins)", systemImage: "circle.hexagongrid.circle.fill")
                                #if os(macOS)
                                .font(ArcaFont.font(12, weight: .semibold))
                                .foregroundStyle(ArcaTheme.o1)
                                #else
                                .font(.system(.caption, design: .rounded, weight: .bold))
                                .foregroundStyle(Color(hex: 0xFFC531))
                                #endif
                                .frame(width: 60, alignment: .trailing)
                            Text(L("\(progress.count(event))회", "\(progress.count(event))×"))
                                #if os(macOS)
                                .font(ArcaFont.font(12)).foregroundStyle(ArcaTheme.mute)
                                #else
                                .font(.caption).foregroundStyle(.white.opacity(0.35))
                                #endif
                                .frame(width: 40, alignment: .trailing)
                        }
                        .padding(.horizontal, 12).padding(.vertical, 8)
                        #if os(macOS)
                        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                        #else
                        .background(.white.opacity(0.04), in: RoundedRectangle(cornerRadius: 10))
                        #endif
                    }
                }
            }
            .padding(24)
        }
        #if os(macOS)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg.ignoresSafeArea())
        #else
        .background(ArcaTheme.bg.ignoresSafeArea())
        #endif
        .onReceive(NotificationCenter.default.publisher(for: .arcaSkinChanged)) { _ in
            wearing = ArcaSkins.current.id
        }
    }
}

private struct ShopSkinCard: View {
    let skin: ArcaSkin
    let price: Int
    let owned: Bool
    let wearing: Bool
    let short: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: 8) {
                ArcaFace(mood: wearing ? .happy : .idle, size: 76, halo: false, skinOverride: skin)
                    .frame(height: 84)
                    .saturation(owned ? 1 : 0.35)
                    .opacity(owned ? 1 : 0.7)
                #if os(macOS)
                Text(skin.name).font(ArcaFont.font(14, weight: .semibold)).foregroundStyle(ArcaTheme.ink)
                Text(skin.flavor).font(ArcaFont.font(12)).foregroundStyle(ArcaTheme.dim).lineLimit(1)
                #else
                Text(skin.name).font(.subheadline.weight(.bold))
                Text(skin.flavor).font(.caption).foregroundStyle(.white.opacity(0.5)).lineLimit(1)
                #endif
                Group {
                    if wearing {
                        Text(L("입는 중", "Wearing"))
                    } else if owned {
                        Text(L("입기", "Wear"))
                    } else if short {
                        Text(L("코인이 부족해요", "Not enough coins"))
                    } else {
                        Label("\(price)", systemImage: "circle.hexagongrid.circle.fill")
                    }
                }
                #if os(macOS)
                .font(ArcaFont.font(12, weight: .semibold))
                .padding(.horizontal, 10).padding(.vertical, 4)
                .background(wearing ? ArcaTheme.primaryButton : ArcaTheme.surface2, in: Capsule())
                .foregroundStyle(wearing ? ArcaTheme.primaryGlyph : short || !owned ? ArcaTheme.o1 : ArcaTheme.ink)
                #else
                .font(.caption.weight(.heavy))
                .padding(.horizontal, 10).padding(.vertical, 4)
                .background(wearing ? AnyShapeStyle(skin.mid) : short ? AnyShapeStyle(Color.orange.opacity(0.8)) : AnyShapeStyle(.white.opacity(0.1)), in: Capsule())
                .foregroundStyle(owned || short ? .white : Color(hex: 0xFFC531))
                #endif
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 14)
            #if os(macOS)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
            .overlay {
                if wearing {
                    RoundedRectangle(cornerRadius: 26, style: .continuous)
                        .strokeBorder(ArcaTheme.ink.opacity(0.25))
                }
            }
            #else
            .background(.white.opacity(0.05), in: RoundedRectangle(cornerRadius: 18))
            .overlay {
                if wearing {
                    RoundedRectangle(cornerRadius: 18).strokeBorder(skin.mid, lineWidth: 2)
                        .shadow(color: skin.mid.opacity(0.6), radius: 6)
                }
            }
            #endif
        }
        .buttonStyle(.arcaPress)
    }
}
