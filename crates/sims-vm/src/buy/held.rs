//! The tile cursor, turning the held object, and the placement callbacks and fit tests.

use super::*;

impl Interpreter<'_> {
    /// Creates one `"Tile Cursor"` (`0x00000437`) per tile of `held`'s group
    /// and returns the cursor tile corresponding to `held` itself (so
    /// grabbing a non-lead multi-tile part pivots around that tile), in
    /// 1.91's order (`0x4215e6`):
    ///
    /// 1. Every cursor tile is built and registered first (`0x421afb`,
    ///    `0x4434cd`, vtable `+0x3c`), one per tile of the held group from
    ///    its lead along the list, the first being the cursor's lead. The
    ///    lot's date is not stamped (see
    ///    [`Machine::construct_tile_cursor`](crate::interpreter::Machine::construct_tile_cursor)),
    ///    and the factory's turn and finish are not run, so `registry_word`
    ///    stays `0xffff`.
    /// 2. The cursor is reset once (vtable `+0x40`, `0x42231d`; see
    ///    [`Interpreter::reset_tile_cursor`]): a single tile with 0
    ///    (`0x4217eb`), a multi-tile cursor on its lead with 1
    ///    (`0x42172c`).
    /// 3. A multi-tile cursor's tiles are then searched, from the lead, for
    ///    the one that wraps `held` (`0x42172f..0x42174a`, which loops back
    ///    past the reset), and that tile is returned.
    ///
    /// The cursor definition's word 10 is 0, so the reset runs every
    /// tile's Init twice and, with 1, gives every tile two first turns:
    /// its Main reaches its Sleep. Its Init only writes constants and its
    /// Main only sleeps, so neither draws a random number nor reads the
    /// held object.
    ///
    /// Not modeled: the held object's pickup (vtable `+0x6c` with 0,
    /// `0x422ff5`) runs in 1.91 between steps 1 and 2; its callers run it
    /// after the cursor is made. The found tile's offset refresh (vtable
    /// `+0x88`, `0x421750`) copies offsets that the reset has just copied.
    /// The redraw (`0x434101`) and the copied highlight bits (`0x4320da`)
    /// are presentation.
    pub(super) fn create_tile_cursor(&self, world: &mut World, held: u16) -> Result<u16, Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        let is_group = world
            .objects
            .get(&held)
            .ok_or_else(|| fail(held, Trap::native(10, "missing held object")))?
            .multipart
            .is_some();
        let held_parts = if is_group {
            self.parts(world, held).map_err(|t| fail(held, t))?
        } else {
            vec![held]
        };
        // Step 1: every tile is built before any is reset.
        let mut tiles: Vec<(u16, u16)> = Vec::with_capacity(held_parts.len());
        for &part_id in &held_parts {
            let id = (1..=i16::MAX as u16)
                .find(|id| !world.objects.contains_key(id))
                .ok_or_else(|| fail(0, Trap::unsupported("no unused object ID".into())))?;
            let tile = if is_group {
                Some(tiles.first().map(|&(lead, _)| lead))
            } else {
                None
            };
            self.machine(world, id, 0, false)
                .construct_tile_cursor(TILE_CURSOR_GUID, tile)
                .map_err(|trap| fail(id, trap))?;
            tiles.push((id, part_id));
        }
        // Step 3's tile (`held` is always one of the parts), found first
        // so that a refusal leaves the cursor unreset.
        let held_at = tiles
            .iter()
            .position(|&(_, part)| part == held)
            .ok_or_else(|| {
                fail(
                    held,
                    Trap::invalid("no tile cursor wraps the held object".into()),
                )
            })?;
        // Step 2: one reset, on the lead.
        self.reset_tile_cursor(world, &tiles, is_group)?;
        Ok(tiles[held_at].0)
    }

    /// Resets a tile cursor whose tiles are `tiles` (each paired with the
    /// tile of the held object it wraps, `+0x1ac`), as vtable `+0x40`
    /// (`0x42231d`, then `0x423175`) does on its lead with `first_turn`:
    ///
    /// 1. Each tile in turn is reset (`0x431be1`): its storage is reset and
    ///    its thread restarts at Main. The cursor definition's word 10 is 0
    ///    (`0x431d64`), so the same reset then runs its Init (`0x422d46`),
    ///    its first turn if `first_turn` is set (vtable `+0x14`,
    ///    `0x4521f7`) and refreshes its scheduler flags 2 and 8
    ///    (`0x4457ef`).
    /// 2. The cursor takes the held group's offsets (vtable `+0x88`,
    ///    `0x42238d`): each tile copies the offset of the tile it wraps.
    /// 3. Each tile in turn runs Init, its first turn if `first_turn` is
    ///    set, and refreshes flags 2 and 8 again (`0x4231ba..0x42321b`).
    /// 4. Each tile copies the rotation step (`+0x78`, data word 23) and
    ///    facing (`+0x4c`, data word 1) of the tile it wraps
    ///    (`0x42234a..0x422371`).
    pub(super) fn reset_tile_cursor(
        &self,
        world: &mut World,
        tiles: &[(u16, u16)],
        first_turn: bool,
    ) -> Result<(), Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        let inner = self.creating(TILE_CURSOR_GUID)?;
        for &(id, _) in tiles {
            let mut machine = self.machine(world, id, 0, false);
            let guid = machine.me().map_err(|trap| fail(id, trap))?.guid;
            let words = machine
                .definition_words(guid)
                .map_err(|trap| fail(id, trap))?;
            let own_start = machine.reset(words).map_err(|trap| fail(id, trap))?;
            machine.install_main().map_err(|trap| fail(id, trap))?;
            if own_start {
                inner.start_tile_cursor(world, id, first_turn)?;
            }
        }
        for &(id, part) in tiles {
            let multipart_info = world
                .objects
                .get(&part)
                .ok_or_else(|| fail(part, Trap::native(10, "missing held part")))?
                .multipart
                .as_ref()
                .map(|m| (m.offset, m.group));
            if let (Some(cm), Some((offset, group))) = (
                world
                    .objects
                    .get_mut(&id)
                    .and_then(|c| c.multipart.as_mut()),
                multipart_info,
            ) {
                cm.offset = offset;
                cm.group = group;
            }
        }
        for &(id, _) in tiles {
            inner.start_tile_cursor(world, id, first_turn)?;
        }
        for &(id, part) in tiles {
            let (turn_step, facing) = {
                let h = world
                    .objects
                    .get(&part)
                    .ok_or_else(|| fail(part, Trap::native(10, "missing held part")))?;
                (
                    h.data.get(DATA_TURN_STEP).copied().unwrap_or(0),
                    h.data.get(DATA_FACING).copied().unwrap_or(0),
                )
            };
            if let Some(c) = world.objects.get_mut(&id) {
                if let Some(slot) = c.data.get_mut(DATA_TURN_STEP) {
                    *slot = turn_step;
                }
                if let Some(slot) = c.data.get_mut(DATA_FACING) {
                    *slot = facing;
                }
            }
        }
        Ok(())
    }

    /// One cursor tile's Init, its first turn when `first_turn` is set
    /// (vtable `+0x14`, `0x4521f7`: Main runs until it yields, then the
    /// turn's tail), and its scheduler flags 2 and 8 (`0x4457ef`).
    fn start_tile_cursor(&self, world: &mut World, id: u16, first_turn: bool) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        self.init(world, id)?;
        if first_turn {
            self.turn(world, id, crate::factory::TURN_BUDGET)?;
            self.machine(world, id, 0, false).end_turn().map_err(fail)?;
        }
        self.machine(world, id, 0, false)
            .refresh_flags()
            .map_err(fail)
    }

    /// Rotates `id` (or its whole multi-tile group) toward `target_dir` in
    /// steps of its `DATA_TURN_STEP`, updating multipart offsets when
    /// multi-tile.
    pub(super) fn rotate_object_to(
        &self,
        world: &mut World,
        id: u16,
        target_dir: i16,
    ) -> Result<(), Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        let target = target_dir.rem_euclid(8);
        let (current, step, is_group) = {
            let h = world
                .objects
                .get(&id)
                .ok_or_else(|| fail(id, Trap::native(10, "missing object")))?;
            (
                h.data.get(DATA_FACING).copied().unwrap_or(0).rem_euclid(8),
                h.data.get(DATA_TURN_STEP).copied().unwrap_or(0),
                h.multipart.is_some(),
            )
        };
        if current == target || step <= 0 {
            return Ok(());
        }
        let delta = (target - current).rem_euclid(8);
        if delta % step != 0 {
            return Ok(());
        }
        let steps = i32::from(delta / step);
        if is_group {
            // Native `0x421c0d` dispatches to `cTSMultiTileObject::Turn`
            // (`0x422937`), which runs `TakeOff(1)` (`0x422961`) on the group
            // before updating facings and offsets.
            self.turn_group(world, id, steps)?;
        } else {
            self.turn_one(world, id, steps)?;
        }
        Ok(())
    }

    /// Turns `held` by signed `steps` of its `DATA_TURN_STEP`, updating
    /// multipart offsets on both `held` and `cursor` when multi-tile while
    /// leaving `cursor`'s own `data[1]` unchanged (`0x421c0d` + `0x42238d`).
    pub(super) fn turn_held_by(
        &self,
        world: &mut World,
        cursor: u16,
        held: u16,
        steps: i32,
    ) -> Result<(), Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        let is_group = world
            .objects
            .get(&held)
            .ok_or_else(|| fail(held, Trap::native(10, "missing held object")))?
            .multipart
            .is_some();
        if is_group {
            // Native `0x421c0d` dispatches to `cTSMultiTileObject::Turn`
            // (`0x422937`), which runs `TakeOff(1)` (`0x422961`) on the group
            // before updating facings and offsets.
            self.turn_group(world, held, steps)?;
            let parts = self.parts(world, held).map_err(|t| fail(held, t))?;
            // Sync cursor parts' offsets from held parts (`0x42238d`).
            let cursor_parts = self.parts(world, cursor).map_err(|t| fail(cursor, t))?;
            for (&hp, &cp) in parts.iter().zip(cursor_parts.iter()) {
                let offset = world
                    .objects
                    .get(&hp)
                    .and_then(|o| o.multipart.as_ref())
                    .map(|m| m.offset);
                if let (Some(offset), Some(cm)) = (
                    offset,
                    world
                        .objects
                        .get_mut(&cp)
                        .and_then(|o| o.multipart.as_mut()),
                ) {
                    cm.offset = offset;
                }
            }
        } else {
            self.turn_one(world, held, steps)?;
        }
        Ok(())
    }

    /// Rotates `held` toward `target_dir` in steps of its `DATA_TURN_STEP`,
    /// updating multipart offsets on both `held` and `cursor` when multi-tile
    /// while leaving `cursor`'s own `data[1]` unchanged (matching `0x421be4`
    /// when `param_1[0x6b] != 0`).
    fn rotate_held_to(
        &self,
        world: &mut World,
        cursor: u16,
        held: u16,
        target_dir: i16,
    ) -> Result<(), Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        let is_group = world
            .objects
            .get(&held)
            .ok_or_else(|| fail(held, Trap::native(10, "missing held object")))?
            .multipart
            .is_some();
        self.rotate_object_to(world, held, target_dir)?;
        if is_group {
            let parts = self.parts(world, held).map_err(|t| fail(held, t))?;
            // Sync cursor parts' offsets from held parts (`0x42238d`).
            let cursor_parts = self.parts(world, cursor).map_err(|t| fail(cursor, t))?;
            for (&hp, &cp) in parts.iter().zip(cursor_parts.iter()) {
                let offset = world
                    .objects
                    .get(&hp)
                    .and_then(|o| o.multipart.as_ref())
                    .map(|m| m.offset);
                if let (Some(offset), Some(cm)) = (
                    offset,
                    world
                        .objects
                        .get_mut(&cp)
                        .and_then(|o| o.multipart.as_mut()),
                ) {
                    cm.offset = offset;
                }
            }
        }
        Ok(())
    }

    /// Invokes `TakeOff(1)` (`0x421963` → `0x433148`, running OBJf 10
    /// `LEAVING`) unconditionally on `cursor` and `held`, even while off-lot
    /// (`0x42271d`, `0x421bff`).
    pub(super) fn take_off_cursor_and_held_unconditional(
        &self,
        world: &mut World,
        cursor: &BuyCursor,
    ) -> Result<(), Fault> {
        if world.objects.contains_key(&cursor.cursor) {
            self.take_off(world, cursor.cursor, true)?;
        }
        if world.objects.contains_key(&cursor.held) {
            self.take_off(world, cursor.held, true)?;
        }
        Ok(())
    }

    /// Removes `cursor` and `held` from the lot (`0x485c37` / `0x487d4e` →
    /// `0x421963`): whenever `Tile Cursor` (or `held`) is on-lot, calls
    /// `TakeOff(1)` on both `cursor` and `held` unconditionally.
    pub(super) fn remove_cursor_and_held(
        &self,
        world: &mut World,
        cursor: &BuyCursor,
    ) -> Result<(), Fault> {
        let cursor_on_lot = world
            .objects
            .get(&cursor.cursor)
            .is_some_and(|o| on_lot([o.position[0], o.position[1]]));
        let held_on_lot = world.objects.get(&cursor.held).is_some_and(|o| {
            on_lot([o.position[0], o.position[1]]) || o.data.get(2).copied().unwrap_or(0) != 0
        });
        if cursor_on_lot || held_on_lot {
            self.take_off_cursor_and_held_unconditional(world, cursor)?;
        }
        Ok(())
    }

    /// Runs OBJf callback `callback` (`USER_PLACEMENT` = 11 or `USER_PICKUP` =
    /// 12) on `held` (or every part of a multi-tile group) and on every
    /// non-empty object in each part's surface slots (`0x43562f` / `0x422e99`,
    /// `0x435751` / `0x422ff5`).
    fn run_user_callback(
        &self,
        world: &mut World,
        held: u16,
        callback: usize,
    ) -> Result<(), Fault> {
        let fail = |trap| Fault {
            object: held,
            at: None,
            trap,
        };
        let is_group = world
            .objects
            .get(&held)
            .is_some_and(|o| o.multipart.is_some());
        let parts = if is_group {
            self.parts(world, held).map_err(fail)?
        } else {
            vec![held]
        };
        for part in parts {
            self.callback(world, part, callback, 0)?;
            let slot_count = world
                .objects
                .get(&part)
                .map_or(0, |o| o.slots.len().saturating_sub(1));
            for slot in 0..slot_count {
                let child = world
                    .objects
                    .get(&part)
                    .and_then(|o| o.slots.get(slot + 1))
                    .map_or(0, |s| s.object);
                if let Ok(child) = u16::try_from(child)
                    && child != 0
                {
                    self.callback(world, child, callback, 0)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn run_user_placement(&self, world: &mut World, held: u16) -> Result<(), Fault> {
        self.run_user_callback(world, held, function::USER_PLACEMENT)
    }

    pub(super) fn run_user_pickup(&self, world: &mut World, held: u16) -> Result<(), Fault> {
        self.run_user_callback(world, held, function::USER_PICKUP)
    }

    /// Native `UserTestPlace` (`0x435522`, multi-tile `0x422de4`) for ground
    /// placements: checks each part in native order, stopping immediately at
    /// the first refusal (`0x422e82`):
    /// 1. Lot-interior bounds `1..size - 1` and level-1 tile flag `0x20` clear
    ///    (array `8`, `0x43553e..0x435597`).
    /// 2. Base single-tile placement test (`self.test_tile`, `0x4355b5`);
    ///    for a door's or window's tile, its group's whole test and then its
    ///    wall test ([`Interpreter::portal_place_test`], `0x463314`).
    /// 3. Tile-centred coordinates `(x & 0xf) == 8 && (y & 0xf) == 8`
    ///    (`0x4355bc..0x4355cd`).
    pub(super) fn user_test_place_ground(
        &self,
        world: &mut World,
        id: u16,
        pos: [i32; 2],
        level: i32,
    ) -> Result<Result<(), Refusal>, Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let test_one = |world: &mut World,
                        part: u16,
                        at: [i32; 2],
                        part_level: i32|
         -> Result<Result<(), Refusal>, Fault> {
            if !inside_placement_bounds(world, at) {
                return Ok(Err(Refusal::OffLot));
            }
            let a = i8::try_from(at[0] >> 4).unwrap_or(-1);
            let b = i8::try_from(at[1] >> 4).unwrap_or(-1);
            let flags = crate::placement::tile_flags(world, a, b, 1).map_err(fail)?;
            if (flags & 0x20) != 0 {
                return Ok(Err(Refusal::OffLot));
            }
            // A door's or window's tile asks its group's place test
            // (0x4355b5 → vtable +0x54, 0x463314): the whole group's test
            // first (0x46338f → 0x422abb), then its walls plain.
            let portal = world
                .objects
                .get(&part)
                .is_some_and(|o| o.multipart.is_some())
                && self.is_portal_group(world, part).map_err(fail)?;
            if portal {
                if let Err(refusal) = self.place_test(world, part, at, part_level)? {
                    return Ok(Err(refusal));
                }
            } else if let Err(refusal) = self.test_tile(world, part, at, part_level, None)? {
                return Ok(Err(refusal));
            }
            if (at[0] & 0x0f) != 8 || (at[1] & 0x0f) != 8 {
                return Ok(Err(Refusal::Other));
            }
            Ok(Ok(()))
        };
        let Some(selected) = world
            .objects
            .get(&id)
            .and_then(|o| o.multipart.as_ref())
            .map(|m| m.offset)
        else {
            return test_one(world, id, pos, level);
        };
        let origin = [
            pos[0].wrapping_sub(selected[0].wrapping_mul(16)),
            pos[1].wrapping_sub(selected[1].wrapping_mul(16)),
        ];
        let origin_level = level.wrapping_sub(selected[2]);
        for part in self.parts(world, id).map_err(fail)? {
            let offset = world
                .objects
                .get(&part)
                .and_then(|o| o.multipart.as_ref())
                .map(|m| m.offset)
                .ok_or_else(|| fail(Trap::native(10, "missing multipart part")))?;
            let at = [
                origin[0].wrapping_add(offset[0].wrapping_mul(16)),
                origin[1].wrapping_add(offset[1].wrapping_mul(16)),
            ];
            let part_level = origin_level.wrapping_add(offset[2]);
            if let Err(refusal) = test_one(world, part, at, part_level)? {
                return Ok(Err(refusal));
            }
        }
        Ok(Ok(()))
    }

    /// Native `UserTestPlace` (`0x435522`) for container placements: requires
    /// an existing on-lot container, lot-interior bounds and ground flag
    /// `0x20` clear, `fits_in` (`0x4355b5`), tile-centred coordinates
    /// (`0x4355bc..0x4355cd`), and containment slot height not in `5..=7`
    /// (`0x43560c..0x435623`) when `move_objects` override is not active.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn user_fits_in(
        &self,
        world: &mut World,
        id: u16,
        container: u16,
        slot: i32,
        pos: [i32; 2],
        level: i32,
        override_active: bool,
    ) -> Result<SurfaceFit, Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        if !world
            .objects
            .get(&container)
            .is_some_and(|c| on_lot([c.position[0], c.position[1]]))
        {
            return Ok(SurfaceFit::No);
        }
        if !inside_placement_bounds(world, pos) {
            return Ok(SurfaceFit::No);
        }
        let a = i8::try_from(pos[0] >> 4).unwrap_or(-1);
        let b = i8::try_from(pos[1] >> 4).unwrap_or(-1);
        let locked_tile = (crate::placement::tile_flags(world, a, b, 1).map_err(fail)? & 0x20) != 0;
        if locked_tile && !override_active {
            return Ok(SurfaceFit::No);
        }
        if !self.fits_in(world, id, container, slot, pos, level)? {
            return Ok(SurfaceFit::No);
        }
        if (pos[0] & 0x0f) != 8 || (pos[1] & 0x0f) != 8 {
            return Ok(SurfaceFit::No);
        }
        let height = self
            .container_slot_height(world, container, slot)
            .map_err(fail)?;
        let restricted_height = matches!(height, Some(5..=7));
        if restricted_height && !override_active {
            return Ok(SurfaceFit::No);
        }
        Ok(if locked_tile || restricted_height {
            SurfaceFit::Override
        } else {
            SurfaceFit::Strict
        })
    }

    /// Tests whether `held` fits at `[pos, level]` (`0x422050`): first tries
    /// any `retained` surface container at the same tile without re-aligning
    /// facing (`0x422050` line `0x422078`), then runs `UserTestPlace`
    /// (`0x435522` / `0x422de4`, `Some((None, false))`), and — after a
    /// collision refusal (`0x0b`) on a single-tile object — searches compatible
    /// surface slots on that tile (`Some((Some((container_id, slot)), used_override))`),
    /// rejecting slot heights `5..=7` (`0x43560c..0x435623`) unless override is
    /// active and aligning facing via `0x4221e4..0x422280` + `0x43244d`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn test_buy_placement(
        &self,
        world: &mut World,
        cursor: u16,
        held: u16,
        pos: [i32; 2],
        level: i32,
        retained: Option<(u16, i16)>,
        allow_override: bool,
    ) -> Result<Option<PlacementFit>, Fault> {
        let override_active = allow_override && self.move_objects;
        if let Some((container, slot)) = retained {
            let fit = self.user_fits_in(
                world,
                held,
                container,
                i32::from(slot),
                pos,
                level,
                override_active,
            )?;
            if fit != SurfaceFit::No {
                return Ok(Some(PlacementFit {
                    container: Some((container, slot)),
                    used_override: fit == SurfaceFit::Override,
                }));
            }
        }
        match self.user_test_place_ground(world, held, pos, level)? {
            Ok(()) => {
                return Ok(Some(PlacementFit {
                    container: None,
                    used_override: false,
                }));
            }
            Err(Refusal::Collision(_)) => {}
            Err(_) => return Ok(None),
        }
        // Single-tile object fallback after collision (0x0b): check surface
        // containers on this tile using data word 4 (+0x52, allowed heights,
        // `0x4220a5`).
        let (is_group, allowed_heights, current_facing) = {
            let Some(obj) = world.objects.get(&held) else {
                return Ok(None);
            };
            (
                obj.multipart.is_some(),
                obj.data.get(DATA_ALLOWED_HEIGHTS).copied().unwrap_or(0),
                obj.data.get(DATA_FACING).copied().unwrap_or(0),
            )
        };
        if is_group || allowed_heights == 0 {
            return Ok(None);
        }
        let tile = [
            u8::try_from(pos[0] >> 4).unwrap_or(0),
            u8::try_from(pos[1] >> 4).unwrap_or(0),
            u8::try_from(level).unwrap_or(1),
        ];
        let candidates = crate::placement::standing_on(world, tile).map_err(|trap| Fault {
            object: held,
            at: None,
            trap,
        })?;
        for container in candidates {
            let slot_count = world
                .objects
                .get(&container)
                .map_or(0, |o| o.slots.len().saturating_sub(1));
            for slot in 0..slot_count {
                let fit = self.user_fits_in(
                    world,
                    held,
                    container,
                    slot as i32,
                    pos,
                    level,
                    override_active,
                )?;
                if fit != SurfaceFit::No {
                    let target_dir =
                        surface_aligned_direction(world, container, current_facing, level)?;
                    self.rotate_held_to(world, cursor, held, target_dir)?;
                    return Ok(Some(PlacementFit {
                        container: Some((container, slot as i16)),
                        used_override: fit == SurfaceFit::Override,
                    }));
                }
            }
        }
        Ok(None)
    }
}

pub(super) struct PlacementFit {
    pub(super) container: Option<(u16, i16)>,
    pub(super) used_override: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SurfaceFit {
    No,
    Strict,
    Override,
}

/// Computes the surface-aligned facing direction for a single-tile object
/// placed onto `container` (`0x4221e4..0x422280`): uses `container.data[1]`
/// directly for single-tile containers, or walks up to four quarter-turns for
/// a multi-tile container until the tile one step forward is not blocked by an
/// object (`0x43244d`), keeping `fallback_facing` if all four sides are blocked.
fn surface_aligned_direction(
    world: &World,
    container: u16,
    fallback_facing: i16,
    level: i32,
) -> Result<i16, Fault> {
    let Some(cont) = world.objects.get(&container) else {
        return Ok(fallback_facing);
    };
    let mut dir = cont.data.get(DATA_FACING).copied().unwrap_or(0);
    if cont.multipart.is_none() {
        return Ok(dir);
    }
    let origin = [cont.position[0], cont.position[1]];
    for _ in 0..4 {
        let delta = step(dir);
        let probe = [
            origin[0].wrapping_add(delta[0].wrapping_mul(16)),
            origin[1].wrapping_add(delta[1].wrapping_mul(16)),
        ];
        if !tile_blocks_person(world, probe, level).map_err(|trap| Fault {
            object: container,
            at: None,
            trap,
        })? {
            return Ok(dir);
        }
        dir = dir.wrapping_add(2);
    }
    Ok(fallback_facing)
}

/// Checks `0x43244d`: whether any object directly on the tile chain of
/// `[pos, level]` (walking slot `0`, skipping objects held in container slots
/// `1..`, matching `0x43248a` + `0x432823(0)`) blocks a person (when
/// `data[8] & 4 == 0`: blocked if `data[8] & 0x10 == 0`; when
/// `data[8] & 4 != 0`: blocked if `data[8] & 2 != 0`).
fn tile_blocks_person(world: &World, pos: [i32; 2], level: i32) -> Result<bool, Trap> {
    let tx = pos[0] >> 4;
    let ty = pos[1] >> 4;
    if !(0..64).contains(&tx) || !(0..64).contains(&ty) || !(1..=2).contains(&level) {
        return Ok(false);
    }
    let mut current = crate::placement::first_on(world, [tx, ty], level as i8);
    let mut visited = 0usize;
    while let Some(id) = current {
        visited += 1;
        if visited > world.objects.len() {
            return Err(Trap::invalid("the objects on a tile link in a loop".into()));
        }
        let Some(obj) = world.objects.get(&id) else {
            break;
        };
        let flags = obj.data.get(DATA_PLACEMENT_FLAGS).copied().unwrap_or(0) as u16;
        let blocked = if (flags & 0x04) == 0 {
            (flags & 0x10) == 0
        } else {
            (flags & 0x02) != 0
        };
        if blocked {
            return Ok(true);
        }
        current = obj
            .slots
            .first()
            .and_then(|s| u16::try_from(s.object).ok())
            .filter(|&next| next != 0);
    }
    Ok(false)
}
