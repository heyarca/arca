#if os(macOS) && DEBUG
import AppKit
import SwiftData
import SwiftUI
import ArcaVoiceKit

@MainActor
enum MacConditionPreviews {
    private static let recoveredLedger: FocusLedgerTrend = {
        let calendar = Calendar(identifier: .gregorian)
        let end = calendar.date(from: DateComponents(year: 2026, month: 11, day: 14, hour: 12))!
        let rows = (0..<14).map { index in
            let start = calendar.date(byAdding: .day, value: index - 13, to: end)!
            let currentWeek = index >= 7
            let session = FocusSession(startedAt: start,
                endedAt: start.addingTimeInterval(currentWeek ? 45 * 60 : 30 * 60), source: "zone",
                handledCount: currentWeek ? 2 : 1, interruptedCount: index.isMultiple(of: 3) ? 1 : 0)
            return DailyVitals(day: VitalsFormat.dayKey(for: start, calendar: calendar), updatedAt: start,
                               device: "mac", focusSessions: [session])
        }
        return FocusLedgerBuilder.trend(days: rows, loopsClosedCurrent: 5, loopsClosedPrevious: 3)
    }()

    /// Run only through the sandboxed offscreen render entry point.
    static func render(to directory: URL, container: ModelContainer) {
        for scheme in [ColorScheme.light, .dark] {
            let appearance = scheme == .light ? "light" : "dark"
            MacWindowPreviews.capture(
                CompanionHomeView.preview(initialSection: .condition).modelContainer(container),
                size: NSSize(width: 1440, height: 900), scheme: scheme,
                to: directory.appendingPathComponent("mac-condition-empty-\(appearance).png"))
            VitalsEngine.withPreviewLedger(recoveredLedger) {
                MacWindowPreviews.capture(
                    CompanionHomeView.preview(initialSection: .condition).modelContainer(container),
                    size: NSSize(width: 1440, height: 900), scheme: scheme,
                    to: directory.appendingPathComponent("mac-condition-recovered-\(appearance).png"))
                MacWindowPreviews.capture(
                    RecoveredTimeCard().padding(20).frame(width: 680, height: 280).background(ArcaTheme.bg),
                    size: NSSize(width: 680, height: 280), scheme: scheme,
                    to: directory.appendingPathComponent("mac-condition-recovered-card-\(appearance).png"))
            }

            for state in ["empty", "populated", "long-ko"] {
                MacWindowPreviews.capture(participants(state: state),
                    size: NSSize(width: 620, height: 420), scheme: scheme,
                    to: directory.appendingPathComponent("mac-participants-\(state)-\(appearance).png"))
            }
            for populated in [false, true] {
                MacWindowPreviews.capture(zoneReport(populated: populated),
                    size: NSSize(width: 560, height: 560), scheme: scheme,
                    to: directory.appendingPathComponent("mac-zone-\(populated ? "populated" : "empty")-\(appearance).png"))
            }
        }
        for scheme in [ColorScheme.light, .dark] {
            let appearance = scheme == .light ? "light" : "dark"
            for populated in [false, true] {
                MacWindowPreviews.capture(
                    VitalsView.previewControls(day: populated ? controlsDay : nil,
                        message: populated ? "Fictional error: the latest health update could not be read. Try again after your iPhone reconnects." : nil)
                        .environment(\.locale, Locale(identifier: "en_US")),
                    size: NSSize(width: 480, height: 800), scheme: scheme,
                    to: directory.appendingPathComponent("mac-condition-controls-\(populated ? "long-error" : "empty")-narrow-\(appearance).png"))
            }
            MacWindowPreviews.capture(
                VitalsView.previewControls(day: controlsDay, message: nil)
                    .environment(\.locale, Locale(identifier: "ko_KR")),
                size: NSSize(width: 480, height: 800), scheme: scheme,
                to: directory.appendingPathComponent("mac-condition-controls-ko-time-narrow-\(appearance).png"))
        }
        MacMemoryFixtures.renderNarrow(to: directory)
    }

    private static var controlsDay: DailyVitals {
        let calendar = Calendar(identifier: .gregorian)
        let morning = calendar.date(from: DateComponents(year: 2026, month: 11, day: 14, hour: 11, minute: 59))!
        return DailyVitals(day: "2026-11-14", updatedAt: morning, device: "mac", meals: [
            MealEntry(at: morning, label: "Fictional lunch with a long meal description for a narrow card", calories: 540,
                      proteinGrams: 24, carbsGrams: 60, fatGrams: 22, loggedBy: "mac"),
            MealEntry(at: morning.addingTimeInterval(12 * 3600), label: "Fictional late snack", calories: 180,
                      writtenToHealth: true, loggedBy: "iphone")
        ])
    }

    static func participants(state: String) -> some View {
        let prep = ParticipantPrep()
        if state == "populated" {
            prep.draft = "Fictional Juniper, Fictional Rowan, Fictional Sage"
            prep.commitDraft()
        } else if state == "long-ko" {
            prep.draft = "가상의 김하늘, 가상의 이봄, 가상의 오여름, Fictional Juniper with a long display name"
            prep.commitDraft()
        }
        return ParticipantPrepView(prep: prep,
            meetingLabel: state == "long-ko"
                ? "가상의 다음 분기 고객 인터뷰와 제품 요구 사항 검토"
                : "Fictional Juniper review",
            ownerName: "Fictional Alex", onStart: {}, onCancel: {})
    }

    static func zoneReport(populated: Bool) -> some View {
        let zone = ZoneEngine()
        if populated { zone.seedDemoReport() }
        return ZoneReportView(zone: zone)
    }
}
#endif
