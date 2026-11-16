import CryptoKit
import Foundation

/// Line edits addressed by hash-verified tags: a Swift port of the owner's
/// hashline engine (plugsuits `packages/cea/src/tools/utils/hashline`).
/// Every line is shown as `N#ID|text`. An edit names the lines it changes by
/// their `N#ID` tag, and the whole call is refused when any tag no longer
/// matches its line, so an edit never lands on a line the caller did not see.
public enum Hashline {
    // MARK: - Tags

    static let alphabet: [Character] = Array("ZPMQVRWSNKTXJBYH")
    static let ids: [String] = (0..<256).map { String([alphabet[$0 / 16], alphabet[$0 % 16]]) }

    /// The two-letter id of a line: SHA-256 of `"<seed>:<line without white
    /// space>"`, first four bytes read big-endian, mod 256. The seed is 0 when
    /// the line has a letter or digit, else the line number, so blank and
    /// punctuation-only lines still get distinct ids.
    public static func lineHash(_ number: Int, _ text: String) -> String {
        let stripped = String(String.UnicodeScalarView(text.unicodeScalars.filter { !isWhitespace($0) }))
        let seed = stripped.unicodeScalars.contains(where: isLetterOrDigit) ? 0 : number
        let digest = Array(SHA256.hash(data: Data("\(seed):\(stripped)".utf8)))
        // A big-endian UInt32 mod 256 is its last byte.
        return ids[Int(digest[3])]
    }

    /// `N#ID`.
    public static func tag(_ number: Int, _ text: String) -> String {
        "\(number)#\(lineHash(number, text))"
    }

    /// `N#ID|text`.
    public static func formatLine(_ number: Int, _ text: String) -> String {
        "\(tag(number, text))|\(text)"
    }

    /// One `N#ID|text` line per entry, numbered from 1, joined with "\n".
    public static func format(_ lines: [String]) -> String {
        lines.enumerated().map { formatLine($0.offset + 1, $0.element) }.joined(separator: "\n")
    }

    /// Splits text at "\n" into lines; empty text has no lines.
    public static func lines(of text: String) -> [String] {
        guard !text.isEmpty else { return [] }
        return text.unicodeScalars.split(separator: "\n", omittingEmptySubsequences: false)
            .map { String(Substring($0)) }
    }

    // MARK: - Edits

    public enum Op: String, Sendable, CaseIterable {
        case replace, append, prepend
    }

    /// `replace` changes the line at `pos` (or the range `pos`…`end`); empty
    /// `lines` deletes it. `append` / `prepend` insert after / before `pos`,
    /// or at the end / the start when `pos` is nil.
    public struct Edit: Equatable, Sendable {
        public var op: Op
        public var pos: String?
        public var end: String?
        public var lines: [String]

        public init(op: Op, pos: String? = nil, end: String? = nil, lines: [String]) {
            self.op = op
            self.pos = pos
            self.end = end
            self.lines = lines
        }
    }

    public struct LineRef: Equatable, Sendable {
        public var line: Int
        public var hash: String
    }

    public enum Failure: Error, Equatable, Sendable {
        /// Tags that no longer match their line. `message` shows those lines
        /// (marked `>>>`) with fresh tags and two lines of context.
        case mismatch(lines: [Int], remaps: [String: String], message: String)
        case invalidReference(String)
        case outOfRange(line: Int, count: Int)
        case overlap(String)
        case invalidRange(start: Int, end: Int)
        case emptyInsert(String)

        public var message: String {
            switch self {
            case .mismatch(_, _, let message), .invalidReference(let message), .overlap(let message),
                 .emptyInsert(let message):
                return message
            case .outOfRange(let line, let count):
                return "Line number \(line) out of bounds (there are \(count) lines)"
            case .invalidRange(let start, let end):
                return "Invalid range: start line \(start) cannot be greater than end line \(end)"
            }
        }
    }

    public struct Report: Equatable, Sendable {
        public var lines: [String]
        /// Edits that left the lines as they were.
        public var noopEdits: Int
        /// Identical edits dropped before applying.
        public var deduplicatedEdits: Int
    }

    /// Applies every edit or none. Tags are checked against `original` first;
    /// edits then run bottom-up, so an edit never shifts the lines another
    /// edit points at.
    public static func apply(_ edits: [Edit], to original: [String]) throws(Failure) -> Report {
        guard !edits.isEmpty else { return Report(lines: original, noopEdits: 0, deduplicatedEdits: 0) }

        // Parsed (with the hint) before sorting, so a bad tag always gets it.
        var parsed: [Parsed] = []
        for (index, raw) in edits.enumerated() {
            parsed.append(try Parsed(raw, index: index, lines: original))
        }

        let sorted = parsed.sorted { a, b in
            if a.sortLine != b.sortLine { return a.sortLine > b.sortLine }
            if a.edit.op.precedence != b.edit.op.precedence { return a.edit.op.precedence < b.edit.op.precedence }
            return a.index < b.index
        }
        var seen = Set<String>()
        var unique: [Parsed] = []
        for edit in sorted where seen.insert(edit.dedupeKey).inserted {
            unique.append(edit)
        }

        try validate(unique.flatMap { [$0.pos, $0.end].compactMap { $0 } }, in: original)
        try checkRanges(unique)

        var lines = original
        var noop = 0
        for edit in unique {
            let next = try edit.applied(to: lines)
            if sameLines(next, lines) {
                noop += 1
            } else {
                lines = next
            }
        }
        return Report(lines: lines, noopEdits: noop, deduplicatedEdits: sorted.count - unique.count)
    }

    /// One edit with its tags parsed, in the reference's normal form: trimmed
    /// tags, empty ones dropped, `end` alone standing in for `pos`.
    struct Parsed {
        let edit: Edit
        let index: Int
        let pos: LineRef?
        let end: LineRef?

        init(_ raw: Edit, index: Int, lines: [String]) throws(Failure) {
            let posText = Hashline.trim(raw.pos ?? "")
            let endText = Hashline.trim(raw.end ?? "")
            let anchor: String? = !posText.isEmpty ? posText : (!endText.isEmpty ? endText : nil)
            let rangeEnd: String? = raw.op == .replace && !posText.isEmpty && !endText.isEmpty ? endText : nil
            if raw.op == .replace, anchor == nil {
                throw .invalidReference(
                    "replace requires at least one anchor line reference (pos or end)")
            }
            edit = Edit(op: raw.op, pos: anchor, end: rangeEnd, lines: raw.lines)
            self.index = index
            pos = try anchor.map { (text) throws(Failure) in try Hashline.parseRef(text, hintFrom: lines) }
            end = try rangeEnd.map { (text) throws(Failure) in try Hashline.parseRef(text, hintFrom: lines) }
        }

        var sortLine: Double {
            switch edit.op {
            case .replace: return Double((end ?? pos)?.line ?? 0)
            case .append: return pos.map { Double($0.line) } ?? .infinity
            case .prepend: return pos.map { Double($0.line) } ?? -.infinity
            }
        }

        var dedupeKey: String {
            [edit.op.rawValue, edit.pos ?? "", edit.end ?? "",
             Hashline.stripLinePrefixes(edit.lines).joined(separator: "\n")].joined(separator: "|")
        }

        func applied(to lines: [String]) throws(Failure) -> [String] {
            switch edit.op {
            case .replace:
                let start = pos!.line
                return end.map { Hashline.replaceRange(lines, start: start, end: $0.line, with: edit.lines) }
                    ?? Hashline.replaceLine(lines, start, with: edit.lines)
            case .append:
                guard let pos else { return try Hashline.appendAtEnd(lines, edit.lines) }
                return try Hashline.insertAfter(lines, pos.line, anchor: edit.pos ?? "", edit.lines)
            case .prepend:
                guard let pos else { return try Hashline.prependAtStart(lines, edit.lines) }
                return try Hashline.insertBefore(lines, pos.line, anchor: edit.pos ?? "", edit.lines)
            }
        }
    }

    // MARK: - Validation

    private static let mismatchContext = 2

    /// Every tag must point inside the lines and match the line it names.
    static func validate(_ refs: [LineRef], in lines: [String]) throws(Failure) {
        var mismatched: [LineRef] = []
        for ref in refs {
            guard ref.line >= 1, ref.line <= lines.count else {
                throw .outOfRange(line: ref.line, count: lines.count)
            }
            if lineHash(ref.line, lines[ref.line - 1]) != ref.hash,
               !mismatched.contains(where: { $0.line == ref.line }) {
                mismatched.append(ref)
            }
        }
        guard !mismatched.isEmpty else { return }
        var remaps: [String: String] = [:]
        for ref in mismatched {
            remaps["\(ref.line)#\(ref.hash)"] = tag(ref.line, lines[ref.line - 1])
        }
        throw .mismatch(lines: mismatched.map(\.line).sorted(), remaps: remaps,
                        message: mismatchMessage(mismatched.map(\.line), lines: lines))
    }

    static func mismatchMessage(_ changed: [Int], lines: [String]) -> String {
        var shown = Set<Int>()
        for line in changed {
            let low = max(1, line - mismatchContext)
            let high = min(lines.count, line + mismatchContext)
            if low <= high { shown.formUnion(low...high) }
        }
        var output = [
            "\(changed.count) line\(changed.count > 1 ? "s have" : " has") changed since last read. "
                + "Use updated {line_number}#{hash_id} references below (>>> marks changed lines).",
            "",
        ]
        var previous: Int?
        for line in shown.sorted() {
            if let previous, line > previous + 1 { output.append("    ...") }
            previous = line
            let prefix = formatLine(line, lines[line - 1])
            output.append(changed.contains(line) ? ">>> \(prefix)" : "    \(prefix)")
        }
        return output.joined(separator: "\n")
    }

    /// Start after end, then any two replaces that touch the same line.
    /// The reference only compares ranges with each other; here a single-line
    /// replace is a range of one line, so two replaces of one line are
    /// refused instead of the later one silently winning. Lines, not edit
    /// numbers, are named: callers may hand in a subset of their edits.
    static func checkRanges(_ edits: [Parsed]) throws(Failure) {
        var ranges: [(start: Int, end: Int)] = []
        for edit in edits where edit.edit.op == .replace {
            let start = edit.pos!.line
            let end = edit.end?.line ?? start
            guard start <= end else { throw .invalidRange(start: start, end: end) }
            ranges.append((start, end))
        }
        ranges.sort { $0.start != $1.start ? $0.start < $1.start : $0.end < $1.end }
        for (previous, current) in zip(ranges, ranges.dropFirst()) where current.start <= previous.end {
            throw .overlap("Overlapping edits detected: lines \(previous.start)-\(previous.end) overlap with lines "
                + "\(current.start)-\(current.end). Replace each line with one edit only.")
        }
    }

    // MARK: - Tag parsing (tolerant)

    private static let refPattern = regex(#"\A([0-9]+)#([ZPMQVRWSNKTXJBYH]{2})\z"#)
    private static let refExtractPattern = regex(#"([0-9]+#[ZPMQVRWSNKTXJBYH]{2})"#)
    private static let diffPrefixPattern = regex(#"\A(?:>>>|[+-])\s*"#)
    private static let hashSpacePattern = regex(#"\s*#\s*"#)
    private static let pipeSuffixPattern = regex(#"\|.*\z"#)
    private static let trailingHashPattern = regex(#"#([ZPMQVRWSNKTXJBYH]{2})\z"#)

    /// Accepts `12#VK`, `>>> 12#VK`, `+12#VK`, `12 # VK`, `12#VK|text`, and
    /// the first tag inside longer text.
    static func normalizeRef(_ ref: String) -> String {
        let original = trim(ref)
        var text = replacing(diffPrefixPattern, in: original, with: "")
        text = replacing(hashSpacePattern, in: text, with: "#")
        text = replacing(pipeSuffixPattern, in: text, with: "")
        text = trim(text)
        if groups(refPattern, in: text) != nil { return text }
        if let extracted = groups(refExtractPattern, in: text) { return extracted[1] }
        return original
    }

    public static func parseRef(_ ref: String) throws(Failure) -> LineRef {
        let normalized = normalizeRef(ref)
        if let match = groups(refPattern, in: normalized) {
            return LineRef(line: Int(match[1]) ?? Int.max, hash: match[2])
        }
        if let hashIndex = normalized.firstIndex(of: "#"), hashIndex > normalized.startIndex {
            let prefix = String(normalized[..<hashIndex])
            let suffix = String(normalized[normalized.index(after: hashIndex)...])
            let digitsOnly = !prefix.isEmpty && prefix.unicodeScalars.allSatisfy { ("0"..."9").contains($0) }
            if !digitsOnly, suffix.count == 2, suffix.allSatisfy(alphabet.contains) {
                throw .invalidReference(
                    "Invalid line reference: \"\(ref)\". \"\(prefix)\" is not a line number. "
                        + "Use the actual line number from the tagged lines.")
            }
        }
        throw .invalidReference(
            "Invalid line reference format: \"\(ref)\". Expected format: \"{line_number}#{hash_id}\"")
    }

    /// `parseRef`, adding "Did you mean …?" when the hash is on some line.
    static func parseRef(_ ref: String, hintFrom lines: [String]) throws(Failure) -> LineRef {
        do {
            return try parseRef(ref)
        } catch {
            guard case .invalidReference(let message) = error,
                  let hash = groups(trailingHashPattern, in: trim(ref))?[1],
                  let index = lines.indices.first(where: { lineHash($0 + 1, lines[$0]) == hash }) else { throw error }
            throw .invalidReference("\(message) Did you mean \"\(index + 1)#\(hash)\"?")
        }
    }

    // MARK: - Replacement text clean-up

    private static let hashlinePrefixPattern = regex(#"\A\s*(?:>>>|>>)?\s*[0-9]+\s*#\s*[ZPMQVRWSNKTXJBYH]{2}\|"#)
    private static let diffPlusPattern = regex(#"\A\+(?!\+)"#)

    /// Drops `N#ID|` prefixes echoed from the tagged lines, or diff `+`
    /// prefixes, when at least half of the non-empty lines carry them.
    public static func stripLinePrefixes(_ lines: [String]) -> [String] {
        let nonEmpty = lines.filter { !$0.isEmpty }
        guard !nonEmpty.isEmpty else { return lines }
        let hashCount = nonEmpty.filter { matches(hashlinePrefixPattern, $0) }.count
        let plusCount = nonEmpty.filter { matches(diffPlusPattern, $0) }.count
        let half = Double(nonEmpty.count) * 0.5
        if hashCount > 0, Double(hashCount) >= half {
            return lines.map { replacing(hashlinePrefixPattern, in: $0, with: "") }
        }
        if plusCount > 0, Double(plusCount) >= half {
            return lines.map { replacing(diffPlusPattern, in: $0, with: "") }
        }
        return lines
    }

    static func restoreLeadingIndent(_ template: String, _ line: String) -> String {
        guard !line.isEmpty else { return line }
        let indent = leadingWhitespace(template)
        guard !indent.isEmpty, leadingWhitespace(line).isEmpty, trim(template) != trim(line) else { return line }
        return indent + line
    }

    static func stripInsertAnchorEcho(_ anchor: String, _ lines: [String]) -> [String] {
        guard let first = lines.first, equalIgnoringWhitespace(first, anchor) else { return lines }
        return Array(lines.dropFirst())
    }

    static func stripInsertBeforeEcho(_ anchor: String, _ lines: [String]) -> [String] {
        guard lines.count > 1, let last = lines.last, equalIgnoringWhitespace(last, anchor) else { return lines }
        return Array(lines.dropLast())
    }

    /// A range replacement that also repeats the line before or after it.
    static func stripRangeBoundaryEcho(_ lines: [String], start: Int, end: Int, _ new: [String]) -> [String] {
        guard new.count > 1, new.count > end - start + 1 else { return new }
        var out = new
        if start >= 2, equalIgnoringWhitespace(out[0], lines[start - 2]) {
            out.removeFirst()
        }
        if end < lines.count, let last = out.last, equalIgnoringWhitespace(last, lines[end]) {
            out.removeLast()
        }
        return out
    }

    // MARK: - Primitives

    static func replaceLine(_ lines: [String], _ line: Int, with text: [String]) -> [String] {
        let original = lines[line - 1]
        let corrected = autocorrectReplacementLines([original], stripLinePrefixes(text))
        var result = lines
        result.replaceSubrange((line - 1)..<line, with: restoringFirstIndent(corrected, from: original))
        return result
    }

    static func replaceRange(_ lines: [String], start: Int, end: Int, with text: [String]) -> [String] {
        let original = Array(lines[(start - 1)..<end])
        let stripped = stripRangeBoundaryEcho(lines, start: start, end: end, stripLinePrefixes(text))
        let corrected = autocorrectReplacementLines(original, stripped)
        var result = lines
        result.replaceSubrange((start - 1)..<end, with: restoringFirstIndent(corrected, from: lines[start - 1]))
        return result
    }

    private static func restoringFirstIndent(_ lines: [String], from template: String) -> [String] {
        guard let first = lines.first else { return lines }
        return [restoreLeadingIndent(template, first)] + lines.dropFirst()
    }

    static func insertAfter(_ lines: [String], _ line: Int, anchor: String, _ text: [String]) throws(Failure) -> [String] {
        let new = stripInsertAnchorEcho(lines[line - 1], stripLinePrefixes(text))
        guard !new.isEmpty else { throw .emptyInsert("append (anchored) requires non-empty text for \(anchor)") }
        var result = lines
        result.insert(contentsOf: new, at: line)
        return result
    }

    static func insertBefore(_ lines: [String], _ line: Int, anchor: String, _ text: [String]) throws(Failure) -> [String] {
        let new = stripInsertBeforeEcho(lines[line - 1], stripLinePrefixes(text))
        guard !new.isEmpty else { throw .emptyInsert("prepend (anchored) requires non-empty text for \(anchor)") }
        var result = lines
        result.insert(contentsOf: new, at: line - 1)
        return result
    }

    static func appendAtEnd(_ lines: [String], _ text: [String]) throws(Failure) -> [String] {
        let new = stripLinePrefixes(text)
        guard !new.isEmpty else { throw .emptyInsert("append requires non-empty text") }
        return lines == [""] ? new : lines + new
    }

    static func prependAtStart(_ lines: [String], _ text: [String]) throws(Failure) -> [String] {
        let new = stripLinePrefixes(text)
        guard !new.isEmpty else { throw .emptyInsert("prepend requires non-empty text") }
        return lines == [""] ? new : new + lines
    }

    // MARK: - Autocorrect of replacement lines

    static func autocorrectReplacementLines(_ original: [String], _ replacement: [String]) -> [String] {
        var next = maybeExpandSingleLineMerge(original, replacement)
        next = restoreOldWrappedLines(original, next)
        next = restoreIndentForPairedReplacement(original, next)
        return next
    }

    /// Original lines the replacement re-wrapped over several lines (same
    /// text apart from white space) are put back as the one original line.
    static func restoreOldWrappedLines(_ original: [String], _ replacement: [String]) -> [String] {
        guard !original.isEmpty, replacement.count >= 2 else { return replacement }
        var canonical: [String: (line: String, count: Int)] = [:]
        for line in original {
            let key = stripWhitespace(line)
            if let existing = canonical[key] {
                canonical[key] = (existing.line, existing.count + 1)
            } else {
                canonical[key] = (line, 1)
            }
        }
        var candidates: [(start: Int, length: Int, replacement: String, canonical: String)] = []
        for start in replacement.indices {
            var length = 2
            while length <= 10, start + length <= replacement.count {
                let span = replacement[start..<(start + length)]
                if !span.contains(where: { trim($0).isEmpty }) {
                    let key = stripWhitespace(span.joined())
                    if let match = canonical[key], match.count == 1, key.utf16.count >= 6 {
                        candidates.append((start, length, match.line, key))
                    }
                }
                length += 1
            }
        }
        guard !candidates.isEmpty else { return replacement }
        var keyCounts: [String: Int] = [:]
        for candidate in candidates { keyCounts[candidate.canonical, default: 0] += 1 }
        let unique = candidates.filter { keyCounts[$0.canonical] == 1 }.sorted { $0.start > $1.start }
        var accepted: [(start: Int, length: Int, replacement: String)] = []
        var nextAvailable = Int.max
        for candidate in unique where candidate.start + candidate.length <= nextAvailable {
            accepted.append((candidate.start, candidate.length, candidate.replacement))
            nextAvailable = candidate.start
        }
        var corrected = replacement
        for candidate in accepted {
            corrected.replaceSubrange(candidate.start..<(candidate.start + candidate.length), with: [candidate.replacement])
        }
        return corrected
    }

    /// Same number of lines: each new line without indent takes the indent of
    /// the line it replaces.
    static func restoreIndentForPairedReplacement(_ original: [String], _ replacement: [String]) -> [String] {
        guard original.count == replacement.count else { return replacement }
        return zip(original, replacement).map { old, line in
            guard !line.isEmpty, leadingWhitespace(line).isEmpty else { return line }
            let indent = leadingWhitespace(old)
            guard !indent.isEmpty, !trim(old).isEmpty, trim(old) != trim(line) else { return line }
            return indent + line
        }
    }

    // MARK: - Merge expansion

    private static let continuationPattern = regex(#"(?:&&|\|\||\?\?|\?|:|=|,|\+|-|\*|/|\.|\()\s*\z"#)
    private static let semicolonSplitPattern = regex(#";\s+"#)
    private static let mergeOperators: Set<UInt16> = Set("|&?".utf16)

    /// One replacement line for several original lines: split it back at the
    /// original lines' text, or at "; ", when that gives the same count.
    static func maybeExpandSingleLineMerge(_ original: [String], _ replacement: [String]) -> [String] {
        guard replacement.count == 1, original.count > 1 else { return replacement }
        let merged = Array(replacement[0].utf16)
        let parts = original.map(trim).filter { !$0.isEmpty }
        guard parts.count == original.count else { return replacement }
        if let indices = orderedMatchIndices(merged, parts.map { Array($0.utf16) }),
           let expanded = expand(merged, at: indices), expanded.count == original.count {
            return expanded
        }
        let split = splitMergedBySemicolons(replacement[0])
        return split.count == original.count ? split : replacement
    }

    private static func orderedMatchIndices(_ merged: [UInt16], _ parts: [[UInt16]]) -> [Int]? {
        var indices: [Int] = []
        var offset = 0
        for part in parts {
            guard let match = exactOrTrimmedMatch(merged, part, from: offset) ?? fuzzyMatch(merged, part, from: offset)
            else { return nil }
            indices.append(match.index)
            offset = match.index + match.length
        }
        return indices
    }

    private static func exactOrTrimmedMatch(_ merged: [UInt16], _ part: [UInt16],
                                            from offset: Int) -> (index: Int, length: Int)? {
        if let index = indexOf(part, in: merged, from: offset) { return (index, part.count) }
        let partText = String(decoding: part, as: UTF16.self)
        let stripped = Array(replacing(continuationPattern, in: partText, with: "").utf16)
        guard stripped != part, let index = indexOf(stripped, in: merged, from: offset) else { return nil }
        return (index, stripped.count)
    }

    /// Matches while ignoring `|`, `&` and `?`, which a merge often adds.
    private static func fuzzyMatch(_ merged: [UInt16], _ part: [UInt16], from offset: Int) -> (index: Int, length: Int)? {
        let segment = Array(merged[min(offset, merged.count)...])
        let segmentStripped = segment.filter { !mergeOperators.contains($0) }
        let partStripped = part.filter { !mergeOperators.contains($0) }
        guard let strippedIndex = indexOf(partStripped, in: segmentStripped, from: 0) else { return nil }
        var strippedPos = 0
        var position = 0
        while strippedPos < strippedIndex, position < segment.count {
            if !mergeOperators.contains(segment[position]) { strippedPos += 1 }
            position += 1
        }
        var consumed = 0
        var length = 0
        while consumed < partStripped.count, position + length < segment.count {
            if !mergeOperators.contains(segment[position + length]) { consumed += 1 }
            length += 1
        }
        return (offset + position, length)
    }

    private static func expand(_ merged: [UInt16], at indices: [Int]) -> [String]? {
        var expanded: [String] = []
        for (number, start) in indices.enumerated() {
            let end = number + 1 < indices.count ? indices[number + 1] : merged.count
            guard start <= end else { return nil }
            let candidate = trim(String(decoding: merged[start..<end], as: UTF16.self))
            guard !candidate.isEmpty else { return nil }
            expanded.append(candidate)
        }
        return expanded
    }

    private static func splitMergedBySemicolons(_ merged: String) -> [String] {
        let pieces = split(semicolonSplitPattern, merged)
        return pieces.enumerated().map { index, piece in
            index < pieces.count - 1 && !piece.hasSuffix(";") ? piece + ";" : piece
        }
        .map(trim)
        .filter { !$0.isEmpty }
    }

    // MARK: - Text helpers (JavaScript semantics)

    /// JavaScript's `\s`.
    static func isWhitespace(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.value {
        case 0x09...0x0D, 0x20, 0xA0, 0x1680, 0x2000...0x200A, 0x2028, 0x2029, 0x202F, 0x205F, 0x3000, 0xFEFF:
            return true
        default:
            return false
        }
    }

    /// JavaScript's `[\p{L}\p{N}]`.
    static func isLetterOrDigit(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.properties.generalCategory {
        case .uppercaseLetter, .lowercaseLetter, .titlecaseLetter, .modifierLetter, .otherLetter,
             .decimalNumber, .letterNumber, .otherNumber:
            return true
        default:
            return false
        }
    }

    static func trim(_ text: String) -> String {
        let scalars = text.unicodeScalars
        guard let first = scalars.firstIndex(where: { !isWhitespace($0) }),
              let last = scalars.lastIndex(where: { !isWhitespace($0) }) else { return "" }
        return String(scalars[first...last])
    }

    static func leadingWhitespace(_ text: String) -> String {
        String(String.UnicodeScalarView(text.unicodeScalars.prefix(while: isWhitespace)))
    }

    static func stripWhitespace(_ text: String) -> String {
        String(String.UnicodeScalarView(text.unicodeScalars.filter { !isWhitespace($0) }))
    }

    static func equalIgnoringWhitespace(_ a: String, _ b: String) -> Bool {
        a.utf8.elementsEqual(b.utf8) || stripWhitespace(a).utf8.elementsEqual(stripWhitespace(b).utf8)
    }

    /// Code-unit equality, as in JavaScript (Swift's `==` treats canonically
    /// equivalent strings as equal).
    static func sameLines(_ a: [String], _ b: [String]) -> Bool {
        a.count == b.count && zip(a, b).allSatisfy { $0.utf8.elementsEqual($1.utf8) }
    }

    private static func indexOf(_ needle: [UInt16], in haystack: [UInt16], from offset: Int) -> Int? {
        let start = min(max(offset, 0), haystack.count)
        guard !needle.isEmpty else { return start }
        guard needle.count <= haystack.count - start else { return nil }
        for index in start...(haystack.count - needle.count)
            where haystack[index..<(index + needle.count)].elementsEqual(needle) {
            return index
        }
        return nil
    }

    private static func regex(_ pattern: String) -> NSRegularExpression {
        try! NSRegularExpression(pattern: pattern)
    }

    private static func matches(_ regex: NSRegularExpression, _ text: String) -> Bool {
        regex.firstMatch(in: text, range: NSRange(text.startIndex..., in: text)) != nil
    }

    /// The whole match and its groups, or nil.
    private static func groups(_ regex: NSRegularExpression, in text: String) -> [String]? {
        guard let match = regex.firstMatch(in: text, range: NSRange(text.startIndex..., in: text)) else { return nil }
        return (0..<match.numberOfRanges).map { index in
            Range(match.range(at: index), in: text).map { String(text[$0]) } ?? ""
        }
    }

    /// Replaces the first match only, like JavaScript's `replace` without `g`.
    private static func replacing(_ regex: NSRegularExpression, in text: String, with replacement: String) -> String {
        guard let match = regex.firstMatch(in: text, range: NSRange(text.startIndex..., in: text)),
              let range = Range(match.range, in: text) else { return text }
        return text.replacingCharacters(in: range, with: replacement)
    }

    private static func split(_ regex: NSRegularExpression, _ text: String) -> [String] {
        var pieces: [String] = []
        var start = text.startIndex
        for match in regex.matches(in: text, range: NSRange(text.startIndex..., in: text)) {
            guard let range = Range(match.range, in: text) else { continue }
            pieces.append(String(text[start..<range.lowerBound]))
            start = range.upperBound
        }
        pieces.append(String(text[start...]))
        return pieces
    }
}

private extension Hashline.Op {
    /// Same line: replace first, then append, then prepend.
    var precedence: Int {
        switch self {
        case .replace: 0
        case .append: 1
        case .prepend: 2
        }
    }
}
