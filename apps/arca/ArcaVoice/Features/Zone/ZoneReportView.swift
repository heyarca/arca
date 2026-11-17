#if os(macOS)
import SwiftUI
import ArcaVoiceKit

/// The end-of-ZONE report. Left/top: what ARCA handled while you were focused.
/// Then, one at a time, the items that still need you — presented as
/// interview-style choice cards (a recommendation + a one-line explanation on
/// each), so you clear them fast, RPG-quest style.
struct ZoneReportView: View {
    @Bindable var zone: ZoneEngine
    @Environment(\.dismiss) private var dismiss
    @State private var index = 0
    @State private var vitals = VitalsEngine.shared

    init(zone: ZoneEngine) { self.zone = zone }

    #if DEBUG
    private var previewHandled: [ZoneEngine.HandledItem]?
    private var previewAttentionCount: Int?
    private var attentionCount: Int { previewAttentionCount ?? zone.attention.count }
    private var handled: [ZoneEngine.HandledItem] { previewHandled ?? zone.handled }

    static func previewMarkdown(handled: [ZoneEngine.HandledItem],
                                attention: ZoneEngine.AttentionItem) -> some View {
        var view = ZoneReportView(zone: ZoneEngine())
        view.previewHandled = handled
        view.previewAttentionCount = 1
        return VStack(alignment: .leading, spacing: 12) {
            view.handledSummary
            view.questCard(attention)
        }
    }
    #else
    private var handled: [ZoneEngine.HandledItem] { zone.handled }
    private var attentionCount: Int { zone.attention.count }
    #endif

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    header
                    if zone.attention.isEmpty {
                        allClear
                    } else if index < zone.attention.count {
                        questCard(zone.attention[index])
                    } else {
                        allClear
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            footer
        }
        .padding(24)
        .frame(width: 560, height: 560)
        .foregroundStyle(ArcaTheme.ink)
        .tint(ArcaTheme.o1)
        .background(ArcaTheme.bg)
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Image(systemName: "moon.stars.fill").foregroundStyle(ArcaTheme.o1)
                Text(L("ZONE 리포트", "ZONE Report")).arcaText(.title2)
            }
            if let started = zone.startedAt {
                (ArcaLanguage.isKorean
                    ? Text("\(started, style: .time)부터 몰입하고 있어요")
                    : Text("In focus since \(started, style: .time)"))
                    .arcaText(.sub).foregroundStyle(ArcaTheme.dim)
            }
            zoneMetric
            bodyLine
        }
    }

    /// ZONE time recovered, and how many interruptions ARCA absorbed so it could
    /// be recovered. This is the product's core metric and the thing the Pro tier
    /// already sells; it belongs above any physiological number, because the
    /// promise is "you got 52 minutes back", not "your HRV was 44ms".
    @ViewBuilder private var zoneMetric: some View {
        HStack(spacing: 6) {
            Image(systemName: "hourglass")
                .arcaText(.caption).foregroundStyle(ArcaTheme.o1)
            Text("ZONE \(VitalsFormat.hoursMinutes(max(1, zone.lastSessionMinutes)))")
                .arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
            Text(L("· Arca가 막은 방해 \(zone.handled.count)건",
                   zone.handled.count == 1
                       ? "· Arca blocked 1 interruption"
                       : "· Arca blocked \(zone.handled.count) interruptions"))
                .arcaText(.caption).foregroundStyle(ArcaTheme.dim)
            if !zone.attention.isEmpty {
                Text(L("· 확인할 일 \(zone.attention.count)건",
                       zone.attention.count == 1
                           ? "· 1 item needs your call"
                           : "· \(zone.attention.count) items need your call"))
                    .arcaText(.caption).foregroundStyle(ArcaTheme.o1)
            }
        }
    }

    /// What the user's body was doing while they focused. The session itself is
    /// now evidence for the focus profile, so closing the loop here — "you were
    /// at 78, and this hour is one of your strong ones" — is what turns the
    /// report from a log into something that changes tomorrow's schedule.
    @ViewBuilder private var bodyLine: some View {
        if let score = vitals.ringScore {
            HStack(spacing: 6) {
                FocusRing(score: score, isLive: false, lineWidth: 2.5, trackOpacity: 0.15, palette: .crafted)
                    .frame(width: 13, height: 13)
                Text(L("몰입 준비도 \(score) · \(vitals.ringLabel)",
                       "Readiness \(score) · \(vitals.ringLabel)"))
                    .arcaText(.caption).foregroundStyle(ArcaTheme.dim)
                if let next = vitals.nextFocusWindow() {
                    Text(L("· 다음 골든타임 \(next.label)", "· Next golden hour \(next.label)"))
                        .arcaText(.caption).foregroundStyle(ArcaTheme.mute)
                }
            }
        }
    }

    // What ARCA handled — the "I took care of these" side.
    private var handledSummary: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label(L("Arca가 처리한 일 \(handled.count)건", "Arca handled \(handled.count)"),
                  systemImage: "checkmark.seal.fill")
                .arcaText(.headline).foregroundStyle(ArcaTheme.link)
            if handled.isEmpty {
                Text(L("대신 처리할 일은 없었어요.", "Nothing needed handling."))
                    .arcaText(.sub).foregroundStyle(ArcaTheme.dim)
            } else {
                ForEach(handled) { item in
                    HStack(alignment: .top, spacing: 8) {
                        Image(systemName: "checkmark").arcaText(.caption).foregroundStyle(ArcaTheme.link)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(item.summary).arcaText(.sub)
                            MarkdownInlineText(item.action).arcaText(.caption).foregroundStyle(ArcaTheme.dim)
                        }
                    }
                }
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .arcaCard()
    }

    // One needs-you item as a choice quest.
    private func questCard(_ item: ZoneEngine.AttentionItem) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text(L("확인이 필요해요", "Needs your call"))
                    .arcaText(.headline).foregroundStyle(ArcaTheme.o1)
                Spacer()
                Text("\(index + 1) / \(attentionCount)")
                    .arcaText(.caption).foregroundStyle(ArcaTheme.dim)
            }
            Text(item.title).arcaTypography(size: 20, lineHeight: 26, weight: .semibold).lineLimit(2)
            if !item.context.isEmpty {
                Text(item.context).arcaText(.sub).foregroundStyle(ArcaTheme.dim).lineLimit(3)
            }

            VStack(spacing: 8) {
                ForEach(item.choices) { choice in
                    Button {
                        zone.resolve(item, choice: choice)
                        advance()
                    } label: {
                        HStack(alignment: .top, spacing: 10) {
                            Image(systemName: choice.executionPlan != nil ? "sparkles" : "hand.point.up.left")
                                .foregroundStyle(choice.executionPlan != nil ? ArcaTheme.o1 : ArcaTheme.dim)
                                .frame(width: 18)
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 6) {
                                    MarkdownInlineText(choice.label, allowsLinks: false).arcaTypography(size: 15, lineHeight: 20, weight: .semibold)
                                    if choice.isRecommended {
                                        Text(L("추천", "Recommended")).arcaTypography(size: 12, lineHeight: 16, weight: .bold)
                                            .padding(.horizontal, 6).padding(.vertical, 1)
                                            .background(ArcaTheme.primaryButton, in: Capsule())
                                            .foregroundStyle(ArcaTheme.primaryGlyph)
                                    }
                                }
                                MarkdownInlineText(choice.explanation, allowsLinks: false).arcaText(.caption).foregroundStyle(ArcaTheme.dim)
                            }
                            Spacer(minLength: 0)
                        }
                        .padding(12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(choice.isRecommended ? ArcaTheme.o1.opacity(0.12) : ArcaTheme.surface2,
                                    in: RoundedRectangle(cornerRadius: 12))
                    }
                    .buttonStyle(.arcaPress)
                }
                Button(L("나중에 볼게요", "Later")) { advance() }
                    .buttonStyle(.arcaPress)
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                    .foregroundStyle(ArcaTheme.dim)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .arcaCard()
    }

    private var allClear: some View {
        VStack(spacing: 14) {
            handledSummary
            VStack(spacing: 6) {
                Image(systemName: "sparkles").font(.largeTitle).foregroundStyle(ArcaTheme.o1)
                Text(L("확인할 일을 모두 끝냈어요.", "You're all caught up."))
                    .arcaText(.headline)
                Text(L("이어서 몰입하세요.", "Get back to your focus."))
                    .arcaText(.sub).foregroundStyle(ArcaTheme.dim)
            }
            .frame(maxWidth: .infinity)
            .padding(.top, 8)
        }
    }

    private var footer: some View {
        HStack {
            if !zone.attention.isEmpty && index < zone.attention.count {
                Button(L("처리한 일 보기", "See handled items")) { index = zone.attention.count }
                    .buttonStyle(.arcaPress)
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                    .foregroundStyle(ArcaTheme.dim)
            }
            Spacer()
            Button { zone.showReport = false; dismiss() } label: {
                Text(L("닫기", "Close"))
                    .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                    .foregroundStyle(ArcaTheme.primaryGlyph)
                    .padding(.horizontal, 20)
                    .frame(minHeight: 50)
                    .background(ArcaTheme.primaryButton, in: Capsule())
            }
            .buttonStyle(.plain)
            .arcaInteractiveCursor()
        }
    }

    private func advance() {
        withAnimation(.spring(duration: 0.3)) { index += 1 }
    }
}
#endif
