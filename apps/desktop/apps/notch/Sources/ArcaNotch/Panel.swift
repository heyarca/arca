import AppKit
import SwiftUI
import NotchCore

/// A borderless, non-activating panel pinned to the top center of the notched screen, on every
/// Space and over full-screen apps. Its frame never changes size; only the SwiftUI shape inside
/// animates. The panel ignores the mouse except while the pointer is over the visible shape, so
/// the transparent rest of it never steals a click, a hover or a drop from the app below.
@MainActor
final class NotchPanel {
    let model: NotchModel
    private let panel: KeyPanel
    private var screen: NSScreen
    private var monitors: [Any] = []
    private var openTimer: Timer?
    private var closeTimer: Timer?
    private var lastLook = Date.distantPast

    static let size = NSSize(width: 520, height: 680)

    init(model: NotchModel, screen: NSScreen) {
        self.model = model
        self.screen = screen
        panel = KeyPanel(contentRect: NSRect(origin: .zero, size: Self.size),
                         styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        // Key only for the message field, and never by activating Arca: the app in front keeps focus.
        panel.becomesKeyOnlyIfNeeded = true
        panel.level = .statusBar
        panel.backgroundColor = .clear
        panel.isOpaque = false
        panel.hasShadow = false
        panel.isMovable = false
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.ignoresMouseEvents = true
        panel.collectionBehavior = [.canJoinAllSpaces, .stationary, .fullScreenAuxiliary, .ignoresCycle]
        // Dev only (the Studio proof): draw in one appearance whatever the system is set to.
        #if DEBUG
        if let name = ProcessInfo.processInfo.environment["ARCA_NOTCH_APPEARANCE"] {
            panel.appearance = NSAppearance(named: name == "dark" ? .darkAqua : .aqua)
        }
        #endif

        let root = DropView(frame: NSRect(origin: .zero, size: Self.size))
        root.panel = self
        let hosting = FirstClickHostingView(rootView: NotchView(model: model))
        hosting.frame = root.bounds
        hosting.autoresizingMask = [.width, .height]
        hosting.sizingOptions = []
        root.addSubview(hosting)
        panel.contentView = root
        place()
        panel.orderFrontRegardless()

        // Mouse-move monitors need no permission. They only run while the pointer moves.
        let moved: (NSEvent) -> Void = { [weak self] _ in
            MainActor.assumeIsolated { self?.pointerMoved(NSEvent.mouseLocation) }
        }
        let kinds: NSEvent.EventTypeMask = [.mouseMoved, .leftMouseDragged]
        if let global = NSEvent.addGlobalMonitorForEvents(matching: kinds, handler: moved) { monitors.append(global) }
        if let local = NSEvent.addLocalMonitorForEvents(matching: kinds, handler: { moved($0); return $0 }) { monitors.append(local) }
        // Clicking another app ends typing; the panel folds once the pointer is away.
        resign = NotificationCenter.default.addObserver(forName: NSWindow.didResignKeyNotification, object: panel, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.model.typing = false
                self.pointerMoved(NSEvent.mouseLocation)
            }
        }
        model.onEscape = { [weak self] in self?.setExpanded(false) }
    }

    var offerVisible: Bool {
        panel.isVisible && panel.occlusionState.contains(.visible) &&
            model.shapeSize.height <= min(Self.size.height, screen.frame.height)
    }

    private var resign: Any?

    func close() {
        for monitor in monitors { NSEvent.removeMonitor(monitor) }
        monitors = []
        if let resign { NotificationCenter.default.removeObserver(resign) }
        openTimer?.invalidate()
        closeTimer?.invalidate()
        panel.orderOut(nil)
        panel.close()
    }

    private var centerX: CGFloat { screen.frame.midX + model.geometry.centerOffset }
    private var top: CGFloat { screen.frame.maxY - model.geometry.topInset }

    private func place() {
        panel.setFrame(NSRect(x: centerX - Self.size.width / 2, y: top - Self.size.height,
                              width: Self.size.width, height: Self.size.height), display: true)
    }

    /// The visible shape in screen coordinates, with a small margin for the hover.
    private func shapeRect(margin: CGFloat) -> NSRect {
        let size = model.shapeSize
        return NSRect(x: centerX - size.width / 2 - margin, y: top - size.height - margin,
                      width: size.width + margin * 2, height: size.height + margin)
    }

    func pointerMoved(_ point: NSPoint) {
        let inside = shapeRect(margin: model.expanded ? 6 : 2).contains(point)
        if panel.ignoresMouseEvents == inside { panel.ignoresMouseEvents = !inside }
        if model.expanded {
            // While a message is being typed the panel stays, wherever the pointer goes.
            if inside || model.typing { closeTimer?.invalidate(); closeTimer = nil } else { scheduleClose() }
        } else if inside, !model.dropping, model.meetingPrompt == nil, !model.offer.visible {
            if openTimer == nil {
                openTimer = Timer.scheduledTimer(withTimeInterval: 0.15, repeats: false) { [weak self] _ in
                    MainActor.assumeIsolated { self?.setExpanded(true) }
                }
            }
        } else {
            openTimer?.invalidate()
            openTimer = nil
        }
        follow(point)
    }

    /// Eyes follow the pointer, at most 15 times a second and not for jitter.
    private func follow(_ point: NSPoint) {
        guard Date().timeIntervalSince(lastLook) > 0.066 else { return }
        let frame = screen.frame
        let x = max(-1, min(1, (point.x - frame.midX) / (frame.width / 2)))
        let y = max(-1, min(1, (frame.maxY - point.y) / 600))
        guard abs(x - model.look.x) > 0.06 || abs(y - model.look.y) > 0.06 else { return }
        lastLook = Date()
        model.look = CGPoint(x: x, y: y)
    }

    private func scheduleClose() {
        guard closeTimer == nil else { return }
        // A short grace so crossing the menu bar or overshooting an edge doesn't slam it shut.
        closeTimer = Timer.scheduledTimer(withTimeInterval: 0.35, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.setExpanded(false) }
        }
    }

    var onExpand: ((Bool) -> Void)?

    func setExpanded(_ value: Bool) {
        openTimer?.invalidate(); openTimer = nil
        closeTimer?.invalidate(); closeTimer = nil
        guard model.expanded != value else { return }
        model.expanded = value
        onExpand?(value)
        if !value {
            model.typing = false
            // Hand the keyboard back: a key panel would keep taking keys from the app in front.
            if panel.isKeyWindow { panel.orderOut(nil); panel.orderFrontRegardless() }
            panel.ignoresMouseEvents = !shapeRect(margin: 2).contains(NSEvent.mouseLocation)
        }
    }

    /// Clicking a row hands off to the main window; the panel folds away.
    func collapse() { setExpanded(false) }

    /// Draws the top of the panel into a PNG over a plain menu-bar backdrop, the notch in black.
    func snapshot(to path: String) -> Bool {
        guard let view = panel.contentView else { return false }
        let size = model.shapeSize
        let width = max(size.width, model.openWidth) + 80
        let height = min(Self.size.height, size.height + 40)
        let rect = NSRect(x: (view.bounds.width - width) / 2, y: view.bounds.height - height, width: width, height: height)
        guard let rep = view.bitmapImageRepForCachingDisplay(in: rect) else { return false }
        view.cacheDisplay(in: rect, to: rep)
        let image = NSImage(size: rect.size)
        image.lockFocus()
        NSColor(white: view.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? 0.16 : 0.9, alpha: 1).setFill()
        NSRect(origin: .zero, size: rect.size).fill()
        // Hardware occludes the panel, never the reverse. Match what the person sees.
        rep.draw(in: NSRect(origin: .zero, size: rect.size))
        if model.geometry.hasNotch {
            NSColor.black.setFill()
            NSRect(x: (width - model.geometry.notchWidth) / 2, y: height - model.geometry.notchHeight,
                   width: model.geometry.notchWidth, height: model.geometry.notchHeight).fill()
        }
        image.unlockFocus()
        guard let tiff = image.tiffRepresentation, let bitmap = NSBitmapImageRep(data: tiff),
              let png = bitmap.representation(using: .png, properties: [:]) else { return false }
        return (try? png.write(to: URL(fileURLWithPath: path))) != nil
    }

    // MARK: Drag and drop

    fileprivate func dropping(_ value: Bool) {
        guard model.dropping != value else { return }
        model.dropping = value
        if value { setExpanded(false) }
    }

    fileprivate func dropped(_ urls: [URL]) {
        dropping(false)
        let paths = urls.filter(\.isFileURL).map(\.path).prefix(10)
        if !paths.isEmpty { model.send(.attach(Array(paths))) }
    }
}

/// A borderless panel may take keys (the message field); it never becomes main.
final class KeyPanel: NSPanel {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }
}

/// Buttons in a non-activating panel must answer the first click.
private final class FirstClickHostingView<Content: View>: NSHostingView<Content> {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

/// Accepts files and images dragged onto the notch.
private final class DropView: NSView {
    weak var panel: NotchPanel?

    override init(frame: NSRect) {
        super.init(frame: frame)
        registerForDraggedTypes([.fileURL])
    }
    required init?(coder: NSCoder) { fatalError() }

    private func files(_ info: NSDraggingInfo) -> [URL] {
        info.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
    }

    override func draggingEntered(_ info: NSDraggingInfo) -> NSDragOperation {
        guard !files(info).isEmpty else { return [] }
        MainActor.assumeIsolated { panel?.dropping(true) }
        return .copy
    }
    override func draggingUpdated(_ info: NSDraggingInfo) -> NSDragOperation {
        files(info).isEmpty ? [] : .copy
    }
    override func draggingExited(_ info: NSDraggingInfo?) {
        MainActor.assumeIsolated { panel?.dropping(false) }
    }
    override func performDragOperation(_ info: NSDraggingInfo) -> Bool {
        let urls = files(info)
        MainActor.assumeIsolated { panel?.dropped(urls) }
        return !urls.isEmpty
    }
    override func concludeDragOperation(_ info: NSDraggingInfo?) {
        MainActor.assumeIsolated { panel?.dropping(false) }
    }
}
