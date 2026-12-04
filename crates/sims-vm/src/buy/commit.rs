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
    ///   `cursor.held` (e.g. a table with objects still on it, or `data[43] & 8 == 0`,
    ///   neither of which the placement bypass refuses).
    /// - For a new unpaid catalog preview (`!cursor.is_existing()`), cancels
    ///   and deletes both `"Tile Cursor"` and `cursor.held` with `0` refund
    ///   and returns `Ok(Some(None))`.
    /// - For a picked-up existing object (`cursor.is_existing()`), takes off
    ///   both cursor and held if on-lot, refunds `resale_value` to household
    ///   funds, deletes only `"Tile Cursor"`, leaves `cursor.held` detached
    ///   off-lot (`[-16, -16]`) for Undo, and returns `Ok(Some(Some(record)))`
    ///   with `kind = BuyActionKind::Sell`. The record's `before` is the
    ///   pickup's placement with its slot tree (`cursor.origin`); objects
    ///   in the held object's slots go off the lot with it, and only the
    ///   held object's own value is refunded.
    pub fn buy_sell(
        &self,
        world: &mut World,
        cursor: &BuyCursor,
    ) -> Result<Option<Option<BuyPurchase>>, Fault> {
        if !self.can_delete(world, cursor.held)? {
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
        let price = self.resale_value(world, cursor.held)?;
        let refund = self.sell_refund_mode(world, cursor.held)?.refund(price);
        self.remove_cursor_and_held(world, cursor)?;
        spend(world, cursor.budget_category, -refund).map_err(fail)?;
        self.remove_now(world, self.lead_object(world, cursor.cursor))?;
        // `0x487075` → `0x48ba19` recorded the pickup with a child record
        // for each slot occupant (`0x48bb79`), and the finish (`0x487105` →
        // `0x48bcc2(3)`) turns the record and its children into a sale: the
        // record keeps the slot tree from the pickup. Without the placement
        // bypass `CanDelete` has found the slots empty, so the tree is the
        // sold object alone unless they emptied while it was held; with it
        // (`0x43544c`) the occupants went off the lot in their slots, and
        // Undo puts them back (`0x48bfab`).
        let origin = cursor.origin.clone().unwrap_or(BuyPlacement {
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
        Ok(Some(Some(BuyPurchase {
            kind: BuyActionKind::Sell,
            object: held_lead,
            guid: cursor.guid,
            position: origin.position,
            facing: origin.facing,
            container: origin.container,
            // `0x487e85`: the Buy tool's record keeps the unscaled value,
            // which Undo charges (`0x48bd45`) and Redo refunds (`0x48be4b`).
            price,
            budget_category: cursor.budget_category,
            placed: false,
            before: Some(origin),
            after: None,
        })))
    }

    /// Sells a door or window off a wall segment the wall tool demolishes
    /// or builds over (`0x496f84`, called for each segment at `0x4960dc`
    /// and `0x496050`). The wall tool refunds `ftol(value * 0.8f + 0.5f)`
    /// (`0x49707a..0x497099`, factor `0x6681ec`) whatever build list the
    /// portal is in, and adds it to the segment's cost
    /// (`0x4960e9..0x4960f1`, `0x49622d`), not to funds of its own. Its
    /// Undo record (`0x48ba19(id, 3, 0, ..)` at `0x4970c5`) keeps price 0,
    /// so the wall's cost alone carries the money through Undo and Redo.
    ///
    /// The sale is not Buy Mode's pick-up: it makes no tile cursor, asks
    /// neither `CanPickUp` nor `CanDelete` and runs no `USER_PICKUP`. It
    /// only takes the portal off the lot (its virtual function `0x50` with
    /// 1, `0x4970ee`; a group's whole group, `0x422d86`), which leaves it
    /// registered off the lot for Undo.
    ///
    /// `value` is the portal's value as the caller read it (`0x43219a`,
    /// `0x49707a`), before the take-off. Returns the sale's record and the
    /// refund the caller must add to the wall's cost; `Ok(None)` (no such
    /// object) changes nothing.
    pub(crate) fn wall_sell(
        &self,
        world: &mut World,
        id: u16,
        value: i32,
    ) -> Result<Option<(BuyPurchase, i32)>, Fault> {
        if !world.objects.contains_key(&id) {
            return Ok(None);
        }
        let lead = self.lead_object(world, id);
        // The sale's record holds the portal's occupied slots as well
        // (`0x48ba19` → `0x48bb79`), which its Undo puts back with it
        // (`0x48bda2`): no `CanDelete` emptied them.
        let origin = self.capture_placement(world, lead)?;
        let budget_category = self.budget_category(world, lead)?;
        self.take_off(world, lead, true)?;
        let record = BuyPurchase {
            kind: BuyActionKind::Sell,
            object: lead,
            guid: origin.guid,
            position: origin.position,
            facing: origin.facing,
            container: origin.container,
            price: 0,
            budget_category,
            placed: false,
            before: Some(origin),
            after: None,
        };
        Ok(Some((record, SellRefund::Scaled.refund(value))))
    }

    /// Sells the door or window `id` from its wall while the object tool
    /// holds another, as Control-click with the Door or Window Tool does:
    /// the press of the door/window Control drag (`0x48654d..0x4866e2`).
    /// `held` is the class of the object in hand ([`ToolClass`]) and
    /// `budget_category` its category (the tool's `+0x24`).
    ///
    /// The press runs with the tool's `+0x77` set ([`ToolClass::scaled`])
    /// in mode 3 or 4 (`+0x79`, `0x486514..0x486528`), so `held` decides
    /// both the pick and the refund. The caller takes the held cursor off
    /// the lot first (`0x48655f..0x486576`), and finds `id` with
    /// [`crate::boot::Lot::sprite_pick_for`] (`0x4a68a5` → `0x4aa713`). Then:
    ///
    /// 1. `id` must be on the lot and have the data word 40 bit the pick
    ///    for `held`'s mode takes ([`PickFor::wall_drag`]): an object the
    ///    pick cannot return is not sold.
    /// 2. Its catalog master must be in the door list or the window list
    ///    (`0x6e57a8` or `0x6e5790`, `0x48692b` at `0x4865d3` and
    ///    `0x4865e4`), whichever tool is in hand ([`Self::build_list`] 1
    ///    or 2).
    /// 3. It must pass `CanDelete` (its virtual `+0x70`, `0x48662a`;
    ///    [`Self::delete_check`]). With the placement bypass on
    ///    (`move_objects`), it passes at once (`0x43544c`), occupied
    ///    slots included, and the occupants go off the lot in their slots.
    /// 4. The refund is its value (`0x43219a`) as `held` refunds it
    ///    (`0x48663c..0x486665`: nothing without `+0x78`, `ftol(value *
    ///    0.8f + 0.5f)` with `+0x77`), paid into `budget_category`
    ///    (`0x48666d` → `0x4929fb` → `0x46d91c`).
    /// 5. The Undo record (`0x48ba19(id, 3, refund, tool)` at `0x4866a8`)
    ///    keeps the object's placement with its occupied slots
    ///    (`0x48bb79`) and the *scaled* refund as its price, which Undo
    ///    charges back and Redo refunds. (The Hand Tool's sale keeps the
    ///    unscaled value, `0x487e85`; the wall tool's keeps 0.)
    /// 6. The object's `UserPickup(0)` (its virtual `+0x6c`, `0x4866d8`:
    ///    `0x435751`, or `0x422ff5` for a group) runs `USER_PICKUP` on it
    ///    and its slots' objects and takes it off the lot, where it stays
    ///    registered for Undo.
    ///
    /// An `Err` may leave `world` partly changed: callers work on a copy
    /// ([`crate::boot::Lot::buy_sell_wall_object`]).
    ///
    /// Any failed check returns `Ok(None)` and changes nothing, as the
    /// press then does nothing more (`0x486606`, `0x48662f`). An object
    /// whose own build type is 6 sets `[0x6e57d0]` (`0x48660c..0x48661f`),
    /// which sends signal `0x91` when the press ends (`0x4868ff`); that
    /// event is not ported, as for the other tools.
    pub fn sell_wall_object(
        &self,
        world: &mut World,
        id: u16,
        held: ToolClass,
        budget_category: u8,
    ) -> Result<Option<WallObjectSale>, Fault> {
        let Some(pick) = PickFor::wall_drag(held.mode).filter(|_| held.scaled) else {
            return Ok(None);
        };
        let Some(object) = world.objects.get(&id) else {
            return Ok(None);
        };
        if !on_lot([object.position[0], object.position[1]])
            || !pick.finds(crate::pick::flags_of(world, id))
        {
            return Ok(None);
        }
        if !matches!(self.build_list(world, id)?, Some(1 | 2)) {
            return Ok(None);
        }
        if self.delete_check(world, id)?.is_err() {
            return Ok(None);
        }
        let lead = self.lead_object(world, id);
        let fail = |trap| Fault {
            object: lead,
            at: None,
            trap,
        };
        let value = self.resale_value(world, id)?;
        let refund = held.sell_refund().refund(value);
        let origin = self.capture_placement(world, lead)?;
        spend(world, budget_category, -refund).map_err(fail)?;
        self.run_user_pickup(world, lead)?;
        self.take_off(world, lead, true)?;
        Ok(Some(WallObjectSale {
            record: BuyPurchase {
                kind: BuyActionKind::Sell,
                object: lead,
                guid: origin.guid,
                position: origin.position,
                facing: origin.facing,
                container: origin.container,
                price: refund,
                budget_category,
                placed: false,
                before: Some(origin),
                after: None,
            },
            refund,
        }))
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
    ///   Only the object itself must fit: its slot occupants are then put
    ///   back one by one, and one that is refused stays off the lot
    ///   (`0x48bd95..0x48bda8`). A Move still restores its slot tree whole
    ///   or not at all, as the port always has.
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
                // `0x48bd45`: the record's own object first, alone; its slot
                // occupants are records of their own (`0x48bb79`).
                let own = BuyPlacement {
                    children: Vec::new(),
                    ..target.clone()
                };
                let Some(id) = self.restore_placement(world, &own, true, self.move_objects)? else {
                    return Ok(false);
                };
                spend(world, purchase.budget_category, purchase.price).map_err(fail)?;
                purchase.object = id;
                purchase.placed = true;
                // `0x48bd95..0x48bda8`: then each occupant's record is undone
                // on its own, its result ignored, so one refused occupant
                // stays off the lot and neither the parent nor the charge
                // is rolled back.
                self.undo_sold_children(world, &target)?;
                Ok(true)
            }
        }
    }

    /// Undoes the sale records of `placement`'s slot occupants, each on its
    /// own (`0x48bd95..0x48bda8`, records made at `0x48bb79` with price 0):
    /// `0x48c053` puts the occupant back where the pickup found it
    /// (`0x48bfab`), and each record's own occupants follow whether it was
    /// put back or not. A refused occupant is picked up again (`0x48c0ea`)
    /// and stays off the lot.
    ///
    /// The record names its object by ID. 1.91 names it through the Undo
    /// object registry (`0x48c144`); an occupant deleted since is made again
    /// from its GUID (`0x440b2d`) and refused unless it gets the recorded ID
    /// (`0x48c09a`). The port takes an object at the ID with another GUID
    /// as such a deleted occupant whose ID was reused: making it again could
    /// not get the ID, so it is refused without being made.
    fn undo_sold_children(&self, world: &mut World, placement: &BuyPlacement) -> Result<(), Fault> {
        for child in &placement.children {
            match world.objects.get(&child.object).map(|o| o.guid) {
                Some(guid) if guid == child.guid => {
                    self.undo_sold_child(world, child)?;
                }
                Some(_) => {}
                // `0x440b2d` making nothing is the occupant's refusal
                // (`0x48c08e..0x48c091`), and the walk goes on.
                None => match self.try_create(world, child.guid)? {
                    Some(made) if made == child.object => {
                        self.undo_sold_child(world, child)?;
                    }
                    Some(made) => {
                        // 1.91 leaves the stray instance registered; the
                        // port drops it, since no record names it.
                        self.remove_now(world, made)?;
                    }
                    None => {}
                },
            }
            self.undo_sold_children(world, child)?;
        }
        Ok(())
    }

    /// One occupant's `0x48c053` → `0x48bfab`, its object present: put back
    /// in its slot, or picked up again and left off the lot (`0x48c0ea`).
    fn undo_sold_child(&self, world: &mut World, child: &BuyPlacement) -> Result<(), Fault> {
        let [x, y, level] = child.position;
        if !(1..=2).contains(&level) || !on_lot([x, y]) || !inside_placement_bounds(world, [x, y]) {
            // `0x48bfab` picks it up (`0x48bfcb`) and turns it
            // (`0x48bfce..0x48bfed`) before its test refuses the place, and
            // `0x48c0ea` picks it up again.
            self.run_user_pickup(world, child.object)?;
            self.take_off(world, child.object, true)?;
            self.rotate_object_to(world, child.object, child.facing)?;
            self.run_user_pickup(world, child.object)?;
            self.take_off(world, child.object, true)?;
            return Ok(());
        }
        let own = BuyPlacement {
            children: Vec::new(),
            ..child.clone()
        };
        self.restore_placement(world, &own, true, self.move_objects)?;
        Ok(())
    }

    /// Redoes a previously undone Buy Mode action (Buy, Move, or Sell;
    /// `0x48bdfe`).
    ///
    /// - **Buy (`kind == Buy`):** reuses the detached instance (or creates a
    ///   fallback), places it via `0x48bfab`, and re-deducts `price`.
    /// - **Move (`kind == Move`):** restores the on-lot object (and any surface
    ///   children) to `after` via `0x48bfab` with no funds change.
    /// - **Sell (`kind == Sell`):** detaches the object off-lot
    ///   (`USER_PICKUP`, then `take_off`) and refunds `price`. There is no
    ///   `CanDelete`: an object put in its slots since the sale, which the
    ///   record does not name, goes off the lot in its slot with it
    ///   (`0x48c0ea` → `0x435751`).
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
                // `0x48be3c` → `0x48c0ea` picks the object up again
                // (`UserPickup(1)`, `0x48c112`) with no `CanDelete` test,
                // which only the sale's own path asks: a wall tool's sale,
                // which never asked it, redoes all the same.
                if !purchase.placed
                    || !world
                        .objects
                        .get(&purchase.object)
                        .is_some_and(|o| on_lot([o.position[0], o.position[1]]))
                {
                    return Ok(false);
                }
                // The record's slot occupants are redone first, each its own
                // record (`0x48be25..0x48be37`, made at `0x48bb79`), whose
                // result the walk ignores.
                if let Some(before) = &purchase.before {
                    self.redo_sold_children(world, before)?;
                }
                self.run_user_pickup(world, purchase.object)?;
                self.take_off(world, purchase.object, true)?;
                spend(world, purchase.budget_category, -purchase.price).map_err(fail)?;
                purchase.placed = false;
                Ok(true)
            }
        }
    }

    /// Redoes the sale records of `placement`'s slot occupants, each after
    /// its own (`0x48be25..0x48be37`): picks each one up again (`0x48c0ea`,
    /// `UserPickup(1)` at `0x48c112`), on the lot or not, so one an Undo
    /// left off the lot is picked up all the same. An occupant gone since
    /// is skipped (`0x48c103`, its registry entry empty); as at Undo, an
    /// object at the ID with another GUID is taken for one.
    fn redo_sold_children(&self, world: &mut World, placement: &BuyPlacement) -> Result<(), Fault> {
        for child in &placement.children {
            self.redo_sold_children(world, child)?;
            if world
                .objects
                .get(&child.object)
                .is_some_and(|o| o.guid == child.guid)
            {
                self.run_user_pickup(world, child.object)?;
                self.take_off(world, child.object, true)?;
            }
        }
        Ok(())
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
        // A child is deleted only while its ID still holds its GUID: an
        // object at the ID with another GUID took a deleted occupant's ID,
        // and 1.91 deletes only what the registry entry still points to
        // (`0x48c23a..0x48c258`).
        fn collect_children(placement: &BuyPlacement, ids: &mut Vec<(u16, Option<u32>)>) {
            for child in &placement.children {
                collect_children(child, ids);
                ids.push((child.object, Some(child.guid)));
            }
        }
        for purchase in purchases {
            // The port's rule: only `Buy` and `Sell` records own objects to
            // delete. Native differs: `0x48c2ff` drops a per-object reference
            // that Move records hold too, and on the last one `0x48c20e`
            // deletes the object if it is off the lot (`0x432595`), with no
            // detached marker read (see
            // `docs/decisions/20261202-fix-buy-redo-sell-occupied-desk.md`).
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
            ids.push((purchase.object, None));
            for (id, guid) in ids {
                if keep.contains(&id) {
                    continue;
                }
                if world.objects.get(&id).is_some_and(|o| {
                    !on_lot([o.position[0], o.position[1]]) && guid.is_none_or(|g| o.guid == g)
                }) {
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
