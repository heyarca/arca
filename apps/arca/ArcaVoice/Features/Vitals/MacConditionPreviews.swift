#if os(macOS) && DEBUG
import AppKit
import SwiftData
import SwiftUI

@MainActor
enum MacConditionPreviews {
    /// Run only through the sandboxed offscreen render entry point.
    static func render(to directory: URL, container: ModelContainer) {
        for scheme in [ColorScheme.light, .dark] {
            let appearance = scheme == .light ? "light" : "dark"
            MacWindowPreviews.capture(
                CompanionHomeView.preview(initialSection: .condition).modelContainer(container),
                size: NSSize(width: 1440, height: 900), scheme: scheme,
                to: directory.appendingPathComponent("mac-condition-empty-\(appearance).png"))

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
