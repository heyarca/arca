import CoreML
import FluidAudio
import Foundation
import SpeakerTurns

@main
struct Diarizer {
    enum InputError: Error {
        case invalidArguments, invalidParameters
    }

    private struct Timings: Decodable {
        let turns: [[Int]]
        let changes: [[Int]]
        let remote: Bool?
    }

    static func main() async throws {
        let arguments = CommandLine.arguments
        let useTurns = arguments.count == 4 && arguments[3] == "--turns"
        guard arguments.count == 3 || useTurns else { throw InputError.invalidArguments }
        let directory = URL(fileURLWithPath: arguments[1], isDirectory: true)
        if arguments[2] == "--live" {
            let (_, manager, _) = try communityModels(directory)
            // One newline-delimited request per caption update. Keep the
            // compiled models warm only while this recording is open.
            var tracks = [TurnRefinement.Memory(), TurnRefinement.Memory()]
            while let line = readLine() {
                guard line.utf8.count <= 5_200_000 else { throw InputError.invalidArguments }
                let request = try JSONDecoder().decode(Live.self, from: Data(line.utf8))
                let track = request.track ?? 0
                guard tracks.indices.contains(track), request.turns.count <= 40 else { throw InputError.invalidArguments }
                // Keep both channel histories and the loaded models when a
                // single window cannot produce embeddings.
                let ids = (try? await identify(request, manager: manager, memory: &tracks[track]))
                    ?? [String?](repeating: nil, count: request.turns.count)
                var output = try JSONEncoder().encode(ids)
                output.append(10)
                try FileHandle.standardOutput.write(contentsOf: output)
            }
            return
        }
        let timing: Timings
        if useTurns {
            let data = FileHandle.standardInput.readDataToEndOfFile()
            if let structured = try? JSONDecoder().decode(Timings.self, from: data) {
                timing = structured
            } else {
                timing = Timings(turns: try JSONDecoder().decode([[Int]].self, from: data), changes: [], remote: nil)
            }
        } else {
            timing = Timings(turns: [], changes: [], remote: nil)
        }
        let (source, _) = try AudioSourceFactory().makeDiskBackedSource(
            from: URL(fileURLWithPath: arguments[2]), targetSampleRate: 16_000
        )
        defer { source.cleanup() }
        let spans = try await NemotronSpans.separate(
            source, directory: directory.appendingPathComponent("nemotron", isDirectory: true)
        ) {
            let (config, manager, models) = try communityModels(directory)
            return try await separate(source, timing: timing, manager: manager, config: config, models: models)
        }
        try FileHandle.standardOutput.write(contentsOf: JSONEncoder().encode(spans))
    }

    private static func communityModels(
        _ directory: URL
    ) throws -> (OfflineDiarizerConfig, OfflineDiarizerManager, OfflineDiarizerModels) {
        var config = OfflineDiarizerConfig(minSegmentDuration: 0.25)
        config.zeroVoteReembed = .init(enabled: true, minDurationSeconds: 0.3)
        let manager = OfflineDiarizerManager(config: config)
        // Initialize from bundled files. prepareModels() can download on a cache miss.
        let models = try load(directory)
        manager.initialize(models: models)
        return (config, manager, models)
    }

    private struct Live: Decodable {
        let pcm: Data
        let turns: [[Int]]
        let track: Int?
        let offset: Int?
        let numbers: [Int?]?
    }

    private static func identify(
        _ request: Live, manager: OfflineDiarizerManager, memory: inout TurnRefinement.Memory
    ) async throws -> [String?] {
        guard request.pcm.count <= 32_000 * 120, request.pcm.count.isMultiple(of: 2) else {
            throw InputError.invalidArguments
        }
        let samples = request.pcm.withUnsafeBytes { bytes in
            stride(from: 0, to: bytes.count, by: 2).map { offset in
                Float(Int16(littleEndian: bytes.loadUnaligned(fromByteOffset: offset, as: Int16.self))) / 32768
            }
        }
        let duration = samples.count / 16
        let usable = request.turns.indices.filter { i in
            let row = request.turns[i]
            guard row.count == 2, row[0] >= 0, row[1] <= duration, row[1] > row[0],
                  row[1] - row[0] >= 500 else { return false }
            return samples[row[0] * 16 ..< row[1] * 16].contains { $0 != 0 }
        }
        var ids = [String?](repeating: nil, count: request.turns.count)
        if usable.count >= 2 {
            let ranges = usable.map { i in
                Double(request.turns[i][0]) / 1000 ..< Double(request.turns[i][1]) / 1000
            }
            let vectors = try await manager.embedSpans(audioSource: ArrayAudioSampleSource(samples: samples), spans: ranges)
            let rows = usable.map { request.turns[$0] }
            var labels = TurnRefinement.live(vectors, rows: rows)
            if let numbers = request.numbers, numbers.count == request.turns.count, let offset = request.offset {
                labels = memory.match(labels, vectors: vectors, rows: rows, numbers: usable.map { numbers[$0] }, offset: offset)
            }
            for (index, name) in zip(usable, labels) { ids[index] = name }
        }
        return ids
    }

    private static func separate(
        _ source: AudioSampleSource, timing: Timings, manager: OfflineDiarizerManager,
        config: OfflineDiarizerConfig, models: OfflineDiarizerModels
    ) async throws -> [Span] {
        do {
            let prepared = try await manager.prepare(audioSource: source)
            let rows = timing.turns
            guard !rows.isEmpty else { return try intervals(manager.cluster(prepared)) }
            // Only clustering is repeated. Both passes share the exact same
            // audio segmentation, embeddings and bundled model instance.
            func cluster(_ fb: Double, threshold: Double = 0.6) throws -> [Span] {
                var settings = config
                settings.Fb = fb
                settings.clusteringThreshold = threshold
                let pass = OfflineDiarizerManager(config: settings)
                pass.initialize(models: models)
                return try intervals(pass.cluster(prepared))
            }
            let duration = source.sampleCount / 16
            let primary = Pass(try cluster(0.54), rows: rows, duration: duration)
            var selected = primary
            var fallback: Pass?
            if let reason = TurnRefinement.alternative(for: primary.turns) {
                let revised: [Span]?
                switch reason {
                case .singleVoice: revised = try? cluster(0.44, threshold: 0.48)
                case .dominant: revised = try? cluster(0.32)
                case .conservative: revised = try? intervals(manager.cluster(prepared))
                }
                if let revised {
                    let next = Pass(revised, rows: rows, duration: duration)
                    if reason == .conservative {
                        if next.count < primary.count && next.turns.count * 10 >= primary.turns.count * 9 {
                            selected = next
                        }
                    } else if TurnRefinement.moreSupportedVoices(in: next.turns, than: primary.turns) {
                        selected = next
                        fallback = primary
                    }
                }
            }
            let refined = try? await refine(selected, fallback: fallback, source: source, manager: manager, timing: timing)
            return refined ?? (fallback ?? selected).spans
        } catch OfflineDiarizationError.noSpeechDetected {
            return []
        }
    }

    static func intervals(_ result: DiarizationResult) -> [Span] {
        result.segments.compactMap {
            let start = Double($0.startTimeSeconds) * 1000
            let end = Double($0.endTimeSeconds) * 1000
            guard start.isFinite, end.isFinite, start >= 0, end > start, end < Double(Int.max) else { return nil }
            return Span(voice: $0.speakerId, startMs: Int(start.rounded()), endMs: Int(end.rounded()))
        }
    }

    private struct Pass {
        let spans: [Span]
        let turns: [Span]
        let ties: [TurnRefinement.Tie]
        let usable: [Int]
        let count: Int

        init(_ spans: [Span], rows: [[Int]], duration: Int) {
            var ties = [TurnRefinement.Tie]()
            let turns = TurnRefinement.candidates(rows, spans: spans, durationMs: duration, ties: &ties)
            self.spans = spans
            self.turns = turns
            self.ties = ties
            count = Set(turns.map(\.voice)).count
            usable = turns.indices.filter { (500...15_000).contains(turns[$0].endMs - turns[$0].startMs) }
        }

        var ranges: [Range<Int>] {
            usable.map { turns[$0].startMs ..< turns[$0].endMs } + ties.map { $0.startMs ..< $0.endMs }
        }
    }

    private static func refine(
        _ selected: Pass, fallback: Pass?,
        source: AudioSampleSource, manager: OfflineDiarizerManager, timing: Timings
    ) async throws -> [Span] {
        let duration = source.sampleCount / 16
        func eligible(_ pass: Pass) -> Bool {
            // A single microphone can change register. A whole remote
            // meeting can also arrive as one system track.
            pass.usable.count >= 4 && (pass.count > 1 || (duration <= 45_000 && pass.turns.count <= 16)
                || (timing.remote == true && pass.turns.count <= 40))
        }
        guard eligible(selected) else { return (fallback ?? selected).spans }
        // Both passes use identical transcript boundaries, even when a
        // time tie in one becomes a clear turn in the other. Embed once.
        var ranges = selected.ranges
        if let fallback {
            let seen = Set(ranges)
            ranges += fallback.ranges.filter { !seen.contains($0) }
        }
        let seconds = ranges.map { Double($0.lowerBound) / 1000 ..< Double($0.upperBound) / 1000 }
        let all = try await manager.embedSpans(audioSource: source, spans: seconds)
        guard all.count == ranges.count else { return (fallback ?? selected).spans }
        var pass = selected
        var vectors = Array(all.prefix(pass.usable.count))
        var undecided = Array(all.dropFirst(pass.usable.count).prefix(pass.ties.count))
        if let fallback {
            let labels = selected.usable.map { selected.turns[$0].voice }
            if Set(labels).count != selected.count || !TurnRefinement.consistentSplit(labels, vectors: vectors) {
                guard eligible(fallback) else { return fallback.spans }
                let byRange = Dictionary(uniqueKeysWithValues: zip(ranges, all))
                let original = fallback.ranges.compactMap { byRange[$0] }
                pass = fallback
                vectors = Array(original.prefix(pass.usable.count))
                undecided = Array(original.dropFirst(pass.usable.count))
            }
        }
        let turns = pass.usable.map { pass.turns[$0] }
        let short = duration <= 45_000 && pass.turns.count <= 16
        let labels = TurnRefinement.classify(
            turns.map(\.voice), vectors: vectors, short: short && turns.count == pass.turns.count,
            turns: turns, changes: timing.changes
        )
        if pass.count == 1 && !short && Set(labels.filter { !$0.isEmpty }).count < 2 { return pass.spans }
        var result = pass.turns
        for (index, label) in zip(pass.usable, labels) {
            result[index] = Span(voice: label, startMs: pass.turns[index].startMs, endMs: pass.turns[index].endMs)
        }
        result += TurnRefinement.resolve(pass.ties, vectors: undecided, labels: labels, references: vectors)
        return result.filter { !$0.voice.isEmpty }.sorted { $0.startMs < $1.startMs }
    }

    private static func load(_ directory: URL) throws -> OfflineDiarizerModels {
        func model(_ name: String, _ units: MLComputeUnits = .all) throws -> MLModel {
            let configuration = MLModelConfiguration()
            configuration.computeUnits = units
            return try MLModel(contentsOf: directory.appendingPathComponent(name + ".mlmodelc"),
                               configuration: configuration)
        }
        struct Parameters: Decodable {
            struct Tensor: Decodable { let data_base64: String }
            let tensors: [String: Tensor]
        }
        let params = try JSONDecoder().decode(Parameters.self, from:
            Data(contentsOf: directory.appendingPathComponent("plda-parameters.json")))
        guard let encoded = params.tensors["psi"]?.data_base64,
              let bytes = Data(base64Encoded: encoded),
              bytes.count == 128 * MemoryLayout<UInt32>.size else { throw InputError.invalidParameters }
        let psi = bytes.withUnsafeBytes { data in
            stride(from: 0, to: data.count, by: 4).map { offset in
                Double(Float(bitPattern: UInt32(littleEndian: data.loadUnaligned(fromByteOffset: offset, as: UInt32.self))))
            }
        }
        return try OfflineDiarizerModels(
            segmentationModel: model("Segmentation"), fbankModel: model("FBank", .cpuOnly),
            embeddingModel: model("Embedding"), pldaRhoModel: model("PldaRho"),
            pldaPsi: psi, compilationDuration: 0
        )
    }
}
