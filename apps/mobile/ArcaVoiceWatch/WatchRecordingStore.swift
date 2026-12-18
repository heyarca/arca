import AVFoundation
import Foundation

enum WatchRecordingStore {
    static let bitRate = 48_000
    private static let runID = UUID().uuidString
    private static let metadataName = "started"
    private static let finalizedSuffix = "-sealed.m4a"

    static var directory: URL {
        URL.documentsDirectory
    }

    static func makeSegmentFolder(startedAt: Date) throws -> URL {
        let name = "watch-\(runID)-\(UUID().uuidString)"
        let folder = directory.appendingPathComponent(name, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try String(startedAt.timeIntervalSince1970).write(
            to: folder.appendingPathComponent(metadataName), atomically: true, encoding: .utf8)
        return folder
    }

    static func interruptedFolders() -> [URL] {
        entries(in: directory).filter {
            (try? $0.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory == true
                && $0.lastPathComponent.hasPrefix("watch-")
                && !$0.lastPathComponent.hasPrefix("watch-\(runID)-")
        }
    }

    static func finishSegments(in folder: URL) throws -> (file: URL, duration: TimeInterval, startedAt: Date)? {
        let destination = folder.deletingLastPathComponent()
            .appendingPathComponent(folder.lastPathComponent + finalizedSuffix)
        let manager = FileManager.default
        // A process can die after publishing the assembled file but before cleanup.
        if manager.fileExists(atPath: destination.path) {
            try manager.removeItem(at: folder)
            return nil
        }

        var segments = entries(in: folder)
            .filter { $0.pathExtension == "caf" && $0.lastPathComponent != "open.caf" }
            .sorted { $0.lastPathComponent < $1.lastPathComponent }
        let unsealed = folder.appendingPathComponent("open.caf")
        if let tail = try? AVAudioFile(forReading: unsealed), tail.length > 0 {
            segments.append(unsealed)
        }
        guard let first = segments.first else {
            try manager.removeItem(at: folder)
            return nil
        }

        let rawStart = try? String(contentsOf: folder.appendingPathComponent(metadataName), encoding: .utf8)
        let startedAt = rawStart.flatMap(Double.init).map(Date.init(timeIntervalSince1970:)) ?? createdAt(of: folder)
        let format = try AVAudioFile(forReading: first).processingFormat
        let staging = folder.appendingPathComponent("assembled.m4a")
        let output = try AVAudioFile(forWriting: staging, settings: [
            AVFormatIDKey: kAudioFormatMPEG4AAC,
            AVSampleRateKey: format.sampleRate,
            AVNumberOfChannelsKey: format.channelCount,
            AVEncoderBitRateKey: bitRate,
        ])
        defer { output.close() }
        guard let buffer = AVAudioPCMBuffer(pcmFormat: output.processingFormat, frameCapacity: 8_192) else {
            throw CocoaError(.fileReadCorruptFile)
        }
        var totalFrames: AVAudioFramePosition = 0
        for segment in segments {
            let input = try AVAudioFile(forReading: segment)
            while input.framePosition < input.length {
                try input.read(into: buffer)
                guard buffer.frameLength > 0 else { break }
                try output.write(from: buffer)
                totalFrames += AVAudioFramePosition(buffer.frameLength)
            }
        }
        output.close()
        guard totalFrames > 0 else {
            try manager.removeItem(at: folder)
            return nil
        }
        try manager.setAttributes([.creationDate: startedAt], ofItemAtPath: staging.path)
        try manager.moveItem(at: staging, to: destination)
        try? manager.removeItem(at: folder)
        return (destination, Double(totalFrames) / format.sampleRate, startedAt)
    }

    static func orphanedRecordings() -> [URL] {
        let cutoff = Date.now.addingTimeInterval(-60)
        return entries(in: directory).filter { url in
            guard url.pathExtension == "m4a", url.lastPathComponent.hasPrefix("watch-") else { return false }
            // Older versions wrote straight into the final file. Their grace
            // period remains in place; segmented exports are already sealed.
            if url.lastPathComponent.hasSuffix(finalizedSuffix) { return true }
            let modified = (try? url.resourceValues(forKeys: [.contentModificationDateKey]))?
                .contentModificationDate ?? .distantPast
            return modified < cutoff
        }
    }

    static func createdAt(of url: URL) -> Date {
        (try? url.resourceValues(forKeys: [.creationDateKey]))?.creationDate ?? .now
    }

    static func estimatedDuration(of url: URL) -> TimeInterval {
        if let file = try? AVAudioFile(forReading: url), file.processingFormat.sampleRate > 0 {
            return Double(file.length) / file.processingFormat.sampleRate
        }
        let bytes = (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0
        return Double(bytes) * 8 / Double(bitRate)
    }

    private static func entries(in directory: URL) -> [URL] {
        (try? FileManager.default.contentsOfDirectory(at: directory,
            includingPropertiesForKeys: [.contentModificationDateKey], options: [.skipsHiddenFiles])) ?? []
    }
}
