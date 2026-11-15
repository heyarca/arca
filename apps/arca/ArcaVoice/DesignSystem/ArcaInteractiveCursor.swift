#if os(macOS)
import AppKit
import SwiftUI

extension View {
    /// Apply only to an action's label or trigger, after its hit-area sizing.
    func arcaInteractiveCursor(shape: ArcaCursorShape = .rectangle, enabled: Bool = true) -> some View {
        modifier(ArcaInteractiveCursorModifier(shape: shape, enabled: enabled))
    }
}

enum ArcaCursorShape: Equatable {
    case rectangle
    case capsule
    case circle
}

private struct ArcaInteractiveCursorModifier: ViewModifier {
    @Environment(\.isEnabled) private var isEnabled
    let shape: ArcaCursorShape
    let enabled: Bool

    func body(content: Content) -> some View {
        content.background {
            ArcaCursorRegion(enabled: isEnabled && enabled, shape: shape)
                // ImageRenderer cannot draw AppKit views, including empty ones.
                .opacity(0)
                .accessibilityHidden(true)
                .allowsHitTesting(false)
        }
    }
}

private struct ArcaCursorRegion: NSViewRepresentable {
    let enabled: Bool
    let shape: ArcaCursorShape

    func makeNSView(context: Context) -> ArcaCursorView {
        ArcaCursorView()
    }

    func updateNSView(_ view: ArcaCursorView, context: Context) {
        view.configure(enabled: enabled, shape: shape)
    }

    static func dismantleNSView(_ view: ArcaCursorView, coordinator: ()) {
        view.configure(enabled: false, shape: view.shape)
    }
}

/// A drawing-free, hit-transparent AppKit cursor owner. AppKit restores the cursor
/// when a registered rectangle is exited; this view never pushes a cursor stack.
class ArcaCursorView: NSView {
    private(set) var cursorEnabled = false
    private(set) var shape: ArcaCursorShape = .rectangle

    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override var acceptsFirstResponder: Bool { false }

    func configure(enabled: Bool, shape: ArcaCursorShape) {
        guard cursorEnabled != enabled || self.shape != shape else { return }
        cursorEnabled = enabled
        self.shape = shape
        invalidateCursorRegion()
    }

    override func resetCursorRects() {
        super.resetCursorRects()
        for rect in cursorRectangles {
            addCursorRect(rect, cursor: .pointingHand)
        }
    }

    // AppKit calls this for frame/bounds changes and ancestor scrolling/clipping.
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        invalidateCursorRegion()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        invalidateCursorRegion()
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        discardCursorRects()
        window?.invalidateCursorRects(for: self)
        super.viewWillMove(toWindow: newWindow)
    }

    private func invalidateCursorRegion() {
        discardCursorRects()
        window?.invalidateCursorRects(for: self)
    }

    var cursorRectangles: [NSRect] {
        guard cursorEnabled, window != nil, !isHiddenOrHasHiddenAncestor else { return [] }
        let visible = visibleRect.intersection(bounds)
        guard !visible.isEmpty else { return [] }
        guard shape != .rectangle else { return [visible] }

        // Cursor rectangles are rectangular. Inscribed one-device-pixel bands
        // respect curved content shapes without registering their inert corners.
        let radius = min(bounds.width, bounds.height) / 2
        guard radius > 0 else { return [] }
        let outer = shape == .circle
            ? NSRect(x: bounds.midX - radius, y: bounds.midY - radius,
                     width: radius * 2, height: radius * 2)
            : bounds
        let step = 1 / (window?.backingScaleFactor ?? 1)
        var rectangles: [NSRect] = []
        var y = outer.minY
        while y < outer.maxY {
            let top = min(y + step, outer.maxY)
            let distance = max(radius - (y - outer.minY), radius - (outer.maxY - top), 0)
            let inset = radius - sqrt(max(0, radius * radius - distance * distance))
            let band = NSRect(x: outer.minX + inset, y: y,
                              width: outer.width - 2 * inset, height: top - y)
                .intersection(visible)
            if !band.isEmpty { rectangles.append(band) }
            y = top
        }
        return rectangles
    }
}
#endif
