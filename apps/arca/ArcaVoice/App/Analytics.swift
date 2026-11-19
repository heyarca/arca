import Foundation
import ArcaVoiceKit
#if canImport(PostHog)
import PostHog
#endif

/// Product analytics (PostHog, project "ARCA", US cloud).
///
/// Collects app lifecycle, developer-named screens and content-free funnel events.
enum Analytics {
    /// Write-only client key; safe to ship in the app.
    private static let projectToken = "phc_AeRzY5T5CapK2gokSFNsFHpcXitYcCjjMfGiJwNGS7W5"

    @MainActor static func start() {
        #if DEBUG
        if ProcessInfo.processInfo.arguments.contains("-noAnalytics") { return }
        #endif
        #if canImport(PostHog)
        // `beforeSend` runs before queueing, not before uploading records left
        // by an old app version. A failed purge must not start the SDK.
        guard discardLegacyQueueIfNeeded() else { return }
        let config = PostHogConfig(projectToken: projectToken, host: "https://us.i.posthog.com")
        config.captureApplicationLifecycleEvents = true
        config.captureScreenViews = false
        config.enableSwizzling = false
        config.preloadFeatureFlags = false
        config.errorTrackingConfig.autoCapture = false
        #if os(iOS)
        config.capturePushNotificationSubscriptions = false
        config.capturePushNotificationOpened = false
        config.captureElementInteractions = false
        config.captureSwiftUIElementInteractions = false
        config.sessionReplay = false
        #endif
        PostHogSDK.shared.setup(config)
        #if DEBUG
        PostHogSDK.shared.register(["build": "debug", "edition": ArcaEdition.isBeta ? "beta" : "main"])
        #else
        PostHogSDK.shared.register(["build": "release", "edition": ArcaEdition.isBeta ? "beta" : "main"])
        #endif
        // Every funnel event the app already sends to ARCA Brain goes here too.
        BrainClient.onTrack = { kind in PostHogSDK.shared.capture(kind) }
        identify()
        #endif
    }

    #if canImport(PostHog)
    private static func discardLegacyQueueIfNeeded() -> Bool {
        let defaults = UserDefaults.standard
        let key = "didDiscardLegacyContentAnalyticsQueue"
        guard !defaults.bool(forKey: key) else { return true }
        guard let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first,
              let bundleID = Bundle.main.bundleIdentifier else { return false }
        do {
            try LegacyAnalyticsQueue.discard(in: support.appendingPathComponent(bundleID), projectToken: projectToken)
            defaults.set(true, forKey: key)
            return true
        } catch {
            return false
        }
    }
    #endif

    /// The device id — the same one inside the free-tier grant
    /// (`dev-<id>@arca.device`), so PostHog people join ARCA Cloud's rows.
    @MainActor static func identify() {
        #if canImport(PostHog)
        var props: [String: Any] = ["free_tier": ArcaCloud.isFreeTier]
        if let email = AccountDefaults.string("cloudAccountEmail") { props["email"] = email }
        if let name = UserDefaults.standard.string(forKey: "ownerName"), !name.isEmpty { props["name"] = name }
        PostHogSDK.shared.identify(ArcaCloud.deviceId, userProperties: props)
        #endif
    }

    /// Google sign-in: the same person, now with a name on the dashboard.
    @MainActor static func signedIn(email: String) {
        #if canImport(PostHog)
        PostHogSDK.shared.alias(email)
        identify()
        #endif
    }
}

import SwiftUI

extension View {
    /// Keep sensitive views marked private even while replay is disabled.
    @ViewBuilder func analyticsPrivate() -> some View {
        #if canImport(PostHog) && os(iOS)
        self.postHogMask()
        #else
        self
        #endif
    }

    /// Names the screen for PostHog (SwiftUI screens aren't auto-named).
    @ViewBuilder func analyticsScreen(_ name: String) -> some View {
        #if canImport(PostHog)
        self.postHogScreenView(name)
        #else
        self
        #endif
    }
}
