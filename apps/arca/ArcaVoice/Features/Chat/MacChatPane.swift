#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit
import UniformTypeIdentifiers

struct MacChatHeader: View {
    var thinking: Bool
    var showsIdentity = true
    var compact = false
    var onShowInspector: (() -> Void)? = nil
    let onNew: () -> Void

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .top, spacing: 0) {
                Color.clear.frame(width: wingWidth, height: 43)
                Spacer(minLength: 0)
                if showsIdentity { identity }
                Spacer(minLength: 0)
                controls
            }
            HStack(alignment: .top, spacing: 8) {
                if showsIdentity { identity }
                Spacer(minLength: 0)
                controls
            }
        }
        .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 8)
        .foregroundStyle(ArcaTheme.ink)
    }

    private var identity: some View {
        VStack(spacing: -6) {
            ChatHeaderPetAvatar(thinking: thinking, listening: false)
                .frame(width: 58, height: 58).zIndex(1)
            Text(HatchedCompanion.load()?.name ?? "Arca")
                .arcaTypography(size: 16.5, lineHeight: 22, weight: .medium, tracking: -0.165)
                .lineLimit(1).frame(width: 66, height: 33).arcaGlass(radius: 16.5, desktop: true)
        }
        .allowsHitTesting(false)
    }

    private var wingWidth: CGFloat {
        compact ? 90 : (showsIdentity && onShowInspector != nil ? 176 : 150)
    }

    private var controls: some View {
        HStack(spacing: 8) {
            if !compact {
                ArcaHeaderRoundButton(symbol: "globe", label: L("브라우저", "Browser"), desktop: true) {
                    BrowserAgentWindow.present()
                }
                .help(L("Arca가 쓰는 브라우저예요. 여기서 한 번만 로그인하면 돼요.", "The browser Arca uses. Sign in here once."))
            }
            if showsIdentity {
                ArcaHeaderCapsuleButton(title: L("새 대화", "New"), desktop: true, action: onNew)
                    .accessibilityLabel(L("새 채팅", "New chat"))
                    .accessibilityAction(named: Text(L("브라우저", "Browser"))) { BrowserAgentWindow.present() }
                    .contextMenu {
                        Button(L("브라우저", "Browser")) { BrowserAgentWindow.present() }
                    }
            }
            if !compact, let onShowInspector {
                Button(action: onShowInspector) {
                    Image("MacInspector").renderingMode(.template).resizable()
                        .frame(width: 20, height: 20)
                        .frame(width: 43, height: 43).arcaGlass(radius: 21.5, desktop: true)
                }
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                .accessibilityLabel(L("확인할 일 보기", "Show Needs you"))
                .help(L("확인할 일 보기", "Show Needs you"))
            }
        }.frame(width: wingWidth, alignment: .trailing)
    }
}

struct MacChatMessages: View {
    let messages: [ChatMessage]
    let dates: [UUID: Date]
    var horizontalPadding: CGFloat = 24
    var bottomPadding: CGFloat = 16
    let onSaveNote: (String) -> Void

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(spacing: 12) {
                    ForEach(Array(messages.enumerated()), id: \.element.id) { index, message in
                        if let date = dates[message.id], startsSection(index, date: date) {
                            Text(ChatTimestamp.label(date))
                                .arcaTypography(size: 12, lineHeight: 18)
                                .foregroundStyle(ArcaTheme.mute).frame(maxWidth: .infinity)
                        }
                        ChatBubbleView(message: message, compact: true, showFace: false, showsMacPlan: true, onSaveNote: onSaveNote)
                            .id(message.id)
                    }
                }
                .frame(maxWidth: 680)
                .padding(.horizontal, horizontalPadding).padding(.top, 4).padding(.bottom, bottomPadding)
                .frame(maxWidth: .infinity)
            }
            .defaultScrollAnchor(.bottom, for: .initialOffset)
            .onChange(of: messages.last?.id) { _, id in
                guard let id else { return }
                withAnimation(.easeOut(duration: 0.2)) { proxy.scrollTo(id, anchor: .bottom) }
            }
            .onChange(of: messages.last?.parts.count) { _, _ in scrollToLatest(proxy) }
            .onChange(of: messages.last?.displayText) { _, _ in scrollToLatest(proxy) }
        }
    }

    private func startsSection(_ index: Int, date: Date) -> Bool {
        guard index > 0, let previous = dates[messages[index - 1].id] else { return true }
        return !Calendar.current.isDate(date, inSameDayAs: previous) || date.timeIntervalSince(previous) >= 30 * 60
    }

    private func scrollToLatest(_ proxy: ScrollViewProxy) {
        guard let id = messages.last?.id else { return }
        proxy.scrollTo(id, anchor: .bottom)
    }
}

struct MacChatDetail<NewChat: View>: View {
    let chat: ChatSession
    let hasSelection: Bool
    var compact = false
    var onShowInspector: (() -> Void)? = nil
    let onBack: () -> Void
    @ViewBuilder var newChat: () -> NewChat

    var body: some View {
        if hasSelection && !chat.messages.isEmpty {
            CompanionChatThread(chat: chat, compact: compact, onShowInspector: onShowInspector, onBack: onBack)
        } else {
            newChat()
        }
    }
}

struct CompanionChatThread: View {
    @Bindable var chat: ChatSession
    var compact = false
    var onShowInspector: (() -> Void)? = nil
    let onBack: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            MacChatHeader(thinking: chat.isThinking, compact: compact, onShowInspector: onShowInspector, onNew: onBack)
            MacChatMessages(messages: chat.messages, dates: chat.messageDates,
                            horizontalPadding: compact ? 20 : 24, onSaveNote: saveAsNote)
            CompanionChatInput(text: $chat.draftText, onSend: { chat.send() }, onSendImage: { chat.send(image: $0) })
                .id(chat.conversationId)
                .frame(maxWidth: 680)
                .padding(.horizontal, compact ? 20 : 24).padding(.top, 8).padding(.bottom, 20)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(ArcaTheme.bg)
    }

    private func saveAsNote(_ text: String) {
        let title = text.split(separator: "\n").first.map { String($0.trimmingCharacters(in: CharacterSet(charactersIn: "# *"))).prefix(60) } ?? "Arca note"
        if let url = try? ChatToolbox.saveNote(title: String(title), markdown: text) {
            NSWorkspace.shared.activateFileViewerSelecting([url])
        }
    }
}

struct CompanionChatInput: View {
    @Binding var text: String
    var placeholder = L("Arca에게 말 걸기", "Talk to Arca")
    var maxLines = 4
    let onSend: () -> Void
    var onSendImage: ((Data) -> Void)? = nil
    @State private var attachment: Data?
    @State private var choosingImage = false
    @State private var attachmentError: String?

    private var isEmpty: Bool { text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        HStack(spacing: 11) {
            if onSendImage != nil {
                Button { choosingImage = true } label: {
                    Image(systemName: "plus").font(.system(size: 20))
                        .frame(width: 24, height: 24)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain).arcaInteractiveCursor().accessibilityLabel(L("사진 첨부", "Attach photo"))
            }
            VStack(alignment: .leading, spacing: 8) {
                if let attachment, let image = NSImage(data: attachment) {
                    HStack(alignment: .top, spacing: 4) {
                        Image(nsImage: image).resizable().scaledToFill()
                            .frame(width: 64, height: 64).clipped()
                            .clipShape(RoundedRectangle(cornerRadius: 12))
                        Button { self.attachment = nil } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 16))
                                .foregroundStyle(ArcaTheme.dim)
                        }
                        .buttonStyle(.plain).arcaInteractiveCursor().accessibilityLabel(L("첨부한 사진 삭제", "Remove attached photo"))
                    }
                }
                TextField("", text: $text, axis: .vertical)
                .textFieldStyle(.plain)
                .arcaTypography(size: 16, lineHeight: 20, tracking: -0.16)
                .lineLimit(1...maxLines)
                .arcaPlaceholder(placeholder, isEmpty: text.isEmpty)
                .onSubmit(send)
            }
            Button(action: send) {
                Image(systemName: "arrow.up").font(.system(size: 18, weight: .medium))
                    .foregroundStyle(ArcaTheme.primaryGlyph)
                    .frame(width: 36, height: 36)
                    .background(ArcaTheme.primaryButton, in: Circle())
            }
            .buttonStyle(.plain)
            .arcaInteractiveCursor()
            .accessibilityLabel(L("보내기", "Send"))
            .keyboardShortcut(.return, modifiers: .command)
            .disabled(isEmpty && attachment == nil)
        }
        .padding(.leading, 14).padding(.trailing, 7).padding(.vertical, 8)
        .frame(minHeight: 52)
        .arcaGlass(radius: 26, floating: true, desktop: true)
        .foregroundStyle(ArcaTheme.ink)
        .fileImporter(isPresented: $choosingImage, allowedContentTypes: [.image]) { result in
            do {
                loadAttachment(try result.get())
            } catch {
                attachmentError = error.localizedDescription
            }
        }
        .dropDestination(for: URL.self) { urls, _ in
            guard onSendImage != nil, let url = urls.first else { return false }
            loadAttachment(url)
            return attachment != nil
        }
        .alert(L("사진을 첨부할 수 없어요", "Could not attach photo"), isPresented: Binding(
            get: { attachmentError != nil }, set: { if !$0 { attachmentError = nil } }
        )) {
            Button(L("닫기", "Close"), role: .cancel) { attachmentError = nil }
        } message: { Text(attachmentError ?? "") }
    }

    private func loadAttachment(_ url: URL) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let (jpeg, _) = ImageDownscaler.jpeg(from: url, maxDimension: 1600) else {
            attachmentError = L("사진을 열 수 없어요.", "Could not open this image.")
            return
        }
        attachment = jpeg
    }

    private func send() {
        if let attachment, let onSendImage {
            onSendImage(attachment)
            self.attachment = nil
        } else if !isEmpty {
            onSend()
        }
    }
}

struct CompanionDraftComposer: View {
    let placeholder: String
    let onSend: (String) -> Void
    let onSendImage: (String, Data) -> Void
    @State private var draft = ""

    var body: some View {
        CompanionChatInput(text: $draft, placeholder: placeholder, onSend: {
            let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty else { return }
            draft = ""
            onSend(text)
        }, onSendImage: { image in
            let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
            draft = ""
            onSendImage(text, image)
        })
    }
}
#endif

#if os(macOS)
struct MacChatPlanCard: View {
    let task: TodoTask
    let steps: [PlanStep]
    let onOpen: () -> Void

    var body: some View {
        Button(action: onOpen) {
            VStack(alignment: .leading, spacing: 11.67) {
                HStack(spacing: 8) {
                    ArcaPetFrame(size: 22, t: 0, mood: .idle, pose: PetPose(), showsShadow: false)
                    Text(task.title).arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                        .lineLimit(1).frame(height: 20)
                    Spacer(minLength: 0)
                    Text(L("진행 중", "Running")).arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                        .foregroundStyle(ArcaTheme.dim).frame(height: 16)
                }
                HStack(spacing: 4) {
                    ForEach(steps) { step in
                        Capsule().fill(step.status == .done ? ArcaTheme.ink : step.status == .running ? ArcaTheme.ember : ArcaTheme.progressTrack)
                            .frame(height: 5)
                    }
                }
                .padding(.bottom, 3)
                VStack(spacing: 0) {
                    ForEach(Array(steps.enumerated()), id: \.element.id) { index, step in
                        HStack(alignment: .top, spacing: 12) {
                            VStack(spacing: 3) {
                                if step.status == .done {
                                    Circle().fill(ArcaTheme.ink).frame(width: 18, height: 18)
                                        .overlay {
                                            Image(systemName: "checkmark")
                                                .font(.system(size: 9, weight: .bold))
                                                .foregroundStyle(ArcaTheme.primaryGlyph)
                                        }
                                } else if step.status == .running {
                                    Circle().fill(ArcaTheme.userBubble.opacity(0.65))
                                        .frame(width: 18, height: 18)
                                        .overlay { Circle().fill(ArcaTheme.ember).frame(width: 6, height: 6) }
                                } else {
                                    Circle().strokeBorder(ActionsTimelineColors.rail, lineWidth: 1.5)
                                        .frame(width: 18, height: 18)
                                }
                                if index < steps.count - 1 {
                                    RoundedRectangle(cornerRadius: 1).fill(ArcaTheme.progressTrack)
                                        .frame(width: 1.5).frame(maxHeight: .infinity)
                                }
                            }.frame(width: 18)
                            VStack(alignment: .leading, spacing: 1.33) {
                                Text(step.title).arcaTypography(size: 15, lineHeight: 20,
                                    weight: step.status == .running ? .medium : .regular, tracking: -0.15)
                                    .foregroundStyle(step.status == .planned ? ArcaTheme.dim : ArcaTheme.ink)
                                    .frame(minHeight: 20)
                                if let detail = step.error ?? step.skipReason ?? step.notes ?? (step.status == .running ? L("진행 중이에요", "In progress") : nil), !detail.isEmpty {
                                    Group {
                                        if step.error != nil || (step.skipReason == nil && step.notes == nil) {
                                            Text(detail)
                                        } else {
                                            MarkdownInlineText(detail, allowsLinks: false)
                                        }
                                    }.arcaTypography(size: 13, lineHeight: 16,
                                        weight: step.status == .running ? .medium : .regular)
                                        .foregroundStyle(step.status == .running ? ArcaTheme.o1 : ArcaTheme.dim)
                                        .frame(minHeight: 16)
                                }
                            }.padding(.bottom, index < steps.count - 1 ? 12 : 0)
                            Spacer(minLength: 0)
                        }
                        .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            .padding(.horizontal, 18).padding(.top, 20.67).padding(.bottom, 17.67)
            .frame(maxWidth: 394, alignment: .leading)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
        }
        .buttonStyle(.plain).foregroundStyle(ArcaTheme.ink)
        .arcaInteractiveCursor()
        .accessibilityLabel(L("작업 상세 보기: \(task.title)", "View task details: \(task.title)"))
    }
}
#endif
