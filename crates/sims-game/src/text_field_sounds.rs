//! The error sounds of the 1.91 text field (`cTSWinTextEdit2`, class
//! `0x5f19f5`), shared by every field `sims-game` drives.
//!
//! The field keeps two sound names, both `UI_Error` (`0x6d7be0`) unless
//! its owner stores another:
//!
//! - `+0x1a8`, played when the name filter (`0x5f4bfa`) refuses a typed
//!   character (`0x5f298d`). The filter is on only where `0x5f4bed` turns
//!   it on, and the only caller is the Create-a-Family family name
//!   (`0x548930`), so no other field ever plays `+0x1a8`.
//! - `+0x19c`, played when a typed character does not fit (the insert
//!   `0x5f32bc` or the overwrite `0x5f347b` fails, `0x5f29c3`) and when a
//!   paste does not fit (`0x5f47be`). The paste cuts the text to the room
//!   left and still plays when part of it went in.
//!
//! Control characters never reach either path: the key handler
//! (`0x5f2530`) takes them as editing keys, silently.

use sims_ui::dialog::{clipboard_text, single_line_text};

/// A text field's default error sound (`0x6d7be0`), in both `+0x19c` and
/// `+0x1a8`.
pub const TEXT_FIELD_ERROR: &str = "UI_Error";

/// The neighborhood's text field error (`0x6cd6c4`): the Create-a-Sim
/// first name and bio store it in `+0x19c` (`0x546636`, `0x546783`), the
/// Create-a-Family family name in `+0x19c` and `+0x1a8` (`0x548894`,
/// `0x5488aa`).
pub const NHOOD_TEXT_ERROR: &str = "UI_NHood_error";

/// The characters the name filter refuses (`0x675574`, 20 bytes,
/// compared at `0x5f4c32`).
pub const NAME_FILTER: [char; 20] = [
    '\\', '/', '|', '*', '?', ':', '<', '>', '"', '\'', '%', '(', ')', '&', ';', '@', '!', '#',
    ',', '.',
];

/// Whether the name filter (`0x5f4bfa`) refuses `ch`.
pub fn name_filter_refuses(ch: char) -> bool {
    NAME_FILTER.contains(&ch)
}

/// Whether a multiline field made for Windows text (`cWinEditBio`) takes
/// `ch`: what `sims_ui::dialog::DialogState::insert` accepts there.
pub fn bio_accepts(ch: char) -> bool {
    (ch >= ' ' || ch == '\n')
        && sims_formats::strings::encode_western(ch.encode_utf8(&mut [0; 4])).is_some()
}

/// How many characters a dialog field's paste of `clipboard` would insert
/// with room to spare (`0x5f473f`): the clipboard cleaned as the original
/// cleans it, then, in a single-line field, its control characters
/// dropped.
pub fn dialog_paste_len(clipboard: &str, single_line: bool) -> usize {
    let cleaned = clipboard_text(clipboard);
    if single_line {
        single_line_text(&cleaned).chars().count()
    } else {
        cleaned.chars().count()
    }
}

/// [`dialog_paste_len`] for the Edit Bio field, which keeps only what
/// [`bio_accepts`].
pub fn bio_paste_len(clipboard: &str) -> usize {
    clipboard_text(clipboard)
        .chars()
        .filter(|&ch| bio_accepts(ch))
        .count()
}

/// The characters a paste inserted: the field's length after it, less its
/// length before with the replaced selection taken out.
pub fn pasted(before: usize, selected: usize, after: usize) -> usize {
    (after + selected).saturating_sub(before)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_filter_refuses_its_twenty_characters_only() {
        for ch in "\\/|*?:<>\"'%()&;@!#,.".chars() {
            assert!(name_filter_refuses(ch), "{ch:?}");
        }
        for ch in "aZ0 -_$^~[]{}+=`é".chars() {
            assert!(!name_filter_refuses(ch), "{ch:?}");
        }
    }

    #[test]
    fn a_paste_counts_what_the_field_would_keep() {
        assert_eq!(dialog_paste_len("ab\r\ncd", true), 4);
        assert_eq!(dialog_paste_len("ab\r\ncd", false), 5);
        assert_eq!(dialog_paste_len("a\tb", true), 6);
        assert_eq!(bio_paste_len("ab\r\ncd"), 5);
        assert_eq!(pasted(10, 2, 12), 4);
        assert_eq!(pasted(10, 0, 10), 0);
    }
}
