#if DEBUG && os(macOS)
import SwiftUI
import SwiftData
import AppKit
import ArcaVoiceKit

/// Clicks the real Library and Actions segment controls in an off-screen window
/// and records whether the click changed the selection. Mouse events go only to
/// that window; nothing reaches the system event stream.
@MainActor
enum MacTabHitAreaPreviews {
    private final class ModeBox {
        var mode: ArcaSection
        init(_ mode: ArcaSection) { self.mode = mode }
    }

    private struct Point {
        let segment: String
        let kind: String
        let x: CGFloat
        var sampleX: CGFloat?
    }

    /// Segment rows sit at y 72...116 in both list columns (14 top padding,
    /// 44 header, 14 spacing, 4 inner padding); 94 is the vertical centre.
    private static let rowY: CGFloat = 94

    static func render(to directory: URL) {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self, SpeakerRecord.self,
                             SessionNote.self, TodoTask.self, TaskStep.self, ChatLogEntry.self, MemoryFact.self,
                             ReplyProposal.self, ActionProposal.self])
        guard let container = try? ModelContainer(for: schema,
            configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true)) else { return }
        var lines: [String] = ["# Synthetic clicks in an off-screen 1208x900 window. Each line is a fresh window."]

        // Library list column: 300 wide, segments x 16...284, two 134 pt halves.
        let library: [(ArcaSection, Point)] = [
            (.library, Point(segment: "Wiki", kind: "text", x: 217)),
            (.library, Point(segment: "Wiki", kind: "empty", x: 265)),
            (.library, Point(segment: "Wiki", kind: "empty", x: 165)),
            (.wiki, Point(segment: "Recordings", kind: "text", x: 83)),
            (.wiki, Point(segment: "Recordings", kind: "empty", x: 30)),
            (.wiki, Point(segment: "Recordings", kind: "empty", x: 137)),
        ]
        for (start, point) in library {
            let box = ModeBox(start)
            let binding = Binding(get: { box.mode }, set: { box.mode = $0 })
            let view = CompanionLibraryView(selectedSession: .constant(nil), showRecorder: .constant(false), mode: binding)
                .environment(AppServices.shared.coordinator).modelContainer(container)
            let changed = click(view, at: point.x) { box.mode != start }
            lines.append("site=CompanionLibraryView.segment start=\(start.rawValue) target=\(point.segment) point=\(point.kind) topLeft=(\(Int(point.x)),\(Int(rowY))) after=\(box.mode.rawValue) result=\(changed ? "hit" : "miss")")
        }

        // Actions list column: 374 wide at 1208, segments x 16...358, three 114 pt thirds.
        let actions: [(MacActionsContent.Segment, Point)] = [
            (.needsYou, Point(segment: "Running", kind: "text", x: 187, sampleX: 236)),
            (.needsYou, Point(segment: "Running", kind: "empty", x: 236, sampleX: 236)),
            (.needsYou, Point(segment: "Running", kind: "empty", x: 138, sampleX: 236)),
            (.needsYou, Point(segment: "Done", kind: "text", x: 301, sampleX: 350)),
            (.needsYou, Point(segment: "Done", kind: "empty", x: 350, sampleX: 350)),
            (.done, Point(segment: "Needs you", kind: "text", x: 73, sampleX: 22)),
            (.done, Point(segment: "Needs you", kind: "empty", x: 22, sampleX: 22)),
        ]
        for (start, point) in actions {
            let view = MacActionsContent.preview(tasks: [], replies: [], proposals: [], sessions: [], segment: start)
                .modelContainer(container)
            // The selection is private state, so read it from the pixels: only the
            // selected segment draws the surface3 capsule behind its empty part.
            let changed = click(view, at: point.x, sampleX: point.sampleX) { false }
            lines.append("site=MacActionsPane.segment start=\(start) target=\(point.segment) point=\(point.kind) topLeft=(\(Int(point.x)),\(Int(rowY))) result=\(changed ? "hit" : "miss")")
        }
        try? lines.joined(separator: "\n").appending("\n")
            .write(to: directory.appendingPathComponent("mac-tab-hit-areas.txt"), atomically: true, encoding: .utf8)
    }

    private static func click<V: View>(_ view: V, at x: CGFloat, sampleX: CGFloat? = nil,
                                       changed: () -> Bool) -> Bool {
        let size = NSSize(width: 1208, height: 900)
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.appearance = NSAppearance(named: .aqua)
        let host = NSHostingView(rootView: view.environment(\.colorScheme, .light)
            .frame(width: size.width, height: size.height))
        window.contentView = host
        window.setFrameOrigin(NSPoint(x: -10_000, y: -10_000))
        window.orderBack(nil)
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        let before = sampleX.flatMap { pixel(host, x: $0) }
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            if let event = NSEvent.mouseEvent(with: type, location: NSPoint(x: x, y: size.height - rowY),
                                              modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                              windowNumber: window.windowNumber, context: nil, eventNumber: 0,
                                              clickCount: 1, pressure: 1) {
                window.sendEvent(event)
            }
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.3))
        var result = changed()
        if let before, let sampleX, let after = pixel(host, x: sampleX) {
            result = abs(before.redComponent - after.redComponent) + abs(before.greenComponent - after.greenComponent)
                + abs(before.blueComponent - after.blueComponent) > 0.03
        }
        window.contentView = nil
        window.close()
        return result
    }

    private static func pixel(_ host: NSView, x: CGFloat) -> NSColor? {
        host.layoutSubtreeIfNeeded()
        guard let bitmap = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { return nil }
        host.cacheDisplay(in: host.bounds, to: bitmap)
        let scale = CGFloat(bitmap.pixelsWide) / host.bounds.width
        return bitmap.colorAt(x: Int(x * scale), y: Int(rowY * scale))?.usingColorSpace(.deviceRGB)
    }
}
#endif
