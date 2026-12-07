//! Pressing the pointer.

use super::*;

impl Game {
    /// A left press at `point`, which is over the panel or the lot.
    ///
    /// While a pie menu is open (with no dialog over it), a press only
    /// updates which entry is under `point` and marks the button held
    /// (0x5eb3d1 with `+0x170` clear); the entry is chosen, or the menu
    /// closed, on the matching [`Game::release`] (0x5eb433).
    pub fn press(&mut self, point: [i32; 2]) -> Outcome {
        if self.travel_splash.is_some() {
            return Outcome::default();
        }
        // The button is down at `point` until the release: whatever is
        // under it takes the mouse (0x5e4478 → 0x5d9a03), so the panel's
        // text gadgets show pressed while the pointer is over the one it
        // went down on, and no other shows hovered meanwhile (0x5e3b40).
        self.hud.controls.pointer_down = Some(point);
        self.forget_pie_repress();
        // Only a press that reaches the panel's portraits names one, for
        // a Ctrl press's biography.
        self.hud.forget_pressed_portrait();
        if let Some(dialog) = self.help_dialog.as_mut().filter(|dialog| dialog.is_open()) {
            self.pointer = Some(point);
            let redraw = dialog.press(point, self.view.size, &self.hud.art);
            // The OK button and the rows click on the press (0x5e4478); the
            // scrollbars are silent.
            if dialog.take_click() {
                self.hud.play(crate::hud::CLICK);
                self.flush_hud_sounds();
            }
            return Outcome {
                redraw,
                ..Outcome::default()
            };
        }
        if self.edit_bio_dialog.is_some() {
            return self.edit_bio_press(point);
        }
        if self.budget_dialog.is_some() {
            return self.budget_press(point);
        }
        // A new press starts clean: a non-modal dialog's capture from a press
        // whose release never came (focus lost, an overlay took it) is
        // dropped before anything else sees this one.
        self.hud.cancel_non_modal_press();
        if self.coop_lobby.is_open() {
            self.pointer = Some(point);
            let snap = self.coop_snapshot();
            let size = [
                self.view.size[0].max(1) as u32,
                self.view.size[1].max(1) as u32,
            ];
            let changed = self
                .coop_lobby
                .pointer_down(size, &snap, point[0], point[1]);
            return Outcome {
                redraw: changed,
                ..Outcome::default()
            };
        }
        // A notice up over the destination picker takes the press before
        // the co-op status buttons it is drawn over, and the picker.
        if self.picker_notice_open() {
            return self.picker_notice_press(point);
        }
        if self.coop_overlay_buttons.press(point) {
            self.pointer = Some(point);
            return Outcome::redraw();
        }
        if self.shop_dialog.is_open() {
            self.pointer = Some(point);
            if let Some(snapshot) = &self.shop_snapshot {
                let size = [
                    self.view.size[0].max(1) as u32,
                    self.view.size[1].max(1) as u32,
                ];
                let changed = self
                    .shop_dialog
                    .pointer_down(size, snapshot, point[0], point[1]);
                return Outcome {
                    redraw: changed,
                    ..Outcome::default()
                };
            }
            return Outcome::default();
        }
        if self.phonebook_dialog.is_open() {
            self.pointer = Some(point);
            if let Some(snapshot) = &self.phonebook_snapshot {
                let size = [
                    self.view.size[0].max(1) as u32,
                    self.view.size[1].max(1) as u32,
                ];
                let changed = self
                    .phonebook_dialog
                    .pointer_down(size, snapshot, point[0], point[1]);
                return Outcome {
                    redraw: changed,
                    ..Outcome::default()
                };
            }
            return Outcome::default();
        }
        if self.book_dialog.is_open() {
            self.pointer = Some(point);
            if let Some(snapshot) = &self.book_snapshot {
                let size = [
                    self.view.size[0].max(1) as u32,
                    self.view.size[1].max(1) as u32,
                ];
                let changed = self
                    .book_dialog
                    .pointer_down(size, snapshot, point[0], point[1]);
                return Outcome {
                    redraw: changed,
                    ..Outcome::default()
                };
            }
            return Outcome::default();
        }
        if let Some(picker) = &mut self.destination_picker {
            self.pointer = Some(point);
            let changed = picker.press(self.view.size, point, self.clock_us);
            if let Some(name) = picker.take_press_sound() {
                self.hud.play(name);
                let sounds = self.hud.take_sounds();
                self.keep_sounds(sounds);
            }
            return Outcome {
                redraw: changed,
                ..Outcome::default()
            };
        }
        if !self.dialog_takes(point) && self.hud.menu.is_some() {
            self.pointer = Some(point);
            let mut redraw = self.hud.hover(point);
            redraw |= self.highlight(point);
            redraw |= self.hud.press_menu(point);
            self.flush_hud_sounds();
            return Outcome {
                redraw,
                ..Outcome::default()
            };
        }
        let cleared = self.note.take().is_some();
        if self.has_dialog() && !self.hud.has_dialog() {
            // A newly arrived simulation dialog not yet drawn still blocks
            // clicks from reaching controls behind it.
            return Outcome::redraw();
        }
        // An open help balloon takes no press: it hands it to the lot view
        // (`0x5dd85f`), so a press on it reaches the lot below
        // ([`Hud::covers`]).
        if self.hud.covers(point) {
            // Native `0x50d047` → `0x4cf97a` → `0x487e18`: clicking
            // `cWinDisposePopup` (`0x66b25c`) while holding a picked-up
            // existing object in Buy or Build Mode sells/disposes it; clicking
            // empty Buy strip background while holding an unpaid preview
            // cancels it.
            let over_camera_strip = self
                .hud
                .camera_strip_rect()
                .is_some_and(|r| r.contains(point[0], point[1]));
            let holding_existing = self.buy_cursor.as_ref().is_some_and(BuyCursor::is_existing)
                || self
                    .coop_buy_preview
                    .as_ref()
                    .is_some_and(|p| p.existing_object_id.is_some());
            if !self.dialog_takes(point)
                && !over_camera_strip
                && ((holding_existing && self.hud.over_dispose_popup(self.view.size, point))
                    || (!holding_existing
                        && self.hud.controls.mode == Mode::Buy
                        && self.hud.over_buy_catalog(self.view.size, point)
                        && (self.buy_cursor.is_some() || self.coop_buy_preview.is_some())
                        && self.hud.buy_layout().press(point).is_none()))
            {
                self.sell_held();
                return Outcome::redraw();
            }
            if !self.dialog_takes(point)
                && !over_camera_strip
                && self.hud.controls.mode == Mode::Build
                && let Some(action) = self.hud.press_build_subtool(point)
            {
                self.apply_build_subtool(action);
                let sounds = self.hud.take_sounds();
                self.keep_sounds(sounds);
                return Outcome::redraw();
            }
            // The menu, whose entries a choice is an index into.
            let menu = self.hud.menu.clone();
            let outcome = match self
                .hud
                .press(point, self.lot.world(), self.lot.residential())
            {
                Some(Command::Select { sim })
                    if self.ctrl_held
                        && self.hud.controls.mode == Mode::Live
                        && self.hud.pressed_portrait() == Some(sim)
                        && self.bio_editable() =>
                {
                    self.open_edit_bio(sim)
                }
                Some(command) => self.command(command, menu.as_ref()),
                None => Outcome::redraw(),
            };
            if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
                self.blink_dirty = true;
            }
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            return outcome;
        }
        // The event owner's icon takes the press (`0x4ffefa` returns 1) and
        // triggers `0x444c73` -> `0x452bed` ("show situation info").
        if self.event_icon_takes(point) {
            return self.press_event_icon(point, cleared);
        }
        // The picture-in-picture window takes the press too (0x52547b).
        if self.pip_takes(point) {
            return self.pip_press(point);
        }
        // 0x51f3c5..0x51f3e5, 0x51d312, 0x51d354: pressing outside the live
        // control panel dismisses any open help balloon with `UI_whoosh`.
        let dismissed = self.hud.dismiss_help();
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        // Native `cWinCamera`: clicking inside the house viewport while Camera
        // Mode is open closes the Camera subpanel and captures a clean snapshot.
        if self.hud.camera_strip_open() {
            self.photo_point = Some(point);
            self.hud.close_camera_strip();
            self.hud.play(crate::hud::CLICK);
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            return Outcome {
                redraw: true,
                photo: true,
                ..Outcome::default()
            };
        }
        if self.hud.controls.mode == Mode::Buy {
            if self.stopped.is_some() {
                self.note = Some("The lot has stopped, so it takes no orders.".into());
                return Outcome::redraw();
            }
            if self.buy_selected.is_some()
                || self.buy_cursor.is_some()
                || self.coop_buy_preview.is_some()
            {
                // `0x486055..0x4862d5`: with Control held and a door or
                // window in hand, the press only takes it off the lot.
                if self.press_wall_sale(point) {
                    return Outcome::redraw();
                }
                self.pointer = Some(point);
                self.hover_buy(point);
                self.buy_dragging = Some(point);
                self.buy_commit_on_release = true;
                let valid = if self.coop.is_active() {
                    self.coop_buy_preview.is_some()
                } else {
                    self.buy_cursor.as_ref().is_some_and(|c| c.valid)
                };
                self.hud.play(if valid {
                    "UI_object_move_place"
                } else {
                    crate::hud::ERROR
                });
                let sounds = self.hud.take_sounds();
                self.keep_sounds(sounds);
                return Outcome::redraw();
            }
            // Hand Tool pickup of an existing lot object (`0x485f98` →
            // `0x486960` → `0x4215e6`).
            if self.press_pick_buffers_stale() {
                return Outcome::redraw();
            }
            if let Some(target) = self.under(point) {
                if self.coop.is_active() {
                    return self.coop_pick_up_preview(target, point);
                }
                match self.lot.buy_pick_up(target) {
                    Ok(Some(cursor)) => {
                        let screen =
                            lot_point(&self.drawn_camera, &self.lot_shape, cursor.position);
                        self.buy_grab_offset = [
                            point[0] - (screen[0] + pick::ORIGIN_COLUMN),
                            point[1] - screen[1],
                        ];
                        self.buy_cursor = Some(cursor);
                        self.buy_in_house = true;
                        self.buy_dragging = Some(point);
                        self.buy_commit_on_release = false;
                        self.pointer = Some(point);
                        self.hud.play("UI_object_move");
                        let sounds = self.hud.take_sounds();
                        self.keep_sounds(sounds);
                        self.refresh_world();
                        self.layout_buy();
                        return Outcome::redraw();
                    }
                    Ok(None) => {
                        // `0x435315` / `0x43532e` / `0x43542b`: a refused
                        // pickup only shows its reason (`0x4863ba(code, -1)`),
                        // with no sound.
                        return Outcome::redraw();
                    }
                    Err(e) => {
                        self.note = Some(format!("Object {target} was not picked up: {e}"));
                        self.hud.play(crate::hud::ERROR);
                        let sounds = self.hud.take_sounds();
                        self.keep_sounds(sounds);
                        return Outcome::redraw();
                    }
                }
            }
            return Outcome {
                redraw: cleared || dismissed,
                ..Outcome::default()
            };
        }
        if self.hud.controls.mode == Mode::Build {
            if self.stopped.is_some() {
                self.note = Some("The lot has stopped, so it takes no orders.".into());
                return Outcome::redraw();
            }
            if self.buy_selected.is_some()
                || self.buy_cursor.is_some()
                || self.coop_buy_preview.is_some()
            {
                // `0x486055..0x4862d5`: with Control held and a door or
                // window in hand, the press only takes it off the lot.
                if self.press_wall_sale(point) {
                    return Outcome::redraw();
                }
                self.pointer = Some(point);
                self.hover_buy(point);
                self.buy_dragging = Some(point);
                self.buy_commit_on_release = true;
                let valid = if self.coop.is_active() {
                    self.coop_buy_preview.is_some()
                } else {
                    self.buy_cursor.as_ref().is_some_and(|c| c.valid)
                };
                self.hud.play(if valid {
                    "UI_object_move_place"
                } else {
                    crate::hud::ERROR
                });
                let sounds = self.hud.take_sounds();
                self.keep_sounds(sounds);
                return Outcome::redraw();
            }
            if self.hud.build_state.tool == Some(BuildTool::Hand) {
                if self.press_pick_buffers_stale() {
                    return Outcome::redraw();
                }
                if let Some(target) = self.under(point) {
                    if self.coop.is_active() {
                        return self.coop_pick_up_preview(target, point);
                    }
                    match self.lot.buy_pick_up(target) {
                        Ok(Some(cursor)) => {
                            let screen =
                                lot_point(&self.drawn_camera, &self.lot_shape, cursor.position);
                            self.buy_grab_offset = [
                                point[0] - (screen[0] + pick::ORIGIN_COLUMN),
                                point[1] - screen[1],
                            ];
                            self.buy_cursor = Some(cursor);
                            self.buy_in_house = true;
                            self.buy_dragging = Some(point);
                            self.buy_commit_on_release = false;
                            self.pointer = Some(point);
                            self.hud.play("UI_object_move");
                            let sounds = self.hud.take_sounds();
                            self.keep_sounds(sounds);
                            self.refresh_world();
                            self.layout_build();
                            return Outcome::redraw();
                        }
                        Ok(None) => {
                            // A refused pickup is silent, as in Buy Mode.
                            return Outcome::redraw();
                        }
                        Err(e) => {
                            self.note = Some(format!("Object {target} was not picked up: {e}"));
                            self.hud.play(crate::hud::ERROR);
                            let sounds = self.hud.take_sounds();
                            self.keep_sounds(sounds);
                            return Outcome::redraw();
                        }
                    }
                }
                return Outcome {
                    redraw: cleared || dismissed,
                    ..Outcome::default()
                };
            }
            return self.press_build(point);
        }
        if self.hud.controls.mode != Mode::Live {
            return Outcome {
                redraw: cleared || dismissed,
                ..Outcome::default()
            };
        }
        if self.press_pick_buffers_stale() {
            return Outcome::redraw();
        }
        let Some(target) = self.under(point) else {
            if self.press_floor(point) {
                return Outcome::redraw();
            }
            return Outcome {
                redraw: cleared || dismissed,
                ..Outcome::default()
            };
        };
        self.open_menu(target, point);
        Outcome::redraw()
    }

    /// Releases any held HUD, co-op overlay, or Buy/Build left-button capture
    /// without activating it — called when an overlay modal (`coop_lobby`,
    /// `shop_dialog`, `phonebook_dialog`, `book_dialog`, `help_dialog`,
    /// `budget_dialog`,
    /// `destination_picker`, or a shell modal) intercepts input or opens in
    /// front of the lot.
    pub(in crate::game) fn release_background_captures(&mut self) -> bool {
        let mut changed = self.hud.controls.pointer_down.take().is_some();
        changed |= self.coop_overlay_buttons.release(None).is_some();
        changed |= self.hud.release_slider(None);
        changed |= self.hud.release_saves_button(None).0;
        changed |= self.hud.release_coop_button(None).0;
        changed |= self.hud.release_camera_strip(None).0;
        changed |= self.hud.release_options_action(None).0;
        changed |= self.hud.release_dialog(None).0;
        changed |= self.hud.take_non_modal_press();
        if self.buy_dragging.take().is_some() {
            self.buy_commit_on_release = false;
            let _ = self.hide_buy_cursor();
            changed = true;
        }
        if self.build_drag.take().is_some() {
            self.build_preview_shape = None;
            let _ = self.hide_build_cursor();
            changed = true;
        }
        changed
    }
}
