import Foundation

/// How wiki screens name the book they show, without ever going blank.
///
/// `AppServices.ownerDisplayName` (and the Mac companion's copy of it) returns
/// "" until the user sets a real name — the placeholders "Me"/"나"/"You" count
/// as unset — so wiki titles built by interpolation rendered " 위키" / "'s Wiki"
/// with the owner missing. This is the single place that turns an owner display
/// name into wiki copy: when the name is blank the title falls back to the
/// first person, "내 위키" / "My Wiki", because the wiki is always the reader's
/// own story — never a placeholder name, never an empty title.
public enum WikiTitle {
    /// The wiki's title: "민지님의 위키" / "민지님's Wiki"; "내 위키" / "My Wiki"
    /// when the owner has no display name.
    public static func display(_ ownerName: String, korean: Bool = ArcaLanguageResolver.isKorean) -> String {
        guard let label = trimmedOwner(ownerName) else { return korean ? "내 위키" : "My Wiki" }
        return korean ? "\(label)의 위키" : "\(label)'s Wiki"
    }

    /// The owner as a mid-sentence noun — "민지님에 대해", "The book on 민지님" —
    /// falling back to "나" / "me" so the sentence stays grammatical with no name.
    public static func ownerLabel(_ ownerName: String, korean: Bool = ArcaLanguageResolver.isKorean) -> String {
        trimmedOwner(ownerName) ?? (korean ? "나" : "me")
    }

    /// The trimmed name, or nil when there is no display name to show.
    private static func trimmedOwner(_ ownerName: String) -> String? {
        let trimmed = ownerName.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }
}
