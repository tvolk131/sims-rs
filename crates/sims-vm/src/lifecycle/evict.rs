//! Evicting a family and bulldozing a lot.

use super::*;

/// Evicts the household occupying `house` back to the Family Bin (`0x42737e`
/// with `bulldoze = false`), refunding the exact depreciated lot, furniture,
/// and architecture value (`family.architecture_value`) into `family.budget`
/// and removing all people and removable furniture (`0x4354d5`).
pub fn evict(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
) -> Result<EvictReport, LifecycleError> {
    evict_fenced(install_root, store, neighborhood_id, house, None)
}

/// Evicts the household occupying `house` only if the store's neighborhood
/// still matches `expected_origin` `(instance_id, revision)` when provided.
pub fn evict_fenced(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
    expected_origin: Option<(u128, u64)>,
) -> Result<EvictReport, LifecycleError> {
    let (report, budget_after) = evict_or_bulldoze(
        install_root,
        store,
        neighborhood_id,
        house,
        false,
        expected_origin,
        false,
    )?;
    let family = report
        .evicted_family
        .ok_or(LifecycleError::LotUnoccupied { house })?;
    Ok(EvictReport {
        house,
        family,
        refund: report.refund,
        budget_after,
        removed_objects: report.removed_objects,
        remaining_objects_value: report.remaining_objects_value,
        remaining_architecture_value: report.remaining_architecture_value,
    })
}

/// Runs destination eviction cleanup (`"evict lot"` + valued object cleanup
/// without demolishing architecture) on `house`, succeeding even if the
/// visiting household's `secondary_house` was already cleared by an earlier
/// fenced `abort_active_trip_fenced` step.
pub fn clean_destination_fenced(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
    expected_origin: Option<(u128, u64)>,
) -> Result<BulldozeReport, LifecycleError> {
    Ok(evict_or_bulldoze(
        install_root,
        store,
        neighborhood_id,
        house,
        false,
        expected_origin,
        true,
    )?
    .0)
}

/// Bulldozes `house` (`0x42737e` with `bulldoze = true`), evicting any
/// occupying household first (with the exact same refund as [`evict`](fn@evict)), then
/// removing all remaining non-locked build objects, clearing all non-`0x20`
/// floors & walls on levels 1–2, clearing the pool array (`Arry #9`), and
/// deleting house-bound tombstone neighbor records.
pub fn bulldoze(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
) -> Result<BulldozeReport, LifecycleError> {
    bulldoze_fenced(install_root, store, neighborhood_id, house, None)
}

/// Bulldozes `house` only if the store's neighborhood still matches
/// `expected_origin` `(instance_id, revision)` when provided.
pub fn bulldoze_fenced(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
    expected_origin: Option<(u128, u64)>,
) -> Result<BulldozeReport, LifecycleError> {
    Ok(evict_or_bulldoze(
        install_root,
        store,
        neighborhood_id,
        house,
        true,
        expected_origin,
        true,
    )?
    .0)
}

fn evict_or_bulldoze(
    install_root: &Path,
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
    bulldoze: bool,
    expected_origin: Option<(u128, u64)>,
    allow_unoccupied: bool,
) -> Result<(BulldozeReport, i32), LifecycleError> {
    let snapshot = store
        .load_lot_snapshot(neighborhood_id, house)?
        .ok_or_else(|| LifecycleError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if let Some((expected_instance_id, expected_revision)) = expected_origin
        && (snapshot.neighborhood.instance_id != expected_instance_id
            || snapshot.neighborhood.revision != expected_revision)
    {
        return Err(LifecycleError::StaleNeighborhood {
            neighborhood: neighborhood_id.to_owned(),
            expected_revision,
            current_revision: snapshot.neighborhood.revision,
        });
    }
    if snapshot.saved_lot.is_none() && snapshot.base_house.is_none() {
        return Err(LifecycleError::HouseNotFound {
            neighborhood: neighborhood_id.to_owned(),
            house,
        });
    }
    let mut runtime = StoreRuntime::from_snapshot(
        install_root,
        snapshot.neighborhood,
        &snapshot.character_files,
    )?;
    let origin_instance_id = runtime.stored.instance_id;
    let origin_revision = runtime.stored.revision;
    let evicted = runtime
        .stored
        .family_in(house)
        .map(|(id, f)| (id, f.clone()));
    if evicted.is_none() && !bulldoze && !allow_unoccupied {
        return Err(LifecycleError::LotUnoccupied { house });
    }
    let saved_lot = snapshot.saved_lot;
    let base_house = snapshot.base_house;

    // Map loose `Characters` files to their catalog GUIDs before `runtime` is
    // consumed so bulldoze tombstone deletion (`0x426fcd` → `0x46b42a`) can
    // remove the deleted character's file from `NEIGHBORHOOD_CHARACTERS`.
    let mut char_file_by_guid: BTreeMap<u32, String> = BTreeMap::new();
    let mut guids_per_char_file: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
    if bulldoze
        && let Some(char_mount) = runtime
            .index
            .mounts
            .iter()
            .position(|m| m.path == Index::CHARACTERS)
    {
        for object in &runtime.catalog.objects {
            let Some(res) = runtime.index.resources.get(object.resource) else {
                continue;
            };
            if res.mount == char_mount && res.member.is_none() {
                let rel = res
                    .path
                    .strip_prefix(Path::new(Index::CHARACTERS))
                    .unwrap_or(&res.path)
                    .to_string_lossy()
                    .replace('\\', "/");
                char_file_by_guid.insert(object.guid, rel.clone());
                guids_per_char_file
                    .entry(rel)
                    .or_default()
                    .insert(object.guid);
            }
        }
    }

    // 0x4273d1: clear `family.house = 0` (or `secondary_house = 0` when the
    // family owns this lot as its secondary residence, `0x425d95`) BEFORE
    // loading the lot so the load selects no household and never runs a
    // pending move-in reset.
    let house_i32 = i32::try_from(house).map_err(|e| LifecycleError::Lot(e.to_string()))?;
    let mut cleared_secondary = false;
    if let Some((evicted_id, _)) = &evicted
        && let Some(fam) = runtime.stored.families.get_mut(evicted_id)
    {
        if fam.house == house_i32 {
            fam.house = 0;
        } else if fam.secondary_house() == house_i32 {
            fam.set_secondary_house(0);
            cleared_secondary = true;
        }
    }

    let mut stored = runtime.stored.clone();
    let tuning = runtime.tuning;
    let prices = LotPrices::load(&runtime.install, &runtime.surfaces);

    // Load the lot (from saved lot if present, else base HouseXX.iff).
    let mut lot = if let Some(saved_bytes) = saved_lot {
        boot_from_saved_lot(
            runtime,
            store.store_id(),
            neighborhood_id,
            house,
            &saved_bytes,
            &[],
            Frames::default(),
            None,
            false,
        )?
    } else {
        boot_from_base_house(
            runtime,
            store.store_id(),
            neighborhood_id,
            house,
            base_house.expect("checked above"),
            &[],
            Frames::default(),
            CrtRng::from_state(1),
            None,
            false,
            &BTreeSet::new(),
            None,
        )?
    };

    let interpreter = Interpreter {
        view_rotation: lot.view_rotation,
        view_centre: lot.view_centre,
        ..Interpreter::new(&lot.program, &lot.catalog, Stream::Global)
    };

    // Deselect any selected Sim and flush every person's persistent data first.
    if selected(&lot.world).is_some() {
        interpreter
            .select(&mut lot.world, None)
            .map_err(|e| LifecycleError::Lot(format!("deselecting Sim for evict: {e}")))?;
    }
    for person_id in lot.world.people.clone() {
        if lot
            .world
            .objects
            .get(&person_id)
            .is_some_and(|o| o.person.is_some())
        {
            let _ = people::save_to_record(&mut lot.world, person_id);
        }
    }

    // 0x427456..0x427462: set simulator funds to evicted family's budget before
    // broadcasting "evict lot".
    if let Some((_, ref family)) = evicted {
        lot.world
            .set_funds(family.budget)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
    }

    // 0x427495: broadcast "evict lot".
    let _ = broadcast_tree(&interpreter, &mut lot.world, "evict lot", 0)
        .map_err(|e| LifecycleError::Lot(format!("broadcasting \"evict lot\": {e}")))?;

    // 0x42749a..0x427536: remove all removable people first — including seated
    // residents and seated visitors whose chairs will be removed — so no
    // lingering seated person or route/use blocks furniture removal.
    let mut removed_objects = 0usize;
    let people_ids: Vec<u16> = lot.world.people.clone();
    for id in people_ids {
        if !lot.world.objects.contains_key(&id) || lot.world.indicators.contains(&id) {
            continue;
        }
        let mut removable =
            should_remove_on_evict_or_bulldoze(&interpreter, &mut lot.world, id, bulldoze);
        if !removable
            && let Ok(place) = crate::placement::capture(&mut lot.world, id)
            && let Some(mut container) = place.container
        {
            while let Ok(parent) = crate::placement::capture(&mut lot.world, container) {
                if let Some(next) = parent.container {
                    container = next;
                } else {
                    break;
                }
            }
            removable = should_remove_on_evict_or_bulldoze(
                &interpreter,
                &mut lot.world,
                container,
                bulldoze,
            );
        }
        if removable {
            remove_person_cleanly(&interpreter, &mut lot.world, id)?;
            removed_objects += 1;
        }
    }
    // Clear any remaining stale routes before object removal.
    for route in lot.world.routing.routes.values_mut() {
        route.contexts.clear();
    }

    // Walk every registered non-person object (including non-lead tiles of a
    // multi-tile group, matching `0x42749a..0x427528`), restarting the scan
    // after each removal since deleting a multi-tile group or container removes
    // multiple IDs at once.
    loop {
        let mut next_victim = None;
        for id in lot.world.order.clone() {
            if lot.world.indicators.contains(&id) || !lot.world.objects.contains_key(&id) {
                continue;
            }
            let in_container = crate::placement::capture(&mut lot.world, id)
                .map(|c| c.container.is_some())
                .unwrap_or(false);
            if !in_container
                && should_remove_on_evict_or_bulldoze(&interpreter, &mut lot.world, id, bulldoze)
            {
                next_victim = Some(id);
                break;
            }
        }
        let Some(victim) = next_victim else {
            break;
        };
        let count_before = lot.world.objects.len();
        interpreter
            .remove_now(&mut lot.world, victim)
            .map_err(|e| LifecycleError::Lot(format!("removing object {victim}: {e}")))?;
        removed_objects += count_before.saturating_sub(lot.world.objects.len());
    }
    // Discard any pending removal IDs queued during `"evict lot"` or object
    // removal (matching `cHouse::Load`'s `discard_removals`) without deleting
    // surviving lot fixtures, so recycled object IDs on future move-ins never
    // inherit stale `world.removals` entries.
    let _ = lot.world.discard_removals();

    // 0x427536..0x427616: on bulldoze, clear non-0x20 floors & walls on levels
    // 1 and 2 and reset the pool array (Arry #9) to 0xff.
    let mut cleared_tiles = 0usize;
    if bulldoze {
        cleared_tiles = clear_lot_architecture(&mut lot.world)?;
        lot.world
            .rebuild_rooms()
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        lot.world.mark_all_rooms();
    }

    // 0x42761d..0x427685: financial settlement & simulator reset.
    let funds_after_evict = lot.world.budget.funds;
    lot.world
        .set_funds(0)
        .map_err(|e| LifecycleError::Lot(e.to_string()))?;
    if let Some(g26) = lot.world.globals.get_mut(GLOBAL_26) {
        *g26 = 0;
    }
    reset_budget_history(&mut lot.world);
    reset_house_usage(&mut lot.world, tuning.layout_history_fill);

    // Clear family selection on the lot (house is now unoccupied).
    lot.world
        .select_family(
            0,
            i16::try_from(house).map_err(|e| LifecycleError::Lot(e.to_string()))?,
            0,
            None,
        )
        .map_err(|e| LifecycleError::Lot(e.to_string()))?;
    lot.load.family = 0;

    // 0x427697..0x4276ce → 0x426fcd: on bulldoze, remove home-bound tombstone
    // character records (word 67 == house, belonging to no family) AND delete
    // their character files (`0x46b42a`) so reloads never recreate them.
    let mut deleted_tombstones = 0usize;
    let mut removed_character_files: Vec<String> = Vec::new();
    if bulldoze {
        let member_guids: BTreeSet<u32> = stored
            .families
            .values()
            .flat_map(|f| f.members.iter().copied())
            .collect();
        let tombstones: Vec<(i16, u32)> = lot
            .world
            .neighbors
            .slots
            .iter()
            .flatten()
            .filter(|n| {
                let is_char = lot.program.characters.contains(&n.guid)
                    || lot.world.characters.made.contains_key(&n.guid);
                is_char
                    && !member_guids.contains(&n.guid)
                    && i32::from(n.data.get(PERSON_HOME).copied().unwrap_or(0)) == house_i32
            })
            .map(|n| (n.id, n.guid))
            .collect();
        let mut deleted_guids: BTreeSet<u32> = BTreeSet::new();
        if !tombstones.is_empty() {
            stored.deletion_epoch = stored.deletion_epoch.saturating_add(1);
        }
        let current_epoch = stored.deletion_epoch;
        for (id, guid) in tombstones {
            lot.world.neighbors.remove_record(id);
            lot.world.characters.made.remove(&guid);
            stored.made_characters.made.remove(&guid);
            stored.deleted_characters.insert(guid);
            stored.deleted_at_epoch.insert(guid, current_epoch);
            deleted_guids.insert(guid);
            deleted_tombstones += 1;
        }
        for guid in &deleted_guids {
            if let Some(rel) = char_file_by_guid.get(guid)
                && guids_per_char_file
                    .get(rel)
                    .is_some_and(|guids| guids.is_subset(&deleted_guids))
                && !removed_character_files.contains(rel)
            {
                removed_character_files.push(rel.clone());
            }
        }
    }

    // Refresh lot statistics (0x416085) so the cleared/bulldozed lot saves
    // accurate remaining `objects_value` and `architecture_value`.
    let _ = update_lot_values(&mut lot.world, &interpreter, &prices)?;
    let remaining_objects_value = lot.world.budget.objects_value;
    let remaining_architecture_value = lot.world.budget.architecture_value;

    // Update evicted family in `world.families` & `stored.families`:
    // 0x427674 (cFamily::GetNetWorth with house == 0) + 0x42767f (arch = 0).
    let mut refund = 0i32;
    let mut evicted_budget_after = 0i32;
    let evicted_family = evicted.as_ref().map(|(id, _)| *id);
    if let Some((family_id, _)) = evicted {
        if let Some(live_fam) = lot
            .world
            .families
            .iter_mut()
            .find(|f| f.id == i32::from(family_id))
            && !cleared_secondary
        {
            live_fam.house = 0;
        }
        if let Some(stored_fam) = stored.families.get_mut(&family_id) {
            if cleared_secondary {
                // `0x427920..0x427932`: returning a destination visitor clears both
                // `secondary_house` and family flag bit 3 (`0x8`) in both `stored`
                // and `lot.world.family_flags` so `write_back_world` preserves it.
                stored_fam.set_secondary_house(0);
                stored_fam.flags &= !FAMILY_FLAG_BIT_3;
                if let Some(wf) = lot.world.family_flags.get_mut(&i32::from(family_id)) {
                    *wf &= !FAMILY_FLAG_BIT_3;
                }
            } else {
                refund = stored_fam.architecture_value;
                stored_fam.budget = funds_after_evict.wrapping_add(refund);
                stored_fam.architecture_value = 0;
                stored_fam.house = 0;
                stored_fam.flags &= !(FAMILY_FLAG_BIT_3 | FAMILY_FLAG_NEW_MOVE_IN);
                if let Some(wf) = lot.world.family_flags.get_mut(&i32::from(family_id)) {
                    *wf &= !(FAMILY_FLAG_BIT_3 | FAMILY_FLAG_NEW_MOVE_IN);
                }
            }
            evicted_budget_after = stored_fam.budget;
        }
    }

    // Write back updated NBRS / NGBH / TATT / FAMI, delete removed tombstone
    // character files, and save the cleared lot atomically into REDB.
    // The lot's load deleted a family none of whose members had a record,
    // then made records for those whose definitions are registered. So this
    // asks before the write-back, and again after it for the rest.
    stored.remove_families_without_records();
    stored.write_back_world(&lot.world, house, 0, 0, None, tuning.friendship_threshold);
    stored.remove_families_without_records();
    let mut saved = lot
        .save()
        .map_err(|e| LifecycleError::Lot(format!("saving cleared lot {house}: {e}")))?;
    // A vacated lot asks for no trip and holds no deferred joiners.
    saved.drop_trip_request();
    saved.deferred_joiners = None;
    saved.deletion_epoch = stored.deletion_epoch;
    saved.family_flags = Some(saved.world.family_flags.clone());
    let lot_bytes = saved.encode();
    // A bulldozed lot's map thumbnail goes in the same transaction, so no
    // commit leaves a picture of a house that is gone.
    let expected = Some((origin_instance_id, origin_revision));
    let committed = if bulldoze {
        store.save_lot_and_neighborhood_removing_thumbnail_checked(
            neighborhood_id,
            house,
            expected,
            &lot_bytes,
            &stored,
            &removed_character_files,
        )?
    } else {
        store.save_lot_and_neighborhood_checked(
            neighborhood_id,
            house,
            expected,
            &lot_bytes,
            &stored,
            &removed_character_files,
        )?
    };
    match committed {
        Ok((_, _)) => {}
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
    }

    Ok((
        BulldozeReport {
            house,
            evicted_family,
            refund,
            removed_objects,
            cleared_tiles,
            deleted_tombstones,
            remaining_objects_value,
            remaining_architecture_value,
        },
        evicted_budget_after,
    ))
}

/// Evaluates `0x4274bd..0x427516` (`0x4354d5`, plus the bulldoze branch at
/// `0x4274c8..0x427514`) for one top-level object.
pub(super) fn should_remove_on_evict_or_bulldoze(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    id: u16,
    bulldoze: bool,
) -> bool {
    if interpreter.valued(world, id).unwrap_or(false) {
        return true;
    }
    if !bulldoze {
        return false;
    }
    let Some(obj) = world.objects.get(&id) else {
        return false;
    };
    let flags = obj.data.get(DATA_FLAGS).copied().unwrap_or(0);
    let position = obj.position;
    let on_lot = crate::placement::stands_on_lot(world, id).unwrap_or(false);
    if !on_lot {
        let words: [i16; DEFINITION_WORDS] = match interpreter.words(world, id) {
            Ok(w) => *w,
            Err(_) => return false,
        };
        // 0x4274e2..0x4274e7: off-lot objects check only `words[42] == 0`
        // (bypassing the `FLAG_NOT_VALUED` 0x10 check); global controllers stay
        // while stray off-lot non-controllers are removed.
        return words[DEF_GLOBAL_CONTROLLER] == 0;
    }
    if flags & FLAG_NOT_VALUED != 0 {
        return false;
    }
    let [a, b, level] = World::tile(position);
    let tile_flag =
        crate::placement::tile_flags(world, a, b, i32::from(level)).unwrap_or(TILE_LOCKED);
    tile_flag & TILE_LOCKED == 0
}

/// Clears all non-`0x20` floors & walls on levels 1 and 2 (`0x427536..0x427608`)
/// and fills the pool array (`Arry #9`, `0x461a34`) with `0xff`.
fn clear_lot_architecture(world: &mut World) -> Result<usize, LifecycleError> {
    let full = FULL_SIZE as usize;
    let active = usize::try_from(world.size).unwrap_or(0).min(full);
    if active <= 2 {
        return Ok(0);
    }
    let empty_wall = ExpandedWall {
        segments: 0,
        flags: 0,
        styles: [Some(0); 6],
        patterns: [0; 8],
    };
    let mut cleared = 0usize;
    for level in 0..2 {
        let Some(flags) = world
            .arrays
            .get(&TILE_FLAGS[level])
            .filter(|a| a.stride == 1 && a.data.len() == full * full)
            .map(|a| a.data.clone())
        else {
            continue;
        };
        let mut floors = world
            .arrays
            .get(&FLOORS[level])
            .filter(|a| a.stride == 2 && a.data.len() == full * full * 2)
            .map(|a| a.data.clone());
        let mut walls = world
            .arrays
            .get(&WALLS[level])
            .filter(|a| a.stride == WALL_CELL && a.data.len() == full * full * WALL_CELL)
            .map(|a| a.data.clone());
        for y in 1..(active - 1) {
            for x in 1..(active - 1) {
                let cell = x * full + y;
                if flags[cell] & TILE_LOCKED != 0 {
                    continue;
                }
                let mut touched = false;
                if let Some(ref mut floor_data) = floors {
                    let at = cell * 2;
                    if floor_data[at] != 0 || floor_data[at + 1] != 0 {
                        floor_data[at] = 0;
                        floor_data[at + 1] = 0;
                        touched = true;
                    }
                }
                if let Some(ref mut wall_data) = walls {
                    let current = ExpandedWall::get(wall_data, active, x, y);
                    // 0x4275cb calls 0x4797e2 unconditionally on every non-0x20 tile.
                    let _ = empty_wall.put(wall_data, active, x, y);
                    if current.segments != 0 {
                        touched = true;
                    }
                }
                if touched {
                    cleared += 1;
                }
            }
        }
        if let Some(floor_data) = floors
            && let Some(array) = world.arrays.get_mut(&FLOORS[level])
        {
            array.data = floor_data;
        }
        if let Some(wall_data) = walls
            && let Some(array) = world.arrays.get_mut(&WALLS[level])
        {
            array.data = wall_data;
        }
    }
    // 0x478f42 → 0x461a34: reset pool array (Arry #9) to 0xff.
    if let Some(pool) = world.arrays.get_mut(&POOL_ARRAY) {
        pool.data.fill(0xff);
    }
    Ok(cleared)
}
