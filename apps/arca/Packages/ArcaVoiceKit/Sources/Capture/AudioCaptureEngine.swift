import Foundation
import ArcaVoiceCore

/// A running capture: live buffers for the streaming pipeline, files at the end.
public protocol CaptureSession: Sendable {
    /// Interleaved stream of buffers from all active channels.
    var buffers: AsyncStream<CapturedBuffer> { get }
    /// Whether audio is really flowing. An interruption (call, Siri, route
    /// change) reports here so the recording UI never shows a running timer over
    /// dead audio. Finishes when the capture stops.
    var health: AsyncStream<CaptureHealth> { get }
    func stop() async throws -> CaptureArtifacts
}

public protocol AudioCaptureEngine: Sendable {
    /// Which channels this engine can record on this device.
    var availableChannels: Set<CaptureChannel> { get }
    func start(config: CaptureConfig) async throws -> any CaptureSession
}

public enum CaptureError: Error, LocalizedError {
    case microphonePermissionDenied
    case tapCreationFailed(OSStatus)
    case aggregateDeviceCreationFailed(OSStatus)
    case ioProcFailed(OSStatus)
    case deviceStartFailed(OSStatus)
    case fileCreationFailed(String)
    case formatUnavailable
    /// iOS refused to hand over the audio session even after a reset and a
    /// mixable retry. `code` is the AVAudioSession OSStatus ('!pri' while a
    /// phone call holds the mic, '!int', '!act'…); `inCall` is CXCallObserver's
    /// answer at the time of failure.
    case sessionUnavailable(code: Int, inCall: Bool)

    /// AVAudioSession error codes, as four-char OSStatus values.
    static let insufficientPriority = 561_017_449   // '!pri'
    static let cannotInterruptOthers = 560_557_684  // '!int'
    static let sessionBusy = 560_030_580            // '!act'

    public var errorDescription: String? {
        switch self {
        case .sessionUnavailable(let code, let inCall):
            if inCall || code == Self.insufficientPriority {
                return L("통화 중에는 녹음을 시작할 수 없어요. 통화를 마치고 다시 눌러주세요.",
                         "Can't record during a call. Tap again after the call ends.")
            }
            if code == Self.sessionBusy {
                return L("마이크가 아직 준비되지 않았어요. 잠시 후 다시 눌러주세요.",
                         "The microphone isn't ready yet. Tap again in a moment.")
            }
            return L("마이크를 쓰지 못했어요. 다른 앱이 마이크를 쓰고 있는지 확인해주세요.",
                     "Couldn't use the microphone. Check whether another app is using it.")
        case .microphonePermissionDenied:
            #if os(iOS)
            return L("설정 › 개인정보 보호 및 보안 › 마이크에서 Arca를 켜면 녹음할 수 있어요.",
                     "Turn on Arca in Settings › Privacy & Security › Microphone to record.")
            #else
            return L("시스템 설정 › 개인정보 보호 및 보안 › 마이크에서 Arca를 켜면 녹음할 수 있어요.",
                     "Turn on Arca in System Settings › Privacy & Security › Microphone to record.")
            #endif
        case .tapCreationFailed(let status):
            return L("상대방 소리를 녹음하지 못했어요 (\(status)). 시스템 설정 › 개인정보 보호 및 보안 › 화면 및 시스템 오디오 녹음에서 Arca를 켜주세요.",
                     "Couldn't record the other side (\(status)). Turn on Arca in System Settings › Privacy & Security › Screen & System Audio Recording.")
        case .aggregateDeviceCreationFailed(let status):
            return "Couldn't configure the audio device (\(status))"
        case .ioProcFailed(let status):
            return "Couldn't start audio IO (\(status))"
        case .deviceStartFailed(let status):
            return "Couldn't start the audio device (\(status))"
        case .fileCreationFailed(let reason):
            return L("녹음 파일을 만들지 못했어요. 저장 공간을 확인해주세요.",
                     "Couldn't create the recording file: \(reason)")
        case .formatUnavailable:
            return L("마이크 연결이 아직 준비되지 않았어요. 잠시 후 다시 눌러주세요.",
                     "Couldn't determine the audio format")
        }
    }
}
