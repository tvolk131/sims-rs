//! Committing wall, floor and wallpaper plans.

use super::*;

/// Verifies that every cell in `wall_changes` and `floor_changes` currently
/// matches its expected pre-state (`before` when `forward == true`, `after`
/// when `forward == false`), rejecting stale or cross-lot plans.
pub(super) fn cell_diffs_match(
    world: &World,
    level: u8,
    wall_changes: &[(usize, [u8; WALL_CELL], [u8; WALL_CELL])],
    floor_changes: &[(usize, u16, u16)],
    forward: bool,
) -> bool {
    if !(1..=2).contains(&level) {
        return false;
    }
    let level_idx = usize::from(level - 1);
    if !wall_changes.is_empty() {
        let Some(walls) = world.arrays.get(&WALLS[level_idx]) else {
            return false;
        };
        if walls.stride != WALL_CELL {
            return false;
        }
        for &(idx, before, after) in wall_changes {
            let off = idx.saturating_mul(WALL_CELL);
            let expected = if forward { &before } else { &after };
            if walls.data.get(off..off + WALL_CELL) != Some(expected.as_slice()) {
                return false;
            }
        }
    }
    if !floor_changes.is_empty() {
        let Some(floors) = world.arrays.get(&FLOORS[level_idx]) else {
            return false;
        };
        if floors.stride != 2 {
            return false;
        }
        for &(idx, before, after) in floor_changes {
            let off = idx.saturating_mul(2);
            let expected = if forward { before } else { after };
            if floors.data.get(off..off + 2) != Some(expected.to_le_bytes().as_slice()) {
                return false;
            }
        }
    }
    true
}

/// Applies raw sparse wall and floor cell diffs to `world`.
pub(super) fn apply_cell_diffs(
    world: &mut World,
    level: u8,
    wall_changes: &[(usize, [u8; WALL_CELL], [u8; WALL_CELL])],
    floor_changes: &[(usize, u16, u16)],
    forward: bool,
) -> Result<(), Fault> {
    if !(1..=2).contains(&level) {
        return Err(Fault {
            object: 0,
            at: None,
            trap: Trap::invalid(format!("invalid build level {level}")),
        });
    }
    let level_idx = usize::from(level - 1);
    if !wall_changes.is_empty() {
        let walls = world
            .arrays
            .get_mut(&WALLS[level_idx])
            .ok_or_else(|| Fault {
                object: 0,
                at: None,
                trap: Trap::invalid("missing wall array".into()),
            })?;
        for &(idx, before, after) in wall_changes {
            let off = idx * WALL_CELL;
            let bytes = if forward { &after } else { &before };
            if let Some(dst) = walls.data.get_mut(off..off + WALL_CELL) {
                dst.copy_from_slice(bytes);
            }
        }
    }
    if !floor_changes.is_empty() {
        let floors = world
            .arrays
            .get_mut(&FLOORS[level_idx])
            .ok_or_else(|| Fault {
                object: 0,
                at: None,
                trap: Trap::invalid("missing floor array".into()),
            })?;
        for &(idx, before, after) in floor_changes {
            let off = idx * 2;
            let val = if forward { after } else { before };
            if let Some(dst) = floors.data.get_mut(off..off + 2) {
                dst.copy_from_slice(&val.to_le_bytes());
            }
        }
    }
    Ok(())
}

impl Interpreter<'_> {
    /// Commits a planned wall build or demolition to `world`, updating rooms,
    /// wall-mounted objects (detaching them for Undo), and Architecture funds.
    /// The commit runs on a copy of `world`, published only when it
    /// succeeds: a portal sale that refuses or faults part-way leaves
    /// `world` as it was.
    pub fn build_commit_wall(
        &self,
        world: &mut World,
        plan: &WallPlan,
    ) -> Result<Option<BuildHistory>, Fault> {
        let mut staged = world.clone();
        let entry = self.build_commit_wall_staged(&mut staged, plan)?;
        if entry.is_some() {
            *world = staged;
        }
        Ok(entry)
    }

    fn build_commit_wall_staged(
        &self,
        world: &mut World,
        plan: &WallPlan,
    ) -> Result<Option<BuildHistory>, Fault> {
        if !plan.valid
            || !plan.affordable
            || !(1..=2).contains(&plan.level)
            || (plan.net_cost > 0 && plan.net_cost > available_funds(world))
            || !cell_diffs_match(
                world,
                plan.level,
                &plan.wall_changes,
                &plan.floor_changes,
                true,
            )
        {
            return Ok(None);
        }
        // Re-validate live buildability, support, and object rules for every
        // tile gaining OR losing an owned wall segment (`WEST`, `NORTH`,
        // `DESCENDING`, `ASCENDING`), rejecting stale plans whose support,
        // locks, terrain, or objects changed since planning.
        let mut demolished_tiles = BTreeSet::new();
        for &(idx, before, after) in &plan.wall_changes {
            let x = idx / FULL_SIZE;
            let y = idx % FULL_SIZE;
            let added = (after[0] & !before[0])
                & (WALL_WEST | WALL_NORTH | WALL_DESCENDING | WALL_ASCENDING);
            let removed = (before[0] & !after[0])
                & (WALL_WEST | WALL_NORTH | WALL_DESCENDING | WALL_ASCENDING);
            for bit in [WALL_WEST, WALL_NORTH, WALL_DESCENDING, WALL_ASCENDING] {
                if (added & bit) != 0 {
                    let style_id = if bit == WALL_WEST {
                        u16::from_le_bytes([after[2], after[3]])
                    } else {
                        u16::from_le_bytes([after[4], after[5]])
                    };
                    let seg = WallSegment {
                        tile: [x as u8, y as u8],
                        bit,
                    };
                    if !tile_supports_wall_segment(world, seg, plan.level, style_id) {
                        return Ok(None);
                    }
                    if matches!(bit, WALL_DESCENDING | WALL_ASCENDING) {
                        if tile_has_blocking_object(world, Some(self.catalog), seg.tile, plan.level)
                        {
                            return Ok(None);
                        }
                    } else if cardinal_wall_blocked_by_objects(world, seg, plan.level) {
                        return Ok(None);
                    }
                }
                if (removed & bit) != 0 {
                    if !is_buildable_tile(world, x, y, plan.level) {
                        return Ok(None);
                    }
                    let seg = WallSegment {
                        tile: [x as u8, y as u8],
                        bit,
                    };
                    if matches!(bit, WALL_WEST | WALL_NORTH) {
                        let neighbor_locked = match bit {
                            WALL_WEST => x > 0 && is_locked_tile(world, x - 1, y),
                            WALL_NORTH => y > 0 && is_locked_tile(world, x, y - 1),
                            _ => false,
                        };
                        if neighbor_locked
                            || cardinal_wall_demolish_blocked_by_objects(
                                world,
                                Some(self.catalog),
                                seg,
                                plan.level,
                                plan.view_rotation,
                            )
                        {
                            return Ok(None);
                        }
                        // Native `0x49511f..0x49512d`: every portal on the tile
                        // that owns the segment in the camera's frame
                        // (`0x4950d9`) must pass live `can_delete` before
                        // demolition.
                        let Some((owner, _)) = camera_face(seg.tile, bit, plan.view_rotation)
                        else {
                            return Ok(None);
                        };
                        let [ox, oy] = owner.map(usize::from);
                        for pid in tile_objects(world, ox, oy, plan.level) {
                            if world.objects.get(&pid).is_some_and(|obj| {
                                object_definition_type(world, Some(self.catalog), obj) == Some(8)
                            }) && !self.can_delete(world, pid)?
                            {
                                return Ok(None);
                            }
                        }
                    }
                    demolished_tiles.insert([x as u8, y as u8]);
                    if bit == WALL_WEST && x > 0 {
                        demolished_tiles.insert([(x - 1) as u8, y as u8]);
                    } else if bit == WALL_NORTH && y > 0 {
                        demolished_tiles.insert([x as u8, (y - 1) as u8]);
                    }
                }
            }
        }
        // Find the doors and windows the plan sells again on the live lot,
        // from the segments that sold them, and require the same ones in
        // the same order, so a stale plan cannot sell one that has since
        // moved to another wall. A portal placed on a demolished segment
        // since changes its cell, which `cell_diffs_match` refuses.
        let live_removed: Vec<u16> = plan
            .sold_segments
            .iter()
            .filter_map(|&(tile, bit)| {
                wall_tool_portal(
                    world,
                    Some(self.catalog),
                    tile,
                    bit,
                    plan.level,
                    plan.view_rotation,
                )
            })
            .collect();
        if live_removed != plan.removed_objects {
            return Ok(None);
        }
        // Sell the doors and windows on demolished or built-over segments,
        // in drag order. The sale (`0x496f84`) takes the portal off and
        // deletes it without Buy Mode's pick-up or delete checks: only
        // demolition asks `CanDelete`, of the owning tile's portals
        // (`0x495128`, above). The wall tool sells each for 80 %
        // of its value whatever its build list, folded into the segment's
        // cost (`0x4960dc` / `0x496050` → `0x496f84`, `0x49622d`); the
        // sale's record keeps price 0 ([`Self::wall_sell`]), so the wall's
        // cost carries the refund through Undo and Redo. The value is read
        // before anything else touches the portal (`0x49707a`).
        let mut removed_objects = Vec::new();
        let mut net_cost = plan.net_cost;
        for &obj_id in &plan.removed_objects {
            if !world.objects.contains_key(&obj_id) {
                continue;
            }
            let value = self.resale_value(world, obj_id)?;
            let Some(cursor) = self.wall_tool_pick_up(world, obj_id)? else {
                return Ok(None);
            };
            let Some((sold_opt, refund)) = self.wall_sell(world, &cursor, value)? else {
                return Ok(None);
            };
            net_cost = net_cost.wrapping_sub(refund);
            if let Some(sold) = sold_opt {
                removed_objects.push(sold);
            }
        }
        apply_cell_diffs(
            world,
            plan.level,
            &plan.wall_changes,
            &plan.floor_changes,
            true,
        )?;
        self.rebuild_architecture_rooms(world)?;
        if net_cost != 0 {
            spend(world, ARCHITECTURE_BUDGET, net_cost).map_err(|trap| Fault {
                object: 0,
                at: None,
                trap,
            })?;
        }
        Ok(Some(BuildHistory::Wall {
            level: plan.level,
            wall_changes: plan.wall_changes.clone(),
            floor_changes: plan.floor_changes.clone(),
            net_cost,
            removed_objects,
        }))
    }

    /// Commits a planned floor edit to `world` and charges/refunds Architecture.
    pub fn build_commit_floor(
        &self,
        world: &mut World,
        plan: &FloorPlan,
    ) -> Result<Option<BuildHistory>, Fault> {
        if !plan.valid
            || !plan.affordable
            || !(1..=2).contains(&plan.level)
            || (plan.net_cost > 0 && plan.net_cost > available_funds(world))
            || !cell_diffs_match(
                world,
                plan.level,
                &plan.wall_changes,
                &plan.floor_changes,
                true,
            )
        {
            return Ok(None);
        }
        // Re-validate live buildability/support for every tile gaining or
        // changing to a non-empty floor (rejecting stale plans after support
        // below was removed, while always allowing full or half-tile removals).
        let level_idx = usize::from(plan.level - 1);
        let floor_after_map: BTreeMap<usize, (u16, u16)> = plan
            .floor_changes
            .iter()
            .map(|&(idx, before, after)| (idx, (before, after)))
            .collect();
        let wall_after_map: BTreeMap<usize, ([u8; WALL_CELL], [u8; WALL_CELL])> = plan
            .wall_changes
            .iter()
            .map(|&(idx, before, after)| (idx, (before, after)))
            .collect();
        let mut checked_tiles = BTreeSet::new();
        for &(idx, _, _) in &plan.floor_changes {
            checked_tiles.insert(idx);
        }
        for &(idx, _, _) in &plan.wall_changes {
            checked_tiles.insert(idx);
        }
        for idx in checked_tiles {
            let cur_floor = world
                .arrays
                .get(&FLOORS[level_idx])
                .and_then(|f| f.data.get(idx * 2..idx * 2 + 2))
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .unwrap_or(0);
            let (before_floor, after_floor) = floor_after_map
                .get(&idx)
                .copied()
                .unwrap_or((cur_floor, cur_floor));
            let laying = if after_floor == 0 {
                false
            } else if after_floor == SPLIT_FLOOR_ID {
                let (before_w, after_w) = wall_after_map.get(&idx).copied().unwrap_or_else(|| {
                    let mut raw = [0u8; WALL_CELL];
                    if let Some(s) = world
                        .arrays
                        .get(&WALLS[level_idx])
                        .and_then(|w| w.data.get(idx * WALL_CELL..idx * WALL_CELL + WALL_CELL))
                    {
                        raw.copy_from_slice(s);
                    }
                    (raw, raw)
                });
                let (bh0, bh1) = if before_floor == SPLIT_FLOOR_ID {
                    (
                        u16::from_le_bytes([before_w[2], before_w[3]]),
                        u16::from_le_bytes([before_w[6], before_w[7]]),
                    )
                } else {
                    (before_floor, before_floor)
                };
                let ah0 = u16::from_le_bytes([after_w[2], after_w[3]]);
                let ah1 = u16::from_le_bytes([after_w[6], after_w[7]]);
                (ah0 != bh0 && ah0 != 0) || (ah1 != bh1 && ah1 != 0)
            } else {
                after_floor != before_floor
            };
            let x = idx / FULL_SIZE;
            let y = idx % FULL_SIZE;
            let segs = world
                .arrays
                .get(&WALLS[level_idx])
                .and_then(|w| w.data.get(idx * WALL_CELL))
                .copied()
                .unwrap_or(0);
            let is_diag = (segs & (WALL_DESCENDING | WALL_ASCENDING)) != 0;
            // Native `cNewFloorTool` (`0x488d18`) checks `CanLayFloor` on every
            // path (lay, whole remove, split lay, split remove), and whole-tile
            // removal additionally checks `CanRemoveFloor` (`0x489007`).
            if !tile_supports_build(world, x, y, plan.level)
                || !tile_objects_allow_floor_lay(world, x, y, plan.level)
            {
                return Ok(None);
            }
            if !laying && !is_diag && !tile_objects_allow_floor_remove(world, x, y, plan.level) {
                return Ok(None);
            }
        }
        if plan.net_cost != 0 {
            spend(world, ARCHITECTURE_BUDGET, plan.net_cost).map_err(|trap| Fault {
                object: 0,
                at: None,
                trap,
            })?;
        }
        apply_cell_diffs(
            world,
            plan.level,
            &plan.wall_changes,
            &plan.floor_changes,
            true,
        )?;
        if plan.level == 2 {
            self.rebuild_architecture_rooms(world)?;
        }
        Ok(Some(BuildHistory::Floor {
            level: plan.level,
            floor_changes: plan.floor_changes.clone(),
            wall_changes: plan.wall_changes.clone(),
            net_cost: plan.net_cost,
        }))
    }

    /// Commits a planned wallpaper edit to `world` and charges/refunds Architecture.
    pub fn build_commit_wallpaper(
        &self,
        world: &mut World,
        plan: &WallpaperPlan,
    ) -> Result<Option<BuildHistory>, Fault> {
        if !plan.valid
            || !plan.affordable
            || !(1..=2).contains(&plan.level)
            || (plan.net_cost > 0 && plan.net_cost > available_funds(world))
            || !cell_diffs_match(world, plan.level, &plan.wall_changes, &[], true)
        {
            return Ok(None);
        }
        for &(idx, _, _) in &plan.wall_changes {
            let x = idx / FULL_SIZE;
            let y = idx % FULL_SIZE;
            if !is_buildable_tile(world, x, y, plan.level) {
                return Ok(None);
            }
        }
        if plan.net_cost != 0 {
            spend(world, ARCHITECTURE_BUDGET, plan.net_cost).map_err(|trap| Fault {
                object: 0,
                at: None,
                trap,
            })?;
        }
        apply_cell_diffs(world, plan.level, &plan.wall_changes, &[], true)?;
        Ok(Some(BuildHistory::Wallpaper {
            level: plan.level,
            wall_changes: plan.wall_changes.clone(),
            net_cost: plan.net_cost,
        }))
    }
}
