#if DEBUG && os(macOS)
import AppKit
import SwiftUI
import SwiftData
import ArcaVoiceKit

@MainActor
enum MacActionDialogPreviews {
    private static var containers: [ModelContainer] = []

    static func render(to directory: URL) {
        let (container, _) = ActionsCraftPreviews.seeded(sent: false)
        containers.append(container)
        let proposal = ActionProposal(kind: "calendar", source: "paste", sender: "Rowan",
            subject: "Fictional planning conversation",
            summary: "Review the fictional planning schedule with the team before the next milestone.",
            question: "Add the planning conversation and leave enough time to review the agenda beforehand?",
            payloadJSON: "{}")
        proposal.stateRaw = "failed"
        proposal.note = "Fictional failure: the calendar could not be reached. Nothing was added. Check the connection before trying again."
        let task = ActionProposal(kind: "task", source: "paste", sender: "Rowan",
            subject: "Fictional review", summary: "Review the fictional agenda.",
            question: "Add a review task?", payloadJSON: "{}")
        let calendar = ActionProposal(kind: "calendar", source: "paste", sender: "Rowan",
            subject: "Fictional calendar meeting", summary: "Review the fictional planning agenda.",
            question: "Add the planning conversation?",
            payloadJSON: #"{"start":"2026-11-18T14:00:00Z","durationMinutes":45,"location":"Fictional Juniper planning room on the third floor, beside the north entrance"}"#)
        container.mainContext.insert(calendar)
        container.mainContext.insert(proposal)
        container.mainContext.insert(task)
        container.mainContext.processPendingChanges()
        let longMessage = Array(repeating: "Fictional message for layout review. Please review the planning agenda and share feedback before the next meeting.", count: 12).joined(separator: "\n\n")

        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            func capture<V: View>(_ name: String, _ view: V, width: CGFloat = 420, height: CGFloat = 620,
                                  native: Bool = false) {
                MacWindowPreviews.capture(view.modelContainer(container)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .background(ArcaTheme.bg),
                    size: NSSize(width: width, height: height), scheme: scheme,
                    settleNativeLayout: native,
                    to: directory.appendingPathComponent("mac-action-dialog-\(name)-\(suffix).png"))
            }
            capture("paste-empty", MacPasteMessageContent(pasted: .constant(""), working: false, error: nil,
                refresh: {}, close: {}, propose: {}), height: 480, native: true)
            capture("paste-long-error", MacPasteMessageContent(pasted: .constant(longMessage), working: false,
                error: "Fictional error: no proposal was created. Review the message and try again.",
                refresh: {}, close: {}, propose: {}), height: 560, native: true)
            capture("paste-busy", MacPasteMessageContent(pasted: .constant("Fictional planning message."),
                working: true, error: nil, refresh: {}, close: {}, propose: {}), height: 480, native: true)
            capture("calendar-empty-narrow", MacCalendarConnectContent(appleActive: false, appleCanRead: false,
                googleActive: false, googleConnected: false, working: false, note: nil,
                connectApple: {}, connectGoogle: {}, done: {}), width: 380)
            capture("calendar-error", MacCalendarConnectContent(appleActive: false, appleCanRead: false,
                googleActive: false, googleConnected: false, working: false,
                note: "Fictional permission refusal. Calendar access was not granted. No event was created.",
                connectApple: {}, connectGoogle: {}, done: {}), height: 580)
            capture("calendar-linked-busy", MacCalendarConnectContent(appleActive: true, appleCanRead: true,
                googleActive: false, googleConnected: true, working: true, note: nil,
                connectApple: {}, connectGoogle: {}, done: {}))
            capture("proposal-revision-error-narrow", ProposalCard.preview(proposal: proposal,
                instruction: "Move the fictional conversation to the following afternoon.")
                .padding(16), width: 380, native: true)
            capture("proposal-calendar-details-narrow", ProposalCard(proposal: calendar).padding(16), width: 380)
            capture("proposal-revision-empty", ProposalCard.preview(proposal: task).padding(16), width: 380, native: true)
            capture("proposal-busy", ProposalCard.preview(proposal: task,
                instruction: "Keep the fictional agenda.", busy: true).padding(16), width: 380, native: true)
        }
    }
}
#endif
