import Foundation
import AVFoundation
import ArcaVoiceCore

/// A recording whose capture had to restart (the mic stayed dead past every
/// in-place recovery, or the app was killed and resumed it) keeps going as
/// *parts* inside the same session directory: the first part writes
/// `<channel>.caf` at the top level as always, every later one writes into
/// `part-N/`. `consolidate` folds the parts back onto the top-level file so
/// everything downstream — final pass, playback, orphan recovery — still sees
/// one file per channel.
public enum RecordingParts {
    static let prefix = "part-"

    /// Where the next part of a recording in `directory` should write: the
    /// directory itself while it holds no audio, otherwise the next `part-N`.
    public static func nextPartDirectory(in directory: URL) -> URL {
        let parts = partDirectories(in: directory)
        if parts.isEmpty && recordingFiles(in: directory).isEmpty { return directory }
        let next = (parts.last.map(index(of:)) ?? 0) + 1
        return directory.appendingPathComponent("\(prefix)\(next)", isDirectory: true)
    }

    /// Seconds already recorded across the top-level file and every part — the
    /// offset a resumed recording's transcript continues from.
    public static func recordedDuration(in directory: URL, channel: CaptureChannel = .microphone) -> TimeInterval {
        files(in: directory, channel: channel).reduce(0) { $0 + AudioFinalizer.duration(of: $1) }
    }

    /// One channel's files so far, in the order `consolidate` joins them.
    public static func files(in directory: URL, channel: CaptureChannel) -> [URL] {
        ([directory] + partDirectories(in: directory))
            .map { $0.appendingPathComponent("\(channel.rawValue).\(AudioFinalizer.recordingExtension)") }
            .filter { FileManager.default.fileExists(atPath: $0.path) }
    }

    /// `part-N` subdirectories in numeric order.
    static func partDirectories(in directory: URL) -> [URL] {
        let contents = (try? FileManager.default.contentsOfDirectory(
            at: directory, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])) ?? []
        return contents
            .filter { $0.lastPathComponent.hasPrefix(prefix) && index(of: $0) > 0 }
            .sorted { index(of: $0) < index(of: $1) }
    }

    private static func index(of part: URL) -> Int {
        Int(part.lastPathComponent.dropFirst(prefix.count)) ?? 0
    }

    private static func recordingFiles(in directory: URL) -> [URL] {
        ((try? FileManager.default.contentsOfDirectory(
            at: directory, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])) ?? [])
            .filter(AudioFinalizer.isRecordingFile)
    }

    /// Appends every part, in order, onto the top-level `<channel>.caf` and
    /// deletes the parts. Returns the top-level recording file per channel.
    /// Without parts nothing is rewritten.
    ///
    /// The merged file is written beside the original and swapped in only once
    /// complete, so a kill mid-merge leaves the original and the parts intact
    /// and the next call simply does it again.
    // ponytail: a kill in the instant between the swap and deleting the part
    // directories would append those parts a second time on the next call;
    // add a merge marker if that ever shows up in a trace.
    @discardableResult
    public static func consolidate(directory: URL) -> [CaptureChannel: URL] {
        let parts = partDirectories(in: directory)
        var channels = Set<String>()
        for dir in [directory] + parts {
            for file in recordingFiles(in: dir) {
                channels.insert(file.deletingPathExtension().lastPathComponent)
            }
        }
        var result: [CaptureChannel: URL] = [:]
        var mergedAll = true
        for name in channels.sorted() {
            let top = directory.appendingPathComponent("\(name).\(AudioFinalizer.recordingExtension)")
            let sources = ([top] + parts.map { $0.appendingPathComponent(top.lastPathComponent) })
                .filter { FileManager.default.fileExists(atPath: $0.path) }
            let channel = CaptureChannel(rawValue: name) ?? .mixed
            guard sources != [top] else {
                result[channel] = top
                continue
            }
            do {
                try merge(sources, into: top)
                result[channel] = top
            } catch {
                mergedAll = false
                CaptureTrace.log("parts: merging \(name) failed — \(error)")
                if FileManager.default.fileExists(atPath: top.path) { result[channel] = top }
            }
        }
        // Parts go only once every channel made it onto the top-level file;
        // otherwise they stay for the next attempt.
        if mergedAll {
            for part in parts { try? FileManager.default.removeItem(at: part) }
        }
        if !parts.isEmpty {
            CaptureTrace.log("parts: consolidated \(parts.count) restart part(s), merged=\(mergedAll)")
        }
        return result
    }

    private static func merge(_ sources: [URL], into destination: URL) throws {
        let partial = destination.deletingLastPathComponent()
            .appendingPathComponent(".\(destination.lastPathComponent).merging")
        try? FileManager.default.removeItem(at: partial)
        do {
            let output = try AVAudioFile(forWriting: partial, settings: ChannelWriter.fileSettings,
                                         commonFormat: .pcmFormatFloat32, interleaved: false)
            let converter = BufferConverter()
            for source in sources {
                AudioFinalizer.repairTruncatedTail(source)
                // A part that died before its first sample can't be opened, and
                // holds nothing to lose.
                guard let input = try? AVAudioFile(forReading: source), input.length > 0,
                      let buffer = AVAudioPCMBuffer(pcmFormat: input.processingFormat, frameCapacity: 16_384)
                else { continue }
                while input.framePosition < input.length {
                    try input.read(into: buffer, frameCount: 16_384)
                    guard buffer.frameLength > 0 else { break }
                    try output.write(from: try converter.convert(buffer, to: output.processingFormat))
                }
            }
            output.close()
            if FileManager.default.fileExists(atPath: destination.path) {
                _ = try FileManager.default.replaceItemAt(destination, withItemAt: partial)
            } else {
                try FileManager.default.moveItem(at: partial, to: destination)
            }
        } catch {
            try? FileManager.default.removeItem(at: partial)
            throw error
        }
    }
}
