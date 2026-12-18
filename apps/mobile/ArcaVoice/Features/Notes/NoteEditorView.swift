#if os(iOS)
import ArcaVoiceKit
import SwiftUI
import UIKit

extension NoteMarkdown.Block {
    var title: String {
        switch self {
        case .text: L("텍스트", "Text")
        case .h1: L("제목 1", "Heading 1")
        case .h2: L("제목 2", "Heading 2")
        case .h3: L("제목 3", "Heading 3")
        case .bullet: L("글머리 목록", "Bulleted list")
        case .numbered: L("번호 목록", "Numbered list")
        case .todo: L("할 일 목록", "To-do list")
        case .quote: L("인용", "Quote")
        case .code: L("코드", "Code")
        case .divider: L("구분선", "Divider")
        case .toggle: L("토글", "Toggle")
        case .table: L("표", "Table")
        }
    }
    var symbol: String {
        switch self {
        case .text: "textformat"
        case .h1: "textformat.size.larger"
        case .h2: "textformat.size"
        case .h3: "textformat.size.smaller"
        case .bullet: "list.bullet"
        case .numbered: "list.number"
        case .todo: "checklist"
        case .quote: "text.quote"
        case .code: "chevron.left.forwardslash.chevron.right"
        case .divider: "minus"
        case .toggle: "chevron.right.circle"
        case .table: "tablecells"
        }
    }
    /// Words that find the block in the `/` menu, both languages.
    var keywords: [String] {
        switch self {
        case .text: ["text", "plain", "텍스트", "본문"]
        case .h1: ["h1", "heading", "title", "제목"]
        case .h2: ["h2", "heading", "제목"]
        case .h3: ["h3", "heading", "제목"]
        case .bullet: ["bullet", "list", "글머리", "목록"]
        case .numbered: ["numbered", "number", "ordered", "번호"]
        case .todo: ["todo", "to-do", "check", "task", "할 일", "체크"]
        case .quote: ["quote", "인용"]
        case .code: ["code", "코드"]
        case .divider: ["divider", "line", "hr", "구분선"]
        case .toggle: ["toggle", "details", "collapse", "토글", "접기"]
        case .table: ["table", "grid", "표", "테이블"]
        }
    }

    static func matching(_ query: String) -> [Self] {
        let q = query.lowercased()
        guard !q.isEmpty else { return allCases }
        return allCases.filter { b in b.title.lowercased().contains(q) || b.keywords.contains { $0.contains(q) } }
    }
}

/// Text attributes for live markdown: markers stay in the text (it is the stored form) but
/// fade, headings grow, to-dos get a real box, done items strike through.
@MainActor
enum NoteStyler {
    static let base = UIFont(name: "PlusJakartaSans-Regular", size: 17) ?? .systemFont(ofSize: 17)
    static func font(_ size: CGFloat, _ weight: String) -> UIFont {
        UIFont(name: "PlusJakartaSans-\(weight)", size: size) ?? .systemFont(ofSize: size, weight: weight == "Bold" ? .bold : .semibold)
    }
    static let ink = UIColor(ArcaTheme.ink)
    static let mute = UIColor(ArcaTheme.mute)
    static let faint = UIColor(ArcaTheme.faint).withAlphaComponent(0.55)
    static let link = UIColor(ArcaTheme.link)
    static let ember = UIColor(ArcaTheme.ember)
    static let codeBG = UIColor(ArcaTheme.surface)

    static func style(_ storage: NSTextStorage) {
        let text = storage.string as NSString
        let all = NSRange(location: 0, length: text.length)
        storage.beginEditing()
        defer { storage.endEditing() }
        let body = NSMutableParagraphStyle()
        body.lineSpacing = 4
        body.paragraphSpacing = 6
        storage.setAttributes([.font: base, .foregroundColor: ink, .paragraphStyle: body], range: all)
        var inFence = false
        text.enumerateSubstrings(in: all, options: [.byLines, .substringNotRequired]) { _, range, _, _ in
            let line = text.substring(with: range)
            let kind = NoteMarkdown.classify(line[...])
            if kind == .fence || inFence {
                storage.addAttributes([.font: UIFont.monospacedSystemFont(ofSize: 15, weight: .regular),
                                       .backgroundColor: codeBG], range: range)
                if kind == .fence {
                    storage.addAttribute(.foregroundColor, value: faint, range: range)
                    inFence.toggle()
                }
                return
            }
            let marker = NoteMarkdown.markerLength(line[...])
            let markerRange = NSRange(location: range.location, length: min(marker, range.length))
            let rest = NSRange(location: range.location + markerRange.length, length: range.length - markerRange.length)
            switch kind {
            case .heading(let level):
                let size: CGFloat = level == 1 ? 28 : level == 2 ? 23 : 20
                let p = NSMutableParagraphStyle()
                p.paragraphSpacingBefore = level == 1 ? 10 : 6
                p.paragraphSpacing = 4
                storage.addAttributes([.font: font(size, level == 1 ? "Bold" : "SemiBold"), .paragraphStyle: p], range: range)
                storage.addAttribute(.foregroundColor, value: faint, range: markerRange)
            case .todo(let done):
                // The `- [ ]` text hides behind a drawn box (NoteTextView draws it).
                storage.addAttribute(.foregroundColor, value: UIColor.clear, range: markerRange)
                if done {
                    storage.addAttributes([.strikethroughStyle: NSUnderlineStyle.single.rawValue,
                                           .foregroundColor: mute], range: rest)
                }
            case .bullet, .numbered:
                storage.addAttribute(.foregroundColor, value: mute, range: markerRange)
            case .quote:
                let p = NSMutableParagraphStyle()
                p.headIndent = 14
                p.firstLineHeadIndent = 0
                storage.addAttributes([.foregroundColor: mute, .paragraphStyle: p], range: range)
                storage.addAttribute(.foregroundColor, value: ember, range: markerRange)
            case .divider:
                storage.addAttribute(.foregroundColor, value: faint, range: range)
            case .fence, .plain:
                break
            }
            inline(storage, text, rest)
        }
    }

    private static let bold = try! NSRegularExpression(pattern: #"\*\*(?=\S)(.+?)(?<=\S)\*\*"#)
    private static let italic = try! NSRegularExpression(pattern: #"(?<![*\w])[*_](?=\S)([^*_\n]+?)(?<=\S)[*_](?![*\w])"#)
    private static let code = try! NSRegularExpression(pattern: #"`([^`\n]+)`"#)
    private static let linkPattern = try! NSRegularExpression(pattern: #"\[([^\]\n]+)\]\(([^)\s]+)\)|https?://[^\s)]+"#)

    private static func inline(_ storage: NSTextStorage, _ text: NSString, _ range: NSRange) {
        guard range.length > 0 else { return }
        let s = text as String
        for m in bold.matches(in: s, range: range) {
            let current = storage.attribute(.font, at: m.range.location, effectiveRange: nil) as? UIFont ?? base
            storage.addAttribute(.font, value: font(current.pointSize, "Bold"), range: m.range(at: 1))
            fade(storage, m.range, inner: m.range(at: 1))
        }
        for m in italic.matches(in: s, range: range) {
            let current = storage.attribute(.font, at: m.range.location, effectiveRange: nil) as? UIFont ?? base
            if let d = current.fontDescriptor.withSymbolicTraits(.traitItalic) {
                storage.addAttribute(.font, value: UIFont(descriptor: d, size: current.pointSize), range: m.range(at: 1))
            } else {
                storage.addAttribute(.obliqueness, value: 0.18, range: m.range(at: 1))
            }
            fade(storage, m.range, inner: m.range(at: 1))
        }
        for m in code.matches(in: s, range: range) {
            storage.addAttributes([.font: UIFont.monospacedSystemFont(ofSize: 15, weight: .regular),
                                   .backgroundColor: codeBG], range: m.range)
        }
        for m in linkPattern.matches(in: s, range: range) {
            let urlText = m.range(at: 2).location != NSNotFound ? text.substring(with: m.range(at: 2)) : text.substring(with: m.range)
            if let url = URL(string: urlText) {
                storage.addAttributes([.foregroundColor: link, .underlineStyle: NSUnderlineStyle.single.rawValue,
                                       .attachmentURL: url], range: m.range(at: 1).location != NSNotFound ? m.range(at: 1) : m.range)
            }
        }
    }

    private static func fade(_ storage: NSTextStorage, _ whole: NSRange, inner: NSRange) {
        storage.addAttribute(.foregroundColor, value: faint, range: NSRange(location: whole.location, length: inner.location - whole.location))
        let end = inner.location + inner.length
        storage.addAttribute(.foregroundColor, value: faint, range: NSRange(location: end, length: whole.location + whole.length - end))
    }
}

extension NSAttributedString.Key {
    /// Where a tapped link goes; plain `.link` would make the text view eat every tap.
    static let attachmentURL = NSAttributedString.Key("arcaNoteLink")
}

/// A UITextView that draws to-do boxes over the `- [ ]` markers and toggles them on tap.
final class NoteTextView: UITextView {
    var onToggle: ((Int) -> Void)?
    var onOpenLink: ((URL) -> Void)?
    private var boxes: [CAShapeLayer] = []
    private let boxTap = BoxTapDelegate()
    private lazy var tap = UITapGestureRecognizer(target: self, action: #selector(tapped(_:)))

    override init(frame: CGRect, textContainer: NSTextContainer?) {
        super.init(frame: frame, textContainer: textContainer)
        tap.delegate = boxTap
        addGestureRecognizer(tap)
    }

    /// The system's own taps (caret, keyboard) stay off a to-do box: tapping it only toggles.
    override func gestureRecognizerShouldBegin(_ g: UIGestureRecognizer) -> Bool {
        if g !== tap, g is UITapGestureRecognizer {
            let p = g.location(in: self)
            if todoBoxes().contains(where: { $0.rect.insetBy(dx: -10, dy: -8).contains(p) }) { return false }
        }
        return super.gestureRecognizerShouldBegin(g)
    }
    required init?(coder: NSCoder) { fatalError() }

    override func layoutSubviews() {
        super.layoutSubviews()
        drawBoxes()
    }

    /// Box frames for each to-do line, in text view coordinates.
    func todoBoxes() -> [(rect: CGRect, location: Int, done: Bool)] {
        let text = textStorage.string as NSString
        var out: [(CGRect, Int, Bool)] = []
        text.enumerateSubstrings(in: NSRange(location: 0, length: text.length), options: [.byLines, .substringNotRequired]) { _, range, _, _ in
            let line = text.substring(with: range)
            guard case .todo(let done) = NoteMarkdown.classify(line[...]) else { return }
            let indent = line.prefix { $0 == " " || $0 == "\t" }.count
            let start = range.location + indent
            guard let a = self.position(from: self.beginningOfDocument, offset: start),
                  let b = self.position(from: a, offset: 5),
                  let r = self.textRange(from: a, to: b) else { return }
            let markerRect = self.firstRect(for: r)
            guard !markerRect.isNull, !markerRect.isInfinite else { return }
            let side: CGFloat = 19
            let rect = CGRect(x: markerRect.minX + 1, y: markerRect.midY - side / 2, width: side, height: side)
            out.append((rect, start, done))
        }
        return out
    }

    func drawBoxes() {
        boxes.forEach { $0.removeFromSuperlayer() }
        boxes = todoBoxes().map { box in
            let layer = CAShapeLayer()
            let path = UIBezierPath(roundedRect: box.rect, cornerRadius: 5)
            if box.done {
                let check = UIBezierPath()
                check.move(to: CGPoint(x: box.rect.minX + 5, y: box.rect.midY))
                check.addLine(to: CGPoint(x: box.rect.minX + 8.5, y: box.rect.maxY - 5))
                check.addLine(to: CGPoint(x: box.rect.maxX - 4.5, y: box.rect.minY + 5))
                let fill = CAShapeLayer()
                fill.path = path.cgPath
                fill.fillColor = NoteStyler.ember.resolvedColor(with: traitCollection).cgColor
                let mark = CAShapeLayer()
                mark.path = check.cgPath
                mark.strokeColor = UIColor.white.cgColor
                mark.fillColor = UIColor.clear.cgColor
                mark.lineWidth = 2
                mark.lineCap = .round
                mark.lineJoin = .round
                fill.addSublayer(mark)
                layer.addSublayer(fill)
            } else {
                layer.path = path.cgPath
                layer.fillColor = UIColor.clear.cgColor
                layer.strokeColor = NoteStyler.mute.resolvedColor(with: traitCollection).cgColor
                layer.lineWidth = 1.6
            }
            self.layer.addSublayer(layer)
            return layer
        }
    }

    @objc private func tapped(_ g: UITapGestureRecognizer) {
        let p = g.location(in: self)
        if let box = todoBoxes().first(where: { $0.rect.insetBy(dx: -10, dy: -8).contains(p) }) {
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            onToggle?(box.location)
            return
        }
        if !isFirstResponder || selectedRange.length == 0,
           let pos = closestPosition(to: p) {
            let offset = self.offset(from: beginningOfDocument, to: pos)
            if offset < textStorage.length,
               let url = textStorage.attribute(.attachmentURL, at: offset, effectiveRange: nil) as? URL,
               !isFirstResponder {
                onOpenLink?(url)
            }
        }
    }
}

private final class BoxTapDelegate: NSObject, UIGestureRecognizerDelegate {
    func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
}

/// The editing surface: live markdown in a TextKit text view, list continuation on return,
/// `[]` → to-do, `/` opens the block menu, a keyboard bar of blocks.
struct NoteTextEditor: UIViewRepresentable {
    @Binding var text: String
    @Binding var slashQuery: String?
    /// The caret's line while the `/` menu is open, in the editor's visible frame.
    @Binding var slashCaret: CGRect
    var focusOnAppear: Bool
    var bar: NoteEditorBarModel
    var onOpenLink: (URL) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> NoteTextView {
        let view = NoteTextView(frame: .zero, textContainer: nil)
        view.delegate = context.coordinator
        view.backgroundColor = .clear
        view.font = NoteStyler.base
        view.textColor = NoteStyler.ink
        view.tintColor = NoteStyler.ember
        view.alwaysBounceVertical = true
        view.keyboardDismissMode = .interactive
        view.textContainerInset = UIEdgeInsets(top: 12, left: 16, bottom: 120, right: 16)
        view.autocorrectionType = .default
        view.smartDashesType = .no
        view.smartQuotesType = .no
        view.accessibilityIdentifier = "note-editor"
        view.text = text
        NoteStyler.style(view.textStorage)
        view.onToggle = { [weak coordinator = context.coordinator] location in coordinator?.toggle(at: location) }
        view.onOpenLink = onOpenLink
        context.coordinator.view = view
        bar.coordinator = context.coordinator
        let host = UIHostingController(rootView: NoteKeyboardBar(model: bar))
        host.view.backgroundColor = .clear
        host.sizingOptions = .intrinsicContentSize
        host.view.frame = CGRect(x: 0, y: 0, width: 320, height: 52)
        host.view.autoresizingMask = [.flexibleWidth]
        view.inputAccessoryView = host.view
        if focusOnAppear {
            DispatchQueue.main.async { view.becomeFirstResponder() }
        }
        return view
    }

    func updateUIView(_ view: NoteTextView, context: Context) {
        context.coordinator.parent = self
        if view.text != text, !context.coordinator.isEditing {
            view.text = text
            NoteStyler.style(view.textStorage)
            view.setNeedsLayout()
        }
    }

    @MainActor
    final class Coordinator: NSObject, UITextViewDelegate {
        var parent: NoteTextEditor
        weak var view: NoteTextView?
        var isEditing = false
        /// Where the `/` that opened the menu sits.
        private var slashAt: Int?

        init(_ parent: NoteTextEditor) { self.parent = parent }

        func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
            if text == "\n", range.length == 0, slashAt == nil,
               let edit = NoteMarkdown.newline(in: textView.text, at: range.location) {
                apply(edit)
                return false
            }
            return true
        }

        func textViewDidChange(_ textView: UITextView) {
            isEditing = true
            defer { isEditing = false }
            let caret = textView.selectedRange.location
            if let edit = NoteMarkdown.shortcut(in: textView.text, caret: caret) {
                apply(edit)
                return
            }
            if NoteMarkdown.opensSlashMenu(in: textView.text, caret: caret) {
                slashAt = caret - 1
            }
            restyle(textView)
            updateSlash(textView)
            parent.text = textView.text
        }

        func textViewDidChangeSelection(_ textView: UITextView) {
            updateSlash(textView)
        }

        func textViewDidBeginEditing(_ textView: UITextView) { parent.bar.editing = true }
        func textViewDidEndEditing(_ textView: UITextView) {
            parent.bar.editing = false
            closeSlash()
        }

        private func updateSlash(_ textView: UITextView) {
            guard let at = slashAt else { return }
            let ns = textView.text as NSString
            let caret = textView.selectedRange.location
            guard at < ns.length, ns.substring(with: NSRange(location: at, length: 1)) == "/", caret > at else { return closeSlash() }
            let query = ns.substring(with: NSRange(location: at + 1, length: caret - at - 1))
            guard !query.contains("\n"), query.count <= 16 else { return closeSlash() }
            if parent.slashQuery != query { parent.slashQuery = query }
            if let end = textView.selectedTextRange?.end {
                let r = textView.caretRect(for: end).offsetBy(dx: 0, dy: -textView.contentOffset.y)
                if parent.slashCaret != r { parent.slashCaret = r }
            }
        }

        private func closeSlash() {
            slashAt = nil
            if parent.slashQuery != nil { parent.slashQuery = nil }
        }

        private func restyle(_ textView: UITextView) {
            let selected = textView.selectedRange
            NoteStyler.style(textView.textStorage)
            textView.selectedRange = selected
            textView.typingAttributes = [.font: NoteStyler.base, .foregroundColor: NoteStyler.ink]
            (textView as? NoteTextView)?.drawBoxes()
        }

        func apply(_ edit: NoteMarkdown.Edit) {
            guard let view else { return }
            isEditing = true
            defer { isEditing = false }
            view.textStorage.replaceCharacters(in: edit.range, with: edit.replacement)
            view.selectedRange = NSRange(location: min(edit.caret, view.textStorage.length), length: 0)
            restyle(view)
            parent.text = view.text
            view.scrollRangeToVisible(view.selectedRange)
        }

        func toggle(at location: Int) {
            guard let view, let edit = NoteMarkdown.toggleTodo(in: view.text, at: location) else { return }
            let keep = view.selectedRange
            apply(edit)
            if !view.isFirstResponder { view.selectedRange = keep }
        }

        /// A block from the `/` menu or the keyboard bar.
        func insert(_ block: NoteMarkdown.Block) {
            guard let view else { return }
            var text = view.text ?? ""
            var caret = view.selectedRange.location
            if let at = slashAt {
                // Remove `/query` first, then style the line.
                let removal = NSRange(location: at, length: max(0, caret - at))
                text = (text as NSString).replacingCharacters(in: removal, with: "")
                isEditing = true
                view.textStorage.replaceCharacters(in: removal, with: "")
                isEditing = false
                caret = at
                closeSlash()
            }
            let edit = NoteMarkdown.apply(block, to: text, caret: caret)
            apply(edit)
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
        }

        func openSlashMenu() {
            guard let view else { return }
            let caret = view.selectedRange.location
            let ns = view.text as NSString
            let needsSpace = caret > 0 && !["\n", " "].contains(ns.substring(with: NSRange(location: caret - 1, length: 1)))
            let insert = (needsSpace ? " " : "") + "/"
            view.insertText(insert)
        }

        func indent(_ deeper: Bool) {
            guard let view else { return }
            let ns = view.text as NSString
            let line = ns.lineRange(for: NSRange(location: view.selectedRange.location, length: 0))
            if deeper {
                apply(.init(range: NSRange(location: line.location, length: 0), replacement: "  ", caret: view.selectedRange.location + 2))
            } else if ns.substring(with: line).hasPrefix("  ") {
                apply(.init(range: NSRange(location: line.location, length: 2), replacement: "", caret: max(line.location, view.selectedRange.location - 2)))
            }
        }

        func dismissKeyboard() { view?.resignFirstResponder() }
    }
}

@MainActor @Observable
final class NoteEditorBarModel {
    @ObservationIgnored weak var coordinator: NoteTextEditor.Coordinator?
    var editing = false
}

/// The bar above the keyboard: the `/` menu, the blocks people reach for most, indent, done.
struct NoteKeyboardBar: View {
    let model: NoteEditorBarModel

    var body: some View {
        HStack(spacing: 2) {
            button("/", text: true, label: L("블록 메뉴", "Block menu")) { model.coordinator?.openSlashMenu() }
                .accessibilityIdentifier("note-bar-slash")
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 2) {
                    ForEach([NoteMarkdown.Block.todo, .h1, .h2, .bullet, .numbered, .quote, .code], id: \.self) { block in
                        button(block.symbol, label: block.title) { model.coordinator?.insert(block) }
                    }
                    button("increase.indent", label: L("들여쓰기", "Indent")) { model.coordinator?.indent(true) }
                    button("decrease.indent", label: L("내어쓰기", "Outdent")) { model.coordinator?.indent(false) }
                }
            }
            button("keyboard.chevron.compact.down", label: L("키보드 닫기", "Hide keyboard")) { model.coordinator?.dismissKeyboard() }
        }
        .padding(.horizontal, 8)
        .frame(height: 48)
        .background(.bar)
        .overlay(alignment: .top) { Divider() }
    }

    private func button(_ symbol: String, text: Bool = false, label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Group {
                if text { Text(symbol).font(.system(size: 20, weight: .medium, design: .monospaced)) }
                else { Image(systemName: symbol).font(.system(size: 17, weight: .medium)) }
            }
            .foregroundStyle(ArcaTheme.ink)
            .frame(width: 42, height: 40)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }
}

/// The `/` menu: blocks filtered by what was typed after the slash.
struct NoteSlashMenu: View {
    let query: String
    var listHeight: CGFloat = 270
    let pick: (NoteMarkdown.Block) -> Void

    var body: some View {
        let blocks = NoteMarkdown.Block.matching(query)
        VStack(alignment: .leading, spacing: 0) {
            Text(L("블록", "Blocks"))
                .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                .foregroundStyle(ArcaTheme.mute)
                .padding(.horizontal, 14).padding(.top, 10).padding(.bottom, 4)
            if blocks.isEmpty {
                Text(L("맞는 블록이 없어요", "No matching block"))
                    .arcaTypography(size: 15, lineHeight: 20)
                    .foregroundStyle(ArcaTheme.mute)
                    .padding(14)
            }
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(blocks) { block in
                        Button { pick(block) } label: {
                            HStack(spacing: 12) {
                                Image(systemName: block.symbol)
                                    .font(.system(size: 15, weight: .medium))
                                    .frame(width: 32, height: 32)
                                    .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                Text(block.title).arcaTypography(size: 16, lineHeight: 21)
                                Spacer(minLength: 0)
                            }
                            .foregroundStyle(ArcaTheme.ink)
                            .padding(.horizontal, 12).padding(.vertical, 5)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("note-slash-\(block.rawValue)")
                    }
                }
            }
            .frame(maxHeight: listHeight)
        }
        .padding(.bottom, 6)
        .frame(width: 260)
        .arcaGlass(radius: 18, floating: true)
    }
}

/// One note, full screen: the editor, autosave on every pause, no save button.
struct NoteEditorScreen: View {
    let id: String
    var onClose: (() -> Void)?
    @State private var center = NoteCenter.shared
    @State private var text = ""
    @State private var slashQuery: String?
    @State private var slashCaret = CGRect.zero
    @State private var bar = NoteEditorBarModel()
    @State private var autosave: NoteAutosave?
    @State private var loaded = false
    @State private var confirmDelete = false
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.openURL) private var openURL

    private var note: PhoneNote? { center.store.note(id) }
    private static let menuHeight: CGFloat = 318

    var body: some View {
        ZStack(alignment: .topLeading) {
            if loaded {
                if note?.tooLarge == true {
                    ContentUnavailableView(L("Mac에서 열어 주세요", "Open this on your Mac"),
                                           systemImage: "desktopcomputer",
                                           description: Text(L("이미지가 많은 메모라 Mac에만 있어요.", "This note has large images, so it stays on the Mac.")))
                } else {
                    NoteTextEditor(text: $text, slashQuery: $slashQuery, slashCaret: $slashCaret,
                                   focusOnAppear: center.focusNote == id, bar: bar,
                                   onOpenLink: { openURL($0) })
                        .ignoresSafeArea(.container, edges: .bottom)
                }
            }
            if let query = slashQuery {
                // Under the line being typed, shrinking to the room above the keyboard; above the
                // line only when there is hardly any room below.
                GeometryReader { geo in
                    let below = slashCaret.maxY + 8
                    let room = geo.size.height - below - 8
                    let fitsBelow = room >= 190
                    NoteSlashMenu(query: query, listHeight: fitsBelow ? min(270, room - 48) : 270) { bar.coordinator?.insert($0) }
                        .padding(.leading, 16)
                        .padding(.top, fitsBelow ? below : max(0, slashCaret.minY - 8 - Self.menuHeight))
                        .transition(.opacity.combined(with: .scale(scale: 0.97, anchor: .topLeading)))
                        .accessibilityIdentifier("note-slash-menu")
                }
            }
        }
        .animation(.spring(response: 0.25, dampingFraction: 0.9), value: slashQuery == nil)
        .background(ArcaTheme.bg)
        .navigationTitle(NoteMarkdown.title(text).isEmpty ? L("새 메모", "New note") : "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    if let kind = note?.kind { Label(NoteKindChip.label(kind), systemImage: "sparkles") }
                    ShareLink(item: text)
                    Button(role: .destructive) { confirmDelete = true } label: { Label(L("메모 지우기", "Delete note"), systemImage: "trash") }
                } label: { Image(systemName: "ellipsis") }
                .accessibilityLabel(L("메모 메뉴", "Note menu"))
            }
        }
        .confirmationDialog(L("이 메모를 지울까요?", "Delete this note?"), isPresented: $confirmDelete, titleVisibility: .visible) {
            Button(L("지우기", "Delete"), role: .destructive) {
                autosave = nil
                center.store.delete(id)
                onClose?() ?? dismiss()
            }
        }
        .task {
            guard !loaded else { return }
            center.store.editing.insert(id)
            text = note?.markdown ?? ""
            autosave = NoteAutosave { [store = center.store, id] in store.update(id, markdown: $0) }
            loaded = true
            PhoneLastSpot.update { $0.note = id }
        }
        .onChange(of: text) { _, new in if loaded { autosave?.change(new) } }
        .onChange(of: scenePhase) { _, phase in if phase != .active { autosave?.flush() } }
        .onDisappear {
            autosave?.flush()
            center.store.editing.remove(id)
            center.store.discardIfBlank(id)
            if center.focusNote == id { center.focusNote = nil }
            center.scheduleSync()
        }
    }
}

/// The sorter's kind as a small chip.
struct NoteKindChip: View {
    let text: String

    static func label(_ kind: String) -> String {
        switch kind {
        case "person": L("사람", "Person")
        case "project": L("프로젝트", "Project")
        case "idea": L("아이디어", "Idea")
        case "todo": L("할 일", "To-do")
        case "followup": L("회의 후속", "Follow-up")
        case "journal": L("일기", "Journal")
        default: L("자료", "Reference")
        }
    }

    var body: some View {
        Text(text)
            .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
            .foregroundStyle(ArcaTheme.dim)
            .padding(.horizontal, 8).padding(.vertical, 2)
            .background(ArcaTheme.surface, in: Capsule())
    }
}
#endif
