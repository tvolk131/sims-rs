//! Committing terrain, water, pool and roof plans.

use super::*;

impl Interpreter<'_> {
    /// The Pool and Water checks this interpreter's commits and planners
    /// run with: its placement bypass and its definitions. Undo and Redo
    /// lift the lock instead ([`Self::history_land_checks`]).
    pub(super) fn land_checks(&self) -> LandChecks<'_> {
        LandChecks {
            bypass: self.move_objects,
            definitions: Some((self.catalog, self.program)),
        }
    }

    /// The checks Terrain, Pool and Water Undo/Redo run:
    /// [`Self::land_checks`] with the lock lifted, whatever this
    /// interpreter's bypass.
    ///
    /// 1.91's Pool Undo and Redo (`0x48f2a7`, `0x48f36c`) and Water Undo
    /// and Redo (`0x497a4b`, `0x497ae2`) copy the tool's saved array back
    /// (`0x461571`, `0x4771f6`) and run no validator. Terrain Undo and Redo
    /// (`TerrainUndoable`, `0x492217`, `0x492241`) swap every tile's four
    /// heights and its grass with the entry's copy (`0x4920f5`) and run
    /// none either. None of them reads the lock bit or the placement
    /// bypass (`0x6e4ad4`). So an edit made under the bypass still undoes
    /// and redoes once the bypass is off, and a tile locked since does not
    /// hold the entry on the stack. Terrain's vertices
    /// ([`terrain_changes_allowed`]) and Water's basin vertices
    /// ([`water_changes_allowed`]) lift the lock too. The object, person,
    /// wall, floor, ground and mask guards stay: they are the port's, as
    /// [`pool_restore_open`] says.
    pub(super) fn history_land_checks(&self) -> LandChecks<'_> {
        LandChecks {
            bypass: true,
            ..self.land_checks()
        }
    }

    /// Commits a planned Terrain or Grass edit to `world`, rebuilding tile
    /// flags when terrain heights changed and charging Architecture category `7`.
    /// Staged transactionally so any fault leaves `world` untouched.
    pub fn build_commit_terrain(
        &self,
        world: &mut World,
        plan: &TerrainPlan,
    ) -> Result<Option<BuildHistory>, Fault> {
        if !plan.valid
            || !plan.affordable
            || (plan.net_cost > 0 && plan.net_cost > available_funds(world))
            || !terrain_diffs_match(world, &plan.height_changes, &plan.grass_changes, true)
            || !terrain_changes_allowed(
                world,
                &plan.height_changes,
                &plan.grass_changes,
                self.move_objects,
            )
        {
            return Ok(None);
        }
        let mut staged = world.clone();
        apply_terrain_diffs(&mut staged, &plan.height_changes, &plan.grass_changes, true)?;
        if !plan.height_changes.is_empty() {
            self.rebuild_architecture_rooms(&mut staged)?;
            self.heights_changed(&mut staged)?;
        }
        if plan.net_cost != 0 {
            spend(&mut staged, ARCHITECTURE_BUDGET, plan.net_cost).map_err(|trap| Fault {
                object: 0,
                at: None,
                trap,
            })?;
        }
        *world = staged;
        Ok(Some(BuildHistory::Terrain {
            height_changes: plan.height_changes.clone(),
            grass_changes: plan.grass_changes.clone(),
            net_cost: plan.net_cost,
        }))
    }

    /// Commits a planned Pond/Water edit to `world`, updating `Arry 10`,
    /// terrain depression/grass diffs, tile flags, and Architecture category `7`.
    /// Staged transactionally so any fault leaves `world` untouched.
    ///
    /// Before it changes anything, the commit re-runs the Water validator
    /// (paint `0x498310`, remove `0x498127`) over the plan's whole drag
    /// ([`WaterPlan::drag`]) with this interpreter's placement bypass, and
    /// refuses a plan the walk no longer accepts or no longer makes the
    /// same way.
    pub fn build_commit_water(
        &self,
        world: &mut World,
        plan: &WaterPlan,
    ) -> Result<Option<BuildHistory>, Fault> {
        if !plan.valid
            || !plan.affordable
            || (plan.net_cost > 0 && plan.net_cost > available_funds(world))
            || !byte_array_diffs_match(
                world,
                WATER_ARRAY,
                &plan.water_changes,
                plan.created_water_array,
                true,
            )
            || !terrain_diffs_match(world, &plan.height_changes, &plan.grass_changes, true)
            || !water_changes_allowed(
                world,
                &plan.water_changes,
                &plan.height_changes,
                true,
                self.land_checks(),
                false,
            )
            || !water_drag_still_plans(world, plan, self.land_checks())
        {
            return Ok(None);
        }
        let mut staged = world.clone();
        apply_byte_array_diffs(
            &mut staged,
            WATER_ARRAY,
            &plan.water_changes,
            plan.created_water_array,
            true,
        )?;
        apply_terrain_diffs(&mut staged, &plan.height_changes, &plan.grass_changes, true)?;
        self.rebuild_architecture_rooms(&mut staged)?;
        if !plan.height_changes.is_empty() {
            self.heights_changed(&mut staged)?;
        }
        if plan.net_cost != 0 {
            spend(&mut staged, ARCHITECTURE_BUDGET, plan.net_cost).map_err(|trap| Fault {
                object: 0,
                at: None,
                trap,
            })?;
        }
        *world = staged;
        Ok(Some(BuildHistory::Water {
            water_changes: plan.water_changes.clone(),
            height_changes: plan.height_changes.clone(),
            grass_changes: plan.grass_changes.clone(),
            created_water_array: plan.created_water_array,
            net_cost: plan.net_cost,
        }))
    }

    /// Commits a planned Swimming Pool dig/demolish edit to `world`, updating
    /// `Arry 9`, rebuilding rooms & tile flags, and charging/refunding
    /// Architecture category `7`. Staged transactionally so any fault leaves
    /// `world` untouched.
    ///
    /// Before it changes anything, the commit re-runs the Pool validator
    /// (dig `0x48fa7b`, remove `0x48fe8b`) over the plan's whole drag
    /// ([`PoolPlan::drag`]) with this interpreter's placement bypass and
    /// definitions, and refuses a plan the walk no longer accepts or no
    /// longer makes the same way.
    pub fn build_commit_pool(
        &self,
        world: &mut World,
        plan: &PoolPlan,
    ) -> Result<Option<BuildHistory>, Fault> {
        if !plan.valid
            || !plan.affordable
            || (plan.net_cost > 0 && plan.net_cost > available_funds(world))
            || !byte_array_diffs_match(
                world,
                POOL_ARRAY,
                &plan.pool_changes,
                plan.created_pool_array,
                true,
            )
            || !pool_changes_allowed(world, &plan.pool_changes, true, self.land_checks())
            || !pool_drag_still_plans(world, plan, self.land_checks())
        {
            return Ok(None);
        }
        let mut staged = world.clone();
        apply_byte_array_diffs(
            &mut staged,
            POOL_ARRAY,
            &plan.pool_changes,
            plan.created_pool_array,
            true,
        )?;
        self.rebuild_architecture_rooms(&mut staged)?;
        self.heights_changed(&mut staged)?;
        if plan.net_cost != 0 {
            spend(&mut staged, ARCHITECTURE_BUDGET, plan.net_cost).map_err(|trap| Fault {
                object: 0,
                at: None,
                trap,
            })?;
        }
        *world = staged;
        Ok(Some(BuildHistory::Pool {
            pool_changes: plan.pool_changes.clone(),
            created_pool_array: plan.created_pool_array,
            net_cost: plan.net_cost,
        }))
    }

    /// Commits a planned Roof pattern/pitch change (`$0`) to `world`.
    pub fn build_commit_roof(
        &self,
        world: &mut World,
        plan: &RoofPlan,
    ) -> Result<Option<BuildHistory>, Fault> {
        if !plan.valid || !roof_meta_matches(world, plan.before_raw.as_deref()) {
            return Ok(None);
        }
        let after_raw = plan.after.encode();
        apply_roof_meta_raw(world, Some(&after_raw));
        Ok(Some(BuildHistory::Roof {
            before_raw: plan.before_raw.clone(),
            after_raw,
        }))
    }
}

fn lot_ready(lot: &Lot) -> Result<(), OrderError> {
    lot.ready()
}

fn commit_build_history_on_lot<F>(lot: &mut Lot, commit: F) -> Result<bool, OrderError>
where
    F: FnOnce(&Interpreter<'_>, &mut World) -> Result<Option<BuildHistory>, Fault>,
{
    lot_ready(lot)?;
    lot.refuse_during_emergency("Build edits")?;
    if lot.active_buy_cursor.is_some() {
        return Ok(false);
    }
    let sounds = RefCell::new(Vec::new());
    let interpreter = Interpreter {
        sounds: Some(&sounds),
        view_rotation: lot.view_rotation,
        view_centre: lot.view_centre,
        move_objects: lot.placement_bypass(),
        ..Interpreter::new(&lot.program, &lot.catalog, Stream::Global)
    };
    let mut world = lot.world.clone();
    let Some(entry) = commit(&interpreter, &mut world).map_err(OrderError::Refused)? else {
        return Ok(false);
    };
    let mut keep = BTreeSet::new();
    crate::buy::collect_buy_ids(&lot.buy_undo, &mut keep);
    for e in &lot.build_undo {
        crate::buy::collect_buy_ids(e.detached_objects(), &mut keep);
    }
    let mut build_redo_detached = Vec::new();
    for e in &lot.build_redo {
        build_redo_detached.extend_from_slice(e.detached_objects());
    }
    interpreter
        .buy_purge_detached(&mut world, &lot.buy_redo, &keep)
        .map_err(OrderError::Refused)?;
    interpreter
        .buy_purge_detached(&mut world, &build_redo_detached, &keep)
        .map_err(OrderError::Refused)?;
    lot.world = world;
    lot.build_undo.push(entry);
    lot.build_redo.clear();
    lot.buy_redo.clear();
    lot.undo_order.push(HistoryKind::Build);
    lot.redo_order.clear();
    Ok(true)
}

impl Lot {
    /// Commits a planned Terrain raise/lower/level or Grass edit to
    /// `self.world`, updating Architecture funds and the unified Undo/Redo stack.
    pub fn build_commit_terrain(&mut self, plan: &TerrainPlan) -> Result<bool, OrderError> {
        commit_build_history_on_lot(self, |interp, world| {
            interp.build_commit_terrain(world, plan)
        })
    }

    /// Commits a planned Pond/Water edit to `self.world`, updating Architecture
    /// funds and the unified Undo/Redo stack.
    pub fn build_commit_water(&mut self, plan: &WaterPlan) -> Result<bool, OrderError> {
        commit_build_history_on_lot(self, |interp, world| interp.build_commit_water(world, plan))
    }

    /// Commits a planned Swimming Pool dig or demolish edit to `self.world`,
    /// rebuilding rooms/flags, updating Architecture funds, and pushing to the
    /// unified Undo/Redo stack.
    pub fn build_commit_pool(&mut self, plan: &PoolPlan) -> Result<bool, OrderError> {
        commit_build_history_on_lot(self, |interp, world| interp.build_commit_pool(world, plan))
    }

    /// Returns the lot's current [`RoofState`] (pattern stem and pitch preset),
    /// falling back to `base` (from `HOUS 0`) when never edited.
    pub fn roof_state_with_base(&self, base: &RoofState) -> RoofState {
        roof_state_with_base(&self.world, base)
    }

    /// Returns the lot's current [`RoofState`] (pattern stem and pitch preset).
    pub fn roof_state(&self) -> RoofState {
        roof_state(&self.world)
    }

    /// Commits a planned Roof pattern/pitch change (`$0`) to `self.world`,
    /// recording it on the unified Undo/Redo stack and persisting across
    /// `Lot::save()`/`Lot::restore()`.
    pub fn build_commit_roof(&mut self, plan: &RoofPlan) -> Result<bool, OrderError> {
        commit_build_history_on_lot(self, |interp, world| interp.build_commit_roof(world, plan))
    }
}
