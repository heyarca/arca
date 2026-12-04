import AppKit
import NotchCore

/// Everything the notch view draws. The panel controller and the poller write it.
@MainActor
final class NotchModel: ObservableObject {
    @Published var snap = NotchSnapshot()
    @Published var recent: [MeetingRow] = []
    @Published var index: MeetingIndex?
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
        if next != previous { snap = next }
    }

    // MARK: Layout (points). The band hugs the notch; the open panel hangs below it.

    var leftFlank: CGFloat { 38 }
    var rightFlank: CGFloat { snap.capture != nil ? 86 : 38 }
    var bandHeight: CGFloat { geometry.hasNotch ? geometry.notchHeight : 26 }
    var bandWidth: CGFloat { geometry.notchWidth + leftFlank + rightFlank }
    var openWidth: CGFloat { max(bandWidth, 380) }
    /// The band, the open panel, or the drop well, whichever is showing.
    var shapeSize: CGSize {
        if dropping { return CGSize(width: max(bandWidth, 300), height: bandHeight + 64) }
        if expanded { return CGSize(width: openWidth, height: bandHeight + panelHeight) }
        return CGSize(width: bandWidth, height: bandHeight)
    }
}
