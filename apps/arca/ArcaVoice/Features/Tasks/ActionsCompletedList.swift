import SwiftUI
import ArcaVoiceKit

struct ActionsCompletedList: View {
    let tasks: [TodoTask]
    let proposals: [ReplyProposal]
    let onEvent: (ActionsEvent) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 8) {
                if tasks.isEmpty && proposals.isEmpty {
                    ArcaEmptyState(title: L("아직 끝낸 일이 없어요.", "Nothing finished yet."),
                                   message: L("끝낸 일이 여기에 모여요.", "Completed work appears here."))
                }
                ForEach(proposals) { proposal in
                    ActionsDoneCard(subject: .proposal(proposal), onEvent: onEvent)
                }
                ForEach(tasks) { task in
                    ActionsDoneCard(subject: .task(task), onEvent: onEvent)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16).padding(.bottom, 16)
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
