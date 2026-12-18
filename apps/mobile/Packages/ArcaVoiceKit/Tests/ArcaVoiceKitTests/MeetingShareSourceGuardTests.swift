import Foundation
import Testing

/// The app target isn't importable from this package, so these read its
/// source: the only code allowed to mail meeting notes is `MeetingShareSend`,
/// and nothing mails them after a meeting without an approval.
@Suite struct MeetingShareSourceGuardTests {
    static let app: URL = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("ArcaVoice")

    static func source(_ path: String) throws -> String {
        try String(contentsOf: app.appendingPathComponent(path), encoding: .utf8)
    }

    @Test func finalPassNoLongerMailsNotesOnItsOwn() throws {
        let runner = try Self.source("App/FinalPassRunner.swift")
        #expect(!runner.contains("autoSendEmailIfEnabled"))
        #expect(!runner.contains("ComposioEmailSender"))
        #expect(!runner.contains("sendSummary(to:"))
        #expect(!runner.contains("summaryEmailedAt = "))
        let settings = try Self.source("Features/Settings/SettingsView.swift")
        #expect(!settings.contains("autoEmailSummary"))
    }

    @Test func recipientsSheetAndQuickSendGoThroughMeetingShare() throws {
        let detail = try Self.source("Features/Sessions/SessionDetailView.swift")
        #expect(!detail.contains("sendSummary("), "direct summary sends bypass the claim")
        #expect(!detail.contains("ComposioEmailSender.fromArcaConfig"))
        let sheet = try #require(detail.range(of: "private struct EmailMinutesSheet")).lowerBound
        let sheetBody = detail[sheet...]
        #expect(sheetBody.contains("MeetingShareSend.approve("))
        let quick = try #require(detail.range(of: "private func sendNow()")).lowerBound
        #expect(detail[quick...].prefix(800).contains("MeetingShareSend.approve("))

        let card = try Self.source("Features/Sessions/ApproveSendCard.swift")
        #expect(card.contains("MeetingShare.approveAndSend("))
        #expect(card.contains("relay: RelaySync.shared.shareGate(for: session)"))
    }

    @Test func relayClaimKeepsTheRemoteCopyAndAddsOnlyTheShareFields() throws {
        let relay = try Self.source("App/RelaySync.swift")
        let gate = try #require(relay.range(of: "func shareGate(for session")).lowerBound
        let body = relay[gate...]
        #expect(body.contains("var wire = state.remote ?? SessionWire(state.session)"))
        #expect(body.contains("sha: state.sha"), "the claim must be a compare-and-swap on the sha just pulled")
    }
}
