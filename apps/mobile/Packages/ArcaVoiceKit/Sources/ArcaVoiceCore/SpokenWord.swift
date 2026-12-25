import Foundation

/// One word and when it was said, in seconds of the recording.
public struct SpokenWord: Sendable, Codable, Equatable {
    public var text: String
    public var start: TimeInterval
    public var end: TimeInterval

    public init(text: String, start: TimeInterval, end: TimeInterval) {
        self.text = text
        self.start = start
        self.end = end
    }

    /// One entry for each word of `text`, with the times of the same words in
    /// `heard`. A recognizer leaves out what it couldn't place, and a later
    /// correction can change a word: those share the time between their
    /// neighbours. Empty when `heard` is.
    public static func fit(_ heard: [SpokenWord], to text: String,
                           within range: ClosedRange<TimeInterval>) -> [SpokenWord] {
        let written = text.split(whereSeparator: \.isWhitespace).map(String.init)
        guard !heard.isEmpty, !written.isEmpty else { return [] }
        func plain(_ word: String) -> String { word.precomposedStringWithCompatibilityMapping }
        let changes = written.map(plain).difference(from: heard.map { plain($0.text) })
        var missing = Set<Int>(), extra = Set<Int>()
        for change in changes {
            switch change {
            case .insert(let offset, _, _): missing.insert(offset)
            case .remove(let offset, _, _): extra.insert(offset)
            }
        }
        var known = heard.indices.lazy.filter { !extra.contains($0) }.map { heard[$0] }.makeIterator()
        let placed = written.indices.map { missing.contains($0) ? nil : known.next() }

        var result = [SpokenWord]()
        var index = 0
        while index < written.count {
            if let word = placed[index] {
                result.append(SpokenWord(text: written[index], start: word.start, end: word.end))
                index += 1
                continue
            }
            let next = placed[index...].firstIndex { $0 != nil } ?? written.count
            let from = result.last?.end ?? range.lowerBound
            let until = next < written.count ? placed[next]!.start : range.upperBound
            let share = max(0, until - from) / Double(next - index)
            for step in index..<next {
                let start = from + share * Double(step - index)
                result.append(SpokenWord(text: written[step], start: start, end: start + share))
            }
            index = next
        }
        return result
    }
}
