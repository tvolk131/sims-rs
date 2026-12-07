//! Build mode: the wall cursor, walls, floors and wallpaper, and undo and redo.

use super::*;

impl Lot {
    /// Whether the Build Mode `"Wall Cursor"` handle `cursor` is currently live
    /// on this lot (matching both its monotonic token and its registered object ID).
    fn is_active_wall_cursor(&self, cursor: &crate::WallCursor) -> bool {
        cursor.token != 0
            && self
                .active_wall_cursor
                .as_ref()
                .is_some_and(|a| a.token == cursor.token && a.id == cursor.id)
    }

    /// What the Wall tool's press does at wall corner `corner` (as
    /// [`crate::snap_wall_corner`] gives it) on `level`, in this lot's view
    /// rotation and with its placement bypass ([`crate::wall_press_at`]).
    /// `demolish` is whether the press's mode is 1 (Control held without
    /// Shift; see [`crate::wall_press_at`]). With a co-op session attached
    /// the bypass is off, as for the Buy Mode checks.
    pub fn wall_press(&self, corner: [i32; 2], level: u8, demolish: bool) -> crate::WallPress {
        crate::wall_press_at(
            &self.world,
            corner,
            level,
            self.view_rotation,
            demolish,
            self.placement_bypass(),
        )
    }

    /// Snaps the fine lot point `fine` to the nearest wall corner as 1.91's
    /// Wall tool press does, in this lot's view rotation
    /// ([`crate::snap_wall_corner_turned`]): the point is turned back to the
    /// view, rounded there (`0x48b717`) and the corner turned to the lot,
    /// clamped to `1..=size - 1`. `fine` is a lot point the renderer turned
    /// from the view through `1024 - v`, as `sims-render`'s
    /// `unproject_fine` and `unproject_terrain` give it.
    pub fn snap_wall_corner(&self, fine: [i32; 2]) -> [i32; 2] {
        let active = usize::try_from(self.world.size).unwrap_or(0);
        crate::snap_wall_corner_turned(fine, active, self.view_rotation)
    }

    /// Opens the Build Mode `"Wall Cursor"` (`0x00000439`, off-lot) with
    /// `data[0] = mode` (`0` = wall build, `1` = wall demolish, `2` = wallpaper,
    /// `3` = wall room-box), closing any previously active wall cursor first
    /// (`0x48b68b`, `0x48a66a`).
    pub fn build_cursor_open(&mut self, mode: i16) -> Result<crate::WallCursor, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Build mode")?;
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
        if let Some(old) = self.active_wall_cursor.as_ref() {
            interpreter
                .build_cursor_close(&mut world, old)
                .map_err(OrderError::Refused)?;
        }
        let mut cursor = interpreter
            .build_cursor_open(&mut world, mode)
            .map_err(OrderError::Refused)?;
        cursor.token = alloc_buy_cursor_token();
        self.world = world;
        self.active_wall_cursor = Some(cursor.clone());
        Ok(cursor)
    }

    /// Moves/updates the active Build Mode `"Wall Cursor"` on the lot
    /// (`0x48b797`, `0x48a7e9`).
    pub fn build_cursor_move(
        &mut self,
        cursor: &mut crate::WallCursor,
        fine: [i32; 3],
        facing: Option<i16>,
        mode: Option<i16>,
    ) -> Result<(), OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Build mode")?;
        if !self.is_active_wall_cursor(cursor) {
            return Ok(());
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
        let mut next = cursor.clone();
        interpreter
            .build_cursor_move(&mut world, &mut next, fine, facing, mode)
            .map_err(OrderError::Refused)?;
        self.world = world;
        self.active_wall_cursor = Some(next.clone());
        *cursor = next;
        Ok(())
    }

    /// Hides the active Build Mode `"Wall Cursor"` off-lot (`0x48b781`,
    /// `0x48a8ae`).
    pub fn build_cursor_hide(&mut self, cursor: &mut crate::WallCursor) -> Result<(), OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Build mode")?;
        if !self.is_active_wall_cursor(cursor) {
            return Ok(());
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
        let mut next = cursor.clone();
        interpreter
            .build_cursor_hide(&mut world, &mut next)
            .map_err(OrderError::Refused)?;
        self.world = world;
        self.active_wall_cursor = Some(next.clone());
        *cursor = next;
        Ok(())
    }

    /// Closes and deletes the active Build Mode `"Wall Cursor"` (`0x48a6e5`).
    pub fn build_cursor_close(&mut self, cursor: &crate::WallCursor) -> Result<(), OrderError> {
        self.ready()?;
        if !self.is_active_wall_cursor(cursor) {
            return Ok(());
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
        interpreter
            .build_cursor_close(&mut world, cursor)
            .map_err(OrderError::Refused)?;
        self.world = world;
        self.active_wall_cursor = None;
        Ok(())
    }

    /// Closes any active Build Mode `"Wall Cursor"` owned by this lot.
    pub fn build_cursor_close_active(&mut self) -> Result<(), OrderError> {
        if let Some(cur) = self.active_wall_cursor.clone() {
            self.build_cursor_close(&cur)?;
        }
        Ok(())
    }

    /// Commits a planned wall build or demolition to `self.world`, updating
    /// rooms, Architecture funds, and the unified Undo/Redo stack. Refuses
    /// while any Buy Mode cursor is active so a held/hidden existing object
    /// cannot lose its snapback wall and an unpaid preview cannot be sold.
    pub fn build_commit_wall(&mut self, plan: &crate::WallPlan) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Build edits")?;
        if self.active_buy_cursor.is_some() {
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
        let Some(entry) = interpreter
            .build_commit_wall(&mut world, plan)
            .map_err(OrderError::Refused)?
        else {
            return Ok(false);
        };
        let mut keep = BTreeSet::new();
        crate::buy::collect_buy_ids(&self.buy_undo, &mut keep);
        for e in &self.build_undo {
            crate::buy::collect_buy_ids(e.detached_objects(), &mut keep);
        }
        crate::buy::collect_buy_ids(entry.detached_objects(), &mut keep);
        let mut build_redo_detached = Vec::new();
        for e in &self.build_redo {
            build_redo_detached.extend_from_slice(e.detached_objects());
        }
        interpreter
            .buy_purge_detached(&mut world, &self.buy_redo, &keep)
            .map_err(OrderError::Refused)?;
        interpreter
            .buy_purge_detached(&mut world, &build_redo_detached, &keep)
            .map_err(OrderError::Refused)?;
        let mut affected = BTreeSet::new();
        crate::buy::collect_buy_ids(entry.detached_objects(), &mut affected);
        let clear = self.reconcile_active_buy_cursor(&interpreter, &mut world, Some(&affected));
        if clear {
            self.active_buy_cursor = None;
        }
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        self.build_undo.push(entry);
        self.build_redo.clear();
        self.buy_redo.clear();
        self.undo_order.push(HistoryKind::Build);
        self.redo_order.clear();
        Ok(true)
    }

    /// Commits a planned floor edit to `self.world`, updating Architecture
    /// funds and the unified Undo/Redo stack.
    pub fn build_commit_floor(&mut self, plan: &crate::FloorPlan) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Build edits")?;
        if self.active_buy_cursor.is_some() {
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
        let Some(entry) = interpreter
            .build_commit_floor(&mut world, plan)
            .map_err(OrderError::Refused)?
        else {
            return Ok(false);
        };
        let mut keep = BTreeSet::new();
        crate::buy::collect_buy_ids(&self.buy_undo, &mut keep);
        for e in &self.build_undo {
            crate::buy::collect_buy_ids(e.detached_objects(), &mut keep);
        }
        let mut build_redo_detached = Vec::new();
        for e in &self.build_redo {
            build_redo_detached.extend_from_slice(e.detached_objects());
        }
        interpreter
            .buy_purge_detached(&mut world, &self.buy_redo, &keep)
            .map_err(OrderError::Refused)?;
        interpreter
            .buy_purge_detached(&mut world, &build_redo_detached, &keep)
            .map_err(OrderError::Refused)?;
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        self.build_undo.push(entry);
        self.build_redo.clear();
        self.buy_redo.clear();
        self.undo_order.push(HistoryKind::Build);
        self.redo_order.clear();
        Ok(true)
    }

    /// Commits a planned wallpaper edit to `self.world`, updating Architecture
    /// funds and the unified Undo/Redo stack.
    pub fn build_commit_wallpaper(
        &mut self,
        plan: &crate::WallpaperPlan,
    ) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_during_emergency("Build edits")?;
        if self.active_buy_cursor.is_some() {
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
        let Some(entry) = interpreter
            .build_commit_wallpaper(&mut world, plan)
            .map_err(OrderError::Refused)?
        else {
            return Ok(false);
        };
        let mut keep = BTreeSet::new();
        crate::buy::collect_buy_ids(&self.buy_undo, &mut keep);
        for e in &self.build_undo {
            crate::buy::collect_buy_ids(e.detached_objects(), &mut keep);
        }
        let mut build_redo_detached = Vec::new();
        for e in &self.build_redo {
            build_redo_detached.extend_from_slice(e.detached_objects());
        }
        interpreter
            .buy_purge_detached(&mut world, &self.buy_redo, &keep)
            .map_err(OrderError::Refused)?;
        interpreter
            .buy_purge_detached(&mut world, &build_redo_detached, &keep)
            .map_err(OrderError::Refused)?;
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        self.build_undo.push(entry);
        self.build_redo.clear();
        self.buy_redo.clear();
        self.undo_order.push(HistoryKind::Build);
        self.redo_order.clear();
        Ok(true)
    }

    /// Whether there is any committed Buy or Build Mode action available to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo_order.is_empty() || !self.buy_undo.is_empty() || !self.build_undo.is_empty()
    }

    /// Whether there is any undone Buy or Build Mode action available to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo_order.is_empty() || !self.buy_redo.is_empty() || !self.build_redo.is_empty()
    }

    /// Undoes the most recent Buy or Build Mode action in chronological order.
    /// Refused, with both stacks and the world untouched, while a co-op
    /// session is attached: no lockstep command carries Undo.
    pub fn undo(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_history_during_coop("Buy/Build undo")?;
        self.refuse_during_emergency("Buy/Build undo")?;
        let kind = match self.undo_order.last().copied() {
            Some(k) => k,
            None if !self.buy_undo.is_empty() => HistoryKind::Buy,
            None if !self.build_undo.is_empty() => HistoryKind::Build,
            None => return Ok(false),
        };
        match kind {
            HistoryKind::Buy => self.buy_undo(),
            HistoryKind::Build => {
                if self.build_undo.is_empty() {
                    self.undo_order.pop();
                    return Ok(false);
                }
                let sounds = RefCell::new(Vec::new());
                let ui_effects = RefCell::new(Vec::new());
                let interpreter = Interpreter {
                    floor_categories: Some(self.architecture_prices.floor_categories()),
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
                let mut entry = self.build_undo.pop().expect("checked non-empty");
                match interpreter.build_undo_entry(&mut world, &mut entry) {
                    Ok(true) => {
                        let mut affected = BTreeSet::new();
                        crate::buy::collect_buy_ids(entry.detached_objects(), &mut affected);
                        let clear = snapped_existing
                            || self.reconcile_active_buy_cursor(
                                &interpreter,
                                &mut world,
                                Some(&affected),
                            );
                        if clear {
                            self.active_buy_cursor = None;
                        }
                        self.world = world;
                        keep_removed(&mut self.removed, &ui_effects);
                        self.build_redo.push(entry);
                        if let Some(pos) = self
                            .undo_order
                            .iter()
                            .rposition(|&k| k == HistoryKind::Build)
                        {
                            self.undo_order.remove(pos);
                        }
                        self.redo_order.push(HistoryKind::Build);
                        Ok(true)
                    }
                    Ok(false) => {
                        if let Some(snapped) = after_snap {
                            self.world = snapped;
                            self.active_buy_cursor = None;
                        }
                        self.build_undo.push(entry);
                        Ok(false)
                    }
                    Err(fault) => {
                        if let Some(snapped) = after_snap {
                            self.world = snapped;
                            self.active_buy_cursor = None;
                        }
                        self.build_undo.push(entry);
                        Err(OrderError::Refused(fault))
                    }
                }
            }
        }
    }

    /// Redoes the most recently undone Buy or Build Mode action in chronological
    /// order. Refused, with both stacks and the world untouched, while a co-op
    /// session is attached: no lockstep command carries Redo.
    pub fn redo(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        self.refuse_history_during_coop("Buy/Build redo")?;
        self.refuse_during_emergency("Buy/Build redo")?;
        let kind = match self.redo_order.last().copied() {
            Some(k) => k,
            None if !self.buy_redo.is_empty() => HistoryKind::Buy,
            None if !self.build_redo.is_empty() => HistoryKind::Build,
            None => return Ok(false),
        };
        match kind {
            HistoryKind::Buy => self.buy_redo(),
            HistoryKind::Build => {
                if self.build_redo.is_empty() {
                    self.redo_order.pop();
                    return Ok(false);
                }
                let sounds = RefCell::new(Vec::new());
                let ui_effects = RefCell::new(Vec::new());
                let interpreter = Interpreter {
                    floor_categories: Some(self.architecture_prices.floor_categories()),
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
                let mut entry = self.build_redo.pop().expect("checked non-empty");
                match interpreter.build_redo_entry(&mut world, &mut entry) {
                    Ok(true) => {
                        let mut affected = BTreeSet::new();
                        crate::buy::collect_buy_ids(entry.detached_objects(), &mut affected);
                        let clear = snapped_existing
                            || self.reconcile_active_buy_cursor(
                                &interpreter,
                                &mut world,
                                Some(&affected),
                            );
                        if clear {
                            self.active_buy_cursor = None;
                        }
                        self.world = world;
                        keep_removed(&mut self.removed, &ui_effects);
                        self.build_undo.push(entry);
                        if let Some(pos) = self
                            .redo_order
                            .iter()
                            .rposition(|&k| k == HistoryKind::Build)
                        {
                            self.redo_order.remove(pos);
                        }
                        self.undo_order.push(HistoryKind::Build);
                        Ok(true)
                    }
                    Ok(false) => {
                        if let Some(snapped) = after_snap {
                            self.world = snapped;
                            self.active_buy_cursor = None;
                        }
                        self.build_redo.push(entry);
                        Ok(false)
                    }
                    Err(fault) => {
                        if let Some(snapped) = after_snap {
                            self.world = snapped;
                            self.active_buy_cursor = None;
                        }
                        self.build_redo.push(entry);
                        Err(OrderError::Refused(fault))
                    }
                }
            }
        }
    }
}
