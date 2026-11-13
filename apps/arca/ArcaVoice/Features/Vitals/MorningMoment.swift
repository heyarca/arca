import SwiftUI
import SwiftData
import UserNotifications
import ArcaVoiceKit

/// The reason to open ARCA today.
///
/// Everything on it is already known by the time the user wakes up: last night's
/// sleep came in with the Watch, the golden window comes from weeks of observed
/// focus, the ledger from ZONE sessions, and the open items from the task store.
/// None of it needs the user to do anything first — which is the point. A daily
/// surface that asks you to fill it in is a chore, not a habit.
struct MorningMomentCard: View {
    @State private var vitals = VitalsEngine.shared
    @State private var services = AppServices.shared
    @Query private var openTasks: [TodoTask]

    /// Tapped to open the full 컨디션 surface.
    var onOpenCondition: (() -> Void)?

    init(onOpenCondition: (() -> Void)? = nil) {
        self.onOpenCondition = onOpenCondition
        // Anything not finished and not thrown away still counts as on the plate.
        _openTasks = Query(filter: #Predicate<TodoTask> {
            $0.stateRaw != "done" && $0.stateRaw != "trashed"
        })
    }

    private var greeting: String {
        let hour = Calendar.current.component(.hour, from: .now)
        let name = services.ownerDisplayName
        let suffix = name.isEmpty ? "" : ", \(name)"
        switch hour {
        case 5..<11: return L("좋은 아침이에요\(suffix)", "Good morning\(suffix)")
        case 11..<17: return L("좋은 오후예요\(suffix)", "Good afternoon\(suffix)")
        case 17..<22: return L("좋은 저녁이에요\(suffix)", "Good evening\(suffix)")
        default: return L("고요한 밤이에요\(suffix)", "Quiet night\(suffix)")
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: ArcaSpacing.md) {
            HStack(alignment: .top, spacing: ArcaSpacing.md) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(greeting)
                        #if os(macOS)
                        .font(ArcaFont.font(16, weight: .bold))
                        #else
                        .font(.system(.headline, design: .rounded, weight: .bold))
                        #endif
                    Text(headline)
                        #if os(macOS)
                        .font(ArcaFont.font(15, weight: .regular))
                        .foregroundStyle(ArcaTheme.dim)
                        #else
                        .font(.system(.subheadline, design: .rounded))
                        .foregroundStyle(.white.opacity(0.78))
                        #endif
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
                if vitals.ringScore != nil {
                Button {
                    onOpenCondition?()
                } label: {
                    ZStack {
                        #if os(macOS)
                        FocusRing(score: vitals.ringScore, isLive: vitals.ringIsLive,
                                  lineWidth: 5, trackOpacity: 0.10, palette: .crafted)
                            .frame(width: 46, height: 46)
                        #else
                        FocusRing(score: vitals.ringScore, isLive: vitals.ringIsLive,
                                  lineWidth: 5, trackOpacity: 0.10)
                            .frame(width: 46, height: 46)
                        #endif
                        Text(vitals.ringScore.map(String.init) ?? "")
                            #if os(macOS)
                            .font(ArcaFont.font(15, weight: .bold))
                            #else
                            .font(.system(size: 15, weight: .bold, design: .rounded))
                            #endif
                    }
                }
                .buttonStyle(.arcaPress)
                .disabled(onOpenCondition == nil)
                }
            }

            #if os(macOS)
            Divider().overlay(ArcaTheme.line)
            #else
            Divider().overlay(.white.opacity(0.07))
            #endif

            VStack(alignment: .leading, spacing: 7) {
                ForEach(lines, id: \.text) { line in
                    HStack(spacing: 8) {
                        Image(systemName: line.symbol)
                            #if os(macOS)
                            .font(ArcaFont.font(11, weight: .semibold))
                            #else
                            .font(.system(size: 11, weight: .semibold))
                            #endif
                            .foregroundStyle(line.tint)
                            .frame(width: 15)
                        Text(line.text)
                            #if os(macOS)
                            .font(ArcaFont.font(13, weight: .regular))
                            .foregroundStyle(ArcaTheme.dim)
                            #else
                            .font(.system(.caption, design: .rounded))
                            .foregroundStyle(.white.opacity(0.8))
                            #endif
                            .fixedSize(horizontal: false, vertical: true)
                        Spacer(minLength: 0)
                    }
                }
            }
        }
        .padding(ArcaSpacing.lg)
        .frame(maxWidth: .infinity, alignment: .leading)
        #if os(macOS)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: ArcaRadius.lg))
        .overlay(RoundedRectangle(cornerRadius: ArcaRadius.lg).strokeBorder(ArcaTheme.line))
        #else
        .background(.white.opacity(0.055), in: RoundedRectangle(cornerRadius: ArcaRadius.lg))
        .overlay(RoundedRectangle(cornerRadius: ArcaRadius.lg).strokeBorder(.white.opacity(0.06)))
        #endif
    }

    /// One sentence naming today's most useful fact. Ordered by what would
    /// actually change the user's next hour.
    private var headline: String {
        if let next = vitals.nextFocusWindow() {
            return L("가장 어려운 일은 \(next.label)에 하면 좋아요.",
                     "Do the hardest thing in \(next.label).")
        }
        if let readiness = vitals.today?.scores.readiness {
            return VitalsScoring.readinessLabel(readiness)
        }
        return L("워치를 차고 하루를 보내면 리듬을 알려 줄게요.",
                 "Wear your Watch for a day to see your rhythm.")
    }

    private struct Line {
        var symbol: String
        var text: String
        var tint: Color
    }

    private var lines: [Line] {
        var result: [Line] = []

        if let sleep = vitals.today?.metrics.sleep, sleep.asleepMinutes > 0 {
            let score = vitals.today?.scores.sleep
            #if os(macOS)
            result.append(Line(
                symbol: "bed.double.fill",
                text: L("어젯밤 \(sleep.durationLabel)\(score.map { " · 수면 점수 \($0)" } ?? "")",
                        "Slept \(sleep.durationLabel)\(score.map { " · score \($0)" } ?? "")"),
                tint: FocusRing.tint(for: score, palette: .crafted)))
            #else
            result.append(Line(
                symbol: "bed.double.fill",
                text: L("어젯밤 \(sleep.durationLabel)\(score.map { " · 수면 점수 \($0)" } ?? "")",
                        "Slept \(sleep.durationLabel)\(score.map { " · score \($0)" } ?? "")"),
                tint: FocusRing.tint(for: score)))
            #endif
        }

        if let stress = vitals.today?.scores.stress {
            #if os(macOS)
            result.append(Line(
                symbol: "waveform.path.ecg",
                text: L("스트레스 \(stress) · \(VitalsScoring.stressLabel(stress))",
                        "Stress \(stress) · \(VitalsScoring.stressLabel(stress))"),
                tint: FocusRing.stressTint(for: stress, palette: .crafted)))
            #else
            result.append(Line(
                symbol: "waveform.path.ecg",
                text: L("스트레스 \(stress) · \(VitalsScoring.stressLabel(stress))",
                        "Stress \(stress) · \(VitalsScoring.stressLabel(stress))"),
                tint: FocusRing.stressTint(for: stress)))
            #endif
        }

        let recovered = vitals.ledger.current
        if recovered.zoneMinutes > 0 {
            #if os(macOS)
            result.append(Line(
                symbol: "hourglass",
                text: L("이번 주 ZONE \(VitalsFormat.hoursMinutes(recovered.zoneMinutes)) · ARCA가 방해 \(recovered.absorbed)건을 막았어요",
                        "\(VitalsFormat.hoursMinutes(recovered.zoneMinutes)) in the ZONE this week · \(recovered.absorbed) interruptions blocked"),
                tint: ArcaTheme.link))
            #else
            result.append(Line(
                symbol: "hourglass",
                text: L("이번 주 ZONE \(VitalsFormat.hoursMinutes(recovered.zoneMinutes)) · ARCA가 방해 \(recovered.absorbed)건을 막았어요",
                        "\(VitalsFormat.hoursMinutes(recovered.zoneMinutes)) in the ZONE this week · \(recovered.absorbed) interruptions blocked"),
                tint: ArcaTheme.pixel))
            #endif
        }

        if !openTasks.isEmpty {
            #if os(macOS)
            result.append(Line(
                symbol: "checklist",
                text: L("아직 \(openTasks.count)개가 남아 있어요",
                        "\(openTasks.count) still open"),
                tint: ArcaTheme.dim))
            #else
            result.append(Line(
                symbol: "checklist",
                text: L("아직 \(openTasks.count)개가 남아 있어요",
                        "\(openTasks.count) still open"),
                tint: .white.opacity(0.6)))
            #endif
        }

        return result
    }
}

/// The weekly "here's what I actually did for you" card.
///
/// It reports two facts and refuses to invent a third. The tempting headline is
/// "ARCA saved you N hours" — that needs a cost-per-interruption constant that
/// doesn't honestly exist, so this shows the focus time and the absorbed count
/// separately and lets them speak for themselves.
struct RecoveredTimeCard: View {
    @State private var vitals = VitalsEngine.shared

    private var trend: FocusLedgerTrend { vitals.ledger }
    private var ledger: FocusLedger { trend.current }

    var body: some View {
        if !ledger.isEmpty { card }
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: ArcaSpacing.md) {
            Label(L("이번 주 ARCA가 한 일", "What ARCA did this week"), systemImage: "shield.lefthalf.filled")
                #if os(macOS)
                .font(ArcaFont.font(13, weight: .bold))
                .foregroundStyle(ArcaTheme.dim)
                #else
                .font(.system(.caption, design: .rounded, weight: .bold))
                .foregroundStyle(.white.opacity(0.65))
                #endif

            do {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(VitalsFormat.hoursMinutes(ledger.zoneMinutes))
                        #if os(macOS)
                        .font(ArcaFont.font(28, weight: .bold))
                        .foregroundStyle(ArcaTheme.link)
                        #else
                        .font(.system(size: 28, weight: .bold, design: .rounded))
                        .foregroundStyle(ArcaTheme.pixel)
                        #endif
                    Text(L("이번 주 몰입", "in the ZONE this week"))
                        #if os(macOS)
                        .font(ArcaFont.font(13, weight: .regular))
                        .foregroundStyle(ArcaTheme.mute)
                        #else
                        .font(.system(.caption, design: .rounded))
                        .foregroundStyle(.white.opacity(0.5))
                        #endif
                    Spacer(minLength: 0)
                    if trend.hasComparison {
                        deltaChip
                    }
                }

                HStack(spacing: ArcaSpacing.lg) {
                    #if os(macOS)
                    stat(L("대신 처리", "Handled"), "\(ledger.absorbed)", ArcaTheme.link)
                    stat(L("직접 확인", "Needed you"), "\(ledger.escalated)",
                         ledger.escalated > 0 ? ArcaTheme.o1 : ArcaTheme.dim)
                    #else
                    stat(L("대신 처리", "Handled"), "\(ledger.absorbed)", ArcaTheme.pixel)
                    stat(L("직접 확인", "Needed you"), "\(ledger.escalated)",
                         ledger.escalated > 0 ? .orange : .white.opacity(0.6))
                    #endif
                    if ledger.loopsClosed > 0 {
                        #if os(macOS)
                        stat(L("마무리", "Wrapped up"), "\(ledger.loopsClosed)",
                             ArcaTheme.dim)
                        #else
                        stat(L("마무리", "Wrapped up"), "\(ledger.loopsClosed)",
                             .white.opacity(0.75))
                        #endif
                    }
                }

                if let rate = ledger.absorbRate {
                    Text(L("들어온 것 중 \(Int(rate * 100))%를 ARCA가 대신 처리했어요.",
                           "ARCA handled \(Int(rate * 100))% of what came in."))
                        #if os(macOS)
                        .font(ArcaFont.font(13, weight: .regular))
                        .foregroundStyle(ArcaTheme.dim)
                        #else
                        .font(.system(.caption, design: .rounded))
                        .foregroundStyle(.white.opacity(0.62))
                        #endif
                        .fixedSize(horizontal: false, vertical: true)
                }

                if let best = ledger.bestDay {
                    Text(L("가장 깊었던 날 \(best.day) · \(VitalsFormat.hoursMinutes(best.minutes))",
                           "Deepest day \(best.day) · \(VitalsFormat.hoursMinutes(best.minutes))"))
                        #if os(macOS)
                        .font(ArcaFont.font(12, weight: .regular))
                        .foregroundStyle(ArcaTheme.mute)
                        #else
                        .font(.system(size: 12, design: .rounded))
                        .foregroundStyle(.white.opacity(0.5))
                        #endif
                }
            }
        }
        .padding(ArcaSpacing.lg)
        .frame(maxWidth: .infinity, alignment: .leading)
        #if os(macOS)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: ArcaRadius.lg))
        .overlay(RoundedRectangle(cornerRadius: ArcaRadius.lg).strokeBorder(ArcaTheme.line))
        #else
        .background(.white.opacity(0.05), in: RoundedRectangle(cornerRadius: ArcaRadius.lg))
        .overlay(RoundedRectangle(cornerRadius: ArcaRadius.lg).strokeBorder(.white.opacity(0.05)))
        #endif
    }

    private var deltaChip: some View {
        let up = trend.isImproving
        let percent = trend.minutesDeltaPercent
        return HStack(spacing: 3) {
            Image(systemName: up ? "arrow.up.right" : "arrow.down.right")
                #if os(macOS)
                .font(ArcaFont.font(9, weight: .bold))
                #else
                .font(.system(size: 9, weight: .bold))
                #endif
            Text(percent.map { "\(abs($0))%" }
                 ?? VitalsFormat.hoursMinutes(abs(trend.minutesDelta)))
                #if os(macOS)
                .font(ArcaFont.font(12, weight: .bold))
                #else
                .font(.system(size: 12, weight: .bold, design: .rounded))
                #endif
        }
        #if os(macOS)
        .foregroundStyle(up ? ArcaTheme.link : ArcaTheme.o1)
        #else
        .foregroundStyle(up ? ArcaTheme.pixel : .orange)
        #endif
        .padding(.horizontal, 7)
        .padding(.vertical, 3)
        #if os(macOS)
        .background((up ? ArcaTheme.link : ArcaTheme.o1).opacity(0.14), in: Capsule())
        #else
        .background((up ? ArcaTheme.pixel : Color.orange).opacity(0.14), in: Capsule())
        #endif
        .help(L("지난주 대비", "vs. last week"))
    }

    private func stat(_ title: String, _ value: String, _ tint: Color) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(value)
                #if os(macOS)
                .font(ArcaFont.font(17, weight: .bold))
                #else
                .font(.system(size: 17, weight: .bold, design: .rounded))
                #endif
                .foregroundStyle(tint)
            Text(title)
                #if os(macOS)
                .font(ArcaFont.font(12, weight: .semibold))
                .foregroundStyle(ArcaTheme.dim)
                #else
                .font(.system(size: 12, weight: .semibold, design: .rounded))
                .foregroundStyle(.white.opacity(0.6))
                #endif
        }
    }
}

/// Schedules the daily morning brief.
///
/// Opt-in and off by default: an unrequested daily notification is the fastest
/// way to get an app muted, and the card itself already works for anyone who
/// opens ARCA on their own.
@MainActor
enum MorningNotifier {
    static let enabledKey = "morningBriefEnabled"
    static let hourKey = "morningBriefHour"
    private static let identifier = "arca-morning-brief"

    static var isEnabled: Bool { UserDefaults.standard.bool(forKey: enabledKey) }
    static var hour: Int { UserDefaults.standard.object(forKey: hourKey) as? Int ?? 8 }

    /// Called on launch and whenever the setting changes.
    static func reschedule() async {
        let center = UNUserNotificationCenter.current()
        center.removePendingNotificationRequests(withIdentifiers: [identifier])
        guard isEnabled else { return }

        let settings = await center.notificationSettings()
        switch settings.authorizationStatus {
        case .authorized, .provisional:
            break
        case .notDetermined:
            guard (try? await center.requestAuthorization(options: [.alert, .sound])) == true else {
                // Denied at the prompt — turn the setting back off rather than
                // leaving a toggle on that silently does nothing.
                UserDefaults.standard.set(false, forKey: enabledKey)
                return
            }
        default:
            UserDefaults.standard.set(false, forKey: enabledKey)
            return
        }

        let content = UNMutableNotificationContent()
        content.title = L("오늘의 ARCA", "ARCA today")
        content.body = body()
        content.sound = .default

        var components = DateComponents()
        components.hour = hour
        components.minute = 0
        let request = UNNotificationRequest(
            identifier: identifier,
            content: content,
            trigger: UNCalendarNotificationTrigger(dateMatching: components, repeats: true))
        try? await center.add(request)
    }

    /// The line the notification carries. Built from what's already measured, and
    /// deliberately specific — "좋은 아침이에요" alone earns a swipe-away.
    private static func body() -> String {
        let vitals = VitalsEngine.shared
        if let next = vitals.nextFocusWindow(), let readiness = vitals.today?.scores.readiness {
            return L("준비도 \(readiness) · 가장 어려운 일은 \(next.label)에 하세요.",
                     "Readiness \(readiness) · do the hardest thing in \(next.label).")
        }
        if let next = vitals.nextFocusWindow() {
            return L("오늘 \(next.label)이 가장 깊어지는 시간이에요.",
                     "\(next.label) is when you go deepest.")
        }
        if let readiness = vitals.today?.scores.readiness {
            return L("오늘 준비도 \(readiness) · \(VitalsScoring.readinessLabel(readiness))",
                     "Readiness \(readiness) · \(VitalsScoring.readinessLabel(readiness))")
        }
        return L("어젯밤 수면 기록을 확인해 보세요.", "Check how you slept last night.")
    }
}
