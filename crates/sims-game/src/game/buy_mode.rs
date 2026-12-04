//! Buy mode: the catalog, the held object, undo and redo, and the modifier keys.

use super::tool_sounds::{Limited, Tool};
use super::*;

impl Game {
    /// Steps the active Buy or Build catalog grid page by `delta` (`+1` for
    /// `X`, `-1` for `Z`, `0x4d11b5` / `0x4d1224`).
    pub fn page_catalog(&mut self, delta: i32) -> bool {
        if self.hud.camera_strip_open() {
            return false;
        }
        match self.hud.controls.mode {
            Mode::Buy => self.page_buy(delta),
            Mode::Build => self.page_build(delta),
            _ => false,
        }
    }

    /// The Buy Mode catalog master GUID currently armed for placement, if any.
    pub fn buy_selected(&self) -> Option<u32> {
        self.buy_selected
    }

    /// The active Buy Mode placement cursor (once the pointer has entered
    /// the house view or picked up an existing object), if any.
    pub fn buy_cursor(&self) -> Option<&BuyCursor> {
        self.buy_cursor.as_ref()
    }

    /// The Buy Mode catalog strip state (sort, category, subcategory, page,
    /// selected GUID).
    pub fn buy_state(&self) -> sims_ui::buy::BuyState {
        self.hud.buy_state
    }

    /// The Buy Mode catalog strip layout as last built.
    pub fn buy_layout(&self) -> &sims_ui::buy::BuyLayout {
        self.hud.buy_layout()
    }

    /// The active `cWinDisposePopup` (`0x66b25c`) as last laid out in Buy or
    /// Build Mode, if any.
    pub fn dispose_popup(&self) -> Option<&sims_ui::buy::SellPrompt> {
        self.hud.dispose_popup()
    }

    /// Computes sell prompt info (`0x487d7a` → `0x4cf90b` → `0x50a343`) when
    /// the Hand Tool is currently holding a picked-up existing lot object in
    /// Buy or Build Mode (single-player or co-op).
    pub(super) fn buy_sell_info(&mut self) -> Option<sims_ui::buy::SellInfo> {
        let (held, guid) = if let Some(cursor) = self.buy_cursor.as_ref() {
            if !cursor.is_existing() {
                return None;
            }
            (cursor.held, cursor.guid)
        } else {
            let preview = self.coop_buy_preview.as_ref()?;
            let held = preview.existing_object_id?;
            (held, preview.guid)
        };
        let (icon_guid, name) = self
            .hud
            .ensure_buy_catalog(&self.assets)
            .display_for_object(guid);
        // `0x50cd55..0x50cd6f`: the prompt shows `ftol(value * factor + 0.5)`
        // with the 0 / 0.8 / 1.0 factor pickup chose (`0x4cf90b`).
        let refund = self
            .lot
            .sell_refund(held)
            .map_or(0, |(value, mode)| mode.shown(value));
        let can_delete = self.lot.can_delete(held).unwrap_or(false);
        // `0x50cdf1`: read OBJD word `+0x8a` (`word[69]`) from the held tile's
        // own world object definition (not the multi-tile lead/master) to select
        // Build Mode `STR# 136` entries 3..=5 instead of Buy Mode entries 0..=2.
        let held_tile_guid = self
            .lot
            .world()
            .objects
            .get(&held)
            .map(|o| o.guid)
            .unwrap_or(guid);
        let is_build_object = self
            .lot
            .catalog()
            .by_guid
            .get(&held_tile_guid)
            .and_then(|&idx| self.lot.catalog().objects.get(idx))
            .and_then(|def| self.lot.program().definition(def.resource, def.chunk))
            .is_some_and(|words| words.get(0x8a / 2).copied().unwrap_or(0) != 0);
        Some(sims_ui::buy::SellInfo {
            guid: icon_guid,
            name,
            refund,
            can_delete,
            is_build_object,
        })
    }

    /// Rebuilds the cached Buy Mode strip layout (catalog or active Hand Tool
    /// sell prompt) for the current viewport size and world state.
    pub(super) fn layout_buy(&mut self) {
        let sell = self.buy_sell_info();
        let shown = self.buy_popup_up || self.hud.buy_layout().popup.is_some();
        self.hud.layout_buy_for_lot(
            self.view.size,
            self.lot.world(),
            self.lot.lot_zoning(),
            &self.assets,
            sell.as_ref(),
        );
        // `cWinCatalogPopup` (`0x508387`) whooshes when it is put up and
        // was not already up (`+0x38` false, `0x5083b3..0x5083e3`); a
        // popup already up only changes its item. A card the last frame
        // showed counts as up: choosing another item drops the old
        // selection and lays the card out again within the one press, and
        // a card laid out by an earlier press not yet drawn is up too.
        if self.hud.buy_layout().popup.is_some() {
            if !shown {
                self.hud.play(crate::hud::WHOOSH);
                self.flush_hud_sounds();
            }
            self.buy_popup_up = true;
        }
    }

    /// Toggles the Buy Mode catalog sort order between `ByFunction` and
    /// `ByRoom` (`0x53a2c3` → `0x4cf3af`), cancelling any active cursor and
    /// returning to the top-level categories.
    pub fn toggle_buy_sort(&mut self) -> bool {
        if self.hud.controls.mode != Mode::Buy {
            return false;
        }
        self.cancel_buy();
        if self.buy_cursor.is_some() {
            return false;
        }
        let changed = self.hud.buy_state.apply(&Command::BuyToggleSort);
        self.layout_buy();
        changed
    }

    /// Steps the Buy Mode catalog grid page by `delta` (`+1` for `x`, `-1` for
    /// `z`, `0x4d0ef0`). Returns `true` if the displayed page changed.
    pub fn page_buy(&mut self, delta: i32) -> bool {
        if self.hud.controls.mode != Mode::Buy
            || !self.hud.controls.expanded
            || self.hud.buy_state.category.is_none()
        {
            return false;
        }
        let before = self.hud.buy_state.page;
        if !self.hud.buy_state.apply(&Command::BuyPage(delta)) {
            return false;
        }
        self.layout_buy();
        self.hud.buy_state.page != before
    }

    /// Sells or deletes the currently held Buy Mode object (`Delete` /
    /// `Backspace` key `0x486b5b` or clicking/dropping onto the catalog strip
    /// `0x50d04d` → `0x4cf97a` → `0x487e18`). Returns `true` if a Buy cursor
    /// was active and handled.
    pub fn sell_held(&mut self) -> bool {
        if !matches!(self.hud.controls.mode, Mode::Buy | Mode::Build)
            || self.hud.camera_strip_open()
            || self.stopped.is_some()
        {
            return false;
        }
        if self.coop.is_active() {
            let Some(preview) = self.coop_buy_preview else {
                return false;
            };
            if let Some(object_id) = preview.existing_object_id {
                if !self.lot.can_delete(object_id).unwrap_or(false) {
                    self.hud.play(crate::hud::ERROR);
                    let sounds = self.hud.take_sounds();
                    self.keep_sounds(sounds);
                    return true;
                }
                let refund = self
                    .lot
                    .sell_refund(object_id)
                    .map_or(0, |(value, mode)| mode.refund(value));
                if let Err(e) = self
                    .coop
                    .submit_command(NetCommand::BuyBuild(BuyBuildEdit::SellObject { object_id }))
                {
                    self.note = Some(format!("Could not send Sell command: {e}"));
                    self.hud.play(crate::hud::ERROR);
                    let sounds = self.hud.take_sounds();
                    self.keep_sounds(sounds);
                    return true;
                }
                self.play_limited(
                    Tool::Move,
                    if refund != 0 {
                        Limited::Moneyback
                    } else {
                        Limited::Delete
                    },
                );
            }
            self.coop_buy_preview = None;
            self.buy_dragging = None;
            self.buy_commit_on_release = false;
            self.buy_in_house = false;
            self.buy_selected = None;
            self.hud.buy_state.selected = None;
            if self.hud.controls.mode == Mode::Build {
                self.hud.build_state.selected = None;
            }
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            if self.hud.controls.mode == Mode::Build {
                self.layout_build();
            } else {
                self.layout_buy();
            }
            return true;
        }
        let Some(cursor) = self.buy_cursor.take() else {
            return false;
        };
        let was_existing = cursor.is_existing();
        let refund = if was_existing {
            self.lot
                .sell_refund(cursor.held)
                .map_or(0, |(value, mode)| mode.refund(value))
        } else {
            0
        };
        match self.lot.buy_sell(&cursor) {
            Ok(true) => {
                if was_existing {
                    self.dirty = true;
                    // Native `0x487e18` -> `0x492ad4` (`UI_moneyback`) /
                    // `0x492b05` (`UI_archtool_delete`) with 400 ms cooldown,
                    // keyed off the scaled refund (`0x487eb8`) even when unlimited budget
                    // (`global[32] != 0`) keeps household funds flat.
                    self.play_limited(
                        Tool::Move,
                        if refund != 0 {
                            Limited::Moneyback
                        } else {
                            Limited::Delete
                        },
                    );
                }
                self.buy_dragging = None;
                self.buy_grab_offset = [0, 0];
                self.buy_commit_on_release = false;
                self.buy_in_house = false;
                self.buy_selected = None;
                self.hud.buy_state.selected = None;
                if self.hud.controls.mode == Mode::Build {
                    self.hud.build_state.selected = None;
                }
                self.refresh_world();
                if self.hud.controls.mode == Mode::Build {
                    self.layout_build();
                } else {
                    self.layout_buy();
                }
            }
            Ok(false) => {
                self.buy_cursor = Some(cursor);
                self.play_limited(Tool::Move, Limited::Error);
            }
            Err(e) => {
                self.buy_cursor = Some(cursor);
                self.note = Some(format!("The object was not sold: {e}"));
                self.play_limited(Tool::Move, Limited::Error);
            }
        }
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        true
    }

    /// Whether a committed Buy or Build Mode action can be undone (`0x4cf074`).
    pub fn can_undo(&self) -> bool {
        match self.hud.controls.mode {
            Mode::Buy => self.lot.can_buy_undo(),
            Mode::Build => self.lot.can_undo(),
            _ => false,
        }
    }

    /// Whether an undone Buy or Build Mode action can be redone (`0x4cf08c`).
    pub fn can_redo(&self) -> bool {
        match self.hud.controls.mode {
            Mode::Buy => self.lot.can_buy_redo(),
            Mode::Build => self.lot.can_redo(),
            _ => false,
        }
    }

    /// Runs a Buy/Build Mode Undo (`undo = true`) or Redo (`undo = false`). If the
    /// Hand Tool currently holds a picked-up existing lot object, snaps it
    /// back and clears cursor ownership first (without clearing the redo
    /// stack) so the Hand Tool never conflicts with or double-refunds an
    /// undone/redone object; unpaid new catalog previews stay armed
    /// (`0x4a8545`, `0x4a856a`).
    pub(super) fn apply_buy_history(&mut self, undo: bool) -> bool {
        if self.coop.is_active() {
            self.note = Some("Undo/Redo is disabled during co-op multiplayer sessions.".into());
            return false;
        }
        let allowed = if undo {
            self.can_undo()
        } else {
            self.can_redo()
        };
        if !allowed || self.stopped.is_some() {
            return false;
        }
        self.build_drag = None;
        self.build_preview_shape = None;
        let snapped_existing = if self.buy_cursor.as_ref().is_some_and(BuyCursor::is_existing) {
            let cursor = self.buy_cursor.take().unwrap();
            match self.lot.buy_snap_back(&cursor) {
                Ok(()) => {
                    self.buy_dragging = None;
                    self.buy_grab_offset = [0, 0];
                    self.buy_commit_on_release = false;
                    self.buy_in_house = false;
                    true
                }
                Err(e) => {
                    self.buy_cursor = Some(cursor);
                    self.note = Some(format!("The held object could not be released: {e}"));
                    return false;
                }
            }
        } else {
            false
        };
        // Build history does not expose its entry kind. Terrain edits change
        // heights (Arry 0) or grass. Pond edits can change those too, but
        // also change the pond mask (Arry 10).
        const POND_MASK_ARRAY: u16 = 10;
        let terrain_before = (self.hud.controls.mode == Mode::Build
            && self.view.camera.focus.masks_built_at.is_some())
        .then(|| self.lot.world().arrays.clone());
        let result = if self.hud.controls.mode == Mode::Build {
            if undo {
                self.lot.undo()
            } else {
                self.lot.redo()
            }
        } else if undo {
            self.lot.buy_undo()
        } else {
            self.lot.buy_redo()
        };
        self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
        if let Some(cursor) = self.buy_cursor.as_mut() {
            let held_on_lot = self
                .lot
                .world()
                .objects
                .get(&cursor.held)
                .is_some_and(|o| o.position[0] >= 0);
            let affordable =
                cursor.price <= 0 || cursor.price <= sims_vm::available_funds(self.lot.world());
            cursor.valid = held_on_lot && affordable;
        }
        match result {
            Ok(true) => {
                if terrain_before.is_some_and(|before| {
                    let after = &self.lot.world().arrays;
                    before.get(&POND_MASK_ARRAY) == after.get(&POND_MASK_ARRAY)
                        && [0, sims_sim::grass::GRASS, sims_sim::grass::TARGET_GRASS]
                            .iter()
                            .any(|id| before.get(id) != after.get(id))
                }) {
                    self.view.camera.focus.masks_built_at = None;
                }
                self.dirty = true;
                self.refresh_world();
                if self.hud.controls.mode == Mode::Build {
                    self.sync_build_roof_ui();
                    self.layout_build();
                } else {
                    self.layout_buy();
                }
                true
            }
            Ok(false) => {
                self.refresh_world();
                if self.hud.controls.mode == Mode::Build {
                    self.layout_build();
                } else if snapped_existing {
                    self.layout_buy();
                }
                false
            }
            Err(e) => {
                let verb = if undo { "undone" } else { "redone" };
                self.note = Some(format!("The action was not {verb}: {e}"));
                self.refresh_world();
                if self.hud.controls.mode == Mode::Build {
                    self.layout_build();
                } else if snapped_existing {
                    self.layout_buy();
                }
                false
            }
        }
    }

    /// Undoes the most recent committed Buy/Build Mode action (`0x4cf2e0` /
    /// event `0xec` → `0x4932fa`). Returns `true` if an action was undone.
    pub fn undo_buy(&mut self) -> bool {
        self.apply_buy_history(true)
    }

    /// Redoes the most recently undone Buy/Build Mode action (`0x4cf317` /
    /// event `0xed` → `0x493338`). Returns `true` if an action was redone.
    pub fn redo_buy(&mut self) -> bool {
        self.apply_buy_history(false)
    }

    /// Sets whether the Shift modifier is held (`VK_SHIFT`, `0x4864f9`),
    /// which keeps the Buy tool armed for repeat purchases after placing any
    /// affordable item (`0x48680f`) and toggles Build Mode Room-Box / Room-Fill.
    pub fn set_shift(&mut self, held: bool) {
        self.hud.set_shift(held);
        if self.shift_held == held {
            return;
        }
        self.shift_held = held;
        if !self.camera_dragging
            && self.hud.controls.mode == Mode::Build
            && let Some(pt) = self.pointer
            && !self.over_panel(pt)
        {
            self.hover_build(pt);
        }
    }

    /// Sets whether the Ctrl modifier is held (`VK_CONTROL`), which switches
    /// Build Mode Wall/Floor/Wallpaper tools to Demolish / Remove / Strip.
    pub fn set_ctrl(&mut self, held: bool) {
        if self.ctrl_held == held {
            return;
        }
        self.ctrl_held = held;
        if !self.camera_dragging
            && self.hud.controls.mode == Mode::Build
            && let Some(pt) = self.pointer
            && !self.over_panel(pt)
        {
            self.hover_build(pt);
        }
    }

    /// Whether `mode` can be entered, by the panel's button, by its key or
    /// by the water tool cheat, on this lot now
    /// ([`sims_ui::hud::mode_enabled`]). Neither refusal plays a sound.
    pub fn mode_enabled(&self, mode: Mode) -> bool {
        let edit_mode = self.lot.world().globals.get(32).copied().unwrap_or(0) == 1;
        sims_ui::hud::mode_enabled(
            mode,
            self.lot.residential(),
            edit_mode,
            self.lot.has_active_emergency(),
        )
    }

    /// Switches between Live, Buy, Build, and Options modes (`0x4cea5d`,
    /// `0x4ce44f`). Cancels any unplaced Buy Mode item, closes open pie menus,
    /// updates `global[19]` (calling `go_live` `0x416534` when returning to
    /// Live mode), and refreshes the control panel and Buy catalog strip.
    pub fn set_mode(&mut self, mode: Mode) {
        // A mode the panel shows disabled is not entered, and nothing else
        // changes (see [`Game::mode_enabled`]).
        if !self.mode_enabled(mode) {
            return;
        }
        self.forget_pie_repress();
        self.hud.close_camera_strip();
        if self.coop.is_active()
            && let Some(net_mode) = match mode {
                Mode::Live => Some(NetPlayerMode::Live),
                Mode::Buy => Some(NetPlayerMode::Buy),
                Mode::Build => Some(NetPlayerMode::Build),
                Mode::Options => None,
            }
        {
            // Co-op Live/Buy/Build mode transitions are strictly authoritative:
            // always submit `NetCommand::SetMode` (even if the HUD is still on
            // `mode` while an earlier switch is in flight, e.g. rapid
            // `set_mode(Build)` followed by `set_mode(Live)`) and keep the HUD
            // on the session's confirmed mode until the lockstep batch commits
            // so refused, ignored, dropped, or pre-restore batches never desync
            // the HUD or clobber active Buy/Build selections. When leaving the
            // local-only Options strip, close Options right away back to the
            // confirmed session mode.
            let now_tick = self
                .coop
                .session()
                .map_or(sims_net::Tick(0), |s| s.current_tick);
            let auth_net_mode = self
                .coop
                .local_player_id()
                .and_then(|pid| self.coop.session().and_then(|s| s.players.get(&pid)))
                .map(|p| p.mode);
            let leaving_options_to_confirmed = self.hud.controls.mode == Mode::Options
                && ((auth_net_mode == Some(net_mode)
                    && self.coop_last_submitted_mode == Some((net_mode, now_tick)))
                    || (auth_net_mode.is_none() && net_mode == NetPlayerMode::Live));
            if !leaving_options_to_confirmed {
                match self
                    .coop
                    .submit_command(NetCommand::SetMode { mode: net_mode })
                {
                    Ok(()) => self.coop_last_submitted_mode = Some((net_mode, now_tick)),
                    Err(e) => {
                        self.note = Some(format!("The mode was not changed: {e}"));
                    }
                }
            }
            if self.hud.controls.mode == Mode::Options {
                let exit_mode = self
                    .coop_authoritative_hud_mode()
                    .or_else(|| self.mode_enabled(Mode::Live).then_some(Mode::Live));
                if let Some(exit_mode) = exit_mode {
                    let prev_mode = self.hud.controls.mode;
                    if self.set_coop_resynced_hud_mode(exit_mode)
                        && (prev_mode == Mode::Live) != (exit_mode == Mode::Live)
                    {
                        self.mark_audio_pause_boundary();
                    }
                }
            }
            return;
        }
        // Native `0x4cea5d`: pressing a mode shortcut for the already-active
        // mode (e.g. F2 in Buy Mode, F1 in Live Mode) is a no-op and preserves
        // the open catalog state and any active Hand Tool pickup; in Options
        // mode, re-clicking while collapsed expands the strip (`0x53a51b`).
        if self.hud.controls.mode == mode && (mode != Mode::Options || self.hud.controls.expanded) {
            return;
        }
        // Native `0x4cea5d` runs `0x416534` (`go_live`), `0x40726a`
        // (`update_comeandsee`), and `0x4933dc` (`buy_purge_detached`) BEFORE
        // tearing down the Buy tool's active cursor (`0x4cec3a` -> `0x4cef9b`
        // -> `0x487191` / `0x487105`). Execute all four steps atomically so
        // marker IDs match native and any snapback refusal leaves the mode and
        // held cursor intact.
        if self.coop.is_active() {
            self.coop_buy_preview = None;
        } else {
            if self.lot.has_answered_dialog() && !self.modal_reader_open() && !self.shell_modal {
                let _ = self.run(1);
            }
            if let Err(e) = self
                .lot
                .set_mode_releasing_buy_cursor(panel_mode_for(mode), self.buy_cursor.as_ref())
            {
                self.note = Some(format!("The mode was not changed: {e}"));
                return;
            }
        }
        self.buy_cursor = None;
        self.buy_dragging = None;
        self.buy_grab_offset = [0, 0];
        self.buy_commit_on_release = false;
        self.buy_in_house = false;
        self.buy_selected = None;
        self.wall_cursor = None;
        self.build_drag = None;
        self.build_preview_shape = None;
        self.terrain_hover_overlay = None;
        self.water_hover_overlay = None;
        self.hud.buy_state.selected = None;
        self.close_menu();
        self.reached = None;
        self.listed = None;
        self.highlighted = None;
        if self.hud.controls.mode == Mode::Live && mode != Mode::Live {
            self.live_panel_expanded = self.hud.controls.expanded;
        }
        let prev_mode = self.hud.controls.mode;
        let was_expanded = self.hud.controls.expanded;
        let next_expanded = if mode == Mode::Live {
            self.live_panel_expanded
        } else {
            true
        };
        if mode == Mode::Options && (prev_mode != Mode::Options || !was_expanded) {
            self.hud.controls.options.tab = None;
        }
        self.hud.controls.mode = mode;
        if (prev_mode == Mode::Live) != (mode == Mode::Live) {
            self.mark_audio_pause_boundary();
        }
        self.hud.controls.expanded = next_expanded;
        if was_expanded != next_expanded {
            self.sync_view_centre();
        }
        self.hud.controls.help = None;
        self.hud.controls.options.help = None;
        self.hud.buy_state.reset();
        self.buy_popup_up = false;
        self.hud.build_state.reset();
        // Native `0x487191` clears the active selection/cursor while retaining
        // `buy_last_guid` (`tool[0x12]`) and `buy_facing` (`tool[0x10]`).
        self.buy_in_house = false;
        if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
            self.blink_dirty = true;
        }
        self.refresh_world();
        self.hud.relayout_panel(
            self.view.size,
            self.lot.world(),
            self.lot.residential(),
            self.lot.lot_zoning(),
            self.lot_visibility(),
            &self.assets,
            None,
        );
        if mode == Mode::Build {
            self.sync_build_roof_ui();
            self.layout_build();
        }
    }

    /// The catalog the armed object was chosen from, which `0x4878f3`
    /// classifies it by: a Build Mode list (`0x487ab6`, modes 3 to 9) in
    /// Build Mode, else the Buy catalog (`0x43ac3a`, mode 2). Changing the
    /// mode disarms the tool ([`Game::set_mode`]), so the mode the object
    /// is placed in is the one it was chosen in. An object armed from a
    /// build list repeats after it is placed (`+0x76`, read at
    /// `0x486806..0x48684c`) whatever its word 96 says.
    pub(super) fn catalog_source(&self) -> sims_vm::CatalogSource {
        if self.hud.controls.mode == Mode::Build {
            sims_vm::CatalogSource::Build
        } else {
            sims_vm::CatalogSource::Buy
        }
    }

    /// Arms catalog master `guid` on the Buy Mode placement tool (`0x5065c8`).
    /// Does not create the object until the pointer enters the house view
    /// (`0x487d3d`). Plays `UI_error` if the household cannot afford it.
    pub(super) fn select_buy_item(&mut self, guid: u32) {
        self.cancel_buy();
        if self.buy_cursor.is_some() {
            return;
        }
        let price = self
            .hud
            .ensure_buy_catalog(&self.assets)
            .get(guid)
            .map(|item| item.price);
        let funds = sims_vm::available_funds(self.lot.world());
        match price {
            Some(price) if price <= 0 || price <= funds => {
                self.buy_selected = Some(guid);
                self.hud.buy_state.selected = Some(guid);
            }
            // `0x5066b2..0x5066c3`: through the object tool's limiter.
            Some(_) => {
                self.play_limited(Tool::Move, Limited::Error);
                self.buy_selected = None;
                self.hud.buy_state.selected = None;
            }
            None => {
                self.buy_selected = None;
                self.hud.buy_state.selected = None;
            }
        }
        self.layout_buy();
    }

    /// Cancels any active Buy Mode cursor or armed catalog selection
    /// (`0x487105`), deleting the unplaced object and `"Tile Cursor"` without
    /// charging funds. Returns `true` if anything was cancelled. If deleting
    /// the preview fails, the cursor handle is kept so it can be retried.
    pub fn cancel_buy(&mut self) -> bool {
        self.buy_dragging = None;
        self.buy_grab_offset = [0, 0];
        self.buy_commit_on_release = false;
        self.buy_in_house = false;
        let had_coop_preview = self.coop_buy_preview.take().is_some();
        let had_cursor = if let Some(cursor) = self.buy_cursor.take() {
            match self.lot.buy_cancel(&cursor) {
                Ok(()) => {
                    self.refresh_world();
                    true
                }
                Err(e) => {
                    self.buy_cursor = Some(cursor);
                    self.note = Some(format!("The Buy cursor was not cancelled: {e}"));
                    return false;
                }
            }
        } else {
            false
        };
        let had_build_drag = self.build_drag.take().is_some();
        if had_build_drag {
            self.build_preview_shape = None;
        }
        let had_selection = self.buy_selected.take().is_some();
        let had_hud = self.hud.buy_state.selected.take().is_some();
        if self.hud.controls.mode == Mode::Build
            && (had_selection || had_cursor || had_coop_preview)
        {
            self.hud.build_state.selected = None;
        }
        if had_selection || had_hud || had_cursor || had_build_drag || had_coop_preview {
            if self.hud.controls.mode == Mode::Buy {
                self.layout_buy();
            } else if self.hud.controls.mode == Mode::Build {
                self.layout_build();
            }
            true
        } else {
            false
        }
    }

    /// Handles `Escape` on an active lot (`0x4d14a5..0x4d14cd`, `0x486b4d`,
    /// `0x517904`): hides any tutorial marker, closes pie menus / Camera strip
    /// / help balloons, cancels active Buy cursors or Build drags/tools, or
    /// closes Options subpanels. Never quits the desktop application directly.
    /// Returns `true` if any transient lot UI or tool state changed.
    ///
    /// An open pie menu takes Escape first ([`Game::pie_key`], answer -1):
    /// it goes back from a submenu or closes, and the key goes no further
    /// (the lot's handler `0x4d12b1` never sees it while the menu runs).
    pub fn escape_lot(&mut self) -> bool {
        if let Some(outcome) = self.pie_key(PieKey::Escape) {
            return outcome.redraw;
        }
        self.forget_pie_repress();
        let hid = self.hide_tutorial_marker();
        if self.close_menu() || self.close_camera_strip() || self.dismiss_help() {
            return true;
        }
        let had_buy_state = self.buy_cursor.is_some()
            || self.coop_buy_preview.is_some()
            || self.buy_selected.is_some()
            || self.hud.buy_state.selected.is_some();
        if had_buy_state {
            let cancelled = self.cancel_buy();
            // If a Buy snapback failed (`self.buy_cursor` kept), report a redraw
            // and stop before touching any Build tool state.
            return cancelled || self.buy_cursor.is_some() || hid;
        }
        if self.cancel_build_tool() {
            return true;
        }
        if self.escape_options() {
            return true;
        }
        hid
    }

    /// Cancels an active Build Mode tool/cursor/selection (`Escape` in Build
    /// Mode): clears any active Build drag, wall cursor, terrain/water hover
    /// overlay, or catalog item selection, and reverts non-Hand Build tools
    /// back to `BuildTool::Hand`. Returns `true` if any Build tool state was
    /// active and cancelled.
    pub fn cancel_build_tool(&mut self) -> bool {
        if self.hud.controls.mode != Mode::Build {
            return false;
        }
        let had_drag = self.build_drag.take().is_some();
        let had_preview = self.build_preview_shape.take().is_some();
        let had_terrain = self.terrain_hover_overlay.take().is_some();
        let had_water = self.water_hover_overlay.take().is_some();
        let had_wall_cursor = self.wall_cursor.is_some();
        if had_wall_cursor {
            self.close_wall_cursor();
        }
        let had_build_item = self.hud.build_state.selected.take().is_some();
        let had_non_hand_tool = self
            .hud
            .build_state
            .tool
            .is_some_and(|tool| tool != BuildTool::Hand);
        if had_non_hand_tool {
            let catalog = self.hud.ensure_build_catalog(&self.assets).clone();
            self.hud.build_state.select_tool(BuildTool::Hand, &catalog);
        }
        if had_drag
            || had_preview
            || had_terrain
            || had_water
            || had_wall_cursor
            || had_build_item
            || had_non_hand_tool
        {
            self.layout_build();
            if had_wall_cursor || had_drag {
                self.refresh_world();
            }
            true
        } else {
            false
        }
    }

    /// Rotates the held Buy Mode object by one signed turn step (`0x486cb8` →
    /// `0x421be4(±1)`), returning `true` if a Buy cursor was active.
    pub fn rotate_held(&mut self, clockwise: bool) -> bool {
        if self.hud.camera_strip_open() {
            return false;
        }
        if self.coop.is_active() {
            let Some(preview) = self.coop_buy_preview.as_mut() else {
                return false;
            };
            let delta = if clockwise { 2 } else { -2 };
            preview.facing = (preview.facing + delta).rem_euclid(8);
            self.buy_facing = Some(preview.facing);
            return true;
        }
        let Some(mut cursor) = self.buy_cursor.take() else {
            return false;
        };
        let steps = if clockwise { 1 } else { -1 };
        if let Err(e) = self.lot.buy_turn(&mut cursor, steps) {
            self.note = Some(format!("The object was not rotated: {e}"));
        } else {
            self.refresh_world();
        }
        self.buy_cursor = Some(cursor);
        true
    }

    /// Moves the held Buy Mode object to the next slot of the surface it sits
    /// on (`/` and `?`, `0x486b9e` → `0x486bd7`), returning `true` if the key
    /// did anything. Co-op previews hold no surface slot to cycle.
    pub fn cycle_held_slot(&mut self) -> bool {
        if self.hud.camera_strip_open() || self.coop.is_active() {
            return false;
        }
        let Some(mut cursor) = self.buy_cursor.take() else {
            return false;
        };
        let cycled = match self.lot.buy_cycle_slot(&mut cursor) {
            Ok(cycled) => cycled,
            Err(e) => {
                self.note = Some(format!("The object did not change slots: {e}"));
                false
            }
        };
        self.buy_cursor = Some(cursor);
        if cycled {
            self.refresh_world();
        }
        cycled
    }

    /// Handles pointer movement over the house view in Buy Mode (`0x487d3d`,
    /// `0x485a2e`): on mouse entry (`!self.buy_in_house`), recreates the
    /// armed catalog preview at the tool's stored facing (`0x487d3d` →
    /// `0x486f5a`); then rechecks the previous cursor position (`0x485bda`),
    /// rotates the held object in place while dragging past the 6 px
    /// threshold (`dx^2 + dy^2 > 36`), and otherwise moves the cursor to the
    /// terrain-unprojected tile (including within the 6 px drag radius).
    pub(super) fn hover_buy(&mut self, point: [i32; 2]) -> bool {
        if self.stopped.is_some() {
            return false;
        }
        // `0x485a43..0x485b0d`: with Control held and a door or window in
        // hand, the move only marks the wall object under the pointer.
        if self.hover_wall_sale(point) {
            return true;
        }
        if self.coop.is_active() {
            return self.hover_buy_coop(point);
        }
        if !self.buy_in_house {
            self.buy_in_house = true;
            if let Some(guid) = self.buy_selected {
                // Native `0x487d3d` → `0x486f5a`: destroy any hidden previous
                // preview (`0x487105`) and instantiate a fresh one using the
                // tool's stored facing (`tool[0x10]`), resetting it to
                // `default_buy_direction` only when switching catalog items.
                if let Some(old) = self.buy_cursor.take()
                    && let Err(e) = self.lot.buy_cancel(&old)
                {
                    self.buy_cursor = Some(old);
                    self.buy_in_house = false;
                    self.note = Some(format!("Could not reset Buy preview: {e}"));
                    return true;
                }
                if self.buy_last_guid != Some(guid) {
                    self.buy_facing =
                        Some(sims_vm::default_buy_direction(self.view.camera.rotation));
                    self.buy_last_guid = Some(guid);
                }
                let dir = self
                    .buy_facing
                    .unwrap_or_else(|| sims_vm::default_buy_direction(self.view.camera.rotation));
                match self.lot.buy_start_from(
                    guid,
                    self.view.camera.level,
                    dir,
                    self.catalog_source(),
                ) {
                    Ok(Some(cursor)) => self.buy_cursor = Some(cursor),
                    // `0x486fb6..0x486fc6`: an item the household cannot
                    // afford creates no preview and leaves the tool armed,
                    // silently.
                    Ok(None) => {
                        self.refresh_world();
                        return true;
                    }
                    Err(e) => {
                        self.note = Some(format!("Could not start placing 0x{guid:08X}: {e}"));
                        return true;
                    }
                }
            }
        }
        let Some(mut cursor) = self.buy_cursor.take() else {
            return false;
        };
        // Native `0x485b4c..0x485bda`: ALWAYS recheck the `"Tile Cursor"`'s
        // physical on-lot position on the currently displayed floor
        // (`0x485ba2`) BEFORE checking the drag threshold.
        let level = self.view.camera.level;
        if let Err(e) = self.lot.buy_recheck(&mut cursor, level) {
            self.note = Some(format!("Could not recheck Buy placement: {e}"));
        }
        let rotated = if let Some(anchor) = self.buy_dragging {
            let dx = point[0] - anchor[0];
            let dy = point[1] - anchor[1];
            if dx * dx + dy * dy > 36 {
                // Native `0x485d5d..0x485dad`: `iVar6 = dy`, `iVar8 = dx`.
                // Upper-left -> 6, upper-right -> 4, lower-left -> 0,
                // lower-right -> 2. Compare `desired` against post-`0x485bda`
                // current facing FIRST (`0x485da9`), and only if they differ
                // subtract the OBJD `+0x7a` facing offset (`0x434f8d`) before
                // turning.
                let quad = if dy < 0 {
                    if dx < 0 { 6 } else { 4 }
                } else if dx < 0 {
                    0
                } else {
                    2
                };
                let desired = (quad - 2 * i16::from(self.view.camera.rotation & 3)).rem_euclid(8);
                let current = self
                    .lot
                    .world()
                    .objects
                    .get(&cursor.held)
                    .and_then(|o| o.data.get(1).copied())
                    .unwrap_or(0)
                    .rem_euclid(8);
                if current != desired {
                    let target = (desired - cursor.facing_offset).rem_euclid(8);
                    if let Err(e) = self.lot.buy_rotate(&mut cursor, target) {
                        self.note = Some(format!("The object was not rotated: {e}"));
                    }
                    // B1: `0x485dce..0x485dd7` plays `UI_object_rotate`
                    // through the tool's limiter after the turn, whatever
                    // the turn made of it. The `,`/`.` keys turn the
                    // object (`0x486ca2..0x486cbf`) without it.
                    self.play_limited(Tool::Move, Limited::Rotate);
                    self.flush_hud_sounds();
                }
                // Native `0x485e59` → `0x485e72`: test Tile Cursor fit on the
                // existing preview in place on the displayed floor (without an
                // extra TakeOff) and place if it fits, including when the
                // facing was unchanged.
                if let Err(e) = self.lot.buy_put_if_fits(&mut cursor, level) {
                    self.note = Some(format!("Could not finalize Buy placement: {e}"));
                }
                true
            } else {
                false
            }
        } else {
            false
        };
        if !rotated {
            let grab = if cursor.is_existing() {
                self.buy_grab_offset
            } else {
                [0, 0]
            };
            let at = [point[0] - grab[0] - pick::ORIGIN_COLUMN, point[1] - grab[1]];
            let fine = sims_render::unproject_terrain(&self.lot_shape, &self.view.camera, at)
                .unwrap_or_else(|| self.view.camera.unproject_fine(at));
            if let Err(e) = self.lot.buy_move(&mut cursor, fine, self.view.camera.level) {
                self.note = Some(format!("Could not move Buy cursor: {e}"));
            }
        }
        self.buy_cursor = Some(cursor);
        self.refresh_world();
        true
    }

    /// Hides the active Buy Mode cursor off the lot on mouse exit (`0x487d4e`).
    pub(super) fn hide_buy_cursor(&mut self) -> bool {
        let was_in = std::mem::replace(&mut self.buy_in_house, false);
        if !was_in {
            return false;
        }
        let Some(mut cursor) = self.buy_cursor.take() else {
            return false;
        };
        if let Err(e) = self.lot.buy_hide(&mut cursor) {
            self.note = Some(format!("Could not hide Buy cursor: {e}"));
        }
        self.buy_cursor = Some(cursor);
        self.refresh_world();
        true
    }

    /// Commits a Buy Mode placement on mouse release (`0x4864d0` → `0x486ada`
    /// → `0x421a0e`, `0x4929fb`). For repeat-buy items (`cursor.keep_buying`:
    /// armed from a build list, or OBJD word 96 == 1 outside the tutorial,
    /// [`Game::catalog_source`]), immediately starts another copy from the
    /// same catalog with the placed item's facing (`0x4864d0` → `0x486f5a`)
    /// if affordable.
    ///
    /// `press` is where the button went down. A release that cannot place
    /// the object (`0x486861`) keeps it held and, when the pointer moved
    /// more than 2 pixels from the press (dx² + dy² > 4, `0x486882`), sets
    /// its grab offset to (0, 0) through `0x487241`, then hovers the release
    /// point again (`0x4868fc`).
    pub(super) fn commit_buy(&mut self, point: [i32; 2], press: [i32; 2]) -> Outcome {
        if self.coop.is_active() {
            return self.commit_buy_coop();
        }
        let Some(cursor) = self.buy_cursor.take() else {
            return Outcome::default();
        };
        let (dx, dy) = (point[0] - press[0], point[1] - press[1]);
        let drop_grab = dx * dx + dy * dy > 4;
        if !cursor.valid {
            self.buy_cursor = Some(cursor);
            self.play_limited(Tool::Move, Limited::Error);
            if drop_grab {
                self.buy_grab_offset = [0, 0];
                // `0x4868fc`: the release ends with the tool's `OnMouseMove`
                // (`+0x1c`) at the release point, so the preview follows
                // the pointer without the offset at once.
                self.hover_buy(point);
            }
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            return Outcome::redraw();
        }
        let last_facing = self
            .lot
            .world()
            .objects
            .get(&cursor.held)
            .and_then(|o| o.data.get(1).copied())
            .unwrap_or_else(|| sims_vm::default_buy_direction(self.view.camera.rotation));
        // `0x48652b..0x486548`: releasing with no placement error while the
        // tool holds a new catalog object outside the build-object lists
        // (tool state 2, `0x487a4a`) plays `UI_object_place` before the
        // commit; picked-up objects and build objects stay silent.
        if !cursor.is_existing() && matches!(self.lot.build_list(cursor.held), Ok(None)) {
            self.hud.play(crate::hud::OBJECT_PLACE);
        }
        match self.lot.buy_commit(&cursor) {
            Ok(_) => {
                // `0x4867c2..0x4867dc`: a commit that moved money shows the
                // price (`0x4863ba(0x1a, price)`) and plays
                // `UI_buy_moneyback` at most every 400 ms (`0x492aa3`).
                if cursor.price != 0 {
                    self.play_limited(Tool::Move, Limited::BuyMoneyback);
                }
                self.buy_grab_offset = [0, 0];
                self.buy_commit_on_release = false;
                self.dirty = true;
                // Native `0x486ada` line `0x486af6`: remember the committed
                // facing on the tool (`tool[0x10]`).
                self.buy_facing = Some(last_facing);
                self.buy_last_guid = Some(cursor.guid);
                // Native `0x4864d0` line `0x4867e8`: repeat-buy (`keep_buying`
                // or `VK_SHIFT`) runs only for newly bought catalog objects
                // (`+0x75 != 0`), never when dropping a moved existing object.
                if !cursor.is_existing() && (cursor.keep_buying || self.shift_held) {
                    let funds = sims_vm::available_funds(self.lot.world());
                    if cursor.price <= 0 || cursor.price <= funds {
                        self.buy_selected = Some(cursor.guid);
                        self.hud.buy_state.selected = Some(cursor.guid);
                        match self.lot.buy_start_from(
                            cursor.guid,
                            self.view.camera.level,
                            last_facing,
                            self.catalog_source(),
                        ) {
                            Ok(Some(next)) => {
                                self.buy_cursor = Some(next);
                                self.buy_in_house = !self.hud.covers(point);
                                self.refresh_world();
                                if !self.hud.covers(point) {
                                    self.hover_buy(point);
                                }
                            }
                            Ok(None) => {
                                self.play_limited(Tool::Move, Limited::Error);
                                self.buy_selected = None;
                                self.hud.buy_state.selected = None;
                                self.refresh_world();
                            }
                            Err(e) => {
                                self.note = Some(format!(
                                    "Could not start repeat purchase 0x{:08X}: {e}",
                                    cursor.guid
                                ));
                                self.buy_selected = None;
                                self.hud.buy_state.selected = None;
                                self.refresh_world();
                            }
                        }
                    } else {
                        self.play_limited(Tool::Move, Limited::Error);
                        self.buy_selected = None;
                        self.hud.buy_state.selected = None;
                        self.refresh_world();
                    }
                } else {
                    self.buy_selected = None;
                    self.hud.buy_state.selected = None;
                    self.refresh_world();
                }
                if self.hud.controls.mode == Mode::Build {
                    self.layout_build();
                } else {
                    self.layout_buy();
                }
            }
            Err(e) => {
                // `Lot::buy_commit` rolled back the world; keep the cursor
                // handle so the preview objects remain manageable.
                self.buy_cursor = Some(cursor);
                self.note = Some(format!("The item was not placed: {e}"));
                self.play_limited(Tool::Move, Limited::Error);
                if drop_grab {
                    self.buy_grab_offset = [0, 0];
                    self.hover_buy(point); // `0x4868fc`, as above.
                }
            }
        }
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        Outcome::redraw()
    }
}
