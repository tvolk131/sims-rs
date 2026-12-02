//! Picking up, moving, turning, rotating and rechecking the held object.

use super::*;

impl Interpreter<'_> {
    /// Picks up an existing lot object with the Buy Mode Hand Tool
    /// (`0x485f98` → `0x486960` → `0x4215e6` → `0x48ba19`).
    ///
    /// Returns `Ok(None)` without mutating `world` if [`Interpreter::can_pick_up`]
    /// refuses `id`. Otherwise wraps `id`'s group in a `"Tile Cursor"`
    /// (`0x00000437`), returning the cursor part and held part corresponding
    /// to the clicked tile `id` (so multi-tile rotation pivots around the
    /// grabbed tile and `0x486960` computes the grab offset from that tile),
    /// runs `USER_PICKUP` (OBJf 12) + `take_off`, and re-places both at `id`'s
    /// original tile/container with `origin` saving the group lead's original
    /// placement.
    pub fn buy_pick_up(&self, world: &mut World, id: u16) -> Result<Option<BuyCursor>, Fault> {
        self.pick_up(world, id, true)
    }

    /// [`Self::buy_pick_up`] for the wall tool's sale (`0x496f84`), which
    /// takes a door or window off without asking whether Buy Mode may pick
    /// it up.
    pub(crate) fn wall_tool_pick_up(
        &self,
        world: &mut World,
        id: u16,
    ) -> Result<Option<BuyCursor>, Fault> {
        self.pick_up(world, id, false)
    }

    fn pick_up(
        &self,
        world: &mut World,
        id: u16,
        checked: bool,
    ) -> Result<Option<BuyCursor>, Fault> {
        let Some(picked_pos) = world.objects.get(&id).map(|o| o.position) else {
            return Ok(None);
        };
        let lead = self.lead_object(world, id);
        let Some(lead_obj) = world.objects.get(&lead) else {
            return Ok(None);
        };
        let lead_pos = lead_obj.position;
        if lead_obj.guid == TILE_CURSOR_GUID
            || !on_lot([picked_pos[0], picked_pos[1]])
            || !on_lot([lead_pos[0], lead_pos[1]])
        {
            return Ok(None);
        }
        if checked && !self.can_pick_up(world, lead)? {
            return Ok(None);
        }
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let origin = self.capture_placement(world, lead)?;
        let guid = origin.guid;
        let words = self
            .machine(world, lead, 0, false)
            .definition_words(guid)
            .map_err(fail)?;
        // `0x487b09`: the budget category follows the catalog master's build
        // type (`0x45728d`, `+0x60`, `+0x8a`); no master is a Buy object.
        let build_type = self
            .catalog_master_words(world, lead)?
            .map_or(0, |master| master[BUILD_MODE_TYPE]);
        let budget_category = if build_type != 0 { 7 } else { 6 };
        let facing_offset = words[FACING_OFFSET];
        let cursor = self.create_tile_cursor(world, id)?;
        // Native `0x4215e6`: call `UserPickup(0)` (`OBJf 12` + `take_off`),
        // then test/put the cursor and held object back at the clicked tile.
        self.run_user_pickup(world, lead)?;
        self.take_off(world, lead, true)?;
        let [px, py, level] = picked_pos;
        let mut out = BuyCursor {
            cursor,
            held: id,
            guid,
            price: 0,
            budget_category,
            facing_offset,
            keep_buying: false,
            valid: false,
            position: picked_pos,
            container: origin.container,
            origin: Some(origin),
            token: 0,
            placed_via_override: false,
        };
        let retained = out.container;
        if on_lot([px, py])
            && self.cursor_fits_for_buy(world, out.cursor, [px, py], level)?
            && !self.try_place_buy_at_mode(world, &mut out, [px, py], level, retained, true)?
        {
            let cursor_place = Place {
                on_lot: true,
                position: [px, py],
                container: None,
                slot: -1,
                level,
            };
            self.put(world, out.cursor, cursor_place, true)?;
            out.valid = false;
        }
        Ok(Some(out))
    }

    /// Moves a Buy Mode cursor and its held object to the tile containing
    /// fine lot coordinates `fine` on `level` (`0x485a2e` → `0x421e72` →
    /// `0x422050` + `0x422c2f`).
    ///
    /// Returns whether the position is valid and affordable. When staying on
    /// the same snapped `[pos, level]`, retains any existing surface container
    /// (`0x421e72` / `0x422050`) so manual rotations on a surface are not
    /// overwritten. If snapped placement fails:
    /// 1. For wall- or pool-edge-attached objects (`0x43583e`), tries alternate
    ///    rotations in steps of `data[23]` at the snapped tile (`0x48736b`).
    /// 2. Otherwise runs the unsnapped fallback (`0x485f23` → `0x421e72`),
    ///    where `UserTestPlace` (`0x4355bc..0x4355cd`) rejects unsnapped
    ///    coordinates for the held object, leaving the held object off the lot
    ///    and placing the `"Tile Cursor"` alone at `fine` when it fits.
    pub fn buy_move(
        &self,
        world: &mut World,
        cursor: &mut BuyCursor,
        fine: [i32; 2],
        level: i32,
    ) -> Result<bool, Fault> {
        let pos = snap_to_tile_centre(fine);
        let retained = (cursor.position == [pos[0], pos[1], level])
            .then_some(cursor.container)
            .flatten();
        self.remove_cursor_and_held(world, cursor)?;
        if !(1..=2).contains(&level) || !inside_placement_bounds(world, pos) {
            // Native `0x485c75` -> `0x422632`: exit immediately on border or
            // invalid-floor rejection without overwriting the last saved turn
            // position.
            cursor.valid = false;
            cursor.placed_via_override = false;
            return Ok(false);
        }
        cursor.valid = false;
        cursor.container = None;
        cursor.placed_via_override = false;
        // Native `0x485ced`: check whether `"Tile Cursor"` fits at snapped
        // `pos` BEFORE writing `cursor.position` (`0x421e72`) or trying
        // snapped placement / wall auto-rotation (`0x48736b`); if it does not
        // fit, jump straight to unsnapped fallback (`0x485f23`).
        if self.cursor_fits_for_buy(world, cursor.cursor, pos, level)? {
            cursor.position = [pos[0], pos[1], level];
            if self.try_place_buy_at_mode(world, cursor, pos, level, retained, false)? {
                return Ok(cursor.valid);
            }
            // Native `0x485cee` → `0x421e72` → `0x421fc3` (`0x422c2f`): even
            // when the held object fails snapped placement, `"Tile Cursor"` is
            // still placed at `pos` before `try_wall_auto_rotate` (`0x48736b`)
            // runs its first turn.
            let cursor_place = Place {
                on_lot: true,
                position: pos,
                container: None,
                slot: -1,
                level,
            };
            self.put(world, cursor.cursor, cursor_place, true)?;
            if self.try_wall_auto_rotate(world, cursor, pos, level)? {
                return Ok(cursor.valid);
            }
            // Under `move_objects`, if strict placement and wall auto-rotation
            // both refused, allow bounds-checked ground placement override.
            if self.move_objects {
                self.remove_cursor_and_held(world, cursor)?;
                cursor.valid = false;
                cursor.container = None;
                if self.try_place_buy_at_mode(world, cursor, pos, level, retained, true)? {
                    return Ok(cursor.valid);
                }
            }
        }
        // Snapped placement (and any wall/pool auto-rotation) failed: native
        // `0x485f2f` checks whether `"Tile Cursor"` fits at unsnapped `fine`
        // FIRST, and only if it fits enters `0x421e72` → `0x422050` →
        // `0x435522`, running the held object's base placement test (including
        // OBJf 5 overlap callbacks at `0x4355b5`) before rejecting unsnapped
        // coordinates at `0x4355bc..0x4355cd`, leaving the held object off-lot
        // and placing `"Tile Cursor"` alone at `fine`. Native
        // `0x421fcf..0x421fed` saves the cursor's actual coordinates so manual
        // rotation (`0x422705..0x422716`) rechecks at `fine` instead of
        // jumping to the tile centre.
        cursor.valid = false;
        cursor.container = None;
        if self.cursor_fits_for_buy(world, cursor.cursor, fine, level)? {
            // Native `0x485f44` always calls `0x421e72` at `fine` (even when
            // `fine == pos`): `try_place_buy_at` runs `UserTestPlace`
            // (`0x435522` / `0x422de4`), which succeeds only if `fine` is
            // tile-centred and otherwise runs `test_tile` (`0x4355b5`) on the
            // first part before rejecting unsnapped coordinates (`0x4355bc`).
            if self.try_place_buy_at_mode(world, cursor, fine, level, None, true)? {
                return Ok(cursor.valid);
            }
            let cursor_place = Place {
                on_lot: true,
                position: fine,
                container: None,
                slot: -1,
                level,
            };
            self.put(world, cursor.cursor, cursor_place, true)?;
            cursor.position = [fine[0], fine[1], level];
        } else {
            // Native `0x485f49`: when both snapped and fallback fits fail,
            // `0x421e72` never runs; call `TakeOff(1)` unconditionally so the
            // Tile Cursor becomes physically off-lot (`[-16, -16]`) while
            // preserving the last saved `cursor.position` written by `0x421e72`
            // for manual `Turn` (`0x421be4`).
            self.take_off_cursor_and_held_unconditional(world, cursor)?;
        }
        Ok(false)
    }

    /// Tries placing `cursor.held` (and `cursor.cursor`) at `[at, level]`
    /// (`0x421e72` → `0x422050`). Callers on the cursor-gated paths
    /// (`0x485ced`, `0x485f2f`, `0x422752`, `0x485e59`) check
    /// `self.cursor_fits_for_buy(world, cursor.cursor, at, level)` first,
    /// while `buy_recheck` (`0x485bda`) calls `0x421e72` directly without a
    /// prior fit check. Returns `Ok(true)` if the held object fit and was
    /// placed (setting `cursor.valid` based on affordability).
    fn try_place_buy_at_mode(
        &self,
        world: &mut World,
        cursor: &mut BuyCursor,
        at: [i32; 2],
        level: i32,
        retained: Option<(u16, i16)>,
        allow_override: bool,
    ) -> Result<bool, Fault> {
        let affordable = cursor.price <= 0 || cursor.price <= available_funds(world);
        let (container, used_override) = match self.test_buy_placement(
            world,
            cursor.cursor,
            cursor.held,
            at,
            level,
            retained,
            allow_override,
        )? {
            Some(fit) => (fit.container, fit.used_override),
            None if allow_override
                && self.move_objects
                && self.user_test_place_ground_override(world, cursor.held, at, level)? =>
            {
                (None, true)
            }
            None => return Ok(false),
        };
        cursor.position = [at[0], at[1], level];
        cursor.container = container;
        cursor.placed_via_override = used_override;
        if affordable {
            cursor.valid = true;
        }
        let held_place = Place {
            on_lot: true,
            position: at,
            container: container.map(|(id, _)| id),
            slot: container.map_or(-1, |(_, slot)| i32::from(slot)),
            level,
        };
        self.put(world, cursor.held, held_place, true)?;
        let cursor_place = Place {
            on_lot: true,
            position: at,
            container: None,
            slot: -1,
            level,
        };
        self.put(world, cursor.cursor, cursor_place, true)?;
        Ok(true)
    }

    /// Native `0x48736b` + `0x43583e`: for wall-attached objects (`data[13] &
    /// 0x0f != 0`) or mixed pool-edge multi-tile objects (some part has
    /// `data[42] & 0x800 != 0` and another has it clear), tries each remaining
    /// rotation step `k = 1..(8 / step)` at `[pos, level]` via paired
    /// `cTSTileCursor::Turn(+k)` / `Turn(-k)` calls (`0x4873bb` / `0x4873d7` →
    /// `0x421be4`), keeping the first valid facing and returning to the
    /// original facing after each failed candidate.
    fn try_wall_auto_rotate(
        &self,
        world: &mut World,
        cursor: &mut BuyCursor,
        pos: [i32; 2],
        level: i32,
    ) -> Result<bool, Fault> {
        if !self.needs_wall_auto_rotate(world, cursor.held)? {
            return Ok(false);
        }
        let step = world
            .objects
            .get(&cursor.held)
            .and_then(|o| o.data.get(DATA_TURN_STEP).copied())
            .unwrap_or(0);
        if step <= 0 {
            return Ok(false);
        }
        cursor.position = [pos[0], pos[1], level];
        let count = 8 / step;
        for k in 1..count {
            self.buy_turn_steps_mode(world, cursor, i32::from(k), None, level, false)?;
            if cursor.valid {
                return Ok(true);
            }
            self.buy_turn_steps_mode(world, cursor, -i32::from(k), None, level, false)?;
        }
        Ok(false)
    }

    /// Checks `0x43583e`: whether `held` (or any tile in its group) requires
    /// an adjacent wall (`data[13] & 0x0f != 0`) or spans both pool and
    /// non-pool tiles (`data[42] & 0x800`).
    fn needs_wall_auto_rotate(&self, world: &World, held: u16) -> Result<bool, Fault> {
        let fail = |trap| Fault {
            object: held,
            at: None,
            trap,
        };
        let Some(obj) = world.objects.get(&held) else {
            return Ok(false);
        };
        if (obj.data.get(DATA_WALL_RULES).copied().unwrap_or(0) & 0x0f) != 0 {
            return Ok(true);
        }
        if obj.multipart.is_none() {
            return Ok(false);
        }
        let parts = self.parts(world, held).map_err(fail)?;
        let mut any_pool = false;
        let mut any_non_pool = false;
        for part in parts {
            let Some(tile) = world.objects.get(&part) else {
                continue;
            };
            if (tile.data.get(DATA_WALL_RULES).copied().unwrap_or(0) & 0x0f) != 0 {
                return Ok(true);
            }
            if (tile.data.get(DATA_PLACEMENT).copied().unwrap_or(0) & 0x0800) != 0 {
                any_pool = true;
            } else {
                any_non_pool = true;
            }
        }
        Ok(any_pool && any_non_pool)
    }

    /// Turns the held object by signed `steps` of `DATA_TURN_STEP` in one
    /// `cTSTileCursor::Turn(steps)` call (`0x486cb8` / `0x4873bb` →
    /// `0x421be4`): runs unconditional `TakeOff(1)` (`0x421bff`), rotates the
    /// held object (and syncs cursor offsets), and runs `put_if_cursor_fits`
    /// (`0x421db6`) at the saved coordinates.
    pub fn buy_turn(
        &self,
        world: &mut World,
        cursor: &mut BuyCursor,
        steps: i32,
    ) -> Result<bool, Fault> {
        let level = cursor.position[2];
        let retained = cursor.container;
        self.buy_turn_steps(world, cursor, steps, retained, level)
    }

    fn buy_turn_steps(
        &self,
        world: &mut World,
        cursor: &mut BuyCursor,
        steps: i32,
        retained: Option<(u16, i16)>,
        level: i32,
    ) -> Result<bool, Fault> {
        self.buy_turn_steps_mode(world, cursor, steps, retained, level, true)
    }

    fn buy_turn_steps_mode(
        &self,
        world: &mut World,
        cursor: &mut BuyCursor,
        steps: i32,
        retained: Option<(u16, i16)>,
        level: i32,
        allow_override: bool,
    ) -> Result<bool, Fault> {
        // Native `0x421bff`: unconditional `TakeOff(1)` on cursor and held.
        self.take_off_cursor_and_held_unconditional(world, cursor)?;
        // Native `0x421c0d`: turn held object by signed `steps` and sync cursor
        // multipart offsets (`0x42238d`).
        self.turn_held_by(world, cursor.cursor, cursor.held, steps)?;
        // Native `0x421db6`: test fit and place at saved coordinates, clearing
        // valid on fit refusal.
        self.put_if_cursor_fits_mode(world, cursor, retained, level, true, allow_override)
    }

    /// Rotates the held object to `direction` (`0x4226bc` → `0x421be4`),
    /// stepping one `DATA_TURN_STEP` at a time: takes the preview off-lot once
    /// at `0x42271d`, then for each step invokes `0x421be4(1)` (off-lot
    /// `TakeOff(1)` at `0x421bff`, one turn step, and in-place fit+placement
    /// check at `0x421db6`), and finishes with the in-place `0x422752`
    /// fit+placement check at the saved coordinates without running
    /// pointer-move wall auto-rotation (`0x48736b`). When already snapped to a
    /// surface container slot at that tile, retains that container without
    /// re-running automatic surface-facing alignment (`0x422050` line
    /// `0x422078`).
    pub fn buy_rotate(
        &self,
        world: &mut World,
        cursor: &mut BuyCursor,
        direction: i16,
    ) -> Result<bool, Fault> {
        let target = direction.rem_euclid(8);
        let (mut current, step) = world
            .objects
            .get(&cursor.held)
            .map(|o| {
                (
                    o.data.get(DATA_FACING).copied().unwrap_or(0).rem_euclid(8),
                    o.data.get(DATA_TURN_STEP).copied().unwrap_or(0),
                )
            })
            .unwrap_or((0, 0));
        if current == target || step <= 0 || (target - current).rem_euclid(8) % step != 0 {
            return Ok(cursor.valid);
        }
        let [x, y, level] = cursor.position;
        let retained = cursor.container;
        // Native `0x42271d`: take the cursor and held object off-lot once
        // before stepping through `0x421be4(1)`.
        self.take_off_cursor_and_held_unconditional(world, cursor)?;
        cursor.valid = false;
        cursor.container = None;
        for _ in 0..8 {
            if current == target {
                break;
            }
            // Native `0x422737` → `0x421be4(1)`: per-step take-off (`0x421bff`),
            // one rotation step, and per-step fit+placement check (`0x421db6`).
            cursor.position = [x, y, level];
            self.buy_turn_steps(world, cursor, 1, retained, level)?;
            current = world
                .objects
                .get(&cursor.held)
                .and_then(|o| o.data.get(DATA_FACING).copied())
                .unwrap_or(0)
                .rem_euclid(8);
        }
        // Native `0x422752` → `0x42276d`: final in-place Tile Cursor fit check
        // and placement at saved coordinates (branching past placement and its
        // state writes if fit fails).
        cursor.position = [x, y, level];
        let final_retained = cursor.container.or(retained);
        self.put_if_cursor_fits(world, cursor, final_retained, level, false)
    }

    /// Native `0x485e59` → `0x485e72`: tests `Tile Cursor` fit in place at
    /// the saved pre-recheck `(x, y)` (`local_20` from `0x485b62`) on `level`
    /// (without taking the preview off-lot first) and, if it fits, calls
    /// `0x421e72`. Branches past placement without altering
    /// `cursor.valid`/`cursor.container` if fit fails (`0x485e5e`).
    pub fn buy_put_if_fits(
        &self,
        world: &mut World,
        cursor: &mut BuyCursor,
        level: i32,
    ) -> Result<bool, Fault> {
        let retained = cursor.container;
        self.put_if_cursor_fits(world, cursor, retained, level, false)
    }

    /// Moves the held object to the next slot of the surface it sits on
    /// (the `/` and `?` keys, `0x486b9e` → `0x486bd7..0x486c9a`). Only when
    /// the surface has at least two container slots (`0x486c0e`); the held
    /// object comes off (`0x486c43`), and the slots after its own are tried
    /// in order, wrapping to the first, until it fits one (`0x486c72`), where
    /// it is put back with the cursor (`0x486c95`). The original loops for
    /// ever when it fits none; here the search stops after one round, back at
    /// its own slot. The container and slot are read from the held object
    /// (`0x43265e`), not from the cursor, so a hidden object (off the lot)
    /// does nothing. Unless the object ends up in the slot chosen (after its
    /// placement callbacks), or on a fault, the world and cursor are left as
    /// they were. Returns whether the key did anything.
    pub fn buy_cycle_slot(&self, world: &mut World, cursor: &mut BuyCursor) -> Result<bool, Fault> {
        if cursor.container.is_none() {
            return Ok(false);
        }
        let saved_world = world.clone();
        let saved_cursor = cursor.clone();
        let result = self.cycle_slot(world, cursor);
        if !matches!(result, Ok(true)) {
            *world = saved_world;
            *cursor = saved_cursor;
        }
        result
    }

    fn cycle_slot(&self, world: &mut World, cursor: &mut BuyCursor) -> Result<bool, Fault> {
        let held = cursor.held;
        let fail = |trap| Fault {
            object: held,
            at: None,
            trap,
        };
        let place = capture(world, held).map_err(fail)?;
        let Some(container) = place.container.filter(|_| place.on_lot) else {
            return Ok(false);
        };
        let Ok(slot) = i16::try_from(place.slot) else {
            return Ok(false);
        };
        if slot < 0 {
            return Ok(false);
        }
        let count = world
            .objects
            .get(&container)
            .map_or(0, |o| o.slots.len().saturating_sub(1));
        let Ok(count) = i16::try_from(count) else {
            return Ok(false);
        };
        if count < 2 {
            return Ok(false);
        }
        let [x, y, level] = cursor.position;
        let override_active = self.move_objects;
        self.take_off_cursor_and_held_unconditional(world, cursor)?;
        cursor.valid = false;
        cursor.container = None;
        let mut next = (slot + 1).rem_euclid(count);
        for _ in 0..count {
            let fit = self.user_fits_in(
                world,
                cursor.held,
                container,
                i32::from(next),
                [x, y],
                level,
                override_active,
            )?;
            if fit != SurfaceFit::No {
                break;
            }
            next = (next + 1).rem_euclid(count);
        }
        cursor.position = [x, y, level];
        if !self.put_if_cursor_fits(world, cursor, Some((container, next)), level, false)? {
            return Ok(false);
        }
        // A placement callback may have moved it on; read where it is.
        let landed = capture(world, held).map_err(fail)?;
        Ok(landed.on_lot
            && landed.container == Some(container)
            && landed.slot == i32::from(next)
            && cursor.container == Some((container, next)))
    }

    fn put_if_cursor_fits(
        &self,
        world: &mut World,
        cursor: &mut BuyCursor,
        retained: Option<(u16, i16)>,
        level: i32,
        clear_on_refusal: bool,
    ) -> Result<bool, Fault> {
        self.put_if_cursor_fits_mode(world, cursor, retained, level, clear_on_refusal, true)
    }

    fn put_if_cursor_fits_mode(
        &self,
        world: &mut World,
        cursor: &mut BuyCursor,
        retained: Option<(u16, i16)>,
        level: i32,
        clear_on_refusal: bool,
        allow_override: bool,
    ) -> Result<bool, Fault> {
        let [x, y, _] = cursor.position;
        if !(1..=2).contains(&level) || !on_lot([x, y]) || !inside_placement_bounds(world, [x, y]) {
            if clear_on_refusal {
                cursor.valid = false;
                cursor.container = None;
                cursor.placed_via_override = false;
            }
            return Ok(false);
        }
        if !self.cursor_fits_for_buy(world, cursor.cursor, [x, y], level)? {
            if clear_on_refusal {
                cursor.valid = false;
                cursor.container = None;
                cursor.placed_via_override = false;
            }
            return Ok(false);
        }
        cursor.valid = false;
        cursor.container = None;
        cursor.placed_via_override = false;
        if self.try_place_buy_at_mode(world, cursor, [x, y], level, retained, allow_override)? {
            return Ok(cursor.valid);
        }
        cursor.position = [x, y, level];
        cursor.valid = false;
        cursor.container = None;
        cursor.placed_via_override = false;
        let cursor_place = Place {
            on_lot: true,
            position: [x, y],
            container: None,
            slot: -1,
            level,
        };
        self.put(world, cursor.cursor, cursor_place, true)?;
        Ok(false)
    }

    /// Re-evaluates Buy Mode placement directly at the `"Tile Cursor"`'s
    /// physical `(x, y)` on the active `level` without gating on `"Tile
    /// Cursor"` fitting first (`0x485b62..0x485bda` → `0x421e72`). When the
    /// `"Tile Cursor"` is on-lot (`0x485b74..0x485b84`), invokes `0x421963`
    /// (`TakeOff(1)` on both `cursor` and `held`, running `held`'s `LEAVING`
    /// even if `held` was off-lot) before re-evaluating placement; when
    /// off-lot (`0x485b7b`), skips the initial take-off and still runs the
    /// `0x485bda` → `0x421e72` → `0x422c2f` placement pass.
    pub fn buy_recheck(
        &self,
        world: &mut World,
        cursor: &mut BuyCursor,
        level: i32,
    ) -> Result<bool, Fault> {
        if !(1..=2).contains(&level) {
            return Ok(false);
        }
        let Some([x, y]) = world
            .objects
            .get(&cursor.cursor)
            .map(|o| [o.position[0], o.position[1]])
        else {
            return Ok(false);
        };
        let cursor_on_lot = on_lot([x, y]);
        let retained = (cursor_on_lot && cursor.position == [x, y, level])
            .then_some(cursor.container)
            .flatten();
        // Native `0x485b74..0x485b84` → `0x421963`: when cursor is on-lot, take
        // off both cursor and held unconditionally (running `held`'s LEAVING
        // callback even if only the Tile Cursor was on-lot). When off-lot,
        // skip the initial take-off (`0x485b7b`) and still run `0x485bda`.
        if cursor_on_lot {
            self.take_off_cursor_and_held_unconditional(world, cursor)?;
        }
        cursor.valid = false;
        cursor.container = None;
        cursor.placed_via_override = false;
        if self.try_place_buy_at_mode(world, cursor, [x, y], level, retained, true)? {
            return Ok(cursor.valid);
        }
        cursor.valid = false;
        cursor.container = None;
        cursor.placed_via_override = false;
        if cursor_on_lot && inside_placement_bounds(world, [x, y]) {
            cursor.position = [x, y, level];
            let cursor_place = Place {
                on_lot: true,
                position: [x, y],
                container: None,
                slot: -1,
                level,
            };
            self.put(world, cursor.cursor, cursor_place, true)?;
        } else {
            // Native `0x422c2f` lines `0x422cfc`..`0x422d37`: off-lot target
            // calls `TakeOff(1)` and OBJf 9 (`PLACED`) on the Tile Cursor
            // parts while keeping the saved cursor position off-lot.
            self.take_off(world, cursor.cursor, true)?;
            let fail = |trap| Fault {
                object: cursor.cursor,
                at: None,
                trap,
            };
            let cursor_parts = if world
                .objects
                .get(&cursor.cursor)
                .is_some_and(|o| o.multipart.is_some())
            {
                self.parts(world, cursor.cursor).map_err(fail)?
            } else {
                vec![cursor.cursor]
            };
            for part in cursor_parts {
                self.callback(world, part, function::PLACED, 0)?;
            }
            cursor.position = [-16, -16, level];
        }
        Ok(false)
    }

    /// Hides the cursor and held object off the lot while the pointer leaves
    /// the house view (`0x487d4e` → `0x487d60` → `0x421963`, calling
    /// `TakeOff(1)` unconditionally whenever a cursor exists while preserving
    /// the saved coordinates and surface container read by `Turn` `0x421be4`).
    pub fn buy_hide(&self, world: &mut World, cursor: &mut BuyCursor) -> Result<(), Fault> {
        self.take_off_cursor_and_held_unconditional(world, cursor)?;
        cursor.valid = false;
        Ok(())
    }
}
