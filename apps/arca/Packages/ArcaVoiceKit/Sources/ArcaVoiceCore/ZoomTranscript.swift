import Foundation

/// Conservative names from a local Zoom WebVTT. Uncertain timing, labels or
/// competing files leave the transcript's existing speaker labels unchanged.
public enum ZoomTranscript {
    public struct Cue: Equatable, Sendable {
        public var speaker: String?
        public var text: String
        public var start: TimeInterval
        public var end: TimeInterval
    }

    // Bounds apply before allocation-heavy parsing and to adversarial overlaps.
    static let maximumFileBytes = 4 * 1024 * 1024
    static let maximumCues = 20_000
    static let maximumTurns = 20_000
    static let maximumComparisons = 250_000
    static let maximumDirectoryEntries = 4_096
    private static let maximumTextWork = 4 * 1024 * 1024

    public static func parse(_ vtt: String) -> [Cue] {
        guard vtt.utf8.count <= maximumFileBytes else { return [] }
        var cues: [Cue] = []
        var bodies: [String] = []
        var counts: [String: Int] = [:]
        var block: [String] = []
        func appendBlock() {
            defer { block.removeAll(keepingCapacity: true) }
            guard let timing = block.firstIndex(where: { $0.contains("-->") }) else { return }
            let parts = block[timing].components(separatedBy: "-->")
            guard parts.count == 2,
                  let start = seconds(parts[0]),
                  let end = seconds(parts[1].split(whereSeparator: \.isWhitespace).first.map(String.init) ?? ""),
                  end > start else { return }
            let body = block.dropFirst(timing + 1).joined(separator: " ")
            guard !body.isEmpty else { return }
            let (speaker, text) = splitSpeaker(body)
            cues.append(Cue(speaker: speaker, text: text, start: start, end: end))
            bodies.append(body)
            if let speaker { counts[speaker, default: 0] += 1 }
        }
        for raw in vtt.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n") {
            let line = raw.trimmingCharacters(in: .whitespaces)
            if line.isEmpty { appendBlock() } else { block.append(line) }
            if cues.count > maximumCues { return [] }
        }
        appendBlock()
        guard cues.count <= maximumCues else { return [] }
        // A short colon prefix alone is not evidence of a speaker label.
        for index in cues.indices {
            if let speaker = cues[index].speaker, counts[speaker, default: 0] < 2 {
                cues[index].speaker = nil
                cues[index].text = bodies[index]
            }
        }
        return cues
    }

    static func splitSpeaker(_ body: String) -> (String?, String) {
        guard let colon = body.firstIndex(of: ":") else { return (nil, body) }
        let name = body[..<colon].trimmingCharacters(in: .whitespaces)
        let rest = body[body.index(after: colon)...].trimmingCharacters(in: .whitespaces)
        guard isNameLike(name), !rest.isEmpty else { return (nil, body) }
        return (name, rest)
    }

    private static func isNameLike(_ name: String) -> Bool {
        let words = name.split(separator: " ")
        let headings: Set<String> = ["agenda", "note", "notes", "warning", "summary", "topic", "question", "answer", "참고", "안건", "오전", "오후"]
        guard !name.isEmpty, name.count <= 40, (1...4).contains(words.count),
              !headings.contains(name.lowercased()),
              name.unicodeScalars.allSatisfy({ CharacterSet.letters.contains($0)
                  || CharacterSet.nonBaseCharacters.contains($0) || " '-’".unicodeScalars.contains($0) }) else { return false }
        // Latin prose prefixes are not display names. Non-Latin names have no case.
        return words.allSatisfy { word in
            guard let first = word.first, first.isLetter else { return false }
            return !first.isLowercase
        }
    }

    /// WebVTT minute/second fields are finite, nonnegative and below sixty.
    static func seconds(_ raw: String) -> TimeInterval? {
        let fields = raw.trimmingCharacters(in: .whitespaces).replacingOccurrences(of: ",", with: ".")
            .split(separator: ":", omittingEmptySubsequences: false)
        guard (2...3).contains(fields.count) else { return nil }
        var total = 0.0
        for (index, field) in fields.enumerated() {
            guard !field.isEmpty, field.allSatisfy({ $0.isASCII && ($0.isNumber || $0 == ".") }),
                  let value = Double(field), value.isFinite, value >= 0,
                  (index == 0 && fields.count == 3 || value < 60),
                  (index == fields.count - 1 || value.rounded(.down) == value) else { return nil }
            total = total * 60 + value
        }
        return total.isFinite ? total : nil
    }

    private static func overlapsEnough(_ start: TimeInterval, _ end: TimeInterval,
                                       _ otherStart: TimeInterval, _ otherEnd: TimeInterval) -> Bool {
        let overlap = min(end, otherEnd) - max(start, otherStart)
        return overlap > max(end - start, otherEnd - otherStart) / 2
    }

    /// Ends must be sorted or prefix maxima. Find the first span that can overlap.
    private static func firstEnd(after time: TimeInterval, ends: [TimeInterval]) -> Int {
        var low = 0, high = ends.count
        while low < high {
            let middle = (low + high) / 2
            if ends[middle] <= time { low = middle + 1 } else { high = middle }
        }
        return low
    }

    /// Alignment establishes the recording clock, not who spoke each line.
    /// Each rename needs one corroborating cue and no conflicting cue or turn.
    static func names(for turns: [SpeakerTurn], cues: [Cue], offset: TimeInterval = 0,
                      ownerName: String = "") -> [String?] {
        var budget = TextWorkBudget()
        return (try? names(for: turns, cues: cues, offset: offset, ownerName: ownerName, budget: &budget))
            ?? [String?](repeating: nil, count: turns.count)
    }

    private static func names(for turns: [SpeakerTurn], cues: [Cue], offset: TimeInterval,
                              ownerName: String, budget: inout TextWorkBudget) throws(TextWorkLimit) -> [String?] {
        let unnamed = [String?](repeating: nil, count: turns.count)
        guard offset.isFinite, turns.count <= maximumTurns, cues.count <= maximumCues else { return unnamed }
        func valid(_ start: TimeInterval, _ end: TimeInterval) -> Bool {
            start.isFinite && end.isFinite && end > start
        }
        let ordered = turns.indices.filter { valid(turns[$0].start, turns[$0].end) }
            .sorted { turns[$0].start < turns[$1].start }
        var mic: [(start: TimeInterval, end: TimeInterval)] = []
        var overlapping = Set<Int>()
        var furthestRemote: Int?
        for index in ordered {
            let turn = turns[index]
            if turn.channel == .microphone {
                if let last = mic.last, turn.start <= last.end {
                    mic[mic.count - 1].end = max(last.end, turn.end)
                } else { mic.append((turn.start, turn.end)) }
            } else if turn.channel == .systemAudio {
                if let other = furthestRemote, turn.start < turns[other].end {
                    overlapping.insert(index)
                    overlapping.insert(other)
                }
                if furthestRemote.map({ turn.end > turns[$0].end }) ?? true { furthestRemote = index }
            }
        }

        let micEnds = mic.map(\.end)
        var comparisons = 0
        var shifted: [(speaker: String?, text: TextSpan?, start: TimeInterval, end: TimeInterval)] = []
        var counts: [String: Int] = [:]
        for cue in cues {
            if let name = cue.speaker, isNameLike(name), valid(cue.start, cue.end) {
                counts[name, default: 0] += 1
            }
        }
        for cue in cues {
            let start = cue.start + offset, end = cue.end + offset
            guard valid(start, end) else { continue }
            var name = cue.speaker.flatMap {
                counts[$0, default: 0] >= 2 && $0.caseInsensitiveCompare(ownerName) != .orderedSame ? $0 : nil
            }
            if name != nil {
                var covered = 0.0
                var index = firstEnd(after: start, ends: micEnds)
                while index < mic.count && mic[index].start < end {
                    comparisons += 1
                    guard comparisons <= maximumComparisons else { return unnamed }
                    covered += min(end, mic[index].end) - max(start, mic[index].start)
                    if covered > (end - start) / 2 { name = nil; break }
                    index += 1
                }
            }
            // Unnamed/owner cues cannot supply evidence, but can invalidate a
            // turn that overlaps them; don't remove them from the time index.
            let text = name == nil ? nil : textSpan(cue.text, start: start, end: end)
            shifted.append((name, text, start, end))
        }
        shifted.sort { $0.start < $1.start }
        var latest = -Double.infinity
        let ends = shifted.map { cue in
            latest = max(latest, cue.end)
            return latest
        }
        var matches: [Int: [Int]] = [:]
        for index in ordered where turns[index].channel == .systemAudio && !overlapping.contains(index) {
            let turn = turns[index]
            guard let text = textSpan(turn.text, start: turn.start, end: turn.end) else { continue }
            var candidate: Int?
            var speaker: String?
            var ambiguous = false
            var cueIndex = firstEnd(after: turn.start, ends: ends)
            while cueIndex < shifted.count && shifted[cueIndex].start < turn.end {
                comparisons += 1
                guard comparisons <= maximumComparisons else { return unnamed }
                let cue = shifted[cueIndex]
                if cue.end > turn.start {
                    guard let name = cue.speaker, speaker == nil || speaker == name else { ambiguous = true; break }
                    speaker = name
                    if let cueText = cue.text, overlapsEnough(turn.start, turn.end, cue.start, cue.end),
                       try similar(text, cueText, budget: &budget) {
                        guard candidate == nil else { ambiguous = true; break }
                        candidate = cueIndex
                    }
                }
                cueIndex += 1
            }
            if !ambiguous, let candidate { matches[candidate, default: []].append(index) }
        }
        var result = unnamed
        for (cueIndex, indices) in matches where indices.count == 1 {
            result[indices[0]] = shifted[cueIndex].speaker
        }
        return result
    }

    public struct LocalMatch: Sendable {
        public let file: URL?
        public let names: [String?]
        public let offset: TimeInterval?
        public let reason: String
    }

    struct Candidate {
        let file: URL
        let origin: Date?
    }

    /// Filename stamps are UTC; folder stamps use the Mac's local time zone.
    /// These documented-format assumptions are not verified against a live Zoom installation.
    static func recordingOrigin(file: URL, timeZone: TimeZone = .current) -> Date? {
        let name = file.lastPathComponent
        if name.hasPrefix("GMT"), name.count > 18, name.dropFirst(18).first == "_" {
            let stamp = String(name.dropFirst(3).prefix(15))
            if let date = date(stamp, format: "yyyyMMdd-HHmmss", timeZone: TimeZone(secondsFromGMT: 0)!) {
                return date
            }
        }
        return folderStart(file.deletingLastPathComponent(), timeZone: timeZone)
    }

    private static func folderStart(_ folder: URL, timeZone: TimeZone) -> Date? {
        let name = folder.lastPathComponent
        guard name.count >= 19 else { return nil }
        return date(String(name.prefix(19)), format: "yyyy-MM-dd HH.mm.ss", timeZone: timeZone)
    }

    private static func date(_ stamp: String, format: String, timeZone: TimeZone) -> Date? {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.timeZone = timeZone
        formatter.dateFormat = format
        formatter.isLenient = false
        guard let parsed = formatter.date(from: stamp), formatter.string(from: parsed) == stamp else { return nil }
        return parsed
    }

    static let eligibilityTolerance: TimeInterval = 3

    /// Enumerate only immediate folders and their files, with a shared entry
    /// budget. Any second eligible file or an incomplete scan refuses a match.
    static func localCandidate(start: Date, duration: TimeInterval, root: URL,
                               timeZone: TimeZone = .current) -> Candidate? {
        var scanFailed = false
        guard start.timeIntervalSince1970.isFinite, duration.isFinite, duration > 0,
              let folders = FileManager.default.enumerator(at: root,
                  includingPropertiesForKeys: [.isDirectoryKey, .isSymbolicLinkKey, .creationDateKey],
                  options: [.skipsSubdirectoryDescendants, .skipsHiddenFiles],
                  errorHandler: { _, _ in scanFailed = true; return false }) else { return nil }
        let finish = start.addingTimeInterval(duration)
        var candidate: Candidate?
        var entries = 0
        for case let folder as URL in folders {
            entries += 1
            guard entries <= maximumDirectoryEntries, !scanFailed else { return nil }
            guard let attributes = try? folder.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey, .creationDateKey]) else { return nil }
            guard attributes.isDirectory == true, attributes.isSymbolicLink != true else { continue }
            guard let files = FileManager.default.enumerator(at: folder,
                includingPropertiesForKeys: [.isRegularFileKey, .isSymbolicLinkKey],
                options: [.skipsSubdirectoryDescendants, .skipsHiddenFiles],
                errorHandler: { _, _ in scanFailed = true; return false }) else { return nil }
            for case let file as URL in files {
                entries += 1
                guard entries <= maximumDirectoryEntries, !scanFailed else { return nil }
                guard file.pathExtension.lowercased() == "vtt" else { continue }
                guard let values = try? file.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey]) else { return nil }
                guard values.isRegularFile == true, values.isSymbolicLink != true else { continue }
                let origin = recordingOrigin(file: file, timeZone: timeZone)
                // Creation time only admits a folder for text alignment. It is
                // never interpreted as the VTT recording's zero.
                guard let eligibility = origin ?? attributes.creationDate else { return nil }
                guard eligibility >= start.addingTimeInterval(-eligibilityTolerance),
                      eligibility <= finish.addingTimeInterval(eligibilityTolerance) else { continue }
                guard candidate == nil else { return nil }
                candidate = Candidate(file: file, origin: origin)
            }
            if scanFailed { return nil }
        }
        return scanFailed ? nil : candidate
    }

    /// Call from a detached task: filesystem access, parsing and text/timing
    /// checks deliberately do not touch a stored model or the main actor.
    public static func localNames(for turns: [SpeakerTurn], recordingStart: Date, duration: TimeInterval,
                                  root: URL, ownerName: String) -> LocalMatch {
        let unnamed = [String?](repeating: nil, count: turns.count)
        guard turns.count <= maximumTurns else {
            return LocalMatch(file: nil, names: unnamed, offset: nil, reason: "turn limit")
        }
        guard let candidate = localCandidate(start: recordingStart, duration: duration, root: root) else {
            return LocalMatch(file: nil, names: unnamed, offset: nil, reason: "no unique eligible file")
        }
        let file = candidate.file
        guard let size = (try? file.resourceValues(forKeys: [.fileSizeKey]))?.fileSize,
              size <= maximumFileBytes,
              let handle = try? FileHandle(forReadingFrom: file) else {
            return LocalMatch(file: file, names: unnamed, offset: nil, reason: "unreadable or oversized file")
        }
        defer { try? handle.close() }
        guard let data = try? handle.read(upToCount: maximumFileBytes + 1), data.count <= maximumFileBytes,
              let vtt = String(data: data, encoding: .utf8) else {
            return LocalMatch(file: file, names: unnamed, offset: nil, reason: "invalid or oversized UTF-8")
        }
        let cues = parse(vtt)
        let remote = turns.filter { $0.channel == .systemAudio }
        var budget = TextWorkBudget()
        do {
            guard let offset = try alignedOffset(cues: cues, remote: remote,
                                                 proposed: candidate.origin?.timeIntervalSince(recordingStart),
                                                 budget: &budget) else {
                return LocalMatch(file: file, names: unnamed, offset: nil, reason: "text alignment rejected")
            }
            let names = try names(for: turns, cues: cues, offset: offset, ownerName: ownerName, budget: &budget)
            return LocalMatch(file: file, names: names, offset: offset, reason: "text alignment verified")
        } catch {
            return LocalMatch(file: file, names: unnamed, offset: nil, reason: "text work limit")
        }
    }

    private struct TextWorkLimit: Error {}

    private struct TextWorkBudget {
        // Shared by alignment and naming; units are byte visits plus pair steps.
        private var remaining = maximumTextWork

        mutating func charge(_ work: Int) throws(TextWorkLimit) {
            guard work <= remaining else { throw TextWorkLimit() }
            remaining -= work
        }
    }

    private struct TextSpan {
        let text: String
        let byteCount: Int
        let pairs: [String]
        let pairWork: Int
        let length: Int
        let start: TimeInterval
        let end: TimeInterval
    }

    private static func textSpan(_ text: String, start: TimeInterval, end: TimeInterval) -> TextSpan? {
        guard start.isFinite, end.isFinite, end > start, text.utf8.count <= 16_384 else { return nil }
        // Canonicalize once so ordered byte comparisons preserve Swift String equality.
        let normalized = String(text.lowercased().unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) })
            .precomposedStringWithCanonicalMapping
        let chars = Array(normalized)
        guard chars.count >= 8 else { return nil }
        let pairs = Set(zip(chars, chars.dropFirst()).map { String([$0, $1]) })
            .sorted { $0.utf8.lexicographicallyPrecedes($1.utf8) }
        let pairWork = pairs.reduce(0) { $0 + $1.utf8.count + 1 }
        return TextSpan(text: normalized, byteCount: normalized.utf8.count, pairs: pairs, pairWork: pairWork,
                        length: chars.count, start: start, end: end)
    }

    private static func similar(_ lhs: TextSpan, _ rhs: TextSpan,
                                budget: inout TextWorkBudget) throws(TextWorkLimit) -> Bool {
        let threshold = 0.85
        guard Double(min(lhs.length, rhs.length)) >= threshold * Double(max(lhs.length, rhs.length)) else { return false }
        if lhs.byteCount == rhs.byteCount {
            try budget.charge(lhs.byteCount + rhs.byteCount)
            if lhs.text.utf8.elementsEqual(rhs.text.utf8) { return true }
        }
        let required = threshold * Double(max(lhs.pairs.count, rhs.pairs.count))
        guard Double(min(lhs.pairs.count, rhs.pairs.count)) >= required else { return false }
        // Each step advances at least one pair. Charge both inputs to both
        // byte scans (equality and ordering) against the pair that advances.
        try budget.charge(4 * (lhs.pairWork + rhs.pairWork))
        var left = 0, right = 0, intersection = 0
        while left < lhs.pairs.count && right < rhs.pairs.count {
            let a = lhs.pairs[left].utf8, b = rhs.pairs[right].utf8
            if a.elementsEqual(b) {
                intersection += 1
                left += 1
                right += 1
            } else if a.lexicographicallyPrecedes(b) {
                left += 1
            } else {
                right += 1
            }
        }
        return Double(intersection) >= required
    }

    /// At least three long cues and 30% of all long cues must have near-identical
    /// system text with substantial overlap. One median recovery is allowed;
    /// ambiguous repeated text does not vote for a recovered offset.
    static func alignedOffset(cues: [Cue], remote: [SpeakerTurn], proposed: TimeInterval?) -> TimeInterval? {
        var budget = TextWorkBudget()
        return try? alignedOffset(cues: cues, remote: remote, proposed: proposed, budget: &budget)
    }

    private static func alignedOffset(cues: [Cue], remote: [SpeakerTurn], proposed: TimeInterval?,
                                      budget: inout TextWorkBudget) throws(TextWorkLimit) -> TimeInterval? {
        guard cues.count <= maximumCues, remote.count <= maximumTurns else { return nil }
        let cueTexts = cues.compactMap { textSpan($0.text, start: $0.start, end: $0.end) }
        let turnTexts = remote.filter { $0.channel == .systemAudio }
            .compactMap { textSpan($0.text, start: $0.start, end: $0.end) }.sorted { $0.start < $1.start }
        guard cueTexts.count >= 3, turnTexts.count >= 3 else { return nil }
        var comparisons = 0
        var latest = -Double.infinity
        let turnEnds = turnTexts.map { turn -> TimeInterval in
            latest = max(latest, turn.end)
            return latest
        }
        func verifies(_ offset: TimeInterval) throws(TextWorkLimit) -> Bool {
            guard offset.isFinite else { return false }
            var matchedTurns: Set<Int> = []
            for cue in cueTexts {
                let start = cue.start + offset, end = cue.end + offset
                guard start.isFinite, end.isFinite else { return false }
                var index = firstEnd(after: start, ends: turnEnds)
                while index < turnTexts.count && turnTexts[index].start < end {
                    comparisons += 1
                    guard comparisons <= maximumComparisons else { return false }
                    let turn = turnTexts[index]
                    if !matchedTurns.contains(index), overlapsEnough(start, end, turn.start, turn.end),
                       try similar(cue, turn, budget: &budget) {
                        matchedTurns.insert(index)
                        break
                    }
                    index += 1
                }
            }
            return matchedTurns.count >= 3 && Double(matchedTurns.count) >= Double(cueTexts.count) * 0.3
        }
        if let proposed, try verifies(proposed) { return proposed }
        guard comparisons < maximumComparisons else { return nil }
        // Charge exact recovery keys for building both indexes and for each
        // cue's possible lookup in both indexes.
        for turn in turnTexts { try budget.charge(turn.byteCount + 1) }
        for cue in cueTexts { try budget.charge(3 * (cue.byteCount + 1)) }
        let exact = Dictionary(grouping: turnTexts, by: \.text)
        let cueCounts = Dictionary(grouping: cueTexts, by: \.text).mapValues(\.count)
        var differences: [TimeInterval] = []
        for cue in cueTexts {
            guard cueCounts[cue.text] == 1 else { continue }
            if let same = exact[cue.text] {
                // Repeated identical text has no unique time anchor.
                if same.count == 1 { differences.append(same[0].start - cue.start) }
                continue
            }
            var matching: TextSpan?
            var ambiguous = false
            for turn in turnTexts {
                comparisons += 1
                guard comparisons <= maximumComparisons else { return nil }
                if try similar(cue, turn, budget: &budget) {
                    if matching != nil { ambiguous = true; break }
                    matching = turn
                }
            }
            if !ambiguous, let matching { differences.append(matching.start - cue.start) }
        }
        guard differences.count >= 3 else { return nil }
        differences.sort()
        let recovered = differences[differences.count / 2]
        return try verifies(recovered) ? recovered : nil
    }
}
