import FluidAudio
import Foundation
import SpeakerTurns
import Testing

@Test func missingNemotronAssetsUseTheCommunityResult() async throws {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    let source = ArrayAudioSampleSource(samples: [0.5])
    var calls = 0
    let spans = try await NemotronSpans.separate(source, directory: directory) {
        calls += 1
        return [Span(voice: "S1", startMs: 0, endMs: 1000)]
    }
    #expect(calls == 1)
    #expect(spans.map(\.voice) == ["S1"])
    #expect(spans.map(\.endMs) == [1000])
}
