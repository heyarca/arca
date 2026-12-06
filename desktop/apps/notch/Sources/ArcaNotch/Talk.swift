import AppKit
import SwiftUI
import NotchCore

// Talk: Arca drops out of the notch onto the screen and holds a voice conversation. The window runs
// the voice session (its microphone, recognizer and voice); this overlay is the character that shows
// what the session is doing. It falls with a spring, can be dragged anywhere and flicked, hops when
// poked, and hops back up into the notch on close, Escape or a double click.

@MainActor
final class TalkModel: ObservableObject {
    @Published var phase: TalkPhase?
    @Published var pulse = 0
    @Published var copy: Copy
    let art: NSImage?
    var close: () -> Void = {}

    init(art: NSImage?, copy: Copy) {
        self.art = art
        self.copy = copy
    }

    var mood: Mood {
        switch phase {
        case .listening?: return .listening
        case .preparing?, .thinking?: return .thinking
        case .speaking?: return .celebrate
        case .error?: return .needsYou
        case .idle?, nil: return .idle
        }
    }
}

private struct TalkView: View {
    @ObservedObject var model: TalkModel
    let grab: (DragGesture.Value) -> Void
    let release: (DragGesture.Value) -> Void
    @State private var hover = false

    var body: some View {
        VStack(spacing: 6) {
            PetView(art: model.art, size: 104, mood: model.mood, pulse: model.pulse)
                .shadow(color: .black.opacity(0.28), radius: 10, y: 6)
            Text(model.copy.talkPhase(model.phase))
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(model.phase == .error ? Color(red: 0.91, green: 0.34, blue: 0.16) : Color(white: 0.93))
                .padding(.horizontal, 10)
                .frame(height: 24)
                .background(Capsule().fill(.black))
                .accessibilityAddTraits(.updatesFrequently)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(Rectangle())
        .gesture(DragGesture(minimumDistance: 0, coordinateSpace: .global).onChanged(grab).onEnded(release))
        .overlay(alignment: .topTrailing) {
            Button { model.close() } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 9, weight: .bold))
                    .foregroundStyle(Color(white: 0.93))
                    .frame(width: 20, height: 20)
                    .background(Circle().fill(.black))
            }
            .buttonStyle(.plain)
            .opacity(hover ? 1 : 0)
            .padding(10)
            .accessibilityLabel(model.copy.close)
        }
        .onHover { hover = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(model.copy.talk)
    }
}

/// A borderless panel that may take Escape, sits above other windows and may leave the visible frame.
private final class OverlayPanel: NSPanel {
    var onEscape: (() -> Void)?
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }
    override func cancelOperation(_ sender: Any?) { onEscape?() }
    override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect { frameRect }
}

private final class FirstClickHost<Content: View>: NSHostingView<Content> {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

@MainActor
final class TalkOverlay {
    let model: TalkModel
    private let panel: OverlayPanel
    private let screen: NSScreen
    private let reduceMotion = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    private var timer: Timer?
    private var velocity = CGVector.zero
    private var springTarget: CGPoint?
    private var drag: (mouse: NSPoint, origin: NSPoint, samples: [(NSPoint, TimeInterval)])?
    private var lastTap = Date.distantPast
    private var closing = false
    /// Called once the overlay is gone (closed here or by the session ending).
    var onClosed: () -> Void = {}

    static let size = NSSize(width: 150, height: 160)

    init(art: NSImage?, copy: Copy, screen: NSScreen) {
        model = TalkModel(art: art, copy: copy)
        self.screen = screen
        panel = OverlayPanel(contentRect: NSRect(origin: .zero, size: Self.size),
                             styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.level = .statusBar
        panel.backgroundColor = .clear
        panel.isOpaque = false
        panel.hasShadow = false
        panel.isMovable = false
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        let host = FirstClickHost(rootView: TalkView(model: model,
            grab: { [weak self] _ in MainActor.assumeIsolated { self?.grab() } },
            release: { [weak self] value in MainActor.assumeIsolated { self?.release(value) } }))
        host.frame = NSRect(origin: .zero, size: Self.size)
        host.autoresizingMask = [.width, .height]
        panel.contentView = host
        panel.onEscape = { [weak self] in self?.dismiss() }
        model.close = { [weak self] in self?.dismiss() }
    }

    private var notchPoint: NSPoint { NSPoint(x: screen.frame.midX - Self.size.width / 2, y: screen.frame.maxY - Self.size.height * 0.35) }
    private var restPoint: NSPoint { NSPoint(x: screen.frame.midX - Self.size.width / 2, y: screen.frame.maxY - 150 - Self.size.height) }

    /// Falls out of the notch and lands with a bounce.
    func show() {
        if reduceMotion {
            panel.setFrameOrigin(restPoint)
            panel.alphaValue = 0
            panel.makeKeyAndOrderFront(nil)
            NSAnimationContext.runAnimationGroup { $0.duration = 0.15; panel.animator().alphaValue = 1 }
            return
        }
        panel.setFrameOrigin(notchPoint)
        panel.alphaValue = 1
        panel.makeKeyAndOrderFront(nil)
        velocity = CGVector(dx: 0, dy: -260)
        springTarget = restPoint
        run()
    }

    /// Hops once, then rises back into the notch.
    func dismiss() {
        guard !closing else { return }
        closing = true
        stop()
        let finish: @Sendable () -> Void = { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.panel.orderOut(nil)
                self.panel.close()
                self.onClosed()
            }
        }
        if reduceMotion {
            NSAnimationContext.runAnimationGroup({ $0.duration = 0.15; panel.animator().alphaValue = 0 }, completionHandler: finish)
            return
        }
        model.pulse += 1
        let target = NSRect(x: screen.frame.midX - 14, y: screen.frame.maxY - 20, width: 28, height: 28)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.22) { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                NSAnimationContext.runAnimationGroup({ context in
                    context.duration = 0.32
                    context.timingFunction = CAMediaTimingFunction(controlPoints: 0.5, 0, 0.9, 0.4)
                    self.panel.animator().setFrame(target, display: true)
                    self.panel.animator().alphaValue = 0
                }, completionHandler: finish)
            }
        }
    }

    // MARK: Dragging, flicking, poking

    private func grab() {
        let mouse = NSEvent.mouseLocation
        if drag == nil {
            stop()
            drag = (mouse, panel.frame.origin, [])
        }
        guard var current = drag else { return }
        panel.setFrameOrigin(NSPoint(x: current.origin.x + mouse.x - current.mouse.x, y: current.origin.y + mouse.y - current.mouse.y))
        current.samples.append((mouse, ProcessInfo.processInfo.systemUptime))
        current.samples = current.samples.suffix(5)
        drag = current
    }

    private func release(_ value: DragGesture.Value) {
        guard let current = drag else { return }
        drag = nil
        let moved = hypot(value.translation.width, value.translation.height)
        if moved < 4 {
            let now = Date()
            if now.timeIntervalSince(lastTap) < NSEvent.doubleClickInterval { dismiss(); return }
            lastTap = now
            if !reduceMotion { model.pulse += 1 }
            return
        }
        guard !reduceMotion, let first = current.samples.first, let last = current.samples.last, last.1 > first.1 else { return }
        let dt = last.1 - first.1
        velocity = CGVector(dx: (last.0.x - first.0.x) / dt, dy: (last.0.y - first.0.y) / dt)
        let speed = hypot(velocity.dx, velocity.dy)
        if speed > 2400 { velocity = CGVector(dx: velocity.dx * 2400 / speed, dy: velocity.dy * 2400 / speed) }
        springTarget = nil
        if speed > 60 { run() }
    }

    private func stop() {
        timer?.invalidate()
        timer = nil
    }

    private func run() {
        stop()
        var last = ProcessInfo.processInfo.systemUptime
        let timer = Timer(timeInterval: 1.0 / 120, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                let now = ProcessInfo.processInfo.systemUptime
                let dt = min(1.0 / 30, now - last)
                last = now
                self?.step(dt)
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    /// One physics step: the drop's spring, or a flick's glide that bounces off the screen edges.
    private func step(_ dt: Double) {
        var origin = panel.frame.origin
        if let target = springTarget {
            // Under-damped (ζ ≈ 0.4): one clear bounce and a small second one.
            let stiffness = 170.0, damping = 11.0
            velocity.dx += (-stiffness * (origin.x - target.x) - damping * velocity.dx) * dt
            velocity.dy += (-stiffness * (origin.y - target.y) - damping * velocity.dy) * dt
            origin.x += velocity.dx * dt
            origin.y += velocity.dy * dt
            if hypot(origin.x - target.x, origin.y - target.y) < 0.5, hypot(velocity.dx, velocity.dy) < 5 {
                origin = target
                springTarget = nil
                stop()
            }
        } else {
            origin.x += velocity.dx * dt
            origin.y += velocity.dy * dt
            let friction = pow(0.03, dt)
            velocity.dx *= friction
            velocity.dy *= friction
            let bounds = screen.visibleFrame
            let size = Self.size
            if origin.x < bounds.minX { origin.x = bounds.minX; velocity.dx = abs(velocity.dx) * 0.5 }
            if origin.x + size.width > bounds.maxX { origin.x = bounds.maxX - size.width; velocity.dx = -abs(velocity.dx) * 0.5 }
            if origin.y < bounds.minY { origin.y = bounds.minY; velocity.dy = abs(velocity.dy) * 0.5 }
            if origin.y + size.height > bounds.maxY { origin.y = bounds.maxY - size.height; velocity.dy = -abs(velocity.dy) * 0.5 }
            if hypot(velocity.dx, velocity.dy) < 15 { stop() }
        }
        panel.setFrameOrigin(origin)
    }

    // MARK: The window's voice session

    /// A phase from the window. When a live session ends on its own, Arca goes back up.
    func phase(_ next: TalkPhase) {
        let previous = model.phase
        model.phase = next
        if next != previous, next == .listening || next == .speaking, !reduceMotion { model.pulse += 1 }
        if next == .idle, previous?.live == true { dismiss() }
        if next == .error {
            DispatchQueue.main.asyncAfter(deadline: .now() + 3) { [weak self] in
                MainActor.assumeIsolated { if self?.model.phase == .error { self?.dismiss() } }
            }
        }
    }

    func snapshot(to path: String) -> Bool {
        guard let view = panel.contentView, let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return false }
        view.cacheDisplay(in: view.bounds, to: rep)
        guard let png = rep.representation(using: .png, properties: [:]) else { return false }
        return (try? png.write(to: URL(fileURLWithPath: path))) != nil
    }
}
