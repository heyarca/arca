#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

@MainActor
enum MacActionsPreviews {
    static func render(to dir: URL) {
        let (container, seeds) = ActionsCraftPreviews.seeded(sent: false)
        for scheme in [ColorScheme.light, .dark] {
            MacWindowPreviews.capture(HStack(spacing: 0) {
                CompanionTodoRail().frame(width: 300)
                ActionsReviewScreen(subject: .proposal(seeds.kimProposal), onSent: { _ in })
            }.modelContainer(container), size: NSSize(width: 1208, height: 900), scheme: scheme,
                to: dir.appendingPathComponent("mac-actions-baseline-\(scheme == .light ? "light" : "dark").png"))
        }
    }
}
#endif
