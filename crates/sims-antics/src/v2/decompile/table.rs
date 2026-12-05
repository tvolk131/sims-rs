//! The interaction table as `#[interaction(..)]` attributes on its trees (v3.0 Stage 3A).

use super::*;
use sims_formats::behavior::{Interaction, MotiveAdvertisement};

/// The motive names `advertises = [..]` takes, by motive index.
const MOTIVES: [(usize, &str); 10] = [
    (3, "mood"),
    (5, "energy"),
    (6, "comfort"),
    (7, "hunger"),
    (8, "hygiene"),
    (9, "bladder"),
    (11, "alertness"),
    (13, "room"),
    (14, "social"),
    (15, "fun"),
];

/// An `#[interaction(..)]` value of a float: its shortest round-tripping decimal, with a `.`.
fn float_text(v: f32) -> String {
    let s = format!("{v}");
    if s.contains('.') { s } else { format!("{s}.0") }
}

/// A table entry's motives without the trailing ones that advertise nothing.
fn read_ads(motives: &[MotiveAdvertisement]) -> &[MotiveAdvertisement] {
    let n = motives
        .iter()
        .rposition(|m| (m.minimum, m.delta, m.personality) != (0, 0, 0))
        .map_or(0, |i| i + 1);
    &motives[..n]
}

/// Whether two table entries mean the same to the VM (their labels compared apart).
fn same_entry(a: &Interaction, b: &Interaction) -> bool {
    let ads = |x: &Interaction| -> Vec<(i16, i16, u16)> {
        read_ads(&x.motives)
            .iter()
            .map(|m| (m.minimum, m.delta, m.personality))
            .collect()
    };
    (a.action, a.test, a.flags, a.flags2, a.autonomy)
        == (b.action, b.test, b.flags, b.flags2, b.autonomy)
        && (a.attenuation_code, a.attenuation.to_bits(), a.joining_index)
            == (b.attenuation_code, b.attenuation.to_bits(), b.joining_index)
        && ads(a) == ads(b)
}

/// The `advertises = [..]` entries of `motives`, or `None` when one is at an index with no name.
fn advertises(motives: &[MotiveAdvertisement]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for (i, m) in read_ads(motives).iter().enumerate() {
        if (m.minimum, m.delta, m.personality) == (0, 0, 0) {
            continue;
        }
        let (_, name) = MOTIVES.iter().find(|(n, _)| *n == i)?;
        let mut opts = Vec::new();
        if m.minimum != -100 {
            opts.push(format!("min: {}", m.minimum));
        }
        if m.personality != 0 {
            opts.push(format!("personality: {}", m.personality));
        }
        let delta = if m.delta > 0 {
            format!("+{}", m.delta)
        } else {
            m.delta.to_string()
        };
        out.push(if opts.is_empty() {
            format!("{name} {delta}")
        } else {
            format!("{name} {delta} ({})", opts.join(", "))
        });
    }
    Some(out)
}

/// Whether `after` differs from `before` only in words where it now reads as `original`.
fn closer(original: &[u8], before: &[u8], after: &[u8]) -> bool {
    before == after
        || (original.len() == before.len()
            && before.len() == after.len()
            && original
                .chunks(2)
                .zip(before.chunks(2))
                .zip(after.chunks(2))
                .all(|((o, a), b)| a == b || b == o))
}

/// A pie-string table's labels as a US English game reads them, by string index: the
/// US English run of a localized table, every entry of a plain one.
fn us_texts(data: &[u8]) -> Option<Vec<Vec<u8>>> {
    use sims_formats::strings::Format;
    let table = StringTable::parse(data).ok()?;
    match table.format {
        Format::MacResource => None,
        Format::Localized => {
            let english: Vec<usize> = table
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| e.language == 1)
                .map(|(n, _)| n)
                .collect();
            if english.windows(2).any(|w| w[1] != w[0] + 1) {
                return None;
            }
            Some(
                english
                    .into_iter()
                    .map(|n| table.entries[n].raw_text.clone())
                    .collect(),
            )
        }
        _ => Some(table.entries.into_iter().map(|e| e.raw_text).collect()),
    }
}

/// How many languages besides US English a localized pie-string table holds (0 for any
/// other table).
fn other_languages(data: &[u8]) -> usize {
    use sims_formats::strings::Format;
    match StringTable::parse(data) {
        Ok(table) if table.format == Format::Localized => table
            .entries
            .iter()
            .map(|e| e.language)
            .filter(|&l| l != 1)
            .collect::<BTreeSet<_>>()
            .len(),
        _ => 0,
    }
}

/// Whether two built objects hold the same `BHAV` chunks (IDs, labels and bytes).
fn same_trees(a: &[u8], b: &[u8]) -> bool {
    let trees = |bytes: &[u8]| -> Option<Vec<(u16, String, Vec<u8>)>> {
        let iff = Iff::parse(bytes.to_vec()).ok()?;
        Some(
            iff.all(b"BHAV")
                .map(|c| (c.id, c.label.clone(), iff.data(c).to_vec()))
                .collect(),
        )
    };
    trees(a).is_some_and(|t| Some(t) == trees(b))
}

/// The line of `text` starting a member tree `#[bhav(id = ID, ..)]` (an object member's
/// indentation), and the name of its `fn`; `None` when no member, or more than one, is.
fn member_tree(text: &str, id: u16) -> Option<(usize, String)> {
    let heads = [
        format!("    #[bhav(id = {id},"),
        format!("    #[bhav(id = {id})]"),
    ];
    let lines: Vec<&str> = text.lines().collect();
    let mut found = None;
    for (n, line) in lines.iter().enumerate() {
        if heads.iter().any(|h| line.starts_with(h.as_str())) {
            if found.is_some() {
                return None;
            }
            let name = lines[n + 1..]
                .iter()
                .take(3)
                .find_map(|l| l.trim_start().strip_prefix("fn "))
                .and_then(|rest| rest.split('(').next())
                .filter(|n| {
                    !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                })?;
            found = Some((n, name.to_owned()));
        }
    }
    found
}

impl Model {
    /// The object's one interaction table as `#[interaction(..)]` attributes on its action
    /// trees (replacing its `// Interactions (TTAB)` comment), kept where every tree and
    /// every other resource builds as before and the table the file builds reads the same as
    /// the original's (each entry's action, guard, flags, autonomy, attenuation, joining
    /// index, motive advertisements and label). Returns the text and what it builds.
    pub(super) fn table_entries(
        &self,
        text: String,
        recompiled: RecompiledFile,
    ) -> (String, RecompiledFile) {
        match self.try_table_entries(&text, &recompiled) {
            Some((t, r)) => (t, r),
            None => (text, recompiled),
        }
    }

    fn try_table_entries(
        &self,
        text: &str,
        recompiled: &RecompiledFile,
    ) -> Option<(String, RecompiledFile)> {
        // The file builds a table of its own only when it declares interactions.
        let builds_table = recompiled.resources.iter().any(|((tag, _), data)| {
            tag == b"TTAB"
                && data
                    .last()
                    .and_then(|d| InteractionTable::parse(d).ok())
                    .is_none_or(|t| !t.interactions.is_empty())
        });
        if builds_table {
            return None;
        }
        // The original's tables, each with its labels. The file builds one table: written
        // only when every table reads the same (several catalog entries sharing one), as each
        // table ID in turn until one keeps everything else.
        let mut tables = Vec::new();
        for (tag, id) in self.original_resources.keys() {
            if tag != b"TTAB" {
                continue;
            }
            let table =
                InteractionTable::parse(self.original_resources.get(&(*b"TTAB", *id))?.last()?)
                    .ok()?;
            let labels = us_texts(self.original_resources.get(&(*b"TTAs", *id))?.last()?)?;
            tables.push((*id, table, labels));
        }
        let (_, first, first_labels) = tables.first()?;
        if first.interactions.is_empty() {
            return None;
        }
        let reads_as_first = |table: &InteractionTable, labels: &[Vec<u8>]| {
            table.interactions.len() == first.interactions.len()
                && table
                    .interactions
                    .iter()
                    .zip(&first.interactions)
                    .all(|(a, b)| {
                        same_entry(a, b)
                            && labels.get(a.string_index as usize)
                                == first_labels.get(b.string_index as usize)
                    })
        };
        if !tables.iter().all(|(_, t, l)| reads_as_first(t, l)) {
            return None;
        }
        tables.iter().find_map(|(id, original, labels)| {
            self.try_table_id(text, recompiled, *id, original, labels)
        })
    }

    /// [`Self::try_table_entries`] building table `id`, which reads as `original` (labelled
    /// `labels`).
    fn try_table_id(
        &self,
        text: &str,
        recompiled: &RecompiledFile,
        id: u16,
        original: &InteractionTable,
        labels: &[Vec<u8>],
    ) -> Option<(String, RecompiledFile)> {
        // Each entry's attribute, on its action tree's line.
        let mut attrs: Vec<(usize, usize, String)> = Vec::new();
        // Each entry's menu ID is its place unless the table numbers them otherwise; then
        // every entry names its own (`menu_id = N`).
        let menu_ids = original
            .interactions
            .iter()
            .enumerate()
            .any(|(i, it)| it.string_index as usize != i);
        for (i, it) in original.interactions.iter().enumerate() {
            let label = std::str::from_utf8(labels.get(it.string_index as usize)?).ok()?;
            if label.chars().any(char::is_control) {
                return None;
            }
            let (line, _) = member_tree(text, it.action)?;
            let mut args = vec![format!("\"{}\"", v2_string_literal(label))];
            if it.autonomy != 50 {
                args.push(format!("autonomy = {}", it.autonomy));
            }
            if it.attenuation_code != 0 {
                args.push(format!("attenuation_code = {}", it.attenuation_code));
            }
            if it.attenuation.to_bits() != 0.02f32.to_bits() {
                args.push(format!("attenuation = {}", float_text(it.attenuation)));
            }
            if it.flags != 0 {
                args.push(format!("flags = {:#x}", it.flags));
            }
            if it.flags2 != 0 {
                args.push(format!("flags2 = {:#x}", it.flags2));
            }
            if it.joining_index != -1 {
                args.push(format!("joining_index = {}", it.joining_index));
            }
            if menu_ids {
                args.push(format!("menu_id = {}", it.string_index));
            }
            let ads = advertises(&it.motives)?;
            if !ads.is_empty() {
                args.push(format!("advertises = [{}]", ads.join(", ")));
            }
            if it.test != 0 {
                // A guard of the object's own is its method; any other tree its ID.
                match member_tree(text, it.test) {
                    Some((_, guard)) => args.push(format!("guard = Self::{guard}")),
                    // A private tree the file does not write cannot be named.
                    None if !(4096..8192).contains(&it.test) => {
                        args.push(format!("guard = {}", it.test));
                    }
                    None => return None,
                }
            }
            attrs.push((line, i, args.join(", ")));
        }
        // The file's order of the attributes; `index = N` on each when it is not the table's.
        attrs.sort_by_key(|(line, i, _)| (*line, *i));
        let indexed = attrs.iter().enumerate().any(|(n, (_, i, _))| n != *i);
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        for (line, i, args) in attrs.iter().rev() {
            let index = if indexed {
                format!(", index = {i}")
            } else {
                String::new()
            };
            lines.insert(*line, format!("    #[interaction({args}{index})]"));
        }
        // Without the comment the attributes replace.
        if let Some(at) = lines
            .iter()
            .position(|l| l.trim() == "// Interactions (TTAB), kept by ID:")
        {
            let mut end = at + 1;
            while lines
                .get(end)
                .is_some_and(|l| l.trim_start().starts_with("// - "))
            {
                end += 1;
            }
            if lines.get(end).is_some_and(|l| l.trim().is_empty()) {
                end += 1;
            }
            lines.drain(at..end);
        }
        if id != 128 {
            let at = lines.iter().position(|l| l.starts_with("    guid: "))?;
            lines.insert(at + 1, format!("    ttab_id: {id};"));
        }
        // The attributes carry each label's US English text; the file says what they leave
        // out (the TTAB comment it replaces built no table at all).
        let others = self
            .original_resources
            .get(&(*b"TTAs", id))
            .and_then(|d| d.last())
            .map_or(0, |d| other_languages(d));
        if others > 0 {
            let at = lines.iter().take_while(|l| l.starts_with("//")).count();
            lines.insert(
                at,
                format!(
                    "// The interaction labels are US English: the original table also holds {others} other language(s)."
                ),
            );
        }
        let mut out = lines.join("\n");
        out.push('\n');
        let built = self.compile_full_unchecked(&out).ok()?;
        // Every tree, sound, callback and other resource as before; the OBJD only where the
        // original's was already reproduced, or still is.
        // Any table key: the file built an empty table (its `ttab_id` or 128) before.
        let table_key = |tag: &[u8; 4], _: u16| tag == b"TTAB" || tag == b"TTAs";
        // A definition changes only toward one of the original's (its table ID, typically).
        let original_objds: Vec<&[u8]> = self
            .original_resources
            .iter()
            .filter(|((t, _), _)| t == b"OBJD")
            .flat_map(|(_, d)| d.iter().map(Vec::as_slice))
            .collect();
        let toward_original = |a: &[u8], b: &[u8]| original_objds.iter().any(|o| closer(o, a, b));
        let resources_ok = built
            .resources
            .keys()
            .chain(recompiled.resources.keys())
            .all(|key @ (tag, key_id)| {
                if table_key(tag, *key_id) {
                    return true;
                }
                if tag == b"OBJD" {
                    let (Some(a), Some(b)) =
                        (recompiled.resources.get(key), built.resources.get(key))
                    else {
                        return false;
                    };
                    return a.len() == b.len()
                        && a.iter().zip(b).all(|(a, b)| toward_original(a, b));
                }
                built.resources.get(key) == recompiled.resources.get(key)
            });
        let definitions_ok = match (&recompiled.definitions, &built.definitions) {
            (Some(a), Some(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|(a, b)| (a.0, a.1) == (b.0, b.1) && toward_original(&a.2, &b.2))
            }
            (a, b) => a == b,
        };
        let strings_ok =
            built
                .strings
                .keys()
                .chain(recompiled.strings.keys())
                .all(|key @ (tag, key_id)| {
                    table_key(tag, *key_id) || built.strings.get(key) == recompiled.strings.get(key)
                });
        if !same_trees(&built.iff_bytes, &recompiled.iff_bytes)
            || built.sounds != recompiled.sounds
            || !definitions_ok
            || built.callbacks != recompiled.callbacks
            || built.attributes != recompiled.attributes
            || !resources_ok
            || !strings_ok
        {
            return None;
        }
        // The table the file builds reads as the original's.
        let table = InteractionTable::parse(built.resources.get(&(*b"TTAB", id))?.last()?).ok()?;
        let texts = us_texts(built.resources.get(&(*b"TTAs", id))?.last()?)?;
        let same = table.interactions.len() == original.interactions.len()
            && table
                .interactions
                .iter()
                .zip(&original.interactions)
                .all(|(a, b)| {
                    // The string index is also the entry's menu ID (`joining_index` names it).
                    same_entry(a, b)
                        && a.string_index == b.string_index
                        && texts.get(a.string_index as usize) == labels.get(b.string_index as usize)
                });
        same.then_some((out, built))
    }
}

#[cfg(test)]
mod tests {
    use super::{other_languages, us_texts};

    /// A version -3 table of `(language, text)` entries, each with an empty comment.
    fn localized(entries: &[(u8, &str)]) -> Vec<u8> {
        let mut out = vec![0xfd, 0xff];
        out.extend(u16::try_from(entries.len()).expect("count").to_le_bytes());
        for (language, text) in entries {
            out.push(*language);
            out.extend(text.as_bytes());
            out.extend([0, 0]);
        }
        out
    }

    #[test]
    fn labels_are_the_us_english_run_and_other_languages_are_counted() {
        let table = localized(&[(1, "Push"), (1, "Pull"), (2, "Pousser"), (3, "Ziehen")]);
        assert_eq!(
            us_texts(&table),
            Some(vec![b"Push".to_vec(), b"Pull".to_vec()])
        );
        assert_eq!(other_languages(&table), 2);
        assert_eq!(other_languages(&localized(&[(1, "Push")])), 0);
    }
}
