import SwiftUI
import AppIntents

// Every Live Activity presentation (Lock Screen banner, Dynamic Island
// expanded / compact / minimal) is built from these views. They take plain
// values instead of ActivityKit types so `scripts/render-live-activity.swift`
// can render the exact same code on a Mac and fail when the character goes
// missing or the timer stops fitting on one line.

enum ArcaTint {
    static let orange = Color(red: 1.0, green: 0.478, blue: 0.102)
}

/// What a presentation needs to know, without ActivityKit.
struct ActivityLook {
    var isRecording: Bool
    var isPaused: Bool
    var startedAt: Date
    var detail: String?
    var pose: String?
    /// iOS marks the activity stale when the app stopped refreshing it (killed,
    /// or the recording ended without reaching it). A stale recording face
    /// must not keep counting as if it were still listening.
    var isStale: Bool = false

    /// The timer runs only while the app vouches for the recording.
    var showsTimer: Bool { isRecording && !isStale }

    /// A pose only while resting — recording and working faces stay as they are.
    var restingPose: String? { isRecording || detail != nil ? nil : pose }

    /// The second line. Never empty: recording always says what's happening.
    var subtitle: String {
        if isRecording {
            if isStale { return WidgetCopy.pick("앱을 열어 확인해 주세요", "Open ARCA to check") }
            if isPaused { return WidgetCopy.pick("잠깐 멈췄어요, 다시 붙이는 중", "Paused, reconnecting") }
            // Short on purpose: the timer and stop button share this row.
            return WidgetCopy.pick("녹음 중", "Recording")
        }
        return detail ?? Pose.caption(pose) ?? WidgetCopy.pick("누르면 녹음해요", "Tap to record")
    }

    var subtitleColor: Color {
        if isRecording { return isPaused || isStale ? .orange : .white.opacity(0.72) }
        return ArcaTint.orange
    }
}

/// Elapsed recording time on exactly one line. `Text(_, style: .timer)` either
/// grabs all the width it can or wraps inside a narrow frame ("3:36:" / "36"),
/// so it gets a frame measured for "10:00:00" plus a scale-down fallback.
struct ElapsedTimer: View {
    let since: Date
    var size: CGFloat
    /// Tighter slots (compact island) pass a width and rely on the scale-down.
    var width: CGFloat? = nil

    var body: some View {
        Text(since, style: .timer)
            .font(Self.font(size))
            .monospacedDigit()
            .lineLimit(1)
            .minimumScaleFactor(0.6)
            .multilineTextAlignment(.trailing)
            .frame(width: width ?? Self.width(for: size), alignment: .trailing)
    }

    static func font(_ size: CGFloat) -> Font { .system(size: size, weight: .semibold, design: .rounded) }

    /// Room for six tabular digits and two colons at `size` ("10:00:00").
    static func width(for size: CGFloat) -> CGFloat {
        (size * 0.62 * 6 + size * 0.3 * 2 + 2).rounded(.up)
    }
}

/// The same jelly companion as the app, rendered statically for WidgetKit.
/// Keep tiny island glyphs free of badges; pose metadata belongs in the expanded row.
/// Inset rotated poses so their pixels stay inside the compact/minimal allocation.
struct CompanionGlyph: View {
    var pose: String? = nil

    var body: some View {
        WidgetPetImage()
            .scaledToFit()
            .rotationEffect(.degrees(pose == "music" ? 9 : pose == "sleep" ? -10 : pose == "stretch" ? -5 : 0))
            .scaleEffect(pose == nil ? 1 : 0.84)
            .accessibilityHidden(true)
    }
}

struct StopRecordingButton: View {
    var diameter: CGFloat = 32

    var body: some View {
        Button(intent: ArcaStopRecordingIntent()) {
            Image(systemName: "stop.fill")
                .font(.system(size: 12, weight: .bold))
                .foregroundStyle(.white.opacity(0.9))
                .frame(width: diameter, height: diameter)
                .background(.white.opacity(0.14), in: Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(WidgetCopy.pick("녹음 끝내기", "Stop recording"))
    }
}

/// Lock Screen / banner presentation.
struct LockScreenActivityView: View {
    let look: ActivityLook

    var body: some View {
        HStack(spacing: 12) {
            CompanionGlyph(pose: look.restingPose)
                .frame(width: 40, height: 40)
            VStack(alignment: .leading, spacing: 2) {
                Text("ARCA")
                    .font(.headline)
                    .foregroundStyle(.white)
                    .lineLimit(1)
                HStack(spacing: 5) {
                    if look.showsTimer && !look.isPaused {
                        Circle().fill(Color.red).frame(width: 6, height: 6)
                    }
                    Text(look.subtitle)
                        .font(.caption)
                        .lineLimit(1)
                        .minimumScaleFactor(0.85)
                        .foregroundStyle(look.subtitleColor)
                }
            }
            .layoutPriority(1)
            Spacer(minLength: 6)
            if look.isRecording {
                if look.showsTimer {
                    ElapsedTimer(since: look.startedAt, size: 20)
                        .foregroundStyle(.white)
                }
                StopRecordingButton(diameter: 32)
            } else {
                Button(intent: ArcaStartRecordingIntent()) {
                    Image(systemName: "mic.fill")
                        .font(.system(size: 15, weight: .bold))
                        .foregroundStyle(.white)
                        .frame(width: 36, height: 36)
                        .background(ArcaTint.orange.opacity(0.4), in: Circle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(WidgetCopy.pick("녹음하기", "Record"))
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)
    }
}

/// Dynamic Island expanded, trailing region.
struct IslandExpandedTrailing: View {
    let look: ActivityLook

    var body: some View {
        if look.isRecording {
            if look.showsTimer {
                ElapsedTimer(since: look.startedAt, size: 20)
                    .foregroundStyle(.white)
            }
        } else {
            Button(intent: ArcaStartRecordingIntent()) {
                Label(WidgetCopy.pick("녹음", "Record"), systemImage: "mic.fill")
                    .font(.caption.weight(.bold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 10).padding(.vertical, 6)
                    .background(ArcaTint.orange.opacity(0.45), in: Capsule())
            }
            .buttonStyle(.plain)
        }
    }
}

/// Dynamic Island expanded, bottom region.
struct IslandExpandedBottom: View {
    let look: ActivityLook

    var body: some View {
        HStack(spacing: 6) {
            if look.isRecording {
                Image(systemName: look.isPaused ? "pause.circle" : "waveform")
                    .foregroundStyle(look.isPaused ? Color.orange : Color.red)
                Text(look.subtitle)
                    .font(.caption)
                    .lineLimit(1)
                    .foregroundStyle(look.subtitleColor)
                Spacer()
                StopRecordingButton(diameter: 28)
            } else {
                Image(systemName: look.detail == nil ? Pose.symbol(look.pose) : "brain.head.profile")
                    .foregroundStyle(ArcaTint.orange)
                    .symbolEffect(.pulse, isActive: look.detail != nil)
                Text(look.subtitle)
                    .font(.caption)
                    .lineLimit(1)
                    .foregroundStyle(.white.opacity(0.85))
                Spacer()
                Link(destination: URL(string: "arca://talk")!) {
                    Label(WidgetCopy.pick("대화", "Talk"), systemImage: "waveform.and.mic")
                        .font(.caption.weight(.bold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 10).padding(.vertical, 6)
                        .background(.white.opacity(0.16), in: Capsule())
                }
            }
        }
        .padding(.top, 2)
    }
}

/// Dynamic Island compact, trailing side.
struct IslandCompactTrailing: View {
    let look: ActivityLook

    var body: some View {
        if look.showsTimer {
            ElapsedTimer(since: look.startedAt, size: 12, width: 50)
                .foregroundStyle(.white.opacity(0.8))
        }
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
