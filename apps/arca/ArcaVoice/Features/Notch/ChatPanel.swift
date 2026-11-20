#if os(macOS)
import SwiftUI
import ArcaVoiceKit

/// The conversation surface that drops out of the notch — ARCA's "mouth" open,
/// talking with you about what's on screen.
struct ChatPanel: View {
    @Bindable var chat: ChatSession
    var onClose: () -> Void
    @FocusState private var inputFocused: Bool

    var body: some View {
        VStack(spacing: 0) {
            header
            Divider().overlay(ArcaTheme.line2)
            messages
            if let task = chat.proposedBrowserTask, !chat.codexRunning {
                browserOffer(task)
            }
            inputBar
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(.horizontal, 14)
        .padding(.bottom, 12)
    }

    private var header: some View {
        HStack(spacing: 8) {
            miniFace
            Text("Arca")
                .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                .foregroundStyle(ArcaTheme.ink)
            if chat.isThinking {
                ProgressView().controlSize(.mini).tint(.white)
            }
            Spacer()
            Button {
                onClose()
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(ArcaTheme.dim)
                    .frame(width: 30, height: 30)
                    .background(ArcaTheme.surface, in: Circle())
            }
            .buttonStyle(.arcaPress)
        }
        .padding(.vertical, 8)
    }

    private var messages: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    ForEach(chat.messages) { message in
                        MessageBubble(message: message)
                            .id(message.id)
                    }
                }
                .padding(.vertical, 8)
            }
            .onChange(of: chat.messages.last?.parts.last?.text) {
                if let id = chat.messages.last?.id {
                    withAnimation(.easeOut(duration: 0.2)) { proxy.scrollTo(id, anchor: .bottom) }
                }
            }
        }
        .frame(maxHeight: .infinity)
    }

    private func browserOffer(_ task: String) -> some View {
        NotchBrowserOffer(task: task) { chat.runProposedBrowserTask() }
    }

    private var inputBar: some View {
        HStack(spacing: 8) {
            TextField("", text: $chat.draftText, axis: .vertical)
                .textFieldStyle(.plain)
                .lineLimit(1...4)
                .arcaTypography(size: 16, lineHeight: 20, tracking: -0.16)
                .arcaPlaceholder(L("Arca에게 물어보기", "Ask Arca"), isEmpty: chat.draftText.isEmpty)
                .foregroundStyle(ArcaTheme.ink)
                .focused($inputFocused)
                .onSubmit { chat.send() }
            Button {
                chat.send()
            } label: {
                Image(systemName: "arrow.up")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(ArcaTheme.primaryGlyph)
                    .frame(width: 36, height: 36)
                    .background(ArcaTheme.primaryButton.opacity(chat.draftText.isEmpty ? 0.35 : 1), in: Circle())
            }
            .buttonStyle(.arcaPress)
            .disabled(chat.draftText.isEmpty)
        }
        .padding(.leading, 14)
        .padding(.trailing, 7)
        .padding(.vertical, 8)
        .frame(minHeight: 52)
        .arcaGlass(radius: 26, desktop: true)
        .onAppear { inputFocused = true }
    }

    private var miniFace: some View {
        ArcaPetAvatar(size: 26)
    }
}

struct NotchBrowserOffer: View {
    let task: String
    let onRun: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "globe")
                .font(.system(size: 16, weight: .medium))
                .foregroundStyle(ArcaTheme.link)
            MarkdownInlineText(task)
                .arcaTypography(size: 13, lineHeight: 16)
                .foregroundStyle(ArcaTheme.dim)
                .lineLimit(2)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button(action: onRun) {
                Text(L("브라우저에서 하기", "Do it in browser"))
                    .arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
                    .lineLimit(1)
                    .padding(.horizontal, 14).frame(height: 32)
                    .background(ArcaTheme.primaryButton, in: Capsule())
                    .foregroundStyle(ArcaTheme.primaryGlyph)
            }
            .buttonStyle(.arcaPress)
            .fixedSize()
        }
        .padding(.leading, 14).padding(.trailing, 10).padding(.vertical, 10)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 22))
        .padding(.bottom, 6)
    }
}

private struct MessageBubble: View {
    let message: ChatMessage
    var body: some View {
        ChatBubbleView(message: message, compact: true, showFace: false)
    }
}
#endif
