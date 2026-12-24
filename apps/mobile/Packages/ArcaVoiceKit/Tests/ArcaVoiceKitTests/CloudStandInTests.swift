import Foundation
import Synchronization
import Testing
import ArcaVoiceKit
@testable import Transcribe

/// With the cloud out of reach or its minutes used up, a model on this device
/// reads the saved audio once. The recording still owes its cloud pass.
struct CloudStandInTests {
    private struct Engine: FinalTranscriber {
        let run: @Sendable () async throws -> [String]
        func transcribe(fileURL: URL, channel: CaptureChannel, hints: TranscriptHints) async throws -> Transcript {
            Transcript(channel: channel, segments: try await run().enumerated().map {
                .init(text: $1, start: Double($0) * 5, end: Double($0) * 5 + 4)
            })
        }
    }

    private struct Notes: Summarizer {
        func summarize(_ transcript: AttributedTranscript, userNotes: String?, style: NoteStyle) async throws -> MeetingNotes {
            MeetingNotes(title: "A title", summaryMarkdown: transcript.turns.map(\.text).joined(separator: " / "))
        }
    }

    private struct TwoVoices: VoiceDiarizer {
        func diarize(fileURL: URL) async throws -> VoiceDiarization {
            VoiceDiarization(segments: [.init(voice: "S1", start: 0, end: 4), .init(voice: "S2", start: 5, end: 9)],
                             prints: [:])
        }
        func voicePrint(fileURL: URL, spans: [Range<TimeInterval>]) async throws -> [Float] { [] }
    }

    private static let limit = OpenAITranscriptionError.api(status: 402, message: "used up")
    private static let outage = OpenAITranscriptionError.api(status: 503, message: "down")

    private func recordingFolder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("arca-stand-in-\(UUID())")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }

    private func isMonthlyLimit(_ error: (any Error)?) -> Bool {
        (error as? OpenAITranscriptionError)?.isMonthlyLimit == true
    }

    private func words(_ engine: any FinalTranscriber) async throws -> [String] {
        try await engine.transcribe(fileURL: URL(fileURLWithPath: "/dev/null"), channel: .microphone, hints: .init())
            .segments.map(\.text)
    }

    @Test func theDeviceStaysOutOfItWhileTheCloudWorks() async throws {
        let folder = try recordingFolder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let standIn = try #require(CloudStandIn(device: Engine { Issue.record("not needed"); return [] }, cloud: .ask, directory: folder))
        #expect(try await words(standIn.covering(Engine { ["cloud"] })) == ["cloud"])
        // Silence is an answer too.
        #expect(try await words(standIn.covering(Engine { [] })) == [])
        #expect(standIn.cloudError == nil)
        #expect(!CloudStandIn.hasRun(in: folder))
    }

    @Test(arguments: [(limit, true), (outage, false)])
    func theDeviceReadsWhatTheCloudCannot(error: OpenAITranscriptionError, monthlyLimit: Bool) async throws {
        let folder = try recordingFolder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let standIn = try #require(CloudStandIn(device: Engine {
            // A model that takes the app down must not be tried at every launch.
            #expect(CloudStandIn.hasRun(in: folder))
            return ["device"]
        }, cloud: .ask, directory: folder))
        #expect(try await words(standIn.covering(Engine { throw error })) == ["device"])
        #expect(standIn.cloudError?.localizedDescription == error.localizedDescription, "a dead key has to be named")
        #expect(isMonthlyLimit(standIn.cloudError) == monthlyLimit)
        // Every retry after this one is for the cloud alone, until it has answered.
        #expect(CloudStandIn(device: Engine { ["again"] }, cloud: .ask, directory: folder) == nil)
        CloudStandIn.clear(in: folder)
        #expect(!CloudStandIn.hasRun(in: folder))
    }

    /// iOS keeps the GPU for the app in front, and a hot phone has none to spare.
    @Test func whenTheDeviceCannotEitherNothingChanges() async throws {
        let folder = try recordingFolder()
        defer { try? FileManager.default.removeItem(at: folder) }
        for cause in [CohereDecoder.Unavailable.inactive, .resources] {
            let standIn = try #require(CloudStandIn(device: Engine { throw cause }, cloud: .ask, directory: folder))
            let error = await #expect(throws: OpenAITranscriptionError.self) {
                try await words(standIn.covering(Engine { throw Self.limit }))
            }
            #expect(error?.isMonthlyLimit == true, "the cloud's own reason")
            #expect(standIn.cloudError == nil)
            #expect(!CloudStandIn.hasRun(in: folder), "a later retry may still do it")
        }
    }

    @Test func aUsedUpMonthIsNotAskedAgain() async throws {
        let folder = try recordingFolder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let cloud = Engine { Issue.record("sent the audio for the same answer"); return [] }
        let refused = try #require(CloudStandIn(device: Engine { throw CohereDecoder.Unavailable.inactive },
                                                cloud: .usedUp, directory: folder))
        let error = await #expect(throws: OpenAITranscriptionError.self) { try await words(refused.covering(cloud)) }
        #expect(error?.isMonthlyLimit == true)
        let standIn = try #require(CloudStandIn(device: Engine { ["device"] }, cloud: .usedUp, directory: folder))
        #expect(try await words(standIn.covering(cloud)) == ["device"])
        #expect(isMonthlyLimit(standIn.cloudError))
    }

    /// An upload that can't get through waits instead of failing, so nothing
    /// would ever step in.
    @Test func outOfReachTheDeviceGoesFirst() async throws {
        let folder = try recordingFolder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let asked = Mutex(0)
        let cloud = Engine { asked.withLock { $0 += 1 }; return ["cloud"] }
        let away = try #require(CloudStandIn(device: Engine { throw CohereDecoder.Unavailable.inactive },
                                             cloud: .outOfReach(.timedOut), directory: folder))
        #expect(try await words(away.covering(cloud)) == ["cloud"])
        #expect(away.cloudError == nil)
        let standIn = try #require(CloudStandIn(device: Engine { ["device"] }, cloud: .outOfReach(.timedOut), directory: folder))
        #expect(try await words(standIn.covering(cloud)) == ["device"])
        #expect((standIn.cloudError as? URLError)?.code == .timedOut)
        #expect(asked.withLock { $0 } == 1)
    }

    /// Hearing nothing doesn't outvote the captions, and once is enough.
    @Test func aDeviceThatHearsNothingLeavesTheRestAsItWas() async throws {
        let folder = try recordingFolder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let standIn = try #require(CloudStandIn(device: Engine { [] }, cloud: .ask, directory: folder))
        await #expect(throws: OpenAITranscriptionError.self) {
            try await words(standIn.covering(Engine { throw Self.outage }))
        }
        #expect(standIn.cloudError == nil)
        #expect(CloudStandIn.hasRun(in: folder))
    }

    /// Reading it again would only repeat the channel that worked.
    @Test(arguments: [true, false])
    func oneChannelsWordsCountAsTheDevicesTurn(failsFirst: Bool) async throws {
        let folder = try recordingFolder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let turn = Mutex(0)
        let standIn = try #require(CloudStandIn(device: Engine {
            let isFirst = turn.withLock { $0 += 1; return $0 == 1 }
            if isFirst == failsFirst { throw CohereDecoder.Unavailable.resources }
            return ["device"]
        }, cloud: .outOfReach(.timedOut), directory: folder))
        let channels = [try await words(standIn.covering(Engine { ["cloud"] })), try await words(standIn.covering(Engine { ["cloud"] }))]
        #expect(channels == (failsFirst ? [["cloud"], ["device"]] : [["device"], ["cloud"]]))
        #expect(standIn.cloudError != nil)
        #expect(CloudStandIn.hasRun(in: folder))
    }

    @Test func aCancelledPassStartsNothingElse() async throws {
        let folder = try recordingFolder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let unwanted = Engine { Issue.record("started after the pass was cancelled"); return [] }
        let cancelled = Engine { throw CancellationError() }
        let online = try #require(CloudStandIn(device: unwanted, cloud: .ask, directory: folder))
        await #expect(throws: CancellationError.self) { try await words(online.covering(cancelled)) }
        let offline = try #require(CloudStandIn(device: cancelled, cloud: .outOfReach(.timedOut), directory: folder))
        await #expect(throws: CancellationError.self) { try await words(offline.covering(unwanted)) }
        #expect(!CloudStandIn.hasRun(in: folder))
    }

    @Test func voicesAndNotesComeFromTheDevicesWords() async throws {
        let folder = try recordingFolder()
        defer { try? FileManager.default.removeItem(at: folder) }
        let audio = folder.appendingPathComponent("microphone.m4a")
        try Data(repeating: 0x41, count: 8192).write(to: audio)
        let draft = AttributedTranscript(turns: [
            SpeakerTurn(speakerKey: "Me", text: "a rough draft", start: 0, end: 9, channel: .microphone),
        ])
        let standIn = try #require(CloudStandIn(device: Engine { ["first person", "second person"] },
                                                cloud: .ask, directory: folder))
        let early = Mutex<[String]>([])
        let output = try await ProcessingPipeline(
            finalTranscriber: standIn.covering(Engine { throw Self.limit }), summarizer: Notes(),
            speakerPass: MeetingSpeakerPass(diarizer: TwoVoices(), ownerPrint: nil)
        ).process(files: [.microphone: audio], ownerName: "Me", liveFallback: draft, onTranscribed: { transcript in
            #expect(isMonthlyLimit(standIn.cloudError), "known by the time the words are stored")
            early.withLock { $0 = transcript.turns.map(\.text) }
        })
        #expect(output.transcriptSource == .finalPass)
        #expect(early.withLock { $0 } == ["first person second person"])
        #expect(output.transcript.turns.map(\.speakerKey) == ["Speaker 1", "Speaker 2"])
        #expect(output.notes?.summaryMarkdown == "first person / second person")
    }
}
