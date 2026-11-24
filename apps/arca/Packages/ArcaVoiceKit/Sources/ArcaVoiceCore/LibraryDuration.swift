import Foundation

/// How long a recording ran, the way the Library shows it:
/// "<1 min", "42 min", "1 h 12 min" (Korean: "1분 미만", "42분", "1시간 12분").
public enum LibraryDuration {
    public static func short(_ seconds: TimeInterval, korean: Bool) -> String {
        guard seconds.isFinite, seconds > 0 else { return korean ? "0분" : "0 min" }
        if seconds < 60 { return korean ? "1분 미만" : "<1 min" }
        let minutes = Int((seconds / 60).rounded())
        let hours = minutes / 60, rest = minutes % 60
        if hours == 0 { return korean ? "\(minutes)분" : "\(minutes) min" }
        if rest == 0 { return korean ? "\(hours)시간" : "\(hours) h" }
        return korean ? "\(hours)시간 \(rest)분" : "\(hours) h \(rest) min"
    }
}
