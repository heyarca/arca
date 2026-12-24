import Testing
import SpeakerTurns

@Test func correctsAReplyUsingOtherUtterancesAndKeepsAmbiguousOnes() {
    let a: [Float] = [1, 0, 0]
    let b: [Float] = [0, 1, 0]
    let labels = ["a", "a", "b", "b", "a", "a", "c"]
    let result = TurnRefinement.classify(labels, vectors: [a, a, b, b, b, [1, 1, 0], b], short: false)
    #expect(result == ["a", "a", "b", "b", "b", "a", "c"])
}

@Test func shortMeetingsNeedRepeatedEvidenceToCreateNewVoices() {
    let a: [Float] = [1, 0, 0]
    let b: [Float] = [0, 1, 0]
    let c: [Float] = [0, 0, 1]
    let labels = [String](repeating: "merged", count: 6)
    let result = TurnRefinement.classify(labels, vectors: [a, b, c, a, c, b], short: true)
    #expect(Set(result).count == 3)
    #expect(result[0] == result[3] && result[1] == result[5] && result[2] == result[4])
    #expect(TurnRefinement.classify(labels, vectors: [a, b, a, a, a, a], short: true) == labels)
    #expect(TurnRefinement.classify(labels, vectors: [a, b, a, b, a, c], short: true) == labels)
}

@Test func silenceAndOverlappingTranscriptRowsAreNeverInventedAsTurns() {
    let spans = [Span(voice: "a", startMs: 0, endMs: 1800),
                 Span(voice: "b", startMs: 1200, endMs: 3000)]
    let rows = [[0, 1000], [1000, 2000], [2000, 3000], [3000, 4000], [-500, 500], [3900, 4300]]
    let selected = TurnRefinement.candidates(rows, spans: spans, durationMs: 4000)
    #expect(selected.map(\.voice) == ["a", "b"])
    #expect(selected.map(\.startMs) == [0, 2000])
}

@Test func multipleMatchingOutliersCanRecoverAMissedVoice() {
    let a: [Float] = [1, 0, 0, 0]
    let b: [Float] = [0, 1, 0, 0]
    let c: [Float] = [0, 0, 1, 0]
    let lone: [Float] = [0, 0, 0, 1]
    let labels = ["a", "a", "a", "a", "a", "b", "b", "b", "b"]
    let result = TurnRefinement.classify(labels, vectors: [a, a, a, c, c, b, b, b, lone], short: false)
    #expect(result[0...2] == labels[0...2])
    #expect(result[3] == result[4])
    #expect(!["a", "b", ""].contains(result[3]))
    #expect(result[8].isEmpty)
}

@Test func independentEvidenceCanPreserveAWeakButUncontestedTurn() {
    let a: [Float] = [1, 0, 0, 0]
    let b: [Float] = [0, 1, 0, 0]
    let noisy: [Float] = [0.32, 0.02, 0.94, 0]
    let labels = ["a", "a", "a", "a", "b", "b"]
    let result = TurnRefinement.classify(labels, vectors: [a, a, a, noisy, b, b], short: false)
    #expect(result == labels)
    let ambiguous: [Float] = [0.32, 0.31, 0.89, 0]
    let second = TurnRefinement.classify(labels, vectors: [a, a, a, ambiguous, b, b], short: false)
    #expect(second[3].isEmpty)
}

@Test func weakOutliersDoNotInheritEachOthersDominantLabel() {
    let a: [Float] = [1, 0, 0]
    let b: [Float] = [0, 1, 0]
    let c: [Float] = [0.31, 0, 0.95]
    let labels = ["a", "a", "a", "a", "b", "b", "b", "b"]
    let result = TurnRefinement.classify(labels, vectors: [a, a, a, c, b, b, b, c], short: false)
    #expect(result[3] == result[7])
    #expect(!["a", "b", ""].contains(result[3]))
}

@Test func closeShortScoresNeedAnIndependentNearbyVoiceMatch() {
    let a: [Float] = [1, 0, 0]
    let b: [Float] = [0, 1, 0]
    let bridge: [Float] = [0.46, 0.43, 0.78]
    let vectors = [a, a, bridge, b, b]
    func label(_ group: String, pause: Int) -> [String] {
        let turns = ["A", "A", group, "B", "B"].enumerated().map { i, voice in
            let start = i * 1200 + (i < 2 ? 0 : pause)
            return Span(voice: voice, startMs: start, endMs: start + 1000)
        }
        return TurnRefinement.classify(turns.map(\.voice), vectors: vectors, short: true, turns: turns)
    }
    let close = label("A", pause: 150)
    #expect(!close[2].isEmpty && close[2] == close[1])
    #expect(label("B", pause: 150)[2].isEmpty)
    #expect(label("A", pause: 5000)[2].isEmpty)
}

@Test func secondClusteringNeedsBothAnImbalanceAndRepeatedSupport() {
    func turns(_ labels: [String]) -> [Span] {
        labels.enumerated().map { i, name in Span(voice: name, startMs: i * 4000, endMs: i * 4000 + 3000) }
    }
    let dominant = Array(repeating: "host", count: 20)
    let talk = turns(dominant + ["g", "g", "g", "g", "g", "g"])
    let better = turns(dominant + ["a", "b", "a", "b", "a", "b"])
    let splitOff = turns(dominant + ["a", "a", "a", "a", "b", "a"])
    let balanced = turns(dominant + Array(repeating: "g", count: 20))
    #expect(TurnRefinement.needsSecondLook(talk))
    #expect(!TurnRefinement.needsSecondLook(balanced))
    #expect(!TurnRefinement.needsSecondLook(turns(dominant)))
    #expect(!TurnRefinement.needsSecondLook(turns(["host", "host", "host", "g"])))
    #expect(TurnRefinement.moreSupportedVoices(in: better, than: talk))
    #expect(!TurnRefinement.moreSupportedVoices(in: splitOff, than: talk))
    #expect(!TurnRefinement.moreSupportedVoices(in: talk, than: better))
}

@Test func liveLabelsCanLeaveASingleGuestUnknownWithoutMergingThem() {
    let host: [Float] = [1, 0, 0]
    let guest: [Float] = [0, 1, 0]
    let uncertain: [Float] = [0.4, 0.39, 0.83]
    let first = TurnRefinement.live([host,guest,host])
    #expect(first[0] != nil && first[0] == first[2])
    #expect(first[1] == nil)
    let next = TurnRefinement.live([host,guest,host,guest,uncertain])
    #expect(next[0] != next[1] && next[1] != nil && next[1] == next[3])
    #expect(next[4] == nil)
    #expect(TurnRefinement.live([[0,0,0],host]) == [nil,nil])
}

@Test func liveContinuationsNeedSupportFromTheClosestVoiceAndTiming() {
    let a: [Float] = [1, 0, 0]
    let b: [Float] = [0, 1, 0]
    let third: [Float] = [0.46, 0.43, 0.78]
    let vectors = [a, a, third, b, b]
    let times = [[0,1200],[1400,2500],[3000,4200],[6300,8000],[8900,9900]]
    let guessed = TurnRefinement.live(vectors, rows: times)
    #expect(guessed[1] == guessed[2] && guessed[2] != nil)
    #expect(TurnRefinement.live(vectors)[2] == nil)
    #expect(TurnRefinement.live([a, a, [0.43, 0.43, 0.79], b, b], rows: times)[2] == nil)
}

@Test func isolatedBlipsNeedConfirmationAndLongSingleVoicesNeedRepeatedGuests() {
    func turns(_ names: [String]) -> [Span] {
        names.enumerated().map { index, name in
            Span(voice: name, startMs: index * 3000, endMs: index * 3000 + 2500)
        }
    }
    let mono = Array(repeating: "a", count: 24)
    #expect(TurnRefinement.alternative(for: turns(mono)) == .singleVoice)
    #expect(TurnRefinement.alternative(for: turns(["a","a","a","a"])) == nil)
    #expect(TurnRefinement.alternative(for: turns(mono + ["b"])) == .conservative)
    #expect(!TurnRefinement.moreSupportedVoices(in: turns(mono + ["b"]), than: turns(mono)))
    #expect(TurnRefinement.moreSupportedVoices(in: turns(mono + ["b","b","b"]), than: turns(mono)))
}

@Test func tiedTimeNeedsRepeatedIndependentVoiceEvidence() {
    let spans = [Span(voice: "a", startMs: 0, endMs: 2990), Span(voice: "b", startMs: 2000, endMs: 5000)]
    let rows = [[0,1000],[1000,2000],[2000,3000],[3000,4000],[4000,5000]]
    let a: [Float] = [1,0,0]
    let b: [Float] = [0,1,0]
    var ties = [TurnRefinement.Tie]()
    let clear = TurnRefinement.candidates(rows, spans: spans, durationMs: 5000, ties: &ties)
    #expect(clear.count == 4)
    #expect(ties.count == 1)
    let votes = clear.map(\.voice)
    func recovered(_ v: [Float]) -> [String] {
        TurnRefinement.resolve(ties, vectors: [v], labels: votes, references: [a,a,b,b]).map(\.voice)
    }
    #expect(recovered(a) == ["a"])
    #expect(recovered(b) == ["b"])
    #expect(recovered([1,1,0]).isEmpty)
    #expect(recovered([0,0,1]).isEmpty)
    #expect(recovered([.nan,0,1]).isEmpty)
    #expect(TurnRefinement.resolve(ties, vectors: [a], labels: ["a","b","b"], references: [a,b,b]).isEmpty)
    #expect(TurnRefinement.resolve(ties, vectors: [a], labels: ["x","x","b","b"], references: [a,a,b,b]).isEmpty)
}

@Test func aTinyOrInvalidOverlapIsNeverAFillCandidate() {
    let spans = [Span(voice: "a", startMs: 0, endMs: 100), Span(voice: "b", startMs: 80, endMs: 190)]
    var ties = [TurnRefinement.Tie]()
    let clear = TurnRefinement.candidates([[0,1500],[40,90],[1500,2000]], spans: spans, durationMs: 2000, ties: &ties)
    #expect(clear.isEmpty && ties.isEmpty)
}

@Test func everyTimeContenderNeedsAnIndependentCenter() {
    let spans = [Span(voice: "a", startMs: 0, endMs: 1000),
                 Span(voice: "b", startMs: 0, endMs: 1000)]
    var ties = [TurnRefinement.Tie]()
    _ = TurnRefinement.candidates([[0, 1000]], spans: spans, durationMs: 1000, ties: &ties)
    let a: [Float] = [1, 0]
    let other: [Float] = [0, 1]
    let result = TurnRefinement.resolve(ties, vectors: [a], labels: ["a","a","c","c"], references: [a,a,other,other])
    #expect(result.isEmpty)
}

@Test func aDelayedLabelCanTeachOneOlderTurnButRepeatedWindowsCannot() {
    let voice: [Float] = [1, 0]
    let rows = [[0, 1800], [2100, 4300]]
    let ids: [String?] = ["same", "same"]
    var memory = TurnRefinement.Memory()
    func update(_ labels: [Int?], _ base: Int) -> [String?] {
        memory.match(ids, vectors: [voice, voice], rows: rows, numbers: labels, offset: base)
    }
    for _ in 0...3 { _ = update([nil, 7], 0) }
    #expect(update([nil, nil], 125000) == ids)
    memory = .init()
    _ = update([nil, 7], 0)
    _ = update([7, 7], 0)
    #expect(update([nil, nil], 125000) == ["return:7", "return:7"])
}

@Test func slightTimestampOverlapPreservesOnlyTheUncontestedPartOfTheNextTurn() {
    let spans = [Span(voice: "a", startMs: 0, endMs: 1500),
                 Span(voice: "b", startMs: 1500, endMs: 3700)]
    let rows = [[0, 1500], [1370, 2900], [1500, 2900], [3100, 3701]]
    let turns = TurnRefinement.candidates(rows, spans: spans, durationMs: 3700)
    #expect(turns.map(\.voice) == ["a", "b", "b"])
    #expect(turns.map(\.startMs) == [0, 1500, 3100])
    #expect(turns.map(\.endMs) == [1500, 2900, 3700])
}

@Test func returningVoicesNeedIndependentExamplesAndAMargin() {
    let a: [Float] = [1, 0, 0]
    let b: [Float] = [0, 1, 0]
    let rows = [[0, 1500], [2000, 3500], [5000, 7000], [8100, 9600]]
    let ids = ["a", "a", "b", "b"].map(Optional.some)
    var memory = TurnRefinement.Memory()
    func match(_ vectors: [[Float]], _ known: [Int?], _ offset: Int) -> [String?] {
        memory.match(ids, vectors: vectors, rows: rows, numbers: known, offset: offset)
    }
    #expect(match([a,a,b,b], [1,1,2,2], 0) == ids)
    #expect(match([b,b,a,a], [nil,nil,nil,nil], 155000) == ["return:2","return:2","return:1","return:1"])
    let uncertain: [Float] = [1,1,0]
    #expect(match([uncertain,uncertain,b,b], [nil,nil,2,2], 160000).prefix(2) == [nil,nil])
    let newcomer: [Float] = [0,0,1]
    #expect(match([newcomer,newcomer,b,b], [nil,nil,2,2], 170000) == ids)
    memory = .init()
    for _ in 0..<3 { _ = match([a,a,b,b], [1,nil,2,nil], 0) }
    #expect(match([a,a,b,b], [nil,nil,nil,nil], 200000) == ids)
    #expect(match([a,a,b,b], [], 200000) == ids)
}

@Test func differentChannelsAndRecordingInstancesHaveNoSharedHistory() {
    let a: [Float] = [1,0]
    var mic = TurnRefinement.Memory()
    var other = TurnRefinement.Memory()
    let sample = [a,a]
    let rows = [[0,1400],[1600,3400]]
    let ids: [String?] = ["a","a"]
    _ = mic.match(ids, vectors: sample, rows: rows, numbers: [3,3], offset: 0)
    #expect(other.match(ids, vectors: sample, rows: rows, numbers: [nil,nil], offset: 190000) == ids)
    #expect(mic.match(ids, vectors: sample, rows: rows, numbers: [nil,nil], offset: 190000) == ["return:3","return:3"])
    #expect(mic.match(ids, vectors: sample, rows: rows, numbers: [nil,nil], offset: 0) == ids)
}

@Test func aReturningGroupCanIncludeAnOlderSplitTurn() {
    let a: [Float] = [1, 0]
    let b: [Float] = [0, 1]
    var memory = TurnRefinement.Memory()
    let rows = [[0,1600],[1900,3900],[4200,6300]]
    let ids: [String?] = ["a","a","a"]
    _ = memory.match(ids, vectors: [a,a,a], rows: rows, numbers: [1,1,1], offset: 0)
    let inconsistent = memory.match(ids, vectors: [b,a,a], rows: rows, numbers: [2,nil,nil], offset: 126000)
    #expect(inconsistent == ["return:1","return:1","return:1"])
    // A single new turn cannot override a time match.
    #expect(memory.match(ids, vectors: [a,a,a], rows: rows, numbers: [2,2,nil], offset: 130000) == ids)
}

@Test func twoSimilarSpeakersNeedRepeatedIndependentEvidenceToSplit() {
    let a: [Float] = [1, 0, 0]
    let b: [Float] = [0.53, 0.85, 0]
    let c: [Float] = [0, 0, 1]
    let ids = ["x", "y", "x", "x", "x", "y", "x", "x"]
    let voices = [a, c, b, a, b, c, a, b]
    func separate(_ vectors: [[Float]], _ duration: Int) -> [String] {
        let turns = ids.indices.map { i in
            Span(voice: ids[i], startMs: i * 3000, endMs: i * 3000 + duration)
        }
        return TurnRefinement.classify(ids, vectors: vectors, short: false, turns: turns)
    }
    let result = separate(voices, 2300)
    #expect(result[0] == result[3] && result[3] == result[6])
    #expect(result[2] == result[4] && result[4] == result[7])
    #expect(result[2] != result[0] && !result[2].isEmpty && !result[0].isEmpty)
    #expect(result[1] == "y" && result[5] == "y")
    #expect(separate(voices, 900) == ids)
    #expect(separate([a, c, a, a, a, c, a, b], 2600) == ids)
    let near: [Float] = [0.8, 0.6, 0]
    #expect(separate([a, c, near, a, near, c, a, near], 2300) == ids)
}

@Test func quietGuestIsNotAbsorbedByTheHostWhenLessTypicalTurnsStillAgree() {
    let host: [Float] = [1, 0, 0, 0]
    let other: [Float] = [0.38, 0.92, 0, 0]
    let softer: [Float] = [0.58, 0, 0.815, 0]
    let quieter: [Float] = [0.58, 0, 0, 0.815]
    let unclear: [Float] = [0.52, 0.39, 0, 0.76]
    let ids = Array(repeating: "merged", count: 7)
    let turns = ids.indices.map { i in
        Span(voice: ids[i], startMs: i * 4000, endMs: i * 4000 + 3300)
    }
    func labels(_ last: [Float]) -> [String] {
        TurnRefinement.classify(ids, vectors: [host, host, softer, other, other, host, last],
                                short: false, turns: turns)
    }
    let result = labels(quieter)
    #expect(result[0] == result[2] && result[2] == result[6])
    #expect(result[3] == result[4] && result[3] != result[0] && !result[3].isEmpty)
    #expect(labels(unclear) == ids)
}

@Test func anAddressedReplyOnlyBreaksATieBetweenTwoRecurringVoices() {
    let a: [Float] = [1,0,0,0]
    let b: [Float] = [0.62,0.785,0,0]
    let ambiguous: [Float] = [0.56,0.27,0.78,0]
    let ids = [String](repeating: "shared", count: 7)
    let rows = ids.indices.map { i in
        Span(voice: ids[i], startMs: i * 3800, endMs: i * 3800 + 3400)
    }
    func classify(_ v: [[Float]], _ changes: [[Int]]) -> [String] {
        TurnRefinement.classify(ids, vectors: v, short: false, turns: rows, changes: changes)
    }
    let voices = [a,b,a,b,a,b,ambiguous]
    #expect(classify(voices, []) == ids)
    #expect(classify(voices, [[0,7600]]) == ids)
    #expect(classify(voices, [[-20,3800], [0,3801], [3800], []]) == ids)
    #expect(classify([a,b,a,a,a,a,a], [[0,3800]]) == ids)
    #expect(classify([a,a,a,a,a,a,a], [[0,3800]]) == ids)
    let result = classify(voices, [[0,3800]])
    #expect(!result[0].isEmpty && !result[1].isEmpty && result[0] != result[1])
    #expect(result[0] == result[2] && result[2] == result[4])
    #expect(result[1] == result[3] && result[3] == result[5])
    #expect(result[6].isEmpty)
}

@Test func aSmallGroupRequiresTwoLongDistinctPairsAndNoStrandedTurns() {
    let first: [Float] = [1, 0, 0, 0]
    let second: [Float] = [0.30, 0.954, 0, 0]
    let other: [Float] = [0, 0, 1, 0]
    let vague: [Float] = [0.46, 0.43, 0, 0.78]
    let near: [Float] = [0.55, 0.835, 0, 0]
    func split(_ clips: [[Float]], duration: Int = 3000) -> [String] {
        let turns = clips.indices.map { Span(voice: "x", startMs: 4000 * $0, endMs: 4000 * $0 + duration) }
        return TurnRefinement.classify(turns.map(\.voice), vectors: clips, short: false, turns: turns)
    }
    let clips = [first,second,second,first,first]
    let result = split(clips)
    #expect(result[0] == result[3] && result[0] == result[4])
    #expect(result[1] == result[2] && result[0] != result[1])
    #expect(Set(split(Array(clips.dropLast()))).count == 2)
    #expect(!result.contains(""))
    #expect(Set(split(clips, duration: 1400)) == ["x"])
    #expect(Set(split([first,near,near,first,first])) == ["x"])
    #expect(Set(split([first,second,second,first,vague])) == ["x"])
    #expect(Set(split([first,other,first,first]).filter { !$0.isEmpty }) == ["x"])
}

@Test func oneApparentVoiceNeedsSustainedRepliesToJustifyASplit() {
    let a: [Float] = [1, 0, 0]
    let b: [Float] = [0, 1, 0]
    let voices = [a,a,b,a,b,a,a,a]
    let ids = [String](repeating: "one", count: voices.count)
    func separate(_ durations: [Int]) -> [String] {
        let turns = ids.indices.map { Span(voice: "one", startMs: $0 * 8000, endMs: $0 * 8000 + durations[$0]) }
        return TurnRefinement.classify(ids, vectors: voices, short: false, turns: turns)
    }
    #expect(separate([3300,3400,600,2200,900,4000,2000,1400]) == ids)
    let result = separate(Array(repeating: 3000, count: voices.count))
    #expect(result[2] == result[4] && result[0] != result[2] && !result[2].isEmpty)
    #expect(result[0] == result[3] && result[0] == result[7])
}

@Test func separateRegistersNeedTwoCompleteAndRecurringVoices() {
    let a: [Float] = [1, 0, 0, 0, 0]
    let lowA: [Float] = [0.55, 0.835, 0, 0, 0]
    let b: [Float] = [0, 0, 1, 0, 0]
    let lowB: [Float] = [0, 0, 0.55, 0.835, 0]
    let unfamiliar: [Float] = [0, 0, 0, 0, 1]
    func separate(_ vectors: [[Float]], duration: Int = 2200) -> [String] {
        let rows = vectors.indices.map { Span(voice: "x", startMs: $0 * 3000, endMs: $0 * 3000 + duration) }
        return TurnRefinement.classify(rows.map(\.voice), vectors: vectors, short: false, turns: rows)
    }
    let clips = [a, b, lowA, lowB, a, b, lowA, lowB]
    let labels = separate(clips)
    #expect(Set(labels).count == 2 && !labels.contains(""))
    #expect(labels.indices.allSatisfy { labels[$0] == labels[$0 % 2] })
    #expect(Set(separate(clips + [unfamiliar])) == ["x"])
    #expect(Set(separate(clips, duration: 900)) == ["x"])
    #expect(Set(separate([a, b, lowA, lowB, a, b, lowA, lowB, unfamiliar, unfamiliar])) == ["x"])
}

@Test func aSecondPassMustNotPromoteAClusterOfMismatchedReplies() {
    let a: [Float] = [1, 0, 0]
    let b: [Float] = [0, 1, 0]
    let c: [Float] = [0, 0, 1]
    let initial = ["host", "host", "host", "guest", "guest", "guest", "guest", "guest", "guest"]
    let proposed = ["m", "m", "m", "p", "q", "p", "q", "p", "q"]
    func accept(_ clips: [[Float]]) -> Bool {
        TurnRefinement.consistentSplit(proposed, vectors: clips)
    }
    #expect(accept([a, a, a, b, c, b, c, b, c]))
    #expect(!accept([a, a, a, b, c, b, a, b, b]))
    #expect(!accept([a, a, a, b, b, b, b, b, b]))
    #expect(!accept([a, a, a, b, c, b, c, b]))
    #expect(!accept([a, a, a, b, [], b, c, b, c]))
    #expect(!accept([a, a, a, b, c, b, c, b, [0, 0, 0]]))
    #expect(!TurnRefinement.consistentSplit(initial, vectors: []))
}
