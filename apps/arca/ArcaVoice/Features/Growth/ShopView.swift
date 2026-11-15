import SwiftUI
import ArcaVoiceKit

/// The shop: coats for the companion, bought with coins that only real work
/// earns. The earn table is on the page so it never feels arbitrary.
struct ShopView: View {
    @State private var progress = CompanionProgress.shared
    @State private var wearing = ArcaSkins.current.id
    @State private var shortFor: String?

    #if os(macOS)
    private let columns = [GridItem(.adaptive(minimum: 170), spacing: 14, alignment: .top)]
    #else
    private let columns = [GridItem(.adaptive(minimum: 170), spacing: 14)]
    #endif

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HStack(spacing: 16) {
                    ArcaFace(mood: .happy, size: 90, halo: true, interactive: true)
                    VStack(alignment: .leading, spacing: 6) {
                        Text(L("상점", "Shop"))
                            #if os(macOS)
                            .arcaTypography(size: 22, lineHeight: 28, weight: .semibold)
                            .tracking(-0.352)
                            #else
                            .font(.system(.title2, design: .rounded, weight: .bold))
                            #endif
                        Text(L("회의를 요약하고, 리포트를 받고, 할 일을 끝내면 코인이 생겨요.",
                               "Earn coins by summarizing meetings, getting reports and finishing to-dos."))
                            #if os(macOS)
                            .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
                            #else
                            .font(.callout).foregroundStyle(.white.opacity(0.6))
                            #endif
                        LevelStrip(progress: progress)
                    }
                    Spacer()
                }

                #if os(macOS)
                Text(L("코트", "Coats")).arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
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
                Text(L("코인 버는 법", "How coins are earned")).arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                #else
                Text(L("코인 버는 법", "How coins are earned")).font(.system(.headline, design: .rounded, weight: .bold))
                #endif
                #if os(macOS)
                MacShopEarnList(count: progress.count)
                #else
                VStack(spacing: 6) {
                    ForEach(CompanionProgress.Event.allCases.filter { $0.coins > 0 }, id: \.self) { event in
                        HStack {
                            Text(event.label).font(.callout)
                            Spacer()
                            Text("+\(event.xp) XP").font(.caption.monospacedDigit()).foregroundStyle(.white.opacity(0.5))
                            Label("+\(event.coins)", systemImage: "circle.hexagongrid.circle.fill")
                                .font(.system(.caption, design: .rounded, weight: .bold))
                                .foregroundStyle(Color(hex: 0xFFC531))
                                .frame(width: 60, alignment: .trailing)
                            Text(L("\(progress.count(event))회", "\(progress.count(event))×"))
                                .font(.caption).foregroundStyle(.white.opacity(0.35))
                                .frame(width: 40, alignment: .trailing)
                        }
                        .padding(.horizontal, 12).padding(.vertical, 8)
                        .background(.white.opacity(0.04), in: RoundedRectangle(cornerRadius: 10))
                    }
                }
                #endif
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
#if os(macOS)

private struct MacShopEarnList: View {
    let count: (CompanionProgress.Event) -> Int
    private var events: [CompanionProgress.Event] { CompanionProgress.Event.allCases.filter { $0.coins > 0 } }

    var body: some View {
        VStack(spacing: 0) {
            ForEach(events, id: \.self) { event in
                ArcaListRow(showsSeparator: event != events.last) {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 12) {
                            Text(event.label).arcaTypography(size: 15, lineHeight: 20)
                            Spacer(minLength: 12)
                            rewards(event)
                        }
                        VStack(alignment: .leading, spacing: 6) {
                            Text(event.label).arcaTypography(size: 15, lineHeight: 20)
                            rewards(event)
                        }
                    }
                    .padding(.vertical, 10)
                }
            }
        }
        .frame(maxWidth: .infinity)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
    }

    private func rewards(_ event: CompanionProgress.Event) -> some View {
        HStack(spacing: 12) {
            Text("+\(event.xp) XP").foregroundStyle(ArcaTheme.mute)
            Label("+\(event.coins)", systemImage: "circle.hexagongrid.circle.fill")
                .foregroundStyle(ArcaTheme.o1)
            Text(L("\(count(event))회", "\(count(event))×")).foregroundStyle(ArcaTheme.mute)
        }
        .arcaTypography(size: 12, lineHeight: 16).monospacedDigit()
        .fixedSize(horizontal: true, vertical: false)
    }
}
#endif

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
                Text(skin.name).arcaTypography(size: 16, lineHeight: 20, weight: .semibold).foregroundStyle(ArcaTheme.ink)
                Text(skin.flavor).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                    .fixedSize(horizontal: false, vertical: true)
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
                .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                .padding(.horizontal, 14).frame(minHeight: 44)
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
            .padding(.horizontal, 12)
            .frame(maxHeight: .infinity, alignment: .top)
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
#if DEBUG && os(macOS)

extension ShopView {
    static func cardsFixture() -> some View {
        VStack(alignment: .leading, spacing: 18) {
            Text(L("코트", "Coats")).arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 170), spacing: 14)], spacing: 14) {
                ShopSkinCard(skin: ArcaSkins.all[0], price: 0, owned: true, wearing: true, short: false, action: {})
                ShopSkinCard(skin: ArcaSkins.all[1], price: 60, owned: true, wearing: false, short: false, action: {})
                ShopSkinCard(skin: ArcaSkins.all[2], price: 60, owned: false, wearing: false, short: true, action: {})
                ShopSkinCard(skin: ArcaSkins.all[3], price: 90, owned: false, wearing: false, short: false, action: {})
            }
            Text(L("코인 버는 법", "How coins are earned")).arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
            MacShopEarnList(count: { _ in 128 })
        }.allowsHitTesting(false)
    }
}
#endif
