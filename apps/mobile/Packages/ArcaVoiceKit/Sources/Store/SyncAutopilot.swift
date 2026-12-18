import Foundation

/// Decisions the sync setup and audio transfer make on their own, so the
/// person never has to: which repo to use, and when to try a transfer again.
public enum SyncAutopilot {
    /// The repo setup uses without asking, or nil when there is a real choice
    /// to make (only then is the picker shown).
    ///
    /// Order: the repo another device already uses; then a private, writable
    /// repo whose name says Arca; then the only private, writable repo.
    public static func pickRepository(_ repos: [GitHubSyncClient.Repository], expected: String?) -> String? {
        let usable = repos.filter { $0.isPrivate && $0.canPush }
        if let expected, let match = usable.first(where: { $0.id == expected.lowercased() }) {
            return match.fullName
        }
        let arca = usable.filter { $0.fullName.split(separator: "/").last?.lowercased().contains("arca") == true }
        if arca.count == 1 { return arca[0].fullName }
        if arca.isEmpty, usable.count == 1 { return usable[0].fullName }
        return nil
    }

    /// Seconds to wait before attempt `attempt + 1` (attempt is 1-based), or
    /// nil to stop. Errors that waiting can't fix stop at once.
    public static func retryDelay(after error: GitHubSyncError, attempt: Int, maxAttempts: Int = 5) -> TimeInterval? {
        switch error {
        case .tooLarge, .missingFile, .publicRepository, .readOnly, .notFound, .notAvailableInThisBuild:
            return nil
        default:
            guard attempt < maxAttempts else { return nil }
            return min(60, 2 * pow(2, Double(attempt - 1)))
        }
    }
}
