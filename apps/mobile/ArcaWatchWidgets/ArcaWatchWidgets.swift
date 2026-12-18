import AppIntents
import SwiftUI
import WidgetKit

@main
struct ArcaWatchWidgets: WidgetBundle {
    var body: some Widget {
        WatchRecordingWidget()
        WatchRecordingControl()
    }
}

private struct RecordingEntry: TimelineEntry {
    let date: Date
    let startedAt: Date?
}

private struct RecordingProvider: TimelineProvider {
    func placeholder(in context: Context) -> RecordingEntry {
        RecordingEntry(date: .now, startedAt: nil)
    }

    func getSnapshot(in context: Context, completion: @escaping (RecordingEntry) -> Void) {
        completion(RecordingEntry(date: .now, startedAt: WatchRecordingStatus.startedAt))
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<RecordingEntry>) -> Void) {
        getSnapshot(in: context) { completion(Timeline(entries: [$0], policy: .never)) }
    }
}

private struct WatchRecordingWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: WatchRecordingStatus.widgetKind, provider: RecordingProvider()) { entry in
            RecordingWidgetView(entry: entry)
                .containerBackground(.fill.tertiary, for: .widget)
                .widgetURL(WatchRecordingStatus.url)
        }
        .configurationDisplayName("Arca Recording")
        .description("See your recording time and open Arca.")
        .supportedFamilies([.accessoryRectangular, .accessoryCircular])
    }
}

private struct RecordingWidgetView: View {
    let entry: RecordingEntry
    @Environment(\.widgetFamily) private var family

    var body: some View {
        if family == .accessoryCircular {
            ZStack {
                AccessoryWidgetBackground()
                Image(systemName: entry.startedAt == nil ? "mic.fill" : "waveform")
                    .widgetAccentable()
            }
            .accessibilityLabel(entry.startedAt == nil ? Text("Arca Recording") : Text("Recording"))
        } else {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    if let startedAt = entry.startedAt {
                        Text("Recording").font(.headline).widgetAccentable()
                        Text(startedAt, style: .timer).monospacedDigit()
                    } else {
                        Text("Arca Recording").font(.headline)
                    }
                }
                Spacer(minLength: 0)
                Button(intent: ToggleWatchRecording()) {
                    Image(systemName: entry.startedAt == nil ? "mic.fill" : "stop.fill")
                }
                .accessibilityLabel(entry.startedAt == nil ? Text("Start Recording") : Text("Stop Recording"))
            }
        }
    }
}

private struct WatchRecordingControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: WatchRecordingStatus.controlKind) {
            ControlWidgetButton(action: ToggleWatchRecording()) {
                Label("Arca Recording", systemImage: "mic.fill")
            }
        }
        .displayName("Arca Recording")
        .description("Start or stop an Arca recording.")
    }
}
