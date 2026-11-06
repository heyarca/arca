import Foundation

/// What a live speech-recognition error means for the person holding the mic.
///
/// Every SFSpeechRecognizer failure used to surface as one alert with a
/// Settings button — including the cancel that our own `stopListening()`
/// triggers, which arrived after the message had already been sent. Most of
/// these codes are not problems: they need no words at all.
public enum SpeechErrorKind: Equatable, Sendable {
    /// Nothing to say: the user stopped, or simply didn't speak.
    case silent
    /// The dictation service hiccupped. Worth one automatic retry.
    case transient
    /// The on-device model isn't installed. Retry once on the server.
    case onDeviceUnavailable
    /// Siri & Dictation is off — only the user can fix it, in Settings.
    case permission
    /// Anything else. Say it briefly, without a Settings button.
    case other

    /// Error domains Apple's recognizer reports in. Private but stable since iOS 13.
    static let assistantDomain = "kAFAssistantErrorDomain"
    static let localDomain = "kLSRErrorDomain"
    static let publicDomain = "SFSpeechErrorDomain"

    public static func classify(domain: String, code: Int) -> SpeechErrorKind {
        switch (domain, code) {
        // 1110 no speech detected · 216 / 209 request cancelled (our own
        // stop, or a teardown racing the final result) · 301 local cancel.
        case (assistantDomain, 1110), (assistantDomain, 216), (assistantDomain, 209),
             (localDomain, 301):
            return .silent
        // 1101 / 1107 dictation daemon connection lost, 203 "Retry", 1100
        // "already started" after a too-fast restart, 1700 service busy.
        case (assistantDomain, 1100), (assistantDomain, 1101), (assistantDomain, 1107),
             (assistantDomain, 203), (assistantDomain, 1700):
            return .transient
        // 102: on-device assets missing for this locale.
        case (localDomain, 102):
            return .onDeviceUnavailable
        // 201: Siri & Dictation disabled in Settings.
        case (localDomain, 201):
            return .permission
        // SFSpeechError.Code.internalServiceError / audioReadFailed.
        case (publicDomain, 1), (publicDomain, 2):
            return .transient
        default:
            return .other
        }
    }

    public static func classify(_ error: Error) -> SpeechErrorKind {
        let ns = error as NSError
        return classify(domain: ns.domain, code: ns.code)
    }
}
