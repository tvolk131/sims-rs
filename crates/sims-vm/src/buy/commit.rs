//! Buying, selling, undoing and redoing purchases, and cancelling.

use super::*;

impl Interpreter<'_> {
    /// Commits a valid Buy Mode placement (`0x486ada` → `0x421a0e` →
    /// `0x43562f` / `0x422e99`, `0x4929fb` → `0x46d91c`): removes and deletes
    /// the `"Tile Cursor"`, places the held object permanently at its
    /// validated tile/container, runs OBJf function 11 (`USER_PLACEMENT`) on
    /// the object (and every group tile / held child), deducts its price
    /// from household funds, and returns the recorded [`BuyPurchase`] for
    /// Undo/Redo (`0x48ba19` / `0x48beb5`).
    pub fn buy_commit_record(
        &self,
        world: &mut World,
        cursor: &BuyCursor,
    ) -> Result<BuyPurchase, Fault> {
        let held = cursor.held;
        let fail = |trap| Fault {
            object: held,
            at: None,
            trap,
        };
        if !cursor.valid {
            return Err(fail(Trap::invalid(
                "cannot commit Buy Mode placement at an invalid location".into(),
            )));
        }
        if !world
            .objects
            .get(&cursor.held)
            .is_some_and(|o| on_lot([o.position[0], o.position[1]]))
            || cursor.container.is_some_and(|(cid, _)| {
                !world
                    .objects
                    .get(&cid)
                    .is_some_and(|o| on_lot([o.position[0], o.position[1]]))
            })
        {
            return Err(fail(Trap::invalid(
                "cannot commit Buy Mode placement: held object or surface container is off-lot"
                    .into(),
            )));
        }
        let [x, y, level] = cursor.position;
        if !(1..=2).contains(&level)
            || !self.all_parts_within_lot_bounds(world, cursor.held, [x, y], level)?
        {
            return Err(fail(Trap::invalid(
                "cannot commit Buy Mode placement: target position or level is out of bounds"
                    .into(),
            )));
        }
        if cursor.price > 0 && cursor.price > available_funds(world) {
            return Err(fail(Trap::invalid(
                "cannot commit Buy Mode placement: insufficient funds".into(),
            )));
        }
        if cursor.placed_via_override {
            let mut check_world = world.clone();
            self.remove_cursor_and_held(&mut check_world, cursor)?;
            let still_valid = match (self.move_objects, cursor.container) {
                (true, None) => {
                    self.user_test_place_ground_override(&check_world, cursor.held, [x, y], level)?
                }
                (false, None) => self
                    .user_test_place_ground(&mut check_world, cursor.held, [x, y], level)?
                    .is_ok(),
                (_, Some((cid, slot))) => {
                    self.user_fits_in(
                        &mut check_world,
                        cursor.held,
                        cid,
                        i32::from(slot),
                        [x, y],
                        level,
                        self.move_objects,
                    )? != SurfaceFit::No
                }
            };
            if !still_valid {
                return Err(fail(Trap::invalid(
                    "cannot commit Buy Mode placement: preview requires move_objects override"
                        .into(),
                )));
            }
        }
        self.remove_cursor_and_held(world, cursor)?;
        self.remove_now(world, self.lead_object(world, cursor.cursor))?;
        let place = Place {
            on_lot: true,
            position: [x, y],
            container: cursor.container.map(|(id, _)| id),
            slot: cursor.container.map_or(-1, |(_, slot)| i32::from(slot)),
            level,
        };
        self.put(world, cursor.held, place, true)?;
        let held_lead = self.lead_object(world, cursor.held);
        self.run_user_placement(world, held_lead)?;
        if !cursor.is_existing() {
            if cursor.price > 0 && cursor.price > available_funds(world) {
                return Err(fail(Trap::invalid(
                    "cannot commit Buy Mode placement: insufficient funds".into(),
                )));
            }
            spend(world, cursor.budget_category, cursor.price).map_err(fail)?;
        }
        let after = self.capture_placement(world, held_lead)?;
        let kind = if cursor.is_existing() {
            BuyActionKind::Move
        } else {
            BuyActionKind::Buy
        };
        Ok(BuyPurchase {
            kind,
            object: held_lead,
            guid: cursor.guid,
            position: after.position,
            facing: after.facing,
            container: after.container,
            price: if cursor.is_existing() {
                0
            } else {
                cursor.price
            },
            budget_category: cursor.budget_category,
            placed: true,
            before: cursor.origin.clone(),
            after: Some(after),
        })
    }

    /// Commits a valid Buy Mode placement and returns the placed object's ID.
    pub fn buy_commit(&self, world: &mut World, cursor: &BuyCursor) -> Result<u16, Fault> {
        self.buy_commit_record(world, cursor).map(|p| p.object)
    }

    /// Sells or deletes the held Buy Mode object (`0x487e18` → `0x435440` /
    /// `0x423135`, `0x43219a`, `0x46d91c`, `0x487105`).
    ///
    /// - Returns `Ok(None)` without mutating `world` if `can_delete` refuses
    ///   `cursor.held` (e.g. a table with objects still on it, or `data[43] & 8 == 0`).
    /// - For a new unpaid catalog preview (`!cursor.is_existing()`), cancels
    ///   and deletes both `"Tile Cursor"` and `cursor.held` with `0` refund
    ///   and returns `Ok(Some(None))`.
    /// - For a picked-up existing object (`cursor.is_existing()`), takes off
    ///   both cursor and held if on-lot, refunds `resale_value` to household
    ///   funds, deletes only `"Tile Cursor"`, leaves `cursor.held` detached
    ///   off-lot (`[-16, -16]`) for Undo, and returns `Ok(Some(Some(record)))`
    ///   with `kind = BuyActionKind::Sell`.
    pub fn buy_sell(
        &self,
        world: &mut World,
        cursor: &BuyCursor,
    ) -> Result<Option<Option<BuyPurchase>>, Fault> {
        self.sell_held(world, cursor, Sale::BuyTool)
    }

    /// Sells a portal a wall demolition takes away (`0x496f84`, called
    /// for each demolished segment at `0x4960dc`). The wall tool refunds
    /// `ftol(value * 0.8f + 0.5f)` (`0x49707a..0x497099`, factor
    /// `0x6681ec`) whatever build list the portal is in, and adds it to
    /// the segment's cost (`0x4960e9..0x4960f1`, `0x49622d`), not to
    /// funds of its own. Its Undo record (`0x48ba19(id, 3, 0, ..)` at
    /// `0x4970c5`) keeps price 0, so the wall's cost alone carries the
    /// money through Undo and Redo.
    ///
    /// `value` is the portal's value as the caller read it before picking
    /// it up: the native sale reads it first (`0x49707a`), before the
    /// take-off. Returns what [`Self::buy_sell`] does, with the refund the
    /// caller must add to the wall's cost: `Ok(None)` changes nothing.
    pub(crate) fn wall_sell(
        &self,
        world: &mut World,
        cursor: &BuyCursor,
        value: i32,
    ) -> Result<Option<(Option<BuyPurchase>, i32)>, Fault> {
        let refund = std::cell::Cell::new(0);
        let sold = self.sell_held(
            world,
            cursor,
            Sale::WallTool {
                refund: &refund,
                value,
            },
        )?;
        Ok(sold.map(|record| (record, refund.get())))
    }

    fn sell_held(
        &self,
        world: &mut World,
        cursor: &BuyCursor,
        sale: Sale<'_>,
    ) -> Result<Option<Option<BuyPurchase>>, Fault> {
        // The wall tool's sale deletes without Buy Mode's check
        // (`0x496f84`); demolition asked `CanDelete` before (`0x495128`).
        if !matches!(sale, Sale::WallTool { .. }) && !self.can_delete(world, cursor.held)? {
            return Ok(None);
        }
        if !cursor.is_existing() {
            self.buy_cancel(world, cursor)?;
            return Ok(Some(None));
        }
        let held_lead = self.lead_object(world, cursor.held);
        let fail = |trap| Fault {
            object: held_lead,
            at: None,
            trap,
        };
        // `0x487e71`: the value is read from the held object (`0x43219a`
        // resolves a tile to its group's lead) and the refund mode from its
        // catalog master before both leave the lot.
        let (refund, price) = match sale {
            Sale::BuyTool => {
                let value = self.resale_value(world, cursor.held)?;
                (
                    self.sell_refund_mode(world, cursor.held)?.refund(value),
                    value,
                )
            }
            Sale::WallTool { value, .. } => (SellRefund::Scaled.refund(value), 0),
        };
        self.remove_cursor_and_held(world, cursor)?;
        match sale {
            Sale::BuyTool => spend(world, cursor.budget_category, -refund).map_err(fail)?,
            Sale::WallTool { refund: out, .. } => out.set(refund),
        }
        self.remove_now(world, self.lead_object(world, cursor.cursor))?;
        let mut origin = cursor.origin.clone().unwrap_or(BuyPlacement {
            object: held_lead,
            guid: cursor.guid,
            position: cursor.position,
            facing: world
                .objects
                .get(&held_lead)
                .and_then(|o| o.data.get(DATA_FACING).copied())
                .unwrap_or(0)
                .rem_euclid(8),
            container: cursor.container,
            children: Vec::new(),
        });
        // `can_delete` already verified all surface slots on `held_lead` are
        // empty right now, so a `Sell` record owns only the sold object itself
        // and never any previously-present children that were moved or sold.
        origin.children.clear();
        Ok(Some(Some(BuyPurchase {
            kind: BuyActionKind::Sell,
            object: held_lead,
            guid: cursor.guid,
            position: origin.position,
            facing: origin.facing,
            container: origin.container,
            // `0x487e85`: the Buy tool's record keeps the unscaled value,
            // which Undo charges (`0x48bd45`) and Redo refunds (`0x48be4b`).
            // The wall tool's keeps 0 (`0x4970c5`).
            price,
            budget_category: cursor.budget_category,
            placed: false,
            before: Some(origin),
            after: None,
        })))
    }

    /// Restores a single [`BuyPlacement`] and recursively restores all of its
    /// surface children (`0x48bfab`). Returns `Ok(Some(id))` if the root
    /// placement and every surface child succeeded, or `Ok(None)` if any was
    /// refused (rolling back any partial parent/sibling placement atomically).
    fn restore_placement(
        &self,
        world: &mut World,
        target: &BuyPlacement,
        allow_create: bool,
        allow_override: bool,
    ) -> Result<Option<u16>, Fault> {
        let [x, y, level] = target.position;
        if !(1..=2).contains(&level) || !on_lot([x, y]) || !inside_placement_bounds(world, [x, y]) {
            return Ok(None);
        }
        let snapshot = (!target.children.is_empty()).then(|| world.clone());
        let (id, created_fresh) = if world.objects.contains_key(&target.object) {
            (target.object, false)
        } else if allow_create {
            (self.create(world, target.guid)?, true)
        } else {
            return Ok(None);
        };
        // Native `0x48bfab` line `0x48bfcb`: invoke `UserPickup(0)` (`0x435751`
        // / `0x422ff5` -> OBJf 12 + take-off `0x435835` -> OBJf 10 `LEAVING`)
        // on the instance before rotating or testing placement.
        self.run_user_pickup(world, id)?;
        self.take_off(world, id, true)?;
        self.rotate_object_to(world, id, target.facing)?;
        let fits = match target.container {
            Some((cid, slot)) => {
                self.user_fits_in(
                    world,
                    id,
                    cid,
                    i32::from(slot),
                    [x, y],
                    level,
                    allow_override,
                )? != SurfaceFit::No
            }
            None => {
                self.user_test_place_ground(world, id, [x, y], level)?
                    .is_ok()
                    || (allow_override
                        && self.user_test_place_ground_override(world, id, [x, y], level)?)
            }
        };
        if !fits {
            if created_fresh {
                self.remove_now(world, id)?;
            } else if allow_create {
                // Native `0x48c053` calls `0x48c0ea` when `0x48bfab` returns
                // `0`, invoking `USER_PICKUP` (OBJf 12) and `take_off` (OBJf 10
                // `LEAVING`) again before the refused record transfers to Undo.
                self.run_user_pickup(world, id)?;
                self.take_off(world, id, true)?;
            }
            return Ok(None);
        }
        let place = Place {
            on_lot: true,
            position: [x, y],
            container: target.container.map(|(cid, _)| cid),
            slot: target.container.map_or(-1, |(_, slot)| i32::from(slot)),
            level,
        };
        self.put(world, id, place, true)?;
        self.run_user_placement(world, id)?;
        for child in &target.children {
            if self
                .restore_placement(world, child, allow_create, allow_override)?
                .is_none()
            {
                if let Some(saved) = snapshot {
                    *world = saved;
                }
                if allow_create && !created_fresh {
                    self.run_user_pickup(world, id)?;
                    self.take_off(world, id, true)?;
                }
                return Ok(None);
            }
        }
        Ok(Some(id))
    }

    /// Undoes a committed Buy Mode action (Buy, Move, or Sell; `0x48bd21`).
    ///
    /// - **Buy (`kind == Buy`):** runs `USER_PICKUP` + `take_off` (detaching
    ///   off-lot for Redo) and refunds `price`.
    /// - **Move (`kind == Move`):** restores the on-lot object (and any surface
    ///   children) to `before` via `0x48bfab` with no funds change.
    /// - **Sell (`kind == Sell`):** restores the detached object to `before`
    ///   via `0x48c053` → `0x48bfab` and charges back `price`, the unscaled
    ///   value the sale recorded (`0x487e85`), with no test of the funds.
    pub fn buy_undo_purchase(
        &self,
        world: &mut World,
        purchase: &mut BuyPurchase,
    ) -> Result<bool, Fault> {
        let fail = |trap| Fault {
            object: purchase.object,
            at: None,
            trap,
        };
        match purchase.kind {
            BuyActionKind::Buy => {
                if !purchase.placed
                    || !world
                        .objects
                        .get(&purchase.object)
                        .is_some_and(|o| on_lot([o.position[0], o.position[1]]))
                {
                    return Ok(false);
                }
                self.run_user_pickup(world, purchase.object)?;
                self.take_off(world, purchase.object, true)?;
                spend(world, purchase.budget_category, -purchase.price).map_err(fail)?;
                purchase.placed = false;
                Ok(true)
            }
            BuyActionKind::Move => {
                let Some(before) = purchase.before.clone() else {
                    return Ok(false);
                };
                if !all_placement_objects_on_lot(world, &before) {
                    return Ok(false);
                }
                let Some(id) = self.restore_placement(world, &before, false, self.move_objects)?
                else {
                    return Ok(false);
                };
                purchase.object = id;
                purchase.position = before.position;
                purchase.facing = before.facing;
                purchase.container = before.container;
                purchase.placed = true;
                Ok(true)
            }
            BuyActionKind::Sell => {
                // `0x48bd45` → `0x48bdbd` charges the value back with no test
                // of the funds (`0x4929b8` is never called), so Undo may take
                // the household below zero.
                if purchase.placed {
                    return Ok(false);
                }
                let target = purchase.before.clone().unwrap_or(BuyPlacement {
                    object: purchase.object,
                    guid: purchase.guid,
                    position: purchase.position,
                    facing: purchase.facing,
                    container: purchase.container,
                    children: Vec::new(),
                });
                if let Some(existing) = world.objects.get(&target.object)
                    && on_lot([existing.position[0], existing.position[1]])
                {
                    return Ok(false);
                }
                let Some(id) = self.restore_placement(world, &target, true, self.move_objects)?
                else {
                    return Ok(false);
                };
                spend(world, purchase.budget_category, purchase.price).map_err(fail)?;
                purchase.object = id;
                purchase.placed = true;
                Ok(true)
            }
        }
    }

    /// Redoes a previously undone Buy Mode action (Buy, Move, or Sell;
    /// `0x48bdfe`).
    ///
    /// - **Buy (`kind == Buy`):** reuses the detached instance (or creates a
    ///   fallback), places it via `0x48bfab`, and re-deducts `price`.
    /// - **Move (`kind == Move`):** restores the on-lot object (and any surface
    ///   children) to `after` via `0x48bfab` with no funds change.
    /// - **Sell (`kind == Sell`):** detaches the object off-lot (`USER_PICKUP`
    ///   + `take_off`) and refunds `price`.
    pub fn buy_redo_purchase(
        &self,
        world: &mut World,
        purchase: &mut BuyPurchase,
    ) -> Result<bool, Fault> {
        let fail = |trap| Fault {
            object: purchase.object,
            at: None,
            trap,
        };
        match purchase.kind {
            BuyActionKind::Buy => {
                // `0x48be6b` → `0x48bdbd` charges the price again with no
                // test of the funds, so Redo may take the household below zero.
                if purchase.placed {
                    return Ok(false);
                }
                let target = purchase.after.clone().unwrap_or(BuyPlacement {
                    object: purchase.object,
                    guid: purchase.guid,
                    position: purchase.position,
                    facing: purchase.facing,
                    container: purchase.container,
                    children: Vec::new(),
                });
                if let Some(existing) = world.objects.get(&target.object)
                    && on_lot([existing.position[0], existing.position[1]])
                {
                    return Ok(false);
                }
                let Some(id) = self.restore_placement(world, &target, true, self.move_objects)?
                else {
                    return Ok(false);
                };
                spend(world, purchase.budget_category, purchase.price).map_err(fail)?;
                purchase.object = id;
                purchase.placed = true;
                Ok(true)
            }
            BuyActionKind::Move => {
                let Some(after) = purchase.after.clone() else {
                    return Ok(false);
                };
                if !all_placement_objects_on_lot(world, &after) {
                    return Ok(false);
                }
                let Some(id) = self.restore_placement(world, &after, false, self.move_objects)?
                else {
                    return Ok(false);
                };
                purchase.object = id;
                purchase.position = after.position;
                purchase.facing = after.facing;
                purchase.container = after.container;
                purchase.placed = true;
                Ok(true)
            }
            BuyActionKind::Sell => {
                if !purchase.placed
                    || !world
                        .objects
                        .get(&purchase.object)
                        .is_some_and(|o| on_lot([o.position[0], o.position[1]]))
                    || !self.can_delete(world, purchase.object)?
                {
                    return Ok(false);
                }
                self.run_user_pickup(world, purchase.object)?;
                self.take_off(world, purchase.object, true)?;
                spend(world, purchase.budget_category, -purchase.price).map_err(fail)?;
                purchase.placed = false;
                Ok(true)
            }
        }
    }

    /// Deletes any detached (off-lot) instances referenced by discarded undo
    /// or redo history records (`0x48c20e` / `0x48c258`), leaving on-lot
    /// objects and any object IDs still referenced by surviving history or an
    /// active cursor (`keep`) untouched.
    pub fn buy_purge_detached(
        &self,
        world: &mut World,
        purchases: &[BuyPurchase],
        keep: &BTreeSet<u16>,
    ) -> Result<(), Fault> {
        fn collect_children(placement: &BuyPlacement, ids: &mut Vec<u16>) {
            for child in &placement.children {
                collect_children(child, ids);
                ids.push(child.object);
            }
        }
        for purchase in purchases {
            // Native `0x48c20e` deletes only instances marked detached by
            // `0x48c0ea` (`Buy` undone or `Sell` committed/redone). A `Move`
            // record never owns a detached object for deletion.
            if purchase.kind == BuyActionKind::Move {
                continue;
            }
            let mut ids = Vec::new();
            if let Some(before) = &purchase.before {
                collect_children(before, &mut ids);
            }
            if let Some(after) = &purchase.after {
                collect_children(after, &mut ids);
            }
            ids.push(purchase.object);
            for id in ids {
                if keep.contains(&id) {
                    continue;
                }
                if world
                    .objects
                    .get(&id)
                    .is_some_and(|o| !on_lot([o.position[0], o.position[1]]))
                {
                    self.remove_now(world, id)?;
                }
            }
        }
        Ok(())
    }

    /// Deletes only `"Tile Cursor"` by object ID (when it still refers to a
    /// `TILE_CURSOR_GUID` object), leaving any other object untouched.
    pub fn buy_discard_tile_cursor_id(
        &self,
        world: &mut World,
        cursor_id: u16,
    ) -> Result<(), Fault> {
        let cur_lead = self.lead_object(world, cursor_id);
        if let Some(obj) = world.objects.get(&cur_lead)
            && obj.guid == TILE_CURSOR_GUID
        {
            if on_lot([obj.position[0], obj.position[1]]) {
                self.take_off(world, cur_lead, true)?;
            }
            self.remove_now(world, cur_lead)?;
        }
        Ok(())
    }

    /// Deletes only `"Tile Cursor"` for a stale existing-object cursor whose
    /// held object was already detached/refunded by an intervening Undo/Sell,
    /// without resurrecting the detached object back onto the lot.
    pub fn buy_discard_tile_cursor(
        &self,
        world: &mut World,
        cursor: &BuyCursor,
    ) -> Result<(), Fault> {
        self.buy_discard_tile_cursor_id(world, cursor.cursor)
    }

    /// Cancels an active Buy Mode cursor (`0x487191` / `0x487105`):
    /// - For a new unpaid catalog preview (`!cursor.is_existing()`): runs
    ///   unconditional `TakeOff(1)` on both the `"Tile Cursor"` and the
    ///   unplaced catalog object before deleting them without charging funds.
    /// - For a picked-up existing object (`cursor.is_existing()`): takes off
    ///   both, deletes ONLY the `"Tile Cursor"`, and restores the held object
    ///   (and any surface children) back to its original pre-pickup placement
    ///   via `0x48bfab` without charging funds.
    pub fn buy_cancel(&self, world: &mut World, cursor: &BuyCursor) -> Result<(), Fault> {
        self.take_off_cursor_and_held_unconditional(world, cursor)?;
        self.remove_now(world, self.lead_object(world, cursor.cursor))?;
        if let Some(origin) = &cursor.origin {
            // Always permit bounds-checked ground override when restoring the
            // captured pre-pickup origin so toggling `move_objects` off mid-drag
            // can never strand an already-overlapped object off-lot.
            if self
                .restore_placement(world, origin, false, true)?
                .is_none()
            {
                return Err(Fault {
                    object: cursor.held,
                    at: None,
                    trap: Trap::invalid(
                        "cannot restore picked-up object to its original placement".into(),
                    ),
                });
            }
        } else {
            self.remove_now(world, self.lead_object(world, cursor.held))?;
        }
        Ok(())
    }
}
