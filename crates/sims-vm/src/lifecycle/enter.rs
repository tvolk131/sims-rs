//! Entering a lot: from a snapshot or a saved lot.

use super::*;

/// Enters `house` in `neighborhood_id` from REDB without reading or modifying
/// any `UserData` directory on disk.
///
/// If a saved lot exists in REDB for `(neighborhood_id, house)`, restores its
/// lot-local state and reconciles it with the latest neighborhood-wide `FAMI`,
/// `NBRS`, `NGBH`, `TATT`, and runtime-made characters. Otherwise boots the
/// house cleanly from its imported base `HouseXX.iff` bytes.
pub fn enter_lot(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<Lot, LifecycleError> {
    enter_lot_with(
        install_root,
        store,
        neighborhood_id,
        house,
        answers,
        frames,
        CrtRng::from_state(1),
        None,
    )
}

/// Like [`enter_lot`], allowing the caller to specify the starting [`CrtRng`]
/// and initial `view_centre`.
#[allow(clippy::too_many_arguments)]
pub fn enter_lot_with(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
    answers: &[u8],
    frames: Frames,
    crt: CrtRng,
    view_centre: Option<[i8; 2]>,
) -> Result<Lot, LifecycleError> {
    let snapshot = store
        .load_lot_snapshot(neighborhood_id, house)?
        .ok_or_else(|| LifecycleError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if snapshot.saved_lot.is_none() && snapshot.base_house.is_none() {
        return Err(LifecycleError::HouseNotFound {
            neighborhood: neighborhood_id.to_owned(),
            house,
        });
    }
    let runtime = StoreRuntime::from_snapshot(
        install_root,
        snapshot.neighborhood,
        &snapshot.character_files,
    )?;
    boot_from_snapshot_runtime(
        runtime,
        store.store_id(),
        neighborhood_id,
        house,
        snapshot.saved_lot,
        snapshot.base_house,
        answers,
        frames,
        crt,
        view_centre,
    )
}

/// Like [`enter_lot_with`], loading an unsaved house in a running game with
/// its [`crate::boot::Handoff`] (`HeldGame`, `indicators_made`) and
/// `frame_tree_bits` through the store-backed runtime (`snapshot.base_house`,
/// `snapshot.character_files`, `made_characters`, and deletion metadata),
/// while binding the resulting [`Lot`] to `store` so it can save back or
/// depart on a trip without losing store-backed character state.
#[allow(clippy::too_many_arguments)]
pub fn enter_lot_in_game(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
    answers: &[u8],
    frames: Frames,
    crt: CrtRng,
    frame_tree_bits: &BTreeSet<(u16, usize)>,
    handoff: &crate::boot::Handoff,
) -> Result<Lot, LifecycleError> {
    let snapshot = store
        .load_lot_snapshot(neighborhood_id, house)?
        .ok_or_else(|| LifecycleError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if snapshot.saved_lot.is_some() {
        return Err(LifecycleError::Lot(format!(
            "{neighborhood_id} house {house} already has a saved lot; enter_lot_in_game only \
             loads an unsaved base house"
        )));
    }
    let Some(base_house) = snapshot.base_house else {
        return Err(LifecycleError::HouseNotFound {
            neighborhood: neighborhood_id.to_owned(),
            house,
        });
    };
    let runtime = StoreRuntime::from_snapshot(
        install_root,
        snapshot.neighborhood,
        &snapshot.character_files,
    )?;
    boot_from_base_house(
        runtime,
        store.store_id(),
        neighborhood_id,
        house,
        base_house,
        answers,
        frames,
        crt,
        None,
        true,
        frame_tree_bits,
        Some(handoff),
    )
}

/// Like [`enter_lot`], reusing immutable install-wide assets from `cache` so
/// warm lot transitions avoid re-reading and re-linking the base install.
pub fn enter_lot_with_cache(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
    answers: &[u8],
    frames: Frames,
) -> Result<Lot, LifecycleError> {
    enter_lot_with_cache_and_options(
        cache,
        store,
        neighborhood_id,
        house,
        answers,
        frames,
        CrtRng::from_state(1),
        None,
    )
}

/// Like [`enter_lot_with`], reusing immutable install-wide assets from `cache`.
#[allow(clippy::too_many_arguments)]
pub fn enter_lot_with_cache_and_options(
    cache: &VmInstallCache,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
    answers: &[u8],
    frames: Frames,
    crt: CrtRng,
    view_centre: Option<[i8; 2]>,
) -> Result<Lot, LifecycleError> {
    let snapshot = store
        .load_lot_snapshot(neighborhood_id, house)?
        .ok_or_else(|| LifecycleError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if snapshot.saved_lot.is_none() && snapshot.base_house.is_none() {
        return Err(LifecycleError::HouseNotFound {
            neighborhood: neighborhood_id.to_owned(),
            house,
        });
    }
    let runtime = StoreRuntime::from_snapshot_with_cache(
        cache,
        snapshot.neighborhood,
        &snapshot.character_files,
    )?;
    boot_from_snapshot_runtime(
        runtime,
        store.store_id(),
        neighborhood_id,
        house,
        snapshot.saved_lot,
        snapshot.base_house,
        answers,
        frames,
        crt,
        view_centre,
    )
}

#[allow(clippy::too_many_arguments)]
fn boot_from_snapshot_runtime(
    runtime: StoreRuntime,
    store_id: u128,
    neighborhood_id: &str,
    house: u32,
    saved_lot: Option<Vec<u8>>,
    base_house: Option<Vec<u8>>,
    answers: &[u8],
    frames: Frames,
    crt: CrtRng,
    view_centre: Option<[i8; 2]>,
) -> Result<Lot, LifecycleError> {
    if let Some(saved_bytes) = saved_lot {
        boot_from_saved_lot(
            runtime,
            store_id,
            neighborhood_id,
            house,
            &saved_bytes,
            answers,
            frames,
            view_centre,
            true,
        )
    } else {
        boot_from_base_house(
            runtime,
            store_id,
            neighborhood_id,
            house,
            base_house.expect("checked above"),
            answers,
            frames,
            crt,
            view_centre,
            true,
            &BTreeSet::new(),
            None,
        )
    }
}

/// Re-enters a previously saved lot from REDB, reconciling all neighborhood-wide
/// state (`NBRS`, `FAMI`, `NGBH`, `TATT`, `made_characters`) with the latest
/// [`StoredNeighborhood`].
#[allow(clippy::too_many_arguments)]
pub(super) fn boot_from_saved_lot(
    runtime: StoreRuntime,
    store_id: u128,
    neighborhood_id: &str,
    house: u32,
    saved_bytes: &[u8],
    answers: &[u8],
    frames: Frames,
    view_centre: Option<[i8; 2]>,
    interactive: bool,
) -> Result<Lot, LifecycleError> {
    let saved = Saved::decode(saved_bytes)
        .map_err(|e| LifecycleError::Lot(format!("decoding saved lot {house}: {e}")))?;
    if saved.house != house {
        return Err(LifecycleError::Lot(format!(
            "saved lot is for house {}, requested house {house}",
            saved.house
        )));
    }
    let StoreRuntime {
        install,
        index,
        catalog,
        program,
        surfaces,
        tuning,
        default_character_name,
        mut stored,
        ..
    } = runtime;
    let origin_instance_id = stored.instance_id;
    let origin_revision = stored.revision;
    // 0x428071: a family with no members is deleted before the house's
    // family is looked up (0x425d95).
    stored.remove_empty_families();

    let needs_legacy_offsets = saved.needs_legacy_animator_offsets();
    let mut world = saved.world;
    // Entering the lot reads its file, and the read's clear erases the
    // registry's table (`Interpreter::clear`): what the save's table held
    // past its highest object does not survive it.
    world.empty_table();
    let reg = neighborhood_registry(
        &index,
        &catalog,
        &stored.made_characters,
        &stored.deleted_characters,
    );
    let content_nh = stored.to_content_neighborhood();
    world
        .read_neighbors(&content_nh, &reg)
        .map_err(|e| LifecycleError::Lot(e.to_string()))?;
    // A family whose members all lost their records goes the same way.
    for id in world.delete_empty_families() {
        stored
            .families
            .retain(|&stored_id, _| i32::from(stored_id) != id);
    }
    world.type_attributes = program
        .type_attributes(&catalog)
        .map_err(|e| LifecycleError::Lot(e.to_string()))?
        .into();
    if let Some(saved_tatt) = &stored.type_attributes {
        world.read_type_attributes(saved_tatt);
    }
    // `made_characters` is neighborhood-wide state: replace from the latest
    // `StoredNeighborhood` so characters deleted via Bulldoze never reappear
    // from an older saved lot.
    world.characters = stored.made_characters.clone();

    let (family_id, family_budget, family_flags, family_members, family_magic) =
        match stored.family_in(house) {
            Some((id, record)) => (
                id,
                record.budget,
                record.flags,
                record.members.clone(),
                record
                    .magic_history()
                    .map_err(|e| LifecycleError::Lot(e.to_string()))?,
            ),
            None => (0u16, 0, 0, Vec::new(), None),
        };
    let effective_view_centre = view_centre.or(saved.view_centre);
    let house_id = i16::try_from(house).map_err(|e| LifecycleError::Lot(e.to_string()))?;
    let new_move_in = family_id != 0 && family_flags & FAMILY_FLAG_NEW_MOVE_IN != 0;
    let sim = {
        let interpreter = Interpreter {
            view_rotation: saved.view_rotation,
            view_centre: effective_view_centre,
            ..Interpreter::new(&program, &catalog, Stream::Global)
        };
        if needs_legacy_offsets {
            interpreter.backfill_legacy_animator_offsets(&mut world);
        }
        // When a household moves into a previously saved (evicted or bulldozed)
        // lot, run the native `cHouse::Load` controller-reconciliation and
        // load-visit steps (`0x440328` -> `0x42830d` -> `0x43fc94` -> `0x42848d`)
        // so global controllers removed by `evict`/`bulldoze` (including
        // `VisitGenerator`, whose `"reset lot"` tree spawns the arriving
        // household) are recreated before household selection and `"reset lot"`.
        if new_move_in {
            let _ = interpreter
                .reconcile_controllers(&mut world)
                .map_err(|e| LifecycleError::Lot(format!("reconciling controllers: {e}")))?;
            let _ = world.discard_removals();
        }

        let residents_before = world.residents();
        // The house load clears the edit budget before it selects the family
        // (0x4f1b23). This also gives a vacant zoned lot zero simulator funds
        // (0x42833b) before the vacant branch reenables the edit budget.
        if ((family_id != 0 && stored.is_residential(house))
            || (interactive
                && family_id == 0
                && crate::boot::lot_zoning(&program, house_id).unwrap_or(0) != 0))
            && let Some(edit_budget) = world.globals.get_mut(BUDGET_MODE)
        {
            *edit_budget = 0;
        }
        world
            .select_family(
                i16::try_from(family_id).map_err(|e| LifecycleError::Lot(e.to_string()))?,
                house_id,
                family_budget,
                family_magic,
            )
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;

        // Purge any live person whose neighborhood record was deleted while
        // this lot was saved (for example a visitor whose home lot was
        // bulldozed via `0x426fcd`, even if a replacement character later
        // reused the same GUID at a newer `deletion_epoch`) before re-attaching
        // remaining persons.
        let lot_epoch = saved.deletion_epoch;
        let orphaned_people: Vec<u16> = world
            .people
            .iter()
            .copied()
            .filter(|&person_id| {
                world.objects.get(&person_id).is_some_and(|o| {
                    o.person.is_some()
                        && (stored.deleted_characters.contains(&o.guid)
                            || world.neighbors.first_of(o.guid).is_none()
                            || stored
                                .deleted_at_epoch
                                .get(&o.guid)
                                .is_some_and(|&del_epoch| lot_epoch < del_epoch))
                })
            })
            .collect();
        // Their outfit rows, and those of any character deleted since the
        // lot was saved, go too.
        let purged: BTreeSet<u32> = orphaned_people
            .iter()
            .filter_map(|id| world.objects.get(id).map(|o| o.guid))
            .collect();
        outfit_rows::drop_deleted_rows(
            &mut world.made_outfits,
            &purged,
            &stored.deleted_characters,
            &stored.deleted_at_epoch,
            lot_epoch,
        );
        let mut people_to_reset = BTreeSet::new();
        let mut objects_to_reset = BTreeSet::new();
        for person_id in orphaned_people {
            let (p_reset, o_reset) = purge_orphaned_person(&interpreter, &mut world, person_id)?;
            people_to_reset.extend(p_reset);
            objects_to_reset.extend(o_reset);
        }

        // Re-attach every live person's persistent fields from the latest NBRS
        // records (0x4258a3) so cross-lot edits propagate cleanly.
        for person_id in world.people.clone() {
            if world
                .objects
                .get(&person_id)
                .is_some_and(|o| o.person.is_some())
            {
                interpreter
                    .attach_neighbor(&mut world, person_id)
                    .map_err(|e| {
                        LifecycleError::Lot(format!("attaching person {person_id}: {e}"))
                    })?;
            }
        }

        // Reset any surviving person or object whose active action or BHAV
        // stack referenced a purged visitor or deleted character definition so
        // its next tick resumes cleanly on its own Main tree.
        for person_id in people_to_reset {
            if world
                .objects
                .get(&person_id)
                .is_some_and(|o| o.person.is_some())
            {
                interpreter
                    .reset_person_after_purge(&mut world, person_id)
                    .map_err(|e| {
                        LifecycleError::Lot(format!(
                            "resetting person {person_id} after orphaned visitor purge: {e}"
                        ))
                    })?;
            }
        }
        for object_id in objects_to_reset {
            if world.objects.contains_key(&object_id) {
                interpreter
                    .reset(&mut world, object_id, false)
                    .map_err(|e| {
                        LifecycleError::Lot(format!(
                            "resetting object {object_id} after orphaned visitor purge: {e}"
                        ))
                    })?;
            }
        }
        if new_move_in {
            let visited = interpreter.visit_objects(&mut world, &program.people);
            if let Some(fault) = visited.stopped {
                return Err(LifecycleError::Lot(format!(
                    "house {house} load did not finish: {fault}"
                )));
            }
            let _ = interpreter
                .ensure_indicators(&mut world)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
            finish_selection_for_lifecycle(
                &interpreter,
                &mut world,
                house,
                family_id,
                family_flags,
                &family_members,
                &residents_before,
                tuning,
            )?;
            let _ = interpreter
                .announce_house(&mut world)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
            let sim = interpreter
                .select_resident(&mut world, family_budget, &family_members)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
            interpreter
                .go_live(&mut world)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
            let _ = interpreter
                .before_frame(&mut world)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
            sim
        } else {
            finish_selection_for_lifecycle(
                &interpreter,
                &mut world,
                house,
                family_id,
                family_flags,
                &family_members,
                &residents_before,
                tuning,
            )?;
            let _ = interpreter
                .ensure_indicators(&mut world)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
            let edit = interactive && apply_vacant_zoned_load(&interpreter, &mut world)?;
            let sim = if edit {
                let _ = interpreter
                    .announce_house(&mut world)
                    .map_err(|e| LifecycleError::Lot(e.to_string()))?;
                interpreter
                    .set_mode(&mut world, crate::PanelMode::Buy)
                    .map_err(|e| LifecycleError::Lot(e.to_string()))?;
                None
            } else if family_id != 0 && selected(&world).is_none() {
                interpreter
                    .select_resident(&mut world, family_budget, &family_members)
                    .map_err(|e| LifecycleError::Lot(e.to_string()))?
            } else {
                selected(&world)
            };
            let go_live = family_id != 0 && world.globals[19] != 0;
            if go_live {
                interpreter
                    .go_live(&mut world)
                    .map_err(|e| LifecycleError::Lot(e.to_string()))?;
            }
            if edit || go_live {
                let _ = interpreter
                    .before_frame(&mut world)
                    .map_err(|e| LifecycleError::Lot(e.to_string()))?;
            }
            sim
        }
    };

    let mut load = LoadReport {
        family: family_id,
        house,
        finished: Some(Finished {
            indicators_made: false,
            sim,
            counted: 0,
        }),
        ..LoadReport::default()
    };
    load.libraries = program.libraries.len();

    let stage_choices_after =
        !answers.is_empty() && (saved.answered || saved.replay_view.is_some());
    let player = if answers.is_empty() || saved.answered || saved.replay_view.is_some() {
        saved.answers
    } else {
        Answers::choices(answers)
    };
    let play = Play { fresh: saved.fresh };
    let fast = crate::program::ProgramFast::build(&program, &catalog);
    let deferred_joiners = if family_id == 0 {
        None
    } else {
        saved.deferred_joiners
    };
    let deferred_offline_sync = if family_id == 0 {
        None
    } else {
        saved.deferred_offline_sync
    };
    let mut lot = Lot {
        program,
        removed: Vec::new(),
        auto_save_requested: false,
        fast,
        catalog: std::sync::Arc::new(catalog),
        architecture_prices: LotPrices::load(&install, &surfaces),
        surfaces,
        world,
        tuning: None,
        player,
        frames,
        ticks: saved.ticks,
        start: saved.start,
        load,
        halted: false,
        play,
        asks: false,
        asking: None,
        asking_special_panel: None,
        special_panels: saved.special_panels,
        special_panel_responses: saved.special_panel_responses,
        answered: saved.answered,
        answered_emergency: false,
        view_rotation: saved.view_rotation,
        floor_rotation: saved.floor_rotation,
        view_centre: effective_view_centre,
        replay_view: saved.replay_view,
        last_dialog_text: saved.last_dialog_text,
        character_names: saved.character_names,
        default_character_name,
        lot_name: saved.lot_name,
        lot_description: saved.lot_description,
        loaded: saved.loaded,
        buy_undo: Vec::new(),
        buy_redo: Vec::new(),
        buy_orphans: Vec::new(),
        active_buy_cursor: None,
        declined_trip: None,
        build_undo: Vec::new(),
        build_redo: Vec::new(),
        undo_order: Vec::new(),
        redo_order: Vec::new(),
        active_wall_cursor: None,
        host_clock: None,
        neighborhood_origin: Some(NeighborhoodOrigin {
            store_id,
            neighborhood_id: neighborhood_id.to_owned(),
            instance_id: origin_instance_id,
            revision: origin_revision,
        }),
        committed_outfits: std::collections::BTreeMap::new(),
        coop: None,
        deferred_offline_sync,
        move_objects: false,
        live_pip: true,
        nonzero_low_pointer_checks: BTreeSet::new(),
        deferred_joiners,
    };
    if (lot.answered || lot.replay_view.is_some()) && lot.world.fires.is_empty() {
        lot.probe_answered_emergency(true);
    }
    if stage_choices_after {
        // Preserve any already-committed dialog answer(s) for an in-flight
        // dialog tick (including multi-dialog ticks paused on a second dialog
        // where `answered` was cleared while `replay_view` stays set), and
        // stage caller-supplied future answers in choice-only mode behind them.
        lot.player.extend_choices_after(answers);
    }
    Ok(lot)
}
