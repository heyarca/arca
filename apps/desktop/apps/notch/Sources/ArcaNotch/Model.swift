import AppKit
import NotchCore

/// Everything the notch view draws. The panel controller and the poller write it.
@MainActor
final class NotchModel: ObservableObject {
    @Published var snap = NotchSnapshot()
    @Published var recent: [MeetingRow] = []
    @Published var todos: [TodoItem] = []
    /// To-dos shown checked while their write waits out the undo beat.
    @Published var checking: Set<String> = []
    /// The one-line message to the main chat.
    @Published var draft = ""
    @Published var sending = false
    /// The last send's result, shown for a moment.
    @Published var sent: Bool?
    /// The message field has focus: the panel stays open and takes keys until it closes.
    @Published var typing = false
    @Published var recordFailure: RecordFailure?
    private var failureTimer: Task<Void, Never>?
    /// Record was clicked, and neither the daemon nor the shell said yet what came of it.
    @Published private var recordRequested = false
    /// What records now, including a start that was only just asked for.
    var capture: Capture? { snap.capture ?? (recordRequested ? .requested : nil) }
    /// The Talk overlay is open.
    @Published var talking = false
    /// "회의 중인 것 같아요. Arca가 들을까요?" for this call (its app's name), until answered.
    @Published var meetingPrompt: String?
    /// While a recording runs: a meeting window was found, and snapshots of it are being kept.
    @Published var snapshotWindow = false
    @Published var snapshotting = false
    /// Screen Recording is off: one line asks for it; "No thanks" hides it for this recording.
    @Published var snapshotNeedsPermission = false
    var snapshotDeclined = false { didSet { if snapshotDeclined { snapshotNeedsPermission = false } } }
    /// The 📸 button's result, shown for a moment.
    @Published var snapshotFlash: Bool?
    weak var meeting: MeetingAgent?
    /// "Send these notes?": the one-click popup and what it is doing.
    @Published var offer = OfferFlow()
    @Published var offerReady = false
    /// The entire outgoing message, including the subject.
    @Published var offerShowAll = false
    @Published var offerHeight: CGFloat = 150
    weak var offers: OfferAgent?
    /// Escape in the message field.
    var onEscape: (() -> Void)?
    weak var poller: Poller?
    @Published var expanded = false
    @Published var dropping = false
    @Published var copy = Copy(korean: true)
    /// Where the pointer is from the notch, -1…1; the idle eyes follow it.
    @Published var look = CGPoint.zero
    /// Bumped when something new lands (a result, a question): the character hops once.
    @Published var pulse = 0
    /// Height of the open panel below the band, measured by the view.
    @Published var panelHeight: CGFloat = 0
    /// When the current recording started, so the timer runs on its own between reads.
    @Published var recordingStart: Date?
    /// The body art in the saved character color (the original when none is saved).
    @Published var art: NSImage?
    /// The art as drawn, kept so a new color always starts from it.
    var rawArt: NSImage? { didSet { art = tintedBody(rawArt, hex: color) } }
    var color: String? { didSet { if color != oldValue { art = tintedBody(rawArt, hex: color) } } }
    let geometry: NotchGeometry
    let send: (Outbound) -> Void

    init(geometry: NotchGeometry, send: @escaping (Outbound) -> Void) {
        self.geometry = geometry
        self.send = send
    }

    func apply(_ next: NotchSnapshot) {
        let previous = snap
        if next.done > previous.done || next.needs > previous.needs { pulse += 1 }
        if let capture = next.capture, capture.phase == "recording" {
            let start = Date().addingTimeInterval(-capture.elapsedMs / 1000)
            // Keep the running clock unless the daemon's elapsed time drifted by more than a second.
            if recordingStart.map({ abs($0.timeIntervalSince(start)) > 1 }) ?? true { recordingStart = start }
        } else {
            recordingStart = nil
        }
        if let capture = next.capture {
            if !capture.starting, capture.phase != "stopping" { recordRequested = false }
            offers?.captureChanged(capture)
        }
        if next != previous { snap = next }
    }

    func submit() {
        let text = draft
        guard !sending, poller != nil, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        sending = true
        Task { [weak self] in
            let ok = await self?.poller?.sendToMain(text) ?? false
            guard let self else { return }
            self.sending = false
            self.sent = ok
            if ok, self.draft == text { self.draft = "" }
            try? await Task.sleep(for: .seconds(2))
            if self.sent == ok { self.sent = nil }
        }
    }

    /// The Record button, and "Listen" for a call. A second click ends the recording, or takes back
    /// a start that is not through yet.
    func toggleRecording() {
        guard capture?.phase != "stopping" else { return }
        let start = capture == nil
        if start { offers?.recordingRequested() }
        else if recordRequested { offers?.recordAnswered(.startFailed) }
        recordRequested = start
        recordFailure = nil
        send(.record(start: start))
    }

    func recordAnswered(_ failure: RecordFailure?) {
        recordRequested = false
        offers?.recordAnswered(failure)
        recordFailure = failure
        failureTimer?.cancel()
        guard failure != nil else { return }
        failureTimer = Task { [weak self] in
            // Long enough to read where the setting is, also when the next try fails the same way.
            try? await Task.sleep(for: .seconds(8))
            if !Task.isCancelled { self?.recordFailure = nil }
        }
    }

    func flashSnapshot(_ ok: Bool) {
        snapshotFlash = ok
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(2))
            if self?.snapshotFlash == ok { self?.snapshotFlash = nil }
        }
    }

    // MARK: Layout (points). The band hugs the notch; the open panel hangs below it.

    private var flanks: (left: Double, right: Double) {
        geometry.flanks(recording: capture != nil, snapshotting: snapshotting)
    }
    var leftFlank: CGFloat { flanks.left }
    var rightFlank: CGFloat { flanks.right }
    var bandHeight: CGFloat { geometry.hasNotch ? geometry.notchHeight : 26 }
    var bandWidth: CGFloat { geometry.notchWidth + leftFlank + rightFlank }
    var openWidth: CGFloat { max(bandWidth, 400) }
    /// The band, the open panel, or the drop well, whichever is showing.
    var surface: Surface { NotchCore.surface(dropping: dropping, prompt: meetingPrompt != nil, offer: offer, expanded: expanded) }
    var shapeSize: CGSize {
        switch surface {
        case .drop: return CGSize(width: max(bandWidth, 300), height: bandHeight + 64)
        case .prompt: return CGSize(width: max(bandWidth, 360), height: bandHeight + 86)
        case .hold, .offer: return CGSize(width: max(bandWidth, 400), height: bandHeight + offerHeight)
        case .panel: return CGSize(width: openWidth, height: bandHeight + panelHeight)
        case .band: return CGSize(width: bandWidth, height: bandHeight)
        }
    }
}
