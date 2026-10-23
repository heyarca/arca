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

    public var errorDescription: String? {
        switch self {
        case .microphonePermissionDenied:
            return L("시스템 설정 › 개인정보 보호 및 보안 › 마이크에서 ARCA를 켜면 녹음할 수 있어요.",
                     "Turn on ARCA in System Settings › Privacy & Security › Microphone to record.")
        case .tapCreationFailed(let status):
            return L("상대방 소리를 녹음하지 못했어요 (\(status)). 시스템 설정 › 개인정보 보호 및 보안 › 화면 및 시스템 오디오 녹음에서 ARCA를 켜주세요.",
                     "Couldn't record the other side (\(status)). Turn on ARCA in System Settings › Privacy & Security › Screen & System Audio Recording.")
        case .aggregateDeviceCreationFailed(let status):
            return "Couldn't configure the audio device (\(status))"
        case .ioProcFailed(let status):
            return "Couldn't start audio IO (\(status))"
        case .deviceStartFailed(let status):
            return "Couldn't start the audio device (\(status))"
        case .fileCreationFailed(let reason):
            return "Couldn't create the recording file: \(reason)"
        case .formatUnavailable:
            return "Couldn't determine the audio format"
        }
    }
}
