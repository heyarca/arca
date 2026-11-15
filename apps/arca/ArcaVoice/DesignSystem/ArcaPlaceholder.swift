#if os(macOS)
import SwiftUI

extension View {
    func arcaPlaceholder(_ text: String, isEmpty: Bool, size: CGFloat = 16,
                         lineHeight: CGFloat = 20, tracking: CGFloat = -0.16) -> some View {
        modifier(ArcaPlaceholder(text: text, isEmpty: isEmpty, size: size, lineHeight: lineHeight, tracking: tracking))
    }
}

private struct ArcaPlaceholder: ViewModifier {
    let text: String
    let isEmpty: Bool
    let size: CGFloat
    let lineHeight: CGFloat
    let tracking: CGFloat
    @State private var composing = false

    func body(content: Content) -> some View {
        content
            .background(ArcaPlaceholderAnchor(composing: $composing))
            .overlay(alignment: .leading) {
                if isEmpty, !composing {
                    Text(text)
                        .arcaTypography(size: size, lineHeight: lineHeight, tracking: tracking)
                        .foregroundStyle(ArcaTheme.placeholder)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
            }
            .onChange(of: isEmpty) { _, empty in
                if empty { composing = false }
            }
            .accessibilityLabel(text)
    }
}

private struct ArcaPlaceholderAnchor: NSViewRepresentable {
    @Binding var composing: Bool

    func makeNSView(context: Context) -> AnchorView {
        let view = AnchorView()
        view.report = { composing = $0 }
        let center = NotificationCenter.default
        center.addObserver(view, selector: #selector(AnchorView.textChanged(_:)), name: NSText.didChangeNotification, object: nil)
        center.addObserver(view, selector: #selector(AnchorView.editingEnded(_:)), name: NSText.didEndEditingNotification, object: nil)
        return view
    }

    func updateNSView(_ view: AnchorView, context: Context) {}

    static func dismantleNSView(_ view: AnchorView, coordinator: ()) {
        NotificationCenter.default.removeObserver(view)
    }

    final class AnchorView: NSView {
        var report: (Bool) -> Void = { _ in }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        @objc func textChanged(_ note: Notification) {
            guard let editor = ownEditor(note) else { return }
            if editor.hasMarkedText() {
                report(!editor.string.isEmpty)
            } else if editor.string.isEmpty {
                Task { report(false) }
            }
        }

        @objc func editingEnded(_ note: Notification) {
            if ownEditor(note) != nil { Task { report(false) } }
        }

        private func ownEditor(_ note: Notification) -> NSTextView? {
            guard let editor = note.object as? NSTextView, let window, editor.window === window,
                  editor.convert(editor.bounds, to: nil).intersects(convert(bounds, to: nil)) else { return nil }
            return editor
        }
    }
}
#endif
