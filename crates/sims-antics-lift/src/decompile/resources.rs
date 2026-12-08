//! Variant words, tree name lookups, callback slots and the resource chunks an object carries.

use super::*;

/// OBJD words (after the 32-bit version) a v2 `variant` sets: main, GUID low, GUID high,
/// price, catalog strings ID, init.
const VARIANT_WORDS: [usize; 6] = [3, 12, 13, 16, 39, OBJD_INIT_WORD];

/// The [`VARIANT_WORDS`] of `other` if it differs from `primary` in no other word.
pub(super) fn variant_words(primary: &[u8], other: &[u8]) -> Option<[u16; 6]> {
    let words = |d: &[u8]| -> Vec<u16> {
        d.get(4..)
            .unwrap_or_default()
            .chunks(2)
            .map(|b| u16::from_le_bytes([b[0], b.get(1).copied().unwrap_or(0)]))
            .collect()
    };
    let (a, b) = (words(primary), words(other));
    let same_rest = primary.len() == other.len()
        && primary.get(..4) == other.get(..4)
        && a.len() > OBJD_INIT_WORD
        && a.iter()
            .zip(&b)
            .enumerate()
            .all(|(w, (x, y))| x == y || VARIANT_WORDS.contains(&w));
    same_rest.then(|| VARIANT_WORDS.map(|w| b[w]))
}

/// The object name (its `const NAME`) written for an OBJD label.
pub(super) fn primary_object_name(label: &str) -> String {
    let name = clean_label(label);
    if name.is_empty() {
        "Decompiled Object".to_owned()
    } else {
        name
    }
}

/// The longest chunk label the IFF writer accepts.
pub(super) const MAX_CHUNK_LABEL: usize = 63;

/// What two table names must not share: the compiler refers to a table by its label
/// and by aliases that differ in case and underscores.
pub(super) fn name_key(label: &str) -> String {
    label
        .chars()
        .filter(|c| *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

/// A name a primitive looks a tree up by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TreeName {
    Known(Vec<u8>),
    /// A name from another file (the global file's or a running object's table).
    Unknown,
    /// This file's `STR#` 303 entry for a name read from another file's table (None
    /// when the table is not one the lift reads as plain text): compared only, since
    /// this file may be that other file.
    Entry(Option<Option<Vec<u8>>>),
}

/// What one file contributes to finding a tree by name (`sims-vm`
/// `Program::named_tree`): the VM searches the owner's file, its semi-global file and
/// the global file by exact name, then the three again ignoring ASCII case; two
/// matches in one file is an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NameLookup {
    /// Every tree's label as the VM loads it: the last BHAV chunk of each ID, deleted
    /// ones included.
    pub(super) names: BTreeMap<u16, Vec<u8>>,
    /// The first `GLOB` chunk: the semi-global file the catalog links (none for an
    /// empty name), or its bytes when it does not parse.
    pub(super) glob: std::result::Result<Option<String>, Vec<u8>>,
}

impl NameLookup {
    pub(super) fn of(iff: &Iff) -> Self {
        Self {
            names: vm_kept_bhavs(iff)
                .chunks
                .into_iter()
                .map(|c| (c.id, iff.label_bytes(c).to_vec()))
                .collect(),
            glob: match iff.all(b"GLOB").next() {
                None => Ok(None),
                Some(c) => sims_formats::execution::global_link(iff.data(c))
                    .map_err(|_| iff.data(c).to_vec()),
            },
        }
    }

    /// One pass over this file: by exact name or ignoring case.
    fn find(&self, name: &[u8], exact: bool) -> std::result::Result<Option<u16>, ()> {
        let mut found = self.names.iter().filter(|(_, label)| {
            if exact {
                label.as_slice() == name
            } else {
                label.eq_ignore_ascii_case(name)
            }
        });
        match (found.next(), found.next()) {
            (Some(_), Some(_)) => Err(()),
            (first, _) => Ok(first.map(|(&id, _)| id)),
        }
    }

    /// Whether every lookup of `name` that consults this file gets the same result with
    /// `other` in its place, whether this file is the owner's, the semi-global or
    /// neither. The exact pass must agree; when it finds nothing here, the passes after
    /// it (the semi-global this file links, then this file ignoring case) must too.
    pub(super) fn same_result(&self, other: &Self, name: &TreeName) -> bool {
        let name = match name {
            TreeName::Known(name) => name,
            TreeName::Unknown => return self == other,
            TreeName::Entry(_) => return true,
        };
        let exact = self.find(name, true);
        exact == other.find(name, true)
            && (exact != Ok(None)
                || (self.glob == other.glob && self.find(name, false) == other.find(name, false)))
    }

    /// The tree of this file a lookup of `name` can run.
    pub(super) fn local_hit(&self, name: &[u8]) -> Option<u16> {
        match self.find(name, true) {
            Ok(Some(id)) => Some(id),
            Ok(None) => self.find(name, false).ok().flatten(),
            Err(()) => None,
        }
    }
}

/// Each tree an object definition registers as a callback: the definitions naming it (by
/// GUID, and which of the file's definitions with that GUID in the catalog's resource
/// order) and the callback slots, as action (true) or condition.
type CallbackSlots = BTreeMap<u16, BTreeSet<(u32, usize, usize, bool)>>;

/// An object file's callbacks, as the VM finds them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Callbacks {
    pub(super) by_tree: CallbackSlots,
    /// Each definition's (GUID, nth with that GUID) callback table: (condition, action)
    /// per slot.
    pub(super) tables: BTreeMap<(u32, usize), Vec<(u16, u16)>>,
}

impl Callbacks {
    /// The action each definition has in `slot` (0 past the table's end).
    pub(super) fn actions_at(&self, slot: usize) -> BTreeMap<(u32, usize), u16> {
        self.tables
            .iter()
            .map(|(&key, table)| (key, table.get(slot).map_or(0, |&(_, action)| action)))
            .collect()
    }
}

/// The callback a Run Functional Tree instruction runs (`sims-vm`
/// `primitives/run_functional_tree.rs`); None when its function names none.
pub(super) fn functional_callback(i: &sims_formats::behavior::Instruction) -> Option<usize> {
    if i.opcode != RUN_FUNCTIONAL_TREE {
        return None;
    }
    let function = i16::from_le_bytes([i.operands[0], i.operands[1]]);
    Some(match function {
        0..=7 => 0x12 + function as usize,
        8 => 0x1a,
        9 => 0x1b,
        10 => 0x0e,
        11 => 0x1c,
        12 => 0x10,
        13 => 0x11,
        14 => 0x1d,
        _ => return None,
    })
}

/// Where the VM finds each callback (`sims-vm` `program.rs`): the OBJf table of the
/// definition's chunk ID when there is one, else the definition's own words. The VM
/// keeps one table per chunk ID (the last definition of that ID in resource order), and
/// every definition with that ID uses it. None when the resource map, a definition or a
/// table does not parse.
///
/// A table's trailing empty entries (no condition, no action) are dropped: every reader of
/// a table in the VM takes an entry past its end as empty (`Program::callback`, the
/// `run_functional_tree` and `find_best_object` primitives, `visits.rs`, `removal.rs`,
/// `placement/query.rs`, `routing/portals.rs` and the callback test in `memory.rs` all read
/// `table.get(slot)` as no tree), and none reads its length.
pub(super) fn callback_slots(iff: &Iff) -> Option<Callbacks> {
    let definitions = iff.resource_order(b"OBJD").ok()?;
    let mut by_chunk: BTreeMap<u16, Vec<(u16, u16)>> = BTreeMap::new();
    for chunk in &definitions {
        by_chunk.insert(chunk.id, definition_callbacks(iff, chunk)?);
    }
    let mut out = Callbacks {
        by_tree: CallbackSlots::new(),
        tables: BTreeMap::new(),
    };
    let mut seen: BTreeMap<u32, usize> = BTreeMap::new();
    for chunk in &definitions {
        let guid = ObjectDefinition::parse(iff.data(chunk)).ok()?.guid;
        let nth = seen.entry(guid).or_default();
        let order = *nth;
        *nth += 1;
        let mut functions = by_chunk.get(&chunk.id)?.clone();
        while functions.last() == Some(&(0, 0)) {
            functions.pop();
        }
        for (slot, &(condition, action)) in functions.iter().enumerate() {
            for (tree, is_action) in [(action, true), (condition, false)] {
                if tree != 0 {
                    out.by_tree
                        .entry(tree)
                        .or_default()
                        .insert((guid, order, slot, is_action));
                }
            }
        }
        out.tables.insert((guid, order), functions);
    }
    Some(out)
}

/// The callback table the VM reads for definition `chunk` ([`callback_slots`]): the `OBJf`
/// table of its chunk ID when there is one, else the definition's own callback words, as
/// (condition, action) per slot with trailing empty entries dropped. None when the table
/// does not parse.
pub(super) fn definition_callbacks(iff: &Iff, chunk: &Chunk) -> Option<Vec<(u16, u16)>> {
    let data = iff.data(chunk);
    let mut functions: Vec<(u16, u16)> = match iff.get(b"OBJf", chunk.id) {
        Some(table) => sims_formats::execution::ObjectFunctions::parse(iff.data(table))
            .ok()?
            .entries
            .iter()
            .map(|f| (f.condition, f.action))
            .collect(),
        None => DEFINITION_CALLBACKS
            .iter()
            .map(|&at| {
                let b = |k: usize| data.get(at + k).copied().unwrap_or(0);
                (0, u16::from_le_bytes([b(0), b(1)]))
            })
            .collect(),
    };
    while functions.last() == Some(&(0, 0)) {
        functions.pop();
    }
    Some(functions)
}

/// Whether an overlay build of a v2 `variant` with init tree `init` and main tree `main`
/// (its definition's words) registers the callbacks of table `variant` (as
/// [`definition_callbacks`] reads it), for a definition whose primary has table `primary`.
///
/// The compiler gives a variant the primary's compiled table with only its slot 0 (init)
/// and slot 1 (main) actions replaced (`sims_antics::v2` `append_variants`), and the overlay
/// merges that table over the original variant's entry by entry: an entry that names a tree
/// or a condition wins, an empty one keeps the original's (`sims_antics::overlay`). So each
/// slot the build fills must already hold that entry. The build fills:
///
/// - slots 0 and 1 with `(0, init)` and `(0, main)`: v2 writes the hooks unguarded;
/// - slots 2..=4 with the primary's entry when that is an unguarded private tree, which the
///   lift writes as a lifecycle hook whatever the other definitions hold.
///
/// Any other entry is written only when every definition's table holds it alike
/// (`callback_entries`), so a variant that differs leaves that slot empty. A variant whose
/// own table holds another tree in a slot the build fills (its own `load` callback, say), or
/// a guard on its init or main, has no `variant` spelling.
pub(super) fn variant_callbacks_match(
    primary: &[(u16, u16)],
    variant: &[(u16, u16)],
    init: u16,
    main: u16,
) -> bool {
    let at = |table: &[(u16, u16)], slot: usize| table.get(slot).copied().unwrap_or((0, 0));
    (0..=4).all(|slot| {
        let built = match (slot, at(primary, slot)) {
            (0, _) => (0, init),
            (1, _) => (0, main),
            (_, (0, action)) if PRIVATE_TREES.contains(&action) => (0, action),
            _ => (0, 0),
        };
        built == (0, 0) || at(variant, slot) == built
    })
}

/// The first OBJD's attribute count.
pub(super) fn objd_attributes(iff: &Iff) -> Option<u16> {
    let objd = iff.chunks.iter().find(|c| &c.tag == b"OBJD")?;
    let at = 4 + OBJD_ATTRIBUTES_WORD * 2;
    let b = iff.data(objd).get(at..at + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

/// Entries an operand can address in one BCON table (7 bits of entry index).
pub(super) const BCON_ADDRESSABLE: usize = 128;

/// The sound event each FWAV chunk names, as the VM reads it: the bytes up to the first
/// zero as Latin-1, the last chunk of an ID winning (`sims-vm/src/program.rs`).
pub(super) fn fwav_sounds(iff: &Iff) -> BTreeMap<u16, String> {
    let mut out = BTreeMap::new();
    for c in iff.chunks.iter().filter(|c| &c.tag == b"FWAV") {
        let data = iff.data(c);
        let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
        out.insert(c.id, data[..end].iter().map(|&b| char::from(b)).collect());
    }
    out
}

/// The resources a tree can read through a primitive, keyed by tag and ID, as the VM
/// reads them (`sims-vm` `load_library_with_pool`), plus the trees and constants the
/// lift never writes ([`foreign_code`]):
/// - `BHAV`, `BCON`, `FCNS`, `TTAB`, `SLOT`: the last chunk of each ID in file order,
///   deleted ones included;
/// - `STR#`: every chunk of the ID in file order (the VM keeps the last one that
///   parses, deleted or not; comparing them all is stricter);
/// - the rest (`CTSS`, `CATS`, `CST`, `TTAs`, `GLOB`, `TPRP`, `OBJD`, `OBJf`, and
///   `BMP_` 2002): each resource of that key in resource order (live chunks; every
///   chunk of the tag in file order when the resource map does not parse).
pub(super) fn resource_chunks(iff: &Iff) -> BTreeMap<([u8; 4], u16), Vec<Vec<u8>>> {
    const LAST_CHUNK: [&[u8; 4]; 5] = [b"BCON", b"FCNS", b"TTAB", b"SLOT", b"FWAV"];
    const EVERY_CHUNK: [&[u8; 4]; 1] = [b"STR#"];
    const RESOURCE_ORDER: [&[u8; 4]; 8] = [
        b"CTSS", b"CATS", b"\0CST", b"TTAs", b"GLOB", b"TPRP", b"OBJD", b"OBJf",
    ];
    let mut out: BTreeMap<([u8; 4], u16), Vec<Vec<u8>>> = BTreeMap::new();
    for c in &iff.chunks {
        if LAST_CHUNK.contains(&&c.tag) {
            if &c.tag == b"BCON" && PRIVATE_BCONS.contains(&c.id) {
                // Written by the lift and checked as the trees' constants.
                continue;
            }
            out.insert((c.tag, c.id), vec![iff.data(c).to_vec()]);
        } else if EVERY_CHUNK.contains(&&c.tag) {
            out.entry((c.tag, c.id))
                .or_default()
                .push(iff.data(c).to_vec());
        }
    }
    for tag in RESOURCE_ORDER {
        let chunks = iff
            .resource_order(tag)
            .unwrap_or_else(|_| iff.chunks.iter().filter(|c| &c.tag == tag).collect());
        for c in chunks {
            out.entry((c.tag, c.id))
                .or_default()
                .push(iff.data(c).to_vec());
        }
    }
    // The portrait bitmap the VM checks for (`load_library_with_pool`).
    let bitmaps = iff
        .resource_order(b"BMP_")
        .unwrap_or_else(|_| iff.chunks.iter().filter(|c| &c.tag == b"BMP_").collect());
    for c in bitmaps.into_iter().filter(|c| c.id == PORTRAIT_BITMAP) {
        out.entry((c.tag, c.id))
            .or_default()
            .push(iff.data(c).to_vec());
    }
    for c in vm_kept_bhavs(iff).chunks {
        if !PRIVATE_TREES.contains(&c.id) {
            out.insert((c.tag, c.id), vec![iff.data(c).to_vec()]);
        }
    }
    out
}

/// Whether instruction `i` may run object callbacks in the VM ([`CALLBACK_PRIMITIVES`]).
/// Dialog does when it builds a temporary person for a portrait (`sims-vm`
/// `dialog_portrait`, whose `init` runs): kinds 0 to 4 (operand 5) with icon mode 0
/// or 2 (operand 7 bits 1 to 3). Generic Sims Call does unless its routine (operand
/// word 0) is one that only reads or keeps a number ([`QUIET_GENERIC_ROUTINES`]).
pub(super) fn runs_callbacks(i: &sims_formats::behavior::Instruction) -> bool {
    if i.opcode == DIALOG {
        return i.operands[5] <= 4 && matches!((i.operands[7] >> 1) & 7, 0 | 2);
    }
    if i.opcode == GENERIC_SIMS_CALL {
        let routine = i16::from_le_bytes([i.operands[0], i.operands[1]]);
        return (0..=43).contains(&routine) && !QUIET_GENERIC_ROUTINES.contains(&routine);
    }
    CALLBACK_PRIMITIVES.contains(&i.opcode)
}

/// The portrait bitmap ID the VM loads (`sims-vm` `program.rs` `PORTRAIT_BITMAP`).
const PORTRAIT_BITMAP: u16 = 2002;

/// Whether a resource key is code the lift never writes: a tree outside the private
/// range, or a constant table outside the private ones. This file's trees reach them
/// when it is another object's global or semi-global file.
pub(super) fn foreign_code(key: &([u8; 4], u16)) -> bool {
    &key.0 == b"BHAV" || &key.0 == b"BCON"
}

/// Every object definition as the VM reads it, in resource order (None when the
/// resource map does not parse).
pub(super) fn definition_data(iff: &Iff) -> Option<Vec<(u16, u16, Vec<u8>)>> {
    Some(
        iff.resource_order(b"OBJD")
            .ok()?
            .into_iter()
            .map(|c| (c.id, c.flags, iff.data(c).to_vec()))
            .collect(),
    )
}
