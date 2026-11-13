import SwiftUI
import ArcaVoiceKit

// Native re-creations of bencho.dev blocks that fit ARCA. The web originals are
// React/CSS; these keep the motion idea and use ARCA's tokens.

// MARK: - Dot loader · bencho.dev/blocks/dot-loader

/// 4×4 dots lighting in a diagonal scan. "ARCA is thinking" in chat.
struct DotLoader: View {
    var size: CGFloat = 18
    var color: Color = ArcaTheme.ember

    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 30)) { context in
            let t = context.date.timeIntervalSinceReferenceDate
            let dot = size / 7
            Grid(horizontalSpacing: dot, verticalSpacing: dot) {
                ForEach(0..<4, id: \.self) { row in
                    GridRow {
                        ForEach(0..<4, id: \.self) { col in
                            // The scan line walks the diagonal (row + col = 0…6) about once a second.
                            let phase = (t * 7).truncatingRemainder(dividingBy: 9) - Double(row + col)
                            let lit = max(0, 1 - abs(phase) / 1.6)
                            Circle()
                                .fill(color.opacity(0.18 + 0.82 * lit))
                                .frame(width: dot, height: dot)
                        }
                    }
                }
            }
        }
        .frame(width: size, height: size)
        .accessibilityLabel(L("생각하는 중", "Thinking"))
    }
}

// MARK: - Shimmer text · bencho.dev/blocks/shimmer-text

/// A line like "정리하는 중" with a band of light sweeping across it on a loop.
struct ShimmerText: View {
    let text: String
    var font: Font = .system(size: 14, weight: .semibold)
    var base: Color = ArcaTheme.mute
    var highlight: Color = ArcaTheme.ink
    @State private var x: CGFloat = -1

    var body: some View {
        Text(text)
            .font(font)
            .foregroundStyle(base)
            .overlay {
                GeometryReader { geo in
                    LinearGradient(colors: [.clear, highlight, .clear], startPoint: .leading, endPoint: .trailing)
                        .frame(width: geo.size.width * 0.5)
                        .offset(x: x * geo.size.width * 1.5)
                }
                .mask(Text(text).font(font))
                .allowsHitTesting(false)
            }
            .onAppear {
                withAnimation(.linear(duration: 1.6).repeatForever(autoreverses: false)) { x = 1 }
            }
    }
}

// MARK: - Toast stack · bencho.dev/blocks/toast-stack

/// One thing ARCA wants to tell you: what happened, plus at most one action.
struct ArcaToast: Identifiable, Equatable {
    let id = UUID()
    let text: String
    var failed = false
    var actionTitle: String? = nil
    var action: (() -> Void)? = nil

    static func == (a: ArcaToast, b: ArcaToast) -> Bool { a.id == b.id }
}

/// Toasts stacked at the bottom edge, the ones behind peeking out above the
/// front one. Tap the stack and it springs apart into a list.
struct ArcaToastStack: View {
    @Binding var toasts: [ArcaToast]
    @State private var expanded = false
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    #endif

    var body: some View {
        let shown = Array(toasts.suffix(3))
        Group {
            #if os(iOS)
            if expanded && dynamicTypeSize.isAccessibilitySize {
                VStack(spacing: 10) {
                    ForEach(shown) { toast in card(toast) }
                }
            } else {
                stackedCards(shown)
            }
            #else
            stackedCards(shown)
            #endif
        }
        #if os(iOS)
        .frame(maxWidth: horizontalSizeClass == .regular ? 440 : .infinity)
        #endif
        .onTapGesture { withAnimation(.spring(duration: 0.4, bounce: 0.25)) { expanded.toggle() } }
        .animation(.spring(duration: 0.4, bounce: 0.25), value: toasts)
        .onChange(of: toasts.count) { _, n in if n <= 1 { expanded = false } }
    }

    private func stackedCards(_ shown: [ArcaToast]) -> some View {
        ZStack(alignment: .bottom) {
            ForEach(Array(shown.enumerated()), id: \.element.id) { i, toast in
                let depth = CGFloat(shown.count - 1 - i)   // 0 = front
                card(toast)
                    .scaleEffect(expanded ? 1 : 1 - depth * 0.05, anchor: .bottom)
                    .offset(y: expanded ? -depth * 74 : -depth * 10)
                    .opacity(expanded ? 1 : 1 - depth * 0.25)
                    .zIndex(Double(i))
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .frame(height: expanded ? CGFloat(max(shown.count, 1)) * 74 : nil, alignment: .bottom)
    }

    private func card(_ toast: ArcaToast) -> some View {
        HStack(spacing: 12) {
            ArcaAvatarView(size: 30)
            Text(toast.text)
                .arcaText(.sub)
                .foregroundStyle(toast.failed ? ArcaTheme.o1 : ArcaTheme.ink)
                #if os(iOS)
                .lineLimit(dynamicTypeSize.isAccessibilitySize ? nil : 2)
                .fixedSize(horizontal: false, vertical: true)
                #else
                .lineLimit(2)
                #endif
                .frame(maxWidth: .infinity, alignment: .leading)
            if let title = toast.actionTitle, let action = toast.action {
                Button(title) {
                    action()
                    withAnimation { toasts.removeAll { $0.id == toast.id } }
                }
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(ArcaTheme.ember)
            } else {
                Button {
                    withAnimation { toasts.removeAll { $0.id == toast.id } }
                } label: {
                    Image(systemName: "xmark").font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(ArcaTheme.mute)
                        .frame(width: 28, height: 28)
                }
                .accessibilityLabel(L("닫기", "Close"))
            }
        }
        .padding(.horizontal, 14).frame(minHeight: 64)
        .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: ArcaRadius.lg, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: ArcaRadius.lg, style: .continuous).strokeBorder(ArcaTheme.line2))
        .shadow(color: .black.opacity(0.35), radius: 14, y: 8)
    }
}

// MARK: - Tree view · bencho.dev/blocks/tree-view

/// A row that opens its children under itself, chevron turning as it goes.
struct TreeDisclosure<Label: View, Children: View>: View {
    @Binding var isOpen: Bool
    @ViewBuilder var label: () -> Label
    @ViewBuilder var children: () -> Children

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) {
                label()
                Button {
                    withAnimation(.spring(duration: 0.35, bounce: 0.15)) { isOpen.toggle() }
                } label: {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 12, weight: .bold))
                        .foregroundStyle(ArcaTheme.mute)
                        .rotationEffect(.degrees(isOpen ? 90 : 0))
                        .frame(width: 44, height: 44)
                }
                .accessibilityLabel(isOpen ? L("접기", "Collapse") : L("펼치기", "Expand"))
            }
            if isOpen {
                VStack(alignment: .leading, spacing: 0) { children() }
                    .overlay(alignment: .leading) {
                        ArcaTheme.line2.frame(width: 1).padding(.leading, 27).padding(.vertical, 6)
                    }
                    .transition(.asymmetric(insertion: .move(edge: .top).combined(with: .opacity),
                                            removal: .opacity))
            }
        }
        .clipped()
    }
}
