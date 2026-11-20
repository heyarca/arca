import Foundation
import AVFoundation
import Speech
import ArcaVoiceKit

/// Live listening: mic → on-device transcriber (ArcaVoiceKit) → transcript lines on screen.
/// Audio stays in memory on this Mac; only the final text is sent, as a user_msg.
@MainActor @Observable final class LiveListener {
  enum Phase: Equatable { case off, starting, listening, finishing }
  private(set) var phase: Phase = .off
  /// true = hold-to-talk (talk button), false = toggled from the mic button.
  private(set) var held = false
  private(set) var level: Double = 0
  /// Recent levels, oldest first, for the card's waveform.
  private(set) var levels: [Double] = Array(repeating: 0, count: 32)
  private(set) var segments: [LiveSegment] = []
  private(set) var startedAt: Date?
  var error: String?

  @ObservationIgnored private var engine: AVAudioEngine?
  @ObservationIgnored private var feed: AsyncStream<CapturedBuffer>.Continuation?
  @ObservationIgnored private var transcribing: Task<Void, Never>?

  var active: Bool { phase != .off }
  var transcript: String { segments.map(\.text).joined(separator: " ").trimmingCharacters(in: .whitespacesAndNewlines) }

  func start(held: Bool) async {
    guard phase == .off else { return }
    phase = .starting
    self.held = held
    segments = []
    levels = Array(repeating: 0, count: levels.count)
    defer { if phase == .starting { phase = .off; self.held = false } }
    error = nil
    NSLog("arca-max listen: start (held=%d)", held ? 1 : 0)
    guard await AVCaptureDevice.requestAccess(for: .audio) else {
      NSLog("arca-max listen: mic denied")
      error = "시스템 설정 › 개인정보 보호 및 보안 › 마이크에서 Arca Max를 켜 주세요."; return
    }

    // Observed on macOS 26.4: SpeechAnalyzer yields nothing until speech recognition is authorized (and the legacy fallback needs it too).
    guard await Self.speechAuth() == .authorized else {
      NSLog("arca-max listen: speech denied")
      error = "시스템 설정 › 개인정보 보호 및 보안 › 음성 인식에서 Arca Max를 켜 주세요."; return
    }
    guard !Task.isCancelled else { return }
    let engine = AVAudioEngine()
    let format = engine.inputNode.outputFormat(forBus: 0)
    guard format.sampleRate > 0, format.channelCount > 0 else {
      error = "사용할 수 있는 마이크가 없어요."; return
    }
    let (stream, feed) = AsyncStream<CapturedBuffer>.makeStream()
    Self.tap(engine.inputNode, feed: feed) { [weak self] l in Task { @MainActor in self?.push(level: l) } }
    do { try engine.start() } catch {
      engine.inputNode.removeTap(onBus: 0); feed.finish()
      self.error = "마이크를 열지 못했어요."; return
    }
    self.engine = engine; self.feed = feed
    startedAt = .now; phase = .listening

    let transcriber: any LiveTranscriber
    if #available(macOS 26.0, *) { transcriber = AppleLiveTranscriber() } else { transcriber = LegacyLiveTranscriber() }
    transcribing = Task { [weak self] in
      do {
        for try await seg in transcriber.transcribe(stream, channel: .microphone, locale: Locale(identifier: "ko-KR")) {
          self?.upsert(seg)
        }
      } catch { NSLog("arca-max listen: transcriber failed %@", "\(error)"); self?.error = "받아쓰기를 시작하지 못했어요." }
    }
  }

  /// Stops the mic, waits for the recognizer to settle the last words, returns the transcript.
  func stop() async -> String {
    guard phase == .listening, let engine else { return "" }
    phase = .finishing
    engine.inputNode.removeTap(onBus: 0); engine.stop(); feed?.finish()
    self.engine = nil; feed = nil
    _ = await transcribing?.value
    transcribing = nil
    let text = transcript
    phase = .off; held = false; level = 0; startedAt = nil
    return text
  }

  private func upsert(_ s: LiveSegment) {
    // Room noise comes back as a lone "." — only keep segments with an actual letter or digit.
    guard s.text.unicodeScalars.contains(where: CharacterSet.alphanumerics.contains) else { return }
    if let i = segments.firstIndex(where: { $0.id == s.id }) { segments[i] = s } else { segments.append(s) }
  }

  private func push(level l: Double) {
    guard phase == .listening else { return }
    level = level * 0.4 + l * 0.6
    levels.removeFirst(); levels.append(level)
  }

  /// Not main-actor isolated: the callback arrives on a background queue (a main-actor closure here traps).
  nonisolated private static func speechAuth() async -> SFSpeechRecognizerAuthorizationStatus {
    let now = SFSpeechRecognizer.authorizationStatus()
    if now != .notDetermined { return now }
    return await withCheckedContinuation { c in SFSpeechRecognizer.requestAuthorization { c.resume(returning: $0) } }
  }

  /// Not main-actor isolated: the tap block runs on the audio render thread.
  nonisolated private static func tap(_ input: AVAudioInputNode, feed: AsyncStream<CapturedBuffer>.Continuation,
                                      level: @escaping @Sendable (Double) -> Void) {
    let format = input.outputFormat(forBus: 0)
    nonisolated(unsafe) var frames: AVAudioFramePosition = 0
    input.installTap(onBus: 0, bufferSize: 2048, format: format) { buf, _ in
      // The engine reuses its buffer; hand the transcriber a copy.
      guard let src = buf.floatChannelData, let copy = AVAudioPCMBuffer(pcmFormat: buf.format, frameCapacity: buf.frameLength),
            let dst = copy.floatChannelData else { return }
      let n = Int(buf.frameLength); copy.frameLength = buf.frameLength
      for c in 0..<Int(buf.format.channelCount) { dst[c].update(from: src[c], count: n) }
      feed.yield(CapturedBuffer(channel: .microphone, buffer: copy, elapsed: Double(frames) / format.sampleRate))
      frames += AVAudioFramePosition(n)
      var sum: Float = 0
      for i in 0..<n { sum += src[0][i] * src[0][i] }
      let db = 20 * log10(max(sqrt(sum / Float(max(n, 1))), 1e-6))
      level(Double(min(1, max(0, (db + 60) / 40))))
    }
  }
}
