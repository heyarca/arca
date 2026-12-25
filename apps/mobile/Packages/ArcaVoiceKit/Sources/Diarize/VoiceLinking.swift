import Accelerate
import Foundation
import ArcaVoiceCore

/// The recognizer already tells voices apart, five minutes at a time. This
/// joins its names over the whole recording, by what the voices sound like.
enum VoiceLinking {
    /// Two names belong to one person from this likeness on. Between .4 and .6
    /// the practice recordings gave the same result.
    static let samePerson: Float = 0.5
    /// A voice needs this much speech before anything is compared with it.
    static let leastSpeech: TimeInterval = 2.5
    /// Shorter lines don't shape the voice they belong to.
    static let shapingLine: TimeInterval = 0.8
    /// Shorter lines say nothing about a voice.
    static let shortestLine: TimeInterval = 0.4
    /// A long monologue must not drown the other lines of a voice.
    static let longestLine: TimeInterval = 8

    /// A voice with less speech than this is nearly always somebody who has a
    /// bigger one already: 57 of 61 in recordings cut into many parts.
    static let ownVoice: TimeInterval = 5
    /// It joins the voice it sounds like from this likeness on.
    static let leftover: Float = 0.4

    /// Neighbouring turns with one name, as index lists: a line long enough to
    /// hear whose it is. `turns` are in start order.
    static func lines(_ turns: [SpeakerTurn], names: [String]) -> [[Int]] {
        var lines: [[Int]] = []
        var end: TimeInterval = 0
        for index in turns.indices {
            if let last = lines.last, names[last[0]] == names[index],
               turns[index].start - end <= 1, turns[index].end - turns[last[0]].start <= 15 {
                lines[lines.count - 1].append(index)
                end = max(end, turns[index].end)
            } else {
                lines.append([index])
                end = turns[index].end
            }
        }
        return lines
    }

    /// One voice per line, "V1", "V2", … in order of first speaking. The two
    /// most alike names are joined first. Two names of one part stay apart:
    /// there the recognizer heard them next to each other. Only what is left
    /// over with hardly any speech joins across that line.
    /// - Parameter names: the recognizer's name of each line.
    /// - Parameter parts: the part of the recording each name is from.
    static func link(names: [String], parts: [String: String], lengths: [TimeInterval],
                     prints: [[Float]?]) -> [String] {
        struct Group {
            var names: Set<String>
            var parts: Set<String>
            var sum: [Float]
            var speech: TimeInterval
        }
        var groups: [Group] = []
        for name in names where !groups.contains(where: { $0.names.contains(name) }) {
            let mine = names.indices.filter { names[$0] == name }
            let (sum, speech) = center(of: mine, lengths: lengths, prints: prints)
            groups.append(Group(names: [name], parts: [parts[name] ?? ""], sum: sum, speech: speech))
        }
        func likeness(_ a: Group, _ b: Group) -> Float {
            guard a.parts.isDisjoint(with: b.parts), a.speech >= leastSpeech, b.speech >= leastSpeech else { return -1 }
            return VoicePrint.cosine(a.sum, b.sum)
        }
        var table = groups.map { a in groups.map { likeness(a, $0) } }
        while true {
            var best: (value: Float, a: Int, b: Int) = (samePerson, -1, -1)
            for a in groups.indices {
                for b in groups.indices where a < b && table[a][b] >= best.value && (table[a][b] > best.value || best.a < 0) {
                    best = (table[a][b], a, b)
                }
            }
            guard best.a >= 0 else { break }
            let gone = groups.remove(at: best.b)
            groups[best.a].names.formUnion(gone.names)
            groups[best.a].parts.formUnion(gone.parts)
            groups[best.a].sum = zip(groups[best.a].sum, gone.sum).map(+)
            groups[best.a].speech += gone.speech
            table.remove(at: best.b)
            for row in table.indices { table[row].remove(at: best.b) }
            for other in groups.indices {
                let value = other == best.a ? -1 : likeness(groups[best.a], groups[other])
                table[best.a][other] = value
                table[other][best.a] = value
            }
        }
        // Without this an hour in a noisy room ends with dozens of speakers.
        let speech = groups.map { group in
            names.indices.filter { group.names.contains(names[$0]) }.reduce(0) { $0 + lengths[$1] }
        }
        let big = groups.indices.filter { speech[$0] >= ownVoice }
        var home = Array(groups.indices)
        for small in groups.indices where speech[small] < ownVoice {
            let mine = names.indices.filter { groups[small].names.contains(names[$0]) }
            let sound = center(of: mine, lengths: lengths, prints: prints, shortest: shortestLine).sum
            let alike = big.map { (group: $0, value: VoicePrint.cosine(groups[$0].sum, sound)) }
                .max { $0.value < $1.value }
            if let alike, alike.value >= leftover { home[small] = alike.group }
        }
        var numbers: [Int: Int] = [:]
        return names.map { name in
            let group = home[groups.firstIndex { $0.names.contains(name) } ?? 0]
            let number = numbers[group] ?? numbers.count + 1
            numbers[group] = number
            return "V\(number)"
        }
    }

    /// How much every line sounds like every voice. A line is never compared
    /// with itself: its own voice is what the other lines of that voice are.
    static func likeness(voices: [String], lengths: [TimeInterval], prints: [[Float]?]) -> [[String: Float]] {
        var centers: [String: (sum: [Float], speech: TimeInterval)] = [:]
        for voice in Set(voices) {
            centers[voice] = center(of: voices.indices.filter { voices[$0] == voice }, lengths: lengths, prints: prints)
        }
        return voices.indices.map { line in
            guard lengths[line] >= shortestLine, let print = prints[line] else { return [:] }
            var row: [String: Float] = [:]
            for (voice, center) in centers {
                var (sum, speech) = center
                if voice == voices[line], lengths[line] >= shapingLine {
                    let weight = min(longestLine, lengths[line])
                    speech -= weight
                    sum = zip(sum, print).map { $0 - $1 * Float(weight) }
                }
                if speech >= leastSpeech { row[voice] = VoicePrint.cosine(sum, print) }
            }
            return row
        }
    }

    /// What some lines sound like together, and how much speech that rests on.
    static func center(of lines: [Int], lengths: [TimeInterval], prints: [[Float]?],
                       shortest: TimeInterval = shapingLine) -> (sum: [Float], speech: TimeInterval) {
        var sum: [Float] = []
        var speech: TimeInterval = 0
        for line in lines where lengths[line] >= shortest {
            guard let print = prints[line] else { continue }
            let weight = min(longestLine, lengths[line])
            speech += weight
            if sum.isEmpty { sum = [Float](repeating: 0, count: print.count) }
            for index in sum.indices where index < print.count { sum[index] += print[index] * Float(weight) }
        }
        return (sum, speech)
    }

    // MARK: - Two people under one voice

    /// A voice is cut where its two halves are less alike than this.
    static let twoPeople: Float = 0.3
    /// Each half needs this much speech: less is a cough or a crossing voice.
    static let leastHalf: TimeInterval = 6
    /// Shorter lines don't decide where a voice is cut.
    static let tellingLine: TimeInterval = 1

    /// The software that follows people gives two of them one voice when they
    /// sound alike to it or take turns quickly. Reading the talk rarely mends
    /// that, so such a voice is cut by its sound first: "S3" keeps the half
    /// that spoke longer, the other becomes "S3x1".
    ///
    /// Measured together with the reader's question which voices are one person
    /// (tcpWER, three rounds each, 25 December 2026): 1.1 points better on the
    /// 37 recordings the limits were chosen on, 0.9 [0.2, 1.8] on 19 others.
    static func split(voices: [String], spans: [Range<TimeInterval>], prints: [[Float]?]) -> [String] {
        var voices = voices
        let sounds = prints.map { print in print.flatMap { $0.contains { $0 != 0 } ? VoicePrint.normalized($0) : nil } }
        let lengths = spans.map { $0.upperBound - $0.lowerBound }
        var waiting = Set(voices).sorted()
        var pieces: [String: Int] = [:]
        while !waiting.isEmpty {
            let voice = waiting.removeFirst()
            let mine = voices.indices.filter { voices[$0] == voice }
            let telling = mine.filter { lengths[$0] >= tellingLine && sounds[$0] != nil }
            guard let halves = halves(telling.map { sounds[$0] ?? [] }, weights: telling.map { min(longestLine, lengths[$0]) }),
                  halves.alike < twoPeople, min(halves.speech.0, halves.speech.1) >= leastHalf else { continue }
            let root = String(voice.prefix { $0 != "x" })
            pieces[root, default: 0] += 1
            let piece = "\(root)x\(pieces[root, default: 1])"
            let leaves = Dictionary(uniqueKeysWithValues: zip(telling, halves.isOther))
            for line in mine {
                let goes: Bool
                if let decided = leaves[line] {
                    goes = decided
                } else if lengths[line] >= 0.5, let sound = sounds[line] {
                    goes = dot(sound, halves.centers.1) > dot(sound, halves.centers.0)
                } else {
                    // Too short to hear: like the nearest line that was heard.
                    func gap(_ other: Int) -> TimeInterval {
                        max(spans[other].lowerBound - spans[line].upperBound, spans[line].lowerBound - spans[other].upperBound, 0)
                    }
                    goes = telling.min { gap($0) < gap($1) }.flatMap { leaves[$0] } ?? false
                }
                if goes { voices[line] = piece }
            }
            waiting += [voice, piece]
        }
        return voices
    }

    private struct Halves {
        /// The half with less speech.
        var isOther: [Bool]
        var centers: ([Float], [Float])
        var speech: (TimeInterval, TimeInterval)
        var alike: Float
    }

    /// The best way to put some sounds in two groups by their direction. Tried
    /// from the pairs that are least alike.
    private static func halves(_ sounds: [[Float]], weights: [TimeInterval]) -> Halves? {
        guard sounds.count >= 4 else { return nil }
        // Hours of one voice: comparing all pairs of a part of it will do.
        let step = max(1, (sounds.count + 399) / 400)
        let some = Array(stride(from: 0, to: sounds.count, by: step))
        var pairs: [(value: Float, a: Int, b: Int)] = []
        for (index, a) in some.enumerated() {
            for b in some[(index + 1)...] {
                let value = dot(sounds[a], sounds[b])
                if pairs.count == 6, value >= pairs[5].value { continue }
                pairs.insert((value, a, b), at: pairs.firstIndex { value < $0.value } ?? pairs.count)
                if pairs.count > 6 { pairs.removeLast() }
            }
        }
        var best: (value: Double, isOther: [Bool], centers: ([Float], [Float]))?
        for pair in pairs {
            var centers = (sounds[pair.a], sounds[pair.b])
            var isOther: [Bool] = []
            var isCut = true
            for _ in 0..<12 {
                let next = sounds.map { dot($0, centers.1) > dot($0, centers.0) }
                isCut = next.contains(true) && next.contains(false)
                if !isCut || next == isOther { break }
                isOther = next
                centers = (center(sounds, weights, isOther.map(!)), center(sounds, weights, isOther))
            }
            guard isCut else { continue }
            let value = zip(sounds, weights).reduce(0.0) {
                $0 + $1.1 * Double(max(dot($1.0, centers.0), dot($1.0, centers.1)))
            }
            if value > best?.value ?? -.infinity { best = (value, isOther, centers) }
        }
        guard var best else { return nil }
        func speech(_ isOther: Bool) -> TimeInterval {
            zip(best.isOther, weights).reduce(0) { $0 + ($1.0 == isOther ? $1.1 : 0) }
        }
        var spoken = (speech(false), speech(true))
        if spoken.0 < spoken.1 {
            best.isOther = best.isOther.map(!)
            best.centers = (best.centers.1, best.centers.0)
            spoken = (spoken.1, spoken.0)
        }
        return Halves(isOther: best.isOther, centers: best.centers, speech: spoken, alike: dot(best.centers.0, best.centers.1))
    }

    private static func center(_ sounds: [[Float]], _ weights: [TimeInterval], _ isMember: [Bool]) -> [Float] {
        var sum = [Float](repeating: 0, count: sounds[0].count)
        for index in sounds.indices where isMember[index] {
            sum = vDSP.add(sum, vDSP.multiply(Float(weights[index]), sounds[index]))
        }
        return VoicePrint.normalized(sum)
    }

    private static func dot(_ a: [Float], _ b: [Float]) -> Float {
        a.count == b.count ? vDSP.dot(a, b) : 0
    }
}
