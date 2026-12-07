//! Asset overlay: an object built from `.antics` inside a base IFF's asset envelope.
//!
//! The `.antics` language writes an object's behavior: its private trees and their
//! parameter labels, its private constant tables, its interaction and callback tables and
//! its semi-global link. It does not write every word of an object definition, every
//! language of a text table, slots, sprites or draw groups. An overlay build keeps those
//! from a base IFF (normally the file the source was lifted from), so the compiled code runs
//! inside the original object's exact envelope. Resource by resource ([`owner`]):
//!
//! - **only from the source** ([`Owner::Source`]): `BHAV` and `TPRP` chunks with a private
//!   tree ID ([`PRIVATE_TREES`]), `BCON` chunks with a private table ID ([`PRIVATE_BCONS`]),
//!   and the `GLOB` link. The base's copies are dropped even where the source has none: the
//!   source decides which trees, tables and link exist. One exception: a private tree the
//!   source builds with no `TPRP` of its own keeps the base's `TPRP` (the lift writes no
//!   parameter labels that are only the defaults).
//! - **the source's definitions' tables** ([`Owner::Definition`]): `TTAB` and `OBJf`. Each
//!   object definition the source builds is matched, by GUID, to the base's first definition
//!   of that GUID (none is an error). The source's interaction table replaces the table that
//!   base definition names, and its callback table the base definition's (an `OBJf` has its
//!   definition's ID). A source table that declares nothing (no interactions, every callback
//!   zero) keeps the base's: a lift that cannot write a table as attributes leaves it to the
//!   base. The tables of base definitions the source does not build (variants it does not
//!   write) are kept.
//! - **from the base** ([`Owner::Base`], [`Owner::BaseById`]): everything else, as the VM
//!   loads it: in the base's resource order, with its resource-map label and flags. When the
//!   base has any resource of a tag, the source's of that tag are dropped (the compiler
//!   numbers its own definitions, catalog texts, slots and placeholder art), except text
//!   tables (`STR#`), sounds (`FWAV`) and non-private code, which are matched by ID: the
//!   base's wins and the source's other IDs (a new dialog table, a new sound) are kept.
//!
//! The source's definitions themselves (`OBJD`) are always the base's. The report names
//! each source resource the base replaced or dropped that the base does not hold as is.
//!
//! `lift --v2 --overlay` checks each tree inside this envelope, and `build --overlay` writes
//! the same file, so the lift's verdicts hold for what `build --overlay` writes. See
//! `docs/decisions/20261206-antics-v3-1-wave2c-overlay-pub-fn-str256.md`.

use crate::encode::encode_iff_with_rsmp;
use crate::error::{Error, Result};
use sims_formats::behavior::{InteractionTable, ObjectDefinition};
use sims_formats::execution::{ObjectFunction, ObjectFunctions};
use sims_formats::iff::{ChunkData, Iff};
use std::collections::{BTreeMap, BTreeSet};

/// When an OBJD has no OBJf table, the VM reads its callbacks from these OBJD byte
/// offsets, in callback order (`sims-vm` `program.rs` `DEFINITION_CALLBACKS`).
pub const DEFINITION_CALLBACKS: [usize; 30] = [
    0x56, 0x0a, 0x5e, 0x68, 0x78, 0x2a, 0x7c, 0x64, 0x9c, 0x58, 0x94, 0x60, 0x5a, 0x6a, 0x6e, 0x22,
    0x0c, 0x18, 0x30, 0x32, 0x34, 0x36, 0x38, 0x3a, 0x3c, 0x3e, 0x40, 0x42, 0x76, 0xa0,
];
/// Private tree IDs (the source's trees).
pub const PRIVATE_TREES: std::ops::RangeInclusive<u16> = 4096..=8191;
/// Private constant table IDs (the source's `#[bcon]` tables).
pub const PRIVATE_BCONS: std::ops::RangeInclusive<u16> = 4096..=4159;

/// Where an overlay build takes a resource from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Only the source: the base's copy is dropped.
    Source,
    /// The source's table for the base definition it matches, else the base's.
    Definition,
    /// The base's resources of the tag, when it has any; else the source's.
    Base,
    /// The base's copy of the ID, else the source's.
    BaseById,
}

/// Where an overlay build takes resource `(tag, id)` from.
pub fn owner(tag: &[u8; 4], id: u16) -> Owner {
    match tag {
        b"BHAV" | b"TPRP" if PRIVATE_TREES.contains(&id) => Owner::Source,
        b"BCON" if PRIVATE_BCONS.contains(&id) => Owner::Source,
        b"GLOB" => Owner::Source,
        b"TTAB" | b"OBJf" => Owner::Definition,
        b"STR#" | b"FWAV" | b"BHAV" | b"TPRP" | b"BCON" => Owner::BaseById,
        _ => Owner::Base,
    }
}

/// An overlay build's file and what it overrode.
#[derive(Debug, Clone)]
pub struct Overlaid {
    /// The overlaid IFF (with a fresh `rsmp`).
    pub iff_bytes: Vec<u8>,
    /// Resources the source built that the base replaced or dropped (and does not hold
    /// with the same bytes), as `TAG id`.
    pub replaced: Vec<String>,
}

/// Every resource of `iff`, as the VM loads it (each tag's in resource order).
fn resources(iff: &Iff) -> Result<Vec<ChunkData>> {
    let mut tags: Vec<[u8; 4]> = Vec::new();
    for c in &iff.chunks {
        if &c.tag != b"rsmp" && !tags.contains(&c.tag) {
            tags.push(c.tag);
        }
    }
    let mut out = Vec::new();
    for tag in tags {
        let chunks = iff
            .resource_order(&tag)
            .map_err(|e| Error::new(format!("the resource map does not parse: {e}")))?;
        for c in chunks {
            out.push(ChunkData {
                tag: c.tag,
                id: c.id,
                flags: iff.resource_flags(c),
                label: sims_formats::far::decode_name(iff.resource_label_bytes(c)),
                data: iff.data(c).to_vec(),
            });
        }
    }
    Ok(out)
}

/// Whether `base` can be an overlay base: its resource map parses and lists every chunk,
/// it holds one chunk per tag and ID, and its resources can be written again (labels and
/// flags a fresh IFF can hold).
///
/// The overlay writes the base's resources as its resource map lists them. The VM (and the
/// lift, which picks a tree's last physical chunk) also reads chunks the map leaves out
/// (deleted ones), and of two chunks of one ID it keeps the last in file order. A base with
/// either would give the overlaid file other resources than the original's, so it is
/// refused rather than rewritten. Two exceptions, which the overlay reproduces:
///
/// - `XXXX` is free space (a deleted chunk's bytes): nothing looks it up.
/// - A base-owned resource ([`Owner::Base`]) is written by its resource-map key (tag, ID
///   and the flags' high byte), so two of one ID that the map keys apart (a portrait in
///   two variants) are both kept. A resource the overlay matches by ID alone (code, text,
///   sound, tables, definitions) has one chunk per ID.
pub fn check_base(base: &Iff) -> Result<()> {
    let mut live = BTreeSet::new();
    for c in base.chunks.iter().filter(|c| &c.tag != b"rsmp") {
        let listed = base
            .resource_order(&c.tag)
            .map_err(|e| Error::new(format!("the resource map does not parse: {e}")))?;
        live.extend(listed.iter().map(|l| l.offset));
    }
    let mut seen = BTreeSet::new();
    for c in base
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp" && &c.tag != b"XXXX")
    {
        let name = || format!("{} {}", String::from_utf8_lossy(&c.tag), c.id);
        if !live.contains(&c.offset) {
            return Err(Error::new(format!(
                "{} is a chunk the resource map does not list (deleted), which the VM still \
                 reads and an overlay would drop",
                name()
            )));
        }
        let variant = match owner(&c.tag, c.id) {
            Owner::Base => base.resource_flags(c) >> 8,
            _ => 0,
        };
        if !seen.insert((c.tag, c.id, variant)) {
            return Err(Error::new(format!(
                "{} is held by more than one chunk, of which the VM keeps the last in file \
                 order",
                name()
            )));
        }
    }
    encode_iff_with_rsmp(&resources(base)?).map(|_| ())
}

/// Whether a source interaction table declares no interactions.
fn declares_nothing(c: &ChunkData) -> bool {
    InteractionTable::parse(&c.data).is_ok_and(|t| t.interactions.is_empty())
}

/// What the VM reads from `TTAB` `data`: each entry's fields (floats by their bits, the
/// motives without the trailing ones that advertise nothing, which read as absent ones do),
/// and where the labels come from (a `TTAs` from version 7, so later versions read alike);
/// `None` when it does not parse.
fn table_reading(data: &[u8]) -> Option<TableReading> {
    let t = InteractionTable::parse(data).ok()?;
    let entries = t
        .interactions
        .into_iter()
        .map(|i| {
            let mut motives: Vec<(i16, i16, u16)> = i
                .motives
                .iter()
                .map(|m| (m.minimum, m.delta, m.personality))
                .collect();
            while motives.last() == Some(&(0, 0, 0)) {
                motives.pop();
            }
            (
                [
                    i.string_index,
                    i.flags,
                    i.flags2,
                    i.autonomy,
                    i.attenuation_code,
                ],
                (i.action, i.test, i.attenuation.to_bits(), i.joining_index),
                motives,
            )
        })
        .collect();
    Some((t.version.min(7), entries))
}

/// [`table_reading`]'s result.
type TableReading = (
    u16,
    Vec<([u32; 5], (u16, u16, u32, i32), Vec<(i16, i16, u16)>)>,
);

/// The callbacks the VM registers for base definition `id`: its `OBJf` table, else the
/// definition's own callback words (`sims-vm` `program/loading.rs`).
fn base_callbacks(base: &[ChunkData], id: u16) -> Result<Option<Vec<ObjectFunction>>> {
    if let Some(t) = base.iter().find(|c| &c.tag == b"OBJf" && c.id == id) {
        return ObjectFunctions::parse(&t.data)
            .map(|t| Some(t.entries))
            .map_err(|e| Error::new(format!("the overlay base's OBJf {id}: {e}")));
    }
    let Some(d) = base.iter().find(|c| &c.tag == b"OBJD" && c.id == id) else {
        return Ok(None);
    };
    Ok(Some(
        DEFINITION_CALLBACKS
            .iter()
            .map(|&off| ObjectFunction {
                condition: 0,
                action: d
                    .data
                    .get(off..off + 2)
                    .map_or(0, |b| u16::from_le_bytes([b[0], b[1]])),
            })
            .collect(),
    ))
}

/// The source's callback table `c` (re-keyed to its base definition) merged over the base
/// definition's callbacks, entry by entry: a source entry that names a tree or a condition
/// wins, a zero one keeps the base's. `None` when that changes nothing (the base's table, or
/// its definition's callback words, stay as they are).
fn merge_callbacks(c: &ChunkData, base: &[ChunkData]) -> Result<Option<ChunkData>> {
    let source = ObjectFunctions::parse(&c.data)
        .map_err(|e| Error::new(format!("the source's OBJf {}: {e}", c.id)))?;
    let declared = |f: &ObjectFunction| f.condition != 0 || f.action != 0;
    let Some(old) = base_callbacks(base, c.id)? else {
        return Ok(source.entries.iter().any(declared).then(|| c.clone()));
    };
    let len = old.len().max(source.entries.len());
    let merged: Vec<ObjectFunction> = (0..len)
        .map(|i| match (source.entries.get(i), old.get(i)) {
            (Some(s), _) if declared(s) => s.clone(),
            (_, Some(b)) => b.clone(),
            (Some(s), None) => s.clone(),
            (None, None) => unreachable!("i < len"),
        })
        .collect();
    // Trailing zero entries the base does not have register nothing.
    let keep = merged
        .iter()
        .rposition(declared)
        .map_or(0, |at| at + 1)
        .max(old.len());
    if merged[..keep] == old[..] {
        return Ok(None);
    }
    // The base table's header and trailing bytes when it has one, else the source's.
    let shell = base
        .iter()
        .find(|b| &b.tag == b"OBJf" && b.id == c.id)
        .unwrap_or(c);
    let header = shell.data.get(..4).unwrap_or(&[0; 4]);
    let shell_count = shell
        .data
        .get(12..16)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let trailing = shell.data.get(16 + shell_count * 4..).unwrap_or(&[]);
    let mut data = Vec::with_capacity(16 + keep * 4 + trailing.len());
    data.extend_from_slice(header);
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(b"fJBO");
    data.extend_from_slice(&u32::try_from(keep).unwrap_or(u32::MAX).to_le_bytes());
    for f in &merged[..keep] {
        data.extend_from_slice(&f.condition.to_le_bytes());
        data.extend_from_slice(&f.action.to_le_bytes());
    }
    data.extend_from_slice(trailing);
    Ok(Some(ChunkData {
        tag: c.tag,
        id: c.id,
        flags: shell.flags,
        label: shell.label.clone(),
        data,
    }))
}

/// Builds the overlay of `compiled` (an IFF the source compiled to) on `base`.
pub fn overlay_assets(compiled: &[u8], base: &Iff) -> Result<Overlaid> {
    let compiled = Iff::parse(compiled.to_vec())
        .map_err(|e| Error::new(format!("the compiled IFF does not parse: {e}")))?;
    let source = resources(&compiled)?;
    let base_chunks =
        resources(base).map_err(|e| Error::new(format!("the overlay base: {}", e.message)))?;
    let definitions = |chunks: &[ChunkData]| -> Vec<(u16, Option<ObjectDefinition>)> {
        chunks
            .iter()
            .filter(|c| &c.tag == b"OBJD")
            .map(|c| (c.id, ObjectDefinition::parse(&c.data).ok()))
            .collect()
    };
    let base_defs = definitions(&base_chunks);
    // Each source table's ID in the base: the table the matching base definition names.
    // Definitions that share a source table may name different base tables: it goes to each.
    let mut rekey: BTreeMap<([u8; 4], u16), BTreeSet<u16>> = BTreeMap::new();
    for (id, def) in definitions(&source) {
        let def = def.ok_or_else(|| {
            Error::new(format!(
                "the source's OBJD {id} does not parse as a definition"
            ))
        })?;
        let (base_id, base_table) = base_defs
            .iter()
            .find_map(|(bid, d)| {
                d.as_ref()
                    .filter(|d| d.guid == def.guid)
                    .map(|d| (*bid, d.table))
            })
            .ok_or_else(|| {
                Error::new(format!(
                    "the overlay base defines no object with GUID {:#010x}",
                    def.guid
                ))
            })?;
        rekey.entry((*b"OBJf", id)).or_default().insert(base_id);
        rekey
            .entry((*b"TTAB", def.table))
            .or_default()
            .insert(base_table);
    }
    let key = |c: &ChunkData| (c.tag, c.id, c.flags >> 8);
    let mut source_tables: Vec<ChunkData> = Vec::new();
    let mut source_rest = Vec::new();
    let mut rekeyed = Vec::new();
    for c in source {
        if owner(&c.tag, c.id) != Owner::Definition {
            source_rest.push(c);
            continue;
        }
        // A table no definition of the source names never runs.
        for &id in rekey.get(&(c.tag, c.id)).into_iter().flatten() {
            rekeyed.push(ChunkData { id, ..c.clone() });
        }
    }
    for c in rekeyed {
        if source_tables.iter().any(|s| s.tag == c.tag && s.id == c.id) {
            continue;
        }
        let table = match &c.tag {
            b"OBJf" => merge_callbacks(&c, &base_chunks)?,
            // A table that reads as the base's keeps the base's bytes.
            _ if base_chunks.iter().any(|b| {
                b.tag == c.tag
                    && b.id == c.id
                    && table_reading(&b.data).is_some_and(|r| Some(r) == table_reading(&c.data))
            }) =>
            {
                None
            }
            _ => (!declares_nothing(&c)).then_some(c),
        };
        source_tables.extend(table);
    }
    // A private tree the source builds without parameter labels keeps the base's labels
    // (`TPRP`): the lift writes no labels that are only the defaults, and a person file's
    // labels are part of what character import compares with its template.
    let unlabelled = |id: u16| {
        source_rest.iter().any(|s| &s.tag == b"BHAV" && s.id == id)
            && !source_rest.iter().any(|s| &s.tag == b"TPRP" && s.id == id)
    };
    let mut out: Vec<ChunkData> = Vec::new();
    for b in base_chunks {
        match owner(&b.tag, b.id) {
            Owner::Source if &b.tag == b"TPRP" && unlabelled(b.id) => out.push(b),
            Owner::Source => {}
            // The source's table, under the base's resource label and flags.
            Owner::Definition => match source_tables
                .iter()
                .position(|s| s.tag == b.tag && s.id == b.id)
            {
                Some(at) => out.push(ChunkData {
                    label: b.label,
                    flags: b.flags,
                    ..source_tables.remove(at)
                }),
                None => out.push(b),
            },
            Owner::Base | Owner::BaseById => out.push(b),
        }
    }
    let mut replaced = Vec::new();
    let mut taken: BTreeSet<_> = out.iter().map(key).collect();
    out.extend(source_tables);
    for s in source_rest {
        let keep = match owner(&s.tag, s.id) {
            Owner::Source => true,
            Owner::Base => false,
            Owner::BaseById | Owner::Definition => !taken.contains(&key(&s)),
        };
        if keep {
            taken.insert(key(&s));
            out.push(s);
        } else if !out.iter().any(|o| key(o) == key(&s) && o.data == s.data) {
            replaced.push(format!("{} {}", String::from_utf8_lossy(&s.tag), s.id));
        }
    }
    Ok(Overlaid {
        iff_bytes: encode_iff_with_rsmp(&out)?,
        replaced,
    })
}

/// Compiles the `.antics` object file `source` for an overlay on `base` (lowered with
/// no stub `Init` or `Main`) and overlays it ([`overlay_assets`]).
pub fn build_overlay(
    source: &std::path::Path,
    pack_dir: Option<&std::path::Path>,
    base: &Iff,
) -> Result<Overlaid> {
    check_base(base).map_err(|e| Error::new(format!("the overlay base: {}", e.message)))?;
    let compiled = {
        let _overlay = crate::v2::OverlayLoweringGuard::set(true);
        crate::v2::compile_v2_object_file(source, pack_dir)?
    };
    overlay_assets(&compiled.iff_bytes, base)
}
