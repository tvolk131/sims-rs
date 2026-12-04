//! Keyboard and mouse input: keys and hotkeys, clipboard keys, focus, buttons and the cursor.

use super::*;

/// Double-click detection window (400 ms, 4 canvas pixels).
/// A clipboard chord in a dialog's text field. The original's text field
/// has Copy, Cut and Paste (`0x5f4699`, `0x5f4724`, `0x5f473f`) but its
/// key handler (`0x5f29d8`) binds no key to them; these are the usual
/// chords, Cmd on macOS and Ctrl elsewhere, plus the Insert ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EntryClipboard {
    Paste,
    Copy,
    Cut,
}

/// Which clipboard chord `key` is with Shift and Ctrl (or Cmd) as given.
pub(super) fn entry_clipboard_key(key: &Key, shift: bool, ctrl: bool) -> Option<EntryClipboard> {
    match key {
        Key::Character(c) if ctrl && !shift => match c.to_ascii_lowercase().as_str() {
            "v" => Some(EntryClipboard::Paste),
            "c" => Some(EntryClipboard::Copy),
            "x" => Some(EntryClipboard::Cut),
            _ => None,
        },
        Key::Named(NamedKey::Insert) if shift && !ctrl => Some(EntryClipboard::Paste),
        Key::Named(NamedKey::Insert) if ctrl && !shift => Some(EntryClipboard::Copy),
        Key::Named(NamedKey::Delete) if shift && !ctrl => Some(EntryClipboard::Cut),
        _ => None,
    }
}

/// The lot's count of keys gone down since a key was last let go
/// (`[lot+0x170]`): `OnKeyDown` (0x4d12b1) adds one for every key down,
/// repeats too (0x4d12e1), and `OnKeyUp` (0x4d18aa) sets it to 0 for any
/// key up (0x4d18b8). The Live tool's Space and `n` act only when it is 1
/// (0x48de7f, 0x48de94), so a key held down, or pressed while another is
/// held (Shift for `N`), does nothing. The port counts the keys that reach
/// the lot ([`App::count_lot_key`]: not those a dialog, overlay or open pie
/// takes), sets the count to 0 on any key up but one an open pie takes
/// ([`App::release_lot_key`]), and starts again when the window loses the
/// focus, which lets go of every key, and with each lot (the lot's
/// constructor zeroes it, 0x4cff21).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct KeyDowns(u32);

impl KeyDowns {
    /// A key went down (0x4d12e1).
    pub(super) fn press(&mut self) {
        self.0 = self.0.saturating_add(1);
    }

    /// A key went up (0x4d18b8).
    pub(super) fn release(&mut self) {
        self.0 = 0;
    }

    /// Whether the key just pressed is the only one down (`== 1`).
    pub(super) fn first(self) -> bool {
        self.0 == 1
    }
}

const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(400);

const DOUBLE_CLICK_DISTANCE_SQ: i32 = 16;

impl App {
    /// A key down reaches the lot window, whose `OnKeyDown` counts it
    /// (0x4d12e1), repeats too: only on a lot, and not while a pie menu
    /// has the keyboard ([`pie_has_the_keyboard`]).
    pub(super) fn count_lot_key(&mut self) {
        if self
            .session
            .game()
            .is_some_and(|game| !pie_has_the_keyboard(game))
        {
            self.key_downs.press();
        }
    }

    /// A key went up: the lot window's `OnKeyUp` sets the count to 0
    /// (0x4d18b8), but not while a pie menu has the keyboard, whose own
    /// key up (the base window's, 0x5dd841) goes only to the root window.
    pub(super) fn release_lot_key(&mut self) {
        if !self.session.game().is_some_and(pie_has_the_keyboard) {
            self.key_downs.release();
        }
    }

    pub(super) fn key(&mut self, logical_key: &Key, physical_key: PhysicalKey, repeat: bool) {
        // An open pie menu has the keyboard ([`pie_has_the_keyboard`]):
        // Tab and Space are its own (`0x51ba1c`; Escape reaches it through
        // `Game::escape_lot`), and every other key stops there, so no lot
        // hotkey runs and nothing is counted. A held key's repeats are key
        // downs like its press (the window manager makes one of each
        // `WM_KEYDOWN`, 0x5d678c, with no repeat flag), so a held Tab pages
        // again and a held Space goes on to the next Sim and its pie.
        if let Some(game) = self.session.game_mut()
            && pie_has_the_keyboard(game)
        {
            if let Some(key) = pie_menu_key(logical_key, self.alt_held)
                && let Some(outcome) = game.pie_key(key)
            {
                self.changed(outcome.redraw, true);
                self.move_pointer();
            }
            return;
        }
        // In co-op, Space's pie opens again only once the next Sim's
        // selection has run; 1.91 opens it at once, so a held Space's
        // repeats until then would reach the pie, never the lot's Space.
        if repeat
            && pie_menu_key(logical_key, self.alt_held) == Some(sims_game::game::PieKey::Space)
            && self.session.game().is_some_and(Game::pie_repress_pending)
        {
            return;
        }
        self.count_lot_key();
        let Some(action) = classify_lot_hotkey(
            logical_key,
            physical_key,
            self.ctrl_or_cmd_held,
            self.shift_held,
            self.alt_held,
            repeat,
        ) else {
            return;
        };
        let Some(game) = self.session.game_mut() else {
            return;
        };
        match action {
            LotHotkey::TogglePause => {
                game.toggle_pause();
                self.changed(true, true);
            }
            LotHotkey::SetSpeed(speed) => {
                game.set_speed(speed);
                self.changed(true, true);
            }
            LotHotkey::Mode(mode) => {
                game.hotkey_mode(mode);
                self.changed(true, true);
            }
            LotHotkey::OpenCameraStrip => {
                if game.open_camera_strip() {
                    self.changed(true, true);
                }
            }
            LotHotkey::TogglePanel => {
                if game.toggle_panel() {
                    self.changed(true, true);
                }
            }
            LotHotkey::NextSim => {
                if self.key_downs.first() && game.select_next_sim() {
                    self.changed(true, true);
                }
            }
            LotHotkey::NextSimInPlace => {
                if self.key_downs.first() && game.select_next_sim_in_place() {
                    self.changed(true, true);
                }
            }
            LotHotkey::CentreSelectedSim => {
                if game.toggle_follow_selected() {
                    self.changed(true, true);
                }
            }
            LotHotkey::ToggleFloor => {
                let redraw = game.toggle_floor();
                self.changed(redraw, true);
            }
            LotHotkey::StepFloor(up) => {
                let redraw = game.step_floor(up);
                self.changed(redraw, true);
            }
            LotHotkey::StepWalls(up) => {
                let _ = game.step_walls(up);
                self.changed(true, true);
            }
            LotHotkey::RotateHeldOrCamera(cw) => {
                if game.rotate_held(cw) {
                    self.changed(true, true);
                } else {
                    let redraw = game.apply(Move::Rotate(cw));
                    self.changed(redraw, true);
                }
            }
            LotHotkey::CycleHeldSlot => {
                if game.cycle_held_slot() {
                    self.changed(true, true);
                }
            }
            LotHotkey::Move(mv) => {
                let redraw = game.apply(mv);
                self.changed(redraw, true);
            }
            LotHotkey::Photo => {
                self.photo();
            }
            LotHotkey::CatalogPage(delta) => {
                if game.page_catalog(delta) {
                    self.changed(true, true);
                }
            }
            LotHotkey::SellHeld => {
                if game.sell_held() {
                    self.changed(true, true);
                }
            }
            LotHotkey::Undo => {
                if game.undo_buy() {
                    self.changed(true, true);
                }
            }
            LotHotkey::Redo => {
                if game.redo_buy() {
                    self.changed(true, true);
                }
            }
            LotHotkey::QuickSave => {
                let _ = self.save(false);
            }
            LotHotkey::RestoreSave => {
                let _ = self.save(true);
            }
            LotHotkey::OpenSaveManager => {
                if let Session::Shell(shell) = &mut self.session
                    && shell.open_save_manager(None)
                {
                    self.changed(true, true);
                }
            }
            LotHotkey::OpenTravelDialog => {
                if let Session::Shell(shell) = &mut self.session {
                    if let Err(err) = shell.open_default_travel_dialog() {
                        shell.show_notice("Travel", format!("Travel unavailable: {err}"));
                    }
                    self.changed(true, true);
                }
            }
            LotHotkey::ReturnHome => {
                if let Session::Shell(shell) = &mut self.session
                    && shell.active_trip().is_some()
                {
                    if let Err(err) = shell.return_from_destination()
                        && (shell.screen() == ScreenKind::Lot || shell.note().is_none())
                    {
                        shell.show_notice("Travel", format!("Could not return home: {err}"));
                    }
                    self.drain_shell_audio();
                    self.changed(true, true);
                }
            }
            LotHotkey::QuitPrompt => {
                if game.quit_key() {
                    self.changed(true, true);
                }
            }
            LotHotkey::ToggleShadows => {
                if game.toggle_shadows() {
                    self.changed(true, true);
                }
            }
            LotHotkey::BuildVersion => {
                if game.build_version_key() {
                    self.changed(true, true);
                }
            }
            LotHotkey::OpenShop => {
                if let Some(kind) = game.shop_kind_for_lot()
                    && game.open_shop(kind)
                {
                    self.changed(true, true);
                }
            }
        }
    }

    pub(super) fn handle_focus_change(&mut self, focused: bool) {
        if !focused {
            self.key_downs.release();
            self.shift_held = false;
            self.ctrl_or_cmd_held = false;
            self.alt_held = false;
            if let Some(game) = self.session.game_mut() {
                game.set_shift(false);
                game.set_ctrl(false);
            }
            if self.drag.is_some() {
                let changed = self.cancel_camera_drag();
                self.changed(changed, false);
            }
            let was_left_pressed = std::mem::take(&mut self.left_pressed);
            let help_open = self
                .session
                .game()
                .is_some_and(|g| g.help_dialog().is_some() || g.budget_open());
            if was_left_pressed || help_open {
                let changed = self.session.release_outside_redraw();
                self.changed(changed, false);
            }
        }
        if focused {
            self.refresh_monitor_rate();
            if let Session::Shell(shell) = &mut self.session
                && shell.refresh_importable_families()
            {
                self.changed(true, true);
            }
        }
        if let Some(focused) = self.focus_filter.filter(focused) {
            let sound_rc = Rc::clone(&self.sound);
            if let Some(game) = self.session.game_mut() {
                if self
                    .sound_feed
                    .set_focused(focused, game, |input| sound_rc.borrow().send(input))
                {
                    self.wake_clock.reset(Instant::now());
                    self.changed(true, true);
                }
            } else {
                self.sound_feed
                    .set_shell_focused(focused, |input| sound_rc.borrow().send(input));
            }
        }
    }

    pub(super) fn handle_mouse_input(
        &mut self,
        button: MouseButton,
        state: ElementState,
        window_size: Option<winit::dpi::PhysicalSize<u32>>,
    ) -> bool {
        match (button, state) {
            (MouseButton::Left, ElementState::Pressed) => {
                if self.reconcile_camera_drag() {
                    self.changed(true, true);
                }
                if self.drag.is_some() || matches!(self.session, Session::Starting(_)) {
                    return false;
                }
                if let Some(point) = self.live_point_in(window_size) {
                    self.left_pressed = true;
                    let now = Instant::now();
                    let is_double = self.last_left_press.is_some_and(|(prev_t, prev_p)| {
                        let dx = point[0] - prev_p[0];
                        let dy = point[1] - prev_p[1];
                        now.saturating_duration_since(prev_t) <= DOUBLE_CLICK_WINDOW
                            && dx * dx + dy * dy <= DOUBLE_CLICK_DISTANCE_SQ
                    });
                    self.last_left_press = if is_double { None } else { Some((now, point)) };
                    match &mut self.session {
                        Session::Starting(_) => {}
                        Session::Standalone { game, .. } => {
                            let mut out = game.press(point);
                            if is_double && game.double_click(point) {
                                out.redraw = true;
                            }
                            return self.handle_standalone_outcome_inner(out);
                        }
                        Session::Shell(shell) => {
                            let out = if is_double
                                && matches!(
                                    shell.screen(),
                                    ScreenKind::FamilyBin | ScreenKind::CreateFamily
                                ) {
                                shell.double_click(point)
                            } else {
                                let out = shell.press(point);
                                let word = is_double
                                    && shell.game_mut().is_some_and(|g| g.double_click(point));
                                if word {
                                    let quit = self.handle_shell_outcome_inner(out);
                                    self.changed(true, true);
                                    return quit;
                                }
                                out
                            };
                            return self.handle_shell_outcome_inner(out);
                        }
                    }
                }
            }
            (MouseButton::Left, ElementState::Released) => {
                let reconciled = self.reconcile_camera_drag();
                if !self.left_pressed {
                    if reconciled {
                        self.changed(true, false);
                    }
                    return false;
                }
                self.left_pressed = false;
                let dragging_slider = self.session.game().is_some_and(Game::dragging_slider);
                let point = if dragging_slider {
                    self.slider_release_point_in(window_size)
                } else {
                    self.live_point_in(window_size)
                };
                // The pick reads Shift as it is now (`0x48dd67`,
                // `GetKeyState(VK_SHIFT)`), even for a game attached
                // after the modifiers last changed.
                let shift = self.shift_held;
                if let Some(game) = self.session.game_mut() {
                    game.set_shift(shift);
                }
                match &mut self.session {
                    Session::Starting(_) => {}
                    Session::Standalone { game, .. } => {
                        let out = match point {
                            Some(pt) => game.release(pt),
                            None => game.release_outside(),
                        };
                        return self.handle_standalone_outcome_inner(out);
                    }
                    Session::Shell(shell) => {
                        let out = match point {
                            Some(pt) => shell.release(pt),
                            None => shell.release_outside(),
                        };
                        return self.handle_shell_outcome_inner(out);
                    }
                }
            }
            (MouseButton::Right, ElementState::Pressed) => {
                let reconciled = self.reconcile_camera_drag();
                // The panel takes a right press on it (its windows' `+0xe8`):
                // a Relationships card centres (0x528bbf), a portrait
                // toggles the follow (0x51c4c3), an action icon cancels
                // (0x4cb406), and the rest swallow it (0x525be1). No drag
                // starts.
                if self.drag.is_none()
                    && !self.left_pressed
                    && !matches!(&self.session, Session::Shell(shell) if shell.has_own_window())
                    && let Some(point) = self.live_point_in(window_size)
                    && let Some(out) = self
                        .session
                        .game_mut()
                        .and_then(|game| game.right_press(point))
                {
                    self.changed(out.redraw || reconciled, true);
                    return false;
                }
                // The event owner's icon takes every press (0x4ffefa), the
                // right button's too: no camera drag starts on it.
                if self.drag.is_none()
                    && self.camera_drag_allowed()
                    && let Some(point) = self.live_point_in(window_size)
                    && !self
                        .session
                        .game()
                        .is_some_and(|game| game.lot_window_takes(point))
                    && let Some(pos) = self.cursor
                {
                    self.drag = Some(pos);
                    let started = self
                        .session
                        .game_mut()
                        .is_some_and(|g| g.set_camera_dragging(true));
                    self.changed(reconciled || started, true);
                } else if reconciled {
                    self.changed(true, true);
                }
            }
            (MouseButton::Right, ElementState::Released) => {
                let cancelled = self.reconcile_camera_drag();
                if self.drag.is_none() {
                    self.changed(cancelled, false);
                    return false;
                }
                let mut redraw = self.cancel_camera_drag();
                let pt = self.live_point_in(window_size);
                redraw |= match pt {
                    Some(p) => self.session.hover(p),
                    None => self.session.leave(),
                };
                self.changed(redraw, true);
            }
            _ => {}
        }
        false
    }

    pub(super) fn handle_cursor_left(&mut self) {
        self.cursor = None;
        let mut redraw = self.cancel_camera_drag();
        redraw |= self.session.leave();
        self.changed(redraw, true);
    }

    pub(super) fn handle_cursor_moved(
        &mut self,
        position: PhysicalPosition<f64>,
        window_size: Option<winit::dpi::PhysicalSize<u32>>,
    ) {
        self.last_cursor = Some(position);
        let mut redraw = self.reconcile_camera_drag();
        let scale = self.scale.get();
        let (point, unclamped) = window_size
            .map(|size| {
                if let Some(canvas) = canvas_size(size, scale) {
                    self.session.resize(canvas);
                }
                (
                    canvas_point(position, size, scale),
                    unclamped_canvas_point(position, size, scale),
                )
            })
            .unwrap_or((None, None));
        if let Some(point) = point {
            self.cursor = Some(position);
            if self.drag.is_none() {
                redraw |= self.session.hover(point);
            }
        } else {
            self.cursor = None;
            redraw |= self.cancel_camera_drag();
            redraw |= self.session.leave();
            if let Some(game) = self.session.game_mut() {
                if (game.help_dialog().is_some() || game.budget_open())
                    && let Some(point) = unclamped
                {
                    redraw |= game.hover(point);
                }
                if game.dragging_slider()
                    && let Some([x, _]) = unclamped
                {
                    redraw |= game.drag_slider(x);
                }
                if game.dragging_dialog_entry()
                    && let Some(pt) = unclamped
                {
                    redraw |= game.drag_dialog_entry(pt);
                }
            }
        }
        if let Some(start) = self.drag {
            let scale = f64::from(self.scale.get().max(1));
            let dx = ((position.x - start.x) / scale) as i32;
            let dy = ((position.y - start.y) / scale) as i32;
            if dx != 0 || dy != 0 {
                self.drag = Some(PhysicalPosition::new(
                    start.x + f64::from(dx) * scale,
                    start.y + f64::from(dy) * scale,
                ));
                redraw |= self
                    .session
                    .game_mut()
                    .is_some_and(|g| g.apply(Move::Scroll([dx, dy])));
            }
        }
        self.changed(redraw, true);
    }
}

/// Whether an Escape key down acts: a press, or a held Escape's repeat
/// while a pie has the keyboard, which takes repeats as presses (0x5d678c:
/// back from a submenu, then closed). With no pie open the port keeps
/// ignoring the repeats, as it does for its other one-shot lot keys.
pub(super) fn escape_acts(repeat: bool, pie_open: bool) -> bool {
    !repeat || pie_open
}

/// Whether an open pie menu has the keyboard, as it has in 1.91 while
/// the picker runs it modally.
///
/// The window manager's modal loop (`0x5dab4b`) makes the menu window
/// its key window (`[0x6fe944]+0x24`, set at `0x5dac19`) and pumps
/// Windows messages itself (`0x5dac26`..`0x5dac70`), with no accelerator
/// table. The window procedure hands every key down, key up and
/// character to the manager (`0x5d6f87`..`0x5d6fe9`), which gives keys
/// (kinds 4 to 6) to that window only (`0x5da97f`..`0x5da99c`):
///
/// - Key down: the menu's `OnKeyDown` (`0x5eb332`, vtable `0x674b54`
///   `+0xdc`) sends the key to its owner, the Live panel, as message
///   `0x12` (Escape as `0x10`), and returns false without passing it to
///   a parent. The panel (`0x51b7f6` → `0x51ba1c`) answers Tab, Escape
///   and Space, sends `0xd8` for `Z` and F11 (`0x5a`, `0x7a`), and
///   swallows the rest (`0x51c4b0`). A false return goes to
///   `DefWindowProc` (`0x5d6ff6`), not to another window.
/// - Character: the menu's `OnChar` (`0x5eb2de`) sends it to the owner
///   as `0x11`, which the panel ignores, then to its parent, the root
///   window the modal loop added it to (`0x5dabe2`; the root's `OnChar`
///   is the base window's, `0x5dd809`, with no parent to go on to).
///
/// So neither the lot window's `OnKeyDown` (`0x4d12b1`: modes, F-keys,
/// Tab, Enter, Escape, arrows), its `OnChar` (`0x4d0ef0`: the Live tool's
/// keys and the lot's character keys) nor its `OnKeyUp` (`0x4d18aa`)
/// runs, and the root window's `OnKeyDown` (`0x5d7ac3`: the cheat
/// console), reached only through the lot's (`0x4d18a0`), does not
/// either.
pub(super) fn pie_has_the_keyboard(game: &Game) -> bool {
    game.menu().is_some()
}

/// Active modal / text-input focus snapshot captured at the top of
/// `WindowEvent::KeyboardInput` and shared across early global toggles
/// (`F6`/`Ctrl+M`, `Ctrl+Shift+C`) and Lot-mode hotkey dispatch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct KeyboardFocus {
    pub(super) save_manager_open: bool,
    pub(super) album_open: bool,
    pub(super) travel_dialog_open: bool,
    pub(super) shop_open: bool,
    pub(super) phonebook_open: bool,
    pub(super) book_open: bool,
    pub(super) destination_picker_open: bool,
    pub(super) coop_lobby_open: bool,
    pub(super) cheat_console_open: bool,
    pub(super) has_dialog: bool,
    pub(super) has_non_modal_entry: bool,
    pub(super) create_family: bool,
    /// A pie menu has the keyboard ([`pie_has_the_keyboard`]).
    pub(super) pie_open: bool,
}

/// Whether `F6` / `Ctrl+M` may toggle the Co-op Lobby without stealing input
/// from another modal or text-input surface.
pub(super) fn coop_toggle_allowed(focus: KeyboardFocus) -> bool {
    !focus.save_manager_open
        && !focus.album_open
        && !focus.travel_dialog_open
        && !focus.shop_open
        && !focus.phonebook_open
        && !focus.book_open
        && !focus.destination_picker_open
        && !focus.cheat_console_open
        && !focus.has_non_modal_entry
        && !focus.create_family
        && (focus.coop_lobby_open || !focus.has_dialog)
}

/// Whether `Ctrl+Shift+C` may toggle the Cheat Console: not to open it
/// while a pie menu has the keyboard, which keeps keys from the root
/// window's `OnKeyDown` (`0x5d7ac3`). An open console has the keyboard
/// before the pie (it takes the keys first), so it still closes.
pub(super) fn cheat_toggle_allowed(focus: KeyboardFocus) -> bool {
    (focus.cheat_console_open || !focus.pie_open)
        && !focus.save_manager_open
        && !focus.album_open
        && !focus.travel_dialog_open
        && !focus.shop_open
        && !focus.phonebook_open
        && !focus.book_open
        && !focus.destination_picker_open
        && !focus.coop_lobby_open
        && !focus.has_non_modal_entry
        && !focus.create_family
        && !focus.has_dialog
}

/// Returns `true` when any text-input or modal surface has keyboard focus and
/// Lot-mode hotkeys must be suppressed.
pub(super) fn lot_hotkeys_blocked(focus: KeyboardFocus) -> bool {
    focus.save_manager_open
        || focus.album_open
        || focus.travel_dialog_open
        || focus.shop_open
        || focus.phonebook_open
        || focus.book_open
        || focus.destination_picker_open
        || focus.coop_lobby_open
        || focus.cheat_console_open
        || focus.has_dialog
        || focus.has_non_modal_entry
        || focus.create_family
}

/// Authentic `Sims.exe` 1.91 Lot-mode keyboard action (`0x4d0ef0` `OnChar`,
/// `0x4d12b1` `OnKeyDown`, `0x51ba1c` `cWinLive::OnKeyDown`, and `UIText.iff`
/// `STR# 161`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LotHotkey {
    TogglePause,
    SetSpeed(Speed),
    Mode(Mode),
    OpenCameraStrip,
    TogglePanel,
    /// Space: the next Sim, centred (0x48de94).
    NextSim,
    /// `n` or `N`: the next Sim, the view left alone (0x48de7f).
    NextSimInPlace,
    CentreSelectedSim,
    ToggleFloor,
    StepFloor(bool),
    StepWalls(bool),
    RotateHeldOrCamera(bool),
    /// `/` or `?`: the held object's next surface slot (`0x486bd7`).
    /// `0x4d0ef0` passes each character its first switch leaves (not
    /// `+ - 1 2 3 = _`, `` ` `` or `p x z ~`) to the cursor tool
    /// (`[0x6e54fc]`, virtual `+0x50`) before its own switch. The Buy
    /// tool's (vtable `0x667cd0`, `0x486b9e`) takes `/` and `?` when an
    /// object is held on a surface of at least two slots (`0x486c0e`),
    /// and `,` `<` (`-1`, `0x486caf`) and `.` `>` (`+1`, `0x486ca2`)
    /// whenever an object is held, turning it. Otherwise it returns
    /// false: `,` and `.` then turn the camera (`0x4d0fd7..0x4d100f`),
    /// and `/` and `?` reach the default handler (`0x5dd809`).
    CycleHeldSlot,
    Move(Move),
    Photo,
    CatalogPage(i32),
    SellHeld,
    Undo,
    Redo,
    QuickSave,
    RestoreSave,
    OpenSaveManager,
    OpenTravelDialog,
    ReturnHome,
    OpenShop,
    /// `q`: the Quit prompt (0x4d1014, [`sims_game::Game::quit_key`]).
    QuitPrompt,
    /// `s`: object shadows on or off (0x4d1194, [`sims_game::Game::toggle_shadows`]).
    ToggleShadows,
    /// `v`: the build version notice (0x4d104b, [`sims_game::Game::build_version_key`]).
    BuildVersion,
}

/// The pie-menu key `logical_key` is (`cWinLive` key handler `0x51ba1c`:
/// `VK_TAB`, `VK_SPACE`; Escape goes through the lot's Escape path). The
/// handler reads no modifier, but Alt chords stay the system's, as for the
/// lot hotkeys.
pub(super) fn pie_menu_key(logical_key: &Key, alt: bool) -> Option<sims_game::game::PieKey> {
    use sims_game::game::PieKey;
    if alt {
        return None;
    }
    match logical_key {
        Key::Named(NamedKey::Tab) => Some(PieKey::Tab),
        Key::Named(NamedKey::Space) => Some(PieKey::Space),
        Key::Character(c) if c.as_str() == " " => Some(PieKey::Space),
        _ => None,
    }
}

/// Maps a pressed `winit` key event in Lot mode to its authentic `Sims.exe`
/// 1.91 hotkey action, honoring Ctrl/Cmd/Shift/Alt modifiers, physical
/// backquote / numpad keys, and key-repeat suppression on one-shot toggles.
pub(super) fn classify_lot_hotkey(
    logical_key: &Key,
    physical_key: PhysicalKey,
    ctrl_or_cmd: bool,
    shift: bool,
    alt: bool,
    repeat: bool,
) -> Option<LotHotkey> {
    const SCROLL_STEP: i32 = 64;
    // Complete Collection 1.91 ignores Alt chords on lot hotkeys (notably
    // `Alt+F4` at `0x4d1725`) so OS/window-manager shortcuts are never stolen.
    if alt {
        return None;
    }
    if ctrl_or_cmd {
        if let Key::Character(c) = logical_key {
            return match c.as_str() {
                "z" | "Z" if !shift => Some(LotHotkey::Undo),
                "z" | "Z" | "y" | "Y" => Some(LotHotkey::Redo),
                "s" | "S" if !shift && !repeat => Some(LotHotkey::QuickSave),
                "l" | "L" if !shift && !repeat => Some(LotHotkey::OpenSaveManager),
                "t" | "T" if !shift && !repeat => Some(LotHotkey::OpenTravelDialog),
                "h" | "H" if !shift && !repeat => Some(LotHotkey::ReturnHome),
                _ => None,
            };
        }
        return None;
    }

    match physical_key {
        PhysicalKey::Code(KeyCode::Backquote) => {
            return (!repeat).then_some(LotHotkey::TogglePause);
        }
        PhysicalKey::Code(KeyCode::NumpadAdd) => {
            return Some(LotHotkey::Move(Move::ZoomIn));
        }
        PhysicalKey::Code(KeyCode::NumpadSubtract) => {
            return Some(LotHotkey::Move(Move::ZoomOut));
        }
        _ => {}
    }

    match logical_key {
        // `0x4d1600..0x4d1634`: `Shift+Left` rotates camera CCW (`0x4ced90`),
        // `Shift+Right` rotates camera CW (`0x4cedac`), and `Shift+Up`/`Down`
        // do not scroll.
        Key::Named(NamedKey::ArrowLeft) if shift => Some(LotHotkey::Move(Move::Rotate(false))),
        Key::Named(NamedKey::ArrowRight) if shift => Some(LotHotkey::Move(Move::Rotate(true))),
        Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown) if shift => None,
        Key::Named(NamedKey::ArrowLeft) => Some(LotHotkey::Move(Move::Scroll([SCROLL_STEP, 0]))),
        Key::Named(NamedKey::ArrowRight) => Some(LotHotkey::Move(Move::Scroll([-SCROLL_STEP, 0]))),
        Key::Named(NamedKey::ArrowUp) => Some(LotHotkey::Move(Move::Scroll([0, SCROLL_STEP]))),
        Key::Named(NamedKey::ArrowDown) => Some(LotHotkey::Move(Move::Scroll([0, -SCROLL_STEP]))),
        Key::Named(NamedKey::PageUp) => Some(LotHotkey::StepFloor(true)),
        Key::Named(NamedKey::PageDown) => Some(LotHotkey::StepFloor(false)),
        Key::Named(NamedKey::Home) => Some(LotHotkey::StepWalls(true)),
        Key::Named(NamedKey::End) => Some(LotHotkey::StepWalls(false)),
        // Space and `n` take no repeat check: the Live tool's count of key
        // downs (`[lot+0x170] == 1`, [`KeyDowns`]) is their gate, and a
        // held Space's repeat after another key's release counts 1.
        Key::Named(NamedKey::Space) => Some(LotHotkey::NextSim),
        Key::Named(NamedKey::Enter) => (!repeat).then_some(LotHotkey::CentreSelectedSim),
        Key::Named(NamedKey::Tab) => (!repeat).then_some(LotHotkey::ToggleFloor),
        Key::Named(NamedKey::F1) => (!repeat).then_some(LotHotkey::Mode(Mode::Live)),
        Key::Named(NamedKey::F2) => (!repeat).then_some(LotHotkey::Mode(Mode::Buy)),
        Key::Named(NamedKey::F3) => (!repeat).then_some(LotHotkey::Mode(Mode::Build)),
        Key::Named(NamedKey::F4) => (!repeat).then_some(LotHotkey::OpenCameraStrip),
        Key::Named(NamedKey::F5) => (!repeat).then_some(LotHotkey::Mode(Mode::Options)),
        Key::Named(NamedKey::F7) => (!repeat).then_some(LotHotkey::OpenTravelDialog),
        Key::Named(NamedKey::F8) => (!repeat).then_some(LotHotkey::OpenShop),
        Key::Named(NamedKey::F9) => (!repeat).then_some(LotHotkey::RestoreSave),
        Key::Named(NamedKey::F10) => (!repeat).then_some(LotHotkey::TogglePanel),
        Key::Named(NamedKey::Delete | NamedKey::Backspace) => Some(LotHotkey::SellHeld),
        Key::Character(c) => match c.as_str() {
            "`" | "~" | "p" | "P" => (!repeat).then_some(LotHotkey::TogglePause),
            "1" => Some(LotHotkey::SetSpeed(Speed::Normal)),
            "2" => Some(LotHotkey::SetSpeed(Speed::Fast)),
            "3" => Some(LotHotkey::SetSpeed(Speed::Ultra)),
            " " => Some(LotHotkey::NextSim),
            // 0x48de56 takes `N` (0x4e) and `n` (0x6e) as it takes Space
            // but without centring; `a`, `s`, `x` and `z` it returns false
            // for (0x48de7b).
            "n" | "N" => Some(LotHotkey::NextSimInPlace),
            // The lot's second switch, after every cursor tool declines the
            // character (only the Move and Live tools take any): `q`
            // (0x4d1014), `s` (0x4d1194) and `v` (0x4d104b), lowercase
            // only. `t` (0x4d117a) shows a frames-per-second label by the
            // wall clock; the port leaves it out (see
            // docs/decisions/20261204-sims-game-wave13-ground-pick-hotkeys-dialog-edges.md).
            "q" => (!repeat).then_some(LotHotkey::QuitPrompt),
            "s" => (!repeat).then_some(LotHotkey::ToggleShadows),
            "v" => (!repeat).then_some(LotHotkey::BuildVersion),
            "+" | "=" => Some(LotHotkey::Move(Move::ZoomIn)),
            "-" | "_" => Some(LotHotkey::Move(Move::ZoomOut)),
            // 0x4d0fd7..0x4d100f: only these rotate. `[` and `]` fall
            // through to the default handler (0x5dd809); the remap table
            // before the switch (`[this+0x11d0]`, built by 0x4d0aae) maps
            // only a localized keyboard's letters.
            "," | "<" => Some(LotHotkey::RotateHeldOrCamera(false)),
            "." | ">" => Some(LotHotkey::RotateHeldOrCamera(true)),
            "/" | "?" => Some(LotHotkey::CycleHeldSlot),
            "c" | "C" => (!repeat).then_some(LotHotkey::Photo),
            "z" | "Z" => Some(LotHotkey::CatalogPage(-1)),
            "x" | "X" => Some(LotHotkey::CatalogPage(1)),
            _ => None,
        },
        _ => None,
    }
}
