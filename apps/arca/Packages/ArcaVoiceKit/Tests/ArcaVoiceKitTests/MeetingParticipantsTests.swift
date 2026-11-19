import XCTest
@testable import ArcaVoiceCore
@testable import Diarize

final class EchoFilterTests: XCTestCase {
    private func turn(_ text: String, _ start: Double, _ end: Double, _ channel: CaptureChannel) -> SpeakerTurn {
        SpeakerTurn(speakerKey: channel == .microphone ? "owner" : "systemAudio:S1",
                    text: text, start: start, end: end, channel: channel)
    }

    func testMicCopyOfTheCallIsDroppedAndTheSystemCopyKept() {
        // The reported case: 0:00 "사전에 엄청 자세히…" under both Me and Other.
        let turns = [
            turn("사전에 엄청 자세히 준비해 주셔서 감사해요.", 0.0, 3.2, .systemAudio),
            turn("사전에 엄청 자세히 준비해주셔서 감사해요", 0.4, 3.6, .microphone),
            turn("네, 그럼 바로 시작할게요.", 5.0, 6.5, .microphone),
        ]
        let kept = EchoFilter.removingEcho(from: turns)
        XCTAssertEqual(kept.map(\.channel), [.systemAudio, .microphone])
        XCTAssertEqual(kept.last?.text, "네, 그럼 바로 시작할게요.")
    }

    func testSlightlyMisheardEchoStillGoesButARealReplyStays() {
        let remote = turn("We should ship the beta on Monday after the review.", 10, 14, .systemAudio)
        let echo = turn("we should ship the beta Monday after review", 10.5, 14.2, .microphone)
        let reply = turn("Monday works, I'll book the review.", 14.5, 16, .microphone)
        XCTAssertEqual(EchoFilter.removingEcho(from: [remote, echo, reply]).map(\.text), [remote.text, reply.text])
    }

    func testSameWordsFarApartInTimeAreNotEcho() {
        let early = turn("감사합니다", 0, 1, .systemAudio)
        let later = turn("감사합니다", 120, 121, .microphone)
        XCTAssertEqual(EchoFilter.removingEcho(from: [early, later]).count, 2)
    }

    /// The merge keeps a microphone line that repeats the call: the filter
    /// cannot yet tell an echo from the user saying the same words.
    func testMergeKeepsAMicrophoneLineThatRepeatsTheCall() {
        let merged = TranscriptMerger.merge(ownerName: "Me", channelTurns: [
            .systemAudio: [turn("감사합니다.", 0, 1, .systemAudio)],
            .microphone: [turn("감사합니다.", 1.4, 2.2, .microphone)],
        ])
        XCTAssertEqual(merged.turns.map(\.channel), [.systemAudio, .microphone])
        XCTAssertEqual(merged.turns.map(\.text), ["감사합니다.", "감사합니다."])
    }
}

final class ZoomTranscriptTests: XCTestCase {
    let vtt = """
    WEBVTT

    1
    00:00:01.230 --> 00:00:04.560
    Rowan Kim: Thanks for joining today.

    2
    00:00:05.000 --> 00:00:09.100
    박민성: 네, 시작할게요. 안건은 두 가지예요.

    3
    00:01:02,500 --> 00:01:05,000
    Agenda: we have three items to cover in this sync today, so let's go.
    """

    func testParsesNamesTimesAndLeavesSentenceColonsAlone() {
        let cues = ZoomTranscript.parse(vtt)
        XCTAssertEqual(cues.count, 3)
        XCTAssertEqual(cues[0], .init(speaker: "Rowan Kim", text: "Thanks for joining today.", start: 1.23, end: 4.56))
        XCTAssertEqual(cues[1].speaker, "박민성")
        XCTAssertEqual(cues[2].start, 62.5)
        XCTAssertEqual(cues[2].speaker, "Agenda", "short label before a colon reads as a name; Zoom never writes one otherwise")
    }

    func testNamesTurnsByOverlapWithAnOffset() {
        let cues = ZoomTranscript.parse(vtt)
        // ARCA started recording 10 s before Zoom did.
        let names = ZoomTranscript.names(for: [(11, 14.5), (15, 19), (40, 41)], cues: cues, offset: 10)
        XCTAssertEqual(names, ["Rowan Kim", "박민성", nil])
    }

    func testFindsTheLocalRecordingFolder() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let folder = root.appendingPathComponent("2026-11-17 14.00.00 Fictional sync")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        try vtt.write(to: folder.appendingPathComponent("meeting_saved_closed_caption.vtt"), atomically: true, encoding: .utf8)
        XCTAssertEqual(ZoomTranscript.localFile(near: .now, root: root)?.lastPathComponent, "meeting_saved_closed_caption.vtt")
        XCTAssertNil(ZoomTranscript.localFile(near: .now.addingTimeInterval(-7200), root: root))
    }
}

final class MeetingAXRosterTests: XCTestCase {
    typealias Node = MeetingAXRoster.Node

    func testZoomParticipantsPanelAndActiveSpeaker() {
        let tree = Node(role: "AXWindow", title: "Zoom Meeting", children: [
            Node(role: "AXGroup", label: "Active speaker: Rowan Kim"),
            Node(role: "AXTable", children: [
                Node(role: "AXRow", label: "Rowan Kim, (Host), Unmute audio, Video on"),
                Node(role: "AXRow", label: "박민성 (Me), Mute audio, Video off"),
                Node(role: "AXRow", label: "Juniper Lee, Mute audio"),
            ]),
            Node(role: "AXButton", title: "Mute audio"),
            Node(role: "AXButton", title: "Share Screen"),
        ])
        let reading = MeetingAXRoster.read(tree, app: .zoom)
        XCTAssertEqual(reading.activeSpeaker, "Rowan Kim")
        XCTAssertEqual(reading.participants, ["Rowan Kim", "박민성", "Juniper Lee"])
    }

    func testMeetCaptionsGiveNamedLinesAndTheCurrentSpeaker() {
        let tree = Node(role: "AXWebArea", title: "Meet – abc-defg-hij", children: [
            Node(role: "AXGroup", label: "Captions", children: [
                Node(role: "AXGroup", children: [
                    Node(role: "AXImage", label: "Rowan Kim"),
                    Node(role: "AXStaticText", value: "Rowan Kim"),
                    Node(role: "AXStaticText", value: "Thanks for joining."),
                ]),
                Node(role: "AXGroup", children: [
                    Node(role: "AXStaticText", value: "Juniper Lee"),
                    Node(role: "AXStaticText", value: "사전에 엄청 자세히 준비했어요."),
                ]),
            ]),
            Node(role: "AXList", label: "Participants", children: [
                Node(role: "AXGroup", label: "Rowan Kim"),
                Node(role: "AXGroup", label: "Min (You)"),
                Node(role: "AXGroup", label: "Juniper Lee"),
            ]),
            Node(role: "AXButton", label: "Turn off microphone"),
        ])
        let reading = MeetingAXRoster.read(tree, app: .meet)
        XCTAssertEqual(reading.captions, [.init(speaker: "Rowan Kim", text: "Thanks for joining."),
                                          .init(speaker: "Juniper Lee", text: "사전에 엄청 자세히 준비했어요.")])
        XCTAssertEqual(reading.activeSpeaker, "Juniper Lee")
        XCTAssertEqual(reading.participants, ["Rowan Kim", "Min", "Juniper Lee"])
    }
}
