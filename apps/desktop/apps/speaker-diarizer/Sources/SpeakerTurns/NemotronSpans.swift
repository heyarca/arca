import CoreML
import CryptoKit
import FluidAudio
import Foundation

package enum NemotronSpans {
    package static func separate(
        _ source: AudioSampleSource, directory: URL,
        isolation: isolated (any Actor)? = #isolation, fallback: () async throws -> [Span]
    ) async throws -> [Span] {
        do {
            return try await infer(source, directory: directory)
        } catch {
            FileHandle.standardError.write(Data("Nemotron failed; using Community-1: \(error)\n".utf8))
            return try await fallback()
        }
    }

    private static func infer(_ source: AudioSampleSource, directory: URL) async throws -> [Span] {
        let preset = "c128-split-w8a8"
        guard let config = Nemotron3Config.preset(named: preset) else {
            throw Nemotron3Error.modelLoadFailed(preset)
        }
        try verifyAssets(in: directory, model: config.modelFileName)
        let models = try await Nemotron3Models.load(config: config, directory: directory,
                                                     computeUnits: .cpuAndNeuralEngine)
        let diarizer = Nemotron3Diarizer(config: config, models: models)
        var activity = VoiceActivity(voices: config.numSpeakers)
        var audible = false
        let step = 10 * 16_000
        for offset in stride(from: 0, to: source.sampleCount, by: step) {
            var samples = [Float](repeating: 0, count: min(step, source.sampleCount - offset))
            try samples.withUnsafeMutableBufferPointer {
                try source.copySamples(into: $0.baseAddress!, offset: offset, count: $0.count)
            }
            audible = audible || samples.contains { $0 != 0 }
            diarizer.appendAudio(samples)
            for chunk in try diarizer.processBufferedAudio() { activity.add(chunk.probabilities) }
        }
        guard audible else { return [] }
        for chunk in try diarizer.finishStream() { activity.add(chunk.probabilities) }
        return activity.finish(durationMs: source.sampleCount / 16)
    }

    private static func verifyAssets(in directory: URL, model: String) throws {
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
                throw Nemotron3Error.modelLoadFailed("Checksum mismatch for \(name)")
            }
        }
    }
}

/// Keep speech ranges across Core ML chunks without keeping per-frame predictions.
private struct VoiceActivity {
    private var starts: [Int?]
    private var ranges: [[Range<Int>]]
    private var frame = 0

    init(voices: Int) {
        starts = Array(repeating: nil, count: voices)
        ranges = Array(repeating: [], count: voices)
    }

    mutating func add(_ probabilities: [Float]) {
        let voices = starts.count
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

    mutating func finish(durationMs: Int) -> [Span] {
        for voice in starts.indices {
            if let first = starts[voice] { ranges[voice].append(first..<frame) }
        }
        // Match the phone's minimum of one second of speech per voice.
        return ranges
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
    }
}
