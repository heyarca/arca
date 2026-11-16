import SwiftUI
import ArcaVoiceKit
#if os(iOS)
import UIKit
#endif

/// What ARCA already did about an inbound, and what it will do next — under
/// every card that came from one. ✓ only for steps whose call succeeded.
/// A failed step reads "· 다시 시도" and re-runs on tap; a missing calendar
/// opens the one-screen 캘린더 연결 and re-runs when it closes.
struct PlanStepList: View {
    let steps: [PlanStep]
    #if os(macOS)
    var adaptiveStyle = false
    #endif
    /// Runs the plan again (idempotent: done steps are skipped).
    let rerun: () async -> Void

    @Environment(\.openURL) private var openURL
    @State private var showCalendarConnect = false
    @State private var working = false

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            ForEach(ActionPlan.ordered(steps)) { step in
                row(step)
            }
        }
        .sheet(isPresented: $showCalendarConnect, onDismiss: { retry() }) {
            #if os(macOS)
            NavigationStack { CalendarConnectView() }.background(ArcaTheme.bg)
            #else
            NavigationStack { CalendarConnectView() }.arcaLegacyDark()
            #endif
        }
    }

    private func row(_ step: PlanStep) -> some View {
        let korean = ArcaLanguage.isKorean
        let canAct = isTappable(step) && !working
        let label = HStack(alignment: .firstTextBaseline, spacing: 6) {
            icon(step)
                .font(.caption)
                .frame(width: 14)
                .accessibilityHidden(true)
            #if os(macOS)
            if adaptiveStyle {
                (stepText(step, korean: korean)
                    .foregroundStyle(step.status == .done ? ArcaTheme.ink : ArcaTheme.dim)
                 + Text(step.actionLabel(korean: korean).map { " · \($0)" } ?? "")
                    .foregroundStyle(ArcaTheme.o1)
                    .fontWeight(.bold))
                    .arcaTypography(size: 13, lineHeight: 16)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                (stepText(step, korean: korean)
                    .foregroundStyle(step.status == .done ? AnyShapeStyle(.primary.opacity(0.9)) : AnyShapeStyle(.secondary))
                 + Text(step.actionLabel(korean: korean).map { " · \($0)" } ?? "")
                    .foregroundStyle(ArcaSkins.current.mid)
                    .fontWeight(.bold))
                    .font(.caption)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
            }
            #else
            (stepText(step, korean: korean)
                .foregroundStyle(step.status == .done ? ArcaTheme.ink : ArcaTheme.dim)
             + Text(step.actionLabel(korean: korean).map { " · \($0)" } ?? "")
                .foregroundStyle(ArcaTheme.o1)
                .fontWeight(.bold))
                .arcaTypography(size: 13, lineHeight: 16)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
            #endif
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())

        return Group {
            if canAct {
                Button { tap(step) } label: { label }
                    .buttonStyle(.plain)
                    #if os(macOS)
                    .arcaInteractiveCursor()
                    #endif
                    .accessibilityLabel(spokenLabel(step, korean: korean))
            } else {
                label
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(spokenLabel(step, korean: korean))
                    .accessibilityAddTraits(.isStaticText)
            }
        }
        .allowsHitTesting(canAct)
    }

    private func stepText(_ step: PlanStep, korean: Bool) -> Text {
        // Only skipped-step explanations can be generated prose. Other labels
        // are app status sentences and may embed literal task titles or items.
        if step.status == .skipped, step.kind != .reply, let reason = step.skipReason {
            return Text(MarkdownInlineText.attributed(reason, tint: ArcaTheme.link, allowsLinks: false))
        }
        return Text(step.label(korean: korean))
    }

    private func spokenLabel(_ step: PlanStep, korean: Bool) -> String {
        if step.status == .skipped, step.kind != .reply, let reason = step.skipReason {
            return String(MarkdownInlineParser.compact(reason).characters)
        }
        return step.label(korean: korean)
    }

    @ViewBuilder
    private func icon(_ step: PlanStep) -> some View {
        #if os(macOS)
        if adaptiveStyle {
            switch step.status {
            case .done where step.kind == .followup:
                Image(systemName: "clock").foregroundStyle(ArcaTheme.dim)
            case .done:
                Image(systemName: "checkmark.circle.fill").foregroundStyle(ArcaTheme.live)
            case .running:
                ProgressView().controlSize(.mini)
            case .failed:
                Image(systemName: "exclamationmark.circle.fill").foregroundStyle(ArcaTheme.o1)
            case .needsConnection:
                Image(systemName: "link.circle").foregroundStyle(ArcaTheme.link)
            case .skipped:
                Image(systemName: "minus.circle").foregroundStyle(ArcaTheme.mute)
            case .planned:
                Image(systemName: "circle").foregroundStyle(ArcaTheme.mute)
            }
        } else {
            switch step.status {
            case .done where step.kind == .followup:
                Image(systemName: "clock").foregroundStyle(.secondary)
            case .done:
                Image(systemName: "checkmark.circle.fill").foregroundStyle(Color.green)
            case .running:
                ProgressView().controlSize(.mini)
            case .failed:
                Image(systemName: "exclamationmark.circle.fill").foregroundStyle(.orange)
            case .needsConnection:
                Image(systemName: "link.circle").foregroundStyle(ArcaSkins.current.mid)
            case .skipped:
                Image(systemName: "minus.circle").foregroundStyle(.secondary.opacity(0.6))
            case .planned:
                Image(systemName: "circle").foregroundStyle(.secondary)
            }
        }
        #else
        switch step.status {
        case .done where step.kind == .followup:
            Image(systemName: "clock").foregroundStyle(.secondary)
        case .done:
            Image(systemName: "checkmark.circle.fill").foregroundStyle(Color.green)
        case .running:
            ProgressView().controlSize(.mini)
        case .failed:
            Image(systemName: "exclamationmark.circle.fill").foregroundStyle(.orange)
        case .needsConnection:
            Image(systemName: "link.circle").foregroundStyle(ArcaSkins.current.mid)
        case .skipped:
            Image(systemName: "minus.circle").foregroundStyle(.secondary.opacity(0.6))
        case .planned:
            Image(systemName: "circle").foregroundStyle(.secondary)
        }
        #endif
    }

    private func isTappable(_ step: PlanStep) -> Bool {
        switch step.status {
        case .done: return step.link != nil
        case .failed: return step.isInternal
        case .needsConnection: return true
        default: return false
        }
    }

    private func tap(_ step: PlanStep) {
        switch step.status {
        case .done:
            if let link = step.link, let url = URL(string: link) { openURL(url) }
        case .failed:
            retry()
        case .needsConnection where step.kind == .calendar:
            showCalendarConnect = true
        case .needsConnection:
            #if os(iOS)
            if let url = URL(string: UIApplication.openNotificationSettingsURLString) { openURL(url) }
            #endif
        default:
            break
        }
    }

    private func retry() {
        guard !working else { return }
        working = true
        Task { @MainActor in
            await rerun()
            working = false
        }
    }
}

/// Settings → 연결 → 캘린더: one screen, one job. iPhone Calendar (full
/// access, so ARCA can also read the day and not double-book) or Google
/// Calendar through Composio.
struct CalendarConnectView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var connection = CalendarConnection.shared
    @State private var hub = ConnectorHub()
    @State private var working = false
    @State private var note: String?

    var body: some View {
        #if os(macOS)
        MacCalendarConnectContent(
            appleActive: connection.provider == .apple && connection.appleConnected,
            appleCanRead: connection.appleCanRead,
            googleActive: connection.provider == .google && connection.googleConnected,
            googleConnected: connection.googleConnected,
            working: working, note: note,
            connectApple: {
                working = true
                let granted = await connection.connectApple()
                working = false
                note = granted ? nil : L("설정 > ARCA > 캘린더에서 '전체 접근'을 켜주세요.",
                                         "Turn on Full Access in Settings > ARCA > Calendars.")
            }, connectGoogle: {
                if connection.googleConnected { connection.useGoogle(); return }
                await connectGoogle()
            }, done: { dismiss() })
            .task { await connection.refresh() }
        #else
        VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 8) {
                Text(L("캘린더를 연결해주세요", "Connect your calendar"))
                    .font(.title2.weight(.bold))
                Text(L("메일에 온 일정은 묻지 않고 바로 넣어둘게요. 이미 있는 일정은 겹쳐 넣지 않아요.",
                       "Dates from your mail go straight in, no questions. Events you already have are never added twice."))
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }

            option(symbol: "calendar", title: L("아이폰 캘린더", "iPhone Calendar"),
                   detail: L("이 기기의 캘린더에 넣고, 겹치는 일정이 있는지 읽어요.",
                             "Adds to this device's calendar and checks it for overlaps."),
                   active: connection.provider == .apple && connection.appleConnected,
                   cta: connection.appleCanRead ? L("이걸로 쓸게요", "Use this") : L("연결하기", "Connect")) {
                working = true
                let granted = await connection.connectApple()
                working = false
                note = granted ? nil : L("설정 > ARCA > 캘린더에서 '전체 접근'을 켜주세요.",
                                         "Turn on Full Access in Settings > ARCA > Calendars.")
            }

            option(symbol: "g.circle.fill", title: L("Google 캘린더", "Google Calendar"),
                   detail: L("Google 계정의 기본 캘린더에 넣어요.", "Adds to your Google account's primary calendar."),
                   active: connection.provider == .google && connection.googleConnected,
                   cta: connection.googleConnected ? L("이걸로 쓸게요", "Use this") : L("Google 연결하기", "Connect Google")) {
                if connection.googleConnected { connection.useGoogle(); return }
                await connectGoogle()
            }

            if let note {
                #if os(macOS)
                Text(note).font(.caption).foregroundStyle(ArcaTheme.o1)
                    .fixedSize(horizontal: false, vertical: true)
                #else
                Text(note).font(.caption).foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true)
                #endif
            }
            Spacer()
            Button(L("완료", "Done")) { dismiss() }
                .buttonStyle(.arcaPrimary)
                .frame(maxWidth: .infinity)
        }
        .padding(20)
        .navigationTitle(L("캘린더", "Calendar"))
        .task { await connection.refresh() }
        #endif
    }

    private func option(symbol: String, title: String, detail: String, active: Bool, cta: String,
                        action: @escaping () async -> Void) -> some View {
        HStack(alignment: .center, spacing: 12) {
            Image(systemName: symbol)
                .font(.title2)
                .foregroundStyle(ArcaSkins.current.mid)
                .frame(width: 32)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.headline)
                Text(detail).font(.caption).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 8)
            if active {
                Label(L("연결됨", "Connected"), systemImage: "checkmark.circle.fill")
                    .font(.caption.weight(.bold))
                    #if os(macOS)
                    .foregroundStyle(ArcaTheme.link)
                    #else
                    .foregroundStyle(Color.green)
                    #endif
            } else {
                Button {
                    Task { await action() }
                } label: {
                    Text(cta)
                        .font(.caption.weight(.bold))
                        .padding(.horizontal, 12).padding(.vertical, 7)
                        .background(ArcaSkins.current.mid, in: Capsule())
                        .foregroundStyle(.white)
                }
                .buttonStyle(.arcaPress)
                .disabled(working)
            }
        }
        .padding(14)
        #if os(macOS)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 14))
        .overlay(RoundedRectangle(cornerRadius: 14)
            .strokeBorder(active ? SettingsStatusColor.success.opacity(0.5) : ArcaTheme.line))
        #else
        .background(.white.opacity(active ? 0.09 : 0.05), in: RoundedRectangle(cornerRadius: 14))
        .overlay(RoundedRectangle(cornerRadius: 14)
            .strokeBorder(active ? Color.green.opacity(0.5) : .white.opacity(0.08)))
        #endif
    }

    private func connectGoogle() async {
        working = true
        defer { working = false }
        do {
            let url = try await hub.connectURL(for: "GOOGLECALENDAR")
            openURL(url)
            // OAuth finishes in the browser; poll until the account shows up.
            for _ in 0..<60 {
                try? await Task.sleep(for: .seconds(3))
                await connection.refresh()
                if connection.googleConnected { connection.useGoogle(); note = nil; return }
            }
            note = L("Google 연결을 끝내지 못했어요. 다시 눌러주세요.", "Google didn't finish connecting. Tap again.")
        } catch {
            note = UserFacingError.message(for: error)
        }
    }
}

#if os(macOS)
struct MacCalendarConnectContent: View {
    var appleActive: Bool
    var appleCanRead: Bool
    var googleActive: Bool
    var googleConnected: Bool
    var working: Bool
    var note: String?
    var connectApple: () async -> Void
    var connectGoogle: () async -> Void
    var done: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            Text(L("캘린더를 연결해주세요", "Connect your calendar"))
                .arcaTypography(size: 22, lineHeight: 28, weight: .semibold, tracking: -0.22)
            Text(L("메일에 온 일정은 묻지 않고 바로 넣어둘게요. 이미 있는 일정은 겹쳐 넣지 않아요.",
                   "Dates from your mail go straight in, no questions. Events you already have are never added twice."))
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .foregroundStyle(ArcaTheme.dim)
                .fixedSize(horizontal: false, vertical: true)

            option(symbol: "calendar", title: L("아이폰 캘린더", "iPhone Calendar"),
                   detail: L("이 기기의 캘린더에 넣고, 겹치는 일정이 있는지 읽어요.",
                             "Adds to this device's calendar and checks it for overlaps."),
                   active: appleActive,
                   cta: appleCanRead ? L("이걸로 쓸게요", "Use this") : L("연결하기", "Connect"),
                   action: connectApple)
            option(symbol: "g.circle.fill", title: L("Google 캘린더", "Google Calendar"),
                   detail: L("Google 계정의 기본 캘린더에 넣어요.", "Adds to your Google account's primary calendar."),
                   active: googleActive,
                   cta: googleConnected ? L("이걸로 쓸게요", "Use this") : L("Google 연결하기", "Connect Google"),
                   action: connectGoogle)

            if working { ProgressView().controlSize(.small) }
            if let note {
                Text(note)
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.o1)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Button(action: done) {
                Text(L("완료", "Done")).frame(maxWidth: .infinity)
            }
            .buttonStyle(MacActionDialogButtonStyle(prominent: true))
        }
        .padding(20)
        .frame(minWidth: 380, idealWidth: 460, maxWidth: 520)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
    }

    private func option(symbol: String, title: String, detail: String, active: Bool, cta: String,
                        action: @escaping () async -> Void) -> some View {
        ArcaInfoCard(maxWidth: .infinity) {
            HStack(spacing: 10) {
                Image(systemName: symbol)
                    .font(.system(size: 22, weight: .medium))
                    .foregroundStyle(ArcaTheme.link)
                Text(title).arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
            }
            Text(detail)
                .arcaTypography(size: 13, lineHeight: 18)
                .foregroundStyle(ArcaTheme.dim)
                .fixedSize(horizontal: false, vertical: true)
            if active {
                Label(L("연결됨", "Connected"), systemImage: "checkmark.circle.fill")
                    .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                    .foregroundStyle(SettingsStatusColor.success)
            } else {
                Button(cta) { Task { await action() } }
                    .buttonStyle(MacActionDialogButtonStyle())
                    .disabled(working)
            }
        }
    }
}
#endif
