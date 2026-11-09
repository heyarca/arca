#if os(iOS)
import Foundation
import WidgetKit
import ArcaVoiceKit

/// Keeps the Now widget fed: on app open/foreground and on every BGAppRefresh
/// wake, fetch the ranked card from ARCA Cloud, store it in the App Group and
/// reload the widget only when the card actually changed.
enum NowCardSync {
    @MainActor static func refresh() async {
        guard let token = await ArcaCloudAccount.linkCode() else { return }
        NowCardStore.publishToken(token)
        let before = NowCardStore.read()
        if case .card(let card) = await NowCardStore.fetch(token: token), card != before {
            WidgetCenter.shared.reloadTimelines(ofKind: NowCardStore.widgetKind)
        }
    }
}
#endif
