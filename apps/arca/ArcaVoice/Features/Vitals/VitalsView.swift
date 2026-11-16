import SwiftUI
import ArcaVoiceKit

/// The 컨디션 screen — one surface for both platforms, because the iPhone and the
/// Mac are showing the same day from the same relayed file and there's no reason
/// for them to disagree about how it looks.
///
/// Everything on it is measured or absent. Where a number is missing the screen
/// says why and what to do about it, instead of rendering a plausible zero.
struct VitalsView: View {
    @State private var vitals = VitalsEngine.shared
    @State private var measureSeconds = 180

    #if DEBUG && os(macOS)
    private var previewCoach: VitalsCoachResult?
    private var coach: VitalsCoachResult? { previewCoach ?? vitals.coach }

    static func previewMarkdownCoach(_ coach: VitalsCoachResult) -> some View {
        var view = VitalsView()
        view.previewCoach = coach
        return view.coachCard
    }

    private var previewDay: DailyVitals?
    private var today: DailyVitals? { previewDay ?? vitals.today }

    static func previewControls(day: DailyVitals?, message: String?) -> some View {
        var view = VitalsView()
        view.previewDay = day
        return VStack(alignment: .leading, spacing: ArcaSpacing.lg) {
            view.measureCard
            view.mealsCard
            if let message { view.statusCard(message) }
        }
        .padding(20)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
    }
    #else
    private var today: DailyVitals? { vitals.today }
    private var coach: VitalsCoachResult? { vitals.coach }
    #endif
    private var scores: VitalsScores { today?.scores ?? VitalsScores() }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: ArcaSpacing.lg) {
                if vitals.needsPermissionPrompt {
                    permissionCard
                }
                if !vitals.isEnabled {
                    disabledCard
                }
                #if os(macOS)
                phoneLinkCard
                #endif
                hero
                statRow
                RecoveredTimeCard()
                measureCard
                focusProfileCard
                sleepCard
                mealsCard
                coachCard
                if let message = vitals.statusMessage {
                    statusCard(message)
                }
                footnote
            }
            .padding(ArcaSpacing.xl)
            #if os(macOS)
            .frame(maxWidth: 680, alignment: .leading)
            #else
            .frame(maxWidth: 620, alignment: .leading)
            #endif
            .frame(maxWidth: .infinity)
        }
        .background(ArcaTheme.spiritNight.ignoresSafeArea())
        #if os(macOS)
        .foregroundStyle(ArcaTheme.ink)
        .tint(ArcaTheme.link)
        #else
        .foregroundStyle(.white)
        #endif
        .task { await vitals.refresh() }
        .refreshable { await vitals.refresh(force: true) }
    }

    // MARK: - Hero

    private var hero: some View {
        HStack(alignment: .center, spacing: ArcaSpacing.xl) {
            ZStack {
                #if os(macOS)
                FocusRing(score: vitals.ringScore, isLive: vitals.ringIsLive, lineWidth: 12, palette: .crafted)
                    .frame(width: 132, height: 132)
                #else
                FocusRing(score: vitals.ringScore, isLive: vitals.ringIsLive, lineWidth: 12)
                    .frame(width: 132, height: 132)
                #endif
                VStack(spacing: 0) {
                    Text(vitals.ringScore.map(String.init) ?? "—")
                        #if os(macOS)
                        .font(ArcaFont.font(42, weight: .bold))
                        #else
                        .font(.system(size: 42, weight: .black, design: .rounded))
                        #endif
                        .contentTransition(.numericText())
                    Text(vitals.ringIsLive ? L("몰입 깊이", "Focus depth") : L("몰입 준비도", "Readiness"))
                        #if os(macOS)
                        .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                        .foregroundStyle(ArcaTheme.mute)
                        #else
                        .font(.system(size: 12, weight: .bold, design: .rounded))
                        .foregroundStyle(.white.opacity(0.5))
                        #endif
                }
            }

            VStack(alignment: .leading, spacing: 8) {
                Text(vitals.ringLabel)
                    #if os(macOS)
                    .arcaTypography(size: 20, lineHeight: 26, weight: .semibold)
                    #else
                    .font(.system(.title3, design: .rounded, weight: .bold))
                    #endif
                if scores.drivers.isEmpty {
                    Text(L("워치를 차고 하루를 보내면 여기에 이유가 보여요.",
                           "Wear your watch for a day to see the reasons here."))
                        #if os(macOS)
                        .arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(ArcaTheme.mute)
                        #else
                        .font(.system(.caption, design: .rounded))
                        .foregroundStyle(.white.opacity(0.55))
                        #endif
                } else {
                    ForEach(scores.drivers, id: \.self) { driver in
                        HStack(alignment: .top, spacing: 6) {
                            #if os(macOS)
                            Circle().fill(ArcaTheme.mute)
                                .frame(width: 3, height: 3).padding(.top, 6)
                            #else
                            Circle().fill(.white.opacity(0.3))
                                .frame(width: 3, height: 3).padding(.top, 6)
                            #endif
                            Text(driver)
                                #if os(macOS)
                                .arcaTypography(size: 13, lineHeight: 18)
                                .foregroundStyle(ArcaTheme.dim)
                                #else
                                .font(.system(.caption, design: .rounded))
                                .foregroundStyle(.white.opacity(0.72))
                                #endif
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
                if let at = vitals.lastRefreshAt {
                    (ArcaLanguage.isKorean
                        ? Text("업데이트 \(at, style: .relative) 전")
                        : Text("Updated \(at, style: .relative) ago"))
                        #if os(macOS)
                        .arcaTypography(size: 12, lineHeight: 16)
                        .foregroundStyle(ArcaTheme.mute)
                        #else
                        .font(.system(size: 12, design: .rounded))
                        .foregroundStyle(.white.opacity(0.3))
                        #endif
                }
            }
            Spacer(minLength: 0)
        }
        .padding(ArcaSpacing.lg)
        #if os(macOS)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: ArcaRadius.lg))
        #else
        .background(.white.opacity(0.05), in: RoundedRectangle(cornerRadius: ArcaRadius.lg))
        #endif
    }

    private var statRow: some View {
        HStack(spacing: ArcaSpacing.sm) {
            #if os(macOS)
            VitalsStatTile(title: L("준비도", "Readiness"), score: scores.readiness,
                           caption: VitalsScoring.readinessLabel(scores.readiness),
                           tint: FocusRing.tint(for: scores.readiness, palette: .crafted),
                           systemImage: "bolt.heart")
            #else
            VitalsStatTile(title: L("준비도", "Readiness"), score: scores.readiness,
                           caption: VitalsScoring.readinessLabel(scores.readiness),
                           tint: FocusRing.tint(for: scores.readiness),
                           systemImage: "bolt.heart")
            #endif
            #if os(macOS)
            VitalsStatTile(title: L("스트레스", "Stress"), score: scores.stress,
                           caption: VitalsScoring.stressLabel(scores.stress),
                           tint: FocusRing.stressTint(for: scores.stress, palette: .crafted),
                           systemImage: "waveform.path.ecg")
            #else
            VitalsStatTile(title: L("스트레스", "Stress"), score: scores.stress,
                           caption: VitalsScoring.stressLabel(scores.stress),
                           tint: FocusRing.stressTint(for: scores.stress),
                           systemImage: "waveform.path.ecg")
            #endif
            #if os(macOS)
            VitalsStatTile(title: L("수면", "Sleep"), score: scores.sleep,
                           caption: VitalsScoring.sleepLabel(scores.sleep),
                           tint: FocusRing.tint(for: scores.sleep, palette: .crafted),
                           systemImage: "moon.zzz")
            #else
            VitalsStatTile(title: L("수면", "Sleep"), score: scores.sleep,
                           caption: VitalsScoring.sleepLabel(scores.sleep),
                           tint: FocusRing.tint(for: scores.sleep),
                           systemImage: "moon.zzz")
            #endif
        }
    }

    // MARK: - Deep measure

    private var measureCard: some View {
        card(L("지금 몰입 측정", "Measure focus now"), systemImage: "target") {
            VStack(alignment: .leading, spacing: ArcaSpacing.md) {
                Text(L("애플워치로 \(measureSeconds / 60)분 동안 심박을 재요. 지금 얼마나 몰입했는지 보여줘요. 평소엔 측정하지 않아서 배터리 걱정은 없어요.",
                       "Your Apple Watch reads your heart rate for \(measureSeconds / 60) \(measureSeconds == 60 ? "minute" : "minutes") to see how focused you are. It measures nothing otherwise, so your battery is safe."))
                    #if os(macOS)
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                    .foregroundStyle(ArcaTheme.dim)
                    #else
                    .font(.system(.caption, design: .rounded))
                    .foregroundStyle(.white.opacity(0.65))
                    #endif

                Picker(L("측정 시간", "Measurement length"), selection: $measureSeconds) {
                    Text(L("1분", "1 min")).tag(60)
                    Text(L("3분", "3 min")).tag(180)
                    Text(L("5분", "5 min")).tag(300)
                }
                .pickerStyle(.segmented)
                .labelsHidden()

                #if os(iOS)
                Button {
                    startMeasure()
                } label: {
                    Label(vitals.isMeasuring ? L("측정하는 중이에요", "Measuring")
                                            : L("애플워치로 측정하기", "Measure on Apple Watch"),
                          systemImage: vitals.isMeasuring ? "waveform" : "applewatch.radiowaves.left.and.right")
                        .font(.system(.callout, design: .rounded, weight: .bold))
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 11)
                        .background(vitals.isMeasuring ? .white.opacity(0.12) : ArcaTheme.pixel.opacity(0.85),
                                    in: Capsule())
                        .foregroundStyle(vitals.isMeasuring ? .white.opacity(0.7) : .black)
                }
                .buttonStyle(.arcaPress)
                .disabled(vitals.isMeasuring)
                #else
                Text(L("애플워치의 ARCA에서 측정을 시작해요. 워치 화면을 아래로 넘기고 ‘몰입 측정’을 누르세요. 결과는 아이폰을 거쳐 여기에 보여요.",
                       "Start a measurement in ARCA on your Apple Watch. Swipe down and tap ‘Measure focus’. The result shows up here through your iPhone."))
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.mute)
                    #else
                    .font(.system(.caption, design: .rounded))
                    .foregroundStyle(.white.opacity(0.5))
                    #endif
                #endif

                if let latest = latestMeasure {
                    #if os(macOS)
                    Divider().overlay(ArcaTheme.line)
                    #else
                    Divider().overlay(.white.opacity(0.08))
                    #endif
                    HStack(spacing: ArcaSpacing.md) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("\(latest.focusDepth)")
                                #if os(macOS)
                                .font(ArcaFont.font(26, weight: .bold))
                                #else
                                .font(.system(size: 26, weight: .bold, design: .rounded))
                                #endif
                                #if os(macOS)
                                .foregroundStyle(FocusRing.tint(for: latest.focusDepth, palette: .crafted))
                                #else
                                .foregroundStyle(FocusRing.tint(for: latest.focusDepth))
                                #endif
                            Text(VitalsScoring.focusDepthLabel(latest.focusDepth))
                                #if os(macOS)
                                .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                                .foregroundStyle(ArcaTheme.mute)
                                #else
                                .font(.system(size: 12, weight: .semibold, design: .rounded))
                                .foregroundStyle(.white.opacity(0.5))
                                #endif
                        }
                        VStack(alignment: .leading, spacing: 3) {
                            (ArcaLanguage.isKorean
                                ? Text("\(latest.startedAt, style: .time) · \(latest.seconds / 60)분 측정")
                                : Text("\(latest.startedAt, style: .time) · \(latest.seconds / 60) min session"))
                                #if os(macOS)
                                .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                                .foregroundStyle(ArcaTheme.dim)
                                #else
                                .font(.system(.caption, design: .rounded, weight: .semibold))
                                .foregroundStyle(.white.opacity(0.7))
                                #endif
                            Text(L("평균 \(Int(latest.meanHR))bpm (\(Int(latest.minHR))–\(Int(latest.maxHR)))",
                                   "Avg \(Int(latest.meanHR))bpm (\(Int(latest.minHR))–\(Int(latest.maxHR)))"))
                                #if os(macOS)
                                .arcaTypography(size: 13, lineHeight: 18)
                                .foregroundStyle(ArcaTheme.mute)
                                #else
                                .font(.system(.caption, design: .rounded))
                                .foregroundStyle(.white.opacity(0.5))
                                #endif
                            if let sdnn = latest.hrvSDNN {
                                Text("HRV \(Int(sdnn))ms")
                                    #if os(macOS)
                                    .arcaTypography(size: 13, lineHeight: 18)
                                    .foregroundStyle(ArcaTheme.mute)
                                    #else
                                    .font(.system(.caption, design: .rounded))
                                    .foregroundStyle(.white.opacity(0.5))
                                    #endif
                            } else if latest.beatIntervalSD != nil {
                                Text(L("워치가 이 구간 HRV를 기록하지 않아서 추정치를 썼어요",
                                       "Your watch didn’t record HRV here, so this uses an estimate"))
                                    #if os(macOS)
                                    .arcaTypography(size: 13, lineHeight: 18)
                                    .foregroundStyle(ArcaTheme.mute)
                                    #else
                                    .font(.system(size: 12, design: .rounded))
                                    .foregroundStyle(.white.opacity(0.35))
                                    #endif
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                        Spacer(minLength: 0)
                    }
                }
            }
        }
    }

    private var latestMeasure: DeepMeasure? {
        today?.deepMeasures.max { $0.startedAt < $1.startedAt }
    }

    #if os(iOS)
    private func startMeasure() {
        vitals.beginMeasuring()
        guard PhoneWatchSync.shared.requestDeepMeasure(seconds: measureSeconds) else {
            vitals.failMeasuring(L("애플워치와 연결하지 못했어요. 워치에서 ARCA를 열고 ‘몰입 측정’을 눌러주세요.",
                                   "Couldn’t reach your Apple Watch. Open ARCA on the watch and tap ‘Measure focus’."))
            return
        }
    }
    #endif

    // MARK: - Focus profile

    private var focusProfileCard: some View {
        card(L("몰입 골든타임", "Your golden hours"), systemImage: "clock.badge.checkmark") {
            VStack(alignment: .leading, spacing: ArcaSpacing.md) {
                Text(vitals.focusNarrative)
                    #if os(macOS)
                    .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                    #else
                    .font(.system(.callout, design: .rounded, weight: .semibold))
                    #endif

                // Answered back in the same four words the onboarding asked in.
                if let bucket = vitals.focusBucket {
                    Label(bucket.label, systemImage: "person.fill.checkmark")
                        #if os(macOS)
                        .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                        .foregroundStyle(ArcaTheme.dim)
                        #else
                        .font(.system(.caption, design: .rounded, weight: .semibold))
                        .foregroundStyle(.white.opacity(0.62))
                        #endif
                }

                if vitals.focusWindows.isEmpty {
                    Text(L("맥에서 몰입한 시간이 3시간쯤 쌓이면 시간대별 패턴이 생겨요. 한 앱을 오래 쓴 시간과 ZONE 세션을 몰입으로 봐요.",
                           "After about three hours of focus on your Mac, your hour-by-hour pattern appears. Long stretches in one app and ZONE sessions count as focus."))
                        #if os(macOS)
                        .arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(ArcaTheme.mute)
                        #else
                        .font(.system(.caption, design: .rounded))
                        .foregroundStyle(.white.opacity(0.55))
                        #endif
                        .fixedSize(horizontal: false, vertical: true)
                } else {
                    FocusWindowChart(windows: vitals.focusWindows,
                                     highlightHour: vitals.nextFocusWindow()?.hour)
                    if let next = vitals.nextFocusWindow() {
                        Label(L("다음 골든타임 \(next.label)에는 가장 어려운 일을 하세요",
                                "Save your hardest work for the next golden hour, \(next.label)"),
                              systemImage: "arrow.right.circle.fill")
                            #if os(macOS)
                            .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                            .foregroundStyle(ArcaTheme.link)
                            #else
                            .font(.system(.caption, design: .rounded, weight: .semibold))
                            .foregroundStyle(ArcaTheme.pixel)
                            #endif
                    }
                    let observed = vitals.focusWindows.reduce(0) { $0 + $1.minutesObserved }
                    Text(L("지금까지 몰입한 시간 \(VitalsFormat.hoursMinutes(observed)) 기준이에요",
                           "Based on \(VitalsFormat.hoursMinutes(observed)) of observed focus"))
                        #if os(macOS)
                        .arcaTypography(size: 12, lineHeight: 16)
                        .foregroundStyle(ArcaTheme.mute)
                        #else
                        .font(.system(size: 12, design: .rounded))
                        .foregroundStyle(.white.opacity(0.3))
                        #endif
                }
            }
        }
    }

    // MARK: - Sleep

    private var sleepCard: some View {
        card(L("어젯밤", "Last night"), systemImage: "bed.double") {
            if let sleep = today?.metrics.sleep, sleep.asleepMinutes > 0 {
                VStack(alignment: .leading, spacing: ArcaSpacing.md) {
                    HStack(alignment: .firstTextBaseline, spacing: ArcaSpacing.md) {
                        Text(sleep.durationLabel)
                            #if os(macOS)
                            .font(ArcaFont.font(26, weight: .bold))
                            #else
                            .font(.system(size: 26, weight: .bold, design: .rounded))
                            #endif
                        if let bedtime = sleep.bedtime, let wake = sleep.wakeTime {
                            Text("\(bedtime, style: .time) → \(wake, style: .time)")
                                #if os(macOS)
                                .arcaTypography(size: 13, lineHeight: 18)
                                .foregroundStyle(ArcaTheme.mute)
                                #else
                                .font(.system(.caption, design: .rounded))
                                .foregroundStyle(.white.opacity(0.55))
                                #endif
                        }
                        Spacer(minLength: 0)
                    }

                    if sleep.hasStages {
                        stageBars(sleep)
                        HStack(spacing: ArcaSpacing.md) {
                            stageLegend(L("깊은 수면", "Deep"), sleep.deepMinutes)
                            stageLegend("REM", sleep.remMinutes)
                            stageLegend(L("코어", "Core"), sleep.coreMinutes)
                            if sleep.awakenings > 0 {
                                stageLegend(L("깬 횟수", "Awakenings"), sleep.awakenings, isCount: true)
                            }
                        }
                    } else {
                        Text(L("이 기기로는 수면 단계를 나눌 수 없어요. 애플워치를 차고 자면 깊은 수면과 REM도 볼 수 있어요. 지금 점수는 수면 시간과 연속성으로만 계산했어요.",
                               "This device can’t split sleep into stages. Wear your Apple Watch to bed to see deep sleep and REM. This score uses only duration and continuity."))
                            #if os(macOS)
                            .arcaTypography(size: 13, lineHeight: 18)
                            .foregroundStyle(ArcaTheme.mute)
                            #else
                            .font(.system(.caption, design: .rounded))
                            .foregroundStyle(.white.opacity(0.5))
                            #endif
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            } else {
                Text(L("애플워치를 차고 자면 다음 날 아침 여기에 수면 기록이 생겨요.",
                       "Wear your Apple Watch to bed and your sleep shows up here the next morning."))
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.mute)
                    #else
                    .font(.system(.caption, design: .rounded))
                    .foregroundStyle(.white.opacity(0.55))
                    #endif
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private struct StageSegment: Identifiable {
        var id: String { label }
        var label: String
        var minutes: Int
        var color: Color
    }

    private func stageSegments(_ sleep: SleepSummary) -> [StageSegment] {
        [
            StageSegment(label: L("깊은 수면", "Deep"), minutes: sleep.deepMinutes,
                         color: Color(red: 0.34, green: 0.42, blue: 0.95)),
            StageSegment(label: "REM", minutes: sleep.remMinutes,
                         color: Color(red: 0.42, green: 0.78, blue: 0.95)),
            StageSegment(label: L("코어", "Core"), minutes: sleep.coreMinutes,
                         color: Color(red: 0.30, green: 0.58, blue: 0.78)),
        ].filter { $0.minutes > 0 }
    }

    /// Proportional stage bar. Widths are computed against the measured width
    /// minus the gaps — `layoutPriority` does not give proportional sizing, it
    /// only decides who gets squeezed first.
    private func stageBars(_ sleep: SleepSummary) -> some View {
        let segments = stageSegments(sleep)
        let total = Double(max(1, segments.reduce(0) { $0 + $1.minutes }))
        let gap: CGFloat = 3
        return GeometryReader { proxy in
            let available = max(0, proxy.size.width - gap * CGFloat(max(0, segments.count - 1)))
            HStack(spacing: gap) {
                ForEach(segments) { segment in
                    RoundedRectangle(cornerRadius: 3)
                        .fill(segment.color)
                        .frame(width: max(2, available * (Double(segment.minutes) / total)))
                        .accessibilityLabel(Text(L("\(segment.label) \(segment.minutes)분",
                                                   "\(segment.label) \(segment.minutes) min")))
                }
            }
        }
        .frame(height: 10)
    }

    private func stageLegend(_ label: String, _ value: Int, isCount: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(label)
                #if os(macOS)
                .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                .foregroundStyle(ArcaTheme.mute)
                #else
                .font(.system(size: 12, weight: .semibold, design: .rounded))
                .foregroundStyle(.white.opacity(0.4))
                #endif
            Text(isCount ? L("\(value)회", "\(value)") : VitalsFormat.hoursMinutes(value))
                #if os(macOS)
                .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                .foregroundStyle(ArcaTheme.dim)
                #else
                .font(.system(.caption, design: .rounded, weight: .bold))
                .foregroundStyle(.white.opacity(0.8))
                #endif
        }
    }

    // MARK: - Meals

    private var mealsCard: some View {
        card(L("오늘 먹은 것", "What you ate today"), systemImage: "fork.knife") {
            VStack(alignment: .leading, spacing: ArcaSpacing.md) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text("\(Int(healthCalories ?? today?.loggedCalories ?? 0))")
                        #if os(macOS)
                        .font(ArcaFont.font(26, weight: .bold))
                        #else
                        .font(.system(size: 26, weight: .bold, design: .rounded))
                        #endif
                    Text("kcal")
                        #if os(macOS)
                        .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                        .foregroundStyle(ArcaTheme.mute)
                        #else
                        .font(.system(.caption, design: .rounded, weight: .semibold))
                        .foregroundStyle(.white.opacity(0.5))
                        #endif
                    if let burned = today?.metrics.totalEnergyKcal, burned > 0 {
                        Text(L("· 소모 \(Int(burned))kcal", "· \(Int(burned))kcal burned"))
                            #if os(macOS)
                            .arcaTypography(size: 13, lineHeight: 18)
                            .foregroundStyle(ArcaTheme.mute)
                            #else
                            .font(.system(.caption, design: .rounded))
                            .foregroundStyle(.white.opacity(0.45))
                            #endif
                    }
                    Spacer(minLength: 0)
                }

                if let meals = today?.meals, !meals.isEmpty {
                    ForEach(meals) { meal in
                        HStack(alignment: .top, spacing: ArcaSpacing.sm) {
                            Text(meal.at, style: .time)
                                #if os(macOS)
                                .arcaTypography(size: 12, lineHeight: 16)
                                .monospacedDigit()
                                .foregroundStyle(ArcaTheme.mute)
                                #else
                                .font(.system(.caption, design: .monospaced))
                                .foregroundStyle(.white.opacity(0.4))
                                #endif
                                #if os(macOS)
                                .frame(width: 64, alignment: .leading)
                                #else
                                .frame(width: 44, alignment: .leading)
                                #endif
                            VStack(alignment: .leading, spacing: 1) {
                                Text(meal.label)
                                    #if os(macOS)
                                    .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                                    #else
                                    .font(.system(.callout, design: .rounded, weight: .semibold))
                                    #endif
                                Text(macroLine(meal))
                                    #if os(macOS)
                                    .arcaTypography(size: 12, lineHeight: 16)
                                    .foregroundStyle(ArcaTheme.mute)
                                    #else
                                    .font(.system(size: 12, design: .rounded))
                                    .foregroundStyle(.white.opacity(0.45))
                                    #endif
                            }
                            Spacer(minLength: 0)
                            if !meal.writtenToHealth {
                                Image(systemName: "arrow.triangle.2.circlepath")
                                    .font(.caption2)
                                    #if os(macOS)
                                    .foregroundStyle(ArcaTheme.o1)
                                    #else
                                    .foregroundStyle(.orange.opacity(0.8))
                                    #endif
                                    .help(L("아직 애플 건강에 저장하지 않았어요. 다음 동기화 때 아이폰이 저장해요",
                                            "Not in Apple Health yet. Your iPhone saves it on the next sync"))
                            }
                        }
                    }
                }

                Text(L("채팅에 “점심 김치찌개 먹었어”라고 말하면 돼요. 칼로리를 계산해서 애플 건강에 저장해요.",
                       "Just say “had kimchi stew for lunch” in chat. ARCA estimates the calories and saves them to Apple Health."))
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.mute)
                    #else
                    .font(.system(.caption, design: .rounded))
                    .foregroundStyle(.white.opacity(0.45))
                    #endif
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    /// Apple Health's own total includes food logged in other apps, so it beats
    /// ARCA's private tally when it exists.
    private var healthCalories: Double? {
        guard let value = today?.metrics.dietaryEnergyKcal, value > 0 else { return nil }
        return value
    }

    private func macroLine(_ meal: MealEntry) -> String {
        var parts = ["\(Int(meal.calories))kcal"]
        if let protein = meal.proteinGrams {
            parts.append(L("단백 \(Int(protein))g", "Protein \(Int(protein))g"))
        }
        if let carbs = meal.carbsGrams {
            parts.append(L("탄수 \(Int(carbs))g", "Carbs \(Int(carbs))g"))
        }
        if let fat = meal.fatGrams {
            parts.append(L("지방 \(Int(fat))g", "Fat \(Int(fat))g"))
        }
        return parts.joined(separator: " · ")
    }

    // MARK: - Coach

    private var coachCard: some View {
        card(L("ARCA의 조언", "ARCA’s advice"), systemImage: "sparkles") {
            VStack(alignment: .leading, spacing: ArcaSpacing.md) {
                if let coach {
                    MarkdownInlineText(coach.headline)
                        #if os(macOS)
                        .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                        #else
                        .font(.system(.callout, design: .rounded, weight: .bold))
                        #endif
                    adviceList(L("수면", "Sleep"), coach.sleepAdvice)
                    adviceList(L("몰입", "Focus"), coach.focusAdvice)
                    HStack(alignment: .top, spacing: 6) {
                        Image(systemName: "star.fill")
                            #if os(macOS)
                            .font(.caption2).foregroundStyle(ArcaTheme.link)
                            #else
                            .font(.caption2).foregroundStyle(ArcaTheme.pixel)
                            #endif
                        MarkdownInlineText(coach.oneThing)
                            #if os(macOS)
                            .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                            #else
                            .font(.system(.caption, design: .rounded, weight: .semibold))
                            #endif
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .padding(ArcaSpacing.md)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    #if os(macOS)
                    .background(ArcaTheme.link.opacity(0.10),
                                in: RoundedRectangle(cornerRadius: ArcaRadius.sm))
                    #else
                    .background(ArcaTheme.pixel.opacity(0.10),
                                in: RoundedRectangle(cornerRadius: ArcaRadius.sm))
                    #endif
                    (ArcaLanguage.isKorean
                        ? Text("\(coach.generatedAt, style: .relative) 전에 만든 조언")
                        : Text("Advice written \(coach.generatedAt, style: .relative) ago"))
                        #if os(macOS)
                        .arcaTypography(size: 12, lineHeight: 16)
                        .foregroundStyle(ArcaTheme.mute)
                        #else
                        .font(.system(size: 12, design: .rounded))
                        .foregroundStyle(.white.opacity(0.3))
                        #endif
                } else {
                    Text(L("며칠 기록이 쌓이면 수면과 몰입 시간에 대한 조언을 받을 수 있어요.",
                           "After a few days of records, you can get advice on sleep and focus time."))
                        #if os(macOS)
                        .arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(ArcaTheme.dim)
                        #else
                        .font(.system(.caption, design: .rounded))
                        .foregroundStyle(.white.opacity(0.6))
                        #endif
                        .fixedSize(horizontal: false, vertical: true)
                }

                Button {
                    Task { await vitals.runCoach() }
                } label: {
                    Label(vitals.isCoaching ? L("기록을 읽는 중이에요", "Reading your records")
                                            : L("조언 받기", "Get advice"),
                          systemImage: vitals.isCoaching ? "hourglass" : "wand.and.stars")
                        #if os(macOS)
                        .arcaTypography(size: 13, lineHeight: 16, weight: .semibold)
                        #else
                        .font(.system(.caption, design: .rounded, weight: .bold))
                        #endif
                        .padding(.horizontal, ArcaSpacing.lg)
                        .padding(.vertical, 8)
                        #if os(macOS)
                        .background(ArcaTheme.surface3, in: Capsule())
                        #else
                        .background(.white.opacity(0.10), in: Capsule())
                        #endif
                }
                .buttonStyle(.arcaPress)
                .disabled(vitals.isCoaching)
            }
        }
    }

    private func adviceList(_ title: String, _ items: [String]) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            if !items.isEmpty {
                Text(title)
                    #if os(macOS)
                    .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                    .foregroundStyle(ArcaTheme.mute)
                    #else
                    .font(.system(size: 12, weight: .bold, design: .rounded))
                    .foregroundStyle(.white.opacity(0.4))
                    #endif
                ForEach(items, id: \.self) { item in
                    HStack(alignment: .top, spacing: 6) {
                        #if os(macOS)
                        Circle().fill(ArcaTheme.mute)
                            .frame(width: 3, height: 3).padding(.top, 6)
                        #else
                        Circle().fill(.white.opacity(0.28))
                            .frame(width: 3, height: 3).padding(.top, 6)
                        #endif
                        MarkdownInlineText(item)
                            #if os(macOS)
                            .arcaTypography(size: 13, lineHeight: 18)
                            .foregroundStyle(ArcaTheme.dim)
                            #else
                            .font(.system(.caption, design: .rounded))
                            .foregroundStyle(.white.opacity(0.78))
                            #endif
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
    }

    // MARK: - Notices

    private var permissionCard: some View {
        VStack(alignment: .leading, spacing: ArcaSpacing.md) {
            Label(L("Apple 건강을 연결해주세요", "Connect Apple Health"),
                  systemImage: "heart.text.square")
                #if os(macOS)
                .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                #else
                .font(.system(.callout, design: .rounded, weight: .bold))
                #endif
            Text(L("수면, 심박, HRV, 활동으로 몰입 준비도와 스트레스를 계산해요. 데이터는 이 기기에만 있고, 맥에는 요약만 보내요.",
                   "ARCA uses sleep, heart rate, HRV and activity to work out readiness and stress. Your data stays on this device. Only a summary goes to your Mac."))
                #if os(macOS)
                .arcaTypography(size: 13, lineHeight: 18)
                .foregroundStyle(ArcaTheme.dim)
                #else
                .font(.system(.caption, design: .rounded))
                .foregroundStyle(.white.opacity(0.7))
                #endif
                .fixedSize(horizontal: false, vertical: true)
            #if os(iOS)
            Button {
                Task { await vitals.requestPermission() }
            } label: {
                Text(L("건강 연결하기", "Connect Health"))
                    .font(.system(.callout, design: .rounded, weight: .bold))
                    .padding(.horizontal, ArcaSpacing.xl)
                    .padding(.vertical, 10)
                    .background(ArcaTheme.pixel.opacity(0.9), in: Capsule())
                    .foregroundStyle(.black)
            }
            .buttonStyle(.arcaPress)
            #endif
        }
        .padding(ArcaSpacing.lg)
        .frame(maxWidth: .infinity, alignment: .leading)
        #if os(macOS)
        .background(ArcaTheme.link.opacity(0.10), in: RoundedRectangle(cornerRadius: ArcaRadius.lg))
        .overlay(RoundedRectangle(cornerRadius: ArcaRadius.lg)
            .strokeBorder(ArcaTheme.link.opacity(0.35)))
        #else
        .background(ArcaTheme.pixel.opacity(0.10), in: RoundedRectangle(cornerRadius: ArcaRadius.lg))
        .overlay(RoundedRectangle(cornerRadius: ArcaRadius.lg)
            .strokeBorder(ArcaTheme.pixel.opacity(0.35)))
        #endif
    }

    private var disabledCard: some View {
        Label(L("설정에서 바이탈을 켜면 다시 측정해요.",
                "Turn on vitals in Settings to start measuring again."),
              systemImage: "pause.circle")
            #if os(macOS)
            .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
            .foregroundStyle(ArcaTheme.o1)
            #else
            .font(.system(.caption, design: .rounded, weight: .semibold))
            .foregroundStyle(.orange)
            #endif
            .padding(ArcaSpacing.md)
            .frame(maxWidth: .infinity, alignment: .leading)
            #if os(macOS)
            .background(ArcaTheme.o1.opacity(0.10), in: RoundedRectangle(cornerRadius: ArcaRadius.md))
            #else
            .background(.orange.opacity(0.10), in: RoundedRectangle(cornerRadius: ArcaRadius.md))
            #endif
    }

    private func statusCard(_ message: String) -> some View {
        Label(message, systemImage: "exclamationmark.triangle")
            #if os(macOS)
            .arcaTypography(size: 13, lineHeight: 18)
            .foregroundStyle(ArcaTheme.o1)
            #else
            .font(.system(.caption, design: .rounded))
            .foregroundStyle(.orange)
            #endif
            .padding(ArcaSpacing.md)
            .frame(maxWidth: .infinity, alignment: .leading)
            #if os(macOS)
            .background(ArcaTheme.o1.opacity(0.08), in: RoundedRectangle(cornerRadius: ArcaRadius.md))
            #else
            .background(.orange.opacity(0.08), in: RoundedRectangle(cornerRadius: ArcaRadius.md))
            #endif
    }

    #if os(macOS)
    /// The Mac can't read Apple Health; the iPhone does and relays it. This
    /// says, in one card, whether that link is alive and what to do if not —
    /// instead of a dash with no explanation.
    private var phoneLinkCard: some View {
        let phone = DevicePresence.shared.peers.first { $0.device == "iphone" }
        let phoneSeen = phone.map { Date.now.timeIntervalSince($0.lastSeenAt) < 30 * 60 } ?? false
        let link = vitals.healthLink
        let relayed: Date? = { if case .relayed(_, let at) = link { return at }; return nil }()
        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                Image(systemName: relayed != nil ? "heart.text.square.fill" : "iphone.and.arrow.forward")
                    .arcaTypography(size: 15, lineHeight: 20)
                    .foregroundStyle(relayed != nil ? ArcaTheme.link : ArcaTheme.o1)
                VStack(alignment: .leading, spacing: 2) {
                    Text(relayed != nil ? L("Apple 건강을 연결했어요", "Apple Health connected")
                                        : L("Apple 건강은 아이폰으로 연결해요", "Apple Health connects through your iPhone"))
                        .arcaTypography(size: 16, lineHeight: 20)
                    if let relayed {
                        Text(L("아이폰에서 \(relayed.formatted(.relative(presentation: .named))) 측정했어요",
                               "Last measured on iPhone \(relayed.formatted(.relative(presentation: .named)))"))
                            .arcaTypography(size: 12, lineHeight: 16).foregroundStyle(ArcaTheme.mute)
                    } else {
                        Text(phoneSeen ? L("아이폰 ARCA와 연결했어요. 건강 데이터는 아직 오지 않았어요.",
                                           "Your iPhone's ARCA is connected. No health data has come in yet.")
                                       : L("아이폰 ARCA에서 같은 계정으로 로그인해주세요.",
                                           "Sign in to ARCA on your iPhone with this account."))
                            .arcaTypography(size: 12, lineHeight: 16).foregroundStyle(ArcaTheme.mute)
                    }
                }
                Spacer()
            }
            if relayed == nil {
                VStack(alignment: .leading, spacing: 6) {
                    stepRow(1, L("아이폰에 ARCA 설치하기 (TestFlight)", "Install ARCA on iPhone (TestFlight)"),
                            done: phoneSeen, link: URL(string: "https://testflight.apple.com/join/U78MNCxj"))
                    stepRow(2, L("아이폰 ARCA › 컨디션에서 Apple 건강 허용하기", "In iPhone ARCA › Condition, allow Apple Health"), done: false, link: nil)
                    stepRow(3, L("설정 › 계정에서 같은 계정인지 확인하기", "Check both use the same account in Settings › Account"), done: false, link: nil)
                }
                Text(L("허용하면 1분 안에 수면, 심박, HRV, 걸음, 운동 기록이 여기에 보여요.",
                       "Once allowed, sleep, heart rate, HRV, steps and workouts show up here within a minute."))
                    .arcaTypography(size: 12, lineHeight: 16).foregroundStyle(ArcaTheme.mute)
            }
        }
        .padding(ArcaSpacing.lg)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: ArcaRadius.lg))
        .overlay(RoundedRectangle(cornerRadius: ArcaRadius.lg).strokeBorder((relayed != nil ? ArcaTheme.link : ArcaTheme.o1).opacity(0.35)))
    }

    private func stepRow(_ n: Int, _ text: String, done: Bool, link: URL?) -> some View {
        HStack(spacing: 8) {
            Image(systemName: done ? "checkmark.circle.fill" : "\(n).circle")
                .arcaTypography(size: 13, lineHeight: 16)
                .foregroundStyle(done ? ArcaTheme.link : ArcaTheme.dim)
            Text(text).arcaTypography(size: 13, lineHeight: 16)
            if let link {
                Link(L("열기", "Open"), destination: link)
                    .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                    .foregroundStyle(ArcaTheme.link)
                    .arcaInteractiveCursor()
            }
            Spacer()
        }
    }
    #endif

    private var footnote: some View {
        Text(L("ARCA는 의료 기기가 아니어서 진단하지 않아요. 여기 숫자는 애플 건강의 측정값과 그걸로 계산한 지표예요.",
               "ARCA is not a medical device and doesn't diagnose. These numbers come from Apple Health and what ARCA works out from them."))
            #if os(macOS)
            .arcaTypography(size: 12, lineHeight: 16)
            .foregroundStyle(ArcaTheme.mute)
            #else
            .font(.system(size: 12, design: .rounded))
            .foregroundStyle(.white.opacity(0.28))
            #endif
            .fixedSize(horizontal: false, vertical: true)
    }

    // MARK: - Card chrome

    private func card<Content: View>(_ title: String, systemImage: String,
                                     @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: ArcaSpacing.md) {
            Label(title, systemImage: systemImage)
                #if os(macOS)
                .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                .foregroundStyle(ArcaTheme.ink)
                #else
                .font(.system(.caption, design: .rounded, weight: .bold))
                .foregroundStyle(.white.opacity(0.5))
                #endif
            content()
        }
        .padding(ArcaSpacing.lg)
        .frame(maxWidth: .infinity, alignment: .leading)
        #if os(macOS)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: ArcaRadius.lg))
        .overlay(RoundedRectangle(cornerRadius: ArcaRadius.lg)
            .strokeBorder(ArcaTheme.line))
        #else
        .background(.white.opacity(0.05), in: RoundedRectangle(cornerRadius: ArcaRadius.lg))
        .overlay(RoundedRectangle(cornerRadius: ArcaRadius.lg)
            .strokeBorder(.white.opacity(0.05)))
        #endif
    }
}
