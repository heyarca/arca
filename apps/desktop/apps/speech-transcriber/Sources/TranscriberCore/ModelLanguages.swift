import Foundation

/// The languages of Cohere Transcribe 2.0 Nano.
public enum ModelLanguages {
    private static let codes: Set = ["ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh"]

    /// Whether the model knows every language in a list like `Locale.preferredLanguages`.
    /// In any other language it writes words nobody said and gives no sign of it.
    public static func cover(_ preferred: [String]) -> Bool {
        preferred.allSatisfy { codes.contains(Locale.Language(identifier: $0).languageCode?.identifier ?? "") }
    }
}
