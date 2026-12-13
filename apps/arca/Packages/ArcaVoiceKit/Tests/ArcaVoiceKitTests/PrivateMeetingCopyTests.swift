import Foundation
import Store
import Testing

struct PrivateMeetingCopyTests {
    private let first = String(repeating: "a", count: 64)
    private let second = String(repeating: "b", count: 64)

    @Test func incompleteCopiesStayHiddenAndAnEarlierCopyIsNeverReplaced() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let unit = PrivateMeetingCopy.chunkBytes
        let descriptor = [PrivateMeetingCopy.Asset(format: .wav, size: unit + 1)]
        let audio = try PrivateMeetingCopy(root: root, kind: .audioSync, revision: first, assets: descriptor)
        let competing = try PrivateMeetingCopy(root: root, kind: .audioSync, revision: second, assets: descriptor)
        #expect(throws: PrivateMeetingCopy.CopyError.self) { try audio.append(Data([2]), file: 0, offset: unit) }
        try audio.append(Data(repeating: 1, count: unit), file: 0, offset: 0)
        #expect(throws: PrivateMeetingCopy.CopyError.self) { try audio.install() }
        #expect(PrivateMeetingCopy.installed(root: root, kind: .audioSync) == nil)
        try audio.append(Data([2]), file: 0, offset: unit)
        try audio.install()
        try competing.append(Data(repeating: 3, count: unit), file: 0, offset: 0)
        try competing.append(Data([4]), file: 0, offset: unit)
        #expect(throws: (any Error).self) { try competing.install() }
        let copy = try #require(PrivateMeetingCopy.installed(root: root, kind: .audioSync))
        #expect(copy.revision == first)
        #expect(try Data(contentsOf: copy.file(0)).last == 2)
    }

    @Test func cleanupRemovesAbandonedStagingWithoutTouchingLiveOrInstalledCopies() throws {
        let files = FileManager.default
        let sessions = files.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        defer { try? files.removeItem(at: sessions) }
        let session = sessions.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let root = session.appendingPathComponent(PrivateMeetingCopy.rootName, isDirectory: true)
        let abandonedSession = sessions.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let orphan = abandonedSession.appendingPathComponent(PrivateMeetingCopy.rootName, isDirectory: true)
            .appendingPathComponent(".pending-" + UUID().uuidString, isDirectory: true)
        try files.createDirectory(at: orphan, withIntermediateDirectories: true)
        try Data([8, 9]).write(to: orphan.appendingPathComponent("0.wav"))

        let draft = try PrivateMeetingCopy(root: root, kind: .draftSync, revision: first,
                                           assets: [.init(format: .txt, size: 1)])
        try draft.append(Data([65]), file: 0, offset: 0)
        try draft.install()
        let audio = try PrivateMeetingCopy(root: root, kind: .audioSync, revision: second,
                                           assets: [.init(format: .wav, size: PrivateMeetingCopy.chunkBytes + 1)])
        try audio.append(Data(repeating: 1, count: PrivateMeetingCopy.chunkBytes), file: 0, offset: 0)
        try PrivateMeetingCopy.reapAbandoned(inSessionsAt: sessions)
        #expect(!files.fileExists(atPath: orphan.path))
        #expect(PrivateMeetingCopy.installed(root: root, kind: .draftSync)?.revision == first)
        try audio.append(Data([2]), file: 0, offset: PrivateMeetingCopy.chunkBytes)
        try audio.install()
        #expect(PrivateMeetingCopy.installed(root: root, kind: .audioSync)?.revision == second)
    }

    @Test func draftIsIndependentAndManifestLimitsAreStrict() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let bytes = Data("synthetic private note".utf8)
        let draft = try PrivateMeetingCopy(root: root, kind: .draftSync, revision: first,
                                           assets: [.init(format: .txt, size: bytes.count)])
        try draft.append(bytes, file: 0, offset: 0)
        try draft.install()
        let installed = try #require(PrivateMeetingCopy.installed(root: root, kind: .draftSync))
        #expect(try Data(contentsOf: installed.file(0)) == bytes)
        #expect(PrivateMeetingCopy.installed(root: root, kind: .audioSync) == nil)
        #expect(!PrivateMeetingCopy.valid(revision: first, kind: .draftSync, assets: [.init(format: .wav, size: 1)]))
        #expect(!PrivateMeetingCopy.valid(revision: first, kind: .audioSync, assets: [.init(format: .wav, size: Int.max)]))
        #expect(!PrivateMeetingCopy.valid(revision: "../wrong", kind: .draftSync, assets: [.init(format: .txt, size: 1)]))
    }
}
