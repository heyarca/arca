import FluidAudio
import Foundation
@testable import SpeakerTurns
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

@Test func silentAudioNeedsNeitherNemotronNorCommunityAssets() async throws {
    let missing = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    let source = ArrayAudioSampleSource(samples: Array(repeating: 0, count: 48_000))
    let spans = try await NemotronSpans.separate(source, directory: missing) {
        Issue.record("Silence should not request Community-1")
        return []
    }
    #expect(spans.isEmpty)
}

@Test func changedNemotronAssetFailsChecksum() throws {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    try Data("a".utf8).write(to: directory.appendingPathComponent("learnable_sil_emb.bin"))
    let pins = ["learnable_sil_emb.bin": String(repeating: "0", count: 64)]
    try JSONEncoder().encode(pins).write(to: directory.appendingPathComponent("checksums.json"))
    #expect(throws: NemotronSpans.Failure.checksum) {
        try NemotronSpans.verifyAssets(in: directory, model: "fixture")
    }
}

@Test func nonFinitePredictionAfterValidFramesDiscardsTheAttempt() async throws {
    var calls = 0
    for invalid: Float in [.nan, .infinity, -.infinity] {
        let spans = try await NemotronSpans.withFallback({
            var activity = VoiceActivity(voices: 1)
            try activity.add(Array(repeating: 1, count: 100))
            try activity.add([invalid])
            return try activity.finish(durationMs: 1010)
        }, fallback: {
            calls += 1
            return [Span(voice: "old", startMs: 0, endMs: 900)]
        })
        #expect(spans.map(\.voice) == ["old"])
    }
    #expect(calls == 3)
}

@Test func openVoiceSurvivesChunkBoundaryAndClampsToAudio() throws {
    var activity = VoiceActivity(voices: 2)
    try activity.add(Array(repeating: [Float(0.9), 0], count: 60).flatMap { $0 })
    try activity.add(Array(repeating: [Float(0.8), 0], count: 50).flatMap { $0 })
    let spans = try activity.finish(durationMs: 1052)
    #expect(spans.map(\.startMs) == [0])
    #expect(spans.map(\.endMs) == [1052])
}

@Test func shortVoicesAreFilteredAndOverlappingVoicesFollowOnsetOrder() throws {
    var activity = VoiceActivity(voices: 3)
    var frames: [Float] = []
    for index in 0..<140 {
        frames += [index >= 20 ? 1 : 0, index < 99 ? 1 : 0, index >= 10 ? 1 : 0]
    }
    try activity.add(frames)
    let spans = try activity.finish(durationMs: 1400)
    #expect(spans.map(\.voice) == ["S1", "S2"])
    #expect(spans.map(\.startMs) == [100, 200])
    #expect(spans.map(\.endMs) == [1400, 1400])
}

@Test func noSurvivingVoiceOrAllEightSlotsTriggerFallback() throws {
    for probability: Float in [0, 1] {
        var activity = VoiceActivity(voices: 8)
        try activity.add(Array(repeating: probability, count: 800))
        #expect(throws: NemotronSpans.Failure.untrusted) {
            try activity.finish(durationMs: 1000)
        }
    }
}
