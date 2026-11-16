#if os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

/// Shared message input for the macOS shell and quick actions.
struct MacPasteMessageView: View {
    @Environment(\.modelContext) private var context
    @Environment(\.dismiss) private var dismiss
    @State private var engine = ProposalEngine.shared
    @Binding var pasted: String

    var body: some View {
        MacPasteMessageContent(pasted: $pasted, working: engine.isWorking, error: engine.lastError,
                               refresh: { Task { await AmbientOps.shared.harvest(context: context, force: true) } },
                               close: { dismiss() }, propose: {
            let text = pasted
            pasted = ""
            Task { await engine.proposeFromPastedText(text, context: context) }
        })
    }
}

struct MacPasteMessageContent: View {
    @Binding var pasted: String
    var working: Bool
    var error: String?
    var refresh: () -> Void
    var close: () -> Void
    var propose: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            ArcaFloatingHeader {
                if working { ProgressView().controlSize(.small).padding(12) }
            } center: {
                ArcaHeaderTitlePill(title: L("받은 메시지", "Inbox"), desktop: true)
            } trailing: {
                ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close"), desktop: true, action: close)
                    .keyboardShortcut(.cancelAction)
            }
            .frame(maxWidth: .infinity)

            ArcaInfoCard(maxWidth: .infinity) {
                TextEditor(text: $pasted)
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                    .frame(minHeight: 180, idealHeight: 240, maxHeight: 320)
                    .scrollContentBackground(.hidden)
                    .accessibilityLabel(L("받은 메시지", "Inbox message"))

                if let error {
                    Text(error)
                        .arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(ArcaTheme.o1)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }

            HStack {
                Button(action: refresh) {
                    Label(L("메일 다시 읽기", "Re-read inbox"), systemImage: "arrow.clockwise")
                        .arcaTypography(size: 13, lineHeight: 18)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                .foregroundStyle(ArcaTheme.dim)
                Spacer(minLength: 12)
                Button(L("읽고 제안하기", "Read and propose"), action: propose)
                    .buttonStyle(MacActionDialogButtonStyle(prominent: true))
                    .disabled(pasted.trimmingCharacters(in: .whitespaces).isEmpty || working)
            }
        }
        .padding(20)
        .frame(minWidth: 420, idealWidth: 460, maxWidth: 520)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
    }
}

struct MacActionDialogButtonStyle: ButtonStyle {
    var prominent = false
    var selected = false
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
            .foregroundStyle(isEnabled ? (prominent ? ArcaTheme.primaryGlyph : ArcaTheme.ink) : ArcaTheme.mute)
            .padding(.horizontal, 16)
            .frame(minHeight: 44)
            .background(prominent && isEnabled ? ArcaTheme.primaryButton
                        : selected ? ArcaTheme.ink.opacity(0.14) : ArcaTheme.surface3, in: Capsule())
            .opacity(configuration.isPressed ? 0.75 : 1)
            .arcaInteractiveCursor()
    }
}

/// One proposal: what came in, what ARCA offers, and 네 / 아니요 / 기타.
struct ProposalCard: View {
    let proposal: ActionProposal
    var compact = false

    @Environment(\.modelContext) private var context
    @State private var engine = ProposalEngine.shared
    @State private var revising = false
    @State private var instruction = ""
    @State private var busy = false

    private var payload: [String: Any] { proposal.payload }
    private var tint: Color { proposal.kindRaw == "calendar" ? ArcaTheme.link : ArcaTheme.o1 }
    private var symbol: String { proposal.kindRaw == "calendar" ? "calendar.badge.plus" : "checklist" }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 10) {
                ZStack {
                    Circle().fill(tint.opacity(0.2)).frame(width: 34, height: 34)
                    Image(systemName: symbol).font(.system(size: 15, weight: .bold)).foregroundStyle(tint)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text(sourceLine)
                        .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                        .foregroundStyle(ArcaTheme.mute)
                        .lineLimit(1)
                    (proposal.summary.isEmpty ? Text(proposal.subject)
                     : Text(MarkdownInlineText.attributed(proposal.summary, tint: ArcaTheme.link)))
                        .arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }
            .padding(.trailing, compact ? 36 : 0)

            if proposal.planJSON != nil {
                // Already done (or failed, with a retry) — no question to ask.
                PlanStepList(steps: ActionPlan.decode(proposal.planJSON), adaptiveStyle: true) {
                    await ProposalEngine.shared.accept(proposal, context: context)
                }
            } else {
                Group {
                    if compact {
                        MarkdownInlineText(proposal.question)
                    } else {
                        MarkdownText(proposal.question, font: ArcaFont.font(15), tint: ArcaTheme.link)
                    }
                }
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                    .fixedSize(horizontal: false, vertical: true)
            }

            detailChips

            if proposal.stateRaw == "failed", let note = proposal.note {
                Label(note, systemImage: "exclamationmark.triangle.fill")
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
                    .fixedSize(horizontal: false, vertical: true)
            }

            if revising {
                VStack(alignment: .leading, spacing: 10) {
                    TextField("", text: $instruction)
                        .textFieldStyle(.plain)
                        .arcaPlaceholder(L("바꿀 내용을 적어주세요. 예: 30분 앞당기기", "What should change? e.g. 30 min earlier"),
                                         isEmpty: instruction.isEmpty, size: 15, lineHeight: 20, tracking: -0.15)
                        .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                        .frame(minHeight: 40)
                        .foregroundStyle(ArcaTheme.ink)
                        .padding(14)
                        .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 14))
                        .accessibilityLabel(L("바꿀 내용", "What should change?"))
                        .onSubmit(sendRevision)
                    Button(L("적용하기", "Apply"), action: sendRevision)
                        .buttonStyle(MacActionDialogButtonStyle())
                        .disabled(instruction.trimmingCharacters(in: .whitespaces).isEmpty || busy)
                }
            }

            HStack(spacing: 8) {
                Button {
                    busy = true
                    Task { await engine.accept(proposal, context: context); busy = false }
                } label: {
                    Label(proposal.planJSON != nil ? L("확인", "Got it")
                          : proposal.stateRaw == "failed" ? L("다시 시도하기", "Try again") : L("네", "Yes"),
                          systemImage: "checkmark")
                }
                .buttonStyle(MacActionDialogButtonStyle(prominent: true))
                .disabled(busy)

                Button {
                    engine.decline(proposal, context: context)
                } label: {
                    Text(L("아니요", "No"))
                }
                .buttonStyle(MacActionDialogButtonStyle())

                Button {
                    withAnimation(.spring(duration: 0.25)) { revising.toggle() }
                } label: {
                    Text(L("바꾸기", "Change"))
                }
                .buttonStyle(MacActionDialogButtonStyle(selected: revising))
                .accessibilityAddTraits(revising ? .isSelected : [])

                Spacer(minLength: 0)
                if busy || (engine.isWorking && revising) { ProgressView().controlSize(.small) }
            }
        }
        .foregroundStyle(ArcaTheme.ink)
        .padding(18)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 26, style: .continuous).strokeBorder(tint.opacity(0.4)))
    }

    private var sourceLine: String {
        let who = proposal.sender.isEmpty ? "" : proposal.sender
        switch proposal.sourceRaw {
        case "gmail": return (who.isEmpty ? L("메일", "Mail") : who)
        case "slack": return "Slack · " + who
        case "paste": return L("붙여넣은 메시지", "Pasted message")
        default: return who
        }
    }

    @ViewBuilder
    private var detailChips: some View {
        VStack(alignment: .leading, spacing: 6) {
            if proposal.kindRaw == "calendar" {
                if let start = ProposalEngine.parseDate(payload["start"] as? String) {
                    HStack(alignment: .top, spacing: 6) {
                        chip("calendar", start.formatted(.dateTime.month().day().weekday(.abbreviated).hour().minute()))
                        let minutes = payload["durationMinutes"] as? Int ?? 60
                        chip("clock", L("\(minutes)분", "\(minutes) min"))
                            .fixedSize(horizontal: true, vertical: false)
                    }
                }
                if let location = payload["location"] as? String, !location.isEmpty {
                    chip("mappin", location)
                }
            } else if let due = ProposalEngine.parseDate(payload["due"] as? String) {
                chip("flag", L("마감 \(due.formatted(.dateTime.month().day().weekday(.abbreviated).hour().minute()))",
                               "Due \(due.formatted(.dateTime.month().day().weekday(.abbreviated).hour().minute()))"))
            }
        }
    }

    private func chip(_ symbol: String, _ text: String) -> some View {
        Label(text, systemImage: symbol)
            .arcaTypography(size: 13, lineHeight: 18, weight: .medium)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 10).padding(.vertical, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(ArcaTheme.surface3, in: RoundedRectangle(cornerRadius: 14))
    }

    #if DEBUG
    static func preview(proposal: ActionProposal, instruction: String = "", busy: Bool = false) -> Self {
        var view = Self(proposal: proposal)
        view._revising = State(initialValue: true)
        view._instruction = State(initialValue: instruction)
        view._busy = State(initialValue: busy)
        return view
    }
    #endif

    private func sendRevision() {
        let text = instruction.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        instruction = ""
        Task {
            await engine.revise(proposal, instruction: text, context: context)
            withAnimation { revising = false }
        }
    }
}

/// The newest unanswered proposal floats in top-right for a while, then
/// remains in Needs you. Answering it here is the same as in Needs you.
struct ProposalToast: View {
    @Query(filter: #Predicate<ActionProposal> { $0.stateRaw == "proposed" },
           sort: \ActionProposal.createdAt, order: .reverse) private var proposals: [ActionProposal]
    @State private var dismissed: Set<UUID> = []

    private var current: ActionProposal? {
        proposals.first { !dismissed.contains($0.uid) && Date.now.timeIntervalSince($0.createdAt) < 90 }
    }

    var body: some View {
        if let proposal = current {
            ProposalCard(proposal: proposal, compact: true)
                .frame(width: 380)
                .arcaGlass(radius: 26, floating: true, fill: ArcaTheme.surface, desktop: true)
                .overlay(alignment: .topTrailing) {
                    ArcaHeaderRoundButton(symbol: "xmark", label: L("확인할 일에 남겨두기", "Keep in Needs you"), desktop: true) {
                        withAnimation { _ = dismissed.insert(proposal.uid) }
                    }
                    .padding(8)
                    .help(L("확인할 일에 남겨두기", "Keep in Needs you"))
                }
                .transition(.move(edge: .top).combined(with: .opacity))
                .task(id: proposal.uid) {
                    try? await Task.sleep(for: .seconds(15))
                    withAnimation { _ = dismissed.insert(proposal.uid) }
                }
        }
    }
}
#endif
