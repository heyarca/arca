import SwiftUI
import ArcaVoiceKit

struct ActionsCompletedList: View {
    let tasks: [TodoTask]
    let proposals: [ReplyProposal]
    let onEvent: (ActionsEvent) -> Void
    @Environment(\.dismiss) private var dismiss

    private func completedWhen(_ date: Date) -> some View {
        Text(date.formatted(.dateTime.month().day().hour().minute()
            .locale(Locale(identifier: ArcaLanguageResolver.isKorean ? "ko_KR" : "en_US"))))
            .arcaTypography(size: 13, lineHeight: 16)
            .foregroundStyle(ArcaTheme.mute)
            .padding(.horizontal, 8)
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 8) {
                if tasks.isEmpty && proposals.isEmpty {
                    ArcaEmptyState(title: L("아직 끝낸 일이 없어요.", "Nothing finished yet."),
                                   message: L("ARCA가 대신 끝낸 일은 결과와 함께 여기에 남아요.",
                                              "Tasks ARCA finishes for you show up here with the result."))
                }
                ForEach(proposals) { proposal in
                    VStack(alignment: .leading, spacing: 4) {
                        completedWhen(proposal.sentAt ?? proposal.createdAt)
                        ActionsDoneCard(subject: .proposal(proposal), onEvent: onEvent)
                    }
                }
                ForEach(tasks) { task in
                    VStack(alignment: .leading, spacing: 4) {
                        completedWhen(task.updatedAt)
                        ActionsDoneCard(subject: .task(task), onEvent: onEvent)
                    }
                }
            }
            .frame(maxWidth: 408, alignment: .leading)
            .padding(.horizontal, 16).padding(.bottom, 16)
            .frame(maxWidth: .infinity)
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            ArcaFloatingHeader {
                ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back")) { dismiss() }
            } center: {
                ArcaHeaderTitlePill(title: L("끝낸 일", "Completed"))
            } trailing: {
                EmptyView()
            }
            .padding(.horizontal, 16).padding(.top, 6).padding(.bottom, 10)
            .frame(maxWidth: .infinity)
            .background(ArcaTheme.bg.ignoresSafeArea(edges: .top))
        }
        .background(ArcaBackground())
        .analyticsPrivate()
        #if os(iOS)
        .toolbar(.hidden, for: .navigationBar)
        #endif
    }
}
