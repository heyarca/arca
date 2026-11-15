import AppKit

@MainActor
final class RecordingCursorView: ArcaCursorView {
    var registrations: [NSRect] = []

    override func addCursorRect(_ rect: NSRect, cursor: NSCursor) {
        precondition(cursor === NSCursor.pointingHand)
        registrations.append(rect)
        super.addCursorRect(rect, cursor: cursor)
    }

    override func discardCursorRects() {
        registrations.removeAll()
        super.discardCursorRects()
    }
}

@main
struct CursorProbe {
    @MainActor static func main() {
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 240, height: 160),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 240, height: 160))
        window.contentView = root
        let clip = NSClipView(frame: NSRect(x: 10, y: 10, width: 100, height: 60))
        let document = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        root.addSubview(clip)
        clip.documentView = document
        let cursor = RecordingCursorView(frame: NSRect(x: 20, y: 20, width: 100, height: 40))
        document.addSubview(cursor)
        cursor.configure(enabled: true, shape: .rectangle)
        cursor.resetCursorRects()
        precondition(cursor.registrations == cursor.cursorRectangles)
        precondition(cursor.hitTest(NSPoint(x: 30, y: 30)) == nil)
        precondition(!cursor.acceptsFirstResponder)
        precondition(cursor.cursorRectangles == [NSRect(x: 0, y: 0, width: 80, height: 40)])
        precondition(document.hitTest(NSPoint(x: 30, y: 30)) === document)
        cursor.configure(enabled: false, shape: .rectangle)
        precondition(cursor.registrations.isEmpty)
        cursor.resetCursorRects()
        precondition(cursor.registrations.isEmpty)
        precondition(cursor.cursorRectangles.isEmpty)
        cursor.configure(enabled: true, shape: .rectangle)
        cursor.frame.size.width = 50
        cursor.updateTrackingAreas()
        precondition(cursor.cursorRectangles == [cursor.bounds])
        clip.scroll(to: NSPoint(x: 150, y: 0))
        cursor.updateTrackingAreas()
        precondition(cursor.cursorRectangles.isEmpty)
        clip.scroll(to: .zero)
        cursor.isHidden = true
        precondition(cursor.cursorRectangles.isEmpty)
        cursor.isHidden = false
        cursor.configure(enabled: true, shape: .circle)
        precondition(!cursor.cursorRectangles.isEmpty)
        precondition(cursor.cursorRectangles.allSatisfy { !$0.contains(NSPoint.zero) })
        cursor.removeFromSuperview()
        precondition(cursor.registrations.isEmpty)
        precondition(cursor.cursorRectangles.isEmpty)
        window.close()
        print("PASS: hit pass-through, no focus, enabled/disabled, resize, clipped/scroll, hidden, circle corners, removal")
        print("No app activation or input events. Physical hover still requires a live test.")
    }
}
