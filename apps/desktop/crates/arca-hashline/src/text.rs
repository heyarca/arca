//! Text helpers with JavaScript and ICU semantics, and exact stand-ins for the six
//! fixed NSRegularExpression patterns the Swift engine uses.

use unicode_general_category::{GeneralCategory, get_general_category};

/// JavaScript's `\s`, used by the Swift helpers for trimming and whitespace-blind equality.
pub(crate) fn is_white_space(scalar: char) -> bool {
    matches!(
        scalar as u32,
        0x09..=0x0D | 0x20 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF
    )
}

/// ICU's regex `\s`: the JavaScript set plus U+0085 (verified against NSRegularExpression).
pub(crate) fn is_icu_space(scalar: char) -> bool {
    is_white_space(scalar) || scalar == '\u{85}'
}

/// The characters ICU's regex `.` does not match, verified against NSRegularExpression.
pub(crate) fn is_line_terminator(scalar: char) -> bool {
    matches!(
        scalar as u32,
        0x0A | 0x0B | 0x0C | 0x0D | 0x85 | 0x2028 | 0x2029
    )
}

/// JavaScript's `[\p{L}\p{N}]` as the Swift engine reads it: letters (Lu Lt Lm Lo) and
/// numbers (Nd Nl No), by exact general category.
pub(crate) fn is_letter_or_digit(scalar: char) -> bool {
    matches!(
        get_general_category(scalar),
        GeneralCategory::UppercaseLetter
            | GeneralCategory::LowercaseLetter
            | GeneralCategory::TitlecaseLetter
            | GeneralCategory::ModifierLetter
            | GeneralCategory::OtherLetter
            | GeneralCategory::DecimalNumber
            | GeneralCategory::LetterNumber
            | GeneralCategory::OtherNumber
    )
}

/// One of the sixteen hash letters.
pub(crate) fn in_alphabet(scalar: char) -> bool {
    "ZPMQVRWSNKTXJBYH".contains(scalar)
}

/// The Swift `trim`: JS white space from both ends.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_white_space)
}

/// The white space prefix of `text`.
pub(crate) fn leading_white_space(text: &str) -> &str {
    let mut end = 0;
    for (index, c) in text.char_indices() {
        if !is_white_space(c) {
            break;
        }
        end = index + c.len_utf8();
    }
    &text[..end]
}

/// `text` without any JS white space.
pub(crate) fn strip_white_space(text: &str) -> String {
    text.chars().filter(|c| !is_white_space(*c)).collect()
}

/// Byte equality, then equality ignoring JS white space, as the Swift helper decides echoes.
pub(crate) fn equal_ignoring_white_space(a: &str, b: &str) -> bool {
    a.as_bytes() == b.as_bytes()
        || strip_white_space(a).as_bytes() == strip_white_space(b).as_bytes()
}

/// Code-unit equality, as in JavaScript (not Unicode canonical equality).
pub(crate) fn same_lines(a: &[String], b: &[String]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(x, y)| x.as_bytes() == y.as_bytes())
}

/// Longest ICU-space run at the start of `text`, in bytes.
fn icu_space_run_len(text: &str) -> usize {
    let mut end = 0;
    for (index, c) in text.char_indices() {
        if !is_icu_space(c) {
            break;
        }
        end = index + c.len_utf8();
    }
    end
}

/// The `\A(?:>>>|[+-])\s*` prefix, as the byte length to drop.
fn diff_prefix_len(text: &str) -> Option<usize> {
    let after_marker = if text.starts_with(">>>") {
        3
    } else if text.starts_with(['+', '-']) {
        text.chars().next()?.len_utf8()
    } else {
        return None;
    };
    Some(after_marker + icu_space_run_len(&text[after_marker..]))
}

/// `normalizeRef` step: drop the leading diff prefix, as the Swift first-match replace does.
pub(crate) fn strip_diff_prefix(text: &str) -> String {
    match diff_prefix_len(text) {
        Some(len) => text[len..].to_string(),
        None => text.to_string(),
    }
}

/// The `\s*#\s*` first match, replaced with `#`: the space run before the first `#`
/// and after it, exactly as ICU picks the leftmost match.
pub(crate) fn collapse_hash_space(text: &str) -> String {
    let Some(hash) = text.find('#') else {
        return text.to_string();
    };
    let mut start = hash;
    for (index, c) in text[..hash].char_indices().rev() {
        if !is_icu_space(c) {
            break;
        }
        start = index;
    }
    let after = hash + 1;
    let end = after + icu_space_run_len(&text[after..]);
    format!("{}#{}", &text[..start], &text[end..])
}

/// The `\|.*\z` first match, dropped: everything from the first `|` past the last line
/// terminator (`. never crosses one) to the end.
pub(crate) fn strip_pipe_suffix(text: &str) -> String {
    let search_from = match text
        .char_indices()
        .rev()
        .find(|(_, c)| is_line_terminator(*c))
    {
        Some((index, c)) => index + c.len_utf8(),
        None => 0,
    };
    match text[search_from..].find('|') {
        Some(offset) => text[..search_from + offset].to_string(),
        None => text.to_string(),
    }
}

/// `\A([0-9]+)#([ZPMQVRWSNKTXJBYH]{2})\z` as a full match.
pub(crate) fn match_full_ref(text: &str) -> Option<(&str, &str)> {
    let mut digit_bytes = 0usize;
    for (index, c) in text.char_indices() {
        if c.is_ascii_digit() {
            digit_bytes += c.len_utf8();
            continue;
        }
        if c != '#' || digit_bytes == 0 {
            return None;
        }
        let after = &text[index + 1..];
        let mut tail = after.char_indices();
        let (_, h1) = tail.next()?;
        let (h2_offset, h2) = tail.next()?;
        if !in_alphabet(h1) || !in_alphabet(h2) || tail.next().is_some() {
            return None;
        }
        return Some((&text[..digit_bytes], &after[..h2_offset + h2.len_utf8()]));
    }
    None
}

/// The first `[0-9]+#[ZPMQVRWSNKTXJBYH]{2}` anywhere in `text`.
pub(crate) fn first_ref_extract(text: &str) -> Option<String> {
    for (start, _) in text.char_indices() {
        let rest = &text[start..];
        let mut digit_bytes = 0usize;
        for c in rest.chars() {
            if !c.is_ascii_digit() {
                break;
            }
            digit_bytes += c.len_utf8();
        }
        if digit_bytes == 0 || !rest[digit_bytes..].starts_with('#') {
            continue;
        }
        let after = &rest[digit_bytes + 1..];
        let mut tail = after.chars();
        if let (Some(h1), Some(h2)) = (tail.next(), tail.next())
            && in_alphabet(h1)
            && in_alphabet(h2)
        {
            return Some(format!("{}#{}{}", &rest[..digit_bytes], h1, h2));
        }
    }
    None
}

/// `#([ZPMQVRWSNKTXJBYH]{2})\z`, the two hash letters at the very end.
pub(crate) fn trailing_hash(text: &str) -> Option<&str> {
    let mut tail = text.char_indices().rev();
    let (offset2, h2) = tail.next()?;
    let (_, h1) = tail.next()?;
    let (_, marker) = tail.next()?;
    if marker == '#' && in_alphabet(h1) && in_alphabet(h2) {
        Some(&text[offset2 - h1.len_utf8()..offset2 + h2.len_utf8()])
    } else {
        None
    }
}

/// The `\A\s*(?:>>>|>>)?\s*[0-9]+\s*#\s*[ZPMQVRWSNKTXJBYH]{2}\|` echoed-tag prefix,
/// as the byte length to drop.
pub(crate) fn hashline_prefix_len(text: &str) -> Option<usize> {
    let mut index = icu_space_run_len(text);
    if text[index..].starts_with(">>>") {
        index += 3;
    } else if text[index..].starts_with(">>") {
        index += 2;
    }
    index += icu_space_run_len(&text[index..]);
    let digits_start = index;
    for c in text[index..].chars() {
        if !c.is_ascii_digit() {
            break;
        }
        index += c.len_utf8();
    }
    if index == digits_start {
        return None;
    }
    index += icu_space_run_len(&text[index..]);
    if !text[index..].starts_with('#') {
        return None;
    }
    index += 1;
    index += icu_space_run_len(&text[index..]);
    let mut tail = text[index..].chars();
    let h1 = tail.next()?;
    if !in_alphabet(h1) {
        return None;
    }
    let h2 = tail.next()?;
    if !in_alphabet(h2) {
        return None;
    }
    if tail.next() != Some('|') {
        return None;
    }
    Some(index + h1.len_utf8() + h2.len_utf8() + 1)
}
