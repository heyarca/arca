import Foundation

/// Whose meeting action item is it? Decides which items `MeetingDelegation`
/// files as the device owner's to-dos. Pure, so it can be tested off-device.
///
/// A name counts only as a whole name. Substring matching used to make "민",
/// "박", "Lee" or "박민성호" the owner of 박민성 / Dana Lee, and dropped "민성님",
/// "민성 대표" or "민성, 지현" — tasks the owner did take on.
public enum MeetingOwner {
    // The same words main always took as the owner; no new ones.
    static let selfWords: Set<String> = ["me", "owner", "나", "저", "본인"]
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
        let owner = normalize(ownerName)
        // The whole assignee is the owner's name, even one with a comma ("Lee, Dana").
        if !owner.isEmpty, normalize(raw) == owner { return true }
        let parts = names(in: raw)
        if parts.isEmpty { return false }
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
        // Exactly the owner, before any honorific is stripped ("김은씨" is a name).
        if name == owner { return true }
        var tokens = name.split(separator: " ").map(String.init)
        // "민성 대표", "서연 팀장님" → the name before the title.
        while tokens.count > 1, let last = tokens.last, titles.contains(last) { tokens.removeLast() }
        if tokens.joined(separator: " ") == owner { return true }  // "김은씨 대표" for owner 김은씨
        let ownerTokens = owner.split(separator: " ").map(String.init)
        if matchesName(tokens, owner: owner, ownerTokens: ownerTokens) { return true }
        // "민성님", "민성씨" — tried after the name as written, which may end in 님/씨 itself.
        if tokens.count == 1, isHangul(tokens[0]), tokens[0].count >= 3,
           let last = tokens[0].last, last == "님" || last == "씨" {
            tokens[0].removeLast()
            return matchesName(tokens, owner: owner, ownerTokens: ownerTokens)
        }
        return false
    }

    static func matchesName(_ tokens: [String], owner: String, ownerTokens: [String]) -> Bool {
        // The whole name, in either order: "Dana Lee" / "lee dana".
        if tokens.sorted() == ownerTokens.sorted() { return true }
        if tokens.count == 1, ownerTokens.count == 1, isHangul(owner), isHangul(tokens[0]) {
            let (a, b) = (tokens[0], owner)
            // "박민성" in onboarding, "민성" in the notes — or the reverse:
            // the given name of a three-syllable Korean name.
            return given(of: b) == a || given(of: a) == b
        }
        // "Dana" / "Al" for Dana Lee / Al Smith: the given name, if it is more
        // than an initial. A surname alone ("Lee", "Park") is not enough.
        if tokens.count == 1, ownerTokens.count >= 2, let given = ownerTokens.first, given.count >= 2 {
            return tokens[0] == given
        }
        // An owner set up as just "Dana": "Dana Lee", or "Lee Dana" in family-name order.
        if ownerTokens.count == 1, tokens.count == 2, owner.count >= 2 {
            return tokens.contains(owner)
        }
        return false
    }

    static let compoundSurnames: Set<String> = ["남궁", "제갈", "선우", "황보", "독고", "사공", "서문", "동방"]

    /// 박민성 → 민성, 남궁민수 → 민수. Nil when the given name cannot be told apart.
    static func given(of fullName: String) -> String? {
        let compound = compoundSurnames.contains(String(fullName.prefix(2)))
        // 남궁민 / 선우진: 남궁+민 or 남+궁민? Unknown, so no given name to match.
        if fullName.count == 3 { return compound ? nil : String(fullName.dropFirst()) }
        if fullName.count == 4, compound { return String(fullName.dropFirst(2)) }
        return nil
    }
}
