//! Struct field names from the object's attribute label table (`STR#` 256).
//!
//! The lift names each object attribute a tree uses `attr_N` (its slot). Many objects label
//! their attributes in `STR#` 256, one entry per slot ("Photo Taken", "State [ A | B ]"). The
//! last pass renames each `attr_N` whose label makes a usable identifier, and keeps the
//! renamed text only when it builds the same bytes: a field name is never in the file.

use super::*;

/// The attribute label table's ID.
const ATTRIBUTE_LABELS: u16 = 256;

/// The longest field name a label becomes (a longer label is a sentence, not a name).
const MAX_FIELD_NAME: usize = 40;

/// The US English labels of `iff`'s attribute label table, by slot.
pub(super) fn attribute_labels(iff: &Iff) -> BTreeMap<i16, String> {
    let Some(table) = iff.get(b"STR#", ATTRIBUTE_LABELS) else {
        return BTreeMap::new();
    };
    let Some(texts) = table::us_texts(iff.data(table)) else {
        return BTreeMap::new();
    };
    texts
        .into_iter()
        .enumerate()
        .filter_map(|(slot, raw)| {
            let slot = i16::try_from(slot).ok()?;
            let text: String = raw.iter().map(|&b| char::from(b)).collect();
            Some((slot, text))
        })
        .collect()
}

/// The field name a label makes: the label without its trailing `[..]` / `(..)` hints and
/// `?`, in snake case. `None` for a blank label, one that is "unused", one that starts with
/// a digit, and one longer than [`MAX_FIELD_NAME`].
pub(super) fn field_name(label: &str) -> Option<String> {
    let mut s = label.trim();
    loop {
        let before = s.len();
        for (open, close) in [('[', ']'), ('(', ')')] {
            if s.ends_with(close)
                && let Some(at) = s.rfind(open)
            {
                s = s[..at].trim_end();
            }
        }
        s = s.trim_end_matches('?').trim_end();
        if s.len() == before {
            break;
        }
    }
    let mut name = String::new();
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            name.push(ch.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('_') {
            name.push('_');
        }
    }
    let name = name.trim_end_matches('_').to_owned();
    (!name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.starts_with("unused")
        && !name.starts_with("attr_")
        && !name.starts_with("_pad")
        && name.len() <= MAX_FIELD_NAME)
        .then_some(name)
}

/// Each identifier-like word of `text` (outside string literals or not: a name the text
/// holds anywhere is never given).
fn words(text: &str) -> BTreeSet<&str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect()
}

/// The `attr_N` slots `text` names as whole words.
fn attr_slots(text: &str) -> BTreeSet<i16> {
    words(text)
        .into_iter()
        .filter_map(|w| w.strip_prefix("attr_")?.parse::<i16>().ok())
        .collect()
}

/// `segment` with each whole-word `attr_N` in `names` renamed.
fn rename_words(segment: &str, names: &BTreeMap<i16, String>) -> String {
    let mut out = String::with_capacity(segment.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        let renamed = word
            .strip_prefix("attr_")
            .and_then(|n| n.parse::<i16>().ok())
            .and_then(|n| names.get(&n));
        out.push_str(renamed.map_or(word.as_str(), String::as_str));
        word.clear();
    };
    for ch in segment.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            word.push(ch);
        } else {
            flush(&mut word, &mut out);
            out.push(ch);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// `text` with each whole-word `attr_N` in `names` renamed, outside string literals (line
/// comments included).
fn rename(text: &str, names: &BTreeMap<i16, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        // The next string literal or line comment.
        let at = rest.find(['"', '/']).unwrap_or(rest.len());
        out.push_str(&rename_words(&rest[..at], names));
        rest = &rest[at..];
        if let Some(after) = rest.strip_prefix("//") {
            let end = after.find('\n').unwrap_or(after.len());
            out.push_str("//");
            out.push_str(&rename_words(&after[..end], names));
            rest = &after[end..];
        } else if let Some(after) = rest.strip_prefix('"') {
            // The literal, escapes included, kept as is.
            let mut end = after.len();
            let mut escaped = false;
            for (i, ch) in after.char_indices() {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    end = i + 1;
                    break;
                }
            }
            out.push('"');
            out.push_str(&after[..end]);
            rest = &after[end..];
        } else if let Some(after) = rest.strip_prefix('/') {
            out.push('/');
            rest = after;
        }
    }
    out
}

impl Model {
    /// The names [`Self::name_fields`] gives the `attr_N` fields of `text`: each slot's
    /// label as [`field_name`] makes it, unless the name is reserved or the text already
    /// holds it (then `{name}_{slot}`, unless that is taken too).
    pub(super) fn field_names(&self, text: &str) -> BTreeMap<i16, String> {
        let taken_words = words(text);
        let reserved = reserved_tree_names();
        let mut given: BTreeSet<String> = BTreeSet::new();
        let mut names = BTreeMap::new();
        for slot in attr_slots(text) {
            let Some(base) = self.attribute_labels.get(&slot).and_then(|l| field_name(l)) else {
                continue;
            };
            let free = |n: &str| {
                !taken_words.contains(n)
                    && !reserved.contains(n)
                    && !given.contains(n)
                    && sims_antics::v2::parser::snake_case_ident(n) == n
            };
            let name = [base.clone(), format!("{base}_{slot}")]
                .into_iter()
                .find(|n| free(n));
            if let Some(name) = name {
                given.insert(name.clone());
                names.insert(slot, name);
            }
        }
        names
    }

    /// `text` with its `attr_N` fields named from the attribute label table, when that
    /// builds `iff_bytes` (the text's own build); else `text`.
    pub(super) fn name_fields(&self, text: String, iff_bytes: &[u8]) -> String {
        let names = self.field_names(&text);
        if names.is_empty() {
            return text;
        }
        let renamed = rename(&text, &names);
        if self.same_bytes(&renamed, iff_bytes) {
            renamed
        } else {
            text
        }
    }
}
