import AppKit
import NotchCore

/// Shows "Send these notes?" once per meeting when its notes are ready, and carries the click to
/// the daemon. The daemon decides what is certain and does the one send; this side only waits for
/// a calm moment, shows what the daemon offered, holds five seconds after the click so it can
/// still be cancelled, and never repeats a request that may already have left.
@MainActor
final class OfferAgent {
    private let daemon: Daemon
    private let model: NotchModel
    /// "Notifications" is on: the same setting that lets Arca speak up about a finished meeting.
    var enabled = true
    /// A call is going on (a meeting app holds the microphone).
    var inCall: () -> Bool = { false }
    private var settled: Set<String> = []
    private var lastTry: [String: Date] = [:]
    private var meetingId: String?
    private var holdTask: Task<Void, Never>?
    private var foldTask: Task<Void, Never>?
    private var busy = false

    init(daemon: Daemon, model: NotchModel) {
        self.daemon = daemon
        self.model = model
    }

    func stop() {
        // A hold that is cut short by a rebuild is a cancel: nothing leaves.
        holdTask?.cancel()
        foldTask?.cancel()
    }

    private func calm() -> Bool {
        shouldShowOffer(enabled: enabled, recording: model.capture != nil, inCall: inCall(),
                        panelOpen: model.expanded, promptOpen: model.meetingPrompt != nil, alreadyShowing: model.offer.visible)
    }

    /// Looks through the finished meetings of the last day, the oldest first, and shows the first
    /// one that has an offer. One card at a time; the rest wait their turn.
    func considerNext(_ meetings: [MeetingRow], now: Date) async {
        guard enabled, !busy, !model.offer.visible else { return }
        for row in offerCandidates(meetings, now: now) {
            if await consider(row.id) { return }
        }
    }

    /// True when this meeting's card is now on screen.
    private func consider(_ id: String) async -> Bool {
        guard !settled.contains(id), calm() else { return false }
        if let last = lastTry[id], Date().timeIntervalSince(last) < 20 { return false }
        lastTry[id] = Date()
        busy = true
        defer { busy = false }
        guard let path = segment(id),
              let result = await daemon.call("GET", "/v3/meetings/\(path)/offer"), result.status == 200,
              let reply = try? JSONDecoder().decode(OfferReply.self, from: result.data) else { return false }
        guard let offer = reply.offer, let lease = reply.lease else {
            // The daemon says why there is nothing to offer: for good, except "leased" (another
            // helper is showing it right now; if it never does, the lease runs out and we are asked again).
            if reply.reason != "leased" { settled.insert(id) }
            return false
        }
        // Something may have started while the question was out. The lease runs out by itself.
        guard calm() else { return false }
        meetingId = id
        model.offerShowAll = false
        model.offer.present(offer)
        model.pulse += 1
        // Marked as shown only once the card is really on screen: one frame later, still the
        // offer surface (a drop, a question or the panel may have covered it). A lost answer or a
        // covered card costs nothing; the offer is still there when the lease runs out.
        try? await Task.sleep(for: .milliseconds(300))
        guard model.offer.visible, model.surface == .offer, meetingId == id,
              let shown = await daemon.call("POST", "/v3/meetings/\(path)/offer/shown", body: json(["mode": offer.mode, "lease": lease])),
              (200..<300).contains(shown.status),
              let ack = try? JSONDecoder().decode(ShownReply.self, from: shown.data), ack.ok else {
            if meetingId == id, case .offering? = model.offer.phase { model.offer.dismiss() }
            return false
        }
        settled.insert(id)
        fold(after: 60)
        announce(model.copy.offerAsk + " " + offer.title)
        return true
    }

    func recordingStarted() {
        // A new recording owns the notch now. The envelope and the meeting's own card remain.
        switch model.offer.phase {
        case .offering, .changed: model.offer.dismiss()
        default: break
        }
    }

    /// The notch went out of sight, the screen locked or slept: a send still in its hold is cancelled.
    func hidden() {
        guard model.offer.holding else { return }
        holdTask?.cancel()
        model.offer.hidden()
        fold(after: 60)
    }

    // MARK: Clicks

    func send() {
        guard meetingId != nil, model.offer.tapSend(now: Date()), case .holding(_, _, let until)? = model.offer.phase else { return }
        foldTask?.cancel()
        hold(until)
    }

    func retry() {
        guard meetingId != nil, model.offer.tapRetry(now: Date()), case .holding(_, _, let until)? = model.offer.phase else { return }
        foldTask?.cancel()
        hold(until)
    }

    func cancel() {
        holdTask?.cancel()
        model.offer.cancel()
        if model.offer.visible { fold(after: 60) }
    }

    func dismiss() {
        model.offer.dismiss()
        foldTask?.cancel()
    }

    /// "고쳐서 보내기", "회의 열기", "연결하기", "보낼 곳 정하기": the existing card in the main window.
    func openCard() {
        guard let id = meetingId else { return }
        model.send(.openMeeting(id))
        model.offer.dismiss()
        foldTask?.cancel()
    }

    /// The first pick of a default Slack channel: saved by the daemon, and the popup shows what is
    /// now certain. It does not send.
    func chooseSlack(_ channel: String) {
        guard let id = meetingId, let path = segment(id) else { return }
        Task { [weak self] in
            guard let self,
                  let result = await self.daemon.call("POST", "/v3/meetings/\(path)/offer/slack", body: json(["channel": channel])),
                  result.status == 200, let reply = try? JSONDecoder().decode(OfferReply.self, from: result.data),
                  let offer = reply.offer else { return }
            self.model.offer.refresh(offer)
        }
    }

    func toggleAll() { model.offerShowAll.toggle() }

    #if DEBUG
    /// Dev only: the Studio proof presses a control by id, through the call its button makes.
    func press(_ id: String) {
        switch id {
        case "offer.send": send()
        case "offer.cancel": cancel()
        case "offer.retry": retry()
        case "offer.edit", "offer.open", "offer.connect": openCard()
        case "offer.close": dismiss()
        case "offer.toggle": toggleAll()
        default:
            if id.hasPrefix("offer.slack.") { chooseSlack(String(id.dropFirst("offer.slack.".count))) }
        }
    }
    #endif

    // MARK: The hold and the send

    /// The clock the hold runs on; a test hands in its own.
    var clock: () -> Date = { Date() }

    /// Asks the flow once a tick whether the hold is over. The flow is the one that decides, with
    /// the clock handed in: a frozen process that wakes up long after the end cancels instead of sending.
    private func hold(_ until: Date) {
        holdTask?.cancel()
        holdTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                if let due = self.model.offer.tick(now: self.clock()) {
                    await self.fire(due)
                    return
                }
                if !self.model.offer.holding { return }
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
    }

    /// The flow already moved to "sending" (no Cancel any more); now the one request.
    private func fire(_ due: OfferFlow.Due) async {
        guard let id = meetingId, let path = segment(id) else { return }
        var payload: [String: Any] = ["fingerprint": due.fingerprint, "retry": due.retry]
        if due.retry { payload["to"] = due.to; payload["receipt"] = due.receipt }
        let body = json(payload)
        // One request, never repeated: if it cannot be confirmed it may have gone out.
        guard let result = await daemon.call("POST", "/v3/meetings/\(path)/offer/send", body: body, slow: true),
              (200..<300).contains(result.status), var reply = try? JSONDecoder().decode(SendReply.self, from: result.data) else {
            model.offer.lost()
            announce(model.copy.offerUnknownTitle)
            return
        }
        // Another window's click is on its way: only ask how it went, never send.
        var waited = 0
        while reply.outcome == "sending", waited < 40 {
            try? await Task.sleep(for: .seconds(1.5))
            waited += 1
            guard let status = await daemon.call("GET", "/v3/meetings/\(path)/offer/status"), status.status == 200,
                  let next = try? JSONDecoder().decode(SendReply.self, from: status.data) else { continue }
            reply = next
        }
        model.offer.reply(reply)
        announce(title(for: reply))
        if reply.outcome == "sent" { fold(after: 7) }
        if reply.outcome == "changed" { fold(after: 60) }
        model.pulse += 1
    }

    func title(for reply: SendReply) -> String {
        let copy = model.copy
        switch reply.outcome {
        case "sent": return copy.offerSentTitle
        case "partial": return copy.offerPartialTitle
        case "unknown", "sending": return copy.offerUnknownTitle
        case "changed": return copy.offerChanged
        case "refused": return copy.offerRefusedTitle
        case "card": return copy.offerCardTitle
        default: return copy.offerFailedTitle
        }
    }

    private func fold(after seconds: Double) {
        foldTask?.cancel()
        foldTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            guard !Task.isCancelled else { return }
            self?.model.offer.dismiss()
        }
    }

    private func announce(_ text: String) {
        NSAccessibility.post(element: NSApp as Any, notification: .announcementRequested,
                             userInfo: [.announcement: text, .priority: NSAccessibilityPriorityLevel.high.rawValue])
    }
}

private func json(_ object: [String: Any]) -> Data {
    (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? Data()
}
