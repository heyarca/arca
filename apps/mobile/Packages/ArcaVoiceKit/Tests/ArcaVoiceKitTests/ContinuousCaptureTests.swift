import Testing
import Foundation
import AVFoundation
@testable import Capture
import ArcaVoiceCore

/// The rule: only the user's stop ends a recording. A capture that died past
/// every in-place recovery used to close the whole session.
// Serialized: the open-capture registry is process-wide.
@Suite(.serialized) struct ContinuousCaptureTests {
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
        // A part that opened may still bring no sound. Saying that it does is
        // up to the part.
        engine.session(1).healthOut.yield(.capturing)
        try await Task.sleep(for: .milliseconds(50))
        _ = try await capture.stop()
        let events = await seen.value
        #expect(events == [.interrupted(reason: ContinuousCapture.restartReason), .capturing])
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

    /// "다시 붙이는 중" must never bring the mic back after the user's stop:
    /// late retry triggers (app active, route change), a dead-part event from
    /// the old part, or a restart loop mid-backoff all stay closed.
    @Test func reconnectNeverRestartsAfterAnExplicitStop() async throws {
        let dir = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let engine = FakeEngine()
        let gate = AsyncStream<Void>.makeStream()
        // The restart loop parks in its backoff sleep until the test says go.
        let capture = ContinuousCapture(engine: engine, config: config(dir), sleep: { _ in
            for await _ in gate.stream { return }
        })
        try await capture.start()
        engine.failNext(1)
        let firstPart = engine.session(0)
        firstPart.healthOut.yield(.stopped(reason: "route change"))
        await waitUntil { engine.attempts == 2 }   // one failed reconnect, now sleeping

        _ = try await capture.stop()
        let attemptsAtStop = engine.attempts

        gate.continuation.yield()                  // backoff ends after the stop
        await capture.retryNow()                   // app became active / route changed
        firstPart.healthOut.yield(.stopped(reason: "late event"))
        try await Task.sleep(for: .milliseconds(200))
        #expect(engine.attempts == attemptsAtStop)
        #expect(engine.sessionCount == 1)
        gate.continuation.finish()
    }

    /// 11-05: two taps opened two captures; the app kept one, and the other
    /// recorded on after the user's stop. Every open capture is reachable
    /// until it stops, so a sweep can close the one nobody owns.
    @Test func anUnownedCaptureCanStillBeClosed() async throws {
        let dirA = try tempDirectory(), dirB = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: dirA); try? FileManager.default.removeItem(at: dirB) }
        let engine = FakeEngine()
        let before = ContinuousCapture.openCaptures().count
        var lost: ContinuousCapture? = ContinuousCapture(engine: engine, config: config(dirA), sleep: { _ in })
        try await lost!.start()
        let kept = ContinuousCapture(engine: engine, config: config(dirB), sleep: { _ in })
        try await kept.start()
        lost = nil  // the app overwrote its only reference
        #expect(ContinuousCapture.openCaptures().count == before + 2)

        let lostSession = engine.session(0)
        let closed = await ContinuousCapture.stopOthers(keeping: kept)
        #expect(closed == before + 1)
        #expect(ContinuousCapture.openCaptures(except: kept).isEmpty)
        #expect(ContinuousCapture.openCaptures().count == 1)
        // The lost capture's part was really stopped (its stream finished).
        var drained = 0
        for await _ in lostSession.buffers { drained += 1 }
        #expect(drained <= 1)
        _ = try await kept.stop()
        #expect(ContinuousCapture.openCaptures().count == before)
    }

    @Test func stoppingTwiceTearsDownOnce() async throws {
        let dir = try tempDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let engine = FakeEngine()
        let capture = ContinuousCapture(engine: engine, config: config(dir), sleep: { _ in })
        try await capture.start()
        async let a = capture.stop()
        async let b = capture.stop()
        let (first, second) = try await (a, b)
        #expect(first.files == second.files)
        #expect(abs(first.duration - 1) < 0.05)
        #expect(abs(try seconds(try #require(first.files[.microphone])) - 1) < 0.05)
    }

    @Test func retryDelayBacksOffToThirtySeconds() {
        #expect(ContinuousCapture.retryDelay(afterAttempt: 1) == 0.5)
        #expect(ContinuousCapture.retryDelay(afterAttempt: 2) == 1)
        #expect(ContinuousCapture.retryDelay(afterAttempt: 7) == 30)
        #expect(ContinuousCapture.retryDelay(afterAttempt: 500) == 30)
    }
}
