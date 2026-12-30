import AppKit
import NotchCore

func notchDisplayAsleep(_ description: [NSDeviceDescriptionKey: Any],
                        isAsleep: (CGDirectDisplayID) -> Bool) -> Bool {
    guard let id = description[NSDeviceDescriptionKey("NSScreenNumber")] as? CGDirectDisplayID else { return true }
    return isAsleep(id)
}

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
    var visible: () -> Bool = { false }
    private var session = OfferSession()
    // Acknowledgements can reach the daemon even when their replies are lost.
    // Retain each token across screen changes, never a pending send.
    struct Pending {
        let offer: SendOffer
        let lease: String
        let createdAt: Double
        var failedAcknowledgements = 0
        var restoring = false
    }
    var pending: [Pending] = []
    var interrupted: (card: Pending, held: Bool)?
    private var presented: Pending?
    private var generation = 0

    func updateSession(_ next: OfferSession) {
        session = next
        if !next.available {
            generation += 1
            holdTask?.cancel()
            foldTask?.cancel()
            if model.offerReady { model.offer.cancel() } else { model.offer.hidden() }
        } else if model.offer.visible, model.offerReady {
            fold(after: 60)
        }
    }
    /// A call is going on (a meeting app holds the microphone).
    var inCall: () -> Bool = { false }
    private var settled: Set<String> = []
    private var lastTry: [String: Date] = [:]
    private var meetingId: String? { presented?.offer.id }
    private(set) var holdTask: Task<Void, Never>?
    private var foldTask: Task<Void, Never>?
    private var busy = false

    init(daemon: Daemon, model: NotchModel) {
        self.daemon = daemon
        self.model = model
    }

    func stop() {
        // A hold that is cut short by a rebuild is a cancel: nothing leaves.
        enabled = false
        holdTask?.cancel()
        foldTask?.cancel()
    }

    private func calm() -> Bool {
        shouldShowOffer(enabled: enabled && session.available, recording: model.capture != nil, inCall: inCall(),
                        panelOpen: model.expanded, promptOpen: model.meetingPrompt != nil, alreadyShowing: model.offer.visible)
    }

    /// Looks through the finished meetings of the last day, the oldest first, and shows the first
    /// one that has an offer. One card at a time; the rest wait their turn.
    func considerNext(_ meetings: [MeetingRow], now: Date) async {
        guard !busy, calm() else { return }
        busy = true
        defer { busy = false }
        pending.removeAll { now.timeIntervalSince1970 * 1000 - $0.createdAt >= 86_400_000 }
        if let card = pending.first, card.restoring && card.failedAcknowledgements == 0 {
            await present(card)
            return
        }
        // A broken acknowledgement must not block another meeting. Check new rows
        // first, then rotate through unresolved tokens, one presentation per scan.
        for row in offerCandidates(meetings, now: now) {
            guard calm() else { return }
            if pending.contains(where: { $0.offer.id == row.id }) { continue }
            if await consider(row) { return }
        }
        if let card = pending.first { await present(card) }
    }

    /// True once a presentation was attempted, even if the panel was no longer visible.
    private func consider(_ row: MeetingRow) async -> Bool {
        let id = row.id
        guard !settled.contains(id) else { return false }
        if let last = lastTry[id], Date().timeIntervalSince(last) < 20 { return false }
        lastTry[id] = Date()
        guard let path = segment(id),
              let result = await daemon.call("GET", "/v3/meetings/\(path)/offer"), result.status == 200,
              let reply = try? JSONDecoder().decode(OfferReply.self, from: result.data) else { return false }
        guard let offer = reply.offer, let lease = reply.lease else {
            // The daemon says why there is nothing to offer: for good, except "leased" (another
            // helper is showing it right now; if it never does, the lease runs out and we are asked again).
            if offerIsSettled(reason: reply.reason) { settled.insert(id) }
            return false
        }
        guard offer.id == id else { return false }
        await present(Pending(offer: offer, lease: lease, createdAt: row.createdAt))
        return true
    }

    private func present(_ card: Pending) async {
        let offer = card.offer, id = offer.id
        guard let path = segment(id), calm() else { return }
        let frame = generation
        model.offerReady = false
        presented = card
        model.offerShowAll = false
        model.offer.present(offer)
        model.pulse += 1
        // Recheck on both sides of the await. A lock followed by an unlock can
        // otherwise consume a card that is no longer on screen.
        func onScreen() -> Bool {
            !Task.isCancelled && enabled && generation == frame && model.capture == nil
                && model.offer.current == offer && session.canAcknowledge(visible: visible(), surface: model.surface)
        }
        defer { if !model.offerReady { model.offer.dismiss() } }
        try? await Task.sleep(for: .milliseconds(300))
        guard onScreen(), !inCall() else { return }
        pending.removeAll { $0.offer.id == id }
        pending.append(card)
        let body = json(["mode": offer.mode, "lease": card.lease])
        let shown = await daemon.call("POST", "/v3/meetings/\(path)/offer/shown", body: body)
        guard let shown, (200..<300).contains(shown.status),
              let ack = try? JSONDecoder().decode(ShownReply.self, from: shown.data) else {
            let status = shown?.status ?? 0
            let refused = (400..<500).contains(status) && ![408, 425, 429].contains(status)
            if refused || card.failedAcknowledgements >= 2 {
                pending.removeAll { $0.offer.id == id }
                settled.insert(id)
            } else if let index = pending.firstIndex(where: { $0.offer.id == id }) {
                pending[index].failedAcknowledgements += 1
            }
            return
        }
        if ack.ok && (!onScreen() || inCall()) { return }
        pending.removeAll { $0.offer.id == id }
        guard ack.ok else { return }
        settled.insert(id)
        model.offerReady = true
        fold(after: 60)
        announce(model.copy.offerAsk + " " + offer.title)
    }

    private var currentCard: Pending? {
        guard model.offerReady, let current = model.offer.current, let presented else { return nil }
        return Pending(offer: current, lease: presented.lease, createdAt: presented.createdAt, restoring: true)
    }

    // Close immediately on Listen. Only a failed start may restore the offer, never its hold.
    func recordingRequested() {
        interrupted = currentCard.map { ($0, model.offer.holding) }
        hideOffer()
    }

    func recordAnswered(_ failure: RecordFailure?) {
        guard let interrupted else { return }
        self.interrupted = nil
        if failure != nil {
            pending.insert(interrupted.card, at: 0)
        } else if interrupted.held, enabled {
            presented = interrupted.card
            model.offerReady = true
            explainCancellation(recording: true)
        }
    }

    func captureChanged(_ capture: Capture?) {
        // The daemon also passes through stopping when it withdraws a failed start.
        // Wait for the shell's answer unless we saw the microphone start.
        if let capture, capture.active, !capture.starting, capture.phase != "stopping" {
            recordingStarted()
        } else if model.offer.holding {
            explainCancellation(recording: capture?.active == true)
        } else if let card = currentCard {
            pending.insert(card, at: 0)
            hideOffer()
        }
    }

    func recordingStarted() {
        pending.removeAll { $0.restoring }
        recordAnswered(nil)
        if model.offer.holding { explainCancellation(recording: true) }
        else { hideOffer() }
    }

    private func explainCancellation(recording: Bool) {
        holdTask?.cancel()
        foldTask?.cancel()
        model.offer.interrupted(recording: recording)
        if case .done(let reply)? = model.offer.phase { announce(title(for: reply)) }
    }

    private func hideOffer() {
        guard model.offer.current != nil else { return }
        holdTask?.cancel()
        foldTask?.cancel()
        model.offer.cancel()
        model.offer.dismiss()
    }

    // MARK: Clicks

    func send() {
        guard enabled, session.available, visible(), model.capture == nil, model.offerReady, meetingId != nil,
              model.offer.tapSend(now: clock()), case .holding(_, let until)? = model.offer.phase else { return }
        foldTask?.cancel()
        hold(until)
    }

    func cancel() {
        holdTask?.cancel()
        model.offer.cancel()
        if model.offer.visible { fold(after: 60) }
    }

    func dismiss() {
        interrupted = nil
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

    func toggleAll() {
        model.offerShowAll.toggle()
        if model.offerShowAll { foldTask?.cancel() } else { fold(after: 60) }
    }

    #if DEBUG
    /// Dev only: the Studio proof presses a control by id, through the call its button makes.
    func press(_ id: String) {
        switch id {
        case "offer.send": send()
        case "offer.cancel": cancel()
        case "offer.edit", "offer.open", "offer.connect": openCard()
        case "offer.close": dismiss()
        case "offer.toggle": toggleAll()
        default: break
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
                guard self.enabled, self.session.available, self.visible() else { self.cancel(); return }
                if self.clock() >= until {
                    let status = await self.daemon.captureStatus()
                    guard !Task.isCancelled else { return }
                    guard status?.phase == "idle", self.model.capture == nil else {
                        self.captureChanged(self.model.capture ?? status)
                        return
                    }
                    guard self.enabled, self.session.available, self.visible() else { self.cancel(); return }
                    guard let due = self.model.offer.tick(now: self.clock()) else { return }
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
        let body = json(["fingerprint": due.fingerprint])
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
        if reply.outcome == "sent", reply.already != true { fold(after: 7) }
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
        case "refused" where reply.reason == "recording": return copy.offerRecording
        case "refused" where reply.reason == "unavailable": return copy.offerCaptureUnknown
        case "refused": return copy.offerRefusedTitle
        case "card": return copy.offerCardTitle
        default: return copy.offerFailedTitle
        }
    }

    private func fold(after seconds: Double) {
        foldTask?.cancel()
        guard session.available else { return }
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
