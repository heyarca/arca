import Foundation
import NaturalLanguage

/// The languages of Cohere Transcribe 2.0 Nano.
public enum ModelLanguages {
    private static let codes: Set = ["ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh"]

    public static func knows(_ code: String) -> Bool { codes.contains(code) }

    /// Whether the model knows every language in a list like `Locale.preferredLanguages`.
    /// In any other language it writes words nobody said and gives no sign of it.
    public static func cover(_ preferred: [String]) -> Bool {
        preferred.allSatisfy { codes.contains(Locale.Language(identifier: $0).languageCode?.identifier ?? "") }
    }

    /// The language of a transcript, judged by its words because the engine does not report one.
    /// Empty when a word or two do not settle it.
    public static func spoken(in text: String) -> String {
        let recognizer = NLLanguageRecognizer()
        recognizer.languageConstraints = codes.subtracting(["zh"]).map { NLLanguage($0) } + [.simplifiedChinese, .traditionalChinese]
        recognizer.processString(text)
        guard let (language, confidence) = recognizer.languageHypotheses(withMaximum: 1).first, confidence > 0.65 else { return "" }
        return Locale.Language(identifier: language.rawValue).languageCode?.identifier ?? ""
    }
}
