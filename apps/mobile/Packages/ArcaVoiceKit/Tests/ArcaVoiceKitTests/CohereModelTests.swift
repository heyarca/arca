import Foundation
import Testing
import Store
import SwiftData
import ArcaVoiceCore
@testable import Transcribe

struct CohereModelTests {
    @Test func downloadsUsePinnedFilesAndRejectCorruptionEvenAtTheCorrectSize() throws {
        let spec = CohereAsset(name: "test.bin", bytes: 3,
                               sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: file) }
        try Data("abc".utf8).write(to: file)
        try spec.verify(file)
        for value in ["abd", "a", "abcd"] {
            try Data(value.utf8).write(to: file)
            #expect(throws: CohereAssetError.invalidFile) { try spec.verify(file) }
        }
        for model in CohereModel.allCases {
            #expect(model.assets.map(\.bytes).max() == model.weightsSize)
            #expect(Set(model.assets.map(\.name)).count == model.assets.count)
            #expect(model.assets.allSatisfy { $0.sha256.count == 64 })
            #expect(model.baseURL.scheme == "https")
            #expect(model.baseURL.absoluteString.contains("/resolve/"))
            #expect(!model.baseURL.absoluteString.contains("/main/"))
        }
    }

    @Test func speakerModelIsPinnedAndKeepsTheFolderCoreMLExpects() {
        let files = SpeakerModel.files
        #expect(files.assets.allSatisfy { $0.sha256.count == 64 && $0.bytes > 0 })
        #expect(files.assets.map(\.name).contains("Nemotron3Diarizer_c128_split_w8a8.mlmodelc/weights/weight.bin"))
        #expect(files.baseURL.absoluteString.hasPrefix("https://huggingface.co/"))
        #expect(files.baseURL.absoluteString.contains("/resolve/"))
        #expect(!files.baseURL.absoluteString.contains("/main/"))
    }

    /// A model downloaded before the app asked for word times still works.
    @Test func wordTimesAreDownloadedButNotRequired() {
        let full = CohereModel.full
        #expect(full.files.assets.map(\.name) == full.assets.map(\.name) + ["alignment.json"])
        #expect(full.files.folder == full.folder)
        #expect(CohereModel.nano.files.assets.map(\.name) == CohereModel.nano.assets.map(\.name))
        #expect(CohereModel.nano.timesWords)
        let empty = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        #expect(!CohereModel.timesWords(in: empty))
    }

    /// Somebody who never picked a model gets the best one there is.
    @Test func theBestInstalledModelIsUsedUnlessOneWasPicked() {
        #expect(CohereSelection.best(of: []) == .apple)
        #expect(CohereSelection.best(of: [.nano]) == .nano)
        #expect(CohereSelection.best(of: [.nano, .full]) == .full)
    }

    @Test func pressureOrOverheatingStopsInferenceBeforeOpeningWeights() {
        #expect(CohereModel.nano.canStart(available: 1_500_000_000, thermal: .fair))
        #expect(!CohereModel.full.canStart(available: 1_500_000_000, thermal: .nominal))
        #expect(!CohereModel.full.canStart(available: 6_000_000_000, thermal: .serious))
        #expect(!CohereModel.nano.canStart(available: 6_000_000_000, thermal: .critical))
        #expect(CohereModel.full.canStart(available: 6_000_000_000, thermal: .nominal))
    }

    @Test func inactiveApplicationDoesNotOpenModel() async {
        let missing = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        await #expect(throws: CohereDecoder.Unavailable.inactive) {
            _ = try await CohereDecoder.shared.decode([0.1], language: "auto", model: .full,
                                                       folder: missing, allowed: { false })
        }
    }

    @Test func recordingKeepsItsLocalChoiceUntilAnExplicitOverride() throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let first = base.appendingPathComponent("one")
        let second = base.appendingPathComponent("two")
        defer { try? FileManager.default.removeItem(at: base) }
        try FileManager.default.createDirectory(at: first, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: second, withIntermediateDirectories: true)
        #expect(CohereSelection.saved(in: first) == nil)
        try CohereSelection.full.save(in: first)
        let restored = try #require(CohereSelection.saved(in: URL(fileURLWithPath: first.path)))
        #expect(restored == .full)
        #expect(restored.plan(installed: [.nano]).final == .nano)
        #expect(CohereSelection.saved(in: second) == nil)
        let marker = try #require(FileManager.default.contentsOfDirectory(at: first, includingPropertiesForKeys: nil).first)
        try Data("unknown-model".utf8).write(to: marker)
        #expect(CohereSelection.saved(in: first) == .apple)
        CohereSelection.forget(in: first)
        #expect(CohereSelection.saved(in: first) == nil, "the user asked for the cloud")
    }

    @Test func volumeWithSpaceCanReportZeroForImportantUsage() {
        let sufficient: Int64 = 4_000_000_000
        #expect(CohereModel.full.files.fits(important: 0, filesystem: sufficient))
        #expect(CohereModel.full.files.fits(important: nil, filesystem: sufficient))
        #expect(!CohereModel.full.files.fits(important: 0, filesystem: 0))
        #expect(!CohereModel.full.files.fits(important: 1, filesystem: sufficient))
        #expect(!CohereModel.full.files.fits(important: nil, filesystem: nil))
    }

    @Test func resourceChecksReserveSpaceForTheCompleteDownload() {
        for model in CohereModel.allCases {
            let size = model.files.assets.reduce(0) { $0 + $1.bytes }
            #expect(!model.files.fits(bytesAvailable: Int64(size)))
            #expect(model.files.fits(bytesAvailable: Int64(size + 600 * 1_024 * 1_024)))
        }
    }

    @Test func failedSessionWriteStillPinsAutomaticRetriesAcrossContainerChanges() throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let name = UUID().uuidString
        let original = base.appendingPathComponent("old").appendingPathComponent(name)
        let moved = base.appendingPathComponent("new").appendingPathComponent(name)
        defer { try? FileManager.default.removeItem(at: base) }
        #expect(throws: (any Error).self) { try CohereSelection.full.save(in: original) }
        #expect(CohereSelection.saved(in: moved) == .full)
        #expect(CohereSelection.saved(in: base) == nil)
        CohereSelection.forget(in: moved)
        #expect(CohereSelection.saved(in: moved) == nil)
        #expect(throws: (any Error).self) { try CohereSelection.full.save(in: original) }
        try FileManager.default.createDirectory(at: moved, withIntermediateDirectories: true)
        try CohereSelection.nano.save(in: moved)
        #expect(CohereSelection.saved(in: moved) == .nano)
        #expect(CohereSelection.saved(in: original) == nil)
    }

    @MainActor @Test func savedChoiceSurvivesReopeningWithoutPreferencesOrAudioMarker() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
                             SpeakerRecord.self, SessionNote.self])
        func open() throws -> ModelContext {
            let config = ModelConfiguration(schema: schema, url: directory.appendingPathComponent("test.store"),
                                            cloudKitDatabase: .none)
            return ModelContext(try ModelContainer(for: schema, configurations: config))
        }
        do {
            let context = try open()
            let row = RecordingSession(title: "Local test", source: .voiceMemo)
            row.onDeviceTranscriptionRaw = CohereSelection.full.rawValue
            context.insert(row)
            try context.save()
        }
        let reopened = try open()
        let row = try #require(reopened.fetch(FetchDescriptor<RecordingSession>()).first)
        #expect(CohereSelection.saved(in: directory) == nil)
        #expect(CohereSelection.saved(in: directory, recording: row.onDeviceTranscriptionRaw) == .full)
        let wire = String(decoding: try JSONEncoder().encode(SessionWire(row)), as: UTF8.self)
        #expect(!wire.contains("onDeviceTranscription"))
        #expect(!wire.contains("\"full\""))
        try CohereSelection.nano.save(in: directory)
        #expect(CohereSelection.saved(in: directory, recording: row.onDeviceTranscriptionRaw) == .full)
        #expect(CohereSelection.saved(in: directory, recording: "unknown") == .apple)
        #expect(CohereSelection.saved(in: directory, recording: nil) == .nano)
    }

    @Test func prepareNeverLoadsWhenAlreadyInactive() async {
        let missing = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        await #expect(throws: CohereDecoder.Unavailable.inactive) {
            try await CohereDecoder.shared.prepare(.full, from: missing, allowed: { false })
        }
    }

    @Test func aLockStopsNewGPUWorkEvenAfterFastUnlock() throws {
        let gate = CohereActivity()
        let first = try gate.ticket()
        var submissions = 0
        try first.submit { submissions += 1 }
        gate.setActive(false)
        #expect(throws: CohereDecoder.Unavailable.inactive) { try first.submit { submissions += 1 } }
        #expect(throws: CohereDecoder.Unavailable.inactive) { _ = try gate.ticket() }
        gate.setActive(true)
        #expect(throws: CohereDecoder.Unavailable.inactive) { try first.submit { submissions += 1 } }
        try gate.ticket().submit { submissions += 1 }
        #expect(submissions == 2)
    }

    @Test func selectionIsExplicitAndMissingModelsStayLocal() {
        let both = Set(CohereModel.allCases)
        #expect(CohereSelection.apple.plan(installed: both).final == nil)
        #expect(CohereSelection.full.plan(installed: both).live == .nano)
        #expect(CohereSelection.full.plan(installed: both).final == .full)
        #expect(CohereSelection.full.plan(installed: [.full]).live == nil)
        #expect(CohereSelection.full.plan(installed: [.nano]).final == .nano)
        #expect(CohereSelection.nano.plan(installed: [.full]).final == nil)
        #expect(CohereSelection.full.plan(installed: []).final == nil)
    }
}
