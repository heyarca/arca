import Foundation

/// What a recording is called when nothing better is known.
///
/// A session's title starts as a dated default ("Recording Nov 6, 08:56"),
/// the summarizer may replace it, and several screens read it. A title that
/// is empty, whitespace, or a model placeholder ("<UNKNOWN>") must never
/// reach a screen as a blank: the note page would have no name at all.
public enum SessionTitle {
    /// "Recording Nov 6, 08:56" / "녹음 11월 6일 08:56".
    public static func defaultTitle(startedAt: Date, korean: Bool = ArcaLanguageResolver.isKorean) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: korean ? "ko_KR" : "en_US")
        formatter.dateFormat = korean ? "'녹음' M월 d일 HH:mm" : "'Recording' MMM d, HH:mm"
        return formatter.string(from: startedAt)
    }

    /// Empty inaudible recordings come back from the summarizer titled
    /// "<UNKNOWN>" or "Untitled" - those are not titles.
    public static func isPlaceholder(_ raw: String) -> Bool {
        let title = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if title.isEmpty { return true }
        if title.hasPrefix("<") && title.hasSuffix(">") { return true }
        return ["unknown", "untitled", "제목 없음"].contains(title.lowercased())
    }

    /// The title to show: the stored one, or the dated default when it is blank.
    public static func display(_ raw: String, createdAt: Date, korean: Bool = ArcaLanguageResolver.isKorean) -> String {
        isPlaceholder(raw) ? defaultTitle(startedAt: createdAt, korean: korean)
                           : raw.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
