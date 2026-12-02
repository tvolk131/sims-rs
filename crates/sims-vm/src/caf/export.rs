//! Exporting a family to a `.FAM` file.

use super::*;

/// Serializes `EXPi #0` (version `0x3f` `iPXE`), matching `Export/Alice_7.FAM`.
fn encode_expi(family_id: u16, member_ids: &[u16], language: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(31);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&EXPI_VERSION.to_le_bytes());
    out.extend_from_slice(b"iPXE");
    out.extend_from_slice(&family_id.to_le_bytes());
    let mut slots = [0u16; MAX_HOUSEHOLD_MEMBERS];
    for (slot, &mid) in slots.iter_mut().zip(member_ids.iter()) {
        *slot = mid;
    }
    for mid in slots {
        out.extend_from_slice(&mid.to_le_bytes());
    }
    out.push(language);
    out
}

/// Exports a household from `stored` + `character_files` into a Complete
/// Collection 1.91 `.FAM` IFF container matching `Export/Alice_7.FAM`:
/// `FAMI`, `FAMs`, `CTSS #1000`, `EXPi #0`, per-member `uChr`, `CTSS`,
/// `CTSS + 2000` (localized copy), `BMP_` (`newimage` 2004), `NBRS #1`, and
/// optionally `FINV #2` (`include_finv = true` matches `Alice_7.FAM` chunk-for-chunk;
/// `include_finv = false` also passes `sims_content::family_import::import`).
///
/// It writes no `FAMh`, as for a family that has none, such as one made in
/// Create-a-Family. [`export_stored_family_fam`] exports a stored family
/// with the `FAMh` its neighborhood's save would write.
pub fn export_family_fam(
    stored: &StoredNeighborhood,
    character_files: &BTreeMap<String, Vec<u8>>,
    family_id: u16,
    family_name: &str,
    language: u8,
    include_finv: bool,
) -> Result<Vec<u8>, CafError> {
    export_family_fam_with_history(
        stored,
        character_files,
        family_id,
        family_name,
        language,
        include_finv,
        None,
    )
}

/// Exports family `family_id` of neighborhood `neighborhood_id` in `store`
/// as [`export_family_fam`] does, with the family's `FAMh` when its save
/// inputs hold one. The neighborhood, its character files and its save
/// inputs are read from one snapshot of the store.
///
/// The Family Bin export writes the family through the same routine as the
/// `Neighborhood.iff` save (0x410696, called at 0x428a17), which writes the
/// family's `FAMh` (from its `.FAM` file, else from its record, 0x4107a8)
/// after `FAMs` and before the export's `CTSS #1000` (0x428a6c). A family
/// with neither writes none.
pub fn export_stored_family_fam(
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    family_id: u16,
    family_name: &str,
    language: u8,
    include_finv: bool,
) -> Result<Vec<u8>, CafError> {
    let snapshot = store
        .load_export_snapshot(neighborhood_id)?
        .ok_or_else(|| CafError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    export_family_fam_with_history(
        &snapshot.neighborhood,
        &snapshot.character_files,
        family_id,
        family_name,
        language,
        include_finv,
        snapshot
            .save_inputs
            .histories
            .get(&family_id)
            .map(Vec::as_slice),
    )
}

/// [`export_family_fam`] writing `history`, if any, as the family's `FAMh`
/// (ID `family_id`, after `FAMs`).
pub fn export_family_fam_with_history(
    stored: &StoredNeighborhood,
    character_files: &BTreeMap<String, Vec<u8>>,
    family_id: u16,
    family_name: &str,
    language: u8,
    include_finv: bool,
    history: Option<&[u8]>,
) -> Result<Vec<u8>, CafError> {
    let family = stored
        .families
        .get(&family_id)
        .ok_or_else(|| CafError::FamilyNotFound {
            neighborhood: stored.name.clone(),
            family: family_id,
        })?;
    if family.members.is_empty() || family.members.len() > MAX_HOUSEHOLD_MEMBERS {
        return Err(CafError::InvalidMemberCount {
            count: family.members.len(),
        });
    }
    let fams = encode_fams(family_name, language)?;

    // Index character IFFs by OBJD GUID, scanning `.far` archives before loose
    // `.iff` files so loose character files take precedence over shadowed FAR
    // archive members (matching `Index::add_character_files`).
    let mut char_iffs_by_guid: BTreeMap<u32, Iff> = BTreeMap::new();
    let mut index_iff = |bytes: &[u8]| {
        if let Ok(iff) = Iff::parse(bytes.to_vec()) {
            for chunk in iff.all(b"OBJD") {
                if let Some(raw) = iff.data(chunk).get(0x1c..0x20) {
                    let guid = u32::from_le_bytes(raw.try_into().unwrap());
                    char_iffs_by_guid.insert(guid, iff.clone());
                }
            }
        }
    };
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
                        index_iff(slice);
                    }
                }
            }
        }
    }
    for (key, bytes) in character_files {
        if !key.to_ascii_lowercase().ends_with(".far") {
            index_iff(bytes);
        }
    }

    let mut used_ctss_ids = BTreeSet::from([1000u16]);
    let mut member_ids = Vec::with_capacity(family.members.len());
    let mut member_chunks = Vec::new();
    for &guid in &family.members {
        let (slot_idx, neighbor) = stored
            .neighbors
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| slot.as_ref().map(|n| (idx, n)))
            .find(|(_, n)| n.guid == guid)
            .ok_or_else(|| {
                CafError::TemplateInvalid(format!(
                    "family {family_id} member GUID {guid:#010x} has no NBRS record"
                ))
            })?;
        let mid = u16::try_from(slot_idx + 1)
            .ok()
            .filter(|&id| id > 0 && id <= i16::MAX as u16 && (id as i16) == neighbor.id)
            .ok_or(CafError::NoFreeNeighborSlot)?;
        let localized_id = mid.checked_add(2000).ok_or_else(|| {
            CafError::TemplateInvalid(format!(
                "family {family_id} member slot {mid} overflows localized CTSS ID"
            ))
        })?;
        if !used_ctss_ids.insert(mid) || !used_ctss_ids.insert(localized_id) {
            return Err(CafError::TemplateInvalid(format!(
                "family {family_id} member slot {mid} collides with another CTSS chunk ID \
                 (1000 or member+2000)"
            )));
        }
        member_ids.push(mid);

        let iff = char_iffs_by_guid.get(&guid).ok_or_else(|| {
            CafError::TemplateInvalid(format!(
                "family {family_id} member GUID {guid:#010x} has no character IFF in store"
            ))
        })?;
        let str200 = iff.get(b"STR#", 200).ok_or_else(|| {
            CafError::TemplateInvalid(format!(
                "character {guid:#010x} is missing STR# 200 (bodystring)"
            ))
        })?;
        member_chunks.push(ChunkData {
            tag: *b"uChr",
            id: mid,
            flags: CHUNK_CONVERTED,
            label: "bodystring".to_owned(),
            data: iff.data(str200).to_vec(),
        });

        let ctss_chunk = iff.get(b"CTSS", 2000);
        let (ctss_bytes, name_bytes, bio_bytes, name_text, bio_text) =
            if let Some(chunk) = ctss_chunk {
                let raw = iff.data(chunk).to_vec();
                let parsed = StringTable::parse(&raw)?;
                let name = parsed
                    .entry(0, language)
                    .map(|e| e.raw_text.clone())
                    .unwrap_or_default();
                let bio = parsed
                    .entry(1, language)
                    .map(|e| e.raw_text.clone())
                    .unwrap_or_default();
                let name_s = decode(&name, language);
                let bio_s = decode(&bio, language);
                (raw, name, bio, name_s, bio_s)
            } else {
                let empty = encode_localized_strings([
                    (language, &[][..], &[][..]),
                    (language, &[][..], &[][..]),
                ])?;
                (empty, Vec::new(), Vec::new(), String::new(), String::new())
            };
        member_chunks.push(ChunkData {
            tag: *b"CTSS",
            id: mid,
            flags: CHUNK_CONVERTED,
            label: String::new(),
            data: ctss_bytes,
        });

        // Localized CTSS at `mid + 2000`: include every native language 1..=20
        // whose code page preserves `name_text` and `bio_text` verbatim (all 20
        // languages for ASCII text, matching `Alice_7.FAM` CTSS 2464; active
        // language + compatible Western languages for non-ASCII 1252 text).
        let mut all_langs = Vec::with_capacity(40);
        for lang in 1u8..=20 {
            if lang == language
                || (decode(&name_bytes, lang) == name_text && decode(&bio_bytes, lang) == bio_text)
            {
                all_langs.push((lang, name_bytes.as_slice(), &[][..]));
                all_langs.push((lang, bio_bytes.as_slice(), &[][..]));
            }
        }
        let ctss_2000 = encode_localized_strings(all_langs)?;
        member_chunks.push(ChunkData {
            tag: *b"CTSS",
            id: localized_id,
            flags: CHUNK_CONVERTED,
            label: String::new(),
            data: ctss_2000,
        });

        if let Some(bmp2004) = iff.get(b"BMP_", 2004) {
            member_chunks.push(ChunkData {
                tag: *b"BMP_",
                id: mid,
                flags: CHUNK_CONVERTED,
                label: String::new(),
                data: iff.data(bmp2004).to_vec(),
            });
        }
    }

    // Export clears neighborhood-local CAF/move-in flags (keeping only bit 0),
    // matching `Export/Alice_7.FAM` (`flags == 0`) and `family_import.rs`.
    let mut exported_family = family.clone();
    exported_family.flags &= 1;
    let mut chunks = vec![
        ChunkData {
            tag: *b"FAMI",
            id: family_id,
            flags: CHUNK_CONVERTED,
            label: String::new(),
            data: encode_fami(&exported_family),
        },
        ChunkData {
            tag: *b"FAMs",
            id: family_id,
            flags: CHUNK_CONVERTED,
            label: String::new(),
            data: fams.clone(),
        },
    ];
    if let Some(history) = history {
        chunks.push(ChunkData {
            tag: *b"FAMh",
            id: family_id,
            flags: CHUNK_CONVERTED,
            label: String::new(),
            data: history.to_vec(),
        });
    }
    chunks.extend([
        ChunkData {
            tag: *b"CTSS",
            id: 1000,
            flags: CHUNK_CONVERTED,
            label: String::new(),
            data: fams,
        },
        ChunkData {
            tag: *b"EXPi",
            id: 0,
            flags: CHUNK_CONVERTED,
            label: String::new(),
            data: encode_expi(family_id, &member_ids, language),
        },
    ]);
    chunks.extend(member_chunks);
    chunks.push(ChunkData {
        tag: *b"NBRS",
        id: 1,
        flags: CHUNK_CONVERTED,
        label: String::new(),
        data: encode_nbrs(&stored.neighbors)?,
    });
    if include_finv {
        chunks.push(ChunkData {
            tag: *b"FINV",
            id: 2,
            flags: CHUNK_CONVERTED,
            label: String::new(),
            data: encode_finv(&member_ids, &stored.inventories),
        });
    }

    let bytes = write_iff(&chunks)?;
    // Self-check that the exported .FAM parses cleanly.
    let _ = FamilyFile::parse(&bytes)?;
    Ok(bytes)
}
