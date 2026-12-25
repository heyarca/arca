import Foundation
import Synchronization
import Testing
@testable import ArcaVoiceKit
@testable import Diarize
@testable import Intelligence

/// Voices of a noisy room: the recognizer's names joined over the recording,
/// then the conversation read for lines the sound got wrong.
@Suite struct VoiceLinkingTests {
    private let a: [Float] = [1, 0, 0], b: [Float] = [0, 1, 0]

    private func link(_ names: [String], _ prints: [[Float]?], _ lengths: [TimeInterval]? = nil) -> [String] {
        let parts = Dictionary(uniqueKeysWithValues: Set(names).map { ($0, String($0.prefix(1))) })
        return VoiceLinking.link(names: names, parts: parts,
                                 lengths: lengths ?? names.map { _ in 6 }, prints: prints)
    }

    /// "speaker_0" of the second part is somebody else than of the first.
    @Test func namesAreJoinedBySoundNotBySpelling() {
        #expect(link(["1/s0", "1/s1", "2/s0", "2/s1"], [a, b, b, a]) == ["V1", "V2", "V2", "V1"])
    }

    /// The recognizer heard these two next to each other.
    @Test func twoNamesOfOnePartStayApart() {
        #expect(link(["1/s0", "1/s1"], [a, a]) == ["V1", "V2"])
    }

    @Test func strangersAreNotJoined() {
        #expect(link(["1/s0", "2/s0"], [a, [0.4, 0.9, 0]]) == ["V1", "V2"])
        #expect(link(["1/s0", "2/s0"], [a, nil]) == ["V1", "V2"])
    }

    /// An hour in a noisy room used to end with dozens of speakers.
    @Test func aScrapOfSpeechJoinsTheVoiceItSoundsLike() {
        #expect(link(["1/s0", "1/s1", "1/s2"], [a, b, [0.2, 0.9, 0]], [9, 9, 1.5]) == ["V1", "V2", "V2"])
        // Unlike anybody: a person who said one thing.
        #expect(link(["1/s0", "1/s1", "1/s2"], [a, b, [0, 0, 1]], [9, 9, 1.5]) == ["V1", "V2", "V3"])
    }

    @Test func aLineIsNotComparedWithItself() {
        let rows = VoiceLinking.likeness(voices: ["V1", "V1", "V2"], lengths: [4, 4, 4], prints: [a, b, b])
        #expect(rows[0]["V1"] == 0)      // the other V1 line sounds like b
        #expect(rows[1]["V2"] == 1)
        #expect(rows[2]["V2"] == nil)    // nothing else to compare with
        #expect(VoiceLinking.likeness(voices: ["V1", "V1"], lengths: [4, 0.3], prints: [a, a])[1].isEmpty)
    }

    @Test func neighbouringTurnsOfOneNameAreOneLine() {
        func turn(_ start: TimeInterval, _ end: TimeInterval) -> SpeakerTurn {
            SpeakerTurn(speakerKey: "", text: "x", start: start, end: end, channel: .microphone)
        }
        let turns = [turn(0, 2), turn(2.5, 4), turn(6, 7), turn(7, 8), turn(8, 20), turn(20, 24)]
        #expect(VoiceLinking.lines(turns, names: ["a", "a", "a", "b", "b", "b"]) == [[0, 1], [2], [3, 4], [5]])
    }

    /// Lines of four seconds, one after the other.
    private func split(_ voices: [String], _ prints: [[Float]?], _ lengths: [TimeInterval]? = nil) -> [String] {
        let spans = voices.indices.map { Double($0) * 10..<Double($0) * 10 + (lengths?[$0] ?? 4) }
        return VoiceLinking.split(voices: voices, spans: spans, prints: prints)
    }

    @Test func aVoiceThatHoldsTwoPeopleIsCut() {
        #expect(split(["S1", "S1", "S2", "S1", "S1", "S1"], [a, b, a, a, b, a]) == ["S1", "S1x1", "S2", "S1", "S1x1", "S1"])
        // Three people: the pieces are looked at again.
        let c: [Float] = [0, 0, 1]
        let three = split(Array(repeating: "S1", count: 7), [a, b, c, a, b, c, a])
        #expect(Set(three) == ["S1", "S1x1", "S1x2"])
        #expect(three[1] == three[4] && three[2] == three[5] && three[0] == three[3] && three[0] == three[6])
    }

    @Test func oneVoiceInTwoMoodsStaysOne() {
        let louder: [Float] = [0.6, 0.8, 0]
        #expect(Set(split(Array(repeating: "S1", count: 4), [a, louder, a, louder])) == ["S1"])
        // Four seconds of something else are not a person.
        #expect(Set(split(Array(repeating: "S1", count: 5), [a, a, a, a, b])) == ["S1"])
        #expect(split([], []) == [])
        #expect(split(["S1", "S1"], [nil, nil]) == ["S1", "S1"])
    }

    /// "Yes" is too short to hear: it goes with the line next to it.
    @Test func aShortLineGoesWithItsNeighbour() {
        let cut = split(Array(repeating: "S1", count: 6), [a, a, a, b, b, nil], [4, 4, 4, 4, 4, 0.3])
        #expect(cut == ["S1", "S1", "S1", "S1x1", "S1x1", "S1x1"])
    }
}

@Suite struct SpeakerReadingPassTests {
    /// Knows what every moment sounds like, and that the diarizer isn't needed.
    private struct Ears: VoiceDiarizer {
        var sounds: [[Float]?]
        var segments: [VoiceSegment] = []
        func diarize(fileURL: URL) async throws -> VoiceDiarization {
            if segments.isEmpty { Issue.record("The recognizer's names were enough") }
            return VoiceDiarization(segments: segments, prints: [:])
        }
        func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
        func voicePrints(fileURL: URL, spans: [Range<TimeInterval>],
                         started: @escaping @Sendable () -> Void) async throws -> [[Float]?] {
            spans.map { sounds[Int($0.lowerBound / 10)] }
        }
    }

    private struct Reader: SpeakerReader {
        var answer: @Sendable ([VoicedLine]) throws -> SpeakerReading
        func read(_ lines: [VoicedLine], participants: [String]) async throws -> SpeakerReading { try answer(lines) }
    }

    private let file = URL(fileURLWithPath: "/dev/null")
    private let sounds: [[Float]?] = [[1, 0], [0, 1], [0, 1], [1, 0]]

    /// One turn every ten seconds, six seconds long.
    private func turns(_ voices: [String?]) -> [SpeakerTurn] {
        voices.enumerated().map { index, voice in
            SpeakerTurn(speakerKey: "microphone:S1", text: "line \(index)", start: Double(index) * 10,
                        end: Double(index) * 10 + 6, channel: .microphone, voice: voice)
        }
    }

    private let named = ["1/speaker_0", "1/speaker_1", "2/speaker_0", "2/speaker_1"]

    @Test func theRecognizersNamesAreUsedOverTheWholeRecording() async {
        let pass = MeetingSpeakerPass(diarizer: Ears(sounds: sounds), ownerPrint: [0, 1])
        let result = await pass.run(turns(named), micFile: file, ownerName: "Min")
        #expect(result.kept.map(\.speakerKey) == ["Speaker 2", "Min", "Min", "Speaker 2"])
        #expect(result.micVoices == 2)
        #expect(result.ownerMatched)
    }

    /// It was skipped as soon as two voices were heard, so what the sound got
    /// wrong stayed wrong.
    @Test func theConversationIsReadEvenWithSeveralVoices() async {
        let reader = Reader { lines in
            #expect(lines.map(\.voice) == ["V1", "V2", "V2", "V1"])
            #expect(lines[0].likeness == ["V1": 1, "V2": 0])
            return SpeakerReading(voices: ["V1", "V2", "V1", "N1/0"], names: ["V1": "Haneul"])
        }
        let pass = MeetingSpeakerPass(diarizer: Ears(sounds: sounds), ownerPrint: nil, reader: reader)
        let result = await pass.run(turns(named), micFile: file, ownerName: "Min")
        #expect(result.kept.map(\.speakerKey) == ["Haneul", "Speaker 1", "Haneul", "Speaker 2"])
        #expect(result.readingError == nil)
    }

    /// The on-device model knows when each word was said. Two people in one
    /// turn become two lines, and the conversation is read line by line.
    @Test func aTurnSharedByTwoVoicesIsReadAsTwoLines() async {
        var turn = SpeakerTurn(speakerKey: "microphone:S1", text: "shall we go yes", start: 0, end: 19, channel: .microphone)
        turn.words = [SpokenWord(text: "shall", start: 0, end: 2), SpokenWord(text: "we", start: 2, end: 4),
                      SpokenWord(text: "go", start: 4, end: 6), SpokenWord(text: "yes", start: 12, end: 14)]
        let ears = Ears(sounds: sounds, segments: [.init(voice: "S1", start: 0, end: 7), .init(voice: "S2", start: 11, end: 15)])
        let reader = Reader { lines in
            #expect(lines.map(\.text) == ["shall we go", "yes"])
            return SpeakerReading(voices: lines.map(\.voice), names: ["S2": "Haneul"])
        }
        let result = await MeetingSpeakerPass(diarizer: ears, ownerPrint: nil, reader: reader)
            .run([turn], micFile: file, ownerName: "Min")
        #expect(result.readingError == nil)
        #expect(result.turns.count == 1)
        #expect(result.kept.map(\.text) == ["shall we go", "yes"])
        #expect(result.kept.map(\.speakerKey) == ["Speaker 1", "Haneul"])
    }

    /// The downloaded model: it says how many people it can tell apart.
    private struct Model: VoiceDiarizer {
        var voices: Int
        var worksAlongside: Bool { true }
        func diarize(fileURL: URL) async throws -> VoiceDiarization {
            VoiceDiarization(segments: (0..<voices).map { VoiceSegment(voice: "S\($0 + 1)", start: Double($0) * 10, end: Double($0) * 10 + 8) }
                             + [VoiceSegment(voice: "S1", start: 34, end: 38)], prints: [:], seats: 8)
        }
        func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
        func voicePrints(fileURL: URL, spans: [Range<TimeInterval>],
                         started: @escaping @Sendable () -> Void) async throws -> [[Float]?] {
            spans.map { Int($0.lowerBound / 10).isMultiple(of: 2) ? [1, 0] : [0, 1] }
        }
    }

    /// S1 holds two people. The owner is one of them, and still is after the
    /// reader found that a third voice is the owner too.
    @Test func theOwnerIsFoundInACutVoiceAndKeptWhenVoicesAreJoined() async {
        struct Ears: VoiceDiarizer {
            var worksAlongside: Bool { true }
            func diarize(fileURL: URL) async throws -> VoiceDiarization {
                VoiceDiarization(segments: [.init(voice: "S1", start: 0, end: 46), .init(voice: "S2", start: 50, end: 56)],
                                 prints: ["S1": [0.7, 0.7], "S2": [0.6, 0.8]], seats: 8)
            }
            func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
            func voicePrints(fileURL: URL, spans: [Range<TimeInterval>],
                             started: @escaping @Sendable () -> Void) async throws -> [[Float]?] {
                spans.map { [10, 30].contains($0.lowerBound) ? [0, 1] : [1, 0] }
            }
        }
        let reader = Reader { lines in
            #expect(lines.map(\.voice) == ["S1", "S1x1", "S1", "S1x1", "S1", "S2"])
            return SpeakerReading(voices: ["S1", "S2", "S1", "S2", "S1", "S2"], joined: ["S1x1": "S2"])
        }
        let result = await MeetingSpeakerPass(diarizer: Ears(), ownerPrint: [0, 1], reader: reader)
            .run(turns(Array(repeating: nil, count: 6)), micFile: file, ownerName: "Min")
        #expect(result.readingError == nil)
        #expect(result.micVoices == 3)
        #expect(result.ownerMatched)
        #expect(result.kept.map(\.speakerKey) == ["Speaker 2", "Min", "Speaker 2", "Min", "Speaker 2", "Min"])
    }

    /// The recognizer's names used to win over the better model. Now they are
    /// shown to the reader beside the model's voices.
    @Test func theModelFollowsPeopleAndTheRecognizerIsTheSecondOpinion() async {
        var turns = turns(["1/speaker_0", "1/speaker_1", "2/speaker_0", "2/guest"])
        turns[3].words = [SpokenWord(text: "line", start: 30, end: 31), SpokenWord(text: "3", start: 35, end: 36)]
        let reader = Reader { lines in
            #expect(lines.map(\.voice) == ["S1", "S2", "S3", "S3", "S1"])
            #expect(lines.map(\.secondLabel) == ["1/A", "1/B", "2/A", "2/guest", "2/guest"])
            return SpeakerReading(voices: lines.map(\.voice))
        }
        let result = await MeetingSpeakerPass(diarizer: Model(voices: 3), ownerPrint: nil, reader: reader)
            .run(turns, micFile: file, ownerName: "Min")
        #expect(result.readingError == nil)
        #expect(result.micVoices == 3)
        #expect(result.kept.map(\.speakerKey) == ["Speaker 1", "Speaker 2", "Speaker 3", "Speaker 3", "Speaker 1"])
    }

    /// Eight voices is all it can hold: there may be a ninth person. And one
    /// voice only is not enough to say that the recognizer heard ghosts.
    @Test(arguments: [8, 1])
    func theRecognizersNamesStandWhenTheModelCannotTell(voices: Int) async {
        let reader = Reader { lines in
            #expect(lines.map(\.voice) == ["V1", "V2", "V1", "V2"])
            #expect(lines.allSatisfy { $0.secondLabel == nil })
            return SpeakerReading(voices: lines.map(\.voice))
        }
        let result = await MeetingSpeakerPass(diarizer: Model(voices: voices), ownerPrint: nil, reader: reader)
            .run(turns(named), micFile: file, ownerName: "Min")
        #expect(result.readingError == nil)
        #expect(result.micVoices == 2)
    }

    @Test func aLongRecordingMayBeReadForLonger() {
        #expect(MeetingSpeakerPass.readingLimit(lines: 200) == 90)
        #expect(MeetingSpeakerPass.readingLimit(lines: 3_400) == 270)
    }

    @Test func withoutTheReadingTheVoicesStand() async {
        let failing = Reader { _ in throw URLError(.notConnectedToInternet) }
        let short = Reader { _ in SpeakerReading(voices: ["V1"]) }
        for reader in [failing, short] {
            let pass = MeetingSpeakerPass(diarizer: Ears(sounds: sounds), ownerPrint: nil, reader: reader)
            let result = await pass.run(turns(named), micFile: file, ownerName: "Min")
            #expect(result.kept.map(\.speakerKey) == ["Speaker 1", "Speaker 2", "Speaker 2", "Speaker 1"])
            #expect(result.readingError != nil)
        }
    }

    /// A stored transcript has no names of the recognizer any more, and a part
    /// that another engine wrote down has none either.
    @Test func withoutNamesTheDiarizerTellsTheVoicesApart() async {
        let ears = Ears(sounds: sounds, segments: [.init(voice: "S1", start: 0, end: 8), .init(voice: "S2", start: 10, end: 38)])
        let reader = Reader { lines in
            #expect(lines.map(\.voice) == ["S1", "S2", "S2", "S2"])
            #expect(lines.last?.likeness["S1"] == 1)
            return SpeakerReading(voices: ["S1", "S2", "S2", "S1"])
        }
        for voices in [[nil, nil, nil, nil], ["1/speaker_0", "1/speaker_1", nil, nil]] {
            let pass = MeetingSpeakerPass(diarizer: ears, ownerPrint: nil, reader: reader)
            let result = await pass.run(turns(voices), micFile: file, ownerName: "Min")
            #expect(result.kept.map(\.speakerKey) == ["Speaker 1", "Speaker 2", "Speaker 2", "Speaker 1"])
        }
    }

    /// A television next to somebody talking to themselves. One voice keeps
    /// the owner's channel label, as it always did.
    @Test func aSecondVoiceThatWasNobodyLeavesOne() async {
        let pass = MeetingSpeakerPass(diarizer: Ears(sounds: sounds), ownerPrint: nil,
                                      reader: Reader { SpeakerReading(voices: $0.map { _ in "V1" }) })
        let result = await pass.run(turns(named), micFile: file, ownerName: "Min")
        #expect(result.micVoices == 1)
        #expect(result.kept.allSatisfy { $0.speakerKey == "microphone:S1" })
    }

    /// `FakeEars` can't compare voices, so the names of two parts can't be joined.
    @Test func namesThatCannotBeComparedLeaveItToTheDiarizer() async {
        struct FakeEars: VoiceDiarizer {
            func diarize(fileURL: URL) async throws -> VoiceDiarization {
                VoiceDiarization(segments: [.init(voice: "S1", start: 0, end: 18), .init(voice: "S2", start: 20, end: 38)], prints: [:])
            }
            func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
        }
        let result = await MeetingSpeakerPass(diarizer: FakeEars(), ownerPrint: nil)
            .run(turns(named), micFile: file, ownerName: "Min")
        #expect(result.kept.map(\.speakerKey) == ["Speaker 1", "Speaker 1", "Speaker 2", "Speaker 2"])
    }

    @Test func theOwnerIsWhoTheVoicePrintSays() {
        func names(_ owner: String?, _ known: [String: String]) -> [String: String] {
            SpeakerLabeler.names(voicesInOrder: ["V1", "V2", "V3"], ownerVoice: owner, ownerName: "박민성", known: known)
        }
        // Called by the owner's name, and no voice print says otherwise.
        #expect(names(nil, ["V2": "민성", "V3": "하늘"]) == ["V1": "Speaker 2", "V2": "박민성", "V3": "하늘"])
        // The voice print knows better. Nobody else gets the owner's name.
        #expect(names("V1", ["V1": "하늘", "V2": "민성"]) == ["V1": "박민성", "V2": "Speaker 2", "V3": "Speaker 3"])
        // Two people with it: not for a guess to decide.
        #expect(names(nil, ["V1": "민성", "V2": "민성"]) == ["V1": "Speaker 1", "V2": "Speaker 2", "V3": "Speaker 3"])
        #expect(SpeakerLabeler.isName("alice", of: "Alice Kim"))
        #expect(!SpeakerLabeler.isName("Al", of: "Alice Kim"))
        #expect(!SpeakerLabeler.isName("민", of: "박민"))
    }
}

@Suite struct ClaudeSpeakerReaderTests {
    private func line(_ voice: String, _ start: TimeInterval, _ text: String, _ likeness: [String: Float] = [:]) -> VoicedLine {
        VoicedLine(voice: voice, start: start, end: start + 2, text: text, likeness: likeness)
    }

    private func answer(_ json: String, stop: String = "end_turn") throws -> ClaudeSpeakerReader.Answer {
        try ClaudeSpeakerReader.decode(JSONSerialization.data(withJSONObject: [
            "content": [["type": "thinking", "thinking": "…"], ["type": "text", "text": json]], "stop_reason": stop,
        ]))
    }

    @Test func aLineShowsItsLikenessBestFirst() {
        let lines = [line("V1", 0, "Can you\nsend it?", ["V1": 0.71, "V2": 0.2]), line("V2", 2.5, "Yes.")]
        let prompt = ClaudeSpeakerReader.prompt(lines, in: 0..<2, participants: [])
        #expect(prompt.contains("\n0 | 0.0 | 2.0 | V1 | V1 0.71 V2 0.20 | Can you send it?\n1 | 2.5 | 4.5 | V2 | - | Yes.\n"))
        #expect(!prompt.contains("People who may be"))
        #expect(ClaudeSpeakerReader.prompt(lines, in: 0..<2, participants: ["오세훈"])
            .contains("People who may be in the recording: 오세훈."))
    }

    @Test func theSecondLabelHasItsOwnColumnAndRule() {
        var lines = [line("S1", 0, "Can you send it?", ["S1": 0.71]), line("S2", 2.5, "Yes.")]
        let plain = ClaudeSpeakerReader.prompt(lines, in: 0..<2, participants: [])
        #expect(!plain.contains("second program"))
        lines[0].secondLabel = "1/A"
        let prompt = ClaudeSpeakerReader.prompt(lines, in: 0..<2, participants: [])
        #expect(prompt.contains("| label of a second program | text\n0 | 0.0 | 2.0 | S1 | S1 0.71 | 1/A | Can you send it?\n1 | 2.5 | 4.5 | S2 | - | - | Yes.\n\nThe likeness"))
        #expect(prompt.contains("too little to compare.\n\nA second program labelled"))
        #expect(prompt.contains("it heard nobody.\n\nHow to decide:\n"))
        #expect(plain.contains("too little to compare.\n\nHow to decide:\n"))
    }

    @Test func onlyKnownVoicesAndNewPeopleAreTaken() throws {
        let lines = [line("V1", 0, "a"), line("V2", 3, "b"), line("V1", 6, "c"), line("V2", 9, "d")]
        let first = try answer(#"{"lines":[{"n":1,"to":"V1"},{"n":0,"to":"V9"},{"n":3,"to":"V1"},{"n":-1,"to":"V1"}],"names":[]}"#)
        let second = try answer(#"{"lines":[{"n":2,"to":"N1"},{"n":3,"to":"Nobody"}],"names":[]}"#)
        let reading = ClaudeSpeakerReader.apply([first, second], of: [0..<2, 2..<4], to: lines)
        #expect(reading.voices == ["V1", "V1", "N1/1", "V2"])
    }

    @Test func aNameCountsOnlyWhereTheTalkShowsIt() throws {
        let lines = [line("V1", 0, "세훈 님, 이거 언제 돼요?"), line("V2", 3, "금요일이요."), line("V1", 6, "하늘 씨가 그러던데요."),
                     line("V1", 9, "네."), line("V1", 12, "그래요."), line("V1", 15, "음."), line("V3", 18, "저는 지아예요.")]
        func names(_ json: String) throws -> [String: String] {
            ClaudeSpeakerReader.apply([try answer(#"{"lines":[],"names":[\#(json)]}"#)], of: [0..<7], to: lines).names
        }
        #expect(try names(#"{"label":"V2","name":"오세훈","line":0}"#) == ["V2": "오세훈"])
        #expect(try names(#"{"label":"V3","name":"지아","line":6}"#) == ["V3": "지아"])
        // Only talked about; not said in that line; a placeholder; no such line.
        #expect(try names(#"{"label":"V3","name":"하늘","line":2}"#).isEmpty)
        #expect(try names(#"{"label":"V2","name":"민호","line":0}"#).isEmpty)
        #expect(try names(#"{"label":"V2","name":"Speaker 2","line":0}"#).isEmpty)
        #expect(try names(#"{"label":"V2","name":"세훈","line":70}"#).isEmpty)
    }

    @Test func labelsOfOnePersonAreJoined() throws {
        let lines = [line("S1", 0, "하늘 님, 어때요?"), line("S2", 3, "좋아요."), line("S3", 6, "저는 지아예요."), line("S4", 9, "저도요.")]
        func read(_ same: String, names: String = "") throws -> SpeakerReading {
            ClaudeSpeakerReader.apply([try answer(#"{"lines":[],"names":[\#(names)],"same":[\#(same)]}"#)], of: [0..<4], to: lines)
        }
        let one = try read(#"{"a":"S2","b":"S4","why":"x"},{"a":"S4","b":"S2","why":"x"},{"a":"S9","b":"S1","why":"x"}"#,
                           names: #"{"label":"S2","name":"하늘","line":0}"#)
        #expect(one == SpeakerReading(voices: ["S1", "S4", "S3", "S4"], names: ["S4": "하늘"], joined: ["S2": "S4"]))
        // In a chain everybody ends up at the last one.
        #expect(try read(#"{"a":"S1","b":"S2","why":"x"},{"a":"S2","b":"S4","why":"x"}"#).voices == ["S4", "S4", "S3", "S4"])
        // Two names are two people.
        let two = #"{"label":"S2","name":"하늘","line":0},{"label":"S3","name":"지아","line":2}"#
        #expect(try read(#"{"a":"S2","b":"S3","why":"x"}"#, names: two).voices == ["S1", "S2", "S3", "S4"])
    }

    /// Half an answer moves lines without the ones that belong with them.
    @Test func anAnswerThatWasCutOffIsNotUsed() {
        #expect(throws: (any Error).self) { try answer(#"{"lines":[],"names":[]}"#, stop: "max_tokens") }
    }

    @Test func longRecordingsAreCutAtAPause() {
        var lines = (0..<600).map { line("V1", Double($0) * 2, "x") }
        for index in 230..<600 { lines[index].start += 30; lines[index].end += 30 }
        let windows = ClaudeSpeakerReader.windows(lines)
        #expect(windows.first == 0..<230)
        #expect(windows.flatMap { Array($0) } == Array(0..<600))
        #expect(windows.allSatisfy { $0.count <= ClaudeSpeakerReader.windowLines })
        #expect(ClaudeSpeakerReader.windows([]).isEmpty)
    }

    /// Answers like a server on which only the last model may be used.
    private final class OneModelOnly: URLProtocol {
        nonisolated(unsafe) static var asked: [[String: Any]] = []
        override class func canInit(with request: URLRequest) -> Bool { true }
        override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
        override func stopLoading() {}
        override func startLoading() {
            var data = Data()
            if let stream = request.httpBodyStream {
                stream.open()
                var buffer = [UInt8](repeating: 0, count: 65_536)
                while case let count = stream.read(&buffer, maxLength: buffer.count), count > 0 { data.append(contentsOf: buffer[..<count]) }
                stream.close()
            } else {
                data = request.httpBody ?? Data()
            }
            let body = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
            Self.asked.append(body)
            let allowed = body["model"] as? String == "claude-sonnet-5-5"
            let reply = allowed
                ? #"{"content":[{"type":"text","text":"{\"lines\":[{\"n\":1,\"to\":\"V1\"}],\"names\":[]}"}],"stop_reason":"end_turn"}"#
                : #"{"error":{"type":"not_found_error","message":"model"}}"#
            client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: allowed ? 200 : 404,
                                                                  httpVersion: nil, headerFields: nil)!,
                                cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: Data(reply.utf8))
            client?.urlProtocolDidFinishLoading(self)
        }
    }

    /// Its first answer stops where it no longer fitted the schema.
    private final class BreaksOffOnce: URLProtocol {
        static let asked = Mutex(0)
        override class func canInit(with request: URLRequest) -> Bool { true }
        override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
        override func stopLoading() {}
        override func startLoading() {
            let isFirst = Self.asked.withLock { $0 += 1; return $0 == 1 }
            let reply = isFirst
                ? #"{"content":[{"type":"text","text":"{\"lines\":[{\""}],"stop_reason":"schema_enforcement_failed"}"#
                : #"{"content":[{"type":"text","text":"{\"lines\":[{\"n\":1,\"to\":\"V1\"}],\"names\":[]}"}],"stop_reason":"end_turn"}"#
            client?.urlProtocol(self, didReceive: HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil, headerFields: nil)!,
                                cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: Data(reply.utf8))
            client?.urlProtocolDidFinishLoading(self)
        }
    }

    @Test func anAnswerThatBreaksOffIsAskedForAgain() async throws {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [BreaksOffOnce.self]
        let reader = ClaudeSpeakerReader(apiKey: "test", endpoint: try #require(URL(string: "https://example.invalid/messages")),
                                         urlSession: URLSession(configuration: configuration))
        let reading = try await reader.read([line("V1", 0, "a"), line("V2", 3, "b")], participants: [])
        #expect(reading.voices == ["V1", "V1"])
        #expect(BreaksOffOnce.asked.withLock { $0 } == 2)
    }

    @Test func withoutAccessToTheFirstModelTheSecondReads() async throws {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [OneModelOnly.self]
        let reader = ClaudeSpeakerReader(apiKey: "test", endpoint: try #require(URL(string: "https://example.invalid/messages")),
                                         urlSession: URLSession(configuration: configuration))
        let reading = try await reader.read([line("V1", 0, "a"), line("V2", 3, "b")], participants: [])
        #expect(reading.voices == ["V1", "V1"])
        #expect(OneModelOnly.asked.map { $0["model"] as? String } == ["claude-sonnet-5-6", "claude-sonnet-5-5"])
        // The newest models refuse a forced tool call, and ARCA Cloud a longer answer.
        #expect(OneModelOnly.asked.allSatisfy { $0["tool_choice"] == nil && ($0["max_tokens"] as? Int ?? 0) <= 8_192 })
    }
}
