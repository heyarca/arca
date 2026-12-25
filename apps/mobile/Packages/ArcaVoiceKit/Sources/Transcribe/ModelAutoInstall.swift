import Foundation

/// Gets a model without anyone pressing a button for it. What comes with the
/// phone does the work until it is here, so nothing waits.
///
/// Asked every time the app is opened: that covers a new install, an update
/// and the retry after a download that failed or was cut off.
public struct ModelAutoInstall {
    private let declinedKey: String
    private let defaults: UserDefaults
    private let isInstalled: () -> Bool

    /// The speaker model, which both engines need.
    public static func speakers(_ defaults: UserDefaults = .standard) -> Self {
        Self(declinedKey: "speakerModelDeclined", defaults: defaults) { SpeakerModel.installed }
    }

    /// The transcriber of the free engine, for somebody who picked that.
    public static func nano(_ defaults: UserDefaults = .standard) -> Self {
        Self(declinedKey: "nanoModelDeclined", defaults: defaults) { CohereModel.nano.installed }
    }

    init(declinedKey: String, defaults: UserDefaults, isInstalled: @escaping () -> Bool) {
        self.declinedKey = declinedKey
        self.defaults = defaults
        self.isInstalled = isInstalled
    }

    /// The files belong to the phone, not to an account, and so does this.
    /// Somebody who removed the model, or stopped it on its way, doesn't get
    /// it again until they ask.
    public var declined: Bool {
        get { defaults.bool(forKey: declinedKey) }
        nonmutating set {
            if newValue { defaults.set(true, forKey: declinedKey) } else { defaults.removeObject(forKey: declinedKey) }
        }
    }

    public func isDue(isRecording: Bool) -> Bool { !isRecording && !declined && !isInstalled() }
}
