import SwiftUI

@main
struct ArcaClipApp: App {
    @State private var invocation: RingProfile.Invocation? = {
        #if DEBUG && targetEnvironment(simulator)
        // Xcode uses _XCAppClipURL for a local App Clip experience.
        let raw = ProcessInfo.processInfo.environment["_XCAppClipURL"]
            ?? UserDefaults.standard.string(forKey: "_XCAppClipURL")
        if let raw,
           let url = URL(string: raw) { return RingProfile.min.invocation(url) }
        #endif
        return nil
    }()

    var body: some Scene {
        WindowGroup {
            RingCardView(code: invocation?.code)
                .onContinueUserActivity(NSUserActivityTypeBrowsingWeb) { activity in
                    invocation = activity.webpageURL.flatMap(RingProfile.min.invocation)
                }
        }
    }
}
