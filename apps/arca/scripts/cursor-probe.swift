import AppKit
import SwiftUI

@main
struct CursorProbe {
    @MainActor static func label() -> some View {
        Text("Action").frame(width: 100, height: 40)
            .background(Color.blue.opacity(0.15))
            .contentShape(Rectangle())
    }

    @MainActor static func control(enabled: Bool, decorated: Bool, cursorEnabled: Bool = true) -> some View {
        let button = Button {} label: { label() }.buttonStyle(.plain)
        return Group {
            if decorated { button.arcaInteractiveCursor(enabled: cursorEnabled) }
            else { button }
        }.disabled(!enabled)
    }

    @MainActor static func assertSamePixels<A: View, B: View>(_ first: A, _ second: B) {
        let a = NSBitmapImageRep(cgImage: ImageRenderer(content: first).cgImage!)
        let b = NSBitmapImageRep(cgImage: ImageRenderer(content: second).cgImage!)
        precondition(a.pixelsWide == b.pixelsWide && a.pixelsHigh == b.pixelsHigh)
        for x in 0..<a.pixelsWide {
            for y in 0..<a.pixelsHigh {
                precondition(a.colorAt(x: x, y: y) == b.colorAt(x: x, y: y))
            }
        }
    }

    @MainActor static func main() {
        _ = NSApplication.shared
        for enabled in [true, false] {
            for cursorEnabled in [true, false] {
                assertSamePixels(control(enabled: enabled, decorated: false),
                                 control(enabled: enabled, decorated: true, cursorEnabled: cursorEnabled))
            }
        }
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 100, height: 40),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let host = NSHostingView(rootView: control(enabled: true, decorated: true))
        window.contentView = host
        for enabled in [true, false, true] {
            host.rootView = control(enabled: enabled, decorated: true)
            host.layoutSubtreeIfNeeded()
            precondition(host.fittingSize == NSSize(width: 100, height: 40))
            precondition(host.hitTest(NSPoint(x: 50, y: 20)) != nil)
        }
        window.contentView = NSView()
        precondition(host.window == nil)
        window.close()
        print("PASS: public pointerStyle modifier preserves ImageRenderer pixels for enabled/disabled and opt-out controls")
        print("PASS: native hosting retains 100x40 geometry and hit-test reachability through enabled/disabled updates and detaches on removal")
        print("No activation/input events. Actual pointer shape, click delivery, clipping and nested/adjacent hover require the live probe.")
    }
}
