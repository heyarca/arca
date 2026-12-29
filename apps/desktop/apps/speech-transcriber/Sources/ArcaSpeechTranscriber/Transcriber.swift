import CohereMetal
import Foundation
import Metal
import TranscriberCore

/// Speech to timed words on this Mac's GPU. It reads the model folder and the audio it is given and never downloads.
@main
struct Transcriber {
    private struct Reply: Encodable {
        let words: [TimedWord]
        var language: String?
    }

    static func main() {
        let arguments = Array(CommandLine.arguments.dropFirst())
        if arguments == ["--supported"] { exit(supported() ? 0 : 1) }
        guard (2...3).contains(arguments.count) else {
            stop("Usage: arca-speech-transcriber --supported | MODEL (WAV | --live) [LANGUAGE]", code: 2)
        }
        let language = arguments.count == 3 ? arguments[2] : "auto"
        guard language == "auto" || ModelLanguages.cover([language]) else {
            stop("Unsupported speech language", code: 2)
        }
        do {
            let engine = try Engine(folder: URL(fileURLWithPath: arguments[0], isDirectory: true))
            guard arguments[1] == "--live" else {
                let words = try transcribe(AudioLoader.load16kMono(path: arguments[1]), engine, language: language)
                return try answer(Reply(words: words))
            }
            try FileHandle.standardOutput.write(contentsOf: Data("ready\n".utf8))
            for window in SpeechWindows(input: STDIN_FILENO) {
                let words = try transcribe(window, engine, language: language)
                let spoken = language == "auto" ? ModelLanguages.spoken(in: words.map(\.text).joined()) : language
                try answer(Reply(words: words, language: spoken))
            }
        } catch {
            // An error that leaves main would end in a trap and a crash report.
            stop(error.localizedDescription, code: 1)
        }
    }

    private static func answer(_ reply: Reply) throws {
        try FileHandle.standardOutput.write(contentsOf: JSONEncoder().encode(reply) + Data("\n".utf8))
    }

    private static func stop(_ message: String, code: Int32) -> Never {
        FileHandle.standardError.write(Data((message + "\n").utf8))
        exit(code)
    }

    /// macOS 26 on an M3 or later, with a language the model knows and its GPU code in place.
    private static func supported() -> Bool {
        guard #available(macOS 26, *), let device = MTLCreateSystemDefaultDevice(), device.supportsFamily(.apple9),
              ModelLanguages.cover(Locale.preferredLanguages) else { return false }
        // SwiftPM looks here first and then in the folder it was built in. Only the first exists on a customer's Mac.
        let shaders = Bundle.main.bundleURL.appendingPathComponent("cohere-metal_CohereMetal.bundle")
        return ["Kernels", "Alignment"].allSatisfy {
            FileManager.default.isReadableFile(atPath: shaders.appendingPathComponent($0 + ".metal").path)
        }
    }

    private static func transcribe(_ recorded: [Float], _ engine: Engine, language: String) throws -> [TimedWord] {
        // The engine skips whatever stays under -60 dBFS. Raise a faint recording first; the text does not depend on the level.
        let peak = recorded.reduce(0) { max($0, abs($1)) }
        let audio = peak > 0 && peak < 0.1 ? recorded.map { $0 * (0.5 / peak) } : recorded
        let result = try engine.transcribe(audio, mode: .clean, language: language, timestamps: true)
        let timed = result.words.map { TimedWord($0.text, $0.start, $0.end) }
        return TimedText.complete(result.text, timed: timed, duration: Double(audio.count) / 16000).flatMap { word in
            let parts = TimedText.sentences(in: word.text)
            guard parts.count > 1 else { return [word] }
            // Time the sentences of an unspaced word by aligning them again with spaces between them.
            let from = min(max(Int(word.start * 16000), 0), audio.count)
            let clip = Array(audio[from..<min(max(Int(word.end * 16000), from), audio.count)])
            let aligned = (try? engine.align(clip, text: parts.joined(separator: " "), language: language).words) ?? []
            return TimedText.split(word, into: parts, times: aligned.map { (word.start + $0.start, word.start + $0.end) })
        }
    }
}
