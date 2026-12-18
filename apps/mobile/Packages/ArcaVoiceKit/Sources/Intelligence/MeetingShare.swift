import CryptoKit
import Foundation
import ArcaVoiceCore
import Store

/// "Approve, then send": finished notes go to other people only after one
/// explicit tap. A target recorded as sent is never retried, and uncertain
/// deliveries require reconciliation or explicit duplicate-risk approval.
///
/// This is the only path that mails or posts meeting notes. The approve card
/// (iPhone), the recipients sheet and the Mac's "send to me" all land here.
public enum MeetingShare {
    public typealias Ledger = MeetingShareLedger

    /// Deterministic per meeting and content: the meeting's uid plus a hash of
    /// exactly what would be mailed.
    public static func idempotencyKey(uid: String, title: String, notes: MeetingNotes) -> String {
        let body = [title, notes.title, notes.summaryMarkdown]
            + notes.actionItems.map { $0.text + "|" + ($0.assigneeName ?? "") }
        let hash = SHA256.hash(data: Data(body.joined(separator: "\n").utf8))
            .prefix(8).map { String(format: "%02x", $0) }.joined()
        return "\(uid)#\(hash)"
    }

    // MARK: - Results

    public struct Receipt: Sendable, Equatable {
        public var target: String
        public var id: String?
        public var error: String?
        public var state: Ledger.State
        public var ok: Bool { state == .sent }
    }

    public struct Outcome: Sendable, Equatable {
        public var receipts: [Receipt]
        /// Someone (this device earlier, or another one) already sent it.
        public var alreadySent: Bool
        /// Nothing was sent: a bad address, the relay couldn't be checked, or
        /// the claim couldn't be saved.
        public var blocked: String?
        /// Sends happened but the record of them couldn't be saved.
        public var saveError: String?
        public var sent: [Receipt] { receipts.filter(\.ok) }
        public var failed: [Receipt] { receipts.filter { $0.state == .failed } }
        public var unknown: [Receipt] { receipts.filter { $0.state == .unknown } }

        public static func blocked(_ reason: String) -> Outcome {
            Outcome(receipts: [], alreadySent: false, blocked: reason)
        }
    }

    /// The other devices' view of this meeting, through the relay.
    ///
    /// The claim is a compare-and-swap on the meeting's relay file: the push
    /// carries the blob sha the re-pull saw, so if another device wrote in
    /// between, GitHub answers 409/422 and we stop before sending.
    ///
    /// ponytail: client-side claim, not a lock. Still open: a device with no
    /// relay configured (or still on a build without this gate) never sees the
    /// claim, and the claim only covers this file's history, not a server-side
    /// "one send per uid". Upgrade path: an Arca Cloud claim endpoint
    /// (insert-if-absent on uid+key) called right before Composio.
    public struct RelayGate: Sendable {
        public struct Remote: Sendable {
            public var sharedAt: Date?
            public var sharedTo: String?
            public var sharedSlackChannel: String?
            public var sharedReceipts: String?
            public var needsReconciliation: Bool
            public init(sharedAt: Date?, sharedTo: String? = nil, sharedSlackChannel: String? = nil,
                        sharedReceipts: String? = nil, needsReconciliation: Bool = false) {
                self.sharedAt = sharedAt
                self.sharedTo = sharedTo
                self.sharedSlackChannel = sharedSlackChannel
                self.sharedReceipts = sharedReceipts
                self.needsReconciliation = needsReconciliation
            }
        }

        /// Re-pulls this meeting's relay record (nil = no record yet).
        public var latest: @MainActor @Sendable () async throws -> Remote?
        /// Pushes the local claim against the record `latest` saw; throws on
        /// a conflict (someone wrote in between).
        public var pushClaim: @MainActor @Sendable () async throws -> Void

        public init(latest: @escaping @MainActor @Sendable () async throws -> Remote?,
                    pushClaim: @escaping @MainActor @Sendable () async throws -> Void) {
            self.latest = latest
            self.pushClaim = pushClaim
        }
    }

    // MARK: - Recipients

    /// One plain `local@domain` address, nothing else: no display name, no
    /// list, no whitespace or control characters (a CR/LF here is a header
    /// injection waiting for a transport that builds raw MIME).
    public static func isPlainAddress(_ raw: String) -> Bool {
        guard !raw.isEmpty, raw.count <= 254,
              raw.unicodeScalars.allSatisfy({ $0.isASCII && $0.value > 0x20 && $0.value != 0x7f }) else { return false }
        let parts = raw.split(separator: "@", omittingEmptySubsequences: false)
        guard parts.count == 2 else { return false }
        let local = parts[0], domain = parts[1]
        let localAllowed = CharacterSet(charactersIn:
            "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.!#$%&'*+/=?^_`{|}~-")
        guard (1...64).contains(local.count), !local.hasPrefix("."), !local.hasSuffix("."),
              !local.contains(".."), local.unicodeScalars.allSatisfy(localAllowed.contains) else { return false }
        let labels = domain.split(separator: ".", omittingEmptySubsequences: false)
        let labelAllowed = CharacterSet(charactersIn:
            "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-")
        return labels.count >= 2 && labels.allSatisfy { label in
            (1...63).contains(label.count) && !label.hasPrefix("-") && !label.hasSuffix("-")
                && label.unicodeScalars.allSatisfy(labelAllowed.contains)
        }
    }

    /// Spaces around a typed address are forgiven; everything else must be
    /// exactly one plain address.
    public static func cleanAddress(_ raw: String) -> String? {
        let trimmed = raw.trimmingCharacters(in: CharacterSet(charactersIn: " "))
        return isPlainAddress(trimmed) ? trimmed : nil
    }

    public struct Candidate: Sendable, Equatable, Identifiable {
        public enum Source: Sendable, Equatable { case owner, confirmed, suggested }
        public var email: String
        public var source: Source
        public var id: String { email.lowercased() }
        /// Checked when the card opens. Only you and the addresses entered for
        /// this meeting are; a name match or a calendar invite is a suggestion.
        public var preselected: Bool { source != .suggested }
    }

    /// The owner first, then addresses entered for this meeting (preselected),
    /// then suggestions — remembered-by-name speakers and calendar invitees —
    /// left unchecked. De-duplicated case-insensitively, the stronger source
    /// wins; anything that isn't one plain address is dropped.
    public static func recipientCandidates(owner: String?, confirmed: [String?],
                                           suggested: [String?]) -> [Candidate] {
        var output: [Candidate] = []
        var index: [String: Int] = [:]
        func add(_ raw: String?, _ source: Candidate.Source) {
            guard let raw, let email = cleanAddress(raw) else { return }
            let key = email.lowercased()
            if let existing = index[key] {
                if output[existing].source == .suggested, source != .suggested { output[existing].source = source }
                return
            }
            index[key] = output.count
            output.append(Candidate(email: email, source: source))
        }
        add(owner, .owner)
        confirmed.forEach { add($0, .confirmed) }
        suggested.forEach { add($0, .suggested) }
        return output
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

    // MARK: - Errors

    /// Whether a failed send could still have reached the recipient. Only a
    /// clear "the provider said no" or "the request never left" is definite.
    public static func isDefiniteFailure(_ error: Error) -> Bool {
        if let email = error as? ComposioEmailSender.EmailError {
            switch email {
            case .invalidRecipient, .tool, .gmailNotConnected: return true
            case .http(let status, _): return (400..<500).contains(status) && status != 408
            }
        }
        if let url = error as? URLError {
            switch url.code {
            case .notConnectedToInternet, .cannotFindHost, .cannotConnectToHost, .dnsLookupFailed,
                 .badURL, .unsupportedURL, .userAuthenticationRequired, .appTransportSecurityRequiresSecureConnection:
                return true
            default: return false
            }
        }
        return error is SendRefused
    }

    /// Thrown by a send closure that refused before making a request.
    public struct SendRefused: Error, LocalizedError {
        public var message: String
        public init(_ message: String) { self.message = message }
        public var errorDescription: String? { message }
    }

    // MARK: - Send

    /// When the meeting already went out, by either path.
    public static func sentDate(of note: SessionNote) -> Date? {
        note.sharedAt ?? note.summaryEmailedAt
    }

    /// Claims the note, sends, and records what actually went out.
    ///
    /// Order matters: validate → (relay) re-pull and stop if anyone shared →
    /// write the claim with every target pending and save it → push the claim
    /// to the relay → only then call Composio. Nothing is ever resent on its
    /// own; `unknown` targets wait for `resend`.
    @MainActor
    public static func approveAndSend(
        note: SessionNote,
        key: String,
        recipients: [String],
        slackChannel: String?,
        email: (String) async throws -> String?,
        slack: ((String) async throws -> String?)?,
        relay: RelayGate?,
        persist: () throws -> Void,
        now: Date = .now
    ) async -> Outcome {
        guard sentDate(of: note) == nil else { return Outcome(receipts: [], alreadySent: true) }

        var addresses: [String] = []
        for raw in recipients {
            guard let address = cleanAddress(raw) else {
                return .blocked(L("메일 주소를 확인해 주세요: \(raw.debugDescription)",
                                  "Check this address: \(raw.debugDescription)"))
            }
            if !addresses.contains(where: { $0.caseInsensitiveCompare(address) == .orderedSame }) {
                addresses.append(address)
            }
        }
        let channel = slack == nil ? "" : (slackChannel?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "")
        guard channel.unicodeScalars.allSatisfy({ !CharacterSet.controlCharacters.contains($0) }) else {
            return .blocked(L("Slack 채널 이름을 확인해 주세요.", "Check the Slack channel name."))
        }
        guard !addresses.isEmpty || !channel.isEmpty else {
            return .blocked(L("받는 사람을 골라 주세요.", "Pick someone to send to."))
        }

        if let relay {
            do {
                if let remote = try await relay.latest(), remote.sharedAt != nil {
                    adopt(remote, into: note)
                    try? persist()
                    return Outcome(receipts: [], alreadySent: true)
                }
            } catch {
                return .blocked(L("다른 기기에서 이미 보냈는지 확인하지 못해서 보내지 않았어요. 잠시 후 다시 해 주세요.",
                                  "Couldn't check whether another device already sent it, so nothing went out. Try again shortly."))
            }
        }

        // Recheck after the relay lookup suspended. Another local approval may have won.
        guard sentDate(of: note) == nil else { return Outcome(receipts: [], alreadySent: true) }
        var ledger = Ledger(key: key, targets: addresses.map { .init(kind: .gmail, address: $0, state: .pending) })
        if !channel.isEmpty { ledger.targets.append(.init(kind: .slack, address: channel, state: .pending)) }
        note.sharedAt = now
        note.locallyClaimedForSharingAt = now
        note.sharedTo = nil
        note.sharedSlackChannel = nil
        note.sharedReceipts = ledger.encoded()
        func release() {
            note.sharedAt = nil
            note.locallyClaimedForSharingAt = nil
            note.sharedReceipts = nil
        }
        do { try persist() } catch {
            release()
            return .blocked(L("보내기 전에 저장하지 못해서 보내지 않았어요. ", "Couldn't save before sending, so nothing went out. ")
                + error.localizedDescription)
        }
        if let relay {
            do { try await relay.pushClaim() } catch {
                // A lost acknowledgment is not proof the reservation was rejected. Neither
                // a fresh approval nor the resend button may bypass reconciliation.
                note.sharedNeedsReconciliation = true
                try? persist()
                return .blocked(L("공유 요청을 확인할 수 없어요. 다른 기기에서 공유 상태를 확인해 주세요.",
                                  "Couldn't confirm the share claim. Check the share status before trying again."))
            }
        }

        var receipts: [Receipt] = []
        for index in ledger.targets.indices {
            let target = ledger.targets[index]
            let receipt = await attempt(target, email: email, slack: slack)
            ledger.targets[index].state = receipt.state
            ledger.targets[index].receipt = receipt.id
            ledger.targets[index].error = receipt.error
            receipts.append(receipt)
        }

        var outcome = Outcome(receipts: receipts, alreadySent: false)
        // Once a claim was published it stays visible. Known failures can be retried
        // individually without allowing an older peer to remove or recreate the claim.
        record(ledger, into: note)
        do { try persist() } catch {
            outcome.saveError = L("보낸 기록을 저장하지 못했어요. 다시 보내기 전에 받은편지함을 확인해 주세요. ",
                                  "Couldn't save what was sent. Check the inbox before sending again. ")
                + error.localizedDescription
        }
        return outcome
    }

    /// The user explicitly asked to send one target again. `failed` targets
    /// never arrived; `unknown` ones may have — the caller must have warned
    /// about a duplicate (`acceptDuplicateRisk`).
    @MainActor
    public static func resend(
        note: SessionNote,
        target address: String,
        acceptDuplicateRisk: Bool,
        email: (String) async throws -> String?,
        slack: ((String) async throws -> String?)?,
        persist: () throws -> Void
    ) async -> Outcome {
        guard !note.sharedNeedsReconciliation,
              var ledger = Ledger.decode(note.sharedReceipts)?.settlingPending(),
              let index = ledger.targets.firstIndex(where: { $0.address.caseInsensitiveCompare(address) == .orderedSame })
        else { return .blocked(L("다시 보낼 대상을 찾지 못했어요.", "Couldn't find that recipient.")) }
        let target = ledger.targets[index]
        switch target.state {
        case .sent, .pending:
            return Outcome(receipts: [], alreadySent: true)
        case .unknown where !acceptDuplicateRisk:
            return .blocked(L("이미 받았을 수도 있어요. 두 번 갈 수 있다는 걸 확인한 뒤에 다시 보내요.",
                              "They may already have it. Confirm a duplicate is OK first."))
        case .failed, .unknown:
            break
        }
        if target.kind == .gmail, cleanAddress(target.address) == nil {
            return .blocked(L("메일 주소를 확인해 주세요.", "Check the address."))
        }
        // Mark in flight first so a crash mid-resend reads back as unknown, not failed.
        ledger.targets[index].state = .pending
        record(ledger, into: note)
        do { try persist() } catch {
            return .blocked(L("보내기 전에 저장하지 못해서 보내지 않았어요.", "Couldn't save before sending, so nothing went out."))
        }
        var receipt = await attempt(target, email: email, slack: slack)
        if target.state == .unknown, receipt.state == .failed { receipt.state = .unknown }
        ledger.targets[index].state = receipt.state
        ledger.targets[index].receipt = receipt.id
        ledger.targets[index].error = receipt.error
        record(ledger, into: note)
        var outcome = Outcome(receipts: [receipt], alreadySent: false)
        do { try persist() } catch {
            outcome.saveError = L("보낸 기록을 저장하지 못했어요.", "Couldn't save what was sent.")
        }
        return outcome
    }

    @MainActor private static func attempt(_ target: Ledger.Target,
                                email: (String) async throws -> String?,
                                slack: ((String) async throws -> String?)?) async -> Receipt {
        do {
            switch target.kind {
            case .gmail:
                return Receipt(target: target.address, id: try await email(target.address), state: .sent)
            case .slack:
                guard let slack else { throw SendRefused(L("Slack이 연결돼 있지 않아요.", "Slack isn't connected.")) }
                return Receipt(target: target.address, id: try await slack(target.address), state: .sent)
            }
        } catch {
            return Receipt(target: target.address, error: error.localizedDescription,
                           state: isDefiniteFailure(error) ? .failed : .unknown)
        }
    }

    static func record(_ ledger: Ledger, into note: SessionNote) { ledger.record(into: note) }

    /// Takes another device's share onto this note. "Shared" only ever spreads.
    @discardableResult
    public static func adopt(_ remote: RelayGate.Remote, into note: SessionNote) -> Bool {
        MeetingShareLedger.adopt(sharedAt: remote.sharedAt, sharedTo: remote.sharedTo,
                                 sharedSlackChannel: remote.sharedSlackChannel,
                                 sharedReceipts: remote.sharedReceipts,
                                 needsReconciliation: remote.needsReconciliation, into: note)
    }
}
