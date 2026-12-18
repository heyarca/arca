import SwiftUI
import SwiftData
import AVFoundation
import ArcaVoiceKit

/// "내 목소리 등록": a voice print so meeting transcripts put the owner's name
/// on their own lines only, and number everyone else in the room.
struct VoiceEnrollmentSection: View {
    @Query(sort: \RecordingSession.createdAt, order: .reverse) private var sessions: [RecordingSession]
    @State private var enrolled = OwnerVoice.isEnrolled
    @State private var seconds = OwnerVoice.enrolledSeconds
    @State private var reader = EnrollmentRecorder()
    @State private var collecting = false
    @State private var message: String?

    /// Read aloud for the 30-second sample: plain sentences with a spread of
    /// sounds, so the print isn't of one vowel.
    static let script = L(
        "안녕하세요. 지금 제 목소리를 등록하고 있어요. 회의가 끝나면 아카가 받아쓰기에서 제 말에만 제 이름을 붙여요. 오늘 날씨는 맑고, 오후 세 시에 다음 회의가 있어요. 숫자도 읽어볼게요. 하나, 둘, 셋, 넷, 다섯, 여섯, 일곱, 여덟, 아홉, 열.",
        "Hello. I'm enrolling my voice now. After a meeting, Arca puts my name only on what I said. The weather is clear today, and the next meeting is at three in the afternoon. Let me read some numbers too. One, two, three, four, five, six, seven, eight, nine, ten.")

    var body: some View {
        Section {
            HStack {
                Label(enrolled ? L("등록됨 · \(Int(seconds))초", "Enrolled · \(Int(seconds))s")
                               : L("아직 등록 안 됨", "Not enrolled yet"),
                      systemImage: enrolled ? "checkmark.seal.fill" : "waveform.badge.plus")
                    .foregroundStyle(enrolled ? ArcaTheme.link : ArcaTheme.dim)
                Spacer()
            }

            if reader.isRecording {
                Text(Self.script)
                    .arcaTypography(size: 14, lineHeight: 21)
                    .fixedSize(horizontal: false, vertical: true)
                ProgressView(value: min(reader.elapsed, EnrollmentRecorder.target), total: EnrollmentRecorder.target)
                Button(L("다 읽었어요", "Done reading")) { finishReading() }
                    .disabled(reader.elapsed < OwnerVoice.minimumSeconds)
            } else {
                Button(L("30초 읽고 등록하기", "Read for 30 seconds")) { startReading() }
                    .disabled(collecting)
                Button(collecting ? L("지난 녹음에서 찾는 중이에요", "Searching past recordings")
                                  : L("지난 녹음에서 자동으로 찾기", "Find it in past recordings")) {
                    collectFromPast()
                }
                .disabled(collecting)
                if enrolled {
                    Button(L("등록 지우기", "Remove voice"), role: .destructive) {
                        OwnerVoice.clear()
                        refresh()
                        message = nil
                    }
                }
            }
            if let message {
                Text(message)
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.dim)
                    .fixedSize(horizontal: false, vertical: true)
            }
        } header: {
            Text(L("내 목소리", "My voice"))
        } footer: {
            Text(L("회의실에서 여러 명이 맥 마이크 하나로 녹음돼도, 목소리로 사람을 나눠 내 말에만 내 이름을 붙이고 나머지는 화자 2, 3…으로 적어요. 목소리 특징은 이 기기에만 저장하고 밖으로 보내지 않아요.",
                   "When several people share the Mac's microphone, Arca tells them apart by voice: your name goes on your lines only, everyone else becomes Speaker 2, 3… The voice print stays on this device."))
        }
    }

    private func refresh() {
        enrolled = OwnerVoice.isEnrolled
        seconds = OwnerVoice.enrolledSeconds
    }

    private func startReading() {
        message = nil
        Task { @MainActor in
            guard await AVAudioApplication.requestRecordPermission() else {
                message = L("마이크 권한이 필요해요.", "Microphone access is needed.")
                return
            }
            do { try reader.start() } catch { message = error.localizedDescription }
        }
    }

    private func finishReading() {
        guard let (url, duration) = reader.stop() else { return }
        Task { @MainActor in
            defer { try? FileManager.default.removeItem(at: url) }
            do {
                try await OwnerVoice.enroll(sample: url, duration: duration)
                refresh()
                message = L("등록했어요. 다음 회의부터 내 말에만 내 이름이 붙어요.",
                            "Enrolled. From the next meeting, only your lines get your name.")
            } catch {
                message = error.localizedDescription
            }
        }
    }

    private func collectFromPast() {
        collecting = true
        message = nil
        Task { @MainActor in
            defer { collecting = false }
            do {
                let found = try await OwnerVoice.enrollFromPastRecordings(Array(sessions.prefix(30)))
                refresh()
                message = L("지난 통화 녹음에서 내 목소리 \(Int(found))초를 찾아 등록했어요.",
                            "Found \(Int(found)) seconds of your voice in past calls and enrolled it.")
            } catch {
                message = L("확실히 나만 말한 구간이 부족해요. 30초 읽기로 등록해 주세요.",
                            "Not enough lines that are certainly yours. Use the 30-second reading instead.")
            }
        }
    }
}

/// Records the enrollment sample to a temporary file.
@MainActor @Observable
final class EnrollmentRecorder {
    static let target: TimeInterval = 30
    private(set) var isRecording = false
    private(set) var elapsed: TimeInterval = 0
    private var recorder: AVAudioRecorder?
    private var ticker: Task<Void, Never>?

    func start() throws {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("arca-voice-enroll-\(UUID().uuidString).m4a")
        let settings: [String: Any] = [
            AVFormatIDKey: kAudioFormatMPEG4AAC,
            AVSampleRateKey: 16_000,
            AVNumberOfChannelsKey: 1,
        ]
        #if os(iOS)
        try AVAudioSession.sharedInstance().setCategory(.record, mode: .measurement)
        try AVAudioSession.sharedInstance().setActive(true)
        #endif
        let recorder = try AVAudioRecorder(url: url, settings: settings)
        guard recorder.record() else { throw VoicePrintError.noSpeech }
        self.recorder = recorder
        isRecording = true
        elapsed = 0
        ticker = Task { @MainActor [weak self] in
            while let self, self.isRecording, !Task.isCancelled {
                self.elapsed = self.recorder?.currentTime ?? 0
                if self.elapsed >= Self.target + 5 { break }
                try? await Task.sleep(for: .milliseconds(200))
            }
        }
    }

    /// Stops and hands back the file and its length.
    func stop() -> (URL, TimeInterval)? {
        guard let recorder else { return nil }
        let duration = recorder.currentTime
        recorder.stop()
        ticker?.cancel()
        self.recorder = nil
        isRecording = false
        #if os(iOS)
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        #endif
        return (recorder.url, duration)
    }
}
