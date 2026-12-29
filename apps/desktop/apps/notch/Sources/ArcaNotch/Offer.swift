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

    /// The poller found finished notes that still wait for the send click.
    func consider(_ id: String) async {
        guard !settled.contains(id), !busy, calm() else { return }
        if let last = lastTry[id], Date().timeIntervalSince(last) < 20 { return }
        lastTry[id] = Date()
        busy = true
        defer { busy = false }
        guard let path = segment(id),
              let result = await daemon.call("GET", "/v3/meetings/\(path)/offer"), result.status == 200,
              let reply = try? JSONDecoder().decode(OfferReply.self, from: result.data) else { return }
        // The daemon says why there is nothing to offer: that is for good, not "try later".
        guard let offer = reply.offer else { settled.insert(id); return }
        // Something may have started while the question was out.
        guard calm() else { return }
        // Once per meeting: the daemon writes it down before it is shown. No record, no popup.
        guard let shown = await daemon.call("POST", "/v3/meetings/\(path)/offer/shown", body: json(["mode": offer.mode])),
              (200..<300).contains(shown.status), calm() else { return }
        settled.insert(id)
        meetingId = id
        model.offerShowAll = false
        model.offer.present(offer)
        model.pulse += 1
        fold(after: 60)
        announce(model.copy.offerAsk + " " + offer.title)
    }

    func recordingStarted() {
        // A new recording owns the notch now. The envelope and the meeting's own card remain.
        switch model.offer.phase {
        case .offering, .changed: model.offer.dismiss()
        default: break
        }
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

    private func hold(_ until: Date) {
        holdTask?.cancel()
        holdTask = Task { [weak self] in
            let wait = until.timeIntervalSinceNow
            if wait > 0 { try? await Task.sleep(for: .seconds(wait)) }
            guard !Task.isCancelled else { return }
            await self?.fire()
        }
    }

    /// The hold ran out. `due()` hands out the send once: a second call finds nothing.
    private func fire() async {
        guard let id = meetingId, let path = segment(id), let due = model.offer.due() else { return }
        let body = json(["fingerprint": due.fingerprint, "retry": due.retry])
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
