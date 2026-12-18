import Foundation

/// Per-target send state for "approve and send" (see `Intelligence.MeetingShare`),
/// stored as JSON in `SessionNote.sharedReceipts` and relayed with the note.
/// Lives in Store so the relay merge (`SessionWire`) can read it.
public struct MeetingShareLedger: Codable, Sendable, Equatable {
    public enum State: String, Codable, Sendable {
        /// Claimed, about to go (or the app stopped before we heard back).
        case pending
        case sent
        /// Definitely not delivered (bad request, auth, rejected address).
        case failed
        /// The request may have gone out; we never auto-resend these.
        case unknown
    }

    public struct Target: Codable, Sendable, Equatable {
        public enum Kind: String, Codable, Sendable { case gmail, slack }
        public var kind: Kind
        public var address: String
        public var state: State
        public var receipt: String?
        public var error: String?

        public init(kind: Kind, address: String, state: State, receipt: String? = nil, error: String? = nil) {
            self.kind = kind
            self.address = address
            self.state = state
            self.receipt = receipt
            self.error = error
        }
    }

    /// Same meeting + same content → same key, on every device.
    public var key: String
    public var targets: [Target]

    public init(key: String, targets: [Target]) {
        self.key = key
        self.targets = targets
    }

    public func encoded() -> String? {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        return (try? encoder.encode(self)).flatMap { String(data: $0, encoding: .utf8) }
    }

    /// nil for empty or pre-ledger receipts ("gmail:a=…; slack:#c=…").
    public static func decode(_ raw: String?) -> MeetingShareLedger? {
        guard let data = raw?.data(using: .utf8) else { return nil }
        guard let ledger = try? JSONDecoder().decode(MeetingShareLedger.self, from: data),
              !ledger.key.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !ledger.targets.isEmpty, ledger.targets.allSatisfy({
                  !$0.address.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
              }) else { return nil }
        return ledger
    }

    /// Pending only means "in flight" inside the process that wrote it.
    /// Read back later (relaunch, another device) it means "maybe sent".
    public func settlingPending() -> MeetingShareLedger {
        var copy = self
        for index in copy.targets.indices where copy.targets[index].state == .pending {
            copy.targets[index].state = .unknown
        }
        return copy
    }

    /// Per target, keep the more definite state: sent beats everything,
    /// a settled answer beats pending. Different keys never merge.
    public func merging(_ other: MeetingShareLedger) -> MeetingShareLedger {
        guard other.key == key else { return self }
        func rank(_ state: State) -> Int {
            switch state { case .pending: 0; case .failed: 1; case .unknown: 2; case .sent: 3 }
        }
        var merged = self
        for incoming in other.targets {
            if let index = merged.targets.firstIndex(where: {
                $0.kind == incoming.kind && $0.address.caseInsensitiveCompare(incoming.address) == .orderedSame
            }) {
                if rank(incoming.state) > rank(merged.targets[index].state) {
                    merged.targets[index] = incoming
                } else if incoming.state == merged.targets[index].state, merged.targets[index].receipt == nil {
                    merged.targets[index].receipt = incoming.receipt
                }
            } else {
                merged.targets.append(incoming)
            }
        }
        return merged
    }
}

extension MeetingShareLedger {
    /// Ledger → the note's display fields (who actually got it).
    public func record(into note: SessionNote) {
        note.sharedReceipts = encoded()
        let sent = targets.filter { $0.state == .sent }
        let mails = sent.filter { $0.kind == .gmail }.map(\.address)
        note.sharedTo = mails.isEmpty ? nil : mails.joined(separator: ", ")
        note.sharedSlackChannel = sent.first { $0.kind == .slack }?.address
    }

    /// Takes another device's share onto this note. "Shared" only ever
    /// spreads: a set `sharedAt` is never cleared by a payload without one,
    /// and per target the more definite state wins.
    @discardableResult
    public static func adopt(sharedAt: Date?, sharedTo: String?, sharedSlackChannel: String?,
                             sharedReceipts: String?, needsReconciliation: Bool = false,
                             into note: SessionNote) -> Bool {
        guard let sharedAt else { return false }
        let local = decode(note.sharedReceipts)
        let incoming = decode(sharedReceipts)
        var changed = false
        if note.sharedAt == nil {
            note.sharedAt = sharedAt
            changed = true
        }
        let previous = note.sharedAt ?? sharedAt
        let sameClaim = (previous.timeIntervalSince1970 * 1000).rounded() == (sharedAt.timeIntervalSince1970 * 1000).rounded()
        let matchingLedger = local != nil && local?.key == incoming?.key
        if needsReconciliation || (!sameClaim && !matchingLedger) || (local != nil && incoming != nil && !matchingLedger) {
            if !note.sharedNeedsReconciliation { changed = true }
            note.sharedNeedsReconciliation = true
        }
        if let local, let incoming, matchingLedger {
            let merged = local.merging(incoming)
            if merged != local { merged.record(into: note); changed = true }
        } else if local == nil, sameClaim {
            if let incoming {
                incoming.record(into: note)
                changed = true
            } else if note.sharedReceipts == nil, sharedReceipts != nil {
                note.sharedReceipts = sharedReceipts
                changed = true
            }
        }
        if sameClaim || matchingLedger {
            if note.sharedTo == nil, sharedTo != nil { note.sharedTo = sharedTo; changed = true }
            if note.sharedSlackChannel == nil, sharedSlackChannel != nil {
                note.sharedSlackChannel = sharedSlackChannel
                changed = true
            }
        }
        return changed
    }
}
