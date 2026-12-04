//! Travelers on a lot: their live state, where they arrive, and stripping a traveler or a deleted object from a lot.

use super::*;

pub(super) fn ensure_today_budget_slot(world: &mut World) {
    if world.budget.days.is_empty() {
        world.budget.days = vec![Some([0; 8]); 6];
    } else if world.budget.days[0].is_none() {
        world.budget.days[0] = Some([0; 8]);
    }
}

/// Overlays a traveler's live motives, outfit person-data words, outfits,
/// and visitor/home flags onto `person_id`, and its persistent words when
/// `persistent` is set.
///
/// A traveler the person factory made has its persistent words from its
/// record already, which the departure saved it to (0x425a69): the
/// factory attached it (0x425930) and, when the record's interests 46 to
/// 53 are all 10 or less, made default interests and personality over
/// them (0x459a9c). The original writes nothing over them after, so such
/// a traveler takes `persistent: false`.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_traveler_live_state(
    world: &mut World,
    person_id: u16,
    snap: &LiveTravelerSnapshot,
    residential: bool,
    fame_level: i16,
    home_house_override: Option<i16>,
    keep_motives: bool,
    persistent: bool,
) {
    if let Some(obj) = world.objects.get_mut(&person_id)
        && let Some(person) = obj.person.as_mut()
    {
        if !keep_motives {
            person.motives = snap.motives;
            person.previous_motives = snap.previous_motives;
        }
        // Copy the persistent fields when asked, and the outfit words (8,
        // 21, 22, 23).
        let persistent = if persistent {
            people::persistent_fields(10)
        } else {
            Vec::new()
        };
        for word in persistent.into_iter().chain([
            PERSON_BODY_SUIT,
            PERSON_VARIANT,
            PERSON_HAND_LEFT,
            PERSON_HAND_RIGHT,
        ]) {
            if let Some(&val) = snap.person_data.get(word)
                && let Some(slot) = person.data.get_mut(word)
            {
                *slot = val;
            }
        }
        if let Some(slot) = person.data.get_mut(PERSON_NEIGHBOR) {
            *slot = snap.neighbor_id;
        }
        if let Some(slot) = person.data.get_mut(PERSON_FAME_LEVEL) {
            *slot = fame_level;
        }
        if let Some(slot) = person.data.get_mut(PERSON_DATE) {
            *slot = 0;
        }
        if let Some(home) = home_house_override
            && let Some(slot) = person.data.get_mut(PERSON_HOME)
        {
            *slot = home;
        }
        if let Some(slot) = person.data.get_mut(PERSON_VISITOR) {
            *slot = visitor_again(0, snap.is_household_member, residential);
        }
        person.accessories = snap.accessories.clone();
    }
    if let Some(outfit) = &snap.outfit {
        world.person_outfits.insert(person_id, outfit.clone());
    }
    if let Some(made_outfits) = &snap.made_outfits {
        world.made_outfits.insert(snap.guid, made_outfits.clone());
    }
}

/// Chooses the preferred curb/portal anchor tile for arriving Sims on `world`.
pub(super) fn find_arrival_anchor(world: &World, transport: Option<TravelTransport>) -> [i32; 2] {
    let preferred_guids: &[u32] = match transport {
        Some(TravelTransport::MagicHole) => &[
            MAGIC_PORTAL_GUID,
            MAGIC_CAB_STOP_GUID,
            PED_PORTAL_GUID,
            CAR_PORTAL_GUID,
        ],
        Some(TravelTransport::MagicBlimp) => &[
            MAGIC_CAB_STOP_GUID,
            CAR_PORTAL_GUID,
            PED_PORTAL_GUID,
            MAGIC_PORTAL_GUID,
        ],
        _ => &[PED_PORTAL_GUID, CAR_PORTAL_GUID],
    };
    let size = i32::from(world.size);
    for &guid in preferred_guids {
        for &id in &world.order {
            if let Some(obj) = world.objects.get(&id)
                && obj.guid == guid
                && obj.position[0] >= 0
                && obj.position[1] >= 0
            {
                let tx = obj.position[0].div_euclid(16).clamp(1, (size - 2).max(1));
                let ty = obj.position[1].div_euclid(16).clamp(1, (size - 2).max(1));
                return [tx * 16 + 8, ty * 16 + 8];
            }
        }
    }
    let mid = (size / 2).clamp(2, (size - 2).max(2));
    [
        mid * 16 + 8,
        (size - 4).clamp(2, (size - 2).max(2)) * 16 + 8,
    ]
}

/// Finds a distinct walkable ground-level tile near `anchor` using the native
/// `0x4347f0` spiral search (`Interpreter::search`), falling back to a local
/// grid scan if every spiral tile around `anchor` is blocked.
pub(super) fn find_free_arrival_position(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    person_id: u16,
    anchor: [i32; 2],
    used_tiles: &BTreeSet<[i32; 2]>,
) -> Result<[i32; 2], TravelError> {
    let size = i32::from(world.size).max(4);
    let ax = anchor[0].div_euclid(16);
    let ay = anchor[1].div_euclid(16);
    let rules = Rules {
        same_room: false,
        empty: true,
        unmarked: false,
    };

    // Try expanding candidate starts around `anchor` so multiple party members
    // land on distinct adjacent curb/sidewalk tiles.
    let offsets: &[[i32; 2]] = &[
        [0, 0],
        [1, 0],
        [-1, 0],
        [0, -1],
        [0, 1],
        [2, 0],
        [-2, 0],
        [1, -1],
        [-1, -1],
        [1, 1],
        [-1, 1],
        [0, -2],
        [0, 2],
        [3, 0],
        [-3, 0],
        [0, -3],
    ];
    for &[dx, dy] in offsets {
        let sx = (ax + dx).clamp(1, size - 2);
        let sy = (ay + dy).clamp(1, size - 2);
        let start = [sx * 16 + 8, sy * 16 + 8];
        if let Some(found) = interpreter
            .search(world, person_id, start, 1, rules)
            .map_err(|e| TravelError::Lot(format!("searching arrival tile for {person_id}: {e}")))?
        {
            let tile = [found[0].div_euclid(16), found[1].div_euclid(16)];
            if !used_tiles.contains(&tile) {
                return Ok(found);
            }
        }
    }

    // Broad fallback: search from lot centre, still respecting `used_tiles`.
    let centre = [(size / 2) * 16 + 8, (size / 2) * 16 + 8];
    if let Some(found) = interpreter
        .search(world, person_id, centre, 1, rules)
        .map_err(|e| {
            TravelError::Lot(format!(
                "searching centre arrival tile for {person_id}: {e}"
            ))
        })?
    {
        let tile = [found[0].div_euclid(16), found[1].div_euclid(16)];
        if !used_tiles.contains(&tile) {
            return Ok(found);
        }
    }

    // Last-resort full placement check (`Interpreter::fits`: bounds, ground/
    // pool/water, slope, flags, walls, collisions, and footprint).
    for y in 2..(size - 2) {
        for x in 2..(size - 2) {
            if used_tiles.contains(&[x, y]) {
                continue;
            }
            let pos = [x * 16 + 8, y * 16 + 8];
            let tile_empty = crate::placement::head(world, [x as i8, y as i8, 1]).is_none();
            if tile_empty
                && interpreter.fits(world, person_id, pos, 1).map_err(|e| {
                    TravelError::Lot(format!(
                        "testing fallback arrival tile [{x}, {y}] for {person_id}: {e}"
                    ))
                })?
            {
                return Ok(pos);
            }
        }
    }

    Err(TravelError::Lot(format!(
        "no walkable arrival tile found on lot size {size} for person {person_id}"
    )))
}

/// Places `person_id` onto ground-level `pos`, updating grid, room, and footprint.
pub(super) fn place_person_on_tile(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    person_id: u16,
    pos: [i32; 2],
) -> Result<(), TravelError> {
    let place = Place {
        on_lot: true,
        position: pos,
        container: None,
        slot: -1,
        level: 1,
    };
    interpreter
        .put(world, person_id, place, true)
        .map_err(|e| TravelError::Lot(format!("placing person {person_id} at {pos:?}: {e}")))?;
    Ok(())
}

/// Removes any saved base-house object instances referencing deleted
/// characters (or people missing from `world.neighbors`) before
/// `read_objects_with_frame_tree_bits`, matching `lifecycle.rs`.
pub(super) fn strip_deleted_base_objects(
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

/// Removes a person cleanly from `world` without leaving dangling slots, routes,
/// object uses, grid links, or live BHAV execution frames referencing the
/// removed object or its code owner, immediately resetting affected surviving
/// threads.
pub(super) fn strip_person_for_travel(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    id: u16,
) -> Result<(), TravelError> {
    let (people_to_reset, objects_to_reset) =
        strip_person_for_travel_deferred(interpreter, world, id)?;
    apply_post_purge_resets(
        interpreter,
        world,
        people_to_reset.into_iter().collect(),
        objects_to_reset.into_iter().collect(),
    )
}

/// Applies post-purge thread resets collected across one or more
/// [`strip_person_for_travel_deferred`] calls after all orphans have been
/// stripped and surviving persons re-attached.
pub(super) fn apply_post_purge_resets(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    people_to_reset: BTreeSet<u16>,
    objects_to_reset: BTreeSet<u16>,
) -> Result<(), TravelError> {
    for other in people_to_reset {
        if world
            .objects
            .get(&other)
            .is_some_and(|o| o.person.is_some())
        {
            interpreter
                .reset_person_after_purge(world, other)
                .map_err(|e| {
                    TravelError::Lot(format!("resetting person {other} after orphan purge: {e}"))
                })?;
        }
    }
    for other in objects_to_reset {
        if world.objects.contains_key(&other) {
            interpreter.reset(world, other, false).map_err(|e| {
                TravelError::Lot(format!("resetting object {other} after orphan purge: {e}"))
            })?;
        }
    }
    Ok(())
}

/// Removes a person cleanly from `world` and returns `(people_to_reset,
/// objects_to_reset)` so callers purging multiple orphans can finish all
/// removals and re-attach survivors before running post-purge resets
/// (matching `lifecycle.rs::purge_orphaned_person`).
pub(super) fn strip_person_for_travel_deferred(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    id: u16,
) -> Result<(Vec<u16>, Vec<u16>), TravelError> {
    let Some(deleted_guid) = world.objects.get(&id).map(|o| o.guid) else {
        return Ok((Vec::new(), Vec::new()));
    };
    people::clear_person_uses_and_counts(world, id);
    let _ = crate::placement::unlink_off_lot(world, id);
    if world.event_owner == id {
        world.event_owner = 0;
    }
    if selected(world) == Some(id) {
        if let Some(obj) = world.objects.get_mut(&id) {
            obj.selected = false;
        }
        if let Some(slot) = world.globals.get_mut(GLOBAL_SELECTED) {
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
    let target = i32::from(id_i16);
    let mut people_to_reset = Vec::new();
    let mut objects_to_reset = Vec::new();
    // A type another of its people still has stays: stripping a duplicate
    // leaves the code the one kept runs.
    let type_remains = world
        .objects
        .iter()
        .any(|(&other, object)| other != id && object.guid == deleted_guid);
    let deleted_types: BTreeSet<i16> = world
        .types
        .iter()
        .filter_map(|(&ty, &guid)| {
            if (guid == deleted_guid && !type_remains)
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
        obj.relationships.retain(|r| r.target != target);
        let stack_hits_deleted = obj.stack.iter().any(|frame| {
            frame.stack_object == id_i16 || deleted_types.contains(&frame.code_owner_type)
        });
        if let Some(person) = obj.person.as_mut() {
            let uses_deleted = person.object_uses.iter().any(|u| u.target == id_i16);
            let active_hits_deleted = person.active.target == id_i16
                || person.active.icon == id_i16
                || person.active.caller == id_i16;
            if uses_deleted || active_hits_deleted || stack_hits_deleted {
                people_to_reset.push(other_id);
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
    world.person_outfits.remove(&id);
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
        TravelError::Lot(format!("repairing grid after stripping person {id}: {e}"))
    })?;
    Ok((people_to_reset, objects_to_reset))
}
