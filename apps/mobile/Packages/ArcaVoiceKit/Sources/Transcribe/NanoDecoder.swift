import ArcaVoiceCore
import CoreML
import FluidAudio
import Foundation
#if os(iOS)
import os
#endif

/// Cohere Nano on the Neural Engine. iOS keeps the graphics processor for the
/// app in front, so a model that runs there stops when the phone locks, and
/// only the newest phones are fast enough for it. This one needs neither.
actor NanoDecoder {
    static let shared = NanoDecoder()

    private let pipeline = CoherePipeline()
    private var loaded: (folder: URL, models: Task<CoherePipeline.LoadedModels, Error>)?
    private var working = 0
    private var expiry: Task<Void, Never>?

    static var available: Bool {
        MLComputeDevice.allComputeDevices.contains { if case .neuralEngine = $0 { true } else { false } }
    }

    private func models(in folder: URL) async throws -> CoherePipeline.LoadedModels {
        try Task.checkCancellation()
        let heat = ProcessInfo.processInfo.thermalState
        #if os(iOS)
        let memory = Int(os_proc_available_memory())
        #else
        let memory = Int.max
        #endif
        if loaded?.folder != folder { unload() }
        guard heat != .serious, heat != .critical,
              loaded != nil || CohereModel.nano.canStart(available: memory, thermal: heat) else {
            throw CohereDecoder.Unavailable.resources
        }
        if let loaded { return try await loaded.models.value }
        let task = Task {
            // The word times default to the graphics processor. On the main one
            // they come out the same. The text itself must not run there: its
            // half-precision numbers overflow and Korean turns into noise.
            try await CoherePipeline.loadModels(
                encoderDir: folder, decoderDir: folder, vocabDir: folder, model: .transcribe2Nano,
                decoderVariant: .v4, computeUnits: .cpuAndNeuralEngine, alignmentComputeUnits: .cpuOnly)
        }
        loaded = (folder, task)
        do {
            return try await task.value
        } catch {
            if loaded?.models == task { loaded = nil }
            throw error
        }
    }

    func prepare(from folder: URL) async throws {
        _ = try await models(in: folder)
        rest()
    }

    func unload() {
        expiry?.cancel()
        expiry = nil
        loaded = nil
    }

    private func rest() {
        expiry?.cancel()
        guard working == 0 else { return }
        expiry = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(60)) } catch { return }
            await self?.unloadIfIdle()
        }
    }

    private func unloadIfIdle() {
        if !Task.isCancelled, working == 0 { unload() }
    }

    /// - Parameter timed: only a saved file asks for word times. It can wait
    ///   for the app when the locked phone refuses the work. Captions can't.
    func decode(_ samples: [Float], language: String, folder: URL, timed: Bool) async throws -> CohereReply {
        while true {
            do {
                return try await listen(samples, language: language, folder: folder, timed: timed)
            } catch CohereDecoder.Unavailable.inactive where timed {
                try await AppInFront.wait()
            }
        }
    }

    private func listen(_ samples: [Float], language: String, folder: URL, timed: Bool) async throws -> CohereReply {
        guard samples.count >= 1_600 else { return CohereReply(text: "") }
        working += 1
        defer {
            working -= 1
            rest()
        }
        do {
            var models = try await models(in: folder)
            // Chinese and Japanese are timed by the character, not by the word.
            if !timed || ["zh", "ja"].contains(language) { models = models.withoutWordTimes }
            // An unknown code, "auto" for one, lets the model tell the language.
            let reply = try await pipeline.transcribe(audio: samples, models: models,
                                                      language: CohereAsrConfig.Language(rawValue: language),
                                                      transcriptMode: .verbatim)
            try Task.checkCancellation()
            if reply.cappedWindows > 0, await AppInFront.isAway { throw CohereDecoder.Unavailable.inactive }
            return CohereReply(text: reply.text, words: (reply.wordTimings ?? []).map {
                SpokenWord(text: $0.word, start: $0.startTime, end: $0.endTime)
            })
        } catch {
            if error is CancellationError || Task.isCancelled { throw CancellationError() }
            if error is CohereDecoder.Unavailable { throw error }
            unload()
            // iOS 27 refuses the Neural Engine to a locked phone unless the app
            // was signed for it. That says nothing about the model.
            if await AppInFront.isAway { throw CohereDecoder.Unavailable.inactive }
            throw error
        }
    }
}

private extension CoherePipeline.LoadedModels {
    var withoutWordTimes: Self {
        Self(encoder: encoder, decoder: decoder, vocabulary: vocabulary, decoderVariant: decoderVariant,
             cacheLength: cacheLength, cacheDataType: cacheDataType, encoderComputeUnits: encoderComputeUnits,
             decoderComputeUnits: decoderComputeUnits, model: model, numDecoderLayers: numDecoderLayers,
             numKVHeads: numKVHeads, headDim: headDim, crossKV: crossKV)
    }
}
