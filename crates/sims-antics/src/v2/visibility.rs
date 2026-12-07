//! `pub fn` across a pack: a tree another object of the pack may run by name.
//!
//! Run Tree By Name (opcode `0x1C`) runs a tree of its stack object's type, found by a name
//! from a string table (`sims-vm` `primitives/named_tree.rs`). A `#[bhav] fn` that another
//! object runs that way is part of its object's interface, so it must be `pub fn`. A pack
//! build checks every by-name run in the code of each of its objects against the trees of
//! the pack's other objects, by the VM's lookup (exact, then ignoring ASCII case); a name no object of the pack
//! holds (another file's tree, a global's) is not checked. An interaction's, functional's or
//! callback's tree is the engine's to run, so it needs no `pub`.

use crate::error::{Error, Result};
use sims_formats::behavior::Behavior;
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;
use std::collections::{BTreeMap, BTreeSet};

/// Run Tree By Name's opcode.
pub(crate) const RUN_TREE_BY_NAME: u16 = 0x1C;
/// Private tree IDs.
const PRIVATE_TREES: std::ops::RangeInclusive<u16> = 0x1000..=0x1FFF;

/// One compiled object of a pack, for [`check_pack_visibility`].
pub(crate) struct PackObject<'a> {
    pub(crate) slug: &'a str,
    pub(crate) iff_bytes: &'a [u8],
    /// Its plain trees that are not `pub fn` ([`crate::v2::lower::ExpandedV2Object`]).
    pub(crate) private: &'a BTreeSet<u16>,
}

/// Each tree's label as the VM loads it (the last BHAV chunk of an ID).
pub(crate) fn tree_names(iff: &Iff) -> BTreeMap<u16, String> {
    iff.chunks
        .iter()
        .filter(|c| &c.tag == b"BHAV")
        .map(|c| (c.id, c.label.clone()))
        .collect()
}

/// Each text table's US English entries as the VM loads them (the last chunk of an ID;
/// one that does not parse is left out).
pub(crate) fn string_tables(iff: &Iff) -> BTreeMap<u16, Vec<String>> {
    let mut out = BTreeMap::new();
    for c in iff.chunks.iter().filter(|c| &c.tag == b"STR#") {
        let data = iff.data(c);
        let Ok(table) = StringTable::parse(data)
            .or_else(|_| StringTable::parse_chunk(data, iff.resource_flags(c)))
        else {
            continue;
        };
        out.insert(c.id, loaded_order(&table.entries));
    }
    out
}

/// A table's US English entries in the order the VM's loader puts them (`sims-vm`
/// `program/careers.rs` `loaded_order`): entries are counted from 1 in each run of one
/// language, and each English entry goes in at its place in its run, so a later run goes
/// in front of the earlier ones.
fn loaded_order(entries: &[sims_formats::strings::TextEntry]) -> Vec<String> {
    let mut loaded: Vec<String> = Vec::new();
    let mut run = None;
    let mut place = 0;
    for entry in entries {
        if run != Some(entry.language) {
            run = Some(entry.language);
            place = 0;
        }
        if entry.language == 1 {
            loaded.insert(place.min(loaded.len()), entry.text.clone());
            place += 1;
        }
    }
    loaded
}

/// The tree of a file with `names` that a by-name lookup of `name` finds in it: the
/// exact pass, then the pass ignoring ASCII case (`sims-vm` `Program::named_tree`). Two
/// matches in one pass is the VM's error, and finds none here.
pub(crate) fn lookup(names: &BTreeMap<u16, String>, name: &str) -> Option<u16> {
    for exact in [true, false] {
        let mut found = names.iter().filter(|(_, label)| {
            if exact {
                label.as_str() == name
            } else {
                label.eq_ignore_ascii_case(name)
            }
        });
        if let Some((&id, _)) = found.next() {
            return (found.next().is_none() && id != 0).then_some(id);
        }
    }
    None
}

/// The nodes of `tree` its entry reaches (node 0 and every branch target from it). An
/// indexed tree (kind 4) is entered at the node its caller's entry argument names
/// (`sims-vm` `interpreter/frames.rs` `entry_node`), so each of its nodes may run.
pub(crate) fn reachable_nodes(tree: &Behavior) -> BTreeSet<usize> {
    if tree.kind == 4 {
        return (0..tree.instructions.len()).collect();
    }
    let mut seen = BTreeSet::new();
    let mut pending = if tree.instructions.is_empty() {
        Vec::new()
    } else {
        vec![0usize]
    };
    while let Some(at) = pending.pop() {
        if !seen.insert(at) {
            continue;
        }
        let i = &tree.instructions[at];
        for next in [i.on_true, i.on_false] {
            let next = usize::from(next);
            if next < tree.instructions.len() {
                pending.push(next);
            }
        }
    }
    seen
}

/// The names the reachable Run Tree By Name nodes of a private tree look up in its own
/// file's tables `strings` (a run that reads the global file's table names no tree this
/// file decides).
pub(crate) fn names_run(tree: &Behavior, strings: &BTreeMap<u16, Vec<String>>) -> Vec<String> {
    let mut out = Vec::new();
    for at in reachable_nodes(tree) {
        let i = &tree.instructions[at];
        if i.opcode != RUN_TREE_BY_NAME || i.operands[2] & 1 != 0 {
            continue;
        }
        let table = u16::from_le_bytes([i.operands[0], i.operands[1]]);
        let name = strings.get(&table).and_then(|entries| {
            usize::from(i.operands[4])
                .checked_sub(1)
                .and_then(|n| entries.get(n))
        });
        if let Some(name) = name.filter(|n| !n.is_empty()) {
            out.push(name.clone());
        }
    }
    out
}

/// Refuses a pack in which an object's code runs, by name, a tree of another object of the
/// pack that is not `pub fn`.
pub(crate) fn check_pack_visibility(objects: &[PackObject<'_>]) -> Result<()> {
    let parsed = objects
        .iter()
        .map(|o| {
            Iff::parse(o.iff_bytes.to_vec())
                .map_err(|e| Error::new(format!("object '{}': {e}", o.slug)))
        })
        .collect::<Result<Vec<_>>>()?;
    let names: Vec<_> = parsed.iter().map(tree_names).collect();
    for (a, iff) in parsed.iter().enumerate() {
        let strings = string_tables(iff);
        let mut trees: BTreeMap<u16, &sims_formats::iff::Chunk> = BTreeMap::new();
        for c in iff.chunks.iter().filter(|c| &c.tag == b"BHAV") {
            trees.insert(c.id, c);
        }
        for (&caller, c) in trees.iter().filter(|(id, _)| PRIVATE_TREES.contains(id)) {
            let Ok(tree) = Behavior::parse(iff.data(c)) else {
                continue;
            };
            for name in names_run(&tree, &strings) {
                for (b, other) in objects.iter().enumerate().filter(|&(b, _)| b != a) {
                    let Some(target) = lookup(&names[b], &name) else {
                        continue;
                    };
                    if other.private.contains(&target) {
                        return Err(Error::new(format!(
                            "object '{}' runs tree {caller} ('{}') by name \"{name}\", which \
                             finds object '{}''s tree {target}: declare that tree 'pub fn' \
                             (a tree another object runs by name is part of its interface)",
                            objects[a].slug, c.label, other.slug
                        )));
                    }
                }
            }
        }
    }
    Ok(())
}

/// The behaviors of `iff` as the VM keeps them (the last BHAV chunk of an ID), in `range`.
fn behaviors(iff: &Iff, range: std::ops::RangeInclusive<u16>) -> BTreeMap<u16, Behavior> {
    let mut chunks: BTreeMap<u16, &sims_formats::iff::Chunk> = BTreeMap::new();
    for c in iff.chunks.iter().filter(|c| &c.tag == b"BHAV") {
        chunks.insert(c.id, c);
    }
    chunks
        .into_iter()
        .filter(|(id, _)| range.contains(id))
        .filter_map(|(id, c)| Behavior::parse(iff.data(c)).ok().map(|b| (id, b)))
        .collect()
}

/// The name Run Tree By Name node `i` reads from `strings` (`None`: none, or a table this
/// file does not hold).
fn name_in(
    i: &sims_formats::behavior::Instruction,
    strings: &BTreeMap<u16, Vec<String>>,
) -> Option<String> {
    let table = u16::from_le_bytes([i.operands[0], i.operands[1]]);
    strings
        .get(&table)?
        .get(usize::from(i.operands[4]).checked_sub(1)?)
        .filter(|n| !n.is_empty())
        .cloned()
}

/// The files of an install whose code may run another file's private trees, for
/// [`external_trees`]: the global file, the semi-global files, and the object files
/// that hold a registered definition (their private trees run with them as code owner),
/// each with the semi-global file it links.
pub struct InstallFiles<'a> {
    pub global: Option<&'a Iff>,
    pub semi_globals: BTreeMap<usize, &'a Iff>,
    pub owners: BTreeMap<usize, (&'a Iff, Option<usize>)>,
}

/// Each owner file's private trees that code outside the file runs, which a lift with the
/// install writes `pub fn`. Only nodes their tree's entry reaches count (every node of an
/// indexed tree): an orphaned node never runs.
///
/// - By name: a Run Tree By Name node of any file reads its name from its own table (a
///   private tree's from its file, a semi-global tree's from the semi-global file, a global
///   tree's from whichever semi-global file its caller links, so any), or from the global
///   file's when byte 2 bit 0 is set; the tree it may run in an owner file is the one the
///   VM's lookup of that name finds there (exact, then ignoring ASCII case). A file's own runs of its own trees
///   by name are not outside it.
/// - By ID: a semi-global tree's call to a private ID runs that tree of each object that
///   links the semi-global file, and a global tree's of every object.
pub fn external_trees(files: &InstallFiles<'_>) -> BTreeMap<usize, BTreeSet<u16>> {
    let global_strings = files.global.map(string_tables).unwrap_or_default();
    // Name -> the owner files whose private code runs it (`None`: library code).
    let mut by_name: BTreeMap<String, BTreeSet<Option<usize>>> = BTreeMap::new();
    let mut add = |name: Option<String>, from: Option<usize>| {
        if let Some(name) = name {
            by_name.entry(name).or_default().insert(from);
        }
    };
    let mut runs = |trees: &BTreeMap<u16, Behavior>,
                    own: &[&BTreeMap<u16, Vec<String>>],
                    from: Option<usize>,
                    calls: &mut BTreeSet<u16>| {
        for tree in trees.values() {
            for at in reachable_nodes(tree) {
                let i = &tree.instructions[at];
                if PRIVATE_TREES.contains(&i.opcode) {
                    calls.insert(i.opcode);
                }
                if i.opcode != RUN_TREE_BY_NAME {
                    continue;
                }
                if i.operands[2] & 1 != 0 {
                    add(name_in(i, &global_strings), from);
                } else {
                    for strings in own {
                        add(name_in(i, strings), from);
                    }
                }
            }
        }
    };
    let semi_strings: BTreeMap<usize, BTreeMap<u16, Vec<String>>> = files
        .semi_globals
        .iter()
        .map(|(&r, iff)| (r, string_tables(iff)))
        .collect();
    let mut private_calls_of_semi: BTreeMap<usize, BTreeSet<u16>> = BTreeMap::new();
    for (&r, iff) in &files.semi_globals {
        let calls = private_calls_of_semi.entry(r).or_default();
        runs(
            &behaviors(iff, 0x2000..=u16::MAX),
            &[&semi_strings[&r]],
            None,
            calls,
        );
    }
    let mut private_calls_of_global = BTreeSet::new();
    if let Some(global) = files.global {
        let all_semi: Vec<&BTreeMap<u16, Vec<String>>> = semi_strings.values().collect();
        runs(
            &behaviors(global, 0x100..=0x0FFF),
            &all_semi,
            None,
            &mut private_calls_of_global,
        );
    }
    let mut ignored = BTreeSet::new();
    for (&r, (iff, _)) in &files.owners {
        let strings = string_tables(iff);
        runs(
            &behaviors(iff, PRIVATE_TREES),
            &[&strings],
            Some(r),
            &mut ignored,
        );
    }
    // Lowercased name -> the names run (the VM's second pass ignores ASCII case).
    type Runs<'a> = Vec<(&'a String, &'a BTreeSet<Option<usize>>)>;
    let mut by_lower: BTreeMap<String, Runs<'_>> = BTreeMap::new();
    for (name, from) in &by_name {
        by_lower
            .entry(name.to_ascii_lowercase())
            .or_default()
            .push((name, from));
    }
    let mut out = BTreeMap::new();
    for (&r, (iff, semi)) in &files.owners {
        let names = tree_names(iff);
        let mut external: BTreeSet<u16> = private_calls_of_global.clone();
        if let Some(calls) = semi.and_then(|s| private_calls_of_semi.get(&s)) {
            external.extend(calls);
        }
        external.retain(|id| names.contains_key(id));
        for label in names.values() {
            for (name, from) in by_lower
                .get(&label.to_ascii_lowercase())
                .into_iter()
                .flatten()
            {
                if from.iter().any(|&f| f != Some(r))
                    && let Some(id) = lookup(&names, name)
                    && PRIVATE_TREES.contains(&id)
                {
                    external.insert(id);
                }
            }
        }
        out.insert(r, external);
    }
    out
}
