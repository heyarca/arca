import Testing
import Foundation
@testable import Diarize
@testable import ArcaVoiceKit
@testable import Intelligence

private func turn(_ text: String, _ start: TimeInterval, _ end: TimeInterval,
                  _ channel: CaptureChannel) -> SpeakerTurn {
    SpeakerTurn(speakerKey: "\(channel.rawValue):S1", text: text, start: start, end: end, channel: channel)
}

@Suite struct ChannelDedupTests {
    @Test func sameSentenceOnBothChannelsIsKeptOnce() {
        let turns = [
            turn("다음 주 일정 다시 잡아볼까요?", 5.0, 7.5, .microphone),
            turn("다음 주 일정 다시 잡아 볼까요", 5.1, 7.6, .systemAudio),
        ]
        let kept = ChannelDedup.removingCopies(from: turns)
        #expect(kept.count == 1)
    }

    @Test func differentWordsOverlappingInTimeAreBothKept() {
        let turns = [
            turn("예산은 이번 분기 안에 확정해야 해요", 10, 13, .microphone),
            turn("Can you hear me? I think I was muted", 10.5, 12.5, .systemAudio),
        ]
        #expect(ChannelDedup.removingCopies(from: turns).count == 2)
    }

    /// Two people saying the same short reply one after the other is a real
    /// exchange, not a copy.
    @Test func sameWordsAtDifferentTimesAreBothKept() {
        let turns = [
            turn("네 알겠습니다", 20, 21, .systemAudio),
            turn("네 알겠습니다", 24, 25, .microphone),
        ]
        #expect(ChannelDedup.removingCopies(from: turns).count == 2)
    }

    /// A room copy (system audio repeating most of the mic) keeps the mic
    /// line, which is where the room's voices are split apart.
    @Test func roomCopyKeepsTheMicrophone() {
        let turns = [
            turn("첫 번째 안건부터 볼게요", 0, 2, .microphone),
            turn("첫 번째 안건부터 볼게요", 0.1, 2.1, .systemAudio),
            turn("좋아요 시작하죠", 3, 4, .microphone),
            turn("좋아요 시작하죠", 3.1, 4.1, .systemAudio),
        ]
        let kept = ChannelDedup.removingCopies(from: turns)
        #expect(kept.map(\.channel) == [.microphone, .microphone])
    }

    /// On a call the system channel is the far end and mostly unique; the
    /// rare mic copy is its echo and is the one dropped.
    @Test func callEchoKeepsTheSystemLine() {
        var turns = (0..<6).map { turn("원격 참석자 발언 \($0)번 내용입니다", Double($0 * 10), Double($0 * 10 + 3), .systemAudio) }
        turns.append(turn("원격 참석자 발언 0번 내용입니다", 0.2, 3.1, .microphone))
        turns.append(turn("제 생각은 조금 달라요", 15, 17, .microphone))
        let kept = ChannelDedup.removingCopies(from: turns)
        #expect(kept.count == 7)
        #expect(!kept.contains { $0.channel == .microphone && $0.text.hasPrefix("원격") })
    }

    @Test func similarityIgnoresSpacingAndPunctuation() {
        #expect(ChannelDedup.similarity("검토할게요.", "검토 할게요") == 1)
        #expect(ChannelDedup.similarity("검토할게요", "회의 끝났어요") < 0.85)
    }

    @Test func liveCopyIsDetectedAgainstTheOtherChannelOnly() {
        let recent: [(text: String, channel: CaptureChannel, start: TimeInterval, end: TimeInterval)] = [
            ("오늘 회의 시작할게요", .systemAudio, 0, 2),
        ]
        #expect(ChannelDedup.isLiveCopy(text: "오늘 회의 시작할게요", channel: .microphone,
                                        start: 0.1, end: 2.1, recent: recent))
        #expect(!ChannelDedup.isLiveCopy(text: "오늘 회의 시작할게요", channel: .systemAudio,
                                         start: 0.1, end: 2.1, recent: recent))
        #expect(!ChannelDedup.isLiveCopy(text: "전혀 다른 말", channel: .microphone,
                                         start: 0.1, end: 2.1, recent: recent))
    }
}

@Suite struct SpeakerLabelerTests {
    private let segments = [
        VoiceSegment(voice: "S1", start: 0, end: 4),
        VoiceSegment(voice: "S2", start: 4, end: 9),
        VoiceSegment(voice: "S3", start: 9, end: 12),
    ]

    @Test func voiceIsTheOneCoveringMostOfTheLine() {
        #expect(SpeakerLabeler.voice(for: 3, 8, in: segments) == "S2")
        #expect(SpeakerLabeler.voice(for: 0.5, 2, in: segments) == "S1")
        #expect(SpeakerLabeler.voice(for: 20, 22, in: segments) == nil)
    }

    @Test func ownerGetsOwnerNameAndOthersAreNumberedFromTwo() {
        let names = SpeakerLabeler.names(voicesInOrder: ["S1", "S2", "S3", "S1"], ownerVoice: "S2", ownerName: "Min")
        #expect(names == ["S1": "Speaker 2", "S2": "Min", "S3": "Speaker 3"])
    }

    @Test func withoutOwnerMatchNobodyIsMe() {
        let names = SpeakerLabeler.names(voicesInOrder: ["S2", "S1"], ownerVoice: nil, ownerName: "Min")
        #expect(names == ["S2": "Speaker 1", "S1": "Speaker 2"])
    }

    @Test func labelSplitsMicTurnsByVoice() {
        let turns = [
            turn("하나", 0.5, 2, .microphone),
            turn("둘", 5, 7, .microphone),
            turn("셋", 9.5, 11, .microphone),
            turn("넷", 30, 31, .microphone),   // no voice covers it: keeps the last one
        ]
        let labeled = SpeakerLabeler.label(turns, diarization: VoiceDiarization(segments: segments, prints: [:]),
                                           ownerVoice: "S2", ownerName: "Min")
        #expect(labeled.map(\.speakerKey) == ["Speaker 2", "Min", "Speaker 3", "Speaker 3"])
        #expect(labeled.map(\.voice) == ["S1", "S2", "S3", "S3"])
    }
}

@Suite struct VoicePrintTests {
    @Test func ownerIsTheBestMatchOverThreshold() {
        let prints: [String: [Float]] = ["S1": [1, 0, 0], "S2": [0.1, 1, 0], "S3": [0, 0, 1]]
        #expect(VoicePrint.ownerVoice(in: prints, enrolled: [0, 1, 0]) == "S2")
    }

    @Test func noMatchUnderThreshold() {
        let prints: [String: [Float]] = ["S1": [1, 0, 0], "S2": [0, 0, 1]]
        #expect(VoicePrint.ownerVoice(in: prints, enrolled: [0.6, 0.6, 0.53]) == nil)
        #expect(VoicePrint.ownerVoice(in: prints, enrolled: nil) == nil)
    }

    @Test func weightedMeanIsNormalized() {
        let mean = VoicePrint.weightedMean([[2, 0], [0, 1]], weights: [3, 1])
        #expect(abs(mean.reduce(0) { $0 + $1 * $1 } - 1) < 1e-5)
        #expect(mean[0] > mean[1])
    }
}

private struct FakeDiarizer: VoiceDiarizer {
    var result: VoiceDiarization
    func diarize(fileURL: URL) async throws -> VoiceDiarization { result }
    func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
}

@Suite struct MeetingSpeakerPassTests {
    @Test func dedupsThenSplitsTheMicrophone() async {
        let diarizer = FakeDiarizer(result: VoiceDiarization(
            segments: [VoiceSegment(voice: "S1", start: 0, end: 5), VoiceSegment(voice: "S2", start: 5, end: 10)],
            prints: ["S1": [0, 1], "S2": [1, 0]]))
        let pass = MeetingSpeakerPass(diarizer: diarizer, ownerPrint: [1, 0])
        let turns = [
            turn("회의 시작하겠습니다", 0, 2, .microphone),
            turn("회의 시작하겠습니다", 0.1, 2.1, .systemAudio),
            turn("제가 정리해서 보낼게요", 6, 8, .microphone),
            turn("제가 정리해서 보낼게요", 6.1, 8.1, .systemAudio),
        ]
        let result = await pass.run(turns, micFile: URL(fileURLWithPath: "/dev/null"), ownerName: "Min")
        #expect(result.droppedCopies == 2)
        #expect(result.micVoices == 2)
        #expect(result.ownerMatched)
        #expect(result.turns.count == 4)
        #expect(result.turns[1] == nil && result.turns[3] == nil)
        #expect(result.kept.map(\.speakerKey) == ["Speaker 2", "Min"])
    }

    @Test func oneVoiceLeavesChannelLabels() async {
        let diarizer = FakeDiarizer(result: VoiceDiarization(
            segments: [VoiceSegment(voice: "S1", start: 0, end: 5)], prints: ["S1": [1, 0]]))
        let pass = MeetingSpeakerPass(diarizer: diarizer, ownerPrint: nil)
        let result = await pass.run([turn("혼자 메모", 0, 2, .microphone)],
                                    micFile: URL(fileURLWithPath: "/dev/null"), ownerName: "Min")
        #expect(result.kept.map(\.speakerKey) == ["microphone:S1"])
    }
}

@Suite struct RoomCopyTests {
    /// Once the system channel is a room copy, a copy with a different
    /// misrecognition (under the strict 0.85) still goes.
    @Test func roomCopyDropsLooserCopies() {
        let turns = [
            turn("첫 번째 안건부터 볼게요", 0, 2, .microphone),
            turn("첫 번째 안건부터 볼게요", 0.1, 2.1, .systemAudio),
            turn("좋아요 시작하죠", 3, 4, .microphone),
            turn("좋아요 시작하죠", 3.1, 4.1, .systemAudio),
            turn("지난주에 정한 견적서 양식도 금요일까지 고쳐 주세요", 10, 13, .microphone),
            turn("지난주에 정한 겹쳐서 양식도 금요일까지 고쳐주세요", 10.2, 13.1, .systemAudio),
        ]
        let (kept, keep) = ChannelDedup.dedup(turns)
        #expect(keep == .microphone)
        #expect(kept.allSatisfy { $0.channel == .microphone })
    }

    /// What a room copy has that the mic transcript missed is still a voice
    /// in the room: it is named by voice, not filed under "Other".
    @Test func roomLeftoversAreNamedByVoice() async {
        let diarizer = FakeDiarizer(result: VoiceDiarization(
            segments: [VoiceSegment(voice: "S1", start: 0, end: 5), VoiceSegment(voice: "S2", start: 5, end: 20)],
            prints: ["S1": [0, 1], "S2": [1, 0]]))
        let pass = MeetingSpeakerPass(diarizer: diarizer, ownerPrint: [1, 0])
        let turns = [
            turn("회의 시작하겠습니다", 0, 2, .microphone),
            turn("회의 시작하겠습니다", 0.1, 2.1, .systemAudio),
            turn("제가 정리해서 보낼게요", 6, 8, .microphone),
            turn("제가 정리해서 보낼게요", 6.1, 8.1, .systemAudio),
            turn("그렇죠", 15, 16, .systemAudio),
        ]
        let result = await pass.run(turns, micFile: URL(fileURLWithPath: "/dev/null"), ownerName: "Min")
        #expect(result.voicedChannels == [.microphone, .systemAudio])
        #expect(result.kept.map(\.speakerKey) == ["Speaker 2", "Min", "Min"])
    }
}

@Suite struct ActionEvidenceTests {
    private let transcript = AttributedTranscript(turns: [
        SpeakerTurn(speakerKey: "Speaker 2", text: "견적서는 하늘님이 맡아 주세요", start: 60, end: 62, channel: .microphone),
        SpeakerTurn(speakerKey: "김하늘", text: "네, 제가 금요일까지 보낼게요", start: 63, end: 65, channel: .microphone),
        SpeakerTurn(speakerKey: "이도윤", text: "디자인 시안은 누가 하죠", start: 120, end: 122, channel: .microphone),
    ])

    @Test func ownerBackedByTheCitedLinesIsKept() {
        let items = [MeetingNotes.ActionItem(text: "견적서 보내기", assigneeName: "김하늘",
                                             due: Date(timeIntervalSince1970: 1_795_000_000), evidence: [60, 63])]
        let checked = ActionEvidence.check(items, transcript: transcript, ownerName: "Min")
        #expect(checked[0].assigneeName == "김하늘")
        #expect(checked[0].needsOwner == false)
        #expect(checked[0].due != nil)
    }

    @Test func ownerNobodyNamedBecomesNeedsOwnerAndLosesAnUncitedDeadline() {
        let items = [MeetingNotes.ActionItem(text: "디자인 시안", assigneeName: "박서준",
                                             due: Date(timeIntervalSince1970: 1_795_000_000), evidence: [120])]
        let checked = ActionEvidence.check(items, transcript: transcript, ownerName: "Min")
        #expect(checked[0].assigneeName == nil)
        #expect(checked[0].needsOwner == true)
        #expect(checked[0].due == nil)
    }

    @Test func uncitedItemsAreLeftAlone() {
        let items = [MeetingNotes.ActionItem(text: "예전 노트", assigneeName: "박서준")]
        #expect(ActionEvidence.check(items, transcript: transcript, ownerName: "Min")[0].assigneeName == "박서준")
    }

    @Test func timecodesParse() {
        #expect(ClaudeSummarizer.seconds(fromTimecode: "[00:01:03]") == 63)
        #expect(ClaudeSummarizer.seconds(fromTimecode: "01:03") == 63)
        #expect(ClaudeSummarizer.seconds(fromTimecode: "soon") == nil)
    }
}

@Suite struct SharedActionLinesTests {
    @Test func groupedByPersonWithUnownedLastAndEvidenceTime() {
        let lines = MeetingNoteMarkdown.actionLines([
            MeetingNotes.ActionItem(text: "디자인 시안", needsOwner: true),
            MeetingNotes.ActionItem(text: "견적서 보내기", assigneeName: "김하늘", dueText: "금요일", evidence: [63, 60]),
            MeetingNotes.ActionItem(text: "회의록 공유", assigneeName: "Min"),
        ])
        #expect(lines.first == "### 김하늘")
        #expect(lines.contains("- [ ] 견적서 보내기 (마감 금요일 · 1:00)"))
        let unowned = lines.firstIndex(of: "### 담당 확인 필요")!
        #expect(unowned > lines.firstIndex(of: "### Min")!)
    }
}
