#if os(iOS)
import SwiftUI
import ArcaVoiceKit

/// Secondary destinations remain reachable from Profile.
struct ProfileTabView: View {
    var body: some View {
        NavigationStack {
            List {
                NavigationLink {
                    BrainView().analyticsScreen("메모리").analyticsPrivate().arcaLegacyDark()
                        .navigationTitle(L("메모리", "Memory"))
                } label: {
                    Label(L("메모리", "Memory"), systemImage: "point.3.connected.trianglepath.dotted")
                }
                NavigationLink {
                    SettingsView()
                } label: {
                    Label(L("설정", "Settings"), systemImage: "gearshape")
                }
            }
            .scrollContentBackground(.hidden).background(ArcaTheme.bg)
            .navigationTitle(L("프로필", "Profile"))
        }
    }
}
#endif
