//! Starting funds, and allocating family ids, character file numbers and GUIDs.

use super::*;

pub(super) fn read_starting_funds(index: &Index) -> Option<i32> {
    let (_, resource) = index.named("Global.iff").next()?;
    let bytes = resource.read().ok()?;
    let iff = Iff::parse(bytes).ok()?;
    read_starting_funds_from_iff(&iff)
}

pub(super) fn read_starting_funds_from_iff(iff: &Iff) -> Option<i32> {
    let chunk = iff.get(b"FCNS", NEIGHBORHOOD_TUNING_ID)?;
    let fcns = Constants::parse(iff.data(chunk)).ok()?;
    fcns.entries
        .iter()
        .find(|entry| entry.name.eq_ignore_ascii_case("money for new family"))
        .map(|entry| entry.value as i32)
}

/// Whether `family_id` is reserved for the default/unfamilied slot (`0`) or a
/// Complete Collection NPC/Townie/Tourist/Stray pool family (`2000`,
/// `3000..=3009`, `4000`, `5000`, `5500`, `6000`).
#[must_use]
pub const fn is_reserved_pool_family(family_id: u16) -> bool {
    matches!(
        family_id,
        0 | 2000 | 3000..=3009 | 4000 | 5000 | 5500 | 6000
    )
}

/// Allocates the next available `(family_id, family_number)` pair matching
/// `Sims.exe` `0x425dea`: lowest unused positive ID in `1..=i16::MAX` (skipping
/// reserved pool IDs) and `max(existing family.number, 0) + 1`.
pub fn allocate_family_id(families: &BTreeMap<u16, Family>) -> Result<(u16, i32), CafError> {
    let id = (1..=i16::MAX as u16)
        .find(|&candidate| {
            !is_reserved_pool_family(candidate) && !families.contains_key(&candidate)
        })
        .ok_or(CafError::NoFreeFamilyId)?;
    let number = families
        .values()
        .map(|family| family.number)
        .max()
        .unwrap_or(0)
        .max(0)
        .wrapping_add(1);
    Ok((id, number))
}

/// Parses a `User%05d.iff` (or `user%05d`) character file number, if it matches.
fn parse_user_file_number(name: &str) -> Option<i32> {
    let file_name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let lower = file_name.to_ascii_lowercase();
    let digits = lower
        .strip_prefix("user")?
        .strip_suffix(".iff")
        .unwrap_or_else(|| lower.strip_prefix("user").unwrap_or(""));
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<i32>().ok()
}

/// Visits every loose `.iff` and `.far`-archived member payload inside
/// `character_files`, matching how `Index::add_character_files` mounts both
/// loose files and `.far` archives from a neighborhood's `Characters` store.
fn visit_character_blobs(
    character_files: &BTreeMap<String, Vec<u8>>,
    mut visit: impl FnMut(&str, &[u8]),
) {
    for (key, bytes) in character_files {
        if key.to_ascii_lowercase().ends_with(".far") {
            let file_len = bytes.len() as u64;
            if let Ok(offset) = manifest_offset(bytes, file_len)
                && directory_len(offset, file_len).is_ok()
                && let Ok(entries) = far_directory(&bytes[offset as usize..], file_len)
            {
                for entry in entries {
                    if !entry.within_payload(offset) {
                        continue;
                    }
                    let start = entry.offset as usize;
                    let end = start.saturating_add(entry.stored_size as usize);
                    if let Some(slice) = bytes.get(start..end) {
                        visit(&entry.name, slice);
                    }
                }
            }
        } else {
            visit(key, bytes);
        }
    }
}

/// Allocates the lowest unused character file number (`User%05d.iff`) in
/// `0..32000`, avoiding every existing character file in REDB (loose or inside
/// `.far` archives), every runtime-made character, every `NBRS` user filename,
/// and every number in `reserved`.
pub fn allocate_character_file_number(
    character_files: &BTreeMap<String, Vec<u8>>,
    stored: &StoredNeighborhood,
    reserved: &BTreeSet<i32>,
) -> Result<i32, CafError> {
    let mut used = reserved.clone();
    visit_character_blobs(character_files, |name, _| {
        if let Some(n) = parse_user_file_number(name) {
            used.insert(n);
        }
    });
    for made in stored.made_characters.made.values() {
        used.insert(made.file);
    }
    for neighbor in stored.neighbors.iter().flatten() {
        if let Some(n) = parse_user_file_number(&neighbor.name) {
            used.insert(n);
        }
    }
    (0..CHARACTER_FILE_LIMIT)
        .find(|candidate| !used.contains(candidate))
        .ok_or(CafError::NoFreeCharacterFile)
}

/// Collects every GUID already in use or tombstoned across the install catalog,
/// REDB character files (loose `.iff` and `.far` archives), neighborhood
/// families, `NBRS`, runtime-made characters, and deleted/tombstoned character
/// epochs.
pub fn collect_used_guids(
    catalog_guids: &BTreeSet<u32>,
    character_files: &BTreeMap<String, Vec<u8>>,
    stored: &StoredNeighborhood,
) -> BTreeSet<u32> {
    let mut used = catalog_guids.clone();
    used.insert(0);
    used.insert(TEMPLATE_PERSON_GUID);
    visit_character_blobs(character_files, |_, bytes| {
        if let Ok(iff) = Iff::parse(bytes.to_vec()) {
            for chunk in iff.all(b"OBJD") {
                let data = iff.data(chunk);
                if let Some(raw) = data.get(0x1c..0x20) {
                    used.insert(u32::from_le_bytes(raw.try_into().unwrap()));
                }
            }
        }
    });
    for family in stored.families.values() {
        used.extend(family.members.iter().copied());
    }
    for neighbor in stored.neighbors.iter().flatten() {
        used.insert(neighbor.guid);
    }
    used.extend(stored.made_characters.made.keys().copied());
    used.extend(stored.deleted_characters.iter().copied());
    used.extend(stored.deleted_at_epoch.keys().copied());
    used
}

/// Allocates a fresh unique non-zero GUID not in `used_guids`, matching
/// `Sims.exe` `0x4725ff`'s `(high << 16) ^ crt_rand15()` structure.
pub fn allocate_unique_guid(
    used_guids: &BTreeSet<u32>,
    rng: &mut CrtRng,
    high_word_seed: u16,
) -> Result<u32, CafError> {
    let mut high = if high_word_seed == 0 {
        0x4001u16
    } else {
        high_word_seed
    };
    for _ in 0..65_536u32 {
        let low = u32::from(rng.next_u15());
        let candidate = (u32::from(high) << 16) ^ low;
        if candidate != 0 && !used_guids.contains(&candidate) {
            return Ok(candidate);
        }
        high = high.wrapping_add(1);
        if high == 0 {
            high = 1;
        }
    }
    Err(CafError::NoFreeGuid)
}
