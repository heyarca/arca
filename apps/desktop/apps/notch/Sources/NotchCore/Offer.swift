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

    /// Only "send" with at least one certain destination is ever a send button.
    public var canSend: Bool { mode == "send" && (!emails.isEmpty || slack != nil) }
}

public struct OfferReply: Decodable, Equatable, Sendable {
    public var offer: SendOffer?
    public var reason: String?
}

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
    /// sent, partial, failed, unknown, sending, changed, refused.
    public var outcome: String
    public var already: Bool?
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
    public private(set) var phase: OfferPhase?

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
              reply.deliveries?.contains(where: { $0.state == "failed" }) == true,
              reply.deliveries?.contains(where: { $0.state == "unknown" }) != true else { return false }
        phase = .holding(nil, retry: true, until: now.addingTimeInterval(Self.hold))
        return true
    }

    /// Cancel inside the hold: nothing was sent, the offer is back as it was.
    public mutating func cancel() {
        guard case .holding(let offer, let retry, _) = phase else { return }
        if let offer, !retry { phase = .offering(offer) } else { phase = nil }
    }

    /// The hold ran out. Returns what to send, exactly once: the phase moves on as it returns.
    public mutating func due() -> (fingerprint: String, retry: Bool)? {
        guard case .holding(let offer, let retry, _) = phase else { return nil }
        phase = .sending
        return (offer?.fingerprint ?? "", retry)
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
