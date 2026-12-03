//! Committing a family to the neighborhood and the Family Bin, deleting a bin family, and the neighbor and inventory records.

use super::*;

/// Creates a household and all of its member character IFFs in `store` under
/// `neighborhood_id` using `install_root` read-only.
pub fn commit_family(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    spec: &FamilySpec,
    rng: &mut CrtRng,
) -> Result<CreatedHousehold, CafError> {
    spec.validate()?;
    let ctx = CafContext::from_install(install_root)?;
    commit_family_with_context(&ctx, store, neighborhood_id, spec, rng)
}

/// Performs a single checked neighborhood save, translating store version
/// mismatches into [`CafError`].
fn checked_save_neighborhood(
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    expected_instance: u128,
    expected_revision: u64,
    state: &StoredNeighborhood,
) -> Result<(u128, u64), CafError> {
    match store.save_neighborhood_checked(
        neighborhood_id,
        expected_instance,
        expected_revision,
        state,
    )? {
        Ok(version) => Ok(version),
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            Err(CafError::NeighborhoodMismatch {
                expected: format!("{neighborhood_id}#{expected:032x}"),
                actual: format!("{neighborhood_id}#{current:032x}"),
            })
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            Err(CafError::StaleNeighborhood {
                neighborhood: neighborhood_id.to_owned(),
                expected_revision: expected,
                current_revision: current,
            })
        }
    }
}

/// Persists synthesized character IFFs and `final_stored` atomically inside a
/// single REDB write transaction via
/// [`NeighborhoodStore::save_characters_and_neighborhood_checked`].
///
/// Checking `(origin_neighborhood.instance_id, origin_neighborhood.revision)`
/// inside the same write transaction that writes all `User%05d.iff` blobs and
/// the updated `StoredNeighborhood` record eliminates any partial-write window
/// against concurrent `import_directory`, `delete_neighborhood`, lot saves, or
/// crashes: on conflict, zero character files and zero neighborhood rows are
/// written.
///
/// `move_in` is a family moving in from a `.FAM` file, with the file's FAMh:
/// the same transaction records it in the save inputs
/// ([`SaveInputs::move_in_family`]), as the import hands the file to the
/// family (+0x140, 0x4291e6) and the save copies its FAMh from it
/// (0x4107a8).
pub(super) fn persist_household_atomic(
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    origin_neighborhood: &StoredNeighborhood,
    final_stored: &StoredNeighborhood,
    created_members: &[CreatedSim],
    move_in: Option<(u16, Option<Vec<u8>>)>,
) -> Result<u64, CafError> {
    let files = created_members
        .iter()
        .map(|member| (member.file_name.as_str(), member.iff_bytes.as_slice()));
    let committed = match move_in {
        Some((family, history)) => store.save_characters_neighborhood_and_save_inputs_checked(
            neighborhood_id,
            origin_neighborhood.instance_id,
            origin_neighborhood.revision,
            files,
            final_stored,
            |inputs: &mut SaveInputs| inputs.move_in_family(family, history),
        )?,
        None => store.save_characters_and_neighborhood_checked(
            neighborhood_id,
            origin_neighborhood.instance_id,
            origin_neighborhood.revision,
            files,
            final_stored,
        )?,
    };
    match committed {
        Ok((_, committed_revision)) => Ok(committed_revision),
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            Err(CafError::NeighborhoodMismatch {
                expected: format!("{neighborhood_id}#{expected:032x}"),
                actual: format!("{neighborhood_id}#{current:032x}"),
            })
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            Err(CafError::StaleNeighborhood {
                neighborhood: neighborhood_id.to_owned(),
                expected_revision: expected,
                current_revision: current,
            })
        }
    }
}

/// Like [`commit_family`], reusing a pre-loaded [`CafContext`] (suitable for
/// repeated CAF commits or pure unit tests without `SIMS_INSTALL`).
pub fn commit_family_with_context(
    ctx: &CafContext,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    spec: &FamilySpec,
    rng: &mut CrtRng,
) -> Result<CreatedHousehold, CafError> {
    commit_family_with_context_hook(ctx, store, neighborhood_id, spec, rng, || {})
}

pub(super) fn commit_family_with_context_hook(
    ctx: &CafContext,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    spec: &FamilySpec,
    rng: &mut CrtRng,
    on_after_snapshot: impl FnOnce(),
) -> Result<CreatedHousehold, CafError> {
    spec.validate()?;

    let _guard = CAF_COMMIT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    let snapshot = store
        .load_lot_snapshot(neighborhood_id, 0)?
        .ok_or_else(|| CafError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    on_after_snapshot();
    let origin_neighborhood = snapshot.neighborhood.clone();
    let mut stored = snapshot.neighborhood;
    let origin_revision = stored.revision;
    let character_files = snapshot.character_files;

    let (family_id, family_number) = allocate_family_id(&stored.families)?;
    let family_name = spec.family_name.trim().to_owned();
    let fams_chunk = encode_fams(&family_name, spec.language)?;
    let starting_funds = spec.starting_funds.unwrap_or(ctx.starting_funds);

    let mut used_guids = collect_used_guids(&ctx.catalog_guids, &character_files, &stored);
    let mut reserved_files = BTreeSet::new();
    let mut created_members = Vec::with_capacity(spec.members.len());
    let mut member_guids = Vec::with_capacity(spec.members.len());

    // Synthesize every character IFF and NBRS record in memory before writing
    // anything to REDB so validation or synthesis errors leave the store untouched.
    let base_high = ((origin_revision as u16) ^ family_id.wrapping_mul(0x0101)).max(1);
    for (idx, member_spec) in spec.members.iter().enumerate() {
        let file_number =
            allocate_character_file_number(&character_files, &stored, &reserved_files)?;
        reserved_files.insert(file_number);

        let high_seed = base_high.wrapping_add((idx as u16).wrapping_mul(0x13));
        let guid = allocate_unique_guid(&used_guids, rng, high_seed)?;
        used_guids.insert(guid);

        let iff_bytes = synthesize_character_iff(
            &ctx.template_iff,
            member_spec,
            guid,
            file_number,
            spec.language,
            ctx.wardrobe.as_ref(),
        )?;

        let placeholder_neighbor =
            synthesize_neighbor(member_spec, 0, guid, file_number, family_id, rng);
        let neighbor_id = allocate_record(&mut stored.neighbors, placeholder_neighbor)
            .map_err(|_| CafError::NoFreeNeighborSlot)?;
        let neighbor = stored.neighbors[usize::from((neighbor_id - 1) as u16)]
            .clone()
            .expect("allocated slot is occupied");

        stored.deleted_characters.remove(&guid);

        member_guids.push(guid);
        created_members.push(CreatedSim {
            guid,
            neighbor_id,
            file_number,
            file_name: format!("User{file_number:05}.iff"),
            first_name: member_spec.first_name.trim().to_owned(),
            bio: member_spec.bio.clone(),
            zodiac: member_spec.personality.zodiac(),
            neighbor,
            iff_bytes,
        });
    }

    let family = Family {
        version: 9,
        house: 0,
        number: family_number,
        budget: starting_funds,
        architecture_value: 0,
        friends: 0,
        flags: CAF_INITIAL_FAMILY_FLAGS,
        members: member_guids,
        tail: vec![0; 16],
    };
    stored.families.insert(family_id, family.clone());
    stored.set_family_surname(family_id, &family_name);

    let committed_revision = persist_household_atomic(
        store,
        neighborhood_id,
        &origin_neighborhood,
        &stored,
        &created_members,
        None,
    )?;

    Ok(CreatedHousehold {
        family_id,
        family_name,
        family_bio: spec.family_bio.clone(),
        family,
        fams_chunk,
        members: created_members,
        revision: committed_revision,
    })
}

/// Deletes an un-housed playable Family Bin household (`house == 0`,
/// `secondary_house() == 0`, not a reserved pool family) from `store`:
///
/// - Removes the `FAMI` entry.
/// - For every member GUID not referenced by any remaining household:
///   - Vacates its `NBRS` slot(s) in place (`None`), preserving all other
///     neighbor IDs.
///   - Scrubs reciprocal relationships in all other `NBRS` entries and removes
///     its `NGBH` inventory entry.
///   - Removes any runtime-made entry in `made_characters`.
///   - Advances `deletion_epoch` and records `deleted_characters` +
///     `deleted_at_epoch` tombstones so reloading any lot never resurrects the
///     deleted Sim even while character `.iff` blobs remain in REDB.
pub fn delete_bin_family(
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    family_id: u16,
) -> Result<DeletedFamilyReport, CafError> {
    if is_reserved_pool_family(family_id) {
        return Err(CafError::ReservedFamily { family: family_id });
    }

    let _guard = CAF_COMMIT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    let mut stored = store
        .load_neighborhood(neighborhood_id)?
        .ok_or_else(|| CafError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    let origin_instance_id = stored.instance_id;
    let origin_revision = stored.revision;

    let family = stored
        .families
        .get(&family_id)
        .ok_or_else(|| CafError::FamilyNotFound {
            neighborhood: neighborhood_id.to_owned(),
            family: family_id,
        })?;
    if family.house != 0 || family.secondary_house() != 0 {
        let house = if family.house != 0 {
            family.house
        } else {
            family.secondary_house()
        };
        return Err(CafError::FamilyNotInBin {
            family: family_id,
            house,
        });
    }

    let removed_family = stored
        .families
        .remove(&family_id)
        .expect("verified present above");
    stored.remove_family_surname(family_id);
    let still_referenced: BTreeSet<u32> = stored
        .families
        .values()
        .flat_map(|f| f.members.iter().copied())
        .collect();

    let mut deleted_guids = Vec::new();
    let mut deleted_guid_set = BTreeSet::new();
    for guid in removed_family.members {
        if guid != 0 && !still_referenced.contains(&guid) && deleted_guid_set.insert(guid) {
            deleted_guids.push(guid);
        }
    }

    let mut vacated_neighbor_ids = Vec::new();
    let mut vacated_id_set = BTreeSet::new();
    if !deleted_guids.is_empty() {
        stored.deletion_epoch = stored.deletion_epoch.saturating_add(1);
        let current_epoch = stored.deletion_epoch;

        for slot in &mut stored.neighbors {
            if let Some(neighbor) = slot.as_ref()
                && deleted_guid_set.contains(&neighbor.guid)
            {
                vacated_neighbor_ids.push(neighbor.id);
                vacated_id_set.insert(i32::from(neighbor.id));
                *slot = None;
            }
        }
        // Scrub reciprocal relationships targeting any deleted neighbor ID.
        if !vacated_id_set.is_empty() {
            for neighbor in stored.neighbors.iter_mut().flatten() {
                neighbor
                    .relationships
                    .retain(|row| !vacated_id_set.contains(&row.target));
            }
            stored.inventories.retain(|inv| {
                inv.as_ref()
                    .is_none_or(|entry| !vacated_id_set.contains(&i32::from(entry.neighbor)))
            });
        }
        for &guid in &deleted_guids {
            stored.made_characters.made.remove(&guid);
            stored.deleted_characters.insert(guid);
            stored.deleted_at_epoch.insert(guid, current_epoch);
        }
    }

    // `save_neighborhood_checked` atomically purges the removed family's photo
    // album and advances its household lifetime epoch inside the same REDB
    // write transaction.
    let (_, committed_revision) = checked_save_neighborhood(
        store,
        neighborhood_id,
        origin_instance_id,
        origin_revision,
        &stored,
    )?;

    Ok(DeletedFamilyReport {
        family_id,
        deleted_guids,
        vacated_neighbor_ids,
        deletion_epoch: stored.deletion_epoch,
        revision: committed_revision,
    })
}

/// Serializes `NBRS` (version 73 `SRBN`) in Complete Collection 1.91 layout so
/// [`Neighbors::parse`](sims_formats::neighborhood::Neighbors::parse) round-trips it cleanly.
pub(super) fn encode_nbrs(neighbors: &[Option<Neighbor>]) -> Result<Vec<u8>, CafError> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&STREAM_VERSION_COMPLETE_COLLECTION.to_le_bytes());
    out.extend_from_slice(b"SRBN");
    out.extend_from_slice(&(neighbors.len() as u32).to_le_bytes());
    for slot in neighbors {
        let Some(n) = slot else {
            out.extend_from_slice(&0i32.to_le_bytes());
            continue;
        };
        out.extend_from_slice(&1i32.to_le_bytes());
        out.extend_from_slice(&n.version.to_le_bytes());
        if n.version == 10 {
            out.extend_from_slice(&n.version_extra.unwrap_or(SAVED_REVISION).to_le_bytes());
        }
        let raw_name = encode_w1252(&n.name, "neighbor name")?;
        out.extend_from_slice(&raw_name);
        out.push(0);
        if out.len() & 1 != 0 {
            out.push(0);
        }
        out.extend_from_slice(&n.unknown_zero.to_le_bytes());
        out.extend_from_slice(&n.person_mode.to_le_bytes());
        // The shared serializer 0x423e08 writes the words for any nonzero
        // mode (`cmp [esi+0x18], 0; je` at 0x423e8e), a negative one too.
        if n.person_mode != 0 {
            let expected = if n.version == 4 { 80 } else { PERSON_WORDS };
            for i in 0..expected {
                let word = n.person_data.get(i).copied().unwrap_or(0);
                out.extend_from_slice(&word.to_le_bytes());
            }
        }
        out.extend_from_slice(&n.id.to_le_bytes());
        out.extend_from_slice(&n.guid.to_le_bytes());
        out.extend_from_slice(&n.unknown_negative.to_le_bytes());
        out.extend_from_slice(&(n.relationships.len() as u32).to_le_bytes());
        for rel in &n.relationships {
            out.extend_from_slice(&1u32.to_le_bytes());
            out.extend_from_slice(&rel.target.to_le_bytes());
            out.extend_from_slice(&(rel.values.len() as u32).to_le_bytes());
            for &val in &rel.values {
                out.extend_from_slice(&val.to_le_bytes());
            }
        }
    }
    Ok(out)
}

/// Serializes `FINV #2` (version 73 `VNIF`) holding the exported family's
/// neighbor inventories, matching `Export/Alice_7.FAM`.
pub(super) fn encode_finv(member_ids: &[u16], inventories: &[Option<Inventory>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&STREAM_VERSION_COMPLETE_COLLECTION.to_le_bytes());
    out.extend_from_slice(b"VNIF");
    out.extend_from_slice(&(member_ids.len() as u32).to_le_bytes());
    for &mid in member_ids {
        let mid_i16 = mid as i16;
        let existing = inventories
            .iter()
            .flatten()
            .find(|inv| inv.neighbor == mid_i16);
        out.extend_from_slice(&1i32.to_le_bytes());
        out.extend_from_slice(&mid_i16.to_le_bytes());
        if let Some(inv) = existing {
            out.extend_from_slice(&(inv.items.len() as u32).to_le_bytes());
            for item in &inv.items {
                out.extend_from_slice(&item.kind.to_le_bytes());
                out.extend_from_slice(&item.guid.to_le_bytes());
                out.extend_from_slice(&item.count.to_le_bytes());
            }
        } else {
            out.extend_from_slice(&0u32.to_le_bytes());
        }
    }
    out
}

/// Parses `FINV #2` (version 73 `VNIF`) holding exported family neighbor
/// inventories, matching `Export/Alice_7.FAM` and `Neighborhood::parse`.
pub(super) fn parse_finv(bytes: &[u8]) -> Result<Vec<Option<Inventory>>, CafError> {
    let mut pos = 0usize;
    let take = |pos: &mut usize, len: usize| -> Result<&[u8], CafError> {
        let end = pos
            .checked_add(len)
            .ok_or_else(|| CafError::TemplateInvalid("FINV offset overflow".into()))?;
        let slice = bytes
            .get(*pos..end)
            .ok_or_else(|| CafError::TemplateInvalid("truncated FINV #2 chunk".into()))?;
        *pos = end;
        Ok(slice)
    };
    let read_u16 = |pos: &mut usize| -> Result<u16, CafError> {
        Ok(u16::from_le_bytes(take(pos, 2)?.try_into().unwrap()))
    };
    let read_i16 = |pos: &mut usize| -> Result<i16, CafError> {
        Ok(i16::from_le_bytes(take(pos, 2)?.try_into().unwrap()))
    };
    let read_u32 = |pos: &mut usize| -> Result<u32, CafError> {
        Ok(u32::from_le_bytes(take(pos, 4)?.try_into().unwrap()))
    };
    let read_i32 = |pos: &mut usize| -> Result<i32, CafError> {
        Ok(i32::from_le_bytes(take(pos, 4)?.try_into().unwrap()))
    };

    let _mode = read_u32(&mut pos)?;
    let _version = read_u32(&mut pos)?;
    if take(&mut pos, 4)? != b"VNIF" {
        return Err(CafError::TemplateInvalid(
            "FINV #2 chunk missing VNIF tag".into(),
        ));
    }
    let count = read_u32(&mut pos)? as usize;
    if count.saturating_mul(4) > bytes.len().saturating_sub(pos) {
        return Err(CafError::TemplateInvalid(
            "FINV #2 entry count exceeds chunk length".into(),
        ));
    }
    let mut inventories = Vec::with_capacity(count);
    let mut seen_neighbors = BTreeSet::new();
    for _ in 0..count {
        match read_i32(&mut pos)? {
            0 => inventories.push(None),
            1 => {
                let neighbor = read_i16(&mut pos)?;
                let item_count = read_u32(&mut pos)? as usize;
                if item_count.saturating_mul(10) > bytes.len().saturating_sub(pos) {
                    return Err(CafError::TemplateInvalid(
                        "FINV #2 item count exceeds chunk length".into(),
                    ));
                }
                if !seen_neighbors.insert(neighbor) {
                    return Err(CafError::TemplateInvalid(format!(
                        "FINV #2 contains duplicate inventory row for neighbor {neighbor}"
                    )));
                }
                let mut items = Vec::with_capacity(item_count);
                for _ in 0..item_count {
                    let kind = read_i32(&mut pos)?;
                    let guid = read_u32(&mut pos)?;
                    let item_qty = read_u16(&mut pos)?;
                    items.push(InventoryItem {
                        kind,
                        guid,
                        count: item_qty,
                    });
                }
                inventories.push(Some(Inventory { neighbor, items }));
            }
            other => {
                return Err(CafError::TemplateInvalid(format!(
                    "FINV #2 unknown presence flag {other}"
                )));
            }
        }
    }
    if pos != bytes.len() {
        return Err(CafError::TemplateInvalid(format!(
            "FINV #2 has {} unexpected trailing bytes",
            bytes.len() - pos
        )));
    }
    Ok(inventories)
}
