@preconcurrency import AVFoundation
import Foundation
import NaturalLanguage

// One sentence per process. Killing the process also stops its audio immediately.
struct Line: Decodable { let text: String; let language: String }
final class Speaker: NSObject, AVSpeechSynthesizerDelegate {
    func speechSynthesizer(_ synth: AVSpeechSynthesizer, didStart utterance: AVSpeechUtterance) {
        FileHandle.standardOutput.write(Data("started\n".utf8))
    }
    func speechSynthesizer(_ synth: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        exit(0)
    }
}

let line = try JSONDecoder().decode(Line.self, from: FileHandle.standardInput.readDataToEndOfFile())
let recognizer = NLLanguageRecognizer()
recognizer.processString(line.text)
let detected = recognizer.languageHypotheses(withMaximum: 1).first
let lang = detected.flatMap { $0.value > 0.65 ? $0.key.rawValue : nil } ?? line.language
let locale = Locale(identifier: lang)
let voices = AVSpeechSynthesisVoice.speechVoices().filter {
    Locale(identifier: $0.language).language.languageCode == locale.language.languageCode
}
let utterance = AVSpeechUtterance(string: line.text)
utterance.voice = voices.max { $0.quality.rawValue < $1.quality.rawValue }
    ?? AVSpeechSynthesisVoice(language: line.language)
let speaker = Speaker()
let synthesizer = AVSpeechSynthesizer()
synthesizer.delegate = speaker
synthesizer.speak(utterance)
RunLoop.main.run()
