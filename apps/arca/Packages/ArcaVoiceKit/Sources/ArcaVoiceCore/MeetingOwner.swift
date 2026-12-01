import Foundation

/// Whose meeting action item is it? Decides which items `MeetingDelegation`
/// files as the device owner's to-dos. Pure, so it can be tested off-device.
///
/// A name counts only as a whole name. Substring matching used to make "민",
/// "박", "Lee" or "박민성호" the owner of 박민성 / Dana Lee, and dropped "민성님",
/// "민성 대표" or "민성, 지현" — tasks the owner did take on.
public enum MeetingOwner {
    static let selfWords: Set<String> = ["me", "myself", "owner", "나", "저", "본인", "제가", "내가"]
    static let titles: Set<String> = [
        "님", "씨", "대표", "대표님", "팀장", "팀장님", "매니저", "매니저님", "이사", "이사님",
        "실장", "실장님", "과장", "과장님", "부장", "부장님", "선배", "선배님", "pm", "ceo",
    ]

    /// The owner's items: named after them, "me", or nobody in particular.
    /// Items another participant owns stay in the notes only.
    public static func isMine(_ assignee: String?, ownerName: String) -> Bool {
        let raw = assignee?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if raw.isEmpty { return true }
        // Not blank but no name in it ("," / "/"): nobody we can tell, not the owner.
        let parts = names(in: raw)
        if parts.isEmpty { return false }
        let owner = normalize(ownerName)
        return parts.contains { matches($0, owner: owner) }
    }

    static func normalize(_ s: String) -> String {
        // NFC first: a decomposed (NFD) 민성 is the same name, but not the same scalars.
        s.precomposedStringWithCanonicalMapping.lowercased()
            .split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    /// "민성, 지현" / "도윤 / 민성" / "Dana & Tom" → each named assignee.
    static func names(in assignee: String) -> [String] {
        var s = normalize(assignee)
        for sep in [" and ", " 및 ", "&", "/", "·", "+", ";", "，", "、", "／", "＆"] { s = s.replacingOccurrences(of: sep, with: ",") }
        return s.split(separator: ",").map { normalize(String($0)) }.filter { !$0.isEmpty }
    }

    static func isHangul(_ s: String) -> Bool {
        !s.isEmpty && s.unicodeScalars.allSatisfy { (0xAC00...0xD7A3).contains($0.value) }
    }

    static func matches(_ name: String, owner: String) -> Bool {
        if selfWords.contains(name) { return true }
        guard !owner.isEmpty else { return false }
        var tokens = name.split(separator: " ").map(String.init)
        // "민성 대표", "서연 팀장님" → the name before the title.
        while tokens.count > 1, let last = tokens.last, titles.contains(last) { tokens.removeLast() }
        // "민성님", "민성씨".
        if tokens.count == 1, isHangul(tokens[0]), tokens[0].count >= 3,
           let last = tokens[0].last, last == "님" || last == "씨" {
            tokens[0].removeLast()
        }
        let ownerTokens = owner.split(separator: " ").map(String.init)
        // The whole name, in either order: "Dana Lee" / "lee dana".
        if tokens.sorted() == ownerTokens.sorted() { return true }
        if tokens.count == 1, ownerTokens.count == 1, isHangul(owner), isHangul(tokens[0]) {
            let (a, b) = (tokens[0], owner)
            // "박민성" in onboarding, "민성" in the notes — or the reverse:
            // the given name of a three-syllable Korean name.
            return (b.count == 3 && a == String(b.dropFirst())) || (a.count == 3 && b == String(a.dropFirst()))
        }
        // "Dana" for Dana Lee, or "Dana Lee" for an owner set up as "Dana":
        // the given name, if it is more than an initial.
        if tokens.count == 1, ownerTokens.count >= 2, let given = ownerTokens.first, given.count >= 3 {
            return tokens[0] == given
        }
        if ownerTokens.count == 1, tokens.count >= 2, let given = tokens.first, given.count >= 3 {
            return owner == given
        }
        return false
    }
}
