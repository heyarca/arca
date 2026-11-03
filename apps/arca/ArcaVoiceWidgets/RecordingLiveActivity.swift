import SwiftUI
import WidgetKit
import ActivityKit
import AppIntents
import ArcaVoiceKit

/// ARCA's quiet presence in the Dynamic Island: a companion and elapsed time,
/// with explicit stop controls and interruption notices when needed.
/// This is the iPhone analog of the Mac notch agent.
struct RecordingLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: RecordingActivityAttributes.self) { context in
            // Lock Screen / banner presentation.
            HStack(spacing: 12) {
                CompanionGlyph(pose: context.state.restingPose)
                    .frame(width: 34, height: 34)
                VStack(alignment: .leading, spacing: 1) {
                    Text(context.state.isRecording ? context.attributes.title : "ARCA")
                        .font(.headline)
                        .lineLimit(1)
                    if context.state.isRecording {
                        if context.state.isPaused {
                            Text(WidgetCopy.pick("잠시 멈췄어요. 다시 잇는 중이에요", "Paused. Reconnecting"))
                                .font(.caption)
                                .lineLimit(1)
                                .foregroundStyle(.orange)
                        }
                    } else {
                        Text(context.state.detail ?? Pose.caption(context.state.pose) ?? WidgetCopy.pick("누르면 녹음해요", "Tap to record"))
                            .font(.caption)
                            .lineLimit(1)
                            .foregroundStyle(Color(red: 1.0, green: 0.478, blue: 0.102))
                    }
                }
                Spacer()
                if context.state.isRecording {
                    Text(context.state.startedAt, style: .timer)
                        .font(.system(.title3, design: .monospaced))
                        .frame(width: 66)
                    Button(intent: ArcaToggleRecordingIntent()) {
                        Image(systemName: "stop.fill")
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(.white.opacity(0.85))
                            .frame(width: 30, height: 30)
                            .background(.white.opacity(0.12), in: Circle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(WidgetCopy.pick("녹음 끝내기", "Stop recording"))
                } else {
                    Button(intent: ArcaToggleRecordingIntent()) {
                        Image(systemName: "mic.fill")
                            .font(.system(size: 15, weight: .bold))
                            .foregroundStyle(.white)
                            .frame(width: 36, height: 36)
                            .background(Color(red: 1.0, green: 0.478, blue: 0.102).opacity(0.4), in: Circle())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding()
            .activityBackgroundTint(Color.black.opacity(0.85))
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    CompanionGlyph(pose: context.state.restingPose)
                        .frame(width: 44, height: 44)
                        .padding(.leading, 4)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    if context.state.isRecording {
                        Text(context.state.startedAt, style: .timer)
                            .font(.system(.title3, design: .monospaced))
                            .foregroundStyle(.white)
                            .frame(width: 64)
                    } else {
                        Button(intent: ArcaToggleRecordingIntent()) {
                            Label("Record", systemImage: "mic.fill")
                                .font(.caption.weight(.bold))
                                .foregroundStyle(.white)
                                .padding(.horizontal, 10).padding(.vertical, 6)
                                .background(Color(red: 1.0, green: 0.478, blue: 0.102).opacity(0.45), in: Capsule())
                        }
                        .buttonStyle(.plain)
                    }
                }
                DynamicIslandExpandedRegion(.bottom) {
                    HStack(spacing: 6) {
                        if context.state.isRecording {
                            if context.state.isPaused {
                                Label(WidgetCopy.pick("녹음이 잠시 멈췄어요. 다시 잇는 중이에요", "Recording paused. Reconnecting"),
                                      systemImage: "pause.circle")
                                    .font(.caption)
                                    .foregroundStyle(.orange)
                            }
                            Spacer()
                            Button(intent: ArcaToggleRecordingIntent()) {
                                Image(systemName: "stop.fill")
                                    .font(.system(size: 12, weight: .bold))
                                    .foregroundStyle(.white)
                                    .frame(width: 28, height: 28)
                                    .background(.white.opacity(0.12), in: Circle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(WidgetCopy.pick("녹음 끝내기", "Stop recording"))
                        } else {
                            Image(systemName: context.state.detail == nil ? Pose.symbol(context.state.pose) : "brain.head.profile")
                                .foregroundStyle(Color(red: 1.0, green: 0.478, blue: 0.102))
                                .symbolEffect(.pulse, isActive: context.state.detail != nil)
                            Text(context.state.detail ?? Pose.caption(context.state.pose) ?? WidgetCopy.pick("누르면 녹음해요", "Tap to record"))
                                .font(.caption)
                                .lineLimit(1)
                                .foregroundStyle(.white.opacity(0.85))
                            Spacer()
                            Link(destination: URL(string: "arca://talk")!) {
                                Label("Talk", systemImage: "waveform.and.mic")
                                    .font(.caption.weight(.bold))
                                    .foregroundStyle(.white)
                                    .padding(.horizontal, 10).padding(.vertical, 6)
                                    .background(.white.opacity(0.16), in: Capsule())
                            }
                        }
                    }
                    .padding(.top, 2)
                }
            } compactLeading: {
                CompanionGlyph(pose: context.state.restingPose)
                    .frame(width: 22, height: 22)
            } compactTrailing: {
                if context.state.isRecording {
                    Text(context.state.startedAt, style: .timer)
                        .font(.system(.caption, design: .monospaced))
                        .foregroundStyle(.white.opacity(0.75))
                        .frame(width: 44)
                } else {
                    Image(systemName: context.state.detail == nil ? Pose.symbol(context.state.pose) : "brain.head.profile")
                        .font(.system(size: 11, weight: .bold))
                        .contentTransition(.symbolEffect(.replace))
                        .symbolEffect(.pulse, isActive: context.state.detail != nil)
                        .foregroundStyle(Color(red: 1.0, green: 0.478, blue: 0.102))
                }
            } minimal: {
                CompanionGlyph(pose: context.state.restingPose)
                    .frame(width: 18, height: 18)
            }
            .keylineTint(context.state.isRecording ? .white.opacity(0.5) : Color(red: 1.0, green: 0.478, blue: 0.102))
        }
    }
}

/// The same jelly companion as the app, rendered statically for WidgetKit.
/// Resting activity props remain informative without a perpetual animation clock.
private struct CompanionGlyph: View {
    var pose: String? = nil

    var body: some View {
        Image("WidgetPet")
            .resizable()
            .scaledToFit()
            .rotationEffect(.degrees(pose == "music" ? 9 : pose == "sleep" ? -10 : pose == "stretch" ? -5 : 0))
            .overlay(alignment: .bottomTrailing) {
                if let pose {
                    Image(systemName: Pose.symbol(pose))
                        .font(.system(size: 7, weight: .black))
                        .foregroundStyle(.white)
                        .padding(1.6)
                        .background(Circle().fill(Color(red: 1.0, green: 0.478, blue: 0.102)))
                        .offset(x: 1, y: 2)
                        .id(pose)
                }
            }
            .accessibilityHidden(true)
    }
}

/// The island's resting activities — the iPhone side of the Mac notch life loop.
enum Pose {
    static func caption(_ pose: String?) -> String? {
        switch pose {
        case "meal": return WidgetCopy.pick("밥 먹는 중이에요", "Having a meal")
        case "code": return WidgetCopy.pick("코딩하는 중이에요", "Coding")
        case "tv": return WidgetCopy.pick("TV 보는 중이에요", "Watching TV")
        case "music": return WidgetCopy.pick("음악 듣는 중이에요", "Listening to music")
        case "stretch": return WidgetCopy.pick("스트레칭하는 중이에요", "Stretching")
        case "sleep": return WidgetCopy.pick("조는 중이에요", "Dozing off")
        default: return nil
        }
    }

    static func symbol(_ pose: String?) -> String {
        switch pose {
        case "meal": return "fork.knife"
        case "code": return "laptopcomputer"
        case "tv": return "tv.fill"
        case "music": return "headphones"
        case "stretch": return "figure.cooldown"
        case "sleep": return "zzz"
        default: return "sparkles"
        }
    }
}

private extension RecordingActivityAttributes.ContentState {
    /// A pose only while resting — recording and working faces stay as they are.
    var restingPose: String? { isRecording || detail != nil ? nil : pose }
}
