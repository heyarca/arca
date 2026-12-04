import Foundation
import ArcaVoiceCore
import Store

/// "Approve, then send": finished notes go to other people only after one
/// explicit tap, and each meeting goes out at most once — across retries,
/// relaunches, and the other device approving the same meeting.
public enum MeetingShare {
    public struct Receipt: Sendable, Equatable {
        public var target: String
        public var id: String?
        public var error: String?
        public var ok: Bool { error == nil }
    }

    public struct Outcome: Sendable, Equatable {
        public var receipts: [Receipt]
        /// Someone (this device earlier, or another one) already sent it.
        public var alreadySent: Bool
        public var sent: [Receipt] { receipts.filter(\.ok) }
        public var failed: [Receipt] { receipts.filter { !$0.ok } }
    }

    /// The owner first, then everyone known from the meeting, de-duplicated
    /// case-insensitively. Anything without an "@" isn't an address.
    public static func prefillRecipients(owner: String?, attendees: [String?]) -> [String] {
        ComposioEmailSender.normalizedRecipients(([owner] + attendees).compactMap { raw in
            guard let email = raw?.trimmingCharacters(in: .whitespacesAndNewlines),
                  email.contains("@"), !email.hasPrefix("@"), !email.hasSuffix("@") else { return nil }
            return email
        })
    }

    /// Slack has no HTML; keep it to the title, the edited summary, and the to-dos.
    public static func slackText(title: String, notes: MeetingNotes) -> String {
        var lines = ["*📝 \(notes.title.isEmpty ? title : notes.title)*", "", notes.summaryMarkdown]
        if !notes.actionItems.isEmpty {
            lines += ["", L("*할 일*", "*Action items*")]
            lines += notes.actionItems.map { item in
                "• " + item.text + (item.assigneeName.map { " · \($0)" } ?? "")
            }
        }
        return lines.joined(separator: "\n")
    }

    /// Claims the note, sends, and records what actually went out.
    ///
    /// The claim (`sharedAt`) is written and persisted before the first send,
    /// so a second tap, a relaunch mid-send, or a relayed copy sees it and
    /// stops. Only when every target failed is the claim released for a retry.
    @MainActor
    public static func approveAndSend(
        note: SessionNote,
        recipients: [String],
        slackChannel: String?,
        email: (String) async throws -> String?,
        slack: ((String) async throws -> String?)?,
        persist: () -> Void,
        now: Date = .now
    ) async -> Outcome {
        guard note.sharedAt == nil else { return Outcome(receipts: [], alreadySent: true) }
        note.sharedAt = now
        note.sharedTo = nil
        persist()

        var receipts: [Receipt] = []
        for recipient in ComposioEmailSender.normalizedRecipients(recipients) {
            do { receipts.append(Receipt(target: recipient, id: try await email(recipient))) }
            catch { receipts.append(Receipt(target: recipient, error: error.localizedDescription)) }
        }
        let channel = slackChannel?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        var slackOK = false
        if !channel.isEmpty, let slack {
            do {
                receipts.append(Receipt(target: channel, id: try await slack(channel)))
                slackOK = true
            } catch {
                receipts.append(Receipt(target: channel, error: error.localizedDescription))
            }
        }

        let outcome = Outcome(receipts: receipts, alreadySent: false)
        if outcome.sent.isEmpty {
            note.sharedAt = nil
        } else {
            note.sharedTo = outcome.sent.filter { $0.target != channel || !slackOK }
                .map(\.target).joined(separator: ", ")
            note.sharedSlackChannel = slackOK ? channel : nil
            note.sharedReceipts = outcome.sent.map { r in
                "\(r.target == channel && slackOK ? "slack" : "gmail"):\(r.target)=\(r.id ?? "-")"
            }.joined(separator: "; ")
        }
        persist()
        return outcome
    }
}
