import SwiftUI
import ArcaVoiceKit

/// The skin locker — same ARCA, different coats. Tap to wear one, or hit
/// Roll and let fate pick (it never lands on what you're already wearing).
struct SkinsView: View {
    @State private var wearing = ArcaSkins.current.id
    @State private var rolling = false
    @State private var rollFace = 0
    @State private var rollTask: Task<Void, Never>?

    private let columns = [GridItem(.adaptive(minimum: 150), spacing: 14)]

    var body: some View {
        ScrollView {
            VStack(spacing: 18) {
                // The stage: whoever you're wearing, front and center.
                ZStack {
                    Circle()
                        .fill(ArcaSkins.current.mid.opacity(0.12))
                        .frame(width: 220, height: 220)
                    if rolling {
                        ArcaFace(mood: .happy, size: 150, halo: true,
                                 skinOverride: ArcaSkins.all[rollFace % ArcaSkins.all.count])
                            .id(rollFace)
                            .transition(.scale(scale: 0.92).combined(with: .opacity))
                    } else {
                        ArcaFace(mood: .happy, size: 150)
                    }
                }
                .frame(height: 230)

                Button {
                    roll()
                } label: {
                    Label(rolling ? L("굴리는 중", "Rolling")
                                  : L("주사위 굴리기", "Roll the dice"),
                          systemImage: "dice.fill")
                        #if os(macOS)
                        .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                        #else
                        .font(.headline)
                        .padding(.horizontal, 22).padding(.vertical, 10)
                        .background(ArcaSkins.current.mid, in: Capsule())
                        .foregroundStyle(.white)
                        .shadow(color: ArcaSkins.current.mid.opacity(0.5), radius: 8)
                        #endif
                }
                #if os(macOS)
                .buttonStyle(MacSettingsButtonStyle())
                #else
                .buttonStyle(.arcaPress)
                #endif
                // No .disabled(rolling) — tapping again mid-roll cancels and
                // restarts the reel instead of going dead until it settles.

                LazyVGrid(columns: columns, spacing: 14) {
                    ForEach(ArcaSkins.all) { skin in
                        SkinCard(skin: skin, isWorn: wearing == skin.id) {
                            // Coats are bought in the Shop; the locker only wears owned ones.
                            guard CompanionProgress.shared.owns(skinId: skin.id) else { return }
                            withAnimation(.spring(duration: 0.35, bounce: 0.4)) {
                                ArcaSkins.select(skin)
                                wearing = skin.id
                            }
                        }
                        #if !os(macOS)
                        .opacity(CompanionProgress.shared.owns(skinId: skin.id) ? 1 : 0.45)
                        #endif
                    }
                }
                #if os(macOS)
                .frame(maxWidth: 760)
                #endif
                .padding(.horizontal, 16)
            }
            .padding(.vertical, 18)
        }
        #if os(macOS)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg.ignoresSafeArea())
        #else
        .background(ArcaTheme.bg.ignoresSafeArea())
        #endif
        .navigationTitle(L("스킨", "Skins"))
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
    }

    /// The gacha: spin through faces, ease out, land on the rolled skin.
    /// Cancels any roll already in flight so a mid-spin tap restarts the
    /// reel cleanly instead of queuing behind (or being blocked by) it.
    private func roll() {
        rollTask?.cancel()
        rolling = true
        rollTask = Task { @MainActor in
            var delay = 70.0
            for i in 1...14 {
                guard !Task.isCancelled else { return }
                withAnimation(.spring(duration: 0.14)) { rollFace += 1 }
                try? await Task.sleep(for: .milliseconds(Int(delay)))
                if i > 8 { delay *= 1.35 } // ease out — the reel slows down
            }
            guard !Task.isCancelled else { return }
            let landed = ArcaSkins.roll()
            wearing = landed.id
            withAnimation(.spring(duration: 0.4, bounce: 0.55)) { rolling = false }
        }
    }
}

private struct SkinCard: View {
    let skin: ArcaSkin
    let isWorn: Bool
    let onWear: () -> Void

    var body: some View {
        #if os(macOS)
        MacSkinCard(skin: skin, name: skin.name, flavor: skin.flavor, isWorn: isWorn,
                    isOwned: CompanionProgress.shared.owns(skinId: skin.id), onWear: onWear)
        #else
        Button(action: onWear) {
            VStack(spacing: 8) {
                ArcaFace(mood: isWorn ? .happy : .idle, size: 76, halo: false,
                         skinOverride: skin)
                    .frame(height: 84)
                    #if os(macOS)
                    .opacity(CompanionProgress.shared.owns(skinId: skin.id) ? 1 : 0.45)
                    #endif
                Text(skin.name)
                    #if os(macOS)
                    .font(ArcaFont.font(14, weight: .semibold))
                    .foregroundStyle(ArcaTheme.ink)
                    #else
                    .font(.subheadline.weight(.bold))
                    .foregroundStyle(.white)
                    #endif
                Text(skin.flavor)
                    #if os(macOS)
                    .font(ArcaFont.font(12))
                    .foregroundStyle(ArcaTheme.dim)
                    #else
                    .font(.caption)
                    .foregroundStyle(.white.opacity(0.5))
                    #endif
                    .lineLimit(1)
                Text(isWorn ? L("쓰는 중", "Wearing") : L("쓰기", "Wear"))
                    #if os(macOS)
                    .font(ArcaFont.font(12, weight: .semibold))
                    .padding(.horizontal, 10).padding(.vertical, 3)
                    .background(isWorn ? ArcaTheme.primaryButton : ArcaTheme.surface2, in: Capsule())
                    .foregroundStyle(isWorn ? ArcaTheme.primaryGlyph : ArcaTheme.ink)
                    #else
                    .font(.caption.weight(.heavy))
                    .padding(.horizontal, 10).padding(.vertical, 3)
                    .background(isWorn ? AnyShapeStyle(skin.mid) : AnyShapeStyle(.white.opacity(0.1)),
                                in: Capsule())
                    .foregroundStyle(.white)
                    #endif
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 14)
            #if os(macOS)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
            .overlay {
                if isWorn {
                    RoundedRectangle(cornerRadius: 26, style: .continuous)
                        .strokeBorder(ArcaTheme.ink.opacity(0.25))
                }
            }
            #else
            .background(.white.opacity(0.05), in: RoundedRectangle(cornerRadius: 18))
            .overlay {
                if isWorn {
                    RoundedRectangle(cornerRadius: 18)
                        .strokeBorder(skin.mid, lineWidth: 2)
                        .shadow(color: skin.mid.opacity(0.6), radius: 6)
                }
            }
            #endif
        }
        .buttonStyle(.arcaPress)
        #endif
    }
}

#if os(macOS)
struct MacSkinCard: View {
    let skin: ArcaSkin
    let name: String
    let flavor: String
    let isWorn: Bool
    let isOwned: Bool
    let onWear: () -> Void

    var body: some View {
        Button(action: onWear) {
            VStack(spacing: 8) {
                ArcaFace(mood: isWorn ? .happy : .idle, size: 76, halo: false, skinOverride: skin)
                    .frame(height: 84).opacity(isOwned ? 1 : 0.45)
                Text(name).arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                    .foregroundStyle(ArcaTheme.ink)
                    .lineLimit(2, reservesSpace: true)
                Text(flavor).arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.dim)
                    .lineLimit(2, reservesSpace: true)
                Text(isWorn ? L("쓰는 중", "Wearing") : L("쓰기", "Wear"))
                    .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                    .padding(.horizontal, 10).padding(.vertical, 6)
                    .background(isWorn ? ArcaTheme.primaryButton : ArcaTheme.surface2, in: Capsule())
                    .foregroundStyle(isWorn ? ArcaTheme.primaryGlyph : ArcaTheme.ink)
            }
            .multilineTextAlignment(.center)
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .top)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
            .overlay {
                if isWorn {
                    RoundedRectangle(cornerRadius: 26, style: .continuous)
                        .strokeBorder(ArcaTheme.ink.opacity(0.25))
                }
            }
        }
        .buttonStyle(.arcaPress)
    }
}
#endif

#Preview {
    NavigationStack { SkinsView() }
}
