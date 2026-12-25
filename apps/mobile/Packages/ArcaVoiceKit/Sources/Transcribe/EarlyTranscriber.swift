import AVFoundation
import Foundation
import ArcaVoiceCore

/// The words of a recording's finished parts, written down while it was still
/// running. A small file beside the audio, so it goes with the recording and is
/// still there after a crash. The final pass goes on where it ends; the app
/// removes it when nothing is owed any more.
public struct HeardParts: Codable, Equatable, Sendable {
    public struct Part: Codable, Equatable, Sendable {
        public var duration: TimeInterval
        /// In recording time, with the voices named as in every other part.
        public var segments: [Transcript.Segment]
        public var languageCode: String?
        /// What the second engine heard, if this part was hard to hear.
        public var second: SecondHearing?
    }

    public var parts: [Part] = []

    /// Everything before this was heard.
    public var seconds: TimeInterval { parts.reduce(0) { $0 + $1.duration } }
    var segments: [Transcript.Segment] { parts.flatMap(\.segments) }

    public init(parts: [Part] = []) { self.parts = parts }

    private static func file(in directory: URL, _ channel: CaptureChannel) -> URL {
        directory.appendingPathComponent(".heard-\(channel.rawValue).json")
    }

    /// - Parameter duration: the length of the audio there is now. Parts that
    ///   reach past it belong to another file.
    static func load(from directory: URL, channel: CaptureChannel, fitting duration: TimeInterval) -> HeardParts {
        guard let data = try? Data(contentsOf: file(in: directory, channel)),
              let heard = try? JSONDecoder().decode(HeardParts.self, from: data),
              heard.seconds <= duration + 0.5 else { return HeardParts() }
        return heard
    }

    func save(to directory: URL, channel: CaptureChannel) {
        #if os(iOS)
        let options: Data.WritingOptions = [.atomic, .completeFileProtectionUntilFirstUserAuthentication]
        #else
        let options: Data.WritingOptions = [.atomic]
        #endif
        try? JSONEncoder().encode(self).write(to: Self.file(in: directory, channel), options: options)
    }

    public static func remove(from directory: URL) {
        for channel in CaptureChannel.allCases {
            try? FileManager.default.removeItem(at: file(in: directory, channel))
        }
    }
}

/// Transcribes a recording while it is still running, one five-minute part at a
/// time. When it stops, only the last few minutes are left to do: the wait for
/// the notes no longer grows with the length of the recording.
public actor EarlyTranscriber {
    /// What to ask, and with which names. Nil while the audio must stay on the
    /// device or the cloud can't be used.
    public typealias Engine = @Sendable () async -> (transcriber: OpenAIDiarizedTranscriber, hints: TranscriptHints)?
    public typealias Heard = @Sendable (HeardParts.Part) async -> Void

    private let directory: URL
    private let channel: CaptureChannel
    private let sources: @Sendable () -> [URL]
    private let engine: Engine
    private let heard: Heard?
    private let log: (@Sendable (String) -> Void)?
    private var loop: Task<Void, Never>?
    private var step: Task<Next, Never>?
    private var isEnding = false

    private enum Next { case at(Duration), never }
    private static let notLongEnough: Duration = .seconds(5)
    private static let afterFailure: Duration = .seconds(60)

    /// - Parameter directory: the recording's folder.
    /// - Parameter sources: its audio files in order, asked anew every time.
    /// - Parameter heard: what else can be done with a part as soon as its words
    ///   are there. The next part waits for it.
    public init(directory: URL, channel: CaptureChannel, sources: @escaping @Sendable () -> [URL],
                log: (@Sendable (String) -> Void)? = nil, heard: Heard? = nil, engine: @escaping Engine) {
        self.directory = directory
        self.channel = channel
        self.sources = sources
        self.log = log
        self.heard = heard
        self.engine = engine
    }

    public func start() {
        guard loop == nil, !isEnding else { return }
        loop = Task {
            while !isEnding {
                // A task of its own: ending the loop doesn't throw away a part
                // that is on its way back.
                let step = Task { await hearNext() }
                self.step = step
                let next = await step.value
                self.step = nil
                guard case .at(let delay) = next else { return }
                try? await Task.sleep(for: delay)
            }
        }
    }

    /// The recording is about to stop: no new part is begun.
    public func end() {
        isEnding = true
        loop?.cancel()
    }

    /// The recording has stopped. A part that was sent already is waited for:
    /// asking again would cost its minutes twice.
    public func finish(within limit: Duration = .seconds(45)) async {
        end()
        guard let step else { return }
        let watchdog = Task {
            try await Task.sleep(for: limit)
            step.cancel()
        }
        _ = await step.value
        watchdog.cancel()
    }

    /// The recording is being deleted.
    public func cancel() {
        end()
        step?.cancel()
    }

    private func hearNext() async -> Next {
        guard let (transcriber, hints) = await engine() else { return .at(Self.afterFailure) }
        guard !isEnding else { return .never }
        let files = sources()
        let length = files.reduce(0) { $0 + SpeechChunker.duration(of: $1) }
        var heard = HeardParts.load(from: directory, channel: channel, fitting: length)
        do {
            // Kept under the recording's own name, as the final pass keeps it.
            let file = directory.appendingPathComponent("\(channel.rawValue).caf")
            let part = try await TranscriptionProgress.$recording.withValue(file) { [heard] in
                try await transcriber.next(in: files, channel: channel, hints: hints, after: heard)
            }
            guard let part else { return .at(Self.notLongEnough) }
            heard.parts.append(part)
            heard.save(to: directory, channel: channel)
            log?("early: \(Int(heard.seconds))s of \(channel.rawValue) are written down")
            // Once it stops, the transcript comes first.
            if !isEnding { await self.heard?(part) }
            // A resumed recording can have more than one waiting.
            return .at(.zero)
        } catch let error as OpenAITranscriptionError where !error.isTransient {
            // The month's minutes, a refused key: the final pass says so.
            log?("early: stopped, \(error.localizedDescription)")
            return .never
        } catch {
            log?("early: \(error.localizedDescription)")
            return .at(Self.afterFailure)
        }
    }
}
