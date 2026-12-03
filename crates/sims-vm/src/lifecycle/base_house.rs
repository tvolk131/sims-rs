//! Booting a base house, and its orphaned characters.

use super::*;

/// Boots a lot from its imported base `HouseXX.iff` bytes in REDB, supporting
/// occupied, newly moved-in (`FAMILY_FLAG_NEW_MOVE_IN`), and unoccupied lots.
#[allow(clippy::too_many_arguments)]
pub(super) fn boot_from_base_house(
    runtime: StoreRuntime,
    store_id: u128,
    neighborhood_id: &str,
    house: u32,
    bytes: Vec<u8>,
    answers: &[u8],
    frames: Frames,
    crt: CrtRng,
    view_centre: Option<[i8; 2]>,
    interactive: bool,
    frame_tree_bits: &BTreeSet<(u16, usize)>,
    handoff: Option<&crate::boot::Handoff>,
) -> Result<Lot, LifecycleError> {
    let StoreRuntime {
        install,
        index,
        catalog,
        mut program,
        unresolved_people,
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

    let virtual_path = PathBuf::from(format!("{neighborhood_id}/Houses/House{house:02}.iff"));
    // Include any GUID ever deleted via Bulldoze (`deleted_characters` union
    // `deleted_at_epoch` keys) so even if a replacement runtime-made character
    // later reused a deleted loose character's GUID, `ObjM` parsing succeeds
    // and `strip_deleted_base_instances` strips the stale base-house instance.
    let stripped_guids: BTreeSet<u32> = stored
        .deleted_characters
        .iter()
        .copied()
        .chain(stored.deleted_at_epoch.keys().copied())
        .collect();
    let mut file = House::parse_bytes_with_deleted(bytes, &virtual_path, &catalog, &stripped_guids)
        .map_err(|e| LifecycleError::Lot(e.to_string()))?;
    let view_rotation = opening_rotation(&file);
    let context = handoff.and_then(|h| h.game.as_ref()).map_or(
        Context::COMPLETE_COLLECTION,
        crate::travel::HeldGame::context,
    );
    if context.expansions != program.expansions {
        program.zoning = stored
            .to_content_neighborhood()
            .zoning(context.expansions)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        program.expansions = context.expansions;
    }
    let mut world = World::empty();
    world.crt_rng = crt;
    let mut load = LoadReport::default();

    {
        let interpreter = Interpreter {
            view_rotation,
            view_centre,
            active_family: handoff.map(|_| &[][..]),
            ..Interpreter::new(&program, &catalog, Stream::Global)
        };
        world
            .skeleton_files
            .extend(crate::objects::read_before_the_first_load(&program.people));
        if let Some(game) = handoff.and_then(|h| h.game.as_ref()) {
            game.carry_into(&mut world);
        }
        if let Some(skeletons) = handoff.map(|h| h.skeletons_read.as_slice()) {
            crate::boot::apply_handoff_skeletons(&program, &mut world, skeletons)
                .map_err(LifecycleError::Lot)?;
        }
        let content_nh = stored.to_content_neighborhood();
        let reg = neighborhood_registry(
            &index,
            &catalog,
            &stored.made_characters,
            &stored.deleted_characters,
        );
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
        if let Some(game) = handoff.and_then(|h| h.game.as_ref()) {
            game.give_type_attributes(&mut world.type_attributes)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        } else if let Some(saved_tatt) = &stored.type_attributes {
            world.read_type_attributes(saved_tatt);
        }
        world.characters = stored.made_characters.clone();
        let before_indicators = world.crt_rng;
        interpreter
            .create_indicators(&mut world)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        if handoff.is_some_and(|h| h.indicators_made) {
            world.crt_rng = before_indicators;
        }
        crate::boot::read_simulator(&mut world, &file.simulator, &program, None);
        world.read_house_model(
            file.model
                .as_ref()
                .ok_or_else(|| LifecycleError::Lot("house has no HOUS 1 chunk".into()))?,
        );
        world
            .apply_context(context)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        // Match `boot.rs:1721..1766`: Vacation lots (40..=48) run `Find Location For`
        // inside controller init during resize, which reads the bare-lot room map and
        // architecture arrays (`0, 1/101, 2/102, 3/103, 8/108`) that 1.91 holds from startup.
        let requested = match world.globals.get(23).copied().unwrap_or(0) {
            0 => sims_sim::FULL_SIZE,
            size => size,
        };
        if requested >= 4 && requested < world.size {
            let full = usize::from(sims_sim::FULL_SIZE as u16);
            let bare = |stride, fill| sims_formats::lot::Array {
                width: full,
                height: full,
                stride,
                encoding: 0,
                data: vec![fill; full * full * stride],
            };
            for (id, stride, fill) in [
                (0u16, 4usize, 0u8),
                (1, 2, 0),
                (2, 14, 0),
                (3, 2, 0),
                (4, 1, 0),
                (6, 1, 0),
                (7, 1, 0),
                (8, 1, 0),
                (9, 1, 0xff),
                (10, 1, 0xff),
                (101, 2, 0),
                (102, 14, 0),
                (103, 2, 0),
                (108, 1, 0),
            ] {
                world.arrays.insert(id, bare(stride, fill));
            }
            world.size = requested;
            world
                .rebuild_rooms()
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
            if let Some(slot) = world.globals.get_mut(27) {
                *slot = 0;
            }
            load.created = interpreter
                .reconcile_controllers(&mut world)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?
                .created
                .len();
        } else {
            load.created = interpreter
                .resize(&mut world)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?
                .created
                .len();
        }
        world
            .clear_family()
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        load.queued = world.removals.len();
        load.removed = interpreter
            .clear(&mut world)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?
            .len();
        world.arrays.clear();
        let version = file
            .version()
            .ok_or_else(|| LifecycleError::Lot("house has no HOUS 1 version".into()))?;
        world
            .read_arrays(&file.arrays, version)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        load.renumbered = world
            .renumber_surfaces(
                file.floor_map.as_deref(),
                file.wall_map.as_deref(),
                &surfaces,
            )
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;

        let types = &file.types.entries;
        for entry in types {
            let Some(object) = catalog.object(entry.guid) else {
                // If a character file was permanently deleted when another lot
                // was bulldozed (`0x426fcd`), even if a runtime-made character
                // later reused that GUID, `read_types` skips the missing
                // catalog entry and `strip_deleted_base_instances` removes any
                // stale saved instance before object read.
                if stripped_guids.contains(&entry.guid) {
                    continue;
                }
                return Err(LifecycleError::Lot(format!(
                    "type {} has no definition",
                    entry.id
                )));
            };
            if interpreter.type_changed(entry) == Some(true) {
                let current = [Callback::Init, Callback::Main]
                    .map(|c| program.signature(object.resource, program.callback(object, c)));
                load.mismatches.push(format!(
                    "  type {} {:?} (0x{:08X}): saved {:08x}/{:08x}, linked {:08x}/{:08x}",
                    entry.id,
                    entry.name,
                    entry.guid,
                    entry.init_signature,
                    entry.main_signature,
                    current[0],
                    current[1]
                ));
            }
        }
        load.types = types.len();
        load.changed = interpreter
            .read_types(&mut world, &file.types)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?
            .len();
        load.cleared_again = interpreter
            .clear(&mut world)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?
            .len();
        let (stripped_people_to_reset, stripped_objects_to_reset) = strip_deleted_base_instances(
            &mut world,
            &mut file.objects,
            &stored.deleted_characters,
            &stored.deleted_at_epoch,
        );
        for instance in file.objects.instances.values() {
            if let Some(reason) = unresolved_people.get(&instance.guid) {
                return Err(LifecycleError::Lot(
                    sims_content::Error::Unsupported(reason.clone()).to_string(),
                ));
            }
        }
        let read = interpreter
            .read_objects_with_frame_tree_bits(
                &mut world,
                &file.objects,
                &program.people,
                frame_tree_bits,
            )
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        load.read = read.objects.len();
        load.draws = read.draws;
        let reconciled = interpreter
            .reconcile_controllers(&mut world)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        load.reconciled_created = reconciled.created.len();
        load.reconciled_removed = reconciled.removed.len();
        load.repaired = world
            .repair_grid()
            .map_err(|e| LifecycleError::Lot(e.to_string()))?
            .len();
        world.finish_object_read();
        load.queued_again = world.removals.len();
        world
            .rebuild_rooms()
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        let roomed = interpreter
            .assign_rooms(&mut world)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        load.moved = roomed.moved.len();
        load.asked = roomed.asked.len();
        interpreter
            .update_rooms(&mut world, 0)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        world.mark_all_rooms();
        interpreter
            .update_pending_rooms(&mut world)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        load.dropped = world.discard_removals().len();

        let (family_id, family_budget, family_flags, family_members, family_magic) = if interactive
        {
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
            }
        } else {
            (0u16, 0, 0, Vec::new(), None)
        };
        load.family = family_id;
        load.house = house;
        let residents = world.residents();
        // Base residential houses (notably Magic Town lots 90..=92) can store
        // `global[32] == 1` from when they were authored vacant; clear it
        // before `select_family` when an occupying household enters Live mode.
        if interactive
            && family_id != 0
            && stored.is_residential(house)
            && let Some(edit_budget) = world.globals.get_mut(BUDGET_MODE)
        {
            *edit_budget = 0;
        }
        world
            .select_family(
                i16::try_from(family_id).map_err(|e| LifecycleError::Lot(e.to_string()))?,
                i16::try_from(house).map_err(|e| LifecycleError::Lot(e.to_string()))?,
                family_budget,
                family_magic,
            )
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;

        load.to_visit = world.order.len();
        if interactive {
            let visited = interpreter.visit_objects(&mut world, &program.people);
            load.visited = visited.objects.len();
            load.reset = visited.reset.len();
            load.stopped = visited.stopped.map(|fault| fault.to_string());
            if let Some(reason) = &load.stopped {
                return Err(LifecycleError::Lot(format!(
                    "house {house} load did not finish: {reason}"
                )));
            }
        } else {
            // During `evict`/`bulldoze`, visit every
            // object so people attach their neighbor records and positions are
            // restored; if a stock furniture object's Load callback hits a
            // BHAV that is not ported, still restore its position and
            // continue so the household can be evicted cleanly. (An empty
            // Load tree, such as House 56 object 302's `0x100e`, is refused
            // by PushTree (0x474921) and does not stop the visit.)
            let mut current = world.order.first().copied();
            while let Some(id) = current {
                let is_person = world.objects.get(&id).is_some_and(|o| o.person.is_some());
                let changed = world
                    .objects
                    .get(&id)
                    .is_some_and(|o| world.changed_types.contains(&o.guid));
                let mut next = world.clone();
                match interpreter.visit(&mut next, id, &program.people) {
                    Ok(()) => {
                        world = next;
                        load.visited += 1;
                        if changed {
                            load.reset += 1;
                        }
                    }
                    Err(fault) if is_person => {
                        return Err(LifecycleError::Lot(format!(
                            "house {house} load did not finish: {fault}"
                        )));
                    }
                    Err(_) => {
                        if let Some(mut pos) = world.objects.get(&id).map(|o| o.position) {
                            if pos[2] == 0 {
                                pos[2] = 1;
                            }
                            let _ = interpreter.move_tree(&mut world, id, pos);
                        }
                    }
                }
                current = world
                    .order
                    .iter()
                    .position(|&other| other == id)
                    .and_then(|place| world.order.get(place + 1).copied());
            }
        }
        for person_id in stripped_people_to_reset {
            if world
                .objects
                .get(&person_id)
                .is_some_and(|o| o.person.is_some())
            {
                interpreter
                    .reset_person_after_purge(&mut world, person_id)
                    .map_err(|e| {
                        LifecycleError::Lot(format!(
                            "resetting person {person_id} after stripped base character: {e}"
                        ))
                    })?;
            }
        }
        for object_id in stripped_objects_to_reset {
            if world.objects.contains_key(&object_id) {
                interpreter
                    .reset(&mut world, object_id, false)
                    .map_err(|e| {
                        LifecycleError::Lot(format!(
                            "resetting object {object_id} after stripped base character: {e}"
                        ))
                    })?;
            }
        }

        let made = interpreter
            .ensure_indicators(&mut world)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?
            .is_some();
        finish_selection_for_lifecycle(
            &interpreter,
            &mut world,
            house,
            family_id,
            family_flags,
            &family_members,
            &residents,
            tuning,
        )?;
        let edit = interactive && apply_vacant_zoned_load(&interpreter, &mut world)?;
        let made_again = interpreter
            .announce_house(&mut world)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?
            .is_some();
        let sim = if interactive && family_id != 0 {
            interpreter
                .select_resident(&mut world, family_budget, &family_members)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?
        } else {
            None
        };
        if edit {
            interpreter
                .set_mode(&mut world, crate::PanelMode::Buy)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        } else if interactive {
            interpreter
                .go_live(&mut world)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        }
        let counted = interpreter
            .before_frame(&mut world)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?
            .len();
        load.finished = Some(Finished {
            indicators_made: made || made_again,
            sim,
            counted,
        });
    }

    let saved_instances = &file.objects.instances;
    load.saved_objects = saved_instances.len();
    load.saved_people = saved_instances
        .values()
        .filter(|o| o.person.is_some())
        .count();
    load.saved_ticks = file.simulator.ticks;
    load.libraries = program.libraries.len();
    let start = world.ticks;
    let loaded = world.hash();
    let fast = crate::program::ProgramFast::build(&program, &catalog);
    Ok(Lot {
        program,
        removed: Vec::new(),
        auto_save_requested: false,
        fast,
        catalog: std::sync::Arc::new(catalog),
        architecture_prices: LotPrices::load(&install, &surfaces),
        surfaces,
        world,
        tuning: None,
        player: Answers::choices(answers),
        frames,
        ticks: 0,
        start,
        load,
        halted: false,
        play: Play::default(),
        asks: false,
        answered: false,
        answered_emergency: false,
        asking: None,
        asking_special_panel: None,
        special_panels: crate::SpecialPanels::default(),
        special_panel_responses: std::collections::VecDeque::new(),
        view_rotation,
        floor_rotation: view_rotation,
        view_centre,
        replay_view: None,
        last_dialog_text: String::new(),
        character_names: std::collections::BTreeMap::new(),
        default_character_name,
        lot_name: String::new(),
        lot_description: String::new(),
        loaded,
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
        deferred_offline_sync: None,
        move_objects: false,
        live_pip: true,
        nonzero_low_pointer_checks: BTreeSet::new(),
        deferred_joiners: None,
    })
}

/// The neighborhood characters a lot save deletes (0x428687,
/// 0x4287b9..0x428809), as `(record ID, GUID)` in slot order: each record
/// whose type is a character (registered with kind 1: bits 2 and 3 of the
/// type's +0xb4 are 1 and 0, 0x4287cf..0x4287de; [`Program::characters`],
/// less those made in play) and whose words 61 (the
/// family, +0xee) and 67 (the home, +0xfa) are both 0.
///
/// The deletion (0x426fcd) refuses a character a family lists
/// (0x42703d..0x427047), and 0x428687 then starts its walk again from the
/// first record (0x428809), so the original would find the same record
/// for ever. Such a record is left alone here.
pub(super) fn orphan_characters(
    program: &Program,
    world: &World,
    stored: &StoredNeighborhood,
) -> Vec<(i16, u32)> {
    let spared: BTreeSet<u32> = stored
        .families
        .values()
        .flat_map(|family| family.members.iter().copied())
        .chain(stored.made_characters.made.keys().copied())
        .collect();
    orphans_of(&program.characters, world, &spared)
}

/// [`orphan_characters`] with the stored families' members and the stored
/// characters made in play in `spared`; the live lot's families and its
/// characters made in play are spared too. A character made in play is
/// left alone: what the port writes in its record's words 61 and 67 is
/// not checked against the original.
pub(super) fn orphans_of(
    characters: &BTreeSet<u32>,
    world: &World,
    spared: &BTreeSet<u32>,
) -> Vec<(i16, u32)> {
    let live: BTreeSet<u32> = world
        .families
        .iter()
        .flat_map(|family| family.members.iter().copied())
        .collect();
    let orphaned = |record: &sims_sim::neighbors::Neighbor| {
        characters.contains(&record.guid)
            && !world.characters.made.contains_key(&record.guid)
            && record.data.get(PERSON_FAMILY).copied().unwrap_or(0) == 0
            && record.data.get(PERSON_HOME).copied().unwrap_or(0) == 0
            && !spared.contains(&record.guid)
            && !live.contains(&record.guid)
    };
    // (slot number, record): the deletion empties the slot its ID names.
    let records = || {
        world
            .neighbors
            .slots
            .iter()
            .enumerate()
            .filter_map(|(place, slot)| Some((place + 1, slot.as_ref()?)))
    };
    // The commit tombstones a whole GUID, and the next load refuses a
    // record whose GUID is tombstoned, so a GUID goes only when every
    // record of it is an orphan in the slot its ID names, and then all of
    // them go.
    let kept: BTreeSet<u32> = records()
        .filter(|&(number, record)| {
            !orphaned(record) || usize::try_from(record.id).ok() != Some(number)
        })
        .map(|(_, record)| record.guid)
        .collect();
    records()
        .filter(|&(_, record)| orphaned(record) && !kept.contains(&record.guid))
        .map(|(_, record)| (record.id, record.guid))
        .collect()
}

/// Deletes orphaned character `guid`, record `id`, from `world` as 0x426fcd
/// does: every person of its type on the lot (0x4408d4, 0x44123f), then
/// its record (0x4259a2).
pub(super) fn delete_orphan_character(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    id: i16,
    guid: u32,
) -> Result<(), LifecycleError> {
    let people: Vec<u16> = world
        .objects
        .iter()
        .filter(|(_, object)| object.guid == guid && object.person.is_some())
        .map(|(&object, _)| object)
        .collect();
    for person in people {
        remove_person_cleanly(interpreter, world, person)?;
    }
    world.neighbors.remove_record(id);
    Ok(())
}

/// The loose character files (`Characters/<name>`) whose every definition
/// is one of `orphans`: the files 0x426fcd deletes (0x46b42a). A file that
/// also defines another character stays.
pub(super) fn orphan_character_files(
    character_files: &BTreeMap<String, Vec<u8>>,
    orphans: &[(i16, u32)],
) -> Vec<String> {
    let deleted: BTreeSet<u32> = orphans.iter().map(|&(_, guid)| guid).collect();
    character_files
        .iter()
        .filter(|(name, _)| !name.to_ascii_lowercase().ends_with(".far"))
        .filter_map(|(name, bytes)| {
            let iff = Iff::parse(bytes.clone()).ok()?;
            let guids: BTreeSet<u32> = iff
                .all(b"OBJD")
                .filter_map(|chunk| {
                    let raw = iff.data(chunk).get(0x1c..0x20)?;
                    Some(u32::from_le_bytes(raw.try_into().ok()?))
                })
                .collect();
            (!guids.is_empty() && guids.is_subset(&deleted)).then(|| name.clone())
        })
        .collect()
}
