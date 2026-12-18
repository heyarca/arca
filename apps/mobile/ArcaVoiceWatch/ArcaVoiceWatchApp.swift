import SwiftUI

@main
struct ArcaVoiceWatchApp: App {
    @State private var path: [WatchPage] = []

    init() {
        WatchSync.shared.activate()
        WatchSync.shared.loadLatestVitals()
    }

    var body: some Scene {
        WindowGroup {
            NavigationStack(path: $path) {
                FaceRecordView()
                    .navigationDestination(for: WatchPage.self) { page in
                        switch page {
                        case .recent: SummaryListView()
                        case .today: TodoListView()
                        case .settings: WatchSettingsView()
                        }
                    }
            }
            .tint(.accentColor)
            .task { WatchRecorder.shared.refreshStatus() }
            .onOpenURL { url in
                guard url.scheme == "arca-watch", url.host == "record" else { return }
                path.removeAll()
            }
        }
    }
}

enum WatchPage: Hashable {
    case recent, today, settings
}

extension Color {
    static var petOrnamentInk: Color { .accentColor }
}

extension Font {
    static func watchBrand(_ size: CGFloat, relativeTo style: Font.TextStyle) -> Font {
        .custom(WatchLanguage.isKorean ? "Pretendard-SemiBold" : "Satoshi-Medium",
                size: size, relativeTo: style)
    }
}
