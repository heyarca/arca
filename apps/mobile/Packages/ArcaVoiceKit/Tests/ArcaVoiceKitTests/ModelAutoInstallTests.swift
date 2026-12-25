import Foundation
import Testing
@testable import Transcribe

/// One phone: what is on its disk, what it remembers, and whether the
/// download can get through.
@Suite struct ModelAutoInstallTests {
    private final class Phone {
        let suite = "arca-speakers-\(UUID().uuidString)"
        let defaults: UserDefaults
        var hasModel = false
        var network: Error?
        var downloads = 0

        init() { defaults = UserDefaults(suiteName: suite)! }
        deinit { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }

        // A new value each time, like a new launch.
        var policy: ModelAutoInstall {
            ModelAutoInstall(declinedKey: "modelDeclined", defaults: defaults) { [unowned self] in hasModel }
        }

        func open(recording: Bool = false) {
            guard policy.isDue(isRecording: recording) else { return }
            downloads += 1
            hasModel = network == nil
        }
    }

    @Test func aNewInstallGetsItOnce() {
        let phone = Phone()
        phone.open()
        phone.open()
        #expect(phone.hasModel)
        #expect(phone.downloads == 1)
    }

    @Test func anUpdateGetsItToo() {
        let phone = Phone()
        phone.defaults.set(true, forKey: "onboarded")
        phone.defaults.set("nano", forKey: "localTranscriptionModel")
        phone.open()
        #expect(phone.hasModel)
    }

    @Test func aPhoneThatHasItDownloadsNothing() {
        let phone = Phone()
        phone.hasModel = true
        phone.open()
        #expect(phone.downloads == 0)
    }

    @Test(arguments: [URLError.Code.notConnectedToInternet, .networkConnectionLost, .dataNotAllowed])
    func aFailedDownloadIsTriedAgainOnTheNextOpen(_ code: URLError.Code) {
        let phone = Phone()
        phone.network = URLError(code)
        phone.open()
        #expect(!phone.hasModel)
        #expect(!phone.policy.declined)
        phone.network = nil
        phone.open()
        #expect(phone.hasModel)
        #expect(phone.downloads == 2)
    }

    @Test func aRecordingComesFirst() {
        let phone = Phone()
        phone.open(recording: true)
        #expect(phone.downloads == 0)
        phone.open()
        #expect(phone.hasModel)
    }

    @Test func aRemovedModelStaysAwayUntilAskedFor() {
        let phone = Phone()
        phone.open()
        phone.hasModel = false
        phone.policy.declined = true
        phone.open()
        phone.open()
        #expect(phone.downloads == 1)
        // They got it back in Settings, and lost the files some other way.
        phone.policy.declined = false
        phone.open()
        #expect(phone.hasModel)
    }

    /// Whoever stops the big download still gets the speaker model, and one
    /// refused before there were two stays refused.
    @Test func eachModelRemembersItsOwnRefusal() {
        let phone = Phone()
        ModelAutoInstall.nano(phone.defaults).declined = true
        #expect(!ModelAutoInstall.speakers(phone.defaults).declined)
        ModelAutoInstall.nano(phone.defaults).declined = false
        phone.defaults.set(true, forKey: "speakerModelDeclined")
        #expect(ModelAutoInstall.speakers(phone.defaults).declined)
        #expect(!ModelAutoInstall.nano(phone.defaults).declined)
    }
}
