//! Code page 1252 text, row descriptors, ages and gender codes.

/// Encodes a single character into its Windows-1252 byte, preserving ASCII case.
fn cp1252_byte(ch: char) -> Option<u8> {
    let code = ch as u32;
    if code <= 0x7f || (0xa0..=0xff).contains(&code) {
        return Some(code as u8);
    }
    match ch {
        '\u{20ac}' => Some(0x80),
        '\u{0081}' => Some(0x81),
        '\u{201a}' => Some(0x82),
        '\u{0192}' => Some(0x83),
        '\u{201e}' => Some(0x84),
        '\u{2026}' => Some(0x85),
        '\u{2020}' => Some(0x86),
        '\u{2021}' => Some(0x87),
        '\u{02c6}' => Some(0x88),
        '\u{2030}' => Some(0x89),
        '\u{0160}' => Some(0x8a),
        '\u{2039}' => Some(0x8b),
        '\u{0152}' => Some(0x8c),
        '\u{008d}' => Some(0x8d),
        '\u{017d}' => Some(0x8e),
        '\u{008f}' => Some(0x8f),
        '\u{0090}' => Some(0x90),
        '\u{2018}' => Some(0x91),
        '\u{2019}' => Some(0x92),
        '\u{201c}' => Some(0x93),
        '\u{201d}' => Some(0x94),
        '\u{2022}' => Some(0x95),
        '\u{2013}' => Some(0x96),
        '\u{2014}' => Some(0x97),
        '\u{02dc}' => Some(0x98),
        '\u{2122}' => Some(0x99),
        '\u{0161}' => Some(0x9a),
        '\u{203a}' => Some(0x9b),
        '\u{0153}' => Some(0x9c),
        '\u{009d}' => Some(0x9d),
        '\u{017e}' => Some(0x9e),
        '\u{0178}' => Some(0x9f),
        _ => None,
    }
}

/// Encodes `s` into Windows-1252 bytes (falling back to UTF-8 for characters
/// outside Windows-1252), preserving case.
pub(crate) fn encode_cp1252(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for ch in s.chars() {
        if let Some(b) = cp1252_byte(ch) {
            out.push(b);
        } else {
            let mut buf = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        }
    }
    out
}

/// Returns the longest prefix of `s` whose Windows-1252 byte encoding fits
/// within `max_bytes`.
pub(crate) fn truncate_cp1252(s: &str, max_bytes: usize) -> &str {
    let mut used = 0usize;
    for (idx, ch) in s.char_indices() {
        let len = if cp1252_byte(ch).is_some() {
            1
        } else {
            ch.len_utf8()
        };
        if used + len > max_bytes {
            return &s[..idx];
        }
        used += len;
    }
    s
}

/// Parses a `STR# 200` outfit descriptor (`0x5874ca`) into `(suit, texture)`.
///
/// Copies at most 255 Windows-1252 bytes (`0x5874fa`–`0x58752c`) before
/// splitting on `;` (`second_half == false` takes the first half, `true` takes
/// the second half when `;` is present), then splits on `,`:
/// - `suit` (before `,`, or the whole half when `,` is absent) is lowercased in
///   ASCII (`0x5875d7` → `0x46f8f7` with a comma; `0x5875bc` loads `ecx = [ebp + 0xc]`
///   and jumps directly to `0x587670: call 0x46f8f7`, skipping `0x58766d`, so bare
///   suit names are lowercased too);
/// - `texture` (after `,`): when it contains `=`, the prefix through `=` keeps
///   its original case while the value after `=` is lowercased (`0x587612`–
///   `0x58765c`); otherwise the whole texture is lowercased (`0x587670`).
pub(crate) fn parse_row_descriptor(row: &str, second_half: bool) -> (String, String) {
    let row = truncate_cp1252(row, 255);
    let half = if second_half {
        match row.find(';') {
            Some(pos) => &row[pos + 1..],
            None => "",
        }
    } else {
        match row.find(';') {
            Some(pos) => &row[..pos],
            None => row,
        }
    };
    let (suit_raw, tex_raw) = match half.find(',') {
        Some(pos) => (&half[..pos], Some(&half[pos + 1..])),
        None => (half, None),
    };
    let suit = suit_raw.to_ascii_lowercase();
    let texture = match tex_raw {
        None => String::new(),
        Some(rest) => match rest.find('=') {
            Some(eq) => {
                let mut out = String::with_capacity(rest.len());
                out.push_str(&rest[..=eq]);
                out.push_str(&rest[eq + 1..].to_ascii_lowercase());
                out
            }
            None => rest.to_ascii_lowercase(),
        },
    };
    (suit, texture)
}

/// Parses an ASCII integer prefix the way CRT `atoi` does (`0x58a712`, `0x40cbdd`).
pub(crate) fn atoi_age(s: &str) -> i32 {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
        i += 1;
    }
    let neg = if i < bytes.len() && bytes[i] == b'-' {
        i += 1;
        true
    } else {
        if i < bytes.len() && bytes[i] == b'+' {
            i += 1;
        }
        false
    };
    let mut acc: i32 = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        acc = acc
            .wrapping_mul(10)
            .wrapping_add(i32::from(bytes[i] - b'0'));
        i += 1;
    }
    if neg { acc.wrapping_neg() } else { acc }
}

/// Native gender code returned by `0x40ccac`: `0` male, `1` female, `2`
/// dogmale, `3` dogfemale, `4` catmale, `5` catfemale, `-1` unknown/missing.
pub(crate) fn profile_gender_code(gender: Option<&str>) -> i32 {
    let Some(g) = gender else {
        return -1;
    };
    const GENDERS: [&str; 6] = [
        "male",
        "female",
        "dogmale",
        "dogfemale",
        "catmale",
        "catfemale",
    ];
    GENDERS
        .iter()
        .position(|name| name.eq_ignore_ascii_case(g))
        .map_or(-1, |idx| idx as i32)
}
