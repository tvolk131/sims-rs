//! Checking and applying terrain, water, pool and roof changes.

use super::*;

fn grass_regrowth_compatible(world: &World, idx: usize, expected: i8, cur: i8) -> bool {
    if cur == expected {
        return true;
    }
    // Natural `World::grow_grass` (0x47b3c8) monotonically raises Arry 6 toward
    // Arry 7 (`TARGET_GRASS_ARRAY`) when `g < target`. Accept any intermediate
    // regrowth value in `(expected, target]` so lawn regrowth never strands
    // Undo/Redo while out-of-band manual edits outside that interval still fail.
    if let Some(target_arr) = world
        .arrays
        .get(&TARGET_GRASS_ARRAY)
        .filter(|a| a.stride == 1)
        && let Some(&target_byte) = target_arr.data.get(idx)
    {
        let target = target_byte as i8;
        if expected < target && cur > expected && cur <= target {
            return true;
        }
    }
    false
}

fn terrain_diffs_match_inner(
    world: &World,
    height_changes: &[(usize, [u8; 4], [u8; 4])],
    grass_changes: &[(usize, i8, i8)],
    forward: bool,
    allow_grass_regrowth: bool,
) -> bool {
    if !height_changes.is_empty() {
        let Some(heights) = world.arrays.get(&HEIGHTS_ARRAY).filter(|a| a.stride == 4) else {
            return false;
        };
        for &(idx, before, after) in height_changes {
            let off = idx.saturating_mul(4);
            let expected = if forward { &before } else { &after };
            if heights.data.get(off..off + 4) != Some(expected.as_slice()) {
                return false;
            }
        }
    }
    if !grass_changes.is_empty() {
        let Some(grass) = world.arrays.get(&GRASS_ARRAY).filter(|a| a.stride == 1) else {
            return false;
        };
        for &(idx, before, after) in grass_changes {
            let expected = if forward { before } else { after };
            let Some(cur_byte) = grass.data.get(idx).copied() else {
                return false;
            };
            let cur = cur_byte as i8;
            if allow_grass_regrowth {
                if !grass_regrowth_compatible(world, idx, expected, cur) {
                    return false;
                }
            } else if cur != expected {
                return false;
            }
        }
    }
    true
}

pub(super) fn terrain_diffs_match(
    world: &World,
    height_changes: &[(usize, [u8; 4], [u8; 4])],
    grass_changes: &[(usize, i8, i8)],
    forward: bool,
) -> bool {
    terrain_diffs_match_inner(world, height_changes, grass_changes, forward, false)
}

pub(super) fn terrain_diffs_match_for_history(
    world: &World,
    height_changes: &[(usize, [u8; 4], [u8; 4])],
    grass_changes: &[(usize, i8, i8)],
    forward: bool,
) -> bool {
    terrain_diffs_match_inner(world, height_changes, grass_changes, forward, true)
}

fn touched_height_vertices(
    height_changes: &[(usize, [u8; 4], [u8; 4])],
) -> BTreeSet<(usize, usize)> {
    let mut touched = BTreeSet::new();
    for &(idx, before, after) in height_changes {
        let tx = idx / FULL_SIZE;
        let ty = idx % FULL_SIZE;
        // Corners: 0=(tx, ty+1), 1=(tx, ty), 2=(tx+1, ty), 3=(tx+1, ty+1)
        let corners = [(tx, ty + 1), (tx, ty), (tx + 1, ty), (tx + 1, ty + 1)];
        for (ci, v) in corners.into_iter().enumerate() {
            if before[ci] != after[ci] {
                touched.insert(v);
            }
        }
    }
    touched
}

/// Whether the vertices `height_changes` moves, or with no heights the
/// tiles `grass_changes` paints, accept the change. `bypass` passes the
/// lock: the placement bypass at a commit, and always for history
/// ([`Interpreter::history_land_checks`]).
pub(super) fn terrain_changes_allowed(
    world: &World,
    height_changes: &[(usize, [u8; 4], [u8; 4])],
    grass_changes: &[(usize, i8, i8)],
    bypass: bool,
) -> bool {
    if !height_changes.is_empty() {
        for (vx, vy) in touched_height_vertices(height_changes) {
            if !is_terrain_vertex_editable_inner(world, vx, vy, false, bypass) {
                return false;
            }
        }
    } else {
        for &(idx, _, _) in grass_changes {
            let tx = idx / FULL_SIZE;
            let ty = idx % FULL_SIZE;
            if !is_grass_tile_editable(world, tx, ty) {
                return false;
            }
        }
    }
    true
}

/// Whether the Water tiles that `water_changes` turns wet or dry, and the
/// basin vertices that `height_changes` moves, accept the change.
///
/// The tile tests take `checks`, whose lock History lifts
/// ([`Interpreter::history_land_checks`]). The vertex test is the port's
/// basin rule, since 1.91's Water edits no heights. A commit runs it with
/// the lock whatever the bypass, as the planner does, so a new basin never
/// moves a vertex beside a locked tile. History (`history`) lifts that lock
/// too: Undo and Redo only put back heights the entry itself moved.
pub(super) fn water_changes_allowed(
    world: &World,
    water_changes: &[(usize, u8, u8)],
    height_changes: &[(usize, [u8; 4], [u8; 4])],
    forward: bool,
    checks: LandChecks<'_>,
    history: bool,
) -> bool {
    for &(idx, before, after) in water_changes {
        let (src, dst) = if forward {
            (before, after)
        } else {
            (after, before)
        };
        let tx = idx / FULL_SIZE;
        let ty = idx % FULL_SIZE;
        if src >= 16 && dst < 16 && !tile_supports_water_paint(world, tx, ty, checks) {
            return false;
        }
        if src < 16 && dst >= 16 && !tile_supports_water_remove(world, tx, ty, checks) {
            return false;
        }
    }
    if !height_changes.is_empty() {
        for (vx, vy) in touched_height_vertices(height_changes) {
            if !is_terrain_vertex_editable_inner(world, vx, vy, true, history) {
                return false;
            }
        }
    }
    true
}

pub(super) fn pool_changes_allowed(
    world: &World,
    pool_changes: &[(usize, u8, u8)],
    forward: bool,
    checks: LandChecks<'_>,
) -> bool {
    let active = usize::try_from(world.size).unwrap_or(0);
    let mut becoming_dry = BTreeSet::new();
    let mut becoming_pool: BTreeMap<(usize, usize), u8> = BTreeMap::new();
    for &(idx, before, after) in pool_changes {
        let (src, dst) = if forward {
            (before, after)
        } else {
            (after, before)
        };
        let tx = idx / FULL_SIZE;
        let ty = idx % FULL_SIZE;
        if src < 16 && dst >= 16 {
            if !tile_supports_pool_demolish(world, tx, ty, checks) {
                return false;
            }
            becoming_dry.insert((tx, ty));
        } else if src >= 16 && dst < 16 {
            // A dig (or its Redo) refuses objects; the Undo of a removal
            // restores the pool under the objects the removal left.
            let open = if forward {
                tile_supports_pool_dig(world, tx, ty, checks)
            } else {
                pool_restore_open(world, tx, ty, checks)
            };
            if !open {
                return false;
            }
            let Some(elev) = tile_flat_elevation(world, tx, ty) else {
                return false;
            };
            becoming_pool.insert((tx, ty), elev);
        }
    }
    // Each connected component of tiles becoming pool must share a single flat
    // elevation internally and with any adjacent surviving pool tile (allowing
    // Undo of a drag that demolished multiple disconnected pools at distinct
    // elevations).
    for (&(tx, ty), &elev) in &becoming_pool {
        for (nx, ny) in [
            (tx.checked_sub(1), Some(ty)),
            ((tx + 1 < active).then_some(tx + 1), Some(ty)),
            (Some(tx), ty.checked_sub(1)),
            (Some(tx), (ty + 1 < active).then_some(ty + 1)),
        ] {
            let (Some(nx), Some(ny)) = (nx, ny) else {
                continue;
            };
            if let Some(&other_elev) = becoming_pool.get(&(nx, ny)) {
                if other_elev != elev {
                    return false;
                }
            } else if !becoming_dry.contains(&(nx, ny))
                && is_pool_tile(world, nx, ny)
                && tile_flat_elevation(world, nx, ny) != Some(elev)
            {
                return false;
            }
        }
    }
    true
}

pub(super) fn apply_terrain_diffs(
    world: &mut World,
    height_changes: &[(usize, [u8; 4], [u8; 4])],
    grass_changes: &[(usize, i8, i8)],
    forward: bool,
) -> Result<(), Fault> {
    if !height_changes.is_empty() {
        let heights = world.arrays.get_mut(&HEIGHTS_ARRAY).ok_or_else(|| Fault {
            object: 0,
            at: None,
            trap: Trap::invalid("missing terrain heights array".into()),
        })?;
        for &(idx, before, after) in height_changes {
            let off = idx * 4;
            let bytes = if forward { &after } else { &before };
            if let Some(dst) = heights.data.get_mut(off..off + 4) {
                dst.copy_from_slice(bytes);
            }
        }
    }
    if !grass_changes.is_empty() {
        let grass = world.arrays.get_mut(&GRASS_ARRAY).ok_or_else(|| Fault {
            object: 0,
            at: None,
            trap: Trap::invalid("missing grass array".into()),
        })?;
        for &(idx, before, after) in grass_changes {
            let val = if forward { after as u8 } else { before as u8 };
            if let Some(dst) = grass.data.get_mut(idx) {
                *dst = val;
            }
        }
    }
    Ok(())
}

pub(super) fn byte_array_diffs_match(
    world: &World,
    array_id: u16,
    changes: &[(usize, u8, u8)],
    created_array: bool,
    forward: bool,
) -> bool {
    if changes.is_empty() {
        return true;
    }
    let active = usize::try_from(world.size).unwrap_or(0).min(FULL_SIZE);
    let mut change_map: BTreeMap<usize, u8> = BTreeMap::new();
    for &(idx, before, after) in changes {
        let dst = if forward { after } else { before };
        change_map.insert(idx, dst);
    }

    let existing_data: Option<&[u8]> = if forward && created_array {
        if world.arrays.contains_key(&array_id) {
            return false;
        }
        if !changes.iter().all(|&(_, before, _)| before == 0xff) {
            return false;
        }
        None
    } else {
        let Some(arr) = world
            .arrays
            .get(&array_id)
            .filter(|a| a.stride == 1 && a.data.len() == FULL_SIZE * FULL_SIZE)
        else {
            return false;
        };
        for &(idx, before, after) in changes {
            let expected = if forward { before } else { after };
            if arr.data.get(idx).copied() != Some(expected) {
                return false;
            }
        }
        // When undoing an entry that created the array, verify untouched cells
        // still hold the initial dry `0xff` value so Undo never deletes
        // independent edits or `0x10` sentinels elsewhere in the array.
        if !forward && created_array {
            for (idx, &val) in arr.data.iter().enumerate() {
                if !change_map.contains_key(&idx) && val != 0xff {
                    return false;
                }
            }
        }
        Some(&arr.data)
    };

    // Validate resulting 4-bit connectivity masks on all changed present tiles
    // and on all cardinal neighbors of presence-toggled tiles (so stale
    // adjacent plans cannot commit disconnected masks, while fresh edits that
    // repair an existing stale mask still succeed).
    let live_byte = |idx: usize| -> u8 { existing_data.map_or(0xff, |d| d[idx]) };
    let next_byte = |idx: usize| -> u8 {
        change_map
            .get(&idx)
            .copied()
            .unwrap_or_else(|| live_byte(idx))
    };
    let expected_mask = |tx: usize, ty: usize| -> u8 {
        let mut m = 0u8;
        if ty > 0 && next_byte(cell_index(tx, ty - 1)) < 16 {
            m |= 0x01;
        }
        if tx > 0 && next_byte(cell_index(tx - 1, ty)) < 16 {
            m |= 0x02;
        }
        if ty + 1 < active && next_byte(cell_index(tx, ty + 1)) < 16 {
            m |= 0x04;
        }
        if tx + 1 < active && next_byte(cell_index(tx + 1, ty)) < 16 {
            m |= 0x08;
        }
        m
    };
    for &(idx, before, after) in changes {
        let (src, dst) = if forward {
            (before, after)
        } else {
            (after, before)
        };
        let tx = idx / FULL_SIZE;
        let ty = idx % FULL_SIZE;
        if tx >= active || ty >= active {
            continue;
        }
        if dst < 16 && dst != expected_mask(tx, ty) {
            return false;
        }
        if (src < 16) != (dst < 16) {
            for (nx, ny) in [
                (tx.checked_sub(1), Some(ty)),
                ((tx + 1 < active).then_some(tx + 1), Some(ty)),
                (Some(tx), ty.checked_sub(1)),
                (Some(tx), (ty + 1 < active).then_some(ty + 1)),
            ] {
                let (Some(nx), Some(ny)) = (nx, ny) else {
                    continue;
                };
                let nidx = cell_index(nx, ny);
                let n_after = next_byte(nidx);
                if n_after < 16 && n_after != expected_mask(nx, ny) {
                    return false;
                }
            }
        }
    }
    true
}

pub(super) fn apply_byte_array_diffs(
    world: &mut World,
    array_id: u16,
    changes: &[(usize, u8, u8)],
    created_array: bool,
    forward: bool,
) -> Result<(), Fault> {
    if changes.is_empty() {
        return Ok(());
    }
    if forward && created_array && !world.arrays.contains_key(&array_id) {
        world.arrays.insert(
            array_id,
            Array {
                width: FULL_SIZE,
                height: FULL_SIZE,
                stride: 1,
                encoding: 0,
                data: vec![0xff; FULL_SIZE * FULL_SIZE],
            },
        );
    }
    if !forward && created_array {
        world.arrays.remove(&array_id);
        return Ok(());
    }
    let arr = world.arrays.get_mut(&array_id).ok_or_else(|| Fault {
        object: 0,
        at: None,
        trap: Trap::invalid(format!("missing lot array {array_id}")),
    })?;
    for &(idx, before, after) in changes {
        let val = if forward { after } else { before };
        if let Some(dst) = arr.data.get_mut(idx) {
            *dst = val;
        }
    }
    Ok(())
}

pub(super) fn roof_meta_matches(world: &World, expected: Option<&[u8]>) -> bool {
    let current = world
        .arrays
        .get(&ROOF_META_ARRAY)
        .map(|a| a.data.as_slice());
    current == expected
}

pub(super) fn apply_roof_meta_raw(world: &mut World, bytes: Option<&[u8]>) {
    match bytes {
        Some(raw) => {
            world.arrays.insert(
                ROOF_META_ARRAY,
                Array {
                    width: 1,
                    height: 1,
                    stride: raw.len(),
                    encoding: 0,
                    data: raw.to_vec(),
                },
            );
        }
        None => {
            world.arrays.remove(&ROOF_META_ARRAY);
        }
    }
}
