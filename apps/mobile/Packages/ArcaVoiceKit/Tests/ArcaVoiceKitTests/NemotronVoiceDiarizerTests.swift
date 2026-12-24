import Foundation
import Testing
import ArcaVoiceCore
@testable import ArcaVoiceKit
@testable import Diarize

@Suite struct NemotronVoiceDiarizerTests {
    @Test func frameActivityBecomesStretchesOfSpeech() {
        var activity = VoiceActivity(voices: 3)
        // The third slot starts first; the second is a 50 ms noise. The parts
        // arrive cut in the middle of a stretch.
        func frames(_ count: Int, _ values: [Float]) -> [Float] { (0..<count).flatMap { _ in values } }
        activity.add(frames(100, [0.1, 0.2, 0.9]))
        activity.add(frames(50, [0.8, 0.5, 0.9]) + frames(5, [0.8, 0.9, 0.1]))
        activity.add(frames(95, [0.8, 0, 0.1]))
        #expect(activity.finish(leastSeconds: 1) == [
            VoiceSegment(voice: "S1", start: 0, end: 1.5),
            VoiceSegment(voice: "S2", start: 1, end: 2.5),
        ])
    }

    @Test func printsUseOnlySpeechWithoutOverlap() {
        let spans = NemotronVoiceDiarizer.solo([
            VoiceSegment(voice: "S1", start: 0, end: 4), VoiceSegment(voice: "S2", start: 3, end: 10),
            VoiceSegment(voice: "S1", start: 20, end: 60), VoiceSegment(voice: "S3", start: 3.5, end: 3.9),
        ])
        #expect(spans["S1"] == [20..<50], "half a minute is enough")
        #expect(spans["S2"] == [4..<10])
        #expect(spans["S3"] == nil)
    }
}

@Suite struct SpokenWordTests {
    private let heard = [SpokenWord(text: "send", start: 1, end: 1.4), SpokenWord(text: "it", start: 1.5, end: 1.6),
                         SpokenWord(text: "monday", start: 3, end: 3.5)]

    @Test func aCorrectedWordTakesTheTimeBetweenItsNeighbours() {
        let words = SpokenWord.fit(heard, to: "send — Rowan monday", within: 0...4)
        #expect(words.map(\.text) == ["send", "—", "Rowan", "monday"])
        #expect(words.map(\.start) == [1, 1.4, 2.2, 3])
        #expect(words[2].end == 3)
        #expect(SpokenWord.fit([], to: "send it", within: 0...4).isEmpty)
    }

    @Test func timedSentencesStartWhenTheirFirstWordDoes() {
        let segment = Transcript.Segment(text: "Send it.  Monday", start: 0, end: 4, words: [
            SpokenWord(text: "Send", start: 1, end: 1.4), SpokenWord(text: "it.", start: 1.5, end: 1.6),
            SpokenWord(text: "Monday", start: 3, end: 3.5)])
        let transcript = Transcript(channel: .microphone, segments: [segment])
        let turns = ProcessingPipeline.turns(from: transcript, channel: .microphone, grouped: false)
        #expect(turns.map(\.text) == ["Send it.", "Monday"])
        #expect(turns.map(\.start) == [1, 3])
        #expect(turns.map(\.words.count) == [2, 1])
        let whole = ProcessingPipeline.turns(from: transcript, channel: .microphone)
        #expect(whole.count == 1 && whole[0].words.isEmpty)
        let joined = ProcessingPipeline.grouped([turns[0], turns[1]])
        #expect(joined.count == 1 && joined[0].words.isEmpty)
    }
}
