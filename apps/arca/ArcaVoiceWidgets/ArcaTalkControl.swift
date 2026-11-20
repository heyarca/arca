#if os(iOS)
import AppIntents
import SwiftUI
import WidgetKit

/// Shows up as "Arca와 대화" under Settings › Action Button › Controls, in
/// Control Center and on the Lock Screen. One spoken turn without opening the
/// app (`ArcaTalkIntent`); the app comes forward only if iOS refuses the
/// microphone in the background.
struct ArcaTalkControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "com.thezone.arca.voice.talk") {
            ControlWidgetButton(action: ArcaTalkIntent()) {
                Label("Arca와 대화", systemImage: "bubble.left.fill")
            }
        }
        .displayName("Arca와 대화")
        .description("눌러서 앱을 열지 않고 Arca와 말해요.")
    }
}

/// "Arca Record" for the Action Button and Control Center: press to start a
/// recording without opening the app, press again to stop.
struct ArcaRecordControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "com.thezone.arca.voice.record") {
            ControlWidgetButton(action: ArcaRecordIntent()) {
                Label("Arca Record", systemImage: "mic.fill")
            }
        }
        .displayName("Arca Record")
        .description("눌러서 녹음을 시작하고, 다시 누르면 멈춰요.")
    }
}
#endif
