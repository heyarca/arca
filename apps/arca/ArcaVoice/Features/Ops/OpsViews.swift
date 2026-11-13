import SwiftUI
import SwiftData
import ArcaVoiceKit

/// The daily briefing: what to do, what to ask of people, what got done.
struct BriefingCard: View {
    @Environment(\.modelContext) private var context
    @State private var ops = AmbientOps.shared
    // Unused in the body; forces a re-render when the app language changes.
    @AppStorage(ArcaLang.defaultsKey) private var appLanguage = "korean"
    var compact = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                ArcaPet(size: 26, mood: ops.isBriefing ? .thinking : .idle,
                        animated: ops.isBriefing)
                    .frame(width: 24, height: 24)
                Text(L("오늘", "Today"))
                    .font(.system(.subheadline, design: .rounded, weight: .bold))
                Spacer()
                if let generated = ops.briefing?.generatedAt {
                    Text(generated, style: .time)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Button {
                    Task { await ops.generateBriefing(context: context) }
                } label: {
                    Label(ops.briefing == nil ? L("하루 정리하기", "Brief me")
                                             : L("다시 정리하기", "Refresh"),
                          systemImage: "sparkles")
                        .font(.caption.weight(.semibold))
                        .padding(.horizontal, 10).padding(.vertical, 5)
                        .background(ArcaSkins.current.mid.opacity(0.85), in: Capsule())
                        .foregroundStyle(.white)
                }
                .buttonStyle(.arcaPress)
                .disabled(ops.isBriefing)
            }

            if ops.isBriefing {
                HStack(spacing: 8) {
                    ArcaPet(size: 22, mood: .working)
                        .frame(width: 20, height: 20)
                    Text(L("하루를 정리하는 중이에요", "Reading your day"))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            } else if let briefing = ops.briefing {
                briefingBody(briefing)
            } else {
                Text(L("누르면 캘린더, 남은 할 일, 오늘 녹음으로 하루를 정리해요.",
                       "Tap to lay out your day from your calendar, open to-dos and today's recordings."))
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

            if let error = ops.lastError {
                Text(error)
                    .font(.caption)
                    .foregroundStyle(.orange)
                    .lineLimit(2)
            }
        }
        .padding(compact ? 10 : 14)
        .background(.white.opacity(0.05), in: RoundedRectangle(cornerRadius: 14))
    }

    @ViewBuilder
    private func briefingBody(_ briefing: AmbientOps.Briefing) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            section(L("할 일", "Do"), items: briefing.today, symbol: "flag.fill",
                    tint: ArcaSkins.current.mid)
            if !briefing.asks.isEmpty {
                section(L("부탁할 일", "Ask"), items: briefing.asks, symbol: "person.2.fill",
                        tint: ArcaTheme.o1)
            }
            if !briefing.done.isEmpty {
                section(L("끝난 일", "Done"), items: briefing.done, symbol: "checkmark.seal.fill",
                        tint: .green)
            }
        }
    }

    private func section(_ title: String, items: [String], symbol: String,
                         tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Label(title, systemImage: symbol)
                .font(.caption.weight(.bold))
                .foregroundStyle(tint)
            ForEach(items.prefix(compact ? 4 : 6), id: \.self) { item in
                HStack(alignment: .top, spacing: 6) {
                    Text("•").foregroundStyle(tint.opacity(0.8))
                    Text(item)
                        .font(.caption)
                        .foregroundStyle(.primary.opacity(0.9))
                }
            }
        }
    }
}

/// One inbound ask, distilled into a question the user answers with one tap:
/// 네 (send it) / 아니요 (skip) / 기타 (type a direction, ARCA re-drafts).
struct ReplyApprovalRow: View {
    @Bindable var proposal: ReplyProposal
    var adaptiveStyle = false
    @Environment(\.modelContext) private var context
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
        } else {
            card
        }
    }

    /// After 보내기 the card folds to one line of what's now true.
    private var sentSummary: some View {
        HStack(spacing: 8) {
            Image(systemName: "checkmark.circle.fill")
                .foregroundStyle(Color.green)
            Text(ActionPlan.sentSummary(plan, korean: ArcaLanguage.isKorean))
                .font(.caption.weight(.semibold))
                .lineLimit(2)
            Spacer()
            if let sentAt = proposal.sentAt {
                Text(sentAt, style: .relative)
                    .font(.caption)
                    #if os(macOS)
                    .foregroundStyle(adaptiveStyle ? AnyShapeStyle(ArcaTheme.dim) : AnyShapeStyle(.secondary))
                    #else
                    .foregroundStyle(.secondary)
                    #endif
            }
        }
        .padding(10)
        .background(adaptiveStyle ? ArcaTheme.surface3 : .white.opacity(0.05), in: RoundedRectangle(cornerRadius: 12))
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 6) {
                Image(systemName: proposal.sourceRaw == "gmail" ? "envelope.fill" : "bubble.left.fill")
                    .font(.caption)
                    #if os(macOS)
                    .foregroundStyle(adaptiveStyle ? ArcaTheme.o1 : ArcaSkins.current.mid)
                    #else
                    .foregroundStyle(ArcaSkins.current.mid)
                    #endif
                    .padding(.top, 1)
                Text(questionText)
                    .font(.caption.weight(.bold))
                    .lineLimit(3)
                Spacer()
                Text(proposal.createdAt, style: .relative)
                    .font(.caption)
                    #if os(macOS)
                    .foregroundStyle(adaptiveStyle ? AnyShapeStyle(ArcaTheme.dim) : AnyShapeStyle(.secondary))
                    #else
                    .foregroundStyle(.secondary)
                    #endif
            }
            if proposal.stateRaw == "failed" {
                Text(AmbientOps.shared.failureReasons[proposal.uid]
                     ?? L("Couldn't send. Tap Send to try again.", ko: "보내지 못했어요. '보내기'를 누르면 다시 보내요."))
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(adaptiveStyle ? ArcaTheme.o1 : .orange)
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
                    .font(.caption.weight(.semibold))
                    #if os(macOS)
                    .foregroundStyle(adaptiveStyle ? AnyShapeStyle(ArcaTheme.dim) : AnyShapeStyle(.secondary))
                    #else
                    .foregroundStyle(.secondary)
                    #endif
                    .lineLimit(1)
            }
            if let subject = proposal.subject, !subject.isEmpty {
                Text(subject)
                    .font(.caption.weight(.semibold))
                    #if os(macOS)
                    .foregroundStyle(adaptiveStyle ? AnyShapeStyle(ArcaTheme.dim) : AnyShapeStyle(.secondary))
                    #else
                    .foregroundStyle(.secondary)
                    #endif
                    .lineLimit(1)
            }
            Text(proposal.original)
                .font(.caption)
                #if os(macOS)
                .foregroundStyle(adaptiveStyle ? AnyShapeStyle(ArcaTheme.dim) : AnyShapeStyle(.secondary))
                #else
                .foregroundStyle(.secondary)
                #endif
                .lineLimit(2)

            if let attachmentName = proposal.attachmentName {
                Label(attachmentName, systemImage: "paperclip")
                    .font(.caption.weight(.semibold))
                    .padding(.horizontal, 8).padding(.vertical, 3)
                    .background(ArcaSkins.current.mid.opacity(0.16), in: Capsule())
                    #if os(macOS)
                    .foregroundStyle(adaptiveStyle ? ArcaTheme.o1 : ArcaSkins.current.mid)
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
                        .font(.caption.weight(.semibold))
                }
                #if os(macOS)
                .foregroundStyle(adaptiveStyle ? AnyShapeStyle(ArcaTheme.dim) : AnyShapeStyle(.secondary))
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
                    .font(.caption)
                    .lineLimit(1...6)
                    .padding(8)
                    .background(ArcaSkins.current.mid.opacity(0.1),
                                in: RoundedRectangle(cornerRadius: 8))
            }

            if showDirection {
                HStack(spacing: 6) {
                    TextField(L("Tell ARCA what to change", ko: "바꿀 내용을 알려주세요"),
                              text: $direction, axis: .vertical)
                        .textFieldStyle(.plain)
                        .font(.caption)
                        .lineLimit(1...3)
                        .padding(8)
                        .background(adaptiveStyle ? ArcaTheme.surface3 : .white.opacity(0.08), in: RoundedRectangle(cornerRadius: 8))
                        .onSubmit(applyDirection)
                    Button(action: applyDirection) {
                        if revising {
                            ProgressView().controlSize(.mini).tint(ArcaTheme.ember)
                                .frame(width: 16, height: 16)
                        } else {
                            Image(systemName: "arrow.up.circle.fill")
                                .foregroundStyle(direction.isEmpty
                                                 ? AnyShapeStyle(.secondary)
                                                 : AnyShapeStyle(ArcaSkins.current.mid))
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
                        .font(.caption.weight(.semibold))
                        .padding(.horizontal, 10).padding(.vertical, 5)
                        .background(adaptiveStyle ? ArcaTheme.surface3 : .white.opacity(0.08), in: Capsule())
                        #if os(macOS)
                        .foregroundStyle(adaptiveStyle ? (showDirection ? ArcaTheme.o1 : ArcaTheme.dim) : (showDirection ? ArcaSkins.current.mid : .secondary))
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
                        .font(.caption.weight(.semibold))
                        .padding(.horizontal, 12).padding(.vertical, 5)
                        .background(adaptiveStyle ? ArcaTheme.surface3 : .white.opacity(0.08), in: Capsule())
                        #if os(macOS)
                        .foregroundStyle(adaptiveStyle ? AnyShapeStyle(ArcaTheme.dim) : AnyShapeStyle(.secondary))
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
                            .font(.caption.weight(.bold))
                    }
                    .padding(.horizontal, 12).padding(.vertical, 5)
                    #if os(macOS)
                    .background(adaptiveStyle ? ArcaTheme.primaryButton : ArcaSkins.current.mid, in: Capsule())
                    #else
                    .background(ArcaSkins.current.mid, in: Capsule())
                    #endif
                    #if os(macOS)
                    .foregroundStyle(adaptiveStyle ? ArcaTheme.primaryGlyph : .white)
                    #else
                    .foregroundStyle(.white)
                    #endif
                }
                .buttonStyle(.arcaPress)
                .disabled(sending || revising || proposal.draft.isEmpty)
            }
        }
        .padding(10)
        .background(ArcaSkins.current.mid.opacity(0.07),
                    in: RoundedRectangle(cornerRadius: 12))
        .overlay {
            RoundedRectangle(cornerRadius: 12)
                .strokeBorder(ArcaSkins.current.mid.opacity(0.35), lineWidth: 1)
        }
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
