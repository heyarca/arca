import Foundation

// "Send these notes?": the one-click popup that follows finished notes. The daemon decides what is
// certain (`/v3/meetings/{id}/offer`) and does the sending; this file is only what the notch needs
// to show it and to keep the click safe: a state machine that can send at most once, after a
// hold with a visible cancel, and only what was on screen.

/// `GET /v3/meetings/{id}/offer`, the `offer` part.
public struct SendOffer: Decodable, Equatable, Sendable {
    public struct Slack: Decodable, Equatable, Sendable {
        public var id: String
        public var name: String
        /// The person's own DM.
        public var me: Bool
    }
    public struct Channel: Decodable, Equatable, Sendable { public var id: String; public var name: String }
    public struct Choices: Decodable, Equatable, Sendable {
        public var me: String?
        public var channels: [Channel]
    }
    public var id: String
    public var title: String
    public var summary: String
    /// "send": certain destinations. "choose": connected, nothing certain. "connect": nothing connected.
    public var mode: String
    public var emails: [String]
    public var me: String?
    /// "gmail" / "slack": what is not connected.
    public var missing: [String]
    public var canConnect: Bool
    public var slack: Slack?
    public var choices: Choices?
    public var fingerprint: String
    /// Topics the outgoing text had to leave out to fit; 0 or missing when it is whole.
    public var leftOut: Int?
    /// For mode "card": "long" (the text does not fit one message), "many" (over 25 recipients),
    /// "suggested" (calendar guests nobody ticked). One click is not offered for these.
    public var why: String?
    /// Someone outside the person's own email domain is a recipient: every address is listed.
    public var showAll: Bool?

    /// Only "send" with at least one certain destination is ever a send button.
    public var canSend: Bool { mode == "send" && (!emails.isEmpty || slack != nil) }
}

public struct OfferReply: Decodable, Equatable, Sendable {
    public var offer: SendOffer?
    public var reason: String?
    /// The right to show this offer for a short while; only its holder can say it was shown.
    public var lease: String?
}

/// `POST …/offer/shown`.
public struct ShownReply: Decodable, Equatable, Sendable { public var ok: Bool }

/// `POST /v3/meetings/{id}/offer/send`.
public struct SendReply: Decodable, Equatable, Sendable {
    public struct Delivery: Decodable, Equatable, Sendable {
        public var kind: String
        public var to: String
        public var label: String
        public var me: Bool
        /// sent, failed (nothing left), unknown (may have left), sending, waiting.
        public var state: String
    }
    /// sent, partial, failed, unknown, sending, changed, refused, card (look at it on the card).
    public var outcome: String
    public var already: Bool?
    /// The version of the record these deliveries are from; a retry names it.
    public var receipt: String?
    public var deliveries: [Delivery]?
    public var offer: SendOffer?
    public var reason: String?
}

/// The shortest honest summary of where a send went, for a result line.
public func destinationText(_ offer: SendOffer, korean: Bool, limit: Int = 2) -> [String] {
    var lines: [String] = []
    if let slack = offer.slack {
        lines.append(slack.me ? (korean ? "Slack 내 DM" : "Slack, your DM") : "Slack #\(slack.name)")
    }
    if !offer.emails.isEmpty {
        let shown = offer.emails.prefix(limit).joined(separator: ", ")
        let rest = offer.emails.count - limit
        lines.append((korean ? "메일 " : "Email ") + shown + (rest > 0 ? (korean ? " 외 \(rest)명" : " and \(rest) more") : ""))
    }
    return lines
}

public enum OfferPhase: Equatable, Sendable {
    /// Waiting for a click.
    case offering(SendOffer)
    /// Clicked: the request leaves at `until` unless cancelled.
    case holding(SendOffer?, retry: Bool, until: Date)
    case sending
    /// Shown again because what was displayed no longer matched (recipients, channel or notes changed).
    case changed(SendOffer)
    case done(SendReply)
    /// The daemon could not be asked, or answered something unexpected: the send may have left.
    case lost
}

/// The popup's whole behaviour without a screen. `tapSend` and `due` are the only ways to a send,
/// and each can succeed once per click.
public struct OfferFlow: Equatable, Sendable {
    public static let hold: TimeInterval = 5
    /// A hold that is found to be this much overdue was frozen (sleep, a stalled process): it is
    /// cancelled, not sent late.
    public static let stale: TimeInterval = 2
    public private(set) var phase: OfferPhase?
    /// What a retry in the hold will name: the failed destinations shown, and the record's version.
    private var retryTo: [String] = []
    private var retryReceipt = ""

    public init() {}

    public var visible: Bool { phase != nil }
    /// The offer a click would send, if one is on screen.
    public var current: SendOffer? {
        switch phase {
        case .offering(let o), .changed(let o): return o
        case .holding(let o, _, _): return o
        default: return nil
        }
    }

    public mutating func present(_ offer: SendOffer) { phase = .offering(offer) }

    /// The click on the send button. Only a send offer can be clicked, and only from a rest state:
    /// a second click while holding, sending or done does nothing.
    @discardableResult
    public mutating func tapSend(now: Date) -> Bool {
        switch phase {
        case .offering(let offer) where offer.canSend, .changed(let offer) where offer.canSend:
            phase = .holding(offer, retry: false, until: now.addingTimeInterval(Self.hold))
            return true
        default:
            return false
        }
    }

    /// "다시 보내기" for the destinations that failed before anything left.
    @discardableResult
    public mutating func tapRetry(now: Date) -> Bool {
        guard case .done(let reply) = phase, reply.outcome == "partial" || reply.outcome == "failed",
              let receipt = reply.receipt,
              reply.deliveries?.contains(where: { $0.state == "failed" }) == true,
              reply.deliveries?.contains(where: { $0.state == "unknown" }) != true else { return false }
        // Exactly the destinations that were shown as failed. Ones never tried are not among them.
        retryTo = (reply.deliveries ?? []).filter { $0.state == "failed" }.map(\.to)
        retryReceipt = receipt
        phase = .holding(nil, retry: true, until: now.addingTimeInterval(Self.hold))
        return true
    }

    /// Cancel inside the hold: nothing was sent, the offer is back as it was.
    public mutating func cancel() {
        guard case .holding(let offer, let retry, _) = phase else { return }
        if let offer, !retry { phase = .offering(offer) } else { phase = nil }
    }

    /// What one request carries.
    public struct Due: Equatable, Sendable {
        public var fingerprint: String
        public var retry: Bool
        public var to: [String]
        public var receipt: String
    }

    /// The hold ran out. Returns what to send, exactly once: the phase moves on as it returns.
    public mutating func due() -> Due? {
        guard case .holding(let offer, let retry, _) = phase else { return nil }
        phase = .sending
        return Due(fingerprint: offer?.fingerprint ?? "", retry: retry, to: retry ? retryTo : [], receipt: retry ? retryReceipt : "")
    }

    /// The timer's one question, with the clock handed in: is the hold over? Before the end: nothing.
    /// At the end: the send, once. Long after the end (the process was frozen): the hold is
    /// cancelled and nothing leaves.
    public mutating func tick(now: Date) -> Due? {
        guard case .holding(_, _, let until) = phase else { return nil }
        if now < until { return nil }
        if now.timeIntervalSince(until) > Self.stale { cancel(); return nil }
        return due()
    }

    /// The daemon's answer to a send.
    public mutating func reply(_ reply: SendReply) {
        guard case .sending = phase else { return }
        switch reply.outcome {
        case "changed":
            if let offer = reply.offer { phase = .changed(offer) } else { phase = .lost }
        default:
            phase = .done(reply)
        }
    }

    /// Nothing usable came back. The request may have gone out, so it is never repeated.
    public mutating func lost() {
        if case .sending = phase { phase = .lost }
    }

    /// The notch went out of sight, the screen locked or slept: a hold is a cancel.
    public mutating func hidden() { cancel() }

    public var holding: Bool { if case .holding = phase { return true } else { return false } }

    public mutating func dismiss() {
        // A send in the hold or in flight is not closed away: the cancel or the result stays in view.
        switch phase {
        case .holding, .sending: return
        default: phase = nil
        }
    }

    /// A card choice (a default Slack channel) made the offer certain: show what is now certain.
    public mutating func refresh(_ offer: SendOffer) {
        switch phase {
        case .offering, .changed: phase = .offering(offer)
        default: return
        }
    }
}

/// Whether the offer may appear now. It waits for a recording or a call to end, never interrupts
/// the panel or a prompt that is already open, and never shows twice for one meeting.
public func shouldShowOffer(enabled: Bool, recording: Bool, inCall: Bool, panelOpen: Bool, promptOpen: Bool,
                            alreadyShowing: Bool) -> Bool {
    enabled && !recording && !inCall && !panelOpen && !promptOpen && !alreadyShowing
}

/// Reasons from the daemon that settle a meeting for good: no further asking.
public func offerIsSettled(reason: String?) -> Bool { reason != nil }

/// What the notch draws under the band. A send in its hold outranks everything, so its Cancel can
/// never be covered by a drop, a question about a call or the open panel; otherwise the old order.
public enum Surface: Equatable, Sendable { case hold, drop, prompt, offer, panel, band }

public func surface(dropping: Bool, prompt: Bool, offer: OfferFlow, expanded: Bool) -> Surface {
    if offer.holding { return .hold }
    if dropping { return .drop }
    if prompt, !expanded { return .prompt }
    if offer.visible, !expanded { return .offer }
    if expanded { return .panel }
    return .band
}

/// The finished meetings that may still need an offer, the oldest first, none older than a day.
/// The view shows one card at a time; the others wait their turn.
public func offerCandidates(_ meetings: [MeetingRow], now: Date) -> [MeetingRow] {
    meetings
        .filter { $0.phase == "complete" && now.timeIntervalSince1970 * 1000 - $0.createdAt < 24 * 3600 * 1000 }
        .sorted { $0.createdAt < $1.createdAt }
}

/// How often the meeting list is read. Faster only while notes are being made and nothing else
/// owns the moment: not while a recording runs and not when the offer is switched off.
public func meetingPollInterval(settling: Bool, offerEnabled: Bool, recording: Bool) -> Double {
    settling && offerEnabled && !recording ? 4 : 30
}

public enum OfferHeadingKind: Equatable, Sendable { case none, question, label }

/// Whether the heading above the card is the question ("Send these notes?") or a plain label.
/// The question only while the person still has to decide, the changed state included; from the
/// click on and in every result it is a label, so "Sent" never sits under "Send these notes?".
public func offerHeadingKind(for phase: OfferPhase?) -> OfferHeadingKind {
    switch phase {
    case nil: return .none
    case .offering?, .changed?: return .question
    default: return .label
    }
}
