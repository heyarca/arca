import ArcaVoiceCore
import Foundation
import XCTest

final class LegacyAnalyticsQueueTests: XCTestCase {
    func testDiscardPurgesPendingPayloadsWithoutTouchingPreferencesOrAppData() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let project = root.appendingPathComponent("fixture-project")
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let legacy = root.appendingPathComponent("posthog.queue.plist")
        let current = project.appendingPathComponent("posthog.queueFolder.uuid")
        let replay = project.appendingPathComponent("posthog.replayFolder.uuid")
        let optOut = project.appendingPathComponent("posthog.optOut")
        let appFile = root.appendingPathComponent("sessions.fixture")
        let payload = Data("synthetic sensitive payload".utf8)
        for url in [legacy, optOut, appFile] { try payload.write(to: url) }
        for folder in [current, replay] {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
            try payload.write(to: folder.appendingPathComponent("event"))
        }

        try LegacyAnalyticsQueue.discard(in: root, projectToken: "fixture-project")
        for url in [legacy, current, replay] { XCTAssertFalse(FileManager.default.fileExists(atPath: url.path)) }
        for url in [optOut, appFile] { XCTAssertEqual(try Data(contentsOf: url), payload) }
        try LegacyAnalyticsQueue.discard(in: root, projectToken: "fixture-project")
    }
}
