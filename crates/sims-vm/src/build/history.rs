//! Build Mode Undo and Redo for walls, floors and wallpaper.

use super::*;

impl Interpreter<'_> {
    /// Undoes one committed [`BuildHistory`] entry (`0x493e5f`, `0x4881e6`,
    /// `0x493547`). Returns `Ok(false)` if the household cannot afford to
    /// reverse a refund.
    pub fn build_undo_entry(
        &self,
        world: &mut World,
        entry: &mut BuildHistory,
    ) -> Result<bool, Fault> {
        let reverse_cost = -entry.net_cost();
        if reverse_cost > 0 && reverse_cost > available_funds(world) {
            return Ok(false);
        }
        match entry {
            BuildHistory::Wall {
                level,
                wall_changes,
                floor_changes,
                net_cost,
                removed_objects,
            } => {
                // Check affordability of restoring demolished wall objects first.
                let obj_cost: i32 = removed_objects.iter().map(|p| p.price).sum();
                if reverse_cost + obj_cost > 0 && reverse_cost + obj_cost > available_funds(world) {
                    return Ok(false);
                }
                if !cell_diffs_match(world, *level, wall_changes, floor_changes, false) {
                    return Ok(false);
                }
                apply_cell_diffs(world, *level, wall_changes, floor_changes, false)?;
                self.rebuild_architecture_rooms(world)?;
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, -*net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                // The walls as they stood before the edit, which win over
                // the styles the portals' puts give below (the original
                // restores its wall snapshot after the child Undo records,
                // `0x492f82`, `0x493f2d..0x493f65`).
                let walls = WALLS[usize::from(level.saturating_sub(1)).min(1)];
                let restored = world.arrays.get(&walls).cloned();
                // The records are staged with the world: a portal that
                // refuses leaves every record as it was, so a later retry
                // puts back every portal the wall's cost pays for.
                let mut staged = removed_objects.clone();
                for purchase in staged.iter_mut().rev() {
                    if purchase.kind == BuyActionKind::Sell
                        && !purchase.placed
                        && !self.buy_undo_purchase(world, purchase)?
                    {
                        return Ok(false);
                    }
                }
                // A portal's put gives its walls its own style (`0x463159`),
                // which need not be the style the lot had saved there, on
                // the dragged walls or any other: the walls as they stood
                // before the edit win.
                if !staged.is_empty()
                    && let Some(restored) = restored
                {
                    world.arrays.insert(walls, restored);
                }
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
                    || !terrain_changes_allowed(world, height_changes, grass_changes)
                {
                    return Ok(false);
                }
                let mut staged = world.clone();
                apply_terrain_diffs(&mut staged, height_changes, grass_changes, false)?;
                if !height_changes.is_empty() {
                    self.rebuild_architecture_rooms(&mut staged)?;
                    self.heights_changed(&mut staged)?;
                }
                if *net_cost != 0 {
                    spend(&mut staged, ARCHITECTURE_BUDGET, -*net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                *world = staged;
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
                ) || !water_changes_allowed(world, water_changes, height_changes, false)
                {
                    return Ok(false);
                }
                let mut staged = world.clone();
                apply_byte_array_diffs(
                    &mut staged,
                    WATER_ARRAY,
                    water_changes,
                    *created_water_array,
                    false,
                )?;
                apply_terrain_diffs(&mut staged, height_changes, grass_changes, false)?;
                self.rebuild_architecture_rooms(&mut staged)?;
                if !height_changes.is_empty() {
                    self.heights_changed(&mut staged)?;
                }
                if *net_cost != 0 {
                    spend(&mut staged, ARCHITECTURE_BUDGET, -*net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                *world = staged;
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
                ) || !pool_changes_allowed(world, pool_changes, false)
                {
                    return Ok(false);
                }
                let mut staged = world.clone();
                apply_byte_array_diffs(
                    &mut staged,
                    POOL_ARRAY,
                    pool_changes,
                    *created_pool_array,
                    false,
                )?;
                self.rebuild_architecture_rooms(&mut staged)?;
                self.heights_changed(&mut staged)?;
                if *net_cost != 0 {
                    spend(&mut staged, ARCHITECTURE_BUDGET, -*net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                *world = staged;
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

    /// Redoes one undone [`BuildHistory`] entry (`0x49409a`, `0x488230`,
    /// `0x49359c`). Returns `Ok(false)` if the household cannot afford it.
    pub fn build_redo_entry(
        &self,
        world: &mut World,
        entry: &mut BuildHistory,
    ) -> Result<bool, Fault> {
        let forward_cost = entry.net_cost();
        if forward_cost > 0 && forward_cost > available_funds(world) {
            return Ok(false);
        }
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
                // Staged with the world, as for Undo: the wall's cost
                // refunds every portal, so a refusal must leave every
                // record still placed.
                let mut staged = removed_objects.clone();
                for purchase in staged.iter_mut() {
                    if purchase.kind == BuyActionKind::Sell
                        && purchase.placed
                        && !self.buy_redo_purchase(world, purchase)?
                    {
                        return Ok(false);
                    }
                }
                apply_cell_diffs(world, *level, wall_changes, floor_changes, true)?;
                self.rebuild_architecture_rooms(world)?;
                if *net_cost != 0 {
                    spend(world, ARCHITECTURE_BUDGET, *net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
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
                    || !terrain_changes_allowed(world, height_changes, grass_changes)
                {
                    return Ok(false);
                }
                let mut staged = world.clone();
                apply_terrain_diffs(&mut staged, height_changes, grass_changes, true)?;
                if !height_changes.is_empty() {
                    self.rebuild_architecture_rooms(&mut staged)?;
                    self.heights_changed(&mut staged)?;
                }
                if *net_cost != 0 {
                    spend(&mut staged, ARCHITECTURE_BUDGET, *net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                *world = staged;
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
                    || !water_changes_allowed(world, water_changes, height_changes, true)
                {
                    return Ok(false);
                }
                let mut staged = world.clone();
                apply_byte_array_diffs(
                    &mut staged,
                    WATER_ARRAY,
                    water_changes,
                    *created_water_array,
                    true,
                )?;
                apply_terrain_diffs(&mut staged, height_changes, grass_changes, true)?;
                self.rebuild_architecture_rooms(&mut staged)?;
                if !height_changes.is_empty() {
                    self.heights_changed(&mut staged)?;
                }
                if *net_cost != 0 {
                    spend(&mut staged, ARCHITECTURE_BUDGET, *net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                *world = staged;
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
                ) || !pool_changes_allowed(world, pool_changes, true)
                {
                    return Ok(false);
                }
                let mut staged = world.clone();
                apply_byte_array_diffs(
                    &mut staged,
                    POOL_ARRAY,
                    pool_changes,
                    *created_pool_array,
                    true,
                )?;
                self.rebuild_architecture_rooms(&mut staged)?;
                self.heights_changed(&mut staged)?;
                if *net_cost != 0 {
                    spend(&mut staged, ARCHITECTURE_BUDGET, *net_cost).map_err(|trap| Fault {
                        object: 0,
                        at: None,
                        trap,
                    })?;
                }
                *world = staged;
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
