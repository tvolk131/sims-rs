//! Importing a family from a `.FAM` file.

use super::*;

/// Revision-gated `NBRS` person fields matching `sims_content::family_import`
/// (`0x423827`).
const IMPORT_PERSON_FIELDS: &[(i32, &[usize])] = &[
    (
        1,
        &[
            2, 3, 4, 5, 6, 7, 9, 10, 11, 12, 16, 20, 15, 26, 17, 18, 46, 47, 48, 49, 50, 51, 52,
            53, 13, 14, 58, 60, 61,
        ],
    ),
    (2, &[56, 57, 63]),
    (3, &[65]),
    (4, &[67, 68]),
    (5, &[69]),
    (6, &[74]),
    (7, &[54, 55, 75, 76]),
    (8, &[80, 81]),
    (9, &[82]),
    (10, &[83, 84, 85, 86]),
];

/// Allocates the destination `(family_id, family_number)` for an imported
/// `.FAM` archive matching `sims_content::family_import::family_numbers`
/// (`0x425dea`, `0x42913f`): verifies a free non-reserved family ID exists,
/// retains `exported_id` when it is positive, non-reserved, and unoccupied,
/// and otherwise falls back to the lowest free non-reserved ID.
fn allocate_imported_family_id(
    families: &BTreeMap<u16, Family>,
    exported_id: u16,
) -> Result<(u16, i32), CafError> {
    let (free_id, number) = allocate_family_id(families)?;
    if exported_id == 0 || exported_id > i16::MAX as u16 {
        return Err(CafError::TemplateInvalid(format!(
            "invalid exported family ID {exported_id}"
        )));
    }
    let id = if !is_reserved_pool_family(exported_id) && !families.contains_key(&exported_id) {
        exported_id
    } else {
        free_id
    };
    Ok((id, number))
}

/// Allocates a destination `NBRS` slot for an imported `.FAM` member matching
/// `sims_content::family_import::allocate_neighbor` (`0x425884`): tries the
/// exported one-based slot first (extending with `None` if past the end), and
/// if occupied pops the last vacant slot or appends a new slot.
fn allocate_imported_neighbor_slot(
    neighbors: &mut Vec<Option<Neighbor>>,
    exported_id: u16,
    placeholder: Neighbor,
) -> Result<i16, CafError> {
    if exported_id == 0 || exported_id > i16::MAX as u16 {
        return Err(CafError::TemplateInvalid(format!(
            "invalid exported neighbor ID {exported_id}"
        )));
    }
    let requested = usize::from(exported_id);
    let slot = if requested > neighbors.len() {
        neighbors.resize(requested, None);
        requested - 1
    } else if neighbors[requested - 1].is_none() {
        requested - 1
    } else if let Some(vacancy) = neighbors.iter().rposition(Option::is_none) {
        vacancy
    } else {
        neighbors.push(None);
        neighbors.len() - 1
    };
    let id = i16::try_from(slot + 1)
        .ok()
        .filter(|&n| n > 0)
        .ok_or(CafError::NoFreeNeighborSlot)?;
    let mut record = placeholder;
    record.id = id;
    neighbors[slot] = Some(record);
    Ok(id)
}

/// Imports a Complete Collection 1.91 Family Bin `.FAM` archive (such as
/// `Export/Alice_7.FAM` or bytes produced by [`export_family_fam`]) directly
/// into `store` under `neighborhood_id` as a new Family Bin household with
/// fresh unique GUIDs, `User%05d.iff` character files, `NBRS` records, and
/// remapped `FINV #2` inventories.
pub fn import_family_fam(
    ctx: &CafContext,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    fam_bytes: &[u8],
    language: u8,
    rng: &mut CrtRng,
) -> Result<CreatedHousehold, CafError> {
    if !(1..=20).contains(&language) {
        return Err(CafError::InvalidText(format!(
            "language code {language} outside native 1..=20 range"
        )));
    }
    let parsed = FamilyFile::parse(fam_bytes)?;
    if parsed.family.house != 0 || parsed.family.secondary_house() != 0 {
        let house = if parsed.family.house != 0 {
            parsed.family.house
        } else {
            parsed.family.secondary_house()
        };
        return Err(CafError::FamilyNotInBin {
            family: parsed.export_info.family_id,
            house,
        });
    }
    let family_name = parsed
        .iff
        .get(b"CTSS", 1000)
        .and_then(|c| StringTable::parse(parsed.iff.data(c)).ok())
        .and_then(|t| t.get(0, language).map(str::to_owned))
        .or_else(|| parsed.name.get(0, language).map(str::to_owned))
        .unwrap_or_default();
    if family_name.trim().is_empty() {
        return Err(CafError::EmptyFamilyName);
    }

    let member_chunk_ids: Vec<u16> = parsed
        .export_info
        .member_ids
        .into_iter()
        .take_while(|&id| id != 0)
        .collect();
    if member_chunk_ids.is_empty() || member_chunk_ids.len() > MAX_HOUSEHOLD_MEMBERS {
        return Err(CafError::InvalidMemberCount {
            count: member_chunk_ids.len(),
        });
    }
    let mut seen_exported_ids = BTreeSet::new();
    for &exported_id in &member_chunk_ids {
        if exported_id > i16::MAX as u16 || !seen_exported_ids.insert(exported_id) {
            return Err(CafError::TemplateInvalid(format!(
                "invalid or duplicate EXPi member ID {exported_id}"
            )));
        }
    }

    // Parse and validate optional FINV #2 up front before acquiring any locks or
    // writing anything to REDB.
    let exported_inventories = match parsed.iff.get(b"FINV", 2) {
        Some(chunk) => parse_finv(parsed.iff.data(chunk))?,
        None => Vec::new(),
    };

    let _guard = CAF_COMMIT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    let snapshot = store
        .load_lot_snapshot(neighborhood_id, 0)?
        .ok_or_else(|| CafError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    let origin_neighborhood = snapshot.neighborhood.clone();
    let mut stored = snapshot.neighborhood;
    let origin_revision = stored.revision;
    let character_files = snapshot.character_files;

    let (family_id, family_number) =
        allocate_imported_family_id(&stored.families, parsed.export_info.family_id)?;
    let fams_chunk = encode_fams(&family_name, language)?;
    let mut used_guids = collect_used_guids(&ctx.catalog_guids, &character_files, &stored);
    let mut reserved_files = BTreeSet::new();

    // First pass: parse all exported members and allocate IDs/GUIDs/files.
    struct ExportedMemberData {
        exported_id: u16,
        first_name: String,
        bio: String,
        body_strings: Vec<String>,
        portrait_2004: Option<Vec<u8>>,
        source_neighbor: Neighbor,
        file_number: i32,
        guid: u32,
        neighbor_id: i16,
    }

    let mut staged = Vec::with_capacity(member_chunk_ids.len());
    let base_high = ((origin_revision as u16) ^ family_id.wrapping_mul(0x0101)).max(1);
    for (idx, &exported_id) in member_chunk_ids.iter().enumerate() {
        let member = parsed.members.get(&exported_id).ok_or_else(|| {
            CafError::TemplateInvalid(format!("FAM member {exported_id} missing uChr"))
        })?;
        let source_neighbor = parsed
            .neighbors
            .entries
            .get(usize::from(exported_id).saturating_sub(1))
            .and_then(Option::as_ref)
            .ok_or_else(|| {
                CafError::TemplateInvalid(format!("FAM member {exported_id} missing NBRS record"))
            })?
            .clone();
        if source_neighbor.person_mode < 0 {
            return Err(CafError::TemplateInvalid(format!(
                "FAM member {exported_id} has negative person revision {}",
                source_neighbor.person_mode
            )));
        }

        let (first_name, bio) = extract_fam_member_text(member, language)?;
        let body_strings: Vec<String> = member
            .body_strings
            .entries
            .iter()
            .filter(|e| member.body_strings.format != Format::Localized || e.language == language)
            .map(|e| e.text.clone())
            .collect();
        let body_strings = if body_strings.is_empty() {
            member
                .body_strings
                .entries
                .iter()
                .filter(|e| e.language == DEFAULT_LANGUAGE)
                .map(|e| e.text.clone())
                .collect()
        } else {
            body_strings
        };
        if let Some(gender) = body_strings.get(12)
            && (gender.to_ascii_lowercase().contains("dog")
                || gender.to_ascii_lowercase().contains("cat"))
        {
            return Err(CafError::InvalidAppearance(format!(
                "FAM member {exported_id} is a pet ({gender:?}); CAF import supports human Sims"
            )));
        }

        let file_number =
            allocate_character_file_number(&character_files, &stored, &reserved_files)?;
        reserved_files.insert(file_number);
        let guid = allocate_unique_guid(
            &used_guids,
            rng,
            base_high.wrapping_add((idx as u16).wrapping_mul(0x13)),
        )?;
        used_guids.insert(guid);

        let placeholder = Neighbor {
            version: 10,
            version_extra: Some(SAVED_REVISION),
            name: format!("user{file_number:05}"),
            unknown_zero: 0,
            person_mode: source_neighbor.person_mode,
            person_data: vec![0; PERSON_WORDS],
            id: 0,
            guid,
            unknown_negative: -1,
            relationships: Vec::new(),
        };
        let neighbor_id =
            allocate_imported_neighbor_slot(&mut stored.neighbors, exported_id, placeholder)?;

        staged.push(ExportedMemberData {
            exported_id,
            first_name,
            bio,
            body_strings,
            portrait_2004: member.portrait.clone(),
            source_neighbor,
            file_number,
            guid,
            neighbor_id,
        });
    }

    // Second pass: remap intra-family relationships (first row per exported
    // target in EXPi order, matching `family_import.rs::copy_neighbor`),
    // transfer revision-gated person_data fields, and synthesize character IFFs.
    let member_id_pairs: Vec<(u16, i16)> = staged
        .iter()
        .map(|m| (m.exported_id, m.neighbor_id))
        .collect();
    let id_map: BTreeMap<i16, i16> = member_id_pairs
        .iter()
        .map(|&(exported_id, new_id)| (exported_id as i16, new_id))
        .collect();

    // Validate and remap FINV #2 inventories before mutating REDB.
    let mut remapped_inventories = Vec::new();
    for inv in exported_inventories.into_iter().flatten() {
        if let Some(&new_neighbor) = id_map.get(&inv.neighbor) {
            if !inv.items.is_empty() {
                remapped_inventories.push(Inventory {
                    neighbor: new_neighbor,
                    items: inv.items,
                });
            }
        } else if !inv.items.is_empty() {
            return Err(CafError::TemplateInvalid(format!(
                "FINV #2 contains non-empty inventory for non-member neighbor {}",
                inv.neighbor
            )));
        }
    }

    let mut created_members = Vec::with_capacity(staged.len());
    let mut member_guids = Vec::with_capacity(staged.len());
    for m in staged {
        let mut person_data = vec![0i16; PERSON_WORDS];
        for &(_, indices) in IMPORT_PERSON_FIELDS
            .iter()
            .take_while(|(since, _)| *since <= m.source_neighbor.person_mode)
        {
            for &index in indices {
                person_data[index] = m
                    .source_neighbor
                    .person_data
                    .get(index)
                    .copied()
                    .unwrap_or(0);
            }
        }
        person_data[person_word::FAMILY] = family_id as i16;

        let relationships: Vec<Relationship> = member_id_pairs
            .iter()
            .filter_map(|&(target_exported, target_new)| {
                let row = m
                    .source_neighbor
                    .relationships
                    .iter()
                    .find(|row| row.target == i32::from(target_exported))?;
                (!row.values.is_empty()).then(|| Relationship {
                    target: i32::from(target_new),
                    values: row.values.clone(),
                })
            })
            .collect();

        let neighbor = Neighbor {
            version: 10,
            version_extra: Some(SAVED_REVISION),
            name: format!("user{:05}", m.file_number),
            unknown_zero: 0,
            person_mode: m.source_neighbor.person_mode,
            person_data: person_data.clone(),
            id: m.neighbor_id,
            guid: m.guid,
            unknown_negative: -1,
            relationships,
        };
        stored.neighbors[usize::from((m.neighbor_id - 1) as u16)] = Some(neighbor.clone());
        stored.deleted_characters.remove(&m.guid);

        let iff_bytes = synthesize_imported_member_iff(
            &ctx.template_iff,
            &m.first_name,
            &m.bio,
            &m.body_strings,
            m.portrait_2004.as_deref(),
            m.guid,
            m.file_number,
            language,
            ctx.wardrobe.as_ref(),
        )?;

        let personality = Personality {
            neat: ((person_data[person_word::NEAT].clamp(0, 1000)) / 100) as u8,
            outgoing: ((person_data[person_word::OUTGOING].clamp(0, 1000)) / 100) as u8,
            active: ((person_data[person_word::ACTIVE].clamp(0, 1000)) / 100) as u8,
            playful: ((person_data[person_word::PLAYFUL].clamp(0, 1000)) / 100) as u8,
            nice: ((person_data[person_word::NICE].clamp(0, 1000)) / 100) as u8,
        };

        member_guids.push(m.guid);
        created_members.push(CreatedSim {
            guid: m.guid,
            neighbor_id: m.neighbor_id,
            file_number: m.file_number,
            file_name: format!("User{:05}.iff", m.file_number),
            first_name: m.first_name,
            bio: m.bio,
            zodiac: personality.zodiac(),
            neighbor,
            iff_bytes,
        });
    }

    for inv in remapped_inventories {
        if let Some(existing) = stored
            .inventories
            .iter_mut()
            .flatten()
            .find(|entry| entry.neighbor == inv.neighbor)
        {
            existing.items = inv.items;
        } else {
            stored.inventories.push(Some(inv));
        }
    }

    let family = Family {
        version: 9,
        house: 0,
        number: family_number,
        budget: parsed.family.budget,
        architecture_value: parsed.family.architecture_value,
        friends: 0,
        flags: parsed.family.flags & 1,
        members: member_guids,
        tail: vec![0; 16],
    };
    stored.families.insert(family_id, family.clone());
    stored.set_family_surname(family_id, &family_name);

    // The file's FAMh, under the ID the family takes (0x4291e6, 0x4107a8).
    let history = parsed.history;
    let committed_revision = persist_household_atomic(
        store,
        neighborhood_id,
        &origin_neighborhood,
        &stored,
        &created_members,
        Some((family_id, history)),
    )?;

    Ok(CreatedHousehold {
        family_id,
        family_name: family_name.trim().to_owned(),
        family_bio: String::new(),
        family,
        fams_chunk,
        members: created_members,
        revision: committed_revision,
    })
}

fn extract_fam_member_text(
    member: &sims_formats::family_file::FamilyMember,
    language: u8,
) -> Result<(String, String), CafError> {
    let raw = member.localized_ctss.as_deref().or(member.ctss.as_deref());
    let Some(bytes) = raw else {
        return Ok((String::new(), String::new()));
    };
    let table = StringTable::parse(bytes)?;
    let name = table
        .entry(0, language)
        .map(|e| decode(&e.raw_text, language))
        .unwrap_or_default();
    let bio = table
        .entry(1, language)
        .map(|e| decode(&e.raw_text, language))
        .unwrap_or_default();
    Ok((name, bio))
}

#[allow(clippy::too_many_arguments)]
fn synthesize_imported_member_iff(
    template: &Iff,
    first_name: &str,
    bio: &str,
    body_strings: &[String],
    portrait_2004: Option<&[u8]>,
    guid: u32,
    file_number: i32,
    language: u8,
    wardrobe: Option<&ImportWardrobe>,
) -> Result<Vec<u8>, CafError> {
    let raw_name = encode_for_language(first_name, language, "Sim first name")?;
    let raw_bio = encode_for_language(bio, language, "Sim bio")?;

    let mut chunks = Vec::new();
    let tags: BTreeSet<[u8; 4]> = template.chunks.iter().map(|c| c.tag).collect();
    for tag in tags {
        for chunk in template.resource_order(&tag)? {
            if tag == *b"XXXX" || (tag == *b"BMP_" && (2002..=2007).contains(&chunk.id)) {
                continue;
            }
            chunks.push(ChunkData {
                tag,
                id: chunk.id,
                flags: chunk.flags,
                label: chunk.label.clone(),
                data: template.data(chunk).to_vec(),
            });
        }
    }

    let mut objds = chunks
        .iter_mut()
        .filter(|chunk| chunk.tag == *b"OBJD" && chunk.flags >> 8 == 0);
    let definition = match (objds.next(), objds.next()) {
        (Some(def), None) => def,
        _ => {
            return Err(CafError::TemplateInvalid(
                "expected exactly one default-variant OBJD in TemplatePerson".into(),
            ));
        }
    };
    if definition.data.len() < 0x90 {
        return Err(CafError::TemplateInvalid(
            "TemplatePerson OBJD shorter than 0x90 bytes".into(),
        ));
    }
    let obj_type = u16::from_le_bytes(definition.data[0x12..0x14].try_into().unwrap());
    let tpl_guid = u32::from_le_bytes(definition.data[0x1c..0x20].try_into().unwrap());
    let body_str_id = u16::from_le_bytes(definition.data[0x26..0x28].try_into().unwrap());
    let catalog_id = u16::from_le_bytes(definition.data[0x52..0x54].try_into().unwrap());
    if obj_type != 2 || tpl_guid != TEMPLATE_PERSON_GUID {
        return Err(CafError::TemplateInvalid(format!(
            "TemplatePerson OBJD type={obj_type} guid={tpl_guid:#010x} mismatch"
        )));
    }
    if body_str_id != 200 {
        return Err(CafError::TemplateInvalid(format!(
            "TemplatePerson OBJD body string table is {body_str_id}, expected 200"
        )));
    }
    definition.data[0x1c..0x20].copy_from_slice(&guid.to_le_bytes());
    definition.data[0x8c..0x90].copy_from_slice(&TEMPLATE_PERSON_GUID.to_le_bytes());
    let mut objd_label = format!("user{file_number:05} - ").into_bytes();
    objd_label.extend_from_slice(&raw_name);
    objd_label.truncate(63);
    definition.label = decode_name(&objd_label);

    let mut encoded_rows = Vec::with_capacity(body_strings.len());
    for row in body_strings {
        encoded_rows.push(encode_w1252(row, "imported uChr row")?);
    }
    let str200_data = encode_localized_strings(
        encoded_rows
            .iter()
            .map(|text| (DEFAULT_LANGUAGE, text.as_slice(), &[][..])),
    )?;
    upsert_chunk(
        &mut chunks,
        ChunkData {
            tag: *b"STR#",
            id: 200,
            flags: CHUNK_CONVERTED,
            label: "bodystring".to_owned(),
            data: str200_data,
        },
    );
    if let Some(wardrobe) = wardrobe {
        refresh_outfits(&mut chunks, wardrobe)?;
    }

    chunks.retain(|chunk| {
        !(chunk.tag == *b"CATS" && chunk.id == catalog_id && chunk.flags >> 8 == 0)
    });
    let ctss_data = encode_localized_strings([
        (language, raw_name.as_slice(), &[][..]),
        (language, raw_bio.as_slice(), &[][..]),
    ])?;
    upsert_chunk(
        &mut chunks,
        ChunkData {
            tag: *b"CTSS",
            id: catalog_id,
            flags: CHUNK_CONVERTED,
            label: String::new(),
            data: ctss_data,
        },
    );

    let mut portraits = PortraitBitmaps::placeholder();
    if let Some(raw_2004) = portrait_2004
        && let Ok(img) = bmp(raw_2004)
        && [img.width, img.height] == PortraitKind::NewImage2004.expected_size()
        && let Ok(normalized) = encode_bmp24(&img)
    {
        portraits.new_image_2004 = normalized;
    }
    for kind in PortraitKind::ALL {
        upsert_chunk(
            &mut chunks,
            ChunkData {
                tag: *b"BMP_",
                id: kind.chunk_id(),
                flags: CHUNK_CONVERTED,
                label: kind.label().to_owned(),
                data: portraits.chunk_bytes(kind).to_vec(),
            },
        );
    }

    Ok(write_iff(&chunks)?)
}
