import CoreML
import CryptoKit
import FluidAudio
import Foundation

package enum NemotronSpans {
    enum Failure: String, Error {
        case checksum, load, inference, untrusted
    }

    package static func separate(
        _ source: AudioSampleSource, directory: URL,
        isolation: isolated (any Actor)? = #isolation, fallback: () async throws -> [Span]
    ) async throws -> [Span] {
        try await withFallback({
            try await infer(source, directory: directory)
        }, fallback: fallback)
    }

    static func withFallback(
        _ operation: () async throws -> [Span],
        isolation: isolated (any Actor)? = #isolation, fallback: () async throws -> [Span]
    ) async throws -> [Span] {
        do {
            return try await operation()
        } catch {
            let reason = (error as? Failure) ?? .inference
            FileHandle.standardError.write(Data("arca-nemotron-fallback:\(reason.rawValue)\n".utf8))
            return try await fallback()
        }
    }

    private static func infer(_ source: AudioSampleSource, directory: URL) async throws -> [Span] {
        let step = 10 * 16_000
        let offsets = stride(from: 0, to: source.sampleCount, by: step)
        func read(at offset: Int) throws -> [Float] {
            var samples = [Float](repeating: 0, count: min(step, source.sampleCount - offset))
            try samples.withUnsafeMutableBufferPointer {
                try source.copySamples(into: $0.baseAddress!, offset: offset, count: $0.count)
            }
            return samples
        }
        // Return actual silence even when the model assets are unavailable.
        guard try offsets.contains(where: { try read(at: $0).contains { $0 != 0 } }) else { return [] }

        guard let config = Nemotron3Config.preset(named: "c128-split-w8a8") else { throw Failure.load }
        do {
            try verifyAssets(in: directory, model: config.modelFileName)
        } catch {
            throw Failure.checksum
        }
        let models: Nemotron3Models
        do {
            models = try await Nemotron3Models.load(config: config, directory: directory,
                                                   computeUnits: .cpuAndNeuralEngine)
        } catch {
            throw Failure.load
        }

        let diarizer = Nemotron3Diarizer(config: config, models: models)
        var activity = VoiceActivity(voices: config.numSpeakers)
        for offset in offsets {
            diarizer.appendAudio(try read(at: offset))
            for chunk in try diarizer.processBufferedAudio() { try activity.add(chunk.probabilities) }
        }
        for chunk in try diarizer.finishStream() { try activity.add(chunk.probabilities) }
        return try activity.finish(durationMs: source.sampleCount / 16)
    }

    static func verifyAssets(in directory: URL, model: String) throws {
        let checksums = try JSONDecoder().decode(
            [String: String].self, from: Data(contentsOf: directory.appendingPathComponent("checksums.json"))
        )
        for name in ["learnable_sil_emb.bin", "pre_encode_proj_t.bin", "\(model)/analytics/coremldata.bin",
                     "\(model)/coremldata.bin", "\(model)/model.mil", "\(model)/weights/weight.bin"] {
            let file = try FileHandle(forReadingFrom: directory.appendingPathComponent(name))
            defer { try? file.close() }
            var hash = SHA256()
            while let block = try file.read(upToCount: 1_048_576), !block.isEmpty {
                hash.update(data: block)
            }
            let actual = hash.finalize().map { String(format: "%02x", $0) }.joined()
            guard actual == checksums[name] else {
                throw Failure.checksum
            }
        }
    }
}

/// Keep speech ranges across Core ML chunks without keeping per-frame predictions.
struct VoiceActivity {
    private var starts: [Int?]
    private var ranges: [[Range<Int>]]
    private var frame = 0

    init(voices: Int) {
        starts = Array(repeating: nil, count: voices)
        ranges = Array(repeating: [], count: voices)
    }

    mutating func add(_ probabilities: [Float]) throws {
        let voices = starts.count
        guard probabilities.count.isMultiple(of: voices), probabilities.allSatisfy(\.isFinite) else {
            throw NemotronSpans.Failure.untrusted
        }
        for start in stride(from: 0, to: probabilities.count - voices + 1, by: voices) {
            for voice in starts.indices {
                if probabilities[start + voice] > 0.5 {
                    if starts[voice] == nil { starts[voice] = frame }
                } else if let first = starts[voice] {
                    ranges[voice].append(first..<frame)
                    starts[voice] = nil
                }
            }
            frame += 1
        }
    }

    mutating func finish(durationMs: Int) throws -> [Span] {
        for voice in starts.indices {
            if let first = starts[voice] { ranges[voice].append(first..<frame) }
        }
        // Match the phone's minimum of one second of speech per voice.
        let spans = ranges
            .filter { $0.reduce(0) { $0 + $1.count } >= 100 }
            .sorted { $0[0].lowerBound < $1[0].lowerBound }
            .enumerated()
            .flatMap { index, ranges in
                ranges.compactMap { range -> Span? in
                    let start = range.lowerBound * 10
                    let end = min(range.upperBound * 10, durationMs)
                    guard end > start else { return nil }
                    return Span(voice: "S\(index + 1)", startMs: start, endMs: end)
                }
            }
            .sorted { $0.startMs < $1.startMs }
        // A saturated model can merge additional speakers into its last available slots.
        guard !spans.isEmpty, Set(spans.map(\.voice)).count < starts.count else {
            throw NemotronSpans.Failure.untrusted
        }
        return spans
    }
}
