import SwiftUI
import WidgetKit
import ArcaVoiceKit

/// "지금 제일 중요한 것" — one line on the Home and Lock Screen.
///
/// The ranking happens on the Mac mini (plan, calendar, approvals, messages,
/// location) and lands at `GET /api/arca/now`. The app writes the card into the
/// App Group; this provider also fetches on its own every 15 minutes with the
/// token the app mirrored, so it stays current without opening ARCA. Countdowns
/// use `Text(date, style: .relative)`, which ticks without a timeline reload.
struct NowWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: NowCardStore.widgetKind, provider: NowTimelineProvider()) { entry in
            NowWidgetView(entry: entry)
                .containerBackground(for: .widget) { NowPalette.background }
        }
        .configurationDisplayName(WidgetCopy.pick("Arca 지금", "Arca Now"))
        .description(WidgetCopy.pick("지금 제일 중요한 것 하나만 보여줘요.",
                                     "The one thing that matters most right now."))
        .supportedFamilies([.systemSmall, .systemMedium, .accessoryRectangular, .accessoryInline])
    }
}

struct NowEntry: TimelineEntry {
    let date: Date
    let card: NowCard?
    let notLinked: Bool
}

struct NowTimelineProvider: TimelineProvider {
    func placeholder(in context: Context) -> NowEntry {
        NowEntry(date: .now, card: NowCard(
            title: "JX751 탑승 14:05", subtitle: "타오위안 T2 · 체크인 13:05 마감", kind: "flight",
            dueAt: .now.addingTimeInterval(2 * 3600), deeplink: nil, updatedAt: .now, next: []),
                 notLinked: false)
    }

    func getSnapshot(in context: Context, completion: @escaping (NowEntry) -> Void) {
        if context.isPreview { completion(placeholder(in: context)); return }
        let current = NowCardStore.shared?.presentation()
        completion(NowEntry(date: .now, card: current?.card, notLinked: current?.notLinked ?? true))
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<NowEntry>) -> Void) {
        // Same escape hatch as BackgroundRefresh: WidgetKit calls the
        // completion exactly once, from whatever thread; it isn't Sendable-typed.
        nonisolated(unsafe) let completion = completion
        Task {
            let store = NowCardStore.shared
            await store?.refresh()
            let current = store?.presentation()
            let card = current?.card
            let notLinked = current?.notLinked ?? true
            let now = Date.now
            var entries = [NowEntry(date: now, card: card, notLinked: notLinked)]
            // Flip the face the moment the deadline passes, not 15 min later.
            if let due = card?.dueAt, due > now, due < now.addingTimeInterval(15 * 60) {
                entries.append(NowEntry(date: due, card: card, notLinked: notLinked))
            }
            completion(Timeline(entries: entries, policy: .after(now.addingTimeInterval(15 * 60))))
        }
    }
}

enum NowPalette {
    /// Warm black, not the Vitals navy.
    static let background = LinearGradient(
        colors: [Color(red: 0.075, green: 0.055, blue: 0.043), Color(red: 0.11, green: 0.07, blue: 0.045)],
        startPoint: .top, endPoint: .bottom)
    static let ember = Color(red: 0.94, green: 0.49, blue: 0.24)
    static let ink = Color(red: 0.96, green: 0.93, blue: 0.90)
    static let dim = Color(red: 0.96, green: 0.93, blue: 0.90).opacity(0.62)
}

enum NowKind {
    static func symbol(_ kind: String) -> String {
        switch kind {
        case "flight": return "airplane"
        case "deadline": return "clock"
        case "approval": return "hourglass"
        case "reply": return "arrowshape.turn.up.left"
        case "plan": return "scope"
        case "link": return "link"
        default: return "moon"
        }
    }

    static func label(_ kind: String) -> String {
        switch kind {
        case "flight": return WidgetCopy.pick("비행", "Flight")
        case "deadline": return WidgetCopy.pick("마감", "Deadline")
        case "approval": return WidgetCopy.pick("결정 대기", "Needs you")
        case "reply": return WidgetCopy.pick("답장", "Reply")
        case "plan": return WidgetCopy.pick("오늘 할 일", "Today")
        case "link": return WidgetCopy.pick("설정 필요", "Setup")
        default: return WidgetCopy.pick("여유", "Calm")
        }
    }
}

struct NowWidgetView: View {
    let entry: NowEntry
    @Environment(\.widgetFamily) private var family

    private var card: NowCard? { entry.card }
    private var link: URL {
        if let raw = card?.deeplink, let url = URL(string: raw), url.scheme == "arca",
           let host = url.host, ["chat", "actions", "tasks", "home", "library", "profile"].contains(host),
           url.path.isEmpty, url.query == nil, url.fragment == nil {
            return url
        }
        return URL(string: "arca://home")!
    }
    private var isDue: Bool { (card?.dueAt).map { $0 <= entry.date } ?? false }

    var body: some View {
        Group {
            switch family {
            case .accessoryInline: inline
            case .accessoryRectangular: rectangular
            case .systemMedium: medium
            default: small
            }
        }
        .privacySensitive(card != nil)
        .widgetURL(link)
        .environment(\.locale, Locale(identifier: WidgetCopy.isKorean ? "ko_KR" : "en_US"))
    }

    private var kind: String { card?.kind ?? (entry.notLinked ? "link" : "calm") }

    private var emptyTitle: String {
        entry.notLinked ? WidgetCopy.pick("Arca 계정 연결하기", "Link your Arca account")
                        : WidgetCopy.pick("급한 거 없어요", "Nothing urgent")
    }

    // MARK: Lock Screen

    private var inline: some View {
        Group {
            if let card, let due = card.dueAt, !isDue {
                Label { Text("\(card.title) · \(due, style: .relative)") } icon: {
                    Image(systemName: NowKind.symbol(card.kind))
                }
            } else {
                Label(card?.title ?? emptyTitle, systemImage: NowKind.symbol(kind))
            }
        }
    }

    private var rectangular: some View {
        VStack(alignment: .leading, spacing: 1) {
            HStack(spacing: 4) {
                Image(systemName: NowKind.symbol(kind))
                    .font(.system(size: 11, weight: .bold))
                Text(NowKind.label(kind))
                    .font(.system(size: 11, weight: .semibold, design: .rounded))
                Spacer(minLength: 2)
                if let due = card?.dueAt, !isDue {
                    Text(due, style: .timer)
                        .font(.system(size: 11, weight: .bold, design: .rounded))
                        .monospacedDigit()
                        .lineLimit(1)
                        .multilineTextAlignment(.trailing)
                        .frame(maxWidth: 58, alignment: .trailing)
                }
            }
            .widgetAccentable()
            Text(card?.title ?? emptyTitle)
                .font(.system(size: 15, weight: .bold, design: .rounded))
                .lineLimit(1)
                .minimumScaleFactor(0.75)
            Text(card?.subtitle ?? "")
                .font(.system(size: 12, weight: .medium, design: .rounded))
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    // MARK: Home Screen

    private var kicker: some View {
        HStack(spacing: 5) {
            Image(systemName: NowKind.symbol(kind))
                .font(.system(size: 10, weight: .bold))
                .frame(width: 20, height: 20)
                .background(NowPalette.ember.opacity(0.18), in: Circle())
            Text(NowKind.label(kind))
                .font(.system(size: 12, weight: .semibold, design: .rounded))
                .lineLimit(1)
        }
        .foregroundStyle(NowPalette.ember)
        .widgetAccentable()
    }

    @ViewBuilder private var countdown: some View {
        if let due = card?.dueAt {
            if isDue {
                Text(WidgetCopy.pick("지금", "Now"))
                    .font(.system(size: 20, weight: .bold, design: .rounded))
                    .foregroundStyle(NowPalette.ember)
            } else {
                Text(due, style: .relative)
                    .font(.system(size: 20, weight: .bold, design: .rounded))
                    .monospacedDigit()
                    .foregroundStyle(NowPalette.ember)
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
            }
        }
    }

    private var small: some View {
        VStack(alignment: .leading, spacing: 6) {
            kicker
            Spacer(minLength: 0)
            Text(card?.title ?? emptyTitle)
                .font(.system(size: 20, weight: .bold, design: .rounded))
                .foregroundStyle(NowPalette.ink)
                .lineLimit(2)
                .minimumScaleFactor(0.75)
            if card?.dueAt != nil {
                countdown
            } else {
                Text(card?.subtitle ?? (entry.notLinked ? WidgetCopy.pick("탭해서 Arca 열기", "Tap to open Arca") : ""))
                    .font(.system(size: 12, weight: .medium, design: .rounded))
                    .foregroundStyle(NowPalette.dim)
                    .lineLimit(2)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private var medium: some View {
        HStack(alignment: .top, spacing: 14) {
            VStack(alignment: .leading, spacing: 5) {
                kicker
                Spacer(minLength: 0)
                Text(card?.title ?? emptyTitle)
                    .font(.system(size: 20, weight: .bold, design: .rounded))
                    .foregroundStyle(NowPalette.ink)
                    .lineLimit(2)
                    .minimumScaleFactor(0.75)
                Text(card?.subtitle ?? "")
                    .font(.system(size: 12, weight: .medium, design: .rounded))
                    .foregroundStyle(NowPalette.dim)
                    .lineLimit(1)
                    .minimumScaleFactor(0.85)
                countdown
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)

            if let next = card?.next, !next.isEmpty {
                VStack(alignment: .leading, spacing: 8) {
                    Text(WidgetCopy.pick("다음", "Next"))
                        .font(.system(size: 12, weight: .semibold, design: .rounded))
                        .foregroundStyle(NowPalette.dim)
                        .frame(height: 20)
                    Spacer(minLength: 0)
                    ForEach(Array(next.prefix(2).enumerated()), id: \.offset) { _, item in
                        HStack(alignment: .firstTextBaseline, spacing: 5) {
                            Image(systemName: NowKind.symbol(item.kind))
                                .font(.system(size: 10, weight: .bold))
                                .foregroundStyle(NowPalette.ember.opacity(0.85))
                                .frame(width: 14)
                            Text(item.title)
                                .font(.system(size: 12, weight: .medium, design: .rounded))
                                .foregroundStyle(NowPalette.dim)
                                .lineLimit(2)
                        }
                    }
                }
                .padding(.leading, 12)
                .overlay(alignment: .leading) {
                    Rectangle().fill(NowPalette.ink.opacity(0.08)).frame(width: 1)
                }
                .frame(width: 130, alignment: .leading)
                .frame(maxHeight: .infinity, alignment: .topLeading)
            }
        }
    }
}
