import Foundation

/// Listens to what one engine delivers, and speaks up only when that changes.
///
/// A real microphone never delivers exact zeros — even a muted room has a noise
/// floor — so a run of digitally silent buffers means the device behind the
/// engine isn't a microphone at all: a virtual loopback (BlackHole, Zoom/Teams
/// audio device) nobody is feeding, or an aggregate with no live input. A
/// 66-minute call once recorded 3,993 s of zeros this way and nobody knew until
/// the transcript came back empty.
///
/// Each engine gets its own, so nothing an earlier one did can keep this one
/// quiet. Used on the audio thread only.
final class SoundWatch: @unchecked Sendable {
    enum News: Sendable {
        case sound
        /// Sound arrives, but the disk refuses it.
        case notSaved
        case zeros
    }

    static let silenceGrace: Double = 6
    private static let digitalSilence: Float = 1e-6

    private var silentSeconds: Double = 0
    private var told: News?

    func hear(peak: Float, seconds: Double, saved: Bool) -> News? {
        silentSeconds = peak > Self.digitalSilence ? 0 : silentSeconds + seconds
        let news: News
        if !saved {
            news = .notSaved
        } else if silentSeconds == 0 {
            news = .sound
        } else if silentSeconds >= Self.silenceGrace {
            news = .zeros
        } else {
            return nil
        }
        guard news != told else { return nil }
        told = news
        return news
    }
}
