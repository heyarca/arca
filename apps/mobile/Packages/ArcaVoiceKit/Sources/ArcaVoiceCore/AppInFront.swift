#if os(iOS)
import UIKit
#endif

/// From iOS 27 on, a locked phone refuses the Neural Engine to an app that
/// wasn't signed for it. Work that failed for that reason can go on once the
/// app is back in front. Doing it worse in the meantime would be final.
public enum AppInFront {
    @MainActor public static var isAway: Bool {
        #if os(iOS)
        UIApplication.shared.applicationState == .background
        #else
        false
        #endif
    }

    /// Returns at once when the app is in front.
    /// - Parameter stillWaiting: called every second, for work with a time limit.
    public static func wait(_ stillWaiting: () -> Void = {}) async throws {
        while await isAway {
            stillWaiting()
            try await Task.sleep(for: .seconds(1))
        }
    }
}
