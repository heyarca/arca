import SwiftUI
import SwiftData
import ArcaVoiceKit

/// One inbound ask, distilled into a question the user answers with one tap:
/// 네 (send it) / 아니요 (skip) / 기타 (type a direction, ARCA re-drafts).
struct ReplyApprovalRow: View {
    @Bindable var proposal: ReplyProposal
    var adaptiveStyle = false
    @Environment(\.modelContext) private var context
    #if os(macOS)
    @Environment(\.colorScheme) private var scheme
    #endif
    // Unused in the body, but its presence re-renders the row when the user
    // switches the app language in Settings.
    @AppStorage(ArcaLang.defaultsKey) private var appLanguage = "korean"
    @State private var sending = false
    @State private var revising = false
    @State private var showDraft = false
    @State private var showDirection = false
    @State private var direction = ""

    private var questionText: String {
        if let question = proposal.question, !question.isEmpty { return question }
        let who = proposal.author.isEmpty ? proposal.channel : proposal.author
        return proposal.sourceRaw == "gmail"
            ? L("Reply to \(who)?", ko: "\(who)에게 답장할까요?")
            : L("Reply to \(who.isEmpty ? "Slack" : who)?", ko: "\(who.isEmpty ? "Slack" : who)에 답장할까요?")
    }

    private var plan: [PlanStep] { ActionPlan.decode(proposal.planJSON) }

    var body: some View {
        if proposal.stateRaw == "sent" {
            sentSummary
            #if os(macOS)
            .foregroundStyle(ArcaTheme.ink)
            .environment(\.colorScheme, adaptiveStyle ? scheme : .dark)
            #endif
        } else {
            card
            #if os(macOS)
            .foregroundStyle(ArcaTheme.ink)
            .environment(\.colorScheme, adaptiveStyle ? scheme : .dark)
            #endif
        }
    }

    /// After 보내기 the card folds to one line of what's now true.
    private var sentSummary: some View {
        HStack(spacing: 8) {
            Image(systemName: "checkmark.circle.fill")
                #if os(macOS)
                .foregroundStyle(ArcaTheme.live)
                #else
                .foregroundStyle(Color.green)
                #endif
            Text(ActionPlan.sentSummary(plan, korean: ArcaLanguage.isKorean))
                #if os(macOS)
                .arcaTypography(size: adaptiveStyle ? 15 : 13, lineHeight: adaptiveStyle ? 20 : 18, weight: .semibold)
                #else
                .font(.caption.weight(.semibold))
                #endif
                .lineLimit(2)
            Spacer()
            if let sentAt = proposal.sentAt {
                Text(sentAt, style: .relative)
                    #if os(macOS)
                    .arcaTypography(size: 12, lineHeight: 16)
                    #else
                    .font(.caption)
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.dim)
                    #else
                    .foregroundStyle(.secondary)
                    #endif
            }
        }
        .padding(10)
        #if os(macOS)
        .background(ArcaTheme.surface3, in: RoundedRectangle(cornerRadius: 14))
        #else
        .background(adaptiveStyle ? ArcaTheme.surface3 : .white.opacity(0.05), in: RoundedRectangle(cornerRadius: 12))
        #endif
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 6) {
                Image(systemName: proposal.sourceRaw == "gmail" ? "envelope.fill" : "bubble.left.fill")
                    #if os(macOS)
                    .font(.system(size: 12))
                    #else
                    .font(.caption)
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.o1)
                    #else
                    .foregroundStyle(ArcaSkins.current.mid)
                    #endif
                    .padding(.top, 1)
                #if os(macOS)
                Group {
                    if let question = proposal.question, !question.isEmpty {
                        MarkdownInlineText(question, tint: ArcaTheme.link)
                    } else {
                        Text(questionText)
                    }
                }
                #else
                Text(questionText)
                #endif
                    #if os(macOS)
                    .arcaTypography(size: adaptiveStyle ? 16 : 13, lineHeight: adaptiveStyle ? 20 : 18, weight: .semibold)
                    #else
                    .font(.caption.weight(.bold))
                    #endif
                    .lineLimit(3)
                Spacer()
                Text(proposal.createdAt, style: .relative)
                    #if os(macOS)
                    .arcaTypography(size: 12, lineHeight: 16)
                    #else
                    .font(.caption)
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.dim)
                    #else
                    .foregroundStyle(.secondary)
                    #endif
            }
            if proposal.stateRaw == "failed" {
                Text(AmbientOps.shared.failureReasons[proposal.uid]
                     ?? L("Couldn't send. Tap Send to try again.", ko: "보내지 못했어요. '보내기'를 누르면 다시 보내요."))
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                    #else
                    .font(.caption.weight(.semibold))
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.o1)
                    #else
                    .foregroundStyle(adaptiveStyle ? ArcaTheme.o1 : .orange)
                    #endif
            }
            if !plan.isEmpty {
                #if os(macOS)
                PlanStepList(steps: plan, adaptiveStyle: adaptiveStyle) {
                    await ActionPlanRunner.run(proposal, context: context)
                }
                .padding(.vertical, 2)
                #else
                PlanStepList(steps: plan) {
                    await ActionPlanRunner.run(proposal, context: context)
                }
                .padding(.vertical, 2)
                #endif
            }
            if proposal.sourceRaw == "gmail" {
                // The literal send target — the question above is model text,
                // this is what actually goes on the envelope.
                Label(proposal.channel, systemImage: "arrow.turn.up.right")
                    #if os(macOS)
                    .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                    #else
                    .font(.caption.weight(.semibold))
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.dim)
                    #else
                    .foregroundStyle(.secondary)
                    #endif
                    .lineLimit(1)
            }
            if let subject = proposal.subject, !subject.isEmpty {
                Text(subject)
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                    #else
                    .font(.caption.weight(.semibold))
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.dim)
                    #else
                    .foregroundStyle(.secondary)
                    #endif
                    .lineLimit(1)
            }
            Text(proposal.original)
                #if os(macOS)
                .arcaTypography(size: adaptiveStyle ? 15 : 13, lineHeight: adaptiveStyle ? 20 : 18)
                #else
                .font(.caption)
                #endif
                #if os(macOS)
                .foregroundStyle(ArcaTheme.dim)
                #else
                .foregroundStyle(.secondary)
                #endif
                .lineLimit(2)

            if let attachmentName = proposal.attachmentName {
                Label(attachmentName, systemImage: "paperclip")
                    #if os(macOS)
                    .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                    #else
                    .font(.caption.weight(.semibold))
                    #endif
                    .padding(.horizontal, 8).padding(.vertical, 3)
                    #if os(macOS)
                    .background(ArcaTheme.surface3, in: Capsule())
                    #else
                    .background(ArcaSkins.current.mid.opacity(0.16), in: Capsule())
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.dim)
                    #else
                    .foregroundStyle(ArcaSkins.current.mid)
                    #endif
                    .lineLimit(1)
            }

            Button {
                withAnimation(.spring(duration: 0.22)) { showDraft.toggle() }
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: showDraft ? "chevron.down" : "chevron.right")
                        .font(.system(size: 8, weight: .bold))
                    Text(L("Draft", ko: "답장 초안"))
                        #if os(macOS)
                        .arcaTypography(size: adaptiveStyle ? 15 : 13, lineHeight: adaptiveStyle ? 20 : 18, weight: .semibold)
                        #else
                        .font(.caption.weight(.semibold))
                        #endif
                }
                #if os(macOS)
                .foregroundStyle(ArcaTheme.dim)
                #else
                .foregroundStyle(.secondary)
                #endif
            }
            .buttonStyle(.arcaPress)
            .onAppear {
                // A card that ships a file must show what it's saying — the
                // draft is the user's last look before the attachment leaves.
                if proposal.attachmentPath != nil { showDraft = true }
            }
            if showDraft {
                TextField(L("Draft", ko: "초안"), text: $proposal.draft, axis: .vertical)
                    .textFieldStyle(.plain)
                    #if os(macOS)
                    .arcaTypography(size: adaptiveStyle ? 15 : 13, lineHeight: adaptiveStyle ? 20 : 18)
                    #else
                    .font(.caption)
                    #endif
                    .lineLimit(1...6)
                    .padding(8)
                    #if os(macOS)
                    .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 14))
                    #else
                    .background(ArcaSkins.current.mid.opacity(0.1),
                                in: RoundedRectangle(cornerRadius: 8))
                                #endif
            }

            if showDirection {
                HStack(spacing: 6) {
                    TextField(L("Tell ARCA what to change", ko: "바꿀 내용을 알려주세요"),
                              text: $direction, axis: .vertical)
                        .textFieldStyle(.plain)
                        #if os(macOS)
                        .arcaTypography(size: adaptiveStyle ? 15 : 13, lineHeight: adaptiveStyle ? 20 : 18)
                        #else
                        .font(.caption)
                        #endif
                        .lineLimit(1...3)
                        .padding(8)
                        #if os(macOS)
                        .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 14))
                        #else
                        .background(adaptiveStyle ? ArcaTheme.surface3 : .white.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
                        #endif
                        .onSubmit(applyDirection)
                    Button(action: applyDirection) {
                        if revising {
                            ProgressView().controlSize(.mini).tint(ArcaTheme.ember)
                                .frame(width: 16, height: 16)
                        } else {
                            Image(systemName: "arrow.up.circle.fill")
                                #if os(macOS)
                                .foregroundStyle(direction.isEmpty ? ArcaTheme.mute : ArcaTheme.o1)
                                #else
                                .foregroundStyle(direction.isEmpty
                                                 ? AnyShapeStyle(.secondary)
                                                 : AnyShapeStyle(ArcaSkins.current.mid))
                                                 #endif
                        }
                    }
                    .buttonStyle(.arcaPress)
                    .disabled(revising || sending || direction.isEmpty)
                }
            }

            HStack(spacing: 8) {
                Button {
                    withAnimation(.spring(duration: 0.22)) { showDirection.toggle() }
                } label: {
                    Text(L("Change", ko: "바꾸기"))
                        #if os(macOS)
                        .arcaTypography(size: adaptiveStyle ? 15 : 13, lineHeight: adaptiveStyle ? 20 : 18, weight: .semibold)
                        #else
                        .font(.caption.weight(.semibold))
                        #endif
                        .padding(.horizontal, 10).padding(.vertical, 5)
                        #if os(macOS)
                        .background(showDirection ? ArcaTheme.ink.opacity(0.14) : ArcaTheme.surface2, in: Capsule())
                        #else
                        .background(adaptiveStyle ? ArcaTheme.surface3 : .white.opacity(0.08), in: Capsule())
                        #endif
                        #if os(macOS)
                        .foregroundStyle(showDirection ? ArcaTheme.o1 : ArcaTheme.dim)
                        #else
                        .foregroundStyle(showDirection ? ArcaSkins.current.mid : .secondary)
                        #endif
                }
                .buttonStyle(.arcaPress)
                .disabled(sending)
                Spacer()
                Button {
                    AmbientOps.shared.skip(proposal, context: context)
                } label: {
                    Text(L("No", ko: "아니요"))
                        #if os(macOS)
                        .arcaTypography(size: adaptiveStyle ? 15 : 13, lineHeight: adaptiveStyle ? 20 : 18, weight: .semibold)
                        #else
                        .font(.caption.weight(.semibold))
                        #endif
                        .padding(.horizontal, 12).padding(.vertical, 5)
                        #if os(macOS)
                        .background(ArcaTheme.surface2, in: Capsule())
                        #else
                        .background(adaptiveStyle ? ArcaTheme.surface3 : .white.opacity(0.08), in: Capsule())
                        #endif
                        #if os(macOS)
                        .foregroundStyle(ArcaTheme.dim)
                        #else
                        .foregroundStyle(.secondary)
                        #endif
                }
                .buttonStyle(.arcaPress)
                .disabled(sending)
                Button {
                    sending = true
                    Task { @MainActor in
                        await AmbientOps.shared.approve(proposal, context: context)
                        sending = false
                    }
                } label: {
                    HStack(spacing: 4) {
                        if sending {
                            ProgressView().controlSize(.mini).tint(ArcaTheme.ember)
                                .frame(width: 14, height: 14)
                        } else {
                            Image(systemName: "paperplane.fill")
                                .font(.system(size: 9, weight: .bold))
                        }
                        Text(L("Send", ko: "보내기"))
                            #if os(macOS)
                            .arcaTypography(size: adaptiveStyle ? 15 : 13, lineHeight: adaptiveStyle ? 20 : 18, weight: .semibold)
                            #else
                            .font(.caption.weight(.bold))
                            #endif
                    }
                    .padding(.horizontal, 12).padding(.vertical, 5)
                    #if os(macOS)
                    .background(ArcaTheme.primaryButton, in: Capsule())
                    #else
                    .background(ArcaSkins.current.mid, in: Capsule())
                    #endif
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.primaryGlyph)
                    #else
                    .foregroundStyle(.white)
                    #endif
                }
                .buttonStyle(.arcaPress)
                .disabled(sending || revising || proposal.draft.isEmpty)
            }
        }
        #if os(macOS)
        .modifier(ReplyApprovalSurface())
        #else
        .padding(10)
        .background(ArcaSkins.current.mid.opacity(0.07),
                    in: RoundedRectangle(cornerRadius: 12))
        .overlay {
            RoundedRectangle(cornerRadius: 12)
                .strokeBorder(ArcaSkins.current.mid.opacity(0.35), lineWidth: 1)
        }
        #endif
    }

    private func applyDirection() {
        let text = direction.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !revising, !sending else { return }
        revising = true
        Task { @MainActor in
            let applied = await AmbientOps.shared.revise(proposal, direction: text,
                                                         context: context)
            revising = false
            // On failure keep the typed direction so it isn't silently lost.
            guard applied else { return }
            direction = ""
            withAnimation(.spring(duration: 0.22)) {
                showDirection = false
                if proposal.stateRaw == "proposed" { showDraft = true }
            }
        }
    }
}

#if os(macOS)
private struct ReplyApprovalSurface: ViewModifier {
    func body(content: Content) -> some View {
        ArcaInfoCard(maxWidth: .infinity) { content }
    }
}
#endif

#if DEBUG && os(macOS)
extension ReplyApprovalRow {
    static func preview(_ proposal: ReplyProposal, adaptiveStyle: Bool, direction: String = "",
                        showDraft: Bool = false, revising: Bool = false) -> ReplyApprovalRow {
        var view = ReplyApprovalRow(proposal: proposal, adaptiveStyle: adaptiveStyle)
        view._showDirection = State(initialValue: !direction.isEmpty)
        view._direction = State(initialValue: direction)
        view._showDraft = State(initialValue: showDraft)
        view._revising = State(initialValue: revising)
        return view
    }
}
#endif
