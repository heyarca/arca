//! Whose action item is it? The same rule as the window (`data/meetingOwner.ts`) and iOS
//! (`MeetingOwner.swift`); all three check the same table. A name counts only as a whole name:
//! "민", "박" or "Lee" are not 박민성 / Dana Lee, while "민성님", "민성 대표" and "민성, 지현" are.
use std::collections::BTreeSet;

const SELF: [&str; 7] = ["me", "owner", "나", "저", "본인", "i", "user"];
const TITLES: [&str; 20] = [
    "님",
    "씨",
    "대표",
    "대표님",
    "팀장",
    "팀장님",
    "매니저",
    "매니저님",
    "이사",
    "이사님",
    "실장",
    "실장님",
    "과장",
    "과장님",
    "부장",
    "부장님",
    "선배",
    "선배님",
    "pm",
    "ceo",
];
const SEPARATORS: [&str; 11] = [
    " and ", " 및 ", "&", "/", "·", "+", ";", "，", "、", "／", "＆",
];
const COMPOUND: [&str; 8] = [
    "남궁", "제갈", "선우", "황보", "독고", "사공", "서문", "동방",
];

/// The owner's item: named after them, "me", or nobody in particular.
pub(in crate::desktop_chat) fn is_owner(assignee: &str, owner: &str) -> bool {
    let raw = assignee.trim();
    if raw.is_empty() {
        return true;
    }
    let owner = normalize(owner);
    // The whole assignee is the owner's name, even one with a comma ("Lee, Dana").
    if !owner.is_empty() && normalize(raw) == owner {
        return true;
    }
    let mut names = normalize(raw);
    for separator in SEPARATORS {
        names = names.replace(separator, ",");
    }
    names
        .split(',')
        .map(normalize)
        .filter(|n| !n.is_empty())
        .any(|name| matches(&name, &owner))
}

/// Joint assignments are eligible for review, but cannot prove a solo memo.
pub(in crate::desktop_chat) fn only_owner(assignee: &str, owners: &[String]) -> bool {
    let mut names = normalize(assignee);
    if names.is_empty() || owners.iter().any(|owner| normalize(owner) == names) {
        return true;
    }
    for separator in SEPARATORS {
        names = names.replace(separator, ",");
    }
    names.split(',').all(|name| {
        !name.trim().is_empty()
            && (is_owner(name, "") || owners.iter().any(|owner| is_owner(name, owner)))
    })
}

/// Lower case, single spaces, and composed Hangul: a decomposed 민성 is the same name.
pub(in crate::desktop_chat) fn normalize(text: &str) -> String {
    compose(text)
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Joins conjoining jamo into syllables (Unicode's Hangul composition). Only Hangul matters here,
/// so the full normalization tables are not needed.
fn compose(text: &str) -> String {
    let mut out: Vec<char> = Vec::with_capacity(text.len());
    for c in text.chars() {
        let code = c as u32;
        if let Some(last) = out.last().map(|l| *l as u32) {
            if (0x1100..0x1113).contains(&last) && (0x1161..0x1176).contains(&code) {
                let syllable = 0xAC00 + ((last - 0x1100) * 21 + (code - 0x1161)) * 28;
                out.pop();
                out.extend(char::from_u32(syllable));
                continue;
            }
            if (0xAC00..0xD7A4).contains(&last)
                && (last - 0xAC00) % 28 == 0
                && (0x11A8..0x11C3).contains(&code)
            {
                out.pop();
                out.extend(char::from_u32(last + code - 0x11A7));
                continue;
            }
        }
        out.push(c);
    }
    out.into_iter().collect()
}

fn hangul(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c))
}

fn matches(name: &str, owner: &str) -> bool {
    if SELF.contains(&name) {
        return true;
    }
    if owner.is_empty() {
        return false;
    }
    // Exactly the owner, before any honorific is stripped ("김은씨" is a name).
    if name == owner {
        return true;
    }
    let mut tokens: Vec<&str> = name.split(' ').collect();
    // "민성 대표", "서연 팀장님": the name before the title.
    while tokens.len() > 1 && tokens.last().is_some_and(|t| TITLES.contains(t)) {
        tokens.pop();
    }
    if tokens.join(" ") == owner {
        return true;
    }
    let owner_tokens: Vec<&str> = owner.split(' ').collect();
    if matches_name(&tokens, owner, &owner_tokens) {
        return true;
    }
    // "민성님", "민성씨": tried after the name as written, which may end in 님/씨 itself.
    let [only] = tokens.as_slice() else {
        return false;
    };
    let bare = only.strip_suffix(['님', '씨']);
    match bare.filter(|b| hangul(only) && b.chars().count() >= 2) {
        Some(bare) => matches_name(&[bare], owner, &owner_tokens),
        None => false,
    }
}

fn matches_name(tokens: &[&str], owner: &str, owner_tokens: &[&str]) -> bool {
    // The whole name, in either order: "Dana Lee" / "lee dana".
    let set = |t: &[&str]| t.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
    if tokens.len() == owner_tokens.len() && set(tokens) == set(owner_tokens) {
        return true;
    }
    if let ([name], [_]) = (tokens, owner_tokens)
        && hangul(owner)
        && hangul(name)
    {
        // "박민성" in Settings, "민성" in the notes, or the reverse.
        return given(owner).as_deref() == Some(name) || given(name).as_deref() == Some(owner);
    }
    // "Dana" / "Al" for Dana Lee / Al Smith: the given name, if it is more than an initial. A
    // surname alone ("Lee", "Park") is not enough.
    if let ([name], [first, _, ..]) = (tokens, owner_tokens)
        && first.chars().count() >= 2
    {
        return name == first;
    }
    // An owner set up as just "Dana": "Dana Lee", or "Lee Dana" in family-name order.
    owner_tokens.len() == 1
        && tokens.len() == 2
        && owner.chars().count() >= 2
        && tokens.contains(&owner)
}

/// 박민성 → 민성, 남궁민수 → 민수. None when the given name cannot be told apart.
fn given(full: &str) -> Option<String> {
    let chars: Vec<char> = full.chars().collect();
    let compound = COMPOUND.contains(&chars.iter().take(2).collect::<String>().as_str());
    match (chars.len(), compound) {
        // 남궁민: 남궁+민 or 남+궁민? Unknown, so there is no given name to match.
        (3, false) => Some(chars[1..].iter().collect()),
        (4, true) => Some(chars[2..].iter().collect()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{is_owner as mine, only_owner};

    #[test]
    fn blank_assignee_is_allowed_but_blank_list_entries_are_not() {
        let owners = ["Dana Lee".to_owned()];
        assert!(only_owner(" ", &owners));
        assert!(only_owner("Dana Lee", &owners));
        assert!(!only_owner("Dana Lee /", &owners));
        assert!(!only_owner(",Me", &owners));
        assert!(!only_owner("/", &owners));
    }

    #[test]
    fn the_owners_name_in_every_usual_form_is_theirs() {
        for (who, owner) in [
            ("  ", "박민성"),
            ("나", "박민성"),
            ("Me", ""),
            ("본인", "박민성"),
            ("김은씨", "김은씨"),
            ("박지님 님", "박지님"),
            ("김은씨", "은씨"),
            ("은씨님", "김은씨"),
            ("lee,  dana", "Lee, Dana"),
            (" 박민성 ", "박민성"),
            ("민성", "박민성"),
            ("박민성", "민성"),
            ("lee dana", "Dana Lee"),
            ("Dana", "Dana Lee"),
            ("Al", "Al Smith"),
            ("Lee Dana", "Dana"),
            ("민수", "남궁민수"),
            ("남궁민수", "민수"),
            ("민성님", "박민성"),
            ("민성 대표", "박민성"),
            ("서연 팀장님", "이서연"),
            ("민성, 지현", "박민성"),
            ("도윤 / 민성", "박민성"),
            ("Dana & Tom", "Dana"),
            ("민성，지현", "박민성"),
        ] {
            assert!(mine(who, owner), "{who:?} is {owner:?}");
        }
    }

    #[test]
    fn fragments_and_other_people_are_not_the_owner() {
        for (who, owner) in [
            ("myself", "Dana"),
            ("제가", "박민성"),
            ("민", "박민성"),
            ("박", "박민성"),
            ("이서", "이서연"),
            ("Lee", "Dana Lee"),
            ("박민성호", "박민성"),
            ("김민성", "박민성"),
            ("Minsung Kim", "Minsung Park"),
            ("Danae", "Dana"),
            ("A", "Al Smith"),
            ("남궁", "남궁민수"),
            ("궁민수", "남궁민수"),
            ("남궁민", "궁민"),
            ("궁민", "남궁민"),
            ("Dana Lee Kim", "Dana"),
            ("지현", "박민성"),
            ("Speaker 1", "박민성"),
            ("팀", "박민성"),
            (",", "박민성"),
            ("&", "Dana Lee"),
            ("지현", ""),
        ] {
            assert!(!mine(who, owner), "{who:?} is not {owner:?}");
        }
    }

    #[test]
    fn decomposed_hangul_is_the_same_name() {
        // 민성 and 박민성 in NFD, as a file name or another Mac may write them.
        let given = "\u{1106}\u{1175}\u{11AB}\u{1109}\u{1165}\u{11BC}";
        let full = format!("\u{1107}\u{1161}\u{11A8}{given}");
        assert_ne!(given, "민성");
        assert!(mine(given, "박민성"));
        assert!(mine("민성", &full));
    }
}
