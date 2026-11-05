import SwiftUI
import WidgetKit
import ActivityKit
import AppIntents
import ArcaVoiceKit

/// ARCA's quiet presence in the Dynamic Island: a companion and elapsed time,
/// with explicit stop controls and interruption notices when needed.
/// This is the iPhone analog of the Mac notch agent.
/// The views themselves live in LiveActivityViews.swift.
struct RecordingLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: RecordingActivityAttributes.self) { context in
            LockScreenActivityView(look: context.state.look(stale: context.isStale))
                .activityBackgroundTint(Color.black.opacity(0.85))
        } dynamicIsland: { context in
            let look = context.state.look(stale: context.isStale)
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    CompanionGlyph(pose: look.restingPose)
                        .frame(width: 44, height: 44)
                        .padding(.leading, 4)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    IslandExpandedTrailing(look: look)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    IslandExpandedBottom(look: look)
                }
            } compactLeading: {
                CompanionGlyph(pose: look.restingPose)
                    .frame(width: 22, height: 22)
            } compactTrailing: {
                IslandCompactTrailing(look: look)
            } minimal: {
                CompanionGlyph(pose: look.restingPose)
                    .frame(width: 18, height: 18)
            }
            .keylineTint(look.isRecording ? .white.opacity(0.5) : ArcaTint.orange)
        }
    }
}

private extension RecordingActivityAttributes.ContentState {
    func look(stale: Bool) -> ActivityLook {
        ActivityLook(isRecording: isRecording, isPaused: isPaused, startedAt: startedAt,
                     detail: detail, pose: pose, isStale: stale)
    }
}
