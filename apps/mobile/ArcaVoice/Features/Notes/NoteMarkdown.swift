import ArcaVoiceKit
import Foundation

/// The text rules of the phone note editor. A note is plain markdown, the same file the Mac's
/// Memory → Write editor stores (apps/desktop/apps/desktop/src/components/notes/extensions.ts):
/// GitHub task lists, `<details><summary>` toggles, pipe tables. Everything here is a pure
/// function over the text so typing behavior is testable without a text view.
enum NoteMarkdown {
    /// One kind of line, by its leading marker.
    enum Line: Equatable {
        case heading(Int)
        case bullet
        case numbered(Int)
        case todo(done: Bool)
        case quote
        case fence
        case divider
        case plain
    }

    /// Blocks the `/` menu and the keyboard bar insert.
    enum Block: String, CaseIterable, Identifiable {
        case text, h1, h2, h3, bullet, numbered, todo, quote, code, divider, toggle, table
        var id: String { rawValue }
    }

    // MARK: - Reading lines

    static func classify(_ line: Substring) -> Line {
        let trimmed = line.drop { $0 == " " || $0 == "\t" }
        if trimmed.hasPrefix("```") { return .fence }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" { return .divider }
        var hashes = 0
        for c in trimmed { if c == "#" { hashes += 1 } else { break } }
        if (1...6).contains(hashes), trimmed.dropFirst(hashes).first == " " { return .heading(hashes) }
        if trimmed.hasPrefix("- [ ] ") || trimmed == "- [ ]" { return .todo(done: false) }
        if trimmed.hasPrefix("- [x] ") || trimmed.hasPrefix("- [X] ") || trimmed == "- [x]" { return .todo(done: true) }
        if trimmed.hasPrefix("- ") || trimmed.hasPrefix("* ") || trimmed.hasPrefix("+ ") { return .bullet }
        if trimmed.hasPrefix("> ") || trimmed == ">" { return .quote }
        let digits = trimmed.prefix { $0.isASCII && $0.isNumber }
        // Up to 3 digits, so a Korean date ("2026. 12. 4") stays text.
        if !digits.isEmpty, digits.count <= 3, trimmed.dropFirst(digits.count).hasPrefix(". "), let n = Int(digits) {
            return .numbered(n)
        }
        return .plain
    }

    /// Length of the leading marker (indentation included) of a line of the given kind.
    static func markerLength(_ line: Substring) -> Int {
        let indent = line.prefix { $0 == " " || $0 == "\t" }.count
        let rest = line.dropFirst(indent)
        switch classify(line) {
        case .heading(let n): return indent + n + 1
        case .todo: return indent + min(rest.count, 6)
        case .bullet: return indent + 2
        case .quote: return indent + min(rest.count, 2)
        case .numbered(let n): return indent + String(n).count + 2
        case .fence, .divider, .plain: return 0
        }
    }

    /// Same rule as the Mac's `note_title`: the first line that says something, without markers.
    static func title(_ markdown: String) -> String {
        for raw in markdown.split(separator: "\n", omittingEmptySubsequences: false) {
            var line = raw.trimmingCharacters(in: .whitespaces)[...]
            line = line.drop { "#>-*+".contains($0) }
            line = line.drop { $0 == " " }
            if line.hasPrefix("[ ]") || line.hasPrefix("[x]") { line = line.dropFirst(3) }
            let text = line.trimmingCharacters(in: .whitespaces)
            if text.isEmpty || text.hasPrefix("```") || text.hasPrefix("<") || text.hasPrefix("![") { continue }
            let clean = text.replacingOccurrences(of: "**", with: "").replacingOccurrences(of: "`", with: "")
            return String(clean.prefix(80)).trimmingCharacters(in: .whitespaces)
        }
        return ""
    }

    /// The words after the title, on one line, for the list.
    static func preview(_ markdown: String) -> String {
        let lines = markdown.split(separator: "\n").map { line -> String in
            let s = line.dropFirst(markerLength(line))
            return s.replacingOccurrences(of: "**", with: "").trimmingCharacters(in: .whitespaces)
        }.filter { !$0.isEmpty && !$0.hasPrefix("```") && !$0.hasPrefix("<") && $0 != "---" }
        return String(lines.dropFirst().joined(separator: " ").prefix(120))
    }

    /// Nothing but markers and whitespace: such a note is never kept (desktop `isBlankNote`).
    static func isBlank(_ markdown: String) -> Bool {
        markdown.split(separator: "\n").allSatisfy { line in
            line.dropFirst(markerLength(line)).trimmingCharacters(in: .whitespaces).isEmpty
                || classify(line) == .divider || classify(line) == .fence
        }
    }

    // MARK: - Typing

    /// An edit the editor applies: replace `range` (UTF-16, in the old text) and put the caret.
    struct Edit: Equatable {
        var range: NSRange
        var replacement: String
        var caret: Int
    }

    /// Return pressed with the caret at `caret`: continue the list or quote, or end it when the
    /// current item is empty. `nil` means a plain newline.
    static func newline(in text: String, at caret: Int) -> Edit? {
        let ns = text as NSString
        let lineRange = ns.lineRange(for: NSRange(location: caret, length: 0))
        var line = ns.substring(with: lineRange)
        if line.hasSuffix("\n") { line.removeLast() }
        let sub = line[...]
        let kind = classify(sub)
        let marker = markerLength(sub)
        guard marker > 0, caret >= lineRange.location + marker else { return nil }
        let indent = String(sub.prefix { $0 == " " || $0 == "\t" })
        let body = sub.dropFirst(marker).trimmingCharacters(in: .whitespaces)
        if body.isEmpty {
            // An empty item ends the list: the marker goes, the line stays.
            let range = NSRange(location: lineRange.location, length: (line as NSString).length)
            return Edit(range: range, replacement: "", caret: lineRange.location)
        }
        let next: String
        switch kind {
        case .bullet: next = indent + String(sub.dropFirst(indent.count).prefix(2))
        case .todo: next = indent + "- [ ] "
        case .numbered(let n): next = indent + "\(n + 1). "
        case .quote: next = indent + "> "
        case .heading, .fence, .divider, .plain: return nil
        }
        let insert = "\n" + next
        return Edit(range: NSRange(location: caret, length: 0), replacement: insert, caret: caret + (insert as NSString).length)
    }

    /// Notion shortcuts typed at the start of a line, run after a space: `[]` → to-do,
    /// `[x]` → done to-do, `*`/`+` stay markdown bullets. `nil` when nothing applies.
    static func shortcut(in text: String, caret: Int) -> Edit? {
        let ns = text as NSString
        let lineRange = ns.lineRange(for: NSRange(location: caret, length: 0))
        let head = ns.substring(with: NSRange(location: lineRange.location, length: caret - lineRange.location))
        let map = ["[] ": "- [ ] ", "[ ] ": "- [ ] ", "[x] ": "- [x] "]
        guard let to = map[head] else { return nil }
        return Edit(range: NSRange(location: lineRange.location, length: (head as NSString).length),
                    replacement: to, caret: lineRange.location + (to as NSString).length)
    }

    /// Typing `/` at the start of an empty line (or after a space) opens the block menu.
    static func opensSlashMenu(in text: String, caret: Int) -> Bool {
        let ns = text as NSString
        guard caret > 0, caret <= ns.length, ns.substring(with: NSRange(location: caret - 1, length: 1)) == "/" else { return false }
        if caret == 1 { return true }
        let before = ns.substring(with: NSRange(location: caret - 2, length: 1))
        return before == "\n" || before == " "
    }

    /// Tap on a to-do's box: `[ ]` ↔ `[x]`. `offset` is any character on that line's marker.
    static func toggleTodo(in text: String, at offset: Int) -> Edit? {
        let ns = text as NSString
        guard offset >= 0, offset <= ns.length else { return nil }
        let lineRange = ns.lineRange(for: NSRange(location: min(offset, max(0, ns.length - 1)), length: 0))
        let line = ns.substring(with: lineRange)
        guard case .todo(let done) = classify(line[...]) else { return nil }
        let indent = line.prefix { $0 == " " || $0 == "\t" }.count
        let marker = indent + 5   // "- [ ]"
        guard offset - lineRange.location <= marker + 1 else { return nil }
        let box = NSRange(location: lineRange.location + indent + 3, length: 1)
        return Edit(range: box, replacement: done ? " " : "x", caret: lineRange.location + (line as NSString).length - (line.hasSuffix("\n") ? 1 : 0))
    }

    /// Turn the caret's line into `block` (keeping its words), or put the block's snippet there.
    static func apply(_ block: Block, to text: String, caret: Int) -> Edit {
        let ns = text as NSString
        let lineRange = ns.lineRange(for: NSRange(location: caret, length: 0))
        var line = ns.substring(with: lineRange)
        if line.hasSuffix("\n") { line.removeLast() }
        let lineLength = (line as NSString).length
        let body = String(line.dropFirst(markerLength(line[...])))
        let prefix: String?
        switch block {
        case .text: prefix = ""
        case .h1: prefix = "# "
        case .h2: prefix = "## "
        case .h3: prefix = "### "
        case .bullet: prefix = "- "
        case .numbered: prefix = "1. "
        case .todo: prefix = "- [ ] "
        case .quote: prefix = "> "
        default: prefix = nil
        }
        let start = lineRange.location
        let lineInOriginal = NSRange(location: start, length: lineLength)
        if let prefix {
            let new = prefix + body
            return Edit(range: lineInOriginal, replacement: new, caret: start + (new as NSString).length)
        }
        let label = { (ko: String, en: String) in L(ko, en) }
        let snippet: String
        let caretInSnippet: Int
        switch block {
        case .code:
            snippet = "```\n" + body + "\n```"
            caretInSnippet = 4 + (body as NSString).length
        case .divider:
            snippet = (body.isEmpty ? "" : body + "\n") + "---\n"
            caretInSnippet = (snippet as NSString).length
        case .toggle:
            let summary = body.isEmpty ? label("제목", "Title") : body
            snippet = "<details>\n<summary>\(summary)</summary>\n\n\n\n</details>"
            caretInSnippet = ("<details>\n<summary>\(summary)</summary>\n\n" as NSString).length
        case .table:
            let head = "| \(label("열 1", "Column 1")) | \(label("열 2", "Column 2")) |\n| --- | --- |\n| "
            snippet = (body.isEmpty ? "" : body + "\n\n") + head + " |  |"
            caretInSnippet = ((body.isEmpty ? "" : body + "\n\n") + head as NSString).length
        default:
            snippet = body
            caretInSnippet = (body as NSString).length
        }
        return Edit(range: lineInOriginal, replacement: snippet, caret: start + caretInSnippet)
    }

    static func applying(_ edit: Edit, to text: String) -> String {
        (text as NSString).replacingCharacters(in: edit.range, with: edit.replacement)
    }

    /// The copy kept when both sides changed a note: the same text, marked in its first line so
    /// the title says what it is. Markers stay in front so a heading is still a heading.
    static func conflictCopy(_ markdown: String) -> String {
        let tag = L("(충돌 사본)", "(conflict copy)")
        var lines = markdown.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        guard let i = lines.firstIndex(where: { !$0.trimmingCharacters(in: .whitespaces).isEmpty }) else {
            return tag
        }
        let marker = markerLength(lines[i][...])
        let line = lines[i]
        let cut = line.index(line.startIndex, offsetBy: marker)
        lines[i] = String(line[..<cut]) + tag + " " + String(line[cut...])
        return lines.joined(separator: "\n")
    }
}

