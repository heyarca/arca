import SwiftUI
import WidgetKit

@main
struct ArcaVoiceWidgetsBundle: WidgetBundle {
    var body: some Widget {
        RecordingLiveActivity()
        VitalsWidget()
        NowWidget()
        ArcaTalkControl()
        ArcaRecordControl()
    }
}
