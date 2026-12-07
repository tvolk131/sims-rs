//! Buy mode: the cursor, selling, moving, placing, and undo and redo.

use super::*;

impl Lot {
    /// Starts placing a newly purchased catalog object of catalog master GUID
    /// `guid` (`0x486f5a` → `0x421986` → `0x4215e6` → `0x4226bc`), wrapped
    /// in a `"Tile Cursor"` (`0x00000437`). Returns `Ok(None)` if the
    /// household cannot afford it. The object is taken as armed from the
    /// Buy catalog: [`Lot::buy_start_from`] names the catalog.
    pub fn buy_start(
        &mut self,
        guid: u32,
        level: i32,
        direction: i16,
    ) -> Result<Option<BuyCursor>, OrderError> {
        self.buy_start_from(guid, level, direction, CatalogSource::Buy)
    }

    /// [`Lot::buy_start`] for an object armed from `source`
    /// ([`Interpreter::buy_start_from`]): from a Build Mode list
    /// (`0x4878f3`'s modes 3 to 9) the cursor keeps buying
    /// ([`BuyCursor::keep_buying`]) whatever the object's word 96 says.
    pub fn buy_start_from(
        &mut self,
        guid: u32,
        level: i32,
        direction: i16,
        source: CatalogSource,
    ) -> Result<Option<BuyCursor>, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if self.active_buy_cursor.is_some() {
            return Ok(None);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut cursor = interpreter
            .buy_start_from(&mut world, guid, level, direction, source)
            .map_err(OrderError::Refused)?;
        if let Some(cur) = &mut cursor {
            let token = alloc_buy_cursor_token();
            cur.token = token;
            let cursor_lead = interpreter.lead_object(&world, cur.cursor);
            let held_lead = interpreter.lead_object(&world, cur.held);
            let mut owned_ids = BTreeSet::new();
            crate::buy::collect_cursor_ids(cur, &mut owned_ids);
            owned_ids.insert(held_lead);
            owned_ids.remove(&cur.cursor);
            owned_ids.remove(&cursor_lead);
            self.active_buy_cursor = Some(ActiveBuyCursor {
                token,
                cursor_lead,
                held_lead,
                existing: false,
                owned_ids,
                cursor: cur.clone(),
            });
        }
        self.world = world;
        Ok(cursor)
    }

    /// Whether existing lot object `id` (or its multi-tile group) can be
    /// picked up with the Buy Mode Hand Tool (`0x4352e8` / `0x422fc9`).
    pub fn can_pick_up(&self, id: u16) -> Result<bool, OrderError> {
        Ok(self.pick_up_check(id)?.is_ok())
    }

    /// Why the Buy Mode Hand Tool refuses to pick up existing lot object
    /// `id` (or its multi-tile group), with the code 1.91 leaves in
    /// `0x6e4acc` ([`Interpreter::pick_up_check`]).
    pub fn pick_up_check(&self, id: u16) -> Result<Result<(), BuyRefusal>, OrderError> {
        self.ready()?;
        self.permission_interpreter()
            .pick_up_check(&self.world, id)
            .map_err(OrderError::Refused)
    }

    /// Whether existing lot object `id` (or its multi-tile group) can be sold
    /// or deleted in Buy Mode (`0x435440` / `0x423122`).
    pub fn can_delete(&self, id: u16) -> Result<bool, OrderError> {
        Ok(self.delete_check(id)?.is_ok())
    }

    /// Why Buy Mode refuses to sell or delete existing lot object `id` (or
    /// its multi-tile group), with the code 1.91 leaves in `0x6e4acc`
    /// ([`Interpreter::delete_check`]).
    pub fn delete_check(&self, id: u16) -> Result<Result<(), BuyRefusal>, OrderError> {
        self.ready()?;
        self.permission_interpreter()
            .delete_check(&self.world, id)
            .map_err(OrderError::Refused)
    }

    /// The interpreter the pickup and delete checks run on.
    fn permission_interpreter(&self) -> Interpreter<'_> {
        Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            // The lockstep interpreter never has the bypass flag on.
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        }
    }

    /// Resale/depreciation value of `id` (`0x43219a`: lead `data[41]`, halved
    /// if any part has `data[15] != 0`).
    pub fn resale_value(&self, id: u16) -> Result<i32, OrderError> {
        self.ready()?;
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        interpreter
            .resale_value(&self.world, id)
            .map_err(OrderError::Refused)
    }

    /// The resale value of `id` ([`Self::resale_value`]) and how selling it
    /// from the Hand Tool refunds that value ([`crate::buy::SellRefund`],
    /// `0x487ae6`).
    pub fn sell_refund(&self, id: u16) -> Result<(i32, crate::buy::SellRefund), OrderError> {
        self.ready()?;
        let interpreter = Interpreter::new(&self.program, &self.catalog, Stream::Global);
        let value = interpreter
            .resale_value(&self.world, id)
            .map_err(OrderError::Refused)?;
        let mode = interpreter
            .sell_refund_mode(&self.world, id)
            .map_err(OrderError::Refused)?;
        Ok((value, mode))
    }

    /// The build-object list (`0x485870`) the catalog master of object `id`
    /// is in: its build type 1..=7, or `None` for an ordinary Buy object
    /// (`0x4878f3`'s tool state 2 when bought from the catalog).
    pub fn build_list(&self, id: u16) -> Result<Option<i16>, OrderError> {
        self.ready()?;
        Interpreter::new(&self.program, &self.catalog, Stream::Global)
            .build_list(&self.world, id)
            .map_err(OrderError::Refused)
    }

    /// Picks up an existing lot object with the Buy Mode Hand Tool
    /// (`0x485f98` → `0x486960` → `0x4215e6` → `0x48ba19`). Returns `Ok(None)`
    /// without changing the lot if `can_pick_up` refuses `id`.
    pub fn buy_pick_up(&mut self, id: u16) -> Result<Option<BuyCursor>, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if self.active_buy_cursor.is_some() {
            return Ok(None);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let lead = interpreter.lead_object(&self.world, id);
        let mut world = self.world.clone();
        let mut cursor = interpreter
            .buy_pick_up(&mut world, id)
            .map_err(OrderError::Refused)?;
        if let Some(cur) = &mut cursor {
            let token = alloc_buy_cursor_token();
            cur.token = token;
            let cursor_lead = interpreter.lead_object(&world, cur.cursor);
            let mut owned_ids = BTreeSet::new();
            crate::buy::collect_cursor_ids(cur, &mut owned_ids);
            owned_ids.insert(lead);
            owned_ids.remove(&cur.cursor);
            owned_ids.remove(&cursor_lead);
            self.active_buy_cursor = Some(ActiveBuyCursor {
                token,
                cursor_lead,
                held_lead: lead,
                existing: true,
                owned_ids,
                cursor: cur.clone(),
            });
            self.world = world;
        }
        Ok(cursor)
    }

    /// Reconciles the active [`BuyCursor`] against `world` (and optional
    /// history-mutated IDs `affected`): if the held object or any owned origin
    /// child was detached, deleted, or mutated by Undo/Redo, or if its `"Tile
    /// Cursor"` disappeared, immediately removes any orphaned `"Tile Cursor"`
    /// on `world` and returns `true` so the caller retires `active_buy_cursor`.
    pub(super) fn reconcile_active_buy_cursor(
        &self,
        interpreter: &Interpreter<'_>,
        world: &mut World,
        affected: Option<&BTreeSet<u16>>,
    ) -> bool {
        let Some(active) = self.active_buy_cursor.as_ref() else {
            return false;
        };
        let cursor_missing = world
            .objects
            .get(&active.cursor_lead)
            .is_none_or(|o| o.guid != crate::TILE_CURSOR_GUID);
        let held_missing = !world.objects.contains_key(&active.held_lead);
        let affected_hit = affected.is_some_and(|ids| !ids.is_disjoint(&active.owned_ids));
        let detached_hit =
            active.existing && self.is_detached_history_object_in(world, active.held_lead);
        if cursor_missing || held_missing || affected_hit || detached_hit {
            if !cursor_missing {
                let _ = interpreter.buy_discard_tile_cursor_id(world, active.cursor_lead);
            }
            return true;
        }
        false
    }

    /// Reconciles `self.active_buy_cursor` against `self.world` directly.
    pub(super) fn sync_active_buy_cursor(&mut self) {
        if self.active_buy_cursor.is_none() {
            return;
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let clear = self.reconcile_active_buy_cursor(&interpreter, &mut world, None);
        if clear {
            self.active_buy_cursor = None;
            self.world = world;
        }
    }

    /// Whether `cursor` matches the lot's single currently active [`BuyCursor`].
    pub(crate) fn is_active_buy_cursor(&self, cursor: &BuyCursor) -> bool {
        cursor.token != 0
            && self.active_buy_cursor.as_ref().is_some_and(|active| {
                active.token == cursor.token
                    && active.cursor.cursor == cursor.cursor
                    && active.cursor.held == cursor.held
                    && active.existing == cursor.is_existing()
            })
    }

    /// Whether `cursor` is still an active [`BuyCursor`].
    fn is_live_buy_cursor(&self, cursor: &BuyCursor) -> bool {
        self.is_active_buy_cursor(cursor)
    }

    /// Whether `id` is currently detached/refunded (`!placed` and off-lot in
    /// `world`) in Buy Mode history (`buy_undo`, `buy_redo`, or `buy_orphans`).
    fn is_detached_history_object_in(&self, world: &World, id: u16) -> bool {
        self.buy_undo
            .iter()
            .chain(self.buy_redo.iter())
            .chain(self.buy_orphans.iter())
            .any(|p| {
                !p.placed
                    && p.object == id
                    && world.objects.get(&id).is_none_or(|o| o.position[0] < 0)
            })
    }

    /// Whether `id` is currently detached/refunded (`!placed` and off-lot) in
    /// Buy Mode history (`buy_undo`, `buy_redo`, or `buy_orphans`).
    fn is_detached_history_object(&self, id: u16) -> bool {
        self.is_detached_history_object_in(&self.world, id)
    }

    /// Returns a copy of `cursor` whose `origin.children` exclude any surface
    /// children that have already been detached/refunded by an intervening
    /// Undo/Sell so snapback never resurrects refunded children for free.
    pub(crate) fn strip_detached_origin_children(&self, cursor: &BuyCursor) -> BuyCursor {
        fn prune(lot: &Lot, placement: &mut crate::BuyPlacement) {
            placement
                .children
                .retain(|c| !lot.is_detached_history_object(c.object));
            for child in &mut placement.children {
                prune(lot, child);
            }
        }
        let mut out = cursor.clone();
        if let Some(origin) = &mut out.origin {
            prune(self, origin);
        }
        out
    }

    /// Sells or deletes the held Buy Mode object (`0x487e18`):
    /// - Returns `Ok(false)` without mutating `world` if `can_delete` refuses
    ///   (or if `cursor` is a stale existing-object cursor whose held object
    ///   was already detached/refunded by Undo/Sell).
    /// - For an unpaid catalog preview, deletes both objects with `0` refund.
    /// - For a picked-up existing object, refunds `resale_value`, deletes only
    ///   `"Tile Cursor"`, leaves the sold object detached off-lot for Undo,
    ///   pushes a `BuyActionKind::Sell` undo record, and purges `buy_redo`.
    pub fn buy_sell(&mut self, cursor: &BuyCursor) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            // The sale asks `CanDelete` as `Self::can_delete` does: an
            // attached lot asks it without the bypass, as lockstep
            // `SellObject` does, so occupied slots refuse all three alike.
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let mut world = self.world.clone();
        let Some(record) = interpreter
            .buy_sell(&mut world, cursor)
            .map_err(OrderError::Refused)?
        else {
            return Ok(false);
        };
        if let Some(sell_record) = record {
            purge_redo_for(
                &interpreter,
                &mut world,
                &self.buy_undo,
                &self.buy_redo,
                &self.build_redo,
                &sell_record,
                None,
            )
            .map_err(OrderError::Refused)?;
            self.world = world;
            keep_removed(&mut self.removed, &ui_effects);
            self.buy_undo.push(sell_record);
            self.buy_redo.clear();
            self.build_redo.clear();
            self.undo_order.push(HistoryKind::Buy);
            self.redo_order.clear();
        } else {
            self.world = world;
            keep_removed(&mut self.removed, &ui_effects);
        }
        self.active_buy_cursor = None;
        Ok(true)
    }

    /// Sells the door or window under `at` from its wall while `cursor`
    /// stays in hand: Control-click with the Door or Window Tool, the press
    /// of the door/window Control drag (`0x48654d..0x4866e2`). `at` and
    /// `rect` are the sprite pick's ([`Lot::sprite_pick`]); the press picks
    /// with [`crate::PickFor::wall_drag`] of the held object's mode
    /// (`0x4a68a5` → `0x4aa713`, at `0x4865a8`), after it has taken the
    /// held cursor off the lot, so the held object is never what it finds.
    ///
    /// - The press acts only with a door or a window in hand: the held
    ///   object's class ([`Interpreter::pick_up_class`]) must be mode 3 or
    ///   4 with `+0x77` (`0x48654d..0x486559`). Otherwise, or for a stale
    ///   `cursor`, it returns `Ok(None)` and changes nothing.
    /// - It takes the held cursor and object off the lot when the cursor is
    ///   on it (`0x48655f..0x486576`, `0x421963`; [`Lot::buy_hide`]),
    ///   whether or not anything is sold. `cursor` is updated.
    /// - It sells what the pick finds, if anything, as
    ///   [`Interpreter::sell_wall_object`] says, paying
    ///   into the held object's category. The sale goes on the Undo stack
    ///   as Buy Mode's (`0x493259`) and clears the Redo stacks, as
    ///   [`Lot::buy_sell`] does. `Ok(Some(sale))` gives the refund, whose
    ///   sound the caller plays.
    /// - Any fault leaves the lot as it was, the cursor included.
    ///
    /// Refused while a co-op session is attached: a co-op peer holds no
    /// cursor in the shared world, and sends the sale as
    /// `BuyBuildEdit::SellObject` instead.
    ///
    /// The held door or window is either one picked up from a wall
    /// ([`Lot::buy_pick_up`]) or a catalog one armed by
    /// [`Lot::buy_start_from`], whose tiles are portal tiles (`0x463050`).
    pub fn buy_sell_wall_object(
        &mut self,
        cursor: &mut BuyCursor,
        at: &crate::PickPoint,
        rect: impl Fn(u16) -> Option<[i32; 4]>,
    ) -> Result<Option<crate::WallObjectSale>, OrderError> {
        self.ready()?;
        if self.coop.is_some() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(
                    "cannot sell a wall object with a held cursor while a co-op session is \
                     attached; send BuyBuildEdit::SellObject"
                        .into(),
                ),
            }));
        }
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(None);
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let held = interpreter
            .pick_up_class(&self.world, cursor.held)
            .map_err(OrderError::Refused)?;
        let Some(kind) = crate::PickFor::wall_drag(held.mode).filter(|_| held.scaled) else {
            return Ok(None);
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        let cursor_on_lot = world
            .objects
            .get(&cursor.cursor)
            .is_some_and(|o| crate::placement::on_lot([o.position[0], o.position[1]]));
        if cursor_on_lot {
            interpreter
                .buy_hide(&mut world, &mut next)
                .map_err(OrderError::Refused)?;
        }
        let sale = match self.sprite_pick_in(&world, kind, at, rect) {
            Some(id) => interpreter
                .sell_wall_object(&mut world, id, held, cursor.budget_category)
                .map_err(OrderError::Refused)?,
            None => None,
        };
        if let Some(sale) = &sale {
            purge_redo_for(
                &interpreter,
                &mut world,
                &self.buy_undo,
                &self.buy_redo,
                &self.build_redo,
                &sale.record,
                Some(&next),
            )
            .map_err(OrderError::Refused)?;
            self.buy_undo.push(sale.record.clone());
            self.buy_redo.clear();
            self.build_redo.clear();
            self.undo_order.push(HistoryKind::Buy);
            self.redo_order.clear();
        }
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(sale)
    }

    /// The pick the door/window Control drag asks for with `cursor` in
    /// hand: [`crate::PickFor::wall_drag`] of its class's mode, when the
    /// class has `+0x77` (the drag's `+0x79`, `0x485a68..0x485a7c`).
    /// `None` when the drag does not run: no door or window in hand, or a
    /// stale cursor. With Control held, a caller uses it to choose between
    /// the drag ([`Lot::buy_sell_wall_object`]) and the usual press, and to
    /// pick for the drag's hover mark.
    pub fn buy_wall_drag(&self, cursor: &BuyCursor) -> Result<Option<crate::PickFor>, OrderError> {
        self.ready()?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(None);
        }
        let held = Interpreter::new(&self.program, &self.catalog, Stream::Global)
            .pick_up_class(&self.world, cursor.held)
            .map_err(OrderError::Refused)?;
        Ok(crate::PickFor::wall_drag(held.mode).filter(|_| held.scaled))
    }

    /// What a co-op peer's door/window Control-click would sell, for it to
    /// send as `BuyBuildEdit::SellObject`. A peer's pickup is only a
    /// preview: `held`, the door or window it shows in hand, stays placed
    /// in the shared world. So this picks as [`Lot::buy_sell_wall_object`]
    /// does after hiding the cursor (`0x48655f..0x486576`), on a copy of
    /// the world with `held`'s whole group taken off the lot: neither its
    /// rectangles nor the first tile's fallback can find it. `None` when
    /// `held` is no door or window the drag runs for
    /// ([`Lot::buy_wall_drag`]), or the pick finds nothing. Nothing on the
    /// lot changes, and it is not refused under co-op.
    pub fn coop_wall_sale_pick(
        &self,
        held: u16,
        at: &crate::PickPoint,
        rect: impl Fn(u16) -> Option<[i32; 4]>,
    ) -> Result<Option<u16>, OrderError> {
        self.ready()?;
        let Some(object) = self.world.objects.get(&held) else {
            return Ok(None);
        };
        if object.person.is_some() {
            return Ok(None);
        }
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let class = interpreter
            .pick_up_class(&self.world, held)
            .map_err(OrderError::Refused)?;
        let Some(kind) = crate::PickFor::wall_drag(class.mode).filter(|_| class.scaled) else {
            return Ok(None);
        };
        let mut world = self.world.clone();
        let lead = interpreter.lead_object(&world, held);
        if world.objects.get(&lead).is_some_and(|o| o.position[0] >= 0) {
            interpreter
                .take_off(&mut world, lead, false)
                .map_err(OrderError::Refused)?;
        }
        Ok(self.sprite_pick_in(&world, kind, at, rect))
    }

    /// Moves an active Buy Mode cursor and its held object to fine lot
    /// coordinates `fine` on `level` (`0x485a2e` → `0x421e72`).
    pub fn buy_move(
        &mut self,
        cursor: &mut BuyCursor,
        fine: [i32; 2],
        level: i32,
    ) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        let valid = interpreter
            .buy_move(&mut world, &mut next, fine, level)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(valid)
    }

    /// Rotates an active Buy Mode cursor's held object to `direction`
    /// (`0x4226bc` → `0x421be4`) and re-evaluates placement.
    /// Turns the held Buy Mode object by signed `steps` of its turn step in
    /// one `cTSTileCursor::Turn(steps)` call (`0x486cb8` → `0x421be4`).
    pub fn buy_turn(&mut self, cursor: &mut BuyCursor, steps: i32) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        let valid = interpreter
            .buy_turn(&mut world, &mut next, steps)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(valid)
    }

    /// Moves the held object to the next surface slot that takes it (the
    /// `/` and `?` keys, `0x486bd7`; [`Interpreter::buy_cycle_slot`]).
    /// Returns whether the key did anything.
    /// Refused while a co-op session is attached: the key changes the
    /// shared world, and no co-op command carries it.
    pub fn buy_cycle_slot(&mut self, cursor: &mut BuyCursor) -> Result<bool, OrderError> {
        self.ready()?;
        if self.coop.is_some() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(
                    "cannot invoke local buy_cycle_slot while co-op session is attached".into(),
                ),
            }));
        }
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        let cycled = interpreter
            .buy_cycle_slot(&mut world, &mut next)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(cycled)
    }

    pub fn buy_rotate(
        &mut self,
        cursor: &mut BuyCursor,
        direction: i16,
    ) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        let valid = interpreter
            .buy_rotate(&mut world, &mut next, direction)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(valid)
    }

    /// Hides an active Buy Mode cursor off the lot when the pointer leaves
    /// the house view (`0x487d4e`).
    pub fn buy_hide(&mut self, cursor: &mut BuyCursor) -> Result<(), OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(());
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        interpreter
            .buy_hide(&mut world, &mut next)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(())
    }

    /// Re-evaluates Buy Mode placement directly at the `"Tile Cursor"`'s
    /// physical `(x, y)` on `level` (`0x485b62..0x485bda` → `0x421e72`).
    pub fn buy_recheck(&mut self, cursor: &mut BuyCursor, level: i32) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        let valid = interpreter
            .buy_recheck(&mut world, &mut next, level)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(valid)
    }

    /// Checks `Tile Cursor` fit in place on `level` and, if it fits, places at
    /// the cursor's physical `(x, y)` without an extra take-off (`0x485e59` →
    /// `0x485e72`).
    pub fn buy_put_if_fits(
        &mut self,
        cursor: &mut BuyCursor,
        level: i32,
    ) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let mut next = cursor.clone();
        let valid = interpreter
            .buy_put_if_fits(&mut world, &mut next, level)
            .map_err(OrderError::Refused)?;
        self.world = world;
        if let Some(active) = self.active_buy_cursor.as_mut() {
            active.cursor = next.clone();
        }
        *cursor = next;
        Ok(valid)
    }

    /// Commits a valid Buy Mode placement (`0x486ada` → `0x421a0e`, `0x46d91c`):
    /// deletes the `"Tile Cursor"`, places the held object permanently, runs
    /// OBJf function 11 (`USER_PLACEMENT`), deducts its price from household
    /// funds, and pushes an undo record (`0x486ada` → `0x493259`, clearing the
    /// redo stack and deleting any detached off-lot redo instances via
    /// `0x48c20e`). Returns the placed object's ID. On error, the lot is left
    /// unchanged so the caller still owns `cursor`.
    pub fn buy_commit(&mut self, cursor: &BuyCursor) -> Result<u16, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Buy mode")?;
        if !self.is_live_buy_cursor(cursor) {
            return Err(OrderError::Refused(crate::Fault {
                object: cursor.held,
                at: None,
                trap: crate::Trap::invalid("cannot commit stale cursor for detached object".into()),
            }));
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let purchase = interpreter
            .buy_commit_record(&mut world, cursor)
            .map_err(OrderError::Refused)?;
        let mut keep = BTreeSet::new();
        crate::buy::collect_buy_ids(&self.buy_undo, &mut keep);
        crate::buy::collect_buy_ids(std::slice::from_ref(&purchase), &mut keep);
        interpreter
            .buy_purge_detached(&mut world, &self.buy_redo, &keep)
            .map_err(OrderError::Refused)?;
        let mut build_redo_detached = Vec::new();
        for entry in &self.build_redo {
            build_redo_detached.extend_from_slice(entry.detached_objects());
        }
        interpreter
            .buy_purge_detached(&mut world, &build_redo_detached, &keep)
            .map_err(OrderError::Refused)?;
        let id = purchase.object;
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        self.buy_undo.push(purchase);
        self.buy_redo.clear();
        self.build_redo.clear();
        self.undo_order.push(HistoryKind::Buy);
        self.redo_order.clear();
        self.active_buy_cursor = None;
        Ok(id)
    }

    /// Whether there is a committed Buy Mode purchase to undo (`0x4cf074`).
    pub fn can_buy_undo(&self) -> bool {
        !self.buy_undo.is_empty()
    }

    /// Whether there is an undone Buy Mode purchase to redo (`0x4cf08c`).
    pub fn can_buy_redo(&self) -> bool {
        !self.buy_redo.is_empty()
    }

    /// Deletes any detached (off-lot) instances referenced by `dropped` from
    /// `self.world` one by one (`0x48c20e` / `0x48c258`). Any still-registered
    /// off-lot instance whose deletion faults is retained in `self.buy_orphans`
    /// so [`Lot::save`] never silently serializes a detached object.
    fn purge_buy_history(&mut self, dropped: &[crate::BuyPurchase], keep: &BTreeSet<u16>) {
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        for purchase in dropped {
            let mut next = self.world.clone();
            match interpreter.buy_purge_detached(&mut next, std::slice::from_ref(purchase), keep) {
                Ok(()) => {
                    self.world = next;
                    keep_removed(&mut self.removed, &ui_effects);
                }
                Err(_) => {
                    // A purge that failed deleted nothing.
                    ui_effects.take();
                    if self
                        .world
                        .objects
                        .get(&purchase.object)
                        .is_some_and(|o| o.position[0] < 0)
                        && !self.buy_orphans.iter().any(|p| p.object == purchase.object)
                    {
                        self.buy_orphans.push(purchase.clone());
                    }
                }
            }
        }
    }

    /// Undoes the most recent committed Buy Mode purchase (`0x4cf2e0` / event
    /// `0xec` → `0x4932fa` → `0x48bd21`): runs OBJf 12 (`USER_PICKUP`), takes
    /// the purchased object off-lot while keeping it registered for Redo
    /// (`0x435751` / `0x422ff5`), refunds its price to household funds and
    /// today's budget category, and pushes it onto the redo stack. Returns
    /// `Ok(false)` when nothing can be undone (clearing the undo stack if the
    /// top record could not be applied, matching `0x4932fa` → `0x493376`).
    /// Refused while a co-op session is attached, as [`Lot::undo`] is.
    pub fn buy_undo(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_history_during_coop("Buy undo")?;
        self.refuse_during_emergency("Buy undo")?;
        if self.buy_undo.is_empty() {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let after_snap =
            if let Some(active) = self.active_buy_cursor.as_ref().filter(|a| a.existing) {
                let live = self.strip_detached_origin_children(&active.cursor);
                interpreter
                    .buy_cancel(&mut world, &live)
                    .map_err(OrderError::Refused)?;
                Some(world.clone())
            } else {
                None
            };
        let snapped_existing = after_snap.is_some();
        let mut purchase = self.buy_undo.pop().expect("checked non-empty");
        match interpreter.buy_undo_purchase(&mut world, &mut purchase) {
            Ok(true) => {
                let mut affected = BTreeSet::new();
                crate::buy::collect_buy_ids(std::slice::from_ref(&purchase), &mut affected);
                let clear = snapped_existing
                    || self.reconcile_active_buy_cursor(&interpreter, &mut world, Some(&affected));
                self.buy_redo.push(purchase);
                if let Some(pos) = self.undo_order.iter().rposition(|&k| k == HistoryKind::Buy) {
                    self.undo_order.remove(pos);
                }
                self.redo_order.push(HistoryKind::Buy);
                if clear {
                    self.active_buy_cursor = None;
                }
                self.world = world;
                keep_removed(&mut self.removed, &ui_effects);
                Ok(true)
            }
            Ok(false) => {
                if let Some(snapped) = after_snap {
                    self.world = snapped;
                    self.active_buy_cursor = None;
                }
                let mut dropped = std::mem::take(&mut self.buy_undo);
                dropped.push(purchase);
                self.undo_order.retain(|&k| k != HistoryKind::Buy);
                let mut keep = BTreeSet::new();
                crate::buy::collect_buy_ids(&self.buy_redo, &mut keep);
                for entry in self.build_undo.iter().chain(self.build_redo.iter()) {
                    crate::buy::collect_buy_ids(entry.detached_objects(), &mut keep);
                }
                self.purge_buy_history(&dropped, &keep);
                self.sync_active_buy_cursor();
                Ok(false)
            }
            Err(fault) => {
                if let Some(snapped) = after_snap {
                    self.world = snapped;
                    self.active_buy_cursor = None;
                }
                let mut dropped = std::mem::take(&mut self.buy_undo);
                dropped.push(purchase);
                self.undo_order.retain(|&k| k != HistoryKind::Buy);
                let mut keep = BTreeSet::new();
                crate::buy::collect_buy_ids(&self.buy_redo, &mut keep);
                for entry in self.build_undo.iter().chain(self.build_redo.iter()) {
                    crate::buy::collect_buy_ids(entry.detached_objects(), &mut keep);
                }
                self.purge_buy_history(&dropped, &keep);
                self.sync_active_buy_cursor();
                Err(OrderError::Refused(fault))
            }
        }
    }

    /// Redoes the most recently undone Buy Mode purchase (`0x4cf317` / event
    /// `0xed` → `0x493338` → `0x48bdfe`): reuses the detached registered
    /// instance (`0x48c07b..0x48c082`), runs `USER_PICKUP` (`0x48bfcb`),
    /// places it, runs `USER_PLACEMENT`, re-deducts its price, and pushes it
    /// back onto the undo stack. When placement is refused (`Ok(false)`),
    /// transfers the refused record to Undo while preserving remaining Redo
    /// entries (`0x48be72` → `0x493353`); on a VM fault (`Err`), clears the
    /// redo stack and deletes detached redo instances (`0x4933a9` → `0x48c20e`).
    /// Refused while a co-op session is attached, as [`Lot::redo`] is.
    pub fn buy_redo(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_history_during_coop("Buy redo")?;
        self.refuse_during_emergency("Buy redo")?;
        if self.buy_redo.is_empty() {
            return Ok(false);
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let after_snap =
            if let Some(active) = self.active_buy_cursor.as_ref().filter(|a| a.existing) {
                let live = self.strip_detached_origin_children(&active.cursor);
                interpreter
                    .buy_cancel(&mut world, &live)
                    .map_err(OrderError::Refused)?;
                Some(world.clone())
            } else {
                None
            };
        let snapped_existing = after_snap.is_some();
        let mut purchase = self.buy_redo.pop().expect("checked non-empty");
        match interpreter.buy_redo_purchase(&mut world, &mut purchase) {
            Ok(true) => {
                let mut affected = BTreeSet::new();
                crate::buy::collect_buy_ids(std::slice::from_ref(&purchase), &mut affected);
                let clear = snapped_existing
                    || self.reconcile_active_buy_cursor(&interpreter, &mut world, Some(&affected));
                self.buy_undo.push(purchase);
                if let Some(pos) = self.redo_order.iter().rposition(|&k| k == HistoryKind::Buy) {
                    self.redo_order.remove(pos);
                }
                self.undo_order.push(HistoryKind::Buy);
                if clear {
                    self.active_buy_cursor = None;
                }
                self.world = world;
                keep_removed(&mut self.removed, &ui_effects);
                Ok(true)
            }
            Ok(false) => {
                // For a refused `Move` Redo (destination blocked), do NOT
                // publish the detached intermediate world: keep the owned
                // object safely on-lot at `before` so leaving Buy Mode never
                // deletes paid furniture. For a refused `Buy` Redo (`0x48be72`
                // -> `0x493353`), publish the world (which ran `0x48c0ea`) and
                // transfer the record to Undo while leaving remaining Redo
                // entries intact.
                let is_move = purchase.kind == crate::BuyActionKind::Move;
                if !is_move {
                    let clear = snapped_existing
                        || self.reconcile_active_buy_cursor(&interpreter, &mut world, None);
                    self.buy_undo.push(purchase);
                    if clear {
                        self.active_buy_cursor = None;
                    }
                    self.world = world;
                    keep_removed(&mut self.removed, &ui_effects);
                } else {
                    if let Some(snapped) = after_snap {
                        self.world = snapped;
                        self.active_buy_cursor = None;
                    }
                    self.buy_undo.push(purchase);
                    self.sync_active_buy_cursor();
                }
                if let Some(pos) = self.redo_order.iter().rposition(|&k| k == HistoryKind::Buy) {
                    self.redo_order.remove(pos);
                }
                self.undo_order.push(HistoryKind::Buy);
                Ok(false)
            }
            Err(fault) => {
                if let Some(snapped) = after_snap {
                    self.world = snapped;
                    self.active_buy_cursor = None;
                }
                let mut dropped = std::mem::take(&mut self.buy_redo);
                dropped.push(purchase);
                self.redo_order.retain(|&k| k != HistoryKind::Buy);
                let mut keep = BTreeSet::new();
                crate::buy::collect_buy_ids(&self.buy_undo, &mut keep);
                for entry in self.build_undo.iter().chain(self.build_redo.iter()) {
                    crate::buy::collect_buy_ids(entry.detached_objects(), &mut keep);
                }
                self.purge_buy_history(&dropped, &keep);
                self.sync_active_buy_cursor();
                Err(OrderError::Refused(fault))
            }
        }
    }

    /// Cancels an active Buy Mode cursor (`0x487191` / `0x487105`): deletes
    /// both `"Tile Cursor"` and an unpaid catalog object, or deletes `"Tile
    /// Cursor"` and snaps a picked-up existing object back to its pre-pickup
    /// placement (clearing the redo stack per `0x487191` → `0x4933a9`). On
    /// error, the lot is left unchanged so the caller still owns `cursor`.
    pub fn buy_cancel(&mut self, cursor: &BuyCursor) -> Result<(), OrderError> {
        self.ready()?;
        if !self.is_active_buy_cursor(cursor) {
            return Ok(());
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let live = self.strip_detached_origin_children(cursor);
        interpreter
            .buy_cancel(&mut world, &live)
            .map_err(OrderError::Refused)?;
        if cursor.is_existing() {
            let mut keep = BTreeSet::new();
            crate::buy::collect_buy_ids(&self.buy_undo, &mut keep);
            keep.insert(interpreter.lead_object(&world, cursor.held));
            interpreter
                .buy_purge_detached(&mut world, &self.buy_redo, &keep)
                .map_err(OrderError::Refused)?;
            let mut build_redo_detached = Vec::new();
            for entry in &self.build_redo {
                build_redo_detached.extend_from_slice(entry.detached_objects());
            }
            interpreter
                .buy_purge_detached(&mut world, &build_redo_detached, &keep)
                .map_err(OrderError::Refused)?;
        }
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        if cursor.is_existing() {
            self.buy_redo.clear();
            self.build_redo.clear();
            self.redo_order.clear();
        }
        self.active_buy_cursor = None;
        Ok(())
    }

    /// Snaps a picked-up existing Buy Mode object back to its pre-pickup
    /// placement and deletes `"Tile Cursor"` WITHOUT clearing `self.buy_redo`,
    /// used before executing Undo/Redo (`Game::apply_buy_history`) so the Hand
    /// Tool never shares ownership with an Undo/Redo record.
    pub fn buy_snap_back(&mut self, cursor: &BuyCursor) -> Result<(), OrderError> {
        self.ready()?;
        if !self.is_active_buy_cursor(cursor) {
            return Ok(());
        }
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            move_objects: self.placement_bypass(),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let live = self.strip_detached_origin_children(cursor);
        interpreter
            .buy_cancel(&mut world, &live)
            .map_err(OrderError::Refused)?;
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        self.active_buy_cursor = None;
        Ok(())
    }
}

/// Purges, before `record` goes on the Undo stack, the detached objects
/// only the Redo stacks still name (the Buy Redo's and the Build Redo's
/// sold or undone objects), keeping every object the Buy Undo stack or
/// `record` names, as a new edit drops both Redo stacks. A cursor still in
/// hand (`held`) keeps its own objects too: one the press took off the lot
/// may be named by a Redo record from before it was picked up.
#[allow(clippy::too_many_arguments)]
fn purge_redo_for(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    buy_undo: &[crate::BuyPurchase],
    buy_redo: &[crate::BuyPurchase],
    build_redo: &[crate::BuildHistory],
    record: &crate::BuyPurchase,
    held: Option<&BuyCursor>,
) -> Result<(), crate::Fault> {
    let mut keep = BTreeSet::new();
    crate::buy::collect_buy_ids(buy_undo, &mut keep);
    crate::buy::collect_buy_ids(std::slice::from_ref(record), &mut keep);
    if let Some(cursor) = held {
        crate::buy::collect_cursor_ids(cursor, &mut keep);
    }
    interpreter.buy_purge_detached(world, buy_redo, &keep)?;
    let mut build_redo_detached = Vec::new();
    for entry in build_redo {
        build_redo_detached.extend_from_slice(entry.detached_objects());
    }
    interpreter.buy_purge_detached(world, &build_redo_detached, &keep)
}
