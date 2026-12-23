import Foundation

/// One word and when it was said, in seconds. The text starts with a space where the transcript has one.
public struct TimedWord: Codable, Equatable, Sendable {
    public var text: String
    public var start: Double
    public var end: Double

    public init(_ text: String, _ start: Double, _ end: Double) {
        self.text = text
        self.start = start
        self.end = end
    }
}

public enum TimedText {
    /// Gives every word of `text` a time, so that a transcript built from times never loses words.
    ///
    /// The engine leaves out words made only of punctuation. Where speech is too fast for its timing head it leaves
    /// out a whole passage. Punctuation joins the word before it. A passage shares the time up to the next word.
    public static func complete(_ text: String, timed: [TimedWord], duration: Double) -> [TimedWord] {
        var out: [TimedWord] = []
        var waiting: [Substring] = []
        var next = 0

        func place(before end: Double) {
            guard !waiting.isEmpty else { return }
            defer { waiting = [] }
            let start = out.last?.end ?? 0
            let spoken = waiting.contains { $0.contains { $0.isLetter || $0.isNumber } }
            if spoken, end - start >= 0.02 * Double(waiting.count) {
                let perCharacter = (end - start) / Double(waiting.reduce(0) { $0 + $1.count })
                var at = start
                for word in waiting {
                    let until = at + perCharacter * Double(word.count)
                    out.append(TimedWord(" " + word, at, until))
                    at = until
                }
            } else if out.isEmpty {
                out.append(TimedWord(" " + waiting.joined(separator: " "), 0, max(end, 0.1)))
            } else {
                out[out.count - 1].text += " " + waiting.joined(separator: " ")
            }
        }

        for word in text.split(whereSeparator: \.isWhitespace) {
            // The engine times NFKC text. Compare in that form and keep the original spelling.
            var span: (start: Double, end: Double)?
            for part in word.precomposedStringWithCompatibilityMapping.split(whereSeparator: \.isWhitespace)
            where next < timed.count && timed[next].text == part {
                span = (span?.start ?? timed[next].start, timed[next].end)
                next += 1
            }
            guard let span else { waiting.append(word); continue }
            place(before: span.start)
            // Next to speech the engine left out, one short word can claim all of that time.
            let longest = span.start + 0.5 * Double(word.count)
            out.append(TimedWord(" " + word, span.start, min(max(span.end, span.start + 0.01), longest)))
        }
        place(before: duration)
        return out
    }

    /// Japanese and Chinese are written without spaces, so half a minute can arrive as one word.
    /// Cuts such a word after each sentence. Numbers, addresses and names like 3.5 or Node.js stay whole.
    public static func sentences(in word: String) -> [String] {
        let characters = Array(word)
        let closing = "\"'”’」』）)】"
        var out = [""]
        for (index, character) in characters.enumerated() {
            out[out.count - 1].append(character)
            guard index + 1 < characters.count, !(closing + "。！？.!?…、,").contains(characters[index + 1]),
                  // The mark that ends a sentence can be followed by closing quotes and brackets.
                  let mark = characters[...index].lastIndex(where: { !closing.contains($0) }) else { continue }
            let before = mark > 0 ? characters[mark - 1] : "."
            // A closing quote or bracket after the mark means that it was not a dot inside a name.
            let insideName = mark == index && (before == "." || (before.isASCII && characters[index + 1].isASCII))
            if "。！？".contains(characters[mark]) || (".!?".contains(characters[mark]) && !insideName) { out.append("") }
        }
        return out
    }

    /// Splits a word over its sentences. `times` are the sentences' own times; without them each gets its share by length.
    public static func split(_ word: TimedWord, into parts: [String], times: [(start: Double, end: Double)]) -> [TimedWord] {
        let length = parts.reduce(0) { $0 + $1.count }
        func time(after characters: Int) -> Double {
            word.start + (word.end - word.start) * Double(characters) / Double(length)
        }
        var done = 0
        return parts.enumerated().map { index, part in
            defer { done += part.count }
            return times.count == parts.count
                ? TimedWord(part, times[index].start, max(times[index].end, times[index].start + 0.01))
                : TimedWord(part, time(after: done), time(after: done + part.count))
        }
    }
}
