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

    /// `offset` is the signed location of Zoom's zero on ARCA's clock.
    /// Cues mostly covered by microphone speech cannot identify remote speech.
    public static func names(for turns: [(start: TimeInterval, end: TimeInterval)], cues: [Cue],
                             offset: TimeInterval = 0,
                             microphone: [(start: TimeInterval, end: TimeInterval)] = [],
                             ownerName: String = "") -> [String?] {
        let unnamed = [String?](repeating: nil, count: turns.count)
        guard offset.isFinite, turns.count <= maximumTurns, cues.count <= maximumCues,
              microphone.count <= maximumTurns else { return unnamed }
        func valid(_ span: (start: TimeInterval, end: TimeInterval)) -> Bool {
            span.start.isFinite && span.end.isFinite && span.end > span.start
        }
        var mic: [(start: TimeInterval, end: TimeInterval)] = []
        for span in microphone.filter({ valid($0) }).sorted(by: { $0.start < $1.start }) {
            if let last = mic.last, span.start <= last.end {
                mic[mic.count - 1].end = max(last.end, span.end)
            } else { mic.append(span) }
        }
        // Sorted disjoint microphone spans and prefix-maximum cue ends allow
        // binary searches without scanning the entire meeting for every line.
        func firstEnd(after time: TimeInterval, ends: [TimeInterval]) -> Int {
            var low = 0, high = ends.count
            while low < high {
                let middle = (low + high) / 2
                if ends[middle] <= time { low = middle + 1 } else { high = middle }
            }
            return low
        }
        let micEnds = mic.map(\.end)
        var comparisons = 0
        var eligible: [Cue] = []
        var counts: [String: Int] = [:]
        for cue in cues {
            if let name = cue.speaker, isNameLike(name), valid((cue.start, cue.end)) {
                counts[name, default: 0] += 1
            }
        }
        for cue in cues {
            guard let name = cue.speaker, counts[name, default: 0] >= 2,
                  name.caseInsensitiveCompare(ownerName) != .orderedSame,
                  valid((cue.start, cue.end)) else { continue }
            let start = cue.start + offset, end = cue.end + offset
            guard valid((start, end)) else { continue }
            var covered = 0.0
            var index = firstEnd(after: start, ends: micEnds)
            while index < mic.count && mic[index].start < end {
                comparisons += 1
                guard comparisons <= maximumComparisons else { return unnamed }
                covered += max(0, min(end, mic[index].end) - max(start, mic[index].start))
                if covered > (end - start) * 0.5 { break }
                index += 1
            }
            guard covered <= (end - start) * 0.5 else { continue }
            eligible.append(Cue(speaker: name, text: cue.text, start: start, end: end))
        }
        eligible.sort { $0.start < $1.start }
        guard !eligible.isEmpty else { return unnamed }
        var ends: [TimeInterval] = []
        var latest = -Double.infinity
        for cue in eligible { latest = max(latest, cue.end); ends.append(latest) }
        var result = unnamed
        for (turnIndex, turn) in turns.enumerated() where valid(turn) {
            var votes: [String: Double] = [:]
            var index = firstEnd(after: turn.start, ends: ends)
            while index < eligible.count && eligible[index].start < turn.end {
                comparisons += 1
                guard comparisons <= maximumComparisons else { return unnamed }
                let cue = eligible[index]
                let overlap = min(turn.end, cue.end) - max(turn.start, cue.start)
                if overlap > 0, let name = cue.speaker { votes[name, default: 0] += overlap }
                index += 1
            }
            let ranked = votes.sorted { $0.value > $1.value }
            if let winner = ranked.first, ranked.count == 1 || winner.value > ranked[1].value {
                result[turnIndex] = winner.key
            }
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
        let remoteIndices = turns.indices.filter { turns[$0].channel == .systemAudio }
        let remote = remoteIndices.map { turns[$0] }
        guard let offset = alignedOffset(cues: cues, remote: remote,
                                         proposed: candidate.origin?.timeIntervalSince(recordingStart)) else {
            return LocalMatch(file: file, names: unnamed, offset: nil, reason: "text alignment rejected")
        }
        let names = names(for: remote.map { ($0.start, $0.end) }, cues: cues, offset: offset,
                          microphone: turns.filter { $0.channel == .microphone }.map { ($0.start, $0.end) },
                          ownerName: ownerName)
        var result = unnamed
        for (index, name) in zip(remoteIndices, names) { result[index] = name }
        return LocalMatch(file: file, names: result, offset: offset, reason: "text alignment verified")
    }

    private struct TextSpan {
        let text: String
        let pairs: Set<String>
        let start: TimeInterval
        let end: TimeInterval
    }

    private static func textSpan(_ text: String, start: TimeInterval, end: TimeInterval) -> TextSpan? {
        guard start.isFinite, end.isFinite, end > start, text.utf8.count <= 16_384 else { return nil }
        let normalized = String(text.lowercased().unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) })
        guard normalized.count >= 8 else { return nil }
        let chars = Array(normalized)
        let pairs = Set(zip(chars, chars.dropFirst()).map { String([$0, $1]) })
        return TextSpan(text: normalized, pairs: pairs, start: start, end: end)
    }

    /// At least three long cues and 30% of all long cues must have near-identical
    /// system text at the proposed time (+/-3 seconds). One median recovery is
    /// allowed; ambiguous repeated text does not vote for a recovered offset.
    static func alignedOffset(cues: [Cue], remote: [SpeakerTurn], proposed: TimeInterval?) -> TimeInterval? {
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
        func similar(_ lhs: TextSpan, _ rhs: TextSpan) -> Bool {
            if lhs.text == rhs.text { return true }
            let intersection = lhs.pairs.intersection(rhs.pairs).count
            return Double(intersection) >= 0.85 * Double(max(lhs.pairs.count, rhs.pairs.count))
        }
        func verifies(_ offset: TimeInterval) -> Bool {
            guard offset.isFinite else { return false }
            var matchedTurns: Set<Int> = []
            for cue in cueTexts {
                let start = cue.start + offset, end = cue.end + offset
                guard start.isFinite, end.isFinite else { return false }
                var low = 0, high = turnEnds.count
                while low < high {
                    let middle = (low + high) / 2
                    if turnEnds[middle] < start - 3 { low = middle + 1 } else { high = middle }
                }
                var index = low
                while index < turnTexts.count && turnTexts[index].start <= end + 3 {
                    comparisons += 1
                    guard comparisons <= maximumComparisons else { return false }
                    let turn = turnTexts[index]
                    if !matchedTurns.contains(index), turn.end >= start - 3, similar(cue, turn) {
                        matchedTurns.insert(index)
                        break
                    }
                    index += 1
                }
            }
            return matchedTurns.count >= 3 && Double(matchedTurns.count) >= Double(cueTexts.count) * 0.3
        }
        if let proposed, verifies(proposed) { return proposed }
        guard comparisons < maximumComparisons else { return nil }
        let exact = Dictionary(grouping: turnTexts, by: \.text)
        let cueCounts = Dictionary(grouping: cueTexts, by: \.text).mapValues(\.count)
        var differences: [TimeInterval] = []
        for cue in cueTexts {
            guard cueCounts[cue.text] == 1 else { continue }
            if let same = exact[cue.text], same.count == 1 {
                differences.append(same[0].start - cue.start)
                continue
            }
            // Repeated identical text has no unique time anchor.
            if exact[cue.text] != nil { continue }
            var matching: TextSpan?
            var ambiguous = false
            for turn in turnTexts {
                comparisons += 1
                guard comparisons <= maximumComparisons else { return nil }
                if similar(cue, turn) {
                    if matching != nil { ambiguous = true; break }
                    matching = turn
                }
            }
            if !ambiguous, let matching { differences.append(matching.start - cue.start) }
        }
        guard differences.count >= 3 else { return nil }
        differences.sort()
        let recovered = differences[differences.count / 2]
        return verifies(recovered) ? recovered : nil
    }
}
