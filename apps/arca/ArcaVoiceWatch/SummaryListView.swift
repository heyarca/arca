import SwiftUI

/// The page under the face: summaries that came back from the iPhone.
struct SummaryListView: View {
    @State private var store = WatchSummaryStore.shared
    @State private var transfers = WatchTransferStatus.shared

    private var inFlight: Bool { transfers.sending > 0 || transfers.awaitingSummary }

    var body: some View {
        Group {
            if store.items.isEmpty && !inFlight {
                VStack(spacing: 8) {
                    Image(systemName: "text.bubble")
                        .font(.title3)
                        .foregroundStyle(.secondary)
                    Text(L("아이폰에서 정리가 끝나면 여기에 요약이 생겨요.", "Summaries show up here once your iPhone finishes."))
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
                .padding()
            } else {
                List {
                    Text(L("요약", "Summaries"))
                        .font(.system(.headline, design: .rounded, weight: .bold))
                        .listRowBackground(Color.clear)
                    if inFlight {
                        HStack(spacing: 8) {
                            ProgressView()
                            Text(transfers.sending > 0
                                 ? L("아이폰으로 보내는 중이에요", "Sending to iPhone")
                                 : L("아이폰에서 정리하는 중이에요", "Summarizing on your iPhone"))
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                        }
                    }
                    ForEach(store.items) { item in
                        NavigationLink(value: item.id) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text(item.title)
                                    .font(.system(.footnote, design: .rounded, weight: .semibold))
                                    .lineLimit(2)
                                Text(item.receivedAt, style: .relative)
                                    .font(.caption)
                                    .foregroundStyle(.tertiary)
                            }
                        }
                    }
                }
                .navigationDestination(for: String.self) { id in
                    if let item = store.items.first(where: { $0.id == id }) {
                        SummaryDetailView(item: item)
                    }
                }
            }
        }
        .onAppear { store.markRead() }
    }
}

struct SummaryDetailView: View {
    let item: WatchSummaryStore.Item

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                Text(item.title)
                    .font(.system(.footnote, design: .rounded, weight: .bold))

                Text(item.summary)
                    .font(.footnote)
                    .foregroundStyle(.secondary)

                if !item.actions.isEmpty {
                    Divider()
                    Text(L("할 일", "To-dos"))
                        .font(.caption)
                        .foregroundStyle(.tertiary)
                    ForEach(Array(item.actions.enumerated()), id: \.offset) { _, action in
                        HStack(alignment: .top, spacing: 6) {
                            Image(systemName: "circle")
                                .font(.system(size: 8))
                                .padding(.top, 4)
                                .foregroundStyle(.green)
                            Text(action)
                                .font(.footnote)
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 4)
        }
    }
}
