#if os(iOS)
import AppIntents
import SwiftUI
import WidgetKit

/// Shows up as "Arca와 대화" under Settings › Action Button › Controls, in
/// Control Center and on the Lock Screen. Opens the app straight into the
/// live voice turn (`arca://talk`, handled by RootView.onOpenURL).
struct ArcaTalkControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "com.thezone.arca.voice.talk") {
            ControlWidgetButton(action: OpenURLIntent(URL(string: "arca://talk")!)) {
                Label("Arca와 대화", systemImage: "waveform")
            }
        }
        .displayName("Arca와 대화")
        .description("눌러서 바로 Arca와 말해요.")
    }
}
#endif
