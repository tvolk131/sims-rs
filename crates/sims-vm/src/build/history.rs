//! Build Mode Undo and Redo.

use super::*;

/// The segment bits of a wall cell's first byte.
const WALL_SEGMENTS: u8 = WALL_WEST | WALL_NORTH | WALL_DESCENDING | WALL_ASCENDING;

/// A wall drag that took a segment away demolished: the wall tool's sales
/// then file their records with those undone after the walls and redone
/// before them (`0x4970d2`).
pub(super) fn demolishes(wall_changes: &[(usize, [u8; WALL_CELL], [u8; WALL_CELL])]) -> bool {
    wall_changes
        .iter()
        .any(|(_, before, after)| before[0] & !after[0] & WALL_SEGMENTS != 0)
}

/// The level's wall cells as they stand; the entry's level and array were
/// checked by [`cell_diffs_match`].
fn wall_cells(world: &World, level: u8) -> Vec<u8> {
    world
        .arrays
        .get(&WALLS[usize::from(level - 1)])
        .map(|array| array.data.clone())
        .unwrap_or_default()
}

/// The wall tool's snapshot of the level: the cells as they stand, with
/// the entry's own cells from `before` (Undo) or `after` (Redo).
fn wall_snapshot(
    world: &World,
    level: u8,
    wall_changes: &[(usize, [u8; WALL_CELL], [u8; WALL_CELL])],
    forward: bool,
) -> Vec<u8> {
    let mut cells = wall_cells(world, level);
    for (idx, before, after) in wall_changes {
        let at = idx * WALL_CELL;
        if let Some(cell) = cells.get_mut(at..at + WALL_CELL) {
            cell.copy_from_slice(if forward { after } else { before });
        }
    }
    cells
}

/// Writes the snapshot over the level's walls, every cell that differs
/// (Undo `0x493f2d..0x493f65`, Redo `0x494168..0x4941a0`), and returns the
/// walls as they stood, which the tool keeps as its snapshot in turn.
fn swap_walls(world: &mut World, level: u8, snapshot: &[u8]) -> Vec<u8> {
    match world.arrays.get_mut(&WALLS[usize::from(level - 1)]) {
        Some(array) if array.data.len() == snapshot.len() => {
            std::mem::replace(&mut array.data, snapshot.to_vec())
        }
        _ => Vec::new(),
    }
}

/// Records the swap in the entry: each cell's `before` from `undone` and
/// `after` from `done`, the entry's own cells first, in their order, then
/// any other cell the sales' puts or take-offs changed.
fn record_swap(
    wall_changes: &mut Vec<(usize, [u8; WALL_CELL], [u8; WALL_CELL])>,
    undone: &[u8],
    done: &[u8],
) {
    let cell = |cells: &[u8], idx: usize| -> Option<[u8; WALL_CELL]> {
        cells
            .get(idx * WALL_CELL..(idx + 1) * WALL_CELL)?
            .try_into()
            .ok()
    };
    for (idx, before, after) in wall_changes.iter_mut() {
        if let (Some(b), Some(a)) = (cell(undone, *idx), cell(done, *idx)) {
            (*before, *after) = (b, a);
        }
    }
    let known: BTreeSet<usize> = wall_changes.iter().map(|&(idx, _, _)| idx).collect();
    for idx in 0..undone.len().min(done.len()) / WALL_CELL {
        if known.contains(&idx) {
            continue;
        }
        if let (Some(b), Some(a)) = (cell(undone, idx), cell(done, idx))
            && b != a
        {
            wall_changes.push((idx, b, a));
        }
    }
}

/// Runs one history replay on a copy of the world, which takes the
/// world's place only if the replay goes through: a refusal (`Ok(false)`)
/// or a fault part way leaves the world as it was, whatever the replay
/// had already written. The wall tool's build-over portals, for one, go
/// back one by one before the next may refuse.
fn staged_replay(
    world: &mut World,
    replay: impl FnOnce(&mut World) -> Result<bool, Fault>,
) -> Result<bool, Fault> {
    let mut staged = world.clone();
    let done = replay(&mut staged)?;
    if done {
        *world = staged;
    }
    Ok(done)
}

impl Interpreter<'_> {
    /// Undoes one committed [`BuildHistory`] entry (`0x493e5f`, `0x4881e6`,
    /// `0x493547`, `0x492217`, `0x48f2a7`, `0x497a4b`). Returns `Ok(false)`
    /// if the world no longer holds what the entry left, or one of the
    /// port's guards refuses. A refusal or a fault leaves `world` and
    /// `entry` as they were (`staged_replay`).
    ///
    /// No kind tests the funds: 1.91's undoables move their cost through
    /// the tool (`0x4929e7`, `0x4929f1`) and spend it (`0x4929fb` →
    /// `0x46d91c`), and none calls the tools' affordability test
    /// (`0x4929b8`) or reads the funds (`0x46d8c9`). So an Undo that takes
    /// back a refund may take the household below zero, as a Buy Mode Sell's
    /// Undo does ([`Self::buy_undo_purchase`]).
    pub fn build_undo_entry(
        &self,
        world: &mut World,
        entry: &mut BuildHistory,
    ) -> Result<bool, Fault> {
        staged_replay(world, |world| self.undo_entry_in(world, entry))
    }

    /// Redoes one undone [`BuildHistory`] entry (`0x49409a`, `0x488230`,
    /// `0x49359c`, `0x492241`, `0x48f36c`, `0x497ae2`). Returns `Ok(false)`
    /// as [`Self::build_undo_entry`] does, and like it never tests the
    /// funds: a Redo charges its cost even past zero.
    pub fn build_redo_entry(
        &self,
        world: &mut World,
        entry: &mut BuildHistory,
    ) -> Result<bool, Fault> {
        staged_replay(world, |world| self.redo_entry_in(world, entry))
    }

    /// [`Self::build_undo_entry`] on the staged world.
    fn undo_entry_in(&self, world: &mut World, entry: &mut BuildHistory) -> Result<bool, Fault> {
        match entry {
            BuildHistory::Wall {
                level,
                wall_changes,
                floor_changes,
                net_cost,
                removed_objects,
            } => {
                if !cell_diffs_match(world, *level, wall_changes, floor_changes, false) {
                    return Ok(false);
                }
                // The wall tool's undo (`0x493e5f`) puts a build-over
                // drag's sales back first (`0x493e93` → `0x492f6e`), where
                // a refusal stops it, then writes back its snapshot of the
                // level, taken as the drag began (`0x494e7c..0x494ea1`),
                // then puts a demolition's sales back (`0x494088` →
                // `0x492f95`), whose refusal it ignores. The sale filed its
                // record by the tool's mode (`0x4970d2`).
                let demolished = demolishes(wall_changes);
                let snapshot = wall_snapshot(world, *level, wall_changes, false);
                // The records are staged with the world: a build-over
                // portal that refuses leaves every record as it was.
                let mut staged = removed_objects.clone();
                if !demolished {
                    // Each portal goes back onto the walls as they stand,
                    // which its take-off left plain; the snapshot, written
                    // next, wins over the styles its put gives them.
                    for purchase in staged.iter_mut().rev() {
                        if purchase.kind == BuyActionKind::Sell
                            && !purchase.placed
                            && !self.buy_undo_purchase(world, purchase)?
                        {
                            return Ok(false);
                        }
                    }
                }
                let redo = swap_walls(world, *level, &snapshot);
                apply_cell_diffs(world, *level, &[], floor_changes, false)?;
                self.rebuild_architecture_rooms(world)?;
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, -*net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                if demolished {
                    // Against the snapshot, whose sold segments the drag
                    // made plain (`0x49614e..0x49618e`); a tile it left
                    // alone keeps the style it had, which a group's wall
                    // test refuses (`0x46348b`). The first refusal ends the
                    // walk, the rest staying off the lot (`0x492fb0`).
                    for purchase in staged.iter_mut().rev() {
                        if purchase.kind == BuyActionKind::Sell
                            && !purchase.placed
                            && !self.buy_undo_purchase(world, purchase)?
                        {
                            break;
                        }
                    }
                }
                record_swap(wall_changes, &wall_cells(world, *level), &redo);
                *removed_objects = staged;
                Ok(true)
            }
            BuildHistory::Floor {
                level,
                floor_changes,
                wall_changes,
                net_cost,
            } => {
                if !cell_diffs_match(world, *level, wall_changes, floor_changes, false) {
                    return Ok(false);
                }
                apply_cell_diffs(world, *level, wall_changes, floor_changes, false)?;
                if *level == 2 {
                    self.rebuild_architecture_rooms(world)?;
                }
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, -*net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                Ok(true)
            }
            BuildHistory::Wallpaper {
                level,
                wall_changes,
                net_cost,
            } => {
                if !cell_diffs_match(world, *level, wall_changes, &[], false) {
                    return Ok(false);
                }
                apply_cell_diffs(world, *level, wall_changes, &[], false)?;
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, -*net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                Ok(true)
            }
            BuildHistory::Terrain {
                height_changes,
                grass_changes,
                net_cost,
            } => {
                if !terrain_diffs_match_for_history(world, height_changes, grass_changes, false)
                    || !terrain_changes_allowed(
                        world,
                        height_changes,
                        grass_changes,
                        self.history_land_checks().bypass,
                    )
                {
                    return Ok(false);
                }
                apply_terrain_diffs(world, height_changes, grass_changes, false)?;
                if !height_changes.is_empty() {
                    self.rebuild_architecture_rooms(world)?;
                    self.heights_changed(world)?;
                }
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, -*net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                Ok(true)
            }
            BuildHistory::Water {
                water_changes,
                height_changes,
                grass_changes,
                created_water_array,
                net_cost,
            } => {
                if !byte_array_diffs_match(
                    world,
                    WATER_ARRAY,
                    water_changes,
                    *created_water_array,
                    false,
                ) || !terrain_diffs_match_for_history(
                    world,
                    height_changes,
                    grass_changes,
                    false,
                ) || !water_changes_allowed(
                    world,
                    water_changes,
                    height_changes,
                    false,
                    self.history_land_checks(),
                    true,
                ) {
                    return Ok(false);
                }
                apply_byte_array_diffs(
                    world,
                    WATER_ARRAY,
                    water_changes,
                    *created_water_array,
                    false,
                )?;
                apply_terrain_diffs(world, height_changes, grass_changes, false)?;
                self.rebuild_architecture_rooms(world)?;
                if !height_changes.is_empty() {
                    self.heights_changed(world)?;
                }
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, -*net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                Ok(true)
            }
            BuildHistory::Pool {
                pool_changes,
                created_pool_array,
                net_cost,
            } => {
                if !byte_array_diffs_match(
                    world,
                    POOL_ARRAY,
                    pool_changes,
                    *created_pool_array,
                    false,
                ) || !pool_changes_allowed(
                    world,
                    pool_changes,
                    false,
                    self.history_land_checks(),
                ) {
                    return Ok(false);
                }
                apply_byte_array_diffs(
                    world,
                    POOL_ARRAY,
                    pool_changes,
                    *created_pool_array,
                    false,
                )?;
                self.rebuild_architecture_rooms(world)?;
                self.heights_changed(world)?;
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, -*net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                Ok(true)
            }
            BuildHistory::Roof {
                before_raw,
                after_raw,
            } => {
                if !roof_meta_matches(world, Some(after_raw.as_slice())) {
                    return Ok(false);
                }
                apply_roof_meta_raw(world, before_raw.as_deref());
                Ok(true)
            }
        }
    }

    /// [`Self::build_redo_entry`] on the staged world.
    fn redo_entry_in(&self, world: &mut World, entry: &mut BuildHistory) -> Result<bool, Fault> {
        match entry {
            BuildHistory::Wall {
                level,
                wall_changes,
                floor_changes,
                net_cost,
                removed_objects,
            } => {
                if !cell_diffs_match(world, *level, wall_changes, floor_changes, true) {
                    return Ok(false);
                }
                // The wall tool's redo (`0x49409a`) picks a demolition's
                // sales up again first (`0x4940ce` → `0x492fe0`), where a
                // refusal stops it, then swaps the snapshot back
                // (`0x494168..0x4941a0`), then picks a build-over's sales
                // up (`0x494270` → `0x492fbc`), whose refusal it ignores.
                let demolished = demolishes(wall_changes);
                let snapshot = wall_snapshot(world, *level, wall_changes, true);
                // Staged with the world, as for Undo: the wall's cost
                // refunds every portal, so a refusal must leave every
                // record still placed.
                let mut staged = removed_objects.clone();
                if demolished {
                    for purchase in staged.iter_mut() {
                        if purchase.kind == BuyActionKind::Sell
                            && purchase.placed
                            && !self.buy_redo_purchase(world, purchase)?
                        {
                            return Ok(false);
                        }
                    }
                }
                let undo = swap_walls(world, *level, &snapshot);
                apply_cell_diffs(world, *level, &[], floor_changes, true)?;
                self.rebuild_architecture_rooms(world)?;
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, *net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                if !demolished {
                    for purchase in staged.iter_mut() {
                        if purchase.kind == BuyActionKind::Sell
                            && purchase.placed
                            && !self.buy_redo_purchase(world, purchase)?
                        {
                            break;
                        }
                    }
                }
                record_swap(wall_changes, &undo, &wall_cells(world, *level));
                *removed_objects = staged;
                Ok(true)
            }
            BuildHistory::Floor {
                level,
                floor_changes,
                wall_changes,
                net_cost,
            } => {
                if !cell_diffs_match(world, *level, wall_changes, floor_changes, true) {
                    return Ok(false);
                }
                apply_cell_diffs(world, *level, wall_changes, floor_changes, true)?;
                if *level == 2 {
                    self.rebuild_architecture_rooms(world)?;
                }
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, *net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                Ok(true)
            }
            BuildHistory::Wallpaper {
                level,
                wall_changes,
                net_cost,
            } => {
                if !cell_diffs_match(world, *level, wall_changes, &[], true) {
                    return Ok(false);
                }
                apply_cell_diffs(world, *level, wall_changes, &[], true)?;
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, *net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                Ok(true)
            }
            BuildHistory::Terrain {
                height_changes,
                grass_changes,
                net_cost,
            } => {
                if !terrain_diffs_match_for_history(world, height_changes, grass_changes, true)
                    || !terrain_changes_allowed(
                        world,
                        height_changes,
                        grass_changes,
                        self.history_land_checks().bypass,
                    )
                {
                    return Ok(false);
                }
                apply_terrain_diffs(world, height_changes, grass_changes, true)?;
                if !height_changes.is_empty() {
                    self.rebuild_architecture_rooms(world)?;
                    self.heights_changed(world)?;
                }
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, *net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                Ok(true)
            }
            BuildHistory::Water {
                water_changes,
                height_changes,
                grass_changes,
                created_water_array,
                net_cost,
            } => {
                if !byte_array_diffs_match(
                    world,
                    WATER_ARRAY,
                    water_changes,
                    *created_water_array,
                    true,
                ) || !terrain_diffs_match_for_history(world, height_changes, grass_changes, true)
                    || !water_changes_allowed(
                        world,
                        water_changes,
                        height_changes,
                        true,
                        self.history_land_checks(),
                        true,
                    )
                {
                    return Ok(false);
                }
                apply_byte_array_diffs(
                    world,
                    WATER_ARRAY,
                    water_changes,
                    *created_water_array,
                    true,
                )?;
                apply_terrain_diffs(world, height_changes, grass_changes, true)?;
                self.rebuild_architecture_rooms(world)?;
                if !height_changes.is_empty() {
                    self.heights_changed(world)?;
                }
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, *net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                Ok(true)
            }
            BuildHistory::Pool {
                pool_changes,
                created_pool_array,
                net_cost,
            } => {
                if !byte_array_diffs_match(
                    world,
                    POOL_ARRAY,
                    pool_changes,
                    *created_pool_array,
                    true,
                ) || !pool_changes_allowed(world, pool_changes, true, self.history_land_checks())
                {
                    return Ok(false);
                }
                apply_byte_array_diffs(world, POOL_ARRAY, pool_changes, *created_pool_array, true)?;
                self.rebuild_architecture_rooms(world)?;
                self.heights_changed(world)?;
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, *net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                Ok(true)
            }
            BuildHistory::Roof {
                before_raw,
                after_raw,
            } => {
                if !roof_meta_matches(world, before_raw.as_deref()) {
                    return Ok(false);
                }
                apply_roof_meta_raw(world, Some(after_raw.as_slice()));
                Ok(true)
            }
        }
    }
}
