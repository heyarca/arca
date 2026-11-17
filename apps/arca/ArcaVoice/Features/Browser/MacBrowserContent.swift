#if os(macOS)
import AppKit
import SwiftUI
import ArcaVoiceKit

/// Browser chrome and activity presentation, independent of the live web view.
struct MacBrowserContent<Page: View>: View {
    @Binding var addressText: String
    @Binding var taskText: String
    var currentURL: String
    var currentTask: String
    var status: String
    var isRunning: Bool
    var isAvailable: Bool
    var canGoBack: Bool
    var canGoForward: Bool
    var pendingKind: BrowserAgent.Pending.Kind?
    var pendingText: String?
    var steps: [BrowserAgent.Step]
    var lastResult: String
    var goBack: () -> Void
    var goForward: () -> Void
    var reload: () -> Void
    var navigate: () -> Void
    var start: () -> Void
    var stop: () -> Void
    var resolvePending: (Bool) -> Void
    @ViewBuilder var page: () -> Page
    @FocusState private var addressFocused: Bool
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 0) {
            VStack(spacing: 0) {
                addressBar
                GeometryReader { geometry in
                    page()
                        .frame(width: geometry.size.width, height: geometry.size.height, alignment: .topLeading)
                        .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                        .overlay {
                            RoundedRectangle(cornerRadius: 18, style: .continuous)
                                .strokeBorder(ArcaTheme.ink.opacity(0.08))
                        }
                }
                .padding(.leading, MacBrowserGeometry.pageInset).padding(.bottom, MacBrowserGeometry.pageInset)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            Rectangle().fill(ArcaTheme.line).frame(width: MacBrowserGeometry.dividerWidth)
            sidePanel
        }
        .padding(MacBrowserGeometry.windowBorder)
        .foregroundStyle(ArcaTheme.ink)
        .tint(ArcaTheme.ink)
        .background(ArcaTheme.bg)
        .clipShape(RoundedRectangle(cornerRadius: 26, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 26, style: .continuous)
            .strokeBorder(ArcaTheme.ink.opacity(scheme == .light ? 0.10 : 0.14),
                          lineWidth: MacBrowserGeometry.windowBorder))
        .background(MacWindowChrome())
        .onChange(of: currentURL, initial: true) { _, url in
            if !addressFocused { addressText = url }
        }
    }

    private var addressBar: some View {
        HStack(spacing: 8) {
            Color.clear.frame(width: 64, height: MacBrowserGeometry.toolbarRowHeight)
            ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back"), desktop: true, action: goBack)
                .disabled(!canGoBack)
            ArcaHeaderRoundButton(symbol: "chevron.right", label: L("앞으로", "Forward"), desktop: true, action: goForward)
                .disabled(!canGoForward)
            HStack(spacing: 8) {
                Image(systemName: URL(string: currentURL)?.scheme == "https" ? "lock" : "globe")
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(ArcaTheme.mute)
                TextField(L("주소 또는 검색어", "Address or search"), text: $addressText)
                    .textFieldStyle(.plain)
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                    .focused($addressFocused)
                    .onSubmit { navigate(); addressFocused = false }
                Button(action: reload) {
                    Image(systemName: "arrow.clockwise")
                        .font(.system(size: 15, weight: .medium))
                        .foregroundStyle(ArcaTheme.mute)
                }
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                .accessibilityLabel(L("새로고침", "Reload"))
            }
            .padding(.horizontal, 14).frame(height: 42)
            .arcaGlass(radius: 21, desktop: true)
        }
        .padding(.leading, MacBrowserGeometry.pageInset)
        .padding(.top, MacBrowserGeometry.toolbarTop).padding(.bottom, MacBrowserGeometry.toolbarBottom)
    }

    private var sidePanel: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 9) {
                ArcaPet(size: 28, mood: isRunning ? .thinking : .idle)
                    .frame(width: 28, height: 28)
                Text(isRunning ? L("Arca가 작업 중이에요", "Arca is working here") : L("Arca에게 맡길 일", "Task for Arca"))
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Button(action: isRunning ? stop : start) {
                    Text(isRunning ? L("중단", "Stop") : L("시작하기", "Start"))
                        .arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
                        .padding(.horizontal, 14).frame(height: 32)
                        .arcaGlass(radius: 16, desktop: true)
                }
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                .disabled(!isRunning && (taskText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !isAvailable))
            }
            .frame(height: 43)
            taskCard
            if let pendingKind, let pendingText {
                approvalCard(kind: pendingKind, text: pendingText)
            }
            ScrollViewReader { proxy in
                ScrollView {
                    stepsCard
                }
                .onChange(of: steps.count) { _, _ in
                    if let last = steps.last {
                        withAnimation { proxy.scrollTo(last.id, anchor: .bottom) }
                    }
                }
            }
            if !lastResult.isEmpty && !isRunning {
                ArcaInfoCard {
                    Text(L("결과", "Result")).arcaText(.headline)
                    ViewThatFits(in: .vertical) {
                        resultText.fixedSize(horizontal: false, vertical: true)
                        ScrollView { resultText }.frame(height: 160)
                    }
                    .frame(maxHeight: 160, alignment: .top)
                    .fixedSize(horizontal: false, vertical: true)
                }
            }
            Text(L("이 창에서 한 번 로그인하면 Arca도 로그인 상태를 유지해요.",
                   "Sign in once in this window and Arca stays signed in."))
                .arcaTypography(size: 13, lineHeight: 16)
                .foregroundStyle(ArcaTheme.mute)
        }
        .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 16)
        .frame(width: MacBrowserGeometry.panelWidth)
    }

    private var resultText: some View {
        Group {
            if let last = steps.last, last.kind == .error,
               last.detail.isEmpty, last.label == lastResult {
                Text(lastResult)
            } else {
                MarkdownText(lastResult, font: ArcaFont.font(15), tint: ArcaTheme.link)
            }
        }
            .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var taskCard: some View {
        VStack(alignment: .leading, spacing: 1.33) {
            Text(L("작업", "Task"))
                .arcaTypography(size: 13, lineHeight: 16)
                .frame(height: 16, alignment: .bottom)
                .foregroundStyle(ArcaTheme.dim)
            if isRunning {
                Text(currentTask)
                    .font(ArcaFont.font(15)).tracking(-0.15)
                    .lineSpacing(1).padding(.vertical, 0.5)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                TextField(L("예: A4 복사용지 최저가 찾아줘", "e.g. find the cheapest A4 paper"),
                          text: $taskText, axis: .vertical)
                    .textFieldStyle(.plain)
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                    .lineLimit(2...4)
                    .onSubmit(start)
            }
            if !isAvailable {
                Text(L("설정에서 모델 키나 초대 코드를 넣으면 작업을 맡길 수 있어요. 지금은 브라우저로만 쓸 수 있어요.",
                       "Add a model key or invite code in Settings to hand off tasks. For now you can just browse."))
                    .arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(ArcaTheme.mute)
                    .padding(.top, 8)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 14).padding(.vertical, 12)
        .padding(1)
        .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: 20, style: .continuous)
                .strokeBorder(ArcaTheme.ink.opacity(0.05))
        }
        .shadow(color: .black.opacity(scheme == .light ? 0.04 : 0), radius: 2, y: 1)
    }

    private func approvalCard(kind: BrowserAgent.Pending.Kind, text: String) -> some View {
        VStack(spacing: 0) {
            ArcaActionCard(caption: text, symbol: kind == .approval ? "exclamationmark.circle" : "person", captionIsMarkdown: true) {
                Button { resolvePending(true) } label: {
                    (Text(kind == .approval ? L("확인이 필요해요 · ", "Needs your OK · ") : L("직접 해주세요 · ", "Your turn · "))
                        .foregroundStyle(ArcaTheme.mute)
                     + Text(kind == .approval ? L("진행하기", "Go ahead") : L("다 했어요", "Done")))
                        .frame(maxWidth: .infinity, minHeight: 50)
                        .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
            }
            Button { resolvePending(false) } label: {
                Text(kind == .approval ? L("아니요", "No") : L("취소", "Cancel"))
                    .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                    .foregroundStyle(ArcaTheme.dim)
                    .padding(.horizontal, 14).frame(height: 32)
                    .background(ArcaTheme.surface2, in: Capsule())
                    .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .arcaInteractiveCursor()
            .padding(.bottom, 12)
        }
        .frame(maxWidth: 342)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
        .contextMenu {
            Button(kind == .approval ? L("아니요", "No") : L("취소", "Cancel")) {
                resolvePending(false)
            }
        }
        .accessibilityAction(named: Text(kind == .approval ? L("아니요", "No") : L("취소", "Cancel"))) {
            resolvePending(false)
        }
    }

    private var stepsCard: some View {
        ArcaInfoCard {
            HStack(spacing: 8) {
                Image("MacBrowserSteps").resizable().renderingMode(.template)
                    .frame(width: 20, height: 20).accessibilityHidden(true)
                Text(L("단계", "Steps"))
                    .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                Spacer(minLength: 0)
                Text("\(steps.count)")
                    .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                    .foregroundStyle(ArcaTheme.dim)
            }
            if !status.isEmpty {
                Text(status).arcaTypography(size: 13, lineHeight: 16)
                    .foregroundStyle(pendingKind == nil ? ArcaTheme.dim : ArcaTheme.o1)
            }
            if steps.isEmpty {
                Text(L("작업을 시작하면 Arca가 하는 일이 여기에 한 단계씩 보여요.",
                       "Each step Arca takes shows up here."))
                    .arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.dim)
            } else {
                VStack(spacing: 0) {
                    ForEach(steps) { step in
                        MacBrowserStepRow(step: step, isLast: step.id == steps.last?.id)
                            .id(step.id)
                    }
                }
            }
        }
    }
}

private struct MacBrowserStepRow: View {
    let step: BrowserAgent.Step
    var isLast: Bool
    @State private var showsDetail = false

    var body: some View {
        Button { showsDetail = true } label: {
            HStack(alignment: .top, spacing: 12) {
                Group {
                    if step.kind == .approval {
                        Circle().fill(ArcaTheme.ember).frame(width: 6, height: 6)
                    } else {
                        Image(systemName: symbol)
                            .font(.system(size: step.kind == .action || step.kind == .result ? 9 : 10, weight: .bold))
                            .foregroundStyle(ArcaTheme.primaryGlyph)
                    }
                }
                .frame(width: 18, height: 18)
                .background(step.kind == .approval ? ArcaTheme.userBubble.opacity(0.65) : ArcaTheme.ink, in: Circle())
                VStack(alignment: .leading, spacing: 1.33) {
                    stepLabel
                        .arcaTypography(size: 15, lineHeight: 20,
                                        weight: step.kind == .approval ? .medium : .regular, tracking: -0.15)
                        .foregroundStyle(ArcaTheme.ink)
                        .lineLimit(1)
                    if !step.detail.isEmpty {
                        stepDetailPreview.arcaTypography(size: 13, lineHeight: 16,
                                                         weight: step.kind == .approval ? .medium : .regular)
                            .foregroundStyle(step.kind == .approval ? ArcaTheme.o1 : ArcaTheme.dim)
                            .lineLimit(1)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.bottom, isLast ? 0 : 12)
            }
            .background(alignment: .topLeading) {
                if !isLast {
                    GeometryReader { geometry in
                        Rectangle().fill(ArcaTheme.progressTrack)
                            .frame(width: 1.5, height: max(0, geometry.size.height - 21))
                            .offset(x: 8.25, y: 21)
                    }
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .arcaInteractiveCursor()
        .contextMenu {
            Button(L("단계 상세 보기", "Show step details")) { showsDetail = true }
        }
        .popover(isPresented: $showsDetail) {
            MacBrowserStepDetail(step: step)
        }
    }

    private var stepLabel: Text {
        step.kind == .thought
            ? Text(MarkdownInlineText.attributed(step.label, tint: ArcaTheme.link, allowsLinks: false))
            : Text(step.label)
    }

    private var stepDetailPreview: Text {
        step.hasGeneratedDetail
            ? Text(MarkdownInlineText.attributed(step.detail, tint: ArcaTheme.link, allowsLinks: false))
            : Text(step.detail)
    }

    private var symbol: String {
        switch step.kind {
        case .action: "checkmark"
        case .thought: "bubble.left"
        case .result: "checkmark"
        case .error: "exclamationmark"
        case .approval: "circle.fill"
        case .info: "flag.fill"
        }
    }
}

private extension BrowserAgent.Step {
    var hasGeneratedDetail: Bool {
        switch kind {
        case .approval, .result, .error: true
        case .action, .thought, .info: false
        }
    }
}

struct MacBrowserStepDetail: View {
    let step: BrowserAgent.Step

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                Group {
                    if step.kind == .thought {
                        MarkdownInlineText(step.label)
                    } else {
                        Text(step.label)
                    }
                }.arcaText(.headline)
                if !step.detail.isEmpty {
                    Group {
                        if step.hasGeneratedDetail {
                            MarkdownText(step.detail, font: ArcaFont.font(15), tint: ArcaTheme.link)
                        } else {
                            Text(step.detail)
                        }
                    }.arcaText(.sub)
                }
                if let thumbnail = step.thumbnail {
                    Image(nsImage: thumbnail).resizable().scaledToFit()
                        .clipShape(RoundedRectangle(cornerRadius: 10))
                }
            }
            .textSelection(.enabled)
            .foregroundStyle(ArcaTheme.ink)
            .padding(20)
        }
        .frame(width: 400, height: step.thumbnail == nil ? 220 : 420)
        .background(ArcaTheme.bg)
    }
}
#endif
