#if os(macOS)
import AppKit
import SwiftUI
import WebKit
import ArcaVoiceKit

@MainActor
enum MacBrowserGeometry {
    static let windowBorder: CGFloat = 1
    static let panelWidth: CGFloat = 374
    static let dividerWidth: CGFloat = 1
    static let pageInset: CGFloat = 16
    static let toolbarTop: CGFloat = 14
    static let toolbarRowHeight: CGFloat = 43
    static let toolbarBottom: CGFloat = 10
    static let viewportBottomSpace: CGFloat = 11
    static var windowSize: CGSize {
        CGSize(width: BrowserAgent.viewport.width + pageInset + dividerWidth + panelWidth + 2 * windowBorder,
               height: BrowserAgent.viewport.height + toolbarTop + toolbarRowHeight
                    + toolbarBottom + pageInset + viewportBottomSpace + 2 * windowBorder)
    }
}

@MainActor
enum BrowserAgentWindow {
    private static var window: NSWindow?
    private static let windowDelegate = WindowDelegate()

    @MainActor
    private final class WindowDelegate: NSObject, NSWindowDelegate {
        func windowWillResize(_ sender: NSWindow, to frameSize: NSSize) -> NSSize {
            let minimum = MacBrowserGeometry.windowSize
            return NSSize(width: max(frameSize.width, minimum.width), height: max(frameSize.height, minimum.height))
        }

        func windowWillClose(_ notification: Notification) {
            BrowserAgentWindow.window = nil
        }
    }

    static func present() {
        if window == nil {
            let size = MacBrowserGeometry.windowSize
            let w = NSWindow(contentRect: NSRect(origin: .zero, size: size),
                styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                backing: .buffered, defer: false)
            w.title = L("ARCA 브라우저", "ARCA Browser")
            w.titleVisibility = .hidden
            w.titlebarAppearsTransparent = true
            w.isReleasedWhenClosed = false
            let toolbar = NSToolbar(identifier: "arca-browser")
            toolbar.displayMode = .iconOnly
            w.toolbar = toolbar
            w.toolbarStyle = .unified
            w.titlebarSeparatorStyle = .none
            w.layoutIfNeeded()
            let titleBarHeight = w.frame.height - w.contentLayoutRect.height
            let hosting = NSHostingController(rootView: BrowserAgentView()
                .frame(minWidth: size.width, minHeight: size.height - titleBarHeight)
                .ignoresSafeArea())
            hosting.sizingOptions = []
            w.delegate = windowDelegate
            w.contentViewController = hosting
            w.setFrame(NSRect(origin: w.frame.origin, size: size), display: false)
            w.center()
            window = w
        }
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }
}

struct BrowserAgentView: View {
    @State private var agent = BrowserAgent.shared
    @State private var addressText = ""
    @State private var taskText = ""

    var body: some View {
        MacBrowserContent(
            addressText: $addressText,
            taskText: $taskText,
            currentURL: agent.currentURL,
            currentTask: agent.currentTask,
            status: agent.status,
            isRunning: agent.isRunning,
            isAvailable: agent.isAvailable,
            canGoBack: agent.webView.canGoBack,
            canGoForward: agent.webView.canGoForward,
            pendingKind: agent.pending?.kind,
            pendingText: agent.pending?.text,
            steps: agent.steps,
            lastResult: agent.lastResult,
            goBack: { agent.webView.goBack() },
            goForward: { agent.webView.goForward() },
            reload: { agent.webView.reload() },
            navigate: { agent.load(addressText) },
            start: startTask,
            stop: { agent.cancel() },
            resolvePending: { agent.resolvePending($0) }
        ) {
            WebViewContainer(webView: agent.webView)
                .frame(width: BrowserAgent.viewport.width, height: BrowserAgent.viewport.height)
        }
    }

    private func startTask() {
        let task = taskText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !task.isEmpty, !agent.isRunning, agent.isAvailable else { return }
        taskText = ""
        Task { for await _ in agent.run(task: task) {} }
    }
}

/// Hosts the agent's single WKWebView instance at its model-coordinate size.
struct WebViewContainer: NSViewRepresentable {
    let webView: WKWebView
    func makeNSView(context: Context) -> WKWebView { webView }
    func updateNSView(_ nsView: WKWebView, context: Context) {}
}
#endif
