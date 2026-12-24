import Foundation

/// Gets the speaker model without anyone asking for it. The built-in diarizer
/// does the work until it is here, so nothing waits and nothing is reported.
///
/// Called every time the app is opened: that covers a new install, an update
/// and the retry after a download that failed or was cut off.
public struct SpeakerAutoInstall {
    static let declinedKey = "speakerModelDeclined"
    private let defaults: UserDefaults
    private let isInstalled: () -> Bool

    public init(defaults: UserDefaults = .standard) {
        self.init(defaults: defaults, isInstalled: { SpeakerModel.installed })
    }

    init(defaults: UserDefaults, isInstalled: @escaping () -> Bool) {
        self.defaults = defaults
        self.isInstalled = isInstalled
    }

    /// The files belong to the phone, not to an account, and so does this.
    /// Somebody who removed the model, or stopped it on its way, doesn't get
    /// it again until they ask.
    public var declined: Bool {
        get { defaults.bool(forKey: Self.declinedKey) }
        nonmutating set {
            if newValue { defaults.set(true, forKey: Self.declinedKey) } else { defaults.removeObject(forKey: Self.declinedKey) }
        }
    }

    public func isDue(isRecording: Bool) -> Bool { !isRecording && !declined && !isInstalled() }
}
