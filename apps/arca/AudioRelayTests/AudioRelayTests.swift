import Foundation
import SwiftData
import Testing
import ArcaVoiceKit

@Suite @MainActor struct AudioRelayTests {
    private nonisolated static let mic = "mic.m4a"
    private nonisolated static let system = "system.m4a"
    private nonisolated static let bytes = Data("synthetic file bytes".utf8)

    @Test(arguments: [nil, Data()] as [Data?])
    func listedFilesWithNoBytesDoNotComplete(data: Data?) async throws {
        let fixture = try Fixture()
        defer { fixture.cleanUp() }

        await fixture.download([Self.mic, Self.system], responses: [Self.mic: data, Self.system: data])

        #expect(fixture.failed)
        #expect(fixture.record.audioAssets.isEmpty)
        #expect(try fixture.localNames() == [])
    }

    @Test func partialTransferPublishesNothingAndCanBeRetried() async throws {
        let fixture = try Fixture()
        defer { fixture.cleanUp() }
        let listing = [Self.mic, Self.system]

        await fixture.download(listing, responses: [Self.mic: Self.bytes])
        #expect(fixture.failed)
        #expect(fixture.record.audioAssets.isEmpty)
        #expect(try fixture.localNames() == [])

        await fixture.download(listing, responses: [Self.mic: Self.bytes, Self.system: Self.bytes])
        #expect(fixture.done)
        #expect(try fixture.localNames() == Set(listing))
        #expect(try Data(contentsOf: fixture.file(Self.mic)) == Self.bytes)
        #expect(try Data(contentsOf: fixture.file(Self.system)) == Self.bytes)
        let saved = try ModelContext(fixture.container).fetch(FetchDescriptor<RecordingSession>())
        #expect(Set(saved.flatMap(\.audioAssets).map(\.relativePath)) == [
            "fixture/\(Self.mic)", "fixture/\(Self.system)",
        ])
    }

    @Test func failedFetchAfterStagingPublishesNothing() async throws {
        let fixture = try Fixture()
        defer { fixture.cleanUp() }

        await fixture.download([Self.mic, Self.system],
            pull: { name in
                if name == Self.system { throw URLError(.timedOut) }
                return Self.bytes
            },
            save: { try fixture.container.mainContext.save() })

        #expect(fixture.failed)
        #expect(fixture.record.audioAssets.isEmpty)
        #expect(try fixture.localNames() == [])
    }

    @Test func writeFailureAfterStagingPreservesExistingAudioAndPublishesNoNewFiles() async throws {
        let fixture = try Fixture()
        defer { fixture.cleanUp() }
        let existing = "existing.m4a"
        try fixture.addExistingAudio(existing)
        let staged = try await AudioDownloadTransaction.stage(names: [existing, Self.mic, Self.system],
                                                              into: fixture.directory) { _ in Self.bytes }
        // The destination changed between staging and committing.
        try FileManager.default.createDirectory(at: fixture.file(Self.system), withIntermediateDirectories: false)
        #expect(throws: AudioDownloadTransaction.Failure.self) {
            try SessionAudioDownloadCommit.install(staged, for: fixture.record, save: { try fixture.container.mainContext.save() })
        }
        #expect(try fixture.localNames() == [existing, Self.system])
        #expect(try Data(contentsOf: fixture.file(existing)) == Self.bytes)
        #expect(fixture.record.audioAssets.map(\.relativePath) == ["fixture/\(existing)"])
    }

    @Test(arguments: [false, true])
    func emptyLocalDestinationCanBeReplacedAndRestoredOnSaveFailure(saveFails: Bool) async throws {
        let fixture = try Fixture()
        defer { fixture.cleanUp() }
        try FileManager.default.createDirectory(at: fixture.directory, withIntermediateDirectories: true)
        try Data().write(to: fixture.file(Self.mic))

        var attemptedSave = false
        await fixture.download([Self.mic], responses: [Self.mic: Self.bytes]) {
            attemptedSave = true
            if saveFails { throw CocoaError(.fileWriteNoPermission) }
            try fixture.container.mainContext.save()
        }

        #expect(attemptedSave)
        #expect(try fixture.localNames() == [Self.mic])
        if saveFails {
            #expect(fixture.failed)
            #expect(try Data(contentsOf: fixture.file(Self.mic)).isEmpty)
            #expect(fixture.record.audioAssets.isEmpty)
        } else {
            #expect(fixture.done)
            #expect(try Data(contentsOf: fixture.file(Self.mic)) == Self.bytes)
            #expect(fixture.record.audioAssets.map(\.relativePath) == ["fixture/\(Self.mic)"])
        }
    }

    @Test func failedSaveRestoresFilesAndSwiftDataAssets() async throws {
        let fixture = try Fixture()
        defer { fixture.cleanUp() }
        let existing = "existing.m4a"
        try fixture.addExistingAudio(existing)
        var attemptedSave = false

        await fixture.download([existing, Self.mic], responses: [Self.mic: Self.bytes]) {
            attemptedSave = true
            throw CocoaError(.fileWriteNoPermission)
        }

        #expect(attemptedSave)
        #expect(fixture.failed)
        #expect(try fixture.localNames() == [existing])
        #expect(try Data(contentsOf: fixture.file(existing)) == Self.bytes)
        #expect(fixture.record.audioAssets.map(\.relativePath) == ["fixture/\(existing)"])
        try fixture.container.mainContext.save()
        #expect(try fixture.container.mainContext.fetchCount(FetchDescriptor<AudioAsset>()) == 1)
    }

    @MainActor private final class Fixture {
        private(set) var done = false
        let container: ModelContainer
        let record = RecordingSession(title: "Audio relay fixture", source: .voiceMemo, directoryName: "fixture")
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)

        init() throws {
            container = try ModelContainer(for: RecordingSession.self, configurations: ModelConfiguration(isStoredInMemoryOnly: true))
            container.mainContext.insert(record)
            try container.mainContext.save()
        }

        func download(_ names: [String], responses: [String: Data?], save: (() throws -> Void)? = nil) async {
            await download(names, pull: { responses[$0] ?? nil }, save: save)
        }

        func download(_ names: [String], pull: @Sendable (String) async throws -> Data?,
                               save: (() throws -> Void)? = nil) async {
            do {
                let staged = try await AudioDownloadTransaction.stage(names: names, into: directory, pull: pull)
                try SessionAudioDownloadCommit.install(staged, for: record, save: save ?? { try self.container.mainContext.save() })
                done = true
            } catch {
                done = false
            }
        }

        var failed: Bool { !done }

        func addExistingAudio(_ name: String) throws {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            try AudioRelayTests.bytes.write(to: file(name))
            record.audioAssets.append(AudioAsset(channel: .microphone, relativePath: "fixture/\(name)", duration: 1))
            try container.mainContext.save()
        }

        func file(_ name: String) -> URL { directory.appendingPathComponent(name) }

        func localNames() throws -> Set<String> {
            guard FileManager.default.fileExists(atPath: directory.path) else { return [] }
            return Set(try FileManager.default.contentsOfDirectory(atPath: directory.path))
        }

        func cleanUp() { try? FileManager.default.removeItem(at: directory) }
    }
}
