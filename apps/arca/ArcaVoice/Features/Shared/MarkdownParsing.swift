import Foundation

/// Foundation handles inline CommonMark. Keep repairs limited to the verified
/// punctuation + Korean particle boundary, without touching code or TeX source.
enum MarkdownInlineParser {
    static func parse(_ source: String) -> AttributedString {
        let protected = segments(source).map { segment in
            segment.literal ? escapeMarkdown(segment.text) : segment.text
        }.joined()
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace,
            failurePolicy: .returnPartiallyParsedIfPossible)
        let native = (try? AttributedString(markdown: protected, options: options)) ?? AttributedString(source)
        // Use more boundary characters than the entire author input has,
        // including decoded entities. Removing markup can join author
        // whitespace runs, but still cannot create this sequence.
        let authoredSpaces = source.filter { $0 == "\u{2009}" }.count
            + native.characters.filter { $0 == "\u{2009}" }.count
        let boundary = String(repeating: "\u{2009}", count: authoredSpaces + 1)
        let normalized = repairKoreanBold(protected, boundary: boundary)
        var parsed = native
        if normalized != protected {
            parsed = (try? AttributedString(markdown: normalized, options: options)) ?? native
            // Never let a repair become part of an actionable destination.
            if parsed.runs.contains(where: { $0.link?.absoluteString.removingPercentEncoding?.contains(boundary) == true }) {
                parsed = native
            } else {
                while let range = parsed.range(of: boundary) { parsed.removeSubrange(range) }
            }
        }
        for run in Array(parsed.runs) {
            if let link = run.link,
               !["https", "http", "mailto"].contains(link.scheme?.lowercased() ?? "") {
                parsed[run.range].link = nil
            }
            parsed[run.range].imageURL = nil
        }
        return parsed
    }

    /// CommonMark escapes keep math literal while surrounding emphasis and
    /// link labels still participate in one native inline parse.
    private static func escapeMarkdown(_ source: String) -> String {
        var escaped = ""
        for character in source {
            if character.unicodeScalars.count == 1, let scalar = character.unicodeScalars.first,
               (33...47).contains(scalar.value) || (58...64).contains(scalar.value)
                || (91...96).contains(scalar.value) || (123...126).contains(scalar.value) {
                escaped.append("\\")
            }
            escaped.append(character)
        }
        return escaped
    }

    /// Compact previews keep block content and list labels without raw Markdown
    /// delimiters. Full documents retain their layout in MarkdownText.
    static func compact(_ source: String, allowsLinks: Bool = true) -> AttributedString {
        var result = compactBlocks(MarkdownBlockParser.parse(source))
        if !allowsLinks {
            for run in Array(result.runs) where run.link != nil { result[run.range].link = nil }
        }
        return result
    }

    private static func compactBlocks(_ blocks: [MarkdownBlockParser.Block]) -> AttributedString {
        var result = AttributedString()
        for block in blocks {
            if !result.characters.isEmpty { result += AttributedString(" ") }
            switch block {
            case .heading(_, let text), .quote(let text):
                result += parse(text)
            case .paragraph(let text):
                result += compactParagraph(text)
            case .bullets, .numbered, .structuredList:
                for (index, row) in block.listRows.enumerated() {
                    if index > 0 { result += AttributedString(" ") }
                    if let number = row.number { result += AttributedString("\(number). ") }
                    if let checked = row.checked {
                        result += AttributedString(checked ? "☑ " : "☐ ")
                    } else if row.number == nil {
                        result += AttributedString("• ")
                    }
                    if let text = row.text { result += compactParagraph(text) }
                    if !row.body.isEmpty {
                        if row.text?.isEmpty == false { result += AttributedString(" ") }
                        result += compactBlocks(row.body)
                    }
                }
            case .code(_, let code):
                var value = AttributedString(code)
                value.inlinePresentationIntent = .code
                result += value
            case .literal(let text): result += AttributedString(text)
            case .divider: result += AttributedString("—")
            case .table(let table):
                var hasCell = false
                for row in [table.header] + table.rows {
                    for cell in row {
                        let value = parse(cell)
                        guard !value.characters.isEmpty else { continue }
                        if hasCell { result += AttributedString(" ") }
                        result += value
                        hasCell = true
                    }
                }
            }
        }
        return result
    }

    private static func compactParagraph(_ text: String) -> AttributedString {
        parse(text.replacingOccurrences(of: "\n", with: " "))
    }

    static func taskListItem(_ source: String) -> (checked: Bool, text: String)? {
        let marker = source.prefix(3)
        guard marker == "[ ]" || marker == "[x]" || marker == "[X]" else { return nil }
        let rest = source.dropFirst(3)
        if let first = rest.first, first != " ", first != "\t", first != "\n" { return nil }
        return (marker != "[ ]", String(rest.dropFirst()))
    }

    private struct Segment {
        var text: String
        var literal: Bool
    }

    /// Math is not typeset. Its source (including delimiters) remains selectable.
    /// Code spans are handed intact to Foundation, not scanned for math or repair.
    private static func segments(_ source: String) -> [Segment] {
        let chars = Array(source)
        var result: [Segment] = []
        var buffer = ""
        var i = 0
        while i < chars.count {
            if let end = markupEnd(chars, from: i) {
                buffer += String(chars[i..<end]); i = end; continue
            }
            if chars[i] == "`" {
                let end = codeEnd(chars, from: i)
                buffer += String(chars[i..<end]); i = end
                continue
            }
            var closing: [Character] = []
            var openingLength = 0
            if chars[i] == "\\", i + 1 < chars.count {
                if chars[i + 1] == "(" || chars[i + 1] == "[" {
                    closing = ["\\", chars[i + 1] == "(" ? ")" : "]"]
                    openingLength = 2
                } else {
                    buffer += String(chars[i...i + 1]); i += 2; continue
                }
            } else if chars[i] == "$", i + 1 < chars.count, chars[i + 1] == "$" {
                closing = ["$", "$"]; openingLength = 2
            } else if chars[i] == "$", i + 1 < chars.count,
                      !chars[i + 1].isWhitespace {
                closing = ["$"]; openingLength = 1
            }
            if openingLength > 0 {
                var end = i + openingLength
                while end < chars.count {
                    if closing.count == 1 && chars[end] == "\n" { break }
                    if Array(chars[end..<min(chars.count, end + closing.count)]) == closing { break }
                    if chars[end] == "\\" { end += 1 }
                    end += 1
                }
                let found = end < chars.count && Array(chars[end..<min(chars.count, end + closing.count)]) == closing
                    && (closing.count > 1 || (!chars[end - 1].isWhitespace
                        && (end + 1 == chars.count || !chars[end + 1].isNumber)))
                // An unclosed dollar may be ordinary prose; backslash and double-
                // dollar delimiters remain literal while an answer is streaming.
                if found || openingLength == 2 {
                    if !buffer.isEmpty { result.append(Segment(text: buffer, literal: false)); buffer = "" }
                    let limit = found ? end + closing.count : chars.count
                    result.append(Segment(text: String(chars[i..<limit]), literal: true))
                    i = limit; continue
                }
            }
            buffer.append(chars[i]); i += 1
        }
        if !buffer.isEmpty { result.append(Segment(text: buffer, literal: false)) }
        return result
    }

    /// Destinations/HTML are syntax, not prose. Never repair their bytes.
    private static func markupEnd(_ chars: [Character], from start: Int) -> Int? {
        if chars[start] == "<", let end = chars[(start + 1)...].firstIndex(of: ">") { return end + 1 }
        if chars[start].isASCII && chars[start].isLetter,
           start == 0 || !isSchemeCharacter(chars[start - 1]) {
            var end = start
            while end < chars.count && isSchemeCharacter(chars[end]) { end += 1 }
            if end < chars.count, chars[end] == ":",
               (String(chars[start..<end]).lowercased() == "mailto" || String(chars[end..<min(chars.count, end + 3)]) == "://") {
                while end < chars.count && !chars[end].isWhitespace { end += 1 }
                return end
            }
        }
        if chars[start] == "]", start + 1 < chars.count, chars[start + 1] == ":" {
            return chars[(start + 2)...].firstIndex(of: "\n") ?? chars.count
        }
        guard chars[start] == "]", start + 1 < chars.count, chars[start + 1] == "(" else { return nil }
        var depth = 1
        var cursor = start + 2
        while cursor < chars.count {
            if chars[cursor] == "\\" { cursor += 2; continue }
            if chars[cursor] == "(" { depth += 1 }
            if chars[cursor] == ")" { depth -= 1; if depth == 0 { return cursor + 1 } }
            cursor += 1
        }
        return chars.count
    }

    private static func isSchemeCharacter(_ character: Character) -> Bool {
        character.isASCII && (character.isLetter || character.isNumber || "+.-".contains(character))
    }

    private static func codeEnd(_ chars: [Character], from start: Int) -> Int {
        var length = 1
        while start + length < chars.count && chars[start + length] == "`" { length += 1 }
        var cursor = start + length
        while cursor < chars.count {
            if chars[cursor] != "`" { cursor += 1; continue }
            var count = 1
            while cursor + count < chars.count && chars[cursor + count] == "`" { count += 1 }
            cursor += count
            if count == length { return cursor }
        }
        return chars.count
    }

    private static func repairKoreanBold(_ source: String, boundary: String) -> String {
        let chars = Array(source)
        var output = ""
        var open = false
        var i = 0
        while i < chars.count {
            if let end = markupEnd(chars, from: i) {
                output += String(chars[i..<end]); i = end; continue
            }
            if chars[i] == "\\", i + 1 < chars.count {
                output += String(chars[i...i + 1]); i += 2; continue
            }
            if chars[i] == "`" {
                let end = codeEnd(chars, from: i)
                output += String(chars[i..<end]); i = end; continue
            }
            if chars[i] == "*" {
                var count = 1
                while i + count < chars.count && chars[i + count] == "*" { count += 1 }
                if count == 2 {
                    let before = i > 0 ? chars[i - 1] : nil
                    let after = i + 2 < chars.count ? chars[i + 2] : nil
                    output += "**"
                    if open, let before, !before.isWhitespace {
                        if let after, isHangul(after), before.unicodeScalars.allSatisfy({ CharacterSet.punctuationCharacters.contains($0) }) {
                            output += boundary
                        }
                        open = false
                    } else if let after, !after.isWhitespace {
                        open = true
                    }
                } else { output += String(repeating: "*", count: count) }
                i += count; continue
            }
            output.append(chars[i]); i += 1
        }
        return output
    }

    private static func isHangul(_ character: Character) -> Bool {
        character.unicodeScalars.contains { scalar in
            (0xAC00...0xD7A3).contains(scalar.value) || (0x1100...0x11FF).contains(scalar.value)
                || (0x3130...0x318F).contains(scalar.value)
        }
    }
}

/// Keeps rendered search text, never a result set for a previous query.
struct MarkdownSearchIndex<Key: Hashable & Sendable> {
    struct Pending: Equatable, Sendable {
        let id: Key
        let source: String
    }

    struct Projection: Sendable {
        let source: String
        let text: String
    }

    struct Results<Item> {
        let matches: [Item]
        let pending: [Pending]
    }

    private var projections: [Key: Projection] = [:]
    private var activeIDs: Set<Key> = []

    func filter<Item>(_ items: [Item], query: String, id: (Item) -> Key,
                      title: (Item) -> String, markdown: (Item) -> String?) -> Results<Item> {
        guard !query.isEmpty else { return Results(matches: items, pending: []) }

        var pending: [Pending] = []
        let matches = items.filter { item in
            if title(item).localizedStandardContains(query) { return true }
            guard let source = markdown(item) else { return false }
            let key = id(item)
            // Read the current summary before reusing text. The title and
            // the recording's own timestamp need not change after a note edit.
            if let projection = projections[key], projection.source == source {
                return projection.text.localizedStandardContains(query)
            }
            pending.append(Pending(id: key, source: source))
            return false
        }
        return Results(matches: matches, pending: pending)
    }

    /// No SwiftData models cross into the worker that calls this method.
    static func project(_ pending: [Pending]) throws -> [Key: Projection] {
        var projections: [Key: Projection] = [:]
        for item in pending {
            try Task.checkCancellation()
            let text = String(MarkdownInlineParser.compact(item.source, allowsLinks: false).characters)
            projections[item.id] = Projection(source: item.source, text: text)
        }
        return projections
    }

    mutating func merge(_ projected: [Key: Projection]) {
        for (id, projection) in projected where activeIDs.contains(id) {
            projections[id] = projection
        }
    }

    mutating func retain(_ ids: [Key]) {
        let retained = Set(ids)
        guard retained != activeIDs else { return }
        activeIDs = retained
        projections = projections.filter { retained.contains($0.key) }
    }
}

/// A small block grammar for generated prose, not a full GFM document parser.
enum MarkdownBlockParser {
    struct Table: Equatable {
        enum Alignment: Equatable { case leading, center, trailing }

        let header: [String]
        let alignments: [Alignment]
        /// Rows can omit trailing empty cells; excess cells are ignored.
        let rows: [[String]]
    }

    enum Block: Equatable {
        case heading(Int, String)
        case paragraph(String)
        case bullets([String])
        case numbered(start: Int, items: [String])
        case structuredList(start: Int?, items: [[Block]])
        case quote(String)
        case code(language: String?, code: String)
        case literal(String)
        case divider
        case table(Table)

        var listRows: [ListRow] {
            switch self {
            case .bullets(let items):
                items.map { ListRow(number: nil, blocks: [.paragraph($0)]) }
            case .numbered(let start, let items):
                items.enumerated().map { ListRow(number: start + $0, blocks: [.paragraph($1)]) }
            case .structuredList(let start, let items):
                items.enumerated().map { index, item in ListRow(number: start.map { $0 + index }, blocks: item) }
            default: []
            }
        }
    }

    struct ListRow {
        let number: Int?
        let checked: Bool?
        let text: String?
        let body: [Block]

        init(number: Int?, blocks: [Block]) {
            self.number = number
            if case .paragraph(let lead) = blocks.first {
                let task = MarkdownInlineParser.taskListItem(lead)
                checked = task?.checked
                text = task?.text ?? lead
                body = Array(blocks.dropFirst())
            } else {
                checked = nil
                text = nil
                body = blocks
            }
        }
    }

    private static let maximumListDepth = 6

    static func parse(_ markdown: String) -> [Block] {
        located(markdown.components(separatedBy: "\n")).map(\.block)
    }

    /// The leading paragraph and the source after it, for callers that style
    /// the first paragraph differently. Nil when the first block is not a paragraph.
    static func leadingParagraph(_ markdown: String) -> (paragraph: String, remainder: String)? {
        let lines = markdown.components(separatedBy: "\n")
        guard let first = located(lines).first, case .paragraph(let paragraph) = first.block else { return nil }
        return (paragraph, lines[first.lines.upperBound...].joined(separator: "\n"))
    }

    private static func located(_ lines: [String], listDepth: Int = 0, column: Int = 0) -> [(block: Block, lines: Range<Int>)] {
        var blocks: [(block: Block, lines: Range<Int>)] = []
        var paragraph: [String] = []
        var paragraphStart = 0
        var index = 0

        func flushParagraph(endingAt end: Int) {
            guard !paragraph.isEmpty else { return }
            blocks.append((.paragraph(paragraph.joined(separator: "\n")), paragraphStart..<end))
            paragraph.removeAll(keepingCapacity: true)
        }

        while index < lines.count {
            let start = index
            let raw = lines[index]
            let line = raw.trimmingCharacters(in: .whitespaces)
            let setext = setextLevel(raw, column: column)
            let block: Block
            if let fence = fence(raw, column: column) {
                var code: [String] = []
                index += 1
                while index < lines.count {
                    if let end = self.fence(lines[index], column: column), end.marker == fence.marker,
                       end.count >= fence.count, end.rest.isEmpty { break }
                    code.append(lines[index]); index += 1
                }
                block = .code(language: fence.rest.isEmpty ? nil : fence.rest, code: code.joined(separator: "\n"))
            } else if hasCodeIndent(raw, column: column) {
                var code = [raw]
                while index + 1 < lines.count,
                      hasCodeIndent(lines[index + 1], column: column) {
                    index += 1; code.append(lines[index])
                }
                block = .code(language: nil, code: code.joined(separator: "\n"))
            } else if line.hasPrefix("\\[") || line.hasPrefix("$$") {
                let closing = line.hasPrefix("\\[") ? "\\]" : "$$"
                var source = [raw]
                if !line.dropFirst(2).contains(closing) {
                    index += 1
                    while index < lines.count {
                        source.append(lines[index])
                        if lines[index].contains(closing) { break }
                        index += 1
                    }
                }
                block = .literal(source.joined(separator: "\n"))
            } else if line.isEmpty {
                flushParagraph(endingAt: start)
                index += 1
                continue
            } else if listDepth > 0, index == 0 {
                // A list marker's own prose stays inline, just like a flat item.
                paragraph.append(raw)
                index += 1
                continue
            } else if let level = setext, !paragraph.isEmpty {
                let title = paragraph.joined(separator: "\n").trimmingCharacters(in: .whitespaces)
                blocks.append((.heading(level, title), paragraphStart..<(index + 1)))
                paragraph.removeAll(keepingCapacity: true)
                index += 1
                continue
            } else if ["---", "***", "___"].contains(line) || (setext == 2 && line.count >= 3) {
                block = .divider
            } else if let heading = heading(line) {
                block = .heading(heading.level, heading.text)
            } else if let marker = listMarker(raw, column: column) {
                if listDepth < maximumListDepth {
                    block = parseList(lines, index: &index, first: marker, depth: listDepth, column: column)
                    index -= 1
                } else {
                    block = .literal(raw)
                }
            } else if line.hasPrefix("> ") || line == ">" {
                var quote = [String(line.dropFirst(min(2, line.count)))]
                while index + 1 < lines.count, lines[index + 1].hasPrefix(">") {
                    let next = lines[index + 1]
                    guard next == ">" || next.hasPrefix("> ") else { break }
                    index += 1; quote.append(String(next.dropFirst(min(2, next.count))))
                }
                block = .quote(quote.joined(separator: "\n"))
            } else if let (header, alignments) = tableHeader(in: lines, at: index, column: column) {
                var rows: [[String]] = []
                index += 1 // Skip the alignment row.
                while index + 1 < lines.count, let row = tableRow(lines[index + 1], column: column),
                      tableHeader(in: lines, at: index + 1, column: column, row: row) == nil {
                    index += 1
                    rows.append(row.count > header.count ? Array(row.prefix(header.count)) : row)
                }
                block = .table(Table(header: header, alignments: alignments, rows: rows))
            } else if isBoldHeading(line), index + 1 == lines.count || setextLevel(lines[index + 1], column: column) == nil {
                block = .heading(3, String(line.dropFirst(2).dropLast(2)))
            } else {
                if paragraph.isEmpty {
                    paragraphStart = start
                    paragraph.append(raw)
                } else {
                    let last = paragraph.count - 1
                    paragraph[last] = withoutHardBreakMarker(paragraph[last])
                    paragraph.append(line)
                }
                index += 1
                continue
            }
            flushParagraph(endingAt: start)
            blocks.append((block, start..<min(index + 1, lines.count)))
            index += 1
        }
        flushParagraph(endingAt: lines.count)
        return blocks
    }

    private static func tableHeader(in lines: [String], at index: Int, column: Int, row: [String]? = nil)
        -> (header: [String], alignments: [Table.Alignment])? {
        guard index + 1 < lines.count, let separator = tableLine(lines[index + 1], column: column),
              separator.allSatisfy({ "|:- \t".contains($0) }),
              let cells = pipeCells(separator),
              let header = row ?? tableRow(lines[index], column: column), cells.count == header.count else { return nil }
        var alignments: [Table.Alignment] = []
        for cell in cells {
            let left = cell.first == ":"
            let right = cell.last == ":"
            let dashes = cell.dropFirst(left ? 1 : 0).dropLast(right ? 1 : 0)
            guard !dashes.isEmpty, dashes.allSatisfy({ $0 == "-" }) else { return nil }
            alignments.append(right ? (left ? .center : .trailing) : .leading)
        }
        return (header, alignments)
    }

    private static func tableRow(_ raw: String, column: Int) -> [String]? {
        guard let line = tableLine(raw, column: column), line.contains("|"),
              !line.hasPrefix("> "), !line.hasPrefix("$$"), !line.hasPrefix("\\["),
              heading(line) == nil, listMarker(raw, column: column) == nil, fence(raw, column: column) == nil else { return nil }
        return pipeCells(line)
    }

    private static func tableLine(_ raw: String, column: Int) -> String? {
        guard !hasCodeIndent(raw, column: column) else { return nil }
        return raw.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private static func pipeCells(_ line: String) -> [String]? {
        guard line.contains("|") else { return nil }
        let chars = Array(line)
        let codeEnds = codeSpanEnds(chars)
        var cells: [String] = []
        var cell = ""
        var lastPipe: Int?
        var cursor = 0
        while cursor < chars.count {
            let char = chars[cursor]
            if char == "\\", cursor + 1 < chars.count,
               ["\\", "|", "`"].contains(chars[cursor + 1]) {
                cell.append(contentsOf: chars[cursor...cursor + 1])
                cursor += 2
                continue
            }
            if char == "`" {
                if let end = codeEnds[cursor] {
                    appendTableCode(chars[cursor..<end], to: &cell)
                    cursor = end
                } else {
                    // An unmatched run is literal; it must not swallow column boundaries.
                    repeat { cell.append(chars[cursor]); cursor += 1 }
                    while cursor < chars.count && chars[cursor] == "`"
                }
                continue
            }
            if char == "|" {
                lastPipe = cursor
                if cursor > 0 { cells.append(cell.trimmingCharacters(in: .whitespaces)); cell = "" }
            } else { cell.append(char) }
            cursor += 1
        }
        guard let lastPipe else { return nil }
        if lastPipe < chars.count - 1 || cells.isEmpty { cells.append(cell.trimmingCharacters(in: .whitespaces)) }
        return cells
    }

    /// Index matching backtick runs right-to-left so an input with unmatched
    /// runs never makes the row scanner search the same suffix repeatedly.
    private static func codeSpanEnds(_ chars: [Character]) -> [Int: Int] {
        var ends: [Int: Int] = [:]
        var nextRunEnd: [Int: Int] = [:]
        var end = chars.count
        while end > 0 {
            guard chars[end - 1] == "`" else { end -= 1; continue }
            var start = end - 1
            while start > 0, chars[start - 1] == "`" { start -= 1 }
            let length = end - start
            ends[start] = nextRunEnd[length]
            // An escaped first backtick can leave a shorter opening run.
            if length > 1 { ends[start + 1] = nextRunEnd[length - 1] }
            nextRunEnd[length] = end
            end = start
        }
        return ends
    }

    /// CommonMark does not unescape within code. GFM does remove the table
    /// escape for a pipe there, while literal backslashes are preserved.
    private static func appendTableCode(_ code: ArraySlice<Character>, to cell: inout String) {
        var backslashes = 0
        for char in code {
            if char == "\\" {
                backslashes += 1
                cell.append(char)
                continue
            }
            if char == "|", backslashes % 2 == 1 { cell.removeLast() }
            backslashes = 0
            cell.append(char)
        }
    }

    private static func isBoldHeading(_ line: String) -> Bool {
        line.hasPrefix("**") && line.hasSuffix("**") && line.count > 4 && !line.dropFirst(2).dropLast(2).contains("**")
    }

    /// Two trailing spaces or a trailing backslash mark a hard break. The joined
    /// newline is the break, so the marker itself is dropped. An escaped
    /// backslash (an even run) stays literal.
    private static func withoutHardBreakMarker(_ line: String) -> String {
        var line = line
        while line.last == " " || line.last == "\t" { line.removeLast() }
        if line.reversed().prefix(while: { $0 == "\\" }).count % 2 == 1 { line.removeLast() }
        return line
    }

    private static func fence(_ line: String, column: Int) -> (marker: Character, count: Int, rest: String)? {
        guard !hasCodeIndent(line, column: column) else { return nil }
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        guard let marker = trimmed.first, marker == "`" || marker == "~" else { return nil }
        let count = trimmed.prefix(while: { $0 == marker }).count
        guard count >= 3 else { return nil }
        let rest = String(trimmed.dropFirst(count)).trimmingCharacters(in: .whitespaces)
        guard marker != "`" || !rest.contains("`") else { return nil }
        return (marker, count, rest)
    }

    private static func setextLevel(_ raw: String, column: Int) -> Int? {
        let (indent, underline) = indentation(raw[...], startingAt: column, upTo: column + 4)
        guard indent - column < 4 else { return nil }
        guard let marker = underline.first, marker == "=" || marker == "-",
              underline.drop(while: { $0 == marker }).allSatisfy({ $0 == " " || $0 == "\t" }) else { return nil }
        return marker == "=" ? 1 : 2
    }

    private static func heading(_ line: String) -> (level: Int, text: String)? {
        let level = line.prefix(while: { $0 == "#" }).count
        guard (1...6).contains(level) else { return nil }
        let rest = line.dropFirst(level)
        guard rest.isEmpty || rest.first?.isWhitespace == true else { return nil }
        return (level, String(rest).trimmingCharacters(in: .whitespaces))
    }

    private struct ListMarker {
        let number: Int?
        let contentIndent: Int
        let content: String
        let flatText: String
    }

    private static func parseList(_ lines: [String], index: inout Int,
                                  first: ListMarker, depth: Int, column: Int) -> Block {
        var items: [[Block]] = []
        var flatItems: [String] = []
        let ordered = first.number != nil
        var marker = first
        while true {
            var item = [marker.content]
            var blanks: [String] = []
            index += 1
            while index < lines.count {
                let raw = lines[index]
                let content = removingIndent(marker.contentIndent, from: raw[...], startingAt: column)
                if raw.allSatisfy(\.isWhitespace) {
                    blanks.append(content ?? "")
                } else if let content {
                    item.append(contentsOf: blanks)
                    blanks.removeAll(keepingCapacity: true)
                    item.append(content)
                } else { break }
                index += 1
            }
            // Leave blank lines before a sibling/outside block to the outer parser.
            index -= blanks.count

            if item.count == 1, fence(marker.content, column: marker.contentIndent) == nil,
               !hasCodeIndent(marker.content, column: marker.contentIndent) {
                // Task state starts at the content column, even in the legacy flat cases.
                let content = marker.content.trimmingCharacters(in: .whitespaces)
                let text = MarkdownInlineParser.taskListItem(content) == nil ? marker.flatText : content
                flatItems.append(text)
                items.append([.paragraph(text)])
            } else {
                items.append(located(item, listDepth: depth + 1, column: marker.contentIndent).map(\.block))
            }
            guard index < lines.count, let next = listMarker(lines[index], column: column),
                  (next.number != nil) == ordered else { break }
            marker = next
        }
        if items.count == flatItems.count {
            if let number = first.number { return .numbered(start: number, items: flatItems) }
            return .bullets(flatItems)
        }
        return .structuredList(start: first.number, items: items)
    }

    private static func listMarker(_ raw: String, column: Int) -> ListMarker? {
        let (leading, line) = indentation(raw[...], startingAt: column, upTo: column + 4)
        guard leading - column < 4 else { return nil }
        let number: Int?
        let width: Int
        if let marker = line.first, "-*+•".contains(marker) {
            width = 1
            number = nil
        } else {
            let digits = line.prefix(while: { $0.isASCII && $0.isNumber })
            guard !digits.isEmpty, digits.count <= 9,
                  let delimiter = line.dropFirst(digits.count).first, delimiter == "." || delimiter == ")" else { return nil }
            width = digits.count + 1
            number = Int(digits)
        }
        let rest = line.dropFirst(width)
        let markerEnd = leading + width
        var (contentIndent, _) = indentation(rest, startingAt: markerEnd, upTo: markerEnd + 5)
        guard contentIndent > markerEnd, !rest.trimmingCharacters(in: .whitespaces).isEmpty else { return nil }
        // One to four columns of post-marker padding set the content column.
        // With more padding only the first column belongs to the marker; the
        // rest is indentation for the content (possibly an indented code block).
        if contentIndent - markerEnd > 4 { contentIndent = markerEnd + 1 }
        guard let content = removingIndent(contentIndent, from: rest, startingAt: markerEnd) else { return nil }
        let flatText = String(raw.trimmingCharacters(in: .whitespaces).dropFirst(width + 1))
        return ListMarker(number: number, contentIndent: contentIndent, content: content, flatText: flatText)
    }

    private static func hasCodeIndent(_ line: String, column: Int) -> Bool {
        indentation(line[...], startingAt: column, upTo: column + 4).column >= column + 4
    }

    /// Keep tab stops relative to the original line even after removing list indentation.
    private static func indentation(_ line: Substring, startingAt start: Int, upTo limit: Int)
        -> (column: Int, rest: Substring) {
        var column = start
        var index = line.startIndex
        while column < limit, index < line.endIndex {
            switch line[index] {
            case " ": column += 1
            case "\t": column += 4 - column % 4
            default: return (column, line[index...])
            }
            line.formIndex(after: &index)
        }
        return (column, line[index...])
    }

    private static func removingIndent(_ target: Int, from line: Substring, startingAt start: Int) -> String? {
        let (column, rest) = indentation(line, startingAt: start, upTo: target)
        guard column >= target else { return nil }
        // A tab crossing the requested boundary leaves its remaining columns inside the item.
        return String(repeating: " ", count: column - target) + rest
    }
}
