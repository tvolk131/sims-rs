//! Saving and leaving a lot, and committing outfit edits.

use super::*;

/// Saves `lot` and atomically writes back neighborhood-wide `FAMI`, `NBRS`,
/// `NGBH`, `TATT`, and runtime-made characters into `store`, following
/// `Sims.exe` 1.91 `SaveCurrentHouse` (`0x428687`) → `cHouse::Save`
/// (`0x41615d`) → `cXObjectManager::Save` (`0x43fb1b`) → `cTSNeighborhood::Save`
/// (`0x4252cc`).
///
/// Rejects lots opened from a different store, neighborhood ID, or re-imported
/// neighborhood instance ([`LifecycleError::NeighborhoodMismatch`]), lots
/// replaced via [`Lot::restore`], or lots whose neighborhood revision changed
/// since they were opened ([`LifecycleError::StaleNeighborhood`]), and
/// advances the lot's tracked revision after a successful save so repeated
/// saves from the same live lot continue to succeed.
pub fn save_and_leave_lot(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    lot: &mut Lot,
) -> Result<SaveReport, LifecycleError> {
    save_and_leave_lot_inner(install_root, store, neighborhood_id, lot, None, true)
}

/// Like [`save_and_leave_lot`] (or, with `cursor`,
/// [`save_and_leave_lot_without_buy_cursor`]) for a lot whose world other
/// players share: a co-op host's. It leaves the orphaned characters that
/// 0x428687 deletes ([`orphan_characters`]) in place, since deleting them
/// changes the host's world under its guests.
pub fn save_and_leave_shared_lot(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    lot: &mut Lot,
    cursor: Option<&BuyCursor>,
) -> Result<SaveReport, LifecycleError> {
    save_and_leave_lot_inner(install_root, store, neighborhood_id, lot, cursor, false)
}

/// Whether `lot` changed an outfit row that is not in a character file
/// yet, of a person whose definition is a store file: when to call
/// [`commit_outfit_edits`]. Reads nothing from the store.
#[must_use]
pub fn has_uncommitted_outfit_edits(lot: &Lot) -> bool {
    outfit_rows::has_edits(
        &lot.world.made_outfits,
        &outfit_rows::Loaded {
            program: &lot.program,
            world: &lot.world,
            committed: &lot.committed_outfits,
        },
    )
}

/// Writes the outfit rows `lot` changed into the neighborhood's character
/// files now, without saving the lot.
///
/// The original's outfit editor writes the person's file at the edit
/// (0x409315 and 0x409492(1) → 0x587bbd → 0x46fd8b), and the write
/// reaches the file there: 0x419fb9 writes the resource and flushes it
/// (0x41317c). So the edit outlives a crash, and a lot left without
/// saving. The port otherwise writes the rows when the lot is saved; a
/// shell that calls this after a tick that edited one gets the original's
/// timing.
///
/// One transaction writes the files and advances the neighborhood's
/// revision, which the lot follows, so a later save goes on as before. It
/// also takes the rows written out of the lot's last save, where a save
/// from before rows went into the files holds older ones.
/// Refuses the lots [`save_and_leave_lot`] refuses. Returns how many files
/// it wrote; the world is not changed. For the lot a trip visits, see
/// [`commit_visit_outfit_edits`](crate::travel::commit_visit_outfit_edits).
pub fn commit_outfit_edits(
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    lot: &mut Lot,
) -> Result<usize, LifecycleError> {
    let Some(origin) = lot.neighborhood_origin.clone() else {
        return Err(LifecycleError::Lot(
            "lot was not opened from a NeighborhoodStore (or was replaced via restore)".into(),
        ));
    };
    if origin.store_id != store.store_id() || origin.neighborhood_id != neighborhood_id {
        return Err(LifecycleError::NeighborhoodMismatch {
            expected: format!("{}@store:{:032x}", origin.neighborhood_id, origin.store_id),
            actual: format!("{neighborhood_id}@store:{:032x}", store.store_id()),
        });
    }
    if !has_uncommitted_outfit_edits(lot) {
        return Ok(0);
    }
    let house = lot.load.house;
    let snapshot = store
        .load_lot_snapshot(neighborhood_id, house)?
        .ok_or_else(|| LifecycleError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    let instance_mismatch = |current: u128| LifecycleError::NeighborhoodMismatch {
        expected: format!("{neighborhood_id}#{:032x}", origin.instance_id),
        actual: format!("{neighborhood_id}#{current:032x}"),
    };
    let stale = |current: u64| LifecycleError::StaleNeighborhood {
        neighborhood: neighborhood_id.to_owned(),
        expected_revision: origin.revision,
        current_revision: current,
    };
    if snapshot.neighborhood.instance_id != origin.instance_id {
        return Err(instance_mismatch(snapshot.neighborhood.instance_id));
    }
    if snapshot.neighborhood.revision != origin.revision {
        return Err(stale(snapshot.neighborhood.revision));
    }
    let writes = outfit_rows::outfit_writes(
        &snapshot.character_files,
        &lot.world.made_outfits,
        &outfit_rows::Loaded {
            program: &lot.program,
            world: &lot.world,
            committed: &lot.committed_outfits,
        },
    );
    // A save of this lot from before the rows went into the files can hold
    // an older one, which its next load would read over the file's.
    let cleaned = snapshot
        .saved_lot
        .as_deref()
        .and_then(|bytes| writes.cleaned_lot(bytes));
    if writes.files.is_empty() && cleaned.is_none() {
        // The files already hold whatever they can hold.
        writes.rebase(&mut lot.committed_outfits);
        return Ok(0);
    }
    let lots: Vec<(u32, &[u8])> = cleaned.iter().map(|bytes| (house, &bytes[..])).collect();
    let (instance_id, revision) = match store.save_lots_neighborhood_and_characters_checked(
        neighborhood_id,
        &lots,
        Some((origin.instance_id, origin.revision)),
        &snapshot.neighborhood,
        &[],
        &writes.files,
    )? {
        Ok(version) => version,
        Err(CheckedCommitError::InstanceMismatch { current, .. }) => {
            return Err(instance_mismatch(current));
        }
        Err(CheckedCommitError::RevisionMismatch { current, .. }) => return Err(stale(current)),
    };
    writes.rebase(&mut lot.committed_outfits);
    lot.neighborhood_origin = Some(NeighborhoodOrigin {
        instance_id,
        revision,
        ..origin
    });
    Ok(writes.files.len())
}

/// Like [`save_and_leave_lot`], stripping an active unpaid Buy Mode preview
/// cursor first (`Lot::save_without_buy_cursor`).
pub fn save_and_leave_lot_without_buy_cursor(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    lot: &mut Lot,
    cursor: &BuyCursor,
) -> Result<SaveReport, LifecycleError> {
    save_and_leave_lot_inner(
        install_root,
        store,
        neighborhood_id,
        lot,
        Some(cursor),
        true,
    )
}

fn save_and_leave_lot_inner(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    lot: &mut Lot,
    cursor: Option<&BuyCursor>,
    delete_orphans: bool,
) -> Result<SaveReport, LifecycleError> {
    let Some(origin) = lot.neighborhood_origin.clone() else {
        return Err(LifecycleError::Lot(
            "lot was not opened from a NeighborhoodStore (or was replaced via restore)".into(),
        ));
    };
    if origin.store_id != store.store_id() || origin.neighborhood_id != neighborhood_id {
        return Err(LifecycleError::NeighborhoodMismatch {
            expected: format!("{}@store:{:032x}", origin.neighborhood_id, origin.store_id),
            actual: format!("{neighborhood_id}@store:{:032x}", store.store_id()),
        });
    }

    let mut stored = store
        .load_neighborhood(neighborhood_id)?
        .ok_or_else(|| LifecycleError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if stored.instance_id != origin.instance_id {
        return Err(LifecycleError::NeighborhoodMismatch {
            expected: format!("{neighborhood_id}#{:032x}", origin.instance_id),
            actual: format!("{neighborhood_id}#{:032x}", stored.instance_id),
        });
    }
    if stored.revision != origin.revision {
        return Err(LifecycleError::StaleNeighborhood {
            neighborhood: neighborhood_id.to_owned(),
            expected_revision: origin.revision,
            current_revision: stored.revision,
        });
    }

    let mut saved = match cursor {
        Some(cursor) => lot.save_without_buy_cursor(cursor),
        None => lot.save(),
    }
    .map_err(|e| LifecycleError::Lot(e.to_string()))?;

    let install = Install::detect(install_root).map_err(|e| LifecycleError::Lot(e.to_string()))?;
    let prices = LotPrices::load(&install, &lot.surfaces);
    let tuning = NeighborhoodTuning::from_program(&lot.program);

    // 1. Flush every live person into its neighborhood record (0x459d8b → 0x425a69).
    let mut saved_people = 0usize;
    for person_id in saved.world.people.clone() {
        if saved
            .world
            .objects
            .get(&person_id)
            .is_some_and(|o| o.person.is_some())
        {
            people::save_to_record(&mut saved.world, person_id)
                .map_err(|e| LifecycleError::Lot(format!("saving person {person_id}: {e}")))?;
            saved_people += 1;
        }
    }

    // 2. Recompute lot values and family flags (0x416085 inside 0x41615d).
    let interpreter = Interpreter {
        view_rotation: lot.view_rotation,
        view_centre: lot.view_centre,
        ..Interpreter::new(&lot.program, &lot.catalog, Stream::Global)
    };
    let family_flags = update_lot_values(&mut saved.world, &interpreter, &prices)?;

    let total_value = lot_total_value(
        saved.world.budget.lot_value,
        saved.world.budget.objects_value,
        saved.world.budget.architecture_value,
        tuning.arch_value_multiplier,
    );
    let house = saved.house;
    let family_id = saved.family;
    let budget = saved.world.budget.funds;
    let objects_value = saved.world.budget.objects_value;
    let architecture_value = saved.world.budget.architecture_value;

    // 3. After the house save, 0x428687 deletes each orphaned neighborhood
    // character (0x4287b9..0x428809, [`orphan_characters`]): its people on
    // the lot, its record and its character file (0x426fcd).
    // A community lot's save game may take the funds-only path that skips
    // 0x428687 (0x4f2728 → 0x4f272a → 0x4252cc), so only a residential lot's
    // save deletes them here. A shared lot's save
    // ([`save_and_leave_shared_lot`]) leaves them.
    let lot_number = saved.world.globals.get(10).copied().unwrap_or(0);
    let residential = lot_number == 0 || lot.program.zoning.get(&lot_number) == Some(&1);
    let orphans = if residential && delete_orphans {
        orphan_characters(&lot.program, &saved.world, &stored)
    } else {
        Vec::new()
    };
    let deleted_guids: BTreeSet<u32> = orphans.iter().map(|&(_, guid)| guid).collect();
    let mut removed_character_files = Vec::new();
    // The live lot after the commit, made before it so that a deletion
    // that fails leaves both the store and the lot as they were.
    let mut live_world = None;
    if !orphans.is_empty() {
        let mut live = lot.world.clone();
        for &(id, guid) in &orphans {
            delete_orphan_character(&interpreter, &mut saved.world, id, guid)?;
            delete_orphan_character(&interpreter, &mut live, id, guid)?;
        }
        live.made_outfits
            .retain(|guid, _| !deleted_guids.contains(guid));
        live_world = Some(live);
        // The save took the indicator queues and the people's outfits
        // before the deletion.
        saved.set_indicator_queues(saved.world.indicator_queues.clone());
        let objects: BTreeSet<u16> = saved.world.objects.keys().copied().collect();
        saved.retain_person_outfits(|id| objects.contains(&id));
        removed_character_files =
            orphan_character_files(&store.load_character_files(neighborhood_id)?, &orphans);
        stored.deletion_epoch = stored.deletion_epoch.saturating_add(1);
        let epoch = stored.deletion_epoch;
        for &(_, guid) in &orphans {
            stored.deleted_characters.insert(guid);
            stored.deleted_at_epoch.insert(guid, epoch);
        }
    }

    // 4. Write back neighborhood state (0x428687 → 0x4252cc) and commit atomically
    // with an in-transaction revision check.
    // The lot's load deleted a family none of whose members had a record,
    // then made records for those whose definitions are registered. So this
    // asks before the write-back, and again after it for the rest.
    stored.remove_families_without_records();
    stored.write_back_world(
        &saved.world,
        house,
        family_id,
        total_value,
        Some(family_flags),
        tuning.friendship_threshold,
    );
    stored.remove_families_without_records();
    saved.deletion_epoch = stored.deletion_epoch;
    saved.family_flags = Some(saved.world.family_flags.clone());
    // 5. The outfit rows the lot wrote go into the people's character
    // files (0x587bbd), in the same transaction; the revision check covers
    // the files, which change only with the neighborhood.
    let mut outfits = outfit_rows::outfit_writes(
        &store.load_character_files(neighborhood_id)?,
        saved.made_outfits(),
        &outfit_rows::Loaded {
            program: &lot.program,
            world: &saved.world,
            committed: &lot.committed_outfits,
        },
    );
    outfits.strip(&mut saved);
    outfits
        .files
        .retain(|(name, _)| !removed_character_files.contains(name));
    if !deleted_guids.is_empty() {
        saved.retain_made_outfits(|guid, _| !deleted_guids.contains(&guid));
        outfits
            .persisted
            .retain(|guid, _| !deleted_guids.contains(guid));
    }
    let lot_bytes = saved.encode();
    let (committed_instance, committed_revision) = match store
        .save_lot_neighborhood_and_characters_checked(
            neighborhood_id,
            house,
            Some((origin.instance_id, origin.revision)),
            &lot_bytes,
            &stored,
            &removed_character_files,
            &outfits.files,
        )? {
        Ok(version) => version,
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            return Err(LifecycleError::NeighborhoodMismatch {
                expected: format!("{neighborhood_id}#{expected:032x}"),
                actual: format!("{neighborhood_id}#{current:032x}"),
            });
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            return Err(LifecycleError::StaleNeighborhood {
                neighborhood: neighborhood_id.to_owned(),
                expected_revision: expected,
                current_revision: current,
            });
        }
    };
    // The live lot loses the orphans too (0x44123f, 0x4259a2).
    if let Some(live) = live_world {
        lot.world = live;
    }
    lot.world.family_flags = saved.world.family_flags;
    // The lot stays live: what the files now hold is what it loaded.
    outfits.rebase(&mut lot.committed_outfits);
    lot.committed_outfits
        .retain(|guid, _| !deleted_guids.contains(guid));
    lot.neighborhood_origin = Some(NeighborhoodOrigin {
        store_id: store.store_id(),
        neighborhood_id: neighborhood_id.to_owned(),
        instance_id: committed_instance,
        revision: committed_revision,
    });

    Ok(SaveReport {
        neighborhood: neighborhood_id.to_owned(),
        house,
        family: family_id,
        saved_people,
        budget,
        lot_total_value: total_value,
        objects_value,
        architecture_value,
        revision: committed_revision,
    })
}
