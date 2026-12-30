#if os(iOS)
import ArcaVoiceKit
import SwiftUI

private extension MemoryCopy.Promise {
    var parties: String {
        if mine {
            return to.map { L("내가 \($0)님께", "You owe \($0)") } ?? L("내가 할 일", "You promised")
        }
        if let from {
            if let to { return L("\(from)님이 \(to)님께", "\(from) owes \(to)") }
            return L("\(from)님이 나에게", "\(from) owes you")
        }
        return L("상대방이 나에게", "Promised to you")
    }

    var deadline: String {
        // A day is the same day everywhere, whatever zone it was written in.
        if let day, let date = try? Date(day, strategy: .iso8601.year().month().day()) {
            var style = Date.FormatStyle.dateTime.month().day().locale(ArcaLanguageResolver.formatterLocale)
            style.timeZone = .gmt
            return date.formatted(style)
        }
        guard let due else { return L("날짜 미정", "No date set") }
        return due.formatted(.dateTime.month().day().hour().minute().locale(ArcaLanguageResolver.formatterLocale))
    }
}

struct PromiseSection: View {
    let rows: [MemoryCopy.Promise]
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ActionsSectionHeader(title: L("챙길 약속", "Promises"), count: rows.count)
            PromiseRows(rows: rows, showAll: true)
        }
    }
}

private struct PromiseRows: View {
    let rows: [MemoryCopy.Promise]
    let showAll: Bool
    @State private var selected: MemoryCopy.Promise?

    var body: some View {
        ArcaListCard {
            ForEach(rows) { item in
                Button { selected = item } label: {
                    ArcaListRow(showsSeparator: showAll || item.id != rows.last?.id) {
                        VStack(alignment: .leading, spacing: 5) {
                            Text(item.action).arcaTypography(size: 16, lineHeight: 22, weight: .semibold)
                            Text(item.parties + " · " + item.deadline)
                                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                        }
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.vertical, 14)
                    }.contentShape(Rectangle())
                }
                .accessibilityIdentifier("promise." + item.id)
            }
            if showAll {
                NavigationLink(value: ActionsRoute.promises) {
                    ArcaListRow(height: 50, showsSeparator: false) {
                        HStack {
                            Text(L("모두 보기", "See all"))
                            Spacer()
                            Image(systemName: "chevron.right").accessibilityHidden(true)
                        }
                    }.contentShape(Rectangle())
                }.accessibilityIdentifier("promises.all")
            }
        }
        .buttonStyle(.plain)
        .sheet(item: $selected) { item in PromiseSheet(item: item) }
        .onChange(of: PhoneMemory.shared.copy.owner) { selected = nil }
        .onChange(of: PhoneMemory.shared.copy.status?.epoch) { selected = nil }
        .onChange(of: PhoneMemory.shared.focus) { selected = nil }
    }
}

struct AllPromises: View {
    let openTitles: [String]

    var body: some View {
        let rows = PhoneMemory.shared.copy.promises(openItems: openTitles, all: true)
        ScrollView {
            if rows.isEmpty {
                ArcaEmptyState(title: L("남은 약속이 없어요", "No open promises"))
            } else {
                PromiseRows(rows: rows, showAll: false).padding(16)
            }
        }
        .navigationTitle(L("약속 모두 보기", "All promises"))
        .navigationBarTitleDisplayMode(.inline)
        .safeAreaInset(edge: .bottom) { PromiseUndo() }
        .background(ArcaBackground())
        .analyticsPrivate()
    }
}

private struct PromiseSheet: View {
    let item: MemoryCopy.Promise
    @Environment(\.dismiss) private var dismiss
    @State private var failed = false

    var body: some View {
        ScrollView {
            VStack(spacing: 12) {
                ArcaInfoCard {
                    Text(item.action).arcaTypography(size: 18, lineHeight: 25, weight: .semibold)
                    Text(item.parties + " · " + item.deadline)
                        .arcaTypography(size: 15, lineHeight: 21).foregroundStyle(ArcaTheme.dim)
                    if let quote = item.quote {
                        Text("“" + quote + "”").arcaTypography(size: 16, lineHeight: 24)
                    }
                    if let title = item.title, let recorded = item.recorded {
                        let date = recorded.formatted(.dateTime.year().month().day().locale(ArcaLanguageResolver.formatterLocale))
                        Text(title + " · " + date)
                            .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                    }
                }
                ArcaListCard {
                    choice(.done, L("끝났어요", "Done"), "checkmark")
                    choice(.snooze, L("내일 다시", "Tomorrow"), "clock")
                    choice(.drop, L("정리하기", "Let go"), "archivebox")
                }
                if failed { Text(L("답을 저장하지 못했어요. 다시 시도해 주세요.", "Couldn’t save your answer. Try again.")) }
            }
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 16).padding(.bottom, 20)
        }
        .safeAreaInset(edge: .top) {
            ArcaFloatingHeader {
                ArcaHeaderRoundButton(symbol: "xmark", label: L("닫기", "Close")) { dismiss() }
            } center: { ArcaHeaderTitlePill(title: L("약속", "Promise")) } trailing: { EmptyView() }
                .padding(.horizontal, 16).padding(.vertical, 8)
                .background(ArcaTheme.bg)
        }
        .background(ArcaBackground())
        .analyticsPrivate()
    }

    private func choice(_ action: MemoryCopy.Action, _ label: String, _ icon: String) -> some View {
        Button {
            do {
                try PhoneMemory.shared.copy.answer(item, action)
                dismiss()
            } catch { failed = true }
        } label: {
            ArcaListRow(showsSeparator: action != .drop) {
                Label(label, systemImage: icon).fixedSize(horizontal: false, vertical: true).padding(.vertical, 12)
            }.contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityIdentifier("answer." + action.rawValue)
    }
}

struct PromiseUndo: View {
    @State private var failed = false
    private let copy = PhoneMemory.shared.copy

    var body: some View {
        if !copy.undoIDs.isEmpty {
            TimelineView(.periodic(from: .now, by: 0.5)) { _ in
                if let id = copy.undoIDs.last {
                    Button {
                        do { try copy.undo(id) } catch { failed = true }
                    } label: {
                        Text(failed ? L("다시 시도하기", "Try again") : L("답했어요 · 실행 취소", "Answered · Undo"))
                            .arcaTypography(size: 15, lineHeight: 22, weight: .semibold)
                            .foregroundStyle(ArcaTheme.ink)
                            .padding(.horizontal, 24).padding(.vertical, 14)
                            .background(ArcaTheme.surface3, in: Capsule())
                            .padding(.bottom, 8)
                    }
                    .accessibilityIdentifier("promise.undo")
                }
            }
        }
    }
}
#endif
