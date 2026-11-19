import XCTest
@testable import ArcaVoiceCore

final class ZoomTranscriptFollowupTests: XCTestCase {
    private func cue(_ name: String, _ start: Double, _ end: Double) -> ZoomTranscript.Cue {
        .init(speaker: name, text: "Synthetic words", start: start, end: end)
    }

    private func turns(_ spans: [(Double, Double)], channel: CaptureChannel = .systemAudio) -> [SpeakerTurn] {
        spans.map { .init(speakerKey: "Other", text: "Synthetic words", start: $0.0, end: $0.1, channel: channel) }
    }

    func testSignedOffsetDoesNotUseEarlierPersonsCues() {
        let cues = [cue("Early Person", 0, 10), cue("Early Person", 11, 20),
                    cue("Rowan Kim", 300, 310), cue("Rowan Kim", 311, 320)]
        XCTAssertEqual(ZoomTranscript.names(for: turns([(0, 10)]), cues: cues, offset: -300), ["Rowan Kim"])
    }

    func testMostlyMicrophoneCuesCannotNameRemoteBackchannels() {
        let cues = [cue("Local Person", 10, 20), cue("Local Person", 30, 40),
                    cue("Rowan Kim", 21, 22), cue("Rowan Kim", 41, 42)]
        let input = turns([(12, 19), (21, 22), (31, 39), (41, 42)])
            + turns([(10, 16), (14, 20), (30, 40)], channel: .microphone)
        XCTAssertEqual(ZoomTranscript.names(for: input, cues: cues), [nil, "Rowan Kim", nil, "Rowan Kim", nil, nil, nil])
    }

    func testMicrophoneOverlapUsesUnionNotDoubleCountAndSignedOffset() {
        let cues = [cue("Rowan Kim", 100, 110), cue("Rowan Kim", 120, 130)]
        let remote = turns([(0, 10)])
        let duplicatedMic = turns([(0, 3), (0, 3)], channel: .microphone)
        XCTAssertEqual(ZoomTranscript.names(for: remote + duplicatedMic, cues: cues, offset: -100), ["Rowan Kim", nil, nil])
        XCTAssertEqual(ZoomTranscript.names(for: remote + turns([(0, 6)], channel: .microphone), cues: cues, offset: -100), [nil, nil])
    }

    func testExplicitOwnerNameAndCrossSpeakerOverlapRemainUnnamed() {
        let cues = [cue("Rowan Kim", 0, 10), cue("Rowan Kim", 20, 30)]
        XCTAssertEqual(ZoomTranscript.names(for: turns([(0, 10)]), cues: cues, ownerName: "rowan kim"), [nil])
        XCTAssertEqual(ZoomTranscript.names(for: turns([(0, 10)]), cues: cues + [
            cue("Juniper Lee", 9, 12), cue("Juniper Lee", 20, 30)]), [nil])
        XCTAssertEqual(ZoomTranscript.names(for: turns([(0, 10), (9, 12)]), cues: cues), [nil, nil])
    }

    func testPerTurnNamesRequireTextAndSubstantialOverlap() {
        let cues = [cue("Rowan Kim", 0, 10), cue("Rowan Kim", 20, 30)]
        let raw = [remote("Different sentence", 0, 10), remote("Synthetic words", 26, 34)]
        XCTAssertEqual(ZoomTranscript.names(for: raw, cues: cues), [nil, nil])
        let duplicate = cues + [cue("Rowan Kim", 0, 10)]
        XCTAssertEqual(ZoomTranscript.names(for: turns([(0, 10)]), cues: duplicate), [nil])
    }

    func testColonProseAndSingleOccurrenceNamesKeepOriginalText() {
        let bodies = ["At 10:30 works for me", "오후 3:30에 봬요", "Agenda: discuss plans",
                      "Note: confidential", "Q3: revenue grew", "https://example.com", "Rowan Kim: hello"]
        let vtt = bodies.enumerated().map { index, body in
            "\(index)\n00:00:01.000 --> 00:00:02.000\n\(body)"
        }.joined(separator: "\n\n")
        let cues = ZoomTranscript.parse(vtt)
        XCTAssertEqual(cues.map(\.text), bodies)
        XCTAssertTrue(cues.allSatisfy { $0.speaker == nil })
        // Repeating time prose does not make it a label.
        XCTAssertTrue(ZoomTranscript.parse(vtt + "\n\n" + vtt).allSatisfy { $0.speaker == nil || $0.speaker == "Rowan Kim" })
    }

    func testWhitespaceSeparatorsBOMAndCRLF() {
        let vtt = "\u{FEFF}WEBVTT\r\n \r\n1\r\n00:00:01.000 --> 00:00:02.000\r\nRowan Kim: first\r\n \t\r\n2\r\n00:00:03.000 --> 00:00:04.000 align:start\r\nRowan Kim: second\r\n"
        let cues = ZoomTranscript.parse(vtt)
        XCTAssertEqual(cues.map(\.speaker), ["Rowan Kim", "Rowan Kim"])
        XCTAssertEqual(cues.map(\.text), ["first", "second"])
    }

    func testRejectsInvalidTimesAndNonfinitePublicInputs() {
        for stamp in ["inf:00:00", "nan:00", "-5:00", "00:60:00", "00:00:60", "1.5:00:00", "00::01"] {
            XCTAssertNil(ZoomTranscript.seconds(stamp), stamp)
        }
        let vtt = "1\n00:00:03 --> 00:00:02\nRowan Kim: no\n\n2\n00:00:01 --> inf:00:00\nRowan Kim: no"
        XCTAssertTrue(ZoomTranscript.parse(vtt).isEmpty)
        let cues = [cue("Rowan Kim", 0, 10), cue("Rowan Kim", 20, 30)]
        XCTAssertEqual(ZoomTranscript.names(for: turns([(0, .infinity), (.nan, 1)]), cues: cues), [nil, nil])
        XCTAssertEqual(ZoomTranscript.names(for: turns([(0, 1)]), cues: cues, offset: .infinity), [nil])
        XCTAssertEqual(ZoomTranscript.names(for: turns([(0, 1)]), cues: [cue("Rowan Kim", 0, .infinity), cue("Rowan Kim", 0, .infinity)]), [nil])
    }

    func testOversizedInputAndOverlappingWorkBudgetFailClosed() {
        XCTAssertTrue(ZoomTranscript.parse(String(repeating: "x", count: ZoomTranscript.maximumFileBytes + 1)).isEmpty)
        let cues = Array(repeating: cue("Rowan Kim", 0, 100), count: 1_000)
        let spans = (0..<1_000).map { (Double($0), Double($0 + 1)) }
        let broadCues = Array(repeating: cue("Rowan Kim", 0, 1_000), count: 1_000)
        let names = ZoomTranscript.names(for: turns(spans), cues: cues + broadCues)
        XCTAssertTrue(names.allSatisfy { $0 == nil }, "Do not return partially matched names when the work budget is exhausted")
    }

    func testLargeSequentialInputsMatchWithoutCartesianScan() {
        let cues = (0..<10_000).map { cue("Rowan Kim", Double($0 * 2), Double($0 * 2 + 1)) }
        let spans: [(Double, Double)] = (0..<10_000).map { index in
            let start = Double(index) * 2
            return (start, start + 1)
        }
        XCTAssertEqual(ZoomTranscript.names(for: turns(spans), cues: cues).compactMap { $0 }.count, spans.count)
    }

    private let startedAt = ISO8601DateFormatter().date(from: "2026-11-17T06:00:00Z")!
    private let sentences = ["We should review the customer feedback today",
                             "The next release includes a new recording screen",
                             "Please send the final schedule after the meeting"]

    private func remote(_ text: String, _ start: Double, _ end: Double) -> SpeakerTurn {
        SpeakerTurn(speakerKey: "Other", text: text, start: start, end: end, channel: .systemAudio)
    }

    private func syntheticVTT() -> String {
        sentences.enumerated().map { index, text in
            "\(index + 1)\n00:00:\(String(format: "%02d", index * 10)).000 --> 00:00:\(String(format: "%02d", index * 10 + 5)).000\nRowan Kim: \(text)"
        }.joined(separator: "\n\n")
    }

    private func temporaryRoot() throws -> URL {
        let root = FileManager.default.temporaryDirectory.resolvingSymlinksInPath()
            .appendingPathComponent("zoom-followup-" + UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        return root
    }

    @discardableResult
    private func write(_ vtt: String, root: URL, folder: String = "Synthetic meeting",
                       filename: String = "GMT20261117-060012_Recording.transcript.vtt") throws -> URL {
        let directory = root.appendingPathComponent(folder)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let file = directory.appendingPathComponent(filename)
        try vtt.write(to: file, atomically: true, encoding: .utf8)
        return file
    }

    func testUTCFileAndLocalFolderOriginsIgnoreFileCreationDate() {
        let localZone = TimeZone(secondsFromGMT: 9 * 60 * 60)!
        let folder = URL(fileURLWithPath: "/synthetic/2026-11-17 15.00.00 Topic 123")
        XCTAssertEqual(ZoomTranscript.recordingOrigin(file: folder.appendingPathComponent("plain.vtt"), timeZone: localZone), startedAt)
        XCTAssertEqual(ZoomTranscript.recordingOrigin(file: folder.appendingPathComponent("GMT20261117-060012_Recording.transcript.vtt"), timeZone: localZone), startedAt.addingTimeInterval(12))
        XCTAssertNil(ZoomTranscript.recordingOrigin(file: URL(fileURLWithPath: "/synthetic/undated/plain.vtt")))
        XCTAssertNil(ZoomTranscript.recordingOrigin(file: URL(fileURLWithPath: "/synthetic/undated/GMT20261399-990000_Recording.transcript.vtt")))
    }

    func testCandidateEligibilityRejectsBeforeAfterAndAmbiguousFiles() throws {
        let root = try temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        try write(syntheticVTT(), root: root, folder: "Earlier", filename: "GMT20261117-053100_Recording.transcript.vtt")
        try write(syntheticVTT(), root: root, folder: "Later", filename: "GMT20261117-070000_Recording.transcript.vtt")
        XCTAssertNil(ZoomTranscript.localCandidate(start: startedAt, duration: 60, root: root))
        let valid = try write(syntheticVTT(), root: root)
        XCTAssertEqual(ZoomTranscript.localCandidate(start: startedAt, duration: 60, root: root)?.file.resolvingSymlinksInPath(), valid.resolvingSymlinksInPath())
        // A second VTT in the same folder is ambiguous too.
        try write(syntheticVTT(), root: root, filename: "GMT20261117-060013_Recording.transcript.vtt")
        XCTAssertNil(ZoomTranscript.localCandidate(start: startedAt, duration: 60, root: root))
    }

    func testFilenameIsAuthoritativeForEligibilityEvenWhenFolderIsInsideSpan() throws {
        let root = try temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        try write(syntheticVTT(), root: root, folder: "2026-11-17 06.00.12 Topic 123",
                  filename: "GMT20261117-053100_Recording.transcript.vtt")
        XCTAssertNil(ZoomTranscript.localCandidate(start: startedAt, duration: 60, root: root,
                                                   timeZone: TimeZone(secondsFromGMT: 0)!))
    }

    func testCandidateAllowsSmallNegativeOffsetButNotOldMeeting() throws {
        let root = try temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let file = try write(syntheticVTT(), root: root, filename: "GMT20261117-055958_Recording.transcript.vtt")
        let candidate = ZoomTranscript.localCandidate(start: startedAt, duration: 60, root: root)
        XCTAssertEqual(candidate?.file.resolvingSymlinksInPath(), file.resolvingSymlinksInPath())
        XCTAssertEqual(candidate?.origin?.timeIntervalSince(startedAt), -2)
    }

    func testTextCheckRejectsWrongMeetingAndRecoversSignedOffset() {
        let cues = sentences.enumerated().map { index, text in
            ZoomTranscript.Cue(speaker: "Rowan Kim", text: text, start: Double(index * 10 + 100), end: Double(index * 10 + 105))
        }
        let turns = sentences.enumerated().map { remote($0.element, Double($0.offset * 10), Double($0.offset * 10 + 5)) }
        XCTAssertEqual(ZoomTranscript.alignedOffset(cues: cues, remote: turns, proposed: -100), -100)
        XCTAssertEqual(ZoomTranscript.alignedOffset(cues: cues, remote: turns, proposed: 12), -100)
        XCTAssertEqual(ZoomTranscript.alignedOffset(cues: cues, remote: turns, proposed: nil), -100)
        let unrelated = (0..<3).map { remote("Unrelated discussion about gardens and flowers", Double($0 * 10), Double($0 * 10 + 5)) }
        XCTAssertNil(ZoomTranscript.alignedOffset(cues: cues, remote: unrelated, proposed: -100))
        XCTAssertNil(ZoomTranscript.alignedOffset(cues: Array(cues.prefix(2)), remote: turns, proposed: -100))
    }

    func testTextCheckRequiresThirtyPercentAndToleratesSmallTextDifferences() {
        let turns = sentences.enumerated().map { remote($0.element + ".", Double($0.offset * 10), Double($0.offset * 10 + 5)) }
        let matched = sentences.enumerated().map { index, text in
            ZoomTranscript.Cue(speaker: "Rowan Kim", text: text, start: Double(index * 10), end: Double(index * 10 + 5))
        }
        let unmatched: [ZoomTranscript.Cue] = (0..<8).map { index in
            let start = 100 + Double(index) * 10
            return cue("Juniper Lee", start, start + 5)
        }
        XCTAssertEqual(ZoomTranscript.alignedOffset(cues: matched + unmatched.prefix(7), remote: turns, proposed: 0), 0)
        XCTAssertNil(ZoomTranscript.alignedOffset(cues: matched + unmatched, remote: turns, proposed: 0))
    }

    func testRetryUsesSameStoredClockAndNeverNamesMicrophone() throws {
        let root = try temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        var turns = sentences.enumerated().map { remote($0.element, Double($0.offset * 10 + 12), Double($0.offset * 10 + 17)) }
        turns.append(SpeakerTurn(speakerKey: "Me", text: "A real local answer", start: 40, end: 41, channel: .microphone))
        let absent = ZoomTranscript.localNames(for: turns, recordingStart: startedAt, duration: 60, root: root, ownerName: "Me")
        XCTAssertNil(absent.file)
        try write(syntheticVTT(), root: root)
        let first = ZoomTranscript.localNames(for: turns, recordingStart: startedAt, duration: 60, root: root, ownerName: "Me")
        let retry = ZoomTranscript.localNames(for: turns, recordingStart: startedAt, duration: 60, root: root, ownerName: "Me")
        XCTAssertEqual(first.offset, 12)
        XCTAssertEqual(first.names, ["Rowan Kim", "Rowan Kim", "Rowan Kim", nil])
        XCTAssertEqual(retry.names, first.names)
        XCTAssertEqual(retry.offset, first.offset)
    }

    func testLocalNamesStillAcceptsOrdinaryNearMatches() throws {
        let root = try temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        try write(syntheticVTT(), root: root)
        let input = sentences.enumerated().map { index, sentence in
            let start = Double(index * 10)
            return remote(String(sentence.dropLast()), start, start + 5)
        }
        let match = ZoomTranscript.localNames(for: input, recordingStart: startedAt, duration: 60, root: root, ownerName: "Me")
        XCTAssertEqual(match.offset, 0)
        XCTAssertEqual(match.names, ["Rowan Kim", "Rowan Kim", "Rowan Kim"])
    }

    func testLocalNamesSharesTextBudgetAndDoesNotReturnPartialNames() throws {
        let root = try temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let alphabet = Array("abcdefghijklmnopqrstuvwxyz")
        let pairs = alphabet.flatMap { first in alphabet.map { "\(first)\($0)" } }.joined(separator: " ")
        // The long pairs agree in both passes but cost more than a short exact match.
        let words = sentences + Array(repeating: pairs, count: 130)
        func stamp(_ seconds: Int) -> String {
            String(format: "00:%02d:%02d.000", seconds / 60, seconds % 60)
        }
        let vtt = words.enumerated().map { index, text in
            "\(stamp(index)) --> \(stamp(index + 1))\nRowan Kim: \(text)"
        }.joined(separator: "\n\n")
        try write(vtt, root: root, filename: "GMT20261117-060000_Recording.transcript.vtt")
        let input = words.enumerated().map { index, text in
            remote(index < sentences.count ? text : String(text.dropLast()) + "x", Double(index), Double(index + 1))
        }
        let cues = ZoomTranscript.parse(vtt)
        XCTAssertEqual(ZoomTranscript.alignedOffset(cues: cues, remote: input, proposed: 0), 0)
        XCTAssertEqual(ZoomTranscript.names(for: input, cues: cues), Array(repeating: "Rowan Kim", count: words.count))
        let match = ZoomTranscript.localNames(for: input, recordingStart: startedAt, duration: Double(input.count), root: root, ownerName: "Me")
        XCTAssertNil(match.offset)
        XCTAssertEqual(match.reason, "text work limit")
        XCTAssertEqual(match.names, Array(repeating: nil, count: input.count))
    }

    func testClockTwoSecondsLateCannotShiftNamesToTheNextSpeaker() throws {
        let root = try temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let words = ["Review the schedule", "Send the comments", "Check the deadline", "Read the minutes"]
        let names = ["Rowan", "Juniper", "Rowan", "Juniper"]
        let blocks = words.indices.map { i in
            let timing = String(format: "00:00:%02d.000 --> 00:00:%02d.000", i * 2, i * 2 + 2)
            return "\(timing)\n\(names[i]): \(words[i])"
        }
        try write("WEBVTT\n\n" + blocks.joined(separator: "\n\n"), root: root,
                  filename: "GMT20261117-060002_Recording.transcript.vtt")
        let input = words.indices.map { remote(words[$0], Double($0 * 2), Double($0 * 2 + 2)) }
        let match = ZoomTranscript.localNames(for: input, recordingStart: startedAt, duration: 8, root: root, ownerName: "Owner")
        XCTAssertEqual(match.offset, 0)
        XCTAssertEqual(match.names, names.map(Optional.some))
    }

    func testLocalFileRejectsUnrelatedTextOversizeAndNonUTF8() throws {
        let root = try temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let turns: [SpeakerTurn] = (0..<3).map { index in
            let start = Double(index) * 10 + 12
            return remote("An unrelated discussion about gardens and flowers", start, start + 5)
        }
        let file = try write(syntheticVTT(), root: root)
        func match() -> ZoomTranscript.LocalMatch {
            ZoomTranscript.localNames(for: turns, recordingStart: startedAt, duration: 60, root: root, ownerName: "Me")
        }
        XCTAssertTrue(match().names.allSatisfy { $0 == nil })
        XCTAssertEqual(match().reason, "text alignment rejected")
        try Data(repeating: 65, count: ZoomTranscript.maximumFileBytes + 1).write(to: file)
        XCTAssertTrue(match().names.allSatisfy { $0 == nil })
        XCTAssertEqual(match().reason, "unreadable or oversized file")
        try Data([0xFF, 0xFE, 0xFF]).write(to: file)
        XCTAssertTrue(match().names.allSatisfy { $0 == nil })
        XCTAssertEqual(match().reason, "invalid or oversized UTF-8")
    }

    func testRepeatedCuesCannotReuseOneRemoteAlignmentAnchor() {
        let cues = (0..<3).map { index in
            ZoomTranscript.Cue(speaker: "Rowan Kim", text: "Thank you everyone", start: Double(index), end: Double(index + 1))
        }
        let turns = [remote("Thank you everyone", 0, 3), remote("We discussed another topic", 10, 12),
                     remote("This sentence is completely unrelated", 20, 22)]
        XCTAssertNil(ZoomTranscript.alignedOffset(cues: cues, remote: turns, proposed: 0))
        XCTAssertNil(ZoomTranscript.alignedOffset(cues: cues, remote: turns, proposed: nil))
        // Repeating one cue text must not supply three median-offset votes.
        let repeatedRemote = [remote("Thank you everyone", 100, 103), remote("Thank you everyone", 104, 107),
                              remote("Thank you everyone", 108, 111)]
        XCTAssertNil(ZoomTranscript.alignedOffset(cues: cues, remote: repeatedRemote, proposed: nil))
    }

    func testUnreadableFolderCannotHideASecondCandidate() throws {
        let root = try temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        try write(syntheticVTT(), root: root)
        let hiddenFile = try write(syntheticVTT(), root: root, folder: "Unreadable meeting")
        let hiddenFolder = hiddenFile.deletingLastPathComponent()
        try FileManager.default.setAttributes([.posixPermissions: 0o000], ofItemAtPath: hiddenFolder.path)
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: hiddenFolder.path) }
        guard !FileManager.default.isReadableFile(atPath: hiddenFolder.path) else {
            throw XCTSkip("Runtime bypasses synthetic directory permissions")
        }
        XCTAssertNil(ZoomTranscript.localCandidate(start: startedAt, duration: 60, root: root))
    }
}
