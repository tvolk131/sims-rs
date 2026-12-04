//! The clock and vacant loads, the selection after a change, and removing people cleanly.

use super::*;

/// Sets the clock (0x46d86f): global 0 becomes `hour` and global 5
/// `minute`; global 6, the second, is left alone. Signal 0xdb goes to the
/// game's subscribers. Then the time of day is worked out again from the
/// hour (0x46d525); when it changed, global 4 takes it, the lighting is
/// told (0x4c4648) and signal 0xdd goes out. Here the rooms are marked to
/// be counted again ([`World::mark_all_rooms`]), as the light recount
/// does; the signals' handlers are presentation.
pub(crate) fn set_clock(world: &mut World, hour: i16, minute: i16) {
    if let Some(slot) = world.globals.get_mut(HOURS) {
        *slot = hour;
    }
    if let Some(slot) = world.globals.get_mut(MINUTES) {
        *slot = minute;
    }
    let tod = time_of_day(hour);
    if world.globals.get(TIME_OF_DAY).copied() != Some(tod) {
        if let Some(slot) = world.globals.get_mut(TIME_OF_DAY) {
            *slot = tod;
        }
        world.mark_all_rooms();
    }
}

/// The vacant zoned branch of the lot load (0x4f1ba3..0x4f1c2d).
/// Call after household selection, on a load with no trip arrival flag.
/// Returns whether the branch ran. The shared tail enters Buy mode after it.
pub(crate) fn apply_vacant_zoned_load(
    interpreter: &Interpreter<'_>,
    world: &mut World,
) -> Result<bool, LifecycleError> {
    if world.globals[9] != 0
        || crate::boot::lot_zoning(interpreter.program, world.globals[10]).unwrap_or(0) == 0
    {
        return Ok(false);
    }

    // 0x4f1bc7 and 0x4f1bd4: normal speed, then unpause.
    world.set_speed(i32::from(sims_sim::speed::NORMAL));
    world.unpause();
    // 0x4f1be5 and 0x4f1bea: enable edit budget and clear family 0's funds.
    world.globals[BUDGET_MODE] = 1;
    world.family_zero_funds = Some(0);
    // 0x4f1bf9: the setter sees edit budget and leaves the simulator funds alone.
    world
        .set_funds(0)
        .map_err(|e| LifecycleError::Lot(e.to_string()))?;
    // 0x4f1c09 flags an interface refresh. 0x4f1c18 cleans up the lot.
    interpreter
        .clear_for_arrival(world)
        .map_err(|e| LifecycleError::Lot(format!("cleaning up a vacant lot: {e}")))?;
    // 0x4f1c28: set hours and minutes and recalculate time of day.
    set_clock(world, 10, 0);
    Ok(true)
}

/// Resets budget history (`0x46d97a`) and days played (`global 28`).
pub(super) fn reset_budget_history(world: &mut World) {
    world.budget.days = vec![Some([0; 8]); 6];
    if let Some(days) = world.globals.get_mut(DAYS_PLAYED) {
        *days = 0;
    }
}

/// Resets house usage history (`0x4165f3`) with `fill` (`FCNS #4 "fill value
/// for layout history"`, default `200`).
pub(super) fn reset_house_usage(world: &mut World, fill: i32) {
    let day = Usage {
        total: fill,
        routing: fill,
    };
    world.usage = HouseUsage {
        history: [day; 5],
        today: Usage::default(),
    };
}

/// Applies the `0x42848d..0x4284f9` new move-in reset when a family's
/// [`FAMILY_FLAG_NEW_MOVE_IN`] bit is set.
fn apply_move_in_reset(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    tuning: NeighborhoodTuning,
) -> Result<(), LifecycleError> {
    // 0x46d86f: set clock to (new_family_start_hour, 0), update time_of_day.
    set_clock(world, tuning.new_family_start_hour, 0);
    // 0x46d97a: reset budget history + days played.
    reset_budget_history(world);
    // 0x46d83a: unpause.
    if let Some(slot) = world.globals.get_mut(PAUSED) {
        *slot = 0;
    }
    // 0x4165f3: clear house usage history.
    reset_house_usage(world, tuning.layout_history_fill);
    // 0x4284f4: broadcast "reset lot".
    broadcast_tree(interpreter, world, "reset lot", 0)
        .map_err(|e| LifecycleError::Lot(format!("broadcasting \"reset lot\": {e}")))?;
    Ok(())
}

/// Runs `0x4283cf..0x4285f9` (end of household selection) with full support for
/// move-in flag 4 resets and stray-character removal.
#[allow(clippy::too_many_arguments)]
pub(super) fn finish_selection_for_lifecycle(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    house: u32,
    family_id: u16,
    family_flags: u32,
    members: &[u32],
    residents_before: &BTreeSet<u16>,
    tuning: NeighborhoodTuning,
) -> Result<(), LifecycleError> {
    let house_i32 = i32::try_from(house).map_err(|e| LifecycleError::Lot(e.to_string()))?;
    let is_character = |world: &World, guid: u32| {
        interpreter.program.characters.contains(&guid) || world.characters.made.contains_key(&guid)
    };
    let person_word = |world: &World, id: u16, index: usize| -> i16 {
        world
            .objects
            .get(&id)
            .and_then(|o| o.person.as_ref())
            .and_then(|p| p.data.get(index).copied())
            .unwrap_or(0)
    };

    // 1. Delete stray neighborhood characters of no family whose word 67 != house (0x4283e1).
    let stray_unfamilied: Vec<u16> = world
        .people
        .iter()
        .copied()
        .filter(|&id| {
            let Some(obj) = world.objects.get(&id) else {
                return false;
            };
            is_character(world, obj.guid)
                && person_word(world, id, PERSON_FAMILY) == 0
                && i32::from(person_word(world, id, PERSON_HOME)) != house_i32
        })
        .collect();
    for id in stray_unfamilied {
        if world.objects.contains_key(&id) {
            remove_person_cleanly(interpreter, world, id)?;
        }
    }

    // 2. If the family just moved in (flag 4), run the move-in reset (0x42848d).
    if house != 0 && family_id != 0 && family_flags & FAMILY_FLAG_NEW_MOVE_IN != 0 {
        apply_move_in_reset(interpreter, world, tuning)?;
    }

    // 3. Recompute visitor word 32 (0x42a2b4).
    let lot = world.globals.get(10).copied().unwrap_or(0);
    let residential = lot == 0 || interpreter.program.zoning.get(&lot) == Some(&1);
    let mut became_visitor_characters = Vec::new();
    for id in world.people.clone() {
        let Some(obj) = world.objects.get(&id) else {
            continue;
        };
        let guid = obj.guid;
        let visitor = visitor_again(
            person_word(world, id, PERSON_VISITOR),
            members.contains(&guid),
            residential,
        );
        if let Some(data) = world
            .objects
            .get_mut(&id)
            .and_then(|o| o.person.as_mut())
            .and_then(|p| p.data.get_mut(PERSON_VISITOR))
        {
            *data = visitor;
        }
        if is_character(world, guid) && residents_before.contains(&id) && visitor != 0 {
            became_visitor_characters.push(id);
        }
    }

    // 4. Delete former resident characters who became visitors (0x428550..0x4285f4).
    for id in became_visitor_characters {
        if world.objects.contains_key(&id) {
            remove_person_cleanly(interpreter, world, id)?;
        }
    }
    Ok(())
}

/// The end of the household selection for a vacant lot
/// ([`finish_selection_for_lifecycle`] with family 0 and no members), for
/// the trip home of a household every member left.
pub(crate) fn finish_vacant_selection(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    house: u32,
    residents_before: &BTreeSet<u16>,
) -> Result<(), LifecycleError> {
    finish_selection_for_lifecycle(
        interpreter,
        world,
        house,
        0,
        0,
        &[],
        residents_before,
        NeighborhoodTuning::default(),
    )
}

/// Safely saves a person to its neighbor record, clears any lingering route /
/// selection / object-use state that could block deletion, and removes it via
/// `remove_now` (`0x44123f`).
pub(super) fn remove_person_cleanly(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    id: u16,
) -> Result<(), LifecycleError> {
    if !world.objects.contains_key(&id) {
        return Ok(());
    }
    let _ = people::save_to_record(world, id);
    if selected(world) == Some(id) {
        interpreter
            .select(world, None)
            .map_err(|e| LifecycleError::Lot(format!("deselecting person {id}: {e}")))?;
    }
    // Clear route contexts on this person and any routes targeting it before
    // `remove_now`, matching post-reload deletion preconditions.
    if let Some(route) = world.routing.routes.get_mut(&id) {
        route.contexts.clear();
    }
    for route in world.routing.routes.values_mut() {
        route.contexts.retain(|c| c.target != id);
        for c in &mut route.contexts {
            if c.objects[1] == id {
                c.byte_84 = true;
                c.objects[1] = 0;
                c.action = 0;
            }
        }
    }
    // If another person on the lot is seated/off-lot/wide and currently
    // referencing `id`, recover that person first via `reset_person_after_purge`
    // so `remove_now`'s `drop_references` (`0x444306` -> `0x45e8dd`) does not
    // trap on an unported seated/off-lot person reset.
    let id_i16 = id as i16;
    let mut blocked_others = Vec::new();
    for other in world.people.clone() {
        if other == id {
            continue;
        }
        let (references_id, wide) = {
            let Some(person) = world.objects.get(&other).and_then(|o| o.person.as_ref()) else {
                continue;
            };
            let references = person.object_uses.iter().any(|u| u.target == id_i16)
                || person.active.target == id_i16
                || person.active.icon == id_i16
                || person.active.caller == id_i16;
            let wide = person.data.get(73).copied().unwrap_or(0) != 0;
            (references, wide)
        };
        if !references_id {
            continue;
        }
        let in_container =
            crate::placement::capture(world, other).is_ok_and(|place| place.container.is_some());
        let off_lot = !crate::placement::stands_on_lot(world, other).unwrap_or(true);
        if in_container || off_lot || wide {
            blocked_others.push(other);
        }
    }
    for other in blocked_others {
        if let Some(person) = world
            .objects
            .get_mut(&other)
            .and_then(|o| o.person.as_mut())
        {
            person.queue.retain(|action| {
                action.target != id_i16 && action.icon != id_i16 && action.caller != id_i16
            });
            if person.last.target == id_i16 || person.last.caller == id_i16 {
                person.last = crate::object_uses::no_action();
            } else if person.last.icon == id_i16 {
                person.last.icon = 0;
            }
        }
        interpreter
            .reset_person_after_purge(world, other)
            .map_err(|e| {
                LifecycleError::Lot(format!(
                    "releasing seated/off-lot person {other} from {id}: {e}"
                ))
            })?;
    }
    // Release `id`'s own object uses (decrementing target `data[62]` counts)
    // and clear its queue; if `id` itself is seated inside a container, unlink
    // it off-lot first so `reset_person_to_delete` does not trap at `0x45e8dd`.
    people::clear_person_uses_and_counts(world, id);
    if let Some(person) = world
        .objects
        .get_mut(&id)
        .and_then(|obj| obj.person.as_mut())
    {
        person.queue.clear();
    }
    if crate::placement::capture(world, id).is_ok_and(|place| place.container.is_some()) {
        let _ = crate::placement::unlink_off_lot(world, id);
    }
    match interpreter.remove_now(world, id) {
        Ok(()) => Ok(()),
        Err(ref err) if matches!(err.trap.kind(), crate::fault::TrapKind::Unsupported(_)) => {
            let (people_to_reset, objects_to_reset) =
                purge_orphaned_person(interpreter, world, id)?;
            for other in people_to_reset {
                if world
                    .objects
                    .get(&other)
                    .is_some_and(|o| o.person.is_some())
                {
                    interpreter
                        .reset_person_after_purge(world, other)
                        .map_err(|e| {
                            LifecycleError::Lot(format!(
                                "resetting person {other} after fallback removal of {id}: {e}"
                            ))
                        })?;
                }
            }
            for other in objects_to_reset {
                if world.objects.contains_key(&other) {
                    interpreter.reset(world, other, false).map_err(|e| {
                        LifecycleError::Lot(format!(
                            "resetting object {other} after fallback removal of {id}: {e}"
                        ))
                    })?;
                }
            }
            Ok(())
        }
        Err(e) => Err(LifecycleError::Lot(format!("removing person {id}: {e}"))),
    }
}

/// Removes an orphaned live person whose neighborhood record (and possibly its
/// character file in `NEIGHBORHOOD_CHARACTERS`) was deleted while another lot
/// was saved (e.g. a visitor whose home lot was bulldozed via `0x426fcd`).
///
/// Always tears down the person's lot state directly rather than running
/// `remove_now` / BHAV Reset callbacks, because the person's neighborhood
/// record is already gone and its character `.iff` file may have been removed.
pub(crate) fn purge_orphaned_person(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    id: u16,
) -> Result<(Vec<u16>, Vec<u16>), LifecycleError> {
    let Some(deleted_guid) = world.objects.get(&id).map(|o| o.guid) else {
        return Ok((Vec::new(), Vec::new()));
    };
    // Release any surviving objects currently marked in use by `id` (decrement
    // their data word 62 use count) before tearing down `id`.
    people::clear_person_uses_and_counts(world, id);
    // Unlink cleanly from the object's tile (ground or upper floor) or
    // container FIRST so any surviving object behind `id` in `slot 0` is
    // promoted into `id`'s tile/container head (`placement::relink` / 0x4329c1).
    let _ = crate::placement::unlink_off_lot(world, id);
    if world.event_owner == id {
        world.event_owner = 0;
    }
    if selected(world) == Some(id) {
        if let Some(obj) = world.objects.get_mut(&id) {
            obj.selected = false;
        }
        if let Some(slot) = world.globals.get_mut(3) {
            *slot = 0;
        }
    }
    let held_ids: Vec<u16> = world
        .objects
        .get(&id)
        .map(|o| {
            o.slots
                .iter()
                .skip(1)
                .filter_map(|s| u16::try_from(s.object).ok())
                .filter(|&held| held != 0)
                .collect()
        })
        .unwrap_or_default();
    for held in held_ids {
        if !world.objects.contains_key(&held) {
            continue;
        }
        if world.indicators.contains(&held) {
            if let Some(ind) = world.objects.get_mut(&held) {
                ind.position = [-16, -16, 1];
                if let Some(slot0) = ind.slots.first_mut() {
                    slot0.object = 0;
                }
            }
            continue;
        }
        let held_guid = world.objects[&held].guid;
        if world.types.values().any(|&g| g == held_guid)
            && crate::interpreter::object_definition(interpreter.catalog, world, held_guid)
                .is_some()
        {
            let _ = interpreter.remove_now(world, held);
        } else if let Some(obj) = world.objects.get_mut(&held)
            && let Some(slot0) = obj.slots.first_mut()
        {
            slot0.object = 0;
        }
    }
    let id_i16 = id as i16;
    let mut people_to_reset = Vec::new();
    let mut objects_to_reset = Vec::new();
    let deleted_types: BTreeSet<i16> = world
        .types
        .iter()
        .filter_map(|(&ty, &guid)| {
            if guid == deleted_guid
                || crate::interpreter::object_definition(interpreter.catalog, world, guid).is_none()
            {
                i16::try_from(ty).ok()
            } else {
                None
            }
        })
        .collect();
    for (&other_id, obj) in &mut world.objects {
        if other_id == id {
            continue;
        }
        for slot in &mut obj.slots {
            if slot.object == id_i16 {
                slot.object = 0;
            }
        }
        let stack_hits_deleted = obj.stack.iter().any(|frame| {
            frame.stack_object == id_i16 || deleted_types.contains(&frame.code_owner_type)
        });
        if let Some(person) = obj.person.as_mut() {
            let uses_deleted = person.object_uses.iter().any(|used| used.target == id_i16);
            let active_hits_deleted = person.active.target == id_i16
                || person.active.icon == id_i16
                || person.active.caller == id_i16;
            if uses_deleted || active_hits_deleted || stack_hits_deleted {
                people_to_reset.push(other_id);
                person.active = crate::object_uses::no_action();
            }
            person.object_uses.retain(|used| used.target != id_i16);
            person.queue.retain(|action| {
                action.target != id_i16 && action.icon != id_i16 && action.caller != id_i16
            });
            if person.last.target == id_i16 || person.last.caller == id_i16 {
                person.last = crate::object_uses::no_action();
            } else if person.last.icon == id_i16 {
                person.last.icon = 0;
            }
        } else if stack_hits_deleted {
            objects_to_reset.push(other_id);
        }
    }
    world.objects.remove(&id);
    world.free_slot(id);
    // A pending trip the person asked for loses the frame that asked.
    world.forget_trip_tail_below(id, 0);
    world.indicator_queues.forget(id);
    world.frame_storage.remove(&id);
    world.headlines.remove(&id);
    // Its dialog records and their texts go with it, as the deletion's do
    // (`removal.rs`), so an object that reuses the id reads none of them.
    world.dialogs.records.retain(|r| r.caller != id);
    world.dialogs.texts.remove(&id);
    world.fires.retain(|&other| other != id);
    world.order.retain(|&other| other != id);
    world.people.retain(|&other| other != id);
    world.removals.retain(|&other| other != id);
    for instances in world.instances.values_mut() {
        instances.retain(|&other| other != id);
    }
    world.animators.remove(&id);
    world.base_layers.remove(&id);
    world.translated_bones.remove(&id);
    world.held_poses.remove(&id);
    world.stops_asked.remove(&id);
    world.reset_body_scale(id);
    world.person_ticks.remove(&id);
    world.routing.routes.remove(&id);
    for route in world.routing.routes.values_mut() {
        route.contexts.retain(|c| c.target != id);
        for c in &mut route.contexts {
            if c.objects[1] == id {
                c.byte_84 = true;
                c.objects[1] = 0;
                c.action = 0;
            }
        }
    }
    world.routing.slot_flags.retain(|&(obj, _), _| obj != id);
    world.routing.slots.retain(|&(obj, _), _| obj != id);
    world.routing.unknown_words.retain(|&(obj, _)| obj != id);
    let target = i32::from(id_i16);
    for obj in world.objects.values_mut() {
        obj.relationships.retain(|row| row.target != target);
    }
    // Clear any lingering grid head on either floor (ground array 3 or upper
    // array 103) in case a saved lot had an inconsistent grid cell pointing to
    // the purged person.
    let id_bytes = id_i16.to_le_bytes();
    for grid_id in crate::placement::LEVEL_GRIDS {
        if let Some(grid) = world.arrays.get_mut(&grid_id)
            && grid.stride == 2
        {
            for cell in grid.data.as_chunks_mut::<2>().0 {
                if *cell == id_bytes {
                    *cell = [0, 0];
                }
            }
        }
    }
    world.repair_grid().map_err(|e| {
        LifecycleError::Lot(format!("repairing grid after purging person {id}: {e}"))
    })?;
    Ok((people_to_reset, objects_to_reset))
}

/// Removes any saved `ObjM` instance from a base house file whose character
/// GUID was permanently deleted when another lot was bulldozed (`0x426fcd`) and
/// no longer has a catalog definition, promoting any `slot 0` tile/chain
/// successor, decrementing `data[62]` use counts on surviving objects it used,
/// and scrubbing references in surviving instances.
pub(super) fn strip_deleted_base_instances(
    world: &mut World,
    objects: &mut sims_formats::saved_objects::Objects,
    deleted_characters: &BTreeSet<u32>,
    deleted_at_epoch: &BTreeMap<u32, u64>,
) -> (BTreeSet<u16>, BTreeSet<u16>) {
    let deleted_ids: Vec<u16> = objects
        .order
        .iter()
        .copied()
        .filter(|id| {
            objects.instances.get(id).is_some_and(|inst| {
                deleted_characters.contains(&inst.guid)
                    || deleted_at_epoch.get(&inst.guid).is_some_and(|&e| e > 0)
                    || (inst.person.is_some() && world.neighbors.first_of(inst.guid).is_none())
            })
        })
        .collect();
    let mut people_to_reset = BTreeSet::new();
    let mut objects_to_reset = BTreeSet::new();
    if deleted_ids.is_empty() {
        return (people_to_reset, objects_to_reset);
    }
    let full = FULL_SIZE as usize;
    for id in deleted_ids {
        let Some(removed) = objects.instances.remove(&id) else {
            continue;
        };
        objects.order.retain(|&other| other != id);
        objects.types_by_id.remove(&id);
        let id_i16 = id as i16;
        let deleted_type_id = removed.type_id as i16;

        // Decrement data[62] on any surviving object marked in use by `removed`.
        if let Some(person) = &removed.person {
            for used in &person.object_uses {
                if let Ok(target_id) = u16::try_from(used.target)
                    && let Some(target_obj) = objects.instances.get_mut(&target_id)
                    && let Some(users) = target_obj.data.get_mut(62)
                    && *users > 0
                {
                    *users -= 1;
                }
            }
        }

        // Promote any surviving `slot 0` successor into `removed`'s tile grid
        // cell or predecessor slot.
        let next_id = removed
            .slots
            .first()
            .and_then(|s| u16::try_from(s.object).ok())
            .filter(|&n| n != 0 && objects.instances.contains_key(&n));
        let slot_word = removed.data.get(14).copied().unwrap_or(-1);
        let before_word = removed.data.get(26).copied().unwrap_or(0);
        if slot_word >= 0
            && let Ok(parent_id) = u16::try_from(before_word)
            && let Some(parent) = objects.instances.get_mut(&parent_id)
            && let Some(slot_entry) = parent.slots.get_mut(slot_word as usize)
            && slot_entry.object == id_i16
        {
            slot_entry.object = next_id.map_or(0, |n| n as i16);
        } else {
            let level = if removed.position[2] == 2 { 1 } else { 0 };
            let grid_id = crate::placement::LEVEL_GRIDS[level];
            let tx = removed.position[0].div_euclid(16);
            let ty = removed.position[1].div_euclid(16);
            if tx >= 0
                && ty >= 0
                && (tx as usize) < full
                && (ty as usize) < full
                && let Some(grid) = world.arrays.get_mut(&grid_id)
                && grid.stride == 2
            {
                let cell = (tx as usize * full + ty as usize) * 2;
                if let Some(bytes) = grid.data.get_mut(cell..cell + 2)
                    && bytes == id_i16.to_le_bytes()
                {
                    let replacement = next_id.unwrap_or(0u16);
                    bytes.copy_from_slice(&replacement.to_le_bytes());
                }
            }
        }
        if let Some(next) = next_id
            && let Some(next_obj) = objects.instances.get_mut(&next)
        {
            if let Some(s) = next_obj.data.get_mut(14) {
                *s = slot_word;
            }
            if let Some(b) = next_obj.data.get_mut(26) {
                *b = before_word;
            }
        }

        // Scrub any remaining references to `id` or its deleted type in
        // surviving saved instances.
        let target_i32 = i32::from(id_i16);
        for (&other_id, inst) in &mut objects.instances {
            for slot in &mut inst.slots {
                if slot.object == id_i16 {
                    slot.object = 0;
                }
            }
            inst.relationships.retain(|r| r.target != target_i32);
            let stack_hits = inst
                .stack
                .iter()
                .any(|f| f.stack_object == id_i16 || f.code_owner_type == deleted_type_id);
            if let Some(person) = inst.person.as_mut() {
                let uses_hit = person.object_uses.iter().any(|u| u.target == id_i16);
                let active_hit = person.active.target == id_i16
                    || person.active.icon == id_i16
                    || person.active.caller == id_i16;
                if uses_hit || active_hit || stack_hits {
                    people_to_reset.insert(other_id);
                    person.active = crate::object_uses::no_action();
                }
                person.object_uses.retain(|u| u.target != id_i16);
                person
                    .queue
                    .retain(|a| a.target != id_i16 && a.icon != id_i16 && a.caller != id_i16);
                if person.last.target == id_i16 || person.last.caller == id_i16 {
                    person.last = crate::object_uses::no_action();
                } else if person.last.icon == id_i16 {
                    person.last.icon = 0;
                }
            } else if stack_hits {
                objects_to_reset.insert(other_id);
            }
        }

        // Clear any lingering grid cell on either floor pointing to `id`.
        let id_bytes = id_i16.to_le_bytes();
        for grid_id in crate::placement::LEVEL_GRIDS {
            if let Some(grid) = world.arrays.get_mut(&grid_id)
                && grid.stride == 2
            {
                for cell in grid.data.as_chunks_mut::<2>().0 {
                    if *cell == id_bytes {
                        *cell = [0, 0];
                    }
                }
            }
        }
    }
    (people_to_reset, objects_to_reset)
}
