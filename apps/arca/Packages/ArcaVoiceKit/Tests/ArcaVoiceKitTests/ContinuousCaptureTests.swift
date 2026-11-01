import Testing
import Foundation
import AVFoundation
@testable import Capture
import ArcaVoiceCore

/// The rule: only the user's stop ends a recording. A capture that died past
/// every in-place recovery used to close the whole session.
@Suite struct ContinuousCaptureTests {
    /// A capture whose death the test controls. Writes a real CAF so the
    /// parts can be consolidated like the real thing.
    final class FakeSession: CaptureSession, @unchecked Sendable {
        let buffers: AsyncStream<CapturedBuffer>
        let health: AsyncStream<CaptureHealth>
        let bufferOut: AsyncStream<CapturedBuffer>.Continuation
        let healthOut: AsyncStream<CaptureHealth>.Continuation
        let writer: ChannelWriter

        init(directory: URL, seconds: Double) throws {
            (buffers, bufferOut) = AsyncStream.makeStream()
            (health, healthOut) = AsyncStream.makeStream()
            let format = AVAudioFormat(standardFormatWithSampleRate: 16_000, channels: 1)!
            writer = try ChannelWriter(channel: .microphone, directory: directory, sourceFormat: format)
            let frames = AVAudioFrameCount(seconds * 16_000)
            let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames)!
            buffer.frameLength = frames
            for i in 0..<Int(frames) { buffer.floatChannelData![0][i] = sin(Float(i) * 0.05) * 0.3 }
            if let captured = writer.write(buffer) { bufferOut.yield(captured) }
        }

        func stop() async throws -> CaptureArtifacts {
            writer.close()
            bufferOut.finish()
            healthOut.finish()
            return CaptureArtifacts(files: [.microphone: writer.fileURL], duration: writer.elapsed)
        }
    }

    final class FakeEngine: AudioCaptureEngine, @unchecked Sendable {
        private let lock = NSLock()
        private var _sessions: [FakeSession] = []
        private var _directories: [URL] = []
        private var _failuresLeft = 0
        private var _attempts = 0
        let secondsPerPart: Double

        init(secondsPerPart: Double = 1) { self.secondsPerPart = secondsPerPart }

        var availableChannels: Set<CaptureChannel> { [.microphone] }

        func start(config: CaptureConfig) async throws -> any CaptureSession {
            try locked {
                _attempts += 1
                try FileManager.default.createDirectory(at: config.outputDirectory, withIntermediateDirectories: true)
                if _failuresLeft > 0 {
                    _failuresLeft -= 1
                    throw CaptureError.formatUnavailable
                }
                let session = try FakeSession(directory: config.outputDirectory, seconds: secondsPerPart)
                _sessions.append(session)
                _directories.append(config.outputDirectory)
                return session
            }
        }

        private func locked<T>(_ body: () throws -> T) rethrows -> T {
            lock.lock(); defer { lock.unlock() }
            return try body()
        }

        var sessionCount: Int { locked { _sessions.count } }
        var directories: [URL] { locked { _directories } }
        var attempts: Int { locked { _attempts } }
        /// Starts that throw before one succeeds — the mic still held by a call.
        func failNext(_ count: Int) { locked { _failuresLeft = count } }
        func session(_ i: Int) -> FakeSession { locked { _sessions[i] } }
    }

    private func tempDirectory() throws -> URL {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("arca-cont-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    private func waitUntil(_ condition: @escaping () -> Bool) async {
        for _ in 0..<400 where !condition() { try? await Task.sleep(for: .milliseconds(10)) }
    }

    private func seconds(_ url: URL) throws -> Double {
        let file = try AVAudioFile(forReading: url)
        return Double(file.length) / file.processingFormat.sampleRate
    }

    private func config(_ dir: URL) -> CaptureConfig {
        CaptureConfig(channels: [.microphone], outputDirectory: dir)
    }

    @Test func givingUpOnTheMicRestartsIntoTheSameRecording() async throws {
        let dir = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let engine = FakeEngine()
        let capture = ContinuousCapture(engine: engine, config: config(dir), sleep: { _ in })
        try await capture.start()
        #expect(engine.directories == [dir])

        // MicCapture's 20 failed recoveries end in `.stopped`.
        engine.session(0).healthOut.yield(.stopped(reason: "mic gone"))
        await waitUntil { engine.sessionCount == 2 }
        #expect(engine.directories.last == dir.appendingPathComponent("part-1", isDirectory: true))

        // And again — the recording itself has no budget.
        engine.session(1).healthOut.yield(.stopped(reason: "mic gone again"))
        await waitUntil { engine.sessionCount == 3 }
        #expect(engine.directories.last == dir.appendingPathComponent("part-2", isDirectory: true))

        let artifacts = try await capture.stop()
        let file = try #require(artifacts.files[.microphone])
        // One file per channel at the usual place, holding every part in order.
        #expect(file == dir.appendingPathComponent("microphone.caf"))
        #expect(abs(try seconds(file) - 3) < 0.05)
        #expect(abs(artifacts.duration - 3) < 0.05)
        #expect(RecordingParts.partDirectories(in: dir).isEmpty)
    }

    @Test func healthNeverReportsStoppedAndOnlyFinishesOnUserStop() async throws {
        let dir = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let engine = FakeEngine()
        let capture = ContinuousCapture(engine: engine, config: config(dir), sleep: { _ in })
        try await capture.start()
        let seen = Task {
            var events: [CaptureHealth] = []
            for await health in capture.health { events.append(health) }
            return events
        }
        engine.session(0).healthOut.yield(.stopped(reason: "dead"))
        await waitUntil { engine.sessionCount == 2 }
        try await Task.sleep(for: .milliseconds(50))
        _ = try await capture.stop()
        let events = await seen.value
        #expect(!events.contains { if case .stopped = $0 { true } else { false } })
        #expect(events.contains(.interrupted(reason: ContinuousCapture.restartReason)))
        #expect(events.last == .capturing)
    }

    @Test func keepsRetryingFarPastTheOldBudget() async throws {
        let dir = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let engine = FakeEngine()
        let capture = ContinuousCapture(engine: engine, config: config(dir), sleep: { _ in await Task.yield() })
        try await capture.start()
        engine.failNext(60)
        engine.session(0).healthOut.yield(.stopped(reason: "call"))
        await waitUntil { engine.sessionCount == 2 }
        #expect(engine.attempts == 62)
        // Failed attempts don't leave empty part directories behind.
        #expect(RecordingParts.partDirectories(in: dir).count == 1)
        _ = try await capture.stop()
    }

    @Test func resumeAfterAKillAppendsToTheSameSession() async throws {
        let dir = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        // The killed run: two seconds at the top level, never stopped.
        let killed = FakeEngine(secondsPerPart: 2)
        _ = try await killed.start(config: config(dir))
        killed.session(0).writer.close()

        let engine = FakeEngine()
        let capture = ContinuousCapture(engine: engine, config: config(dir), sleep: { _ in })
        #expect(abs(capture.resumedOffset - 2) < 0.05)
        let firstStamp = Task { () -> TimeInterval? in
            for await buffer in capture.buffers { return buffer.elapsed }
            return nil
        }
        await capture.resume()
        await waitUntil { engine.sessionCount == 1 }
        #expect(engine.directories == [dir.appendingPathComponent("part-1", isDirectory: true)])
        // The live transcript continues after what's already recorded.
        let stamp = try #require(await firstStamp.value)
        #expect(abs(stamp - 2) < 0.05)

        let artifacts = try await capture.stop()
        #expect(abs(try seconds(try #require(artifacts.files[.microphone])) - 3) < 0.05)
        #expect(abs(artifacts.duration - 3) < 0.05)
    }

    @Test func retryDelayBacksOffToThirtySeconds() {
        #expect(ContinuousCapture.retryDelay(afterAttempt: 1) == 0.5)
        #expect(ContinuousCapture.retryDelay(afterAttempt: 2) == 1)
        #expect(ContinuousCapture.retryDelay(afterAttempt: 7) == 30)
        #expect(ContinuousCapture.retryDelay(afterAttempt: 500) == 30)
    }
}
