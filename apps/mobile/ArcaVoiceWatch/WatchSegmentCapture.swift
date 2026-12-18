@preconcurrency import AVFoundation
import Foundation
import os

/// The tap is the only audio source. Rotating output files never stops the
/// audio session or drops the buffer at a segment boundary.
final class WatchSegmentCapture {
    let folder: URL
    private let engine = AVAudioEngine()
    private let writer: OSAllocatedUnfairLock<SegmentWriter>

    init(startedAt: Date, onFailure: @escaping @Sendable () -> Void) throws {
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else { throw CocoaError(.fileWriteUnknown) }
        let folder = try WatchRecordingStore.makeSegmentFolder(startedAt: startedAt)
        self.folder = folder
        let writer = OSAllocatedUnfairLock(initialState: SegmentWriter(folder: folder))
        self.writer = writer

        input.installTap(onBus: 0, bufferSize: 4096, format: format) { buffer, _ in
            let failed = writer.withLock { $0.append(buffer) }
            if failed { onFailure() }
        }
        do {
            try engine.start()
        } catch {
            input.removeTap(onBus: 0)
            try? FileManager.default.removeItem(at: folder)
            throw error
        }
    }

    func stop() {
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        writer.withLock { $0.stop() }
    }

    private struct SegmentWriter: Sendable {
        let folder: URL
        var file: AVAudioFile?
        var frames: AVAudioFramePosition = 0
        var index = 0
        var stopped = false

        mutating func append(_ buffer: AVAudioPCMBuffer) -> Bool {
            guard !stopped, buffer.frameLength > 0 else { return false }
            do {
                if file == nil {
                    var settings = buffer.format.settings
                    settings[AVLinearPCMBitDepthKey] = 16
                    settings[AVLinearPCMIsFloatKey] = false
                    settings[AVLinearPCMIsNonInterleaved] = false
                    file = try AVAudioFile(forWriting: folder.appendingPathComponent("open.caf"),
                                           settings: settings,
                                           commonFormat: buffer.format.commonFormat,
                                           interleaved: buffer.format.isInterleaved)
                }
                try file?.write(from: buffer)
                frames += AVAudioFramePosition(buffer.frameLength)
                if Double(frames) >= buffer.format.sampleRate * 10 {
                    try seal()
                }
                return false
            } catch {
                NSLog("[ArcaVoice] watch: segment write failed: %@", error.localizedDescription)
                stop()
                return true
            }
        }

        mutating func stop() {
            stopped = true
            do { try seal() }
            catch { NSLog("[ArcaVoice] watch: segment close failed: %@", error.localizedDescription) }
        }

        private mutating func seal() throws {
            guard let file else { return }
            file.close()
            self.file = nil
            let destination = folder.appendingPathComponent(String(format: "%08d.caf", index))
            try FileManager.default.moveItem(at: file.url, to: destination)
            NSLog("[ArcaVoice] watch: sealed segment %d (%lld frames)", index, frames)
            frames = 0
            index += 1
        }
    }
}
