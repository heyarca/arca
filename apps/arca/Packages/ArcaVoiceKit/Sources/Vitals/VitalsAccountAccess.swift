/// Health belongs to the account whose stores are open, not to a newly selected account.
public struct VitalsAccountAccess {
    private let launchAccountId: String
    private let selectedAccountId: String

    public init(launchAccountId: String, selectedAccountId: String) {
        self.launchAccountId = launchAccountId
        self.selectedAccountId = selectedAccountId
    }

    public var isCurrentAccount: Bool { launchAccountId == selectedAccountId }

    public func permitsRelay(requestScope: String, configuredScope: String?, consent: String?) -> Bool {
        isCurrentAccount && !requestScope.isEmpty && requestScope == configuredScope && requestScope == consent
    }
}
