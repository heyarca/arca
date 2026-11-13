#if os(macOS)
import SwiftUI
import AppKit
import ArcaVoiceKit

struct MacGrowingTextEditor: NSViewRepresentable {
    @Binding var text: String
    @Environment(\.colorScheme) private var colorScheme
    var focusRequest = 0
    var minimumHeight: CGFloat = 20
    var maximumHeight: CGFloat = 160

    func makeCoordinator() -> Coordinator { Coordinator(text: $text) }

    func makeNSView(context: Context) -> NSScrollView {
        let scrollView = NSScrollView()
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay

        let textView = NSTextView()
        textView.isRichText = false
        textView.allowsUndo = true
        textView.drawsBackground = false
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = .width
        textView.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textView.textContainerInset = .zero
        textView.textContainer?.lineFragmentPadding = 0
        textView.textContainer?.widthTracksTextView = true
        textView.delegate = context.coordinator
        textView.setAccessibilityLabel(L("메모", "Rough notes"))
        _ = ArcaFont.font(15)
        let paragraph = NSMutableParagraphStyle()
        paragraph.minimumLineHeight = 20
        paragraph.maximumLineHeight = 20
        let attributes: [NSAttributedString.Key: Any] = [
            .font: NSFont(name: "PlusJakartaSans-Regular", size: 15) ?? NSFont.systemFont(ofSize: 15),
            .foregroundColor: NSColor(ArcaTheme.ink),
            .paragraphStyle: paragraph,
            .kern: -0.15
        ]
        context.coordinator.attributes = attributes
        context.coordinator.colorScheme = colorScheme
        textView.typingAttributes = attributes
        textView.textColor = NSColor(ArcaTheme.ink)
        scrollView.documentView = textView
        return scrollView
    }

    func updateNSView(_ scrollView: NSScrollView, context: Context) {
        context.coordinator.text = $text
        guard let textView = scrollView.documentView as? NSTextView else { return }
        if context.coordinator.colorScheme != colorScheme, !textView.hasMarkedText() {
            let color = NSColor(ArcaTheme.ink)
            context.coordinator.attributes[.foregroundColor] = color
            context.coordinator.colorScheme = colorScheme
            textView.typingAttributes = context.coordinator.attributes
            textView.textColor = color
        }
        if !textView.hasMarkedText(), textView.string != text {
            textView.textStorage?.setAttributedString(
                NSAttributedString(string: text, attributes: context.coordinator.attributes))
        }
        if context.coordinator.focusRequest != focusRequest {
            context.coordinator.focusRequest = focusRequest
            if textView.window?.firstResponder !== textView {
                textView.window?.makeFirstResponder(textView)
            }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context) -> CGSize? {
        guard let width = proposal.width,
              let textView = nsView.documentView as? NSTextView,
              let container = textView.textContainer,
              let layout = textView.layoutManager else { return nil }
        textView.setFrameSize(NSSize(width: width, height: textView.frame.height))
        container.containerSize = NSSize(width: width, height: .greatestFiniteMagnitude)
        layout.ensureLayout(for: container)
        let contentHeight = ceil(max(layout.usedRect(for: container).maxY,
                                     layout.extraLineFragmentRect.maxY))
        let documentHeight = max(minimumHeight, contentHeight)
        textView.setFrameSize(NSSize(width: width, height: documentHeight))
        return CGSize(width: width, height: min(maximumHeight, documentHeight))
    }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var text: Binding<String>
        var attributes: [NSAttributedString.Key: Any] = [:]
        var colorScheme: ColorScheme?
        var focusRequest = 0
        init(text: Binding<String>) { self.text = text }

        func textDidChange(_ notification: Notification) {
            guard let textView = notification.object as? NSTextView else { return }
            text.wrappedValue = textView.string
            textView.invalidateIntrinsicContentSize()
            textView.enclosingScrollView?.invalidateIntrinsicContentSize()
        }
    }
}
#endif
