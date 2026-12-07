//! Pointer input: hover, wheel, presses and releases.

use super::*;

impl NeighborhoodShell {
    pub fn hover(&mut self, point: [i32; 2]) -> bool {
        self.pointer = Some(point);
        let frame_size = self.frame_size_u32();
        if self.save_manager.is_open() {
            if let Some(snapshot) = &self.save_manager_snapshot {
                self.save_manager
                    .pointer_move(frame_size, snapshot, point[0], point[1]);
            }
            return true;
        }
        if self.import_picker.is_open() {
            if let Some(snapshot) = &self.import_picker_snapshot {
                self.import_picker
                    .pointer_move(frame_size, snapshot, point[0], point[1]);
            }
            return true;
        }
        if let Some(credits) = &mut self.credits {
            return credits.hover(Some(point));
        }
        if self.coop_lobby.is_open() {
            let snap = self.shell_coop_snapshot();
            self.coop_lobby
                .pointer_move(frame_size, &snap, point[0], point[1]);
            return true;
        }
        if self.travel_dialog_state.is_some() {
            return true;
        }
        if self.dialog.is_some() {
            return true;
        }
        if self.album_dialog.is_open() {
            if let Some(snapshot) = &self.album_snapshot {
                self.album_dialog
                    .handle_pointer_move(point, self.size, snapshot);
            }
            return true;
        }
        if let ActiveScreen::Lot(session) = &mut self.screen {
            return session.game.hover(point);
        }
        match &mut self.screen {
            ActiveScreen::Loading(_) => false,
            ActiveScreen::Neighborhood => {
                let prev_lot = self.hovered_lot_id;
                let (chrome_changed, over_bar) = if destination_for_kind(self.kind).is_some() {
                    let prev_btn = self.travel_chrome.hovered();
                    // The bar mode follows every shell mode change (Move In latch).
                    self.sync_travel_state();
                    let layout =
                        TravelLayout::compute(frame_size[0], frame_size[1], &self.travel_state);
                    self.travel_chrome.pointer_move(point[0], point[1], &layout);
                    let cur_btn = self.travel_chrome.hovered();
                    // A captured press keeps the pointer's moves (`0x5da9e3`):
                    // no lot hovers until it is released.
                    let over_chrome = cur_btn.is_some()
                        || self.travel_chrome.pressed().is_some()
                        || layout.blocks_map(point[0], point[1]);
                    (cur_btn != prev_btn, over_chrome)
                } else {
                    let prev_btn = self.chrome.hovered();
                    let btn = self.chrome.hover(
                        point[0],
                        point[1],
                        frame_size,
                        &self.nbhd_state,
                        &self.chrome_art,
                    );
                    // A held bar press keeps the pointer's moves too, as
                    // the travel bar's does: no lot hovers until it is
                    // released (#807).
                    (
                        btn != prev_btn,
                        btn.is_some()
                            || self.chrome.pressed().is_some()
                            || point[1] < sims_ui::neighborhood::BAR_HEIGHT,
                    )
                };
                let next_lot = if over_bar {
                    None
                } else {
                    self.map
                        .hit_test_with_state(frame_size, point, self.hovered_lot_id, true)
                };
                self.hovered_lot_id = next_lot;
                if next_lot != prev_lot {
                    // The lot buttons' enter event (`0x5e46bb`, bit 4).
                    if next_lot.is_some() && ui_sounds::lots_roll_over(&self.nbhd_state.mode) {
                        self.play_ui(ui_sounds::NHOOD_ROLLOVER);
                    }
                    self.hovered_lot_since_us = next_lot.map(|_| self.clock_us);
                    self.hover_card_shown_for = None;
                    self.nbhd_state.hovered_lot = None;
                    self.update_hover_fade(prev_lot, next_lot);
                }
                chrome_changed || next_lot != prev_lot
            }
            ActiveScreen::FamilyBin => {
                let view = FamilyBinView {
                    mode: if self.kind == NeighborhoodKind::MagicTown {
                        FamilyBinMode::MagicTown
                    } else {
                        FamilyBinMode::Standard
                    },
                    families: &self.family_bin_entries,
                };
                self.family_bin.hover(point[0], point[1], frame_size, &view);
                true
            }
            ActiveScreen::CreateFamily(caf) => {
                let _ = caf.pointer_move(point, frame_size);
                self.drain_caf_voice_previews();
                true
            }
            ActiveScreen::Lot(_) => unreachable!(),
        }
    }

    /// Forgets the hovered lot, its card and its highlight, as a move
    /// onto the bar does. A press the bar takes holds the pointer's moves
    /// (`0x5da9e3`), so a lot hovered before it (a press with no move
    /// first) does not stay lit through the drag.
    fn drop_lot_hover(&mut self) {
        let prev_lot = self.hovered_lot_id.take();
        if prev_lot.is_some() {
            self.hovered_lot_since_us = None;
            self.hover_card_shown_for = None;
            self.nbhd_state.hovered_lot = None;
            self.update_hover_fade(prev_lot, None);
        }
    }

    /// Whether a modal over the map takes the pointer.
    pub(super) fn modal_open(&self) -> bool {
        self.save_manager.is_open()
            || self.album_dialog.is_open()
            || self.travel_dialog_state.is_some()
            || self.coop_lobby.is_open()
            || self.import_picker.is_open()
            || self.credits.is_some()
            || self.dialog.is_some()
    }

    /// A modal that opened while a bar held a press takes that press's
    /// release, so the bars let it go here. Otherwise the press would keep
    /// every lot from hovering once the modal closed (#807).
    fn let_bars_go_under_modal(&mut self) {
        if self.modal_open() {
            self.chrome.clear_pointer();
            self.travel_chrome.clear_pointer();
            self.pressed_lot_id = None;
        }
    }

    pub fn leave(&mut self) -> bool {
        self.pointer = None;
        if let Some(credits) = &mut self.credits {
            credits.hover(None);
        }
        // The modals keep the pointer they last saw, which their draws
        // re-hit: forget it, and their hover, before the early return.
        let _ = self.save_manager.clear_hover();
        let _ = self.album_dialog.clear_hover();
        let _ = self.coop_lobby.clear_hover();
        if self.modal_open() {
            return true;
        }
        if let ActiveScreen::Lot(session) = &mut self.screen {
            return session.game.leave();
        }
        match &mut self.screen {
            ActiveScreen::Loading(_) => false,
            ActiveScreen::Neighborhood => {
                let had_state = self.chrome.hovered().is_some()
                    || self.chrome.pressed().is_some()
                    || self.travel_chrome.hovered().is_some()
                    || self.travel_chrome.pressed().is_some()
                    || self.hovered_lot_id.is_some()
                    || self.pressed_lot_id.is_some();
                self.chrome.clear_pointer();
                self.travel_chrome.clear_pointer();
                let prev_lot = self.hovered_lot_id.take();
                self.hovered_lot_since_us = None;
                self.hover_card_shown_for = None;
                self.pressed_lot_id = None;
                self.nbhd_state.hovered_lot = None;
                self.update_hover_fade(prev_lot, None);
                had_state
            }
            ActiveScreen::FamilyBin => {
                self.family_bin.clear_pointer();
                true
            }
            // The hover goes, and its tooltip with it; a held press, slider
            // or turntable drag stays.
            ActiveScreen::CreateFamily(caf) => caf.controller_mut().clear_hover(),
            ActiveScreen::Lot(_) => unreachable!(),
        }
    }

    pub fn wheel(&mut self, delta_y: f64) -> bool {
        if self.save_manager.is_open() {
            let delta = if delta_y > 0.0 {
                -1
            } else if delta_y < 0.0 {
                1
            } else {
                return false;
            };
            let frame_size = self.frame_size_u32();
            if let Some(snapshot) = &self.save_manager_snapshot {
                return self.save_manager.scroll(delta, frame_size, snapshot);
            }
            return false;
        }
        if self.import_picker.is_open() {
            let delta = if delta_y > 0.0 {
                -1
            } else if delta_y < 0.0 {
                1
            } else {
                return false;
            };
            let frame_size = self.frame_size_u32();
            if let Some(snapshot) = &self.import_picker_snapshot {
                return self.import_picker.scroll(delta, frame_size, snapshot);
            }
            return false;
        }
        if self.credits.is_some() {
            // The Credits screen takes the wheel and does nothing with it.
            return false;
        }
        if self.dialog.is_some() {
            // A visible shell dialog takes the wheel too: nothing behind it scrolls.
            return false;
        }
        if self.album_dialog.is_open() {
            let delta = if delta_y > 0.0 {
                -1
            } else if delta_y < 0.0 {
                1
            } else {
                return false;
            };
            if let Some(snapshot) = &self.album_snapshot {
                // Only the caption scrolls; the modal takes the wheel
                // either way.
                self.album_dialog
                    .handle_scroll(delta, self.size, snapshot, &self.album_art);
                return true;
            }
            return false;
        }
        if self.travel_dialog_state.is_some() || self.dialog.is_some() {
            return false;
        }
        match &mut self.screen {
            ActiveScreen::Lot(session) if session.game.destination_picker_open() => false,
            ActiveScreen::Lot(session) if session.game.shop_open() => {
                session.game.shop_wheel(delta_y)
            }
            ActiveScreen::FamilyBin => {
                let delta = if delta_y > 0.0 {
                    -1
                } else if delta_y < 0.0 {
                    1
                } else {
                    return false;
                };
                let before = self.family_bin.scroll_offset();
                self.family_bin.scroll(
                    delta,
                    self.family_bin_entries.len(),
                    sims_ui::family_bin::VISIBLE_ROWS,
                );
                let moved = self.family_bin.scroll_offset() != before;
                if moved {
                    // The scroll drops the member hover, and the wheel moves
                    // no pointer: measure again at the still pointer, so the
                    // button now under it lights and keeps the hand cursor.
                    let frame_size = self.frame_size_u32();
                    let view = FamilyBinView {
                        mode: if self.kind == NeighborhoodKind::MagicTown {
                            FamilyBinMode::MagicTown
                        } else {
                            FamilyBinMode::Standard
                        },
                        families: &self.family_bin_entries,
                    };
                    let _ = self.family_bin.relayout(frame_size, &view);
                }
                moved
            }
            _ => false,
        }
    }

    pub fn press(&mut self, point: [i32; 2]) -> ShellOutcome {
        self.pointer = Some(point);
        let frame_size = self.frame_size_u32();
        if self.save_manager.is_open() {
            if let Some(snapshot) = &self.save_manager_snapshot {
                let changed = self
                    .save_manager
                    .pointer_down(frame_size, snapshot, point[0], point[1]);
                return ShellOutcome {
                    redraw: changed,
                    ..ShellOutcome::default()
                };
            }
            return ShellOutcome::default();
        }
        if self.coop_lobby.is_open() {
            let snap = self.shell_coop_snapshot();
            let changed = self
                .coop_lobby
                .pointer_down(frame_size, &snap, point[0], point[1]);
            return ShellOutcome {
                redraw: changed,
                ..ShellOutcome::default()
            };
        }
        if self.import_picker.is_open() {
            if let Some(snapshot) = &self.import_picker_snapshot {
                let changed = self
                    .import_picker
                    .pointer_down(frame_size, snapshot, point[0], point[1]);
                return ShellOutcome {
                    redraw: changed,
                    ..ShellOutcome::default()
                };
            }
            return ShellOutcome::default();
        }
        if let Some(credits) = &mut self.credits {
            // Only the OK button takes a press, with the interface click
            // (`0x5e4855`); the rest of the screen does nothing. The
            // Credits open over a map screen (`0x5593dd`, `0x5609e0`,
            // `0x54b857`, `0x552fa3`, `0x565bd6`, `0x56a58b`) and keep its
            // `UI_Nhood_click` default.
            let redraw = credits.press(point);
            if credits.take_click() {
                let click = self.modal_click();
                self.play_ui(click);
            }
            return ShellOutcome {
                redraw,
                ..ShellOutcome::default()
            };
        }
        if let Some(td_state) = &self.travel_dialog_state {
            let layout = TravelDialogLayout::compute(frame_size[0], frame_size[1]);
            let changed = self
                .travel_dialog
                .pointer_down(point[0], point[1], &layout, td_state);
            return ShellOutcome {
                redraw: changed,
                ..ShellOutcome::default()
            };
        }
        let click = self.modal_click();
        if let Some(dlg) = &mut self.dialog {
            // A message box's buttons (`0x4f68e8`) are mask-9 buttons.
            let hit = dlg
                .layout
                .as_ref()
                .is_some_and(|layout| dialog::press(layout, point).is_some());
            if let Some(layout) = &dlg.layout
                && let Some(Command::AnswerDialog { button, .. }) =
                    dialog::press_with_state(layout, point, &dlg.state)
            {
                dlg.state.pressed_button = Some(usize::from(button));
                self.play_ui(click);
                return ShellOutcome::redraw();
            }
            if hit {
                self.play_ui(crate::hud::ERROR);
                return ShellOutcome::default();
            }
            if let Some(row) = dlg
                .layout
                .as_ref()
                .and_then(|layout| dialog::choice_at(layout, point))
            {
                dlg.state.pressed_choice = Some(row);
                return ShellOutcome::redraw();
            }
            return ShellOutcome::default();
        }
        if self.album_dialog.is_open() {
            if let Some(snapshot) = &self.album_snapshot {
                let changed = self
                    .album_dialog
                    .handle_pointer_down(point, self.size, snapshot);
                return ShellOutcome {
                    redraw: changed,
                    ..ShellOutcome::default()
                };
            }
            return ShellOutcome::default();
        }
        if let ActiveScreen::Lot(session) = &mut self.screen {
            let out = session.game.press(point);
            return self.handle_lot_outcome(out);
        }
        self.note = None;
        match &mut self.screen {
            ActiveScreen::Loading(_) => ShellOutcome::default(),
            ActiveScreen::Neighborhood => {
                if destination_for_kind(self.kind).is_some() {
                    // The bar mode follows every shell mode change (Move In latch).
                    self.sync_travel_state();
                    let layout =
                        TravelLayout::compute(frame_size[0], frame_size[1], &self.travel_state);
                    if let Some(name) = ui_sounds::travel_press(layout.hit(point[0], point[1])) {
                        self.play_ui(name);
                    }
                    match self.travel_chrome.pointer_down(
                        point[0],
                        point[1],
                        &layout,
                        &self.travel_state,
                    ) {
                        TravelPress::Missed => {}
                        TravelPress::Held => {
                            self.pressed_lot_id = None;
                            self.drop_lot_hover();
                            return ShellOutcome::redraw();
                        }
                        // Magic Town's Bulldoze and Move In act on mouse-down
                        // (`0x551e49`, `0x5e4506`).
                        TravelPress::Activated(cmd) => {
                            self.pressed_lot_id = None;
                            self.drop_lot_hover();
                            let outcome = self.handle_travel_command(cmd);
                            // A press that left the map (the family bin) drops
                            // the capture: its release lands elsewhere.
                            if !matches!(self.screen, ActiveScreen::Neighborhood)
                                || self.dialog.is_some()
                            {
                                self.travel_chrome.clear_pointer();
                            }
                            return outcome;
                        }
                    }
                    let over_chrome = layout.blocks_map(point[0], point[1]);
                    let hit = if over_chrome {
                        None
                    } else {
                        self.map
                            .hit_test_with_state(frame_size, point, self.hovered_lot_id, true)
                    };
                    self.pressed_lot_id = hit;
                    if hit.is_some() {
                        self.play_lot_press(hit != self.hovered_lot_id);
                    }
                    if hit != self.hovered_lot_id {
                        let prev_lot = self.hovered_lot_id;
                        self.hovered_lot_id = hit;
                        self.hovered_lot_since_us = hit.map(|_| self.clock_us);
                        self.hover_card_shown_for = None;
                        self.nbhd_state.hovered_lot = None;
                        self.update_hover_fade(prev_lot, hit);
                    }
                    return ShellOutcome {
                        redraw: hit.is_some(),
                        ..ShellOutcome::default()
                    };
                }
                if self.chrome.press(
                    point[0],
                    point[1],
                    frame_size,
                    &self.nbhd_state,
                    &self.chrome_art,
                ) {
                    // The pointer is over the bar, on a button or not.
                    self.pressed_lot_id = None;
                    self.drop_lot_hover();
                    if let Some(name) =
                        ui_sounds::bar_press(self.chrome.hovered(), &self.nbhd_state)
                    {
                        self.play_ui(name);
                    }
                    return ShellOutcome::redraw();
                }
                let hit =
                    self.map
                        .hit_test_with_state(frame_size, point, self.hovered_lot_id, true);
                self.pressed_lot_id = hit;
                if hit.is_some() {
                    self.play_lot_press(hit != self.hovered_lot_id);
                }
                if hit != self.hovered_lot_id {
                    let prev_lot = self.hovered_lot_id;
                    self.hovered_lot_id = hit;
                    self.hovered_lot_since_us = hit.map(|_| self.clock_us);
                    self.hover_card_shown_for = None;
                    self.nbhd_state.hovered_lot = None;
                    self.update_hover_fade(prev_lot, hit);
                }
                ShellOutcome {
                    redraw: hit.is_some(),
                    ..ShellOutcome::default()
                }
            }
            ActiveScreen::FamilyBin => {
                let view = FamilyBinView {
                    mode: if self.kind == NeighborhoodKind::MagicTown {
                        FamilyBinMode::MagicTown
                    } else {
                        FamilyBinMode::Standard
                    },
                    families: &self.family_bin_entries,
                };
                let sound = ui_sounds::family_bin_press(
                    &self.family_bin,
                    &view,
                    frame_size,
                    point[0],
                    point[1],
                );
                let cmd = self.family_bin.press(point[0], point[1], frame_size, &view);
                if let Some(name) = sound {
                    self.play_ui(name);
                }
                if let Some(cmd) = cmd {
                    self.handle_family_bin_command(cmd)
                } else {
                    ShellOutcome::redraw()
                }
            }
            ActiveScreen::CreateFamily(caf) => {
                let outcome = caf.pointer_down(point, frame_size);
                self.drain_caf_voice_previews();
                self.handle_caf_outcome(outcome)
            }
            ActiveScreen::Lot(_) => unreachable!(),
        }
    }

    pub fn double_click(&mut self, point: [i32; 2]) -> ShellOutcome {
        self.pointer = Some(point);
        if self.save_manager.is_open()
            || self.import_picker.is_open()
            || self.credits.is_some()
            || self.dialog.is_some()
        {
            return self.press(point);
        }
        let frame_size = self.frame_size_u32();
        if let ActiveScreen::CreateFamily(caf) = &mut self.screen {
            let outcome = caf.double_click(point, frame_size);
            self.drain_caf_voice_previews();
            return self.handle_caf_outcome(outcome);
        }
        if !matches!(self.screen, ActiveScreen::FamilyBin) {
            return self.press(point);
        }
        let view = FamilyBinView {
            mode: if self.kind == NeighborhoodKind::MagicTown {
                FamilyBinMode::MagicTown
            } else {
                FamilyBinMode::Standard
            },
            families: &self.family_bin_entries,
        };
        let sound = ui_sounds::family_bin_row_double_click(
            &self.family_bin,
            &view,
            frame_size,
            point[0],
            point[1],
        );
        if let Some(cmd) = self
            .family_bin
            .double_click(point[0], point[1], frame_size, &view)
        {
            if let Some(name) = sound {
                self.play_ui(name);
            }
            return self.handle_family_bin_command(cmd);
        }
        // Rapid repeat clicks on non-row controls (scrollbar arrows, action
        // buttons) fall through to `press` so their release activates normally.
        self.press(point)
    }

    pub fn release(&mut self, point: [i32; 2]) -> ShellOutcome {
        self.pointer = Some(point);
        self.let_bars_go_under_modal();
        let frame_size = self.frame_size_u32();
        if self.save_manager.is_open() {
            let cmd = self.save_manager_snapshot.as_ref().and_then(|snap| {
                self.save_manager
                    .pointer_up(frame_size, snap, point[0], point[1])
            });
            return match cmd {
                Some(cmd) => self.handle_save_manager_command(cmd),
                None => ShellOutcome::redraw(),
            };
        }
        if self.coop_lobby.is_open() {
            let snap = self.shell_coop_snapshot();
            let cmd = self
                .coop_lobby
                .pointer_up(frame_size, &snap, point[0], point[1]);
            return match cmd {
                Some(cmd) => self.handle_shell_coop_command(cmd),
                None => ShellOutcome::redraw(),
            };
        }
        if self.import_picker.is_open() {
            let cmd = self.import_picker_snapshot.as_ref().and_then(|snap| {
                self.import_picker
                    .pointer_up(frame_size, snap, point[0], point[1])
            });
            return match cmd {
                Some(cmd) => self.handle_import_picker_command(cmd),
                None => ShellOutcome::redraw(),
            };
        }
        if let Some(credits) = &mut self.credits {
            // OK closes the screen as its button event does (`0x50bc93`).
            if credits.release(Some(point)) {
                self.close_credits_modal();
            }
            return ShellOutcome::redraw();
        }
        if let Some(td_state) = self.travel_dialog_state.clone() {
            let layout = TravelDialogLayout::compute(frame_size[0], frame_size[1]);
            let cmd = self
                .travel_dialog
                .pointer_up(point[0], point[1], &layout, &td_state);
            return match cmd {
                Some(cmd) => self.handle_travel_dialog_command(cmd),
                None => ShellOutcome::redraw(),
            };
        }
        if let Some(dlg) = &mut self.dialog {
            // A radio row is checked when the press on its box is let go
            // over it (`0x52780f`), the others unchecked.
            if let Some(row) = dlg.state.pressed_choice.take() {
                if dlg
                    .layout
                    .as_ref()
                    .and_then(|layout| dialog::choice_at(layout, point))
                    == Some(row)
                {
                    dlg.state.choice = row;
                }
                return ShellOutcome::redraw();
            }
            let pressed = dlg.state.pressed_button.take();
            if let (Some(pressed_idx), Some(layout)) = (pressed, &dlg.layout)
                && let Some(Command::AnswerDialog { button, .. }) =
                    dialog::press_with_state(layout, point, &dlg.state)
                && usize::from(button) == pressed_idx
            {
                return self.answer_dialog(button);
            }
            return ShellOutcome {
                redraw: pressed.is_some(),
                ..ShellOutcome::default()
            };
        }
        if self.album_dialog.is_open() {
            let cmds = self
                .album_snapshot
                .clone()
                .map(|snap| self.album_dialog.handle_pointer_up(point, self.size, &snap))
                .unwrap_or_default();
            let out = self.execute_album_commands(cmds);
            self.hydrate_album_images();
            return out;
        }
        if let ActiveScreen::Lot(session) = &mut self.screen {
            let out = session.game.release(point);
            return self.handle_lot_outcome(out);
        }
        match &mut self.screen {
            ActiveScreen::Loading(_) => ShellOutcome::default(),
            ActiveScreen::Neighborhood => {
                if destination_for_kind(self.kind).is_some() {
                    // The bar mode follows every shell mode change (Move In latch).
                    self.sync_travel_state();
                    let layout =
                        TravelLayout::compute(frame_size[0], frame_size[1], &self.travel_state);
                    if let Some(cmd) = self.travel_chrome.pointer_up(
                        point[0],
                        point[1],
                        &layout,
                        &self.travel_state,
                    ) {
                        self.pressed_lot_id = None;
                        return self.handle_travel_command(cmd);
                    }
                    let pressed_lot = self.pressed_lot_id.take();
                    let over_chrome = layout.blocks_map(point[0], point[1]);
                    let hit = if over_chrome {
                        None
                    } else {
                        self.map
                            .hit_test_with_state(frame_size, point, self.hovered_lot_id, true)
                    };
                    if let Some(lot_id) = pressed_lot
                        && Some(lot_id) == hit
                    {
                        return self.activate_lot(lot_id);
                    }
                    return ShellOutcome::redraw();
                }
                if let Some(cmd) = self.chrome.release(
                    point[0],
                    point[1],
                    frame_size,
                    &self.nbhd_state,
                    &self.chrome_art,
                ) {
                    self.pressed_lot_id = None;
                    return self.handle_neighborhood_command(cmd);
                }
                let pressed_lot = self.pressed_lot_id.take();
                let hit = if point[1] < sims_ui::neighborhood::BAR_HEIGHT {
                    None
                } else {
                    self.map
                        .hit_test_with_state(frame_size, point, self.hovered_lot_id, true)
                };
                if let Some(lot_id) = pressed_lot
                    && Some(lot_id) == hit
                {
                    return self.activate_lot(lot_id);
                }
                ShellOutcome::redraw()
            }
            ActiveScreen::FamilyBin => {
                let view = FamilyBinView {
                    mode: if self.kind == NeighborhoodKind::MagicTown {
                        FamilyBinMode::MagicTown
                    } else {
                        FamilyBinMode::Standard
                    },
                    families: &self.family_bin_entries,
                };
                if let Some(cmd) = self
                    .family_bin
                    .release(point[0], point[1], frame_size, &view)
                {
                    self.handle_family_bin_command(cmd)
                } else {
                    ShellOutcome::redraw()
                }
            }
            ActiveScreen::CreateFamily(caf) => {
                let outcome = caf.pointer_up();
                self.drain_caf_voice_previews();
                self.handle_caf_outcome(outcome)
            }
            ActiveScreen::Lot(_) => unreachable!(),
        }
    }

    pub fn release_outside(&mut self) -> ShellOutcome {
        self.let_bars_go_under_modal();
        if let Some(credits) = &mut self.credits {
            credits.release(None);
        }
        if self.save_manager.is_open()
            || self.album_dialog.is_open()
            || self.travel_dialog_state.is_some()
            || self.import_picker.is_open()
            || self.credits.is_some()
        {
            return ShellOutcome::redraw();
        }
        if let Some(dlg) = &mut self.dialog {
            let row = dlg.state.pressed_choice.take().is_some();
            let had = dlg.state.pressed_button.take().is_some() || row;
            return ShellOutcome {
                redraw: had,
                ..ShellOutcome::default()
            };
        }
        if let ActiveScreen::Lot(session) = &mut self.screen {
            let out = session.game.release_outside();
            return self.handle_lot_outcome(out);
        }
        if let ActiveScreen::CreateFamily(caf) = &mut self.screen {
            let outcome = caf.pointer_up();
            self.drain_caf_voice_previews();
            return self.handle_caf_outcome(outcome);
        }
        self.pressed_lot_id = None;
        self.chrome.clear_pointer();
        self.travel_chrome.clear_pointer();
        self.family_bin.clear_pointer();
        ShellOutcome::redraw()
    }
}
