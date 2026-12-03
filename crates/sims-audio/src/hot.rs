//! HOT files: the sound tables that go with a HIT program.
//!
//! A HOT file is an INI-style text file with seven sections. Every one of
//! the install's 27 HOT files uses only these (checked by the gated test):
//!
//! - `[Options]`: `Version` and `LoadPriority`.
//! - `[EventMappingEquate]`: named numbers (`kSndobPlay=1`) the other
//!   sections may use in place of numbers.
//! - `[TrackData]`: `0xID=0xADDRESS`. A *track data* ID names an entry
//!   point of the HIT program; the address is a byte offset into the HIT
//!   file. HIT branch and call operands are track data IDs too.
//! - `[Patch]`: `ID=0,name,"path",...`. A *patch* is one sample file. The
//!   path is relative to the install (see [`crate::files`]). 24 patches
//!   of one download give a second name before the path; the path is the
//!   first quoted field.
//! - `[GlobalHitList]`: `ID=items`. A *hit list* is a set of patches a
//!   script picks from at random. *(code)* The original (0x57b9f9) reads
//!   each comma-separated item with `sscanf("%ld-%ld")`, both bounds
//!   starting at 0; a high bound of 0 becomes the low one, and every
//!   number from low to high is added. So a name adds patch 0, a dotted
//!   pair `2370.2376` adds 2370, `N-0` adds N and `0x10` adds 0. An empty
//!   item (two commas, or one first) makes the rest of the line one item
//!   (the split 0x5d4b47 returns nothing and the loop takes what is
//!   left), and so does the last item. A list ID given again replaces the
//!   list ([`hit_list_items`]).
//! - `[Track]`: `ID=0,name,volume,args,duck priority,group,loudness,@entry,patch`.
//!   A *track* is a sound object: the HIT entry point that runs it (a
//!   `@name` from the HSM file, or a number, read as a track data ID) and
//!   the patch it starts with (`@name`, a number, or 0 for none).
//! - `[EventMapping]`: `name=kind,track,...`. An *event* is what the game
//!   asks for by name, such as `Phone_ring`. `kind` says what to do with
//!   it (`kSndobPlay` = 1 plays the track). Some events give only a kind.
//!
//! *(code)* The original reads a HOT file a word at a time
//! (`fscanf("%s")`, 0x57b142), so a space would split a line; no install
//! HOT line has one, and this reads whole lines. The fields:
//!
//! - `[Track]` (0x57b676, the track built at 0x57d3ff): volume to
//!   register 18 (`vol`), args to +0x10, duck priority to register 25
//!   (`duckpri`), group to +0x320, loudness to register 57 (`Spl`), the
//!   entry to +0x31c and the patch to register 50 (`patch`).
//! - `[Patch]` (0x57b33b, built at 0x57f99b): everything before the first
//!   quote is passed over; the path is the install's root and the quoted
//!   path; the five flags after it are `IsLooped`, `IsStreamed`,
//!   `Preload`, `Is3d` and `IsHeadRelative`.
//! - `[EventMapping]` (0x571161): up to six fields, the rest ignored and
//!   missing ones 0.
//!
//! A field is a number when its first character is a digit, read as
//! 0x5d82c6 reads it ([`hot_number`]); `@name` in a `[Track]` field is a
//! symbol from the HSM files loaded so far ([`crate::module::Module`]);
//! anything else (a leading `-` too) is an equate of the file, 0 when
//! there is none (0x57b2a9). `[EventMapping]` has no symbols: an `@name`
//! there is an equate.

use crate::hsm::Symbols;
use crate::{Error, Result};
use std::collections::BTreeMap;

/// The most hit list entries one HOT file may hold, ranges expanded. The
/// install's largest holds 3,661; the cap keeps a hostile file from
/// expanding a few bytes of ranges into gigabytes.
pub const MAX_HIT_LIST_ENTRIES: usize = 100_000;

fn fail<T>(line: usize, message: impl Into<String>) -> Result<T> {
    Err(Error::text("HOT", line, message))
}

/// A field that names a number: a literal, an equate, or an HSM symbol
/// (`@name`). Kept as written; [`Hot::number`] resolves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Number(i64),
    Name(String),
    Symbol(String),
}

impl Value {
    /// Reads a field as 0x57b2a9 does; `symbols` says whether `@name` is
    /// a symbol (it is not in `[EventMapping]`, 0x571161).
    fn parse(text: &str, symbols: bool) -> Self {
        let text = text.trim();
        match text.strip_prefix('@') {
            Some(symbol) if symbols => Self::Symbol(symbol.to_owned()),
            _ if text.starts_with(|c: char| c.is_ascii_digit()) => Self::Number(hot_number(text)),
            _ => Self::Name(text.to_owned()),
        }
    }
}

/// Reads a number as the original's tables do (0x5d82c6): hexadecimal
/// after `0x` or `0X`, or when a letter `a` to `f` comes anywhere in the
/// text, else decimal; then `strtol`: digits up to the first that is not
/// one, clamped to 32 bits.
pub fn hot_number(text: &str) -> i64 {
    let text = text.trim_start();
    let hex_letter = text.bytes().any(|b| matches!(b, b'a'..=b'f' | b'A'..=b'F'));
    let (radix, rest) = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(rest) => (16, rest),
        None => (if hex_letter { 16 } else { 10 }, text),
    };
    strtol(rest, radix)
}

/// `strtol` without its prefix handling: an optional sign, then digits of
/// `radix` up to the first that is not one, clamped to 32 bits.
fn strtol(text: &str, radix: u32) -> i64 {
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let mut value: i64 = 0;
    for c in digits.chars() {
        let Some(digit) = c.to_digit(radix) else {
            break;
        };
        value = (value * i64::from(radix) + i64::from(digit)).min(1 << 32);
    }
    let value = if negative { -value } else { value };
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX))
}

/// The patches a `[GlobalHitList]` value lists, as 0x57b9f9 reads it.
/// None when they are more than `room`, so a few bytes of ranges cannot
/// expand into gigabytes (the original has no such cap).
pub fn hit_list_items(value: &str, room: usize) -> Option<Vec<u32>> {
    let mut patches = Vec::new();
    let mut rest = value;
    loop {
        // 0x5d4b47: the text before the next comma, which comes off with
        // it; nothing when there is no comma, and then (or for an empty
        // item) the item is all that is left, and it is the last.
        let (item, last) = match rest.split_once(',') {
            Some(("", after)) => (after, true),
            Some((item, after)) => {
                rest = after;
                (item, false)
            }
            None => (rest, true),
        };
        if !item.is_empty() {
            let (low, after) = scan_long(item);
            let high = match after.and_then(|after| after.strip_prefix('-')) {
                Some(after) => scan_long(after).0,
                None => 0,
            };
            let high = if high == 0 { low } else { high };
            if low <= high {
                // Counted wide, so a range of 2^32 items stays over `room`
                // where `usize` is 32 bits.
                let count = (i64::from(high) - i64::from(low) + 1) as u64;
                if patches.len() as u64 + count > room as u64 {
                    return None;
                }
                patches.extend((low..=high).map(|n| n as u32));
            }
        }
        if last {
            return Some(patches);
        }
    }
}

/// `sscanf`'s `%ld`: white space, an optional sign and decimal digits.
/// The number (0 when there are no digits) and, when there were digits,
/// the text after them.
fn scan_long(text: &str) -> (i32, Option<&str>) {
    let trimmed = text.trim_start();
    let sign = usize::from(trimmed.starts_with(['-', '+']));
    let digits = trimmed[sign..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    if digits == 0 {
        return (0, None);
    }
    let end = sign + digits;
    (strtol(&trimmed[..end], 10) as i32, Some(&trimmed[end..]))
}

/// Reads a decimal or `0x` hexadecimal number, with an optional sign.
pub fn number(text: &str) -> Option<i64> {
    let text = text.trim();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let value = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
            digits.parse().ok()?
        }
        None => return None,
    };
    Some(if negative { -value } else { value })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    pub name: String,
    /// The sample's path relative to the install.
    pub path: String,
    /// *(code)* Whether the patch's `IsStreamed` flag (register 38, `0x26`)
    /// is set: the second flag field after the quoted path is `1`, cleared
    /// when the path contains `"sounddata\\"` (`0x57b4a2`..`0x57b4bc`,
    /// `0x57b5b4`..`0x57b5d1`).
    pub is_streamed: bool,
    /// *(code)* Whether the patch's `Is3d` flag (register 26, `0x1a`) is set:
    /// the fourth flag field after the quoted path is `1`
    /// (`0x57b4fe`..`0x57b539`, `0x57fa2b`..`0x57fa34`).
    pub is_3d: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub name: String,
    pub volume: Value,
    pub args: Value,
    pub duck_priority: Value,
    pub group: Value,
    pub loudness: Value,
    /// The HIT entry point.
    pub entry: Value,
    /// The patch the track starts with.
    pub patch: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// What to do: 1 (`kSndobPlay`) plays `track`.
    pub kind: Value,
    pub track: Option<Value>,
    /// Further numbers, unused by the events this crate plays.
    pub rest: Vec<Value>,
}

/// One HOT file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hot {
    pub options: BTreeMap<String, String>,
    pub equates: BTreeMap<String, i64>,
    /// Track data ID to HIT address.
    pub track_data: BTreeMap<u32, u32>,
    pub patches: BTreeMap<u32, Patch>,
    /// Hit list ID to patch IDs, ranges expanded, in the order written
    /// ([`hit_list_items`]).
    pub hit_lists: BTreeMap<u32, Vec<u32>>,
    pub tracks: BTreeMap<u32, Track>,
    /// Event names as written, in file order; lookups ignore case.
    pub events: Vec<(String, Event)>,
    /// The IDs of the `[Patch]` and `[Track]` lines, in file order, but
    /// for ID 0, which the original's handlers skip (0x57b377,
    /// 0x57b6b2): the order it registers their objects in (see
    /// [`crate::registry`]).
    pub registered: Vec<(u32, Object)>,
}

/// What a `[Patch]` or `[Track]` line registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Object {
    Patch,
    Track,
}

impl Hot {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let text: String = bytes.iter().map(|&b| char::from(b)).collect();
        let mut hot = Self::default();
        let mut section = String::new();
        // Hit list entries so far, ranges expanded.
        let mut entries = 0usize;
        for (index, line) in text.split('\n').enumerate() {
            let line = line.trim_end_matches('\r');
            let number_of = index + 1;
            if line.trim().is_empty() || line.starts_with(';') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[') {
                let Some(name) = name.trim_end().strip_suffix(']') else {
                    return fail(number_of, "unclosed section name");
                };
                section = name.to_owned();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return fail(number_of, "line without =");
            };
            let id = || {
                number(key)
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| Error::text("HOT", number_of, format!("bad ID {key:?}")))
            };
            match section.as_str() {
                "Options" => {
                    hot.options.insert(key.to_owned(), value.trim().to_owned());
                }
                "EventMappingEquate" => {
                    // *(code)* 0x57baf6: the value as 0x5d82c6 reads it,
                    // whatever it starts with; a name given again
                    // replaces its value.
                    hot.equates.insert(key.to_owned(), hot_number(value));
                }
                "TrackData" => {
                    let address = number(value)
                        .and_then(|n| u32::try_from(n).ok())
                        .ok_or_else(|| Error::text("HOT", number_of, "bad address"))?;
                    hot.track_data.insert(id()?, address);
                }
                "Patch" => {
                    let fields: Vec<&str> = value.split(',').collect();
                    let Some(path_index) = fields.iter().position(|f| f.starts_with('"')) else {
                        return fail(number_of, "patch without a quoted path");
                    };
                    let path = fields[path_index].trim_matches('"').to_owned();
                    // *(code)* 0x57b4a2..0x57b539, 0x57b5b4..0x57b5d1: the
                    // second flag after the path sets `IsStreamed` (cleared
                    // when the path contains `"sounddata\\"`), and the fourth
                    // sets `Is3d` (register 26, `0x1a`).
                    let is_streamed = fields
                        .get(path_index + 2)
                        .and_then(|f| number(f))
                        .is_some_and(|n| n == 1)
                        && !path.to_ascii_lowercase().contains("sounddata\\");
                    let is_3d = fields
                        .get(path_index + 4)
                        .and_then(|f| number(f))
                        .is_some_and(|n| n == 1);
                    let id = id()?;
                    if id != 0 {
                        hot.registered.push((id, Object::Patch));
                    }
                    hot.patches.insert(
                        id,
                        Patch {
                            name: fields.get(1).unwrap_or(&"").to_string(),
                            path,
                            is_streamed,
                            is_3d,
                        },
                    );
                }
                "GlobalHitList" => {
                    let list = id()?;
                    let Some(patches) = hit_list_items(value, MAX_HIT_LIST_ENTRIES - entries)
                    else {
                        return fail(
                            number_of,
                            format!("hit lists hold more than {MAX_HIT_LIST_ENTRIES} entries"),
                        );
                    };
                    entries += patches.len();
                    hot.hit_lists.insert(list, patches);
                }
                "Track" => {
                    let fields: Vec<Value> =
                        value.split(',').map(|f| Value::parse(f, true)).collect();
                    if fields.len() < 9 {
                        return fail(number_of, "track with fewer than nine fields");
                    }
                    let name = value.split(',').nth(1).unwrap_or_default().to_owned();
                    let mut fields = fields.into_iter().skip(2);
                    let mut next = || fields.next().expect("nine fields");
                    let id = id()?;
                    if id != 0 {
                        hot.registered.push((id, Object::Track));
                    }
                    hot.tracks.insert(
                        id,
                        Track {
                            name,
                            volume: next(),
                            args: next(),
                            duck_priority: next(),
                            group: next(),
                            loudness: next(),
                            entry: next(),
                            patch: next(),
                        },
                    );
                }
                "EventMapping" => {
                    let mut fields = value.split(',').map(|f| Value::parse(f, false));
                    let kind = fields.next().expect("split gives one field");
                    let track = fields.next();
                    hot.events.push((
                        key.to_owned(),
                        Event {
                            kind,
                            track,
                            rest: fields.collect(),
                        },
                    ));
                }
                other => return fail(number_of, format!("unknown section [{other}]")),
            }
        }
        Ok(hot)
    }

    /// The number a value names: a literal, an equate of this file, or a
    /// symbol of `symbols`. None for a name no equate defines; a symbol
    /// `symbols` lacks is 0, as the original's lookup (0x57d1b2) gives.
    pub fn number(&self, value: &Value, symbols: &Symbols) -> Option<i64> {
        match value {
            Value::Number(n) => Some(*n),
            Value::Name(name) => self.equates.get(name).copied(),
            Value::Symbol(name) => Some(symbols.get(name).unwrap_or(0)),
        }
    }

    /// The event of that name, ignoring ASCII case. *(code)* The last of
    /// several with one name wins: each line replaces the one before in
    /// the manager's map (0x5723a1).
    pub fn event(&self, name: &str) -> Option<&Event> {
        self.events
            .iter()
            .rfind(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, e)| e)
    }
}
