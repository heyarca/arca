import Foundation
import Testing
@testable import ArcaVoiceKit

/// Real send through Composio, off unless ARCA_LIVE_SEND=1. Recipients are
/// pinned to the owner's own inbox and Slack self-DM; nobody else, ever.
@Suite @MainActor struct MeetingShareLiveTests {
    static let ownInbox = "me@thezonebio.com"
    nonisolated static var env: [String: String] { ProcessInfo.processInfo.environment }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["ARCA_LIVE_SEND"] == "1"))
    func approveAndSendToSelfOnly() async throws {
        let key = try #require(Self.env["ARCA_LIVE_COMPOSIO_KEY"])
        let user = try #require(Self.env["ARCA_LIVE_COMPOSIO_USER"])
        let gmail = try #require(Self.env["ARCA_LIVE_GMAIL_ACCOUNT"])
        let slackAccount = Self.env["ARCA_LIVE_SLACK_ACCOUNT"]
        let slackSelf = Self.env["ARCA_LIVE_SLACK_SELF"]
        let sender = ComposioEmailSender(apiKey: key, userId: user, connectedAccountId: gmail)
        let notes = MeetingNotes(
            title: "Arca 승인 후 보내기 테스트",
            summaryMarkdown: "아이폰에서 승인하고 보내기를 눌렀을 때 나가는 메일이에요.\n- 받는 사람: 나\n- 한 번만 보내져요",
            actionItems: [.init(text: "받은편지함에서 이 메일 확인하기", assigneeName: "Minsung Park")])

        let note = SessionNote()
        let outcome = await MeetingShare.approveAndSend(
            note: note, key: MeetingShare.idempotencyKey(uid: "live-test", title: notes.title, notes: notes),
            recipients: [Self.ownInbox], slackChannel: slackAccount == nil ? nil : slackSelf,
            email: { to in
                precondition(to == Self.ownInbox, "live test may only mail the owner")
                return try await sender.sendSummaryWithReceipt(to: to, sessionTitle: notes.title, notes: notes, date: .now)
            },
            slack: slackAccount.map { account in { channel in
                precondition(channel == slackSelf, "live test may only DM the owner")
                return try await Self.slackPost(key: key, user: user, account: account, channel: channel,
                                                text: MeetingShare.slackText(title: notes.title, notes: notes))
            } },
            relay: nil,
            persist: {})
        print("LIVE-SEND receipts: \(note.sharedReceipts ?? "none") failed: \(outcome.failed) unknown: \(outcome.unknown)")
        #expect(outcome.failed.isEmpty && outcome.unknown.isEmpty)
        #expect(note.sharedAt != nil)

        let again = await MeetingShare.approveAndSend(
            note: note, key: "live-test", recipients: [Self.ownInbox], slackChannel: nil,
            email: { _ in Issue.record("sent twice"); return nil }, slack: nil, relay: nil, persist: {})
        #expect(again.alreadySent)
    }

    /// Same slug and arguments the app's AmbientOps.execute uses.
    static func slackPost(key: String, user: String, account: String, channel: String, text: String) async throws -> String? {
        var request = URLRequest(url: URL(string: "https://backend.composio.dev/api/v3/tools/execute/SLACK_SEND_MESSAGE")!)
        request.httpMethod = "POST"
        request.setValue(key, forHTTPHeaderField: "x-api-key")
        request.setValue("application/json", forHTTPHeaderField: "content-type")
        request.httpBody = try JSONSerialization.data(withJSONObject: [
            "connected_account_id": account, "user_id": user,
            "arguments": ["channel": channel, "text": text],
        ])
        let (data, _) = try await URLSession.shared.data(for: request)
        let json = try JSONSerialization.jsonObject(with: data) as? [String: Any]
        guard json?["successful"] as? Bool == true else {
            throw ComposioEmailSender.EmailError.tool(String(data: data, encoding: .utf8) ?? "slack failed")
        }
        let payload = json?["data"] as? [String: Any]
        let ts = (payload?["ts"] as? String) ?? ((payload?["response_data"] as? [String: Any])?["ts"] as? String)
        return [ts.map { "ts \($0)" }, (json?["log_id"] as? String).map { "log \($0)" }].compactMap { $0 }.joined(separator: " ")
    }
}
