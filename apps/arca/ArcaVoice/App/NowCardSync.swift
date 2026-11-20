#if os(iOS)
import WidgetKit
import ArcaVoiceKit

/// Refreshes an existing Cloud identity on activation and background refresh.
@MainActor
enum NowCardSync {
    static func refresh(reset: Bool = false) async {
        guard let store = NowCardStore.shared else { return }
        let token = ArcaCloudAccount.storedToken
        if store.publishToken(token, reset: reset) { reload() }
        guard token != nil else { return }
        if await store.refresh() { reload() }
    }

    static func invalidate() {
        if NowCardStore.shared?.publishToken(nil) == true { reload() }
    }

    private static func reload() {
        WidgetCenter.shared.reloadTimelines(ofKind: NowCardStore.widgetKind)
    }
}
#endif
