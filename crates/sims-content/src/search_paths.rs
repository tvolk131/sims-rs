//! The original's semicolon-separated search-path lists.
//!
//! The avatar registry (`0x5835ed`) and the texture cache (`0x413ccc`)
//! join their folders into one string separated by `;` and hand it to the
//! path-list constructor (`0x5c2f41`), which splits it again and
//! normalizes each piece (`0x5c3136`). Splitting is not the inverse of
//! joining: a folder name holding a `;` becomes two entries, and every
//! relative entry gains a leading `.\`. [`split`] is that constructor.
//! [`mount_key`] maps an entry back to the key [`crate::index::MountedFiles`]
//! files a root-relative folder under.
//!
//! Where the original reads past the end of the string, runs off its stack
//! buffer, or looks up a byte from 0x80 to 0xfe in its C-locale tables
//! (`movsx` makes it a negative index below `EOF`; 0xff becomes `EOF`
//! itself, which the tables hold), the port fails with
//! [`Error::Unsupported`] instead of guessing.

use crate::{Error, Result};

/// The length the constructor's token buffer holds, terminator included
/// (`[ebp-0x120]`, 256 bytes).
const TOKEN_BUFFER: usize = 256;

/// Splits `list` as `0x5c2f41` does.
///
/// - A list starting with `;` gives an empty first entry that is not
///   normalized (`0x5c2f6c..0x5c2f91`), and splitting continues at the
///   next byte.
/// - Every entry takes its first byte unconditionally and then runs up to
///   the next `;` or the end (`0x5c2f94..0x5c2fad`). So `"a;;b"` gives
///   `a` and `;b`.
/// - After each `;`, white space (C-locale `isspace`, `0x6369e8`) is
///   skipped (`0x5c2fef..0x5c2ffe`). A list's first entry keeps its
///   leading white space.
/// - Each entry is normalized by [`normalize`] (`0x5c2fd0`).
///
/// Fails where the original's behaviour is not defined:
/// - an empty list, a lone `;`, or a list ending in `;` (optionally
///   followed by white space), where the entry's first byte is the
///   terminator and the original reads past it;
/// - an entry of 256 bytes or more, which overflows the token buffer;
/// - a byte from 0x80 to 0xfe that `isspace` would look up (see
///   [`ctype`]);
/// - a NUL inside `list`, which the original's C string cannot hold.
pub(crate) fn split(list: &[u8]) -> Result<Vec<Vec<u8>>> {
    let unsupported = |why: &str| {
        Err(Error::Unsupported(format!(
            "0x5c2f41 search-path list {:?}: {why}",
            String::from_utf8_lossy(list)
        )))
    };
    if list.contains(&0) {
        return unsupported("a NUL byte inside the list");
    }
    let mut entries = Vec::new();
    let mut at = 0;
    if list.first() == Some(&b';') {
        entries.push(Vec::new());
        at = 1;
    }
    loop {
        if at >= list.len() {
            return unsupported("an entry starts at the end of the list");
        }
        let start = at;
        at += 1;
        while at < list.len() && list[at] != b';' {
            at += 1;
        }
        let token = &list[start..at];
        if token.len() >= TOKEN_BUFFER {
            return unsupported("an entry of 256 bytes or more");
        }
        entries.push(normalize(token)?);
        if at == list.len() {
            return Ok(entries);
        }
        // `at` is on a `;`: skip it and any white space after it.
        loop {
            at += 1;
            match list.get(at).map(|&byte| ctype(byte)) {
                Some(None) => return unsupported("a byte from 0x80 to 0xfe after a `;`"),
                Some(Some(byte)) if is_space(byte) => {}
                _ => break,
            }
        }
    }
}

/// Normalizes one entry as `0x5c3136` does.
///
/// Every `/` becomes `\`. The entry is kept as it is when it is absolute
/// or already relative to `.`:
/// - a drive letter (`isalpha`, `0x636915`) followed by `:\`. `isalpha`
///   reads the first byte of every entry 3 bytes long or more
///   (`0x5c3167..0x5c3172`), before the `:` test;
/// - `.\` followed by anything;
/// - `\\` followed by a letter (a UNC name);
/// - exactly `.`.
///
/// Anything else gains a leading `.\` (`0x6d2c60`). Then a `\` is
/// appended unless the entry already ends in one. The tests use the
/// length before any prefix is added, and an empty entry becomes `.\`.
///
/// Fails when the byte a drive or UNC test hands `isalpha` is from 0x80 to
/// 0xfe (see [`ctype`]).
pub(crate) fn normalize(token: &[u8]) -> Result<Vec<u8>> {
    let mut path: Vec<u8> = token
        .iter()
        .map(|&byte| if byte == b'/' { b'\\' } else { byte })
        .collect();
    let letter = |byte: u8| match ctype(byte) {
        None => Err(Error::Unsupported(format!(
            "0x5c3136 search path {:?}: isalpha of a byte from 0x80 to 0xfe",
            String::from_utf8_lossy(token)
        ))),
        Some(byte) => Ok(byte.is_ascii_alphabetic()),
    };
    // The tests in 0x5c3136's order, each on the length before any prefix.
    let drive = path.len() >= 3 && letter(path[0])? && path[1..3] == *b":\\";
    let kept = drive
        || path.starts_with(b".\\")
        || (path.len() >= 3 && path.starts_with(b"\\\\") && letter(path[2])?)
        || path == b".";
    if !kept {
        path.splice(0..0, *b".\\");
    }
    if path.last() != Some(&b'\\') {
        path.push(b'\\');
    }
    Ok(path)
}

/// The byte a C-locale classifier sees after `movsx`: an ASCII byte as it
/// is, 0xff as `EOF` (which no class holds, so 0 stands for it), and None
/// for 0x80 to 0xfe, which index below the table.
fn ctype(byte: u8) -> Option<u8> {
    match byte {
        0..=0x7f => Some(byte),
        0xff => Some(0),
        _ => None,
    }
}

/// The C-locale `isspace` (`0x6369e8`, ctype mask 8) of an ASCII byte.
fn is_space(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | 0x0b | 0x0c | b'\r' | b' ')
}

/// The [`crate::index::MountedFiles`] key of a normalized entry: the
/// entry without its leading `.\`, folded as the file map folds names
/// (`0x5b96c8`), ending in `\`.
///
/// Fails for an entry the port cannot mount under the install root: an
/// absolute path (a drive letter or a UNC name), the root itself (`.`,
/// `.\`), or a path with an empty, `.` or `..` part.
pub(crate) fn mount_key(entry: &[u8]) -> Result<Vec<u8>> {
    let unsupported = |why: &str| {
        Err(Error::Unsupported(format!(
            "search path {:?}: {why}",
            String::from_utf8_lossy(entry)
        )))
    };
    let Some(relative) = entry.strip_prefix(b".\\") else {
        return unsupported("not relative to the install root");
    };
    let Some(inner) = relative.strip_suffix(b"\\") else {
        return unsupported("the install root itself");
    };
    if inner
        .split(|&byte| byte == b'\\')
        .any(|part| part.is_empty() || part == b"." || part == b"..")
    {
        return unsupported("an empty, `.` or `..` part");
    }
    Ok(crate::file_table::key(relative))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(list: &[u8]) -> Vec<Vec<u8>> {
        split(list).unwrap()
    }

    fn refused(list: &[u8]) -> String {
        match split(list) {
            Err(Error::Unsupported(message)) => message,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn splits_at_semicolons_and_prefixes_relative_entries() {
        assert_eq!(
            entries(b"GameData/Skins;Downloads\\Hat\\"),
            [
                b".\\GameData\\Skins\\".to_vec(),
                b".\\Downloads\\Hat\\".to_vec()
            ]
        );
    }

    #[test]
    fn skips_white_space_only_after_a_semicolon() {
        assert_eq!(
            entries(b" a; \t\r\nb;\x0b\x0cc"),
            [b".\\ a\\".to_vec(), b".\\b\\".to_vec(), b".\\c\\".to_vec()]
        );
        // Trailing white space stays part of the entry.
        assert_eq!(entries(b"a ;b"), [b".\\a \\".to_vec(), b".\\b\\".to_vec()]);
    }

    #[test]
    fn an_entry_takes_its_first_byte_unconditionally() {
        assert_eq!(entries(b"a;;b"), [b".\\a\\".to_vec(), b".\\;b\\".to_vec()]);
        assert_eq!(entries(b"a; ;b"), [b".\\a\\".to_vec(), b".\\;b\\".to_vec()]);
        // A `;` after `;` starts an entry, so this list does not end in one.
        assert_eq!(entries(b"a;;"), [b".\\a\\".to_vec(), b".\\;\\".to_vec()]);
        assert_eq!(
            entries(b"a;;;b"),
            [b".\\a\\".to_vec(), b".\\;\\".to_vec(), b".\\b\\".to_vec()]
        );
    }

    #[test]
    fn a_leading_semicolon_gives_an_empty_entry_that_is_not_normalized() {
        assert_eq!(entries(b";a"), [b"".to_vec(), b".\\a\\".to_vec()]);
        // No white space is skipped after the leading `;` ...
        assert_eq!(entries(b"; a"), [b"".to_vec(), b".\\ a\\".to_vec()]);
        // ... and the byte after it starts an entry even when it is a `;`.
        assert_eq!(entries(b";;a"), [b"".to_vec(), b".\\;a\\".to_vec()]);
    }

    #[test]
    fn keeps_absolute_and_dot_relative_entries() {
        assert_eq!(
            entries(b"C:/Sims;.\\x;\\\\server\\share;."),
            [
                b"C:\\Sims\\".to_vec(),
                b".\\x\\".to_vec(),
                b"\\\\server\\share\\".to_vec(),
                b".\\".to_vec(),
            ]
        );
        // A drive letter needs its `\`, and a UNC name a letter after `\\`.
        assert_eq!(normalize(b"C:").unwrap(), b".\\C:\\");
        assert_eq!(normalize(b"1:\\x").unwrap(), b".\\1:\\x\\");
        assert_eq!(normalize(b"\\\\1x").unwrap(), b".\\\\\\1x\\");
        assert_eq!(normalize(b"\\\\").unwrap(), b".\\\\\\");
        // `.` alone is kept; `..` and `.x` are not.
        assert_eq!(normalize(b"../x").unwrap(), b".\\..\\x\\");
        assert_eq!(normalize(b"..").unwrap(), b".\\..\\");
        assert_eq!(normalize(b".x").unwrap(), b".\\.x\\");
        assert_eq!(normalize(b".\\").unwrap(), b".\\");
    }

    #[test]
    fn appends_one_backslash_unless_one_ends_the_entry() {
        assert_eq!(normalize(b"a/").unwrap(), b".\\a\\");
        assert_eq!(normalize(b"a//").unwrap(), b".\\a\\\\");
        assert_eq!(normalize(b"").unwrap(), b".\\");
    }

    #[test]
    fn refuses_what_the_original_leaves_undefined() {
        for list in [b"".as_slice(), b";", b"a;", b"a; \t", b"a\0b"] {
            refused(list);
        }
        let long = vec![b'a'; 255];
        assert_eq!(entries(&long)[0].len(), 255 + 3);
        let long = vec![b'a'; 256];
        assert!(refused(&long).contains("256 bytes"));
        let second = [b"a;".as_slice(), &[b'b'; 256]].concat();
        assert!(refused(&second).contains("256 bytes"));
        assert!(refused(b"a;\xe9").contains("0x80 to 0xfe"));
        assert!(refused(b"a; \xa0b").contains("0x80 to 0xfe"));
        // 0xff is `EOF` to `isspace`: not white space, and no error.
        assert_eq!(
            entries(b"a;\xffx"),
            [b".\\a\\".to_vec(), b".\\\xffx\\".to_vec()]
        );
        // A byte above 0x7f elsewhere is copied as it is.
        assert_eq!(
            entries(b"\xe9;b\xa0"),
            [b".\\\xe9\\".to_vec(), b".\\b\xa0\\".to_vec()]
        );
        assert!(normalize(b"\xc0:\\x").is_err());
        assert!(normalize(b"\\\\\xc0x").is_err());
        // `isalpha` reads the first byte of any entry of 3 bytes or more.
        assert!(normalize(b"\xc0:x").is_err());
        assert!(normalize(b"\xe9xy").is_err());
        assert_eq!(normalize(b"\xe9x").unwrap(), b".\\\xe9x\\");
        assert_eq!(normalize(b"\xff:\\x").unwrap(), b".\\\xff:\\x\\");
        assert_eq!(normalize(b"\\\\\xffx").unwrap(), b".\\\\\\\xffx\\");
    }

    #[test]
    fn maps_entries_to_mount_keys() {
        assert_eq!(
            mount_key(b".\\GameData\\Skins\\").unwrap(),
            b"gamedata\\skins\\"
        );
        assert_eq!(
            mount_key(b".\\Downloads\\A;\\").unwrap(),
            b"downloads\\a;\\"
        );
        for entry in [
            b"".as_slice(),
            b".\\",
            b"C:\\Sims\\",
            b"\\\\server\\share\\",
            b".\\..\\x\\",
            b".\\a\\.\\b\\",
            b".\\a\\\\",
            b".\\\\\\",
        ] {
            assert!(mount_key(entry).is_err(), "{entry:?}");
        }
    }
}
