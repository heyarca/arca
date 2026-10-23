import Foundation
import ArcaVoiceCore

/// Failures the vitals feature reports to the user. Deliberately few and
/// specific — "couldn't read your body data" with no reason is the kind of
/// message that makes people turn a health feature off.
public enum VitalsError: Error, LocalizedError, Equatable, Sendable {
    /// HealthKit doesn't exist here — the Mac, or a device with health data off.
    case healthUnavailable
    /// The user hasn't granted Health access yet.
    case notAuthorized
    /// A meal arrived with no calories and no macros.
    case nothingToWrite
    /// The Watch measurement ended before it collected a usable heart rate.
    case measurementTooShort

    public var errorDescription: String? {
        switch self {
        case .healthUnavailable:
            return L("이 기기에서는 Apple 건강을 쓸 수 없어요. 아이폰이나 애플워치로 측정해주세요.",
                     "Apple Health isn't available on this device. Measure on your iPhone or Apple Watch.")
        case .notAuthorized:
            return L("설정 › 바이탈에서 건강 데이터를 허용해주세요.",
                     "Allow health data in Settings › Vitals.")
        case .nothingToWrite:
            return L("기록할 칼로리나 영양 정보를 찾지 못했어요.",
                     "Couldn't find any calories or nutrition to log.")
        case .measurementTooShort:
            return L("측정 시간이 짧아서 심박을 다 재지 못했어요. 30초 이상 측정해주세요.",
                     "That was too short to read your heart rate. Measure for at least 30 seconds.")
        }
    }
}
