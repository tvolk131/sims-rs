//! Loading the library, and its room, autonomy and score-curve tuning.

use super::*;

/// Loads one index resource as a code library exactly as [`Program::link_with_pool`]
/// does, so a caller can tell whether the VM would accept it (a failure here fails the
/// whole link). `is_global` must be true for the catalog's `Global.iff`.
pub fn load_library(
    index: &Index,
    resource: usize,
    is_global: bool,
    pool: &ArchivePool,
) -> Result<Library> {
    load_library_with_pool(index, resource, is_global, pool)
}

pub(super) fn load_library_with_pool(
    index: &Index,
    resource: usize,
    is_global: bool,
    pool: &ArchivePool,
) -> Result<Library> {
    let file = &index.resources[resource];
    let location = file.location(&index.root);
    let format =
        |tag: &str, id: u16, e| sims_content::Error::format(&format!("{location} {tag} #{id}"), e);
    let iff =
        Iff::parse(file.read_with(pool)?).map_err(|e| sims_content::Error::format(&location, e))?;
    let mut library = Library::default();
    for chunk in &iff.chunks {
        let data = iff.data(chunk);
        match &chunk.tag {
            b"BHAV" => {
                let behavior = Behavior::parse(data).map_err(|e| format("BHAV", chunk.id, e))?;
                library.behaviors.insert(chunk.id, behavior);
                library.names.insert(chunk.id, chunk.label.clone());
            }
            b"STR#" => {
                let table = match string_table(data, iff.resource_flags(chunk)) {
                    Ok(table) => table,
                    // The loader skips a deleted chunk (0x41c542), so
                    // one that does not parse does not stop the link.
                    Err(_) if chunk.flags & sims_formats::iff::DELETED != 0 => continue,
                    Err(e) => return Err(format("STR#", chunk.id, e).into()),
                };
                let entries: Vec<String> = table
                    .entries
                    .iter()
                    .filter(|entry| entry.language == 1)
                    .map(|entry| entry.text.clone())
                    .collect();
                if chunk.id == TREE_NAMES {
                    library.tree_names.clone_from(&entries);
                }
                library.strings.insert(chunk.id, entries);
            }
            b"\0CST" => {
                if iff.get(b"\0CST", chunk.id).is_some() {
                    library.legacy_strings.insert(chunk.id);
                }
            }
            b"CATS" => {
                if iff.get(b"CATS", chunk.id).is_some() {
                    library.legacy_catalog_strings.insert(chunk.id);
                }
            }
            b"FWAV" => {
                let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
                let name = data[..end].iter().map(|&b| char::from(b)).collect();
                library.sounds.insert(chunk.id, name);
            }
            b"BCON" => {
                let constants =
                    execution::constants(data).map_err(|e| format("BCON", chunk.id, e))?;
                library.constants.insert(chunk.id, constants);
            }
            b"FCNS" => {
                let table = sims_formats::tuning::Constants::parse(data)
                    .map_err(|e| format("FCNS", chunk.id, e))?;
                library.tuning.insert(chunk.id, table);
            }
            b"TTAB" => {
                let table = InteractionTable::parse(data).ok();
                library.interactions.insert(chunk.id, table);
            }
            b"SLOT" => {
                let slots = Slots::parse(data).map_err(|e| format("SLOT", chunk.id, e))?;
                let count = slots.entries.iter().filter(|s| s.kind == 0).count();
                library.containers.insert(chunk.id, count);
                library.slots.insert(chunk.id, slots.entries);
            }
            _ => {}
        }
    }
    // Portrait bitmap 2002 (0x7d2) read by 0x4e92a8 -> 0x4e9260 -> 0x4dece6
    // -> 0x4ded4a -> 0x41cb2f -> 0x41bab1: 0x41bad8 zeros the lookup key's
    // high byte, so only a neutral-language (high byte 0) BMP_ 2002 matches.
    library.has_portrait_bitmap = iff
        .get(b"BMP_", PORTRAIT_BITMAP)
        .is_some_and(|chunk| is_native_portrait_bmp(iff.data(chunk)));
    // 0x43c6b9/0x43c2c1/0x43c5bf → 0x43e48a → 0x465970 → 0x413094..0x4130dd:
    // only loose files under `Characters` are opened with writable = 1, and
    // `FlatFile::Open` sets `CanWrite()` (byte +8) only if the read-write
    // open actually succeeds (falling back to read-only on failure). Inline
    // loose character files from a persistence store are logically writable
    // without probing the host process's working directory.
    library.writable = file.member.is_none()
        && index
            .mounts
            .get(file.mount)
            .is_some_and(|m| m.path == Index::CHARACTERS)
        && (file.is_inline()
            || std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&file.path)
                .is_ok());
    // The string tables as the original's loader finds them.
    let ids: BTreeSet<u16> = iff
        .chunks
        .iter()
        .filter(|chunk| &chunk.tag == b"STR#")
        .map(|chunk| chunk.id)
        .collect();
    for id in ids {
        let Some(chunk) = iff.get(b"STR#", id) else {
            library.loaded_strings.insert(id, None);
            continue;
        };
        // A file whose resource map does not match its chunks, which
        // the original reads as the map has it (0x41bfdd to 0x41c032),
        // fails the link below (`resource_order`).
        let data = iff.data(chunk);
        if let Some(why) = unported_strings(iff.resource_flags(chunk), data) {
            library.unported_strings.insert(id, why);
            continue;
        }
        let table =
            sims_formats::strings::StringTable::parse(data).map_err(|e| format("STR#", id, e))?;
        if english_fallback(&table.entries) {
            library.unported_strings.insert(
                id,
                "has entries with a language and none in US English, which the loader \
                 reads again for English (0x47006b to 0x4700d0)",
            );
            continue;
        }
        let loaded = loaded_order(&table.entries);
        if library.strings.get(&id) != Some(&loaded) {
            library.loaded_strings.insert(id, Some(loaded));
        }
    }
    // Catalog string tables (CTSS) as `0x4061e3` / `0x470ca7` loads them.
    let ctss_ids: BTreeSet<u16> = iff
        .chunks
        .iter()
        .filter(|chunk| &chunk.tag == b"CTSS")
        .map(|chunk| chunk.id)
        .collect();
    for id in ctss_ids {
        let Some(chunk) = iff.get(b"CTSS", id) else {
            continue;
        };
        let data = iff.data(chunk);
        if let Some(why) = unported_strings(iff.resource_flags(chunk), data) {
            library.unported_catalog_strings.insert(id, why);
            continue;
        }
        let table =
            sims_formats::strings::StringTable::parse(data).map_err(|e| format("CTSS", id, e))?;
        let entries = table
            .entries
            .iter()
            .map(|entry| (entry.language, entry.text.clone()))
            .collect();
        library.catalog_strings.insert(id, entries);
    }
    // The native resource order (the rsmp map when there is one), as the
    // catalog registers definitions. The old prototype kept physical
    // file order instead (legacy/crates/sims-content/src/vm.rs:187).
    let definitions = iff
        .resource_order(b"OBJD")
        .map_err(|e| sims_content::Error::format(&location, e))?;
    for chunk in definitions {
        let words = definition_words(iff.data(chunk)).map_err(|e| format("OBJD", chunk.id, e))?;
        library.definition_order.push(chunk.id);
        library.definitions.insert(chunk.id, words);
        let callbacks = match iff.get(b"OBJf", chunk.id) {
            Some(table) => {
                ObjectFunctions::parse(iff.data(table))
                    .map_err(|e| format("OBJf", table.id, e))?
                    .entries
            }
            // The fallback reads the normalized record
            // (legacy/crates/sims-content/src/vm.rs:351-370).
            None => DEFINITION_CALLBACKS
                .iter()
                .map(|&offset| ObjectFunction {
                    condition: 0,
                    action: words[offset / 2] as u16,
                })
                .collect(),
        };
        library.callbacks.insert(chunk.id, callbacks);
    }
    library.cached_tuning = Some(build_library_tuning_cache(&library, is_global));
    Ok(library)
}

pub(super) fn compute_room_tuning(library: Option<&Library>) -> Tuning {
    let table = library.and_then(|library| library.tuning.get(&ROOM_TUNING));
    Tuning::from_lookup(|name| table.and_then(|table| table.get(name)))
}

pub(super) fn compute_autonomy_constants(library: Option<&Library>) -> crate::autonomy::Constants {
    use crate::autonomy::Constants;
    use sims_core::{Ext, F32};
    let table = library.and_then(|library| library.tuning.get(&AUTONOMY_TUNING));
    let value = |name: &str, default: u32| {
        table
            .and_then(|table| {
                table
                    .entries
                    .iter()
                    .find(|entry| entry.name.eq_ignore_ascii_case(name))
            })
            .map_or(F32::from_bits(default), |entry| F32::from_f32(entry.value))
    };
    Constants {
        family_threshold: value("min autonomy score for family", 0x3e4c_cccd),
        visitor_threshold: value("min autonomy score for visitors", 0x3d4c_cccd),
        attenuation: [
            value("low attenuation", 0x3b03_126f),
            value("moderate attenuation", 0x3ca3_d70a),
            value("high attenuation", 0x3dcc_cccd),
        ],
        visitor_attenuation: [
            value("visitor low attenuation", 0x3b03_126f),
            value("visitor moderate attenuation", 0x3ca3_d70a),
            value("visitor high attenuation", 0x3dcc_cccd),
        ],
        sitting_threshold: value("min autonomy score for sitting", 0x3e4c_cccd),
        random_count: Ext::from_f32(value("random selection count", 0x4120_0000)).to_i32_truncate(),
        distance_attenuation: value("functional distance attenuation", 0x4040_0000),
        friendship_threshold: Ext::from_f32(value("friendship threshold", 0x41c8_0000))
            .to_i32_truncate(),
    }
}

pub(super) fn parse_score_curves(
    strings: &[String],
    table: u16,
) -> std::result::Result<Vec<sims_sim::motives::Curve>, String> {
    use crate::autonomy::{SCORE_MOTIVES, SCORE_POINTS};
    SCORE_MOTIVES
        .iter()
        .enumerate()
        .map(|(i, &motive)| {
            let text = strings
                .get(i)
                .ok_or_else(|| format!("string table {table} has no entry {i}"))?;
            Ok(sims_sim::motives::Curve::parse(motive, text, SCORE_POINTS))
        })
        .collect()
}

fn build_library_tuning_cache(library: &Library, is_global: bool) -> LibraryTuningCache {
    let mut score_curves = BTreeMap::new();
    if is_global {
        for table in [501u16, 503u16] {
            if let Some(strings) = library.strings.get(&table)
                && let Ok(parsed) = parse_score_curves(strings, table)
            {
                score_curves.insert(table, parsed);
            }
        }
    }
    for words in library.definitions.values() {
        let custom = words[51] as u16;
        if custom != 0
            && !score_curves.contains_key(&custom)
            && let Some(strings) = library.strings.get(&custom)
            && let Ok(parsed) = parse_score_curves(strings, custom)
        {
            score_curves.insert(custom, parsed);
        }
    }
    LibraryTuningCache {
        room_tuning: is_global.then(|| compute_room_tuning(Some(library))),
        autonomy_constants: is_global.then(|| compute_autonomy_constants(Some(library))),
        score_curves,
    }
}
