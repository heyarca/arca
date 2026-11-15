import AppKit
import SwiftUI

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
        checkImageRenderer()
        checkSwiftUIHosting()
        print("PASS: hit pass-through, no focus, enabled/disabled, resize, clipped/scroll, hidden, circle corners, removal")
        print("No app activation or input events. Physical hover still requires a live test.")
    }

    @MainActor static func regions(in view: NSView) -> [ArcaCursorView] {
        (view as? ArcaCursorView).map { [$0] } ?? view.subviews.flatMap { regions(in: $0) }
    }
    @MainActor static func settle(_ window: NSWindow) {
        window.contentView?.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        window.contentView?.layoutSubtreeIfNeeded()
    }
    @MainActor static func checkSwiftUIHosting() {
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 200, height: 100),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        func content(enabled: Bool) -> some View {
            Button {} label: { Text("Action").frame(width: 100, height: 40) }
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                .disabled(!enabled)
        }
        let host = NSHostingView(rootView: content(enabled: true))
        window.contentView = host
        settle(window)
        let initial = regions(in: host)
        precondition(initial.count == 1)
        precondition(initial[0].cursorEnabled)
        precondition(initial[0].bounds.size == NSSize(width: 100, height: 40))
        precondition(initial[0].hitTest(NSPoint(x: 10, y: 10)) == nil)
        precondition(!initial[0].cursorRectangles.isEmpty)
        host.rootView = content(enabled: false)
        settle(window)
        precondition(regions(in: host).allSatisfy { !$0.cursorEnabled && $0.cursorRectangles.isEmpty })
        host.rootView = content(enabled: true)
        settle(window)
        precondition(regions(in: host).allSatisfy { $0.cursorEnabled && !$0.cursorRectangles.isEmpty })
        window.contentView = NSView()
        settle(window)
        precondition(initial.allSatisfy { $0.window == nil && $0.cursorRectangles.isEmpty })
        window.close()
        print("PASS: real SwiftUI Button background region exists at label geometry; Environment.isEnabled disables/re-enables; replacement detaches; nil hitTest")
    }
    @MainActor static func checkImageRenderer() {
        let plain = Text("Action").frame(width: 100, height: 40).background(Color.blue)
        let decorated = plain.arcaInteractiveCursor()
        let before = ImageRenderer(content: plain).cgImage!
        let after = ImageRenderer(content: decorated).cgImage!
        let a = NSBitmapImageRep(cgImage: before)
        let b = NSBitmapImageRep(cgImage: after)
        precondition(a.pixelsWide == b.pixelsWide && a.pixelsHigh == b.pixelsHigh)
        for x in 0..<a.pixelsWide {
            for y in 0..<a.pixelsHigh {
                precondition(a.colorAt(x: x, y: y) == b.colorAt(x: x, y: y))
            }
        }
        print("PASS: ImageRenderer cursor modifier pixels exactly match undecorated content")
    }
}
