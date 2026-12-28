package struct Span: Encodable {
    package let voice: String
    package let startMs: Int
    package let endMs: Int
    package init(voice: String, startMs: Int, endMs: Int) {
        self.voice = voice
        self.startMs = startMs
        self.endMs = endMs
    }
}

/// Voice vectors never leave the helper. An empty result label means the
/// recording source is the only safe attribution for this turn.
package enum TurnRefinement {
    package typealias Vector = [Float]

    // When a presenter dominates the meeting, clustering can collapse
    // several quieter attendees into a single second voice.
    package static func needsSecondLook(_ turns: [Span]) -> Bool {
        guard turns.count >= 20 else { return false }
        let talkTime = Dictionary(grouping: turns, by: \.voice).values.map {
            $0.reduce(0) { $0 + ($1.endMs - $1.startMs) }
        }
        return talkTime.count > 1 && (talkTime.max() ?? 0) * 4 >= talkTime.reduce(0, +) * 3
    }

    package enum Alternative { case conservative, singleVoice, dominant }

    package static func alternative(for turns: [Span]) -> Alternative? {
        let groups = Dictionary(grouping: turns, by: \.voice)
        if groups.count == 1 { return turns.count >= 20 ? .singleVoice : nil }
        if groups.values.contains(where: { $0.count == 1 && $0[0].endMs - $0[0].startMs < 5000 }) {
            return .conservative
        }
        return needsSecondLook(turns) ? .dominant : nil
    }

    package static func moreSupportedVoices(in revised: [Span], than original: [Span]) -> Bool {
        let groups = Dictionary(grouping: revised, by: \.voice)
        return groups.count > Set(original.map(\.voice)).count &&
            revised.count * 10 >= original.count * 9 &&
            groups.values.allSatisfy { $0.count >= 3 && $0.reduce(0) { $0 + ($1.endMs - $1.startMs) } >= 5000 }
    }

    package struct Tie {
        package let startMs: Int
        package let endMs: Int
        let contenders: Set<String>
    }

    package static func candidates(_ rows: [[Int]], spans: [Span], durationMs: Int) -> [Span] {
        var ties = [Tie]()
        return candidates(rows, spans: spans, durationMs: durationMs, ties: &ties)
    }

    package static func candidates(
        _ rows: [[Int]], spans: [Span], durationMs: Int, ties: inout [Tie]
    ) -> [Span] {
        let ordered = spans.sorted { $0.startMs < $1.startMs }
        var first = 0
        var end = 0
        var turns = [Span]()
        for row in rows {
            guard row.count == 2, row[0] >= 0, row[1] > row[0] else { continue }
            // Word timings can overlap or round past EOF. Never train on
            // the same samples twice, or attribute a mostly missing row.
            let start = max(end, row[0])
            let stop = min(durationMs, row[1])
            guard stop > start, stop - start > (row[1] - row[0]) / 2 else { continue }
            end = stop
            while first < ordered.count && ordered[first].endMs <= start { first += 1 }
            var coverage = [String: Int]()
            for span in ordered[first...] {
                if span.startMs >= end { break }
                let overlap = min(end, span.endMs) - max(start, span.startMs)
                if overlap > 0 { coverage[span.voice, default: 0] += overlap }
            }
            guard let best = coverage.max(by: { $0.value < $1.value }),
                  best.value >= max(1, min(400, (end - start) / 3)) else { continue }
            let contenders = coverage.filter { $0.value * 5 >= best.value * 4 }
            if contenders.count == 1 {
                turns.append(Span(voice: best.key, startMs: start, endMs: end))
            } else if (500...15_000).contains(end - start) {
                ties.append(Tie(startMs: start, endMs: end, contenders: Set(contenders.keys)))
            }
        }
        return turns
    }

    private static func dot(_ a: Vector, _ b: Vector) -> Float {
        zip(a, b).reduce(0) { $0 + $1.0 * $1.1 }
    }

    private static func unit(_ a: Vector) -> Vector {
        let norm = dot(a, a).squareRoot()
        return norm > 0 ? a.map { $0 / norm } : a
    }

    /// Tied rows never train the centers, even after a match. Only local
    /// contenders with repeated evidence can win over the other voices.
    package static func resolve(
        _ ties: [Tie], vectors: [Vector], labels: [String], references: [Vector]
    ) -> [Span] {
        guard !ties.isEmpty, ties.count == vectors.count, labels.count == references.count,
              let size = references.first?.count, size > 0 else { return [] }
        let groups = Dictionary(grouping: labels.indices.filter { !labels[$0].isEmpty }, by: { labels[$0] })
        let centers = groups.compactMapValues { indices -> Vector? in
            guard indices.count >= 2, indices.allSatisfy({
                let v = references[$0]
                return v.count == size && dot(v, v) > 0 && dot(v, v).isFinite
            }) else { return nil }
            return unit(indices.reduce([Float](repeating: 0, count: size)) { zip($0, unit(references[$1])).map(+) })
        }
        guard centers.count >= 2 else { return [] }
        return zip(ties, vectors).compactMap { row, vector in
            guard vector.count == size else { return nil }
            let v = unit(vector)
            let scores = centers.mapValues { dot(v, $0) }
            guard let best = scores.max(by: { $0.value < $1.value }), best.value > 0.60,
                  row.contenders.contains(best.key), row.contenders.allSatisfy({ scores[$0] != nil }),
                  scores.allSatisfy({ $0.key == best.key || best.value - $0.value > 0.20 }) else { return nil }
            return Span(voice: best.key, startMs: row.startMs, endMs: row.endMs)
        }
    }

    /// A second clustering can split off a real voice but leave the
    /// remaining cluster full of unrelated turns. Each group must win a
    /// majority of its own votes with the current turn held out.
    package static func consistentSplit(_ labels: [String], vectors: [Vector]) -> Bool {
        guard labels.count == vectors.count, let size = vectors.first?.count, size > 0,
              vectors.allSatisfy({ $0.count == size && dot($0, $0) > 0 }) else { return false }
        let voices = vectors.map(unit)
        let groups = Dictionary(grouping: labels.indices, by: { labels[$0] })
        let sums = groups.mapValues { indices in
            indices.reduce([Float](repeating: 0, count: size)) { zip($0, voices[$1]).map(+) }
        }
        let centers = sums.mapValues(unit)
        return groups.count > 1 && groups.allSatisfy { label, indices in
            guard indices.count >= 2, let sum = sums[label] else { return false }
            let votes = indices.count { i in
                let own = dot(voices[i], unit(zip(sum, voices[i]).map(-)))
                return own > 0 && centers.allSatisfy { $0.key == label || own > dot(voices[i], $0.value) }
            }
            return votes * 2 > indices.count
        }
    }

    package static func classify(
        _ labels: [String], vectors: [Vector], short: Bool, turns: [Span] = [], changes: [[Int]] = []
    ) -> [String] {
        guard let first = vectors.first, !first.isEmpty, vectors.count == labels.count,
              vectors.allSatisfy({ $0.count == first.count && dot($0, $0) > 0 }) else { return labels }
        let voices = vectors.map(unit)
        if short, voices.count <= 16 { return recurringVoices(voices, turns: turns) ?? labels }
        let groups = Dictionary(grouping: labels.indices, by: { labels[$0] })
        if groups.count == 1, turns.count == voices.count {
            // There is no competing center to check outliers against.
            // Require the full two-group evidence before creating a guest.
            var result = labels
            if (4...40).contains(labels.count) {
                splitRecurring(Array(labels.indices), vectors: voices, turns: turns,
                               labels: &result, boundaries: Set(changes))
            }
            return result
        }
        let sums = groups.mapValues { indices in
            indices.reduce([Float](repeating: 0, count: first.count)) { zip($0, voices[$1]).map(+) }
        }
        let centers = sums.mapValues(unit)
        // Leave the current turn out of its own reference. Never erase a
        // speaker's only appearance or learn a new voice from a single nod.
        var uncertain = [Int]()
        var result = labels
        for i in labels.indices {
            let original = labels[i]
            guard let sum = sums[original], let group = groups[original], group.count > 1 else { continue }
            let own = unit(zip(sum, voices[i]).map(-))
            var best = (original, dot(voices[i], own))
            var runnerUp: Float = -1
            for (label, center) in centers where label != original {
                guard let members = groups[label], members.count >= 2 else { continue }
                var similarity = dot(voices[i], center)
                // A second outlier in a different cluster can pull its whole
                // center across the switch threshold. Require independent
                // support in small clusters before moving a turn.
                if members.count <= 16, similarity >= 0.5,
                   let total = sums[label],
                   let nearest = members.max(by: { dot(voices[i], voices[$0]) < dot(voices[i], voices[$1]) }) {
                    let rest = unit(zip(total, voices[nearest]).map(-))
                    similarity = min(similarity, dot(voices[i], rest))
                }
                if similarity > best.1 {
                    runnerUp = best.1
                    best = (label, similarity)
                } else {
                    runnerUp = max(runnerUp, similarity)
                }
            }
            let margin = best.1 - runnerUp
            if best.1 >= 0.5 && margin > 0.15 {
                result[i] = best.0
            } else if group.count >= 4 && (best.1 < 0.4 || (best.1 < 0.45 && margin < 0.1)) {
                // Keep an uncontested segmentation result while looking for
                // quieter guests. A weak vector alone cannot overrule it.
                uncertain.append(i)
                if best.1 < 0.25 || margin < 0.05 { result[i] = "" }
            }
        }
        // A quiet guest can be absorbed by a dominant speaker. Only restore
        // a separate voice when two outliers strongly match each other.
        // Bound comparisons even if an entire long track is noisy.
        var recovered = [Int: String]()
        for (index, i) in uncertain.enumerated() {
            let recent = uncertain[..<index].suffix(32)
            guard let j = recent.max(by: { dot(voices[i], voices[$0]) < dot(voices[i], voices[$1]) }),
                  dot(voices[i], voices[j]) >= 0.7 else { continue }
            let guest = recovered[j] ?? "guest-\(j)"
            recovered[j] = guest
            recovered[i] = guest
            result[j] = guest
            result[i] = guest
        }
        if turns.count == voices.count {
            let finalGroups = Dictionary(grouping: result.indices.filter { !result[$0].isEmpty }, by: { result[$0] })
            let boundaries = Set(changes.filter { $0.count == 2 && $0[0] >= 0 && $0[0] < $0[1] })
            for indices in finalGroups.values where (4...40).contains(indices.count) {
                splitRecurring(indices, vectors: voices, turns: turns, labels: &result, boundaries: boundaries)
            }
        }
        return result
    }

    private static func splitRecurring(
        _ indices: [Int], vectors: [Vector], turns: [Span], labels: inout [String], boundaries: Set<[Int]>
    ) {
        splitIfSupported(indices, vectors: vectors, turns: turns, labels: &labels)
        guard indices.count >= 6, !boundaries.isEmpty, let first = indices.first,
              indices.allSatisfy({ labels[$0] == labels[first] }) else { return }
        let pairs = indices.indices.dropFirst().filter { i in
            boundaries.contains([turns[indices[i - 1]].startMs, turns[indices[i]].startMs])
        }
        if !pairs.isEmpty {
            splitIfSupported(indices, vectors: vectors, turns: turns, labels: &labels, changes: pairs)
        }
    }

    /// An initial cluster can contain two similar voices. Look for two
    /// recurring groups, checking each utterance against independent examples
    /// from its own group. A single unusual sentence cannot create a speaker.
    private static func splitIfSupported(
        _ indices: [Int], vectors: [Vector], turns: [Span], labels: inout [String], changes: [Int] = []
    ) {
        let values = indices.map { vectors[$0] }
        let scores = values.map { v in values.map { dot(v, $0) } }
        // A request and reply or two introductions can justify testing
        // tighter cores. They cannot establish a voice without agreement
        // between multiple independent examples of each speaker.
        let prompted = !changes.isEmpty
        var groups = repeatedGroups(scores, threshold: prompted ? 0.69 : 0.60)
        if !prompted, groups.count > 3 {
            // Two voices can each have more than one recurring register.
            // Only combine registers if every turn belongs to one of two
            // sustained voices. The independent checks below still apply.
            groups = repeatedGroups(scores)
            guard groups.count == 2, groups.allSatisfy({ $0.count >= 3 }),
                  groups[0].count + groups[1].count == indices.count else { return }
        }
        guard (2...3).contains(groups.count) else { return }
        let covered = groups.reduce(0) { $0 + $1.count }
        // With only two independent samples per person, demand complete
        // coverage and a clear acoustic gap across every pair. A lone
        // unusual sentence, hesitation or noisy turn vetoes this split.
        let small = indices.count < 6
        if small {
            guard groups.count == 2, covered == indices.count,
                  groups[0].allSatisfy({ i in groups[1].allSatisfy { j in scores[i][j] < 0.4 } })
            else { return }
        } else if prompted {
            guard groups.count == 2, covered * 5 >= indices.count * 3 else { return }
        } else if covered * 3 < indices.count * 2 { return }
        if groups.count == 3 {
            // A single voice can have two registers. Only combine them
            // when there is a distinct closest pair.
            let pairs = [(0, 1), (0, 2), (1, 2)].map { a, b in
                (a, b, average(scores, groups[a], groups[b]))
            }.sorted { $0.2 > $1.2 }
            guard pairs[0].2 >= 0.4, pairs[0].2 > pairs[1].2 + 0.025 else { return }
            let other = groups.remove(at: pairs[0].1)
            groups[pairs[0].0] += other
        }
        groups.sort { $0.count > $1.count }
        guard groups[0].allSatisfy({ i in groups[1].allSatisfy { j in scores[i][j] < 0.70 } }) else { return }
        let sums = groups.map { group in
            group.dropFirst().reduce(values[group[0]]) { zip($0, values[$1]).map(+) }
        }
        let centers = sums.map(unit)
        var supported = Set<Int>()
        if prompted {
            let margins = values.map { dot($0, centers[0]) - dot($0, centers[1]) }
            for i in changes {
                let a = margins[i - 1], b = margins[i]
                if a * b < 0, min(abs(a), abs(b)) > 0.03, max(abs(a), abs(b)) > 0.20 {
                    supported.formUnion([i - 1, i])
                }
            }
            guard !supported.isEmpty else { return }
        } else if covered * 4 < indices.count * 3 {
            // Unusual volume or diction can keep a few turns out of both
            // cores. Count them as support only if every one agrees clearly,
            // without using any of those turns to train either center.
            guard dot(centers[0], centers[1]) < 0.5 else { return }
            for i in values.indices where !groups[0].contains(i) && !groups[1].contains(i) {
                let a = dot(values[i], centers[0]), b = dot(values[i], centers[1])
                guard max(a, b) >= 0.5 && abs(a - b) > 0.15 else { return }
            }
        }
        for (n, group) in groups.enumerated() {
            let duration = group.reduce(0) { total, i in
                let row = turns[indices[i]]
                return total + (row.endMs - row.startMs)
            }
            guard duration >= 5000 else { return }
            var margin: Float = 0
            for i in group {
                let rest = unit(zip(sums[n], values[i]).map(-))
                let gap = dot(values[i], rest) - dot(values[i], centers[1 - n])
                guard gap >= (small ? 0.25 : prompted ? 0.15 : 0.08) else { return }
                margin += gap
            }
            guard margin >= Float(group.count) * 0.15 else { return }
        }
        let guest = "split-\(indices[0])"
        for i in indices.indices {
            let index = indices[i]
            if groups[0].contains(i) { continue }
            if groups[1].contains(i) {
                labels[index] = guest
                continue
            }
            let a = dot(values[i], centers[0]), b = dot(values[i], centers[1])
            if max(a, b) < 0.4 || (abs(a - b) <= 0.1 && !supported.contains(i)) { labels[index] = "" }
            else if b > a { labels[index] = guest }
        }
    }

    /// Live captions have less context than saved recordings. Require
    /// independent support and leave isolated turns without a speaker.
    package static func live(_ vectors: [Vector], rows: [[Int]] = []) -> [String?] {
        let none = [String?](repeating: nil, count: vectors.count)
        guard let first = vectors.first, !first.isEmpty, vectors.count <= 40,
              vectors.allSatisfy({ $0.count == first.count && dot($0, $0) > 0 }) else { return none }
        let turns = rows.compactMap { row -> Span? in
            guard row.count == 2, row[0] >= 0, row[1] > row[0] else { return nil }
            return Span(voice: "", startMs: row[0], endMs: row[1])
        }
        let labels = recurringVoices(vectors.map(unit), turns: turns, live: true)
        return labels?.map { $0.isEmpty ? nil : $0 } ?? none
    }

    private static func average(_ scores: [[Float]], _ a: [Int], _ b: [Int]) -> Float {
        var sum: Float = 0
        for i in a { for j in b { sum += scores[i][j] } }
        return sum / Float(a.count * b.count)
    }

    private static func repeatedGroups(_ similarity: [[Float]], threshold: Float = 0.5) -> [[Int]] {
        var groups = similarity.indices.map { [$0] }
        while true {
            var best: (Int, Int, Float)?
            for a in groups.indices {
                for b in groups.indices where b > a {
                    let score = average(similarity, groups[a], groups[b])
                    if score > (best?.2 ?? threshold) { best = (a, b, score) }
                }
            }
            guard let (a, b, _) = best else { break }
            let members = groups.remove(at: b)
            groups[a] += members
        }
        return groups.filter { $0.count >= 2 }
    }

    /// Very short recordings may have too few 10s windows to cluster.
    /// Override the final segmentation only with repeated voices.
    private static func recurringVoices(_ voices: [Vector], turns: [Span], live: Bool = false) -> [String]? {
        let similarity = voices.map { a in voices.map { dot(a, $0) } }
        let repeated = repeatedGroups(similarity)
        guard repeated.count >= (live ? 1 : 2) else { return nil }
        var labels = [String](repeating: "", count: voices.count)
        let centers = repeated.enumerated().map { index, group in
            let name = "turn-\(index)"
            for i in group { labels[i] = name }
            return unit(group.dropFirst().reduce(voices[group[0]]) { zip($0, voices[$1]).map(+) })
        }
        if repeated.count == 1 { return labels }
        for i in voices.indices where labels[i].isEmpty {
            let scores = centers.map { dot(voices[i], $0) }
            guard let best = scores.indices.max(by: { scores[$0] < scores[$1] }),
                  scores[best] >= (live ? 0.4 : 0.36) else {
                if live { continue }
                return nil
            }
            let clear = scores.indices.allSatisfy { $0 == best || scores[best] - scores[$0] > (live ? 0.1 : 0.05) }
            // Two ASR rows may split a single reply. Break a close vote only
            // when the nearest individual vector, the centroid and the
            // original segmentation agree on a neighboring turn.
            let continuation = turns.count == voices.count && scores[best] >= 0.42 &&
                scores.indices.allSatisfy { $0 == best || scores[best] > scores[$0] + 0.015 } &&
                repeated[best].contains { j in
                    abs(i - j) == 1 && turns[i].voice == turns[j].voice &&
                    (0...1000).contains(turns[max(i, j)].startMs - turns[min(i, j)].endMs) &&
                    similarity[i][j] >= 0.42 &&
                    voices.indices.allSatisfy { $0 == i || $0 == j || similarity[i][$0] <= similarity[i][j] }
                }
            if clear || continuation {
                labels[i] = "turn-\(best)"
            }
        }
        return labels
    }
}

extension TurnRefinement {
    /// One per input channel in a single recording. No audio or vectors on disk.
    /// Only learn from completed, previously numbered turns, at most once each.
    package struct Memory {
        private struct Center {
            var vector: Vector
            var weight: Float
        }

        private var centers: [Int: Center] = [:]
        private var learned = Set<Int>()
        package init() {}

        package mutating func match(
            _ ids: [String?], vectors: [Vector], rows: [[Int]], numbers: [Int?], offset: Int
        ) -> [String?] {
            guard ids.count == numbers.count, ids.count == rows.count, ids.count == vectors.count,
                  let width = vectors.first?.count, width > 0, (0...Int.max-120000).contains(offset),
                  vectors.allSatisfy({ $0.count == width && dot($0, $0).isFinite }),
                  rows.allSatisfy({ $0.count == 2 && $0[0] >= 0 && $0[1] > $0[0] && $0[1] <= 120000 })
            else { return ids }
            let normalized = vectors.map(unit)
            // Numbers can arrive out of order. Remember only the starts in
            // this channel's rolling window, which contains at most 40 turns.
            let starts = rows.map { offset + $0[0] }
            learned.formIntersection(starts)
            for i in ids.indices {
                guard let n = numbers[i], n > 0, rows[i][1] - rows[i][0] >= 1000,
                      dot(normalized[i], normalized[i]) > 0 else { continue }
                guard learned.insert(starts[i]).inserted else { continue }
                if let old = centers[n] {
                    guard old.vector.count == width else { continue }
                    let sum = zip(old.vector, normalized[i]).map { $0 * old.weight + $1 }
                    centers[n] = Center(vector: unit(sum), weight: min(12, old.weight + 1))
                } else if centers.count < 32 {
                    centers[n] = Center(vector: normalized[i], weight: 1)
                }
            }
            // In the first window every voice is still represented by its own
            // turns. Later, only suggest a match when that evidence has aged out.
            guard offset > 0, let last = rows.last, offset + last[1] > 120000 || rows.count == 40 else { return ids }
            var result = ids
            let groups = Dictionary(grouping: ids.indices.filter { ids[$0] != nil }, by: { ids[$0] })
            // A late split can still contain an old, incorrectly grouped turn.
            // Rust keeps every displayed number and checks the time matches first.
            for group in groups.values where group.filter({ numbers[$0] == nil }).count >= 2 {
                let vector = unit(group.reduce([Float](repeating: 0, count: width)) { zip($0, normalized[$1]).map(+) })
                let scores = centers.filter { $0.value.weight >= 2 && $0.value.vector.count == width }
                    .mapValues { dot(vector, $0.vector) }
                guard let best = scores.max(by: { $0.value < $1.value }), best.value > 0.46 else { continue }
                let clear = scores.allSatisfy { $0.key == best.key || best.value - $0.value > 0.10 }
                for i in group { result[i] = clear ? "return:\(best.key)" : nil }
            }
            return result
        }
    }
}
