//! String-table reads and the string models.

use super::*;

/// The string table instruction `i` shows text from: Show String (21) and Set Action
/// String (50) name one; a private Dialog (36) of an ordinary kind (0 to 4, operand 5's
/// low 7 bits) reads `STR#` 301 for its nonzero string operands (0 to 4, 6). One that
/// names none reads no table, and the other kinds (pickers and panels, `sims-vm`
/// `primitives/dialog.rs`) return before any text is formatted.
pub(super) fn string_table_read(i: &sims_formats::behavior::Instruction) -> Option<u16> {
    match i.opcode {
        21 | 50 => Some(u16::from_le_bytes([i.operands[0], i.operands[1]])),
        // Run Tree By Name reads its name from this file's table unless byte 2 bit 0
        // picks the global file's.
        RUN_TREE_BY_NAME
            if i.operands[2] & 1 == 0
                && u16::from_le_bytes([i.operands[0], i.operands[1]]) == TREE_NAMES_TABLE =>
        {
            Some(TREE_NAMES_TABLE)
        }
        36 if i.operands[5] & 0x7f <= 4
            && [0, 1, 2, 3, 4, 6].iter().any(|&k| i.operands[k] != 0) =>
        {
            Some(301)
        }
        _ => None,
    }
}

/// The `STR#` tables the trees show text from that a v2 `strings` member can write (the
/// table's US English entries, each text one a v2 string literal spells), and those it
/// cannot, with why.
pub(super) fn strings_models(
    iff: &Iff,
    trees: &[TreeModel],
) -> (Vec<StringsModel>, Vec<(u16, String)>) {
    let ids: BTreeSet<u16> = trees
        .iter()
        .flat_map(|t| t.original.instructions.iter().filter_map(string_table_read))
        .collect();
    let mut used = BTreeSet::new();
    let mut out = Vec::new();
    let mut skipped = Vec::new();
    for id in ids {
        if !iff.chunks.iter().any(|c| &c.tag == b"STR#" && c.id == id) {
            continue;
        }
        let (texts, mac_resource) = match plain_string_table(iff, b"STR#", id) {
            Ok((_, texts)) => (
                texts
                    .iter()
                    .map(|t| sims_formats::strings::decode_verbatim(t, 1))
                    .collect::<Vec<String>>(),
                false,
            ),
            Err(why) => match mac_string_table(iff, id) {
                Some(texts) => (texts, true),
                None => {
                    skipped.push((id, why.to_owned()));
                    continue;
                }
            },
        };
        // A v2 literal spells no other control character, and the table encoder takes no NUL.
        let spellable = |t: &String| {
            !t.chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        };
        // A table with no entries at all is written empty (one with entries and none
        // in US English is not plain).
        if !texts.iter().all(spellable) {
            skipped.push((
                id,
                "a text holds a control character a v2 string does not spell".to_owned(),
            ));
            continue;
        }
        let Some(chunk) = iff.get(b"STR#", id) else {
            continue;
        };
        let entries = texts
            .into_iter()
            .enumerate()
            .map(|(n, text)| (string_entry_name(&text, n + 1, &mut used), text))
            .collect();
        out.push(StringsModel {
            id,
            label: chunk.label.trim().to_owned(),
            mac_resource,
            entries,
        });
    }
    (out, skipped)
}

/// The one chunk the VM reads table `tag` `id` from and its US English texts in the
/// order it reads them, when that reading is plain; else why not. Plain means what
/// `sims-vm` (`program.rs`: `unported_strings`, `english_fallback`, `loaded_order`) and
/// the original's loader agree on, read the simple way:
/// - one chunk of the tag and ID, not deleted, the one the resource map gives;
/// - flag 0x10 (the loader byte-swaps the header of a resource without it);
/// - format -1, -2 or -3 with a count from 0 to 0x7fff;
/// - US English entries in one run, unless there are none at all (the loader puts a
///   later run of a language in front of the earlier ones, and reads a table with
///   entries and none in English again for English).
pub(super) fn plain_string_table<'a>(
    iff: &'a Iff,
    tag: &[u8; 4],
    id: u16,
) -> std::result::Result<(&'a sims_formats::iff::Chunk, Vec<Vec<u8>>), &'static str> {
    let mut chunks = iff.chunks.iter().filter(|c| &c.tag == tag && c.id == id);
    let (Some(chunk), None) = (chunks.next(), chunks.next()) else {
        return Err("the file has more than one chunk of its ID");
    };
    if chunk.flags & sims_formats::iff::DELETED != 0 {
        return Err("its chunk is marked deleted");
    }
    if iff.map_error().is_some() || !iff.get(tag, id).is_some_and(|c| c.offset == chunk.offset) {
        return Err("the resource map does not name its chunk");
    }
    if iff.resource_flags(chunk) & 0x10 == 0 {
        return Err("its resource lacks flag 0x10, so the loader byte-swaps its header");
    }
    let data = iff.data(chunk);
    let word = |at: usize| {
        data.get(at..at + 2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
    };
    if !matches!(word(0), Some(-3..=-1)) || !word(2).is_some_and(|n| n >= 0) {
        return Err("its format or count is one the loader reads another way");
    }
    let table = StringTable::parse(data).map_err(|_| "it does not parse")?;
    let english: Vec<usize> = table
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.language == 1)
        .map(|(n, _)| n)
        .collect();
    if english.is_empty() && !table.entries.is_empty() {
        return Err("it has entries and none in US English, which the loader reads again");
    }
    if english.windows(2).any(|w| w[1] != w[0] + 1) {
        return Err("its US English entries are not in one run");
    }
    let texts = english
        .into_iter()
        .map(|n| table.entries[n].raw_text.clone())
        .collect();
    Ok((chunk, texts))
}

/// The texts of `STR#` `id` when it is a classic Mac resource that a `#[mac_resource]`
/// table writes back byte for byte, else None. The original's loader byte-swaps the header
/// of a resource without flag 0x10 and reads the rest its own way (`sims-vm`
/// `unported_strings`); a rebuilt table of the same bytes and flags reads the same, however
/// that is. So the chunk must be the one the map names, not deleted, with flags 0 in its
/// header and in the map, and the table built from its texts must be its exact bytes
/// (each text spelled back to the same bytes, no byte after the last). Never table 301:
/// dialogs add their texts to it, so v2 writes it in the plain layout only.
pub(super) fn mac_string_table(iff: &Iff, id: u16) -> Option<Vec<String>> {
    if id == 301 {
        return None;
    }
    let mut chunks = iff
        .chunks
        .iter()
        .filter(|c| &c.tag == b"STR#" && c.id == id);
    let (Some(chunk), None) = (chunks.next(), chunks.next()) else {
        return None;
    };
    if chunk.flags != 0
        || iff.resource_flags(chunk) != 0
        || iff.map_error().is_some()
        || !iff
            .get(b"STR#", id)
            .is_some_and(|c| c.offset == chunk.offset)
    {
        return None;
    }
    let data = iff.data(chunk);
    let table = StringTable::parse(data).ok()?;
    if table.format != sims_formats::strings::Format::MacResource {
        return None;
    }
    let texts: Vec<String> = table
        .entries
        .iter()
        .map(|e| sims_formats::strings::decode_verbatim(&e.raw_text, 1))
        .collect();
    let rebuilt = sims_antics::ir::StringTableChunk::new(
        *b"STR#",
        id,
        chunk.label.trim(),
        sims_antics::ir::StringFormat::MacResource,
        texts
            .iter()
            .map(sims_antics::ir::StringEntry::english)
            .collect(),
    );
    (sims_antics::encode::encode_string_table(&rebuilt).ok()? == data).then_some(texts)
}

/// A `strings` entry name from its text: its first words in snake case, else `s<N>`
/// (`n` is the entry's number from 1), unique within the object.
fn string_entry_name(text: &str, n: usize, used: &mut BTreeSet<String>) -> String {
    const RESERVED: &[&str] = &[
        "if",
        "else",
        "let",
        "return",
        "true",
        "false",
        "self",
        "sim",
        "while",
        "loop",
        "match",
        "fn",
        "tree",
        "const",
        "state",
        "strings",
        "for",
        "in",
        "break",
        "continue",
        "raw",
        "defer",
        "repeat",
        "sound",
        "object",
        "mod",
        "use",
        "pub",
        "enum",
        "struct",
        "stack_obj",
        "temp",
        "param",
        "local",
        "none",
        "some",
    ];
    let words: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '$' && c != ':')
        .filter(|w| {
            !w.is_empty() && !w.contains('$') && w.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .take(4)
        .map(str::to_ascii_lowercase)
        .collect();
    let mut name = words.join("_");
    name.truncate(32);
    let name = name.trim_end_matches('_').to_owned();
    let base = if name.is_empty()
        || name.starts_with(|c: char| c.is_ascii_digit())
        || RESERVED.contains(&name.as_str())
    {
        format!("s{n}")
    } else {
        name
    };
    let mut candidate = base.clone();
    if used.contains(&candidate) {
        candidate = format!("{base}_{n}");
    }
    let mut k = 2;
    while used.contains(&candidate) {
        candidate = format!("{base}_{n}_{k}");
        k += 1;
    }
    used.insert(candidate.clone());
    candidate
}

/// The chunks a text read can resolve: `STR#`, the catalog's `CTSS`, and the legacy
/// `CST` the loader falls back on when a file has no `STR#` of the id.
pub(super) const STRING_TAGS: [&[u8; 4]; 3] = [b"STR#", b"CTSS", b"\0CST"];

/// Each text table, by tag and ID ([`StringTexts`]).
pub(super) fn string_texts(iff: &Iff) -> BTreeMap<([u8; 4], u16), StringTexts> {
    let keys: BTreeSet<([u8; 4], u16)> = iff
        .chunks
        .iter()
        .filter(|c| STRING_TAGS.contains(&&c.tag))
        .map(|c| (c.tag, c.id))
        .collect();
    keys.into_iter()
        .map(|(tag, id)| {
            let texts = plain_string_table(iff, &tag, id)
                .map(|(_, texts)| texts)
                .map_err(|_| {
                    iff.chunks
                        .iter()
                        .filter(|c| c.tag == tag && c.id == id)
                        .map(|c| (c.flags, iff.data(c).to_vec()))
                        .collect()
                });
            ((tag, id), texts)
        })
        .collect()
}

/// Removes bytes that these v2 spellings drop and the VM never reads. Leave the
/// tree unchanged when any record could hold the extended arguments to an inline call.
pub(super) fn without_unused_operands<'a>(
    tree: &'a BhavChunk,
    ctx: &LiveContext,
) -> Cow<'a, BhavChunk> {
    let canonical = |i: &sims_formats::behavior::Instruction| {
        let mut operands = i.operands;
        match i.opcode {
            // Animate reads byte 2 only with flag 0x20 (the VM's store_event).
            44 if operands[5] & 0x20 == 0 => operands[2] = 0,
            50 => operands = canonicalize_primitive_operands(i.opcode, operands),
            _ => {}
        }
        operands
    };
    if !tree.instructions.iter().any(|i| canonical(i) != i.operands)
        || tree.instructions.iter().any(|i| {
            i.opcode >= 256
                && i.operands != [0xFF; 8]
                && ctx
                    .callee_arities
                    .as_ref()
                    .and_then(|arities| arities.get(&i.opcode))
                    .is_none_or(|&arity| arity > 4)
        })
    {
        return Cow::Borrowed(tree);
    }
    let mut tree = tree.clone();
    for i in &mut tree.instructions {
        i.operands = canonical(i);
    }
    Cow::Owned(tree)
}
