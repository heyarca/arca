#if DEBUG && os(macOS)
import SwiftUI
import AppKit
import ArcaVoiceKit

@MainActor
enum MacRecordingLayoutPreviews {
    static func render(to directory: URL) {
        let startedAt = Date.now.addingTimeInterval(-1_122)
        // Detail workspace excludes the root inset, sidebar, list, header and stop footer.
        let sizes: [(String, NSSize)] = [
            ("standard", NSSize(width: 905, height: 753)),
            ("tall", NSSize(width: 905, height: 953)),
            ("compact", NSSize(width: 521, height: 553))
        ]
        var measurements: [String: [String: [String: CGFloat]]] = [:]
        for scheme in [ColorScheme.light, .dark] {
            for (sizeName, size) in sizes {
                for count in [0, 2, 8, 24] {
                    let key = "mac-record-workspace-\(sizeName)-\(count)-\(scheme == .light ? "light" : "dark")"
                    let segments: [LiveSegment] = (0..<count).map { index -> LiveSegment in
                        let channel: CaptureChannel = index.isMultiple(of: 2) ? .microphone : .systemAudio
                        let text = index.isMultiple(of: 2)
                            ? "I’ll send Kim the recap and the revised deck after this call."
                            : "Great. I’ll review the contract draft by Friday."
                        let start = Double(872 + index * 12)
                        return LiveSegment(channel: channel, text: text, start: start,
                                           end: start + 6, isVolatile: false)
                    }
                    let observation = RecordingLayoutObservation()
                    MacWindowPreviews.capture(
                        RecordingLayoutFixture(segments: segments, startedAt: startedAt,
                                               observation: observation),
                        size: size, scheme: scheme,
                        to: directory.appendingPathComponent(key + ".png"))
                    measurements[key] = observation.frames.mapValues { rect in
                        ["x": rect.minX, "y": rect.minY, "width": rect.width, "height": rect.height]
                    }
                    // The timer occupies the shared hero's 32pt row after its 196pt pet + 10pt gap.
                    // This is a derived layout region, not a measured glyph bounding box.
                    if let hero = observation.frames["hero"] {
                        measurements[key]?["timerLayoutRegionDerived"] = [
                            "x": hero.minX, "y": hero.minY + 196 + 10,
                            "width": hero.width, "height": 32]
                    }
                }
            }
        }
        for scheme in [ColorScheme.light, .dark] {
            for count in [0, 2, 8, 24] {
                let text = (0..<count).map { "Fictional note \($0 + 1)" }.joined(separator: "\n")
                MacWindowPreviews.capture(
                    MacRecordingNotesCard(notes: .constant(text))
                        .padding(20).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                        .background(ArcaTheme.bg),
                    size: NSSize(width: 434, height: 340), scheme: scheme,
                    to: directory.appendingPathComponent("mac-record-notes-\(count)-\(scheme == .light ? "light" : "dark").png"))
            }
        }
        if let data = try? JSONEncoder().encode(measurements) {
            try? data.write(to: directory.appendingPathComponent("mac-record-workspace-boxes.json"))
        }
    }
}

@MainActor
private final class RecordingLayoutObservation {
    var frames: [String: CGRect] = [:]
}

private struct RecordingLayoutFrames: PreferenceKey {
    static let defaultValue: [String: CGRect] = [:]
    static func reduce(value: inout [String: CGRect], nextValue: () -> [String: CGRect]) {
        value.merge(nextValue(), uniquingKeysWith: { _, next in next })
    }
}

private struct RecordingLayoutFixture: View {
    let segments: [LiveSegment]
    let startedAt: Date
    let observation: RecordingLayoutObservation
    @State private var notes = "Ask about the timeline for the term sheet."

    var body: some View {
        MacRecordingColumns {
            RecordingCaptureHero(isStopping: false, startedAt: startedAt,
                                 isAudioFlowing: true, micLevel: 0.35,
                                 recentLevels: Array(repeating: 0.35, count: 40))
                .background(measure("hero"))
        } transcript: { height in
            MacLiveTranscriptCard(segments: segments, languageName: "English", height: height)
                .background(measure("transcript"))
        } notes: {
            MacRecordingNotesCard(notes: $notes)
                .background(measure("notes"))
        }
        .coordinateSpace(name: "recording-workspace")
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
        .onPreferenceChange(RecordingLayoutFrames.self) { frames in
            observation.frames = frames
        }
    }

    private func measure(_ key: String) -> some View {
        GeometryReader { geometry in
            Color.clear.preference(key: RecordingLayoutFrames.self,
                                   value: [key: geometry.frame(in: .named("recording-workspace"))])
        }
    }
}
#endif
