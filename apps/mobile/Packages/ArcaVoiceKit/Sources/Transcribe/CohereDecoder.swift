import ArcaVoiceCore
import Foundation
import Metal
import Synchronization
import class CohereMetal.Engine
import enum CohereMetal.EngineError
#if os(iOS)
import os
import UIKit
#endif

public enum CohereModel: String, CaseIterable, Sendable {
    case nano, full

    public var weightsSize: Int { self == .nano ? 359_977_728 : 2_192_146_432 }

    public var supported: Bool {
        #if targetEnvironment(simulator)
        return false
        #else
        if self == .nano { return NanoDecoder.available }
        guard #available(iOS 26, macOS 26, *), let gpu = MTLCreateSystemDefaultDevice() else { return false }
        return gpu.supportsFamily(.apple9) && gpu.maxBufferLength >= weightsSize
        #endif
    }

    func canStart(available: Int, thermal: ProcessInfo.ThermalState) -> Bool {
        thermal != .serious && thermal != .critical && available > weightsSize + 512 * 1_024 * 1_024
    }
}

/// A resignation permanently invalidates old work, even after a quick unlock.
/// The mutex covers command submission only, never GPU completion.
final class CohereActivity: Sendable {
    private let state = Mutex((active: true, generation: UInt64(0)))

    @MainActor private static let foreground: CohereActivity = {
        let activity = CohereActivity()
        #if os(iOS)
        // The notification center and this singleton live for the entire process.
        let center = NotificationCenter.default
        for name in [UIApplication.willResignActiveNotification, UIApplication.didEnterBackgroundNotification] {
            _ = center.addObserver(forName: name, object: nil, queue: nil) { _ in activity.setActive(false) }
        }
        _ = center.addObserver(forName: UIApplication.didBecomeActiveNotification,
                               object: nil, queue: nil) { _ in activity.setActive(true) }
        #endif
        return activity
    }()

    func setActive(_ active: Bool) {
        state.withLock {
            if !active { $0.generation &+= 1 }
            $0.active = active
        }
    }

    struct Ticket: Sendable {
        fileprivate let owner: CohereActivity
        let generation: UInt64

        func submit(_ action: () -> Void) throws {
            try owner.state.withLock { state in
                guard state.active && state.generation == generation else {
                    throw CohereDecoder.Unavailable.inactive
                }
                action()
            }
        }

        func check() throws { try submit {} }
    }

    func ticket() throws -> Ticket {
        try state.withLock {
            guard $0.active else { throw CohereDecoder.Unavailable.inactive }
            return Ticket(owner: self, generation: $0.generation)
        }
    }

    @MainActor static func current(allowed: @MainActor @Sendable () -> Bool) throws -> Ticket {
        let activity = foreground
        guard allowed() else { throw CohereDecoder.Unavailable.inactive }
        return try activity.ticket()
    }
}

/// One GPU owner for the large model; Nano goes on to `NanoDecoder`. No
/// inference runs on the audio or main thread.
public actor CohereDecoder {
    public static let shared = CohereDecoder()
    public enum Unavailable: Error { case unsupported, resources, inactive }
    private var engine: Engine?
    private var activeFolder: URL?
    private var generation: UInt64?
    private var expiry: Task<Void, Never>?

    private func releaseWhenIdle() {
        expiry?.cancel()
        expiry = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(20)) } catch { return }
            await self?.unloadIfIdle()
        }
    }

    private func unloadIfIdle() {
        // A newer request can cancel this timer while it waits for the actor.
        if !Task.isCancelled { unload() }
    }

    public func unload() {
        expiry?.cancel()
        expiry = nil
        engine = nil
        activeFolder = nil
        generation = nil
    }

    private func load(_ model: CohereModel, from folder: URL, ticket: CohereActivity.Ticket) throws -> Engine {
        try Task.checkCancellation()
        try ticket.check()
        // Inspect free memory only after dropping the previous model.
        if activeFolder != folder || generation != ticket.generation { unload() }
        let heat = ProcessInfo.processInfo.thermalState
        #if os(iOS)
        let available = Int(os_proc_available_memory())
        #else
        let available = Int.max
        #endif
        guard available > 384 * 1_024 * 1_024, heat != .critical, heat != .serious else {
            unload()
            throw Unavailable.resources
        }
        if let engine { return engine }
        guard model.supported else { throw Unavailable.unsupported }
        guard model.canStart(available: available, thermal: heat) else { throw Unavailable.resources }
        let loaded = try Engine(folder: folder, submission: { try ticket.submit($0) })
        try ticket.check()
        generation = ticket.generation
        activeFolder = folder
        engine = loaded
        return loaded
    }

    public func prepare(_ model: CohereModel, from folder: URL,
                        allowed: @MainActor @Sendable () -> Bool) async throws {
        if model == .nano { return try await NanoDecoder.shared.prepare(from: folder) }
        let ticket = try await CohereActivity.current(allowed: allowed)
        _ = try load(model, from: folder, ticket: ticket)
        releaseWhenIdle()
    }

    func decode(_ input: [Float], language: String, model: CohereModel, folder: URL, timed: Bool = false,
                allowed: @MainActor @Sendable () -> Bool) async throws -> CohereReply {
        if model == .nano {
            return try await NanoDecoder.shared.decode(input, language: language, folder: folder, timed: timed)
        }
        let ticket: CohereActivity.Ticket
        do {
            ticket = try await CohereActivity.current(allowed: allowed)
        } catch {
            unload()
            throw error
        }
        do {
            let engine = try load(model, from: folder, ticket: ticket)
            defer { releaseWhenIdle() }
            let result = try autoreleasepool {
                // Chinese and Japanese have no word times, and a download
                // from before the app asked for them lacks a file.
                let timed = timed && !["zh", "ja"].contains(language) && CohereModel.timesWords(in: folder)
                let reply = try engine.transcribe(input, mode: .verbatim, language: language, timestamps: timed)
                return CohereReply(text: reply.text, words: reply.words.map {
                    SpokenWord(text: $0.text, start: $0.start, end: $0.end)
                })
            }
            try Task.checkCancellation()
            try ticket.check()
            return result
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            unload()
            // A command already in flight may report a driver error after a lock.
            try ticket.check()
            if case EngineError.allocationFailed = error { throw Unavailable.resources }
            if let gpuError = error as? MTLCommandBufferError, gpuError.code == .outOfMemory {
                throw Unavailable.resources
            }
            throw error
        }
    }
}

extension CohereTranscriber {
    public init(model: CohereModel, folder: URL, language: String, resumedOffset: Double = 0,
                previewPaused: @escaping @Sendable (Bool) -> Void = { _ in },
                allowed: @escaping @MainActor @Sendable () -> Bool) {
        self.init(language: language, resumedOffset: resumedOffset, previewPaused: previewPaused) { samples, code, timed in
            try await CohereDecoder.shared.decode(samples, language: code, model: model, folder: folder,
                                                  timed: timed, allowed: allowed)
        }
    }
}
