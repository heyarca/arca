import Foundation

public enum LegacyAnalyticsQueue {
    /// PostHog 3.85.2 also migrates older queue paths from the parent bundle
    /// directory during setup. Remove both sets before setup can flush them,
    /// without touching the SDK's identity/opt-out files or other app data.
    public static func discard(in bundleDirectory: URL, projectToken: String) throws {
        let queues = ["posthog.queueFolder.uuid", "posthog.queueFolder", "posthog.queue.plist",
                      "posthog.replayFolder.uuid", "posthog.replayFolder", "posthog.replayBufferFolder",
                      "posthog.logsFolder"]
        for directory in [bundleDirectory, bundleDirectory.appendingPathComponent(projectToken)] {
            for queue in queues {
                do {
                    try FileManager.default.removeItem(at: directory.appendingPathComponent(queue))
                } catch CocoaError.fileNoSuchFile {
                    continue
                }
            }
        }
    }
}
