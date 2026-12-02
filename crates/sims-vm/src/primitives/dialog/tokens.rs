//! Replacing a dialog text's tokens: names, locals, and the hour.

use super::*;

/// Whether `text`, written for a career token, may hold one past its
/// first character, or end in the start of one: a pass searches again
/// from one past the place it wrote (0x44ca9f to 0x44cad3), so it would
/// find the token again and might never end. [`crate::Program::career_texts_end`]
/// is whether no text the career passes may write does.
pub(crate) fn may_hold_career_token(text: &str) -> bool {
    text.char_indices().skip(1).any(|(i, _)| {
        let rest = &text[i..];
        rest.starts_with('$')
            && CAREER
                .iter()
                .any(|token| rest.starts_with(token) || token.starts_with(rest))
    })
}

/// `text` with each `token` replaced by `name` as the formatter's passes
/// do it (0x4558a0, 0x455750): from the start, then from one past each
/// place replaced. Never called with a name for which [`never_ends`].
fn replace_each(text: &str, token: &str, name: &str) -> String {
    let mut text = text.to_owned();
    let mut from = 0;
    while let Some(at) = text
        .get(from..)
        .and_then(|t| t.find(token))
        .map(|i| i + from)
    {
        text.replace_range(at..at + token.len(), name);
        from = at + text[at..].chars().next().map_or(1, char::len_utf8);
    }
    text
}

/// Whether a name holds `token` past its first character. Replacing the
/// token with it ([`replace_each`]) never ends in the original: each
/// search goes on from one past the place replaced (0x4558a0, 0x455750),
/// and finds the token the name put back. A token made with the text
/// after the name uses some of that text up, so it ends.
pub(super) fn never_ends(token: &str, name: &str) -> bool {
    name.char_indices()
        .skip(1)
        .any(|(i, _)| name[i..].starts_with(token))
}

/// Outcome of formatting one string with `0x44bf1a`.
pub(crate) struct Formatted {
    /// The formatted text left by the passes.
    pub(crate) text: String,
    /// The portrait type written to the formatter's output slot
    /// (`[ebp+0x14]`): `None` keeps what a previous string wrote;
    /// `Some(guid)` replaces it.
    pub(crate) portrait: Option<u32>,
}

/// Replaces each `token` in `text` with `name` (`$Me`'s, `$Object`'s,
/// `$Neighbor`'s, at `at`), from the start and then from one past each
/// place replaced ([`replace_each`]). Fails loudly when the name is not
/// known (`None`), and when it holds the token past its first character,
/// so the pass would never end ([`never_ends`]).
pub(super) fn name_pass(
    text: String,
    token: &str,
    name: Option<&str>,
    what: &str,
    at: &str,
) -> Result<String, Trap> {
    if !text.contains(token) {
        return Ok(text);
    }
    let Some(name) = name else {
        return Err(Trap::unsupported(format!(
            "{what} `{token}` is replaced by a name that is not known (0x44bf1a, 0x4573d9, \
             {at}), and a name that holds `{token}` past its first character would never end \
             (0x4558a0, 0x455750): not ported"
        )));
    };
    if never_ends(token, name) {
        return Err(Trap::unsupported(format!(
            "{what} `{token}` is replaced by the name {name:?}, which holds it past its first \
             character, so the pass never ends (0x44bf1a, {at}, 0x4558a0, 0x455750)"
        )));
    }
    Ok(replace_each(&text, token, name))
}

/// The two numbers of a `$Local`, `$NeighborLocal`, `$TimeLocal`, or `$Job*`
/// token and where it ends, read as 0x44caf6 reads it from `end`, just after
/// the token's name: a `:` and digits, and an optional second `:` and digits.
/// Each number is its first 15 digits (0x44cb52 makes a string of 16 bytes
/// for them, and 0x46f925 adds no more than fit, 0x46f78d to 0x46f79d), by
/// the C runtime's 32-bit conversion (0x636029), which wraps; -1 when there
/// is none (0x44cb34, 0x44cb3e).
///
/// The digit test (0x636993) is handed each byte sign-extended (0x44cb70,
/// 0x44cbc3), so a byte above 0x7f is looked up below the C runtime's table,
/// and some pass as digits that the conversion reads as none: where the scan
/// meets one it fails loudly, naming `token`.
pub(super) fn local_token(
    bytes: &[u8],
    mut end: usize,
    what: &str,
    token: &str,
) -> Result<(i32, i32, usize), Trap> {
    let mut numbers = [-1i32; 2];
    for slot in &mut numbers {
        if bytes.get(end) != Some(&b':') {
            break;
        }
        end += 1;
        let digits = bytes[end..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if bytes.get(end + digits).is_some_and(|b| !b.is_ascii()) {
            return Err(Trap::unsupported(format!(
                "{what} `{token}` is read with digits up to a byte above 0x7f, which the \
                 original's digit test (0x636993) reads sign-extended (0x44bf1a, 0x44cb70): not \
                 ported"
            )));
        }
        if digits > 0 {
            *slot = bytes[end..end + digits].iter().take(15).fold(0i32, |n, d| {
                n.wrapping_mul(10).wrapping_add(i32::from(d - b'0'))
            });
        }
        end += digits;
    }
    Ok((numbers[0], numbers[1], end))
}

/// The place of local `n` when it is one of `count` (from 0, below the
/// count the tree has, frame +6, compared signed).
pub(super) fn in_locals(n: i32, count: usize) -> Option<usize> {
    usize::try_from(n).ok().filter(|&n| n < count)
}

/// `text` after one of the formatter's passes of a token read with its
/// numbers (0x44caf6, [`local_token`]): from the start, each token found
/// and its numbers are replaced by what `with` gives for them (0x4557c0,
/// 0x455750), or stay when it gives None; the search goes on from one
/// past the place found (`inc` before each 0x44caf6). A text that holds
/// the token past its first character would be found again and might
/// never end ([`never_ends`]): that fails loudly.
pub(super) fn local_pass(
    mut text: String,
    token: &str,
    what: &str,
    at: &str,
    mut with: impl FnMut(i32, i32) -> Result<Option<String>, Trap>,
) -> Result<String, Trap> {
    let mut from = 0;
    while let Some(place) = text
        .get(from..)
        .and_then(|t| t.find(token))
        .map(|i| i + from)
    {
        let (first, second, end) = local_token(text.as_bytes(), place + token.len(), what, token)?;
        if let Some(name) = with(first, second)? {
            if never_ends(token, &name) {
                return Err(Trap::unsupported(format!(
                    "{what} `{token}` is replaced by {name:?}, which holds it past its first \
                     character, so the pass never ends (0x44bf1a, {at})"
                )));
            }
            text.replace_range(place..end, &name);
        }
        from = place + text[place..].chars().next().map_or(1, char::len_utf8);
    }
    Ok(text)
}

/// Formats an hour in `[0, 24)` as `0x4a6ab1` -> `0x5fe51e` does in US
/// English (language 1): `sprintf("%2u:%.2u %s", display_hour, 0, suffix)`
/// (`0x6d8498`, `0x6d84b8`, `0x6d84bc`, `0x5d4f07`).
pub(super) fn format_hour(hour: i16) -> String {
    let suffix = if hour < 12 { "am" } else { "pm" };
    let display = if hour == 0 {
        12
    } else if hour > 12 {
        hour - 12
    } else {
        hour
    };
    format!("{display:2}:00 {suffix}")
}
