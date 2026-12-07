import CoreML
import FluidAudio
import Foundation

@main
struct Diarizer {
    struct Span: Encodable {
        let voice: String
        let startMs: Int
        let endMs: Int
    }

    enum InputError: Error {
        case invalidArguments, invalidParameters
    }

    static func main() async throws {
        let arguments = CommandLine.arguments
        guard arguments.count == 3 else { throw InputError.invalidArguments }
        let directory = URL(fileURLWithPath: arguments[1], isDirectory: true)
        let manager = OfflineDiarizerManager()
        // Initialize from the bundled files ourselves. FluidAudio's prepareModels()
        // can fetch weights on a cache miss and is never called by this helper.
        manager.initialize(models: try load(directory))
        let spans: [Span]
        do {
            let result = try await manager.process(URL(fileURLWithPath: arguments[2]))
            spans = result.segments.compactMap {
                let start = Double($0.startTimeSeconds) * 1000
                let end = Double($0.endTimeSeconds) * 1000
                guard start.isFinite, end.isFinite, start >= 0, end > start, end < Double(Int.max) else { return nil }
                return Span(voice: $0.speakerId, startMs: Int(start.rounded()), endMs: Int(end.rounded()))
            }
        } catch OfflineDiarizationError.noSpeechDetected {
            spans = []
        }
        try FileHandle.standardOutput.write(contentsOf: JSONEncoder().encode(spans))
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
