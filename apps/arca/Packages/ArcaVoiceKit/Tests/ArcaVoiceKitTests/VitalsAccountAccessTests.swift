import Testing
import Vitals

@Suite struct VitalsAccountAccessTests {
    @Test func blocksLaunchAccountsApprovedRepositoryWhenAnotherAccountIsSelected() {
        let access = VitalsAccountAccess(launchAccountId: "account-a", selectedAccountId: "account-b")
        let repository = "account-a:fixture/repo"
        #expect(!access.isCurrentAccount)
        #expect(!access.permitsRelay(requestScope: repository, configuredScope: repository, consent: repository))
    }

    @Test func accountSwitchInvalidatesPermissionForPendingWrites() {
        let repository = "account-a:fixture/repo"
        let before = VitalsAccountAccess(launchAccountId: "account-a", selectedAccountId: "account-a")
        #expect(before.permitsRelay(requestScope: repository, configuredScope: repository, consent: repository))
        // The read can return after a switch. A fresh check with the same
        // consent and request rejects applying or exporting the result.
        let after = VitalsAccountAccess(launchAccountId: "account-a", selectedAccountId: "account-b")
        #expect(!after.permitsRelay(requestScope: repository, configuredScope: repository, consent: repository))
    }

    @Test func unsetConsentOrChangedRepositoryCannotStartSync() {
        let access = VitalsAccountAccess(launchAccountId: "account-a", selectedAccountId: "account-a")
        let original = "account-a:fixture/repo"
        let replacement = "account-a:fixture/replacement"
        #expect(access.isCurrentAccount)
        #expect(!access.permitsRelay(requestScope: original, configuredScope: original, consent: nil))
        #expect(!access.permitsRelay(requestScope: original, configuredScope: original, consent: ""))
        #expect(!access.permitsRelay(requestScope: original, configuredScope: replacement, consent: original))
        #expect(!access.permitsRelay(requestScope: replacement, configuredScope: replacement, consent: original))
    }
}
