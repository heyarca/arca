//! Tags: the two-letter line ids, XXH32, and the tagged-line formatters.

/// The sixteen letters the two-letter ids draw from, in the engine's fixed order.
const ALPHABET: [char; 16] = [
    'Z', 'P', 'M', 'Q', 'V', 'R', 'W', 'S', 'N', 'K', 'T', 'X', 'J', 'B', 'Y', 'H',
];

/// The two-letter id of a line: XXH32 of the line without "\r" and without trailing
/// white space, mod 256. The seed is 0 when the line has a letter or number, else the
/// line number, so blank and punctuation-only lines still get distinct ids. Leading
/// white space counts.
pub fn line_hash(number: i64, text: &str) -> String {
    let without_cr: String = text.chars().filter(|c| *c != '\r').collect();
    let trimmed = trim_trailing_white_space(&without_cr);
    let seed = if trimmed.chars().any(crate::text::is_letter_or_digit) {
        0
    } else {
        number as u32
    };
    let hash = xxh32(trimmed.as_bytes(), seed);
    let index = (hash % 256) as u8;
    let hi = ALPHABET[(index >> 4) as usize];
    let lo = ALPHABET[(index & 0x0F) as usize];
    [hi, lo].iter().collect()
}

/// `N#ID`, the tag a line edit is addressed by.
pub fn tag(number: i64, text: &str) -> String {
    format!("{}#{}", number, line_hash(number, text))
}

/// `N#ID|text`, one tagged line as the caller sees it.
pub fn format_line(number: i64, text: &str) -> String {
    format!("{}#{}|{}", number, line_hash(number, text), text)
}

/// One `N#ID|text` line per entry, numbered from 1, joined with "\n".
pub fn format(lines: &[String]) -> String {
    lines
        .iter()
        .enumerate()
        .map(|(offset, line)| format_line(offset as i64 + 1, line))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Splits text at "\n" into lines; empty text has no lines.
pub fn lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    text.split('\n').map(String::from).collect()
}

fn trim_trailing_white_space(text: &str) -> &str {
    match text
        .char_indices()
        .rev()
        .find(|(_, c)| !crate::text::is_white_space(*c))
    {
        Some((index, c)) => &text[..index + c.len_utf8()],
        None => "",
    }
}

/// XXH32 with the reference implementation's 32-bit rounds, as the Swift port runs it.
pub(crate) fn xxh32(input: &[u8], seed: u32) -> u32 {
    const PRIME1: u32 = 0x9E37_79B1;
    const PRIME2: u32 = 0x85EB_CA77;
    const PRIME3: u32 = 0xC2B2_AE3D;
    const PRIME4: u32 = 0x27D4_EB2F;
    const PRIME5: u32 = 0x1656_67B1;

    fn rotl(value: u32, bits: u32) -> u32 {
        value.rotate_left(bits)
    }
    fn word(input: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes([
            input[offset],
            input[offset + 1],
            input[offset + 2],
            input[offset + 3],
        ])
    }
    fn round(accumulator: u32, value: u32) -> u32 {
        rotl(accumulator.wrapping_add(value.wrapping_mul(PRIME2)), 13).wrapping_mul(PRIME1)
    }

    let length = input.len();
    let mut offset = 0usize;
    let mut hash;
    if length >= 16 {
        let mut v1 = seed.wrapping_add(PRIME1).wrapping_add(PRIME2);
        let mut v2 = seed.wrapping_add(PRIME2);
        let mut v3 = seed;
        let mut v4 = seed.wrapping_sub(PRIME1);
        while offset <= length - 16 {
            v1 = round(v1, word(input, offset));
            v2 = round(v2, word(input, offset + 4));
            v3 = round(v3, word(input, offset + 8));
            v4 = round(v4, word(input, offset + 12));
            offset += 16;
        }
        hash = rotl(v1, 1)
            .wrapping_add(rotl(v2, 7))
            .wrapping_add(rotl(v3, 12))
            .wrapping_add(rotl(v4, 18));
    } else {
        hash = seed.wrapping_add(PRIME5);
    }
    hash = hash.wrapping_add(length as u32);
    while offset + 4 <= length {
        hash = rotl(
            hash.wrapping_add(word(input, offset).wrapping_mul(PRIME3)),
            17,
        )
        .wrapping_mul(PRIME4);
        offset += 4;
    }
    while offset < length {
        hash = rotl(
            hash.wrapping_add(u32::from(input[offset]).wrapping_mul(PRIME5)),
            11,
        )
        .wrapping_mul(PRIME1);
        offset += 1;
    }
    hash = (hash ^ (hash >> 15)).wrapping_mul(PRIME2);
    hash = (hash ^ (hash >> 13)).wrapping_mul(PRIME3);
    hash ^ (hash >> 16)
}
